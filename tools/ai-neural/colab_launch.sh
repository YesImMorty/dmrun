#!/usr/bin/env bash
# Launch SS13 Neural Cerebellum GPU training on Google Colab via `colab-profile c` CLI
# and download trained `ss13_cerebellum.onnx` + `best.pt` back to `tools/ai-neural/checkpoints/`.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CHECKPOINT_DIR="${SCRIPT_DIR}/checkpoints"

# Default to `colab-profile c` so GPU compute units are billed cleanly.
COLAB_CMD="${COLAB_CMD:-colab-profile c}"
read -r -a COLAB <<< "${COLAB_CMD}"

SESSION="ss13-train"
GPU="L4"
DATA_DIR=""
DMREC_DIR=""
EPOCHS=25
BATCH_SIZE=64
SEQ_LEN=16
LR="3e-4"
SMOKE=0
KEEP_SESSION=0
DRY_RUN=0

usage() {
  cat <<'EOF'
Usage: tools/ai-neural/colab_launch.sh [OPTIONS]

Options:
  --gpu <T4|L4|G4|A100|H100>   Colab GPU accelerator (default: L4)
  --session <name>             Colab session name (default: ss13-train)
  --data-dir <dir>             Local directory of .npz trajectory shards to upload
  --dmrec-dir <dir>            Optional local directory of .dmrec replays to extract on Colab
  --epochs <N>                 Training epochs (default: 25)
  --batch-size <N>             Batch size (default: 64)
  --seq-len <N>                GRU sequence window length (default: 16)
  --lr <float>                 AdamW learning rate (default: 3e-4)
  --smoke                      Run --synthetic-smoke on Colab GPU (no dataset required)
  --keep                       Keep Colab session alive after downloading checkpoints
  --dry-run                    Print exact Colab CLI commands without executing them
  -h, --help                   Show this help message

Environment:
  COLAB_CMD                    CLI prefix (default: "colab-profile c")
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --gpu) GPU="$2"; shift 2 ;;
    --session) SESSION="$2"; shift 2 ;;
    --data-dir) DATA_DIR="$2"; shift 2 ;;
    --dmrec-dir) DMREC_DIR="$2"; shift 2 ;;
    --epochs) EPOCHS="$2"; shift 2 ;;
    --batch-size) BATCH_SIZE="$2"; shift 2 ;;
    --seq-len) SEQ_LEN="$2"; shift 2 ;;
    --lr) LR="$2"; shift 2 ;;
    --smoke) SMOKE=1; shift ;;
    --keep) KEEP_SESSION=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage; exit 2 ;;
  esac
done

run_cmd() {
  echo "+ $*"
  if [[ "${DRY_RUN}" -eq 0 ]]; then
    "$@"
  fi
}

if [[ "${SMOKE}" -eq 0 && -z "${DATA_DIR}" && -z "${DMREC_DIR}" ]]; then
  echo "Error: provide --data-dir <npz_dir>, --dmrec-dir <dmrec_dir>, or --smoke." >&2
  exit 2
fi

TMP_DIR="$(mktemp -d -t ss13_colab_XXXXXX)"
BUNDLE_PATH="${TMP_DIR}/ss13_neural_bundle.tar.gz"
REMOTE_DRIVER="${TMP_DIR}/colab_remote_train.py"
SESSION_STARTED=0

cleanup() {
  if [[ "${SESSION_STARTED}" -eq 1 && "${KEEP_SESSION}" -eq 0 && "${DRY_RUN}" -eq 0 ]]; then
    echo "Stopping Colab session '${SESSION}'..."
    "${COLAB[@]}" stop -s "${SESSION}" || true
  fi
  rm -rf "${TMP_DIR}"
}
trap cleanup EXIT

# 1. Stage Python package + optional dataset shards / .dmrec archives into a clean bundle
STAGE="${TMP_DIR}/stage"
mkdir -p "${STAGE}/ai_neural" "${STAGE}/data/shards" "${STAGE}/data/dmrec"
cp "${SCRIPT_DIR}"/*.py "${SCRIPT_DIR}/requirements.txt" "${STAGE}/ai_neural/"

if [[ -n "${DATA_DIR}" ]]; then
  if [[ ! -d "${DATA_DIR}" ]]; then
    echo "Error: --data-dir not found: ${DATA_DIR}" >&2
    exit 1
  fi
  find "${DATA_DIR}" -type f -name '*.npz' -exec cp {} "${STAGE}/data/shards/" \;
fi

if [[ -n "${DMREC_DIR}" ]]; then
  if [[ ! -d "${DMREC_DIR}" ]]; then
    echo "Error: --dmrec-dir not found: ${DMREC_DIR}" >&2
    exit 1
  fi
  find "${DMREC_DIR}" -type f -name '*.dmrec' -exec cp {} "${STAGE}/data/dmrec/" \;
fi

tar -czf "${BUNDLE_PATH}" -C "${STAGE}" ai_neural data
BUNDLE_SIZE="$(du -h "${BUNDLE_PATH}" | awk '{print $1}')"
echo "Packaged training bundle: ${BUNDLE_PATH} (${BUNDLE_SIZE})"

# 2. Generate self-contained remote driver executed inside the Colab GPU kernel
cat > "${REMOTE_DRIVER}" <<PYEOF
import os, subprocess, sys, tarfile
from pathlib import Path

work = Path("/content/work")
work.mkdir(parents=True, exist_ok=True)
with tarfile.open("/content/ss13_neural_bundle.tar.gz", "r:gz") as tf:
    tf.extractall(work)

env = dict(os.environ)
env["PYTHONPATH"] = str(work)

import torch
print(f"PyTorch {torch.__version__} | CUDA available: {torch.cuda.is_available()}")
if torch.cuda.is_available():
    print(f"GPU: {torch.cuda.get_device_name(0)}")

dmrec_dir = work / "data" / "dmrec"
shards_dir = work / "data" / "shards"
ckpt_dir = work / "checkpoints"
ckpt_dir.mkdir(parents=True, exist_ok=True)

dmrec_files = sorted(dmrec_dir.glob("*.dmrec"))
if dmrec_files:
    print(f"Extracting {len(dmrec_files)} .dmrec file(s) -> {shards_dir}")
    subprocess.run(
        [sys.executable, "-m", "ai_neural.dmrec_extractor", str(dmrec_dir), "--out-dir", str(shards_dir)],
        env=env,
        check=True,
    )

smoke_mode = ${SMOKE} == 1
if smoke_mode:
    cmd = [
        sys.executable, "-m", "ai_neural.train",
        "--synthetic-smoke",
        "--epochs", "${EPOCHS}",
        "--out-dir", str(work),
    ]
else:
    cmd = [
        sys.executable, "-m", "ai_neural.train",
        "--stage", "bc",
        "--data-dir", str(shards_dir),
        "--out-dir", str(ckpt_dir),
        "--epochs", "${EPOCHS}",
        "--batch-size", "${BATCH_SIZE}",
        "--seq-len", "${SEQ_LEN}",
        "--lr", "${LR}",
    ]

print("Running:", " ".join(cmd))
subprocess.run(cmd, env=env, check=True)

onnx_file = ckpt_dir / "ss13_cerebellum.onnx"
best_pt = ckpt_dir / "best.pt"
if best_pt.exists() and not onnx_file.exists():
    subprocess.run(
        [
            sys.executable, "-m", "ai_neural.export_onnx",
            "--checkpoint", str(best_pt),
            "--out", str(onnx_file),
            "--benchmark", "200",
        ],
        env=env,
        check=True,
    )
print("Remote Colab GPU training complete. Artifacts in", ckpt_dir)
PYEOF

# 3. Provision Colab GPU session, upload bundle, train, and download checkpoints
run_cmd "${COLAB[@]}" new -s "${SESSION}" --gpu "${GPU}"
SESSION_STARTED=1

run_cmd "${COLAB[@]}" upload -s "${SESSION}" "${BUNDLE_PATH}" /content/ss13_neural_bundle.tar.gz
run_cmd "${COLAB[@]}" install -s "${SESSION}" onnx onnxscript onnxruntime
run_cmd "${COLAB[@]}" exec -s "${SESSION}" --timeout 0 -f "${REMOTE_DRIVER}"

mkdir -p "${CHECKPOINT_DIR}"
run_cmd "${COLAB[@]}" download -s "${SESSION}" /content/work/checkpoints/ss13_cerebellum.onnx "${CHECKPOINT_DIR}/ss13_cerebellum.onnx"
run_cmd "${COLAB[@]}" download -s "${SESSION}" /content/work/checkpoints/best.pt "${CHECKPOINT_DIR}/best.pt"
run_cmd "${COLAB[@]}" download -s "${SESSION}" /content/work/checkpoints/metrics.json "${CHECKPOINT_DIR}/metrics.json"

echo "Downloaded artifacts into ${CHECKPOINT_DIR}:"
ls -lh "${CHECKPOINT_DIR}" 2>/dev/null || true
