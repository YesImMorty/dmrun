<p align="center">
  <img src="client/brand/dmrun-mark.png" alt="DMRun 标志" width="84" />
</p>

<h1 align="center">DMRun</h1>

<p align="center">
  <strong>独立的高性能 Rust DM（BYOND）运行时与跨平台 GPU 客户端生态。</strong>
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
  <a href="https://dmrun.org"><img src="https://img.shields.io/badge/官网-dmrun.org-f59e0b.svg" alt="官网: dmrun.org" /></a>
  <a href="README.md">English</a> ·
  <a href="https://dmrun.org">官方网站</a> ·
  <a href="docs/architecture.md">架构说明</a> ·
  <a href="docs/deployment.md">生产部署</a> ·
  <a href="docs/byond-compat.md">BYOND 互通</a>
</p>

---

DMRun 可以直接运行**未经修改的 DreamMaker（`.dme`）代码库**（如 `/tg/station`、NovaSector、Goonstation 等大型 Space Station 13 项目），提供完整的现代服务端与客户端方案：

- **高性能 64 位服务端（`server/`）** — 用 Rust 重写，告别 32 位内存上限和老旧解释器卡顿；脚本运行比原版 BYOND 516 快近 9 倍，内置 `rust-g` 与可选 Cranelift JIT，单服可轻松支撑**几百人同时在线**。
- **DM 代码与资源不停服热更新** — 支持在回合运行中直接热更新修改后的 DM 过程（proc）、`.dmi` 精灵资源、`.dmf` 皮肤与翻译（`--hot-reload`、`POST /admin/reload` 或 `SIGUSR1`），无需重启或踢出玩家；修改在后台线程增量解析并于 tick 间隙平滑切换，已挂起协程安全跑完旧栈帧，新调用立即执行新代码。
- **实时更改服务器地图并一键推送（DMRun Studio 世界建造器）** — 在网页端可视化编辑 `.dmm` 空间站地图，**不停服、不踢人直接将修改后的地格实时推送到运行中的服务器**；同时支持从实机拉回当前世界布局并无损保存回 `.dmm`、用 **Live VV** 实时查看和修改原子变量、保存/时间倒流快照，以及在分屏 **WebGPU 实时视口** 中边改图边看实机效果。
- **世界内存快照秒启与几秒换局** — 结合持久化 `.dmrunc` 编译缓存（热解析仅 **0.15 秒**）、默认开启的 `--fast-init` 空服初始化加速，以及结构化 `.dmsnap` 世界堆快照（`--save-snapshot` / `--load-snapshot`），可将初始化完成的世界直接恢复进内存、跳过 `world/New()` 与地图对象构造，实现**几秒完成启动与换局**。
- **超低占用的确定性整局录像（`.dmreplay`）** — 通过记录确定性随机种子、压缩后的玩家输入/会话事件流以及周期性 SHA-256 状态校验点来保存整局游戏（`--record-replay` / `--replay`），而非录制庞大视频或逐帧状态转储，**一整局录像占用空间极小**，未开启时零开销，并支持精确回放、校验与 Bug 复现。
- **免安装网页客户端（`client/`）** — 打开浏览器就能玩，支持显卡硬件渲染、可选柔和光影、完整 TGUI 窗口、暗色界面与音效。
- **跨平台原生桌面客户端（`native-client/`）** — 支持 Windows 与 Linux，现代显卡加速（稳定 60–144+ FPS），自带服务器大厅与空间音效。
- **联邦化 Hub 与全链路镜像站支持** — 不依赖单一中心节点：社区可以自建独立的联邦 Hub 互通服务器列表，服务器大厅、网页门户与客户端下载全部支持配置区域镜像站并自动故障切换，各地玩家都能高速直连。
- **可选的现代特性（均可自由开关）** — 支持**真实光影**、**不走格子自由移动**与**真实物体碰撞**，想开就开、想关就关，默认完全保留原版 BYOND 的经典玩法和手感。
- **兼容原版 BYOND 516** — 支持浏览器与原版 `DreamSeeker` 进同一个服（`--byond-native`），也支持把现有 `DreamDaemon` 桥接到浏览器里玩（`dmrun bridge`），并支持读取 BYOND 516 存档。
- **配套开发与开服工具** — 支持按玩家语言实时切换界面与文本，自带 VS Code 插件、代码提示与调试器、一键打包工具，以及集成了服主后台和素材/地图编辑的 DMRun Studio。

![DMRun 原生桌面客户端画面：柔和射线阴影与显示设置](docs/showcase-native.png)

## 性能与 BYOND 516 对比

传统 32 位 BYOND 服务端在在线人数超过 100–150 人后，往往会遇到 CPU 吃满、时间膨胀严重甚至触碰 3–4 GB 内存上限崩溃的问题。DMRun 用 64 位 Rust 和现代显卡渲染重做了整个链路，让单台服务器也能稳定承载**几百人同时在线**。

| 对比项目 | 原版 BYOND 516 / 传统方式 | DMRun | 差距 |
| --- | --- | --- | --- |
| **脚本运行速度**（[`bench.dme`](examples/bench/bench.dme)，100 万次循环） | 约 3.5 秒（`DreamDaemon 516.1688`） | **0.39 秒**（开启可选 JIT 后更快） | **快约 8.9 倍（耗时减少 89%）** |
| **大型 SS13 代码库启动**（完整 255×255 空间站代码库） | 完整编译通常需要 25–60 秒以上 | 冷解析 **5.3 秒** / 热缓存 **0.15 秒**（整服就绪 **2.8 秒**） | **热解析耗时减少 97%** |
| **300 人同服在线压测**（300 名玩家同时移动） | 传统 32 位单线程服务端容易卡顿 | **0.1 秒**全员接入，**0 次**掉帧超时，内存仅 **211 MB** | 稳定承载 **300+ 人同服** |
| **完整 255×255 SS13 200 并发压测** | 32 位内存上限约 3–4 GB，百人以上易卡顿或爆内存 | **1.0 秒**接入 200 并发，稳态帧耗时 **0.5 毫秒**，内存 **969 MB** | 反映该地图的接入能力 |
| **画面同步网络流量**（连续移动 27 帧） | 106 KB（未压缩整帧数据） | **1.7 KB**（二进制增量 + 压缩） | **节省 98% 带宽** |

*表中为 Linux x86_64 默认 Release 构建的历史测量值，未开启可选 JIT。[脚本基准](examples/bench/bench.dme) 可供重跑。连接完成、首个可操作帧和持续移动需要分别测量，具体容量取决于世界、地图、硬件和玩家行为。*

## 画面展示

### 浏览器网页客户端（免安装，即点即玩）

直接在现代浏览器中进入游戏，支持柔和光影、画面特效、完整 TGUI 界面以及暗色聊天与状态栏：

![DMRun 网页客户端画面：柔和射线阴影与画面特效设置](docs/showcase-web.png)

### 统一启动器与 DMRun Studio

一站式浏览和进入各个社区服务器（原生客户端与浏览器均可一键启动），同时提供服主管理后台以及精灵、GAGS 与地图在线编辑——支持在 **世界建造器** 中实时修改运行中服务器的地图并一键推送、分屏预览实机画面与 Live VV 在线调参：

![DMRun 统一启动器与 DMRun Studio](docs/showcase-ecosystem.png)

## 可选特性（自由开关，默认兼容原版）

下面这些特性全部是**可选的**——老代码库不改一行代码就能保持原版 BYOND 的手感与规则，服主和玩家也可以按需随时开启或关闭：

### 1. 真实光影（可开关）
支持实时计算墙体、门窗与立柱后的柔和视线阴影，并可选开启平滑光照、轻微辉光、表面高光与电影级调色。玩家在设置面板里可以逐项开关 **柔和射线光影** 及各项画面效果，也可以一键切到 **极速/低配**（核显与低配机同样流畅）或 **像素锐利** 回归经典画风。

### 2. 不走格子自由移动（可开关）
打破传统 BYOND 只能一格一格跳的限制，支持丝滑的像素级自由移动（`step_x` / `step_y` / `step_size`），即使在公网高延迟下也能保持流畅的移动过渡。普通走格子服务器默认不受任何影响；服主可通过 `DMRUN_PIXEL_MOVEMENT=0` 全局关闭，也可按世界或角色单独控制，玩家同样能在客户端设置中随时关闭平滑移动与移动预测。

### 3. 真实物体碰撞（可开关）
不再粗暴地把所有物品都当成一整个方块来挡路，支持按物体真实尺寸和像素碰撞盒进行碰撞与遮挡判定（包括跨越多个格子的超大物体），同时支持基于真实碰撞盒的范围查询（`bounds()`、`obounds()`、`bounds_dist()`）。只有配置了自定义碰撞盒或自由移动的物体才会启用，普通整格物体沿用原版碰撞逻辑，没有额外性能开销。

## 联邦化 Hub 与镜像站支持

社区可以部署自己的 [Worker Hub](services/cf-hub/) 或 [Rust Hub](docs/deployment.md#7-authentication--federated-hub)。两者均提供启动器只读目录，注册和心跳接口仍有差异。桌面与网页大厅当前按镜像优先级回退，使用首个可用的目录。独立 Hub 的注册表和并发合并工具已提供，默认大厅尚未自动聚合所有来源。

- **通过 GitHub PR 接入联邦 Hub / 种子镜像**：修改 [`hub/federation.json`](hub/federation.json) 提交 PR，CI 会自动检查 HTTPS、目录接口与公钥一致性，合并后自动同步到 `dmrun.org`。
- **动态镜像站自助注册**：临时或自维护镜像站也可以直接调用 `POST https://dmrun.org/api/v1/mirrors/register` 免 PR 注册并自动探活，详见 [`hub/README.md`](hub/README.md)。

## 已入驻社区

- **TianGuan13（天关13）** — [spacestation14cn.com](https://spacestation14cn.com)

如果你的社区也部署了 DMRun 公开服，欢迎接入联邦 Hub，或提交 PR 将社区添加到这里。

## 快速开始

### 环境要求

- **Rust**（stable 工具链）
- **Node.js 22.13+**（推荐 Node.js 24 LTS）与 **npm**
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
- 首次编译会把对象树和 GAGS 图像缓存写入 `data/dmrun-cache/`（可用 `DMRUN_CACHE_DIR` 指定路径、`dmrun prewarm` 预先预热，或 `--no-cache` / `DMRUN_CACHE=0` 禁用）。
- 启用 `--hot-reload`（或通过 `POST /admin/reload` / `SIGUSR1`）可在不中断当前回合的情况下实时热更新修改后的 DM 过程、媒体、皮肤与翻译。
- 使用 `--save-snapshot world.dmsnap` / `--load-snapshot world.dmsnap` 可将已初始化的世界堆保存并直接载入内存，配合默认启用的 `--fast-init` 初始化加速，大幅缩短开服与换局耗时至数秒。
- 使用 `--record-replay round.dmreplay` 可极低空间占用录制整局录像，通过 `--replay round.dmreplay --replay-verify`（或 `--replay-inspect`）进行确定性回放与校验。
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
├── hub/                    # 联邦 Hub 与镜像站清单 (`federation.json`) 及 BYOND 一键验签世界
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

以下技术文档目前以英文为主：

- **[系统架构](docs/architecture.md)** — Workspace 模块划分、DM 编译器与字节码/JIT 虚拟机、引用计数 GC、渲染管线与共享核心。
- **[BYOND 516 协议兼容](docs/byond-compat.md)** — 原生监听、桥接网关、Topic/Export、二进制存档迁移、内置 `rust-g`、FFI 扩展与已知边界。
- **[生产部署指南](docs/deployment.md)** — Docker、systemd、反向代理、Prometheus/Grafana 监控、热重载、分阶段升级、账号体系与联邦 Hub。
- **[打包与客户端分发](docs/packaging.md)** — Linux/Windows 服务端便携包、桌面端安装包、Nix 构建、增量补丁与自定义启动器预设。
- **[Studio 与开发工具链](docs/studio-and-toolchain.md)** — DMRun Studio、世界建造器、`dmrun-lsp` / `dmrun-dap`、VS Code 扩展与 `dmrun-pack`。
- **[DMM / TGM 编辑接口](docs/dmm-edit.md)** — Studio 区域读取与字节保留的 `.dmm` 导出接口规范。
- **[Studio 中断恢复与预热](docs/studio-recovery.md)** — 异常部署恢复、解析缓存预热、Windows 自然换轮与存储锁边界。
- **[按角色独立发布与回退](docs/role-release.md)** — 使用 `ops/dmrun-stage-bin.sh` 进行分实例隔离发布与回退。
- **[发行检查与验收](docs/release-gates.md)** — CI 门禁、离线浏览器资源核对以及桌面端发行校验流程。

## 运行测试

```sh
# Rust Workspace 单元测试与集成测试
cargo test --workspace --locked

# 原生桌面客户端无头单元测试
cargo test --locked --manifest-path native-client/Cargo.toml --no-default-features --lib

# 浏览器客户端类型检查与单元测试
(cd client && npm run typecheck && npm test)

# Studio、Serverless Hub、联邦注册表与 VS Code 扩展测试
node --test studio/test/*.test.mjs
node --test services/cf-hub/test/hub.test.mjs
node --test hub/federation.test.mjs && node hub/validate-federation.mjs
(cd tools/vscode-dmrun && node test/extension.test.mjs)

# 可选：离线大厅、Studio 与渲染器浏览器检查（需要本地 Chromium / Chrome 与已构建前端产物）
DMRUN_CHROMIUM="$(command -v chromium)" npm --prefix client run test:layout
DMRUN_CHROMIUM="$(command -v chromium)" npm --prefix client run test:studio
DMRUN_CHROMIUM="$(command -v chromium)" node --test studio/test/world-renderer.mjs

# BYOND 差分测试（需本机具备 DreamMaker / DreamDaemon 516）
DM=/path/to/DreamMaker DD=/path/to/DreamDaemon bash tests/difftest.sh
```

## 参与贡献与安全反馈

- 提交 Pull Request 前请先阅读 [CONTRIBUTING.md](CONTRIBUTING.md)。
- 如发现安全漏洞，请按 [SECURITY.md](SECURITY.md) 指引私密上报。

## 开源协议

DMRun 源码基于 [MIT License](LICENSE) 开源。

第三方例外说明：

- [`examples/hello/icons/`](examples/hello/icons/LICENSE.txt) 与 [`tests/diff/icons/`](tests/diff/icons/LICENSE.txt) 中的示例与差分测试精灵图来自 `/tg/station` / NovaSector（未经修改），沿用 [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/) 许可。
- [`server/vendor/`](server/vendor/) 下的内嵌依赖与许可声明（`tiny_http`、`dbpnoise`、`RUST-G-LICENSE`）保留其原有开源协议（MIT / Apache-2.0）。
