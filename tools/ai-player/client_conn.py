"""Persistent HTTP/1.1 Keep-Alive client for ``dmrun-client --agent-api <PORT>``.

Designed for ultra-low-latency (< 1 ms loopback) 20 Hz control loops with zero
external dependencies (pure Python standard library ``http.client``).

Exact wire contract alignment with ``native-client/src/agent_api.rs``:
- ``GET /health``
- ``GET /state`` and ``GET /state?compact=1[&since_chat=<usize>]``
- ``GET /events?since_rev=<u64>&since_chat=<usize>&since_prompt=<u64>&since_tgui=<u64>&timeout_ms=<u64>``
- ``GET /webview[?id=<id>]``
- ``GET /screenshot`` and ``POST /screenshot {"out": ...}``
- ``POST /connect``, ``POST /step``, ``POST /key``, ``POST /mouse``
- ``POST /click_atom {"id": <u64>, ...}``
- ``POST /drag_atom {"from_id": <u64>, "to_id": <u64>, ...}``
- ``POST /command {"text": "<cmd>"}``
- ``POST /topic {"href": "<href>"}``
- ``POST /tgui_act {"window_id": "...", "action": "...", "params": {...}}``
- ``POST /prompt_reply {"id": <u64>, "value": "..."}``
- ``POST /ui {"action": "...", "value": ...}``
- ``POST /batch {"actions": [{"type": "key", ...}], "stop_on_error": false}``
- ``POST /shutdown``

Gracefully falls back against older ``Connection: close`` binaries that do not
yet expose ``/batch``, ``/events``, or ``/state?compact=1``.
"""

from __future__ import annotations

import http.client
import json
import socket
import time
import urllib.parse
from typing import Any


class AgentApiError(RuntimeError):
    """Raised when the DMRun Agent API returns an HTTP >= 400 error."""

    def __init__(self, status: int, message: str, payload: Any = None) -> None:
        super().__init__(f"Agent API HTTP {status}: {message}")
        self.status = status
        self.message = message
        self.payload = payload


_TRANSIENT_CONN_ERRORS = (
    http.client.RemoteDisconnected,
    http.client.BadStatusLine,
    http.client.CannotSendRequest,
    http.client.ResponseNotReady,
    http.client.IncompleteRead,
    BrokenPipeError,
    ConnectionResetError,
    ConnectionAbortedError,
)

# Mapping between Rust `BatchAction` tagged `type` and HTTP endpoint path.
_BATCH_TYPE_TO_PATH: dict[str, str] = {
    "key": "/key",
    "click_atom": "/click_atom",
    "drag_atom": "/drag_atom",
    "mouse": "/mouse",
    "command": "/command",
    "topic": "/topic",
    "tgui_act": "/tgui_act",
    "prompt_reply": "/prompt_reply",
    "step": "/step",
}
_PATH_TO_BATCH_TYPE: dict[str, str] = {v: k for k, v in _BATCH_TYPE_TO_PATH.items()}


def extract_chat_entries(state: dict[str, Any]) -> list[dict[str, Any]]:
    """Return chat list from either full ``/state`` (``chat_tail``) or compact ``/state?compact=1`` (``chat``)."""
    if "chat_tail" in state and isinstance(state["chat_tail"], list):
        return state["chat_tail"]
    if "chat" in state and isinstance(state["chat"], list):
        return state["chat"]
    return []


def diff_chat_tail(
    prev_tail: list[dict[str, Any]],
    curr_tail: list[dict[str, Any]],
) -> list[dict[str, Any]]:
    """Compute newly appended chat entries between two rolling chat tails.

    Handles both empty initial baselines (returns all of ``curr_tail``) and
    indexed compact chat entries (using monotonic ``index`` when present), as
    well as suffix/prefix overlap alignment for unindexed rolling tails.
    """
    if not curr_tail:
        return []
    if not prev_tail:
        return list(curr_tail)

    # Fast exact path when compact indexed chat entries are present
    if "index" in prev_tail[-1] and "index" in curr_tail[-1]:
        last_idx = int(prev_tail[-1]["index"])
        return [e for e in curr_tail if int(e.get("index", -1)) > last_idx]

    both_have_raw = any("raw" in e for e in prev_tail) and any("raw" in e for e in curr_tail)

    def _key(entry: dict[str, Any]) -> tuple[str, str]:
        if both_have_raw:
            return (str(entry.get("raw", "")), str(entry.get("plain", "")))
        return ("", str(entry.get("plain", "")))

    prev_keys = [_key(e) for e in prev_tail]
    curr_keys = [_key(e) for e in curr_tail]

    max_overlap = min(len(prev_keys), len(curr_keys))
    for overlap in range(max_overlap, 0, -1):
        if prev_keys[-overlap:] == curr_keys[:overlap]:
            return curr_tail[overlap:]
    return list(curr_tail)


class AgentClient:
    """Persistent HTTP/1.1 Keep-Alive client for ``dmrun-client --agent-api``."""

    def __init__(
        self,
        host: str = "127.0.0.1",
        port: int = 9100,
        timeout: float = 15.0,
        keep_alive: bool = True,
    ) -> None:
        self.host = host
        self.port = int(port)
        self.timeout = float(timeout)
        self.keep_alive = bool(keep_alive)

        self._conn: http.client.HTTPConnection | None = None
        self._conn_requests: int = 0

        # Capability auto-detection flags (None = untested, True/False = latched)
        self._supports_batch: bool | None = None
        self._supports_compact_state: bool | None = None
        self._supports_events: bool | None = None

        # Latency telemetry
        self.call_count: int = 0
        self.keep_alive_reuses: int = 0
        self.last_latency_ms: float = 0.0
        self.total_latency_ms: float = 0.0

        # Cached state / cursors for `/events` and fallback differ
        self._last_state: dict[str, Any] | None = None
        self._event_prev_state: dict[str, Any] | None = None
        self._event_seq: int = 0
        self._last_view_rev: int | None = None
        self._last_chat_total: int | None = None
        self._last_prompt_id: int | None = None
        self._last_tgui_sig: int | None = None

    def __enter__(self) -> "AgentClient":
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()

    @property
    def avg_latency_ms(self) -> float:
        return (self.total_latency_ms / self.call_count) if self.call_count else 0.0

    @property
    def capabilities(self) -> dict[str, Any]:
        return {
            "batch": self._supports_batch,
            "compact_state": self._supports_compact_state,
            "events": self._supports_events,
            "keep_alive_reuses": self.keep_alive_reuses,
        }

    def close(self) -> None:
        """Close the persistent HTTP connection if open."""
        if self._conn is not None:
            try:
                self._conn.close()
            except OSError:
                pass
            self._conn = None
            self._conn_requests = 0

    def _ensure_conn(self) -> tuple[http.client.HTTPConnection, bool]:
        """Return an open HTTPConnection and whether an existing socket was reused."""
        if self._conn is not None and self._conn.sock is not None:
            return self._conn, True
        self.close()
        conn = http.client.HTTPConnection(self.host, self.port, timeout=self.timeout)
        conn.connect()
        if conn.sock is not None:
            try:
                conn.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            except OSError:
                pass
        self._conn = conn
        self._conn_requests = 0
        return conn, False

    def _request(
        self,
        method: str,
        path: str,
        body: Any = None,
        *,
        expect_binary: bool = False,
        retry: bool = True,
    ) -> Any:
        payload_bytes: bytes | None = None
        headers: dict[str, str] = {
            "Connection": "keep-alive" if self.keep_alive else "close",
            "Accept": "*/*",
        }
        if body is not None:
            payload_bytes = json.dumps(
                body, ensure_ascii=False, separators=(",", ":")
            ).encode("utf-8")
            headers["Content-Type"] = "application/json; charset=utf-8"

        t0 = time.perf_counter()
        attempt = 0
        while True:
            attempt += 1
            reused = False
            try:
                conn, reused = self._ensure_conn()
                conn.request(method, path, body=payload_bytes, headers=headers)
                resp = conn.getresponse()
                raw = resp.read()
                status = resp.status
                ctype = (resp.getheader("Content-Type") or "").lower()
                conn_hdr = (resp.getheader("Connection") or "").lower()
                will_close = resp.will_close or ("close" in conn_hdr) or not self.keep_alive
                self._conn_requests += 1
                if reused:
                    self.keep_alive_reuses += 1
                if will_close:
                    self.close()
                break
            except _TRANSIENT_CONN_ERRORS:
                self.close()
                if attempt == 1 and (reused or retry):
                    continue
                raise
            except OSError:
                self.close()
                if attempt == 1 and reused:
                    continue
                raise

        elapsed_ms = (time.perf_counter() - t0) * 1000.0
        self.call_count += 1
        self.last_latency_ms = elapsed_ms
        self.total_latency_ms += elapsed_ms

        if status == 204:
            return {"ok": True}

        if expect_binary and status < 400 and "application/json" not in ctype:
            return raw

        parsed: Any = None
        if raw:
            try:
                parsed = json.loads(raw.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError):
                parsed = {"raw": raw.decode("utf-8", errors="replace")}

        if status >= 400:
            msg = (
                parsed.get("error")
                if isinstance(parsed, dict) and parsed.get("error")
                else f"HTTP {status}"
            )
            raise AgentApiError(status, str(msg), payload=parsed)

        return parsed if parsed is not None else {"ok": True}

    def _update_cursors_from_state(self, state: dict[str, Any]) -> None:
        self._last_state = state
        pl = state.get("player") or {}
        if pl.get("view_rev") is not None:
            self._last_view_rev = int(pl["view_rev"])
        if state.get("chat_total") is not None:
            self._last_chat_total = int(state["chat_total"])
        prompt = state.get("pending_prompt")
        if isinstance(prompt, dict) and prompt.get("id") is not None:
            self._last_prompt_id = int(prompt["id"])
        else:
            self._last_prompt_id = None

    # ── Core Perception & Control Endpoints ──────────────────────────────────

    def health(self) -> dict[str, Any]:
        return self._request("GET", "/health")

    def get_state(
        self,
        compact: bool = False,
        *,
        since_chat: int | None = None,
    ) -> dict[str, Any]:
        """Fetch live client perception snapshot.

        When ``compact=True``, requests ``GET /state?compact=1`` (plus optional
        ``&since_chat=<usize>`` matching ``agent_api.rs``). Falls back cleanly
        to ``GET /state`` if the binary rejects ``compact=1``.
        """
        if compact and self._supports_compact_state is not False:
            params: list[tuple[str, str]] = [("compact", "1")]
            if since_chat is not None:
                params.append(("since_chat", str(int(since_chat))))
            qs = urllib.parse.urlencode(params)
            try:
                data = self._request("GET", f"/state?{qs}")
                if isinstance(data, dict):
                    self._supports_compact_state = bool(data.get("compact", True))
                    self._update_cursors_from_state(data)
                    return data
            except AgentApiError as exc:
                if exc.status in (400, 404, 405, 501):
                    self._supports_compact_state = False
                else:
                    raise

        data = self._request("GET", "/state")
        if isinstance(data, dict):
            self._update_cursors_from_state(data)
        return data

    def get_events(
        self,
        *,
        since_rev: int | None = None,
        since_chat: int | None = None,
        since_prompt: int | None = None,
        since_tgui: int | None = None,
        timeout_ms: int = 0,
    ) -> dict[str, Any]:
        """Long-poll incremental events via ``GET /events`` with graceful fallback.

        Uses exact ``EventsQuery`` parameter names from ``agent_api.rs``:
        ``since_rev``, ``since_chat``, ``since_prompt``, ``since_tgui``,
        ``timeout_ms``. Against older binaries returning 404/405/501,
        synthesizes an equivalent delta event list by diffing ``GET /state``.
        """
        if self._supports_events is not False:
            params: list[tuple[str, str]] = []
            rev = since_rev if since_rev is not None else self._last_view_rev
            chat_cur = since_chat if since_chat is not None else self._last_chat_total
            prompt_cur = since_prompt if since_prompt is not None else self._last_prompt_id
            tgui_cur = since_tgui if since_tgui is not None else self._last_tgui_sig
            if rev is not None:
                params.append(("since_rev", str(int(rev))))
            if chat_cur is not None:
                params.append(("since_chat", str(int(chat_cur))))
            if prompt_cur is not None:
                params.append(("since_prompt", str(int(prompt_cur))))
            if tgui_cur is not None:
                params.append(("since_tgui", str(int(tgui_cur))))
            if timeout_ms > 0:
                params.append(("timeout_ms", str(int(timeout_ms))))
            qs = f"?{urllib.parse.urlencode(params)}" if params else ""
            try:
                resp = self._request("GET", f"/events{qs}")
                self._supports_events = True
                if isinstance(resp, dict):
                    if resp.get("view_rev") is not None:
                        self._last_view_rev = int(resp["view_rev"])
                    if resp.get("chat_total") is not None:
                        self._last_chat_total = int(resp["chat_total"])
                    for sig_key in ("tgui_sig", "tgui_hash", "tgui_signature"):
                        if resp.get(sig_key) is not None:
                            try:
                                self._last_tgui_sig = int(resp[sig_key])
                            except (TypeError, ValueError):
                                try:
                                    self._last_tgui_sig = int(str(resp[sig_key]), 16)
                                except ValueError:
                                    pass
                    if isinstance(resp.get("seq"), int):
                        self._event_seq = resp["seq"]
                    return resp
                return {"ok": True, "changed": False, "events": []}
            except AgentApiError as exc:
                if exc.status in (404, 405, 501):
                    self._supports_events = False
                else:
                    raise

        # Graceful fallback: synthesize events by diffing compact/full `/state`.
        if timeout_ms > 0:
            time.sleep(min(timeout_ms / 1000.0, 0.05))
        state = self.get_state(compact=True)
        prev = self._event_prev_state
        events = _synthesize_state_events(prev, state)
        self._event_prev_state = state
        if events:
            self._event_seq += len(events)
        return {
            "ok": True,
            "synthesized": True,
            "changed": bool(events),
            "seq": self._event_seq,
            "events": events,
            "state": state,
        }

    def batch(
        self,
        actions: list[dict[str, Any]],
        *,
        stop_on_error: bool = False,
    ) -> dict[str, Any]:
        """Execute sequential actions atomically via ``POST /batch``.

        Accepts either exact ``agent_api.rs`` ``BatchAction`` tagged dicts::

            {"type": "key", "action": "up", "key": "W"}
            {"type": "click_atom", "id": 123}

        or HTTP-style dicts ``{"path": "/key", "body": {"action": "up", "key": "W"}}``,
        automatically converting to the wire format ``{"actions": [...], "stop_on_error": bool}``.

        Falls back transparently to sequential keep-alive calls against older
        binaries that return 404/405/501 on ``/batch``.
        """
        if not actions:
            return {"ok": True, "batched": False, "results": []}

        tagged_actions: list[dict[str, Any]] = []
        http_fallback_items: list[tuple[str, str, dict[str, Any]]] = []

        for item in actions:
            if "type" in item:
                act_type = str(item["type"]).strip().lower()
                path = _BATCH_TYPE_TO_PATH.get(act_type)
                if path is None:
                    raise ValueError(f"Unsupported BatchAction type: {act_type!r}")
                body = {k: v for k, v in item.items() if k != "type"}
                tagged_actions.append({"type": act_type, **body})
                http_fallback_items.append(("POST", path, body))
            else:
                method = str(item.get("method", "POST")).upper()
                path = str(item.get("path") or item.get("endpoint") or "")
                if not path.startswith("/"):
                    path = "/" + path
                body = dict(item.get("body") or {})
                http_fallback_items.append((method, path, body))
                act_type = _PATH_TO_BATCH_TYPE.get(path)
                if act_type is not None and method == "POST":
                    tagged_actions.append({"type": act_type, **body})

        can_use_native_batch = (
            self._supports_batch is not False
            and len(tagged_actions) == len(actions)
        )
        if can_use_native_batch:
            try:
                resp = self._request(
                    "POST",
                    "/batch",
                    {"actions": tagged_actions, "stop_on_error": bool(stop_on_error)},
                    retry=False,
                )
                self._supports_batch = True
                if isinstance(resp, dict):
                    resp.setdefault("batched", True)
                    return resp
                return {"ok": True, "batched": True, "results": resp}
            except AgentApiError as exc:
                if exc.status in (400, 404, 405, 501):
                    self._supports_batch = False
                else:
                    raise

        # Sequential keep-alive fallback (< 1 ms per call on loopback)
        results = []
        for method, path, body in http_fallback_items:
            res = self._request(
                method,
                path,
                body=body if method != "GET" else None,
                retry=(method == "GET"),
            )
            results.append(res)
        return {"ok": True, "batched": False, "results": results}

    def get_webview(self, window_id: str | None = None) -> dict[str, Any]:
        if window_id:
            qs = urllib.parse.urlencode({"id": window_id})
            return self._request("GET", f"/webview?{qs}")
        return self._request("GET", "/webview")

    def screenshot(self, out: str | None = None) -> dict[str, Any] | bytes:
        if out:
            return self._request("POST", "/screenshot", {"out": out})
        return self._request("GET", "/screenshot", expect_binary=True)

    def connect(
        self,
        url: str,
        key: str | None = None,
        session_token: str | None = None,
        title: str | None = None,
        wait_ms: int = 1500,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {"url": url, "wait_ms": int(wait_ms)}
        if key:
            payload["key"] = key
        if session_token:
            payload["session_token"] = session_token
        if title:
            payload["title"] = title
        return self._request("POST", "/connect", payload, retry=False)

    def step(self, frames: int = 1, wait_ms: int = 0) -> dict[str, Any]:
        return self._request(
            "POST",
            "/step",
            {"frames": int(frames), "wait_ms": int(wait_ms)},
        )

    def key(
        self,
        action: str,
        key: str,
        *,
        hold_ms: int | None = None,
        shift: bool = False,
        ctrl: bool = False,
        alt: bool = False,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {
            "action": action,
            "key": key,
            "shift": bool(shift),
            "ctrl": bool(ctrl),
            "alt": bool(alt),
        }
        if hold_ms is not None:
            payload["hold_ms"] = int(hold_ms)
        return self._request("POST", "/key", payload, retry=False)

    def key_down(
        self, key: str, *, shift: bool = False, ctrl: bool = False, alt: bool = False
    ) -> dict[str, Any]:
        return self.key("down", key, shift=shift, ctrl=ctrl, alt=alt)

    def key_up(self, key: str) -> dict[str, Any]:
        return self.key("up", key)

    def key_tap(
        self,
        key: str,
        hold_ms: int = 35,
        *,
        shift: bool = False,
        ctrl: bool = False,
        alt: bool = False,
    ) -> dict[str, Any]:
        return self.key("tap", key, hold_ms=hold_ms, shift=shift, ctrl=ctrl, alt=alt)

    def key_hold(
        self,
        key: str,
        hold_ms: int = 150,
        *,
        shift: bool = False,
        ctrl: bool = False,
        alt: bool = False,
    ) -> dict[str, Any]:
        return self.key("hold", key, hold_ms=hold_ms, shift=shift, ctrl=ctrl, alt=alt)

    def mouse(
        self,
        action: str,
        x: float,
        y: float,
        *,
        to_x: float | None = None,
        to_y: float | None = None,
        dx: float | None = None,
        dy: float | None = None,
        button: str | None = None,
        shift: bool = False,
        ctrl: bool = False,
        alt: bool = False,
        mid_screenshot: str | None = None,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {
            "action": action,
            "x": float(x),
            "y": float(y),
            "shift": bool(shift),
            "ctrl": bool(ctrl),
            "alt": bool(alt),
        }
        if to_x is not None:
            payload["to_x"] = float(to_x)
        if to_y is not None:
            payload["to_y"] = float(to_y)
        if dx is not None:
            payload["dx"] = float(dx)
        if dy is not None:
            payload["dy"] = float(dy)
        if button:
            payload["button"] = button
        if mid_screenshot:
            payload["mid_screenshot"] = mid_screenshot
        return self._request("POST", "/mouse", payload, retry=False)

    def click_atom(
        self,
        atom_id: int,
        *,
        button: str | None = None,
        double: bool = False,
        shift: bool = False,
        ctrl: bool = False,
        alt: bool = False,
    ) -> dict[str, Any]:
        """Click atom by exact ``ClickAtomPayload`` schema: ``{"id": <u64>, ...}``."""
        payload: dict[str, Any] = {
            "id": int(atom_id),
            "double": bool(double),
            "shift": bool(shift),
            "ctrl": bool(ctrl),
            "alt": bool(alt),
        }
        if button:
            payload["button"] = button
        return self._request("POST", "/click_atom", payload, retry=False)

    def drag_atom(
        self,
        from_id: int,
        to_id: int,
        *,
        button: str | None = None,
        shift: bool = False,
        ctrl: bool = False,
        alt: bool = False,
        mid_screenshot: str | None = None,
    ) -> dict[str, Any]:
        """Drag atom by exact ``DragAtomPayload`` schema: ``{"from_id": <u64>, "to_id": <u64>, ...}``."""
        payload: dict[str, Any] = {
            "from_id": int(from_id),
            "to_id": int(to_id),
            "shift": bool(shift),
            "ctrl": bool(ctrl),
            "alt": bool(alt),
        }
        if button:
            payload["button"] = button
        if mid_screenshot:
            payload["mid_screenshot"] = mid_screenshot
        return self._request("POST", "/drag_atom", payload, retry=False)

    def command(self, text: str) -> dict[str, Any]:
        """Send BYOND command by exact ``CommandPayload`` schema: ``{"text": "<cmd>"}``."""
        return self._request("POST", "/command", {"text": text}, retry=False)

    def topic(self, href: str) -> dict[str, Any]:
        return self._request("POST", "/topic", {"href": href}, retry=False)

    def tgui_act(
        self,
        window_id: str,
        action: str,
        params: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {
            "window_id": window_id,
            "action": action,
        }
        if params is not None:
            payload["params"] = params
        return self._request("POST", "/tgui_act", payload, retry=False)

    def prompt_reply(
        self,
        value: str | None = None,
        prompt_id: int | None = None,
    ) -> dict[str, Any]:
        payload: dict[str, Any] = {}
        if prompt_id is not None:
            payload["id"] = int(prompt_id)
        if value is not None:
            payload["value"] = str(value)
        return self._request("POST", "/prompt_reply", payload, retry=False)

    def ui(self, action: str, value: Any = None) -> dict[str, Any]:
        payload: dict[str, Any] = {"action": action}
        if value is not None:
            payload["value"] = value
        return self._request("POST", "/ui", payload, retry=False)

    def shutdown(self) -> dict[str, Any]:
        return self._request("POST", "/shutdown", {}, retry=False)


# ── Helpers for synthetic /events fallback ───────────────────────────────────


def _synthesize_state_events(
    prev: dict[str, Any] | None,
    curr: dict[str, Any],
) -> list[dict[str, Any]]:
    events: list[dict[str, Any]] = []
    if prev is None:
        return events

    # Chat delta (handles both `chat_tail` and compact `chat` + `chat_total`)
    new_chat = diff_chat_tail(
        extract_chat_entries(prev),
        extract_chat_entries(curr),
    )
    for entry in new_chat:
        events.append({"type": "chat", "entry": entry})

    # Position delta
    pp = prev.get("player") or {}
    cp = curr.get("player") or {}
    if (pp.get("x"), pp.get("y")) != (cp.get("x"), cp.get("y")):
        events.append(
            {
                "type": "move",
                "from": [pp.get("x", 0), pp.get("y", 0)],
                "to": [cp.get("x", 0), cp.get("y", 0)],
            }
        )

    # New pending prompt
    prev_pid = (prev.get("pending_prompt") or {}).get("id")
    curr_prompt = curr.get("pending_prompt")
    if curr_prompt and curr_prompt.get("id") != prev_pid:
        events.append({"type": "prompt", "prompt": curr_prompt})

    # Newly opened visible webviews / TGUIs
    prev_vis = {
        str(w.get("id"))
        for w in (prev.get("webviews") or [])
        if w.get("visible")
    }
    for w in curr.get("webviews") or []:
        if w.get("visible") and str(w.get("id")) not in prev_vis:
            events.append({"type": "webview_open", "webview": w})

    # Connection drop
    if prev.get("connected") and not curr.get("connected"):
        events.append(
            {
                "type": "disconnect",
                "status": curr.get("connection_status", ""),
            }
        )

    # Performance anomalies
    gpu_ms = float(curr.get("gpu_frame_ms") or 0.0)
    rtt_ms = curr.get("rtt_ms")
    if gpu_ms > 35.0:
        events.append({"type": "perf_spike", "metric": "gpu_ms", "value": gpu_ms})
    if rtt_ms is not None and float(rtt_ms) > 400.0:
        events.append(
            {"type": "perf_spike", "metric": "rtt_ms", "value": float(rtt_ms)}
        )

    return events
