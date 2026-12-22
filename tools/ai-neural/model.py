"""PyTorch Spatial-Temporal ResCNN + GRU Cerebellum (`SS13CerebellumNet`, ~2.11M params).

Architecture:
  1. Spatial Encoder (`(B, 12, 15, 15)` -> `(B, 256)`):
     - Conv stem (`12 -> 64`, 3x3, BN + SiLU)
     - ResBlock 1 (`64 -> 96`, stride 1, `15x15`)
     - ResBlock 2 (`96 -> 144`, stride 2, `8x8`)
     - ResBlock 3 (`144 -> 224`, stride 2, `4x4`)
     - 1x1 channel compression (`224 -> 64`, `4x4`) preserving directional N/S/E/W layout
     - Flatten `1024 -> Linear(1024, 256) + LayerNorm + SiLU`
  2. Self-State Encoder (`(B, 16)` -> `(B, 128)`):
     - `LayerNorm(16) -> Linear(16, 128) -> LayerNorm -> SiLU -> Linear(128, 128) -> LayerNorm -> SiLU`
  3. Fusion + Temporal Working Memory (`GRU(256)`):
     - Concat `[spatial(256), self(128)] -> 384 -> Linear(384, 256) + LayerNorm + SiLU`
     - `GRU(256, 256, num_layers=1, batch_first=True)` + residual LayerNorm
  4. Multi-Task Heads:
     - Policy head: `logits` `(..., 13)`
     - Value head: `value` `(..., 1)` for Stage 2 PPO fine-tuning
     - Collision predictor head: `collide_logit` `(..., 1)` auxiliary pixel-collision target
"""

from __future__ import annotations

from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any, Dict, Mapping, Optional, Tuple, Union

import torch
import torch.nn as nn
import torch.nn.functional as F

if __package__:
    from .schema import GRID_CHANNELS, GRID_H, GRID_W, NUM_ACTIONS, SELF_DIM
else:
    from schema import GRID_CHANNELS, GRID_H, GRID_W, NUM_ACTIONS, SELF_DIM


@dataclass
class CerebellumConfig:
    grid_channels: int = GRID_CHANNELS
    grid_h: int = GRID_H
    grid_w: int = GRID_W
    self_dim: int = SELF_DIM
    num_actions: int = NUM_ACTIONS
    stem_channels: int = 64
    res_channels: Tuple[int, int, int] = (96, 144, 224)
    spatial_compress_channels: int = 64
    spatial_emb_dim: int = 256
    self_emb_dim: int = 128
    gru_hidden_dim: int = 256
    head_hidden_dim: int = 128
    dropout: float = 0.05

    def to_dict(self) -> Dict[str, Any]:
        d = asdict(self)
        d["res_channels"] = list(self.res_channels)
        return d

    @classmethod
    def from_dict(cls, data: Mapping[str, Any]) -> "CerebellumConfig":
        kw = dict(data)
        if "res_channels" in kw:
            kw["res_channels"] = tuple(int(c) for c in kw["res_channels"])
        return cls(**kw)


class ResidualConvBlock(nn.Module):
    """Pre-export friendly 2-layer Residual Conv2D block (`BatchNorm2d` folds cleanly in ONNX/TRT)."""

    def __init__(self, in_ch: int, out_ch: int, stride: int = 1) -> None:
        super().__init__()
        self.conv1 = nn.Conv2d(in_ch, out_ch, kernel_size=3, stride=stride, padding=1, bias=False)
        self.bn1 = nn.BatchNorm2d(out_ch)
        self.conv2 = nn.Conv2d(out_ch, out_ch, kernel_size=3, stride=1, padding=1, bias=False)
        self.bn2 = nn.BatchNorm2d(out_ch)
        if stride != 1 or in_ch != out_ch:
            self.shortcut: nn.Module = nn.Sequential(
                nn.Conv2d(in_ch, out_ch, kernel_size=1, stride=stride, bias=False),
                nn.BatchNorm2d(out_ch),
            )
        else:
            self.shortcut = nn.Identity()

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        out = F.silu(self.bn1(self.conv1(x)))
        out = self.bn2(self.conv2(out))
        return F.silu(out + self.shortcut(x))


class SS13CerebellumNet(nn.Module):
    """System 1 Neural Policy (~2.11M params) with 3-block ResCNN + Self MLP + GRU(256)."""

    def __init__(self, config: Optional[CerebellumConfig] = None) -> None:
        super().__init__()
        self.config = config or CerebellumConfig()
        c = self.config
        c1, c2, c3 = c.res_channels

        # 1. Spatial 3-Block ResCNN Encoder: (12, 15, 15) -> (64, 4, 4) -> 256
        self.spatial_stem = nn.Sequential(
            nn.Conv2d(c.grid_channels, c.stem_channels, kernel_size=3, stride=1, padding=1, bias=False),
            nn.BatchNorm2d(c.stem_channels),
            nn.SiLU(inplace=True),
        )
        self.res1 = ResidualConvBlock(c.stem_channels, c1, stride=1)  # 15x15
        self.res2 = ResidualConvBlock(c1, c2, stride=2)               # 8x8
        self.res3 = ResidualConvBlock(c2, c3, stride=2)               # 4x4
        self.spatial_reduce = nn.Sequential(
            nn.Conv2d(c3, c.spatial_compress_channels, kernel_size=1, bias=False),
            nn.BatchNorm2d(c.spatial_compress_channels),
            nn.SiLU(inplace=True),
        )

        # Compute exact flattened spatial size dynamically from grid_h / grid_w
        h_out = ((c.grid_h + 1) // 2 + 1) // 2  # 15 -> 8 -> 4
        w_out = ((c.grid_w + 1) // 2 + 1) // 2  # 15 -> 8 -> 4
        flat_dim = c.spatial_compress_channels * h_out * w_out
        self.spatial_proj = nn.Sequential(
            nn.Flatten(start_dim=1),
            nn.Linear(flat_dim, c.spatial_emb_dim),
            nn.LayerNorm(c.spatial_emb_dim),
            nn.SiLU(inplace=True),
        )

        # 2. Self-State LayerNorm MLP: (16,) -> (128,)
        self.self_mlp = nn.Sequential(
            nn.LayerNorm(c.self_dim),
            nn.Linear(c.self_dim, c.self_emb_dim),
            nn.LayerNorm(c.self_emb_dim),
            nn.SiLU(inplace=True),
            nn.Linear(c.self_emb_dim, c.self_emb_dim),
            nn.LayerNorm(c.self_emb_dim),
            nn.SiLU(inplace=True),
        )

        # 3. Multimodal Fusion + GRU(256) Temporal Working Memory
        fused_in = c.spatial_emb_dim + c.self_emb_dim
        self.fusion = nn.Sequential(
            nn.Linear(fused_in, c.gru_hidden_dim),
            nn.LayerNorm(c.gru_hidden_dim),
            nn.SiLU(inplace=True),
            nn.Dropout(p=c.dropout),
        )
        self.gru = nn.GRU(
            input_size=c.gru_hidden_dim,
            hidden_size=c.gru_hidden_dim,
            num_layers=1,
            batch_first=True,
        )
        self.post_gru_norm = nn.LayerNorm(c.gru_hidden_dim)

        # 4. Multi-Task Heads
        self.policy_head = nn.Sequential(
            nn.Linear(c.gru_hidden_dim, c.head_hidden_dim),
            nn.SiLU(inplace=True),
            nn.Linear(c.head_hidden_dim, c.num_actions),
        )
        self.value_head = nn.Sequential(
            nn.Linear(c.gru_hidden_dim, c.head_hidden_dim),
            nn.SiLU(inplace=True),
            nn.Linear(c.head_hidden_dim, 1),
        )
        self.collide_head = nn.Sequential(
            nn.Linear(c.gru_hidden_dim, c.head_hidden_dim // 2),
            nn.SiLU(inplace=True),
            nn.Linear(c.head_hidden_dim // 2, 1),
        )

        self._init_weights()

    def _init_weights(self) -> None:
        for mod in self.modules():
            if isinstance(mod, nn.Conv2d):
                nn.init.kaiming_normal_(mod.weight, mode="fan_out", nonlinearity="relu")
            elif isinstance(mod, nn.Linear):
                nn.init.orthogonal_(mod.weight, gain=1.0)
                if mod.bias is not None:
                    nn.init.zeros_(mod.bias)
            elif isinstance(mod, nn.GRU):
                for name, param in mod.named_parameters():
                    if "weight_ih" in name:
                        nn.init.xavier_uniform_(param)
                    elif "weight_hh" in name:
                        nn.init.orthogonal_(param)
                    elif "bias" in name:
                        nn.init.zeros_(param)
        # Small output head scale for stable initial logits & value estimates
        nn.init.orthogonal_(self.policy_head[-1].weight, gain=0.01)
        nn.init.orthogonal_(self.value_head[-1].weight, gain=1.0)

    def init_hidden(self, batch_size: int = 1, device: Optional[torch.device] = None) -> torch.Tensor:
        """Create a zero-initialized GRU hidden state `(1, B, gru_hidden_dim)`."""
        dev = device or next(self.parameters()).device
        return torch.zeros(1, batch_size, self.config.gru_hidden_dim, dtype=torch.float32, device=dev)

    def encode_frame(self, grid: torch.Tensor, self_vec: torch.Tensor) -> torch.Tensor:
        """Encode flattened frames `grid: (N, 12, 15, 15)`, `self_vec: (N, 16)` -> `(N, 256)`."""
        x = self.spatial_stem(grid)
        x = self.res1(x)
        x = self.res2(x)
        x = self.res3(x)
        x = self.spatial_reduce(x)
        spatial_emb = self.spatial_proj(x)
        self_emb = self.self_mlp(self_vec)
        return self.fusion(torch.cat([spatial_emb, self_emb], dim=-1))

    def forward(
        self,
        grid: torch.Tensor,
        self_vec: torch.Tensor,
        h_in: Optional[torch.Tensor] = None,
    ) -> Tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        """Forward pass supporting both single-step `(B, C, H, W)` and sequences `(B, T, C, H, W)`.

        Returns:
          `(logits, value, collide_logit, h_out)`
          - Single-step shapes: `(B, 13)`, `(B, 1)`, `(B, 1)`, `(1, B, 256)`
          - Sequence shapes:    `(B, T, 13)`, `(B, T, 1)`, `(B, T, 1)`, `(1, B, 256)`
        """
        single_step = grid.ndim == 4
        if single_step:
            bsz = grid.shape[0]
            fused = self.encode_frame(grid, self_vec).unsqueeze(1)  # (B, 1, 256)
        elif grid.ndim == 5:
            bsz, seq_len, ch, h, w = grid.shape
            fused_flat = self.encode_frame(
                grid.reshape(bsz * seq_len, ch, h, w),
                self_vec.reshape(bsz * seq_len, -1),
            )
            fused = fused_flat.reshape(bsz, seq_len, self.config.gru_hidden_dim)
        else:
            raise ValueError(f"Expected 4D or 5D grid tensor, got shape {tuple(grid.shape)}")

        if h_in is None:
            h_in = torch.zeros(
                1, bsz, self.config.gru_hidden_dim, dtype=fused.dtype, device=fused.device
            )

        gru_out, h_out = self.gru(fused, h_in)
        feat = self.post_gru_norm(gru_out + fused)

        logits = self.policy_head(feat)
        value = self.value_head(feat)
        collide_logit = self.collide_head(feat)

        if single_step:
            return logits.squeeze(1), value.squeeze(1), collide_logit.squeeze(1), h_out
        return logits, value, collide_logit, h_out


class SS13CerebellumStepWrapper(nn.Module):
    """Explicit single-step module wrapper with fixed tensor signature for clean ONNX export."""

    def __init__(self, model: SS13CerebellumNet) -> None:
        super().__init__()
        self.model = model

    def forward(
        self,
        grid: torch.Tensor,
        self_vec: torch.Tensor,
        h_in: torch.Tensor,
    ) -> Tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        return self.model(grid, self_vec, h_in)


def count_parameters(model: nn.Module, trainable_only: bool = True) -> int:
    """Count total (or trainable) scalar parameters in a PyTorch module."""
    return sum(p.numel() for p in model.parameters() if (not trainable_only or p.requires_grad))


def save_checkpoint(
    path: Union[str, Path],
    model: SS13CerebellumNet,
    *,
    optimizer: Optional[torch.optim.Optimizer] = None,
    epoch: int = 0,
    metrics: Optional[Mapping[str, Any]] = None,
) -> Path:
    out = Path(path)
    out.parent.mkdir(parents=True, exist_ok=True)
    payload: Dict[str, Any] = {
        "config": model.config.to_dict(),
        "state_dict": model.state_dict(),
        "epoch": int(epoch),
        "param_count": count_parameters(model),
        "metrics": dict(metrics or {}),
    }
    if optimizer is not None:
        payload["optimizer"] = optimizer.state_dict()
    torch.save(payload, out)
    return out


def load_checkpoint(
    path: Union[str, Path],
    *,
    device: Union[str, torch.device] = "cpu",
) -> Tuple[SS13CerebellumNet, Dict[str, Any]]:
    ckpt = torch.load(Path(path), map_location=device, weights_only=False)
    cfg = CerebellumConfig.from_dict(ckpt["config"]) if "config" in ckpt else CerebellumConfig()
    model = SS13CerebellumNet(cfg).to(device)
    model.load_state_dict(ckpt["state_dict"])
    model.eval()
    return model, ckpt
