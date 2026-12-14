# DMRun Starter Station (`examples/station-starter`)

A tiny, self-contained, MIT/CC0 SS13-style starter workspace (<50 KB) for trying **DMRun World Studio 2.0**, **Smart Connect**, **DMM Engineering Lint**, and **Live Mapping Mode** without downloading a full 2 GB `tgstation` repository.

一个轻量级（<50 KB）、自包含、MIT/CC0 协议的 SS13 风格示例工程：无需克隆 2 GB 的 `tgstation` 仓库，即可开箱体验 **World Studio 2.0**、**智能管线连接（Smart Connect）**、**DMM 工程体检** 与 **实机建图模式（Live Mapping Mode）**。

---

## Quickstart / 快速开始

### 1. Open in World Studio 2.0 / 在 World Studio 2.0 中打开

```bash
dmrun studio --workspace examples/station-starter
```

Then open the printed Studio URL in your browser, go to **World**, and click **Open (`Ctrl+O`)** -> `maps/starter_station.dmm`.

在浏览器打开输出的 Studio 地址，进入 **World** 标签页，点击 **打开地图 (`Ctrl+O`)** 并选择 `maps/starter_station.dmm`。

Things to try right away / 推荐立即体验：
- **Auto-indexed `.dme` Type Tree & Crisp DMI Sprites**: All turfs, smooth walls, 4-dir airlocks, consoles, APCs, cables, pipes, and mobs render directly from `icons/*.dmi`.
- **Smart Connect (`C`)**: Drag to auto-route power cables (`/obj/structure/cable`), Layer 2 supply & Layer 4 scrubber smart atmos pipes, and disposal pipes with automatic corner/junction merging.
- **Layer Filters**: Toggle `Atmos`, `Power`, `Areas`, and individual `Pipe Layers (L1–L5)` in the Layers popover.
- **Engineering Lint**: Click **Lint** to verify stack integrity, `.dme` types/vars, hull sealing, and APC coverage (passes with **0 errors & 0 warnings**).
- **Live Mapping Mode**: Click **Live Mode** in the top bar to boot `station.dme` in paused mode (`--start-paused`), walk with WASD, click or bump airlocks, toggle consoles and lights, inspect live variables in **Live VV**, push edits live, and save/rewind `.dmsnap` checkpoints.

### 2. Run Directly as a Playable Server / 直接启动可玩实机服务

```bash
dmrun run examples/station-starter/station.dme
```

## Layout / 目录结构

- `station.dme` — DreamMaker project manifest
- `code/station.dm` — Minimal SS13-compatible areas, turfs, smooth walls, interactive airlocks/consoles/lights/closets, power cables, smart atmos pipes (L2/L4), disposal pipes, APCs, spawn landmark, and crewmember mob
- `maps/starter_station.dmm` — `32×24` TGM-format multi-room station (Bridge, Central Hallway + External Docking Bay, Engineering, Atmospherics, Medbay)
- `icons/*.dmi` — Original 32×32 pixel-art BYOND `.dmi` sprite sheets (`turfs.dmi`, `objs.dmi`, `pipes.dmi`, `mobs.dmi`)
