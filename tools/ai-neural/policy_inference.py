"""Lightweight `< 2 ms` System 1 Neural Cerebellum runtime inference (`CerebellumPolicy`).

Designed for direct drop-in integration with `tools/ai-player/fast_brain.py`:
  - Loads `ss13_cerebellum.onnx` via `onnxruntime` (auto-selecting CUDA on RTX 4070 with
    CPU fallback) when available,
  - Falls back automatically to PyTorch (`SS13CerebellumNet` from `.pt` checkpoint),
  - Optionally provides a lightweight pure-Python safety heuristic fallback when no trained
    weights are present yet (useful for tests or bootstrapping before first Colab run).

Maintains stateful GRU(256) working memory + visited/blocker tile decay + stuck detection
across 20 Hz ticks, with `reset()` on episode/task transitions.
"""

from __future__ import annotations

import math
import random
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Dict, List, Mapping, Optional, Sequence, Tuple, Union

if __package__:
    from .npz_io import HAS_NUMPY, np
    from .schema import (
        ACTION_NAMES,
        CH_CLOSED_DOOR,
        CH_HAZARD,
        CH_ITEM,
        CH_TABLE,
        CH_WALL,
        GRID_RADIUS,
        NUM_ACTIONS,
        Action,
        action_to_delta,
        delta_to_action,
        encode_state_to_obs,
        world_to_grid,
    )
else:
    from npz_io import HAS_NUMPY, np
    from schema import (
        ACTION_NAMES,
        CH_CLOSED_DOOR,
        CH_HAZARD,
        CH_ITEM,
        CH_TABLE,
        CH_WALL,
        GRID_RADIUS,
        NUM_ACTIONS,
        Action,
        action_to_delta,
        delta_to_action,
        encode_state_to_obs,
        world_to_grid,
    )


@dataclass
class PolicyDecision:
    action_id: int
    action_name: str
    confidence: float
    value: float
    collide_prob: float
    should_query_cortex: bool
    latency_ms: float
    backend: str
    probs: List[float]


def _softmax_py(logits: Sequence[float], temperature: float = 1.0) -> List[float]:
    t = max(1e-4, float(temperature))
    scaled = [float(x) / t for x in logits]
    m = max(scaled)
    exps = [math.exp(x - m) for x in scaled]
    s = sum(exps) or 1.0
    return [e / s for e in exps]


def _sigmoid_py(x: float) -> float:
    if x >= 0:
        z = math.exp(-x)
        return 1.0 / (1.0 + z)
    z = math.exp(x)
    return z / (1.0 + z)


def _sample_categorical(probs: Sequence[float]) -> int:
    r = random.random()
    acc = 0.0
    for idx, p in enumerate(probs):
        acc += p
        if r <= acc:
            return idx
    return len(probs) - 1


class CerebellumPolicy:
    """20 Hz System 1 Neural Policy with stateful GRU(256) memory.

    Example (`tools/ai-player/fast_brain.py`):
        policy = CerebellumPolicy("tools/ai-neural/checkpoints/ss13_cerebellum.onnx")
        action_id = policy.act(state_dict, goal_xy=(124, 98))
    """

    def __init__(
        self,
        model_path: Optional[Union[str, Path]] = None,
        *,
        device: str = "auto",
        gru_hidden_dim: int = 256,
        cortex_confidence_threshold: float = 0.18,
        max_stuck_before_cortex: int = 8,
        allow_heuristic_fallback: bool = True,
    ) -> None:
        self.model_path = Path(model_path) if model_path is not None else None
        self.device = device
        self.gru_hidden_dim = int(gru_hidden_dim)
        self.cortex_confidence_threshold = float(cortex_confidence_threshold)
        self.max_stuck_before_cortex = int(max_stuck_before_cortex)
        self.allow_heuristic_fallback = bool(allow_heuristic_fallback)

        self.backend: str = "heuristic"
        self._ort_session: Any = None
        self._torch_model: Any = None
        self._torch_device: Any = None

        # Stateful recurrent working memory & short-term spatial decay maps
        self._hidden: Any = None
        self._prev_pos: Optional[Tuple[int, int]] = None
        self._visited: Dict[Tuple[int, int], float] = {}
        self._blockers: Dict[Tuple[int, int], float] = {}
        self._last_action: int = int(Action.IDLE)
        self._stuck_count: int = 0

        # Telemetry
        self.step_count: int = 0
        self.last_latency_ms: float = 0.0
        self._total_latency_ms: float = 0.0

        self._load_backend()
        self.reset()

    @property
    def avg_latency_ms(self) -> float:
        return self._total_latency_ms / self.step_count if self.step_count > 0 else 0.0

    def _load_backend(self) -> None:
        if self.model_path is None or not self.model_path.exists():
            if not self.allow_heuristic_fallback:
                raise FileNotFoundError(f"Cerebellum model not found: {self.model_path}")
            self.backend = "heuristic"
            return

        suffix = self.model_path.suffix.lower()

        # 1. Preferred: ONNX Runtime (< 2 ms on RTX 4070 CUDA / fast CPU)
        if suffix == ".onnx":
            try:
                import onnxruntime as ort  # type: ignore

                if not HAS_NUMPY:
                    raise ImportError("NumPy is required for onnxruntime inference")
                avail = ort.get_available_providers()
                if self.device == "cpu":
                    providers = ["CPUExecutionProvider"]
                elif self.device in ("auto", "cuda") and "CUDAExecutionProvider" in avail:
                    providers = ["CUDAExecutionProvider", "CPUExecutionProvider"]
                else:
                    providers = ["CPUExecutionProvider"]

                sess_opts = ort.SessionOptions()
                sess_opts.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
                sess_opts.intra_op_num_threads = 2
                self._ort_session = ort.InferenceSession(
                    str(self.model_path), sess_options=sess_opts, providers=providers
                )
                # Inspect hidden dim from `h_in` input if present
                for inp in self._ort_session.get_inputs():
                    if inp.name == "h_in" and len(inp.shape) == 3 and isinstance(inp.shape[2], int):
                        self.gru_hidden_dim = int(inp.shape[2])
                self.backend = f"onnxruntime({self._ort_session.get_providers()[0]})"
                return
            except ImportError:
                # If a sibling `.pt` checkpoint exists, try PyTorch automatically.
                sibling_pt = self.model_path.with_suffix(".pt")
                if sibling_pt.exists():
                    self.model_path = sibling_pt
                    suffix = ".pt"
                elif not self.allow_heuristic_fallback:
                    raise
                else:
                    self.backend = "heuristic"
                    return

        # 2. PyTorch checkpoint fallback
        if suffix in (".pt", ".pth"):
            try:
                import torch
                if __package__:
                    from .model import load_checkpoint
                else:
                    from model import load_checkpoint

                if self.device == "auto":
                    dev = torch.device("cuda" if torch.cuda.is_available() else "cpu")
                else:
                    dev = torch.device(self.device)
                model, _ = load_checkpoint(self.model_path, device=dev)
                self._torch_model = model
                self._torch_device = dev
                self.gru_hidden_dim = model.config.gru_hidden_dim
                self.backend = f"pytorch({dev.type})"
                return
            except ImportError:
                if not self.allow_heuristic_fallback:
                    raise
                self.backend = "heuristic"
                return

        if not self.allow_heuristic_fallback:
            raise ValueError(f"Unsupported model extension: {self.model_path}")
        self.backend = "heuristic"

    def reset(self) -> None:
        """Reset GRU hidden state and short-term navigation memory for a new task/episode."""
        if self._ort_session is not None and HAS_NUMPY:
            self._hidden = np.zeros((1, 1, self.gru_hidden_dim), dtype=np.float32)
        elif self._torch_model is not None:
            self._hidden = self._torch_model.init_hidden(batch_size=1, device=self._torch_device)
        else:
            self._hidden = None

        self._prev_pos = None
        self._visited.clear()
        self._blockers.clear()
        self._last_action = int(Action.IDLE)
        self._stuck_count = 0

    def _update_spatial_memory(self, px: int, py: int) -> None:
        for k in list(self._visited.keys()):
            self._visited[k] *= 0.92
            if self._visited[k] < 0.05:
                del self._visited[k]
        for k in list(self._blockers.keys()):
            self._blockers[k] *= 0.85
            if self._blockers[k] < 0.05:
                del self._blockers[k]

        if self._prev_pos is not None:
            if self._prev_pos == (px, py) and 1 <= self._last_action <= 8:
                self._stuck_count += 1
                ddx, ddy = action_to_delta(self._last_action)
                self._blockers[(px + ddx, py + ddy)] = 1.0
            else:
                self._stuck_count = 0

        self._visited[(px, py)] = 1.0

    def _heuristic_forward(self, grid: Any, self_vec: Any) -> Tuple[List[float], float, float]:
        """Fast deterministic local navigation fallback when no neural weights are loaded."""
        logits = [-1.0] * NUM_ACTIONS
        logits[int(Action.IDLE)] = -0.2

        goal_dx = float(self_vec[4])
        goal_dy = float(self_vec[5])
        goal_dist = float(self_vec[6])
        door_in_front = float(self_vec[12]) > 0.5
        hazard_nearby = float(self_vec[13]) > 0.5

        if door_in_front and goal_dist > 0.01:
            logits[int(Action.INTERACT_FRONT)] = 3.0

        # Score each of the 8 movement directions
        for act_id in range(1, 9):
            ddx, ddy = action_to_delta(act_id)
            gy, gx = GRID_RADIUS - ddy, GRID_RADIUS + ddx
            blocked = (
                float(grid[CH_WALL][gy][gx]) > 0.5
                or float(grid[CH_TABLE][gy][gx]) > 0.5
                or float(grid[CH_HAZARD][gy][gx]) > 0.5
            )
            closed_door = float(grid[CH_CLOSED_DOOR][gy][gx]) > 0.5
            blocker_pen = float(grid[11][gy][gx])
            visited_pen = float(grid[10][gy][gx])
            align = (ddx * goal_dx + ddy * goal_dy) / (math.hypot(ddx, ddy) or 1.0)

            if blocked:
                logits[act_id] = -5.0
            elif closed_door and align > 0.2:
                logits[int(Action.INTERACT_FRONT)] = max(logits[int(Action.INTERACT_FRONT)], 3.2)
                logits[act_id] = 0.5
            else:
                logits[act_id] = 2.0 * align - 0.6 * visited_pen - 1.5 * blocker_pen

        if hazard_nearby and max(logits[1:9]) < -1.0:
            logits[int(Action.DODGE_BACK)] = 2.5

        if self._stuck_count >= self.max_stuck_before_cortex:
            logits[int(Action.STOP_AND_QUERY_CORTEX)] = 4.0

        # Estimate collision probability for top move
        best_act = max(range(NUM_ACTIONS), key=lambda i: logits[i])
        col_logit = -2.0
        if 1 <= best_act <= 8:
            ddx, ddy = action_to_delta(best_act)
            gy, gx = GRID_RADIUS - ddy, GRID_RADIUS + ddx
            if float(grid[CH_WALL][gy][gx]) > 0.5 or float(grid[CH_CLOSED_DOOR][gy][gx]) > 0.5:
                col_logit = 2.0
        return logits, 0.0, col_logit

    def act_detailed(
        self,
        state_dict: Mapping[str, Any],
        goal_xy: Optional[Tuple[float, float]] = None,
        *,
        deterministic: bool = True,
        temperature: float = 1.0,
    ) -> PolicyDecision:
        """Run one 20 Hz inference tick and return full `PolicyDecision` diagnostics."""
        t0 = time.perf_counter()

        player = state_dict.get("player") if isinstance(state_dict.get("player"), Mapping) else {}
        px = int(player.get("x", player.get("eye_x", 0)))
        py = int(player.get("y", player.get("eye_y", 0)))
        self._update_spatial_memory(px, py)

        grid, self_vec = encode_state_to_obs(
            state_dict,
            goal_xy=goal_xy,
            prev_pos=self._prev_pos,
            visited=self._visited,
            blocker_history=self._blockers,
            last_action=self._last_action,
            stuck_count=self._stuck_count,
        )

        if self._ort_session is not None and HAS_NUMPY:
            g_in = np.expand_dims(np.asarray(grid, dtype=np.float32), axis=0)
            s_in = np.expand_dims(np.asarray(self_vec, dtype=np.float32), axis=0)
            logits_arr, val_arr, col_arr, h_out = self._ort_session.run(
                ["logits", "value", "collide_logit", "h_out"],
                {"grid": g_in, "self_vec": s_in, "h_in": self._hidden},
            )
            self._hidden = h_out
            logits_list = [float(x) for x in logits_arr[0].tolist()]
            value = float(val_arr[0][0])
            collide_logit = float(col_arr[0][0])
        elif self._torch_model is not None:
            import torch

            with torch.no_grad():
                g_t = torch.as_tensor(grid, dtype=torch.float32, device=self._torch_device).unsqueeze(0)
                s_t = torch.as_tensor(self_vec, dtype=torch.float32, device=self._torch_device).unsqueeze(0)
                logits_t, val_t, col_t, h_out = self._torch_model(g_t, s_t, self._hidden)
                self._hidden = h_out
                logits_list = [float(x) for x in logits_t[0].detach().cpu().tolist()]
                value = float(val_t[0, 0].detach().cpu().item())
                collide_logit = float(col_t[0, 0].detach().cpu().item())
        else:
            logits_list, value, collide_logit = self._heuristic_forward(grid, self_vec)

        probs = _softmax_py(logits_list, temperature=temperature)
        if deterministic:
            action_id = max(range(NUM_ACTIONS), key=lambda i: probs[i])
        else:
            action_id = _sample_categorical(probs)

        confidence = float(probs[action_id])
        collide_prob = _sigmoid_py(collide_logit)

        should_query_cortex = (
            action_id == int(Action.STOP_AND_QUERY_CORTEX)
            or confidence < self.cortex_confidence_threshold
            or self._stuck_count >= self.max_stuck_before_cortex
        )
        if should_query_cortex and self._stuck_count >= self.max_stuck_before_cortex:
            action_id = int(Action.STOP_AND_QUERY_CORTEX)

        self._prev_pos = (px, py)
        self._last_action = action_id

        latency_ms = (time.perf_counter() - t0) * 1000.0
        self.step_count += 1
        self.last_latency_ms = latency_ms
        self._total_latency_ms += latency_ms

        return PolicyDecision(
            action_id=action_id,
            action_name=ACTION_NAMES[action_id],
            confidence=confidence,
            value=value,
            collide_prob=collide_prob,
            should_query_cortex=should_query_cortex,
            latency_ms=latency_ms,
            backend=self.backend,
            probs=probs,
        )

    def act(
        self,
        state_dict: Mapping[str, Any],
        goal_xy: Optional[Tuple[float, float]] = None,
        *,
        deterministic: bool = True,
        temperature: float = 1.0,
    ) -> int:
        """Primary `fast_brain.py`-compatible entrypoint: returns discrete `action_id` in `0..12`."""
        return self.act_detailed(
            state_dict,
            goal_xy=goal_xy,
            deterministic=deterministic,
            temperature=temperature,
        ).action_id
