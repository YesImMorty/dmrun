<p align="center">
  <img src="client/brand/dmrun-mark.png" alt="DMRun 标志" width="84" />
</p>

<h1 align="center">DMRun</h1>

<p align="center">
  <strong>新一代 Space Station 13 / DreamMaker 引擎与跨平台客户端 —— 无需重写旧代码，直接畅玩。</strong>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
  <a href="https://dmrun.org"><img src="https://img.shields.io/badge/官网-dmrun.org-f59e0b.svg" alt="官网: dmrun.org" /></a>
  <a href="README.md">English</a> ·
  <a href="https://dmrun.org">下载与大厅</a> ·
  <a href="docs/architecture.md">架构说明</a> ·
  <a href="docs/deployment.md">生产部署</a> ·
  <a href="docs/byond-compat.md">BYOND 互通</a>
</p>

---

DMRun 可以直接运行**未经修改的 DreamMaker（`.dme`）项目**（如 `/tg/station`、NovaSector、Goonstation 等大型 SS13 代码库），用 64 位 Rust 服务端与现代网页/桌面客户端替代老旧的 32 位 BYOND 运行环境。

![DMRun 原生桌面客户端画面：柔和射线阴影与显示设置](docs/showcase-native.png)

## 核心亮点

### 给玩家
- **网页免安装，桌面更流畅** — 现代浏览器点开链接就能直接玩；Windows 与 Linux 原生桌面端提供 60–144+ FPS 显卡渲染与空间音效，自带服务器大厅。
- **自带整局与视角回放** — 随时回看服务器保存的整局录像或自己录制的 POV 片段，支持拖动时间轴、跟随任意角色、查看历史聊天与状态栏。
- **现代画质，随心开关** — 支持柔和射线光影、平滑光照、轻微辉光与可选的平滑移动；想省电或偏好经典画风时，在设置里一键切到**性能模式**或**像素锐利**即可。
- **实时多语言切换** — 游戏内随时切换简体中文、繁體中文、English、日本語等界面语言。

### 给服主
- **告别百人卡顿与 32 位内存上限** — 64 位 Rust 服务端运行速度比 BYOND 516 快近 9 倍，内置 `rust-g` 与可选 JIT，单服稳定承载数百人同服。
- **不停服热更新 & 几秒换局** — 回合中直接热更 DM 代码、贴图、皮肤与翻译，不踢玩家；搭配后台内存预热与世界快照，把漫长的换局时间压缩到几秒。
- **网页服主控制台（DMRun Studio）** — 在浏览器或桌面端一站式管理实例、分支部署、PR 测试合并、配置热更新、在线玩家与整局回放，并支持按角色分发独立 Token。
- **兼容原版 BYOND 516** — 支持网页、桌面端与原版 `DreamSeeker` 进同一个服，也可以把现有的 `DreamDaemon` 服务器桥接到浏览器游玩。
- **联邦大厅与区域镜像站** — 社区可自建独立大厅与区域下载镜像，自动故障切换，各地玩家高速直连。

### 给地图师与开发者
- **实时更改运行中的服务器地图** — 在 DMRun Studio 世界建造器里打开地图，或者直接从运行中的服务器拉回任意区域（包括随机生成的拉瓦兰/太空遗迹），修改后**不停服、不踢人一键推送到实机**；支持 **Live VV** 实时改变量、快照回退与分屏 WebGPU 实时预览，生产服自带只读保护，不会误污染服务器磁盘原图。
- **一站式创作工具** — 内置 `.dmi` 精灵编辑器、GAGS 配色预览、`.dmm` 地图检视器，以及支持代码补全与断点调试的 VS Code 插件。

## 实机画面

### 不停服实时修改服务器地图（DMRun Studio 世界建造器）

直接从运行中的服务器拉回拉瓦兰遗迹或空间站区域，在左侧修改地格、右侧**分屏 WebGPU 视口**实时看实机画面、最右侧 **Live VV** 直接检查和修改原子变量，一键推送即刻生效：

![DMRun Studio 世界建造器实时修改运行中服务器地图，右侧分屏 WebGPU 实时预览与 Live VV](docs/showcase-live-edit.png)

### 浏览器网页端（点开即玩，免安装）

支持 WebGPU / WebGL2 硬件渲染、柔和阴影、完整 TGUI 窗口与暗色聊天/状态栏：

![DMRun 网页客户端画面](docs/showcase-web.png)

### 统一启动器与服主工作台

一站式浏览社区服务器、一键启动桌面端或网页端，并在应用内直接打开服主台与创作工坊：

![DMRun 统一启动器与 DMRun Studio](docs/showcase-ecosystem.png)

## 性能对比（vs. BYOND 516）

| 场景 | 原版 BYOND 516 / 传统方案 | DMRun | 提升 |
| --- | --- | --- | --- |
| **DM 脚本速度**（[`bench.dme`](examples/bench/bench.dme)，100 万次循环） | 约 3.5 秒（`DreamDaemon 516.1688`） | **0.39 秒**（开 JIT 更快） | **快约 8.9 倍** |
| **大型 SS13 代码库启动**（255×255 `/tg/station` 级 `.dme`） | 完整编译约 25–60+ 秒 | 冷启动 **5.3 秒** / 缓存 **0.15 秒**（整服 **2.8 秒**） | **热解析快 97%** |
| **300 人同时移动压测**（`examples/hello/hello.dme`） | 32 位单线程易卡顿 | **0.1 秒**全部连入，**0** 掉帧超时，内存 **211 MB** | 稳定支撑 **300+ 人** |
| **255×255 完整 SS13 200 并发** | 32 位 ~3–4 GB 上限，百人后易卡顿 | **1.0 秒**连入 200 人，p95 帧耗 **0.5 ms**，内存 **969 MB** | 高人数依然流畅 |
| **移动画面网络流量**（27 帧） | 106 KB（未压缩整帧） | **1.7 KB**（二进制增量 + 压缩） | **省 98% 流量** |

*基于 Linux x86_64 Release 默认构建（未开 JIT）实测；实际承载上限取决于具体代码库、地图与硬件。*

## 可选现代特性（全部可自由开关）

老项目不改一行代码即可保持 100% 经典手感；需要时可随时单独开启：

- **真实光影与柔和阴影** — 墙体、立柱与气闸门实时投射柔和阴影，搭配平滑光照与辉光；玩家可在客户端设置里逐项开关。
- **不走格子自由移动** — 支持像素级自由移动（`step_x` / `step_y` / `step_size`）、平滑过渡与内置精灵几何原生原语；服主可通过 `DMRUN_PIXEL_MOVEMENT=0` 全局关闭，玩家也可随时关闭。可选集成示例与 MIT 核心库见 [`examples/pixel-movement/`](examples/pixel-movement/README.md) 与 [像素移动集成指南](docs/pixel-movement.md)。
- **真实物体碰撞** — 为显式配置了像素碰撞盒的物体启用精确碰撞（`bound_*`、`bounds()`、`obounds()`），普通整格物体零额外开销。

## 已入驻社区

- **TianGuan13（天关13）** — [spacestation14cn.com](https://spacestation14cn.com)

欢迎通过 [`hub/federation.json`](hub/federation.json) 接入联邦大厅/镜像站，或提交 PR 将你的公开社区加入列表（镜像搭建指南见 [`hub/README.md`](hub/README.md)）。

## 快速开始

### 环境要求
- **Rust**（stable）
- **Node.js 22.13+**（推荐 Node 24 LTS）与 **npm**
- 支持 Linux / Windows / macOS（Nix 用户可直接 `nix develop`）

### 启动示例世界

```sh
cargo build --locked --release -p dmrun
(cd client && npm ci && npm run build)

./target/release/dmrun run examples/hello/hello.dme --http 8380
```

在浏览器打开 `http://127.0.0.1:8380/` 即可体验。

### 运行现有 SS13 / DM 代码库

```sh
./target/release/dmrun run /path/to/tgstation.dme --lenient -D CBT --http 8390
```

Linux 生产环境推荐启用 jemalloc 与 Cranelift JIT：

```sh
CARGO_PROFILE_RELEASE_LTO=thin cargo build --locked --release --features jemalloc,jit -p dmrun
```

### 常用启动模式

| 用途 | 命令 |
| --- | --- |
| **启动 DMRun 服务端（网页 + 桌面端）** | `dmrun run world.dme --http 8380` |
| **网页 + 原版 DreamSeeker 同服** | `dmrun run world.dme --http 8380 --byond-native 8382 --byond-topic 8382` |
| **把原版 DreamDaemon 桥接到浏览器** | `dmrun bridge byond://host:port --guest --http 8384` |
| **启动 DMRun Studio 控制台** | `dmrun studio --http 8400` |

## 仓库结构与文档

- **主要目录**：`server/`（64 位服务端与 DM 编译器）、`client/`（网页客户端与共享外壳）、`native-client/`（Windows/Linux 原生客户端）、`studio/` 与 `crates/dmrun-studio/`（Studio 控制台与世界建造器）、`tools/`（VS Code 插件、LSP/DAP、打包与安装包）、`ops/`（Docker、systemd、Nginx、Prometheus）。
- **详细文档**（英文为主）：
  - [系统架构](docs/architecture.md) · [BYOND 516 互通](docs/byond-compat.md) · [可选像素移动集成指南](docs/pixel-movement.md)
  - [生产部署指南](docs/deployment.md) · [客户端与服务端打包](docs/packaging.md)
  - [Studio 与工具链](docs/studio-and-toolchain.md) · [DMM 编辑接口](docs/dmm-edit.md)
  - [Studio 恢复与预热](docs/studio-recovery.md) · [按角色独立发布](docs/role-release.md) · [发行门禁检查](docs/release-gates.md)

## 运行测试

```sh
cargo test --workspace --locked
cargo test --locked --manifest-path native-client/Cargo.toml --no-default-features --lib
(cd client && npm run typecheck && npm test)
node --test studio/test/*.test.mjs
```

## 参与贡献、安全与协议

- 贡献指南：[CONTRIBUTING.md](CONTRIBUTING.md) · 安全漏洞反馈：[SECURITY.md](SECURITY.md)
- 基于 [MIT License](LICENSE) 开源。
- [`examples/hello/icons/`](examples/hello/icons/LICENSE.txt) 与 [`tests/diff/icons/`](tests/diff/icons/LICENSE.txt) 的示例精灵来自 `/tg/station` / NovaSector（[CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/)）。[`server/vendor/`](server/vendor/) 下的依赖沿用各自的 MIT / Apache-2.0 协议。
