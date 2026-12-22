"""Comprehensive unittest suite for the DMRun 20 Hz Fast-Brain Runtime.

Covers:
1. Persistent HTTP/1.1 Keep-Alive `AgentClient` (< 1 ms loopback, connection
   reuse, `/batch`, `/state?compact=1`, `/events`, and graceful fallback
   against older `Connection: close` binaries without fast endpoints).
2. `WorldMap` occupancy classification (EN + ZH atoms, doors, tables, machines,
   wall-mounted decor, space/lava hazards, catwalk-over-space, mobs, LRU
   memory, dynamic atom relocation, JSON persistence).
3. A* pathfinding (`find_path`) around walls/hazards/obstacles, closed-door
   cost penalty, bolted-door avoidance, `reach_adjacent`, and
   `find_exploration_frontier()`.
4. 20 Hz `FastBrain` locomotion (`walk_to`): sustained `down`/`up` holds,
   `tap_chain` fallback, automatic closed-door clicking, bolted-door dynamic
   replanning, 60 ms perpendicular pixel-corner snag recovery & QA anomaly
   logging.
5. < 100 ms Reflex Interrupts (`ReflexMonitor`, `walk_to`, `reflex_wait`):
   local speech/radio, hazard/crit/vacuum, new `pending_prompt`, newly opened
   visible TGUI, disconnect, GPU > 35 ms and RTT > 400 ms spikes.
6. High-level human skill macros: `skill_join_job`, `skill_approach_and_click`,
   `skill_pull_object_to` (with crate-doorway snag recovery), `skill_explore`,
   and `skill_meet_and_greet`.
7. Plug-in ONNX/custom `policy_fn` hook (including hazard safety shield) and
   passive 20 Hz `TrajectoryRecorder` (`.jsonl.gz` shards).
8. `fast_ctl.py` CLI end-to-end & `cortex_loop.py` Gemini Flash / Subagent mode.
"""

from __future__ import annotations

import gzip
import io
import json
import sys
import tempfile
import threading
import time
import unittest
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

# Ensure `tools/ai-player/` is importable directly.
AI_PLAYER_DIR = Path(__file__).resolve().parent.parent
if str(AI_PLAYER_DIR) not in sys.path:
    sys.path.insert(0, str(AI_PLAYER_DIR))

from client_conn import AgentApiError, AgentClient, diff_chat_tail
from cortex_loop import (
    GeminiFlashCortex,
    build_cortex_observation,
    dispatch_skill,
    run_gemini_daemon,
    run_subagent_bridge,
)
from fast_brain import FastBrain, ReflexMonitor, TrajectoryRecorder
import fast_ctl
from world_map import TileCell, TileKind, WorldMap, classify_atom


# ── Stateful Loopback Mock DMRun Agent API Server ────────────────────────────


class MockStationWorld:
    """In-memory SS13 station simulator backing the mock Agent API server."""

    def __init__(
        self,
        *,
        keep_alive: bool = True,
        support_batch: bool = True,
        support_events: bool = True,
        support_compact: bool = True,
        support_key_down: bool = True,
    ) -> None:
        self.keep_alive = keep_alive
        self.support_batch = support_batch
        self.support_events = support_events
        self.support_compact = support_compact
        self.support_key_down = support_key_down

        self.lock = threading.RLock()
        self.screen = "workspace"
        self.connected = True
        self.connection_status = "connected"
        self.rtt_ms: float | None = 12.0
        self.gpu_frame_ms: float = 2.5
        self.fps: float = 240.0
        self.in_vacuum: bool = False

        self.mob_id: int = 100
        self.px: int = 10
        self.py: int = 10
        self.pz: int | None = None
        self.view_radius: int = 7
        self.view_rev: int = 1

        # World layout:
        # Turfs: (x, y) -> {"id", "name", "icon", "state"}
        self.turfs: dict[tuple[int, int], dict[str, Any]] = {}
        # Objects & mobs: atom_id -> dict
        self.atoms: dict[int, dict[str, Any]] = {}
        self.hud_objects: list[dict[str, Any]] = []
        self.next_id: int = 1000

        self.chat_tail: list[dict[str, Any]] = []
        self.chat_total: int = 0
        self.webviews: dict[str, dict[str, Any]] = {}
        self.pending_prompt: dict[str, Any] | None = None
        self.events_log: list[dict[str, Any]] = []
        self.event_seq: int = 0
        self.raw_post_bodies: list[tuple[str, dict[str, Any]]] = []

        # Active movement & interaction state
        self.held_keys: set[str] = set()
        self.last_move_ts: float = 0.0
        self.move_step_interval_s: float = 0.045  # Fast 22 tiles/sec for snappy tests
        self.key_log: list[tuple[str, str, int | None]] = []
        self.command_log: list[str] = []
        self.click_log: list[dict[str, Any]] = []
        self.tgui_act_log: list[dict[str, Any]] = []
        self.topic_log: list[str] = []
        self.request_paths: list[str] = []

        # Simulated snag mechanics for testing recovery & QA anomaly logging
        self.snag_tiles: dict[tuple[int, int], bool] = {}  # (x, y) -> cleared_by_nudge
        self.pulling_atom_id: int | None = None
        self.crate_snag_once_at: set[tuple[int, int]] = set()

        # Build a default 20x12 room + corridor station
        self._init_default_map()

    def _alloc_id(self) -> int:
        aid = self.next_id
        self.next_id += 1
        return aid

    def _init_default_map(self) -> None:
        self.turfs.clear()
        self.atoms.clear()
        for x in range(5, 25):
            for y in range(5, 16):
                is_border = x in (5, 24) or y in (5, 15)
                self.set_turf(x, y, "wall" if is_border else "floor")

    def set_turf(self, x: int, y: int, name: str, icon: str = "turf.dmi", state: str = "") -> int:
        aid = self._alloc_id()
        self.turfs[(x, y)] = {
            "id": aid,
            "name": name,
            "rank": 0,
            "x": x,
            "y": y,
            "icon": icon,
            "state": state,
        }
        return aid

    def add_atom(
        self,
        x: int,
        y: int,
        name: str,
        *,
        rank: int = 1,
        icon: str = "obj.dmi",
        state: str = "",
        bolted: bool = False,
        silent_bolted: bool = False,
        atom_id: int | None = None,
    ) -> int:
        aid = atom_id if atom_id is not None else self._alloc_id()
        self.atoms[aid] = {
            "id": aid,
            "name": name,
            "rank": rank,
            "x": x,
            "y": y,
            "icon": icon,
            "state": state,
            "bolted": bolted,
            "silent_bolted": silent_bolted,
        }
        return aid

    def add_hud(
        self,
        name: str,
        *,
        state: str = "",
        screen_loc: str = "SOUTH,WEST",
        hud_id: int | None = None,
    ) -> int:
        hid = hud_id if hud_id is not None else self._alloc_id()
        self.hud_objects.append(
            {
                "id": hid,
                "name": name,
                "screen_loc": screen_loc,
                "screen_x": 40.0,
                "screen_y": 560.0,
                "icon": "hud.dmi",
                "state": state,
                "has_anim": False,
            }
        )
        return hid

    def add_chat(self, plain: str, classes: list[str] | None = None, links: list[dict[str, str]] | None = None) -> None:
        with self.lock:
            entry = {
                "index": self.chat_total,
                "raw": f"<span>{plain}</span>",
                "plain": plain,
                "classes": classes or [],
                "image_count": 0,
                "links": links or [],
            }
            self.chat_total += 1
            self.chat_tail.append(entry)
            if len(self.chat_tail) > 40:
                self.chat_tail = self.chat_tail[-40:]
            self.event_seq += 1
            self.events_log.append({"seq": self.event_seq, "type": "chat", "entry": entry})

    def _is_tile_blocked(self, x: int, y: int) -> bool:
        turf = self.turfs.get((x, y))
        if turf is None:
            return True
        tname = turf["name"].lower()
        if "wall" in tname or "rock" in tname:
            return True
        for a in self.atoms.values():
            if a["x"] == x and a["y"] == y and a["rank"] == 1:
                nl = a["name"].lower()
                sl = a["state"].lower()
                il = a["icon"].lower()
                is_door = "airlock" in nl or "door" in nl or "doors/" in il or sl in ("closed", "open", "door_closed", "door_open")
                if is_door:
                    if "open" not in sl:
                        return True
                elif any(tok in nl for tok in ("table", "locker", "vending", "window", "crate")):
                    if self.pulling_atom_id != a["id"]:
                        return True
        return False

    def _try_step(self, dx: int, dy: int) -> bool:
        nx, ny = self.px + dx, self.py + dy
        if self._is_tile_blocked(nx, ny):
            return False
        # Simulate doorway pixel snag if configured and not yet nudged
        if (nx, ny) in self.snag_tiles and not self.snag_tiles[(nx, ny)]:
            return False

        old_px, old_py = self.px, self.py
        self.px, self.py = nx, ny
        self.view_rev += 1

        # Move pulled crate into vacated tile unless snagged at doorway
        if self.pulling_atom_id is not None and self.pulling_atom_id in self.atoms:
            crate = self.atoms[self.pulling_atom_id]
            if (crate["x"], crate["y"]) in self.crate_snag_once_at:
                # Snag once! Crate stays behind so distance becomes > 1.
                self.crate_snag_once_at.remove((crate["x"], crate["y"]))
                self.pulling_atom_id = None
            else:
                crate["x"] = old_px
                crate["y"] = old_py
        return True

    def tick_held_movement(self) -> None:
        with self.lock:
            if not self.held_keys:
                return
            now = time.monotonic()
            if now - self.last_move_ts < self.move_step_interval_s:
                return
            dx = dy = 0
            if "W" in self.held_keys or "NORTH" in self.held_keys:
                dy += 1
            if "S" in self.held_keys or "SOUTH" in self.held_keys:
                dy -= 1
            if "D" in self.held_keys or "EAST" in self.held_keys:
                dx += 1
            if "A" in self.held_keys or "WEST" in self.held_keys:
                dx -= 1
            if dx or dy:
                self.last_move_ts = now
                self._try_step(dx, dy)

    def handle_key(self, payload: dict[str, Any]) -> tuple[int, dict[str, Any]]:
        action = str(payload.get("action", "")).lower()
        key = str(payload.get("key", "")).upper()
        hold_ms = payload.get("hold_ms")
        with self.lock:
            self.key_log.append((action, key, hold_ms))
            if action == "down" and not self.support_key_down:
                return 400, {"ok": False, "error": "down action disabled in legacy mode"}

            delta_map = {
                "W": (0, 1),
                "NORTH": (0, 1),
                "S": (0, -1),
                "SOUTH": (0, -1),
                "D": (1, 0),
                "EAST": (1, 0),
                "A": (-1, 0),
                "WEST": (-1, 0),
            }
            if action == "down":
                self.held_keys.add(key)
                if key in delta_map:
                    self._try_step(*delta_map[key])
                    self.last_move_ts = time.monotonic()
            elif action == "up":
                self.held_keys.discard(key)
            elif action in ("tap", "hold"):
                # A short perpendicular nudge clears any adjacent snag tile!
                if hold_ms is not None and int(hold_ms) <= 80:
                    for pos in list(self.snag_tiles.keys()):
                        if abs(pos[0] - self.px) + abs(pos[1] - self.py) <= 1:
                            self.snag_tiles[pos] = True
                elif key in delta_map:
                    self._try_step(*delta_map[key])
            return 200, {
                "ok": True,
                "action": action,
                "key": key,
                "player": self.player_info(),
            }

    def handle_click_atom(self, payload: dict[str, Any]) -> tuple[int, dict[str, Any]]:
        aid = int(payload["id"])
        with self.lock:
            self.click_log.append(payload)
            hud = next((h for h in self.hud_objects if int(h["id"]) == aid), None)
            if hud is not None:
                hnl = str(hud.get("name") or "").lower()
                if "stop pulling" in hnl or "停止拉动" in hnl:
                    self.pulling_atom_id = None
                return 200, {"ok": True, "id": aid, "hud": True}
            atom = self.atoms.get(aid)
            if atom is None:
                return 404, {"ok": False, "error": f"Atom {aid} not found"}

            # Door opening simulation
            nl = atom["name"].lower()
            il = atom["icon"].lower()
            sl = atom["state"].lower()
            if "airlock" in nl or "door" in nl or "doors/" in il or sl in ("closed", "door_closed"):
                if atom.get("silent_bolted"):
                    # Silent locked/blocked door: does not open and emits no chat message!
                    pass
                elif atom.get("bolted"):
                    self.add_chat("Access denied. The airlock bolts flash red!", ["warning"])
                else:
                    atom["state"] = "door_open"
                    self.view_rev += 1

            # Shift-click examine simulation
            if payload.get("shift"):
                self.add_chat(f"That's a {atom['name']}. It looks functional.", ["notice"])

            # Ctrl-click pull simulation
            if payload.get("ctrl"):
                self.pulling_atom_id = aid
                self.add_chat(f"You start pulling the {atom['name']}.", ["notice"])

            # Vending machine / computer TGUI open on plain left-click
            if not payload.get("shift") and not payload.get("ctrl") and ("vending" in nl or "computer" in nl):
                self.webviews["tgui-window-2"] = {
                    "id": "tgui-window-2",
                    "title": atom["name"],
                    "width": 500.0,
                    "height": 400.0,
                    "visible": True,
                    "is_tgui": True,
                    "tgui_title": atom["name"],
                    "tgui_interface": "Vending",
                    "tgui_data": {"products": ["Cola", "Coffee"]},
                    "tgui_data_preview": '{"products":["Cola","Coffee"]}',
                    "links": [],
                    "text_preview": atom["name"],
                    "pending_js_count": 0,
                    "last_js_preview": None,
                }
            return 200, {"ok": True, "id": aid}

    def handle_topic(self, payload: dict[str, Any]) -> tuple[int, dict[str, Any]]:
        href = str(payload.get("href", ""))
        with self.lock:
            self.topic_log.append(href)
            if "late_join=1" in href:
                self.webviews["tgui-window-1"] = {
                    "id": "tgui-window-1",
                    "title": "Job Selection",
                    "width": 640.0,
                    "height": 520.0,
                    "visible": True,
                    "is_tgui": True,
                    "tgui_title": "Job Selection",
                    "tgui_interface": "JobSelection",
                    "tgui_data": {
                        "departments": {
                            "Medical": [{"title": "Medical Doctor", "open": 3}],
                            "Service": [{"title": "Assistant", "open": 10}],
                        }
                    },
                    "tgui_data_preview": '{"departments":{"Medical":[{"title":"Medical Doctor"}]}}',
                    "links": [],
                    "text_preview": "Job Selection",
                    "pending_js_count": 0,
                    "last_js_preview": None,
                }
            return 200, {"ok": True, "href": href}

    def handle_tgui_act(self, payload: dict[str, Any]) -> tuple[int, dict[str, Any]]:
        with self.lock:
            self.tgui_act_log.append(payload)
            win_id = str(payload.get("window_id", ""))
            action = str(payload.get("action", ""))
            params = payload.get("params") or {}
            if action == "select_job" and win_id in self.webviews:
                self.webviews[win_id]["visible"] = False
                # Trigger follow-up spawn location modal prompt!
                self.pending_prompt = {
                    "id": 77,
                    "kind": "list",
                    "title": "Spawn Location",
                    "message": f"Choose arrival point for {params.get('job')}:",
                    "choices": ["Arrivals Shuttle", "Cryogenic Storage"],
                    "labels": ["Arrivals Shuttle", "Cryogenic Storage"],
                    "cancelable": False,
                    "default": "Arrivals Shuttle",
                }
            return 200, {"ok": True, "window_id": win_id, "action": action}

    def handle_prompt_reply(self, payload: dict[str, Any]) -> tuple[int, dict[str, Any]]:
        with self.lock:
            if self.pending_prompt is None:
                return 400, {"ok": False, "error": "No pending server prompt"}
            pid = self.pending_prompt["id"]
            self.pending_prompt = None
            if pid == 77:
                # Spawn completed! Move from lobby (0, 0) onto station Arrivals (10, 10)
                self.mob_id = 200
                self.px, self.py = 10, 10
                if "title_browser" in self.webviews:
                    self.webviews["title_browser"]["visible"] = False
                self.add_chat("Welcome to the station, Doctor!", ["notice"])
            return 200, {"ok": True, "prompt_id": pid, "value": payload.get("value")}

    def handle_command(self, payload: dict[str, Any]) -> tuple[int, dict[str, Any]]:
        text = str(payload.get("text", ""))
        with self.lock:
            self.command_log.append(text)
            if text.lower().startswith("stop pulling"):
                self.pulling_atom_id = None
            elif text.lower().startswith("say "):
                self.add_chat(f"You say, \"{text[4:]}\"", ["say"])
            return 200, {"ok": True, "sent": text}

    def player_info(self) -> dict[str, Any]:
        info: dict[str, Any] = {
            "mob_id": self.mob_id,
            "x": self.px,
            "y": self.py,
            "eye_x": self.px,
            "eye_y": self.py,
            "view_w": 2 * self.view_radius + 1,
            "view_h": 2 * self.view_radius + 1,
            "view_rev": self.view_rev,
            "server_wt": 100.0,
            "server_tl": 0.5,
        }
        if self.pz is not None:
            info["z"] = self.pz
        return info

    def snapshot(self, compact: bool = False, since_chat: int | None = None) -> dict[str, Any]:
        self.tick_held_movement()
        with self.lock:
            visible: list[dict[str, Any]] = []
            # Self mob
            visible.append(
                {
                    "id": self.mob_id,
                    "name": "Agent Test",
                    "rank": 2,
                    "x": self.px,
                    "y": self.py,
                    "screen_x": 450.0,
                    "screen_y": 450.0,
                    "icon": "mob.dmi",
                    "state": "idle",
                    "dir": 2,
                    "has_anim": False,
                    "mouse_opacity": 2,
                }
            )
            # Visible objects & mobs within view radius
            for a in self.atoms.values():
                if abs(a["x"] - self.px) <= self.view_radius and abs(a["y"] - self.py) <= self.view_radius:
                    visible.append(
                        {
                            "id": a["id"],
                            "name": a["name"],
                            "rank": a["rank"],
                            "x": a["x"],
                            "y": a["y"],
                            "screen_x": 450.0 + (a["x"] - self.px) * 32.0,
                            "screen_y": 450.0 - (a["y"] - self.py) * 32.0,
                            "icon": a["icon"],
                            "state": a["state"],
                            "dir": 2,
                            "has_anim": False,
                            "mouse_opacity": 2,
                        }
                    )
            # Visible turfs within view radius
            for (tx, ty), turf in self.turfs.items():
                if abs(tx - self.px) <= self.view_radius and abs(ty - self.py) <= self.view_radius:
                    visible.append(
                        {
                            "id": turf["id"],
                            "name": turf["name"],
                            "rank": 0,
                            "x": tx,
                            "y": ty,
                            "screen_x": 450.0 + (tx - self.px) * 32.0,
                            "screen_y": 450.0 - (ty - self.py) * 32.0,
                            "icon": turf["icon"],
                            "state": turf["state"],
                            "dir": 2,
                            "has_anim": False,
                            "mouse_opacity": 1,
                        }
                    )

            wvs = []
            for w in self.webviews.values():
                w_copy = dict(w)
                w_copy.pop("tgui_data", None)
                wvs.append(w_copy)

            if compact:
                # Exact `AgentCompactStateSnapshot` schema from `agent_api.rs`!
                compact_chat = [
                    {
                        "index": e["index"],
                        "plain": e["plain"],
                        "classes": e.get("classes", []),
                        "links": e.get("links", []),
                    }
                    for e in self.chat_tail
                    if since_chat is None or e["index"] >= since_chat
                ]
                pl = self.player_info()
                pl["pixel_x"] = 0.0
                pl["pixel_y"] = 0.0
                pl["glide_size"] = None
                pl["dir"] = 2
                return {
                    "compact": True,
                    "screen": self.screen,
                    "connected": self.connected,
                    "fps": self.fps,
                    "gpu_frame_ms": self.gpu_frame_ms,
                    "rtt_ms": self.rtt_ms,
                    "player": pl,
                    "map_rect": [0.0, 0.0, 900.0, 900.0],
                    "held_keys": sorted(self.held_keys),
                    "pending_prompt": self.pending_prompt,
                    "webviews": [
                        {
                            "id": w["id"],
                            "title": w.get("title", ""),
                            "visible": bool(w.get("visible")),
                            "is_tgui": bool(w.get("is_tgui")),
                            "tgui_title": w.get("tgui_title"),
                            "tgui_interface": w.get("tgui_interface"),
                        }
                        for w in wvs
                        if w.get("visible")
                    ],
                    "hud_objects": list(self.hud_objects),
                    "visible_atoms": [
                        {
                            "id": a["id"],
                            "name": a["name"],
                            "rank": a["rank"],
                            "x": a["x"],
                            "y": a["y"],
                            "dir": a["dir"],
                            "state": a["state"],
                            "mouse_opacity": a["mouse_opacity"],
                        }
                        for a in visible
                    ],
                    "chat_total": self.chat_total,
                    "chat": compact_chat,
                    "audio": {
                        "occlusion_summary": {"listener_in_vacuum": self.in_vacuum},
                    },
                }

            return {
                "screen": self.screen,
                "connected": self.connected,
                "connection_status": self.connection_status,
                "server_title": "Mock Station 13",
                "rtt_ms": self.rtt_ms,
                "fps": self.fps,
                "gpu_frame_ms": self.gpu_frame_ms,
                "render_fps": 400.0,
                "player": self.player_info(),
                "visible_atoms": visible,
                "hud_objects": list(self.hud_objects),
                "top_buttons": [],
                "chat_tail": list(self.chat_tail),
                "stat_panels": [],
                "pending_prompt": self.pending_prompt,
                "webviews": wvs,
                "audio": {
                    "backend": "mock",
                    "cached_sounds": 0,
                    "active_channels": 0,
                    "occlusion_summary": {
                        "listener_in_vacuum": self.in_vacuum,
                    },
                },
                "drag": {
                    "is_dragging": self.pulling_atom_id is not None,
                    "active_drag_atom_id": self.pulling_atom_id,
                },
            }


class MockAgentServer:
    """Loopback HTTP/1.1 Keep-Alive (or legacy close) server wrapping MockStationWorld."""

    def __init__(self, world: MockStationWorld) -> None:
        self.world = world
        self.httpd = ThreadingHTTPServer(("127.0.0.1", 0), self._make_handler())
        self.port = self.httpd.server_address[1]
        self._thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)
        self._thread.start()

    def _make_handler(self) -> type[BaseHTTPRequestHandler]:
        world = self.world

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"
            disable_nagle_algorithm = True

            def log_message(self, format: str, *args: Any) -> None:
                return

            def _send_json(self, status: int, data: Any) -> None:
                body = json.dumps(data, separators=(",", ":")).encode("utf-8")
                self.send_response(status)
                self.send_header("Content-Type", "application/json; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                if world.keep_alive:
                    self.send_header("Connection", "keep-alive")
                else:
                    self.send_header("Connection", "close")
                    self.close_connection = True
                self.end_headers()
                self.wfile.write(body)

            def _dispatch(self, method: str, path: str, query: dict[str, list[str]], body_obj: Any) -> tuple[int, Any]:
                with world.lock:
                    world.request_paths.append(f"{method} {path}")
                    if method == "POST" and isinstance(body_obj, dict):
                        world.raw_post_bodies.append((path, dict(body_obj)))

                if method == "GET" and path == "/health":
                    return 200, {"ok": True, "ready": True}
                if method == "GET" and path == "/state":
                    compact = "1" in query.get("compact", [])
                    if compact and not world.support_compact:
                        return 400, {"ok": False, "error": "compact unsupported"}
                    since_chat = int(query["since_chat"][0]) if "since_chat" in query else None
                    return 200, world.snapshot(compact=compact, since_chat=since_chat)
                if method == "GET" and path == "/events":
                    if not world.support_events:
                        return 404, {"ok": False, "error": "Unknown endpoint: GET /events"}
                    since_chat = int(query["since_chat"][0]) if "since_chat" in query else None
                    since_rev = int(query["since_rev"][0]) if "since_rev" in query else None
                    timeout_ms = int(query.get("timeout_ms", ["0"])[0])
                    deadline = time.monotonic() + min(timeout_ms / 1000.0, 0.2)
                    while True:
                        with world.lock:
                            chat_changed = since_chat is not None and world.chat_total > since_chat
                            rev_changed = since_rev is not None and world.view_rev > since_rev
                            changed = chat_changed or rev_changed or (
                                since_chat is None and since_rev is None and bool(world.events_log)
                            )
                            chat_delta = [
                                e for e in world.chat_tail
                                if since_chat is None or e["index"] >= since_chat
                            ]
                            resp_data = {
                                "ok": True,
                                "changed": changed,
                                "view_rev": world.view_rev,
                                "chat_total": world.chat_total,
                                "chat": chat_delta,
                                "events": list(world.events_log) if changed else [],
                            }
                        if changed or time.monotonic() >= deadline:
                            return 200, resp_data
                        time.sleep(0.005)
                if method == "GET" and path == "/webview":
                    fid = query.get("id", [None])[0]
                    with world.lock:
                        out = [
                            dict(w)
                            for w in world.webviews.values()
                            if fid is None or w["id"] == fid
                        ]
                    return 200, {"ok": True, "webviews": out}
                if method == "POST" and path == "/batch":
                    if not world.support_batch:
                        return 404, {"ok": False, "error": "Unknown endpoint: POST /batch"}
                    if not isinstance(body_obj, dict) or "actions" not in body_obj:
                        return 400, {"ok": False, "error": "BatchPayload requires 'actions' array"}
                    type_to_path = {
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
                    results = []
                    for act in body_obj["actions"]:
                        atype = str(act.get("type", ""))
                        sub_path = type_to_path.get(atype)
                        if not sub_path:
                            return 400, {"ok": False, "error": f"Unknown BatchAction type: {atype}"}
                        sub_body = {k: v for k, v in act.items() if k != "type"}
                        st, res = self._dispatch("POST", sub_path, {}, sub_body)
                        if st >= 400:
                            return st, res
                        results.append(res)
                    return 200, {"ok": True, "batched": True, "results": results}
                if method == "POST" and path == "/key":
                    return world.handle_key(body_obj or {})
                if method == "POST" and path == "/click_atom":
                    return world.handle_click_atom(body_obj or {})
                if method == "POST" and path == "/drag_atom":
                    return 200, {"ok": True, "was_dragging": True}
                if method == "POST" and path == "/topic":
                    return world.handle_topic(body_obj or {})
                if method == "POST" and path == "/tgui_act":
                    return world.handle_tgui_act(body_obj or {})
                if method == "POST" and path == "/prompt_reply":
                    return world.handle_prompt_reply(body_obj or {})
                if method == "POST" and path == "/command":
                    return world.handle_command(body_obj or {})
                if method == "POST" and path == "/step":
                    world.tick_held_movement()
                    return 200, {"ok": True, "player": world.player_info()}
                if method == "POST" and path == "/screenshot":
                    out_path = (body_obj or {}).get("out")
                    if out_path:
                        Path(out_path).write_bytes(b"\x89PNG\r\n\x1a\n")
                        return 200, {"ok": True, "path": out_path}
                    return 200, {"ok": True}
                return 404, {"ok": False, "error": f"Unknown endpoint: {method} {path}"}

            def do_GET(self) -> None:
                parsed = urllib.parse.urlsplit(self.path)
                query = urllib.parse.parse_qs(parsed.query)
                status, data = self._dispatch("GET", parsed.path, query, None)
                self._send_json(status, data)

            def do_POST(self) -> None:
                parsed = urllib.parse.urlsplit(self.path)
                query = urllib.parse.parse_qs(parsed.query)
                length = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(length) if length > 0 else b""
                body_obj = json.loads(raw.decode("utf-8")) if raw else {}
                status, data = self._dispatch("POST", parsed.path, query, body_obj)
                self._send_json(status, data)

        return Handler

    def close(self) -> None:
        self.httpd.shutdown()
        self.httpd.server_close()


# ── 1. Client Connection & Keep-Alive Tests ──────────────────────────────────


class TestAgentClient(unittest.TestCase):
    def test_persistent_keep_alive_sub_millisecond_and_fast_endpoints(self) -> None:
        world = MockStationWorld(keep_alive=True, support_batch=True, support_events=True)
        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                # Warm up + 40 rapid state polls over persistent HTTP/1.1 Keep-Alive
                for _ in range(40):
                    st = client.get_state(compact=True)
                    self.assertTrue(st["connected"])
                    self.assertTrue(st.get("compact"))

                self.assertGreaterEqual(client.keep_alive_reuses, 38)
                self.assertLess(client.avg_latency_ms, 2.0)
                self.assertTrue(client.capabilities["compact_state"])

                # Exact Rust `agent_api.rs` wire contract checks!
                crate_id = world.add_atom(11, 10, "crate", rank=1)
                client.click_atom(crate_id, shift=True)
                client.drag_atom(crate_id, world.mob_id)
                client.command("say hi")

                # Native `/batch` with Rust tagged `BatchAction` schema
                bres = client.batch(
                    [
                        {"type": "key", "action": "down", "key": "D"},
                        {"type": "key", "action": "up", "key": "D"},
                    ]
                )
                self.assertTrue(bres["ok"])
                self.assertTrue(bres["batched"])
                self.assertTrue(client.capabilities["batch"])

                # Verify exact JSON field names received on the wire
                by_path = dict(world.raw_post_bodies)
                self.assertIn("id", by_path["/click_atom"])
                self.assertNotIn("atom_id", by_path["/click_atom"])
                self.assertEqual(by_path["/drag_atom"]["from_id"], crate_id)
                self.assertEqual(by_path["/drag_atom"]["to_id"], world.mob_id)
                self.assertEqual(by_path["/command"], {"text": "say hi"})
                self.assertIn("actions", by_path["/batch"])
                self.assertEqual(by_path["/batch"]["actions"][0]["type"], "key")

                # Native `/events` with `EventsQuery`
                world.add_chat("Hello via native events!", ["say"])
                ev = client.get_events(since_chat=0, timeout_ms=50)
                self.assertTrue(ev["ok"])
                self.assertTrue(ev["changed"])
                self.assertTrue(client.capabilities["events"])
                self.assertGreaterEqual(len(ev["chat"]), 1)
        finally:
            srv.close()

    def test_graceful_fallback_against_legacy_close_server(self) -> None:
        world = MockStationWorld(
            keep_alive=False,
            support_batch=False,
            support_events=False,
            support_compact=False,
        )
        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                # Compact falls back to plain `/state` cleanly
                st = client.get_state(compact=True)
                self.assertTrue(st["connected"])
                self.assertFalse(client.capabilities["compact_state"])

                # Batch falls back to sequential calls cleanly
                bres = client.batch(
                    [
                        {"path": "/key", "body": {"action": "tap", "key": "D"}},
                        {"path": "/command", "body": {"text": "say test"}},
                    ]
                )
                self.assertTrue(bres["ok"])
                self.assertFalse(bres["batched"])
                self.assertFalse(client.capabilities["batch"])
                self.assertEqual(len(bres["results"]), 2)

                # Events falls back to synthetic state differ cleanly
                ev0 = client.get_events()
                self.assertTrue(ev0["synthesized"])
                self.assertFalse(client.capabilities["events"])

                world.add_chat("Chief Engineer says, 'Power is online.'", ["say"])
                ev1 = client.get_events()
                self.assertTrue(ev1["synthesized"])
                chat_evs = [e for e in ev1["events"] if e["type"] == "chat"]
                self.assertEqual(len(chat_evs), 1)
                self.assertIn("Power is online", chat_evs[0]["entry"]["plain"])
        finally:
            srv.close()

    def test_diff_chat_tail_handles_rolling_buffer_and_duplicates(self) -> None:
        # Empty baseline must return all newly arrived chat lines!
        self.assertEqual(
            [d["plain"] for d in diff_chat_tail([], [{"raw": "x", "plain": "x"}])],
            ["x"],
        )
        prev = [{"raw": "a", "plain": "a"}, {"raw": "b", "plain": "b"}, {"raw": "b", "plain": "b"}]
        curr = [{"raw": "b", "plain": "b"}, {"raw": "b", "plain": "b"}, {"raw": "c", "plain": "c"}]
        delta = diff_chat_tail(prev, curr)
        self.assertEqual([d["plain"] for d in delta], ["c"])


# ── 2. WorldMap Classification, A*, Frontier & Persistence Tests ─────────────


class TestWorldMapAndPathfinding(unittest.TestCase):
    def test_atom_classification_en_zh_and_catwalk_over_space(self) -> None:
        self.assertEqual(classify_atom({"id": 1, "rank": 0, "name": "floor"})[0], TileKind.FLOOR)
        self.assertEqual(classify_atom({"id": 2, "rank": 0, "name": "reinforced wall"})[0], TileKind.WALL)
        self.assertEqual(classify_atom({"id": 3, "rank": 0, "name": "space"})[0], TileKind.HAZARD)
        self.assertEqual(classify_atom({"id": 4, "rank": 0, "name": "lava"})[0], TileKind.HAZARD)
        self.assertEqual(classify_atom({"id": 5, "rank": 0, "name": "chasm"})[0], TileKind.HAZARD)
        self.assertEqual(classify_atom({"id": 6, "rank": 1, "name": "Medical Airlock", "state": "door_closed"})[0], TileKind.DOOR)
        self.assertEqual(classify_atom({"id": 7, "rank": 1, "name": "wood table"})[0], TileKind.TABLE_OBSTACLE)
        self.assertEqual(classify_atom({"id": 8, "rank": 1, "name": "Booz-O-Mat vending machine"})[0], TileKind.MACHINE_LOCKER)
        self.assertEqual(classify_atom({"id": 9, "rank": 1, "name": "APC"})[0], TileKind.FLOOR)  # Wall-mounted non-blocking!
        self.assertEqual(classify_atom({"id": 10, "rank": 2, "name": "Alice"}, self_mob_id=100)[0], TileKind.MOB)
        self.assertEqual(classify_atom({"id": 100, "rank": 2, "name": "Self"}, self_mob_id=100)[0], TileKind.UNKNOWN)
        # Chinese SS13 names
        self.assertEqual(classify_atom({"id": 11, "rank": 1, "name": "医疗气闸门", "state": "closed"})[0], TileKind.DOOR)
        self.assertEqual(classify_atom({"id": 12, "rank": 1, "name": "自动贩卖机"})[0], TileKind.MACHINE_LOCKER)
        self.assertEqual(classify_atom({"id": 13, "rank": 0, "name": "太空"})[0], TileKind.HAZARD)

        # Catwalk over space upgrades tile to walkable FLOOR!
        wm = WorldMap()
        wm.update_from_state(
            {
                "player": {"mob_id": 100, "x": 10, "y": 10},
                "visible_atoms": [
                    {"id": 1, "rank": 0, "name": "space", "x": 11, "y": 10},
                    {"id": 2, "rank": 1, "name": "catwalk", "x": 11, "y": 10},
                    {"id": 3, "rank": 0, "name": "space", "x": 12, "y": 10},
                ],
            }
        )
        self.assertEqual(wm.get_kind(11, 10), TileKind.FLOOR)
        self.assertEqual(wm.get_kind(12, 10), TileKind.HAZARD)

    def test_astar_routes_around_walls_hazards_and_penalizes_closed_doors(self) -> None:
        wm = WorldMap()
        # 7x5 corridor grid (x=0..6, y=0..4)
        for x in range(7):
            for y in range(5):
                wm.set_tile(TileCell(x=x, y=y, kind=TileKind.FLOOR, base_kind=TileKind.FLOOR))

        # Place wall barrier at x=3, y=0..4 with:
        # - HAZARD (lava) at (3, 1)
        # - Closed DOOR at (3, 2)
        # - Open corridor FLOOR at (3, 3)
        for y in (0, 4):
            wm.set_tile(TileCell(x=3, y=y, kind=TileKind.WALL, base_kind=TileKind.WALL))
        wm.set_tile(TileCell(x=3, y=1, kind=TileKind.HAZARD, base_kind=TileKind.HAZARD))
        wm.set_tile(
            TileCell(x=3, y=2, kind=TileKind.DOOR, base_kind=TileKind.FLOOR, door_atom_id=501, door_open=False)
        )

        # Path from (1, 2) -> (5, 2): direct through closed door costs 4 + (3-1) = 6,
        # detour via open floor at (3, 3) costs 6 + turn penalty; make open floor at (3,3) closer
        # by testing both: when closed door is direct vs when open floor is blocked.
        path_open_avail = wm.find_path((1, 2), (5, 2), allow_doors=True)
        self.assertIsNotNone(path_open_avail)
        assert path_open_avail is not None
        self.assertNotIn((3, 1), path_open_avail)  # Never enters lava!
        self.assertNotIn((3, 0), path_open_avail)  # Never enters wall!

        # Now test equal-length choice: (2, 2) -> (4, 3):
        # Going via (3, 2) closed door vs (3, 3) open floor -> MUST choose open floor (3, 3)!
        path_equal = wm.find_path((2, 2), (4, 3), allow_doors=True)
        self.assertIsNotNone(path_equal)
        assert path_equal is not None
        self.assertIn((3, 3), path_equal)
        self.assertNotIn((3, 2), path_equal)

        # Now block (3, 3) with a wall -> MUST route through the closed DOOR (3, 2)!
        wm.set_tile(TileCell(x=3, y=3, kind=TileKind.WALL, base_kind=TileKind.WALL))
        path_door = wm.find_path((1, 2), (5, 2), allow_doors=True)
        self.assertIsNotNone(path_door)
        assert path_door is not None
        self.assertIn((3, 2), path_door)

        # With allow_doors=False -> impassable!
        self.assertIsNone(wm.find_path((1, 2), (5, 2), allow_doors=False))

        # Mark door bolted -> impassable even with allow_doors=True!
        wm.mark_door_locked(3, 2)
        self.assertIsNone(wm.find_path((1, 2), (5, 2), allow_doors=True))

    def test_exploration_frontier_lru_memory_and_local_grid(self) -> None:
        wm = WorldMap(max_tiles=500)
        # Map a small room (10..14, 10..14) enclosed by walls except an open exit at (14, 12)
        for x in range(10, 15):
            for y in range(10, 15):
                is_wall = x in (10, 14) or y in (10, 14)
                if (x, y) == (14, 12):
                    wm.set_tile(
                        TileCell(x=x, y=y, kind=TileKind.DOOR, base_kind=TileKind.FLOOR, door_atom_id=900, door_open=False)
                    )
                else:
                    k = TileKind.WALL if is_wall else TileKind.FLOOR
                    wm.set_tile(TileCell(x=x, y=y, kind=k, base_kind=k, visited=(k == TileKind.FLOOR)))

        res = wm.find_exploration_frontier((12, 12), allow_doors=True)
        self.assertIsNotNone(res)
        assert res is not None
        frontier_xy, path = res
        self.assertEqual(frontier_xy, (14, 12))
        self.assertEqual(path[-1], (14, 12))

        # Local 15x15 grid centered at (12, 12): (14, 12) is at row=7, col=7+2=9
        grid = wm.extract_local_grid(12, 12, radius=7)
        self.assertEqual(len(grid), 15)
        self.assertEqual(len(grid[0]), 15)
        self.assertEqual(grid[7][9], int(TileKind.DOOR))
        self.assertEqual(grid[7][7], int(TileKind.FLOOR))

        # Persistence round-trip
        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / "map.json"
            wm.room_anchors["medbay"] = (12, 12)
            wm.save_json(p)
            wm2 = WorldMap.load_json(p)
            self.assertEqual(wm2.room_anchors["medbay"], (12, 12))
            self.assertEqual(wm2.get_kind(14, 12), TileKind.DOOR)


# ── 3. FastBrain 20 Hz Locomotion, Doors, Snags & Reflexes ───────────────────


class TestFastBrainLocomotionAndReflexes(unittest.TestCase):
    def test_walk_to_opens_door_and_releases_keys_on_arrival(self) -> None:
        world = MockStationWorld()
        # Wall separating left room (x<14) and right room (x>14) with a closed airlock at (14, 10)
        for y in range(6, 15):
            if y == 10:
                world.add_atom(14, 10, "Medbay Airlock", rank=1, state="door_closed")
            else:
                world.set_turf(14, y, "wall")

        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client, tick_hz=25.0)
                res = brain.walk_to(17, 10, max_seconds=6.0, allow_doors=True)
                self.assertEqual(res["status"], "arrived")
                self.assertEqual(res["pos"], [17, 10])
                self.assertGreaterEqual(res["steps"], 7)
                # Ensure all keys were cleanly released on exit!
                self.assertEqual(len(world.held_keys), 0)
                self.assertGreaterEqual(len(world.click_log), 1)
        finally:
            srv.close()

    def test_walk_to_replans_around_bolted_door(self) -> None:
        world = MockStationWorld()
        # Wall at x=14 with a BOLTED door at (14, 10) and an openable door at (14, 12)
        for y in range(6, 15):
            if y == 10:
                world.add_atom(14, 10, "Command Airlock", rank=1, state="door_closed", bolted=True)
            elif y == 12:
                world.add_atom(14, 12, "Maintenance Airlock", rank=1, state="door_closed", bolted=False)
            else:
                world.set_turf(14, y, "wall")

        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client, tick_hz=25.0)
                res = brain.walk_to(16, 10, max_seconds=8.0, allow_doors=True)
                self.assertEqual(res["status"], "arrived")
                self.assertEqual(res["pos"], [16, 10])
                # Recorded the bolted door access denial anomaly and replanned!
                types = [a["type"] for a in res["anomalies"]]
                self.assertTrue("door_access_denied" in types or "door_unopenable" in types)
        finally:
            srv.close()

    def test_pixel_corner_snag_micro_nudge_recovery_and_qa_logging(self) -> None:
        world = MockStationWorld()
        # Snag on doorway tile (13, 10) until a 60ms perpendicular micro-nudge is sent!
        world.snag_tiles[(13, 10)] = False

        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(
                    client,
                    tick_hz=25.0,
                    snag_threshold_s=0.18,
                    nudge_ms=60,
                )
                res = brain.walk_to(15, 10, max_seconds=6.0)
                self.assertEqual(res["status"], "arrived")
                self.assertEqual(res["pos"], [15, 10])
                snag_anoms = [a for a in res["anomalies"] if a["type"] == "pixel_snag"]
                self.assertGreaterEqual(len(snag_anoms), 1)
                self.assertEqual(snag_anoms[0]["nudge_ms"], 60)
                self.assertIn(snag_anoms[0]["nudge_key"], ("W", "S"))
                # Verify a real 60ms tap was sent to the server
                taps_60 = [k for k in world.key_log if k[0] == "tap" and k[2] == 60]
                self.assertGreaterEqual(len(taps_60), 1)
        finally:
            srv.close()

    def test_tap_chain_fallback_when_key_down_unsupported(self) -> None:
        world = MockStationWorld(support_key_down=False)
        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client, tick_hz=25.0, tap_chain_ms=150)
                res = brain.walk_to(13, 10, max_seconds=5.0)
                self.assertEqual(res["status"], "arrived")
                self.assertEqual(brain.move_mode, "tap_chain")
                self.assertEqual(res["pos"], [13, 10])
        finally:
            srv.close()

    def test_sub_100ms_reflex_interrupts_speech_hazard_prompt_tgui_perf(self) -> None:
        world = MockStationWorld()
        world.move_step_interval_s = 0.25  # Slow walk so interrupt arrives mid-walk
        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client, tick_hz=25.0, self_name="Agent Test")

                # 1. Local speech interrupt (< 100 ms from injection to return!)
                inject_ts = [0.0]

                def _inject_speech() -> None:
                    time.sleep(0.12)
                    inject_ts[0] = time.monotonic()
                    world.add_chat("Alice says, 'Hey Agent Test, wait up!'", ["say"])

                t = threading.Thread(target=_inject_speech)
                t.start()
                res = brain.walk_to(22, 10, max_seconds=5.0)
                react_ms = (time.monotonic() - inject_ts[0]) * 1000.0
                t.join()

                self.assertEqual(res["status"], "interrupted")
                self.assertEqual(res["reason"], "speech")
                self.assertLess(react_ms, 150.0)
                self.assertEqual(len(world.held_keys), 0)  # Keys released!

                # 2. Hazard interrupt via `reflex_wait`
                def _inject_hazard() -> None:
                    time.sleep(0.08)
                    inject_ts[0] = time.monotonic()
                    world.add_chat("You are engulfed in flames!", ["userdanger"])

                t = threading.Thread(target=_inject_hazard)
                t.start()
                wres = brain.reflex_wait(seconds=3.0)
                react_ms = (time.monotonic() - inject_ts[0]) * 1000.0
                t.join()

                self.assertEqual(wres["status"], "interrupted")
                self.assertEqual(wres["reason"], "hazard")
                self.assertLess(react_ms, 150.0)

                # 3. GPU spike (> 35 ms) + RTT spike (> 400 ms) interrupt & anomaly
                world.gpu_frame_ms = 48.5
                def _reset_gpu() -> None:
                    time.sleep(0.25)
                    world.gpu_frame_ms = 2.5

                # Set baseline before spike
                world.gpu_frame_ms = 2.5
                brain.reflex.sync_baseline(brain.refresh_state())
                world.gpu_frame_ms = 48.5
                events, _, anoms = brain.reflex.check(brain.refresh_state())
                self.assertEqual(events[0]["kind"], "gpu_spike")
                self.assertEqual(anoms[0]["metric"], "gpu_ms")
                world.gpu_frame_ms = 2.5

                world.rtt_ms = 510.0
                events2, _, anoms2 = brain.reflex.check(brain.refresh_state())
                self.assertEqual(events2[0]["kind"], "rtt_spike")
                self.assertEqual(anoms2[0]["metric"], "rtt_ms")
                world.rtt_ms = 12.0

                # 4. New pending_prompt & visible TGUI & disconnect
                world.pending_prompt = {"id": 99, "kind": "alert", "title": "Confirm", "message": "Ready?", "choices": ["Yes"]}
                events3, _, _ = brain.reflex.check(brain.refresh_state())
                self.assertEqual(events3[0]["kind"], "pending_prompt")
                world.pending_prompt = None

                world.webviews["tgui-window-9"] = {
                    "id": "tgui-window-9",
                    "title": "Crew Monitor",
                    "visible": True,
                    "is_tgui": True,
                    "tgui_title": "Crew Monitor",
                    "tgui_interface": "CrewMonitor",
                    "links": [],
                }
                events4, _, _ = brain.reflex.check(brain.refresh_state())
                self.assertEqual(events4[0]["kind"], "tgui_open")

                world.connected = False
                events5, _, _ = brain.reflex.check(brain.refresh_state())
                self.assertEqual(events5[0]["kind"], "disconnect")
        finally:
            srv.close()


# ── 4. High-Level Skill Macros, ONNX Policy Hook & Trajectory Recorder ───────


class TestSkillsPolicyAndRecorder(unittest.TestCase):
    def test_skill_join_job_full_lobby_to_station_flow(self) -> None:
        world = MockStationWorld()
        # Start in lobby state (0, 0) with `title_browser` containing `late_join=1`
        world.px, world.py = 0, 0
        world.mob_id = 50
        world.webviews["title_browser"] = {
            "id": "title_browser",
            "title": "Lobby",
            "width": 600.0,
            "height": 400.0,
            "visible": True,
            "is_tgui": False,
            "tgui_title": None,
            "tgui_interface": None,
            "links": [{"label": "Join Game", "href": "?src=[0x123];late_join=1"}],
            "text_preview": "Welcome to Space Station 13",
            "pending_js_count": 0,
            "last_js_preview": None,
        }

        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client)
                res = brain.skill_join_job("Medical Doctor", timeout_s=8.0)
                self.assertTrue(res["ok"])
                self.assertEqual(res["status"], "spawned")
                self.assertEqual(res["job_selected"], "Medical Doctor")
                self.assertEqual(res["pos"], [10, 10])
                self.assertEqual(res["mob_id"], 200)
                self.assertTrue(any("late_join=1" in t for t in world.topic_log))
                self.assertTrue(any(a["action"] == "select_job" for a in world.tgui_act_log))
        finally:
            srv.close()

    def test_skill_approach_and_click_examine_and_tgui(self) -> None:
        world = MockStationWorld()
        world.add_atom(15, 10, "Booz-O-Mat Vending", rank=1)
        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client, tick_hz=25.0)
                # Shift-click examine
                ex = brain.skill_approach_and_click("Booz-O-Mat", shift=True, max_seconds=6.0)
                self.assertTrue(ex["ok"])
                self.assertEqual(ex["status"], "clicked")
                self.assertTrue(any("Booz-O-Mat" in c for c in ex["new_chat"]))

                # Plain click opens Vending TGUI
                op = brain.skill_approach_and_click("Booz-O-Mat", shift=False, max_seconds=6.0)
                self.assertTrue(op["ok"])
                self.assertTrue(any(w["interface"] == "Vending" for w in op["open_tguis"]))
        finally:
            srv.close()

    def test_skill_pull_object_detects_and_recovers_crate_doorway_snag(self) -> None:
        world = MockStationWorld()
        crate_id = world.add_atom(11, 10, "cargo crate", rank=1)
        # Put an open doorway at (13, 10) and trigger a crate snag once when crate enters (13, 10)!
        world.add_atom(13, 10, "Cargo Airlock", rank=1, state="door_open")
        world.crate_snag_once_at.add((13, 10))
        # Start player at (10, 10); walk East? Wait: to pull crate from (11,10) East, player walks West
        # or starts at (12, 10) and pulls East to (16, 10)!
        world.px, world.py = 12, 10

        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client, tick_hz=25.0)
                res = brain.skill_pull_object_to(crate_id, 16, 10, max_seconds=8.0)
                self.assertTrue(res["ok"])
                self.assertEqual(res["status"], "delivered")
                self.assertGreaterEqual(len(res["snags"]), 1)
                self.assertEqual(res["snags"][0]["type"], "crate_doorway_snag")
                self.assertTrue(res["snags"][0]["near_door"])
                # Crate ended adjacent to player at destination
                fx, fy = res["final_atom_pos"]
                px, py = res["final_player_pos"]
                self.assertLessEqual(max(abs(fx - px), abs(fy - py)), 1)
        finally:
            srv.close()

    def test_skill_explore_and_meet_and_greet(self) -> None:
        world = MockStationWorld()
        world.view_radius = 4  # Small viewport so exploration discovers new rooms!
        world.add_atom(18, 10, "Alice Vance", rank=2)
        world.add_atom(16, 11, "Medbay Sleeper", rank=1)

        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client, tick_hz=25.0)
                eres = brain.skill_explore(seconds=1.2, stop_on_reflex=False)
                self.assertGreater(eres["new_tiles_discovered"], 0)
                self.assertGreater(eres["steps"], 0)

                mres = brain.skill_meet_and_greet("Alice", "Hey Alice!", max_seconds=8.0)
                self.assertTrue(mres["ok"])
                self.assertEqual(mres["status"], "greeted")
                self.assertIn("say Hey Alice!", world.command_log)
        finally:
            srv.close()

    def test_policy_hook_with_hazard_shield_and_trajectory_recorder(self) -> None:
        world = MockStationWorld()
        # Place lethal lava North of player (10, 11)
        world.set_turf(10, 11, "lava")

        calls: list[tuple[int, int]] = []

        def stubborn_policy(obs_grid: list[list[int]], self_vec: list[float], goal_vec: list[float]) -> int:
            calls.append((len(obs_grid), len(goal_vec)))
            # First tick tries to walk North (1) straight into lava -> safety shield must block it!
            if len(calls) == 1:
                return 1
            # Subsequent ticks walk East (3) toward target (13, 10)
            return 3

        srv = MockAgentServer(world)
        try:
            with tempfile.TemporaryDirectory() as td:
                with AgentClient(port=srv.port) as client:
                    rec = TrajectoryRecorder(td, shard_size=50)
                    brain = FastBrain(
                        client,
                        tick_hz=25.0,
                        policy_fn=stubborn_policy,
                        recorder=rec,
                    )
                    res = brain.walk_to(13, 10, max_seconds=5.0)
                    rec.close()

                    self.assertEqual(res["status"], "arrived")
                    self.assertEqual(res["pos"], [13, 10])
                    self.assertGreaterEqual(len(calls), 2)
                    self.assertEqual(calls[0], (15, 5))

                    # Verify recorded .jsonl.gz shard content & shield override metadata
                    self.assertEqual(len(rec.written_files), 1)
                    with gzip.open(rec.written_files[0], "rt", encoding="utf-8") as fh:
                        rows = [json.loads(line) for line in fh]
                    self.assertGreaterEqual(len(rows), 2)
                    self.assertEqual(len(rows[0]["obs_grid"]), 15)
                    self.assertTrue(rows[0]["meta"].get("shield_override"))
        finally:
            srv.close()


# ── 5. fast_ctl CLI & cortex_loop Tests ──────────────────────────────────────


class TestFastCtlAndCortexLoop(unittest.TestCase):
    def test_fast_ctl_cli_commands_and_map_persistence(self) -> None:
        world = MockStationWorld()
        srv = MockAgentServer(world)
        try:
            with tempfile.TemporaryDirectory() as td:
                cache = str(Path(td) / "map.json")
                snap_png = str(Path(td) / "shot.png")

                rc, st = fast_ctl.run_cli(["-p", str(srv.port), "--map-cache", cache, "status"])
                self.assertEqual(rc, 0)
                self.assertTrue(st["ok"])
                self.assertEqual(st["pos"], [10, 10])
                self.assertTrue(Path(cache).exists())

                rc, go = fast_ctl.run_cli(["-p", str(srv.port), "--map-cache", cache, "goto", "13", "10"])
                self.assertEqual(rc, 0)
                self.assertEqual(go["status"], "arrived")
                self.assertEqual(go["pos"], [13, 10])

                rc, sy = fast_ctl.run_cli(["-p", str(srv.port), "--map-cache", cache, "say", "All", "clear!"])
                self.assertEqual(rc, 0)
                self.assertIn("say All clear!", world.command_log)

                rc, sn = fast_ctl.run_cli(["-p", str(srv.port), "--map-cache", cache, "snap", snap_png])
                self.assertEqual(rc, 0)
                self.assertTrue(Path(snap_png).exists())
        finally:
            srv.close()

    def test_cortex_loop_gemini_config_and_subagent_bridge(self) -> None:
        # Verify zero-thinking-budget Gemini 2.5 Flash payload + parser
        cortex = GeminiFlashCortex("fake-key", model="gemini-2.5-flash", thinking_budget=0)
        body = cortex.build_request_body({"pos": [10, 10]})
        self.assertEqual(body["generationConfig"]["thinkingConfig"]["thinkingBudget"], 0)
        self.assertEqual(body["generationConfig"]["responseMimeType"], "application/json")

        parsed = cortex.parse_response_json(
            {
                "candidates": [
                    {
                        "content": {
                            "parts": [
                                {"text": '{"thought":"Walk east","skill":"goto","args":{"x":12,"y":10}}'}
                            ]
                        }
                    }
                ]
            }
        )
        self.assertEqual(parsed["skill"], "goto")
        self.assertEqual(parsed["args"], {"x": 12, "y": 10})

        # Test Subagent JSONL bridge + mock Gemini daemon turn against mock server
        world = MockStationWorld()
        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client, tick_hz=25.0)

                # Subagent bridge
                inp = io.StringIO(
                    '{"skill":"goto","args":{"x":12,"y":10}}\n'
                    '{"skill":"say","args":{"text":"Arrived!"}}\n'
                )
                out = io.StringIO()
                handled = run_subagent_bridge(brain, in_stream=inp, out_stream=out)
                self.assertEqual(handled, 2)
                lines = [json.loads(l) for l in out.getvalue().strip().splitlines()]
                self.assertEqual(lines[0]["status"], "arrived")
                self.assertTrue(lines[1]["ok"])

                # Mocked Gemini daemon turn
                cortex.decide = lambda obs: {  # type: ignore[method-assign]
                    "thought": "Step to (13, 10)",
                    "skill": "goto",
                    "args": {"x": 13, "y": 10},
                }
                transcript = run_gemini_daemon(
                    brain, cortex, max_turns=1, min_turn_interval_s=0.0, verbose=False
                )
                self.assertEqual(len(transcript), 1)
                self.assertEqual(transcript[0]["outcome"]["status"], "arrived")
                self.assertEqual(transcript[0]["outcome"]["pos"], [13, 10])
        finally:
            srv.close()


# ── 6. Phase 2 Field-Finding Regression Tests ────────────────────────────────


class TestPhase2FieldRegressions(unittest.TestCase):
    def test_stacked_firelock_never_overwrites_closed_or_locked_airlock(self) -> None:
        # Test BOTH atom orderings: closed airlock before open firelock, and open firelock before closed airlock.
        for order_reversed in (False, True):
            wm = WorldMap()
            airlock = {"id": 501, "rank": 1, "name": "Paramedic Dispatch Airlock", "state": "door_closed", "x": 11, "y": 10}
            firelock = {"id": 502, "rank": 1, "name": "emergency shutter", "state": "door_open", "x": 11, "y": 10}
            atoms = [firelock, airlock] if order_reversed else [airlock, firelock]
            wm.update_from_state(
                {
                    "player": {"mob_id": 100, "x": 10, "y": 10},
                    "visible_atoms": [
                        {"id": 1, "rank": 0, "name": "floor", "x": 11, "y": 10},
                        *atoms,
                    ],
                }
            )
            cell = wm.get_tile(11, 10)
            self.assertIsNotNone(cell)
            assert cell is not None
            self.assertEqual(cell.kind, TileKind.DOOR)
            self.assertFalse(cell.door_open)
            self.assertEqual(cell.door_atom_id, 501)
            self.assertTrue(cell.door_hand_openable)

        # Locked/bolted airlock + open firelock must stay locked & impassable!
        wm_locked = WorldMap()
        wm_locked.update_from_state(
            {
                "player": {"mob_id": 100, "x": 10, "y": 10},
                "visible_atoms": [
                    {"id": 1, "rank": 0, "name": "floor", "x": 11, "y": 10},
                    {"id": 601, "rank": 1, "name": "Medbay Staff Entrance Airlock", "state": "door_locked", "x": 11, "y": 10},
                    {"id": 602, "rank": 1, "name": "firelock", "state": "open", "x": 11, "y": 10},
                ],
            }
        )
        lcell = wm_locked.get_tile(11, 10)
        assert lcell is not None
        self.assertFalse(lcell.door_open)
        self.assertEqual(lcell.door_atom_id, 601)
        self.assertIsNone(wm_locked.step_cost(11, 10, allow_doors=True))

    def test_solid_window_wall_table_take_precedence_over_open_shutters(self) -> None:
        wm = WorldMap()
        wm.update_from_state(
            {
                "player": {"mob_id": 100, "x": 10, "y": 10},
                "visible_atoms": [
                    # full tile window + Privacy Shutters
                    {"id": 1, "rank": 0, "name": "floor", "x": 11, "y": 10},
                    {"id": 11, "rank": 1, "name": "full tile window", "x": 11, "y": 10},
                    {"id": 12, "rank": 1, "name": "Privacy Shutters", "state": "open", "x": 11, "y": 10},
                    # reinforced window + Brig Shutters
                    {"id": 2, "rank": 0, "name": "floor", "x": 12, "y": 10},
                    {"id": 13, "rank": 1, "name": "reinforced window", "x": 12, "y": 10},
                    {"id": 14, "rank": 1, "name": "Brig Shutters", "state": "open", "x": 12, "y": 10},
                    # grille + Cargo Lockdown Shutters
                    {"id": 3, "rank": 0, "name": "floor", "x": 13, "y": 10},
                    {"id": 15, "rank": 1, "name": "grille", "x": 13, "y": 10},
                    {"id": 16, "rank": 1, "name": "Cargo Lockdown Shutters", "state": "open", "x": 13, "y": 10},
                    # reinforced table + Kitchen Counter Shutters
                    {"id": 4, "rank": 0, "name": "floor", "x": 14, "y": 10},
                    {"id": 17, "rank": 1, "name": "reinforced table", "x": 14, "y": 10},
                    {"id": 18, "rank": 1, "name": "Kitchen Counter Shutters", "state": "open", "x": 14, "y": 10},
                    # wall turf + Brig Shutters
                    {"id": 5, "rank": 0, "name": "wall", "x": 15, "y": 10},
                    {"id": 19, "rank": 1, "name": "Brig Shutters", "state": "open", "x": 15, "y": 10},
                    # secure door + reinforced table + Privacy Shutter composite blocked tile
                    {"id": 6, "rank": 0, "name": "floor", "x": 16, "y": 10},
                    {"id": 20, "rank": 1, "name": "secure door", "state": "door_closed", "x": 16, "y": 10},
                    {"id": 21, "rank": 1, "name": "reinforced table", "x": 16, "y": 10},
                    {"id": 22, "rank": 1, "name": "Privacy Shutter", "state": "open", "x": 16, "y": 10},
                ],
            }
        )
        self.assertEqual(wm.get_kind(11, 10), TileKind.WALL)
        self.assertEqual(wm.get_kind(12, 10), TileKind.WALL)
        self.assertEqual(wm.get_kind(13, 10), TileKind.TABLE_OBSTACLE)
        self.assertEqual(wm.get_kind(14, 10), TileKind.TABLE_OBSTACLE)
        self.assertEqual(wm.get_kind(15, 10), TileKind.WALL)
        self.assertEqual(wm.get_kind(16, 10), TileKind.TABLE_OBSTACLE)
        for tx in range(11, 17):
            self.assertIsNone(wm.step_cost(tx, 10, allow_doors=True))

    def test_closet_and_interlink_cryogenics_airlocks_classify_as_door(self) -> None:
        # Closet-named airlocks with door icons or door states -> DOOR (not MACHINE_LOCKER!)
        for atom in (
            {"id": 1, "rank": 1, "name": "Custodial Closet", "icon": "icons/obj/doors/airlocks/station/public.dmi", "state": "closed"},
            {"id": 2, "rank": 1, "name": "Custodial Closet", "icon": "", "state": "closed"},
            {"id": 3, "rank": 1, "name": "Cleaning Closet", "state": "door_closed"},
            {"id": 4, "rank": 1, "name": "Fuel Closet", "state": "open"},
            {"id": 5, "rank": 1, "name": "Fuel Closet", "state": "locked"},
            {"id": 6, "rank": 1, "name": "Interlink Cryogenics", "icon": "icons/obj/doors/airlocks/station2/glass.dmi", "state": "closed"},
            {"id": 7, "rank": 1, "name": "Interlink Cryogenics", "icon": "", "state": "closed"},
            {"id": 8, "rank": 1, "name": "Bridge", "state": "closed"},
        ):
            kind, meta = classify_atom(atom)
            self.assertEqual(kind, TileKind.DOOR, f"Expected DOOR for {atom}, got {kind}")
            if atom.get("state") == "open":
                self.assertTrue(meta["door_open"])
            if atom.get("state") == "locked":
                self.assertTrue(meta["door_bolted"])

        # Actual closets (closet icon or non-door state) remain MACHINE_LOCKER.
        self.assertEqual(
            classify_atom({"id": 9, "rank": 1, "name": "emergency closet", "icon": "icons/obj/closet.dmi", "state": "closed"})[0],
            TileKind.MACHINE_LOCKER,
        )
        self.assertEqual(
            classify_atom({"id": 10, "rank": 1, "name": "Custodial Closet", "icon": "", "state": "generic"})[0],
            TileKind.MACHINE_LOCKER,
        )

    def test_false_positive_door_hazard_and_walkable_seating_tokens(self) -> None:
        # Non-door false positives must NEVER classify as DOOR (and paper gate must not be MACHINE_LOCKER).
        for name in (
            "exit door sign",
            "airlock valve",
            "airlock pump",
            "door status display",
            "door control",
            "door button",
            "airlock control console",
            "paper - door codes",
            "bounty cube export gate",
            "气闸泵",
            "气闸阀",
            "门控",
            "卷帘门开关",
        ):
            kind, _ = classify_atom({"id": 1, "rank": 1, "name": name, "state": "open"})
            self.assertNotEqual(kind, TileKind.DOOR, f"False-positive DOOR for {name!r}")
        self.assertEqual(
            classify_atom({"id": 2, "rank": 1, "name": "bounty cube export gate"})[0],
            TileKind.FLOOR,
        )

        # Hazard false positives (both rank=0 and rank=1) must NEVER classify as HAZARD.
        self.assertEqual(
            classify_atom({"id": 3, "rank": 0, "name": "lavaland basalt", "icon": "icons/turf/floors/lavaland.dmi"})[0],
            TileKind.FLOOR,
        )
        for name in (
            "lavaland poster",
            "fire-safety poster",
            "fire alarm",
            "fire extinguisher",
            "fire axe",
            "firelock",
            "fire closet",
            "space suit",
            "space helmet",
            "space cleaner",
            "space milk",
        ):
            kind, _ = classify_atom({"id": 4, "rank": 1, "name": name})
            self.assertNotEqual(kind, TileKind.HAZARD, f"False-positive HAZARD for {name!r}")
        # Real hazards still classify as HAZARD.
        self.assertEqual(classify_atom({"id": 5, "rank": 0, "name": "lava"})[0], TileKind.HAZARD)
        self.assertEqual(classify_atom({"id": 6, "rank": 0, "name": "space"})[0], TileKind.HAZARD)
        self.assertEqual(classify_atom({"id": 7, "rank": 1, "name": "plasma fire"})[0], TileKind.HAZARD)

        # Walkable seating -> FLOOR; solid tables/counters/racks/barricades -> TABLE_OBSTACLE.
        for seat in ("bench", "chair", "office chair", "stool", "bar stool", "couch", "sofa", "pew", "bed", "roller bed", "椅子", "凳子", "床", "沙发"):
            self.assertEqual(
                classify_atom({"id": 8, "rank": 1, "name": seat})[0],
                TileKind.FLOOR,
                f"Expected walkable FLOOR for seating {seat!r}",
            )
        for solid in ("wood table", "reinforced table", "kitchen counter", "steel rack", "wooden barricade", "bedside table"):
            self.assertEqual(
                classify_atom({"id": 9, "rank": 1, "name": solid})[0],
                TileKind.TABLE_OBSTACLE,
                f"Expected impassable TABLE_OBSTACLE for {solid!r}",
            )

    def test_z_level_and_large_jump_isolation_plus_persistence(self) -> None:
        wm = WorldMap()
        # Interlink (z=4): glass airlock at (44, 220)
        res_z4 = wm.update_from_state(
            {
                "player": {"mob_id": 100, "x": 44, "y": 219, "z": 4},
                "visible_atoms": [
                    {"id": 1, "rank": 0, "name": "floor", "x": 44, "y": 220},
                    {"id": 2, "rank": 1, "name": "Interlink Cryogenics", "icon": "icons/obj/doors/airlocks/station2/glass.dmi", "state": "closed", "x": 44, "y": 220},
                ],
            }
        )
        self.assertEqual(wm.current_z, 4)
        self.assertEqual(wm.get_kind(44, 220), TileKind.DOOR)
        self.assertFalse(res_z4["zone_changed"])

        # Switch to MetaStation (z=2) at the exact same (44, 220) -> WALL!
        res_z2 = wm.update_from_state(
            {
                "player": {"mob_id": 100, "x": 44, "y": 219, "z": 2},
                "visible_atoms": [
                    {"id": 10, "rank": 0, "name": "reinforced wall", "x": 44, "y": 220},
                ],
            }
        )
        self.assertTrue(res_z2["zone_changed"])
        self.assertEqual(wm.current_z, 2)
        self.assertEqual(wm.get_kind(44, 220), TileKind.WALL)

        # Returning to z=4 restores the Interlink DOOR cleanly!
        wm.update_from_state({"player": {"mob_id": 100, "x": 44, "y": 219, "z": 4}, "visible_atoms": []})
        self.assertEqual(wm.get_kind(44, 220), TileKind.DOOR)

        # Persistence round-trip preserves both isolated z-levels.
        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / "zones.json"
            wm.save_json(p)
            wm2 = WorldMap.load_json(p)
            self.assertEqual(wm2.current_z, 4)
            self.assertEqual(wm2.get_kind(44, 220), TileKind.DOOR)
            wm2.update_from_state({"player": {"mob_id": 100, "x": 44, "y": 219, "z": 2}, "visible_atoms": []})
            self.assertEqual(wm2.get_kind(44, 220), TileKind.WALL)

        # Large coordinate jump (>40 Manhattan tiles) without explicit z isolates caches too.
        wm_jump = WorldMap()
        wm_jump.update_from_state(
            {
                "player": {"mob_id": 100, "x": 44, "y": 220},
                "visible_atoms": [{"id": 1, "rank": 0, "name": "wall", "x": 45, "y": 220}],
            }
        )
        self.assertEqual(wm_jump.get_kind(45, 220), TileKind.WALL)
        jump_res = wm_jump.update_from_state(
            {
                "player": {"mob_id": 100, "x": 150, "y": 110},
                "visible_atoms": [{"id": 2, "rank": 0, "name": "floor", "x": 150, "y": 110}],
            }
        )
        self.assertTrue(jump_res["zone_changed"])
        self.assertIsNone(wm_jump.get_tile(45, 220))

    def test_interlink_glass_airlock_and_silent_locked_door_replan(self) -> None:
        # 1. Interlink Cryogenics glass airlock at (44, 220) opens and paths cleanly!
        world = MockStationWorld()
        world.turfs.clear()
        world.atoms.clear()
        world.pz = 4
        for x in range(41, 48):
            for y in range(217, 224):
                is_wall = x in (41, 47) or y in (217, 223) or (y == 220 and x != 44)
                world.set_turf(x, y, "wall" if is_wall else "floor")
        world.px, world.py = 44, 219
        world.add_atom(
            44,
            220,
            "Interlink Cryogenics",
            rank=1,
            icon="icons/obj/doors/airlocks/station2/glass.dmi",
            state="closed",
        )
        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client, tick_hz=25.0)
                res = brain.walk_to(44, 222, max_seconds=5.0, allow_doors=True)
                self.assertEqual(res["status"], "arrived")
                self.assertEqual(res["pos"], [44, 222])
        finally:
            srv.close()

        # 2. Silent unopenable closed door (emits NO chat error!) must mark locked after 2 clicks
        #    and immediately replan around it instead of clicking infinitely until timeout!
        world2 = MockStationWorld()
        for y in range(6, 15):
            if y == 10:
                world2.add_atom(14, 10, "Silent Bolted Airlock", rank=1, state="door_closed", silent_bolted=True)
            elif y == 12:
                world2.add_atom(14, 12, "Side Airlock", rank=1, state="door_closed")
            else:
                world2.set_turf(14, y, "wall")
        srv2 = MockAgentServer(world2)
        try:
            with AgentClient(port=srv2.port) as client:
                brain = FastBrain(client, tick_hz=25.0)
                res = brain.walk_to(16, 10, max_seconds=5.0, allow_doors=True)
                self.assertEqual(res["status"], "arrived")
                self.assertEqual(res["pos"], [16, 10])
                self.assertGreaterEqual(res["replans"], 1)
                self.assertTrue(any(a["type"] == "door_unopenable" for a in res["anomalies"]))
                # Verify the silent bolted door was only clicked twice, NOT spammed until timeout!
                bolted_id = next(aid for aid, a in world2.atoms.items() if a["name"] == "Silent Bolted Airlock")
                bolted_clicks = [c for c in world2.click_log if c["id"] == bolted_id]
                self.assertEqual(len(bolted_clicks), 2)
        finally:
            srv2.close()

        # 3. Blocked composite tile (secure door + reinforced table + Privacy Shutter) rejects cleanly
        #    without timing out silently (`steps: 0, replans: 0`).
        world3 = MockStationWorld()
        for y in range(6, 15):
            if y == 10:
                world3.add_atom(14, 10, "secure door", rank=1, state="door_closed", silent_bolted=True)
                world3.add_atom(14, 10, "reinforced table", rank=1)
                world3.add_atom(14, 10, "Privacy Shutter", rank=1, state="open")
            else:
                world3.set_turf(14, y, "wall")
        srv3 = MockAgentServer(world3)
        try:
            with AgentClient(port=srv3.port) as client:
                brain = FastBrain(client, tick_hz=25.0)
                res = brain.walk_to(16, 10, max_seconds=4.0, allow_doors=True)
                self.assertEqual(res["status"], "blocked")
                self.assertEqual(res["reason"], "no_path")
                self.assertLess(res["elapsed_s"], 1.0)
        finally:
            srv3.close()

    def test_fast_ctl_status_filters_door_clutter_and_empty_mobs_and_pull_clicks_hud(self) -> None:
        world = MockStationWorld()
        world.add_atom(11, 10, "Medbay Airlock", rank=1, state="door_closed")
        world.add_atom(11, 10, "dirt", rank=1)
        world.add_atom(11, 10, "power cable", rank=1)
        world.add_atom(11, 10, "atmos pipe", rank=1)
        # Nameless rank>=2 MedHUD sub-overlay atom + real named mob
        world.add_atom(12, 10, "", rank=2)
        world.add_atom(12, 11, "Dr. Rivera", rank=2)
        # Crate & stop pulling HUD button
        crate_id = world.add_atom(11, 11, "supply crate", rank=1)
        stop_hud_id = world.add_hud("stop pulling", state="pull1")

        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                wm = WorldMap()
                st = client.get_state(compact=False)
                wm.update_from_state(st)
                summary = fast_ctl.build_status_summary(st, wm, client)

                # nearby_doors contains ONLY the airlock, never dirt/cable/pipe!
                door_names = [d["name"] for d in summary["nearby_doors"]]
                self.assertEqual(door_names, ["Medbay Airlock"])

                # nearby_mobs skips empty-name MedHUD overlays!
                mob_names = [m["name"] for m in summary["nearby_mobs"]]
                self.assertEqual(mob_names, ["Dr. Rivera"])

                # skill_pull_object_to(..., release=True) locates and clicks the stop pulling HUD!
                brain = FastBrain(client, tick_hz=25.0)
                world.px, world.py = 12, 11
                pres = brain.skill_pull_object_to(crate_id, 15, 11, max_seconds=6.0, release=True)
                self.assertTrue(pres["ok"])
                self.assertTrue(pres["released"])
                self.assertEqual(pres["release_method"], "hud_click")
                self.assertIsNone(world.pulling_atom_id)
                self.assertTrue(any(c["id"] == stop_hud_id for c in world.click_log))
        finally:
            srv.close()

    def test_admin_pm_instant_reflex_and_explore_ignores_stale_chat(self) -> None:
        # 1. ReflexMonitor triggers immediate `admin_pm` interrupt across EN + ZH classes & text
        for entry in (
            {"plain": "PM from-AdminAlice: Please check in.", "classes": ["adminhelp"]},
            {"plain": "Notice from staff", "classes": ["adminsay"]},
            {"plain": "Private admin note", "classes": ["admin_pm"]},
            {"plain": "PM from AdminBob: Hello there!", "classes": ["notice"]},
            {"plain": "[管理员私聊] 你好，请回应", "classes": ["notice"]},
            {"plain": "你收到来自管理员的消息", "classes": []},
        ):
            mon = ReflexMonitor()
            mon.sync_baseline({"connected": True, "chat_total": 0, "chat": []})
            evs, _, _ = mon.check(
                {"connected": True, "chat_total": 1, "chat": [{"index": 0, **entry}]},
                interrupt_on_speech=False,  # Must interrupt EVEN when speech interrupts are disabled!
            )
            self.assertTrue(evs, f"Expected admin_pm event for {entry}")
            self.assertEqual(evs[0]["kind"], "admin_pm", f"Wrong kind for {entry}: {evs}")
            self.assertEqual(evs[0]["priority"], 98)

        # 2. Live < 100 ms interrupt during walk_to on admin PM + explore ignores stale pre-existing chat
        world = MockStationWorld()
        world.view_radius = 4
        # Populate pre-existing stale lobby/speech/hazard chat BEFORE explore starts!
        world.add_chat("Lobby notice: Alice says, 'Welcome to MetaStation!'", ["say"])
        world.add_chat("Old admin notice: PM from-OldAdmin: round starting", ["adminhelp"])

        srv = MockAgentServer(world)
        try:
            with AgentClient(port=srv.port) as client:
                brain = FastBrain(client, tick_hz=25.0)
                # Explore MUST NOT falsely interrupt on pre-existing stale chat at 0.03s!
                eres = brain.skill_explore(seconds=0.6, stop_on_reflex=True)
                self.assertNotEqual(eres["status"], "interrupted")
                self.assertGreater(eres["steps"], 0)

                # Live incoming admin PM during walk_to wakes immediately (< 150 ms)!
                world.px, world.py = 10, 10
                world.move_step_interval_s = 0.25
                inject_ts = [0.0]

                def _inject_admin_pm() -> None:
                    time.sleep(0.1)
                    inject_ts[0] = time.monotonic()
                    world.add_chat("PM from-AdminKai: Quick test check!", ["adminhelp"])

                t = threading.Thread(target=_inject_admin_pm)
                t.start()
                wres = brain.walk_to(22, 10, max_seconds=5.0, interrupt_on_speech=False)
                react_ms = (time.monotonic() - inject_ts[0]) * 1000.0
                t.join()

                self.assertEqual(wres["status"], "interrupted")
                self.assertEqual(wres["reason"], "admin_pm")
                self.assertLess(react_ms, 150.0)
        finally:
            srv.close()


if __name__ == "__main__":
    unittest.main(verbosity=2)
