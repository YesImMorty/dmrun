#!/usr/bin/env python3
"""Mixed-protocol multi-round endurance soak runner for DMRun.

Exercises a live DMRun server across configurable durations (from quick 30-45s
multi-round verification up to 86400s / 24h production soak runs) with:
  - Concurrent browser WebSocket clients (RFC 6455, view=delta, movement, verbs, ping/pong)
  - Concurrent native BYOND 516.1689 TCP clients (HANDSHAKE/RUNSUB/AUTH/READY/CLIENT_CMD)
  - Slow / stalled WebSocket clients + abrupt TCP RST drops + half-open sockets
  - Real multi-round restarts via POST /admin/reboot (world.Reboot() exec())
  - Continuous Prometheus /metrics + /status scraping (including optional Bearer auth check)
  - Linux /proc/<pid> RSS, open FD, OS thread, and zero-zombie-child verification
  - Machine-readable JSON and Markdown soak reports
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import random
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import threading
import time
from typing import Any
import urllib.error
import urllib.request


# ---------------------------------------------------------------------------
# BYOND 516 RUNSUB & framing helpers (mirrors server/src/byond.rs & byond_native.rs)
# ---------------------------------------------------------------------------

HANDSHAKE = 0x0001
CLIENT_CMD = 0x0002
AUTH = 0x001A
READY = 0x00B7
QUIT = 0x0000


def runsub_encrypt(data: bytes, key: int) -> bytes:
    out = bytearray(len(data) + 1)
    checksum = 0
    for i, b in enumerate(data):
        rnd = (checksum + ((key >> (checksum % 32)) & 0xFF)) & 0xFF
        checksum = (checksum + b) & 0xFF
        out[i] = (b + rnd) & 0xFF
    out[len(data)] = checksum
    return bytes(out)


def runsub_decrypt(data: bytes, key: int) -> bytes:
    if not data:
        return b""
    out = bytearray(len(data) - 1)
    checksum = 0
    for i in range(len(data) - 1):
        rnd = (checksum + ((key >> (checksum % 32)) & 0xFF)) & 0xFF
        plain = (data[i] - rnd) & 0xFF
        out[i] = plain
        checksum = (checksum + plain) & 0xFF
    if checksum != data[-1]:
        raise ValueError("RUNSUB checksum mismatch")
    return bytes(out)


def next_sequence(seq: int) -> int:
    value = (seq * 0x43D4) & 0xFFFFFFFF
    value = (value + (value // 0xFFF1) * 15) & 0xFFFFFFFF
    res = value & 0xFFFF
    return 1 if res == 0 else res


def recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError("socket closed")
        buf.extend(chunk)
    return bytes(buf)


def byond_write_frame(sock: socket.socket, kind: int, payload: bytes, seq: int | None, key: int | None) -> None:
    body = runsub_encrypt(payload, key) if key is not None else payload
    prefix = struct.pack(">H", seq) if seq is not None else b""
    if len(body) <= 0xFFFF:
        hdr = struct.pack(">HH", kind, len(body))
    else:
        hdr = struct.pack(">HHHI", 0x00A0, 6, kind, len(body))
    sock.sendall(prefix + hdr + body)


def byond_read_frame(sock: socket.socket, key: int | None) -> tuple[int, bytes]:
    raw = recv_exact(sock, 4)
    kind, length = struct.unpack(">HH", raw)
    if kind == 0x00A0 and length == 6:
        ext = recv_exact(sock, 6)
        kind, length = struct.unpack(">HI", ext)
    body = recv_exact(sock, length) if length else b""
    if key is not None and body:
        body = runsub_decrypt(body, key)
    return kind, body


# ---------------------------------------------------------------------------
# Minimal pure-stdlib RFC 6455 WebSocket client
# ---------------------------------------------------------------------------

class MiniWebSocket:
    def __init__(self, host: str, port: int, path: str, timeout: float = 5.0) -> None:
        self.sock = socket.create_connection((host, port), timeout=timeout)
        self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.sock.settimeout(timeout)
        key = base64.b64encode(os.urandom(16)).decode("ascii")
        req = (
            f"GET {path} HTTP/1.1\r\n"
            f"Host: {host}:{port}\r\n"
            f"Upgrade: websocket\r\n"
            f"Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            f"Sec-WebSocket-Version: 13\r\n\r\n"
        ).encode("ascii")
        self.sock.sendall(req)
        buf = bytearray()
        while b"\r\n\r\n" not in buf:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise EOFError("WebSocket handshake closed early")
            buf.extend(chunk)
            if len(buf) > 16384:
                raise ValueError("WebSocket handshake header too large")
        head_end = buf.index(b"\r\n\r\n") + 4
        head = buf[:head_end].decode("latin1")
        status_line = head.splitlines()[0]
        if "101" not in status_line:
            raise ValueError(f"WebSocket upgrade rejected: {status_line}")
        self._buf = bytearray(buf[head_end:])
        self._closed = False

    def _read_bytes(self, n: int) -> bytes:
        while len(self._buf) < n:
            chunk = self.sock.recv(max(4096, n - len(self._buf)))
            if not chunk:
                raise EOFError("WebSocket closed")
            self._buf.extend(chunk)
        out = bytes(self._buf[:n])
        del self._buf[:n]
        return out

    def send_frame(self, opcode: int, payload: bytes) -> None:
        mask = os.urandom(4)
        first = 0x80 | (opcode & 0x0F)
        length = len(payload)
        if length < 126:
            hdr = bytes([first, 0x80 | length])
        elif length <= 0xFFFF:
            hdr = struct.pack(">BBH", first, 0x80 | 126, length)
        else:
            hdr = struct.pack(">BBQ", first, 0x80 | 127, length)
        masked = bytes(b ^ mask[i & 3] for i, b in enumerate(payload))
        self.sock.sendall(hdr + mask + masked)

    def send_text(self, text: str) -> None:
        self.send_frame(0x1, text.encode("utf-8"))

    def recv_message(self, timeout: float = 0.25) -> tuple[int, bytes] | None:
        self.sock.settimeout(timeout)
        message_op: int | None = None
        fragments = bytearray()
        while True:
            try:
                hdr = self._read_bytes(2)
            except socket.timeout:
                if message_op is None:
                    return None
                continue
            b0, b1 = hdr[0], hdr[1]
            fin = (b0 & 0x80) != 0
            op = b0 & 0x0F
            masked = (b1 & 0x80) != 0
            length = b1 & 0x7F
            if length == 126:
                length = struct.unpack(">H", self._read_bytes(2))[0]
            elif length == 127:
                length = struct.unpack(">Q", self._read_bytes(8))[0]
            mask = self._read_bytes(4) if masked else None
            data = self._read_bytes(length) if length else b""
            if mask is not None:
                data = bytes(b ^ mask[i & 3] for i, b in enumerate(data))
            if op == 0x9:  # Ping
                self.send_frame(0xA, data)
                continue
            if op == 0xA:  # Pong
                continue
            if op == 0x8:  # Close
                self._closed = True
                return (0x8, data)
            if op != 0:
                message_op = op
                fragments = bytearray(data)
            else:
                fragments.extend(data)
            if fin and message_op is not None:
                return (message_op, bytes(fragments))

    def close(self, abrupt: bool = False) -> None:
        if abrupt:
            try:
                # SO_LINGER with timeout=0 sends TCP RST to simulate abrupt network loss.
                self.sock.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            except OSError:
                pass
        elif not self._closed:
            try:
                self.send_frame(0x8, b"")
            except OSError:
                pass
        self._closed = True
        try:
            self.sock.close()
        except OSError:
            pass


# ---------------------------------------------------------------------------
# Concurrent protocol bots
# ---------------------------------------------------------------------------

class WsBot(threading.Thread):
    def __init__(self, host: str, port: int, name: str, stop_event: threading.Event) -> None:
        super().__init__(daemon=True, name=f"ws-{name}")
        self.host = host
        self.port = port
        self.name_key = name
        self.stop_event = stop_event
        self.connected = False
        self.views_received = 0
        self.pongs_received = 0
        self.moves_sent = 0
        self.reboot_seen = False
        self.error: str | None = None

    def run(self) -> None:
        ws: MiniWebSocket | None = None
        try:
            path = f"/?key={self.name_key}&view=delta&locale=en"
            ws = MiniWebSocket(self.host, self.port, path, timeout=5.0)
            self.connected = True
            next_action = time.monotonic() + 0.15
            ping_id = 1
            dirs = [1, 2, 4, 8]
            while not self.stop_event.is_set():
                now = time.monotonic()
                if now >= next_action:
                    direction = dirs[self.moves_sent % len(dirs)]
                    ws.send_text(json.dumps({"t": "move", "dir": direction}))
                    self.moves_sent += 1
                    if self.moves_sent % 4 == 0:
                        ws.send_text(json.dumps({"t": "cmd", "verb": "look"}))
                        ws.send_text(json.dumps({"t": "ping", "id": ping_id}))
                        ping_id += 1
                    next_action = now + 0.25
                msg = ws.recv_message(timeout=0.1)
                if msg is None:
                    continue
                op, data = msg
                if op == 0x8:
                    break
                if op == 0x1:
                    try:
                        parsed = json.loads(data.decode("utf-8", errors="replace"))
                    except ValueError:
                        continue
                    t = parsed.get("t")
                    if t in ("view", "vdelta", "view_delta"):
                        self.views_received += 1
                    elif t == "pong":
                        self.pongs_received += 1
                    elif t == "reboot":
                        self.reboot_seen = True
                        break
        except (OSError, EOFError, ValueError) as exc:
            if not self.stop_event.is_set():
                self.error = f"{type(exc).__name__}: {exc}"
        finally:
            if ws is not None:
                ws.close(abrupt=False)


class NativeByondBot(threading.Thread):
    def __init__(self, host: str, port: int, bot_id: int, stop_event: threading.Event) -> None:
        super().__init__(daemon=True, name=f"byond-native-{bot_id}")
        self.host = host
        self.port = port
        self.bot_id = bot_id
        self.stop_event = stop_event
        self.entered_world = False
        self.frames_received = 0
        self.moves_sent = 0
        self.error: str | None = None

    def run(self) -> None:
        sock: socket.socket | None = None
        seq = random.randint(1, 60000)
        key: int | None = None
        try:
            sock = socket.create_connection((self.host, self.port), timeout=5.0)
            sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            sock.settimeout(5.0)

            seed = random.randint(1, 0x7FFFFFFF)
            major, minor, build = 516, 490, 1689
            hello = struct.pack("<IIIHH", major, minor, seed, seq, build)
            byond_write_frame(sock, HANDSHAKE, hello, seq=None, key=None)

            base_key = (seed + ((minor << 16) & 0xFFFFFFFF) + major) & 0xFFFFFFFF
            r_kind, r_body = byond_read_frame(sock, key=base_key)
            if r_kind != HANDSHAKE or len(r_body) < 19:
                raise ValueError(f"unexpected handshake reply kind={r_kind} len={len(r_body)}")
            fold = struct.unpack_from("<I", r_body, 15)[0]
            key = (base_key + fold) & 0xFFFFFFFF

            # Loopback anonymous Guest auth payload accepted by byond_native.rs.
            byond_write_frame(sock, AUTH, b"guest\x00", seq=seq, key=key)
            seq = next_sequence(seq)

            # Drain initial packets until 205 (end of initial settings/resources).
            deadline = time.monotonic() + 8.0
            while time.monotonic() < deadline:
                k, _ = byond_read_frame(sock, key=key)
                self.frames_received += 1
                if k == 205:
                    break
                if k == QUIT:
                    raise EOFError("server sent QUIT during admission")

            byond_write_frame(sock, READY, b"", seq=seq, key=key)
            seq = next_sequence(seq)

            # Wait for world-entry packet (55 or 62 or 200) to confirm live entry.
            while time.monotonic() < deadline:
                k, _ = byond_read_frame(sock, key=key)
                self.frames_received += 1
                if k in (55, 62, 200):
                    self.entered_world = True
                    break
                if k == QUIT:
                    raise EOFError("server sent QUIT before world entry")

            sock.settimeout(0.15)
            dirs = [1, 2, 4, 8]
            next_move = time.monotonic() + 0.2
            while not self.stop_event.is_set():
                now = time.monotonic()
                if now >= next_move:
                    d = dirs[self.moves_sent % len(dirs)]
                    move_payload = bytes([0, 0, d, 0, 0, 255, 255, 0, 0, 0])
                    byond_write_frame(sock, CLIENT_CMD, move_payload, seq=seq, key=key)
                    seq = next_sequence(seq)
                    self.moves_sent += 1
                    next_move = now + 0.35
                try:
                    k, _ = byond_read_frame(sock, key=key)
                    self.frames_received += 1
                    if k == QUIT:
                        break
                except socket.timeout:
                    continue
        except (OSError, EOFError, ValueError) as exc:
            if not self.stop_event.is_set():
                self.error = f"{type(exc).__name__}: {exc}"
        finally:
            if sock is not None:
                if key is not None:
                    try:
                        byond_write_frame(sock, QUIT, b"", seq=seq, key=key)
                    except OSError:
                        pass
                try:
                    sock.close()
                except OSError:
                    pass


# ---------------------------------------------------------------------------
# HTTP, Prometheus, and Linux /proc telemetry helpers
# ---------------------------------------------------------------------------

def pick_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def http_request(
    url: str,
    method: str = "GET",
    headers: dict[str, str] | None = None,
    timeout: float = 5.0,
) -> tuple[int, str]:
    req = urllib.request.Request(url, method=method, headers=headers or {})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.status, resp.read().decode("utf-8", errors="replace")
    except urllib.error.HTTPError as err:
        return err.code, err.read().decode("utf-8", errors="replace")


def parse_prometheus(text: str) -> dict[str, float]:
    out: dict[str, float] = {}
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        if len(parts) == 2:
            try:
                out[parts[0]] = float(parts[1])
            except ValueError:
                pass
    return out


def sample_proc_pid(pid: int) -> dict[str, int]:
    rss_bytes = 0
    threads = 0
    open_fds = 0
    zombies = 0
    try:
        status_text = Path(f"/proc/{pid}/status").read_text(encoding="utf-8", errors="replace")
        for line in status_text.splitlines():
            if line.startswith("VmRSS:"):
                rss_bytes = int(line.split()[1]) * 1024
            elif line.startswith("Threads:"):
                threads = int(line.split()[1])
    except OSError:
        pass
    try:
        open_fds = len(os.listdir(f"/proc/{pid}/fd"))
    except OSError:
        pass
    # Scan /proc/*/stat for any child of `pid` in zombie state 'Z'.
    try:
        for entry in os.listdir("/proc"):
            if not entry.isdigit():
                continue
            try:
                stat = Path(f"/proc/{entry}/stat").read_text(encoding="utf-8", errors="replace")
                rparen = stat.rfind(")")
                if rparen == -1:
                    continue
                fields = stat[rparen + 2 :].split()
                if len(fields) >= 2 and fields[0] == "Z" and int(fields[1]) == pid:
                    zombies += 1
            except (OSError, ValueError):
                continue
    except OSError:
        pass
    return {
        "rss_bytes": rss_bytes,
        "threads": threads,
        "open_fds": open_fds,
        "zombie_children": zombies,
    }


def wait_for_status(base_url: str, prev_boot: int | None, timeout: float = 20.0) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    last_err = ""
    while time.monotonic() < deadline:
        try:
            code, body = http_request(f"{base_url}/status", timeout=2.0)
            if code == 200:
                data = json.loads(body)
                boot = int(data.get("boot", 0))
                if prev_boot is None or boot != prev_boot:
                    return data
        except (OSError, ValueError) as exc:
            last_err = str(exc)
        time.sleep(0.15)
    raise RuntimeError(f"timed out waiting for /status (prev_boot={prev_boot}): {last_err}")


def wait_for_idle_drain(
    base_url: str,
    metrics_headers: dict[str, str],
    timeout: float = 8.0,
) -> dict[str, float]:
    deadline = time.monotonic() + timeout
    last: dict[str, float] = {}
    while time.monotonic() < deadline:
        try:
            code, body = http_request(f"{base_url}/metrics", headers=metrics_headers, timeout=2.0)
            if code == 200:
                last = parse_prometheus(body)
                if (
                    last.get("dmrun_ws_connections_active", -1) == 0
                    and last.get("dmrun_byond_native_sessions_active", -1) == 0
                    and last.get("dmrun_players_online", -1) == 0
                ):
                    return last
        except OSError:
            pass
        time.sleep(0.2)
    return last


def probe_byond_topic_plain(host: str, port: int) -> bool:
    """Send a stock BYOND 0x0083 plaintext Topic query to verify shared port dispatch."""
    try:
        with socket.create_connection((host, port), timeout=3.0) as s:
            query = b"?status\x00"
            body = b"\x00\x00\x00\x00\x00" + query
            frame = b"\x00\x83" + struct.pack(">H", len(body)) + body
            s.sendall(frame)
            hdr = recv_exact(s, 4)
            kind, length = struct.unpack(">HH", hdr)
            if length:
                _ = recv_exact(s, length)
            return kind == 0x0083
    except OSError:
        return False


def find_default_dmrun() -> Path:
    repo = Path(__file__).resolve().parents[1]
    for candidate in [
        repo / "server/target/fast-release/dmrun",
        repo / "server/target/release/dmrun",
    ]:
        if candidate.is_file():
            return candidate.resolve()
    which = shutil.which("dmrun")
    if which:
        return Path(which).resolve()
    raise ValueError("dmrun binary not found; pass --dmrun <path>")


# ---------------------------------------------------------------------------
# Main endurance runner
# ---------------------------------------------------------------------------

def run_endurance(args: argparse.Namespace) -> dict[str, Any]:
    dmrun = args.dmrun.resolve(strict=True) if args.dmrun else find_default_dmrun()
    dme = args.dme.resolve(strict=True)
    http_port = args.http_port or pick_free_port()
    native_port = args.native_port or pick_free_port()
    while native_port == http_port:
        native_port = pick_free_port()

    base_url = f"http://127.0.0.1:{http_port}"
    env = os.environ.copy()
    env.pop("DMRUN_ADMIN_TOKEN", None)
    if args.metrics_token:
        env["DMRUN_METRICS_TOKEN"] = args.metrics_token
    else:
        env.pop("DMRUN_METRICS_TOKEN", None)
    metrics_headers = {"Authorization": f"Bearer {args.metrics_token}"} if args.metrics_token else {}

    cmd = [
        str(dmrun),
        "run",
        str(dme),
        "--http",
        str(http_port),
        "--byond-native",
        str(native_port),
        "--byond-topic",
        str(native_port),
        *args.extra_arg,
    ]

    started_wall = time.time()
    started_mono = time.monotonic()
    samples: list[dict[str, Any]] = []
    round_reports: list[dict[str, Any]] = []
    metrics_scrapes_ok = 0
    metrics_scrapes_failed = 0
    topic_probes_ok = 0
    slow_clients_opened = 0
    slow_clients_reaped_rounds = 0
    reboots_verified = 0
    total_ws_sessions = 0
    total_ws_views = 0
    total_ws_pongs = 0
    total_native_sessions = 0
    total_native_frames = 0
    auth_401_verified = not bool(args.metrics_token)

    proc = subprocess.Popen(
        cmd,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        encoding="utf-8",
        errors="replace",
    )

    # A full stderr pipe stalls the server. Drain continuously without retaining
    # player logs. Diagnostic lines can duplicate a single DM error, so keep
    # them separate from the server counter.
    diagnostic_lines = 0

    def drain_stderr() -> None:
        nonlocal diagnostic_lines
        assert proc.stderr is not None
        with proc.stderr:
            for line in proc.stderr:
                text = line.lower()
                if "runtime error" in text or "panicked at" in text or "[world.log] runtime in " in text:
                    diagnostic_lines += 1

    reader = threading.Thread(target=drain_stderr, daemon=True)
    reader.start()

    try:
        initial_status = wait_for_status(base_url, prev_boot=None, timeout=30.0)
        current_boot = int(initial_status["boot"])

        # If a metrics token is configured, verify unauthenticated scrape returns 401.
        if args.metrics_token:
            unauth_code, _ = http_request(f"{base_url}/metrics", timeout=3.0)
            auth_401_verified = unauth_code == 401

        # Baseline idle sample before players join.
        baseline_proc = sample_proc_pid(proc.pid)
        code, mtext = http_request(f"{base_url}/metrics", headers=metrics_headers, timeout=3.0)
        if code != 200:
            raise RuntimeError(f"initial /metrics scrape failed with HTTP {code}")
        baseline_metrics = parse_prometheus(mtext)
        metrics_scrapes_ok += 1

        per_round_budget = max(4.0, args.duration / max(1, args.rounds))

        for round_idx in range(1, args.rounds + 1):
            round_start = time.monotonic()
            round_stop = threading.Event()
            round_errors = int(baseline_metrics.get("dmrun_runtime_errors_total", 0)) if round_idx == 1 else 0

            # Spawn mixed WebSocket + BYOND native bots.
            ws_bots = [
                WsBot("127.0.0.1", http_port, f"SoakWS{round_idx}_{i}", round_stop)
                for i in range(args.ws_clients)
            ]
            native_bots = [
                NativeByondBot("127.0.0.1", native_port, round_idx * 100 + i, round_stop)
                for i in range(args.native_clients)
            ]
            for b in ws_bots:
                b.start()
            for b in native_bots:
                b.start()

            # Spawn slow/stalled WS clients + one half-open TCP socket.
            slow_sockets: list[MiniWebSocket] = []
            half_open: socket.socket | None = None
            for i in range(args.slow_clients):
                try:
                    sws = MiniWebSocket("127.0.0.1", http_port, f"/?key=Slow{round_idx}_{i}&locale=en", timeout=5.0)
                    slow_sockets.append(sws)
                    slow_clients_opened += 1
                except OSError:
                    pass
            try:
                half_open = socket.create_connection(("127.0.0.1", http_port), timeout=2.0)
                half_open.sendall(b"GET /status HTTP/1.1\r\n")
            except OSError:
                half_open = None

            # Wait briefly so slow clients enter the world, then abruptly drop them halfway through.
            slow_dropped = False
            drop_at = round_start + min(3.0, per_round_budget * 0.4)
            round_end = round_start + per_round_budget
            max_players_round = 0
            max_ws_round = 0
            max_native_round = 0

            while time.monotonic() < round_end:
                if proc.poll() is not None:
                    raise RuntimeError(f"dmrun exited prematurely in round {round_idx} (rc={proc.returncode})")

                now_mono = time.monotonic()
                if not slow_dropped and now_mono >= drop_at:
                    for sws in slow_sockets:
                        sws.close(abrupt=True)
                    slow_sockets.clear()
                    if half_open is not None:
                        try:
                            half_open.close()
                        except OSError:
                            pass
                        half_open = None
                    slow_dropped = True

                # Scrape /metrics and Linux /proc telemetry.
                try:
                    code, body = http_request(f"{base_url}/metrics", headers=metrics_headers, timeout=3.0)
                    if code == 200:
                        m = parse_prometheus(body)
                        round_errors = max(round_errors, int(m.get("dmrun_runtime_errors_total", 0)))
                        metrics_scrapes_ok += 1
                        pinfo = sample_proc_pid(proc.pid)
                        max_players_round = max(max_players_round, int(m.get("dmrun_players_online", 0)))
                        max_ws_round = max(max_ws_round, int(m.get("dmrun_ws_connections_active", 0)))
                        max_native_round = max(max_native_round, int(m.get("dmrun_byond_native_sessions_active", 0)))
                        samples.append({
                            "elapsed_s": round(now_mono - started_mono, 2),
                            "round": round_idx,
                            "up": int(m.get("dmrun_up", 0)),
                            "ticks_total": int(m.get("dmrun_ticks_total", 0)),
                            "tick_overruns_total": int(m.get("dmrun_tick_overruns_total", 0)),
                            "tick_last_ms": m.get("dmrun_tick_duration_ms_last", 0.0),
                            "tick_p95_ms": m.get("dmrun_tick_duration_ms_p95", 0.0),
                            "tick_max_ms": m.get("dmrun_tick_duration_ms_max", 0.0),
                            "players_online": int(m.get("dmrun_players_online", 0)),
                            "ws_active": int(m.get("dmrun_ws_connections_active", 0)),
                            "native_active": int(m.get("dmrun_byond_native_sessions_active", 0)),
                            "http_requests_total": int(m.get("dmrun_http_requests_total", 0)),
                            "runtime_errors_total": int(m.get("dmrun_runtime_errors_total", 0)),
                            "rss_bytes": int(m.get("dmrun_process_rss_bytes", pinfo["rss_bytes"])),
                            "open_fds": int(m.get("dmrun_process_open_fds", pinfo["open_fds"])),
                            "threads": int(m.get("dmrun_process_threads", pinfo["threads"])),
                            "proc_rss_bytes": pinfo["rss_bytes"],
                            "proc_open_fds": pinfo["open_fds"],
                            "proc_threads": pinfo["threads"],
                            "zombie_children": pinfo["zombie_children"],
                        })
                    else:
                        metrics_scrapes_failed += 1
                except OSError:
                    metrics_scrapes_failed += 1

                time.sleep(min(args.sample_interval, max(0.05, round_end - time.monotonic())))

            # Verify plaintext BYOND Topic on the shared native/topic port.
            if probe_byond_topic_plain("127.0.0.1", native_port):
                topic_probes_ok += 1

            # Cleanly close slow sockets if still open, then stop bots and verify complete reap.
            for sws in slow_sockets:
                sws.close(abrupt=True)
            if half_open is not None:
                try:
                    half_open.close()
                except OSError:
                    pass
            round_stop.set()
            for b in ws_bots:
                b.join(timeout=5.0)
            for b in native_bots:
                b.join(timeout=5.0)

            ws_ok = sum(1 for b in ws_bots if b.connected and b.views_received > 0 and b.error is None)
            native_ok = sum(1 for b in native_bots if b.entered_world and b.error is None)
            ws_errors = [b.error for b in ws_bots if b.error]
            native_errors = [b.error for b in native_bots if b.error]
            total_ws_sessions += ws_ok
            total_ws_views += sum(b.views_received for b in ws_bots)
            total_ws_pongs += sum(b.pongs_received for b in ws_bots)
            total_native_sessions += native_ok
            total_native_frames += sum(b.frames_received for b in native_bots)

            drain = wait_for_idle_drain(base_url, metrics_headers, timeout=8.0)
            drained_clean = (
                drain.get("dmrun_ws_connections_active", -1) == 0
                and drain.get("dmrun_byond_native_sessions_active", -1) == 0
                and drain.get("dmrun_players_online", -1) == 0
            )
            if drained_clean:
                slow_clients_reaped_rounds += 1

            round_reports.append({
                "round": round_idx,
                "boot": current_boot,
                "duration_s": round(time.monotonic() - round_start, 2),
                "ws_ok": ws_ok,
                "ws_errors": ws_errors,
                "native_ok": native_ok,
                "native_errors": native_errors,
                "peak_players": max_players_round,
                "peak_ws_active": max_ws_round,
                "peak_native_active": max_native_round,
                "drained_clean": drained_clean,
                "post_drain_open_fds": int(drain.get("dmrun_process_open_fds", 0)),
                "post_drain_rss_mib": round(drain.get("dmrun_process_rss_bytes", 0.0) / (1024 * 1024), 2),
                "ticks_total": int(drain.get("dmrun_ticks_total", 0)),
                "tick_overruns_total": int(drain.get("dmrun_tick_overruns_total", 0)),
                "runtime_errors_total": max(round_errors, int(drain.get("dmrun_runtime_errors_total", 0))),
            })

            # Trigger real world.Reboot() between rounds.
            if round_idx < args.rounds:
                reboot_code, reboot_body = http_request(
                    f"{base_url}/admin/reboot",
                    method="POST",
                    headers={"Host": f"127.0.0.1:{http_port}"},
                    timeout=5.0,
                )
                if reboot_code != 200:
                    raise RuntimeError(f"POST /admin/reboot failed in round {round_idx}: HTTP {reboot_code} {reboot_body}")
                next_status = wait_for_status(base_url, prev_boot=current_boot, timeout=30.0)
                new_boot = int(next_status["boot"])
                if new_boot <= current_boot:
                    raise RuntimeError(f"reboot did not advance boot timestamp ({current_boot} -> {new_boot})")
                current_boot = new_boot
                reboots_verified += 1

        final_drain = wait_for_idle_drain(base_url, metrics_headers, timeout=8.0)
        final_proc = sample_proc_pid(proc.pid)
    finally:
        # Always stop and reap the child process cleanly so zero dmrun processes remain.
        if proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(timeout=10.0)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=5.0)
        else:
            proc.wait(timeout=5.0)
        reader.join(timeout=5.0)

    elapsed_total = round(time.monotonic() - started_mono, 2)
    rss_values_mib = [s["rss_bytes"] / (1024 * 1024) for s in samples] or [0.0]
    fd_values = [s["open_fds"] for s in samples] or [0]
    thread_values = [s["threads"] for s in samples] or [0]
    p95_values = [s["tick_p95_ms"] for s in samples] or [0.0]
    max_tick_values = [s["tick_max_ms"] for s in samples] or [0.0]
    zombies_max = max((s["zombie_children"] for s in samples), default=0)
    zombies_max = max(zombies_max, final_proc["zombie_children"])
    # world.Reboot() execs a new process image and resets the counter each round.
    if round_reports:
        round_reports[-1]["runtime_errors_total"] = max(
            round_reports[-1]["runtime_errors_total"], int(final_drain.get("dmrun_runtime_errors_total", 0))
        )
    metrics_runtime_errors = sum(r["runtime_errors_total"] for r in round_reports)
    total_ticks_all_rounds = sum(r["ticks_total"] for r in round_reports)
    total_overruns_all_rounds = sum(r["tick_overruns_total"] for r in round_reports)
    overrun_ratio = total_overruns_all_rounds / max(1, total_ticks_all_rounds)

    baseline_rss_mib = baseline_metrics.get("dmrun_process_rss_bytes", baseline_proc["rss_bytes"]) / (1024 * 1024)
    final_rss_mib = final_drain.get("dmrun_process_rss_bytes", final_proc["rss_bytes"]) / (1024 * 1024)
    rss_growth_mib = round(final_rss_mib - baseline_rss_mib, 2)
    baseline_fds = int(baseline_metrics.get("dmrun_process_open_fds", baseline_proc["open_fds"]))
    final_fds = int(final_drain.get("dmrun_process_open_fds", final_proc["open_fds"]))
    fd_growth = final_fds - baseline_fds

    checks = {
        "rounds_completed": len(round_reports) == args.rounds,
        "reboots_verified": reboots_verified == max(0, args.rounds - 1),
        "ws_sessions_passed": total_ws_sessions == args.rounds * args.ws_clients,
        "native_sessions_passed": total_native_sessions == args.rounds * args.native_clients,
        "topic_probes_passed": topic_probes_ok == args.rounds,
        "slow_clients_reaped_every_round": slow_clients_reaped_rounds == args.rounds,
        "metrics_auth_enforced": auth_401_verified,
        "zero_metrics_scrape_failures": metrics_scrapes_failed == 0,
        "stderr_drained": not reader.is_alive(),
        "runtime_counter_present": "dmrun_runtime_errors_total" in baseline_metrics,
        "zero_runtime_errors": diagnostic_lines == 0 and metrics_runtime_errors == 0,
        "zero_zombie_children": zombies_max == 0,
        "fd_growth_within_budget": fd_growth <= args.max_fd_growth,
        "rss_growth_within_budget": rss_growth_mib <= args.max_rss_growth_mib,
        "overrun_ratio_within_budget": overrun_ratio <= args.max_overrun_ratio,
    }
    passed = all(checks.values())

    report = {
        "schema": "dmrun-endurance-report/v1",
        "status": "PASS" if passed else "FAIL",
        "started_at": int(started_wall),
        "elapsed_seconds": elapsed_total,
        "config": {
            "dmrun": str(dmrun),
            "dme": str(dme),
            "target_duration_s": args.duration,
            "rounds": args.rounds,
            "ws_clients": args.ws_clients,
            "native_clients": args.native_clients,
            "slow_clients": args.slow_clients,
            "sample_interval_s": args.sample_interval,
            "metrics_token_enabled": bool(args.metrics_token),
        },
        "summary": {
            "rounds_completed": len(round_reports),
            "reboots_verified": reboots_verified,
            "ws_sessions_succeeded": total_ws_sessions,
            "ws_views_received": total_ws_views,
            "ws_pongs_received": total_ws_pongs,
            "native_sessions_succeeded": total_native_sessions,
            "native_frames_received": total_native_frames,
            "topic_probes_ok": topic_probes_ok,
            "slow_clients_opened": slow_clients_opened,
            "slow_clients_reaped_rounds": slow_clients_reaped_rounds,
            "metrics_scrapes_ok": metrics_scrapes_ok,
            "metrics_scrapes_failed": metrics_scrapes_failed,
            "total_ticks_across_rounds": total_ticks_all_rounds,
            "total_tick_overruns": total_overruns_all_rounds,
            "tick_overrun_ratio": round(overrun_ratio, 5),
            "tick_p95_ms_max": round(max(p95_values), 3),
            "tick_max_ms_peak": round(max(max_tick_values), 3),
            "baseline_rss_mib": round(baseline_rss_mib, 2),
            "peak_rss_mib": round(max(rss_values_mib), 2),
            "final_idle_rss_mib": round(final_rss_mib, 2),
            "rss_growth_mib": rss_growth_mib,
            "baseline_open_fds": baseline_fds,
            "peak_open_fds": max(fd_values),
            "final_idle_open_fds": final_fds,
            "fd_growth": fd_growth,
            "peak_threads": max(thread_values),
            "final_idle_threads": int(final_drain.get("dmrun_process_threads", final_proc["threads"])),
            "zombie_children_max": zombies_max,
            "runtime_errors": metrics_runtime_errors,
            "runtime_diagnostic_lines": diagnostic_lines,
        },
        "checks": checks,
        "rounds": round_reports,
        "samples_count": len(samples),
        "samples": samples,
    }
    return report


def render_markdown(report: dict[str, Any]) -> str:
    s = report["summary"]
    cfg = report["config"]
    lines = [
        f"# DMRun Endurance Soak Report ({report['status']})",
        "",
        f"- **World**: `{cfg['dme']}`",
        f"- **Binary**: `{cfg['dmrun']}`",
        f"- **Elapsed**: `{report['elapsed_seconds']}s` (target `{cfg['target_duration_s']}s`, `{cfg['rounds']}` rounds)",
        f"- **Concurrency**: `{cfg['ws_clients']}` WS + `{cfg['native_clients']}` BYOND 516 native + `{cfg['slow_clients']}` slow/abrupt clients per round",
        "",
        "## Summary Metrics",
        "",
        "| Metric | Value |",
        "| --- | --- |",
        f"| Status | **{report['status']}** |",
        f"| Rounds / Reboots Verified | `{s['rounds_completed']}` / `{s['reboots_verified']}` |",
        f"| WS Sessions / Views / Pongs | `{s['ws_sessions_succeeded']}` / `{s['ws_views_received']}` / `{s['ws_pongs_received']}` |",
        f"| BYOND Native Sessions / Frames | `{s['native_sessions_succeeded']}` / `{s['native_frames_received']}` |",
        f"| BYOND Topic Probes OK | `{s['topic_probes_ok']}` |",
        f"| Slow Clients Opened / Clean-Reap Rounds | `{s['slow_clients_opened']}` / `{s['slow_clients_reaped_rounds']}` |",
        f"| Prometheus Scrapes OK / Failed | `{s['metrics_scrapes_ok']}` / `{s['metrics_scrapes_failed']}` |",
        f"| Total Ticks / Overruns (Ratio) | `{s['total_ticks_across_rounds']}` / `{s['total_tick_overruns']}` (`{s['tick_overrun_ratio']:.4%}`) |",
        f"| Tick P95 Max / Single-Tick Peak | `{s['tick_p95_ms_max']} ms` / `{s['tick_max_ms_peak']} ms` |",
        f"| RSS Baseline / Peak / Final Idle (Delta) | `{s['baseline_rss_mib']} MiB` / `{s['peak_rss_mib']} MiB` / `{s['final_idle_rss_mib']} MiB` (`{s['rss_growth_mib']:+.2f} MiB`) |",
        f"| Open FDs Baseline / Peak / Final Idle (Delta) | `{s['baseline_open_fds']}` / `{s['peak_open_fds']}` / `{s['final_idle_open_fds']}` (`{s['fd_growth']:+d}`) |",
        f"| Peak / Final Threads | `{s['peak_threads']}` / `{s['final_idle_threads']}` |",
        f"| Zombie Children Max | `{s['zombie_children_max']}` |",
        f"| DM Runtime Errors / Diagnostic Lines | `{s['runtime_errors']}` / `{s['runtime_diagnostic_lines']}` |",
        "",
        "## Per-Round Breakdown",
        "",
        "| Round | Boot | Duration (s) | WS OK | Native OK | Peak Players | Drained Clean | Post-Drain FDs | Post-Drain RSS (MiB) | Ticks | Overruns |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for r in report["rounds"]:
        lines.append(
            f"| {r['round']} | `{r['boot']}` | {r['duration_s']} | {r['ws_ok']} | {r['native_ok']} | "
            f"{r['peak_players']} | {r['drained_clean']} | {r['post_drain_open_fds']} | {r['post_drain_rss_mib']} | "
            f"{r['ticks_total']} | {r['tick_overruns_total']} |"
        )
    lines.extend(["", "## Assertions", ""])
    for k, ok in report["checks"].items():
        lines.append(f"- [{'x' if ok else ' '}] `{k}`")
    lines.append("")
    return "\n".join(lines)


def main() -> None:
    repo = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dmrun", type=Path, default=None, help="Path to dmrun binary")
    parser.add_argument("--dme", type=Path, default=repo / "examples/hello/hello.dme", help="Target .dme world")
    parser.add_argument("--duration", type=float, default=36.0, help="Total soak duration in seconds (e.g. 86400 for 24h)")
    parser.add_argument("--rounds", type=int, default=3, help="Number of rounds (triggers rounds-1 world.Reboot() restarts)")
    parser.add_argument("--ws-clients", type=int, default=4, help="Active WebSocket clients per round")
    parser.add_argument("--native-clients", type=int, default=2, help="Active BYOND 516 native clients per round")
    parser.add_argument("--slow-clients", type=int, default=2, help="Slow/abrupt-drop WS clients per round")
    parser.add_argument("--sample-interval", type=float, default=1.5, help="Telemetry sampling interval in seconds")
    parser.add_argument("--http-port", type=int, default=0, help="HTTP/WS port (0 = auto ephemeral)")
    parser.add_argument("--native-port", type=int, default=0, help="BYOND native/topic port (0 = auto ephemeral)")
    parser.add_argument("--metrics-token", type=str, default=None, help="Optional DMRUN_METRICS_TOKEN Bearer auth test")
    parser.add_argument("--extra-arg", action="append", default=[], help="Extra argument forwarded to `dmrun run`")
    parser.add_argument("--json-out", type=Path, default=None, help="Write JSON report to this path")
    parser.add_argument("--md-out", type=Path, default=None, help="Write Markdown report to this path")
    parser.add_argument("--max-fd-growth", type=int, default=16)
    parser.add_argument("--max-rss-growth-mib", type=float, default=128.0)
    parser.add_argument("--max-overrun-ratio", type=float, default=0.15)
    args = parser.parse_args()

    try:
        report = run_endurance(args)
    except Exception as exc:
        print(f"endurance test failed: {exc}", file=sys.stderr)
        sys.exit(1)

    md = render_markdown(report)
    if args.json_out:
        args.json_out.parent.mkdir(parents=True, exist_ok=True)
        args.json_out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    if args.md_out:
        args.md_out.parent.mkdir(parents=True, exist_ok=True)
        args.md_out.write_text(md, encoding="utf-8")

    print(md)
    if report["status"] != "PASS":
        print(json.dumps({"checks": report["checks"], "summary": report["summary"]}, indent=2), file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
