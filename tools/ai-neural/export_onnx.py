"""ONNX exporter, PyTorch-vs-ONNX parity verifier, and `< 2 ms` latency benchmark."""

from __future__ import annotations

import argparse
import time
from pathlib import Path
from typing import Dict, Optional, Sequence, Union

import torch

if __package__:
    from .model import (
        CerebellumConfig,
        SS13CerebellumNet,
        SS13CerebellumStepWrapper,
        count_parameters,
        load_checkpoint,
    )
    from .schema import GRID_CHANNELS, GRID_H, GRID_W, SELF_DIM
else:
    from model import (
        CerebellumConfig,
        SS13CerebellumNet,
        SS13CerebellumStepWrapper,
        count_parameters,
        load_checkpoint,
    )
    from schema import GRID_CHANNELS, GRID_H, GRID_W, SELF_DIM


def export_cerebellum_onnx(
    model: SS13CerebellumNet,
    output_path: Union[str, Path],
    *,
    opset: int = 17,
    verify: bool = True,
    benchmark_iters: int = 0,
) -> Dict[str, float]:
    """Export `SS13CerebellumNet` to ONNX with dynamic batch + explicit GRU hidden state I/O.

    Inputs:
      - `grid`: float32 `[batch, 12, 15, 15]`
      - `self_vec`: float32 `[batch, 16]`
      - `h_in`: float32 `[1, batch, 256]`
    Outputs:
      - `logits`: float32 `[batch, 13]`
      - `value`: float32 `[batch, 1]`
      - `collide_logit`: float32 `[batch, 1]`
      - `h_out`: float32 `[1, batch, 256]`
    """
    out = Path(output_path)
    out.parent.mkdir(parents=True, exist_ok=True)

    cpu_model = model.to("cpu").eval()
    wrapper = SS13CerebellumStepWrapper(cpu_model).eval()

    c = cpu_model.config
    dummy_grid = torch.randn(1, c.grid_channels, c.grid_h, c.grid_w, dtype=torch.float32)
    dummy_self = torch.randn(1, c.self_dim, dtype=torch.float32)
    dummy_h = torch.zeros(1, 1, c.gru_hidden_dim, dtype=torch.float32)

    input_names = ["grid", "self_vec", "h_in"]
    output_names = ["logits", "value", "collide_logit", "h_out"]
    dynamic_axes = {
        "grid": {0: "batch"},
        "self_vec": {0: "batch"},
        "h_in": {1: "batch"},
        "logits": {0: "batch"},
        "value": {0: "batch"},
        "collide_logit": {0: "batch"},
        "h_out": {1: "batch"},
    }

    export_kwargs = dict(
        export_params=True,
        opset_version=opset,
        do_constant_folding=True,
        input_names=input_names,
        output_names=output_names,
        dynamic_axes=dynamic_axes,
    )

    # PyTorch 2.6+ prefers the dynamo exporter when `onnxscript` is installed;
    # fall back cleanly to the TorchScript exporter when `onnxscript` is absent.
    import importlib.util

    has_onnxscript = importlib.util.find_spec("onnxscript") is not None
    if has_onnxscript:
        try:
            batch_dim = torch.export.Dim("batch", min=1, max=256)
            torch.onnx.export(
                wrapper,
                (dummy_grid, dummy_self, dummy_h),
                str(out),
                opset_version=opset,
                input_names=input_names,
                output_names=output_names,
                dynamic_shapes=(
                    {0: batch_dim},
                    {0: batch_dim},
                    {1: batch_dim},
                ),
                dynamo=True,
            )
        except Exception:
            torch.onnx.export(
                wrapper,
                (dummy_grid, dummy_self, dummy_h),
                str(out),
                dynamo=False,
                **export_kwargs,
            )
    else:
        try:
            torch.onnx.export(
                wrapper,
                (dummy_grid, dummy_self, dummy_h),
                str(out),
                dynamo=False,
                **export_kwargs,
            )
        except TypeError:
            torch.onnx.export(
                wrapper,
                (dummy_grid, dummy_self, dummy_h),
                str(out),
                **export_kwargs,
            )

    report: Dict[str, float] = {
        "param_count": float(count_parameters(cpu_model)),
        "onnx_bytes": float(out.stat().st_size),
    }

    if verify or benchmark_iters > 0:
        try:
            import numpy as np
            import onnxruntime as ort
        except ImportError:
            return report

        providers = ort.get_available_providers()
        selected = ["CUDAExecutionProvider", "CPUExecutionProvider"] if "CUDAExecutionProvider" in providers else ["CPUExecutionProvider"]
        sess = ort.InferenceSession(str(out), providers=selected)

        if verify:
            with torch.no_grad():
                pt_logits, pt_val, pt_col, pt_h = wrapper(dummy_grid, dummy_self, dummy_h)
            ort_outs = sess.run(
                output_names,
                {
                    "grid": dummy_grid.numpy(),
                    "self_vec": dummy_self.numpy(),
                    "h_in": dummy_h.numpy(),
                },
            )
            max_diff = float(
                max(
                    np.max(np.abs(pt_logits.numpy() - ort_outs[0])),
                    np.max(np.abs(pt_val.numpy() - ort_outs[1])),
                    np.max(np.abs(pt_col.numpy() - ort_outs[2])),
                    np.max(np.abs(pt_h.numpy() - ort_outs[3])),
                )
            )
            report["max_abs_diff"] = max_diff
            if max_diff > 1e-3:
                raise RuntimeError(f"ONNX numerical parity mismatch: max_abs_diff={max_diff:.6f}")

        if benchmark_iters > 0:
            feed = {
                "grid": dummy_grid.numpy(),
                "self_vec": dummy_self.numpy(),
                "h_in": dummy_h.numpy(),
            }
            for _ in range(10):
                sess.run(output_names, feed)
            times_ms = []
            for _ in range(benchmark_iters):
                t0 = time.perf_counter()
                sess.run(output_names, feed)
                times_ms.append((time.perf_counter() - t0) * 1000.0)
            times_ms.sort()
            report["p50_ms"] = times_ms[len(times_ms) // 2]
            report["p95_ms"] = times_ms[int(len(times_ms) * 0.95)]
            report["mean_ms"] = sum(times_ms) / len(times_ms)

    return report


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Export SS13CerebellumNet checkpoint to ONNX.")
    parser.add_argument("--checkpoint", type=Path, default=None, help="Path to PyTorch .pt checkpoint (omit to export fresh init).")
    parser.add_argument("--out", type=Path, default=Path("tools/ai-neural/checkpoints/ss13_cerebellum.onnx"))
    parser.add_argument("--opset", type=int, default=17)
    parser.add_argument("--no-verify", action="store_true")
    parser.add_argument("--benchmark", type=int, default=100, help="Benchmark inference iterations (0 to skip).")
    args = parser.parse_args(argv)

    if args.checkpoint is not None and args.checkpoint.exists():
        model, _ = load_checkpoint(args.checkpoint, device="cpu")
    else:
        model = SS13CerebellumNet(CerebellumConfig()).eval()

    report = export_cerebellum_onnx(
        model,
        args.out,
        opset=args.opset,
        verify=not args.no_verify,
        benchmark_iters=args.benchmark,
    )
    print(f"Exported ONNX -> {args.out}")
    for k, v in report.items():
        print(f"  {k}: {v:.4f}" if isinstance(v, float) and k != "param_count" else f"  {k}: {int(v)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
