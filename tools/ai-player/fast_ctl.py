#!/usr/bin/env python3
"""Fast CLI controller for DMRun AI Agent Cortexes.

Replaces slow per-call subprocess/curl scripts with a persistent HTTP/1.1
Keep-Alive ``AgentClient`` + cached ``WorldMap`` spatial memory + 20 Hz
``FastBrain`` skill execution.

Examples::

    python3 tools/ai-player/fast_ctl.py -p 9100 status
    python3 tools/ai-player/fast_ctl.py -p 9100 join "Medical Doctor"
    python3 tools/ai-player/fast_ctl.py -p 9100 goto 124 88
    python3 tools/ai-player/fast_ctl.py -p 9100 explore 12
    python3 tools/ai-player/fast_ctl.py -p 9100 approach "Vending" --click
    python3 tools/ai-player/fast_ctl.py -p 9100 approach "Locker" --examine
    python3 tools/ai-player/fast_ctl.py -p 9100 say "Heading to Medbay now!"
    python3 tools/ai-player/fast_ctl.py -p 9100 reflex_wait 8
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path
from typing import Any

_THIS_DIR = Path(__file__).resolve().parent
if str(_THIS_DIR) not in sys.path:
    sys.path.insert(0, str(_THIS_DIR))

try:
    from .client_conn import AgentApiError, AgentClient, extract_chat_entries
    from .fast_brain import FastBrain, OnnxCerebellumPolicy
    from .world_map import TileKind, WorldMap, classify_atom
except ImportError:
    from client_conn import AgentApiError, AgentClient, extract_chat_entries  # type: ignore[no-redef]
    from fast_brain import FastBrain, OnnxCerebellumPolicy  # type: ignore[no-redef]
    from world_map import TileKind, WorldMap, classify_atom  # type: ignore[no-redef]


def build_status_summary(
    state: dict[str, Any],
    world_map: WorldMap,
    client: AgentClient,
) -> dict[str, Any]:
    """Build a compact, high-signal JSON status report for Cortex turns."""
    player = state.get("player") or {}
    px, py = int(player.get("x", 0)), int(player.get("y", 0))
    self_mob = player.get("mob_id")

    nearby_mobs: list[dict[str, Any]] = []
    nearby_doors: list[dict[str, Any]] = []
    nearby_notable: list[dict[str, Any]] = []

    for atom in state.get("visible_atoms") or []:
        aid = int(atom.get("id", 0))
        if self_mob is not None and aid == int(self_mob):
            continue
        rank = int(atom.get("rank", 0))
        ax, ay = int(atom.get("x", 0)), int(atom.get("y", 0))
        dist = abs(ax - px) + abs(ay - py)
        name = str(atom.get("name") or "").strip()
        if rank >= 2:
            # Skip nameless rank>=2 overlay atoms (e.g. MedHUD health scanner icons).
            if name:
                nearby_mobs.append({"id": aid, "name": name, "x": ax, "y": ay, "dist": dist})
        elif rank == 1:
            atom_kind, atom_meta = classify_atom(atom, self_mob_id=self_mob)
            cell = world_map.get_tile(ax, ay)
            if atom_kind == TileKind.DOOR and cell is not None and cell.kind == TileKind.DOOR:
                nearby_doors.append(
                    {
                        "id": aid,
                        "name": name,
                        "x": ax,
                        "y": ay,
                        "open": bool(atom_meta.get("door_open", cell.door_open)),
                        "dist": dist,
                    }
                )
            elif atom_kind in (TileKind.MACHINE_LOCKER, TileKind.TABLE_OBSTACLE, TileKind.HAZARD):
                nearby_notable.append(
                    {
                        "id": aid,
                        "name": name,
                        "kind": atom_kind.name.lower(),
                        "x": ax,
                        "y": ay,
                        "dist": dist,
                    }
                )

    nearby_mobs.sort(key=lambda r: r["dist"])
    nearby_doors.sort(key=lambda r: r["dist"])
    nearby_notable.sort(key=lambda r: r["dist"])

    open_webviews = [
        {
            "id": w.get("id"),
            "title": w.get("tgui_title") or w.get("title"),
            "interface": w.get("tgui_interface"),
            "is_tgui": w.get("is_tgui"),
            "links_count": len(w.get("links") or []),
        }
        for w in (state.get("webviews") or [])
        if w.get("visible")
    ]

    chat_recent = [
        str(e.get("plain") or "")
        for e in extract_chat_entries(state)[-10:]
        if str(e.get("plain") or "").strip()
    ]

    return {
        "ok": True,
        "screen": state.get("screen"),
        "connected": state.get("connected"),
        "connection_status": state.get("connection_status"),
        "pos": [px, py],
        "mob_id": self_mob,
        "rtt_ms": state.get("rtt_ms"),
        "gpu_frame_ms": state.get("gpu_frame_ms"),
        "fps": state.get("fps"),
        "pending_prompt": state.get("pending_prompt"),
        "open_webviews": open_webviews,
        "nearby_mobs": nearby_mobs[:12],
        "nearby_doors": nearby_doors[:12],
        "nearby_notable": nearby_notable[:15],
        "chat_recent": chat_recent,
        "map": world_map.summarize(),
        "api_latency_ms": round(client.avg_latency_ms, 3),
        "api_capabilities": client.capabilities,
    }


def _default_map_cache(port: int) -> Path:
    return Path("/tmp") / f"dmrun_fast_map_{port}.json"


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="fast_ctl.py",
        description="20 Hz Fast-Brain CLI wrapper for DMRun AI players",
    )
    p.add_argument("--host", default=os.environ.get("DMRUN_AGENT_HOST", "127.0.0.1"))
    p.add_argument(
        "-p",
        "--port",
        type=int,
        default=int(os.environ.get("DMRUN_AGENT_PORT", "9100")),
    )
    p.add_argument(
        "--map-cache",
        default=None,
        help="Path to persist WorldMap spatial memory JSON across CLI calls (default: /tmp/dmrun_fast_map_<port>.json; 'none' disables).",
    )
    p.add_argument(
        "--record-dir",
        default=None,
        help="Optional directory to passively record 20 Hz trajectory shards (.jsonl.gz).",
    )
    p.add_argument(
        "--onnx",
        default=None,
        help="Optional ONNX Cerebellum model path for 20 Hz neural locomotion.",
    )
    p.add_argument("--key-scheme", choices=("wasd", "arrows"), default="wasd")
    p.add_argument("--self-name", default=None, help="Player character name for mention detection.")
    p.add_argument("--pretty", action="store_true", help="Pretty-print JSON output.")

    sub = p.add_subparsers(dest="cmd", required=True)

    sub.add_parser("status", help="Fetch compact status snapshot & map summary")

    g = sub.add_parser("goto", help="Walk at 20 Hz using A* pathfinding to (x, y)")
    g.add_argument("x", type=int)
    g.add_argument("y", type=int)
    g.add_argument("--max-sec", type=float, default=20.0)
    g.add_argument("--no-doors", action="store_true")
    g.add_argument("--adjacent", action="store_true")
    g.add_argument("--no-interrupt", action="store_true")

    ex = sub.add_parser("explore", help="Explore unexplored rooms & corridors at 20 Hz")
    ex.add_argument("sec", type=float, nargs="?", default=15.0)
    ex.add_argument("--no-doors", action="store_true")
    ex.add_argument("--no-interrupt", action="store_true")

    ap = sub.add_parser("approach", help="Approach atom by ID or name and interact")
    ap.add_argument("target", help="Atom ID or name substring")
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--click", action="store_true", help="Standard left click (default)")
    mode.add_argument("--examine", action="store_true", help="Shift-click to examine")
    mode.add_argument("--tgui", action="store_true", help="Left-click and inspect opened TGUI")
    ap.add_argument("--alt", action="store_true")
    ap.add_argument("--ctrl", action="store_true")
    ap.add_argument("--double", action="store_true")
    ap.add_argument("--max-sec", type=float, default=20.0)

    pl = sub.add_parser("pull", help="Pull a crate/object to (x, y)")
    pl.add_argument("target", help="Atom ID or name substring")
    pl.add_argument("x", type=int)
    pl.add_argument("y", type=int)
    pl.add_argument("--max-sec", type=float, default=25.0)
    pl.add_argument("--keep-holding", action="store_true")

    mg = sub.add_parser("meet", help="Find/approach player by name and greet them")
    mg.add_argument("name", help="Target player name substring")
    mg.add_argument("greeting", nargs="+")
    mg.add_argument("--max-sec", type=float, default=25.0)

    jn = sub.add_parser("join", help="Join game from lobby with desired job")
    jn.add_argument("job", nargs="*", default=["Assistant"])
    jn.add_argument("--timeout", type=float, default=30.0)

    sy = sub.add_parser("say", help="Speak in-character via 'say <text>'")
    sy.add_argument("text", nargs="+")

    me = sub.add_parser("me", help="Perform emote via 'me <text>'")
    me.add_argument("text", nargs="+")

    cm = sub.add_parser("cmd", help="Send raw BYOND command via POST /command")
    cm.add_argument("text", nargs="+")

    tg = sub.add_parser("tgui", help="Inspect full TGUI / webview data via GET /webview")
    tg.add_argument("window_id", nargs="?", default=None)

    ta = sub.add_parser("tgui_act", help="Dispatch TGUI action via POST /tgui_act")
    ta.add_argument("window_id")
    ta.add_argument("action")
    ta.add_argument("params", nargs="?", default="{}")

    ck = sub.add_parser("click", help="Click atom ID directly via POST /click_atom")
    ck.add_argument("atom_id", type=int)
    ck.add_argument("--shift", action="store_true")
    ck.add_argument("--ctrl", action="store_true")
    ck.add_argument("--alt", action="store_true")
    ck.add_argument("--right", action="store_true")
    ck.add_argument("--double", action="store_true")

    dr = sub.add_parser("drag", help="Drag from_id onto to_id via POST /drag_atom")
    dr.add_argument("from_id", type=int)
    dr.add_argument("to_id", type=int)
    dr.add_argument("--shift", action="store_true")
    dr.add_argument("--ctrl", action="store_true")
    dr.add_argument("--alt", action="store_true")
    dr.add_argument("--mid-screenshot", default=None)

    tp = sub.add_parser("topic", help="Send raw BYOND Topic href via POST /topic")
    tp.add_argument("href")

    pr = sub.add_parser("prompt", help="Reply to pending server prompt")
    pr.add_argument("value", nargs="?", default=None)
    pr.add_argument("--id", type=int, dest="prompt_id", default=None)

    sn = sub.add_parser("snap", help="Save PNG screenshot via POST /screenshot")
    sn.add_argument("out", nargs="?", default="/tmp/dmrun_snap.png")

    rw = sub.add_parser("reflex_wait", help="Wait up to N sec, waking instantly on reflex")
    rw.add_argument("sec", type=float, nargs="?", default=10.0)
    rw.add_argument("--ignore-speech", action="store_true")
    rw.add_argument("--ignore-perf", action="store_true")

    return p


def run_cli(argv: list[str] | None = None) -> tuple[int, dict[str, Any]]:
    parser = build_parser()
    args = parser.parse_args(argv)

    # Load persisted WorldMap unless disabled
    map_cache_path: Path | None = None
    if args.map_cache is None:
        map_cache_path = _default_map_cache(args.port)
    elif args.map_cache.lower() not in ("none", "off", ""):
        map_cache_path = Path(args.map_cache)

    world_map = WorldMap.load_json(map_cache_path) if map_cache_path else WorldMap()
    policy = OnnxCerebellumPolicy(args.onnx) if args.onnx else None

    result: dict[str, Any] = {}
    exit_code = 0

    with AgentClient(host=args.host, port=args.port) as client:
        brain = FastBrain(
            client,
            world_map,
            key_scheme=args.key_scheme,
            policy_fn=policy,
            record_dir=args.record_dir,
            self_name=args.self_name,
        )
        try:
            cmd = args.cmd
            if cmd == "status":
                st = brain.refresh_state(compact=False)
                result = build_status_summary(st, world_map, client)

            elif cmd == "goto":
                result = brain.walk_to(
                    args.x,
                    args.y,
                    max_seconds=args.max_sec,
                    allow_doors=not args.no_doors,
                    reach_adjacent=args.adjacent,
                    stop_on_reflex=not args.no_interrupt,
                )

            elif cmd == "explore":
                result = brain.skill_explore(
                    seconds=args.sec,
                    allow_doors=not args.no_doors,
                    stop_on_reflex=not args.no_interrupt,
                )

            elif cmd == "approach":
                target: int | str = int(args.target) if args.target.isdigit() else args.target
                result = brain.skill_approach_and_click(
                    target,
                    shift=args.examine,
                    alt=args.alt,
                    ctrl=args.ctrl,
                    double=args.double,
                    max_seconds=args.max_sec,
                )
                if args.tgui and result.get("open_tguis"):
                    wid = result["open_tguis"][0]["id"]
                    try:
                        result["tgui_full"] = client.get_webview(wid)
                    except AgentApiError:
                        pass

            elif cmd == "pull":
                target = int(args.target) if args.target.isdigit() else args.target
                result = brain.skill_pull_object_to(
                    target,
                    args.x,
                    args.y,
                    max_seconds=args.max_sec,
                    release=not args.keep_holding,
                )

            elif cmd == "meet":
                result = brain.skill_meet_and_greet(
                    args.name,
                    " ".join(args.greeting),
                    max_seconds=args.max_sec,
                )

            elif cmd == "join":
                job_str = " ".join(args.job).strip() or "Assistant"
                result = brain.skill_join_job(job_str, timeout_s=args.timeout)

            elif cmd == "say":
                msg = " ".join(args.text)
                result = client.command(f"say {msg}")

            elif cmd == "me":
                msg = " ".join(args.text)
                result = client.command(f"me {msg}")

            elif cmd == "cmd":
                result = client.command(" ".join(args.text))

            elif cmd == "tgui":
                result = client.get_webview(args.window_id)

            elif cmd == "tgui_act":
                params = json.loads(args.params) if args.params else {}
                result = client.tgui_act(args.window_id, args.action, params)

            elif cmd == "click":
                result = client.click_atom(
                    args.atom_id,
                    button="right" if args.right else None,
                    double=args.double,
                    shift=args.shift,
                    ctrl=args.ctrl,
                    alt=args.alt,
                )

            elif cmd == "drag":
                result = client.drag_atom(
                    args.from_id,
                    args.to_id,
                    shift=args.shift,
                    ctrl=args.ctrl,
                    alt=args.alt,
                    mid_screenshot=args.mid_screenshot,
                )

            elif cmd == "topic":
                result = client.topic(args.href)

            elif cmd == "prompt":
                result = client.prompt_reply(value=args.value, prompt_id=args.prompt_id)

            elif cmd == "snap":
                res = client.screenshot(args.out)
                result = res if isinstance(res, dict) else {"ok": True, "bytes": len(res)}

            elif cmd == "reflex_wait":
                result = brain.reflex_wait(
                    seconds=args.sec,
                    interrupt_on_speech=not args.ignore_speech,
                    interrupt_on_perf=not args.ignore_perf,
                )

        except (AgentApiError, OSError, json.JSONDecodeError) as exc:
            exit_code = 1
            result = {"ok": False, "error": str(exc)}
        finally:
            if brain.recorder is not None:
                brain.recorder.close()
            if map_cache_path is not None and world_map.tiles:
                try:
                    world_map.save_json(map_cache_path)
                except OSError:
                    pass

    return exit_code, result


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    # Peek at --pretty before running
    pretty = "--pretty" in (argv if argv is not None else sys.argv[1:])
    code, result = run_cli(argv)
    if pretty:
        print(json.dumps(result, ensure_ascii=False, indent=2))
    else:
        print(json.dumps(result, ensure_ascii=False, separators=(",", ":")))
    return code


if __name__ == "__main__":
    raise SystemExit(main())
