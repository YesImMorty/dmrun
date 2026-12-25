import { applyThemeStyle, isSettingsShortcut, normalizeThemeStyle, SettingsOverlay, type SettingsOverlayState, type SettingsSectionFilter } from './settings-overlay.js';
import { protectGameExit, reloadGamePage } from './exit-confirmation.js';
import { bindDiagnosticSummary } from './diagnostic-summary.js';
import { applyQualityPreset, namedPreset, overrideQuality, selectKeys, toggles, loadQuality, qualityPreset, saveQuality, type GraphicsQuality } from './graphics-quality.js';
import { serverPath } from './server-path.js';
// The page around the game: login screen, layout splitters, connection banner.
// UI text follows the language picked at login (the game's own text comes
// from the server in the player's locale).

import type { RebootMsg, ServerMsg } from './protocol.js';
import { $, guardShellInput } from './dom.js';
import { compositionGuard, isCompositionKey } from './input.js';
import { directionCommand, skinCommandLines, type ActiveMacro } from './skin.js';
import { loadMixerSettings, saveMixerSettings, type BackgroundAudio, type MixerSettings } from './sound.js';
import type { PerformanceSample } from './game-feel.js';
import type { GpuInfo, WebGPUStatus } from './gpu-info.js';
import type { ThemeStyle } from './native-bridge.js';
import {
  SUPPORTED_LOCALES,
  TRANSLATE_ICON_SVG,
  localeInfo,
  normalizeLocale,
  resolveLocaleDict,
  type Locale,
} from './i18n-locales.js';

export type { Locale };

const BASE_STRINGS = {
  'zh-Hans': {
    worldFallback: 'DM 世界',
    authConnecting: '正在连接服务器…',
    authUnavailable: '无法连接账号服务，请重试。',
    authRetry: '重试',
    name: '昵称',
    namePlaceholder: '你的 BYOND 用户名或昵称',
    nameRequired: '请输入昵称',
    nameInvalid: '昵称至少要包含一个字母或数字',
    language: '语言',
    enter: '进入游戏',
    hint: '按 Enter 进入 · 成功登录的昵称会保存在本机',
    serverAddress: "服务器地址",
    sendMessage: "发送消息或命令",
    jumpLatest: "回到最新消息",
    verbSearch: "搜索指令",
    verbEmpty: "未找到指令",
    brandDescription: '直接运行原版 DM 源码',
    offline: '暂时无法连接服务器',
    connected: '已连接',
    replay: '回放模式',
    disconnected: '已断开',
    cmdLabel: '命令栏',
    cmdPlaceholder: '输入命令，例如 say 你好 · Enter 发送',
    fullscreen: '全屏',
    bridgeTicket: '这个网关需要服主提供的个人连接链接。',
    bridgeBusy: '该原生身份已连接，请关闭已有会话后重连。',
    worldDenied: '游戏服务器拒绝了这次连接。',
    hubCertificate: '这台服务器要求 BYOND Hub 身份验证。当前浏览器网关无法完成验证。',
    accountStorageError: '服务器暂时无法保存账号，请稍后重试',
    nameTaken: '昵称「{name}」已被另一位玩家使用，请换一个',
    clientUpdate: '客户端已更新，正在重新连接…',
    rebooting: '服务器正在重启，即将开始新一局…',
    replaced: '你已在另一个窗口进入游戏',
    playHere: '在这里继续',
    telemetryTitle: '性能监视器（F3 或 Alt+F3）',
    inspectorTitle: '实时检视器（F4 或 Shift+F4，Alt+点击检视对象）',
    inspPick: '拾取点击',
    inspTabAtom: '对象',
    inspTabVars: '变量',
    inspTabGraph: '管线与VM',
    inspHint: '开启后可在地图上 Alt+点击（或启用“拾取点击”左键点击）任意可见对象进行检视。',
    inspVarsFilter: '筛选变量名或值…',
    inspNotVisible: '目标不在当前视野内',
    inspForbidden: '服务器未开放客户端变量检视（防作弊默认关闭；管理员请使用游戏内 Admin VV 或 Studio Live VV）',
    inspNotFound: '目标对象已不存在或已被销毁',
    inspLoading: '正在查询服务器对象…',
    inspClose: '关闭',
    connecting_http: "正在查询服务器…",
    connecting_ws: "正在建立 WebSocket 连接…",
    entering_world: "连接已建立，正在进入世界…",
    reconnecting: "连接已断开，正在重新连接…",
    hub_certificate_failed: "BYOND Hub 身份验证失败。请检查登录凭据，或向服主索取新的个人连接链接。",
    rejected: "连接被拒绝",
    retryNow: "立即重试",
    backLogin: "返回登录",
    signOut: "退出登录",
    retryIn: "将在 {seconds} 秒后重试",
    waitingForBoot: "等待新一局启动…",
    checkingRetry: "正在检查服务器…",
    players: "在线人数 {n}",
    unknownPlayers: "在线人数未知",
    httpTime: "HTTP {ms} ms",
    serverOnline: "服务器在线",
    admissionWait: '服务器暂未开放，正在自动刷新',
    admissionBooting: '正在准备世界和地图，暂未开放',
    admissionVerifying: '正在校验，暂未开放',
    admissionEnding: '本轮正在结束，暂未开放',
    lastFrame: '上次画面 · 非实时状态',
    admissionPending: '等待开放',
    admissionAuto: '开放后自动进入游戏',
    admissionManual: '已取消自动进入，开放后请手动进入。',
    cancel: '取消',
    cancelRetry: '取消自动重试',
    retryPaused: '自动重试已取消',
    notJoined: '未进入游戏',
    lastCheck: '上次检查显示{stage}',
    retryUnavailable: '暂时无法进入，请稍后重试。',
    admissionHint: '可以先填写昵称，开放后按 Enter 进入。',
    remembered: "已记住的账号",
    chooseAccount: "选择昵称",
    forgetAccount: "移除",
    forgetAccountTitle: "移除此昵称和本机保存的登录凭据",
    quickControls: "快捷操作",
    helpMap: "点击地图，让地图获得键盘焦点。",
    helpChat: "在聊天或命令栏输入内容，按 Enter 发送。",
    helpMacros: "完整游戏界面使用游戏自身的键盘宏。",
    helpKeys: "F3 显示性能面板；若被游戏占用可用 Alt+F3。Esc 由当前控件或游戏处理。",
    map: "地图",
    mapMacros: "游戏宏",
    chat: "聊天",
    stat: "状态",
    verbs: "指令",
    window: "窗口",
    inputMode: "输入模式：{mode}",
    sidebarTabs: "侧栏页面",
    sidebarHide: "折叠侧栏",
    sidebarShow: "展开侧栏",
    sidebarResize: "调整侧栏宽度",
    statResize: "调整状态区高度",
    playerSettings: "设置",
    audioSettings: "音量",
    displaySettings: "画面",
    masterVolume: "总音量",
    musicVolume: "音乐",
    sfxVolume: "音效",
    muteAll: "全部静音",
    backgroundAudio: "后台自动降音/静音",
    backgroundOff: "保持音量",
    backgroundDuck: "降至 25%",
    backgroundMute: "静音",
    airAbsorption: "远处音效低通",
    smoothGain: "音量平滑过渡",
    pixelMovement: "像素级移动过渡",
    cameraSmoothing: "镜头切换过渡",
    clickRipples: "点击反馈涟漪",
    interfaceMotion: "界面过渡动画",
    performanceHud: "性能悬浮条",
    performanceReadout: "{renderer} · {fps} FPS · 帧间隔 {frame} ms · 绘制 {draw} ms · 延迟 {rtt} ms · ↓ {downlink} KB/s",
    controlsHelp: "操作速查",
    closeControlsHelp: "关闭操作速查",
    diagnosticPreview: "预览诊断摘要",
    diagnosticPrivacy: "只在本机生成。包含显示、连接和音频状态，不含账号、地址或聊天内容。请先核对，再复制到反馈中。",
    diagnosticCopy: "复制诊断摘要",
    diagnosticCancel: "取消",
    diagnosticCopied: "已复制。可自行粘贴到反馈中。",
    diagnosticManual: "无法自动复制。请用系统复制菜单或 Ctrl+C（Mac 上为 ⌘C）。",
    controlsMove: "移动",
    holdWalk: "按住 Alt 行走，或点击侧栏 Alt 保持，再点一次或离开地图即松开。具体动作由游戏决定。",
    controlsDrag: "拖放",
    controlsPopup: "对象菜单",
    controlsLeftDrag: "按住左键拖动",
    controlsRightClick: "右键",
    controlsClient: "客户端按键",
    controlsGame: "此游戏的按键",
    controlsGameOwn: "此游戏自行处理键盘输入，因此无法在这里列出按键",
    controlsRelease: "松开时",
    volumePercent: "{value}%",
    renderer: "渲染器",
    rendererAuto: "自动",
    rendererWebGPU: "WebGPU",
    rendererWebGL: "WebGL2",
    rendererCanvas: "Canvas",
    rendererUnknown: "等待渲染器",
    activeGpu: "当前显卡：{renderer}",
    gpuSoftware: '当前正在用 CPU 绘制地图。操作延迟时可切回自动模式或选择 Canvas。',
    gpuIntegrated: "当前正在使用核显进行硬件渲染。Windows 可在“图形设置”为浏览器选高性能。NixOS 双显卡设备可用 nvidia-offload 以独立用户目录和 --ozone-platform=x11 启动 Chrome，再用 F3 核对显卡。",
    applyRenderer: "重载并应用",
    canvasGpuUnavailable: 'GPU 渲染不可用，正在使用 Canvas。',
    canvasSoftwareWebGL: '检测到软件 WebGL，自动模式已使用 Canvas。可在显示设置中手动选择 WebGL2。',
    softwareCanvasWarning: '浏览器 GPU 硬件加速不可用，已回退到 CPU Canvas 2D 渲染（可能较卡顿）。建议在浏览器设置中开启硬件加速，或使用桌面客户端以获得流畅体验。',
    canvasUnsupportedScene: '当前场景需要 Canvas 支持的渲染效果。',
    canvasRenderError: 'GPU 绘制失败，已切换到 Canvas。',
    canvasLegacyView: '服务器发送了简化视图，正在使用 Canvas。',
    canvasFallback: "当前使用 Canvas。GPU 渲染不可用，或当前场景使用了 GPU 尚不支持的效果。",
    scale: "地图缩放",
    scaleFit: "适应窗口",
    quality: "画质",
    performanceQuality: "低配性能",
    originalQuality: "原始",
    highQuality: "高",
    ultraQuality: "超级",
    customQuality: "自定义",
    fpsLimit: "帧率限制",
    vsync: "垂直同步",
    uncapped: "无限制",
    resolutionScale: "渲染分辨率",
    nativeResolution: "原生像素",
    nativeScale: "100%",
    antiAliasing: "抗锯齿与缩放",
    nearest: "关",
    smaa: "SMAA 1×",
    sharp: "锐利双线性",
    xbr: "xBR-Lite",
    qualityOff: "关",
    lowQuality: "低",
    mediumQuality: "中",
    subtle: "轻微",
    sharpening: "CAS 锐化",
    reducePlaneFilters: "简化特效滤镜",
    smoothLighting: "平滑光照",
    bloom: "HDR 泛光",
    gi2d: "2D 全局光照",
    giQuality: "全局光照质量",
    giFast: "高效",
    giHigh: "精细",
    reliefSpecular: "表面高光",
    volumetric: "体积辉光",
    tonemap: "电影色调映射",
    hidpiMaptext: "高清浮动文字",
    atmosphere: "暗角与抖动",
    uiScale: "界面缩放",
    sightShade: "视野遮挡阴影",
    preferBinaryView: "二进制视野协议",
    tipMasterVolume: "控制游戏整体输出音量，作用于音乐、音效与环境音。",
    tipMusicVolume: "调节背景音乐、大厅配乐与点唱机音轨音量。",
    tipSfxVolume: "调节武器、门禁、警报与世界交互音效音量。",
    tipAmbienceVolume: "调节空间站通风、机械轰鸣与区域背景环境声音量。",
    tipMuteAll: "一键静音游戏内所有音频与窗口声音。",
    tipBackgroundAudio: "浏览器标签页切到后台时自动保持音量、降至 25% 或静音。",
    tipAirAbsorption: "模拟声音在空气中传播的高频衰减，让远处音效更有距离感。",
    tipSmoothGain: "在音量变化和音频切换时使用短淡入淡出，避免爆音。",
    tipLanguage: "切换客户端界面语言，并向服务器同步首选语言。",
    tipTheme: "切换深色、浅色或自动跟随操作系统的界面主题。",
    tipUiScale: "调整登录页、侧边栏与弹窗控件的界面缩放比例（90%–140%），不影响地图原始像素。",
    tipRenderer: '切换后即刻生效。自动模式识别到软件 WebGL 时会使用 Canvas。',
    tipScale: "控制地图在视口内的缩放方式：适应窗口、整数像素倍率、原始像素或拉伸填满。",
    tipQuality: "一键切换画质预设：低配性能会简化高开销滤镜；原始保持经典像素；高/超级逐步开启光影与后处理。",
    tipFpsLimit: "限制客户端最大渲染帧率，或选择垂直同步以跟随显示器刷新率。",
    tipResolutionScale: "调整地图内部渲染分辨率倍率：原生像素按 1× 逻辑网格渲染，更高倍率提升后处理精细度。",
    tipAntiAliasing: "选择像素放大与抗锯齿算法：关为最近邻锐利像素，SMAA 抗锯齿，锐利双线性，或 xBR-Lite 像素超分。",
    tipSharpening: "启用 AMD FidelityFX CAS 自适应对比度锐化，增强低分辨率像素细节边缘。",
    tipBloom: "对场景高亮光源叠加 HDR 柔和泛光效果。",
    tipTonemap: "使用 ACES 电影级色调映射曲线压缩高光过曝，让强光与暗部层次更自然。",
    tipReducePlaneFilters: "跳过高开销的平面模糊、泛光与投影滤镜，同时保留游戏功能性遮罩与轮廓描边，显著减轻低配设备负担。",
    tipSmoothLighting: "对空间站光照图层启用平滑插值，减轻灯光格子的生硬边界。",
    tipGi2d: "启用 2D 光线追踪全局光照与软阴影漫反射，大幅增强室内外光影立体感。",
    tipGiQuality: "调节 2D 全局光照分辨率：高效为 1/4 分辨率（最长边 384 像素），精细为 1/2 分辨率。",
    tipReliefSpecular: "基于表面法线与光向计算金属与瓷砖的微表面高光反射。",
    tipVolumetric: "为强光源添加柔和的体积散射辉光。",
    tipHidpiMaptext: "在高 DPI 屏幕上以原生清晰度光栅化地图浮动文字。",
    tipAtmosphere: "叠加轻微边缘暗角与色带抖动，减少暗部灰阶断层。",
    tipSightShade: "启用基于视线遮挡的战争迷雾与柔和阴影；关闭后隐藏客户端阴影遮罩。",
    tipPreferBinaryView: "使用紧凑的 DMRB v1 二进制协议（?view=bin）传输视野数据，降低带宽与解析开销；下次连接生效。",
    tipPixelMovement: "对角色和物体在格间移动进行逐帧像素平滑过渡。",
    tipCameraSmoothing: "在视角切换与跟踪移动时启用平滑相机插值。",
    tipClickRipples: "点击地图时显示轻微的视觉涟漪反馈。",
    tipInterfaceMotion: "启用侧栏弹窗、提示条和设置面板的过渡动画。",
    tipPerformanceHud: "在地图左下角显示实时帧率、绘制耗时、延迟与下行带宽悬浮条。",
    tipDeveloperMode: "显示性能监视器（F3）、实时检视器（F4）按钮与渲染器调试信息。",
    picture: "画面效果",
    feedbackSettings: "镜头与操作反馈",
    scaleInteger: "整数像素",
    scalePixel: "原始像素",
    scaleStretch: "拉伸",
    ambienceVolume: "环境音",
    quickMute: "静音",
    moreButtons: "更多按钮",
    quickUnmute: "取消静音",
    exitFullscreen: "退出全屏",
    latencyGood: "延迟良好",
    latencyWarn: "延迟偏高",
    latencyLag: "延迟过高",
    reconnectNow: "立即重连",
    windowClose: "关闭窗口",
    windowMinimize: "最小化窗口",
    windowRestore: "还原窗口：{name}",
    windowRecenter: "将窗口移至中央",
    windowContent: "游戏窗口",
    windowContentNamed: "游戏窗口：{name}",
    confirm: "确定",
    promptCancel: "取消",
    promptSearch: "筛选选项",
    promptPrevious: "上一页",
    promptNext: "下一页",
    promptNoMatches: "没有匹配项",
    promptFileMax: "最大大小：{size}",
    promptFileRequired: "请先选择一个文件。",
    promptFileTooLarge: "文件过大（上限 {size}）。",
    promptFileUploading: "正在上传…",
    promptFileUploadFailed: "上传失败：{error}",
    rendererOverride: "当前网址指定了渲染器。重载页面以使用所选渲染器。",
    inspectorNoVars: "没有匹配的变量",
    inspectorTargets: "目标 {target}",
    inspectorSources: "来源 {source}",
    inspectorFilters: "滤镜 {filters}",
    inspectorState: "状态 {state}",
    callbackRate: "{rate} FPS",
    drawRate: "重绘 {rate}/s",
    drawRateHint: "重绘统计提交的新地图画面。静止时重绘可以为 0。",
    rtt: "{ms} ms",
    rttUnknown: "-- ms",
    metrics: "{renderer} · {callbacks} · {draws} · 网络往返 {rtt}",
    telHeading: "DMRun 性能监视器",
    telFps: "FPS / 画面提交（帧/秒）",
    telDraw: "最近一次 JS 绘制",
    telHold: "同向持键",
    telDownloadMovement: "保存本次 F3 移动诊断",
    telDownloadMovementHint: "保存本地 JSON，包含相对时间与位移、视野应用和客户端相机提交。",
    telShareMovement: "向服务器发送匿名移动诊断",
    telShareMovementUnavailable: "本局服务器暂不支持匿名回传，仍可在本地导出。",
    telShareMovementHint: "首次勾选会发送本次打开 F3 以来的记录。取消勾选或关闭 F3 即停止发送，重新勾选只发送新记录。",
    telShareMovementStopped: "已停止回传。",
    telTraceUploadId: "匿名日志标识",
    telTraceUploadStart: "记录起点（本地）{time}",
    telTraceUploadProgress: "当前 F3 进度 {time}",
    telTraceUploadAck: "最近已确认事件 {offset}（回执于本地 {time}）",
    telTraceUploadNoAck: "尚未收到服务器回执",
    telShareMovementRetry: "发送暂时中断，正在等待重试。",
    telShareMovementFailed: "诊断发送失败。仍可保存本地记录。",
    telShareMovementCapacity: "服务器的诊断存储已满。仍可保存本地记录。",
    telShareMovementSkipped: "部分批次未能上传。",
    telTraceStorageFailed: "浏览器临时存储不可用，记录仍保存在内存中。",
    telQuicChannel: "UDP 试验通道",
    telQuicPaired: "WebTransport 已配对",
    telQuicConnecting: "WebTransport 连接中",
    telQuicPrimary: "当前使用主 WSS",
    telQuicEarly: "辅助提前应用的视图",
    telQuicDatagrams: "UDP 数据报",
    telQuicDatagramCounts: "收到 {packets} 个，校验恢复 {recovered} 次",
    telTraceMovementDropped: "记录缓冲区已满，漏记 {count} 个事件。",
    telTraceMovementEvicted: "本地记录已达容量限制，最早的 {count} 个事件已丢失。",
    telTraceDownloadFailed: "本地记录保存失败。",
    telHoldActive: "正在统计",
    telHoldLast: "上一次持键",
    telHoldNetwork: "最长间隔（视野 / 位置 / 对应世界时）",
    telHoldNetworkValues: "{view} / {position} / {world}",
    telHoldNetworkHint: "位置按客户端接收的权威移动计算。门、墙、服务器及到达延迟都可能延长间隔。没有后续权威移动时显示 —。",
    telHoldCamera: "相机提交（最长停住 / 等待提交 / 合并位置）",
    telHoldCameraValues: "{camera} / {pending} / {coalesced}",
    telHoldCameraHint: "统计客户端地图提交。屏幕实际呈现时间无法从这里读取。",
    telHoldDraws: "原始回调 / 帧率限制略过 / 相机画面提交",
    telHoldDrawValues: "{callbacks} / {paced} / {submitted}",
    telFrame95: "帧间隔 P95（近 1 秒）",
    msDecimal: "{value} ms",
    telScene: "场景",
    telSceneValues: "{sprites} 精灵 · {emitters} 发射器 · {maptexts} 地图文本",
    telTraffic: "WS / 增量更新",
    telRequest: "渲染器选择",
    telLocalLighting: "局部光照缓存（实验）",
    telLocalLightingBytes: "已分配 {value} MiB",
    telLocalLightingIdle: "未分配缓存",
    telGpuTime: "最近 GPU 样本",
    telGpuTimeUnknown: "暂无计时样本",
    telWebGPU: "WebGPU 状态",
    retryWebGPU: '重试 WebGPU',
    wgPending: "正在申请设备",
    wgReady: "设备已就绪",
    wgInsecure: "需要安全上下文（HTTPS 或 localhost）",
    wgNoApi: "浏览器没有提供 WebGPU 接口",
    wgNoAdapter: "浏览器未提供可用适配器",
    wgSoftware: "浏览器只提供软件适配器",
    wgSetupFailed: "设备初始化失败",
    wgFirstFrame: "设备未能呈现第一帧",
    wgLost: "浏览器报告设备丢失",
    wgRenderFailed: "渲染设备出错",
    telGpu: "GPU（浏览器报告）",
    telGpuUnknown: "未提供型号",
    telGpuGeneric: "{renderer}（未提供型号）",
    telPixels: "地图 → 输出像素",
    telTrafficValues: "{kbps} kbps · 省略 {saved}% 的视图行",
    telTick: "服务器 Tick",
    telTickValues: "{average} / {budget} ms",
    telWorld: "世界",
    telWorldValues: "{objs} 对象 · {tasks}+{spawns} 任务",
    telVm: "VM / 字节码",
    telInterpreter: "解释器",
    telVmHit: "{compiled} 过程 · {hit}% 内联缓存命中",
    telVmCalls: "{compiled} 过程 · {calls} 次调用",
    inspHeading: "实时检视器",
    inspId: "编号",
    inspType: "类型",
    inspName: "名称",
    inspCoords: "坐标",
    inspLoc: "位置",
    inspNull: "空",
    inspIcon: "图标",
    inspDirection: "方向 / 图层 / 平面",
    inspAlpha: "不透明度",
    inspContents: "内容 / 叠加层",
    inspRefs: "引用计数",
    inspAppearance: "外观",
    inspUnderlay: "底层 [{index}]",
    inspOverlay: "叠加层 [{index}]",
    inspTicks: "Tick / 时间",
    inspTickMs: "Tick 耗时",
    inspTickValues: "{ms} ms（平均 {average} / {budget} ms）",
    inspTasks: "对象 / 任务",
    inspTaskValues: "{objs} / {tasks} 运行 · {spawns} 等待",
    inspCaches: "缓存",
    inspCacheValues: "{appearances} 外观 · {icons} 图标",
    inspVM: "字节码 VM",
    inspVMValues: "{compiled} 已编译 / {fallback} 回退",
    inspDisabled: "已停用",
    inspIC: "字段 / 调用内联缓存",
    inspCalls: "VM 调用",
    inspPlane: "平面 {plane}",
    inspSprites: "{count} 精灵",
    inspNoPlanes: "无活动平面",
    inspBlendDefault: "默认",
    inspBlendIcon: "图标",
    inspBlendUnderlay: "底层",
    inspBlendAdd: "相加",
    inspBlendMultiply: "相乘",
    inspBlendSubtract: "相减",
    inspBlendUnknown: "混合 {blend}",
    theme: "主题",
    themeDark: "深色",
    themeLight: "浅色",
    themeSystem: "跟随系统",
    themeStyle: "风格",
    styleDefault: "默认",
    styleFlat: "扁平",
    centerWindows: "窗口居中",
    developerMode: "开发者模式",
    developerModeHint: "显示性能监视器、实时检视器按钮与渲染器信息",
  },
  en: {
    worldFallback: 'DM world',
    authConnecting: 'Connecting to server…',
    authUnavailable: 'Account service unavailable. Please retry.',
    authRetry: 'Retry',
    name: 'Name',
    namePlaceholder: 'Your BYOND key or nickname',
    nameRequired: 'Please enter a name',
    nameInvalid: 'The name needs at least one letter or number',
    language: 'Language',
    enter: 'Play',
    hint: 'Press Enter to play · successful sign-ins are remembered on this device',
    serverAddress: "Server address",
    sendMessage: "Send message or command",
    jumpLatest: "Jump to latest",
    verbSearch: "Search verbs",
    verbEmpty: "No matching verbs",
    brandDescription: 'Runs unmodified DM source',
    offline: 'The server is not reachable right now',
    connected: 'Connected',
    replay: 'Replay',
    disconnected: 'Disconnected',
    cmdLabel: 'Command bar',
    cmdPlaceholder: 'Type a command, e.g. say hello · Enter to send',
    fullscreen: 'Full screen',
    bridgeTicket: 'Open the personal gateway link provided by the server operator.',
    bridgeBusy: 'This native identity is connected. Close the other session and reconnect.',
    worldDenied: 'The game server denied this connection.',
    hubCertificate: 'This server requires BYOND Hub authentication. This browser gateway cannot complete it.',
    accountStorageError: 'The server could not save your account. Try again later.',
    nameTaken: 'The name “{name}” belongs to another player. Choose another name.',
    clientUpdate: 'Client updated. Reconnecting…',
    rebooting: 'The server is restarting for the next round…',
    replaced: 'You joined the game from another window',
    playHere: 'Play here',
    telemetryTitle: 'Performance Telemetry HUD (F3 / Alt+F3)',
    inspectorTitle: 'Live inspector (F4 or Shift+F4, Alt+click to inspect)',
    inspPick: 'Pick Click',
    inspTabAtom: 'Atom',
    inspTabVars: 'Vars',
    inspTabGraph: 'Pipeline & VM',
    inspHint: 'Alt+Click any visible atom or HUD item (or toggle "Pick Click") to inspect its live state.',
    inspVarsFilter: 'Filter vars by name or value…',
    inspNotVisible: 'Object is not currently visible',
    inspForbidden: 'Client variable inspection is disabled by the server (anti-cheat default; admins use in-game Admin VV or Studio Live VV)',
    inspNotFound: 'Object no longer exists or was deleted',
    inspLoading: 'Inspecting server object…',
    inspClose: 'Close',
    connecting_http: "Checking server status…",
    connecting_ws: "Opening WebSocket…",
    entering_world: "Socket open. Entering the world…",
    reconnecting: "Connection lost. Reconnecting…",
    hub_certificate_failed: "BYOND Hub authentication failed. Check your credentials or ask the server operator for an updated personal link.",
    rejected: "Connection rejected",
    retryNow: "Retry now",
    backLogin: "Back to login",
    signOut: "Sign out",
    retryIn: "Retrying in {seconds}s",
    waitingForBoot: "Waiting for the next round to start…",
    checkingRetry: "Checking the server…",
    players: "Players: {n}",
    unknownPlayers: "Players: —",
    httpTime: "HTTP {ms} ms",
    serverOnline: "Server online",
    admissionWait: 'Not accepting players yet. Checking automatically.',
    admissionBooting: 'Preparing the world and map. Entry is closed.',
    admissionVerifying: 'Running checks before opening for players.',
    admissionEnding: 'This round is ending. Entry is closed.',
    lastFrame: 'Last view · Not live',
    admissionPending: 'Waiting to join',
    admissionAuto: 'Join automatically when the server opens',
    admissionManual: 'Auto-join is off. Join manually when the server opens.',
    cancel: 'Cancel',
    cancelRetry: 'Cancel auto-retry',
    retryPaused: 'Automatic retries cancelled',
    notJoined: 'Not in game',
    lastCheck: 'Last check — {stage}',
    retryUnavailable: 'Unable to join yet. Try again later.',
    admissionHint: 'Enter your name now. Press Enter when the server opens.',
    remembered: "Remembered accounts",
    chooseAccount: "Choose a name",
    forgetAccount: "Remove",
    forgetAccountTitle: "Remove this name and its saved sign-in token from this device",
    quickControls: "Quick controls",
    helpMap: "Click the map to give it keyboard focus.",
    helpChat: "Type in chat or the command bar and press Enter to send.",
    helpMacros: "Full game skins use the game’s own keyboard macros.",
    helpKeys: "F3 opens performance telemetry. Use Alt+F3 if the game binds F3. Esc follows the focused control or game.",
    map: "Map",
    mapMacros: "Game macros",
    chat: "Chat",
    stat: "Status",
    verbs: "Verbs",
    window: "Window",
    inputMode: "Input mode: {mode}",
    sidebarTabs: "Sidebar panels",
    sidebarHide: "Collapse sidebar",
    sidebarShow: "Expand sidebar",
    sidebarResize: "Resize sidebar",
    statResize: "Resize stat panel",
    playerSettings: "Settings",
    audioSettings: "Audio",
    displaySettings: "Graphics",
    masterVolume: "Master",
    musicVolume: "Music",
    sfxVolume: "Effects",
    muteAll: "Mute all",
    backgroundAudio: "Background tab audio",
    backgroundOff: "Keep volume",
    backgroundDuck: "Duck to 25%",
    backgroundMute: "Mute",
    airAbsorption: "Distant sound low-pass",
    smoothGain: "Smooth volume changes",
    pixelMovement: "Pixel-smooth movement",
    cameraSmoothing: "Smooth camera shifts",
    clickRipples: "Click ripples",
    interfaceMotion: "Interface transitions",
    performanceHud: "Performance HUD",
    performanceReadout: "{renderer} · {fps} FPS · Frame {frame} ms · Draw {draw} ms · RTT {rtt} ms · ↓ {downlink} KB/s",
    controlsHelp: "Controls quick reference",
    closeControlsHelp: "Close controls quick reference",
    diagnosticPreview: "Preview diagnostics",
    diagnosticPrivacy: "Generated locally. Includes display, connection and audio status. No account, address or chat content. Review before copying into feedback.",
    diagnosticCopy: "Copy diagnostics",
    diagnosticCancel: "Cancel",
    diagnosticCopied: "Copied. You can paste it into your feedback.",
    diagnosticManual: "Automatic copy unavailable. Use the system Copy menu, Ctrl+C or ⌘C.",
    controlsMove: "Move",
    holdWalk: "Hold Alt to walk. Click Alt in the sidebar to hold it until the next click or focus change. The game controls its action.",
    controlsDrag: "Drag and drop",
    controlsPopup: "Object menu",
    controlsLeftDrag: "Hold left button and drag",
    controlsRightClick: "Right click",
    controlsClient: "Keys of the client",
    controlsGame: "Keys of this game",
    controlsGameOwn: "This game handles the keyboard itself, so its keys cannot be listed here",
    controlsRelease: "on release",
    volumePercent: "{value}%",
    renderer: "Renderer",
    rendererAuto: "Auto",
    rendererWebGPU: "WebGPU",
    rendererWebGL: "WebGL2",
    rendererCanvas: "Canvas",
    rendererUnknown: "Waiting for renderer",
    activeGpu: "Active GPU: {renderer}",
    gpuSoftware: 'The CPU is drawing the map. If input lags, choose Auto or Canvas.',
    gpuIntegrated: "Using integrated graphics for hardware rendering. On Windows, choose High Performance for the browser in Graphics Settings. On hybrid NixOS systems, try Chrome through nvidia-offload with a separate user-data directory and --ozone-platform=x11. Check the adapter in F3.",
    applyRenderer: "Reload to apply",
    canvasGpuUnavailable: 'GPU rendering is unavailable. Using Canvas.',
    canvasSoftwareWebGL: 'WebGL is running in software. Auto selected Canvas. You can still choose WebGL2 in Display.',
    softwareCanvasWarning: 'Browser GPU acceleration is unavailable; falling back to CPU Canvas 2D (performance may be reduced). Enable hardware acceleration in your browser settings or use the Desktop Client for smoother gameplay.',
    canvasUnsupportedScene: 'The scene needs a rendering effect provided by Canvas.',
    canvasRenderError: 'GPU rendering failed. Switched to Canvas.',
    canvasLegacyView: 'The server sent a simplified view. Using Canvas.',
    canvasFallback: "Canvas is active. GPU rendering is unavailable or the scene uses an effect it cannot render.",
    scale: "Map scaling",
    scaleFit: "Fit",
    quality: "Visual quality",
    performanceQuality: "Performance",
    originalQuality: "Original",
    highQuality: "High",
    ultraQuality: "Ultra",
    customQuality: "Custom",
    fpsLimit: "Frame rate limit",
    vsync: "VSync",
    uncapped: "Uncapped",
    resolutionScale: "Render resolution",
    nativeResolution: "Native",
    nativeScale: "100%",
    antiAliasing: "Anti-aliasing",
    nearest: "Off",
    smaa: "SMAA 1×",
    sharp: "Sharp-bilinear",
    xbr: "xBR-Lite",
    qualityOff: "Off",
    lowQuality: "Low",
    mediumQuality: "Medium",
    subtle: "Subtle",
    sharpening: "CAS sharpening",
    reducePlaneFilters: "Simplify map filters",
    smoothLighting: "Smooth lighting",
    bloom: "HDR bloom",
    gi2d: "2D Global Illumination",
    giQuality: "GI quality",
    giFast: "Fast",
    giHigh: "High",
    reliefSpecular: "Surface specular",
    volumetric: "Volumetric glow",
    tonemap: "Filmic tone mapping",
    hidpiMaptext: "HiDPI floating text",
    atmosphere: "Vignette & dithering",
    uiScale: "UI scale",
    sightShade: "Fog of war",
    preferBinaryView: "Binary view protocol",
    tipMasterVolume: "Overall master output volume across music, sound effects, and ambience.",
    tipMusicVolume: "Adjust volume for background music, lobby tracks, and jukeboxes.",
    tipSfxVolume: "Adjust volume for weapons, doors, alarms, and world sound effects.",
    tipAmbienceVolume: "Adjust volume for station ventilation, machinery hum, and area ambience.",
    tipMuteAll: "Mute all game audio buses and embedded browser window audio.",
    tipBackgroundAudio: "Keep volume, duck to 25%, or mute audio when this browser tab is in the background.",
    tipAirAbsorption: "Roll off high frequencies on distant sounds to give spatial audio natural distance.",
    tipSmoothGain: "Fade volume changes and channel stops smoothly to prevent audio clicks.",
    tipLanguage: "Switch the client interface language and notify the server of your locale.",
    tipTheme: "Choose Dark, Light, or follow your operating system appearance.",
    tipUiScale: "Scale login, sidebar, and dialog interface text and controls (90%–140%) without altering map pixels.",
    tipRenderer: 'Changes take effect immediately. Auto uses Canvas when WebGL runs in software.',
    tipScale: "Choose how the map fits the viewport: Fit, Integer multiples, Pixel-perfect 1×, or Stretch.",
    tipQuality: "Quick visual preset: Performance simplifies heavy filters for weak GPUs; Original keeps crisp classic pixels; High and Ultra enable post-processing and GI.",
    tipFpsLimit: "Cap the maximum client render frame rate or choose VSync to match display refresh.",
    tipResolutionScale: "Scale internal world render resolution: Native uses 1× logical map pixels; higher percentages sharpen post-processing.",
    tipAntiAliasing: "Upscaling and anti-aliasing mode: Off uses crisp nearest-neighbor pixels; choose SMAA 1×, Sharp-bilinear, or xBR-Lite pixel upscaling.",
    tipSharpening: "Apply AMD FidelityFX CAS contrast-adaptive sharpening to enhance crisp sprite detail.",
    tipBloom: "Add soft HDR bloom around bright lights and emissive surfaces.",
    tipTonemap: "Apply ACES filmic tone mapping to compress harsh highlights and balance dark areas.",
    tipReducePlaneFilters: "Skip expensive cosmetic plane blur, bloom, and drop-shadow filters while preserving gameplay masks and outlines for low-end GPUs.",
    tipSmoothLighting: "Interpolate lighting layers smoothly to soften hard tile boundaries.",
    tipGi2d: "Enable real-time 2D raytraced global illumination and soft shadows.",
    tipGiQuality: "Adjust 2D GI resolution: Fast runs at quarter resolution (up to 384 px); High runs at half resolution.",
    tipReliefSpecular: "Compute surface specular highlights from sprite relief and light direction.",
    tipVolumetric: "Add subtle volumetric light scattering glow around bright sources.",
    tipHidpiMaptext: "Rasterize floating map text at native HiDPI display resolution.",
    tipAtmosphere: "Add subtle edge vignette and dithering to reduce dark color banding.",
    tipSightShade: "Render soft line-of-sight shadows and fog of war behind walls and obstacles.",
    tipPreferBinaryView: "Use the compact DMRB v1 binary view protocol (?view=bin) for lower bandwidth and faster decoding on the next connection, with automatic JSON delta fallback.",
    tipPixelMovement: "Smoothly interpolate atom movement across tile steps.",
    tipCameraSmoothing: "Smoothly interpolate camera shifts as your viewpoint moves.",
    tipClickRipples: "Show a brief visual ripple where you click on the map.",
    tipInterfaceMotion: "Animate interface transitions for settings, toasts, and dialogs.",
    tipPerformanceHud: "Display a compact live FPS, draw-time, RTT, and downlink HUD over the map.",
    tipDeveloperMode: "Show performance monitor (F3), live inspector (F4) buttons, and renderer diagnostics.",
    picture: "Picture effects",
    feedbackSettings: "Camera and feedback",
    scaleInteger: "Integer",
    scalePixel: "Pixel-perfect",
    scaleStretch: "Stretch",
    ambienceVolume: "Ambience",
    quickMute: "Mute",
    moreButtons: "More buttons",
    quickUnmute: "Unmute",
    exitFullscreen: "Exit full screen",
    latencyGood: "Good latency",
    latencyWarn: "Elevated latency",
    latencyLag: "High latency",
    reconnectNow: "Reconnect now",
    windowClose: "Close window",
    windowMinimize: "Minimize window",
    windowRestore: "Restore window: {name}",
    windowRecenter: "Center window",
    windowContent: "Game window",
    windowContentNamed: "Game window: {name}",
    confirm: "OK",
    promptCancel: "Cancel",
    promptSearch: "Filter options",
    promptPrevious: "Previous",
    promptNext: "Next",
    promptNoMatches: "No matching options",
    promptFileMax: "Max size: {size}",
    promptFileRequired: "Please choose a file first.",
    promptFileTooLarge: "File is too large (max {size}).",
    promptFileUploading: "Uploading…",
    promptFileUploadFailed: "Upload failed: {error}",
    rendererOverride: "The page URL selects a renderer. Reload to use your selection.",
    inspectorNoVars: "No matching variables",
    inspectorTargets: "Target {target}",
    inspectorSources: "Source {source}",
    inspectorFilters: "Filters {filters}",
    inspectorState: "State {state}",
    callbackRate: "{rate} FPS",
    drawRate: "{rate} draws/s",
    drawRateHint: "Draws count submitted map frames. An unchanged map can show zero.",
    rtt: "{ms} ms",
    rttUnknown: "-- ms",
    metrics: "{renderer} · {callbacks} · {draws} · Network RTT {rtt}",
    telHeading: "DMRun telemetry",
    telFps: "FPS / submitted frames",
    telDraw: "Last JS draw",
    telHold: "Same-direction hold",
    telDownloadMovement: "Save this F3 session's movement diagnostics",
    telDownloadMovementHint: "Save local JSON with relative timing and movement, applied views, and client camera submissions.",
    telShareMovement: "Send anonymous movement diagnostics to the server",
    telShareMovementUnavailable: "This server cannot receive anonymous diagnostics right now. You can still save them locally.",
    telShareMovementHint: "The first opt-in sends records from the start of this F3 session. Turning it off or closing F3 stops sending. Opting in again only sends new records.",
    telShareMovementStopped: "Upload stopped.",
    telTraceUploadId: "Anonymous log ID",
    telTraceUploadStart: "Recording start (local) {time}",
    telTraceUploadProgress: "Current F3 time {time}",
    telTraceUploadAck: "Latest confirmed event {offset} (ACK received at local time {time})",
    telTraceUploadNoAck: "No server acknowledgement yet",
    telShareMovementRetry: "Sending interrupted. Waiting to retry.",
    telShareMovementFailed: "Diagnostic upload failed. You can still save your local trace.",
    telShareMovementCapacity: "Server diagnostic storage is full. You can still save your local trace.",
    telShareMovementSkipped: "Some batches could not be sent.",
    telTraceStorageFailed: "Browser temporary storage is unavailable. Recording continues in memory.",
    telQuicChannel: "UDP trial channel",
    telQuicPaired: "WebTransport paired",
    telQuicConnecting: "Connecting WebTransport",
    telQuicPrimary: "Using primary WSS",
    telQuicEarly: "Views applied early by the auxiliary channel",
    telQuicDatagrams: "UDP datagrams",
    telQuicDatagramCounts: "{packets} received, {recovered} recovered by parity",
    telTraceMovementDropped: "The recording buffer filled and missed {count} events.",
    telTraceMovementEvicted: "Local recording reached its capacity and lost its earliest {count} events.",
    telTraceDownloadFailed: "The local trace could not be saved.",
    telHoldActive: "Measuring",
    telHoldLast: "Last hold",
    telHoldNetwork: "Longest gap (view / position / corresponding world time)",
    telHoldNetworkValues: "{view} / {position} / {world}",
    telHoldNetworkHint: "Position means a received authoritative movement. Doors, walls, server work or delivery can extend a gap. A missing next movement leaves world time blank.",
    telHoldCamera: "Camera submit (longest stall / pending / coalesced positions)",
    telHoldCameraValues: "{camera} / {pending} / {coalesced}",
    telHoldCameraHint: "Counts client map submissions. The screen presentation time is not available here.",
    telHoldDraws: "Raw callbacks / FPS-cap skips / map submissions",
    telHoldDrawValues: "{callbacks} / {paced} / {submitted}",
    telFrame95: "Frame interval P95 (1 s)",
    msDecimal: "{value} ms",
    telScene: "Scene",
    telSceneValues: "{sprites} sprites · {emitters} emitters · {maptexts} map texts",
    telTraffic: "WS / delta",
    telRequest: "Renderer preference",
    telLocalLighting: "Local lighting cache (experimental)",
    telLocalLightingBytes: "{value} MiB allocated",
    telLocalLightingIdle: "No cache allocated",
    telGpuTime: "Last GPU sample",
    telGpuTimeUnknown: "No timing sample",
    telWebGPU: "WebGPU status",
    retryWebGPU: 'Retry WebGPU',
    wgPending: "Requesting a device",
    wgReady: "Device ready",
    wgInsecure: "Requires HTTPS or localhost",
    wgNoApi: "Browser does not expose WebGPU",
    wgNoAdapter: "Browser returned no adapter",
    wgSoftware: "Browser offered only a software adapter",
    wgSetupFailed: "Device initialization failed",
    wgFirstFrame: "Could not present the first frame",
    wgLost: "Browser reported device loss",
    wgRenderFailed: "Rendering failed",
    telGpu: "GPU (browser report)",
    telGpuUnknown: "Model unavailable",
    telGpuGeneric: "{renderer} (model unavailable)",
    telPixels: "Map → output pixels",
    telTrafficValues: "{kbps} kbps · {saved}% of view rows omitted",
    telTick: "Server tick",
    telTickValues: "{average} / {budget} ms",
    telWorld: "World",
    telWorldValues: "{objs} objects · {tasks}+{spawns} tasks",
    telVm: "VM / bytecode",
    telInterpreter: "Interpreter",
    telVmHit: "{compiled} procs · {hit}% IC hits",
    telVmCalls: "{compiled} procs · {calls} calls",
    inspHeading: "Live inspector",
    inspId: "ID",
    inspType: "Type",
    inspName: "Name",
    inspCoords: "Coordinates",
    inspLoc: "Location",
    inspNull: "Null",
    inspIcon: "Icon",
    inspDirection: "Direction / layer / plane",
    inspAlpha: "Alpha",
    inspContents: "Contents / overlays",
    inspRefs: "Reference count",
    inspAppearance: "Appearance",
    inspUnderlay: "Underlay [{index}]",
    inspOverlay: "Overlay [{index}]",
    inspTicks: "Ticks / time",
    inspTickMs: "Tick duration",
    inspTickValues: "{ms} ms (avg {average} / {budget} ms)",
    inspTasks: "Objects / tasks",
    inspTaskValues: "{objs} / {tasks} running · {spawns} parked",
    inspCaches: "Caches",
    inspCacheValues: "{appearances} appearances · {icons} icons",
    inspVM: "Bytecode VM",
    inspVMValues: "{compiled} compiled / {fallback} fallback",
    inspDisabled: "Disabled",
    inspIC: "Field / call IC",
    inspCalls: "VM calls",
    inspPlane: "Plane {plane}",
    inspSprites: "{count} sprites",
    inspNoPlanes: "No active planes",
    inspBlendDefault: "Default",
    inspBlendIcon: "Icon",
    inspBlendUnderlay: "Underlay",
    inspBlendAdd: "Add",
    inspBlendMultiply: "Multiply",
    inspBlendSubtract: "Subtract",
    inspBlendUnknown: "Blend {blend}",
    theme: "Theme",
    themeDark: "Dark",
    themeLight: "Light",
    themeSystem: "System",
    themeStyle: "Style",
    styleDefault: "Default",
    styleFlat: "Flat",
    centerWindows: "Center windows",
    developerMode: "Developer Mode",
    developerModeHint: "Show performance monitor, live inspector, and renderer metrics",
  },
  'zh-Hant': {
    worldFallback: 'DM 世界',
    authConnecting: '正在連線伺服器…',
    authUnavailable: '無法連線帳號服務，請重試。',
    authRetry: '重試',
    name: '暱稱',
    namePlaceholder: '你的 BYOND 使用者名稱或暱稱',
    nameRequired: '請輸入暱稱',
    nameInvalid: '暱稱至少要包含一個字母或數字',
    language: '語言',
    enter: '進入遊戲',
    hint: '按 Enter 進入 · 成功登入的暱稱會儲存在本機',
    serverAddress: "伺服器位址",
    sendMessage: "送出訊息或指令",
    jumpLatest: "回到最新訊息",
    verbSearch: "搜尋指令",
    verbEmpty: "找不到指令",
    brandDescription: '直接執行原版 DM 原始碼',
    offline: '暫時無法連線伺服器',
    connected: '已連線',
    replay: '回放模式',
    disconnected: '已中斷連線',
    cmdLabel: '命令列',
    cmdPlaceholder: '輸入命令，例如 say 你好 · Enter 傳送',
    fullscreen: '全螢幕',
    bridgeTicket: '此閘道需要服主提供的個人連線連結。',
    bridgeBusy: '該原生身分已連線，請關閉既有工作階段後重新連線。',
    worldDenied: '遊戲伺服器拒絕了這次連線。',
    hubCertificate: '此伺服器需要 BYOND Hub 身分驗證，目前瀏覽器閘道無法完成驗證。',
    accountStorageError: '伺服器暫時無法儲存帳號，請稍後再試',
    nameTaken: '暱稱「{name}」已被另一位玩家使用，請換一個',
    clientUpdate: '用戶端已更新，正在重新連線…',
    rebooting: '伺服器正在重啟，即將開始新一局…',
    replaced: '你已在另一個視窗進入遊戲',
    playHere: '在這裡繼續',
    telemetryTitle: '效能監視器（F3 或 Alt+F3）',
    inspectorTitle: '即時檢視器（F4 或 Shift+F4，Alt+點擊檢視物件）',
    inspPick: '拾取點擊',
    inspTabAtom: '物件',
    inspTabVars: '變數',
    inspTabGraph: '管線與 VM',
    inspHint: '開啟後可在地圖上 Alt+點擊（或啟用「拾取點擊」左鍵點擊）任意可見物件進行檢視。',
    inspVarsFilter: '篩選變數名稱或值…',
    inspNotVisible: '目標不在目前視野內',
    inspForbidden: '伺服器未開放用戶端變數檢視（防作弊預設關閉；管理員請使用遊戲內 Admin VV 或 Studio Live VV）',
    inspNotFound: '目標物件已不存在或已被銷毀',
    inspLoading: '正在查詢伺服器物件…',
    inspClose: '關閉',
    connecting_http: '正在查詢伺服器…',
    connecting_ws: '正在建立 WebSocket 連線…',
    entering_world: '連線已建立，正在進入世界…',
    reconnecting: '連線已中斷，正在重新連線…',
    hub_certificate_failed: 'BYOND Hub 身分驗證失敗。請檢查登入憑證，或向服主索取新的個人連線連結。',
    rejected: '連線被拒絕',
    retryNow: '立即重試',
    backLogin: '返回登入',
    signOut: '登出',
    retryIn: '將在 {seconds} 秒後重試',
    waitingForBoot: '等待新一局啟動…',
    checkingRetry: '正在檢查伺服器…',
    players: '線上人數 {n}',
    unknownPlayers: '線上人數未知',
    httpTime: 'HTTP {ms} ms',
    serverOnline: '伺服器線上',
    admissionWait: '伺服器暫未開放，正在自動更新',
    admissionBooting: '正在準備世界和地圖，暫未開放',
    admissionVerifying: '正在驗證，暫未開放',
    admissionEnding: '本輪即將結束，暫未開放',
    lastFrame: '上次畫面 · 非即時狀態',
    admissionPending: '等待開放',
    admissionAuto: '開放後自動進入遊戲',
    admissionManual: '已取消自動進入，開放後請手動進入。',
    cancel: '取消',
    cancelRetry: '取消自動重試',
    retryPaused: '自動重試已取消',
    notJoined: '未進入遊戲',
    lastCheck: '上次檢查顯示{stage}',
    retryUnavailable: '暫時無法進入，請稍後重試。',
    admissionHint: '可以先填寫暱稱，開放後按 Enter 進入。',
    remembered: '已記住的帳號',
    chooseAccount: '選擇暱稱',
    forgetAccount: '移除',
    forgetAccountTitle: '移除此暱稱與本機儲存的登入憑證',
    quickControls: '快捷操作',
    helpMap: '點擊地圖，讓地圖取得鍵盤焦點。',
    helpChat: '在聊天或命令列輸入內容，按 Enter 傳送。',
    helpMacros: '完整遊戲介面使用遊戲自身的鍵盤巨集。',
    helpKeys: 'F3 顯示效能面板；若被遊戲佔用可用 Alt+F3。Esc 由目前控制項或遊戲處理。',
    map: '地圖',
    mapMacros: '遊戲巨集',
    chat: '聊天',
    stat: '狀態',
    verbs: '指令',
    window: '視窗',
    inputMode: '輸入模式：{mode}',
    sidebarTabs: '側欄分頁',
    sidebarHide: '摺疊側欄',
    sidebarShow: '展開側欄',
    sidebarResize: '調整側欄寬度',
    statResize: '調整狀態區高度',
    playerSettings: '設定',
    audioSettings: '音量',
    displaySettings: '畫面',
    masterVolume: '主音量',
    musicVolume: '音樂',
    sfxVolume: '音效',
    muteAll: '全部靜音',
    backgroundAudio: '背景分頁自動降音/靜音',
    backgroundOff: '保持音量',
    backgroundDuck: '降至 25%',
    backgroundMute: '靜音',
    airAbsorption: '遠處音效低通濾波',
    smoothGain: '音量平滑過渡',
    pixelMovement: '像素級移動過渡',
    cameraSmoothing: '鏡頭切換過渡',
    clickRipples: '點擊回饋漣漪',
    interfaceMotion: '介面過渡動畫',
    performanceHud: '效能懸浮條',
    performanceReadout: '{renderer} · {fps} FPS · 幀間隔 {frame} ms · 繪製 {draw} ms · 延遲 {rtt} ms · ↓ {downlink} KB/s',
    controlsHelp: '操作速查',
    closeControlsHelp: '關閉操作速查',
    diagnosticPreview: "預覽診斷摘要",
    diagnosticPrivacy: "僅在本機產生。包含顯示、連線和音訊狀態，不含帳號、位址或聊天內容。請核對後再複製到意見回饋。",
    diagnosticCopy: "複製診斷摘要",
    diagnosticCancel: "取消",
    diagnosticCopied: "已複製，可自行貼到意見回饋。",
    diagnosticManual: "無法自動複製。請使用系統複製選單或 Ctrl+C（Mac 為 ⌘C）。",
    controlsMove: '移動',
    holdWalk: "按住 Alt 行走，或點擊側欄 Alt 保持，再點一次或離開地圖即鬆開。實際動作由遊戲決定。",
    controlsDrag: '拖放',
    controlsPopup: '物件選單',
    controlsLeftDrag: '按住左鍵拖曳',
    controlsRightClick: '右鍵',
    controlsClient: '用戶端按鍵',
    controlsGame: '此遊戲的按鍵',
    controlsGameOwn: '此遊戲自行處理鍵盤輸入，因此無法在這裡列出按鍵',
    controlsRelease: '放開時',
    volumePercent: '{value}%',
    renderer: '算繪器',
    rendererAuto: '自動',
    rendererWebGPU: 'WebGPU',
    rendererWebGL: 'WebGL2',
    rendererCanvas: 'Canvas',
    rendererUnknown: '等待算繪器',
    activeGpu: '目前顯示卡：{renderer}',
    gpuSoftware: '目前由 CPU 繪製地圖。若操作延遲，可改用自動模式或 Canvas。',
    gpuIntegrated: '目前正在使用內顯進行硬體算繪。Windows 可在「圖形設定」為瀏覽器選擇高效能。',
    applyRenderer: '重載並套用',
    canvasGpuUnavailable: 'GPU 算繪不可用，正在使用 Canvas。',
    canvasSoftwareWebGL: '偵測到軟體 WebGL，自動模式使用 Canvas。可在顯示設定中手動選取 WebGL2。',
    softwareCanvasWarning: '瀏覽器 GPU 硬體加速不可用，已回退至 CPU Canvas 2D 算繪（可能較卡頓）。建議在瀏覽器設定中開啟硬體加速，或使用桌面用戶端以獲得流暢體驗。',
    canvasUnsupportedScene: '目前場景需要 Canvas 支援的算繪效果。',
    canvasRenderError: 'GPU 繪製失敗，已切換至 Canvas。',
    canvasLegacyView: '伺服器傳送了簡化檢視，正在使用 Canvas。',
    canvasFallback: '目前使用 Canvas。GPU 算繪不可用，或目前場景使用了 GPU 尚未支援的效果。',
    scale: '地圖縮放',
    scaleFit: '符合視窗',
    quality: '畫質',
    performanceQuality: '低配效能',
    originalQuality: '原始',
    highQuality: '高',
    ultraQuality: '極致',
    customQuality: '自訂',
    fpsLimit: '影格率上限',
    vsync: '垂直同步',
    uncapped: '無限制',
    resolutionScale: '算繪解析度',
    nativeResolution: '原生像素',
    nativeScale: '100%',
    antiAliasing: '反鋸齒與縮放',
    nearest: '關',
    smaa: 'SMAA 1×',
    sharp: '銳利雙線性',
    xbr: 'xBR-Lite',
    qualityOff: '關',
    lowQuality: '低',
    mediumQuality: '中',
    subtle: '輕微',
    sharpening: 'CAS 銳化',
    reducePlaneFilters: '簡化特效濾鏡',
    smoothLighting: '平滑光照',
    bloom: 'HDR 泛光',
    gi2d: '2D 全域光照',
    giQuality: '全域光照品質',
    giFast: '高效',
    giHigh: '精細',
    reliefSpecular: '表面高光',
    volumetric: '體積輝光',
    tonemap: '電影色調映射',
    hidpiMaptext: '高清浮動文字',
    atmosphere: '暗角與抖動',
    uiScale: '介面縮放',
    sightShade: '視野遮擋陰影',
    preferBinaryView: '二進位視野協定',
    tipMasterVolume: '控制遊戲整體輸出音量，作用於音樂、音效與環境音。',
    tipMusicVolume: '調整背景音樂、大廳配樂與點唱機音軌音量。',
    tipSfxVolume: '調整武器、門禁、警報與世界互動音效音量。',
    tipAmbienceVolume: '調整太空站通風、機械轟鳴與區域背景環境聲音量。',
    tipMuteAll: '一鍵靜音遊戲內所有音訊與視窗聲音。',
    tipBackgroundAudio: '瀏覽器分頁切到背景時自動保持音量、降至 25% 或靜音。',
    tipAirAbsorption: '模擬聲音在空氣中傳播的高頻衰減，讓遠處音效更有距離感。',
    tipSmoothGain: '在音量變化和音訊切換時使用短淡入淡出，避免爆音。',
    tipLanguage: '切換用戶端介面語言，並向伺服器同步偏好語言。',
    tipTheme: '切換深色、淺色或自動跟隨作業系統的介面主題。',
    tipUiScale: '調整登入頁、側邊欄與彈窗控制項的介面縮放比例（90%–140%），不影響地圖原始像素。',
    tipRenderer: '切換後立即生效。自動模式偵測到軟體 WebGL 時會使用 Canvas。',
    tipScale: '控制地圖在視埠內的縮放方式：符合視窗、整數像素倍率、原始像素或拉伸填滿。',
    tipQuality: '一鍵切換畫質預設：低配效能會簡化高開銷濾鏡；原始保持經典像素；高/極致逐步開啟光影與後處理。',
    tipFpsLimit: '限制用戶端最大算繪影格率，或選擇垂直同步以跟隨顯示器更新率。',
    tipResolutionScale: '調整地圖內部算繪解析度倍率：原生像素按 1× 邏輯網格算繪，更高倍率提升後處理精細度。',
    tipAntiAliasing: '選擇像素放大與反鋸齒演算法：關為最近鄰銳利像素，SMAA 反鋸齒，銳利雙線性，或 xBR-Lite 像素超分。',
    tipSharpening: '啟用 AMD FidelityFX CAS 自適應對比度銳化，增強低解析度像素細節邊緣。',
    tipBloom: '對場景高亮光源疊加 HDR 柔和泛光效果。',
    tipTonemap: '使用 ACES 電影級色調映射曲線壓縮高光過曝，讓強光與暗部層次更自然。',
    tipReducePlaneFilters: '略過高開銷的平面模糊、泛光與投影濾鏡，同時保留遊戲功能性遮罩與輪廓描邊，顯著減輕低配裝置負擔。',
    tipSmoothLighting: '對太空站光照圖層啟用平滑插值，減輕燈光格子的生硬邊界。',
    tipGi2d: '啟用 2D 光線追蹤全域光照與軟陰影漫反射，大幅增強室內外光影立體感。',
    tipGiQuality: '調整 2D 全域光照解析度：高效為 1/4 解析度（最長邊 384 像素），精細為 1/2 解析度。',
    tipReliefSpecular: '基於表面法線與光向計算金屬與瓷磚的微表面高光反射。',
    tipVolumetric: '為強光源添加柔和的體積散射輝光。',
    tipHidpiMaptext: '在高 DPI 螢幕上以原生清晰度點陣化地圖浮動文字。',
    tipAtmosphere: '疊加輕微邊緣暗角與色帶抖動，減少暗部灰階斷層。',
    tipSightShade: '啟用基於視線遮擋的戰爭迷霧與柔和陰影；關閉後隱藏用戶端陰影遮罩。',
    tipPreferBinaryView: '使用緊湊的 DMRB v1 二進位協定（?view=bin）傳輸視野資料，降低頻寬與解析開銷；下次連線生效。',
    tipPixelMovement: '對角色和物體在格間移動進行逐影格像素平滑過渡。',
    tipCameraSmoothing: '在視角切換與跟隨移動時啟用平滑相機插值。',
    tipClickRipples: '點擊地圖時顯示輕微的視覺漣漪回饋。',
    tipInterfaceMotion: '啟用側欄彈窗、提示條和設定面板的過渡動畫。',
    tipPerformanceHud: '在地圖左下角顯示即時影格率、繪製耗時、延遲與下行頻寬懸浮條。',
    tipDeveloperMode: '顯示效能監視器（F3）、即時檢視器（F4）按鈕與算繪器除錯資訊。',
    picture: '畫面效果',
    feedbackSettings: '鏡頭與操作回饋',
    scaleInteger: '整數像素',
    scalePixel: '原始像素',
    scaleStretch: '拉伸',
    ambienceVolume: '環境音',
    quickMute: '靜音',
    moreButtons: '更多按鈕',
    quickUnmute: '取消靜音',
    exitFullscreen: '退出全螢幕',
    latencyGood: '延遲良好',
    latencyWarn: '延遲偏高',
    latencyLag: '延遲過高',
    reconnectNow: '立即重連',
    windowClose: '關閉視窗',
    windowMinimize: '最小化視窗',
    windowRestore: '還原視窗：{name}',
    windowRecenter: '將視窗移至中央',
    windowContent: '遊戲視窗',
    windowContentNamed: '遊戲視窗：{name}',
    confirm: '確定',
    promptCancel: '取消',
    promptSearch: '篩選選項',
    promptPrevious: '上一頁',
    promptNext: '下一頁',
    promptNoMatches: '沒有符合項目',
    promptFileMax: '最大大小：{size}',
    promptFileRequired: '請先選擇一個檔案。',
    promptFileTooLarge: '檔案過大（上限 {size}）。',
    promptFileUploading: '正在上傳…',
    promptFileUploadFailed: '上傳失敗：{error}',
    rendererOverride: '目前網址指定了算繪器。重載頁面以使用所選算繪器。',
    inspectorNoVars: '沒有符合的變數',
    inspectorTargets: '目標 {target}',
    inspectorSources: '來源 {source}',
    inspectorFilters: '濾鏡 {filters}',
    inspectorState: '狀態 {state}',
    callbackRate: '{rate} FPS',
    drawRate: '重繪 {rate}/s',
    drawRateHint: '重繪統計提交的新地圖畫面。靜止時重繪可為 0。',
    rtt: '{ms} ms',
    rttUnknown: '-- ms',
    metrics: '{renderer} · {callbacks} · {draws} · 網路往返 {rtt}',
    telHeading: 'DMRun 效能監視器',
    telFps: 'FPS / 畫面提交（幀/秒）',
    telDraw: '最近一次 JS 繪製',
    telHold: '同向長按',
    telDownloadMovement: '儲存本次 F3 移動診斷',
    telDownloadMovementHint: '儲存本機 JSON，包含相對時間與位移、視野套用與用戶端相機提交。',
    telShareMovement: '向伺服器傳送匿名移動診斷',
    telShareMovementUnavailable: '本局伺服器暫不支援匿名回傳，仍可在本機匯出。',
    telShareMovementHint: '首次勾選會傳送本次開啟 F3 以來的記錄。取消勾選或關閉 F3 即停止傳送。',
    telShareMovementStopped: '已停止回傳。',
    telTraceUploadId: '匿名日誌識別碼',
    telTraceUploadStart: '記錄起點（本機）{time}',
    telTraceUploadProgress: '目前 F3 進度 {time}',
    telTraceUploadAck: '最近已確認事件 {offset}（回執於本機 {time}）',
    telTraceUploadNoAck: '尚未收到伺服器回執',
    telShareMovementRetry: '傳送暫時中斷，正在等待重試。',
    telShareMovementFailed: '診斷傳送失敗。仍可儲存本機記錄。',
    telShareMovementCapacity: '伺服器的診斷儲存空間已滿。仍可儲存本機記錄。',
    telShareMovementSkipped: '部分批次未能上傳。',
    telTraceStorageFailed: '瀏覽器暫存不可用，記錄仍保留於記憶體中。',
    telQuicChannel: 'UDP 試驗通道',
    telQuicPaired: 'WebTransport 已配對',
    telQuicConnecting: 'WebTransport 連線中',
    telQuicPrimary: '目前使用主 WSS',
    telQuicEarly: '輔助提前套用的視野',
    telQuicDatagrams: 'UDP 資料報',
    telQuicDatagramCounts: '收到 {packets} 個，校驗恢復 {recovered} 次',
    telTraceMovementDropped: '記錄緩衝區已滿，漏記 {count} 個事件。',
    telTraceMovementEvicted: '本機記錄已達容量上限，最早的 {count} 個事件已遺失。',
    telTraceDownloadFailed: '本機記錄儲存失敗。',
    telHoldActive: '正在統計',
    telHoldLast: '上一次長按',
    telHoldNetwork: '最長間隔（視野 / 位置 / 對應世界時）',
    telHoldNetworkValues: '{view} / {position} / {world}',
    telHoldNetworkHint: '位置依用戶端接收的權威移動計算。門、牆、伺服器負載或到達延遲都可能拉長間隔。',
    telHoldCamera: '相機提交（最長停住 / 等待提交 / 合併位置）',
    telHoldCameraValues: '{camera} / {pending} / {coalesced}',
    telHoldCameraHint: '統計用戶端地圖提交。螢幕實際呈現時間無法由此讀取。',
    telHoldDraws: '原始回呼 / 影格率限制略過 / 相機畫面提交',
    telHoldDrawValues: '{callbacks} / {paced} / {submitted}',
    telFrame95: '幀間隔 P95（近 1 秒）',
    msDecimal: '{value} ms',
    telScene: '場景',
    telSceneValues: '{sprites} 精靈 · {emitters} 發射器 · {maptexts} 地圖文字',
    telTraffic: 'WS / 增量更新',
    telRequest: '算繪器選擇',
    telLocalLighting: '局部光照快取（實驗）',
    telLocalLightingBytes: '已配置 {value} MiB',
    telLocalLightingIdle: '未配置快取',
    telGpuTime: '最近 GPU 樣本',
    telGpuTimeUnknown: '暫無計時樣本',
    telWebGPU: 'WebGPU 狀態',
    retryWebGPU: '重試 WebGPU',
    wgPending: '正在申請裝置',
    wgReady: '裝置已就緒',
    wgInsecure: '需要安全內容（HTTPS 或 localhost）',
    wgNoApi: '瀏覽器未提供 WebGPU 介面',
    wgNoAdapter: '瀏覽器未提供可用配接器',
    wgSoftware: '瀏覽器僅提供軟體配接器',
    wgSetupFailed: '裝置初始化失敗',
    wgFirstFrame: '裝置未能呈現第一影格',
    wgLost: '瀏覽器回報裝置遺失',
    wgRenderFailed: '算繪裝置發生錯誤',
    telGpu: 'GPU（瀏覽器回報）',
    telGpuUnknown: '未提供型號',
    telGpuGeneric: '{renderer}（未提供型號）',
    telPixels: '地圖 → 輸出像素',
    telTrafficValues: '{kbps} kbps · 省略 {saved}% 檢視列',
    telTick: '伺服器 Tick',
    telTickValues: '{average} / {budget} ms',
    telWorld: '世界',
    telWorldValues: '{objs} 物件 · {tasks}+{spawns} 任務',
    telVm: 'VM / 位元組碼',
    telInterpreter: '直譯器',
    telVmHit: '{compiled} 程序 · {hit}% 內聯快取命中',
    telVmCalls: '{compiled} 程序 · {calls} 次呼叫',
    inspHeading: '即時檢視器',
    inspId: '編號',
    inspType: '類型',
    inspName: '名稱',
    inspCoords: '座標',
    inspLoc: '位置',
    inspNull: '空',
    inspIcon: '圖示',
    inspDirection: '方向 / 圖層 / 平面',
    inspAlpha: '不透明度',
    inspContents: '內容 / 疊加層',
    inspRefs: '參照計數',
    inspAppearance: '外觀',
    inspUnderlay: '底層 [{index}]',
    inspOverlay: '疊加層 [{index}]',
    inspTicks: 'Tick / 時間',
    inspTickMs: 'Tick 耗時',
    inspTickValues: '{ms} ms（平均 {average} / {budget} ms）',
    inspTasks: '物件 / 任務',
    inspTaskValues: '{objs} / {tasks} 執行 · {spawns} 等待',
    inspCaches: '快取',
    inspCacheValues: '{appearances} 外觀 · {icons} 圖示',
    inspVM: '位元組碼 VM',
    inspVMValues: '{compiled} 已編譯 / {fallback} 回退',
    inspDisabled: '已停用',
    inspIC: '欄位 / 呼叫內聯快取',
    inspCalls: 'VM 呼叫',
    inspPlane: '平面 {plane}',
    inspSprites: '{count} 精靈',
    inspNoPlanes: '無活動平面',
    inspBlendDefault: '預設',
    inspBlendIcon: '圖示',
    inspBlendUnderlay: '底層',
    inspBlendAdd: '相加',
    inspBlendMultiply: '相乘',
    inspBlendSubtract: '相減',
    inspBlendUnknown: '混合 {blend}',
    theme: '主題',
    themeDark: '深色',
    themeLight: '淺色',
    themeSystem: '跟隨系統',
    themeStyle: '風格',
    styleDefault: '預設',
    styleFlat: '扁平',
    centerWindows: '視窗置中',
    developerMode: '開發者模式',
    developerModeHint: '顯示效能監視器、即時檢視器按鈕與算繪器資訊',
  },
  ja: {
    worldFallback: 'DM ワールド',
    authConnecting: 'サーバーに接続しています…',
    authUnavailable: 'アカウントサービスに接続できません。再試行してください。',
    authRetry: '再試行',
    name: 'ニックネーム',
    namePlaceholder: 'BYOND ユーザー名またはニックネーム',
    nameRequired: 'ニックネームを入力してください',
    nameInvalid: 'ニックネームには英数字を1文字以上含めてください',
    language: '言語',
    enter: 'プレイ',
    hint: 'Enter で開始 · ログイン済みの名前はこの端末に保存されます',
    serverAddress: "サーバーアドレス",
    sendMessage: "メッセージ・コマンド送信",
    jumpLatest: "最新のメッセージへ",
    verbSearch: "動詞を検索",
    verbEmpty: "一致なし",
    brandDescription: '未改変の DM ソースをそのまま実行',
    offline: 'サーバーに接続できません',
    connected: '接続済み',
    replay: 'リプレイ',
    disconnected: '切断されました',
    cmdLabel: 'コマンド欄',
    cmdPlaceholder: 'コマンドを入力（例: say こんにちは）· Enter で送信',
    fullscreen: '全画面',
    bridgeTicket: 'サーバー管理者から提供された個人ゲートウェイリンクを開いてください。',
    bridgeBusy: 'このネイティブ ID は既に接続中です。他のセッションを閉じて再接続してください。',
    worldDenied: 'ゲームサーバーが接続を拒否しました。',
    hubCertificate: 'このサーバーには BYOND Hub 認証が必要です。ブラウザゲートウェイでは完了できません。',
    accountStorageError: 'アカウントを保存できませんでした。しばらくしてから再試行してください。',
    nameTaken: '「{name}」は他のプレイヤーが使用中です。別の名前を選んでください。',
    clientUpdate: 'クライアントが更新されました。再接続しています…',
    rebooting: '次のラウンドに向けてサーバーを再起動しています…',
    replaced: '別のウィンドウからゲームに参加しました',
    playHere: 'ここで続ける',
    telemetryTitle: 'パフォーマンス監視（F3 / Alt+F3）',
    inspectorTitle: 'ライブインスペクター（F4 / Shift+F4、Alt+クリックで検査）',
    inspPick: 'クリック選択',
    inspTabAtom: 'オブジェクト',
    inspTabVars: '変数',
    inspTabGraph: 'パイプライン & VM',
    inspHint: 'マップ上のオブジェクトを Alt+クリック（または「クリック選択」を有効化してクリック）して検査します。',
    inspVarsFilter: '変数名や値で絞り込み…',
    inspNotVisible: '対象は現在視界外です',
    inspForbidden: 'サーバーでクライアント変数検査が無効になっています（不正防止のため既定オフ。管理者はゲーム内 Admin VV または Studio Live VV を使用してください）',
    inspNotFound: '対象オブジェクトは存在しないか削除されました',
    inspLoading: 'サーバーオブジェクトを取得中…',
    inspClose: '閉じる',
    connecting_http: 'サーバーステータスを確認中…',
    connecting_ws: 'WebSocket に接続中…',
    entering_world: '接続完了、ワールドへ入室中…',
    reconnecting: '接続が切れました。再接続中…',
    hub_certificate_failed: 'BYOND Hub 認証に失敗しました。認証情報を確認するか管理者にリンクを依頼してください。',
    rejected: '接続が拒否されました',
    retryNow: '今すぐ再試行',
    backLogin: 'ログインに戻る',
    signOut: 'ログアウト',
    retryIn: '{seconds} 秒後に再試行',
    waitingForBoot: '次のラウンド開始を待機中…',
    checkingRetry: 'サーバーを確認中…',
    players: 'オンライン {n} 人',
    unknownPlayers: 'オンライン人数: —',
    httpTime: 'HTTP {ms} ms',
    serverOnline: 'オンライン',
    admissionWait: '現在は参加できません。自動で再確認します。',
    admissionBooting: 'ワールドとマップを準備中です。参加開始までお待ちください。',
    admissionVerifying: '参加受付の開始前に確認を行っています。',
    admissionEnding: 'このラウンドは終了処理中です。現在は参加できません。',
    lastFrame: '切断前の画面 · 更新停止中',
    admissionPending: '受付開始待ち',
    admissionAuto: '受付開始時に自動で参加する',
    admissionManual: '自動参加はオフです。受付開始後に手動で参加してください。',
    cancel: 'キャンセル',
    cancelRetry: '自動再試行を停止',
    retryPaused: '自動再試行を停止しました',
    notJoined: '未参加',
    lastCheck: '前回の確認結果：{stage}',
    retryUnavailable: 'まだ参加できません。後でもう一度お試しください。',
    admissionHint: '先に名前を入力し、受付開始後に Enter を押してください。',
    remembered: '保存済みアカウント',
    chooseAccount: '名前を選択',
    forgetAccount: '削除',
    forgetAccountTitle: 'この名前と端末に保存されたログイン情報を削除',
    quickControls: 'クイック操作',
    helpMap: 'マップをクリックしてキーボードフォーカスを当てます。',
    helpChat: 'チャットまたはコマンド欄に入力し、Enter で送信します。',
    helpMacros: '完全なゲームスキンではゲーム固有のキーボードマクロを使用します。',
    helpKeys: 'F3 でパフォーマンス表示（競合時は Alt+F3）。Esc は現在のコントロールまたはゲームに渡されます。',
    map: 'マップ',
    mapMacros: 'ゲームマクロ',
    chat: 'チャット',
    stat: 'ステータス',
    verbs: '動詞',
    window: 'ウィンドウ',
    inputMode: '入力モード: {mode}',
    sidebarTabs: 'サイドバーパネル',
    sidebarHide: 'サイドバーを閉じる',
    sidebarShow: 'サイドバーを開く',
    sidebarResize: 'サイドバー幅を調整',
    statResize: 'ステータスパネル高さを調整',
    playerSettings: '設定',
    audioSettings: '音量',
    displaySettings: 'グラフィック',
    masterVolume: 'マスター',
    musicVolume: '音楽',
    sfxVolume: '効果音',
    muteAll: 'すべてミュート',
    backgroundAudio: 'バックグラウンド音量',
    backgroundOff: '音量を維持',
    backgroundDuck: '25% に低減',
    backgroundMute: 'ミュート',
    airAbsorption: '遠距離ローパスフィルタ',
    smoothGain: '音量の滑らかな変化',
    pixelMovement: 'ピクセル補間移動',
    cameraSmoothing: 'カメラ補間',
    clickRipples: 'クリック波紋',
    interfaceMotion: 'UI アニメーション',
    performanceHud: 'パフォーマンス HUD',
    performanceReadout: '{renderer} · {fps} FPS · フレーム {frame} ms · 描画 {draw} ms · 遅延 {rtt} ms · ↓ {downlink} KB/s',
    controlsHelp: '操作リファレンス',
    closeControlsHelp: '操作リファレンスを閉じる',
    diagnosticPreview: "診断概要を確認",
    diagnosticPrivacy: "端末内で表示・接続・音声の状態をまとめます。アカウント、アドレス、チャット内容は含みません。確認してから報告に貼り付けてください。",
    diagnosticCopy: "診断概要をコピー",
    diagnosticCancel: "キャンセル",
    diagnosticCopied: "コピーしました。報告に貼り付けられます。",
    diagnosticManual: "自動コピーができません。端末のコピー操作、Ctrl+C または ⌘C をお使いください。",
    controlsMove: '移動',
    holdWalk: "Alt を押しながら歩きます。サイドバーの Alt は再度クリックするかフォーカスを外すまで押したままになります。動作はゲームによって異なります。",
    controlsDrag: 'ドラッグ＆ドロップ',
    controlsPopup: 'オブジェクトメニュー',
    controlsLeftDrag: '左ドラッグ',
    controlsRightClick: '右クリック',
    controlsClient: 'クライアントのキー',
    controlsGame: 'このゲームのキー',
    controlsGameOwn: 'このゲームはキー入力を独自に処理するため、ここにキーの一覧を表示できません',
    controlsRelease: '離したとき',
    volumePercent: '{value}%',
    renderer: 'レンダラー',
    rendererAuto: '自動',
    rendererWebGPU: 'WebGPU',
    rendererWebGL: 'WebGL2',
    rendererCanvas: 'Canvas',
    rendererUnknown: 'レンダラー待機中',
    activeGpu: '使用中の GPU: {renderer}',
    gpuSoftware: 'CPU でマップを描画しています。操作が遅い場合は自動か Canvas を選んでください。',
    tipRenderer: '変更はすぐに反映されます。自動では WebGL がソフトウェア描画の場合に Canvas を使用します。',
    gpuIntegrated: '内蔵 GPU で描画中です。OS のグラフィック設定で高パフォーマンス GPU を割り当てられます。',
    applyRenderer: '再読み込みして適用',
    canvasGpuUnavailable: 'GPU 描画が利用できないため Canvas を使用しています。',
    canvasSoftwareWebGL: 'ソフトウェア WebGL を検出したため、自動設定で Canvas を使用します。表示設定で WebGL2 を選択できます。',
    softwareCanvasWarning: 'ブラウザの GPU ハードウェアアクセラレーションが利用できないため、CPU Canvas 2D 描画にフォールバックしました（動作が重くなる場合があります）。ブラウザ設定でハードウェアアクセラレーションを有効にするか、デスクトップクライアントをご利用ください。',
    canvasUnsupportedScene: 'このシーンには Canvas 対応エフェクトが必要です。',
    canvasRenderError: 'GPU 描画に失敗したため Canvas に切り替えました。',
    canvasLegacyView: '簡易ビューのため Canvas を使用しています。',
    canvasFallback: 'Canvas を使用中です。GPU 描画が利用できないか未対応エフェクトを含みます。',
    scale: 'マップ拡大',
    scaleFit: '画面に合わせる',
    quality: '画質',
    performanceQuality: 'パフォーマンス',
    originalQuality: 'オリジナル',
    highQuality: '高',
    ultraQuality: 'ウルトラ',
    customQuality: 'カスタム',
    fpsLimit: 'フレームレート上限',
    vsync: 'VSync',
    uncapped: '無制限',
    resolutionScale: '描画解像度',
    nativeResolution: 'ネイティブ',
    nativeScale: '100%',
    antiAliasing: 'アンチエイリアス',
    nearest: 'オフ',
    smaa: 'SMAA 1×',
    sharp: 'シャープバイリニア',
    xbr: 'xBR-Lite',
    qualityOff: 'オフ',
    lowQuality: '低',
    mediumQuality: '中',
    subtle: '控えめ',
    sharpening: 'CAS シャープ',
    reducePlaneFilters: 'マップエフェクト簡略化',
    smoothLighting: 'スムーズライティング',
    bloom: 'HDR ブルーム',
    gi2d: '2D グローバルイルミネーション',
    giQuality: 'GI 品質',
    giFast: '高速',
    giHigh: '高品質',
    reliefSpecular: '表面スペキュラ',
    volumetric: 'ボリューメトリック発光',
    tonemap: 'フィルミックトーンマップ',
    hidpiMaptext: 'HiDPI マップテキスト',
    atmosphere: 'ビネットとディザリング',
    uiScale: 'UI スケール',
    sightShade: '視界フォグ',
    preferBinaryView: 'バイナリ視野プロトコル',
    picture: '映像効果',
    feedbackSettings: 'カメラとフィードバック',
    scaleInteger: '整数倍',
    scalePixel: '等倍ピクセル',
    scaleStretch: '引き伸ばし',
    ambienceVolume: '環境音',
    quickMute: 'ミュート',
    moreButtons: 'その他のボタン',
    quickUnmute: 'ミュート解除',
    exitFullscreen: '全画面終了',
    latencyGood: '遅延良好',
    latencyWarn: '遅延やや高め',
    latencyLag: '高遅延',
    reconnectNow: '今すぐ再接続',
    windowClose: 'ウィンドウを閉じる',
    windowMinimize: '最小化',
    windowRestore: 'ウィンドウを復元: {name}',
    windowRecenter: '中央に配置',
    windowContent: 'ゲームウィンドウ',
    windowContentNamed: 'ゲームウィンドウ: {name}',
    confirm: 'OK',
    promptCancel: 'キャンセル',
    promptSearch: '選択肢を絞り込み',
    promptPrevious: '前へ',
    promptNext: '次へ',
    promptNoMatches: '一致する項目がありません',
    promptFileMax: '最大サイズ：{size}',
    promptFileRequired: '先にファイルを選択してください。',
    promptFileTooLarge: 'ファイルが大きすぎます（上限 {size}）。',
    promptFileUploading: 'アップロード中…',
    promptFileUploadFailed: 'アップロードに失敗しました：{error}',
    rendererOverride: 'URL でレンダラーが指定されています。再読み込みして変更を適用してください。',
    inspectorNoVars: '一致する変数がありません',
    inspectorTargets: 'ターゲット {target}',
    inspectorSources: 'ソース {source}',
    inspectorFilters: 'フィルタ {filters}',
    inspectorState: '状態 {state}',
    callbackRate: '{rate} FPS',
    drawRate: '{rate} 描画/秒',
    drawRateHint: '描画は送信されたマップフレーム数です。静止時は 0 になることがあります。',
    rtt: '{ms} ms',
    rttUnknown: '-- ms',
    metrics: '{renderer} · {callbacks} · {draws} · ネットワーク RTT {rtt}',
    telHeading: 'DMRun テレメトリ',
    telFps: 'FPS / 描画提出（回/秒）',
    telDraw: '直近の JS 描画',
    telHold: '同方向長押し',
    telDownloadMovement: 'F3 移動診断を保存',
    telDownloadMovementHint: '相対時刻・移動・適用ビュー・カメラ送信を含む JSON をローカル保存します。',
    telShareMovement: '匿名移動診断をサーバーへ送信',
    telShareMovementUnavailable: 'このサーバーでは匿名送信を利用できません。ローカル保存は可能です。',
    telShareMovementHint: '初回有効化時に今回の F3 開始からの記録を送信します。オフまたは終了で停止します。',
    telShareMovementStopped: '送信を停止しました。',
    telTraceUploadId: '匿名ログ ID',
    telTraceUploadStart: '記録開始（ローカル）{time}',
    telTraceUploadProgress: '現在の F3 経過 {time}',
    telTraceUploadAck: '確認済みイベント {offset}（受信 {time}）',
    telTraceUploadNoAck: 'サーバー確認待ち',
    telShareMovementRetry: '送信中断。再試行を待機中。',
    telShareMovementFailed: '診断のアップロードに失敗しました。ローカル保存は可能です。',
    telShareMovementCapacity: 'サーバーの診断保存領域が満杯です。ローカル保存は可能です。',
    telShareMovementSkipped: '一部のバッチを送信できませんでした。',
    telTraceStorageFailed: '一時ストレージを利用できないためメモリ上に記録します。',
    telQuicChannel: 'UDP 試験チャネル',
    telQuicPaired: 'WebTransport ペアリング済み',
    telQuicConnecting: 'WebTransport 接続中',
    telQuicPrimary: 'プライマリ WSS を使用中',
    telQuicEarly: '補助チャネルで先行適用されたビュー',
    telQuicDatagrams: 'UDP データグラム',
    telQuicDatagramCounts: '{packets} 受信、パリティ復元 {recovered} 回',
    telTraceMovementDropped: 'バッファ満杯により {count} 件のイベントを欠落しました。',
    telTraceMovementEvicted: 'ローカル容量上限のため古い {count} 件のイベントが破棄されました。',
    telTraceDownloadFailed: 'ローカル記録の保存に失敗しました。',
    telHoldActive: '計測中',
    telHoldLast: '前回の長押し',
    telHoldNetwork: '最大間隔（ビュー / 位置 / ワールド時刻）',
    telHoldNetworkValues: '{view} / {position} / {world}',
    telHoldNetworkHint: '位置は受信したサーバー確定移動から計算されます。障害物や遅延で間隔が伸びることがあります。',
    telHoldCamera: 'カメラ送信（最大停止 / 待機 / 統合位置）',
    telHoldCameraValues: '{camera} / {pending} / {coalesced}',
    telHoldCameraHint: 'クライアント側のマップ送信回数です。画面表示時刻は取得できません。',
    telHoldDraws: 'コールバック / FPS 制限スキップ / マップ送信',
    telHoldDrawValues: '{callbacks} / {paced} / {submitted}',
    telFrame95: 'フレーム間隔 P95 (1 秒)',
    msDecimal: '{value} ms',
    telScene: 'シーン',
    telSceneValues: '{sprites} スプライト · {emitters} エミッタ · {maptexts} マップテキスト',
    telTraffic: 'WS / 差分',
    telRequest: 'レンダラー設定',
    telLocalLighting: 'ローカル照明キャッシュ（実験）',
    telLocalLightingBytes: '{value} MiB 確保済み',
    telLocalLightingIdle: 'キャッシュ未確保',
    telGpuTime: '直近の GPU サンプル',
    telGpuTimeUnknown: '計測サンプルなし',
    telWebGPU: 'WebGPU 状態',
    retryWebGPU: 'WebGPU を再試行',
    wgPending: 'デバイス要求中',
    wgReady: '準備完了',
    wgInsecure: 'HTTPS または localhost が必要です',
    wgNoApi: 'ブラウザが WebGPU に未対応です',
    wgNoAdapter: '利用可能なアダプタがありません',
    wgSoftware: 'ソフトウェアアダプタのみ検出されました',
    wgSetupFailed: 'デバイス初期化に失敗しました',
    wgFirstFrame: '最初のフレームを描画できませんでした',
    wgLost: 'デバイスロストが発生しました',
    wgRenderFailed: '描画エラーが発生しました',
    telGpu: 'GPU（ブラウザ報告）',
    telGpuUnknown: 'モデル不明',
    telGpuGeneric: '{renderer}（モデル不明）',
    telPixels: 'マップ → 出力ピクセル',
    telTrafficValues: '{kbps} kbps · ビュー行 {saved}% 省略',
    telTick: 'サーバー Tick',
    telTickValues: '{average} / {budget} ms',
    telWorld: 'ワールド',
    telWorldValues: '{objs} オブジェクト · {tasks}+{spawns} タスク',
    telVm: 'VM / バイトコード',
    telInterpreter: 'インタプリタ',
    telVmHit: '{compiled} プロシージャ · {hit}% IC ヒット',
    telVmCalls: '{compiled} プロシージャ · {calls} 回呼び出し',
    inspHeading: 'ライブインスペクター',
    inspId: 'ID',
    inspType: '型',
    inspName: '名前',
    inspCoords: '座標',
    inspLoc: '場所',
    inspNull: 'Null',
    inspIcon: 'アイコン',
    inspDirection: '向き / レイヤー / プレーン',
    inspAlpha: '不透明度',
    inspContents: '中身 / オーバーレイ',
    inspRefs: '参照カウント',
    inspAppearance: '外観',
    inspUnderlay: 'アンダーレイ [{index}]',
    inspOverlay: 'オーバーレイ [{index}]',
    inspTicks: 'Tick / 時刻',
    inspTickMs: 'Tick 時間',
    inspTickValues: '{ms} ms（平均 {average} / {budget} ms）',
    inspTasks: 'オブジェクト / タスク',
    inspTaskValues: '{objs} / {tasks} 実行中 · {spawns} 待機中',
    inspCaches: 'キャッシュ',
    inspCacheValues: '{appearances} 外観 · {icons} アイコン',
    inspVM: 'バイトコード VM',
    inspVMValues: '{compiled} コンパイル済 / {fallback} フォールバック',
    inspDisabled: '無効',
    inspIC: 'フィールド / 呼出 IC',
    inspCalls: 'VM 呼び出し',
    inspPlane: 'プレーン {plane}',
    inspSprites: '{count} スプライト',
    inspNoPlanes: 'アクティブなプレーンなし',
    inspBlendDefault: '標準',
    inspBlendIcon: 'アイコン',
    inspBlendUnderlay: 'アンダーレイ',
    inspBlendAdd: '加算',
    inspBlendMultiply: '乗算',
    inspBlendSubtract: '減算',
    inspBlendUnknown: 'ブレンド {blend}',
    theme: 'テーマ',
    themeDark: 'ダーク',
    themeLight: 'ライト',
    themeSystem: 'システム',
    themeStyle: 'スタイル',
    styleDefault: 'デフォルト',
    styleFlat: 'フラット',
    centerWindows: 'ウィンドウを中央に配置',
    developerMode: '開発者モード',
    developerModeHint: 'パフォーマンス監視・ライブインスペクターボタンとレンダラー情報を表示',
  },
  ko: {
    worldFallback: 'DM 월드',
    authConnecting: '서버에 연결 중…',
    authUnavailable: '계정 서비스에 연결할 수 없습니다. 다시 시도하세요.',
    authRetry: '다시 시도',
    name: '닉네임',
    namePlaceholder: 'BYOND 사용자 이름 또는 닉네임',
    nameRequired: '닉네임을 입력하세요',
    nameInvalid: '닉네임에는 문자나 숫자가 하나 이상 포함되어야 합니다',
    language: '언어',
    enter: '플레이',
    hint: 'Enter 로 입장 · 로그인에 성공한 닉네임은 이 기기에 저장됩니다',
    serverAddress: "서버 주소",
    sendMessage: "메시지 또는 명령 보내기",
    jumpLatest: "최신 메시지로",
    verbSearch: "명령 검색",
    verbEmpty: "일치하는 명령 없음",
    brandDescription: '원본 DM 소스를 수정 없이 실행',
    offline: '현재 서버에 연결할 수 없습니다',
    connected: '연결됨',
    replay: '리플레이',
    disconnected: '연결 끊김',
    cmdLabel: '명령어 입력줄',
    cmdPlaceholder: '명령어 입력 (예: say 안녕) · Enter 로 전송',
    fullscreen: '전체 화면',
    bridgeTicket: '서버 관리자가 제공한 개인 게이트웨이 링크를 열어주세요.',
    bridgeBusy: '이 네이티브 계정이 이미 연결되어 있습니다. 기존 세션을 닫고 다시 연결하세요.',
    worldDenied: '게임 서버가 연결을 거부했습니다.',
    hubCertificate: '이 서버는 BYOND Hub 인증이 필요합니다. 브라우저 게이트웨이에서는 완료할 수 없습니다.',
    accountStorageError: '서버가 계정을 저장할 수 없습니다. 나중에 다시 시도하세요.',
    nameTaken: '"{name}" 닉네임은 다른 플레이어가 사용 중입니다. 다른 이름을 선택하세요.',
    clientUpdate: '클라이언트가 업데이트되었습니다. 다시 연결 중…',
    rebooting: '다음 라운드를 위해 서버를 재시작하는 중…',
    replaced: '다른 창에서 게임에 접속했습니다',
    playHere: '여기서 계속하기',
    telemetryTitle: '성능 모니터 (F3 / Alt+F3)',
    inspectorTitle: '실시간 인스펙터 (F4 / Shift+F4, Alt+클릭으로 검사)',
    inspPick: '클릭 선택',
    inspTabAtom: '오브젝트',
    inspTabVars: '변수',
    inspTabGraph: '파이프라인 & VM',
    inspHint: '맵의 오브젝트를 Alt+클릭(또는 "클릭 선택" 활성화 후 클릭)하여 실시간 상태를 확인합니다.',
    inspVarsFilter: '변수 이름 또는 값 필터…',
    inspNotVisible: '대상이 현재 시야에 없습니다',
    inspForbidden: '서버에서 클라이언트 변수 검사가 비활성화되어 있습니다(치트 방지 기본값, 관리자는 인게임 Admin VV 또는 Studio Live VV를 사용하세요)',
    inspNotFound: '대상 오브젝트가 존재하지 않거나 삭제되었습니다',
    inspLoading: '서버 오브젝트 조회 중…',
    inspClose: '닫기',
    connecting_http: '서버 상태 확인 중…',
    connecting_ws: 'WebSocket 연결 중…',
    entering_world: '연결됨. 월드에 입장 중…',
    reconnecting: '연결이 끊어졌습니다. 재연결 중…',
    hub_certificate_failed: 'BYOND Hub 인증에 실패했습니다. 자격 증명을 확인하거나 관리자에게 새 링크를 요청하세요.',
    rejected: '연결 거부됨',
    retryNow: '지금 재시도',
    backLogin: '로그인으로 돌아가기',
    signOut: '로그아웃',
    retryIn: '{seconds}초 후 재시도',
    waitingForBoot: '새 라운드 시작 대기 중…',
    checkingRetry: '서버 확인 중…',
    players: '접속자 {n}명',
    unknownPlayers: '접속자: —',
    httpTime: 'HTTP {ms} ms',
    serverOnline: '서버 온라인',
    admissionWait: '아직 입장할 수 없습니다. 자동으로 다시 확인합니다.',
    admissionBooting: '월드와 지도를 준비 중입니다. 아직 입장할 수 없습니다.',
    admissionVerifying: '입장 시작 전 점검 중입니다.',
    admissionEnding: '이번 라운드가 종료 중입니다. 아직 입장할 수 없습니다.',
    lastFrame: '마지막 화면 · 업데이트 중지',
    admissionPending: '입장 대기 중',
    admissionAuto: '서버가 열리면 자동 입장',
    admissionManual: '자동 입장이 꺼졌습니다. 서버가 열리면 직접 입장하세요.',
    cancel: '취소',
    cancelRetry: '자동 재시도 취소',
    retryPaused: '자동 재시도 취소됨',
    notJoined: '미입장',
    lastCheck: '마지막 확인 결과: {stage}',
    retryUnavailable: '아직 입장할 수 없습니다. 나중에 다시 시도하세요.',
    admissionHint: '이름을 미리 입력하고 입장이 가능해지면 Enter를 누르세요.',
    remembered: '저장된 계정',
    chooseAccount: '닉네임 선택',
    forgetAccount: '제거',
    forgetAccountTitle: '이 닉네임과 기기에 저장된 로그인 토큰을 제거합니다',
    quickControls: '빠른 조작',
    helpMap: '맵을 클릭하여 키보드 포커스를 맞춥니다.',
    helpChat: '채팅이나 명령줄에 입력하고 Enter 를 눌러 전송합니다.',
    helpMacros: '전체 게임 스킨은 게임 자체의 키보드 매크로를 사용합니다.',
    helpKeys: 'F3 으로 성능 패널 표시(충돌 시 Alt+F3). Esc 는 현재 컨트롤 또는 게임에서 처리합니다.',
    map: '맵',
    mapMacros: '게임 매크로',
    chat: '채팅',
    stat: '상태',
    verbs: '명령',
    window: '창',
    inputMode: '입력 모드: {mode}',
    sidebarTabs: '사이드바 탭',
    sidebarHide: '사이드바 접기',
    sidebarShow: '사이드바 펼치기',
    sidebarResize: '사이드바 너비 조절',
    statResize: '상태 패널 높이 조절',
    playerSettings: '설정',
    audioSettings: '오디오',
    displaySettings: '그래픽',
    masterVolume: '마스터',
    musicVolume: '음악',
    sfxVolume: '효과음',
    muteAll: '전체 음소거',
    backgroundAudio: '백그라운드 탭 오디오',
    backgroundOff: '볼륨 유지',
    backgroundDuck: '25%로 낮춤',
    backgroundMute: '음소거',
    airAbsorption: '원거리 사운드 저역 통과',
    smoothGain: '부드러운 볼륨 전환',
    pixelMovement: '픽셀 단위 부드러운 이동',
    cameraSmoothing: '부드러운 카메라 이동',
    clickRipples: '클릭 파동 효과',
    interfaceMotion: '인터페이스 전환 애니메이션',
    performanceHud: '성능 HUD',
    performanceReadout: '{renderer} · {fps} FPS · 프레임 {frame} ms · 그리기 {draw} ms · 지연 {rtt} ms · ↓ {downlink} KB/s',
    controlsHelp: '조작 빠른 안내',
    closeControlsHelp: '조작 안내 닫기',
    diagnosticPreview: "진단 요약 미리 보기",
    diagnosticPrivacy: "기기에서만 생성됩니다. 화면, 연결 및 오디오 상태가 포함되며 계정, 주소, 채팅 내용은 제외됩니다. 확인 후 피드백에 붙여넣으세요.",
    diagnosticCopy: "진단 요약 복사",
    diagnosticCancel: "취소",
    diagnosticCopied: "복사했습니다. 피드백에 붙여넣을 수 있습니다.",
    diagnosticManual: "자동 복사를 사용할 수 없습니다. 복사 메뉴나 Ctrl+C 또는 ⌘C를 사용하세요.",
    controlsMove: '이동',
    holdWalk: "Alt를 누르고 걸으세요. 사이드바의 Alt를 클릭하면 다시 클릭하거나 포커스가 바뀔 때까지 유지됩니다. 동작은 게임에 따라 달라집니다.",
    controlsDrag: '드래그 앤 드롭',
    controlsPopup: '오브젝트 메뉴',
    controlsLeftDrag: '좌클릭 드래그',
    controlsRightClick: '우클릭',
    controlsClient: '클라이언트 키',
    controlsGame: '이 게임의 키',
    controlsGameOwn: '이 게임은 키 입력을 직접 처리하므로 여기에 키 목록을 표시할 수 없습니다',
    controlsRelease: '뗄 때',
    volumePercent: '{value}%',
    renderer: '렌더러',
    rendererAuto: '자동',
    rendererWebGPU: 'WebGPU',
    rendererWebGL: 'WebGL2',
    rendererCanvas: 'Canvas',
    rendererUnknown: '렌더러 대기 중',
    activeGpu: '활성 GPU: {renderer}',
    gpuSoftware: 'CPU로 지도를 그리고 있습니다. 입력이 느리면 자동 모드나 Canvas를 선택하세요.',
    tipRenderer: '변경 사항은 즉시 적용됩니다. 자동 모드는 소프트웨어 WebGL을 감지하면 Canvas를 사용합니다.',
    gpuIntegrated: '내장 그래픽으로 렌더링 중입니다. OS 그래픽 설정에서 고성능 GPU를 선택할 수 있습니다.',
    applyRenderer: '새로고침하여 적용',
    canvasGpuUnavailable: 'GPU 렌더링을 사용할 수 없어 Canvas 를 사용합니다.',
    canvasSoftwareWebGL: '소프트웨어 WebGL이 감지되어 자동 모드가 Canvas를 선택했습니다. 화면 설정에서 WebGL2를 직접 선택할 수 있습니다.',
    softwareCanvasWarning: '브라우저 GPU 하드웨어 가속을 사용할 수 없어 CPU Canvas 2D 렌더링으로 전환되었습니다(성능이 저하될 수 있습니다). 브라우저 설정에서 하드웨어 가속을 켜거나 데스크톱 클라이언트를 사용해 주세요.',
    canvasUnsupportedScene: '이 장면은 Canvas 지원 렌더링 효과가 필요합니다.',
    canvasRenderError: 'GPU 렌더링 실패로 Canvas 로 전환했습니다.',
    canvasLegacyView: '서버가 단순 뷰를 전송하여 Canvas 를 사용합니다.',
    canvasFallback: 'Canvas 가 활성화되었습니다. GPU 를 사용할 수 없거나 미지원 효과가 포함되어 있습니다.',
    scale: '맵 배율',
    scaleFit: '창에 맞춤',
    quality: '화질',
    performanceQuality: '성능 우선',
    originalQuality: '원본',
    highQuality: '높음',
    ultraQuality: '울트라',
    customQuality: '사용자 지정',
    fpsLimit: '프레임 제한',
    vsync: 'VSync',
    uncapped: '무제한',
    resolutionScale: '렌더 해상도',
    nativeResolution: '네이티브',
    nativeScale: '100%',
    antiAliasing: '안티앨리어싱',
    nearest: '꺼짐',
    smaa: 'SMAA 1×',
    sharp: '샤프 바이리니어',
    xbr: 'xBR-Lite',
    qualityOff: '꺼짐',
    lowQuality: '낮음',
    mediumQuality: '중간',
    subtle: '은은함',
    sharpening: 'CAS 선명화',
    reducePlaneFilters: '맵 필터 간소화',
    smoothLighting: '부드러운 조명',
    bloom: 'HDR 블룸',
    gi2d: '2D 전역 조명',
    giQuality: 'GI 품질',
    giFast: '고속',
    giHigh: '고품질',
    reliefSpecular: '표면 반사광',
    volumetric: '볼류메트릭 글로우',
    tonemap: '필름 톤 매핑',
    hidpiMaptext: 'HiDPI 플로팅 텍스트',
    atmosphere: '비네팅 및 디더링',
    uiScale: 'UI 배율',
    sightShade: '시야 안개',
    preferBinaryView: '바이너리 뷰 프로토콜',
    picture: '화면 효과',
    feedbackSettings: '카메라 및 피드백',
    scaleInteger: '정수 배율',
    scalePixel: '픽셀 원본',
    scaleStretch: '늘리기',
    ambienceVolume: '환경음',
    quickMute: '음소거',
    moreButtons: '버튼 더 보기',
    quickUnmute: '음소거 해제',
    exitFullscreen: '전체 화면 종료',
    latencyGood: '지연 양호',
    latencyWarn: '지연 약간 높음',
    latencyLag: '지연 높음',
    reconnectNow: '지금 재연결',
    windowClose: '창 닫기',
    windowMinimize: '창 최소화',
    windowRestore: '창 복원: {name}',
    windowRecenter: '창 가운데 맞춤',
    windowContent: '게임 창',
    windowContentNamed: '게임 창: {name}',
    confirm: '확인',
    promptCancel: '취소',
    promptSearch: '항목 필터링',
    promptPrevious: '이전',
    promptNext: '다음',
    promptNoMatches: '일치하는 항목 없음',
    promptFileMax: '최대 크기: {size}',
    promptFileRequired: '먼저 파일을 선택하세요.',
    promptFileTooLarge: '파일이 너무 큽니다(최대 {size}).',
    promptFileUploading: '업로드 중…',
    promptFileUploadFailed: '업로드 실패: {error}',
    rendererOverride: 'URL 에서 렌더러가 지정되었습니다. 선택한 렌더러를 적용하려면 새로고침하세요.',
    inspectorNoVars: '일치하는 변수가 없습니다',
    inspectorTargets: '대상 {target}',
    inspectorSources: '소스 {source}',
    inspectorFilters: '필터 {filters}',
    inspectorState: '상태 {state}',
    callbackRate: '{rate} FPS',
    drawRate: '그리기 {rate}/초',
    drawRateHint: '제출된 맵 프레임 수입니다. 변화가 없으면 0일 수 있습니다.',
    rtt: '{ms} ms',
    rttUnknown: '-- ms',
    metrics: '{renderer} · {callbacks} · {draws} · 네트워크 RTT {rtt}',
    telHeading: 'DMRun 텔레메트리',
    telFps: 'FPS / 화면 제출 (초당)',
    telDraw: '최근 JS 그리기',
    telHold: '동일 방향 누름 유지',
    telDownloadMovement: 'F3 이동 진단 저장',
    telDownloadMovementHint: '상대 시간, 이동, 뷰 적용 및 카메라 제출이 포함된 로컬 JSON 을 저장합니다.',
    telShareMovement: '서버에 익명 이동 진단 전송',
    telShareMovementUnavailable: '현재 서버는 익명 진단을 지원하지 않습니다. 로컬 저장은 가능합니다.',
    telShareMovementHint: '처음 켜면 이번 F3 세션 시작부터의 기록을 전송합니다. 끄거나 닫으면 중지됩니다.',
    telShareMovementStopped: '업로드가 중지되었습니다.',
    telTraceUploadId: '익명 로그 ID',
    telTraceUploadStart: '기록 시작 (로컬) {time}',
    telTraceUploadProgress: '현재 F3 경과 {time}',
    telTraceUploadAck: '최근 확인 이벤트 {offset} (수신 {time})',
    telTraceUploadNoAck: '서버 확인 대기 중',
    telShareMovementRetry: '전송이 일시 중단되었습니다. 재시도 대기 중.',
    telShareMovementFailed: '진단 업로드에 실패했습니다. 로컬 저장은 가능합니다.',
    telShareMovementCapacity: '서버 진단 저장소가 가득 찼습니다. 로컬 저장은 가능합니다.',
    telShareMovementSkipped: '일부 배치를 전송하지 못했습니다.',
    telTraceStorageFailed: '브라우저 임시 저장소를 사용할 수 없어 메모리에 기록합니다.',
    telQuicChannel: 'UDP 시험 채널',
    telQuicPaired: 'WebTransport 연결됨',
    telQuicConnecting: 'WebTransport 연결 중',
    telQuicPrimary: '기본 WSS 사용 중',
    telQuicEarly: '보조 채널로 먼저 적용된 뷰',
    telQuicDatagrams: 'UDP 데이터그램',
    telQuicDatagramCounts: '{packets} 수신, 패리티 복구 {recovered}회',
    telTraceMovementDropped: '버퍼가 가득 차 {count}개 이벤트를 놓쳤습니다.',
    telTraceMovementEvicted: '로컬 용량 한도로 초기 {count}개 이벤트가 삭제되었습니다.',
    telTraceDownloadFailed: '로컬 기록을 저장하지 못했습니다.',
    telHoldActive: '측정 중',
    telHoldLast: '마지막 누름 유지',
    telHoldNetwork: '최장 간격 (뷰 / 위치 / 월드 시간)',
    telHoldNetworkValues: '{view} / {position} / {world}',
    telHoldNetworkHint: '위치는 수신된 서버 확정 이동 기준입니다. 문, 벽, 서버 지연 등으로 길어질 수 있습니다.',
    telHoldCamera: '카메라 제출 (최장 정지 / 대기 / 병합 위치)',
    telHoldCameraValues: '{camera} / {pending} / {coalesced}',
    telHoldCameraHint: '클라이언트 맵 제출 횟수입니다. 실제 화면 표시 시각은 읽을 수 없습니다.',
    telHoldDraws: '원시 콜백 / FPS 제한 건너뜀 / 맵 제출',
    telHoldDrawValues: '{callbacks} / {paced} / {submitted}',
    telFrame95: '프레임 간격 P95 (1초)',
    msDecimal: '{value} ms',
    telScene: '장면',
    telSceneValues: '{sprites} 스프라이트 · {emitters} 이미터 · {maptexts} 맵 텍스트',
    telTraffic: 'WS / 델타',
    telRequest: '렌더러 선택',
    telLocalLighting: '로컬 조명 캐시 (실험)',
    telLocalLightingBytes: '{value} MiB 할당됨',
    telLocalLightingIdle: '할당된 캐시 없음',
    telGpuTime: '최근 GPU 샘플',
    telGpuTimeUnknown: '타이밍 샘플 없음',
    telWebGPU: 'WebGPU 상태',
    retryWebGPU: 'WebGPU 재시도',
    wgPending: '장치 요청 중',
    wgReady: '장치 준비됨',
    wgInsecure: 'HTTPS 또는 localhost 필요',
    wgNoApi: '브라우저가 WebGPU 를 지원하지 않습니다',
    wgNoAdapter: '사용 가능한 어댑터가 없습니다',
    wgSoftware: '소프트웨어 어댑터만 감지되었습니다',
    wgSetupFailed: '장치 초기화 실패',
    wgFirstFrame: '첫 프레임을 표시하지 못했습니다',
    wgLost: '장치 손실이 보고되었습니다',
    wgRenderFailed: '렌더링 실패',
    telGpu: 'GPU (브라우저 보고)',
    telGpuUnknown: '모델 정보 없음',
    telGpuGeneric: '{renderer} (모델 정보 없음)',
    telPixels: '맵 → 출력 픽셀',
    telTrafficValues: '{kbps} kbps · 뷰 행 {saved}% 생략',
    telTick: '서버 Tick',
    telTickValues: '{average} / {budget} ms',
    telWorld: '월드',
    telWorldValues: '{objs} 오브젝트 · {tasks}+{spawns} 태스크',
    telVm: 'VM / 바이트코드',
    telInterpreter: '인터프리터',
    telVmHit: '{compiled} 프로시저 · {hit}% IC 적중',
    telVmCalls: '{compiled} 프로시저 · {calls}회 호출',
    inspHeading: '실시간 인스펙터',
    inspId: 'ID',
    inspType: '유형',
    inspName: '이름',
    inspCoords: '좌표',
    inspLoc: '위치',
    inspNull: 'Null',
    inspIcon: '아이콘',
    inspDirection: '방향 / 레이어 / 플레인',
    inspAlpha: '불투명도',
    inspContents: '내용 / 오버레이',
    inspRefs: '참조 수',
    inspAppearance: '외형',
    inspUnderlay: '언더레이 [{index}]',
    inspOverlay: '오버레이 [{index}]',
    inspTicks: 'Tick / 시간',
    inspTickMs: 'Tick 시간',
    inspTickValues: '{ms} ms (평균 {average} / {budget} ms)',
    inspTasks: '오브젝트 / 태스크',
    inspTaskValues: '{objs} / {tasks} 실행 중 · {spawns} 대기',
    inspCaches: '캐시',
    inspCacheValues: '{appearances} 외형 · {icons} 아이콘',
    inspVM: '바이트코드 VM',
    inspVMValues: '{compiled} 컴파일됨 / {fallback} 폴백',
    inspDisabled: '비활성화됨',
    inspIC: '필드 / 호출 IC',
    inspCalls: 'VM 호출',
    inspPlane: '플레인 {plane}',
    inspSprites: '{count} 스프라이트',
    inspNoPlanes: '활성 플레인 없음',
    inspBlendDefault: '기본',
    inspBlendIcon: '아이콘',
    inspBlendUnderlay: '언더레이',
    inspBlendAdd: '더하기',
    inspBlendMultiply: '곱하기',
    inspBlendSubtract: '빼기',
    inspBlendUnknown: '블렌드 {blend}',
    theme: '테마',
    themeDark: '다크',
    themeLight: '라이트',
    themeSystem: '시스템',
    themeStyle: '스타일',
    styleDefault: '기본',
    styleFlat: '플랫',
    centerWindows: '창 가운데 정렬',
    developerMode: '개발자 모드',
    developerModeHint: '성능 모니터, 실시간 인스펙터 버튼 및 렌더러 정보 표시',
  },
  ru: {
    worldFallback: 'Мир DM',
    authConnecting: 'Подключение к серверу…',
    authUnavailable: 'Служба учётных записей недоступна. Повторите попытку.',
    authRetry: 'Повторить',
    name: 'Имя',
    namePlaceholder: 'Ваш BYOND ключ или псевдоним',
    nameRequired: 'Введите имя',
    nameInvalid: 'Имя должно содержать хотя бы одну букву или цифру',
    language: 'Язык',
    enter: 'Играть',
    hint: 'Нажмите Enter для входа · успешные имена сохраняются на устройстве',
    serverAddress: "Адрес сервера",
    sendMessage: "Отправить сообщение или команду",
    jumpLatest: "К последнему сообщению",
    verbSearch: "Найти команду",
    verbEmpty: "Нет совпадений",
    brandDescription: 'Запуск исходного кода DM без изменений',
    offline: 'Сервер сейчас недоступен',
    connected: 'Подключено',
    replay: 'Повтор',
    disconnected: 'Отключено',
    cmdLabel: 'Командная строка',
    cmdPlaceholder: 'Введите команду, например say привет · Enter для отправки',
    fullscreen: 'Полный экран',
    bridgeTicket: 'Откройте персональную ссылку шлюза, выданную администратором сервера.',
    bridgeBusy: 'Эта учётная запись уже подключена. Закройте другую сессию и повторите вход.',
    worldDenied: 'Игровой сервер отклонил подключение.',
    hubCertificate: 'Сервер требует аутентификацию BYOND Hub. Браузерный шлюз не может её выполнить.',
    accountStorageError: 'Не удалось сохранить учётную запись на сервере. Попробуйте позже.',
    nameTaken: 'Имя «{name}» занято другим игроком. Выберите другое.',
    clientUpdate: 'Клиент обновлён. Переподключение…',
    rebooting: 'Сервер перезагружается для нового раунда…',
    replaced: 'Вы вошли в игру из другого окна',
    playHere: 'Играть здесь',
    telemetryTitle: 'Телеметрия производительности (F3 / Alt+F3)',
    inspectorTitle: 'Инспектор объектов (F4 / Shift+F4, Alt+клик по объекту)',
    inspPick: 'Выбор кликом',
    inspTabAtom: 'Объект',
    inspTabVars: 'Переменные',
    inspTabGraph: 'Конвейер и VM',
    inspHint: 'Alt+клик по видимому объекту на карте (или включите «Выбор кликом») для просмотра состояния.',
    inspVarsFilter: 'Фильтр переменных по имени или значению…',
    inspNotVisible: 'Объект сейчас вне поля зрения',
    inspForbidden: 'Инспектор переменных отключён сервером (защита от читов по умолчанию; администраторам доступен игровой Admin VV или Studio Live VV)',
    inspNotFound: 'Объект больше не существует или был удалён',
    inspLoading: 'Запрос объекта с сервера…',
    inspClose: 'Закрыть',
    connecting_http: 'Проверка статуса сервера…',
    connecting_ws: 'Подключение WebSocket…',
    entering_world: 'Соединение установлено. Вход в мир…',
    reconnecting: 'Соединение потеряно. Переподключение…',
    hub_certificate_failed: 'Ошибка аутентификации BYOND Hub. Проверьте данные или запросите новую ссылку.',
    rejected: 'Подключение отклонено',
    retryNow: 'Повторить сейчас',
    backLogin: 'Назад ко входу',
    signOut: 'Выйти',
    retryIn: 'Повтор через {seconds} с',
    waitingForBoot: 'Ожидание запуска нового раунда…',
    checkingRetry: 'Проверка сервера…',
    players: 'Игроков: {n}',
    unknownPlayers: 'Игроков: —',
    httpTime: 'HTTP {ms} мс',
    serverOnline: 'Сервер в сети',
    admissionWait: 'Вход пока закрыт. Статус обновляется автоматически.',
    admissionBooting: 'Идёт подготовка мира и карты. Вход пока закрыт.',
    admissionVerifying: 'Идёт проверка перед открытием входа.',
    admissionEnding: 'Раунд завершается. Вход пока закрыт.',
    lastFrame: 'Последний кадр · Нет обновлений',
    admissionPending: 'Ожидание входа',
    admissionAuto: 'Войти автоматически при открытии сервера',
    admissionManual: 'Автовход отключён. Когда сервер откроется, войдите вручную.',
    cancel: 'Отмена',
    cancelRetry: 'Отменить автоповтор',
    retryPaused: 'Автоповтор отменён',
    notJoined: 'Вход не выполнен',
    lastCheck: 'Последняя проверка — {stage}',
    retryUnavailable: 'Войти пока нельзя. Повторите попытку позже.',
    admissionHint: 'Введите имя и нажмите Enter, когда вход откроется.',
    remembered: 'Сохранённые аккаунты',
    chooseAccount: 'Выберите имя',
    forgetAccount: 'Удалить',
    forgetAccountTitle: 'Удалить имя и сохранённый токен входа с этого устройства',
    quickControls: 'Быстрые команды',
    helpMap: 'Нажмите на карту, чтобы передать ей фокус клавиатуры.',
    helpChat: 'Пишите в чат или командную строку и нажимайте Enter для отправки.',
    helpMacros: 'Полные скины используют собственные макросы клавиатуры игры.',
    helpKeys: 'F3 открывает телеметрию (или Alt+F3 при конфликте). Esc обрабатывается активным элементом или игрой.',
    map: 'Карта',
    mapMacros: 'Макросы игры',
    chat: 'Чат',
    stat: 'Статус',
    verbs: 'Команды',
    window: 'Окно',
    inputMode: 'Режим ввода: {mode}',
    sidebarTabs: 'Вкладки панели',
    sidebarHide: 'Свернуть панель',
    sidebarShow: 'Развернуть панель',
    sidebarResize: 'Изменить ширину панели',
    statResize: 'Изменить высоту панели статуса',
    playerSettings: 'Настройки',
    audioSettings: 'Звук',
    displaySettings: 'Графика',
    masterVolume: 'Общая',
    musicVolume: 'Музыка',
    sfxVolume: 'Эффекты',
    muteAll: 'Отключить звук',
    backgroundAudio: 'Звук в фоновой вкладке',
    backgroundOff: 'Оставить громкость',
    backgroundDuck: 'Снизить до 25%',
    backgroundMute: 'Без звука',
    airAbsorption: 'Фильтр дальних звуков',
    smoothGain: 'Плавная громкость',
    pixelMovement: 'Плавное пиксельное движение',
    cameraSmoothing: 'Плавная камера',
    clickRipples: 'Волны при клике',
    interfaceMotion: 'Анимации интерфейса',
    performanceHud: 'Панель производительности',
    performanceReadout: '{renderer} · {fps} FPS · Кадр {frame} мс · Отрисовка {draw} мс · RTT {rtt} мс · ↓ {downlink} КБ/с',
    controlsHelp: 'Справка по управлению',
    closeControlsHelp: 'Закрыть справку по управлению',
    diagnosticPreview: "Просмотреть сводку диагностики",
    diagnosticPrivacy: "Сводка создаётся на устройстве и содержит данные об экране, подключении и звуке. Аккаунт, адрес и переписка исключены. Проверьте её перед копированием.",
    diagnosticCopy: "Скопировать сводку",
    diagnosticCancel: "Отмена",
    diagnosticCopied: "Скопировано. Можно вставить в отзыв.",
    diagnosticManual: "Автокопирование недоступно. Используйте меню копирования, Ctrl+C или ⌘C.",
    controlsMove: 'Движение',
    holdWalk: "Удерживайте Alt для ходьбы. Кнопка Alt в боковой панели удерживает клавишу до повторного нажатия или потери фокуса. Действие зависит от игры.",
    controlsDrag: 'Перетащить',
    controlsPopup: 'Меню объекта',
    controlsLeftDrag: 'Удерживайте ЛКМ и тяните',
    controlsRightClick: 'ПКМ',
    controlsClient: 'Клавиши клиента',
    controlsGame: 'Клавиши этой игры',
    controlsGameOwn: 'Игра сама обрабатывает нажатия клавиш, поэтому показать их список здесь нельзя',
    controlsRelease: 'при отпускании',
    volumePercent: '{value}%',
    renderer: 'Рендерер',
    rendererAuto: 'Авто',
    rendererWebGPU: 'WebGPU',
    rendererWebGL: 'WebGL2',
    rendererCanvas: 'Canvas',
    rendererUnknown: 'Ожидание рендерера',
    activeGpu: 'Активный GPU: {renderer}',
    gpuSoftware: 'Карта рисуется на ЦП. Если управление запаздывает, выберите автоматический режим или Canvas.',
    tipRenderer: 'Настройка применяется сразу. При программном WebGL автоматический режим использует Canvas.',
    gpuIntegrated: 'Используется встроенная графика. В настройках графики ОС можно выбрать дискретный GPU.',
    applyRenderer: 'Перезагрузить и применить',
    canvasGpuUnavailable: 'GPU-рендеринг недоступен. Используется Canvas.',
    canvasSoftwareWebGL: 'WebGL работает программно. В автоматическом режиме выбран Canvas. WebGL2 можно выбрать в настройках экрана.',
    softwareCanvasWarning: 'Аппаратное ускорение GPU в браузере недоступно; используется CPU Canvas 2D (возможны тормоза). Включите аппаратное ускорение в настройках браузера или используйте десктопный клиент.',
    canvasUnsupportedScene: 'Сцена требует эффектов, доступных в Canvas.',
    canvasRenderError: 'Сбой GPU-рендеринга. Переключено на Canvas.',
    canvasLegacyView: 'Сервер прислал упрощённый вид. Используется Canvas.',
    canvasFallback: 'Активен Canvas: GPU недоступен или сцена использует неподдерживаемый эффект.',
    scale: 'Масштаб карты',
    scaleFit: 'По окну',
    quality: 'Качество',
    performanceQuality: 'Производительность',
    originalQuality: 'Оригинал',
    highQuality: 'Высокое',
    ultraQuality: 'Ультра',
    customQuality: 'Своё',
    fpsLimit: 'Лимит FPS',
    vsync: 'VSync',
    uncapped: 'Без лимита',
    resolutionScale: 'Разрешение рендера',
    nativeResolution: 'Нативное',
    nativeScale: '100%',
    antiAliasing: 'Сглаживание',
    nearest: 'Выкл',
    smaa: 'SMAA 1×',
    sharp: 'Sharp-bilinear',
    xbr: 'xBR-Lite',
    qualityOff: 'Выкл',
    lowQuality: 'Низкое',
    mediumQuality: 'Среднее',
    subtle: 'Лёгкое',
    sharpening: 'Резкость CAS',
    reducePlaneFilters: 'Упростить фильтры карты',
    smoothLighting: 'Плавное освещение',
    bloom: 'HDR-свечение',
    gi2d: '2D глобальное освещение',
    giQuality: 'Качество GI',
    giFast: 'Быстрое',
    giHigh: 'Высокое',
    reliefSpecular: 'Блики поверхности',
    volumetric: 'Объёмное свечение',
    tonemap: 'Кино-тонмаппинг',
    hidpiMaptext: 'Чёткий текст HiDPI',
    atmosphere: 'Виньетка и дизеринг',
    uiScale: 'Масштаб интерфейса',
    sightShade: 'Туман войны',
    preferBinaryView: 'Бинарный протокол вида',
    picture: 'Эффекты изображения',
    feedbackSettings: 'Камера и отклик',
    scaleInteger: 'Целое',
    scalePixel: 'Пиксель-в-пиксель',
    scaleStretch: 'Растянуть',
    ambienceVolume: 'Окружение',
    quickMute: 'Без звука',
    moreButtons: 'Другие кнопки',
    quickUnmute: 'Включить звук',
    exitFullscreen: 'Выйти из полного экрана',
    latencyGood: 'Хороший пинг',
    latencyWarn: 'Повышенный пинг',
    latencyLag: 'Высокий пинг',
    reconnectNow: 'Переподключиться',
    windowClose: 'Закрыть окно',
    windowMinimize: 'Свернуть окно',
    windowRestore: 'Восстановить окно: {name}',
    windowRecenter: 'По центру',
    windowContent: 'Окно игры',
    windowContentNamed: 'Окно игры: {name}',
    confirm: 'ОК',
    promptCancel: 'Отмена',
    promptSearch: 'Фильтр вариантов',
    promptPrevious: 'Назад',
    promptNext: 'Далее',
    promptNoMatches: 'Нет совпадений',
    promptFileMax: 'Макс. размер: {size}',
    promptFileRequired: 'Сначала выберите файл.',
    promptFileTooLarge: 'Файл слишком велик (макс. {size}).',
    promptFileUploading: 'Загрузка…',
    promptFileUploadFailed: 'Ошибка загрузки: {error}',
    rendererOverride: 'Рендерер задан в URL. Перезагрузите страницу, чтобы применить выбор.',
    inspectorNoVars: 'Нет подходящих переменных',
    inspectorTargets: 'Цель {target}',
    inspectorSources: 'Источник {source}',
    inspectorFilters: 'Фильтры {filters}',
    inspectorState: 'Состояние {state}',
    callbackRate: '{rate} FPS',
    drawRate: '{rate} отрисовок/с',
    drawRateHint: 'Количество отправленных кадров карты. В покое может быть 0.',
    rtt: '{ms} мс',
    rttUnknown: '-- мс',
    metrics: '{renderer} · {callbacks} · {draws} · RTT {rtt}',
    telHeading: 'Телеметрия DMRun',
    telFps: 'FPS / отрисовки (в сек)',
    telDraw: 'Последняя отрисовка JS',
    telHold: 'Удержание направления',
    telDownloadMovement: 'Сохранить диагностику движения F3',
    telDownloadMovementHint: 'Сохранить локальный JSON с таймингами, движением, видами и кадрами камеры.',
    telShareMovement: 'Отправлять анонимную диагностику движения на сервер',
    telShareMovementUnavailable: 'Сервер сейчас не принимает анонимную диагностику. Локальное сохранение доступно.',
    telShareMovementHint: 'При первом включении отправляются записи с начала сессии F3. Выключение останавливает отправку.',
    telShareMovementStopped: 'Отправка остановлена.',
    telTraceUploadId: 'ID анонимного лога',
    telTraceUploadStart: 'Начало записи (лок.) {time}',
    telTraceUploadProgress: 'Текущее время F3 {time}',
    telTraceUploadAck: 'Подтверждено событие {offset} (в {time})',
    telTraceUploadNoAck: 'Подтверждение сервера ещё не получено',
    telShareMovementRetry: 'Отправка прервана. Ожидание повтора.',
    telShareMovementFailed: 'Сбой отправки диагностики. Локальный файл всё ещё можно сохранить.',
    telShareMovementCapacity: 'Хранилище диагностики на сервере заполнено. Локальный файл можно сохранить.',
    telShareMovementSkipped: 'Часть пакетов не удалось отправить.',
    telTraceStorageFailed: 'Временное хранилище браузера недоступно; запись идёт в память.',
    telQuicChannel: 'Пробный канал UDP',
    telQuicPaired: 'WebTransport сопряжён',
    telQuicConnecting: 'Подключение WebTransport',
    telQuicPrimary: 'Используется основной WSS',
    telQuicEarly: 'Виды, применённые досрочно по доп. каналу',
    telQuicDatagrams: 'Датаграммы UDP',
    telQuicDatagramCounts: 'получено {packets}, восстановлено {recovered}',
    telTraceMovementDropped: 'Буфер заполнен, пропущено событий: {count}.',
    telTraceMovementEvicted: 'Достигнут лимит буфера, удалено ранних событий: {count}.',
    telTraceDownloadFailed: 'Не удалось сохранить локальную запись.',
    telHoldActive: 'Измерение',
    telHoldLast: 'Последнее удержание',
    telHoldNetwork: 'Макс. интервал (вид / позиция / время мира)',
    telHoldNetworkValues: '{view} / {position} / {world}',
    telHoldNetworkHint: 'Позиция считается по подтверждённым шагам от сервера. Двери, стены и задержки увеличивают интервал.',
    telHoldCamera: 'Камера (макс. пауза / ожидание / объединённые)',
    telHoldCameraValues: '{camera} / {pending} / {coalesced}',
    telHoldCameraHint: 'Считает отправки карты клиентом. Фактическое время вывода на экран здесь недоступно.',
    telHoldDraws: 'Коллбэки / пропуски лимита FPS / отправки карты',
    telHoldDrawValues: '{callbacks} / {paced} / {submitted}',
    telFrame95: 'Интервал кадров P95 (1 с)',
    msDecimal: '{value} мс',
    telScene: 'Сцена',
    telSceneValues: '{sprites} спрайтов · {emitters} эмиттеров · {maptexts} текстов',
    telTraffic: 'WS / дельта',
    telRequest: 'Выбранный рендерер',
    telLocalLighting: 'Кэш локального света (эксп.)',
    telLocalLightingBytes: 'Выделено {value} МиБ',
    telLocalLightingIdle: 'Кэш не выделен',
    telGpuTime: 'Последний замер GPU',
    telGpuTimeUnknown: 'Нет замеров',
    telWebGPU: 'Статус WebGPU',
    retryWebGPU: 'Повторить WebGPU',
    wgPending: 'Запрос устройства',
    wgReady: 'Устройство готово',
    wgInsecure: 'Требуется HTTPS или localhost',
    wgNoApi: 'Браузер не поддерживает WebGPU',
    wgNoAdapter: 'Нет доступного адаптера',
    wgSoftware: 'Доступен только программный адаптер',
    wgSetupFailed: 'Ошибка инициализации устройства',
    wgFirstFrame: 'Не удалось вывести первый кадр',
    wgLost: 'Устройство потеряно',
    wgRenderFailed: 'Ошибка рендеринга',
    telGpu: 'GPU (данные браузера)',
    telGpuUnknown: 'Модель неизвестна',
    telGpuGeneric: '{renderer} (модель неизвестна)',
    telPixels: 'Карта → пиксели вывода',
    telTrafficValues: '{kbps} кбит/с · пропущено {saved}% строк',
    telTick: 'Тик сервера',
    telTickValues: '{average} / {budget} мс',
    telWorld: 'Мир',
    telWorldValues: '{objs} объектов · {tasks}+{spawns} задач',
    telVm: 'VM / байткод',
    telInterpreter: 'Интерпретатор',
    telVmHit: '{compiled} процедур · {hit}% попаданий IC',
    telVmCalls: '{compiled} процедур · {calls} вызовов',
    inspHeading: 'Живой инспектор',
    inspId: 'ID',
    inspType: 'Тип',
    inspName: 'Имя',
    inspCoords: 'Координаты',
    inspLoc: 'Локация',
    inspNull: 'Null',
    inspIcon: 'Иконка',
    inspDirection: 'Направление / слой / плоскость',
    inspAlpha: 'Прозрачность',
    inspContents: 'Содержимое / наложения',
    inspRefs: 'Счётчик ссылок',
    inspAppearance: 'Внешний вид',
    inspUnderlay: 'Подложка [{index}]',
    inspOverlay: 'Наложение [{index}]',
    inspTicks: 'Тики / время',
    inspTickMs: 'Время тика',
    inspTickValues: '{ms} мс (ср. {average} / {budget} мс)',
    inspTasks: 'Объекты / задачи',
    inspTaskValues: '{objs} / {tasks} активны · {spawns} ждут',
    inspCaches: 'Кэши',
    inspCacheValues: '{appearances} видов · {icons} иконок',
    inspVM: 'Байткод VM',
    inspVMValues: '{compiled} скомпилировано / {fallback} откат',
    inspDisabled: 'Отключено',
    inspIC: 'Поле / вызов IC',
    inspCalls: 'Вызовы VM',
    inspPlane: 'Плоскость {plane}',
    inspSprites: '{count} спрайтов',
    inspNoPlanes: 'Нет активных плоскостей',
    inspBlendDefault: 'По умолчанию',
    inspBlendIcon: 'Иконка',
    inspBlendUnderlay: 'Подложка',
    inspBlendAdd: 'Сложение',
    inspBlendMultiply: 'Умножение',
    inspBlendSubtract: 'Вычитание',
    inspBlendUnknown: 'Смешивание {blend}',
    theme: 'Тема',
    themeDark: 'Тёмная',
    themeLight: 'Светлая',
    themeSystem: 'Системная',
    themeStyle: 'Стиль',
    styleDefault: 'Обычный',
    styleFlat: 'Плоский',
    centerWindows: 'Центрировать окна',
    developerMode: 'Режим разработчика',
    developerModeHint: 'Показывать кнопки телеметрии, инспектора и сведения о рендерере',
  },
  es: {
    worldFallback: 'Mundo DM',
    authConnecting: 'Conectando con el servidor…',
    authUnavailable: 'Servicio de cuentas no disponible. Inténtalo de nuevo.',
    authRetry: 'Reintentar',
    name: 'Nombre',
    namePlaceholder: 'Tu clave de BYOND o apodo',
    nameRequired: 'Introduce un nombre',
    nameInvalid: 'El nombre debe incluir al menos una letra o número',
    language: 'Idioma',
    enter: 'Jugar',
    hint: 'Pulsa Enter para entrar · los nombres iniciados se guardan en este dispositivo',
    serverAddress: "Dirección del servidor",
    sendMessage: "Enviar mensaje o comando",
    jumpLatest: "Ir al último mensaje",
    verbSearch: "Buscar acciones",
    verbEmpty: "Sin resultados",
    brandDescription: 'Ejecuta código fuente DM sin modificar',
    offline: 'El servidor no está disponible ahora mismo',
    connected: 'Conectado',
    replay: 'Repetición',
    disconnected: 'Desconectado',
    cmdLabel: 'Barra de comandos',
    cmdPlaceholder: 'Escribe un comando, p. ej. say hola · Enter para enviar',
    fullscreen: 'Pantalla completa',
    bridgeTicket: 'Abre el enlace personal de pasarela proporcionado por el operador del servidor.',
    bridgeBusy: 'Esta identidad nativa ya está conectada. Cierra la otra sesión y reconecta.',
    worldDenied: 'El servidor de juego rechazó esta conexión.',
    hubCertificate: 'Este servidor requiere autenticación BYOND Hub. Esta pasarela web no puede completarla.',
    accountStorageError: 'El servidor no pudo guardar tu cuenta. Inténtalo más tarde.',
    nameTaken: 'El nombre «{name}» pertenece a otro jugador. Elige otro.',
    clientUpdate: 'Cliente actualizado. Reconectando…',
    rebooting: 'El servidor se está reiniciando para la siguiente ronda…',
    replaced: 'Te has unido al juego desde otra ventana',
    playHere: 'Jugar aquí',
    telemetryTitle: 'Telemetría de rendimiento (F3 / Alt+F3)',
    inspectorTitle: 'Inspector en vivo (F4 / Shift+F4, Alt+clic para inspeccionar)',
    inspPick: 'Elegir clic',
    inspTabAtom: 'Objeto',
    inspTabVars: 'Variables',
    inspTabGraph: 'Pipeline y VM',
    inspHint: 'Haz Alt+clic en cualquier objeto visible (o activa «Elegir clic») para inspeccionarlo en vivo.',
    inspVarsFilter: 'Filtrar variables por nombre o valor…',
    inspNotVisible: 'El objeto no está visible actualmente',
    inspForbidden: 'La inspección de variables está deshabilitada por el servidor (antitrampas por defecto; administradores usen Admin VV o Studio Live VV)',
    inspNotFound: 'El objeto ya no existe o fue eliminado',
    inspLoading: 'Consultando objeto del servidor…',
    inspClose: 'Cerrar',
    connecting_http: 'Comprobando estado del servidor…',
    connecting_ws: 'Abriendo WebSocket…',
    entering_world: 'Conexión abierta. Entrando al mundo…',
    reconnecting: 'Conexión perdida. Reconectando…',
    hub_certificate_failed: 'Error de autenticación BYOND Hub. Revisa tus credenciales o pide un enlace nuevo.',
    rejected: 'Conexión rechazada',
    retryNow: 'Reintentar ahora',
    backLogin: 'Volver al acceso',
    signOut: 'Cerrar sesión',
    retryIn: 'Reintentando en {seconds}s',
    waitingForBoot: 'Esperando a que inicie la nueva ronda…',
    checkingRetry: 'Comprobando servidor…',
    players: 'Jugadores: {n}',
    unknownPlayers: 'Jugadores: —',
    httpTime: 'HTTP {ms} ms',
    serverOnline: 'Servidor en línea',
    admissionWait: 'El acceso está cerrado. Se comprobará de nuevo automáticamente.',
    admissionBooting: 'Preparando el mundo y el mapa. El acceso sigue cerrado.',
    admissionVerifying: 'Comprobaciones en curso antes de abrir el acceso.',
    admissionEnding: 'La ronda está terminando. El acceso sigue cerrado.',
    lastFrame: 'Última vista · Sin actualizar',
    admissionPending: 'En espera',
    admissionAuto: 'Entrar automáticamente cuando abra el servidor',
    admissionManual: 'Entrada automática desactivada. Entra manualmente cuando abra el servidor.',
    cancel: 'Cancelar',
    cancelRetry: 'Cancelar reintentos',
    retryPaused: 'Reintentos automáticos cancelados',
    notJoined: 'Fuera de la partida',
    lastCheck: 'Última comprobación — {stage}',
    retryUnavailable: 'Aún no puedes entrar. Vuelve a intentarlo más tarde.',
    admissionHint: 'Escribe tu nombre y pulsa Enter cuando se abra el acceso.',
    remembered: 'Cuentas recordadas',
    chooseAccount: 'Elige un nombre',
    forgetAccount: 'Quitar',
    forgetAccountTitle: 'Quitar este nombre y su token guardado de este dispositivo',
    quickControls: 'Controles rápidos',
    helpMap: 'Haz clic en el mapa para darle el foco del teclado.',
    helpChat: 'Escribe en el chat o en la barra de comandos y pulsa Enter para enviar.',
    helpMacros: 'Los skins completos usan los macros de teclado propios del juego.',
    helpKeys: 'F3 abre telemetría (usa Alt+F3 si el juego usa F3). Esc actúa según el control o el juego.',
    map: 'Mapa',
    mapMacros: 'Macros de juego',
    chat: 'Chat',
    stat: 'Estado',
    verbs: 'Verbos',
    window: 'Ventana',
    inputMode: 'Modo de entrada: {mode}',
    sidebarTabs: 'Paneles laterales',
    sidebarHide: 'Contraer barra lateral',
    sidebarShow: 'Expandir barra lateral',
    sidebarResize: 'Redimensionar barra lateral',
    statResize: 'Redimensionar panel de estado',
    playerSettings: 'Ajustes',
    audioSettings: 'Audio',
    displaySettings: 'Gráficos',
    masterVolume: 'Maestro',
    musicVolume: 'Música',
    sfxVolume: 'Efectos',
    muteAll: 'Silenciar todo',
    backgroundAudio: 'Audio en segundo plano',
    backgroundOff: 'Mantener volumen',
    backgroundDuck: 'Reducir al 25%',
    backgroundMute: 'Silenciar',
    airAbsorption: 'Filtro paso bajo lejano',
    smoothGain: 'Cambios suaves de volumen',
    pixelMovement: 'Movimiento suave por píxel',
    cameraSmoothing: 'Cámara suave',
    clickRipples: 'Ondas al hacer clic',
    interfaceMotion: 'Transiciones de interfaz',
    performanceHud: 'HUD de rendimiento',
    performanceReadout: '{renderer} · {fps} FPS · Fotograma {frame} ms · Dibujo {draw} ms · RTT {rtt} ms · ↓ {downlink} KB/s',
    controlsHelp: 'Referencia rápida de controles',
    closeControlsHelp: 'Cerrar referencia de controles',
    diagnosticPreview: "Ver resumen de diagnóstico",
    diagnosticPrivacy: "Se genera en este dispositivo e incluye pantalla, conexión y audio. No incluye cuenta, dirección ni mensajes. Revísalo antes de copiarlo.",
    diagnosticCopy: "Copiar diagnóstico",
    diagnosticCancel: "Cancelar",
    diagnosticCopied: "Copiado. Puedes pegarlo en tus comentarios.",
    diagnosticManual: "No se pudo copiar automáticamente. Usa el menú Copiar, Ctrl+C o ⌘C.",
    controlsMove: 'Mover',
    holdWalk: "Mantén Alt para caminar. Pulsa Alt en la barra lateral para mantenerlo hasta volver a pulsar o cambiar de foco. La acción depende del juego.",
    controlsDrag: 'Arrastrar y soltar',
    controlsPopup: 'Menú de objeto',
    controlsLeftDrag: 'Mantener clic izquierdo y arrastrar',
    controlsRightClick: 'Clic derecho',
    controlsClient: 'Teclas del cliente',
    controlsGame: 'Teclas de este juego',
    controlsGameOwn: 'Este juego gestiona el teclado por su cuenta, así que sus teclas no se pueden mostrar aquí',
    controlsRelease: 'al soltar',
    volumePercent: '{value}%',
    renderer: 'Renderizador',
    rendererAuto: 'Auto',
    rendererWebGPU: 'WebGPU',
    rendererWebGL: 'WebGL2',
    rendererCanvas: 'Canvas',
    rendererUnknown: 'Esperando renderizador',
    activeGpu: 'GPU activa: {renderer}',
    gpuSoftware: 'La CPU dibuja el mapa. Si el juego tarda en responder, elige Auto o Canvas.',
    tipRenderer: 'El cambio se aplica al instante. El modo automático usa Canvas cuando WebGL se ejecuta por software.',
    gpuIntegrated: 'Usando gráficos integrados. Puedes asignar la GPU de alto rendimiento en la configuración gráfica del sistema.',
    applyRenderer: 'Recargar para aplicar',
    canvasGpuUnavailable: 'GPU no disponible. Usando Canvas.',
    canvasSoftwareWebGL: 'WebGL se ejecuta por software. El modo automático eligió Canvas. Puedes seleccionar WebGL2 en Pantalla.',
    softwareCanvasWarning: 'La aceleración GPU del navegador no está disponible; usando Canvas 2D por CPU (el rendimiento puede ser bajo). Activa la aceleración por hardware en tu navegador o usa el cliente de escritorio.',
    canvasUnsupportedScene: 'La escena requiere un efecto compatible con Canvas.',
    canvasRenderError: 'Error de GPU. Cambiado a Canvas.',
    canvasLegacyView: 'El servidor envió una vista simplificada. Usando Canvas.',
    canvasFallback: 'Canvas activo. La GPU no está disponible o la escena usa un efecto no soportado.',
    scale: 'Escala del mapa',
    scaleFit: 'Ajustar',
    quality: 'Calidad visual',
    performanceQuality: 'Rendimiento',
    originalQuality: 'Original',
    highQuality: 'Alta',
    ultraQuality: 'Ultra',
    customQuality: 'Personalizada',
    fpsLimit: 'Límite de FPS',
    vsync: 'VSync',
    uncapped: 'Sin límite',
    resolutionScale: 'Resolución de renderizado',
    nativeResolution: 'Nativa',
    nativeScale: '100%',
    antiAliasing: 'Antialiasing',
    nearest: 'No',
    smaa: 'SMAA 1×',
    sharp: 'Sharp-bilinear',
    xbr: 'xBR-Lite',
    qualityOff: 'No',
    lowQuality: 'Baja',
    mediumQuality: 'Media',
    subtle: 'Sutil',
    sharpening: 'Nitidez CAS',
    reducePlaneFilters: 'Simplificar filtros',
    smoothLighting: 'Iluminación suave',
    bloom: 'Resplandor HDR',
    gi2d: 'Iluminación global 2D',
    giQuality: 'Calidad GI',
    giFast: 'Rápida',
    giHigh: 'Alta',
    reliefSpecular: 'Brillo especular',
    volumetric: 'Resplandor volumétrico',
    tonemap: 'Mapeo tonal fílmico',
    hidpiMaptext: 'Texto flotante HiDPI',
    atmosphere: 'Viñeta y tramado',
    uiScale: 'Escala de interfaz',
    sightShade: 'Niebla de guerra',
    preferBinaryView: 'Protocolo de vista binario',
    picture: 'Efectos de imagen',
    feedbackSettings: 'Cámara y respuesta',
    scaleInteger: 'Entera',
    scalePixel: 'Píxel exacto',
    scaleStretch: 'Estirar',
    ambienceVolume: 'Ambiente',
    quickMute: 'Silenciar',
    moreButtons: 'Más botones',
    quickUnmute: 'Activar sonido',
    exitFullscreen: 'Salir de pantalla completa',
    latencyGood: 'Latencia buena',
    latencyWarn: 'Latencia elevada',
    latencyLag: 'Latencia alta',
    reconnectNow: 'Reconectar ahora',
    windowClose: 'Cerrar ventana',
    windowMinimize: 'Minimizar ventana',
    windowRestore: 'Restaurar ventana: {name}',
    windowRecenter: 'Centrar ventana',
    windowContent: 'Ventana del juego',
    windowContentNamed: 'Ventana del juego: {name}',
    confirm: 'Aceptar',
    promptCancel: 'Cancelar',
    promptSearch: 'Filtrar opciones',
    promptPrevious: 'Anterior',
    promptNext: 'Siguiente',
    promptNoMatches: 'Sin coincidencias',
    promptFileMax: 'Tamaño máx.: {size}',
    promptFileRequired: 'Selecciona un archivo primero.',
    promptFileTooLarge: 'El archivo es demasiado grande (máx. {size}).',
    promptFileUploading: 'Subiendo…',
    promptFileUploadFailed: 'Error al subir: {error}',
    rendererOverride: 'La URL especifica un renderizador. Recarga la página para usar tu selección.',
    inspectorNoVars: 'No hay variables coincidentes',
    inspectorTargets: 'Objetivo {target}',
    inspectorSources: 'Origen {source}',
    inspectorFilters: 'Filtros {filters}',
    inspectorState: 'Estado {state}',
    callbackRate: '{rate} FPS',
    drawRate: '{rate} dibujos/s',
    drawRateHint: 'Cuenta los fotogramas de mapa enviados. Sin cambios puede mostrar 0.',
    rtt: '{ms} ms',
    rttUnknown: '-- ms',
    metrics: '{renderer} · {callbacks} · {draws} · RTT red {rtt}',
    telHeading: 'Telemetría DMRun',
    telFps: 'FPS / envíos (por s)',
    telDraw: 'Último dibujo JS',
    telHold: 'Mantener dirección',
    telDownloadMovement: 'Guardar diagnóstico de movimiento F3',
    telDownloadMovementHint: 'Guarda un JSON local con tiempos, movimiento, vistas aplicadas y envíos de cámara.',
    telShareMovement: 'Enviar diagnóstico anónimo de movimiento al servidor',
    telShareMovementUnavailable: 'Este servidor no acepta diagnósticos anónimos ahora. Aún puedes guardarlo en local.',
    telShareMovementHint: 'La primera activación envía registros desde el inicio de F3. Desactivar o cerrar F3 detiene el envío.',
    telShareMovementStopped: 'Envío detenido.',
    telTraceUploadId: 'ID de registro anónimo',
    telTraceUploadStart: 'Inicio de grabación (local) {time}',
    telTraceUploadProgress: 'Tiempo F3 actual {time}',
    telTraceUploadAck: 'Último evento confirmado {offset} (ACK local {time})',
    telTraceUploadNoAck: 'Aún sin acuse del servidor',
    telShareMovementRetry: 'Envío interrumpido. Esperando reintento.',
    telShareMovementFailed: 'Falló el envío del diagnóstico. Puedes guardar tu traza local.',
    telShareMovementCapacity: 'El almacenamiento de diagnósticos del servidor está lleno. Puedes guardar tu traza local.',
    telShareMovementSkipped: 'No se pudieron enviar algunos lotes.',
    telTraceStorageFailed: 'Almacenamiento temporal no disponible. La grabación sigue en memoria.',
    telQuicChannel: 'Canal experimental UDP',
    telQuicPaired: 'WebTransport emparejado',
    telQuicConnecting: 'Conectando WebTransport',
    telQuicPrimary: 'Usando WSS principal',
    telQuicEarly: 'Vistas aplicadas antes por el canal auxiliar',
    telQuicDatagrams: 'Datagramas UDP',
    telQuicDatagramCounts: '{packets} recibidos, {recovered} recuperados por paridad',
    telTraceMovementDropped: 'El búfer se llenó y se perdieron {count} eventos.',
    telTraceMovementEvicted: 'La grabación local alcanzó su límite y descartó los primeros {count} eventos.',
    telTraceDownloadFailed: 'No se pudo guardar la traza local.',
    telHoldActive: 'Midiendo',
    telHoldLast: 'Último mantenimiento',
    telHoldNetwork: 'Mayor pausa (vista / posición / tiempo del mundo)',
    telHoldNetworkValues: '{view} / {position} / {world}',
    telHoldNetworkHint: 'Posición indica movimiento confirmado por el servidor. Puertas, muros o latencia pueden alargar la pausa.',
    telHoldCamera: 'Envío de cámara (mayor pausa / pendiente / fusionados)',
    telHoldCameraValues: '{camera} / {pending} / {coalesced}',
    telHoldCameraHint: 'Cuenta los envíos del mapa del cliente. Aquí no está disponible el instante exacto en pantalla.',
    telHoldDraws: 'Callbacks / saltos límite FPS / envíos de mapa',
    telHoldDrawValues: '{callbacks} / {paced} / {submitted}',
    telFrame95: 'Intervalo de fotograma P95 (1 s)',
    msDecimal: '{value} ms',
    telScene: 'Escena',
    telSceneValues: '{sprites} sprites · {emitters} emisores · {maptexts} textos',
    telTraffic: 'WS / delta',
    telRequest: 'Preferencia de renderizador',
    telLocalLighting: 'Caché de luz local (experimental)',
    telLocalLightingBytes: '{value} MiB asignados',
    telLocalLightingIdle: 'Sin caché asignada',
    telGpuTime: 'Última muestra GPU',
    telGpuTimeUnknown: 'Sin muestra de tiempo',
    telWebGPU: 'Estado WebGPU',
    retryWebGPU: 'Reintentar WebGPU',
    wgPending: 'Solicitando dispositivo',
    wgReady: 'Dispositivo listo',
    wgInsecure: 'Requiere HTTPS o localhost',
    wgNoApi: 'El navegador no expone WebGPU',
    wgNoAdapter: 'El navegador no devolvió adaptador',
    wgSoftware: 'Solo se ofreció un adaptador por software',
    wgSetupFailed: 'Error al inicializar dispositivo',
    wgFirstFrame: 'No se pudo mostrar el primer fotograma',
    wgLost: 'Se perdió el dispositivo gráfico',
    wgRenderFailed: 'Error de renderizado',
    telGpu: 'GPU (informe del navegador)',
    telGpuUnknown: 'Modelo no disponible',
    telGpuGeneric: '{renderer} (modelo no disponible)',
    telPixels: 'Mapa → píxeles de salida',
    telTrafficValues: '{kbps} kbps · {saved}% de filas omitidas',
    telTick: 'Tick del servidor',
    telTickValues: '{average} / {budget} ms',
    telWorld: 'Mundo',
    telWorldValues: '{objs} objetos · {tasks}+{spawns} tareas',
    telVm: 'VM / bytecode',
    telInterpreter: 'Intérprete',
    telVmHit: '{compiled} procs · {hit}% aciertos IC',
    telVmCalls: '{compiled} procs · {calls} llamadas',
    inspHeading: 'Inspector en vivo',
    inspId: 'ID',
    inspType: 'Tipo',
    inspName: 'Nombre',
    inspCoords: 'Coordenadas',
    inspLoc: 'Ubicación',
    inspNull: 'Null',
    inspIcon: 'Icono',
    inspDirection: 'Dirección / capa / plano',
    inspAlpha: 'Opacidad',
    inspContents: 'Contenido / superposiciones',
    inspRefs: 'Referencias',
    inspAppearance: 'Apariencia',
    inspUnderlay: 'Capa inferior [{index}]',
    inspOverlay: 'Superposición [{index}]',
    inspTicks: 'Ticks / tiempo',
    inspTickMs: 'Duración de tick',
    inspTickValues: '{ms} ms (prom. {average} / {budget} ms)',
    inspTasks: 'Objetos / tareas',
    inspTaskValues: '{objs} / {tasks} activas · {spawns} en espera',
    inspCaches: 'Cachés',
    inspCacheValues: '{appearances} apariencias · {icons} iconos',
    inspVM: 'VM de bytecode',
    inspVMValues: '{compiled} compilados / {fallback} respaldo',
    inspDisabled: 'Desactivado',
    inspIC: 'IC campo / llamada',
    inspCalls: 'Llamadas VM',
    inspPlane: 'Plano {plane}',
    inspSprites: '{count} sprites',
    inspNoPlanes: 'Sin planos activos',
    inspBlendDefault: 'Predeterminado',
    inspBlendIcon: 'Icono',
    inspBlendUnderlay: 'Fondo',
    inspBlendAdd: 'Sumar',
    inspBlendMultiply: 'Multiplicar',
    inspBlendSubtract: 'Restar',
    inspBlendUnknown: 'Mezcla {blend}',
    theme: 'Tema',
    themeDark: 'Oscuro',
    themeLight: 'Claro',
    themeSystem: 'Sistema',
    themeStyle: 'Estilo',
    styleDefault: 'Predeterminado',
    styleFlat: 'Plano',
    centerWindows: 'Centrar ventanas',
    developerMode: 'Modo desarrollador',
    developerModeHint: 'Mostrar botones de telemetría, inspector y métricas del renderizador',
  },
} as const;

export type TextKey = keyof typeof BASE_STRINGS.en;

export const STRINGS: Record<Locale, Record<TextKey, string>> = {
  'zh-Hans': resolveLocaleDict(BASE_STRINGS, 'zh-Hans'),
  'zh-Hant': resolveLocaleDict(BASE_STRINGS, 'zh-Hant'),
  en: resolveLocaleDict(BASE_STRINGS, 'en'),
  ja: resolveLocaleDict(BASE_STRINGS, 'ja'),
  ko: resolveLocaleDict(BASE_STRINGS, 'ko'),
  ru: resolveLocaleDict(BASE_STRINGS, 'ru'),
  es: resolveLocaleDict(BASE_STRINGS, 'es'),
};
type TextArgs = Record<string, string | number>;
let locale: Locale = 'zh-Hans';
const localeListeners = new Set<() => void>();
let translatedDocument: Document | undefined;

export function text(key: TextKey, args: TextArgs = {}): string {
  const template = (STRINGS[locale] ?? STRINGS['zh-Hans'])[key];
  return template.replace(/\{(\w+)\}/g, (_, k) => String(args[k] ?? ''));
}

export function onLocaleChange(listener: () => void): () => void {
  localeListeners.add(listener);
  return () => localeListeners.delete(listener);
}

/** Mark a control for subsequent locale changes, and label it immediately. */
export function labelControl(control: HTMLElement, key: TextKey, args: TextArgs = {}) {
  localizedLabels.set(control, { key, args });
  control.setAttribute('data-localized-label', '');
  applyControlLabel(control, key, args);
}

const localizedLabels = new WeakMap<HTMLElement, { key: TextKey; args: TextArgs }>();

function applyControlLabel(control: HTMLElement, key: TextKey, args: TextArgs) {
  control.title = text(key, args);
  control.setAttribute('aria-label', control.title);
}

export function translatedText(element: HTMLElement, key: TextKey) {
  element.dataset.i18n = key;
  element.textContent = text(key);
}

function ensureLocaleSelectOptions(select: HTMLSelectElement | null) {
  if (!select || typeof document === 'undefined' || typeof document.createElement !== 'function') return;
  const existing = select.options ? Array.from(select.options, (o) => o.value) : [];
  if (existing.length === SUPPORTED_LOCALES.length && SUPPORTED_LOCALES.every((l, i) => existing[i] === l.code)) {
    return;
  }
  const opts = SUPPORTED_LOCALES.map((opt) => {
    const o = document.createElement('option');
    o.value = opt.code;
    o.lang = opt.code;
    o.textContent = opt.nativeName;
    return o;
  });
  select.replaceChildren(...opts);
}

function syncLangPickers() {
  if (typeof document === 'undefined') return;
  const info = localeInfo(locale);
  for (const el of document.querySelectorAll<HTMLButtonElement>('#locale-seg button')) {
    if (!el.dataset.locale) continue;
    const active = el.dataset.locale === locale;
    el.setAttribute('aria-pressed', String(active));
    el.setAttribute('aria-checked', String(active));
  }
  for (const el of document.querySelectorAll<HTMLButtonElement>('.dmrun-lang-menu button[data-locale]')) {
    const active = el.dataset.locale === locale;
    el.setAttribute('aria-pressed', String(active));
    el.setAttribute('aria-checked', String(active));
  }
  const loginLabel = document.getElementById('login-lang-label');
  if (loginLabel) loginLabel.textContent = info.nativeName;
  const loginBtn = document.getElementById('login-lang-btn');
  if (loginBtn) {
    const title = `${text('language')}: ${info.nativeName}`;
    loginBtn.title = title;
    loginBtn.setAttribute('aria-label', title);
  }
  const headerBtn = document.getElementById('lang-btn');
  if (headerBtn) {
    const title = `${text('language')} (${info.nativeName})`;
    headerBtn.title = title;
    headerBtn.setAttribute('aria-label', title);
  }
  const live = $<HTMLSelectElement>('live-locale');
  if (live) {
    ensureLocaleSelectOptions(live);
    live.value = locale;
  }
}

function applyText() {
  document.documentElement.lang = locale;
  for (const el of document.querySelectorAll<HTMLElement>('[data-i18n]')) el.textContent = text(el.dataset.i18n as TextKey);
  for (const el of document.querySelectorAll<HTMLInputElement>('[data-i18n-placeholder]')) el.placeholder = text(el.dataset.i18nPlaceholder as TextKey);
  for (const el of document.querySelectorAll<HTMLElement>('[data-i18n-title]')) el.title = text(el.dataset.i18nTitle as TextKey);
  for (const el of document.querySelectorAll<HTMLElement>('[data-i18n-label]')) el.setAttribute('aria-label', text(el.dataset.i18nLabel as TextKey));
  for (const el of document.querySelectorAll<HTMLElement>('[data-localized-label]')) {
    const label = localizedLabels.get(el);
    if (label) applyControlLabel(el, label.key, label.args);
  }
  syncLangPickers();
}

function applyLocale(next: Locale, persist: boolean) {
  const normalized = normalizeLocale(next, 'zh-Hans');
  const page = typeof document === 'undefined' ? undefined : document;
  if (locale === normalized && translatedDocument === page) return;
  locale = normalized;
  if (persist) {
    store.set('locale', locale);
    try {
      if (localStorage.getItem('dmrun-web-launcher:locale') !== null) {
        localStorage.setItem('dmrun-web-launcher:locale', JSON.stringify(locale));
      }
    } catch { /* storage unavailable */ }
  }
  if (page) {
    applyText();
    translatedDocument = page;
  }
  for (const listener of localeListeners) listener();
}

export function setLocale(next: Locale) {
  applyLocale(next, true);
}

export const store = {
  get(key: string): string | null {
    try { return localStorage.getItem(`dmrun-${key}`); } catch { return null; }
  },
  set(key: string, value: string) {
    try { localStorage.setItem(`dmrun-${key}`, value); } catch { /* storage unavailable */ }
  },
  remove(key: string) {
    try { localStorage.removeItem(`dmrun-${key}`); } catch { /* storage unavailable */ }
  },
};

/** Rust char::is_alphanumeric uses Unicode Alphabetic and the three Number categories. */
export function ckey(name: string): string {
  return name.replace(/[^\p{Alphabetic}\p{Number}@]/gu, '').toLowerCase();
}

/** This browser's secret for a name (see the server's accounts.rs). */
export function nameToken(name: string): string {
  const key = ckey(name);
  return key ? store.get(`token.${key}`) ?? '' : '';
}

export function saveNameToken(name: string, token: string) {
  const key = ckey(name);
  if (key) store.set(`token.${key}`, token);
}

export function rememberedAccounts(): string[] {
  try {
    const names: unknown = JSON.parse(store.get('accounts') ?? '[]');
    return Array.isArray(names) ? names.filter((name): name is string => typeof name === 'string' && !!ckey(name)) : [];
  } catch { return []; }
}

export function rememberAccount(name: string) {
  const key = ckey(name);
  if (!key) return;
  store.set('accounts', JSON.stringify([name, ...rememberedAccounts().filter((other) => ckey(other) !== key)]));
  store.set('name', name);
}

export function forgetAccount(name: string) {
  const key = ckey(name);
  if (!key) return;
  store.set('accounts', JSON.stringify(rememberedAccounts().filter((other) => ckey(other) !== key)));
  store.remove(`token.${key}`);
  if (ckey(store.get('name') ?? '') === key) store.remove('name');
}

/** A random id this browser keeps: BYOND's client.computer_id. */
export function computerId(): string {
  let id = store.get('cid');
  if (!id || !/^\d{10}$/.test(id)) {
    id = String(1_000_000_000 + Math.floor(Math.random() * 3_000_000_000));
    store.set('cid', id);
  }
  return id;
}

export type AdmissionNotice = 'admissionWait' | 'admissionBooting' | 'admissionVerifying' | 'admissionEnding';

// Only a literal closed gate makes a phase meaningful. Never display arbitrary server text.
export function admissionNotice(status: unknown): AdmissionNotice | undefined {
  const raw = status as { admission_open?: unknown; admission_phase?: unknown } | null;
  if (raw?.admission_open !== false) return;
  switch (raw.admission_phase) {
    case 'booting': return 'admissionBooting';
    case 'verifying': return 'admissionVerifying';
    case 'shutting_down': return 'admissionEnding';
    default: return 'admissionWait';
  }
}

export interface ServerStatus {
  admissionNotice?: AdmissionNotice;
  admissionOpen?: false;
  name: string | null;
  players: number | null;
  boot: number | null;
  bannerUrl?: string;
}

export function safeStatusBannerUrl(raw: unknown): string | undefined {
  if (typeof raw !== 'string') return undefined;
  const trimmed = raw.trim();
  if (!trimmed) return undefined;
  if (trimmed.startsWith('/') && !trimmed.startsWith('//')) return serverPath(trimmed);
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') return parsed.href;
  } catch { /* ignore invalid banner URL */ }
  return undefined;
}

export function parseStatus(value: unknown): ServerStatus {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('Invalid /status response');
  const raw = value as Partial<ServerStatus> & { banner_url?: unknown; bannerUrl?: unknown };
  const notice = admissionNotice(raw);
  const bannerUrl = safeStatusBannerUrl(raw.banner_url ?? raw.bannerUrl);
  return {
    name: typeof raw.name === 'string' && raw.name.trim() ? raw.name : null,
    players: typeof raw.players === 'number' && Number.isSafeInteger(raw.players) && raw.players >= 0 ? raw.players : null,
    boot: typeof raw.boot === 'number' && Number.isSafeInteger(raw.boot) && raw.boot > 0 ? raw.boot : null,
    ...(bannerUrl ? { bannerUrl } : {}),
    ...(notice ? { admissionOpen: false as const, admissionNotice: notice } : {}),
  };
}

export interface StatusProbe extends ServerStatus { httpMs: number }

export async function probeStatus({
  fetcher = globalThis.fetch, timeoutMs = 4000, signal,
}: { fetcher?: typeof fetch; timeoutMs?: number; signal?: AbortSignal } = {}): Promise<StatusProbe> {
  const controller = new AbortController();
  const cancel = () => controller.abort(signal?.reason);
  if (signal?.aborted) cancel();
  else signal?.addEventListener('abort', cancel, { once: true });
  const timer = setTimeout(() => controller.abort(new DOMException('/status timed out', 'TimeoutError')), timeoutMs);
  const started = performance.now();
  try {
    const result = await fetcher(serverPath('/status'), { cache: 'no-store', signal: controller.signal });
    const httpMs = Math.round(performance.now() - started);
    if (!result.ok) throw new Error(`/status HTTP ${result.status}`);
    const status = parseStatus(await result.json());
    controller.signal.throwIfAborted();
    return { ...status, httpMs };
  } finally {
    clearTimeout(timer);
    signal?.removeEventListener('abort', cancel);
  }
}

export function warmRejoinPlan(msg: RebootMsg, joined: number | null) {
  const previous = msg.previous_boot ?? joined;
  if (msg.warm !== true || !previous || !Number.isSafeInteger(previous) || previous < 0) return;
  const bounded = (n: number | undefined, fallback: number) =>
    typeof n === 'number' && Number.isFinite(n) ? Math.max(0,Math.min(1500,n)) : fallback;
  return {previous, delay:bounded(msg.retry_after_ms,40) + Math.random()*bounded(msg.jitter_ms,250)};
}

/** One cancellable probe at a time. The hard deadline applies even during a slow fetch. */
export function watchWarmRound(doc: Document, plan: {previous:number; delay:number}, ready: () => void, cold: () => void) {
  const note = doc.createElement('div');
  note.id = 'round-transition';
  note.setAttribute('role','status');
  note.textContent = locale.startsWith('zh') ? '正在切换到下一局…' : 'Switching to Next Round…';
  note.style.cssText = 'position:absolute;top:5%;left:50%;transform:translateX(-50%);pointer-events:none;z-index:12;padding:9px 18px;border:1px solid #70ddff70;border-radius:20px;background:#091923ed;color:#d8f6ff;font:600 14px system-ui;white-space:nowrap;box-shadow:0 4px 16px #0006';
  doc.getElementById('stage')?.append(note);
  const controller = new AbortController();
  const {signal} = controller;
  const stop = () => {
    clearTimeout(timer);
    clearTimeout(deadline);
    controller.abort();
    note.remove();
  };
  const poll = async () => {
    const status = await probeStatus({signal,timeoutMs:350}).catch(()=>null);
    if (signal.aborted) return;
    if (status && status.admissionOpen !== false && status.boot !== null && status.boot !== plan.previous) {
      stop();
      ready();
    } else timer = setTimeout(poll,100);
  };
  let timer = setTimeout(poll,plan.delay);
  const deadline = setTimeout(()=>{ stop(); cold(); },3000);
  return stop;
}

type RecoveryReason = 'reconnecting' | 'rebooting' | 'bridge_busy' | 'gateway_reboot';
export interface RecoverySnapshot {
  deadline: number;
  probing: boolean;
  waitingForBoot: boolean;
  admissionNotice?: AdmissionNotice;
  paused?: boolean;
}

/** A stopped retry has no countdown. Only describe a stage after a manual check. */
export function pausedRetryMessage(hadSession: boolean, probing: boolean, notice?: AdmissionNotice): string {
  const label = [text(hadSession ? 'disconnected' : 'notJoined'), text('retryPaused')];
  if (probing) label.push(text('checkingRetry'));
  else if (notice) label.push(notice === 'admissionWait' ? text('retryUnavailable') : text('lastCheck', { stage: text(notice) }));
  return label.join(' · ');
}

/** A gateway boot ID identifies the gateway process, not the stock upstream world. */
export class Recovery {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private pending: AbortController | undefined;
  private active = false;
  private startedAt = 0;
  private wentOffline = false;
  private observedBoot: number | null = null;
  private snapshot: RecoverySnapshot = { deadline: 0, probing: false, waitingForBoot: false };

  constructor(
    private reason: RecoveryReason,
    private previousBoot: number | null,
    private probe: (signal: AbortSignal) => Promise<ServerStatus>,
    private onChange: (snapshot: RecoverySnapshot) => void,
    private onReady: () => void,
    private intervalMs = 3000,
  ) {}

  start() {
    this.cancel();
    this.active = true;
    this.startedAt = Date.now();
    this.wentOffline = false;
    this.observedBoot = null;
    this.schedule(this.reason === 'rebooting');
  }

  private stopCheck() {
    clearTimeout(this.timer);
    this.pending?.abort();
    this.pending = undefined;
  }

  cancel() {
    this.active = false;
    this.stopCheck();
  }

  pause() {
    if (!this.active) return;
    this.stopCheck();
    this.publish({ deadline: 0, probing: false, waitingForBoot: false, paused: true });
  }

  async retryNow() {
    if (!this.active || this.pending) return;
    clearTimeout(this.timer);
    const pending = new AbortController();
    this.pending = pending;
    this.publish({ ...this.snapshot, probing: true });
    let status: ServerStatus | null;
    try { status = await this.probe(pending.signal); } catch { status = null; }
    if (this.pending !== pending) return;
    this.pending = undefined;
    if (!status) this.wentOffline = true;
    if (status && this.ready(status)) {
      this.cancel();
      this.onReady();
    } else {
      const notice = status?.admissionOpen === false ? status.admissionNotice ?? 'admissionWait' : undefined;
      if (this.snapshot.paused) {
        this.publish({ ...this.snapshot, probing: false, admissionNotice: notice ?? 'admissionWait' });
      } else {
        this.schedule(!!status && (this.reason === 'rebooting' || status.admissionOpen === false), notice);
      }
    }
  }

  private ready(status: ServerStatus): boolean {
    if (status.admissionOpen === false) return false;
    if (this.reason !== 'rebooting') return true;
    if (this.previousBoot !== null) return status.boot !== null && status.boot !== this.previousBoot;
    // If the prior boot was unobserved, a recovered outage or a grace period
    // is enough to try joining. The first successful probe may already be the new world.
    if (this.wentOffline || Date.now() - this.startedAt >= 12_000) return true;
    if (status.boot === null) return false;
    if (this.observedBoot !== null && status.boot !== this.observedBoot) return true;
    this.observedBoot = status.boot;
    return false;
  }

  private publish(snapshot: RecoverySnapshot) {
    this.snapshot = snapshot;
    this.onChange(snapshot);
  }

  private schedule(waitingForBoot: boolean, admissionNotice?: AdmissionNotice) {
    this.timer = setTimeout(() => void this.retryNow(), this.intervalMs);
    this.publish({ deadline: Date.now() + this.intervalMs, probing: false, waitingForBoot, admissionNotice });
  }
}

export type ConnectionState = 'connecting_http' | 'connecting_ws' | 'entering_world' | 'connected' | 'replay'
  | 'disconnected' | 'reconnecting' | 'rebooting' | 'hub_certificate_failed' | 'rejected' | 'replaced';

export function refusalMessage(reason: string): { state: ConnectionState; key: TextKey } {
  switch (reason) {
    case 'hub_certificate_failed': return { state: 'hub_certificate_failed', key: 'hub_certificate_failed' };
    case 'hub_certificate_required': return { state: 'hub_certificate_failed', key: 'hubCertificate' };
    case 'bridge_ticket': return { state: 'rejected', key: 'bridgeTicket' };
    case 'bridge_busy': return { state: 'rejected', key: 'bridgeBusy' };
    case 'world_ban':
    case 'client_new': return { state: 'rejected', key: 'worldDenied' };
    case 'storage': return { state: 'rejected', key: 'accountStorageError' };
    case 'taken': return { state: 'rejected', key: 'nameTaken' };
    default: return { state: 'rejected', key: 'rejected' };
  }
}

let player = '';
let state: ConnectionState = 'connecting_http';
let hadSession = false;
let ending: 'refused' | 'bridge_busy' | 'reboot' | 'replaced' | null = null;
let gateway = false;
let socketClosed = false;
let joinedBoot: number | null = null;
let joinedBootFreshAt = 0;
let loginStatusBootAt = 0;
let bootProbe: AbortController | undefined;
const RECOVERY_ATTEMPT_KEY = 'dmrun-recoveryAttempt';
let stopWarm: (()=>void) | undefined;
let recovery: Recovery | undefined;
let countdown: ReturnType<typeof setInterval> | undefined;
let entryNotice: ReturnType<typeof setTimeout> | undefined;
let reloading = false;
let recoveryStatus: RecoverySnapshot | undefined;
let banner: { key: TextKey; detail?: string; action?: { key: TextKey; run: () => void } } | undefined;

function rememberBoot() {
  if (bootProbe && !bootProbe.signal.aborted) return;
  if (joinedBoot !== null && Date.now() - joinedBootFreshAt <= 5000) return;
  const controller = new AbortController();
  bootProbe = controller;
  void probeStatus({ signal: controller.signal }).then(({ boot }) => {
    if (bootProbe === controller && boot !== null) {
      joinedBoot = boot;
      joinedBootFreshAt = Date.now();
    }
  }).catch(() => {}).finally(() => {
    if (bootProbe === controller) bootProbe = undefined;
  });
}

function cancelRecovery() {
  stopWarm?.();
  stopWarm = undefined;
  recovery?.cancel();
  recovery = undefined;
  recoveryStatus = undefined;
  clearInterval(countdown);
  countdown = undefined;
}

function updateConnection(next: ConnectionState) {
  state = next;
  protectGameExit(next === 'connected');
  renderConnection();
}

// Mark just the old map and status surfaces. Keep the transcript and controls usable.
export function showLastFrame(doc: Document, visible: boolean) {
  doc.documentElement.classList.toggle('dm-last-frame', visible);
  if (!visible || doc.getElementById('last-frame-note')) return;
  const note = doc.createElement('span');
  note.id = 'last-frame-note';
  translatedText(note, 'lastFrame');
  doc.getElementById('toast-message')?.prepend(note);
}

function renderConnection() {
  $('who').textContent = player;
  const bad = state === 'disconnected' || state === 'rejected' || state === 'replaced' || state === 'hub_certificate_failed';
  $('conn').className = state === 'connected' || state === 'replay' ? 'dot ok' : bad ? 'dot bad' : 'dot';
  const connectionLabel = $('conn-text');
  if (connectionLabel.textContent !== text(state)) connectionLabel.textContent = text(state);
  connectionLabel.title = text(state);
  const toast = $('toast');
  if (shellReady && !banner && toast.contains(document.activeElement)) focusGameControl('view');
  const paused = !!recoveryStatus?.paused;
  showLastFrame(document, hadSession && !!recoveryStatus && (state === 'rebooting' || state === 'reconnecting' || paused));
  toast.classList.toggle('on', !!banner);
  const action = $<HTMLButtonElement>('toast-action');
  action.hidden = !banner?.action;
  action.setAttribute('aria-disabled', String(!!recoveryStatus?.probing));
  const toastText = $('toast-text');
  const cancel = $<HTMLButtonElement>('toast-cancel');
  cancel.hidden = !recoveryStatus || paused;
  cancel.onclick = cancel.hidden ? null : () => {
    if (!recovery) return;
    state = 'disconnected';
    clearInterval(countdown);
    countdown = undefined;
    recovery.pause();
    action.focus();
  };
  const message = recoveryStatus?.paused
    ? pausedRetryMessage(hadSession, recoveryStatus.probing, recoveryStatus.admissionNotice)
    : banner ? banner.detail || text(recoveryStatus?.admissionNotice ?? banner.key, { name: player }) : '';
  if (toastText.textContent !== message) toastText.textContent = message;
  action.textContent = banner?.action ? text(banner.action.key) : '';
  action.onclick = banner?.action?.run ?? null;
  renderCountdown();
  renderMetrics();
}

function renderCountdown() {
  const label = $('toast-countdown');
  if (!recoveryStatus || recoveryStatus.paused) {
    label.textContent = '';
    return;
  }
  const { probing, waitingForBoot, deadline } = recoveryStatus;
  const seconds = Math.max(0, Math.ceil((deadline - Date.now()) / 1000));
  const labelText = probing ? text('checkingRetry')
    : [waitingForBoot && !recoveryStatus.admissionNotice ? text('waitingForBoot') : '', text('retryIn', { seconds })].filter(Boolean).join(' ');
  if (label.textContent !== labelText) label.textContent = labelText;
}

function recoveryAttempt(name: string): number {
  try {
    const raw = sessionStorage.getItem(RECOVERY_ATTEMPT_KEY);
    const last = raw ? JSON.parse(raw) : null;
    if (last?.name === name && Number.isInteger(last.attempt)) return Math.max(0, Math.min(last.attempt, 4));
  } catch { /* storage unavailable */ }
  return 0;
}

function beginRecovery(reason: RecoveryReason, key: TextKey) {
  cancelRecovery();
  banner = { key, action: { key: 'reconnectNow', run: () => void recovery?.retryNow() } };
  const attempt = recoveryAttempt(player);
  recovery = new Recovery(reason, joinedBoot, (signal) => probeStatus({ signal }), (snapshot) => {
    recoveryStatus = snapshot;
    renderConnection();
  }, () => {
    try { sessionStorage.setItem(RECOVERY_ATTEMPT_KEY, JSON.stringify({ name: player, attempt: attempt + 1 })); }
    catch { /* storage unavailable */ }
    rejoin(player);
  }, Math.min(30_000, 3000 * 2 ** attempt));
  recovery.start();
  countdown = setInterval(renderCountdown, 250);
}

export function nameRefused(name: string, reason: string, message?: string) {
  player = name;
  ending = reason === 'bridge_busy' ? 'bridge_busy' : 'refused';
  clearTimeout(entryNotice);
  bootProbe?.abort();
  bootProbe = undefined;
  joinedBootFreshAt = 0;
  cancelRecovery();
  const refusal = refusalMessage(reason);
  if (reason === 'bridge_busy') {
    banner = { key: refusal.key };
    updateConnection(refusal.state);
    if (socketClosed) beginRecovery('bridge_busy', refusal.key);
  } else {
    banner = {
      key: refusal.key,
      detail: refusal.key === 'worldDenied' ? message : undefined,
      action: refusal.key === 'nameTaken' ? undefined : { key: 'retryNow', run: () => rejoin(name) },
    };
    updateConnection(refusal.state);
  }
}

export function serverRebooting(msg: RebootMsg = {t:'reboot'}, reconnect?: (previous: number)=>void) {
  if (ending === 'reboot') return false;
  ending = 'reboot';
  clearTimeout(entryNotice);
  bootProbe?.abort();
  bootProbe = undefined;
  joinedBootFreshAt = 0;
  state = 'rebooting';
  protectGameExit(false);
  const cold = () => beginRecovery(gateway ? 'gateway_reboot' : 'rebooting', 'rebooting');
  const plan = warmRejoinPlan(msg,joinedBoot);
  if (!plan) { cold(); return false; }
  cancelRecovery();
  bootProbe = undefined;
  joinedBoot = plan.previous;
  banner = undefined;
  renderConnection();
  stopWarm = watchWarmRound(document,plan,()=>{
    stopWarm = undefined;
    ending = null;
    socketClosed = false;
    gateway = false;
    updateConnection('connecting_ws');
    if (reconnect) reconnect(plan.previous);
    else rejoin(player);
  },cold);
  return true;
}

export function replacedElsewhere(name: string) {
  player = name;
  ending = 'replaced';
  clearTimeout(entryNotice);
  bootProbe?.abort();
  bootProbe = undefined;
  joinedBootFreshAt = 0;
  cancelRecovery();
  banner = { key: 'replaced', action: { key: 'playHere', run: () => rejoin(name) } };
  updateConnection('replaced');
}

export function reloadClient(ticket?: string) {
  if (reloading) return;
  reloading = true;
  cancelRecovery();
  try {
    sessionStorage.setItem('dmrun-rejoin', JSON.stringify({ name: player, locale }));
    if (ticket) sessionStorage.setItem('dmrun-resume', ticket);
  } catch { /* Normal account login remains available. */ }
  banner = { key: 'clientUpdate' };
  renderConnection();
  setTimeout(reloadGamePage, 100);
}

function rejoin(name: string, renderer?: RendererPreference) {
  if (reloading) return;
  reloading = true;
  cancelRecovery();
  banner = { key: 'connecting_ws' };
  updateConnection('connecting_ws');
  try { sessionStorage.setItem('dmrun-rejoin', JSON.stringify({ name, locale })); } catch { /* storage unavailable */ }
  if (renderer) {
    const url = new URL(location.href);
    setRendererQuery(url, renderer);
    history.replaceState(history.state, '', url);
  }
  reloadGamePage();
}

/** Client-side `.reconnect` command: preserve session/rejoin identity and reload cleanly. */
export function reconnectGame(name?: string) {
  const target = (name ?? player).trim();
  cancelRecovery();
  banner = { key: 'connecting_ws' };
  updateConnection('connecting_ws');
  if (target) {
    try { sessionStorage.setItem('dmrun-rejoin', JSON.stringify({ name: target, locale })); } catch { /* storage unavailable */ }
  }
  reloadGamePage();
}

function backToLogin() {
  if (reloading) return;
  reloading = true;
  clearTimeout(entryNotice);
  cancelRecovery();
  bootProbe?.abort();
  bootProbe = undefined;
  joinedBootFreshAt = 0;
  try {
    sessionStorage.removeItem('dmrun-rejoin');
    sessionStorage.removeItem(RECOVERY_ATTEMPT_KEY);
  } catch { /* storage unavailable */ }
  const url = new URL(location.href);
  url.searchParams.delete('autologin');
  if (banner?.key === 'nameTaken') store.remove('name');
  history.replaceState(history.state, '', url);
  reloadGamePage();
}

/** A rejoin requested before this page load, consumed once. */
export function pendingRejoin(): { name: string; locale: Locale } | null {
  try {
    const raw = sessionStorage.getItem('dmrun-rejoin');
    sessionStorage.removeItem('dmrun-rejoin');
    const result = raw ? JSON.parse(raw) as { name?: unknown; locale?: unknown } : null;
    return typeof result?.name === 'string' && result.name
      ? { name: result.name, locale: normalizeLocale(typeof result.locale === 'string' ? result.locale : null, 'zh-Hans') }
      : null;
  } catch { return null; }
}

/** A gateway can deliver resources, verbs and map setup before world entry. */
export function trackWorldEntry(name: string) {
  player = name;
  renderConnection();
  let entered = false;
  return (kind: ServerMsg['t']) => {
    if (entered || ending) return;
    if (kind === 'cache_scope' || kind === 'bridge_login' || kind === 'bridge_entered') gateway = true;
    const directEntry = !gateway && (kind === 'view' || kind === 'verbs');
    if (kind === 'bridge_entered' || directEntry) {
      entered = true;
      connection(name, 'connected');
    }
  };
}

export function connection(name: string, next: 'connecting' | 'connected' | 'disconnected') {
  player = name;
  if (next === 'disconnected') {
    if (socketClosed) return;
    socketClosed = true;
    protectGameExit(false);
    clearTimeout(entryNotice);
    bootProbe?.abort();
    bootProbe = undefined;
    if (ending === 'replaced' || ending === 'refused') return;
    if (ending === 'bridge_busy') beginRecovery('bridge_busy', 'bridgeBusy');
    else if (ending !== 'reboot') {
      state = 'reconnecting';
      beginRecovery('reconnecting', 'reconnecting');
    }
    return;
  }
  if (ending || socketClosed) return;
  if (next === 'connecting') {
    if (state !== 'connected') {
      if (banner?.key === 'connecting_ws') banner = { key: 'entering_world' };
      updateConnection('entering_world');
    }
    return;
  }
  clearTimeout(entryNotice);
  cancelRecovery();
  banner = undefined;
  hadSession = true;
  rememberAccount(name);
  try { sessionStorage.removeItem(RECOVERY_ATTEMPT_KEY); } catch { /* storage unavailable */ }
  rememberBoot();
  updateConnection('connected');
}

export type RendererPreference = 'auto' | 'webgpu' | 'webgl' | 'canvas';
export type MapScaling = 'fit' | 'integer' | 'pixel' | 'stretch';
export interface DisplaySettings {
  renderer: RendererPreference; scaling: MapScaling;
  uiScale: number; sightShade: boolean; preferBinaryView: boolean;
  pixelMovement: boolean; cameraSmoothing: boolean; clickRipples: boolean; interfaceMotion: boolean; performanceHud: boolean;
  developerMode: boolean;
}
export interface GameplaySettings { spatialAcoustics: boolean; occlusionStrength: number }
function gameplaySettings(): GameplaySettings {
  let saved: Partial<GameplaySettings> | undefined;
  try { saved = JSON.parse(localStorage.getItem('dmrun-settings.gameplay') ?? '{}'); } catch { /* storage unavailable */ }
  return { spatialAcoustics: saved?.spatialAcoustics !== false,
    occlusionStrength: Number.isFinite(saved?.occlusionStrength) ? Math.max(0, Math.min(1, saved!.occlusionStrength!)) : 1 };
}

export interface PlayerSettings { gameplay: GameplaySettings; display: DisplaySettings; audio: MixerSettings; quality: GraphicsQuality }

const renderers: readonly RendererPreference[] = ['auto', 'webgpu', 'webgl', 'canvas'];
const scalingModes: readonly MapScaling[] = ['fit', 'integer', 'pixel', 'stretch'];
type DisplayStorage = Pick<Storage, 'getItem' | 'setItem'>;
const displayToggles = {
  sightShade: 'sight-shade',
  preferBinaryView: 'prefer-binary-view',
  pixelMovement: 'pixel-movement',
  cameraSmoothing: 'camera-smoothing',
  clickRipples: 'click-ripples',
  interfaceMotion: 'interface-motion',
  performanceHud: 'performance-hud-pref',
  developerMode: 'developer-mode',
} as const;
const displayToggleKeys = Object.keys(displayToggles) as (keyof typeof displayToggles)[];

function normalizeUiScale(value: unknown): number {
  const num = typeof value === 'number' ? value : typeof value === 'string' && value.trim() ? Number(value) : NaN;
  if (!Number.isFinite(num) || num <= 0) return 100;
  const pct = num <= 2.5 ? Math.round(num * 100) : Math.round(num);
  return Math.max(90, Math.min(140, pct));
}

export function applyUiScale(scale: number = loadDisplaySettings().uiScale): number {
  const normalized = normalizeUiScale(scale);
  if (typeof document !== 'undefined') {
    const ratio = String(normalized / 100);
    const style = document.documentElement?.style;
    if (typeof style?.setProperty === 'function') {
      style.setProperty('--ui-scale', ratio);
      style.setProperty('--dm-ui-scale', ratio);
    }
    const select = document.getElementById('ui-scale') as HTMLSelectElement | null;
    if (select) select.value = String(normalized);
  }
  return normalized;
}

function normalizeDisplay(value: Partial<DisplaySettings>): DisplaySettings {
  return {
    renderer: value.renderer && renderers.includes(value.renderer) ? value.renderer : 'auto',
    scaling: value.scaling && scalingModes.includes(value.scaling) ? value.scaling : 'fit',
    uiScale: normalizeUiScale(value.uiScale),
    sightShade: value.sightShade !== false,
    preferBinaryView: value.preferBinaryView !== false,
    pixelMovement: value.pixelMovement !== false,
    cameraSmoothing: value.cameraSmoothing !== false,
    clickRipples: value.clickRipples === true,
    interfaceMotion: value.interfaceMotion !== false,
    performanceHud: value.performanceHud === true,
    developerMode: value.developerMode === true,
  };
}

export function loadDisplaySettings(storage?: DisplayStorage): DisplaySettings {
  try {
    const target = storage ?? localStorage;
    const raw = target.getItem('dmrun-settings.display');
    const parsed = raw ? JSON.parse(raw) ?? {} : {};
    if (typeof parsed.developerMode !== 'boolean' && target.getItem('dmrun-web-launcher:developerMode') === 'true') {
      parsed.developerMode = true;
    }
    return normalizeDisplay(parsed);
  } catch { return normalizeDisplay({}); }
}

export function saveDisplaySettings(value: Partial<DisplaySettings>, storage?: DisplayStorage): DisplaySettings {
  const settings = normalizeDisplay(value);
  try {
    const target = storage ?? localStorage;
    target.setItem('dmrun-settings.display', JSON.stringify(settings));
    if (target.getItem('dmrun-web-launcher:developerMode') !== null) {
      target.setItem('dmrun-web-launcher:developerMode', JSON.stringify(settings.developerMode));
    }
  } catch { /* storage unavailable */ }
  return settings;
}

export function playerSettings(): PlayerSettings {
  const profile = namedPreset(new URLSearchParams(globalThis.location?.search).get('graphics'));
  const display = loadDisplaySettings();
  const quality = profile ? qualityPreset(profile) : loadQuality(undefined, display.scaling);
  return { display: { ...display, scaling: quality.scalingMode }, audio: loadMixerSettings(), gameplay: gameplaySettings(), quality };
}

const settingsListeners = new Set<(settings: PlayerSettings) => void>();

export function onPlayerSettingsChange(listener: (settings: PlayerSettings) => void): () => void {
  settingsListeners.add(listener);
  return () => settingsListeners.delete(listener);
}

function notifySettings() {
  for (const listener of settingsListeners) listener(currentSettings);
}

export function rendererPreference(search: URLSearchParams, saved: RendererPreference): RendererPreference {
  const query = search.get('renderer') as RendererPreference | null;
  return query && renderers.includes(query) ? query : saved;
}

function setRendererQuery(url: URL, preference: RendererPreference) {
  if (preference === 'auto') url.searchParams.delete('renderer');
  else url.searchParams.set('renderer', preference);
}

export function mapScale(fit: number, mode: MapScaling): number {
  if (mode === 'pixel') return fit >= 1 ? 1 : 1 / Math.ceil(1 / fit);
  if (mode === 'integer' && fit >= 1) return Math.floor(fit);
  return fit;
}

export function mapDisplaySize(width: number, height: number, availableWidth: number, availableHeight: number, mode: MapScaling, dpr = 1) {
  if (mode === 'stretch') return { width: availableWidth, height: availableHeight };
  if (mode === 'fit') {
    return availableWidth / width <= availableHeight / height
      ? { width: availableWidth, height: availableWidth * height / width }
      : { width: availableHeight * width / height, height: availableHeight };
  }
  const scale = mapScale(Math.min(availableWidth / width, availableHeight / height) * dpr, mode) / dpr;
  return { width: width * scale, height: height * scale };
}

export function clampSidebarWidth(width: number, viewportWidth: number) {
  return Math.round(Math.min(viewportWidth * .75, Math.max(160, width)));
}

export type InputMode = 'map' | 'macros' | 'chat' | 'window';
let mapInputMode: 'map' | 'macros' = 'map';
const modeText: Record<InputMode, TextKey> = { map: 'map', macros: 'mapMacros', chat: 'chat', window: 'window' };

export function setGameInputMode(mode: 'map' | 'macros') {
  mapInputMode = mode;
  if (shellReady) refreshInputMode();
}

function refreshInputMode() {
  const active = document.activeElement;
  const mapOnlyPopup = !!active?.closest?.('.win[data-map-only="1"]') &&
    !active.closest('input, textarea, select, [contenteditable]:not([contenteditable="false"]), iframe');
  const inputMode: InputMode = document.querySelector('.modal, dialog[open], #player-settings[open], #dm-settings-overlay.open:not(.dm-settings-floating), #dm-settings-overlay.open.dm-settings-focused') ? 'window'
    : active?.closest('#cmd, #chat-pane iframe') ? 'chat'
    : !mapOnlyPopup && active?.closest('iframe, .win, .modal, [data-shell-control]') ? 'window' : mapInputMode;
  const pill = $('input-mode');
  const label = text(modeText[inputMode]);
  if (pill.textContent !== label) pill.textContent = label;
  pill.title = text('inputMode', { mode: label });
  pill.setAttribute('aria-label', pill.title);
}

export type CanvasFallbackReason = 'gpu_unavailable' | 'software_webgl' | 'unsupported_scene' | 'render_error' | 'legacy_view';
export interface PlayerMetrics {
  backend?: string;
  fps?: number;
  drawnFps?: number;
  rttMs?: number | null;
  canvasFallback?: CanvasFallbackReason;
  gpuInfo?: GpuInfo;
  webgpuStatus?: WebGPUStatus;
}
let metrics: Omit<PlayerMetrics, 'rttMs'> = {};
let activeRenderer: RendererPreference = 'auto';
let smoothedRtt: number | null = null;
let performanceSample: PerformanceSample | undefined;

export function setPerformanceSample(sample?: PerformanceSample) {
  performanceSample = sample;
  updateDiagnostics();
  if (shellReady) renderPerformanceHud();
}

function renderPerformanceHud() {
  const hud = $('performance-hud');
  if (hud.hidden) return;
  const sample = performanceSample;
  const rtt = state === 'connected' ? smoothedRtt : null;
  const fps = sample ? Math.round(sample.fps) : (metrics.fps !== undefined ? Math.round(metrics.fps) : '—');
  const label = text('performanceReadout', {
    renderer: rendererName(metrics.backend),
    fps,
    draw: sample ? sample.drawMs.toFixed(1) : '—',
    frame: sample ? sample.frameMs.toFixed(1) : '—',
    rtt: rtt === null ? '—' : Math.round(rtt),
    downlink: sample ? sample.downlinkKB.toFixed(1) : '—',
  });
  if (hud.textContent !== label) hud.textContent = label;
}

export function latencyLevel(ms: number | null): 'unknown' | 'good' | 'warn' | 'lag' {
  return ms === null ? 'unknown' : ms < 100 ? 'good' : ms < 220 ? 'warn' : 'lag';
}

export function setPlayerMetrics(update: PlayerMetrics) {
  const { rttMs: ms, ...rendering } = update;
  if ('rttMs' in update) {
    smoothedRtt = ms == null || !Number.isFinite(ms) || ms < 0 ? null
      : smoothedRtt === null ? ms : smoothedRtt * .7 + ms * .3;
  }
  metrics = { ...metrics, ...rendering };
  if (shellReady) renderMetrics();
}

export function rendererName(backend?: string): string {
  if (backend === 'webgpu') return text('rendererWebGPU');
  if (backend === 'webgl') return text('rendererWebGL');
  if (backend === 'canvas') return text('rendererCanvas');
  return text('rendererUnknown');
}

export function webgpuStatusText(status: WebGPUStatus): string {
  const keys = { pending: 'wgPending', ready: 'wgReady', insecure: 'wgInsecure', noApi: 'wgNoApi',
    noAdapter: 'wgNoAdapter', software: 'wgSoftware', setupFailed: 'wgSetupFailed', firstFrameFailed: 'wgFirstFrame',
    deviceLost: 'wgLost', renderFailed: 'wgRenderFailed' } as const;
  const label = text(keys[status.state]);
  return status.detail ? label + ' · ' + status.detail : label;
}

function renderMetrics() {
  const badge = $('player-metrics');
  const renderer = rendererName(metrics.backend);
  const callbacks = text('callbackRate', { rate: metrics.fps === undefined ? '—' : Math.round(metrics.fps) });
  const draws = text('drawRate', { rate: metrics.drawnFps === undefined ? '—' : Math.round(metrics.drawnFps) });
  const ms = state === 'connected' ? smoothedRtt : null;
  const rtt = ms === null ? text('rttUnknown') : text('rtt', { ms: Math.round(ms) });
  const level = latencyLevel(ms);
  const levels = { good: 'latencyGood', warn: 'latencyWarn', lag: 'latencyLag' } as const;
  const summary = text('metrics', { renderer, callbacks, draws, rtt });
  const label = level === 'unknown' ? summary : `${summary} · ${text(levels[level])}`;
  const badgeText = `${renderer} · ${callbacks}`;
  if (badge.textContent !== badgeText) badge.textContent = badgeText;
  const latency = $('player-rtt');
  if (latency.textContent !== rtt) latency.textContent = rtt;
  const latencyClass = `latency ${level}`;
  if (latency.className !== latencyClass) latency.className = latencyClass;
  const latencyTitle = level === 'unknown' ? rtt : `${text(levels[level])} · ${rtt}`;
  if (latency.title !== latencyTitle) latency.title = latencyTitle;
  const reasons: Record<CanvasFallbackReason, TextKey> = {
    gpu_unavailable: 'canvasGpuUnavailable', software_webgl: 'canvasSoftwareWebGL',
    unsupported_scene: 'canvasUnsupportedScene',
    render_error: 'canvasRenderError', legacy_view: 'canvasLegacyView',
  };
  const gpu = metrics.gpuInfo;
  const gpuLabel = gpu ? text('activeGpu', {
    renderer: [rendererName(gpu.backend), gpu.renderer].filter(Boolean).join(' · '),
  }) : '';
  const fallback = metrics.backend === 'canvas' && activeRenderer !== 'canvas'
    ? text(metrics.canvasFallback ? reasons[metrics.canvasFallback] : 'canvasFallback') : '';
  // Canvas can be an explicit choice. Only describe software GPU rendering
  // when the WebGL adapter identified itself as such.
  const guidance = metrics.backend === 'canvas' ? fallback
    : gpu?.tier === 'software' ? text('gpuSoftware')
    : gpu?.tier === 'integrated' ? text('gpuIntegrated') : '';
  const diagnostics = $('gpu-diagnostics');
  const webgpu = metrics.webgpuStatus;
  const reason = webgpu && webgpu.state !== 'ready' ? 'WebGPU · ' + webgpuStatusText(webgpu) : '';
  const hideDiagnostics = !gpu && !reason && !guidance;
  const wasHidden = diagnostics.hidden;
  if (wasHidden !== hideDiagnostics) diagnostics.hidden = hideDiagnostics;
  const tier = gpu?.tier ?? 'unknown';
  if (!hideDiagnostics || !wasHidden) {
    const info = $('active-gpu');
    const tip = $('gpu-guidance');
    const selection = $('webgpu-status');
    const retryBtn = $('retry-webgpu');
    if (selection.textContent !== reason) selection.textContent = reason;
    const hideSelection = !reason;
    if (selection.hidden !== hideSelection) selection.hidden = hideSelection;
    const hideRetry = !webgpu || webgpu.state === 'pending' || webgpu.state === 'ready';
    if (retryBtn.hidden !== hideRetry) retryBtn.hidden = hideRetry;
    if (info.textContent !== gpuLabel) info.textContent = gpuLabel;
    if (tip.textContent !== guidance) tip.textContent = guidance;
    const hideTip = !guidance;
    if (tip.hidden !== hideTip) tip.hidden = hideTip;
    if (diagnostics.dataset.tier !== tier) diagnostics.dataset.tier = tier;
  }
  if (badge.dataset.tier !== tier) badge.dataset.tier = tier;
  const badgeTitle = [label, text('drawRateHint'), gpuLabel, guidance, reason].filter(Boolean).join('\n');
  if (badge.title !== badgeTitle) {
    badge.title = badgeTitle;
    badge.setAttribute('aria-label', badgeTitle);
  }
  renderPerformanceHud();
}

let currentSettings: PlayerSettings;
let gameOverlay: SettingsOverlay | undefined;
let diagnostics: HTMLElement | undefined;
export function gameSettingsOpen() { return gameOverlay?.isOpen === true; }
function updateDiagnostics() {
  if (!gameOverlay?.isOpen || !diagnostics) return;
  const live = readSummary();
  const fps = performanceSample ? Math.round(performanceSample.fps) + ' FPS' : '';
  diagnostics.textContent = [live.renderer, fps, live.fallback, live.quic, live.audio].filter(Boolean).join(' · ');
}
let shellReady = false;
let loginStatus: StatusProbe | null | undefined;
let loginPoll: AbortController | undefined;
let loginClosed = false;
let autoEntry: { enter: () => void; toggle?: HTMLInputElement } | undefined;
let loginNameError: TextKey | undefined;
let backdropPage: Document | undefined;

function updateLoginStatus() {
  const dot = $('server-dot'), label = $('server-state');
  if (!dot) return;
  if (loginClosed && autoEntry && !autoEntry.toggle) renderWaitingEntry();
  const join = document.getElementById('connect') as HTMLButtonElement | null;
  if (join && (loginClosed || join.dataset.waiting)) {
    join.disabled = loginClosed;
    if (loginClosed) join.dataset.waiting = 'true';
    else delete join.dataset.waiting;
    translatedText($('connect-label'), loginClosed && autoEntry?.toggle?.checked !== false ? 'admissionPending' : 'enter');
    const hint = document.getElementById('login-hint');
    if (hint) translatedText(hint, loginClosed ? 'admissionHint' : 'hint');
  }
  dot.className = loginClosed ? 'dot waiting' : loginStatus ? 'dot ok' : loginStatus === null ? 'dot bad' : 'dot';
  const segments = loginClosed ? [text(loginStatus?.admissionNotice ?? 'admissionWait')] : loginStatus
    ? [text('serverOnline'), loginStatus.players === null ? text('unknownPlayers') : text('players', { n: loginStatus.players }),
      text('httpTime', { ms: loginStatus.httpMs })]
    : [text(loginStatus === null ? 'offline' : 'connecting_http')];
  const message = segments.join(' · ');
  if (label.textContent !== message) label.textContent = message;
  $('server-name').textContent = loginStatus?.name ?? text('worldFallback');
  document.title = loginStatus?.name ? `${loginStatus.name} · DMRun` : 'DMRun';
  const bannerWrap = document.getElementById('server-banner-wrap');
  const bannerImg = document.getElementById('server-banner') as HTMLImageElement | null;
  if (bannerWrap && bannerImg) {
    const nextBanner = loginStatus?.bannerUrl;
    if (nextBanner && bannerImg.dataset.bannerFailed !== nextBanner) {
      if (bannerImg.dataset.bannerSrc !== nextBanner) {
        bannerImg.dataset.bannerSrc = nextBanner;
        bannerImg.onerror = () => {
          bannerImg.dataset.bannerFailed = nextBanner;
          bannerWrap.hidden = true;
        };
        bannerImg.onload = () => {
          if (bannerImg.dataset.bannerSrc === nextBanner) bannerWrap.hidden = false;
        };
        bannerImg.src = nextBanner;
      }
      bannerWrap.hidden = false;
    } else {
      if (!nextBanner) {
        delete bannerImg.dataset.bannerSrc;
        delete bannerImg.dataset.bannerFailed;
        if (typeof bannerImg.removeAttribute === 'function') bannerImg.removeAttribute('src');
        else bannerImg.src = '';
      }
      bannerWrap.hidden = true;
    }
  }
}

// Auto-login and authenticated entry share the existing status request.
// Only an explicit false closes entry. A network failure cannot clear it.
export function whenWorldOpens(enter: () => void) {
  if (!loginPoll || loginPoll.signal.aborted || (!loginClosed && loginStatus !== undefined)) {
    enter();
    return;
  }
  autoEntry = { enter };
  if (loginClosed) updateLoginStatus();
}

function tryAutomaticEntry(manual = false) {
  if (!autoEntry || loginClosed || (!manual && autoEntry.toggle?.checked === false)) return;
  const { enter } = autoEntry;
  autoEntry = undefined;
  enter();
}

function renderWaitingEntry() {
  const card = document.querySelector<HTMLElement>('#login-form, #login .auth-card');
  if (!card || !autoEntry) return;
  const heading = card.querySelector('h1');
  const status = card.querySelector('#server-meta');
  const languages = card.querySelector('#locale-seg')?.parentElement;
  if (!heading || !status || !languages) return;
  const choice = document.createElement('label');
  choice.className = 'auth-note auto-entry';
  const label = document.createElement('span');
  translatedText(label, 'admissionAuto');
  const toggle = autoEntry.toggle = document.createElement('input');
  toggle.type = 'checkbox';
  toggle.checked = true;
  choice.append(toggle, label);
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'primary';
  button.id = 'connect';
  const note = document.createElement('p');
  note.id = 'entry-choice';
  note.className = 'auth-note';
  note.setAttribute('role', 'status');
  toggle.setAttribute('aria-describedby', note.id);
  button.setAttribute('aria-describedby', 'server-state entry-choice');
  const title = document.createElement('span');
  title.id = 'connect-label';
  button.append(title);
  button.hidden = true;
  toggle.onchange = () => {
    button.hidden = toggle.checked;
    updateLoginStatus();
    if (toggle.checked) {
      delete note.dataset.i18n;
      note.textContent = '';
      tryAutomaticEntry();
    } else {
      translatedText(note, 'admissionManual');
    }
  };
  button.onclick = () => tryAutomaticEntry(true);
  card.replaceChildren(heading, status, languages, choice, note, button);
}

function pollLoginStatus(controller: AbortController) {
  const clock = document.defaultView?.setTimeout ? document.defaultView : globalThis;
  let timer: number | undefined;
  controller.signal.addEventListener('abort', () => clock.clearTimeout(timer), { once: true });
  const update = async () => {
    try {
      const result = await probeStatus({ signal: controller.signal });
      if (controller.signal.aborted) return;
      loginStatus = result;
      if (result.boot !== null) loginStatusBootAt = Date.now();
      loginClosed = result.admissionOpen === false;
    } catch {
      if (controller.signal.aborted) return;
      loginStatus = null;
    }
    updateLoginStatus();
    tryAutomaticEntry();
    if (!controller.signal.aborted) timer = clock.setTimeout(update, 5000);
  };
  updateLoginStatus();
  void update();
}

function updateAccounts(selected = '') {
  const select = $<HTMLSelectElement>('account-select');
  if (!select) return;
  const names = rememberedAccounts();
  const recent = store.get('name');
  if (recent && ckey(recent) && !names.some((name) => ckey(name) === ckey(recent))) names.unshift(recent);
  $('account-picker').hidden = !names.length;
  select.replaceChildren(new Option(text('chooseAccount'), ''), ...names.map((name) => new Option(name, name)));
  select.value = names.find((name) => ckey(name) === ckey(selected)) ?? '';
  $<HTMLButtonElement>('account-forget').disabled = !select.value;
}

export type ShellThemeMode = 'system' | 'light' | 'dark';
let activeShellThemeMode: ShellThemeMode = 'dark';
let themeWatcherWindow: Window | undefined;

function normalizeThemeMode(mode: string | null | undefined): ShellThemeMode {
  return mode === 'light' || mode === 'system' || mode === 'dark' ? mode : 'dark';
}

function resolveShellTheme(mode: ShellThemeMode): 'dark' | 'light' {
  if (mode === 'light') return 'light';
  if (mode === 'dark') return 'dark';
  const win = typeof document !== 'undefined' ? document.defaultView : undefined;
  const mm = win?.matchMedia ?? (typeof matchMedia === 'function' ? matchMedia : undefined);
  try {
    return mm?.('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  } catch {
    return 'dark';
  }
}

function ensureThemeMediaListener() {
  const win = typeof document !== 'undefined' ? document.defaultView ?? undefined : undefined;
  if (!win || themeWatcherWindow === win || typeof win.matchMedia !== 'function') return;
  try {
    const mq = win.matchMedia('(prefers-color-scheme: light)');
    const onChange = () => {
      if (activeShellThemeMode === 'system') applyShellTheme('system');
    };
    if (typeof mq.addEventListener === 'function') mq.addEventListener('change', onChange);
    else if (typeof mq.addListener === 'function') mq.addListener(onChange);
    themeWatcherWindow = win;
  } catch { /* matchMedia unsupported */ }
}

/** Apply Web client theme preference (`system` | `light` | `dark`, defaulting to `dark`). */
export function applyShellTheme(mode: string | null | undefined = store.get('theme')): 'dark' | 'light' {
  const normalized = normalizeThemeMode(mode);
  activeShellThemeMode = normalized;
  ensureThemeMediaListener();
  const effective = resolveShellTheme(normalized);
  if (typeof document !== 'undefined') {
    document.documentElement.dataset.theme = effective;
    document.documentElement.style.colorScheme = effective;
    for (const id of ['live-theme', 'login-theme']) {
      const select = document.getElementById(id) as HTMLSelectElement | null;
      if (select) select.value = normalized;
    }
  }
  return effective;
}

/** Persist and apply Web client theme preference (`system` | `light` | `dark`). */
export function setShellTheme(mode: ShellThemeMode): 'dark' | 'light' {
  const normalized = normalizeThemeMode(mode);
  store.set('theme', normalized);
  try {
    if (localStorage.getItem('dmrun-web-launcher:themeMode') !== null) {
      localStorage.setItem('dmrun-web-launcher:themeMode', JSON.stringify(normalized));
    }
  } catch { /* storage unavailable */ }
  return applyShellTheme(normalized);
}

/** Apply Web client style preference (`default` | `flat`). */
export function applyShellStyle(raw: string | null | undefined = store.get('themeStyle')): ThemeStyle {
  const style = applyThemeStyle(document, raw);
  const select = document.getElementById('live-style') as HTMLSelectElement | null;
  if (select) select.value = style;
  return style;
}

/** Persist and apply Web client style preference (`default` | `flat`). */
export function setShellStyle(raw: string): ThemeStyle {
  const style = applyShellStyle(raw);
  store.set('themeStyle', style);
  try {
    if (localStorage.getItem('dmrun-web-launcher:themeStyle') !== null) {
      localStorage.setItem('dmrun-web-launcher:themeStyle', JSON.stringify(style));
    }
  } catch { /* storage unavailable */ }
  return style;
}

let storageSyncWindow: Window | undefined;

function parseJsonString(raw: string | null): string | null {
  if (!raw) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    return typeof parsed === 'string' ? parsed : null;
  } catch {
    return raw;
  }
}

function ensureStorageSyncListener() {
  const win = typeof document !== 'undefined' ? document.defaultView ?? undefined : undefined;
  if (!win || storageSyncWindow === win || typeof win.addEventListener !== 'function') return;
  storageSyncWindow = win;
  win.addEventListener('storage', (event: StorageEvent) => {
    const k = event.key;
    if (k === null || k === 'dmrun-theme') {
      applyShellTheme(event.newValue ?? store.get('theme'));
    } else if (k === 'dmrun-web-launcher:themeMode') {
      const mode = parseJsonString(event.newValue);
      if (mode) applyShellTheme(mode);
    }
    if (k === null || k === 'dmrun-themeStyle') {
      applyShellStyle(event.newValue);
    } else if (k === 'dmrun-web-launcher:themeStyle') {
      applyShellStyle(parseJsonString(event.newValue));
    }
    if (k === null || k === 'dmrun-locale') {
      const next = event.newValue ?? store.get('locale');
      if (next) applyLocale(normalizeLocale(next, 'zh-Hans'), false);
    } else if (k === 'dmrun-web-launcher:locale') {
      const next = parseJsonString(event.newValue);
      if (next) applyLocale(normalizeLocale(next, 'zh-Hans'), false);
    }
    if (k === null || k === 'dmrun-settings.audio') {
      const audio = loadMixerSettings();
      if (shellReady && currentSettings) {
        currentSettings = { ...currentSettings, audio };
        renderSettings();
        const CustomEventCtor = (win as unknown as { CustomEvent?: typeof CustomEvent }).CustomEvent ?? CustomEvent;
        win.dispatchEvent(new CustomEventCtor<MixerSettings>('dmrun:mixer', { detail: audio }));
        notifySettings();
      }
    }
    if (k === null || k === 'dmrun-settings.quality') {
      if (shellReady && currentSettings) {
        const next = playerSettings();
        currentSettings = { ...currentSettings, quality: next.quality, display: { ...currentSettings.display, scaling: next.quality.scalingMode } };
        renderSettings();
        notifySettings();
      }
    }
    if (k === null || k === 'dmrun-settings.display' || k === 'dmrun-web-launcher:developerMode') {
      const display = loadDisplaySettings();
      applyUiScale(display.uiScale);
      if (shellReady && currentSettings) {
        currentSettings = { ...currentSettings, display: { ...display, scaling: currentSettings.quality.scalingMode } };
        activeRenderer = rendererPreference(new URLSearchParams(location.search), display.renderer);
        renderSettings();
        notifySettings();
      }
    }
  });
}

function ensureLangPopoverStyle() {
  if (typeof document === 'undefined' || typeof document.createElement !== 'function' || !document.head) return;
  if (document.getElementById('dmrun-lang-style')) return;
  const style = document.createElement('style');
  style.id = 'dmrun-lang-style';
  style.textContent = `
    .dmrun-lang-picker { position: relative; display: block; }
    .dmrun-lang-picker.segmented { display: block; padding: 0; border: 0; background: transparent; }
    .dmrun-lang-trigger { width: 100%; min-height: 40px; padding: 6px 12px; display: flex; align-items: center; gap: 8px;
      border-radius: 10px; border: 1px solid var(--line-2); background: var(--bg-2); color: var(--fg); cursor: pointer;
      transition: border-color .14s, background .14s, color .14s; }
    .dmrun-lang-trigger:hover, .dmrun-lang-trigger[aria-expanded="true"] { border-color: var(--accent); color: var(--fg); }
    .dmrun-lang-trigger svg { flex: none; color: var(--accent); }
    .dmrun-lang-label { flex: 1; text-align: start; font-weight: 550; }
    .dmrun-lang-caret { color: var(--muted); font-size: 11px; line-height: 1; }
    .dmrun-header-lang { display: inline-flex; align-items: center; }
    .dmrun-lang-menu { position: absolute; top: calc(100% + 5px); left: 0; min-width: 168px; width: 100%; z-index: 9500;
      display: grid; gap: 2px; padding: 4px; border-radius: 10px; background: var(--panel); border: 1px solid var(--line-2);
      box-shadow: var(--shadow-sm); }
    .dmrun-lang-menu.dmrun-lang-menu-right { left: auto; right: 0; width: max-content; min-width: 152px; }
    .dmrun-lang-item { width: 100%; min-height: 30px; padding: 5px 10px; border: 1px solid transparent; border-radius: 7px;
      background: transparent; color: var(--fg); font-size: 13px; text-align: start; cursor: pointer;
      display: flex; align-items: center; justify-content: space-between; gap: 8px;
      transition: background .12s, color .12s, border-color .12s; }
    .dmrun-lang-item:hover, .dmrun-lang-item:focus-visible { background: rgb(var(--accent-rgb) / .14); color: var(--fg); }
    .dmrun-lang-item[aria-checked="true"] { background: rgb(var(--accent-rgb) / .2); border-color: rgb(var(--accent-rgb) / .42); color: var(--accent); font-weight: 620; }
  `;
  document.head.append(style);
}

function wireLangDropdown(
  container: HTMLElement,
  trigger: HTMLButtonElement,
  menu: HTMLElement,
  onSelect: (loc: Locale) => void,
) {
  const close = () => {
    menu.hidden = true;
    trigger.setAttribute('aria-expanded', 'false');
  };
  const toggle = () => {
    const nextOpen = menu.hidden;
    menu.hidden = !nextOpen;
    trigger.setAttribute('aria-expanded', String(nextOpen));
  };
  trigger.onclick = (e) => {
    e.stopPropagation();
    toggle();
  };
  for (const opt of SUPPORTED_LOCALES) {
    const item = document.createElement('button');
    item.type = 'button';
    item.className = 'dmrun-lang-item';
    item.setAttribute('role', 'menuitemradio');
    item.dataset.locale = opt.code;
    item.lang = opt.code;
    item.textContent = opt.nativeName;
    item.setAttribute('aria-pressed', String(opt.code === locale));
    item.setAttribute('aria-checked', String(opt.code === locale));
    item.onclick = () => {
      close();
      onSelect(opt.code);
    };
    menu.append(item);
  }
  const onOutside = (e: Event) => {
    if (!container.isConnected) {
      document.removeEventListener('pointerdown', onOutside, true);
      document.removeEventListener('keydown', onKey, true);
      return;
    }
    if (!menu.hidden && !container.contains(e.target as Node)) close();
  };
  const onKey = (e: KeyboardEvent) => {
    if (!container.isConnected) {
      document.removeEventListener('pointerdown', onOutside, true);
      document.removeEventListener('keydown', onKey, true);
      return;
    }
    if (!menu.hidden && e.key === 'Escape') {
      e.preventDefault();
      close();
      trigger.focus();
    }
  };
  document.addEventListener('pointerdown', onOutside, true);
  document.addEventListener('keydown', onKey, true);
}

function upgradeLoginLocalePicker() {
  if (typeof document === 'undefined' || typeof document.createElement !== 'function') return;
  const seg = document.getElementById('locale-seg');
  if (!seg || seg.dataset.dmrunLangReady === '1') return;
  ensureLangPopoverStyle();
  seg.dataset.dmrunLangReady = '1';
  seg.classList.add('dmrun-lang-picker');
  const trigger = document.createElement('button');
  trigger.type = 'button';
  trigger.id = 'login-lang-btn';
  trigger.className = 'dmrun-lang-trigger';
  trigger.setAttribute('aria-haspopup', 'menu');
  trigger.setAttribute('aria-expanded', 'false');
  trigger.setAttribute('aria-controls', 'login-lang-menu');
  trigger.innerHTML = `${TRANSLATE_ICON_SVG}<span class="dmrun-lang-label" id="login-lang-label"></span><span class="dmrun-lang-caret" aria-hidden="true">▾</span>`;
  const menu = document.createElement('div');
  menu.id = 'login-lang-menu';
  menu.className = 'dmrun-lang-menu';
  menu.setAttribute('role', 'menu');
  menu.hidden = true;
  seg.replaceChildren(trigger, menu);
  wireLangDropdown(seg, trigger, menu, (next) => setLocale(next));
}

function mountHeaderLocalePicker() {
  if (typeof document === 'undefined' || typeof document.createElement !== 'function') return;
  if (document.getElementById('lang-btn')) return;
  const sidePrimary = document.getElementById('side-primary');
  if (!sidePrimary || typeof sidePrimary.insertBefore !== 'function') return;
  ensureLangPopoverStyle();
  const wrap = document.createElement('div');
  wrap.className = 'dmrun-lang-picker dmrun-header-lang';
  wrap.id = 'header-lang-picker';
  const trigger = document.createElement('button');
  trigger.type = 'button';
  trigger.id = 'lang-btn';
  trigger.className = 'icon-btn';
  trigger.setAttribute('aria-haspopup', 'menu');
  trigger.setAttribute('aria-expanded', 'false');
  trigger.setAttribute('aria-controls', 'lang-menu');
  trigger.innerHTML = TRANSLATE_ICON_SVG;
  const menu = document.createElement('div');
  menu.id = 'lang-menu';
  menu.className = 'dmrun-lang-menu dmrun-lang-menu-right';
  menu.setAttribute('role', 'menu');
  menu.hidden = true;
  wrap.append(trigger, menu);
  wireLangDropdown(wrap, trigger, menu, (next) => {
    setLocale(next);
    const live = document.getElementById('live-locale') as HTMLSelectElement | null;
    if (live) {
      ensureLocaleSelectOptions(live);
      live.value = next;
      const EventCtor = document.defaultView?.Event ?? Event;
      live.dispatchEvent(new EventCtor('change', { bubbles: true }));
    }
  });
  const anchor = document.getElementById('fullscreen') ?? document.getElementById('side-toggle');
  if (anchor && anchor.parentElement === sidePrimary) sidePrimary.insertBefore(wrap, anchor);
  else sidePrimary.append(wrap);
  syncLangPickers();
}

/** Initialize the shared login chrome while auth and server status are loading. */
export function initLoginBackdrop() {
  applyShellTheme();
  applyShellStyle();
  applyUiScale();
  ensureStorageSyncListener();
  if (backdropPage === document && loginPoll && !loginPoll.signal.aborted) return;
  loginPoll?.abort();
  backdropPage = document;
  const address = document.getElementById('login-address');
  if (address) address.textContent = document.location?.host || 'DMRun';
  const theme = document.getElementById('login-theme') as HTMLSelectElement | null;
  if (theme) theme.onchange = () => setShellTheme(normalizeThemeMode(theme.value));
  loginStatus = undefined;
  loginClosed = false;
  autoEntry = undefined;
  upgradeLoginLocalePicker();
  const saved = store.get('locale');
  const initialLocale = saved
    ? normalizeLocale(saved, 'zh-Hans')
    : normalizeLocale(typeof navigator !== 'undefined' ? navigator.language : null, 'en');
  setLocale(initialLocale);
  for (const button of document.querySelectorAll<HTMLButtonElement>('#locale-seg button')) {
    if (button.classList.contains('dmrun-lang-trigger') || button.classList.contains('dmrun-lang-item')) continue;
    button.onclick = () => setLocale(button.dataset.locale as Locale);
  }
  loginPoll = new AbortController();
  loginPoll.signal.addEventListener('abort', onLocaleChange(updateLoginStatus), { once: true });
  pollLoginStatus(loginPoll);
}

/** Show the quick-name form; play receives the chosen name and language. */
export function login(play: (key: string, locale: Locale) => void) {
  initLoginBackdrop();
  $('auth-progress').hidden = true;
  $('legacy-login').hidden = false;
  const key = $<HTMLInputElement>('key');
  const select = $<HTMLSelectElement>('account-select');
  key.value = store.get('name') ?? '';
  const showNameError = () => {
    $('key-error').textContent = loginNameError ? text(loginNameError) : '';
    key.setAttribute('aria-invalid', String(!!loginNameError));
  };
  const translate = () => {
    updateAccounts(select.value || key.value);
    showNameError();
  };
  const unlisten = onLocaleChange(translate);
  translate();
  key.focus();
  key.oninput = () => {
    loginNameError = undefined;
    showNameError();
    updateAccounts(key.value);
  };
  select.onchange = () => {
    if (select.value) {
      key.value = select.value;
      loginNameError = undefined;
      showNameError();
    }
    $<HTMLButtonElement>('account-forget').disabled = !select.value;
  };
  $('account-forget').onclick = () => {
    const selected = select.value;
    if (!selected) return;
    forgetAccount(selected);
    if (ckey(key.value) === ckey(selected)) key.value = '';
    loginNameError = undefined;
    showNameError();
    updateAccounts(key.value);
    key.focus();
  };
  const form = $<HTMLFormElement>('login-form');
  const composing = compositionGuard(key);
  let submitting = false;
  let imeSubmit = false;
  key.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' && e.keyCode !== 229) return;
    if (composing(e)) {
      // Keep the IME's native commit. Some engines also dispatch an implicit submit.
      imeSubmit = true;
      setTimeout(() => { imeSubmit = false; }, 0);
      return;
    }
    e.preventDefault();
    if (e.repeat) return;
    imeSubmit = false;
    form.requestSubmit();
  });
  form.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || composing(e)) return;
    const help = form.querySelector<HTMLDetailsElement>('.quick-help[open]');
    if (help?.contains(e.target as Node)) {
      help.open = false;
      help.querySelector('summary')?.focus();
    }
  });
  form.onsubmit = (e) => {
    e.preventDefault();
    if (submitting || loginClosed || composing() || imeSubmit) return;
    const name = key.value.trim();
    loginNameError = !name ? 'nameRequired' : !/[\p{Alphabetic}\p{Number}]/u.test(name) ? 'nameInvalid' : undefined;
    showNameError();
    if (loginNameError) { key.focus(); return; }
    submitting = true;
    const button = $<HTMLButtonElement>('connect');
    button.disabled = true;
    button.classList.add('busy');
    form.setAttribute('aria-busy', 'true');
    translatedText($('connect-label'), 'connecting_ws');
    unlisten();
    enterGame();
    play(name, locale);
    setTimeout(() => $('login')?.remove(), 400);
  };
}

export type DesktopSsoAction = 'entry' | 'login';
export type DesktopSsoRequest = { port: number; state: string; action: DesktopSsoAction; ts: number };

const DESKTOP_SSO_KEY = 'dmrun.desktop_sso';
const DESKTOP_SSO_TTL_MS = 600_000;
const DESKTOP_SSO_STATE_RE = /^[0-9a-fA-F]{16,128}$/;

function desktopSsoStorage(): Storage | null {
  try {
    if (typeof sessionStorage !== 'undefined') return sessionStorage;
    if (typeof document !== 'undefined' && document.defaultView) return document.defaultView.sessionStorage;
  } catch { /* SecurityError or storage unavailable */ }
  return null;
}

function parseDesktopSsoPort(raw: unknown): number | null {
  if (typeof raw === 'number') {
    return Number.isInteger(raw) && raw >= 1024 && raw <= 65535 ? raw : null;
  }
  if (typeof raw === 'string' && /^[1-9]\d{3,4}$/.test(raw)) {
    const port = Number(raw);
    return Number.isInteger(port) && port >= 1024 && port <= 65535 ? port : null;
  }
  return null;
}

function parseDesktopSsoState(raw: unknown): string | null {
  return typeof raw === 'string' && DESKTOP_SSO_STATE_RE.test(raw) ? raw : null;
}

function parseDesktopSsoAction(raw: unknown): DesktopSsoAction | null {
  if (raw === 'login') return 'login';
  if (raw === 'entry' || raw === null || raw === undefined || raw === '') return 'entry';
  return null;
}

export function clearDesktopSso(): void {
  try { desktopSsoStorage()?.removeItem(DESKTOP_SSO_KEY); } catch { /* storage unavailable */ }
}

export function getDesktopSso(): DesktopSsoRequest | null {
  const storage = desktopSsoStorage();
  if (!storage) return null;
  let raw: string | null;
  try { raw = storage.getItem(DESKTOP_SSO_KEY); } catch { return null; }
  if (raw === null) return null;
  try {
    const parsed = JSON.parse(raw) as Record<string, unknown> | null;
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      clearDesktopSso();
      return null;
    }
    const port = parseDesktopSsoPort(parsed.port);
    const state = parseDesktopSsoState(parsed.state);
    const action = parseDesktopSsoAction(parsed.action);
    const ts = typeof parsed.ts === 'number' && Number.isFinite(parsed.ts) ? parsed.ts : null;
    if (port === null || state === null || action === null || ts === null || ts <= 0 || Date.now() - ts > DESKTOP_SSO_TTL_MS) {
      clearDesktopSso();
      return null;
    }
    return { port, state, action, ts };
  } catch {
    clearDesktopSso();
    return null;
  }
}

export function takeDesktopSsoInitialAction(): DesktopSsoAction | null {
  const params = new URLSearchParams(location.search);
  const rawPort = params.get('desktop_sso_port');
  const rawState = params.get('desktop_sso_state');
  const rawAction = params.get('desktop_sso_action');
  if (rawPort === null && rawState === null && rawAction === null) return null;
  const port = parseDesktopSsoPort(rawPort);
  const state = parseDesktopSsoState(rawState);
  const action = parseDesktopSsoAction(rawAction);
  if (port === null || state === null || action === null) return null;
  const req: DesktopSsoRequest = { port, state, action, ts: Date.now() };
  let stored = false;
  try {
    const storage = desktopSsoStorage();
    if (storage) {
      storage.setItem(DESKTOP_SSO_KEY, JSON.stringify(req));
      stored = true;
    }
  } catch { /* SecurityError or storage unavailable */ }
  params.delete('desktop_sso_port');
  params.delete('desktop_sso_state');
  params.delete('desktop_sso_action');
  const nextSearch = params.toString();
  const nextUrl = location.pathname + (nextSearch ? '?' + nextSearch : '') + location.hash;
  const hist = typeof document !== 'undefined' ? document.defaultView?.history : globalThis.history;
  hist?.replaceState(hist.state, '', nextUrl);
  return stored ? action : null;
}

export function takeFeedbackReturn() {
  const fragment = new URLSearchParams(location.hash.slice(1));
  const code = fragment.get('sso-code');
  const error = fragment.get('sso-error');
  if (code === null && error === null) return;
  const history = document.defaultView!.history;
  history.replaceState(history.state, '', location.pathname + location.search);
  return { code, error };
}

export function takeHubPassportHandoff(): { passport: string; hubOrigin: string | null } | undefined {
  const rawHash = location.hash.startsWith('#') ? location.hash.slice(1) : location.hash;
  if (!rawHash) return;
  const fragment = new URLSearchParams(rawHash);
  const passport = fragment.get('dmrun_passport')?.trim() ?? '';
  if (!passport.startsWith('dmrp1.')) return;
  const hubOrigin = fragment.get('dmrun_hub')?.trim() || null;
  fragment.delete('dmrun_passport');
  fragment.delete('dmrun_hub');
  const remaining = fragment.toString();
  const history = document.defaultView?.history ?? globalThis.history;
  history?.replaceState(
    history.state,
    '',
    location.pathname + location.search + (remaining ? `#${remaining}` : ''),
  );
  return { passport, hubOrigin };
}

/**
 * Parse `?autoconnect=1&player=<name>` ONLY on loopback hostnames (`127.0.0.1`,
 * `localhost`, `[::1]`) so Live Mapping split-pane iframes join legacy/open local
 * servers immediately without exposing non-loopback origins to URL-triggered auto-join.
 */
export function resolveLoopbackAutoconnect(
  loc: Pick<Location, 'hostname' | 'search'>,
  fallbackLocale: Locale = locale,
): { player: string; locale: Locale } | null {
  const host = (loc?.hostname ?? '').trim().toLowerCase();
  if (host !== '127.0.0.1' && host !== 'localhost' && host !== '[::1]' && host !== '::1') {
    return null;
  }
  const params = new URLSearchParams(loc?.search ?? '');
  const flag = (params.get('autoconnect') ?? '').trim().toLowerCase();
  if (flag !== '1' && flag !== 'true') {
    return null;
  }
  const rawPlayer = (params.get('player') ?? '')
    .replace(/\s+/g, ' ')
    .replace(/[\u0000-\u001f\u007f]/g, '')
    .trim()
    .slice(0, 32);
  const player = /[\p{Alphabetic}\p{Number}]/u.test(rawPlayer) ? rawPlayer : 'Mapper';
  const rawLocale = params.get('locale');
  const resolvedLocale = rawLocale ? normalizeLocale(rawLocale, fallbackLocale) : fallbackLocale;
  return { player, locale: resolvedLocale };
}

export function autologin(next: Locale) {
  setLocale(next);
  $('login').remove();
  enterGame();
}

/** Switch the game shell into offline/archive replay playback without showing WebSocket connecting banners. */
export function enterReplay(name: string) {
  player = name;
  clearTimeout(entryNotice);
  cancelRecovery();
  banner = undefined;
  updateConnection('replay');
}

/** Switch from the login screen to the game layout. */
export function enterGame() {
  joinedBoot = loginStatus?.boot ?? null;
  joinedBootFreshAt = joinedBoot !== null ? loginStatusBootAt : 0;
  autoEntry = undefined;
  loginPoll?.abort();
  const overlay = $('login');
  if (overlay) {
    overlay.classList.add('leaving');
    overlay.inert = true;
  }
  $('game').classList.add('on');
  if (!shellReady) {
    currentSettings = playerSettings();
    const url = new URL(location.href);
    activeRenderer = rendererPreference(url.searchParams, currentSettings.display.renderer);
    setupPlayerControls();
    setupSidebar();
    guardShellInput(document, () => focusGameControl('view'));
    onLocaleChange(() => {
      renderControls();
      renderConnection();
      refreshInputMode();
      renderSettings();
      renderSidebarToggle();
    });
    shellReady = true;
  }
  $('view').focus({ preventScroll: true });
  updateConnection('connecting_ws');
  entryNotice = setTimeout(() => {
    if (state !== 'connecting_ws' && state !== 'entering_world') return;
    banner = { key: state };
    renderConnection();
  }, 900);
  rememberBoot();
}

function renderSettings() {
  const { audio, display } = currentSettings;
  for (const name of ['master', 'music', 'sfx', 'ambience'] as const) {
    const slider = $<HTMLInputElement>(`volume-${name}`);
    slider.value = String(Math.round(audio[name] * 100));
    $(`volume-${name}-value`).textContent = text('volumePercent', { value: slider.value });
  }
  $<HTMLInputElement>('mute-all').checked = audio.muted;
  $<HTMLSelectElement>('background-audio').value = audio.background;
  $<HTMLInputElement>('air-absorption').checked = audio.airAbsorption;
  $<HTMLInputElement>('smooth-gain').checked = audio.smoothGain;
  const quickMute = $<HTMLButtonElement>('quick-mute');
  const muteLabel = text(audio.muted ? 'quickUnmute' : 'quickMute');
  quickMute.title = muteLabel;
  quickMute.setAttribute('aria-label', muteLabel);
  quickMute.setAttribute('aria-pressed', String(audio.muted));
  $<HTMLSelectElement>('renderer-pref').value = display.renderer;
  const quality = currentSettings.quality;
  $<HTMLSelectElement>('quality-preset').value = quality.preset;
  for (const key of selectKeys) {
    const select = $<HTMLSelectElement>(key === 'scalingMode' ? 'map-scaling' : `quality-${key}`);
    if (key === 'resolutionScale' || key === 'fpsLimit') {
      const value = quality[key];
      if (select.options && !Array.from(select.options).some(option => option.value === value)) {
        const option = document.createElement('option');
        option.value = option.textContent = value;
        select.append(option);
      }
    }
    select.value = quality[key];
  }
  for (const key of toggles) $<HTMLInputElement>(`quality-${key}`).checked = quality[key];
  const rendererChanged = display.renderer !== activeRenderer;
  const rendererNote = $('renderer-note');
  const applyRenderer = $<HTMLButtonElement>('apply-renderer');
  rendererNote.hidden = !rendererChanged;
  applyRenderer.hidden = !rendererChanged;
  if (rendererChanged && !$('renderer-pref').closest('.dm-settings-miss')) {
    rendererNote.classList.remove('dm-settings-miss');
    applyRenderer.classList.remove('dm-settings-miss');
  }
  $('game').dataset.scaling = display.scaling;
  applyUiScale(display.uiScale);
  document.documentElement.classList.toggle('no-interface-motion', !display.interfaceMotion);
  for (const key of displayToggleKeys) {
    const input = document.getElementById(displayToggles[key]) as HTMLInputElement | null;
    if (input) input.checked = display[key];
  }
  $('performance-hud').hidden = !display.performanceHud;
  const devMode = display.developerMode;
  const metricsBadge = document.getElementById('player-metrics');
  if (metricsBadge) metricsBadge.hidden = !devMode;
  const btnTel = document.getElementById('btn-telemetry');
  if (btnTel) btnTel.hidden = !(devMode || btnTel.getAttribute?.('aria-pressed') === 'true');
  const btnInsp = document.getElementById('btn-inspector');
  if (btnInsp) btnInsp.hidden = !(devMode || btnInsp.getAttribute?.('aria-pressed') === 'true');
  renderPerformanceHud();
}

function setupPlayerControls() {
  const setAudio = (audio: MixerSettings) => {
    currentSettings = { ...currentSettings, audio: saveMixerSettings(audio) };
    renderSettings();
    window.dispatchEvent(new CustomEvent<MixerSettings>('dmrun:mixer', { detail: currentSettings.audio }));
    notifySettings();
  };
  const setDisplay = (display: DisplaySettings) => {
    currentSettings = { ...currentSettings, display: saveDisplaySettings(display) };
    activeRenderer = rendererPreference(new URLSearchParams(location.search), display.renderer);
    renderSettings();
    notifySettings();
  };
  for (const name of ['master', 'music', 'sfx', 'ambience'] as const) {
    const input = $<HTMLInputElement>(`volume-${name}`);
    input.oninput = () => setAudio({ ...currentSettings.audio, [name]: input.valueAsNumber / 100 });
  }
  const mute = $<HTMLInputElement>('mute-all');
  mute.onchange = () => setAudio({ ...currentSettings.audio, muted: mute.checked });
  const background = $<HTMLSelectElement>('background-audio');
  background.onchange = () => setAudio({ ...currentSettings.audio, background: background.value as BackgroundAudio });
  const absorption = $<HTMLInputElement>('air-absorption');
  absorption.onchange = () => setAudio({ ...currentSettings.audio, airAbsorption: absorption.checked });
  const smoothGain = $<HTMLInputElement>('smooth-gain');
  smoothGain.onchange = () => setAudio({ ...currentSettings.audio, smoothGain: smoothGain.checked });
  $('quick-mute').onclick = () => setAudio({ ...currentSettings.audio, muted: !currentSettings.audio.muted });
  const themeSelect = document.getElementById('live-theme') as HTMLSelectElement | null;
  if (themeSelect) {
    applyShellTheme();
    themeSelect.onchange = () => {
      setShellTheme(normalizeThemeMode(themeSelect.value));
    };
  }
  const styleSelect = document.getElementById('live-style') as HTMLSelectElement | null;
  if (styleSelect) {
    applyShellStyle();
    styleSelect.onchange = () => setShellStyle(styleSelect.value);
  }
  const uiScaleSelect = document.getElementById('ui-scale') as HTMLSelectElement | null;
  if (uiScaleSelect) {
    applyUiScale(currentSettings.display.uiScale);
    uiScaleSelect.onchange = () => {
      setDisplay({ ...currentSettings.display, uiScale: normalizeUiScale(uiScaleSelect.value) });
    };
  }
  ensureStorageSyncListener();
  ensureLocaleSelectOptions(document.getElementById('live-locale') as HTMLSelectElement | null);
  mountHeaderLocalePicker();
  const renderer = $<HTMLSelectElement>('renderer-pref');
  renderer.onchange = () => {
    const url = new URL(location.href);
    if (url.searchParams.has('renderer')) {
      url.searchParams.delete('renderer');
      history.replaceState(history.state, '', url);
    }
    setDisplay({ ...currentSettings.display, renderer: renderer.value as RendererPreference });
  };
  for (const key of displayToggleKeys) {
    const input = document.getElementById(displayToggles[key]) as HTMLInputElement | null;
    if (input) input.onchange = () => setDisplay({ ...currentSettings.display, [key]: input.checked });
  }
  const setQuality = (quality: GraphicsQuality) => {
    if (quality === currentSettings.quality) return;
    const url = new URL(location.href);
    if (url.searchParams.has('graphics')) {
      url.searchParams.delete('graphics');
      window.history.replaceState(window.history.state, '', url);
    }
    const display = currentSettings.display.scaling === quality.scalingMode ? currentSettings.display
      : saveDisplaySettings({ ...currentSettings.display, scaling: quality.scalingMode });
    currentSettings = { ...currentSettings, display, quality: saveQuality(quality) };
    renderSettings();
    notifySettings();
  };
  const preset = $<HTMLSelectElement>('quality-preset');
  preset.onchange = () => {
    const name = namedPreset(preset.value);
    setQuality(name ? applyQualityPreset(currentSettings.quality, name) : { ...currentSettings.quality, preset: 'custom' });
  };
  for (const key of selectKeys) {
    const input = $<HTMLSelectElement>(key === 'scalingMode' ? 'map-scaling' : `quality-${key}`);
    input.onchange = () => setQuality(overrideQuality(currentSettings.quality, key, input.value));
  }
  for (const key of toggles) {
    const input = $<HTMLInputElement>(`quality-${key}`);
    input.onchange = () => setQuality(overrideQuality(currentSettings.quality, key, input.checked));
  }
  $('apply-renderer').onclick = () => rejoin(player, currentSettings.display.renderer);
  $('toast-login').onclick = backToLogin;
  document.addEventListener('keydown', e => {
    if (e.key !== 'Tab' || !banner?.action || e.shiftKey || e.ctrlKey || e.metaKey || e.altKey ||
        e.defaultPrevented || isCompositionKey(e) || (e.target !== $('view') && e.target !== document.body) ||
        document.querySelector('.modal, dialog[open], #player-settings[open], #dm-settings-overlay.open:not(.dm-settings-floating), #dm-settings-overlay.open.dm-settings-focused')) return;
    e.preventDefault();
    $('toast-action').focus();
  });
  const authAccount = document.getElementById('auth-account');
  const settingsSession = document.getElementById('settings-session');
  const settingsSignout = document.getElementById('settings-signout') as HTMLButtonElement | null;
  if (settingsSignout) settingsSignout.onclick = backToLogin;
  if (settingsSession) settingsSession.hidden = !!authAccount && authAccount.hidden === false;
  const renderFullscreen = () => {
    const button = $('fullscreen');
    labelControl(button, document.fullscreenElement ? 'exitFullscreen' : 'fullscreen');
    button.setAttribute('aria-pressed', String(!!document.fullscreenElement));
  };
  document.addEventListener('fullscreenchange', renderFullscreen);
  renderFullscreen();
  $('fullscreen').onclick = () => {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {});
    else void document.documentElement.requestFullscreen().catch(() => {});
  };
  const settings = $<HTMLDetailsElement>('player-settings');
  const openSettings = () => {
    if (!gameOverlay) {
      const sections: Partial<Record<SettingsSectionFilter, HTMLElement[]>> = {};
      const add = (tab: SettingsSectionFilter, ...ids: string[]) => {
        sections[tab] = ids.map(id => {
          const element = $(id);
          const row = element.closest('label');
          if (!row) return element;
          row.className = element.getAttribute('type') === 'checkbox' ? 'dm-setting-check' : 'dm-setting-row';
          return row;
        });
      };
      add('display', 'renderer-pref', 'renderer-note', 'apply-renderer', 'quality-resolutionScale', 'quality-giQuality');
      add('general', 'settings-session');
      add('audio', 'air-absorption', 'smooth-gain');
      add('gameplay', 'pixel-movement', 'click-ripples', 'interface-motion');
      add('telemetry', 'performance-hud-pref', 'gpu-diagnostics');
      diagnostics = document.createElement('p');
      diagnostics.id = 'game-diagnostics';
      sections.telemetry!.push(diagnostics);
      gameOverlay = new SettingsOverlay({
        mount: document.body, isNative: false, allowFloating: true, locale,
        webGame(section, card) {
          const rows = sections[section];
          if (!rows || !rows.length || rows[0].parentElement === card) return;
          if (section === 'display') card.prepend(...rows);
          else card.append(...rows);
        },
        callbacks: {
          onSaveSsoProviders() {}, onSaveDirectoryMirrors() {}, onSetTelemetryStream() {},
          onThemeChange: setShellTheme,
          onLocaleChange(next) {
            const live = $<HTMLSelectElement>('live-locale');
            live.value = next;
            live.dispatchEvent(new window.Event('change'));
          },
          onUpdateSettings(patch) {
            const p = patch as Partial<SettingsOverlayState>;
            const audio = p.audio;
            const r = p.render;
            if (p.themeStyle !== undefined) setShellStyle(p.themeStyle);
            const gameplay = { ...currentSettings.gameplay };
            if (audio?.spatialAcoustics !== undefined) gameplay.spatialAcoustics = audio.spatialAcoustics;
            if (audio?.occlusionStrength !== undefined) gameplay.occlusionStrength = audio.occlusionStrength;
            if (audio) {
              try { localStorage.setItem('dmrun-settings.gameplay', JSON.stringify(gameplay)); } catch { /* storage unavailable */ }
              currentSettings = { ...currentSettings, gameplay };
            }
            if (audio) {
              const next = { ...currentSettings.audio };
              for (const bus of ['master', 'music', 'sfx', 'ambience'] as const)
                if (audio[bus] !== undefined) next[bus] = audio[bus];
              next.background = audio.backgroundAudio ?? next.background;
              next.muted = audio.muted ?? next.muted;
              setAudio(next);
            }
            if (p.uiScale !== undefined || p.developerMode !== undefined || p.preferBinaryView !== undefined ||
                r?.smoothCamera !== undefined || r?.fogOfWar !== undefined) {
              const d = currentSettings.display;
              setDisplay({ ...d, uiScale: p.uiScale === undefined ? d.uiScale : normalizeUiScale(Math.round(p.uiScale * 100)),
                developerMode: p.developerMode ?? d.developerMode, preferBinaryView: p.preferBinaryView ?? d.preferBinaryView,
                cameraSmoothing: r?.smoothCamera ?? d.cameraSmoothing, sightShade: r?.fogOfWar ?? d.sightShade });
            }
            if (r) {
              const name = namedPreset(r.preset);
              let q = name ? applyQualityPreset(currentSettings.quality, name) : currentSettings.quality;
              if (!name) {
                for (const key of ['antiAliasing', 'sharpening', 'bloom', 'tonemap', 'smoothLighting', 'giIntensity', 'dustDensity',
                  'hidpiMaptext', 'atmosphere', 'reducePlaneFilters'] as const) q = overrideQuality(q, key, r[key]);
                q = overrideQuality(q, 'scalingMode', r.mapScaling);
                q = overrideQuality(q, 'gi2d', r.radianceCascades);
                q = overrideQuality(q, 'volumetric', r.volumetricBeams ?? r.volumetric_beams);
                if (r.vsync !== undefined || r.maxFps !== undefined)
                  q = overrideQuality(q, 'fpsLimit', r.vsync ? 'vsync' : r.maxFps ? String(r.maxFps) : 'uncapped');
              }
              setQuality(q);
            }
          },
          onClose: refreshInputMode,
        },
      });
    }
    const { display: d, audio, gameplay, quality: q } = currentSettings;
    gameOverlay.applySettingsState({
      locale, themeMode: activeShellThemeMode, themeStyle: normalizeThemeStyle(document.documentElement.dataset.style), uiScale: d.uiScale / 100, developerMode: d.developerMode,
      preferBinaryView: d.preferBinaryView,
      render: { ...q, resolutionScale: parseFloat(q.resolutionScale) / 100 || 1, smoothCamera: d.cameraSmoothing,
        fogOfWar: d.sightShade, radianceCascades: q.gi2d, vsync: q.fpsLimit === 'vsync', maxFps: Number(q.fpsLimit) || 0 },
      audio: { ...audio, backgroundAudio: audio.background, spatialAcoustics: gameplay.spatialAcoustics,
        occlusionStrength: gameplay.occlusionStrength },
    });
    gameOverlay.open();
    updateDiagnostics();
    refreshInputMode();
  };
  settings.querySelector('summary')?.addEventListener('click', event => {
    event.preventDefault();
    openSettings();
  });
  document.addEventListener('keydown', e => {
    if (!isSettingsShortcut(e) || document.querySelector('.modal, dialog[open], .dm-cselect-menu, .map-context')) return;
    e.preventDefault();
    e.stopPropagation();
    if (gameOverlay?.isOpen) gameOverlay.close();
    else openSettings();
  }, true);
  const composing = compositionGuard(settings);
  settings.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || composing(e) || !settings.open) return;
    e.preventDefault();
    settings.open = false;
    settings.querySelector('summary')?.focus();
  });
  const closeSettingsOutside = (event: Event) => {
    if (settings.open && !event.composedPath().includes(settings)) settings.open = false;
  };
  document.addEventListener('pointerdown', closeSettingsOutside, { capture: true });
  document.addEventListener('focusin', event => {
    closeSettingsOutside(event);
    refreshInputMode();
  });
  document.addEventListener('focusout', () => setTimeout(refreshInputMode, 0));
  window.addEventListener('blur', () => setTimeout(() => {
    if (document.activeElement?.closest('iframe')) settings.open = false;
    refreshInputMode();
  }));
  window.addEventListener('focus', refreshInputMode);
  setupControlsHelp();
  refreshInputMode();
  renderSettings();
}

type SummaryReader = () => { renderer?: string; requested?: string; fallback?: string; audio?: string; quic?: string };
let readSummary: SummaryReader = () => ({});
export function setSummaryReader(reader: SummaryReader) { readSummary = reader; }

function setupControlsHelp() {
  const dialog = $<HTMLDialogElement>('controls-help');
  const button = $('help-toggle');
  const closeButton = $('help-close');
  const composing = compositionGuard(document.documentElement);
  const resetSummary = bindDiagnosticSummary(dialog, () => {
    const { display, quality, audio } = currentSettings;
    const runtime = readSummary();
    return {
      client: 'web', connected: state === 'connected', fullscreen: !!document.fullscreenElement,
      theme: document.documentElement.dataset.theme, width: window.innerWidth, density: window.devicePixelRatio,
      uiScale: display.uiScale / 100, scaling: quality.scalingMode, resolution: quality.resolutionScale, preset: quality.preset,
      renderer: runtime.renderer ?? metrics.backend, requested: runtime.requested ?? activeRenderer,
      fallback: runtime.fallback ?? metrics.canvasFallback, chatOwnedByGame: $('cmdbar').hidden,
      audio: runtime.audio, muted: audio.muted, master: audio.master, background: audio.background,
      music: audio.music, sfx: audio.sfx, ambience: audio.ambience,
    };
  });
  const toggle = (show: boolean) => {
    if (show === dialog.open) return;
    if (show) {
      if (document.querySelector('.modal, dialog[open]')) return;
      button.setAttribute('aria-expanded', 'true');
      dialog.showModal();
      renderControls();
    } else {
      resetSummary();
      dialog.close();
      button.setAttribute('aria-expanded', 'false');
    }
    refreshInputMode();
  };
  button.onclick = () => toggle(true);
  closeButton.onclick = () => toggle(false);
  dialog.addEventListener('cancel', event => {
    event.preventDefault();
    if (!resetSummary(true)) toggle(false);
  });
  dialog.addEventListener('click', event => {
    if (event.target === dialog) toggle(false);
  });
  document.addEventListener('keydown', event => {
    if (composing(event) || event.defaultPrevented) return;
    const inGame = !!document.getElementById('game')?.classList.contains('on');
    const helpKey = event.key === 'F1' && !event.altKey && !event.ctrlKey && !event.shiftKey && !event.metaKey && (!inGame || dialog.open);
    if (!helpKey && !(event.key === 'Escape' && dialog.open)) return;
    if (helpKey && !dialog.open && document.querySelector('.modal, dialog[open]')) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat && !(event.key === 'Escape' && resetSummary(true))) toggle(!dialog.open);
  }, { capture: true });
}

interface GameControls {
  macros: ReadonlyMap<string, ActiveMacro>;
  popup: 'click' | 'shift' | 'off';
  developerMode?: boolean;
}
let readControls: () => GameControls = () => ({ macros: new Map(), popup: 'click' });
export function setControlsReader(reader: () => GameControls) { readControls = reader; }

export function renderControls() {
  const dialog = document.getElementById('controls-help') as HTMLDialogElement | null;
  if (!dialog?.open) return;
  const { macros, popup, developerMode } = readControls();
  const any = macros.has('ANY');
  const free = (key: string) => !any && !macros.has(key) && !macros.has(key + '+UP');
  const moves = (key: string) => free(key) || !any && !!directionCommand(macros.get(key)?.command ?? '');

  const [letters, arrows] = $('controls-move').querySelectorAll('kbd');
  letters.textContent = ['W', 'A', 'S', 'D'].filter(moves).join('');
  arrows.textContent = ARROW_KEYS.filter(moves).map(keyLabel).join(' ');
  for (const keys of [letters, arrows]) keys.hidden = !keys.textContent;
  $('controls-move').hidden = letters.hidden && arrows.hidden;
  const walk = document.getElementById('controls-walk');
  if (walk) {
    const walkKeys = ['W', 'A', 'S', 'D'].filter(free).join('');
    const walkLetters = walk.querySelectorAll('kbd')[1];
    if (walkLetters) walkLetters.textContent = walkKeys;
    walk.hidden = !free('ALT') || !walkKeys;
  }
  $('controls-popup').hidden = popup === 'off';
  $('controls-popup-shift').hidden = popup !== 'shift';

  for (const row of dialog.querySelectorAll<HTMLElement>('[data-own-key]')) {
    const { ownKey = '', spareKey } = row.dataset;
    // F11 goes to the game only when it is bound by name
    const taken = macros.has(ownKey) || (any && ownKey !== 'F11');
    const spareTaken = !spareKey || macros.has(spareKey.toUpperCase());
    row.querySelector('kbd')!.textContent = taken && spareKey ? spareKey : ownKey;
    row.hidden = (taken && spareTaken) || (row.hasAttribute('data-developer') && !developerMode);
  }

  const rows = any ? [] : gameBindings(macros, moves);
  $('controls-game').hidden = !any && !rows.length;
  $('controls-note').hidden = !any;
  $('controls-macros').replaceChildren(...rows);
}

const ARROW_KEYS = ['NORTH', 'WEST', 'SOUTH', 'EAST'];

function macroCommandText(command: string | undefined): string {
  return command ? skinCommandLines(command).join('; ') : '';
}

function gameBindings(macros: GameControls['macros'], moves: (key: string) => boolean): HTMLElement[] {
  const rows: HTMLElement[] = [];
  for (const [name, macro] of macros) {
    const release = name.endsWith('+UP');
    const press = release ? name.slice(0, -3) : name;
    if (!press) continue;
    const commandText = macroCommandText(macro.command);
    if (!commandText || (release && macroCommandText(macros.get(press)?.command))) continue;
    if (['W', 'A', 'S', 'D', ...ARROW_KEYS].includes(press) && moves(press)) continue;
    const match = /^((?:(?:ALT|CTRL|SHIFT)\+)*)(.+)$/s.exec(press);
    if (!match) continue;
    const [, held, key] = match;
    const row = document.createElement('div');
    row.className = 'controls-row';
    const term = document.createElement('dt');
    const command = document.createElement('code');
    command.textContent = commandText.replaceAll('[[*]]', key);
    term.append(command);
    const description = document.createElement('dd');
    const label = document.createElement('kbd');
    label.textContent = [...held.split('+').slice(0, -1), key].map(keyLabel).join('+');
    description.append(label);
    if (release) description.append(' ' + text('controlsRelease'));
    row.append(term, description);
    rows.push(row);
  }
  return rows;
}

const KEY_LABELS: Record<string, string> = {
  NORTH: '\u2191', WEST: '\u2190', SOUTH: '\u2193', EAST: '\u2192',
  NORTHWEST: 'Home', SOUTHWEST: 'End', NORTHEAST: 'Page Up', SOUTHEAST: 'Page Down',
  RETURN: 'Enter', BACK: 'Backspace', ESCAPE: 'Esc',
  ADD: 'Numpad +', SUBTRACT: 'Numpad -', MULTIPLY: 'Numpad *', DIVIDE: 'Numpad /', DECIMAL: 'Numpad .',
};

function keyLabel(name: string): string {
  return KEY_LABELS[name] ?? (/^F\d+$/.test(name) ? name : name.charAt(0) + name.slice(1).toLowerCase().replace(/\d+$/, ' $&'));
}

function renderSidebarToggle() {
  const closed = $('side').classList.contains('collapsed');
  const toggle = $('side-toggle');
  toggle.setAttribute('aria-expanded', String(!closed));
  toggle.title = text(closed ? 'sidebarShow' : 'sidebarHide');
  toggle.setAttribute('aria-label', toggle.title);
}

let pickPanel: ((panel: string) => void) | undefined;
let collapseSidebar: ((closed: boolean) => void) | undefined;
let activateStatusPanel: (() => void) | undefined;
let resizeSidebar: ((width: number) => void) | undefined;

export function showInitialStatusPanel() { activateStatusPanel?.(); }

export function setSkinSidebarWidth(width: number) {
  resizeSidebar?.(width);
}

export function revealDockedPanel(panel: 'chat' | 'stat') {
  collapseSidebar?.(false);
  if (innerWidth <= 900) pickPanel?.(panel);
}

export function focusGameControl(id: 'view' | 'cmd') {
  if (id === 'cmd') revealDockedPanel('chat');
  else if (innerWidth <= 900) pickPanel?.('map');
  $(id).focus({ preventScroll: true });
}

function setupSidebar() {
  const side = $('side'), stat = $('stat-pane'), verbs = $('verbs');
  const vertical = $('vsplit'), horizontal = $('hsplit');
  const storedWidth = Number(store.get('sideWidth'));
  let preferredWidth = Number.isFinite(storedWidth) && storedWidth > 0 ? storedWidth : 460;
  const clampSplit = (pct: number) => Math.round(Math.max(12, Math.min(80, pct)));
  const setWidth = () => {
    const width = clampSidebarWidth(preferredWidth, innerWidth);
    const max = Math.round(innerWidth * .75);
    side.style.width = `${width}px`;
    vertical.setAttribute('aria-valuenow', String(width));
    vertical.setAttribute('aria-valuemin', String(Math.min(160, max)));
    vertical.setAttribute('aria-valuemax', String(max));
  };
  const resizeWidth = (width: number) => {
    preferredWidth = clampSidebarWidth(width, innerWidth);
    setWidth();
  };
  resizeSidebar = resizeWidth;
  const setSplit = (pct: number) => {
    stat.style.flexBasis = `${clampSplit(pct)}%`;
    horizontal.setAttribute('aria-valuenow', String(clampSplit(pct)));
  };
  setWidth();
  const storedSplit = Number(store.get('statSplit'));
  setSplit(Number.isFinite(storedSplit) && storedSplit > 0 ? storedSplit : 38);
  window.addEventListener('resize', setWidth);
  const collapse = (closed: boolean) => {
    const moveFocus = closed && side.contains(document.activeElement);
    side.classList.toggle('collapsed', closed);
    $('game').classList.toggle('side-collapsed', closed);
    for (const id of ['stat-pane', 'chat-pane', 'cmdbar']) $(id).inert = closed;
    if (closed) {
      $<HTMLDetailsElement>('player-settings').open = false;
      if (moveFocus) $('side-toggle').focus({ preventScroll: true });
    }
    renderSidebarToggle();
  };
  collapseSidebar = collapse;
  collapse(store.get('sideCollapsed') === '1');
  $('side-toggle').onclick = () => {
    const closed = !side.classList.contains('collapsed');
    collapse(closed);
    $('side-toggle').focus({ preventScroll: true });
    store.set('sideCollapsed', closed ? '1' : '0');
  };

  const drag = (el: HTMLElement, move: (e: PointerEvent) => void, done: () => void) => {
    el.onpointerdown = (e) => {
      if (e.button !== 0 || el.classList.contains('dragging')) return;
      e.preventDefault();
      el.focus({ preventScroll: true });
      el.setPointerCapture(e.pointerId);
      el.classList.add('dragging');
      document.body.classList.add('splitting');
      el.onpointermove = (ev) => { if (ev.pointerId === e.pointerId) move(ev); };
      el.onlostpointercapture = () => {
        el.onpointermove = null;
        el.classList.remove('dragging');
        document.body.classList.remove('splitting');
        done();
      };
    };
  };
  const saveWidth = () => store.set('sideWidth', String(preferredWidth));
  const saveSplit = () => store.set('statSplit', String(parseFloat(stat.style.flexBasis)));
  drag(vertical, (e) => resizeWidth(innerWidth - e.clientX - 3), saveWidth);
  drag(horizontal, (e) => {
    const panes = $('side-panes').getBoundingClientRect();
    if (panes.height > 0) setSplit((e.clientY - panes.top) / panes.height * 100);
  }, saveSplit);
  vertical.onkeydown = (e) => {
    if (isCompositionKey(e) || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight')) return;
    e.preventDefault();
    resizeWidth(side.offsetWidth + (e.key === 'ArrowLeft' ? 16 : -16));
    saveWidth();
  };
  horizontal.onkeydown = (e) => {
    if (isCompositionKey(e) || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return;
    e.preventDefault();
    setSplit(parseFloat(stat.style.flexBasis) + (e.key === 'ArrowDown' ? 4 : -4));
    saveSplit();
  };

  const tabs = [...document.querySelectorAll<HTMLButtonElement>('#side-tabs button')];
  let selectedByPlayer = false;
  let statusOpened = false;
  const pick = (panel: string) => {
    side.dataset.panel = panel;
    $('game').dataset.panel = panel;
    for (const tab of tabs) tab.setAttribute('aria-pressed', String(tab.dataset.panel === panel));
  };
  pickPanel = pick;
  activateStatusPanel = () => {
    if (statusOpened) return;
    statusOpened = true;
    if (innerWidth <= 900 && !selectedByPlayer && side.dataset.panel === 'map' && !side.classList.contains('collapsed')) pick('stat');
  };
  const update = () => {
    const browsers = stat.querySelectorAll<HTMLElement>('.docked-stat');
    const hasStat = !!stat.querySelector('#stat-tabs:not(:empty), #stat-body:not(:empty)')
      || [...browsers].some(browser => browser.style.display !== 'none');
    const hasVerbs = !!verbs.childElementCount && verbs.style.display !== 'none';
    $<HTMLButtonElement>('side-tab-stat').hidden = !hasStat;
    $<HTMLButtonElement>('side-tab-verbs').hidden = !hasVerbs;
    if ((side.dataset.panel === 'stat' && !hasStat) || (side.dataset.panel === 'verbs' && !hasVerbs)) pick('chat');
  };
  for (const tab of tabs) tab.onclick = () => {
    selectedByPlayer = true;
    const panel = tab.dataset.panel!;
    pick(panel);
    if (panel === 'map') $('view').focus({ preventScroll: true });
  };
  new MutationObserver(update).observe(stat, { childList: true, subtree: true, attributes: true, attributeFilter: ['style'] });
  pick('map');
  update();
}
