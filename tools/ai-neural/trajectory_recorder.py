"""Passive 10–20 Hz trajectory recorder for live `dmrun-client --agent-api <PORT>` instances.

Supports two modes:
  1. **Passive HTTP polling CLI**: Connects to one or more live `dmrun-client --agent-api`
     ports, polls `GET /state` at 10–20 Hz, infers executed movement / door / pickup actions
     from consecutive snapshots, applies hindsight short-horizon goal relabeling, and writes
     compressed `.npz` dataset shards ready for Colab GPU training.
  2. **In-process API (`TrajectoryRecorder`)**: Directly called by `tools/ai-player/fast_brain.py`
     to log exact `(state_dict, goal_xy, action_id, reward_proxy)` expert rollouts with zero
     HTTP polling overhead.
"""

from __future__ import annotations

import argparse
import json
import math
import signal
import threading
import time
import urllib.error
import urllib.request
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Callable, Dict, List, Mapping, Optional, Sequence, Tuple, Union

if __package__:
    from .npz_io import save_shard_npz
    from .schema import (
        CH_CLOSED_DOOR,
        CH_HAZARD,
        CH_ITEM,
        CH_OPEN_DOOR,
        NUM_ACTIONS,
        POLICY_HZ,
        Action,
        action_to_delta,
        classify_atom_channel,
        delta_to_action,
        encode_state_to_obs,
    )
else:
    from npz_io import save_shard_npz
    from schema import (
        CH_CLOSED_DOOR,
        CH_HAZARD,
        CH_ITEM,
        CH_OPEN_DOOR,
        NUM_ACTIONS,
        POLICY_HZ,
        Action,
        action_to_delta,
        classify_atom_channel,
        delta_to_action,
        encode_state_to_obs,
    )


def fetch_agent_state(base_url: str, timeout_s: float = 2.0) -> Dict[str, Any]:
    """Fetch `GET /state` JSON from a `dmrun-client --agent-api` instance."""
    url = base_url.rstrip("/") + "/state"
    req = urllib.request.Request(url, method="GET")
    with urllib.request.urlopen(req, timeout=timeout_s) as resp:
        return json.loads(resp.read().decode("utf-8"))


def _extract_player_xy(state: Mapping[str, Any]) -> Tuple[int, int]:
    player = state.get("player") if isinstance(state.get("player"), Mapping) else {}
    return int(player.get("x", player.get("eye_x", 0))), int(player.get("y", player.get("eye_y", 0)))


def _infer_passive_action(
    prev_state: Mapping[str, Any],
    next_state: Mapping[str, Any],
) -> Tuple[int, float]:
    """Infer `(action_id, will_collide)` from consecutive live `GET /state` snapshots."""
    px0, py0 = _extract_player_xy(prev_state)
    px1, py1 = _extract_player_xy(next_state)
    dx, dy = px1 - px0, py1 - py0
    if dx != 0 or dy != 0:
        return delta_to_action(dx, dy), 0.0

    # Check if an adjacent closed door transitioned to open
    prev_closed = set()
    prev_items = set()
    for a in prev_state.get("visible_atoms") or ():
        if not isinstance(a, Mapping):
            continue
        ax, ay = int(a.get("x", 0)), int(a.get("y", 0))
        if max(abs(ax - px0), abs(ay - py0)) > 1:
            continue
        ch = classify_atom_channel(
            rank=int(a.get("rank", 1)),
            name=str(a.get("name", "")),
            icon=str(a.get("icon", "")),
            state=str(a.get("state", "")),
        )
        if ch == CH_CLOSED_DOOR:
            prev_closed.add((ax, ay))
        elif ch == CH_ITEM:
            prev_items.add(int(a.get("id", 0)))

    next_open = set()
    next_items = set()
    for a in next_state.get("visible_atoms") or ():
        if not isinstance(a, Mapping):
            continue
        ax, ay = int(a.get("x", 0)), int(a.get("y", 0))
        if max(abs(ax - px1), abs(ay - py1)) > 1:
            continue
        ch = classify_atom_channel(
            rank=int(a.get("rank", 1)),
            name=str(a.get("name", "")),
            icon=str(a.get("icon", "")),
            state=str(a.get("state", "")),
        )
        if ch == CH_OPEN_DOOR:
            next_open.add((ax, ay))
        elif ch == CH_ITEM:
            next_items.add(int(a.get("id", 0)))

    if prev_closed & next_open:
        return int(Action.INTERACT_FRONT), 0.0
    if prev_items - next_items:
        return int(Action.PICKUP_NEAREST), 0.0
    return int(Action.IDLE), 0.0


def compute_reward_proxy(
    prev_xy: Tuple[int, int],
    next_xy: Tuple[int, int],
    goal_xy: Optional[Tuple[float, float]],
    action_id: int,
    *,
    collided: bool = False,
    entered_hazard: bool = False,
    opened_door: bool = False,
) -> float:
    """Compute shaped navigation reward proxy used for BC filtering & offline/online RL."""
    reward = -0.005  # small step cost to prefer crisp shortest paths
    if goal_xy is not None:
        d0 = math.hypot(goal_xy[0] - prev_xy[0], goal_xy[1] - prev_xy[1])
        d1 = math.hypot(goal_xy[0] - next_xy[0], goal_xy[1] - next_xy[1])
        reward += 0.1 * (d0 - d1)
        if d1 < 1.0 and d0 >= 1.0:
            reward += 1.0
    if opened_door:
        reward += 0.15
    if collided:
        reward -= 0.05
    if entered_hazard:
        reward -= 0.50
    if action_id == int(Action.STOP_AND_QUERY_CORTEX):
        reward -= 0.01
    return float(reward)


@dataclass
class _PendingStep:
    state: Dict[str, Any]
    xy: Tuple[int, int]
    action: int
    goal_xy: Optional[Tuple[float, float]]
    reward_override: Optional[float]
    collided: bool
    opened_door: bool
    done: bool
    timestamp_s: float


class TrajectoryRecorder:
    """Buffers live steps and flushes compressed `.npz` training shards.

    Can be used directly from `fast_brain.py` via `record_step(...)` or driven by
    the passive HTTP polling worker `poll_instance(...)`.
    """

    def __init__(
        self,
        out_dir: Union[str, Path],
        *,
        source_tag: str = "live",
        shard_size: int = 2048,
        goal_horizon: int = 16,
        hz: float = float(POLICY_HZ),
    ) -> None:
        self.out_dir = Path(out_dir)
        self.out_dir.mkdir(parents=True, exist_ok=True)
        self.source_tag = source_tag
        self.shard_size = max(1, int(shard_size))
        self.goal_horizon = max(1, int(goal_horizon))
        self.hz = float(hz)

        self._lock = threading.Lock()
        self._episode_id = 1
        self._shard_idx = 0
        self._pending: List[_PendingStep] = []

        self._grids: List[Any] = []
        self._self_vecs: List[Any] = []
        self._actions: List[int] = []
        self._rewards: List[float] = []
        self._dones: List[int] = []
        self._collides: List[float] = []
        self._episode_ids: List[int] = []

        self._visited: Dict[Tuple[int, int], float] = {}
        self._blockers: Dict[Tuple[int, int], float] = {}
        self._prev_pos: Optional[Tuple[int, int]] = None
        self._last_action: int = int(Action.IDLE)
        self._stuck_count: int = 0

        self.total_steps_recorded: int = 0
        self.shards_written: List[Path] = []

    def record_step(
        self,
        state_dict: Mapping[str, Any],
        action_id: int,
        *,
        goal_xy: Optional[Tuple[float, float]] = None,
        reward_proxy: Optional[float] = None,
        collided: bool = False,
        opened_door: bool = False,
        done: bool = False,
    ) -> None:
        """Append a single live step to the current episode buffer."""
        xy = _extract_player_xy(state_dict)
        step = _PendingStep(
            state=dict(state_dict),
            xy=xy,
            action=int(action_id),
            goal_xy=(float(goal_xy[0]), float(goal_xy[1])) if goal_xy is not None else None,
            reward_override=float(reward_proxy) if reward_proxy is not None else None,
            collided=bool(collided),
            opened_door=bool(opened_door),
            done=bool(done),
            timestamp_s=time.time(),
        )
        with self._lock:
            self._pending.append(step)
            if done:
                self._commit_pending_episode_locked()

    def end_episode(self) -> None:
        """Finalize the current episode, apply hindsight goals where missing, and flush if full."""
        with self._lock:
            self._commit_pending_episode_locked()

    def _commit_pending_episode_locked(self) -> None:
        if not self._pending:
            return
        ep = self._pending
        self._pending = []
        n = len(ep)

        self._visited.clear()
        self._blockers.clear()
        self._prev_pos = None
        self._last_action = int(Action.IDLE)
        self._stuck_count = 0

        for idx, step in enumerate(ep):
            # Decay tile memories
            for k in list(self._visited.keys()):
                self._visited[k] *= 0.92
                if self._visited[k] < 0.05:
                    del self._visited[k]
            for k in list(self._blockers.keys()):
                self._blockers[k] *= 0.85
                if self._blockers[k] < 0.05:
                    del self._blockers[k]
            self._visited[step.xy] = 1.0

            # Use explicit goal if given; otherwise hindsight relabel from future reached position.
            goal_xy = step.goal_xy
            if goal_xy is None:
                future_idx = min(n - 1, idx + self.goal_horizon)
                goal_xy = (float(ep[future_idx].xy[0]), float(ep[future_idx].xy[1]))

            grid, self_vec = encode_state_to_obs(
                step.state,
                goal_xy=goal_xy,
                prev_pos=self._prev_pos,
                visited=self._visited,
                blocker_history=self._blockers,
                last_action=self._last_action,
                stuck_count=self._stuck_count,
            )

            next_xy = ep[idx + 1].xy if idx + 1 < n else step.xy
            collided = step.collided
            if not collided and 1 <= step.action <= 8 and next_xy == step.xy:
                collided = True
            if collided and 1 <= step.action <= 8:
                ddx, ddy = action_to_delta(step.action)
                self._blockers[(step.xy[0] + ddx, step.xy[1] + ddy)] = 1.0

            # Detect whether next position landed on a hazard
            entered_hazard = False
            for a in step.state.get("visible_atoms") or ():
                if isinstance(a, Mapping) and int(a.get("x", -999)) == next_xy[0] and int(a.get("y", -999)) == next_xy[1]:
                    ch = classify_atom_channel(
                        rank=int(a.get("rank", 1)),
                        name=str(a.get("name", "")),
                        icon=str(a.get("icon", "")),
                        state=str(a.get("state", "")),
                    )
                    if ch == CH_HAZARD:
                        entered_hazard = True
                        break

            reward = (
                step.reward_override
                if step.reward_override is not None
                else compute_reward_proxy(
                    step.xy,
                    next_xy,
                    goal_xy,
                    step.action,
                    collided=collided,
                    entered_hazard=entered_hazard,
                    opened_door=step.opened_door,
                )
            )
            is_done = 1 if (step.done or idx == n - 1) else 0

            self._grids.append(grid)
            self._self_vecs.append(self_vec)
            self._actions.append(int(step.action))
            self._rewards.append(float(reward))
            self._dones.append(is_done)
            self._collides.append(1.0 if collided else 0.0)
            self._episode_ids.append(self._episode_id)
            self.total_steps_recorded += 1

            self._stuck_count = self._stuck_count + 1 if collided else 0
            self._prev_pos = step.xy
            self._last_action = step.action

        self._episode_id += 1
        if len(self._actions) >= self.shard_size:
            self._flush_shard_locked()

    def flush(self) -> Optional[Path]:
        """Commit any pending steps and write buffered data out as a compressed `.npz` shard."""
        with self._lock:
            self._commit_pending_episode_locked()
            return self._flush_shard_locked()

    def _flush_shard_locked(self) -> Optional[Path]:
        if not self._actions:
            return None
        ts = int(time.time())
        shard_path = self.out_dir / f"live_{self.source_tag}_{ts}_{self._shard_idx:04d}.npz"
        save_shard_npz(
            shard_path,
            grids=self._grids,
            self_vecs=self._self_vecs,
            actions=self._actions,
            rewards=self._rewards,
            dones=self._dones,
            will_collide=self._collides,
            episode_ids=self._episode_ids,
            meta={
                "source": "agent_api_live",
                "tag": self.source_tag,
                "hz": self.hz,
                "num_steps": len(self._actions),
                "created_unix_s": ts,
                "action_counts": {str(k): int(self._actions.count(k)) for k in range(NUM_ACTIONS)},
            },
        )
        self.shards_written.append(shard_path)
        self._shard_idx += 1
        self._grids.clear()
        self._self_vecs.clear()
        self._actions.clear()
        self._rewards.clear()
        self._dones.clear()
        self._collides.clear()
        self._episode_ids.clear()
        return shard_path


def poll_agent_instance(
    base_url: str,
    recorder: TrajectoryRecorder,
    *,
    hz: float = 20.0,
    max_steps: Optional[int] = None,
    stop_event: Optional[threading.Event] = None,
    goal_provider: Optional[Callable[[Mapping[str, Any]], Optional[Tuple[float, float]]]] = None,
    max_consecutive_idle: int = 8,
    timeout_s: float = 2.0,
) -> int:
    """Passively poll a live `dmrun-client --agent-api` endpoint at `hz` and record steps."""
    period = 1.0 / max(1.0, float(hz))
    prev_state: Optional[Dict[str, Any]] = None
    steps = 0
    idle_streak = 0

    while True:
        if stop_event is not None and stop_event.is_set():
            break
        if max_steps is not None and steps >= max_steps:
            break

        t0 = time.monotonic()
        try:
            cur_state = fetch_agent_state(base_url, timeout_s=timeout_s)
        except (urllib.error.URLError, TimeoutError, OSError, json.JSONDecodeError):
            time.sleep(min(0.5, period))
            continue

        if not cur_state.get("connected", True):
            if prev_state is not None:
                recorder.end_episode()
                prev_state = None
            time.sleep(min(0.25, period))
            continue

        if prev_state is not None:
            px0, py0 = _extract_player_xy(prev_state)
            px1, py1 = _extract_player_xy(cur_state)
            # Teleport or round reset starts a fresh episode
            if max(abs(px1 - px0), abs(py1 - py0)) > 6:
                recorder.end_episode()
                idle_streak = 0
            else:
                action_id, collided_f = _infer_passive_action(prev_state, cur_state)
                if action_id == int(Action.IDLE):
                    idle_streak += 1
                else:
                    idle_streak = 0
                if idle_streak <= max_consecutive_idle:
                    goal_xy = goal_provider(prev_state) if goal_provider else None
                    recorder.record_step(
                        prev_state,
                        action_id,
                        goal_xy=goal_xy,
                        collided=collided_f > 0.5,
                        opened_door=(action_id == int(Action.INTERACT_FRONT)),
                    )
                    steps += 1

        prev_state = cur_state
        elapsed = time.monotonic() - t0
        sleep_s = period - elapsed
        if sleep_s > 0:
            if stop_event is not None:
                stop_event.wait(sleep_s)
            else:
                time.sleep(sleep_s)

    recorder.end_episode()
    return steps


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(
        description="Passive 10-20 Hz trajectory recorder for live dmrun-client --agent-api instances."
    )
    parser.add_argument("--ports", type=int, nargs="*", default=[], help="Localhost agent-api ports (e.g. 9100 9101).")
    parser.add_argument("--urls", nargs="*", default=[], help="Full agent-api URLs (e.g. http://127.0.0.1:9100).")
    parser.add_argument("--hz", type=float, default=20.0, help="Polling frequency in Hz (recommended 10-20).")
    parser.add_argument("--out-dir", type=Path, default=Path("tools/ai-neural/data/live_shards"))
    parser.add_argument("--shard-size", type=int, default=2048)
    parser.add_argument("--goal-horizon", type=int, default=16)
    parser.add_argument("--max-steps", type=int, default=None, help="Optional cap per instance before exiting.")
    args = parser.parse_args(argv)

    urls = list(args.urls) + [f"http://127.0.0.1:{p}" for p in args.ports]
    if not urls:
        urls = ["http://127.0.0.1:9100"]

    stop_event = threading.Event()

    def _on_signal(_sig: int, _frame: Any) -> None:
        stop_event.set()

    signal.signal(signal.SIGINT, _on_signal)
    signal.signal(signal.SIGTERM, _on_signal)

    threads: List[threading.Thread] = []
    recorders: List[TrajectoryRecorder] = []

    for idx, url in enumerate(urls):
        tag = f"inst{idx}_{url.rsplit(':', 1)[-1].replace('/', '')}"
        rec = TrajectoryRecorder(
            args.out_dir,
            source_tag=tag,
            shard_size=args.shard_size,
            goal_horizon=args.goal_horizon,
            hz=args.hz,
        )
        recorders.append(rec)
        th = threading.Thread(
            target=poll_agent_instance,
            kwargs={
                "base_url": url,
                "recorder": rec,
                "hz": args.hz,
                "max_steps": args.max_steps,
                "stop_event": stop_event,
            },
            daemon=True,
        )
        th.start()
        threads.append(th)

    print(f"Recording {len(urls)} dmrun-client instance(s) at {args.hz:.1f} Hz -> {args.out_dir} (Ctrl+C to stop)")
    for th in threads:
        while th.is_alive():
            th.join(timeout=0.5)

    total = 0
    shards = 0
    for rec in recorders:
        rec.flush()
        total += rec.total_steps_recorded
        shards += len(rec.shards_written)
    print(f"Done. Recorded {total} steps across {shards} shard(s).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
