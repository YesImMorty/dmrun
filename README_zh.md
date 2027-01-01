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
  <a href="https://marketplace.visualstudio.com/items?itemName=DMRun.vscode-dmrun"><img src="https://vsmarketplacebadges.dev/version-short/DMRun.vscode-dmrun.svg?color=2b67d5&amp;label=VS%20Code" alt="VS Code 插件商店" /></a>
  <a href="https://open-vsx.org/extension/dmrun/vscode-dmrun"><img src="https://img.shields.io/open-vsx/v/dmrun/vscode-dmrun?color=a60ee5&amp;label=Open%20VSX" alt="Open VSX 插件商店" /></a>
  <a href="https://www.npmjs.com/package/@dmrun/mcp"><img src="https://img.shields.io/npm/v/%40dmrun%2Fmcp?color=cb3837&amp;label=%40dmrun%2Fmcp" alt="npm: @dmrun/mcp" /></a>
</p>

<p align="center">
  <a href="README.md">English</a> ·
  <a href="https://dmrun.org">下载与大厅</a> ·
  <a href="https://marketplace.visualstudio.com/items?itemName=DMRun.vscode-dmrun">VS Code 插件</a> ·
  <a href="docs/architecture.md">架构说明</a> ·
  <a href="docs/deployment.md">生产部署</a> ·
  <a href="docs/byond-compat.md">BYOND 互通</a> ·
  <a href="docs/ss14-hub.md">SS14 大厅</a>
</p>

---

DMRun 可以直接运行**未经修改的 DreamMaker（`.dme`）项目**（如 `/tg/station`、NovaSector、Goonstation 等大型 SS13 代码库），用 64 位 Rust 服务端与现代网页/桌面客户端替代老旧的 32 位 BYOND 运行环境。

![DMRun 原生桌面客户端画面：柔和射线阴影与显示设置](docs/showcase-native.png)

## 核心亮点

### 给玩家
- **网页免安装，桌面更流畅** — 现代浏览器点开链接就能直接玩；Windows 与 Linux 原生桌面端提供 60–144+ FPS 显卡渲染、空间音效，并内置服务器大厅，支持直连 DMRun 社区服与 BYOND Hub（`byond://`）服务器。
- **自带整局与视角回放** — 随时回看服务器保存的整局录像或自己录制的 POV 片段，支持拖动时间轴、跟随任意角色、查看历史聊天与状态栏。
- **现代画质，随心开关** — 支持柔和射线光影、平滑光照、轻微辉光与可选的平滑移动；想省电或偏好经典画风时，在设置里一键切到**性能模式**或**像素锐利**即可。
- **实时多语言切换** — 游戏内随时切换简体中文、繁體中文、English、日本語等界面语言。

### 给服主
- **告别百人卡顿与 32 位内存上限** — 64 位 Rust 服务端无 32 位内存上限，开启 Cranelift JIT 后在 `bench.dme` 上运行速度可达 BYOND 516 的 **157 倍**，内置 `rust-g`，单服稳定承载数百人同服。
- **不停服热更新 & 几秒换局** — 回合中直接热更 DM 代码、贴图、皮肤与翻译，不踢玩家；搭配后台内存预热与世界快照，把漫长的换局时间压缩到几秒。
- **网页服主控制台（DMRun Studio）** — 在浏览器或桌面端一站式管理实例、分支部署、PR 测试合并、配置热更新、在线玩家与整局回放，并支持按角色分发独立 Token。
- **兼容原版 BYOND 516** — 支持网页、桌面端与原版 `DreamSeeker` 进同一个服，也可以把现有的 `DreamDaemon` 服务器桥接到浏览器游玩。
- **支持 SS14 启动器与大厅上架** — 玩家可直接使用官方 Space Station 14 启动器直连你的 DMRun SS13 服务器，并可将服务器同步上架到 SS14 大厅（[SS14 大厅指南](docs/ss14-hub.md)）。
- **联邦大厅与区域镜像站** — 社区可自建独立大厅与区域下载镜像，自动故障切换，各地玩家高速直连。

### 给地图师与开发者
- **实时更改运行中的服务器地图** — 在 DMRun Studio 世界建造器里打开地图，或者直接从运行中的服务器拉回任意区域（包括随机生成的拉瓦兰/太空遗迹），修改后**不停服、不踢人一键推送到实机**；支持 **Live VV** 实时改变量、快照回退与分屏 WebGPU 实时预览，生产服自带只读保护，不会误污染服务器磁盘原图。
- **一站式创作工具与 IDE / AI 扩展** — 内置 `.dmi` 精灵编辑器、GAGS 配色预览、`.dmm` 地图检视与工程检查器，并提供已上架官方商店的 [**DMRun VS Code 插件**](https://marketplace.visualstudio.com/items?itemName=DMRun.vscode-dmrun)（内置 `dmrun`、`dmrun-lsp`、`dmrun-dap`、全图标渲染 DMM 地图预览、DMI 像素工坊与 8 语言界面）、Zed 扩展以及统一的 **AI Agent 插件与 MCP 服务（`dmrun-lsp --mcp`）**。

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

## 编辑器扩展与 AI 编程助手

在常用编辑器或 AI 编程助手里直接开发、改图、画精灵、断点调试和热重载游戏世界：

- **VS Code / Cursor / Windsurf / VSCodium**：在 [Visual Studio Marketplace](https://marketplace.visualstudio.com/items?itemName=DMRun.vscode-dmrun) 或 [Open VSX](https://open-vsx.org/extension/dmrun/vscode-dmrun) 一键安装 DMRun——自带代码智能补全与跳转、断点调试、内置地图与像素精灵编辑器，以及一键开服与热重载。（[查看详情](tools/vscode-dmrun/README.md)）
- **Zed 编辑器**：原生 DreamMaker 语言支持（`tools/zed-dmrun`）。
- **AI 编程助手（Antigravity / Claude Code / Cursor / Codex / OpenCode）**：让 AI 直接读懂代码、检查和修改地图与精灵、断点调试实机服务器并自动验证改动：
  - **Antigravity**：一行安装并自动更新：`npx -y @dmrun/mcp@latest install-plugin`
  - **Claude Code**：`/plugin marketplace add sernseek/dmrun`
  - **其他 AI 工具**：接入 `npx -y @dmrun/mcp@latest`（[配置说明](tools/dmrun-agent-plugin/README.md)）

## 性能对比（vs. BYOND 516）

| 场景 | 原版 BYOND 516 / 传统方案 | DMRun | 提升 |
| --- | --- | --- | --- |
| **DM 脚本速度**（[`bench.dme`](examples/bench/bench.dme)，100 万次循环） | **2.67 秒**（`DreamDaemon 516.1689`） | **0.017 秒**（Cranelift JIT） | **快 157 倍** |
| **大型 SS13 代码库解析**（255×255 约 2.9 万文件 `.dme`） | **37.5 秒**（`DreamMaker 516.1689`） | 冷解析 **3.3 秒** / 缓存热解析 **0.16 秒** | **冷解析快 11 倍 / 热解析快 200 倍+** |
| **300 人同时移动压测**（`examples/hello/hello.dme`） | 32 位单线程易卡顿 | **0.1 秒**全部连入，**0** 掉帧超时，内存 **211 MB** | 稳定支撑 **300+ 人** |
| **255×255 完整 SS13 200 并发** | 32 位 ~3–4 GB 上限，百人后易卡顿 | **1.0 秒**连入 200 人，p95 帧耗 **0.5 ms**，内存 **969 MB** | 高人数依然流畅 |
| **移动画面网络流量**（27 帧） | 106 KB（未压缩整帧） | **1.7 KB**（二进制增量 + 压缩） | **省 98% 流量** |

*DM 脚本与解析耗时基于 Linux x86_64（Intel Core i7-12800HX）Release 构建（`--features jemalloc,jit`，thin LTO）与原版 BYOND 516.1689 同机多轮中位数实测（DMRun 脚本耗时含 `.dme` 解析与 JIT 编译）。200/300 人并发基准基于 DMRun WebSocket / DMRun 原生客户端协议测得，原版 BYOND DreamSeeker（`--byond-native`）兼容桥接性能另行跟踪。实际承载上限取决于具体代码库、地图与硬件。*

## 可选现代特性（全部可自由开关）

老项目不改一行代码即可保持 100% 经典手感；需要时可随时单独开启：

- **真实光影与柔和阴影** — 墙体、立柱与气闸门实时投射柔和阴影，搭配平滑光照与辉光；玩家可在客户端设置里逐项开关。
- **不走格子自由移动** — 支持像素级自由移动（`step_x` / `step_y` / `step_size`）、平滑过渡与内置精灵几何原生原语；服主可通过 `DMRUN_PIXEL_MOVEMENT=0` 全局关闭，玩家也可随时关闭。可选集成示例与 MIT 核心库见 [`examples/pixel-movement/`](examples/pixel-movement/README.md) 与 [像素移动集成指南](docs/pixel-movement.md)。
- **真实物体碰撞** — 为显式配置了像素碰撞盒的物体启用精确碰撞（`bound_*`、`bounds()`、`obounds()`），普通整格物体零额外开销。

## BYOND Hub 互通与直连

- **浏览并直连 BYOND 服务器** — 在 DMRun 桌面客户端的 **BYOND Hub** 标签页即可浏览 Space Station 13 公开服务器，并直接连接 `byond://` 服务器游玩，无需安装 DreamSeeker。
- **本地 BYOND 账号登录** — 可在桌面端直接登录你的 BYOND 账号，登录信息仅发往 BYOND 官方，不会提交给任何 DMRun 服务器。
- **与 DreamSeeker 一致的广告规则** — 连接公网 BYOND 服务器时遵循原版 DreamSeeker 机制：除 BYOND 会员外会正常播放 BYOND 官方广告，局域网或本地服务器不播放广告。
- **在 BYOND Hub 上架服务器** — 服主开启原版 BYOND 兼容模式后，可直接在 DMRun Studio 中设置将自己的 DMRun 服务器上架到 BYOND Hub。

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

- **主要目录**：`server/`（64 位服务端与 DM 编译器）、`client/`（网页客户端与统一扁平化外壳）、`native-client/`（Windows/Linux 原生客户端）、`studio/` 与 `crates/dmrun-studio/`（Studio 控制台与世界建造器）、`tools/`（VS Code 插件、Zed 扩展、`dmrun-lsp`/`dmrun-dap`/`--mcp`、`@dmrun/mcp` 启动器、`dmrun-agent-plugin`、打包与安装包）、`ops/`（Docker、systemd、Nginx、Prometheus）。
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
node tools/vscode-dmrun/test/extension.test.mjs
node --test tools/dmrun-mcp/test/mcp-launcher.test.mjs
```

## 参与贡献、安全与协议

- 贡献指南：[CONTRIBUTING.md](CONTRIBUTING.md) · 安全漏洞反馈：[SECURITY.md](SECURITY.md)
- 基于 [MIT License](LICENSE) 开源。
- [`examples/hello/icons/`](examples/hello/icons/LICENSE.txt) 与 [`tests/diff/icons/`](tests/diff/icons/LICENSE.txt) 的示例精灵来自 `/tg/station` / NovaSector（[CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/)）。[`server/vendor/`](server/vendor/) 下的依赖沿用各自的 MIT / Apache-2.0 协议。
