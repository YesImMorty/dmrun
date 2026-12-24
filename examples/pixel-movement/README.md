# DMRun Pixel Movement Example (`examples/pixel-movement`)

A self-contained, **MIT-licensed**, codebase-agnostic example and reusable core library showing how any DreamMaker / SS13 project can optionally enable **DMRun pixel-resolution movement, sprite-derived hitboxes, and pixel raycasting** without modifying unmodified grid worlds.

一个自包含、**MIT 协议**、不绑定任何特定代码库的示例工程与可复用核心模块，展示任意 DreamMaker / SS13 项目如何按需集成 **DMRun 像素移动、精灵 Alpha 自动推导碰撞盒与精确射线检测**，同时保持与经典格网模式的随时切换及原版 BYOND 编译兼容。

---

## Quick Start / 快速体验

```bash
dmrun run examples/pixel-movement/pixel_movement.dme --http 8380
```

Open `http://127.0.0.1:8380/` (or connect with the DMRun Native Client) and explore the 4 test zones:

1. **Double Airlocks** (`x=7, y=8..9`) — Walk into the seam between two closed airlocks to test overlap-weighted tie-breaking; once one opens, grazing the closed sibling smoothly Corner-Corrects you through the open doorway.
2. **Crate & Wall-Backed Locker** (`x=2..3, y=4..5`) — Graze past the hallway crate edge (`<= 6px` overlap) to slide cleanly around without bumping it; walk straight into it to glide-push it smoothly; push the wall-backed locker West to see flush clamping at `step_x = 0`.
3. **Slim Pillar & Floor Hazard Pad** (`x=10..12, y=6`) — The narrow 12×28 pillar automatically derives a tight `6×14` half-extent hitbox via `dmrun_native_icon_alpha_box()`, and the floor pad triggers on sub-tile bounding-box overlap.
4. **Emitter & Centered Reflector** (`x=9..12, y=3`) — Click the green emitter (or use the **Fire Test Laser** verb) to cast a beam with `dmrun_native_sprite_ray_hit()` that reflects cleanly from the reflector's exact center; click the reflector to flip North/South reflection.
5. **Live Mode Toggle** — Run the **Toggle Pixel Movement** verb anytime to switch live between 8px pixel movement and classic 32px tile movement.

---

## Automated Self-Test / 自动化自检

```bash
dmrun run examples/pixel-movement/pixel_movement.dme -D DMRUN_PIXEL_SELFTEST
```

When compiled with `-D DMRUN_PIXEL_SELFTEST`, `/world/New()` verifies all 8 behaviors (native `pixel_ops_version` probe, alpha-box slim pillar derivation, double-door tie-break & corner-nudge, crate graze-slide vs head-on push, wall-backed closet clamp, sub-tile floor hazard trigger, centered reflector raycast, and runtime toggle) and prints `PIXEL_EXAMPLE_SELFTEST_PASS`.

---

## Layout / 目录结构

- `pixel_movement.dme` — DreamMaker project manifest
- `dmrun.json` — Defines `"DMRUN"` when compiled under DMRun (ignored by stock BYOND `dm`)
- `lib/dmrun_pixel_core.dm` — **Reusable MIT core library** (copy directly into any DM codebase; guarded with `#ifdef DMRUN` and pure-DM fallbacks)
- `code/demo.dm` — Minimal interactive playground & thin `#ifdef DMRUN` client movement hook
- `maps/arena.dmm` — 15×11 TGM-format multi-zone test bay
- `icons/pixel_demo.dmi` — Original MIT/CC0 32×32 procedural spritesheet (13 states)

For full API documentation and large-codebase integration guidance, see [`docs/pixel-movement.md`](../../docs/pixel-movement.md).
