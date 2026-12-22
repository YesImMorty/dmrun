# DMRun 20 Hz Fast-Brain Runtime & A* Navigator (`tools/ai-player/`)

Standalone, zero-dependency (Python standard library) **System 1 (Brainstem + Optional ONNX Cerebellum)** + **System 2 (Cortex)** runtime for autonomous Space Station 13 AI players driving `dmrun-client --headless-gpu --agent-api <PORT>`.

## Architecture

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ System 2: Cortex (1–3 s strategic cadence, instant wakeup on reflex)         │
│  • cortex_loop.py  — Direct Gemini 2.5 Flash (thinkingBudget=0, stdlib HTTP) │
│  • fast_ctl.py     — Fast CLI for Subagent Cortexes (persisted WorldMap LRU) │
└───────────────────────────────┬──────────────────────────────────────────────┘
                                │ High-level JSON skills (goto / explore /
                                │ approach / pull / meet / join / reflex_wait)
┌───────────────────────────────▼──────────────────────────────────────────────┐
│ System 1: 20 Hz Fast-Brain Runtime (`fast_brain.py`)                         │
│  • Brainstem: Sustained key holds (down/up + 150ms tap fallback), auto-door  │
│    opening, 60ms perpendicular pixel-snag micro-nudges & QA anomaly logging  │
│  • ReflexMonitor (< 100 ms): local speech/radio, hazard/crit/vacuum, new     │
│    pending_prompt, visible TGUI open, disconnect, GPU > 35ms / RTT > 400ms   │
│  • Optional ONNX Cerebellum Hook (`policy_fn` / `OnnxCerebellumPolicy`)      │
│  • Passive 20 Hz Trajectory Recorder (`--record-dir` -> `.jsonl.gz`/`.npz`)  │
├──────────────────────────────────────────────────────────────────────────────┤
│ Spatial Memory & A* Navigator (`world_map.py`)                               │
│  • Bounded LRU occupancy grid (`FLOOR`, `WALL`, `DOOR`, `TABLE_OBSTACLE`,    │
│    `HAZARD`, `MACHINE_LOCKER`, `MOB`) with EN + ZH SS13 atom heuristics      │
│  • Smooth 4-way A* (`find_path`) + `find_exploration_frontier()`             │
│  • 15×15 centered `TileKind` local observation grid (`extract_local_grid`)   │
├──────────────────────────────────────────────────────────────────────────────┤
│ Persistent HTTP/1.1 Keep-Alive Client (`client_conn.py`)                     │
│  • `http.client.HTTPConnection` + `TCP_NODELAY` (< 1 ms loopback RTT)        │
│  • Auto-uses `/batch`, `/state?compact=1`, `/events` with transparent        │
│    fallback against older `Connection: close` binaries                       │
└───────────────────────────────┬──────────────────────────────────────────────┘
                                │ 127.0.0.1:<PORT>
                                ▼
             dmrun-client --headless-gpu --agent-api <PORT>
```

## Quick Start

### 1. Subagent Cortex CLI (`fast_ctl.py`)

```bash
# Compact live status + remembered station map stats
python3 tools/ai-player/fast_ctl.py -p 9100 status

# Join shift from lobby (follows late_join=1 -> JobSelection TGUI -> spawn modal)
python3 tools/ai-player/fast_ctl.py -p 9100 join "Medical Doctor"

# 20 Hz A* navigation (auto-opens doors, micro-nudges doorway snags, wakes on reflexes)
python3 tools/ai-player/fast_ctl.py -p 9100 goto 124 88

# Smooth 20 Hz exploration across unexplored corridors & rooms
python3 tools/ai-player/fast_ctl.py -p 9100 explore 15

# Approach an atom by ID or name substring and interact
python3 tools/ai-player/fast_ctl.py -p 9100 approach "Vending" --click
python3 tools/ai-player/fast_ctl.py -p 9100 approach "Cryo" --examine
python3 tools/ai-player/fast_ctl.py -p 9100 approach "Autolathe" --tgui

# Pull a crate/bed to destination (auto-detects & logs doorway snags)
python3 tools/ai-player/fast_ctl.py -p 9100 pull "crate" 110 95

# Meet & greet another player
python3 tools/ai-player/fast_ctl.py -p 9100 meet "Alice" "Hey Alice, need a hand in Medbay?"

# Chat, emotes, TGUI, direct clicks, drags, screenshots, instant reflex wait
python3 tools/ai-player/fast_ctl.py -p 9100 say "Heading to Cargo!"
python3 tools/ai-player/fast_ctl.py -p 9100 me "waves cheerily."
python3 tools/ai-player/fast_ctl.py -p 9100 tgui
python3 tools/ai-player/fast_ctl.py -p 9100 tgui_act tgui-window-1 select_job '{"job":"Assistant"}'
python3 tools/ai-player/fast_ctl.py -p 9100 click 4021 --shift
python3 tools/ai-player/fast_ctl.py -p 9100 drag 4021 100
python3 tools/ai-player/fast_ctl.py -p 9100 snap /tmp/frame.png
python3 tools/ai-player/fast_ctl.py -p 9100 reflex_wait 10
```

`fast_ctl.py` automatically persists `WorldMap` spatial memory to `/tmp/dmrun_fast_map_<port>.json` (configurable via `--map-cache`), so Subagent Cortex turns retain full station room memory across separate CLI calls.

### 2. Direct Gemini 2.5 Flash Cortex Daemon (`cortex_loop.py`)

```bash
export GEMINI_API_KEY="your-key"
python3 tools/ai-player/cortex_loop.py -p 9100 \
  --persona "Helpful Medical Doctor who checks on injured crew" \
  --goal "Join as Medical Doctor, patrol Medbay and Hallway, talk with crew" \
  --record-dir /tmp/dmrun-trajectories
```

Without `GEMINI_API_KEY` (or with `--mode subagent`), `cortex_loop.py` starts a persistent JSON-line stdin/stdout skill bridge so an external agent can drive an in-process `FastBrain` with zero process-startup overhead:

```bash
echo '{"skill":"explore","args":{"seconds":5}}' | python3 tools/ai-player/cortex_loop.py -p 9100 --mode subagent
```

### 3. ONNX Cerebellum Policy Hook & Passive Trajectory Recording

Pass any callable `policy_fn(obs_grid, self_vec, goal_vec) -> action` (or an `OnnxCerebellumPolicy("model.onnx")` trained in Colab) into `FastBrain`:

- `obs_grid`: `15×15` `list[list[int]]` of `TileKind` codes centered on the player (row 0 = North, col 0 = West).
- `self_vec`: `[px, py, vx, vy, stuck_norm, gpu_norm, rtt_norm]`.
- `goal_vec`: `[dx_goal, dy_goal, dist_goal, dx_next_wp, dy_next_wp]`.
- Return value: discrete action `0=STOP, 1=N, 2=S, 3=E, 4=W, 5=INTERACT_DOOR, 6=FALLBACK_ASTAR` (or direction string/dict). A built-in safety shield overrides any policy step aimed directly into a known `HAZARD` or `WALL`.

Pass `--record-dir <DIR>` (or `FastBrain(..., record_dir=...)`) to passively stream 20 Hz `(obs_grid, self_vec, goal_vec, action, meta)` shards to `.jsonl.gz` (or `.npz` when `numpy` is installed).

## Running Tests

```bash
python3 -m unittest discover -s tools/ai-player/tests -v
```
