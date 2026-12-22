"""GPU Training Pipeline for SS13 System 1 Neural Cerebellum (`SS13CerebellumNet`).

Supports:
  - **Stage 1: Behavior Cloning (`--stage bc`)** from `.npz` shards (extracted from human
    `.dmrec` replays and/or live `fast_brain` / `trajectory_recorder` rollouts) with:
      * Sequence chunking respecting episode boundaries (so `GRU(256)` learns temporal memory)
      * Inverse-sqrt class-balanced cross-entropy loss (prevents rare actions like door opens
        or dodges from being drowned out by straight walking)
      * Auxiliary pixel-collision BCE loss (`will_collide`) + discounted return value warm-start
      * AdamW + warmup + CosineAnnealingLR + mixed precision (`torch.amp` on CUDA)
      * Episode-level train/val split, top-1 accuracy, macro-F1, and best/last checkpointing
  - **Stage 2: Offline-to-Online PPO Fine-Tuning (`--stage ppo`)** using `DMRunHeadlessEnv`
    connected directly to `dmrun-client --headless-gpu --agent-api <PORT>`, with GAE-lambda,
    clipped surrogate objective, entropy bonus, and BC KL-anchor regularization.
  - **Synthetic Smoke Mode (`--synthetic-smoke`)**: procedurally generates SS13 corridor/door/
    hazard navigation episodes, runs end-to-end training -> ONNX export -> inference verification
    in < 10 seconds!
"""

from __future__ import annotations

import argparse
import json
import math
import random
import time
import urllib.request
from collections import deque
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any, Callable, Dict, List, Mapping, Optional, Sequence, Tuple, Union

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
from torch.utils.data import DataLoader, Dataset

if __package__:
    from .export_onnx import export_cerebellum_onnx
    from .model import (
        CerebellumConfig,
        SS13CerebellumNet,
        count_parameters,
        load_checkpoint,
        save_checkpoint,
    )
    from .npz_io import iter_shard_paths, load_shard_npz, save_shard_npz
    from .policy_inference import CerebellumPolicy
    from .schema import (
        ACTION_TO_AGENT_KEY,
        CH_CLOSED_DOOR,
        CH_HAZARD,
        CH_ITEM,
        GRID_CHANNELS,
        GRID_H,
        GRID_W,
        NUM_ACTIONS,
        SELF_DIM,
        Action,
        action_to_delta,
        classify_atom_channel,
        delta_to_action,
        encode_state_to_obs,
    )
else:
    from export_onnx import export_cerebellum_onnx
    from model import (
        CerebellumConfig,
        SS13CerebellumNet,
        count_parameters,
        load_checkpoint,
        save_checkpoint,
    )
    from npz_io import iter_shard_paths, load_shard_npz, save_shard_npz
    from policy_inference import CerebellumPolicy
    from schema import (
        ACTION_TO_AGENT_KEY,
        CH_CLOSED_DOOR,
        CH_HAZARD,
        CH_ITEM,
        GRID_CHANNELS,
        GRID_H,
        GRID_W,
        NUM_ACTIONS,
        SELF_DIM,
        Action,
        action_to_delta,
        classify_atom_channel,
        delta_to_action,
        encode_state_to_obs,
    )


# ── Synthetic SS13 Corridor / Door / Hazard Generator (Smoke & Pretraining) ──


def _bfs_next_step(
    start: Tuple[int, int],
    goal: Tuple[int, int],
    walls: set[Tuple[int, int]],
    hazards: set[Tuple[int, int]],
    width: int,
    height: int,
) -> Optional[Tuple[int, int]]:
    """Shortest path step on a synthetic SS13 station grid avoiding walls & hazards."""
    if start == goal:
        return None
    q: deque[Tuple[int, int]] = deque([start])
    parent: Dict[Tuple[int, int], Optional[Tuple[int, int]]] = {start: None}
    dirs = [(0, 1), (1, 0), (0, -1), (-1, 0), (1, 1), (1, -1), (-1, 1), (-1, -1)]

    while q:
        cx, cy = q.popleft()
        if (cx, cy) == goal:
            break
        for dx, dy in dirs:
            nx, ny = cx + dx, cy + dy
            if not (1 <= nx < width - 1 and 1 <= ny < height - 1):
                continue
            if (nx, ny) in walls or (nx, ny) in hazards or (nx, ny) in parent:
                continue
            # Prevent diagonal corner-cutting through walls
            if dx != 0 and dy != 0 and ((cx + dx, cy) in walls or (cx, cy + dy) in walls):
                continue
            parent[(nx, ny)] = (cx, cy)
            q.append((nx, ny))

    if goal not in parent:
        return None
    cur = goal
    while parent[cur] is not None and parent[cur] != start:
        cur = parent[cur]  # type: ignore[assignment]
    return cur


def generate_synthetic_dataset(
    out_dir: Union[str, Path],
    *,
    num_episodes: int = 24,
    max_steps_per_ep: int = 40,
    seed: int = 42,
) -> Path:
    """Generate procedural SS13 corridor/room/door/hazard/item navigation `.npz` shard."""
    rng = random.Random(seed)
    out_path = Path(out_dir)
    out_path.mkdir(parents=True, exist_ok=True)

    grids: List[np.ndarray] = []
    self_vecs: List[np.ndarray] = []
    actions: List[int] = []
    rewards: List[float] = []
    dones: List[int] = []
    collides: List[float] = []
    episode_ids: List[int] = []

    w, h = 21, 21

    for ep_idx in range(1, num_episodes + 1):
        # Build room + corridor divider wall with 1-2 closed airlocks + hazards + table + item
        walls: set[Tuple[int, int]] = set()
        for x in range(w):
            walls.add((x, 0))
            walls.add((x, h - 1))
        for y in range(h):
            walls.add((0, y))
            walls.add((w - 1, y))

        divider_x = rng.randint(7, 13)
        door_y = rng.randint(4, h - 5)
        closed_doors: set[Tuple[int, int]] = {(divider_x, door_y)}
        open_doors: set[Tuple[int, int]] = set()
        for y in range(1, h - 1):
            if y != door_y:
                walls.add((divider_x, y))

        # Add a few furniture obstacles & lava/fire hazards away from door
        tables: set[Tuple[int, int]] = set()
        hazards: set[Tuple[int, int]] = set()
        for _ in range(rng.randint(3, 6)):
            tx, ty = rng.randint(2, w - 3), rng.randint(2, h - 3)
            if abs(tx - divider_x) > 1 and (tx, ty) not in walls:
                tables.add((tx, ty))
        for _ in range(rng.randint(2, 5)):
            hx, hy = rng.randint(2, w - 3), rng.randint(2, h - 3)
            if abs(hx - divider_x) > 1 and (hx, hy) not in walls and (hx, hy) not in tables:
                hazards.add((hx, hy))

        blocked_static = walls | tables

        # Pick start on left side and goal on right side (or vice versa)
        left_start = rng.random() < 0.5
        def _free_tile(x_lo: int, x_hi: int) -> Tuple[int, int]:
            for _ in range(100):
                tx = rng.randint(x_lo, x_hi)
                ty = rng.randint(2, h - 3)
                if (tx, ty) not in blocked_static and (tx, ty) not in hazards and (tx, ty) not in closed_doors:
                    return (tx, ty)
            return (x_lo, door_y)

        if left_start:
            px, py = _free_tile(2, divider_x - 2)
            gx, gy = _free_tile(divider_x + 2, w - 3)
        else:
            px, py = _free_tile(divider_x + 2, w - 3)
            gx, gy = _free_tile(2, divider_x - 2)

        # Optional pickupable item placed near the path
        item_pos: Optional[Tuple[int, int]] = (gx, gy) if rng.random() < 0.4 else None

        visited: Dict[Tuple[int, int], float] = {}
        blockers: Dict[Tuple[int, int], float] = {}
        prev_pos: Optional[Tuple[int, int]] = None
        last_action = int(Action.IDLE)
        stuck_count = 0

        for step in range(max_steps_per_ep):
            for k in list(visited.keys()):
                visited[k] *= 0.92
                if visited[k] < 0.05:
                    del visited[k]
            visited[(px, py)] = 1.0

            # Build visible_atoms snapshot matching `GET /state` schema
            vis_atoms: List[Dict[str, Any]] = []
            aid = 1
            for y in range(max(0, py - 7), min(h, py + 8)):
                for x in range(max(0, px - 7), min(w, px + 8)):
                    aid += 1
                    if (x, y) in walls:
                        vis_atoms.append({"id": aid, "x": x, "y": y, "rank": 0, "name": "wall", "icon": "icons/turf/walls/wall.dmi", "state": "wall"})
                    elif (x, y) in hazards:
                        vis_atoms.append({"id": aid, "x": x, "y": y, "rank": 0, "name": "lava", "icon": "icons/turf/floors/lava.dmi", "state": "lava"})
                    else:
                        vis_atoms.append({"id": aid, "x": x, "y": y, "rank": 0, "name": "floor", "icon": "icons/turf/floors.dmi", "state": "floor"})
                    if (x, y) in closed_doors:
                        aid += 1
                        vis_atoms.append({"id": aid, "x": x, "y": y, "rank": 1, "name": "airlock", "icon": "icons/obj/doors/airlocks/public.dmi", "state": "closed", "density": True})
                    elif (x, y) in open_doors:
                        aid += 1
                        vis_atoms.append({"id": aid, "x": x, "y": y, "rank": 1, "name": "airlock", "icon": "icons/obj/doors/airlocks/public.dmi", "state": "open", "density": False})
                    if (x, y) in tables:
                        aid += 1
                        vis_atoms.append({"id": aid, "x": x, "y": y, "rank": 1, "name": "table", "icon": "icons/obj/smooth_structures/table.dmi", "state": "table", "density": True})
                    if item_pos == (x, y):
                        aid += 1
                        vis_atoms.append({"id": aid, "x": x, "y": y, "rank": 1, "name": "toolbox", "icon": "icons/obj/items/toolbox.dmi", "state": "toolbox", "density": False})

            state_dict = {
                "player": {"mob_id": 9999, "x": px, "y": py, "eye_x": px, "eye_y": py, "sprinting": True},
                "visible_atoms": vis_atoms,
                "hud_objects": [],
            }
            grid, self_vec = encode_state_to_obs(
                state_dict,
                goal_xy=(float(gx), float(gy)),
                prev_pos=prev_pos,
                visited=visited,
                blocker_history=blockers,
                last_action=last_action,
                stuck_count=stuck_count,
                as_numpy=True,
            )

            # Expert oracle chooses action
            nxt = _bfs_next_step((px, py), (gx, gy), blocked_static, hazards, w, h)
            will_collide = 0.0
            reward = -0.005
            done = 0

            if (px, py) == (gx, gy):
                if item_pos == (px, py):
                    act = int(Action.PICKUP_NEAREST)
                    item_pos = None
                    reward += 0.5
                else:
                    act = int(Action.IDLE)
                done = 1
            elif nxt is None:
                act = int(Action.STOP_AND_QUERY_CORTEX)
                done = 1
            elif nxt in closed_doors:
                act = int(Action.INTERACT_FRONT)
                closed_doors.remove(nxt)
                open_doors.add(nxt)
                reward += 0.15
            else:
                dx, dy = nxt[0] - px, nxt[1] - py
                act = delta_to_action(dx, dy)
                # Inject occasional 4% bump/collision samples so auxiliary collision head gets positives!
                if rng.random() < 0.04 and (px + dx, py + dy) not in closed_doors:
                    will_collide = 1.0
                    blockers[(px + dx, py + dy)] = 1.0
                    reward -= 0.05
                    stuck_count += 1
                else:
                    d0 = math.hypot(gx - px, gy - py)
                    d1 = math.hypot(gx - nxt[0], gy - nxt[1])
                    reward += 0.1 * (d0 - d1)
                    prev_pos = (px, py)
                    px, py = nxt
                    stuck_count = 0
                    if (px, py) == (gx, gy) and item_pos is None:
                        reward += 1.0
                        done = 1

            if step == max_steps_per_ep - 1:
                done = 1

            grids.append(grid)
            self_vecs.append(self_vec)
            actions.append(act)
            rewards.append(reward)
            dones.append(done)
            collides.append(will_collide)
            episode_ids.append(ep_idx)
            last_action = act

            if done:
                break

    shard_file = out_path / f"synthetic_ss13_seed{seed}.npz"
    save_shard_npz(
        shard_file,
        grids=np.stack(grids, axis=0),
        self_vecs=np.stack(self_vecs, axis=0),
        actions=np.asarray(actions, dtype=np.int64),
        rewards=np.asarray(rewards, dtype=np.float32),
        dones=np.asarray(dones, dtype=np.uint8),
        will_collide=np.asarray(collides, dtype=np.float32),
        episode_ids=np.asarray(episode_ids, dtype=np.int64),
        meta={"source": "synthetic_ss13", "num_episodes": num_episodes, "num_steps": len(actions)},
    )
    return shard_file


# ── Recurrent Episode Sequence Dataset ───────────────────────────────────────


def _compute_discounted_returns(rewards: np.ndarray, gamma: float = 0.95) -> np.ndarray:
    returns = np.zeros_like(rewards, dtype=np.float32)
    running = 0.0
    for i in range(len(rewards) - 1, -1, -1):
        running = float(rewards[i]) + gamma * running
        returns[i] = running
    return returns


@dataclass
class _EpisodeBlob:
    grids: np.ndarray
    self_vecs: np.ndarray
    actions: np.ndarray
    returns: np.ndarray
    will_collide: np.ndarray


class RecurrentEpisodeDataset(Dataset):
    """Slices contiguous episodes into fixed-length sequence windows `(T, ...)` with padding mask."""

    def __init__(
        self,
        episodes: Sequence[_EpisodeBlob],
        seq_len: int = 16,
        stride: int = 8,
    ) -> None:
        self.episodes = list(episodes)
        self.seq_len = max(1, int(seq_len))
        self.windows: List[Tuple[int, int, int]] = []  # (ep_idx, start, length)

        for ep_idx, ep in enumerate(self.episodes):
            n = len(ep.actions)
            if n == 0:
                continue
            if n <= self.seq_len:
                self.windows.append((ep_idx, 0, n))
            else:
                pos = 0
                while pos < n:
                    length = min(self.seq_len, n - pos)
                    self.windows.append((ep_idx, pos, length))
                    if pos + self.seq_len >= n:
                        break
                    pos += max(1, stride)

    def __len__(self) -> int:
        return len(self.windows)

    def __getitem__(self, idx: int) -> Dict[str, torch.Tensor]:
        ep_idx, start, length = self.windows[idx]
        ep = self.episodes[ep_idx]
        t = self.seq_len

        grid_out = np.zeros((t, GRID_CHANNELS, GRID_H, GRID_W), dtype=np.float32)
        self_out = np.zeros((t, SELF_DIM), dtype=np.float32)
        act_out = np.zeros((t,), dtype=np.int64)
        ret_out = np.zeros((t,), dtype=np.float32)
        col_out = np.zeros((t,), dtype=np.float32)
        mask_out = np.zeros((t,), dtype=np.float32)

        end = start + length
        grid_out[:length] = ep.grids[start:end]
        self_out[:length] = ep.self_vecs[start:end]
        act_out[:length] = ep.actions[start:end]
        ret_out[:length] = ep.returns[start:end]
        col_out[:length] = ep.will_collide[start:end]
        mask_out[:length] = 1.0

        return {
            "grid": torch.from_numpy(grid_out),
            "self_vec": torch.from_numpy(self_out),
            "action": torch.from_numpy(act_out),
            "ret": torch.from_numpy(ret_out),
            "will_collide": torch.from_numpy(col_out),
            "mask": torch.from_numpy(mask_out),
        }


def load_episodes_from_shards(
    data_dir: Union[str, Path],
    *,
    gamma: float = 0.95,
) -> Tuple[List[_EpisodeBlob], np.ndarray]:
    """Load all `.npz` shards and split cleanly on `dones` / `episode_ids` boundaries."""
    paths = iter_shard_paths(data_dir)
    if not paths:
        raise FileNotFoundError(f"No .npz shards found under {data_dir}")

    episodes: List[_EpisodeBlob] = []
    class_counts = np.zeros(NUM_ACTIONS, dtype=np.int64)

    for p in paths:
        data = load_shard_npz(p)
        g = np.asarray(data["grids"], dtype=np.float32)
        s = np.asarray(data["self_vecs"], dtype=np.float32)
        a = np.asarray(data["actions"], dtype=np.int64)
        r = np.asarray(data["rewards"], dtype=np.float32)
        d = np.asarray(data["dones"], dtype=np.uint8)
        c = np.asarray(data["will_collide"], dtype=np.float32)
        ep_ids = np.asarray(data.get("episode_ids", np.zeros_like(a)), dtype=np.int64)

        n = len(a)
        if n == 0:
            continue

        for cls_id in range(NUM_ACTIONS):
            class_counts[cls_id] += int(np.sum(a == cls_id))

        start = 0
        for i in range(n):
            boundary = bool(d[i]) or (i + 1 < n and ep_ids[i + 1] != ep_ids[i]) or (i == n - 1)
            if boundary:
                end = i + 1
                episodes.append(
                    _EpisodeBlob(
                        grids=g[start:end],
                        self_vecs=s[start:end],
                        actions=a[start:end],
                        returns=_compute_discounted_returns(r[start:end], gamma=gamma),
                        will_collide=c[start:end],
                    )
                )
                start = end

    return episodes, class_counts


def compute_class_weights(class_counts: np.ndarray) -> torch.Tensor:
    """Inverse-sqrt class frequency weights clamped to `[0.5, 5.0]` for balanced BC."""
    weights = np.ones(NUM_ACTIONS, dtype=np.float32)
    nonzero = class_counts > 0
    if np.any(nonzero):
        total = float(np.sum(class_counts))
        n_active = float(np.sum(nonzero))
        for i in range(NUM_ACTIONS):
            if class_counts[i] > 0:
                raw = math.sqrt(total / (n_active * float(class_counts[i])))
                weights[i] = float(np.clip(raw, 0.5, 5.0))
            else:
                weights[i] = 1.0
    return torch.from_numpy(weights)


def compute_macro_f1(preds: np.ndarray, targets: np.ndarray, num_classes: int = NUM_ACTIONS) -> float:
    f1s: List[float] = []
    for c in range(num_classes):
        tp = int(np.sum((preds == c) & (targets == c)))
        fp = int(np.sum((preds == c) & (targets != c)))
        fn = int(np.sum((preds != c) & (targets == c)))
        if tp + fn == 0:
            continue  # skip classes absent in validation split
        denom = 2 * tp + fp + fn
        f1s.append((2.0 * tp / denom) if denom > 0 else 0.0)
    return float(sum(f1s) / len(f1s)) if f1s else 0.0


# ── Stage 1: Behavior Cloning Trainer ────────────────────────────────────────


@dataclass
class BCTrainConfig:
    data_dir: Path
    out_dir: Path
    epochs: int = 20
    batch_size: int = 32
    seq_len: int = 16
    stride: int = 8
    lr: float = 3e-4
    weight_decay: float = 1e-4
    val_ratio: float = 0.15
    collide_loss_weight: float = 0.25
    value_loss_weight: float = 0.10
    grad_clip: float = 1.0
    seed: int = 42
    num_workers: int = 0
    export_onnx: bool = True
    resume_checkpoint: Optional[Path] = None


def train_bc(cfg: BCTrainConfig) -> Dict[str, Any]:
    """Run Stage 1 Behavior Cloning with mixed precision, cosine LR, and ONNX export."""
    random.seed(cfg.seed)
    np.random.seed(cfg.seed)
    torch.manual_seed(cfg.seed)

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    use_amp = device.type == "cuda"

    episodes, class_counts = load_episodes_from_shards(cfg.data_dir)
    if len(episodes) < 2:
        train_eps = episodes
        val_eps = episodes
    else:
        idxs = list(range(len(episodes)))
        random.Random(cfg.seed).shuffle(idxs)
        n_val = max(1, int(round(len(idxs) * cfg.val_ratio)))
        val_idx_set = set(idxs[:n_val])
        train_eps = [episodes[i] for i in idxs if i not in val_idx_set]
        val_eps = [episodes[i] for i in idxs if i in val_idx_set]

    train_ds = RecurrentEpisodeDataset(train_eps, seq_len=cfg.seq_len, stride=cfg.stride)
    val_ds = RecurrentEpisodeDataset(val_eps, seq_len=cfg.seq_len, stride=cfg.seq_len)

    train_loader = DataLoader(
        train_ds,
        batch_size=min(cfg.batch_size, max(1, len(train_ds))),
        shuffle=True,
        num_workers=cfg.num_workers,
        pin_memory=(device.type == "cuda"),
    )
    val_loader = DataLoader(
        val_ds,
        batch_size=min(cfg.batch_size, max(1, len(val_ds))),
        shuffle=False,
        num_workers=cfg.num_workers,
    )

    if cfg.resume_checkpoint is not None and cfg.resume_checkpoint.exists():
        model, _ = load_checkpoint(cfg.resume_checkpoint, device=device)
    else:
        model = SS13CerebellumNet(CerebellumConfig()).to(device)

    param_count = count_parameters(model)
    class_weights = compute_class_weights(class_counts).to(device)
    optimizer = torch.optim.AdamW(model.parameters(), lr=cfg.lr, weight_decay=cfg.weight_decay)

    total_steps = max(1, cfg.epochs * len(train_loader))
    warmup_steps = max(1, int(0.05 * total_steps))

    def _lr_lambda(step: int) -> float:
        if step < warmup_steps:
            return float(step + 1) / float(warmup_steps)
        prog = float(step - warmup_steps) / float(max(1, total_steps - warmup_steps))
        return 0.05 + 0.95 * 0.5 * (1.0 + math.cos(math.pi * min(1.0, prog)))

    scheduler = torch.optim.lr_scheduler.LambdaLR(optimizer, _lr_lambda)
    scaler = torch.amp.GradScaler("cuda", enabled=use_amp)

    cfg.out_dir.mkdir(parents=True, exist_ok=True)
    best_val_acc = -1.0
    history: List[Dict[str, float]] = []

    print(
        f"[BC] device={device.type} params={param_count:,} episodes={len(episodes)} "
        f"train_windows={len(train_ds)} val_windows={len(val_ds)} epochs={cfg.epochs}"
    )

    for epoch in range(1, cfg.epochs + 1):
        t0 = time.perf_counter()
        model.train()
        tr_loss_sum = 0.0
        tr_tokens = 0.0

        for batch in train_loader:
            grid = batch["grid"].to(device, non_blocking=True)
            svec = batch["self_vec"].to(device, non_blocking=True)
            act = batch["action"].to(device, non_blocking=True)
            ret = batch["ret"].to(device, non_blocking=True)
            col = batch["will_collide"].to(device, non_blocking=True)
            mask = batch["mask"].to(device, non_blocking=True)

            optimizer.zero_grad(set_to_none=True)
            with torch.amp.autocast(device_type=device.type, enabled=use_amp):
                logits, val_pred, col_logit, _ = model(grid, svec)
                ce_raw = F.cross_entropy(
                    logits.reshape(-1, NUM_ACTIONS),
                    act.reshape(-1),
                    weight=class_weights,
                    reduction="none",
                ).reshape_as(mask)
                denom = mask.sum().clamp_min(1.0)
                ce_loss = (ce_raw * mask).sum() / denom

                col_raw = F.binary_cross_entropy_with_logits(
                    col_logit.squeeze(-1), col, reduction="none"
                )
                col_loss = (col_raw * mask).sum() / denom

                val_raw = F.smooth_l1_loss(val_pred.squeeze(-1), ret, reduction="none")
                val_loss = (val_raw * mask).sum() / denom

                loss = ce_loss + cfg.collide_loss_weight * col_loss + cfg.value_loss_weight * val_loss

            scaler.scale(loss).backward()
            scaler.unscale_(optimizer)
            nn.utils.clip_grad_norm_(model.parameters(), cfg.grad_clip)
            scaler.step(optimizer)
            scaler.update()
            scheduler.step()

            toks = float(mask.sum().item())
            tr_loss_sum += float(loss.item()) * toks
            tr_tokens += toks

        # Validation pass
        model.eval()
        val_loss_sum = 0.0
        val_tokens = 0.0
        all_preds: List[np.ndarray] = []
        all_targets: List[np.ndarray] = []
        col_correct = 0.0

        with torch.no_grad():
            for batch in val_loader:
                grid = batch["grid"].to(device)
                svec = batch["self_vec"].to(device)
                act = batch["action"].to(device)
                ret = batch["ret"].to(device)
                col = batch["will_collide"].to(device)
                mask = batch["mask"].to(device)

                logits, val_pred, col_logit, _ = model(grid, svec)
                ce_raw = F.cross_entropy(
                    logits.reshape(-1, NUM_ACTIONS),
                    act.reshape(-1),
                    weight=class_weights,
                    reduction="none",
                ).reshape_as(mask)
                denom = mask.sum().clamp_min(1.0)
                ce_loss = (ce_raw * mask).sum() / denom
                col_loss = (
                    F.binary_cross_entropy_with_logits(col_logit.squeeze(-1), col, reduction="none")
                    * mask
                ).sum() / denom
                val_loss = (
                    F.smooth_l1_loss(val_pred.squeeze(-1), ret, reduction="none") * mask
                ).sum() / denom
                loss = ce_loss + cfg.collide_loss_weight * col_loss + cfg.value_loss_weight * val_loss

                valid = mask > 0.5
                preds = logits.argmax(dim=-1)[valid].cpu().numpy()
                targs = act[valid].cpu().numpy()
                all_preds.append(preds)
                all_targets.append(targs)

                col_p = (torch.sigmoid(col_logit.squeeze(-1)) >= 0.5).float()
                col_correct += float(((col_p == (col >= 0.5).float()) & valid).sum().item())

                toks = float(mask.sum().item())
                val_loss_sum += float(loss.item()) * toks
                val_tokens += toks

        preds_cat = np.concatenate(all_preds) if all_preds else np.zeros((0,), dtype=np.int64)
        targs_cat = np.concatenate(all_targets) if all_targets else np.zeros((0,), dtype=np.int64)
        val_acc = float(np.mean(preds_cat == targs_cat)) if len(targs_cat) else 0.0
        val_f1 = compute_macro_f1(preds_cat, targs_cat)
        val_col_acc = col_correct / max(1.0, val_tokens)
        tr_loss = tr_loss_sum / max(1.0, tr_tokens)
        val_loss_avg = val_loss_sum / max(1.0, val_tokens)
        elapsed_s = time.perf_counter() - t0

        row = {
            "epoch": float(epoch),
            "train_loss": tr_loss,
            "val_loss": val_loss_avg,
            "val_acc": val_acc,
            "val_macro_f1": val_f1,
            "val_collide_acc": val_col_acc,
            "lr": float(optimizer.param_groups[0]["lr"]),
            "elapsed_s": elapsed_s,
        }
        history.append(row)
        print(
            f"  Epoch {epoch:03d}/{cfg.epochs:03d} | tr_loss={tr_loss:.4f} val_loss={val_loss_avg:.4f} "
            f"val_acc={val_acc:.3f} macro_f1={val_f1:.3f} col_acc={val_col_acc:.3f} ({elapsed_s:.2f}s)"
        )

        save_checkpoint(cfg.out_dir / "last.pt", model, optimizer=optimizer, epoch=epoch, metrics=row)
        if val_acc >= best_val_acc:
            best_val_acc = val_acc
            save_checkpoint(cfg.out_dir / "best.pt", model, optimizer=optimizer, epoch=epoch, metrics=row)

    summary: Dict[str, Any] = {
        "stage": "bc",
        "device": device.type,
        "param_count": param_count,
        "best_val_acc": best_val_acc,
        "class_counts": [int(x) for x in class_counts.tolist()],
        "history": history,
    }

    if cfg.export_onnx:
        best_model, _ = load_checkpoint(cfg.out_dir / "best.pt", device="cpu")
        onnx_path = cfg.out_dir / "ss13_cerebellum.onnx"
        try:
            onnx_report = export_cerebellum_onnx(best_model, onnx_path, verify=True, benchmark_iters=20)
            summary["onnx"] = onnx_report
            summary["onnx_path"] = str(onnx_path)
            print(f"[BC] Exported ONNX -> {onnx_path} ({onnx_report})")
        except Exception as exc:
            summary["onnx_error"] = str(exc)
            print(f"[BC] ONNX export skipped/failed ({exc}); PyTorch checkpoint saved at {cfg.out_dir / 'best.pt'}")

    (cfg.out_dir / "metrics.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    return summary


# ── Stage 2: Gym-Style `DMRunHeadlessEnv` + Offline-to-Online PPO ────────────


class DMRunHeadlessEnv:
    """Gym-style RL environment wrapping a live `dmrun-client --headless-gpu --agent-api <PORT>`."""

    def __init__(
        self,
        base_url: str = "http://127.0.0.1:9100",
        *,
        goal_sampler: Optional[Callable[[Mapping[str, Any]], Tuple[float, float]]] = None,
        max_episode_steps: int = 200,
        step_wait_ms: int = 50,
        timeout_s: float = 5.0,
    ) -> None:
        self.base_url = base_url.rstrip("/")
        self.goal_sampler = goal_sampler
        self.max_episode_steps = int(max_episode_steps)
        self.step_wait_ms = int(step_wait_ms)
        self.timeout_s = float(timeout_s)

        self._step_count = 0
        self._goal_xy: Optional[Tuple[float, float]] = None
        self._prev_pos: Optional[Tuple[int, int]] = None
        self._visited: Dict[Tuple[int, int], float] = {}
        self._blockers: Dict[Tuple[int, int], float] = {}
        self._last_action = int(Action.IDLE)
        self._stuck_count = 0
        self._last_state: Dict[str, Any] = {}

    def _http_json(self, method: str, path: str, payload: Optional[Mapping[str, Any]] = None) -> Dict[str, Any]:
        body = json.dumps(payload).encode("utf-8") if payload is not None else None
        headers = {"Content-Type": "application/json"} if body is not None else {}
        req = urllib.request.Request(self.base_url + path, data=body, headers=headers, method=method)
        with urllib.request.urlopen(req, timeout=self.timeout_s) as resp:
            return json.loads(resp.read().decode("utf-8"))

    def reset(self, goal_xy: Optional[Tuple[float, float]] = None) -> Tuple[Tuple[np.ndarray, np.ndarray], Dict[str, Any]]:
        self._step_count = 0
        self._prev_pos = None
        self._visited.clear()
        self._blockers.clear()
        self._last_action = int(Action.IDLE)
        self._stuck_count = 0

        state = self._http_json("GET", "/state")
        self._last_state = state
        px = int(state.get("player", {}).get("x", 0))
        py = int(state.get("player", {}).get("y", 0))

        if goal_xy is not None:
            self._goal_xy = (float(goal_xy[0]), float(goal_xy[1]))
        elif self.goal_sampler is not None:
            self._goal_xy = self.goal_sampler(state)
        else:
            # Default local navigation goal: pick a random offset 5..12 tiles away
            ang = random.uniform(0.0, 2.0 * math.pi)
            rad = random.uniform(5.0, 12.0)
            self._goal_xy = (float(round(px + rad * math.cos(ang))), float(round(py + rad * math.sin(ang))))

        self._visited[(px, py)] = 1.0
        obs = encode_state_to_obs(
            state,
            goal_xy=self._goal_xy,
            prev_pos=None,
            visited=self._visited,
            blocker_history=self._blockers,
            last_action=self._last_action,
            stuck_count=0,
            as_numpy=True,
        )
        return obs, {"goal_xy": self._goal_xy, "pos": (px, py)}

    def _find_adjacent_atom(self, state: Mapping[str, Any], target_channel: int) -> Optional[int]:
        px = int(state.get("player", {}).get("x", 0))
        py = int(state.get("player", {}).get("y", 0))
        best_id: Optional[int] = None
        best_d = 999
        for a in state.get("visible_atoms") or ():
            if not isinstance(a, Mapping):
                continue
            ax, ay = int(a.get("x", -999)), int(a.get("y", -999))
            d = max(abs(ax - px), abs(ay - py))
            if d > 1 or d == 0:
                continue
            ch = classify_atom_channel(
                rank=int(a.get("rank", 1)),
                name=str(a.get("name", "")),
                icon=str(a.get("icon", "")),
                state=str(a.get("state", "")),
            )
            if ch == target_channel and d < best_d:
                best_d = d
                best_id = int(a["id"])
        return best_id

    def step(self, action_id: int) -> Tuple[Tuple[np.ndarray, np.ndarray], float, bool, bool, Dict[str, Any]]:
        act = int(action_id)
        prev_state = self._last_state
        px0 = int(prev_state.get("player", {}).get("x", 0))
        py0 = int(prev_state.get("player", {}).get("y", 0))

        query_cortex = False
        if 1 <= act <= 8:
            self._http_json(
                "POST",
                "/key",
                {"action": "tap", "key": ACTION_TO_AGENT_KEY[act], "hold_ms": self.step_wait_ms},
            )
        elif act == int(Action.INTERACT_FRONT):
            door_id = self._find_adjacent_atom(prev_state, CH_CLOSED_DOOR)
            if door_id is not None:
                self._http_json("POST", "/click_atom", {"id": door_id, "button": "left"})
        elif act == int(Action.PICKUP_NEAREST):
            item_id = self._find_adjacent_atom(prev_state, CH_ITEM)
            if item_id is not None:
                self._http_json("POST", "/click_atom", {"id": item_id, "button": "left"})
        elif act == int(Action.DODGE_BACK):
            # Step away from last movement direction (or South fallback)
            ldx, ldy = action_to_delta(self._last_action)
            back_act = delta_to_action(-ldx, -ldy) if (ldx or ldy) else int(Action.MOVE_S)
            self._http_json(
                "POST",
                "/key",
                {"action": "tap", "key": ACTION_TO_AGENT_KEY[back_act], "hold_ms": self.step_wait_ms},
            )
        elif act == int(Action.STOP_AND_QUERY_CORTEX):
            query_cortex = True

        self._http_json("POST", "/step", {"frames": 1, "wait_ms": self.step_wait_ms})
        next_state = self._http_json("GET", "/state")
        self._last_state = next_state
        px1 = int(next_state.get("player", {}).get("x", px0))
        py1 = int(next_state.get("player", {}).get("y", py0))

        collided = (1 <= act <= 8) and (px1 == px0 and py1 == py0)
        if collided:
            self._stuck_count += 1
            ddx, ddy = action_to_delta(act)
            self._blockers[(px0 + ddx, py0 + ddy)] = 1.0
        else:
            self._stuck_count = 0

        for k in list(self._visited.keys()):
            self._visited[k] *= 0.92
            if self._visited[k] < 0.05:
                del self._visited[k]
        for k in list(self._blockers.keys()):
            self._blockers[k] *= 0.85
            if self._blockers[k] < 0.05:
                del self._blockers[k]
        self._visited[(px1, py1)] = 1.0

        reward = -0.005
        terminated = False
        if self._goal_xy is not None:
            d0 = math.hypot(self._goal_xy[0] - px0, self._goal_xy[1] - py0)
            d1 = math.hypot(self._goal_xy[0] - px1, self._goal_xy[1] - py1)
            reward += 0.1 * (d0 - d1)
            if d1 < 1.2:
                reward += 1.5
                terminated = True
        if collided:
            reward -= 0.05

        self._step_count += 1
        truncated = self._step_count >= self.max_episode_steps
        self._prev_pos = (px0, py0)
        self._last_action = act

        obs = encode_state_to_obs(
            next_state,
            goal_xy=self._goal_xy,
            prev_pos=self._prev_pos,
            visited=self._visited,
            blocker_history=self._blockers,
            last_action=self._last_action,
            stuck_count=self._stuck_count,
            as_numpy=True,
        )
        return obs, float(reward), terminated, truncated, {
            "pos": (px1, py1),
            "collided": collided,
            "query_cortex": query_cortex,
        }

    def close(self) -> None:
        return None


@dataclass
class PPOFineTuneConfig:
    bc_checkpoint: Path
    out_dir: Path
    agent_url: str = "http://127.0.0.1:9100"
    total_updates: int = 20
    rollout_steps: int = 128
    ppo_epochs: int = 4
    lr: float = 1e-4
    gamma: float = 0.99
    gae_lambda: float = 0.95
    clip_eps: float = 0.2
    vf_coef: float = 0.5
    ent_coef: float = 0.01
    bc_kl_coef: float = 0.05
    max_grad_norm: float = 0.5


def train_ppo(cfg: PPOFineTuneConfig, env: Optional[DMRunHeadlessEnv] = None) -> Dict[str, Any]:
    """Stage 2 Offline-to-Online Recurrent PPO fine-tuning anchored to the Stage 1 BC policy."""
    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    policy, _ = load_checkpoint(cfg.bc_checkpoint, device=device)
    policy.train()

    # Frozen BC anchor policy prevents catastrophic forgetting of human priors
    bc_anchor, _ = load_checkpoint(cfg.bc_checkpoint, device=device)
    bc_anchor.eval()
    for p in bc_anchor.parameters():
        p.requires_grad_(False)

    optimizer = torch.optim.AdamW(policy.parameters(), lr=cfg.lr, eps=1e-5)
    own_env = env is None
    active_env = env or DMRunHeadlessEnv(cfg.agent_url)
    cfg.out_dir.mkdir(parents=True, exist_ok=True)

    obs, _ = active_env.reset()
    h = policy.init_hidden(1, device=device)
    update_logs: List[Dict[str, float]] = []

    try:
        for upd in range(1, cfg.total_updates + 1):
            grids_buf, svec_buf, acts_buf, logp_buf, rew_buf, val_buf, done_buf = [], [], [], [], [], [], []
            h_start = h.detach().clone()

            policy.eval()
            for _ in range(cfg.rollout_steps):
                g_t = torch.from_numpy(obs[0]).unsqueeze(0).to(device)
                s_t = torch.from_numpy(obs[1]).unsqueeze(0).to(device)
                with torch.no_grad():
                    logits, value, _col, h = policy(g_t, s_t, h)
                    dist = torch.distributions.Categorical(logits=logits)
                    act_t = dist.sample()
                    logp_t = dist.log_prob(act_t)

                next_obs, reward, terminated, truncated, _info = active_env.step(int(act_t.item()))
                done = terminated or truncated

                grids_buf.append(obs[0])
                svec_buf.append(obs[1])
                acts_buf.append(int(act_t.item()))
                logp_buf.append(float(logp_t.item()))
                rew_buf.append(float(reward))
                val_buf.append(float(value.item()))
                done_buf.append(1.0 if done else 0.0)

                if done:
                    obs, _ = active_env.reset()
                    h = policy.init_hidden(1, device=device)
                else:
                    obs = next_obs

            # Bootstrap value + GAE-lambda
            with torch.no_grad():
                g_last = torch.from_numpy(obs[0]).unsqueeze(0).to(device)
                s_last = torch.from_numpy(obs[1]).unsqueeze(0).to(device)
                _, next_val_t, _, _ = policy(g_last, s_last, h)
                next_val = float(next_val_t.item())

            adv = np.zeros(cfg.rollout_steps, dtype=np.float32)
            gae = 0.0
            for t in reversed(range(cfg.rollout_steps)):
                non_term = 1.0 - done_buf[t]
                nv = next_val if t == cfg.rollout_steps - 1 else val_buf[t + 1]
                delta = rew_buf[t] + cfg.gamma * nv * non_term - val_buf[t]
                gae = delta + cfg.gamma * cfg.gae_lambda * non_term * gae
                adv[t] = gae
            returns = adv + np.asarray(val_buf, dtype=np.float32)
            adv_norm = (adv - adv.mean()) / (adv.std() + 1e-8)

            g_seq = torch.from_numpy(np.stack(grids_buf, axis=0)).unsqueeze(0).to(device)
            s_seq = torch.from_numpy(np.stack(svec_buf, axis=0)).unsqueeze(0).to(device)
            a_seq = torch.tensor(acts_buf, dtype=torch.long, device=device).unsqueeze(0)
            old_logp = torch.tensor(logp_buf, dtype=torch.float32, device=device).unsqueeze(0)
            adv_t = torch.from_numpy(adv_norm).unsqueeze(0).to(device)
            ret_t = torch.from_numpy(returns).unsqueeze(0).to(device)

            with torch.no_grad():
                bc_logits, _, _, _ = bc_anchor(g_seq, s_seq, h_start)
                bc_log_probs = F.log_softmax(bc_logits, dim=-1)

            policy.train()
            last_loss = 0.0
            for _ in range(cfg.ppo_epochs):
                logits, values, _, _ = policy(g_seq, s_seq, h_start)
                dist = torch.distributions.Categorical(logits=logits)
                new_logp = dist.log_prob(a_seq)
                entropy = dist.entropy().mean()

                ratio = torch.exp(new_logp - old_logp)
                surr1 = ratio * adv_t
                surr2 = torch.clamp(ratio, 1.0 - cfg.clip_eps, 1.0 + cfg.clip_eps) * adv_t
                pi_loss = -torch.min(surr1, surr2).mean()
                vf_loss = F.mse_loss(values.squeeze(-1), ret_t)

                # KL(pi || pi_BC) anchor
                cur_log_probs = F.log_softmax(logits, dim=-1)
                kl_bc = F.kl_div(bc_log_probs, cur_log_probs.exp(), reduction="batchmean")

                loss = pi_loss + cfg.vf_coef * vf_loss - cfg.ent_coef * entropy + cfg.bc_kl_coef * kl_bc
                optimizer.zero_grad(set_to_none=True)
                loss.backward()
                nn.utils.clip_grad_norm_(policy.parameters(), cfg.max_grad_norm)
                optimizer.step()
                last_loss = float(loss.item())

            ep_rew = float(sum(rew_buf))
            update_logs.append({"update": float(upd), "loss": last_loss, "rollout_reward": ep_rew})
            print(f"[PPO] update={upd:03d}/{cfg.total_updates:03d} loss={last_loss:.4f} rollout_reward={ep_rew:.3f}")
            save_checkpoint(cfg.out_dir / "ppo_latest.pt", policy, optimizer=optimizer, epoch=upd, metrics=update_logs[-1])
    finally:
        if own_env:
            active_env.close()

    return {"stage": "ppo", "updates": update_logs}


# ── Synthetic End-to-End Smoke Mode ──────────────────────────────────────────


def run_synthetic_smoke(out_dir: Union[str, Path], epochs: int = 2) -> Dict[str, Any]:
    """End-to-end synthetic smoke test: data gen -> BC train -> ONNX export -> inference (< 10s)."""
    t0 = time.perf_counter()
    root = Path(out_dir)
    data_dir = root / "synthetic_data"
    ckpt_dir = root / "checkpoints"

    generate_synthetic_dataset(data_dir, num_episodes=16, max_steps_per_ep=30, seed=1337)
    summary = train_bc(
        BCTrainConfig(
            data_dir=data_dir,
            out_dir=ckpt_dir,
            epochs=epochs,
            batch_size=16,
            seq_len=12,
            stride=6,
            lr=1e-3,
            export_onnx=True,
        )
    )

    # Verify runtime `CerebellumPolicy` loads exported model (ONNX if available, else .pt)
    model_file = ckpt_dir / "ss13_cerebellum.onnx"
    if not model_file.exists():
        model_file = ckpt_dir / "best.pt"
    policy = CerebellumPolicy(model_file, allow_heuristic_fallback=False)
    sample_state = {
        "player": {"mob_id": 1, "x": 10, "y": 10, "eye_x": 10, "eye_y": 10, "sprinting": True},
        "visible_atoms": [
            {"id": 2, "x": 11, "y": 10, "rank": 1, "name": "airlock", "icon": "icons/obj/doors/airlock.dmi", "state": "closed"},
            {"id": 3, "x": 10, "y": 11, "rank": 0, "name": "wall", "icon": "icons/turf/walls/wall.dmi", "state": "wall"},
        ],
        "hud_objects": [],
    }
    decision = policy.act_detailed(sample_state, goal_xy=(15.0, 10.0))
    elapsed = time.perf_counter() - t0
    summary["smoke_inference"] = {
        "backend": decision.backend,
        "action_id": decision.action_id,
        "action_name": decision.action_name,
        "confidence": decision.confidence,
        "latency_ms": decision.latency_ms,
        "total_smoke_s": elapsed,
    }
    print(
        f"[SMOKE OK] backend={decision.backend} action={decision.action_name} "
        f"latency={decision.latency_ms:.2f}ms total={elapsed:.2f}s"
    )
    return summary


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Train SS13 System 1 Neural Cerebellum (BC / PPO).")
    parser.add_argument("--stage", choices=("bc", "ppo"), default="bc")
    parser.add_argument("--data-dir", type=Path, default=Path("tools/ai-neural/data"))
    parser.add_argument("--out-dir", type=Path, default=Path("tools/ai-neural/checkpoints"))
    parser.add_argument("--epochs", type=int, default=20)
    parser.add_argument("--batch-size", type=int, default=32)
    parser.add_argument("--seq-len", type=int, default=16)
    parser.add_argument("--stride", type=int, default=8)
    parser.add_argument("--lr", type=float, default=3e-4)
    parser.add_argument("--resume", type=Path, default=None)
    parser.add_argument("--no-export-onnx", action="store_true")
    parser.add_argument("--agent-url", type=str, default="http://127.0.0.1:9100")
    parser.add_argument("--ppo-updates", type=int, default=20)
    parser.add_argument("--synthetic-smoke", action="store_true", help="Run fast end-to-end synthetic smoke test.")
    args = parser.parse_args(argv)

    if args.synthetic_smoke:
        run_synthetic_smoke(args.out_dir, epochs=min(args.epochs, 3))
        return 0

    if args.stage == "bc":
        train_bc(
            BCTrainConfig(
                data_dir=args.data_dir,
                out_dir=args.out_dir,
                epochs=args.epochs,
                batch_size=args.batch_size,
                seq_len=args.seq_len,
                stride=args.stride,
                lr=args.lr,
                export_onnx=not args.no_export_onnx,
                resume_checkpoint=args.resume,
            )
        )
    else:
        ckpt = args.resume or (args.out_dir / "best.pt")
        train_ppo(
            PPOFineTuneConfig(
                bc_checkpoint=ckpt,
                out_dir=args.out_dir,
                agent_url=args.agent_url,
                total_updates=args.ppo_updates,
            )
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
