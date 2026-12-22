# SS13 System 1 Neural Cerebellum (`tools/ai-neural`)

Standalone **System 1 Neural Policy (Cerebellum)** training and `< 2 ms` inference pipeline designed to train on **Google Colab GPU** (`colab-profile c`) and run at **20 Hz** locally on an RTX 4070 alongside a System 2 LLM Cortex (`tools/ai-player/fast_brain.py`).

## Architecture Overview

| Component | File | Purpose |
|---|---|---|
| Observation & Action Spec | [`schema.py`](schema.py) | Shared `(12, 15, 15)` semantic grid + `(16,)` self-state vector + `13` discrete 20 Hz actions; direct `encode_state_to_obs()` from `dmrun-client` `GET /state` JSON. |
| Compressed Shard I/O | [`npz_io.py`](npz_io.py) | Standard NumPy `.npz` shard writer/reader with zero-dependency pure-Python stdlib `.npy` v1.0 fallback. |
| Real Human `.dmrec` Extractor | [`dmrec_extractor.py`](dmrec_extractor.py) | Parses production DMRun `DMRREC1` `.dmrec` & `.dmrec.partial` files (raw deflate, SHA-256 verification, baseline/keyframe/delta chunks, POV views), auto-detects human player mobs, upsamples to 20 Hz with door/item/hazard labels + hindsight goals. |
| Passive 10–20 Hz Live Recorder | [`trajectory_recorder.py`](trajectory_recorder.py) | Connects to one or more `dmrun-client --agent-api <PORT>` instances (or called in-process by `fast_brain.py`) and flushes `.npz` shards. |
| Spatial-Temporal Network | [`model.py`](model.py) | `SS13CerebellumNet` (~2.11M params): 3-block Residual Conv2D encoder preserving `4x4` directional quadrants + LayerNorm Self-MLP -> fused into `GRU(256)` working memory -> Policy (`13`), Value (`1`), and Collision (`1`) heads. |
| ONNX Export & Benchmark | [`export_onnx.py`](export_onnx.py) | Dynamic-batch ONNX export with explicit GRU hidden state `(h_in -> h_out)`, PyTorch parity check, and P50/P95 latency benchmark. |
| BC + PPO Trainer | [`train.py`](train.py) | Stage 1 Behavior Cloning (class-balanced CE, auxiliary collision/value losses, mixed precision, cosine LR) + Stage 2 Offline-to-Online PPO (`DMRunHeadlessEnv` + BC KL-anchor) + `--synthetic-smoke`. |
| Runtime Inference | [`policy_inference.py`](policy_inference.py) | `CerebellumPolicy` loading `ss13_cerebellum.onnx` via `onnxruntime` (CUDA/CPU) with PyTorch & heuristic fallbacks; exposes `act(state_dict, goal_xy) -> action_id`. |
| Colab GPU Workflow | [`colab_launch.sh`](colab_launch.sh), [`colab_train.ipynb`](colab_train.ipynb) | End-to-end automated GPU training via `colab-profile c` CLI or interactive Colab notebook. |

## Observation & Action Tensor Spec

- **`grid` (`float32`, shape `(12, 15, 15)`)** — Egocentric local map centered on player `(px, py)` (`row 0 = North +7`, `col 0 = West -7`):
  - `0: floor`, `1: wall`, `2: closed_door`, `3: open_door`, `4: table`, `5: machine`, `6: item`, `7: mob`, `8: hazard`, `9: goal_heatmap`, `10: visited_decay`, `11: blocker_history`
- **`self_vec` (`float32`, shape `(16,)`)**:
  - `[pixel_x/32, pixel_y/32, vx, vy, goal_dx, goal_dy, goal_dist/32, last_action_norm, last_dx, last_dy, last_special, stuck/10, door_in_front, hazard_nearby, sprint_flag, holding_item_flag]`
- **Actions (`NUM_ACTIONS = 13` at 20 Hz)**:
  - `0: IDLE`, `1..8: N, NE, E, SE, S, SW, W, NW`, `9: INTERACT_FRONT`, `10: DODGE_BACK`, `11: PICKUP_NEAREST`, `12: STOP_AND_QUERY_CORTEX`

## Quick Start

### 1. Extract Training Data from Real Production `.dmrec` Replays
```bash
# Streaming low-RAM extractor (< 250 MB peak RSS even on 100-500 MB multi-hour rounds):
python3 tools/ai-neural/dmrec_extractor.py data/replays/ \
  --out-dir tools/ai-neural/data/shards \
  --skip-idle --max-samples 50000
# Or verify parser end-to-end with a synthetic .dmrec fixture:
python3 tools/ai-neural/dmrec_extractor.py --self-test
```

### 2. Record Live Expert Trajectories from `dmrun-client --agent-api`
```bash
python3 tools/ai-neural/trajectory_recorder.py --ports 9100 9101 --hz 20 --out-dir tools/ai-neural/data/shards
```

### 3. Train on Google Colab GPU via `colab-profile c`
`colab_launch.sh` defaults to `COLAB_CMD="colab-profile c"` so GPU compute units are used cleanly:

```bash
# Full Behavior Cloning run on Colab L4 GPU from local .npz shards + .dmrec replays:
tools/ai-neural/colab_launch.sh \
  --gpu L4 \
  --session ss13-train \
  --data-dir tools/ai-neural/data/shards \
  --dmrec-dir data/replays \
  --epochs 25 \
  --batch-size 64

# Fast synthetic GPU smoke test (no dataset required):
tools/ai-neural/colab_launch.sh --gpu L4 --session ss13-smoke --smoke --epochs 3

# Preview exact CLI commands without launching a VM:
tools/ai-neural/colab_launch.sh --dry-run --smoke
```

Trained artifacts are automatically downloaded into `tools/ai-neural/checkpoints/`:
- `ss13_cerebellum.onnx` (deployed for `< 2 ms` 20 Hz local inference)
- `best.pt` (PyTorch checkpoint for resuming or Stage 2 PPO fine-tuning)
- `metrics.json` (epoch loss, validation accuracy, macro-F1, and ONNX latency benchmark)

### 4. Local Integration with `tools/ai-player/fast_brain.py`
```python
import sys
from pathlib import Path
sys.path.insert(0, str(Path("tools/ai-neural").resolve().parent))

from policy_inference import CerebellumPolicy  # when tools/ai-neural is on sys.path

policy = CerebellumPolicy("tools/ai-neural/checkpoints/ss13_cerebellum.onnx", device="auto")
action_id = policy.act(state_dict, goal_xy=(124, 98))
```

### 5. Stage 2 Offline-to-Online PPO Fine-Tuning (Headless DMRun Client)
```bash
# Start headless GPU DMRun client with --agent-api on port 9100, then:
python3 tools/ai-neural/train.py \
  --stage ppo \
  --resume tools/ai-neural/checkpoints/best.pt \
  --agent-url http://127.0.0.1:9100 \
  --ppo-updates 50 \
  --out-dir tools/ai-neural/checkpoints/ppo
```

## Running Unit Tests
```bash
python3 -m unittest discover -s tools/ai-neural/tests -v
```
Tests automatically verify pure-Python/NumPy schema encoding, `.npz` shard I/O, binary `.dmrec` (`DMRREC1`) parsing & extraction, passive HTTP recording, and runtime inference, while running full PyTorch model/training/ONNX smoke tests whenever `torch` / `onnxruntime` are present in the Python environment.
