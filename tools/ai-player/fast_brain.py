"""20 Hz Real-Time Locomotion, Reflex Engine, ONNX Cerebellum Hook, and Skill Macros.

Implements System 1 (Brainstem + optional Cerebellum neural policy) on top of
``AgentClient`` (persistent HTTP/1.1 Keep-Alive) and ``WorldMap`` (LRU spatial
memory + A* pathfinder):

- **20 Hz Locomotion (`walk_to`)**: Sustained ``down``/``up`` key holds (with
  automatic fallback to tightly chained 150 ms ``tap``s), dynamic A* replanning,
  automatic closed-door clicking, and perpendicular 60 ms pixel-corner
  micro-nudges with structured QA anomaly logging.
- **< 100 ms Reflex Interrupts (`ReflexMonitor`, `reflex_wait`)**: Checks every
  50 ms tick for new local speech/radio mentions, sudden hazard/damage/space/
  crit chat or vacuum transitions, new ``pending_prompt``, newly opened visible
  TGUIs, unexpected disconnects, and GPU/RTT spikes (``gpu_ms > 35``,
  ``rtt_ms > 400``).
- **High-Level Human Skill Macros**:
  ``skill_join_job``, ``skill_approach_and_click``, ``skill_pull_object_to``,
  ``skill_explore``, ``skill_meet_and_greet``.
- **ONNX Cerebellum Policy Hook**: Optional ``policy_fn(obs_grid, self_vec, goal_vec)``
  plus ``OnnxCerebellumPolicy`` loader (lazy ``onnxruntime`` import).
- **Passive Trajectory Recorder**: Optional ``TrajectoryRecorder`` writing 20 Hz
  ``(obs_grid, self_vec, goal_vec, action, meta)`` ticks to ``.jsonl.gz`` or
  ``.npz`` shards while playing.
"""

from __future__ import annotations

import gzip
import json
import math
import re
import time
import uuid
from pathlib import Path
from typing import Any, Callable

try:
    from .client_conn import AgentApiError, AgentClient, diff_chat_tail, extract_chat_entries
    from .world_map import TileCell, TileKind, WorldMap
except ImportError:
    from client_conn import AgentApiError, AgentClient, diff_chat_tail, extract_chat_entries  # type: ignore[no-redef]
    from world_map import TileCell, TileKind, WorldMap  # type: ignore[no-redef]

# ── Key Schemes & Direction Helpers ──────────────────────────────────────────

KEY_SCHEMES: dict[str, dict[tuple[int, int], str]] = {
    "wasd": {
        (0, 1): "W",
        (0, -1): "S",
        (1, 0): "D",
        (-1, 0): "A",
    },
    "arrows": {
        (0, 1): "North",
        (0, -1): "South",
        (1, 0): "East",
        (-1, 0): "West",
    },
}

POLICY_ACTION_TO_DELTA: dict[int, tuple[int, int] | None] = {
    0: None,      # STOP / NOOP
    1: (0, 1),    # North
    2: (0, -1),   # South
    3: (1, 0),    # East
    4: (-1, 0),   # West
}

STR_ACTION_TO_DELTA: dict[str, tuple[int, int]] = {
    "w": (0, 1),
    "n": (0, 1),
    "north": (0, 1),
    "up": (0, 1),
    "s": (0, -1),
    "south": (0, -1),
    "down": (0, -1),
    "d": (1, 0),
    "e": (1, 0),
    "east": (1, 0),
    "right": (1, 0),
    "a": (-1, 0),
    "west": (-1, 0),
    "left": (-1, 0),
}

# ── Reflex Classification Rules ──────────────────────────────────────────────

_SPEECH_CLASSES = frozenset(
    {
        "say",
        "whisper",
        "radio",
        "security",
        "engineering",
        "medical",
        "science",
        "supply",
        "command",
        "service",
        "common",
        "syndie",
        "centcom",
        "binary",
        "clown",
        "emote",
        "game say",
    }
)

_SPEECH_REGEX = re.compile(
    r"(?:\b(?:says|asks|exclaims|whispers|yells|shouts|mumbles|mutters|hisses|calls)\s*,|"
    r"\[(?:common|medical|security|supply|engineering|science|command|service|ai|binary|syndicate)\]|"
    r"(?:说道|说[:：]|问道|喊道|低声说|耳语))",
    re.IGNORECASE,
)

_ADMIN_PM_CLASSES = frozenset(
    {
        "adminhelp",
        "adminsay",
        "admin_pm",
        "adminpm",
        "ahelp",
    }
)

_ADMIN_PM_KEYWORDS = (
    "adminhelp",
    "adminsay",
    "admin_pm",
    "pm from",
    "admin pm from",
    "管理员私聊",
    "收到来自管理员",
    "来自管理员的私聊",
)

_STOP_PULL_HUD_TOKENS = (
    "stop pulling",
    "stop_pulling",
    "停止拉动",
    "停止拖拽",
    "取消拉动",
    "松开",
)

_HAZARD_CLASSES = frozenset({"danger", "userdanger"})

_HAZARD_KEYWORDS = (
    "critical",
    "in crit",
    "dying",
    "succumb",
    "suffocat",
    "can't breathe",
    "cannot breathe",
    "gasping for air",
    "vacuum",
    "no air",
    "low pressure",
    "high pressure",
    "hull breach",
    "on fire",
    "burning",
    "engulfed in flames",
    "searing pain",
    "agonizing pain",
    "hit you",
    "punches you",
    "kicks you",
    "shoots you",
    "slashes you",
    "stabs you",
    "strikes you",
    "stunned",
    "knocked down",
    "knocked out",
    "unconscious",
    "asphyx",
    "electrocute",
    "electrocuted",
    "shocked by",
    "radiation",
    "plasma fire",
    "explosion",
    "red alert",
    "delta alert",
    "emergency shuttle",
    "evacuate",
    "spaced",
    "falling into",
    "chasm",
    "lava",
    # Chinese hazard/damage/crit terms
    "濒死",
    "重伤",
    "窒息",
    "无法呼吸",
    "真空",
    "失压",
    "起火",
    "燃烧",
    "剧痛",
    "击中了你",
    "攻击了你",
    "倒地",
    "昏迷",
    "触电",
    "辐射",
    "爆炸",
    "红色警报",
    "撤离",
)

_DOOR_DENIED_KEYWORDS = (
    "access denied",
    "bolted",
    "won't budge",
    "does not budge",
    "welded shut",
    "no power",
    "locked",
    "权限不足",
    "无权",
    "锁死",
    "焊死",
    "门栓",
    "没电",
)

_IGNORED_TGUI_IDS = frozenset(
    {
        "tgui_say",
        "tooltip",
        "Tooltip",
        "statbrowser",
        "browseroutput",
        "asset_cache_browser",
    }
)


def _open_visible_tguis(state: dict[str, Any]) -> list[dict[str, Any]]:
    out: list[dict[str, Any]] = []
    for wv in state.get("webviews") or []:
        wid = str(wv.get("id") or "")
        if not wv.get("visible") or wid in _IGNORED_TGUI_IDS:
            continue
        if wv.get("is_tgui") or wv.get("tgui_interface"):
            out.append(
                {
                    "id": wid,
                    "title": wv.get("tgui_title") or wv.get("title") or "",
                    "interface": wv.get("tgui_interface") or "",
                }
            )
    return out


class ReflexMonitor:
    """Sub-100 ms reflex detector evaluated on every 20 Hz perception tick."""

    def __init__(
        self,
        *,
        self_name: str | None = None,
        gpu_spike_ms: float = 35.0,
        rtt_spike_ms: float = 400.0,
    ) -> None:
        self.self_name = self_name
        self.gpu_spike_ms = float(gpu_spike_ms)
        self.rtt_spike_ms = float(rtt_spike_ms)

        self._last_chat_tail: list[dict[str, Any]] = []
        self._last_chat_total: int | None = None
        self._known_visible_tguis: set[str] = set()
        self._last_prompt_id: int | None = None
        self._was_connected: bool = False
        self._was_in_vacuum: bool = False
        self._initialized: bool = False

    def sync_baseline(self, state: dict[str, Any]) -> None:
        """Establish baseline state so pre-existing chat/TGUIs do not false-fire."""
        self._last_chat_tail = list(extract_chat_entries(state))
        self._last_chat_total = (
            int(state["chat_total"]) if state.get("chat_total") is not None else None
        )
        self._known_visible_tguis = {w["id"] for w in _open_visible_tguis(state)}
        prompt = state.get("pending_prompt")
        self._last_prompt_id = int(prompt["id"]) if isinstance(prompt, dict) and "id" in prompt else None
        self._was_connected = bool(state.get("connected", False))
        audio = state.get("audio") or {}
        occ = audio.get("occlusion_summary") or {}
        self._was_in_vacuum = bool(occ.get("listener_in_vacuum", False))
        self._initialized = True

    def check(
        self,
        state: dict[str, Any],
        *,
        interrupt_on_speech: bool = True,
        interrupt_on_perf: bool = True,
    ) -> tuple[list[dict[str, Any]], list[dict[str, Any]], list[dict[str, Any]]]:
        """Inspect ``state`` and return ``(reflex_events, new_chat, perf_anomalies)``."""
        if not self._initialized:
            self.sync_baseline(state)
            return [], [], []

        events: list[dict[str, Any]] = []
        perf_anomalies: list[dict[str, Any]] = []
        player = state.get("player") or {}
        pos = [int(player.get("x", 0)), int(player.get("y", 0))]
        now_ts = time.time()

        # 1. Unexpected disconnect
        connected = bool(state.get("connected", True))
        if self._was_connected and not connected:
            events.append(
                {
                    "kind": "disconnect",
                    "priority": 100,
                    "detail": str(state.get("connection_status") or "disconnected"),
                }
            )
        self._was_connected = connected

        # 2. Vacuum audio transition (sudden depressurization / spaced)
        occ = (state.get("audio") or {}).get("occlusion_summary") or {}
        in_vacuum = bool(occ.get("listener_in_vacuum", False))
        if in_vacuum and not self._was_in_vacuum:
            events.append(
                {
                    "kind": "hazard",
                    "priority": 96,
                    "detail": "listener entered vacuum",
                }
            )
        self._was_in_vacuum = in_vacuum

        # 3. New chat delta -> hazard/damage/crit & local speech/radio mention
        # Supports both full `/state` (`chat_tail`) and compact `/state?compact=1` (`chat` + `chat_total`).
        curr_chat = list(extract_chat_entries(state))
        curr_total = int(state["chat_total"]) if state.get("chat_total") is not None else None
        if curr_total is not None and self._last_chat_total is not None:
            if curr_total <= self._last_chat_total:
                new_chat = []
            elif curr_chat and "index" in curr_chat[-1]:
                new_chat = [e for e in curr_chat if int(e.get("index", -1)) >= self._last_chat_total]
            else:
                new_chat = diff_chat_tail(self._last_chat_tail, curr_chat)
        else:
            new_chat = diff_chat_tail(self._last_chat_tail, curr_chat)

        if curr_chat or "chat_tail" in state:
            self._last_chat_tail = curr_chat
        if curr_total is not None:
            self._last_chat_total = curr_total

        for entry in new_chat:
            plain = str(entry.get("plain") or "").strip()
            plain_l = plain.lower()
            classes = [str(c).lower() for c in (entry.get("classes") or [])]
            class_set = set(classes)

            is_admin_pm = (
                bool(class_set & _ADMIN_PM_CLASSES)
                or any(tok in c for c in classes for tok in ("adminhelp", "adminsay", "admin_pm"))
                or any(kw in plain_l for kw in _ADMIN_PM_KEYWORDS)
            )
            if is_admin_pm:
                events.append(
                    {
                        "kind": "admin_pm",
                        "priority": 98,
                        "detail": plain,
                        "classes": classes,
                    }
                )
                continue

            is_hazard = bool(class_set & _HAZARD_CLASSES) or any(
                kw in plain_l for kw in _HAZARD_KEYWORDS
            )
            if is_hazard:
                events.append(
                    {
                        "kind": "hazard",
                        "priority": 95,
                        "detail": plain,
                        "classes": classes,
                    }
                )
                continue

            if interrupt_on_speech and plain:
                # Avoid interrupting on our own direct say echo
                is_self_echo = False
                if self.self_name:
                    sn = self.self_name.lower()
                    if plain_l.startswith(f"{sn} says,") or plain_l.startswith(f"{sn} asks,"):
                        is_self_echo = True
                if plain_l.startswith("you say,") or plain_l.startswith("you whisper,"):
                    is_self_echo = True

                if not is_self_echo:
                    mentioned = bool(self.self_name and self.self_name.lower() in plain_l)
                    is_speech = (
                        bool(class_set & _SPEECH_CLASSES)
                        or bool(_SPEECH_REGEX.search(plain))
                        or mentioned
                    )
                    if is_speech:
                        events.append(
                            {
                                "kind": "speech",
                                "priority": 80,
                                "detail": plain,
                                "mentioned": mentioned,
                                "classes": classes,
                            }
                        )

        # 4. New pending_prompt
        prompt = state.get("pending_prompt")
        if isinstance(prompt, dict) and prompt.get("id") is not None:
            pid = int(prompt["id"])
            if pid != self._last_prompt_id:
                self._last_prompt_id = pid
                events.append(
                    {
                        "kind": "pending_prompt",
                        "priority": 90,
                        "detail": str(prompt.get("title") or prompt.get("message") or "prompt"),
                        "prompt": prompt,
                    }
                )
        else:
            self._last_prompt_id = None

        # 5. Newly opened visible TGUI
        curr_tguis = _open_visible_tguis(state)
        curr_ids = {w["id"] for w in curr_tguis}
        for w in curr_tguis:
            if w["id"] not in self._known_visible_tguis:
                events.append(
                    {
                        "kind": "tgui_open",
                        "priority": 85,
                        "detail": f"{w['interface'] or w['title'] or w['id']}",
                        "webview": w,
                    }
                )
        self._known_visible_tguis = curr_ids

        # 6. GPU / RTT spike detection
        gpu_ms = float(state.get("gpu_frame_ms") or 0.0)
        rtt_raw = state.get("rtt_ms")
        rtt_ms = float(rtt_raw) if rtt_raw is not None else None

        if gpu_ms > self.gpu_spike_ms:
            anom = {
                "type": "perf_spike",
                "metric": "gpu_ms",
                "value": round(gpu_ms, 2),
                "threshold": self.gpu_spike_ms,
                "pos": pos,
                "ts": now_ts,
            }
            perf_anomalies.append(anom)
            if interrupt_on_perf:
                events.append(
                    {
                        "kind": "gpu_spike",
                        "priority": 70,
                        "detail": f"gpu_frame_ms={gpu_ms:.1f} > {self.gpu_spike_ms:.1f}",
                        "value": gpu_ms,
                    }
                )

        if rtt_ms is not None and rtt_ms > self.rtt_spike_ms:
            anom = {
                "type": "perf_spike",
                "metric": "rtt_ms",
                "value": round(rtt_ms, 2),
                "threshold": self.rtt_spike_ms,
                "pos": pos,
                "ts": now_ts,
            }
            perf_anomalies.append(anom)
            if interrupt_on_perf:
                events.append(
                    {
                        "kind": "rtt_spike",
                        "priority": 70,
                        "detail": f"rtt_ms={rtt_ms:.1f} > {self.rtt_spike_ms:.1f}",
                        "value": rtt_ms,
                    }
                )

        events.sort(key=lambda e: int(e.get("priority", 0)), reverse=True)
        return events, new_chat, perf_anomalies


# ── Optional ONNX Cerebellum Policy Hook ─────────────────────────────────────

PolicyFn = Callable[[list[list[int]], list[float], list[float]], Any]


class OnnxCerebellumPolicy:
    """Optional ONNX Runtime wrapper for a Colab-trained 20 Hz Cerebellum model.

    Lazily imports ``onnxruntime`` and ``numpy`` only when instantiated so the
    rest of ``tools/ai-player/`` remains 100% Python-stdlib-only.

    Expected callable interface::

        action = policy(obs_grid, self_vec, goal_vec)

    Supports ONNX graphs taking either three named inputs
    (``obs_grid``, ``self_vec``, ``goal_vec``) or a single flattened input
    tensor. Returns discrete argmax action id ``0..6``.
    """

    def __init__(self, model_path: str | Path, num_threads: int = 1) -> None:
        try:
            import numpy as np  # type: ignore[import-not-found]
            import onnxruntime as ort  # type: ignore[import-not-found]
        except ImportError as exc:
            raise RuntimeError(
                "OnnxCerebellumPolicy requires optional 'onnxruntime' and 'numpy' packages. "
                "Install them or pass a pure-Python policy_fn callable instead."
            ) from exc

        self._np = np
        self.model_path = str(model_path)
        opts = ort.SessionOptions()
        opts.intra_op_num_threads = max(1, int(num_threads))
        opts.inter_op_num_threads = 1
        self._session = ort.InferenceSession(
            self.model_path,
            sess_options=opts,
            providers=["CPUExecutionProvider"],
        )
        self._input_names = [inp.name for inp in self._session.get_inputs()]

    def __call__(
        self,
        obs_grid: list[list[int]],
        self_vec: list[float],
        goal_vec: list[float],
    ) -> int:
        np = self._np
        grid_arr = np.asarray(obs_grid, dtype=np.float32)[None, :, :]
        self_arr = np.asarray(self_vec, dtype=np.float32)[None, :]
        goal_arr = np.asarray(goal_vec, dtype=np.float32)[None, :]

        if len(self._input_names) >= 3:
            feeds = {
                self._input_names[0]: grid_arr,
                self._input_names[1]: self_arr,
                self._input_names[2]: goal_arr,
            }
        elif len(self._input_names) == 1:
            flat = np.concatenate(
                [grid_arr.reshape(1, -1), self_arr, goal_arr], axis=1
            )
            feeds = {self._input_names[0]: flat}
        else:
            feeds = {
                self._input_names[0]: grid_arr,
                self._input_names[1]: np.concatenate([self_arr, goal_arr], axis=1),
            }

        outputs = self._session.run(None, feeds)
        logits = np.asarray(outputs[0]).reshape(-1)
        return int(np.argmax(logits))


# ── Passive 20 Hz Trajectory Recorder ────────────────────────────────────────


class TrajectoryRecorder:
    """Passively records 20 Hz ``(obs_grid, self_vec, goal_vec, action, meta)`` shards.

    Writes compressed ``.jsonl.gz`` shards by default (zero external deps), or
    ``.npz`` shards when ``fmt="npz"`` and ``numpy`` is installed.
    """

    def __init__(
        self,
        record_dir: str | Path,
        *,
        shard_size: int = 2000,
        fmt: str = "jsonl.gz",
        session_id: str | None = None,
    ) -> None:
        self.record_dir = Path(record_dir)
        self.record_dir.mkdir(parents=True, exist_ok=True)
        self.shard_size = max(1, int(shard_size))
        self.fmt = fmt.lower().lstrip(".")
        self.session_id = session_id or f"{int(time.time())}_{uuid.uuid4().hex[:6]}"

        self._buffer: list[dict[str, Any]] = []
        self._shard_idx: int = 0
        self.total_recorded: int = 0
        self.written_files: list[str] = []

    def record(
        self,
        obs_grid: list[list[int]],
        self_vec: list[float],
        goal_vec: list[float],
        action: Any,
        meta: dict[str, Any] | None = None,
    ) -> None:
        self._buffer.append(
            {
                "ts": time.time(),
                "tick": self.total_recorded,
                "obs_grid": obs_grid,
                "self_vec": self_vec,
                "goal_vec": goal_vec,
                "action": action,
                "meta": meta or {},
            }
        )
        self.total_recorded += 1
        if len(self._buffer) >= self.shard_size:
            self.flush()

    def flush(self) -> Path | None:
        if not self._buffer:
            return None

        batch = self._buffer
        self._buffer = []
        self._shard_idx += 1

        if self.fmt == "npz":
            try:
                import numpy as np  # type: ignore[import-not-found]

                out_path = self.record_dir / f"traj_{self.session_id}_{self._shard_idx:04d}.npz"
                np.savez_compressed(
                    out_path,
                    obs_grid=np.asarray([r["obs_grid"] for r in batch], dtype=np.int16),
                    self_vec=np.asarray([r["self_vec"] for r in batch], dtype=np.float32),
                    goal_vec=np.asarray([r["goal_vec"] for r in batch], dtype=np.float32),
                    action=np.asarray([str(r["action"]) for r in batch]),
                    meta_json=np.asarray([json.dumps(r["meta"], separators=(",", ":")) for r in batch]),
                )
                self.written_files.append(str(out_path))
                return out_path
            except ImportError:
                # Transparent fallback to stdlib .jsonl.gz if numpy is absent
                pass

        out_path = self.record_dir / f"traj_{self.session_id}_{self._shard_idx:04d}.jsonl.gz"
        with gzip.open(out_path, "wt", encoding="utf-8") as fh:
            for row in batch:
                fh.write(json.dumps(row, ensure_ascii=False, separators=(",", ":")) + "\n")
        self.written_files.append(str(out_path))
        return out_path

    def close(self) -> None:
        self.flush()

    def __enter__(self) -> "TrajectoryRecorder":
        return self

    def __exit__(self, exc_type: Any, exc: Any, tb: Any) -> None:
        self.close()


# ── FastBrain (20 Hz Locomotion, Reflexes & Skill Macros) ────────────────────


class FastBrain:
    """20 Hz System-1 Locomotion, Reflex Engine, and SS13 Human Skill Runtime."""

    def __init__(
        self,
        client: AgentClient,
        world_map: WorldMap | None = None,
        *,
        tick_hz: float = 20.0,
        key_scheme: str = "wasd",
        move_mode: str = "hold_keys",
        policy_fn: PolicyFn | None = None,
        recorder: TrajectoryRecorder | None = None,
        record_dir: str | Path | None = None,
        self_name: str | None = None,
        snag_threshold_s: float = 0.45,
        nudge_ms: int = 60,
        max_snag_nudges: int = 2,
        tap_chain_ms: int = 150,
        gpu_spike_ms: float = 35.0,
        rtt_spike_ms: float = 400.0,
        interrupt_on_perf_spike: bool = True,
    ) -> None:
        self.client = client
        self.world_map = world_map if world_map is not None else WorldMap()
        self.tick_hz = max(1.0, float(tick_hz))
        self.tick_period = 1.0 / self.tick_hz
        self.key_scheme = key_scheme if key_scheme in KEY_SCHEMES else "wasd"
        self.move_mode = move_mode  # "hold_keys" | "tap_chain"
        self.policy_fn = policy_fn
        self.recorder = recorder or (TrajectoryRecorder(record_dir) if record_dir else None)

        self.snag_threshold_s = float(snag_threshold_s)
        self.nudge_ms = int(nudge_ms)
        self.max_snag_nudges = int(max_snag_nudges)
        self.tap_chain_ms = int(tap_chain_ms)
        self.interrupt_on_perf_spike = bool(interrupt_on_perf_spike)

        self.reflex = ReflexMonitor(
            self_name=self_name,
            gpu_spike_ms=gpu_spike_ms,
            rtt_spike_ms=rtt_spike_ms,
        )
        self.anomalies: list[dict[str, Any]] = []
        self._last_state: dict[str, Any] = {}

    def _dir_to_key(self, dx: int, dy: int) -> str | None:
        return KEY_SCHEMES[self.key_scheme].get((dx, dy))

    def _key_to_dir(self, key: str | None) -> tuple[int, int] | None:
        if not key:
            return None
        return STR_ACTION_TO_DELTA.get(key.lower())

    def refresh_state(self, compact: bool = True) -> dict[str, Any]:
        """Fetch state, update spatial memory, and return the snapshot."""
        state = self.client.get_state(compact=compact)
        self._last_state = state
        self._last_map_update = self.world_map.update_from_state(state)
        return state

    def _switch_held_key(self, current_key: str | None, desired_key: str | None) -> str | None:
        """Transition sustained key hold cleanly (uses ``/batch`` when available)."""
        if current_key == desired_key:
            return current_key

        try:
            if current_key is not None and desired_key is not None:
                self.client.batch(
                    [
                        {"type": "key", "action": "up", "key": current_key},
                        {"type": "key", "action": "down", "key": desired_key},
                    ]
                )
            elif current_key is not None:
                self.client.key_up(current_key)
            elif desired_key is not None:
                self.client.key_down(desired_key)
            return desired_key
        except AgentApiError as exc:
            # Older/custom harness that does not support sustained `down`/`up`:
            # degrade gracefully to tightly chained 150ms taps.
            if exc.status in (400, 405, 501):
                self.move_mode = "tap_chain"
                if desired_key is not None:
                    self.client.key_tap(desired_key, hold_ms=self.tap_chain_ms)
                return None
            raise

    def _release_key_safe(self, held_key: str | None) -> None:
        if held_key is not None:
            try:
                self.client.key_up(held_key)
            except (AgentApiError, OSError):
                pass

    def _pick_perpendicular_nudge(
        self,
        px: int,
        py: int,
        dx: int,
        dy: int,
        attempt: int,
    ) -> tuple[str, tuple[int, int]]:
        """Choose the best perpendicular micro-nudge direction to clear a doorway snag."""
        if dx != 0:
            candidates = [(0, 1), (0, -1)]
        else:
            candidates = [(1, 0), (-1, 0)]

        # Prefer walkable perpendicular side on attempt 0; flip on retry.
        scored: list[tuple[int, tuple[int, int]]] = []
        for idx, (cdx, cdy) in enumerate(candidates):
            cost = self.world_map.step_cost(px + cdx, py + cdy, allow_doors=True)
            walkable_rank = 0 if cost is not None else 1
            scored.append((walkable_rank * 10 + ((idx + attempt) % 2), (cdx, cdy)))
        scored.sort(key=lambda item: item[0])
        chosen_delta = scored[0][1]
        chosen_key = self._dir_to_key(*chosen_delta) or "W"
        return chosen_key, chosen_delta

    def _build_policy_inputs(
        self,
        px: int,
        py: int,
        target_x: int,
        target_y: int,
        prev_pos: tuple[int, int],
        stuck_ticks: int,
        state: dict[str, Any],
        next_wp: tuple[int, int] | None,
    ) -> tuple[list[list[int]], list[float], list[float]]:
        obs_grid = self.world_map.extract_local_grid(px, py, radius=7)
        vx = float(px - prev_pos[0])
        vy = float(py - prev_pos[1])
        gpu_ms = float(state.get("gpu_frame_ms") or 0.0)
        rtt_ms = float(state.get("rtt_ms") or 0.0)
        self_vec = [
            float(px),
            float(py),
            vx,
            vy,
            min(float(stuck_ticks) / 20.0, 2.0),
            min(gpu_ms / 50.0, 4.0),
            min(rtt_ms / 500.0, 4.0),
        ]
        gdx = float(target_x - px)
        gdy = float(target_y - py)
        gdist = math.hypot(gdx, gdy)
        wdx = float(next_wp[0] - px) if next_wp else 0.0
        wdy = float(next_wp[1] - py) if next_wp else 0.0
        goal_vec = [gdx, gdy, gdist, wdx, wdy]
        return obs_grid, self_vec, goal_vec

    def _parse_policy_action(
        self, raw_action: Any
    ) -> tuple[tuple[int, int] | None, str]:
        """Parse output of ``policy_fn`` into ``(delta_or_none, mode_tag)``."""
        if raw_action is None:
            return None, "astar"
        if isinstance(raw_action, int):
            if raw_action == 6:
                return None, "astar"
            if raw_action == 5:
                return None, "interact_door"
            if raw_action == 0:
                return None, "stop"
            return POLICY_ACTION_TO_DELTA.get(raw_action), "move"
        if isinstance(raw_action, str):
            low = raw_action.strip().lower()
            if low in ("astar", "fallback", "auto"):
                return None, "astar"
            if low in ("stop", "noop", "wait"):
                return None, "stop"
            if low in ("interact", "door", "open"):
                return None, "interact_door"
            if low in STR_ACTION_TO_DELTA:
                return STR_ACTION_TO_DELTA[low], "move"
            return None, "astar"
        if isinstance(raw_action, dict):
            mv = raw_action.get("move")
            if isinstance(mv, str) and mv.lower() in STR_ACTION_TO_DELTA:
                return STR_ACTION_TO_DELTA[mv.lower()], "move"
            if raw_action.get("interact_door"):
                return None, "interact_door"
            if raw_action.get("stop"):
                return None, "stop"
        return None, "astar"

    def _plan_path(
        self,
        start: tuple[int, int],
        goal: tuple[int, int],
        *,
        allow_doors: bool,
        reach_adjacent: bool,
    ) -> list[tuple[int, int]] | None:
        # First prefer completely known walkable route; if goal lies across
        # unexplored space, allow A* to traverse UNKNOWN tiles conservatively.
        path = self.world_map.find_path(
            start,
            goal,
            allow_doors=allow_doors,
            allow_unknown=False,
            avoid_mobs=True,
            reach_adjacent=reach_adjacent,
        )
        if path is not None:
            return path
        return self.world_map.find_path(
            start,
            goal,
            allow_doors=allow_doors,
            allow_unknown=True,
            avoid_mobs=True,
            reach_adjacent=reach_adjacent,
        )

    # ── Core 20 Hz Real-Time Locomotion Loop ─────────────────────────────────

    def walk_to(
        self,
        target_x: int,
        target_y: int,
        *,
        max_seconds: float = 20.0,
        allow_doors: bool = True,
        reach_adjacent: bool = False,
        stop_on_reflex: bool = True,
        interrupt_on_speech: bool = True,
        use_policy: bool = True,
        sync_reflex_baseline: bool = True,
        on_tick: Callable[[dict[str, Any]], str | None] | None = None,
    ) -> dict[str, Any]:
        """Navigate smoothly to ``(target_x, target_y)`` at 20 Hz with reflexes.

        Returns immediately on arrival, reflex interrupt (< 100 ms), dynamic
        block with no alternate route, or timeout.
        """
        target = (int(target_x), int(target_y))
        t_start = time.monotonic()
        deadline = t_start + max(0.05, float(max_seconds))

        state = self.refresh_state(compact=True)
        if sync_reflex_baseline:
            self.reflex.sync_baseline(state)

        player = state.get("player") or {}
        px, py = int(player.get("x", 0)), int(player.get("y", 0))
        prev_pos = (px, py)
        pos_changed_at = t_start
        stuck_ticks = 0
        steps_taken = 0
        snag_attempts = 0
        replan_count = 0

        local_anomalies: list[dict[str, Any]] = []
        accumulated_chat: list[dict[str, Any]] = []
        door_click_counts: dict[tuple[int, int], int] = {}
        door_last_click_at: dict[tuple[int, int], float] = {}
        last_clicked_door: tuple[int, int] | None = None

        def _reached(cx: int, cy: int) -> bool:
            if reach_adjacent:
                return max(abs(cx - target[0]), abs(cy - target[1])) <= 1
            return cx == target[0] and cy == target[1]

        def _make_result(
            status: str,
            reason: str,
            cur_state: dict[str, Any],
            reflex_events: list[dict[str, Any]] | None = None,
        ) -> dict[str, Any]:
            cp = cur_state.get("player") or {}
            return {
                "status": status,
                "reason": reason,
                "pos": [int(cp.get("x", px)), int(cp.get("y", py))],
                "target": [target[0], target[1]],
                "steps": steps_taken,
                "replans": replan_count,
                "elapsed_s": round(time.monotonic() - t_start, 3),
                "anomalies": local_anomalies,
                "new_chat": [str(e.get("plain", "")) for e in accumulated_chat],
                "open_tguis": _open_visible_tguis(cur_state),
                "pending_prompt": cur_state.get("pending_prompt"),
                "reflex_events": reflex_events or [],
            }

        if _reached(px, py):
            return _make_result("arrived", "already_at_target", state)

        path = self._plan_path(
            (px, py),
            target,
            allow_doors=allow_doors,
            reach_adjacent=reach_adjacent,
        )
        if path is None:
            return _make_result("blocked", "no_path", state)

        held_key: str | None = None
        last_tap_at: float = 0.0

        try:
            while time.monotonic() < deadline:
                tick_t0 = time.monotonic()
                state = self.refresh_state(compact=True)
                if getattr(self, "_last_map_update", {}).get("zone_changed"):
                    path = None
                    door_click_counts.clear()
                    door_last_click_at.clear()
                    last_clicked_door = None
                player = state.get("player") or {}
                px, py = int(player.get("x", 0)), int(player.get("y", 0))

                # 1. Reflex check (< 100 ms detection every 50 ms tick!)
                reflex_events, new_chat, perf_anoms = self.reflex.check(
                    state,
                    interrupt_on_speech=interrupt_on_speech,
                    interrupt_on_perf=self.interrupt_on_perf_spike,
                )
                if new_chat:
                    accumulated_chat.extend(new_chat)
                    # Check if a recently clicked door rejected us via chat
                    if last_clicked_door is not None:
                        for entry in new_chat:
                            pl = str(entry.get("plain") or "").lower()
                            if any(tok in pl for tok in _DOOR_DENIED_KEYWORDS):
                                self.world_map.mark_door_locked(*last_clicked_door)
                                door_anom = {
                                    "type": "door_access_denied",
                                    "door_pos": [last_clicked_door[0], last_clicked_door[1]],
                                    "message": str(entry.get("plain") or ""),
                                    "ts": time.time(),
                                }
                                local_anomalies.append(door_anom)
                                self.anomalies.append(door_anom)
                                path = None
                                last_clicked_door = None
                                break
                if perf_anoms:
                    local_anomalies.extend(perf_anoms)
                    self.anomalies.extend(perf_anoms)

                if reflex_events and stop_on_reflex:
                    self._release_key_safe(held_key)
                    held_key = None
                    return _make_result(
                        "interrupted",
                        str(reflex_events[0]["kind"]),
                        state,
                        reflex_events=reflex_events,
                    )

                # Optional caller hook (e.g., target mob spotted or pulled crate check)
                if on_tick is not None:
                    hook_stop = on_tick(state)
                    if hook_stop:
                        self._release_key_safe(held_key)
                        held_key = None
                        return _make_result("interrupted", hook_stop, state)

                # 2. Movement progress tracking
                if (px, py) != prev_pos:
                    steps_taken += abs(px - prev_pos[0]) + abs(py - prev_pos[1])
                    prev_pos = (px, py)
                    pos_changed_at = tick_t0
                    stuck_ticks = 0
                    snag_attempts = 0
                else:
                    stuck_ticks += 1

                # 3. Arrival check
                if _reached(px, py):
                    self._release_key_safe(held_key)
                    held_key = None
                    return _make_result("arrived", "reached_target", state)

                # 4. Path synchronization & dynamic replanning
                if path is not None:
                    while path and path[0] == (px, py):
                        path.pop(0)
                    # Check if we jumped ahead onto a later waypoint
                    if path and (px, py) in path:
                        idx = path.index((px, py))
                        path = path[idx + 1 :]
                    # If player drifted away from next waypoint or next waypoint became impassable -> replan
                    if not path:
                        path = self._plan_path(
                            (px, py), target, allow_doors=allow_doors, reach_adjacent=reach_adjacent
                        )
                        replan_count += 1
                    else:
                        nx, ny = path[0]
                        if abs(nx - px) + abs(ny - py) != 1:
                            path = self._plan_path(
                                (px, py), target, allow_doors=allow_doors, reach_adjacent=reach_adjacent
                            )
                            replan_count += 1
                        else:
                            nxt_cost = self.world_map.step_cost(
                                nx, ny, allow_doors=allow_doors, allow_unknown=True
                            )
                            if nxt_cost is None:
                                path = self._plan_path(
                                    (px, py), target, allow_doors=allow_doors, reach_adjacent=reach_adjacent
                                )
                                replan_count += 1
                else:
                    path = self._plan_path(
                        (px, py), target, allow_doors=allow_doors, reach_adjacent=reach_adjacent
                    )
                    replan_count += 1

                if path is None:
                    self._release_key_safe(held_key)
                    held_key = None
                    return _make_result("blocked", "no_path", state)
                if not path:
                    self._release_key_safe(held_key)
                    held_key = None
                    return _make_result("arrived", "reached_target", state)

                next_tile = path[0]
                nx, ny = next_tile
                desired_delta = (nx - px, ny - py)
                desired_key = self._dir_to_key(*desired_delta)
                action_label = desired_key or "STOP"
                policy_meta: dict[str, Any] = {}

                # Build policy/recorder inputs when needed
                need_obs = (use_policy and self.policy_fn is not None) or (self.recorder is not None)
                obs_grid: list[list[int]] = []
                self_vec: list[float] = []
                goal_vec: list[float] = []
                if need_obs:
                    obs_grid, self_vec, goal_vec = self._build_policy_inputs(
                        px, py, target[0], target[1], prev_pos, stuck_ticks, state, next_tile
                    )

                # 5. Optional ONNX Cerebellum Policy override (with safety shield!)
                policy_interact_door = False
                if use_policy and self.policy_fn is not None:
                    raw_act = self.policy_fn(obs_grid, self_vec, goal_vec)
                    p_delta, p_mode = self._parse_policy_action(raw_act)
                    policy_meta["policy_raw"] = raw_act
                    if p_mode == "move" and p_delta is not None:
                        cand_x, cand_y = px + p_delta[0], py + p_delta[1]
                        cand_kind = self.world_map.get_kind(cand_x, cand_y)
                        if cand_kind in (TileKind.HAZARD, TileKind.WALL):
                            policy_meta["shield_override"] = True
                        else:
                            desired_delta = p_delta
                            nx, ny = cand_x, cand_y
                            next_tile = (nx, ny)
                            desired_key = self._dir_to_key(*desired_delta)
                            action_label = f"POLICY_{desired_key}"
                    elif p_mode == "interact_door":
                        policy_interact_door = True
                    elif p_mode == "stop":
                        desired_key = None
                        action_label = "POLICY_STOP"

                # 6. Auto-click closed doors on next_tile
                cell = self.world_map.get_tile(nx, ny)
                waiting_for_door = False
                if (
                    allow_doors
                    and cell is not None
                    and cell.kind == TileKind.DOOR
                    and not cell.door_open
                    and cell.door_atom_id is not None
                    and (policy_interact_door or max(abs(nx - px), abs(ny - py)) <= 1)
                ):
                    attempts = door_click_counts.get(next_tile, 0)
                    last_click = door_last_click_at.get(next_tile, 0.0)
                    if attempts >= 2:
                        if (tick_t0 - last_click) >= 0.45:
                            # Door did not open after 2 clicks -> bolted/locked!
                            self.world_map.mark_door_locked(nx, ny)
                            anom = {
                                "type": "door_unopenable",
                                "door_pos": [nx, ny],
                                "door_id": cell.door_atom_id,
                                "door_name": cell.door_name,
                                "ts": time.time(),
                            }
                            local_anomalies.append(anom)
                            self.anomalies.append(anom)
                            path = None
                            last_clicked_door = None
                            waiting_for_door = True
                        else:
                            waiting_for_door = True
                    elif (tick_t0 - last_click) >= 0.35:
                        held_key = self._switch_held_key(held_key, None)
                        click_res: dict[str, Any] | None = None
                        try:
                            click_res = self.client.click_atom(cell.door_atom_id)
                        except AgentApiError:
                            pass
                        if isinstance(click_res, dict) and click_res.get("occluded_by_ui"):
                            occ_anom = {
                                "type": "ui_occluded_click",
                                "door_pos": [nx, ny],
                                "door_id": cell.door_atom_id,
                                "visible_windows": list(click_res.get("visible_windows") or []),
                                "ts": time.time(),
                            }
                            local_anomalies.append(occ_anom)
                            self.anomalies.append(occ_anom)
                        door_click_counts[next_tile] = attempts + 1
                        door_last_click_at[next_tile] = tick_t0
                        last_clicked_door = next_tile
                        pos_changed_at = tick_t0
                        action_label = "CLICK_DOOR"
                        waiting_for_door = True
                    else:
                        waiting_for_door = True

                # 7. Stuck / pixel-corner snag detection & micro-nudge recovery
                if not waiting_for_door and desired_key is not None:
                    stuck_elapsed = tick_t0 - pos_changed_at
                    if stuck_elapsed >= self.snag_threshold_s:
                        # Re-check whether a door appeared at next_tile
                        if (
                            allow_doors
                            and cell is not None
                            and cell.kind == TileKind.DOOR
                            and cell.door_atom_id is not None
                            and door_click_counts.get(next_tile, 0) < 2
                        ):
                            held_key = self._switch_held_key(held_key, None)
                            try:
                                self.client.click_atom(cell.door_atom_id)
                            except AgentApiError:
                                pass
                            door_click_counts[next_tile] = door_click_counts.get(next_tile, 0) + 1
                            door_last_click_at[next_tile] = tick_t0
                            last_clicked_door = next_tile
                            pos_changed_at = tick_t0
                            action_label = "CLICK_DOOR"
                        elif snag_attempts < self.max_snag_nudges:
                            perp_key, _ = self._pick_perpendicular_nudge(
                                px, py, desired_delta[0], desired_delta[1], snag_attempts
                            )
                            snag_attempts += 1
                            held_key = self._switch_held_key(held_key, None)
                            try:
                                self.client.key_tap(perp_key, hold_ms=self.nudge_ms)
                            except AgentApiError:
                                pass
                            anom = {
                                "type": "pixel_snag",
                                "pos": [px, py],
                                "intended_next": [nx, ny],
                                "direction": desired_key,
                                "nudge_key": perp_key,
                                "nudge_ms": self.nudge_ms,
                                "attempt": snag_attempts,
                                "ts": time.time(),
                            }
                            local_anomalies.append(anom)
                            self.anomalies.append(anom)
                            pos_changed_at = time.monotonic()
                            action_label = f"NUDGE_{perp_key}"
                            # Immediately resume intended direction after nudge
                            if self.move_mode == "hold_keys":
                                held_key = self._switch_held_key(held_key, desired_key)
                            else:
                                self.client.key_tap(desired_key, hold_ms=self.tap_chain_ms)
                                last_tap_at = time.monotonic()
                        else:
                            # Still blocked after micro-nudges -> mark tile blocked & replan
                            self.world_map.mark_temp_blocked(
                                nx, ny, duration_s=10.0, reason="stuck_after_nudge"
                            )
                            anom = {
                                "type": "path_blocked_replan",
                                "pos": [px, py],
                                "blocked_tile": [nx, ny],
                                "direction": desired_key,
                                "ts": time.time(),
                            }
                            local_anomalies.append(anom)
                            self.anomalies.append(anom)
                            held_key = self._switch_held_key(held_key, None)
                            snag_attempts = 0
                            pos_changed_at = time.monotonic()
                            path = None
                            action_label = "REPLAN"
                    else:
                        # Normal smooth 20 Hz movement actuation
                        if self.move_mode == "hold_keys":
                            held_key = self._switch_held_key(held_key, desired_key)
                        else:
                            if tick_t0 - last_tap_at >= (self.tap_chain_ms / 1000.0) * 0.85:
                                self.client.key_tap(desired_key, hold_ms=self.tap_chain_ms)
                                last_tap_at = time.monotonic()
                elif not waiting_for_door and desired_key is None:
                    held_key = self._switch_held_key(held_key, None)

                # 8. Passive 20 Hz trajectory recording
                if self.recorder is not None:
                    self.recorder.record(
                        obs_grid,
                        self_vec,
                        goal_vec,
                        action_label,
                        meta={
                            "pos": [px, py],
                            "target": [target[0], target[1]],
                            "view_rev": player.get("view_rev"),
                            **policy_meta,
                        },
                    )

                # Maintain crisp 20 Hz cadence
                rem = self.tick_period - (time.monotonic() - tick_t0)
                if rem > 0.001:
                    time.sleep(rem)

            return _make_result("timeout", "max_seconds_exceeded", state)
        finally:
            self._release_key_safe(held_key)

    # ── < 100 ms Reflex Wait ─────────────────────────────────────────────────

    def reflex_wait(
        self,
        seconds: float = 10.0,
        *,
        interrupt_on_speech: bool = True,
        interrupt_on_perf: bool | None = None,
    ) -> dict[str, Any]:
        """Wait up to ``seconds`` but wake instantly (< 100 ms) on any reflex event."""
        t0 = time.monotonic()
        deadline = t0 + max(0.05, float(seconds))
        use_perf = self.interrupt_on_perf_spike if interrupt_on_perf is None else interrupt_on_perf

        state = self.refresh_state(compact=True)
        self.reflex.sync_baseline(state)
        local_anomalies: list[dict[str, Any]] = []
        accumulated_chat: list[dict[str, Any]] = []

        while time.monotonic() < deadline:
            tick_t0 = time.monotonic()
            # Use `/events` when natively supported, falling back cleanly to compact `/state`
            if self.client._supports_events is not False:
                ev_resp = self.client.get_events(
                    timeout_ms=min(50, max(10, int((deadline - tick_t0) * 1000))),
                )
                if isinstance(ev_resp.get("state"), dict):
                    state = ev_resp["state"]
                    self.world_map.update_from_state(state)
                elif ev_resp.get("changed") or ev_resp.get("events") or ev_resp.get("chat"):
                    state = self.refresh_state(compact=True)
                else:
                    # Native `/events` returned unchanged after timeout_ms; continue loop
                    continue
            else:
                state = self.refresh_state(compact=True)

            events, new_chat, perf_anoms = self.reflex.check(
                state,
                interrupt_on_speech=interrupt_on_speech,
                interrupt_on_perf=use_perf,
            )
            if new_chat:
                accumulated_chat.extend(new_chat)
            if perf_anoms:
                local_anomalies.extend(perf_anoms)
                self.anomalies.extend(perf_anoms)

            if events:
                cp = state.get("player") or {}
                return {
                    "status": "interrupted",
                    "reason": str(events[0]["kind"]),
                    "elapsed_s": round(time.monotonic() - t0, 3),
                    "pos": [int(cp.get("x", 0)), int(cp.get("y", 0))],
                    "reflex_events": events,
                    "new_chat": [str(e.get("plain", "")) for e in accumulated_chat],
                    "open_tguis": _open_visible_tguis(state),
                    "pending_prompt": state.get("pending_prompt"),
                    "anomalies": local_anomalies,
                }

            rem = self.tick_period - (time.monotonic() - tick_t0)
            if rem > 0.001:
                time.sleep(min(rem, max(0.0, deadline - time.monotonic())))

        cp = state.get("player") or {}
        return {
            "status": "timeout",
            "reason": "wait_elapsed",
            "elapsed_s": round(time.monotonic() - t0, 3),
            "pos": [int(cp.get("x", 0)), int(cp.get("y", 0))],
            "reflex_events": [],
            "new_chat": [str(e.get("plain", "")) for e in accumulated_chat],
            "open_tguis": _open_visible_tguis(state),
            "pending_prompt": state.get("pending_prompt"),
            "anomalies": local_anomalies,
        }

    # ── High-Level Human Skill Macros ────────────────────────────────────────

    def _find_atom_in_state(
        self, state: dict[str, Any], atom_id_or_name: int | str
    ) -> tuple[dict[str, Any] | None, str]:
        """Resolve an atom by int ID or substring name from ``hud_objects`` or ``visible_atoms``."""
        player = state.get("player") or {}
        px, py = int(player.get("x", 0)), int(player.get("y", 0))
        self_mob = player.get("mob_id")

        as_int: int | None = None
        if isinstance(atom_id_or_name, int):
            as_int = atom_id_or_name
        elif isinstance(atom_id_or_name, str) and atom_id_or_name.strip().isdigit():
            as_int = int(atom_id_or_name.strip())

        if as_int is not None:
            for hud in state.get("hud_objects") or []:
                if int(hud.get("id", -1)) == as_int:
                    return hud, "hud"
            for atom in state.get("visible_atoms") or []:
                if int(atom.get("id", -1)) == as_int:
                    return atom, "world"
            return None, ""

        query = str(atom_id_or_name).strip().lower()
        if not query:
            return None, ""

        # Search world atoms first (nearest match), excluding self mob
        world_matches: list[tuple[int, int, dict[str, Any]]] = []
        for atom in state.get("visible_atoms") or []:
            if self_mob is not None and int(atom.get("id", -1)) == int(self_mob):
                continue
            name_l = str(atom.get("name") or "").lower()
            if query in name_l:
                exact_bonus = 0 if name_l == query else 1
                dist = abs(int(atom.get("x", 0)) - px) + abs(int(atom.get("y", 0)) - py)
                world_matches.append((exact_bonus, dist, atom))
        if world_matches:
            world_matches.sort(key=lambda item: (item[0], item[1]))
            return world_matches[0][2], "world"

        for hud in state.get("hud_objects") or []:
            if query in str(hud.get("name") or "").lower():
                return hud, "hud"

        return None, ""

    def skill_approach_and_click(
        self,
        atom_id_or_name: int | str,
        *,
        shift: bool = False,
        alt: bool = False,
        ctrl: bool = False,
        button: str | None = None,
        double: bool = False,
        max_seconds: float = 20.0,
    ) -> dict[str, Any]:
        """Walk adjacent to the target atom and click it cleanly."""
        state = self.refresh_state(compact=False)
        self.reflex.sync_baseline(state)
        target, scope = self._find_atom_in_state(state, atom_id_or_name)
        walk_res: dict[str, Any] | None = None

        # If not currently visible, check remembered spatial landmarks
        if target is None and isinstance(atom_id_or_name, str):
            mem = self.world_map.find_named_location(atom_id_or_name)
            if mem is not None:
                walk_res = self.walk_to(
                    int(mem["x"]),
                    int(mem["y"]),
                    max_seconds=max_seconds,
                    reach_adjacent=True,
                )
                state = self.refresh_state(compact=False)
                target, scope = self._find_atom_in_state(state, atom_id_or_name)

        if target is None:
            return {
                "ok": False,
                "status": "not_found",
                "query": atom_id_or_name,
                "walk_result": walk_res,
                "anomalies": [],
            }

        if scope == "world":
            player = state.get("player") or {}
            px, py = int(player.get("x", 0)), int(player.get("y", 0))
            tx, ty = int(target.get("x", 0)), int(target.get("y", 0))
            if max(abs(tx - px), abs(ty - py)) > 1:
                walk_res = self.walk_to(
                    tx,
                    ty,
                    max_seconds=max_seconds,
                    reach_adjacent=True,
                )
                if walk_res["status"] not in ("arrived",):
                    return {
                        "ok": False,
                        "status": f"approach_{walk_res['status']}",
                        "target": target,
                        "walk_result": walk_res,
                        "anomalies": walk_res.get("anomalies", []),
                    }
                # Re-fetch fresh target ID/position right before clicking
                state = self.refresh_state(compact=False)
                refreshed, _ = self._find_atom_in_state(state, atom_id_or_name)
                if refreshed is not None:
                    target = refreshed

        click_res = self.client.click_atom(
            int(target["id"]),
            button=button,
            double=double,
            shift=shift,
            ctrl=ctrl,
            alt=alt,
        )
        # Step briefly so examine text or TGUI open packet arrives
        try:
            self.client.step(frames=2, wait_ms=80)
        except AgentApiError:
            time.sleep(0.08)

        post_state = self.refresh_state(compact=False)
        _, new_chat, perf_anoms = self.reflex.check(post_state, interrupt_on_perf=False)
        anoms = list((walk_res or {}).get("anomalies") or []) + perf_anoms
        return {
            "ok": True,
            "status": "clicked",
            "scope": scope,
            "target": {
                "id": int(target["id"]),
                "name": str(target.get("name") or ""),
                "x": target.get("x"),
                "y": target.get("y"),
            },
            "walk_result": walk_res,
            "click_result": click_res,
            "new_chat": [str(e.get("plain", "")) for e in new_chat],
            "open_tguis": _open_visible_tguis(post_state),
            "pending_prompt": post_state.get("pending_prompt"),
            "anomalies": anoms,
        }

    def skill_join_job(
        self,
        job_name: str = "Assistant",
        *,
        timeout_s: float = 30.0,
    ) -> dict[str, Any]:
        """Handle lobby ``late_join=1`` link -> ``JobSelection`` TGUI -> spawn modal."""
        t0 = time.monotonic()
        deadline = t0 + max(3.0, float(timeout_s))
        steps_log: list[str] = []
        anomalies: list[dict[str, Any]] = []

        state = self.refresh_state(compact=False)
        self.reflex.sync_baseline(state)
        initial_mob_id = (state.get("player") or {}).get("mob_id")
        initial_pos = (
            int((state.get("player") or {}).get("x", 0)),
            int((state.get("player") or {}).get("y", 0)),
        )
        sent_late_join = False
        sent_job_act = False
        matched_job: str | None = None
        last_act_ts = 0.0
        act_variant_idx = 0
        job_act_variants = ("select_job", "join", "choose_job", "pick_job")
        replied_prompts: set[int] = set()
        accumulated_chat: list[str] = []

        def _is_spawned(st: dict[str, Any]) -> bool:
            pl = st.get("player") or {}
            mob = pl.get("mob_id")
            pos = (int(pl.get("x", 0)), int(pl.get("y", 0)))
            open_tguis = _open_visible_tguis(st)
            job_tgui_open = any(
                any(k in (w["interface"] + " " + w["title"]).lower() for k in ("job", "late", "spawn", "manifest"))
                for w in open_tguis
            )
            has_prompt = st.get("pending_prompt") is not None
            if job_tgui_open or has_prompt:
                return False
            if sent_job_act:
                if mob is not None and mob != initial_mob_id:
                    return True
                if pos != initial_pos and pos != (0, 0):
                    return True
                # Station floor tiles appeared around mob
                floor_count = sum(
                    1
                    for a in (st.get("visible_atoms") or [])
                    if int(a.get("rank", 0)) == 0
                    and any(tok in str(a.get("name") or "").lower() for tok in ("floor", "plating", "carpet", "shuttle", "地板"))
                )
                if floor_count >= 5 and mob is not None:
                    return True
            return False

        def _find_late_join_href(st: dict[str, Any]) -> str | None:
            # 1. Check webviews in state
            for wv in st.get("webviews") or []:
                for link in wv.get("links") or []:
                    href = str(link.get("href") or "")
                    label = str(link.get("label") or "").lower()
                    if "late_join=1" in href or "latejoin" in href.lower() or "join=1" in href or "late join" in label or "join game" in label or "加入游戏" in label:
                        return href
            # 2. Check full `/webview` endpoint
            try:
                full_wv = self.client.get_webview()
                for wv in full_wv.get("webviews") or []:
                    for link in wv.get("links") or []:
                        href = str(link.get("href") or "")
                        label = str(link.get("label") or "").lower()
                        if "late_join=1" in href or "latejoin" in href.lower() or "join=1" in href or "late join" in label or "join game" in label or "加入游戏" in label:
                            return href
            except AgentApiError:
                pass
            # 3. Check chat links
            for entry in reversed(extract_chat_entries(st)):
                for link in entry.get("links") or []:
                    href = str(link.get("href") or "")
                    label = str(link.get("label") or "").lower()
                    if "late_join=1" in href or "join=1" in href or "late join" in label or "join game" in label:
                        return href
            return None

        def _find_job_tgui(st: dict[str, Any]) -> dict[str, Any] | None:
            for wv in st.get("webviews") or []:
                if not wv.get("visible"):
                    continue
                iface = str(wv.get("tgui_interface") or "").lower()
                title = str(wv.get("tgui_title") or wv.get("title") or "").lower()
                preview = str(wv.get("tgui_data_preview") or "").lower()
                if any(k in iface for k in ("job", "latejoin", "late_join", "latechoices", "spawner")):
                    return wv
                if any(k in title for k in ("job", "late join", "choose", "职业", "岗位")):
                    return wv
                if wv.get("is_tgui") and ("job" in preview or "departments" in preview):
                    return wv
            return None

        def _extract_job_candidates(data: Any) -> list[str]:
            names: list[str] = []

            def _walk(node: Any) -> None:
                if isinstance(node, str):
                    if 2 <= len(node) <= 48:
                        names.append(node)
                elif isinstance(node, list):
                    for item in node:
                        _walk(item)
                elif isinstance(node, dict):
                    for key in ("title", "name", "job", "job_title"):
                        val = node.get(key)
                        if isinstance(val, str) and 2 <= len(val) <= 48:
                            names.append(val)
                    for k, v in node.items():
                        if isinstance(v, (dict, list)):
                            _walk(v)
                        elif isinstance(v, (int, float)) and v > 0 and isinstance(k, str) and len(k) >= 3:
                            # E.g. {"Assistant": 10, "Medical Doctor": 3}
                            names.append(k)

            _walk(data)
            # Deduplicate preserving order
            seen: set[str] = set()
            out: list[str] = []
            for n in names:
                nl = n.lower()
                if nl not in seen:
                    seen.add(nl)
                    out.append(n)
            return out

        def _pick_job(candidates: list[str], desired: str) -> str:
            dl = desired.strip().lower()
            for c in candidates:
                if c.lower() == dl:
                    return c
            for c in candidates:
                if dl and dl in c.lower():
                    return c
            for c in candidates:
                if c.lower() == "assistant" or "assistant" in c.lower():
                    return c
            return desired

        while time.monotonic() < deadline:
            state = self.refresh_state(compact=False)
            _, new_chat, perf_anoms = self.reflex.check(state, interrupt_on_perf=False)
            if new_chat:
                accumulated_chat.extend(str(e.get("plain", "")) for e in new_chat)
            if perf_anoms:
                anomalies.extend(perf_anoms)

            if _is_spawned(state):
                cp = state.get("player") or {}
                steps_log.append(f"spawned at ({cp.get('x')}, {cp.get('y')}) mob={cp.get('mob_id')}")
                return {
                    "ok": True,
                    "status": "spawned",
                    "job_requested": job_name,
                    "job_selected": matched_job or job_name,
                    "pos": [int(cp.get("x", 0)), int(cp.get("y", 0))],
                    "mob_id": cp.get("mob_id"),
                    "steps_log": steps_log,
                    "new_chat": accumulated_chat,
                    "open_tguis": _open_visible_tguis(state),
                    "pending_prompt": state.get("pending_prompt"),
                    "anomalies": anomalies,
                }

            # Handle any server prompt (job picker or follow-up spawn modal!)
            prompt = state.get("pending_prompt")
            if isinstance(prompt, dict) and prompt.get("id") is not None:
                pid = int(prompt["id"])
                if pid not in replied_prompts:
                    choices = [str(c) for c in (prompt.get("choices") or [])]
                    default_val = prompt.get("default")
                    reply_val: str | None = None
                    if choices:
                        # If choices contain requested job, select it; else prefer Arrivals/Yes/default/first
                        dl = job_name.lower()
                        for c in choices:
                            if c.lower() == dl or (dl and dl in c.lower()):
                                reply_val = c
                                matched_job = c
                                sent_job_act = True
                                break
                        if reply_val is None:
                            for pref in ("arrivals", "shuttle", "cryo", "yes", "ok", "confirm", "spawn", "确定", "是"):
                                for c in choices:
                                    if pref in c.lower():
                                        reply_val = c
                                        break
                                if reply_val is not None:
                                    break
                        if reply_val is None:
                            reply_val = str(default_val) if default_val else choices[0]
                    elif default_val is not None:
                        reply_val = str(default_val)
                    else:
                        reply_val = "Yes"
                    self.client.prompt_reply(value=reply_val, prompt_id=pid)
                    replied_prompts.add(pid)
                    steps_log.append(f"prompt_reply(id={pid}, value={reply_val!r})")
                    time.sleep(0.1)
                    continue

            # Check for JobSelection / LateJoin TGUI
            job_wv = _find_job_tgui(state)
            if job_wv is not None:
                win_id = str(job_wv["id"])
                if not sent_job_act or (time.monotonic() - last_act_ts >= 1.5 and act_variant_idx < len(job_act_variants)):
                    candidates: list[str] = []
                    try:
                        full = self.client.get_webview(win_id)
                        for w in full.get("webviews") or []:
                            if w.get("id") == win_id and w.get("tgui_data") is not None:
                                candidates = _extract_job_candidates(w["tgui_data"])
                                break
                    except AgentApiError:
                        pass
                    matched_job = _pick_job(candidates, job_name) if candidates else job_name
                    action_name = job_act_variants[min(act_variant_idx, len(job_act_variants) - 1)]
                    self.client.tgui_act(win_id, action_name, {"job": matched_job})
                    sent_job_act = True
                    last_act_ts = time.monotonic()
                    act_variant_idx += 1
                    steps_log.append(f"tgui_act({win_id}, {action_name}, job={matched_job!r})")
                    time.sleep(0.15)
                    continue

            # Step 1: trigger lobby late_join=1 link if JobSelection not open yet
            if not sent_late_join:
                href = _find_late_join_href(state)
                if href:
                    self.client.topic(href)
                    sent_late_join = True
                    steps_log.append(f"topic({href})")
                    time.sleep(0.15)
                    continue
                # Fallback: look for HUD/top button "Join" or send Late-Join verb
                clicked_btn = False
                for btn in state.get("top_buttons") or []:
                    lbl = str(btn.get("label") or "").lower()
                    cmd = str(btn.get("command") or "")
                    if any(k in lbl for k in ("join", "late", "加入")) and cmd:
                        self.client.command(cmd)
                        sent_late_join = True
                        clicked_btn = True
                        steps_log.append(f"command({cmd})")
                        break
                if not clicked_btn:
                    self.client.topic("?late_join=1")
                    sent_late_join = True
                    steps_log.append("topic(?late_join=1)")
                time.sleep(0.15)
                continue

            time.sleep(0.08)

        cp = state.get("player") or {}
        return {
            "ok": False,
            "status": "timeout",
            "job_requested": job_name,
            "job_selected": matched_job,
            "pos": [int(cp.get("x", 0)), int(cp.get("y", 0))],
            "mob_id": cp.get("mob_id"),
            "steps_log": steps_log,
            "new_chat": accumulated_chat,
            "open_tguis": _open_visible_tguis(state),
            "pending_prompt": state.get("pending_prompt"),
            "anomalies": anomalies,
        }

    def skill_pull_object_to(
        self,
        atom_id_or_name: int | str,
        target_x: int,
        target_y: int,
        *,
        max_seconds: float = 25.0,
        release: bool = True,
    ) -> dict[str, Any]:
        """Ctrl-click/grab a crate or bed and pull it smoothly to ``(target_x, target_y)``.

        Logs any ``crate_doorway_snag`` QA anomaly if the pulled object lags
        behind or gets snagged on a doorway/corner, then recovers automatically.
        """
        t0 = time.monotonic()
        deadline = t0 + max(1.0, float(max_seconds))
        snags: list[dict[str, Any]] = []
        anomalies: list[dict[str, Any]] = []

        # 1. Approach and Ctrl-click to grab
        grab = self.skill_approach_and_click(
            atom_id_or_name,
            ctrl=True,
            max_seconds=min(max_seconds * 0.4, 12.0),
        )
        anomalies.extend(grab.get("anomalies") or [])
        if not grab.get("ok"):
            return {
                "ok": False,
                "status": "grab_failed",
                "grab_result": grab,
                "snags": snags,
                "anomalies": anomalies,
            }

        atom_id = int(grab["target"]["id"])
        atom_name = str(grab["target"]["name"])
        start_pos = [grab["target"].get("x"), grab["target"].get("y")]

        def _locate_atom(st: dict[str, Any]) -> tuple[int, int] | None:
            for a in st.get("visible_atoms") or []:
                if int(a.get("id", -1)) == atom_id:
                    return (int(a.get("x", 0)), int(a.get("y", 0)))
            return None

        def _is_near_door(ax: int, ay: int) -> bool:
            for ddx in (-1, 0, 1):
                for ddy in (-1, 0, 1):
                    c = self.world_map.get_tile(ax + ddx, ay + ddy)
                    if c is not None and (
                        c.kind == TileKind.DOOR
                        or (c.door_atom_id is not None and c.door_hand_openable)
                    ):
                        return True
            return False

        total_steps = 0
        final_status = "timeout"

        while time.monotonic() < deadline:
            rem_s = max(0.2, deadline - time.monotonic())
            snag_triggered: dict[str, Any] = {}

            def _monitor_pulled(st: dict[str, Any]) -> str | None:
                pl = st.get("player") or {}
                cpx, cpy = int(pl.get("x", 0)), int(pl.get("y", 0))
                apos = _locate_atom(st)
                if apos is None:
                    return None
                dist = max(abs(apos[0] - cpx), abs(apos[1] - cpy))
                if dist > 1:
                    snag_triggered["atom_pos"] = list(apos)
                    snag_triggered["player_pos"] = [cpx, cpy]
                    snag_triggered["dist"] = dist
                    return "crate_snag"
                return None

            wres = self.walk_to(
                target_x,
                target_y,
                max_seconds=rem_s,
                allow_doors=True,
                reach_adjacent=False,
                stop_on_reflex=True,
                interrupt_on_speech=False,
                on_tick=_monitor_pulled,
            )
            total_steps += int(wres.get("steps", 0))
            anomalies.extend(wres.get("anomalies") or [])

            if wres["status"] == "arrived":
                final_status = "delivered"
                break

            if wres["status"] == "interrupted" and wres["reason"] == "crate_snag":
                apos = snag_triggered["atom_pos"]
                ppos = snag_triggered["player_pos"]
                near_door = _is_near_door(apos[0], apos[1]) or _is_near_door(ppos[0], ppos[1])
                snag_rec = {
                    "type": "crate_doorway_snag",
                    "atom_id": atom_id,
                    "atom_name": atom_name,
                    "atom_pos": apos,
                    "player_pos": ppos,
                    "distance": snag_triggered["dist"],
                    "near_door": near_door,
                    "ts": time.time(),
                }
                snags.append(snag_rec)
                anomalies.append(snag_rec)
                self.anomalies.append(snag_rec)

                # Recovery: open any closed door between player and crate, walk back adjacent, re-grab!
                for ddx in (-1, 0, 1):
                    for ddy in (-1, 0, 1):
                        dc = self.world_map.get_tile(apos[0] + ddx, apos[1] + ddy)
                        if dc and dc.kind == TileKind.DOOR and not dc.door_open and dc.door_atom_id:
                            try:
                                self.client.click_atom(dc.door_atom_id)
                            except AgentApiError:
                                pass
                regrab = self.skill_approach_and_click(
                    atom_id,
                    ctrl=True,
                    max_seconds=min(5.0, max(0.5, deadline - time.monotonic())),
                )
                if not regrab.get("ok"):
                    # Fallback: try drag_atom onto self mob
                    self_mob = (self._last_state.get("player") or {}).get("mob_id")
                    if self_mob is not None:
                        try:
                            self.client.drag_atom(atom_id, int(self_mob))
                        except AgentApiError:
                            pass
                continue

            final_status = wres["status"]
            break

        released = False
        release_method: str | None = None
        if release:
            rel_state = self.refresh_state(compact=False)
            stop_hud: dict[str, Any] | None = None
            for hud in rel_state.get("hud_objects") or []:
                hname = str(hud.get("name") or "").strip().lower()
                if any(tok in hname for tok in _STOP_PULL_HUD_TOKENS):
                    stop_hud = hud
                    break
            if stop_hud is None:
                for hud in rel_state.get("hud_objects") or []:
                    hname = str(hud.get("name") or "").strip().lower()
                    hstate = str(hud.get("state") or "").strip().lower()
                    if hname == "pull" and any(tok in hstate for tok in ("pull1", "pull_on", "pulling", "active")):
                        stop_hud = hud
                        break

            if stop_hud is not None and stop_hud.get("id") is not None:
                try:
                    c_res = self.client.click_atom(int(stop_hud["id"]))
                    if not (isinstance(c_res, dict) and c_res.get("occluded_by_ui")):
                        released = True
                        release_method = "hud_click"
                except AgentApiError:
                    pass

            if not released:
                try:
                    self.client.command("Stop Pulling")
                    released = True
                    release_method = "command"
                except AgentApiError:
                    pass

        end_state = self.refresh_state(compact=True)
        end_pl = end_state.get("player") or {}
        end_atom = _locate_atom(end_state)
        return {
            "ok": final_status == "delivered",
            "status": final_status,
            "atom": {"id": atom_id, "name": atom_name},
            "start_pos": start_pos,
            "target": [int(target_x), int(target_y)],
            "final_player_pos": [int(end_pl.get("x", 0)), int(end_pl.get("y", 0))],
            "final_atom_pos": list(end_atom) if end_atom else None,
            "released": released,
            "release_method": release_method,
            "walk_steps": total_steps,
            "snags": snags,
            "anomalies": anomalies,
            "elapsed_s": round(time.monotonic() - t0, 3),
        }

    def skill_explore(
        self,
        seconds: float = 15.0,
        *,
        allow_doors: bool = True,
        stop_on_reflex: bool = True,
        interrupt_on_speech: bool = True,
    ) -> dict[str, Any]:
        """Smoothly explore unexplored rooms & corridors at 20 Hz."""
        t0 = time.monotonic()
        deadline = t0 + max(0.2, float(seconds))

        # Refresh full state once to seed icon paths, then baseline ReflexMonitor from
        # compact state (capturing `chat_total` + compact `chat`) so stale lobby/old chat
        # lines never trigger a false reflex interrupt on the first explore tick!
        self.refresh_state(compact=False)
        state = self.refresh_state(compact=True)
        self.reflex.sync_baseline(state)

        start_tile_count = len(self.world_map.tiles)
        start_rooms = set(self.world_map.room_anchors.keys())
        start_machines = set(self.world_map.known_machines.keys())
        start_mobs = set(self.world_map.known_mobs.keys())

        failed_frontiers: set[tuple[int, int]] = set()
        all_anomalies: list[dict[str, Any]] = []
        all_chat: list[str] = []
        reflex_events: list[dict[str, Any]] = []
        total_steps = 0
        doors_opened = 0
        status = "timeout"
        reason = "time_elapsed"

        while time.monotonic() < deadline:
            rem = deadline - time.monotonic()
            if rem < 0.08:
                break

            state = self.refresh_state(compact=True)
            pl = state.get("player") or {}
            px, py = int(pl.get("x", 0)), int(pl.get("y", 0))

            frontier = self.world_map.find_exploration_frontier(
                (px, py),
                allow_doors=allow_doors,
                exclude=failed_frontiers,
            )
            if frontier is None:
                status = "completed"
                reason = "no_more_frontiers"
                break

            fx, fy = frontier[0]
            doors_before = sum(
                1
                for c in self.world_map.tiles.values()
                if c.kind == TileKind.DOOR and c.door_open
            )
            wres = self.walk_to(
                fx,
                fy,
                max_seconds=min(rem, 8.0),
                allow_doors=allow_doors,
                stop_on_reflex=stop_on_reflex,
                interrupt_on_speech=interrupt_on_speech,
                sync_reflex_baseline=False,
            )
            doors_after = sum(
                1
                for c in self.world_map.tiles.values()
                if c.kind == TileKind.DOOR and c.door_open
            )
            if doors_after > doors_before:
                doors_opened += doors_after - doors_before

            total_steps += int(wres.get("steps", 0))
            all_anomalies.extend(wres.get("anomalies") or [])
            all_chat.extend(wres.get("new_chat") or [])

            if wres["status"] == "interrupted":
                status = "interrupted"
                reason = str(wres.get("reason", "reflex"))
                reflex_events = list(wres.get("reflex_events") or [])
                break
            if wres["status"] == "blocked":
                failed_frontiers.add((fx, fy))

        end_state = self.refresh_state(compact=False)
        end_pl = end_state.get("player") or {}
        new_rooms = sorted(set(self.world_map.room_anchors.keys()) - start_rooms)
        new_machines = [
            v for k, v in self.world_map.known_machines.items() if k not in start_machines
        ]
        new_mobs = [
            v for k, v in self.world_map.known_mobs.items() if k not in start_mobs
        ]

        return {
            "status": status,
            "reason": reason,
            "elapsed_s": round(time.monotonic() - t0, 3),
            "pos": [int(end_pl.get("x", 0)), int(end_pl.get("y", 0))],
            "steps": total_steps,
            "new_tiles_discovered": max(0, len(self.world_map.tiles) - start_tile_count),
            "total_known_tiles": len(self.world_map.tiles),
            "rooms_discovered": new_rooms,
            "machines_spotted": new_machines[:25],
            "mobs_spotted": new_mobs[:25],
            "doors_opened": doors_opened,
            "new_chat": all_chat,
            "open_tguis": _open_visible_tguis(end_state),
            "pending_prompt": end_state.get("pending_prompt"),
            "reflex_events": reflex_events,
            "anomalies": all_anomalies,
        }

    def skill_meet_and_greet(
        self,
        target_name_substring: str,
        greeting: str,
        *,
        max_seconds: float = 25.0,
        greet_range: int = 2,
    ) -> dict[str, Any]:
        """Track a visible player (or explore to find them), approach, and greet them."""
        t0 = time.monotonic()
        deadline = t0 + max(1.0, float(max_seconds))
        query = target_name_substring.strip().lower()
        anomalies: list[dict[str, Any]] = []
        all_chat: list[str] = []

        def _find_target_mob(st: dict[str, Any]) -> dict[str, Any] | None:
            pl = st.get("player") or {}
            self_mob = pl.get("mob_id")
            px, py = int(pl.get("x", 0)), int(pl.get("y", 0))
            best: tuple[int, dict[str, Any]] | None = None
            for atom in st.get("visible_atoms") or []:
                if int(atom.get("rank", 0)) < 2:
                    continue
                if self_mob is not None and int(atom.get("id", -1)) == int(self_mob):
                    continue
                if query in str(atom.get("name") or "").lower():
                    d = abs(int(atom.get("x", 0)) - px) + abs(int(atom.get("y", 0)) - py)
                    if best is None or d < best[0]:
                        best = (d, atom)
            return best[1] if best is not None else None

        target_atom: dict[str, Any] | None = None

        while time.monotonic() < deadline:
            state = self.refresh_state(compact=True)
            pl = state.get("player") or {}
            px, py = int(pl.get("x", 0)), int(pl.get("y", 0))
            target_atom = _find_target_mob(state)

            if target_atom is not None:
                tx, ty = int(target_atom["x"]), int(target_atom["y"])
                if max(abs(tx - px), abs(ty - py)) <= greet_range:
                    self.client.command(f"say {greeting}")
                    try:
                        self.client.step(frames=2, wait_ms=80)
                    except AgentApiError:
                        time.sleep(0.08)
                    post = self.refresh_state(compact=True)
                    _, new_chat, _ = self.reflex.check(post, interrupt_on_perf=False)
                    all_chat.extend(str(e.get("plain", "")) for e in new_chat)
                    return {
                        "ok": True,
                        "status": "greeted",
                        "target_found": True,
                        "target_atom": {
                            "id": int(target_atom["id"]),
                            "name": str(target_atom.get("name") or ""),
                            "x": tx,
                            "y": ty,
                        },
                        "greeted": greeting,
                        "pos": [px, py],
                        "elapsed_s": round(time.monotonic() - t0, 3),
                        "new_chat": all_chat,
                        "anomalies": anomalies,
                    }

                # Track moving player dynamically
                def _retarget_hook(st: dict[str, Any]) -> str | None:
                    mob = _find_target_mob(st)
                    if mob is None:
                        return "target_lost"
                    cpl = st.get("player") or {}
                    cpx, cpy = int(cpl.get("x", 0)), int(cpl.get("y", 0))
                    mx, my = int(mob["x"]), int(mob["y"])
                    if max(abs(mx - cpx), abs(my - cpy)) <= greet_range:
                        return "in_greet_range"
                    if abs(mx - tx) + abs(my - ty) >= 2:
                        return "target_moved"
                    return None

                wres = self.walk_to(
                    tx,
                    ty,
                    max_seconds=min(6.0, max(0.3, deadline - time.monotonic())),
                    reach_adjacent=True,
                    stop_on_reflex=False,
                    on_tick=_retarget_hook,
                )
                anomalies.extend(wres.get("anomalies") or [])
                all_chat.extend(wres.get("new_chat") or [])
                continue

            # Target not yet visible -> explore toward frontier, waking instantly when spotted!
            frontier = self.world_map.find_exploration_frontier((px, py), allow_doors=True)
            if frontier is None:
                break

            def _spot_hook(st: dict[str, Any]) -> str | None:
                if _find_target_mob(st) is not None:
                    return "target_spotted"
                return None

            wres = self.walk_to(
                frontier[0][0],
                frontier[0][1],
                max_seconds=min(5.0, max(0.3, deadline - time.monotonic())),
                allow_doors=True,
                stop_on_reflex=False,
                on_tick=_spot_hook,
            )
            anomalies.extend(wres.get("anomalies") or [])
            all_chat.extend(wres.get("new_chat") or [])

        end_pl = (self._last_state.get("player") or {})
        return {
            "ok": False,
            "status": "not_found" if target_atom is None else "timeout",
            "target_found": target_atom is not None,
            "target_atom": target_atom,
            "greeted": None,
            "pos": [int(end_pl.get("x", 0)), int(end_pl.get("y", 0))],
            "elapsed_s": round(time.monotonic() - t0, 3),
            "new_chat": all_chat,
            "anomalies": anomalies,
        }
