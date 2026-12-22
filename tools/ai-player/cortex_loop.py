#!/usr/bin/env python3
"""System 2 Cortex Daemon: Direct Gemini Flash Cortex & Subagent Cortex Bridge.

Provides two ultra-low-latency modes driving an in-process ``FastBrain`` (zero
subprocess overhead per action!):

1. **Direct Gemini Flash Mode** (default when ``GEMINI_API_KEY`` is set):
   Calls ``gemini-2.5-flash`` via standard-library ``urllib.request`` (zero
   external pip dependencies!) with ``thinkingConfig.thinkingBudget = 0`` and
   strict JSON output so each strategic decision takes < 1 s and immediately
   dispatches high-level System-1 skills (``goto``, ``explore``, ``approach``,
   ``pull``, ``meet``, ``join``, ``say``, ``me``, ``tgui_act``,
   ``prompt_reply``, ``reflex_wait``).
2. **Subagent Cortex Mode** (``--mode subagent`` or when no API key is set):
   Runs a persistent JSON-line stdin/stdout command server around ``FastBrain``
   so an external LLM agent or subagent can issue high-level skill commands
   directly without paying process-startup latency or losing spatial memory.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
import urllib.error
import urllib.request
from collections import deque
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


DEFAULT_GEMINI_MODEL = "gemini-2.5-flash"
GEMINI_API_BASE = "https://generativelanguage.googleapis.com/v1beta/models"

SYSTEM_PROMPT_TEMPLATE = """You are the System-2 Cortex of an autonomous Space Station 13 player running on DMRun.
Persona: {persona}
Current goal: {goal}

You control a 20 Hz System-1 FastBrain that handles pathfinding, doors, obstacle avoidance, and reflexes automatically.
Return ONLY a single compact JSON object matching this exact schema:
{{
  "thought": "1 concise sentence explaining your choice",
  "skill": "<one of: goto | explore | approach | pull | meet | join | say | me | tgui_act | prompt_reply | click | reflex_wait | idle>",
  "args": {{ ... }}
}}

Skill argument schemas:
- join: {{"job": "Assistant"}}
- goto: {{"x": 120, "y": 85, "max_seconds": 15}}
- explore: {{"seconds": 6}}
- approach: {{"target": "Vending", "shift": false, "alt": false, "ctrl": false}}
- pull: {{"target": "crate", "x": 115, "y": 90}}
- meet: {{"name": "Alice", "greeting": "Hey there!"}}
- say: {{"text": "Hello crew!"}}
- me: {{"text": "waves cheerfully."}}
- tgui_act: {{"window_id": "tgui-window-1", "action": "select_job", "params": {{}}}}
- prompt_reply: {{"value": "Yes", "prompt_id": null}}
- click: {{"atom_id": 123, "shift": false, "ctrl": false, "alt": false}}
- reflex_wait: {{"seconds": 3}}
- idle: {{"seconds": 1}}

Rules:
- If pending_prompt is present, answer it immediately with prompt_reply.
- If a hazard or speech reflex just interrupted you, react naturally (flee hazard or reply with say).
- Keep explore/goto bursts short (3-8 s) so you stay responsive and conversational.
"""


def build_cortex_observation(
    brain: FastBrain,
    state: dict[str, Any],
    history: list[dict[str, Any]],
) -> dict[str, Any]:
    """Pack high-signal state + spatial memory + episodic history for the Cortex."""
    pl = state.get("player") or {}
    px, py = int(pl.get("x", 0)), int(pl.get("y", 0))
    self_mob = pl.get("mob_id")

    mobs = []
    doors = []
    objects = []
    for a in state.get("visible_atoms") or []:
        aid = int(a.get("id", 0))
        if self_mob is not None and aid == int(self_mob):
            continue
        rank = int(a.get("rank", 0))
        ax, ay = int(a.get("x", 0)), int(a.get("y", 0))
        dist = abs(ax - px) + abs(ay - py)
        aname = str(a.get("name") or "").strip()
        if rank >= 2:
            if aname:
                mobs.append({"id": aid, "name": aname, "x": ax, "y": ay, "d": dist})
        elif rank == 1:
            atom_kind, atom_meta = classify_atom(a, self_mob_id=self_mob)
            cell = brain.world_map.get_tile(ax, ay)
            if atom_kind == TileKind.DOOR and cell is not None and cell.kind == TileKind.DOOR:
                doors.append({"id": aid, "name": aname, "x": ax, "y": ay, "open": bool(atom_meta.get("door_open", cell.door_open)), "d": dist})
            elif dist <= 6 and aname:
                objects.append({"id": aid, "name": aname, "x": ax, "y": ay, "d": dist})

    mobs.sort(key=lambda r: r["d"])
    doors.sort(key=lambda r: r["d"])
    objects.sort(key=lambda r: r["d"])

    webviews = [
        {
            "id": w.get("id"),
            "title": w.get("tgui_title") or w.get("title"),
            "interface": w.get("tgui_interface"),
            "data_preview": w.get("tgui_data_preview"),
            "links": (w.get("links") or [])[:6],
        }
        for w in (state.get("webviews") or [])
        if w.get("visible")
    ]

    chat = [
        str(e.get("plain") or "")
        for e in extract_chat_entries(state)[-12:]
        if str(e.get("plain") or "").strip()
    ]

    return {
        "screen": state.get("screen"),
        "connected": state.get("connected"),
        "pos": [px, py],
        "mob_id": self_mob,
        "rtt_ms": state.get("rtt_ms"),
        "gpu_frame_ms": state.get("gpu_frame_ms"),
        "pending_prompt": state.get("pending_prompt"),
        "open_webviews": webviews,
        "nearby_mobs": mobs[:10],
        "nearby_doors": doors[:8],
        "nearby_objects": objects[:12],
        "recent_chat": chat,
        "known_rooms": brain.world_map.room_anchors,
        "total_mapped_tiles": len(brain.world_map.tiles),
        "recent_actions": history[-6:],
    }


def dispatch_skill(brain: FastBrain, command: dict[str, Any]) -> dict[str, Any]:
    """Execute one structured JSON Cortex skill command on ``FastBrain``."""
    skill = str(command.get("skill") or "idle").strip().lower()
    args = command.get("args") if isinstance(command.get("args"), dict) else {}

    if skill == "goto":
        return brain.walk_to(
            int(args["x"]),
            int(args["y"]),
            max_seconds=float(args.get("max_seconds", 12.0)),
            allow_doors=bool(args.get("allow_doors", True)),
            reach_adjacent=bool(args.get("reach_adjacent", False)),
            stop_on_reflex=bool(args.get("stop_on_reflex", True)),
        )
    if skill == "explore":
        return brain.skill_explore(
            seconds=float(args.get("seconds", 6.0)),
            allow_doors=bool(args.get("allow_doors", True)),
            stop_on_reflex=bool(args.get("stop_on_reflex", True)),
        )
    if skill == "approach":
        return brain.skill_approach_and_click(
            args["target"],
            shift=bool(args.get("shift", False)),
            alt=bool(args.get("alt", False)),
            ctrl=bool(args.get("ctrl", False)),
            double=bool(args.get("double", False)),
            max_seconds=float(args.get("max_seconds", 12.0)),
        )
    if skill == "pull":
        return brain.skill_pull_object_to(
            args["target"],
            int(args["x"]),
            int(args["y"]),
            max_seconds=float(args.get("max_seconds", 20.0)),
            release=bool(args.get("release", True)),
        )
    if skill == "meet":
        return brain.skill_meet_and_greet(
            str(args["name"]),
            str(args.get("greeting", "Hello!")),
            max_seconds=float(args.get("max_seconds", 15.0)),
        )
    if skill == "join":
        return brain.skill_join_job(
            str(args.get("job", "Assistant")),
            timeout_s=float(args.get("timeout_s", 25.0)),
        )
    if skill == "say":
        return brain.client.command(f"say {args.get('text', '')}")
    if skill == "me":
        return brain.client.command(f"me {args.get('text', '')}")
    if skill == "cmd":
        return brain.client.command(str(args.get("text", "")))
    if skill == "tgui_act":
        return brain.client.tgui_act(
            str(args["window_id"]),
            str(args["action"]),
            args.get("params") if isinstance(args.get("params"), dict) else {},
        )
    if skill == "prompt_reply":
        return brain.client.prompt_reply(
            value=args.get("value"),
            prompt_id=args.get("prompt_id"),
        )
    if skill == "click":
        return brain.client.click_atom(
            int(args["atom_id"]),
            shift=bool(args.get("shift", False)),
            ctrl=bool(args.get("ctrl", False)),
            alt=bool(args.get("alt", False)),
            double=bool(args.get("double", False)),
        )
    if skill == "reflex_wait":
        return brain.reflex_wait(
            seconds=float(args.get("seconds", 3.0)),
            interrupt_on_speech=bool(args.get("interrupt_on_speech", True)),
        )
    if skill == "status":
        st = brain.refresh_state(compact=False)
        return {"ok": True, "observation": build_cortex_observation(brain, st, [])}

    # idle fallback
    wait_s = min(5.0, max(0.05, float(args.get("seconds", 1.0))))
    return brain.reflex_wait(seconds=wait_s)


class GeminiFlashCortex:
    """Zero-dependency stdlib ``urllib`` client for low-latency ``gemini-2.5-flash``."""

    def __init__(
        self,
        api_key: str,
        *,
        model: str = DEFAULT_GEMINI_MODEL,
        persona: str = "Curious, helpful crew member exploring the station and interacting naturally with crew.",
        goal: str = "Join the shift, explore the station, socialize with nearby crew, and stay safe.",
        thinking_budget: int = 0,
        timeout_s: float = 12.0,
        api_base: str = GEMINI_API_BASE,
    ) -> None:
        self.api_key = api_key
        self.model = model
        self.persona = persona
        self.goal = goal
        self.thinking_budget = int(thinking_budget)
        self.timeout_s = float(timeout_s)
        self.api_base = api_base.rstrip("/")
        self.last_latency_ms: float = 0.0

    def build_request_body(self, observation: dict[str, Any]) -> dict[str, Any]:
        sys_prompt = SYSTEM_PROMPT_TEMPLATE.format(
            persona=self.persona,
            goal=self.goal,
        )
        return {
            "systemInstruction": {"parts": [{"text": sys_prompt}]},
            "contents": [
                {
                    "role": "user",
                    "parts": [
                        {
                            "text": json.dumps(
                                observation, ensure_ascii=False, separators=(",", ":")
                            )
                        }
                    ],
                }
            ],
            "generationConfig": {
                "responseMimeType": "application/json",
                "temperature": 0.3,
                "maxOutputTokens": 256,
                "thinkingConfig": {"thinkingBudget": self.thinking_budget},
            },
        }

    @staticmethod
    def parse_response_json(raw_response: dict[str, Any]) -> dict[str, Any]:
        candidates = raw_response.get("candidates") or []
        if not candidates:
            return {"thought": "empty response", "skill": "reflex_wait", "args": {"seconds": 1.5}}
        parts = ((candidates[0].get("content") or {}).get("parts")) or []
        text = "".join(str(p.get("text") or "") for p in parts).strip()
        if text.startswith("```"):
            lines = text.splitlines()
            if len(lines) >= 2 and lines[0].startswith("```"):
                lines = lines[1:]
            if lines and lines[-1].strip().startswith("```"):
                lines = lines[:-1]
            text = "\n".join(lines).strip()
        try:
            parsed = json.loads(text)
            if isinstance(parsed, dict) and "skill" in parsed:
                parsed.setdefault("args", {})
                return parsed
        except json.JSONDecodeError:
            pass
        return {
            "thought": f"fallback after non-json output: {text[:80]}",
            "skill": "reflex_wait",
            "args": {"seconds": 1.5},
        }

    def decide(self, observation: dict[str, Any]) -> dict[str, Any]:
        url = f"{self.api_base}/{self.model}:generateContent?key={self.api_key}"
        payload = json.dumps(
            self.build_request_body(observation),
            ensure_ascii=False,
            separators=(",", ":"),
        ).encode("utf-8")
        req = urllib.request.Request(
            url,
            data=payload,
            method="POST",
            headers={"Content-Type": "application/json; charset=utf-8"},
        )
        t0 = time.perf_counter()
        with urllib.request.urlopen(req, timeout=self.timeout_s) as resp:
            raw = json.loads(resp.read().decode("utf-8"))
        self.last_latency_ms = (time.perf_counter() - t0) * 1000.0
        return self.parse_response_json(raw)


def run_gemini_daemon(
    brain: FastBrain,
    cortex: GeminiFlashCortex,
    *,
    max_turns: int = 0,
    min_turn_interval_s: float = 1.0,
    verbose: bool = True,
) -> list[dict[str, Any]]:
    """Run the real-time Gemini Flash System-2 <-> FastBrain System-1 loop."""
    history: deque[dict[str, Any]] = deque(maxlen=12)
    transcript: list[dict[str, Any]] = []
    turn = 0

    while max_turns <= 0 or turn < max_turns:
        turn += 1
        turn_t0 = time.monotonic()
        state = brain.refresh_state(compact=False)
        obs = build_cortex_observation(brain, state, list(history))

        try:
            decision = cortex.decide(obs)
        except (urllib.error.URLError, TimeoutError, OSError, json.JSONDecodeError) as exc:
            decision = {
                "thought": f"LLM call error ({exc}); waiting safely",
                "skill": "reflex_wait",
                "args": {"seconds": 2.0},
            }

        try:
            outcome = dispatch_skill(brain, decision)
        except (AgentApiError, KeyError, ValueError, OSError) as exc:
            outcome = {"ok": False, "status": "error", "error": str(exc)}

        record = {
            "turn": turn,
            "llm_ms": round(cortex.last_latency_ms, 1),
            "decision": decision,
            "outcome_status": outcome.get("status", "ok" if outcome.get("ok") else "unknown"),
            "outcome_reason": outcome.get("reason"),
            "pos": outcome.get("pos"),
        }
        history.append(record)
        transcript.append({"decision": decision, "outcome": outcome, "llm_ms": record["llm_ms"]})
        if verbose:
            print(json.dumps(record, ensure_ascii=False, separators=(",", ":")), flush=True)

        # Wake immediately on reflex interrupts; otherwise pace turns smoothly (1-3s)
        if outcome.get("status") != "interrupted":
            sleep_rem = min_turn_interval_s - (time.monotonic() - turn_t0)
            if sleep_rem > 0.05:
                brain.reflex_wait(seconds=sleep_rem)

    return transcript


def run_subagent_bridge(
    brain: FastBrain,
    in_stream: Any = None,
    out_stream: Any = None,
) -> int:
    """Interactive JSON-line stdin/stdout bridge for Subagent Cortexes.

    Reads one JSON skill command per line (e.g. ``{"skill": "explore", "args": {"seconds": 5}}``)
    and prints one JSON result line immediately, keeping ``AgentClient`` and
    ``WorldMap`` hot in memory across turns.
    """
    inp = in_stream if in_stream is not None else sys.stdin
    out = out_stream if out_stream is not None else sys.stdout
    count = 0
    for raw_line in inp:
        line = raw_line.strip()
        if not line:
            continue
        if line.lower() in ("quit", "exit"):
            break
        try:
            cmd = json.loads(line)
            if not isinstance(cmd, dict):
                raise ValueError("Command must be a JSON object")
            res = dispatch_skill(brain, cmd)
        except Exception as exc:  # noqa: BLE001
            res = {"ok": False, "error": str(exc)}
        out.write(json.dumps(res, ensure_ascii=False, separators=(",", ":")) + "\n")
        out.flush()
        count += 1
    return count


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(
        prog="cortex_loop.py",
        description="System-2 Cortex daemon (Direct Gemini Flash or Subagent JSONL bridge)",
    )
    p.add_argument("--host", default=os.environ.get("DMRUN_AGENT_HOST", "127.0.0.1"))
    p.add_argument("-p", "--port", type=int, default=int(os.environ.get("DMRUN_AGENT_PORT", "9100")))
    p.add_argument("--mode", choices=("auto", "gemini", "subagent"), default="auto")
    p.add_argument("--model", default=os.environ.get("DMRUN_GEMINI_MODEL", DEFAULT_GEMINI_MODEL))
    p.add_argument("--api-key-env", default="GEMINI_API_KEY")
    p.add_argument("--thinking-budget", type=int, default=0)
    p.add_argument("--persona", default="Friendly, observant station crew member")
    p.add_argument("--goal", default="Join the round, explore the station, chat with crew, and report anomalies")
    p.add_argument("--max-turns", type=int, default=0, help="0 = run until interrupted")
    p.add_argument("--min-interval", type=float, default=1.0)
    p.add_argument("--record-dir", default=None)
    p.add_argument("--onnx", default=None)
    p.add_argument("--self-name", default=None)
    p.add_argument("--key-scheme", choices=("wasd", "arrows"), default="wasd")
    args = p.parse_args(argv)

    api_key = os.environ.get(args.api_key_env, "").strip()
    mode = args.mode
    if mode == "auto":
        mode = "gemini" if api_key else "subagent"

    if mode == "gemini" and not api_key:
        print(
            json.dumps(
                {
                    "ok": False,
                    "error": f"Missing {args.api_key_env} for gemini mode. Set {args.api_key_env} or use --mode subagent / fast_ctl.py.",
                }
            ),
            file=sys.stderr,
        )
        return 2

    policy = OnnxCerebellumPolicy(args.onnx) if args.onnx else None
    with AgentClient(host=args.host, port=args.port) as client:
        brain = FastBrain(
            client,
            WorldMap(),
            key_scheme=args.key_scheme,
            policy_fn=policy,
            record_dir=args.record_dir,
            self_name=args.self_name,
        )
        try:
            if mode == "gemini":
                cortex = GeminiFlashCortex(
                    api_key,
                    model=args.model,
                    persona=args.persona,
                    goal=args.goal,
                    thinking_budget=args.thinking_budget,
                )
                run_gemini_daemon(
                    brain,
                    cortex,
                    max_turns=args.max_turns,
                    min_turn_interval_s=args.min_interval,
                )
            else:
                run_subagent_bridge(brain)
        except KeyboardInterrupt:
            pass
        finally:
            if brain.recorder is not None:
                brain.recorder.close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
