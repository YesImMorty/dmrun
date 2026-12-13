<p align="center">
  <img src="client/brand/dmrun-mark.png" alt="DMRun 标志" width="84" />
</p>

<h1 align="center">DMRun</h1>

<p align="center">
  <strong>独立的高性能 Rust DM（BYOND）运行时与跨平台 GPU 客户端生态。</strong>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
  <a href="README.md">English</a> ·
  <a href="https://dmrun.org">在线门户</a> ·
  <a href="docs/architecture.md">架构说明</a> ·
  <a href="docs/deployment.md">生产部署</a> ·
  <a href="docs/byond-compat.md">BYOND 互通</a>
</p>

---

DMRun 直接从 `.dme` 入口编译并运行**未经修改的 DreamMaker 代码库**（覆盖 `/tg/station`、NovaSector、Goonstation 等大型 Space Station 13 代码库），提供：

- **内置浏览器客户端（`client/`）** — TypeScript 实现，支持 WebGPU / WebGL2 / Canvas 自动降级渲染、TGUI 与 `.dmf` 皮肤窗口、粒子系统、WebAudio + Tracker 模块音乐，以及增量/二进制视野流。
- **跨平台原生桌面客户端（`native-client/`）** — 基于 Rust + `wgpu` + 系统硬件合成 WebView（Windows WebView2 / Linux WebKitGTK），内置社区启动器、空间音频、增量差分热更新与 `dmrun://` 协议唤醒。
- **BYOND 516 双向互通** — 支持浏览器与原版 `DreamSeeker` 连接同一 DMRun 世界（`--byond-native`），也支持通过 `dmrun bridge` 从浏览器连接原版 `DreamDaemon`，兼容 `world.Export()` / `world.Topic()` 与 BYOND 516 二进制存档读取。
- **按玩家语言的运行期本地化** — 插值字符串在输出给客户端前保留模板与实参，既不破坏 DM 代码侧的规范英文语义，又允许不同语言玩家在同一世界实时看到各自语言的文本。
- **完整的开发与运维生态** — 包含 `dmrun-lsp` / `dmrun-dap`、VS Code 扩展、`.dmrunpkg` 打包器、DMRun Studio 控制台（服主台 / 开发者 / 绘图师 DMI-GAGS-DMM 工坊）、运行中热重载、Prometheus 指标，以及无服务器社区大厅（`services/cf-hub/`）。

![DMRun 原生桌面客户端实机画面：GPU 2D DDA 柔和射线光影与高级显示设置](docs/showcase-native.png)

## 实机演示

### 浏览器 Web 客户端（免安装 WebGPU / WebGL2）

直接在现代浏览器中进入 DMRun 世界，内置 GPU 2D DDA 柔和射线阴影、HDR 辉光、ACES 电影级色调映射、表面高光、完整 TGUI 窗口以及暗色聊天/状态栏：

![DMRun Web 浏览器客户端实机画面：柔和射线光影与画面特效设置](docs/showcase-web.png)

### 统一启动器与 DMRun Studio

通过联邦大厅一键发现并进入各社区服务器（支持原生客户端增量热更新与浏览器即点即玩），并在 DMRun Studio 中进行服主运维、热重载调试以及 `.dmi` / GAGS / `.dmm` 资源工坊编辑：

![DMRun 统一启动器与 DMRun Studio 界面展示](docs/showcase-ecosystem.png)

## 快速开始

### 环境要求

- **Rust**（stable 工具链）
- **Node.js 22+** 与 **npm**
- 支持 Linux / macOS / Windows（仓库同时提供 `nix develop` 开发环境）

### 从源码启动示例世界

```sh
# 编译服务端与浏览器客户端
cargo build --locked --release -p dmrun
(cd client && npm ci && npm run build)

# 启动双语示例世界
./target/release/dmrun run examples/hello/hello.dme --http 8380
```

在浏览器打开 `http://127.0.0.1:8380/`，分别用简体中文和 English 打开两个标签页加入，即可直观看到同一世界下的按玩家语言实时渲染效果。

### 运行现有 DM / SS13 项目

```sh
# 以 /tg/station 或 NovaSector 代码库为例
./target/release/dmrun run /path/to/tgstation.dme --lenient -D CBT --http 8390
```

- 通过 `-D NAME[=VALUE]` 传入预处理器宏（如 `-D CBT`），也可写入游戏目录的 `dmrun.toml` 或 `dmrun.json`。
- 首次编译会把对象树和 GAGS 图像缓存写入 `data/dmrun-cache/`（可用 `DMRUN_CACHE_DIR` 指定路径，或 `--no-cache` / `DMRUN_CACHE=0` 禁用）。
- 启用 `--hot-reload`（或通过 `POST /admin/reload` / `SIGUSR1`）可在不中断当前回合的情况下热重载修改后的 DM 过程、媒体、皮肤与翻译。
- 仅运行无头服务端基准或验证：`dmrun run world.dme --headless --fast --ticks 1000`。

### Linux 生产构建（jemalloc + Cranelift JIT）

```sh
CARGO_PROFILE_RELEASE_LTO=thin cargo build --locked --release --features jemalloc,jit -p dmrun
(cd client && npm ci && npm run build)
```

## 连接与互通模式

| 模式 | 命令 | 客户端入口 |
| --- | --- | --- |
| **DMRun 服务端（网页 + 原生）** | `dmrun run world.dme --http 8380` | 浏览器（`http://host:8380/`）与 `dmrun-client` |
| **浏览器 + DreamSeeker 同服** | `dmrun run world.dme --http 8380 --byond-native 8382 --byond-topic 8382` | 浏览器、`dmrun-client`、原版 `DreamSeeker`（`byond://host:8382`） |
| **浏览器网关连原版 DreamDaemon** | `dmrun bridge byond://host:port --guest --http 8384` | 浏览器访问 `http://127.0.0.1:8384/`（支持 `--guest` / `--named` / `--auth` / `--auth-profiles`） |
| **跨世界状态同步中继** | `DMRUN_SYNC_TOKEN=<secret> dmrun sync --http 8392` | 搭配 `examples/sync/adapter.dm` 同步显式 JSON 状态 |

认证模式、内置 `rust-g` / FFI 扩展宿主、存档迁移与兼容边界详见 [docs/byond-compat.md](docs/byond-compat.md)。

## 仓库结构

```text
dmrun/
├── server/                 # 服务端主程序 (`dmrun`)：VM/JIT、GC、地图与视野、网络、桥接网关
│   └── lang/               # 自研 DreamMaker 词法/预处理/语法分析器、类型树与 DMI 读取器
├── crates/
│   ├── dmrun-core/         # 共享基础组件、字符串驻留、持久化与 HTTP/关机工具
│   ├── dmrun-protocol/     # BYOND 516 线协议编解码、资源缓存协议与 .dmf 皮肤引擎
│   ├── dmrun-media/        # 内置 rust-g 媒体、噪声、洞穴、Git、音频与 SQL 扩展后端
│   ├── dmrun-ops/          # 身份认证（邮箱/SSO/Ed25519 通行证）、联邦 Hub、同步与 Prometheus 指标
│   ├── dmrun-client-core/  # 原生与 Web 共享的纯 Rust 客户端核心算法
│   ├── dmrun-atelier/      # 纯 Rust DMI 编解码、GAGS 预览与 DMM 地图检视器
│   └── dmrun-studio/       # DMRun Studio 控制面后端与多服编排 API
├── client/                 # TypeScript 浏览器客户端、native-shell 与 launcher-web 前端包
├── native-client/          # 跨平台 Rust 原生桌面客户端（wgpu + egui + WebView + Rodio）
├── studio/                 # DMRun Studio 控制台前端
├── services/cf-hub/        # 无服务器社区大厅与发行版分发 CDN（Cloudflare Workers + D1）
├── hub/byond-auth/         # 用于 BYOND 一键验签的极简 DM 世界
├── tools/
│   ├── dm-lsp/             # DreamMaker 语言服务器 (`dmrun-lsp`) 与调试适配器 (`dmrun-dap`)
│   ├── dm-pack/            # 可移植 `.dmrunpkg` 打包与 `.rsc` 检查工具
│   ├── vscode-dmrun/       # VS Code DM 语言、调试与 Studio 集成扩展
│   ├── byondapi/           # 独立进程 32/64 位 BYONDAPI 扩展宿主
│   └── installers/         # Linux（.run/.deb/.rpm/AppImage）与 Windows（NSIS）安装包脚本
├── ops/                    # Dockerfile、docker-compose、systemd、Nginx 镜像与 Prometheus/Grafana
├── nix/                    # Nix 客户端构建定义（`nix build .#dmrun-client`）
├── examples/               # 示例世界（`hello`、`sync`、`bench`）
├── tests/                  # BYOND 差分测试（`tests/diff/`）、存档、rust-g 与联机集成测试
└── docs/                   # 架构、BYOND 互通、部署、打包与工具链文档
```

## 文档导航

- **[系统架构](docs/architecture.md)** — Workspace 模块划分、DM 编译器与字节码/JIT 虚拟机、引用计数 GC、渲染管线与共享核心。
- **[BYOND 516 协议兼容](docs/byond-compat.md)** — 原生监听、桥接网关、Topic/Export、二进制存档、内置 `rust-g`、FFI 扩展与已知边界。
- **[生产部署指南](docs/deployment.md)** — Docker、systemd、反向代理、Prometheus/Grafana 监控、热重载、平滑升级、账号体系与联邦 Hub。
- **[打包与客户端分发](docs/packaging.md)** — Linux/Windows 服务端便携包、桌面端安装包、Nix 构建、增量补丁与自定义启动器预设。
- **[Studio 与开发工具链](docs/studio-and-toolchain.md)** — DMRun Studio、`dmrun-lsp` / `dmrun-dap`、VS Code 扩展与 `dmrun-pack`。

## 运行测试

```sh
# Rust Workspace 单元测试与集成测试
cargo test --workspace

# 原生桌面客户端无头单元测试
cargo test --manifest-path native-client/Cargo.toml --no-default-features --lib

# 浏览器客户端类型检查与单元测试
(cd client && npm run typecheck && npm test)

# Studio、Serverless Hub 与 VS Code 扩展测试
node --test studio/test/studio.test.mjs
node --test services/cf-hub/test/hub.test.mjs
(cd tools/vscode-dmrun && node test/extension.test.mjs)

# BYOND 差分测试（需本机具备 DreamMaker / DreamDaemon 516）
DM=/path/to/DreamMaker DD=/path/to/DreamDaemon bash tests/difftest.sh
```

## 参与贡献与安全反馈

- 提交 Pull Request 前请先阅读 [CONTRIBUTING.md](CONTRIBUTING.md)。
- 如发现安全漏洞，请按 [SECURITY.md](SECURITY.md) 指引私密上报。

## 开源协议

本项目基于 [MIT License](LICENSE) 开源。
