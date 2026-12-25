import { hudSettings, updateHud } from './hud-settings.js';
import type { AcousticMode } from './acoustic-hud.js';
import { choices, MAX_GI_INTENSITY, namedPreset, overrideQuality, qualityPreset, resolutionFactor, type GraphicsQuality } from './graphics-quality.js';
// Full WebView Slide-Over Settings & Hardware Telemetry Overlay Drawer.
// Replaces the legacy egui SettingsDrawerState completely so native-client
// never hides the WebView to expose egui. Works in both Native (Launcher &
// In-Game) and Web Launcher modes.

import type {
  AcousticTelemetry,
  GpuPreference,
  GraphicsPresetId,
  NativeAudioSettings,
  NativeBackendsInfo,
  NativeRenderSettings,
  NativeSettingsStateMsg,
  NativeTelemetryMsg,
  SsoProviderConfig,
  SsoProviderKind,
  ThemeMode,
  ThemeStyle,
  ToastSeverity,
  UpdaterStateMsg,
  UpdaterStatus,
} from './native-bridge.js';
import {
  SUPPORTED_LOCALES,
  normalizeLocale,
  resolveLocaleDict,
  type Locale,
} from './i18n-locales.js';
import { renderMarkdownInto, selectLocalizedReleaseNotes } from './markdown-lite.js';
import { installCustomSelectObserver } from './custom-select.js';

export function isSettingsShortcut(e: KeyboardEvent): boolean {
  return !e.defaultPrevented && !e.repeat && !e.isComposing && e.keyCode !== 229 &&
    (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.code === 'Comma';
}

export type SettingsSectionFilter = 'all' | 'general' | 'display' | 'audio' | 'gameplay' | 'telemetry' | 'network' | 'update';
export type MapScalingMode = GraphicsQuality['scalingMode'];
export type BackgroundAudioMode = 'duck' | 'mute' | 'off';

export type OverlayRenderSettings = NativeRenderSettings;

export type OverlayAudioSettings = NativeAudioSettings & {
  backgroundAudio?: BackgroundAudioMode;
};

export const DEFAULT_DIRECTORY_MIRRORS = [
  'https://dmrun.org/api/v1/servers',
] as const;

/** Format a byte count into a human-readable size string (e.g. "42.3 MB"). */
export function formatByteSize(bytes: number | null | undefined): string {
  if (typeof bytes !== 'number' || !Number.isFinite(bytes) || bytes <= 0) return '';
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

/** Normalize an inbound `updater_state` message (accepts camelCase and snake_case aliases). */
export function normalizeUpdaterState(raw: UpdaterStateMsg | Record<string, unknown>): UpdaterStateMsg {
  const m = raw as Record<string, unknown>;
  const rawStatus = String(m.status ?? 'idle');
  const validStatuses: UpdaterStatus[] = [
    'idle',
    'checking',
    'up_to_date',
    'available',
    'downloading',
    'verifying',
    'installing',
    'error',
  ];
  const status: UpdaterStatus = (validStatuses as string[]).includes(rawStatus)
    ? (rawStatus as UpdaterStatus)
    : 'idle';
  const numOrNull = (v: unknown): number | null => {
    const n = Number(v);
    return v !== undefined && v !== null && v !== '' && Number.isFinite(n) ? n : null;
  };
  const strOrNull = (v: unknown): string | null => (typeof v === 'string' && v.length > 0 ? v : null);
  return {
    t: 'updater_state',
    status,
    currentVersion: String(m.currentVersion ?? m.current_version ?? ''),
    latestVersion: strOrNull(m.latestVersion ?? m.latest_version),
    releaseNotes: strOrNull(m.releaseNotes ?? m.release_notes),
    downloadUrl: strOrNull(m.downloadUrl ?? m.download_url),
    assetName: strOrNull(m.assetName ?? m.asset_name),
    progressPct: numOrNull(m.progressPct ?? m.progress_pct),
    downloadedBytes: numOrNull(m.downloadedBytes ?? m.downloaded_bytes),
    totalBytes: numOrNull(m.totalBytes ?? m.total_bytes),
    error: strOrNull(m.error),
  };
}

export interface SettingsOverlayState {
  themeMode: ThemeMode;
  themeStyle: ThemeStyle;
  uiScale: number;
  locale: Locale;
  playerName: string;
  preferBinaryView: boolean;
  autoSaveReplayOnExit: boolean;
  developerMode: boolean;
  render: OverlayRenderSettings;
  audio: OverlayAudioSettings;
  directoryMirrors: string[];
  ssoProviders: SsoProviderConfig[];
  backends: NativeBackendsInfo;
}

export interface SettingsOverlayCallbacks {
  onUpdateSettings: (patch: Record<string, unknown>) => void;
  onSetTelemetryStream: (enabled: boolean) => void;
  onRegisterProtocol?: () => void;
  onSaveSsoProviders: (providers: SsoProviderConfig[]) => void;
  onSaveDirectoryMirrors: (mirrors: string[], restoreDefaults?: boolean) => void;
  onCheckUpdate?: () => void;
  onInstallUpdate?: () => void;
  onLocaleChange?: (locale: Locale) => void;
  onThemeChange?: (mode: ThemeMode) => void;
  onClose?: () => void;
}

export interface SettingsOverlayOptions {
  doc?: Document;
  mount: HTMLElement;
  isNative: boolean;
  /** Allow floating play-through mode (draggable panel, click-through backdrop) while in-game. */
  allowFloating?: boolean;
  /** Game-specific controls stay in the owning host. Absent on the standalone web launcher. */
  webGame?: (section: SettingsSectionFilter, card: HTMLElement) => void;
  locale?: Locale;
  callbacks: SettingsOverlayCallbacks;
}

const CLEAR_LOWPASS_HZ = 22_000;
const MIN_LOWPASS_HZ = 250;
const MAX_SPARKLINE_SAMPLES = 120;

const COPY = {
  'zh-Hans': {
    title: '游戏设置',
    titleDev: '设置与硬件遥测',
    titleWeb: '启动器设置',
    subtitleNative: '外观、画面、音频与常规偏好',
    subtitleWeb: '主题、语言、目录镜像与社区 SSO',
    close: '关闭设置',
    closeNotice: '关闭提示',
    search: '搜索设置',
    searchEmpty: '没有匹配的设置',
    tabAll: '全部',
    tabGeneral: '常规',
    tabDisplay: '画面',
    tabAudio: '音频',
    tabTelemetry: '遥测',
    tabNetwork: '认证与镜像',
    tabUpdate: '更新',
    appearance: '外观与语言',
    themeDark: '深色',
    themeLight: '浅色',
    themeSystem: '跟随系统',
    tipThemeDark: '使用低眩光的深色界面主题。',
    tipThemeLight: '使用明亮温和的浅色界面主题。',
    tipThemeSystem: '自动跟随操作系统的深色或浅色外观设置。',
    themeStyle: '风格',
    styleDefault: '默认',
    styleFlat: '扁平',
    tipThemeStyle: '选择界面的外观风格，深色和浅色下均可使用。',
    uiScale: '界面缩放',
    tipUiScale: '调整启动器、侧边栏与设置面板的文字和控件缩放比例（90%–140%）。',
    language: '界面语言',
    tipLanguage: '切换客户端界面语言，并向服务器同步首选语言。',
    systemGeneral: '系统与常规',
    registerProtocol: '注册 dmrun:// 协议',
    tipRegisterProtocol: '在操作系统中注册 dmrun:// 与 dmruns:// 深度链接，点击网页服务器链接可直接唤起桌面客户端。',
    developerMode: '开发者模式',
    tipDeveloperMode: '开启后显示实时空间声学遥测、音频与 TGUI 后端信息、显卡与 Mega-Atlas 硬件性能诊断面板。',
    rendererQuality: '渲染与网络',
    presetPerformance: '极速 / 低配',
    presetCrisp: '像素锐利',
    presetBalanced: '均衡',
    presetUltra: '极致光影',
    tipPresetPerformance: '关闭抗锯齿、射线光影、全局光照并简化特效滤镜，大幅降低核显与低配设备 GPU 占用。',
    tipPresetCrisp: '关闭抗锯齿与全局光照，保留原汁原味的锐利像素点阵画面与最低 GPU 占用。',
    tipPresetBalanced: '启用线性滤波抗锯齿，兼顾柔和像素边缘与流畅高帧率。',
    tipPresetUltra: '启用抗锯齿与 2D Radiance Cascades 实时全局光照，呈现完整柔和光线漫反射。',
    reducePlaneFilters: '简化特效滤镜',
    tipReducePlaneFilters: '跳过高开销的泛光、环境光遮蔽与高斯模糊滤镜，显著减轻核显和低配显卡负担。',
    gpuPreference: '显卡偏好',
    gpuPrefAuto: '自动',
    gpuPrefLowPower: '核显省电',
    gpuPrefHighPerf: '独显性能',
    tipGpuPreference: '双显卡笔记本同时运行后台 3D 游戏时建议选择「核显省电」以避免抢占独显；重启客户端后生效。',
    resolutionScale: '分辨率缩放',
    tipResolutionScale: '调整游戏视口内部渲染分辨率倍率（50%–200%），降低可提升帧率，提高可增强精细度。',
    maxFps: '帧率上限',
    fpsFollowDisplay: '跟随显示器刷新率',
    fpsUnlimited: '无限制',
    tipMaxFps: '与垂直同步互斥：选择「跟随显示器刷新率」将自动开启垂直同步，选择固定帧率上限或无限制将自动关闭垂直同步。',
    radianceCascades: '全局光照',
    tipRadianceCascades: '开启 2D Radiance Cascades 实时全局光照与柔和光线漫反射（游戏内按 Ctrl+Alt+F8 可快速切换；关闭以保持经典 SS13 光照）。',
    giIntensity: '全局光照强度',
    tipGiIntensity: '调节 2D Radiance Cascades 全局光照的漫反射亮度与环境遮蔽强度（0%–150%）。',
    mapScaling: '地图缩放',
    scaleFit: '适应窗口',
    scaleInteger: '整数像素',
    scalePixel: '原始像素',
    scaleStretch: '拉伸填满',
    tipMapScaling: '控制游戏视口缩放方式：适应窗口按比例铺满，整数像素锁定整数倍清晰点阵，原始像素按 1:1 逻辑像素显示，拉伸填满忽略比例铺满画布。',
    antiAliasing: '像素抗锯齿',
    aaOff: '关闭',
    aaSmaa: 'SMAA 抗锯齿',
    aaSharpBilinear: '锐利双线性',
    aaXbrLite: 'xBR-Lite 像素平滑',
    tipAntiAliasing: '选择像素放大与抗锯齿算法：关闭保持锐利点阵，SMAA 平滑边缘，锐利双线性兼顾清晰度，xBR-Lite 平滑像素阶梯。',
    bloom: 'HDR 泛光',
    bloomOff: '关闭',
    bloomSubtle: '轻微',
    bloomMedium: '中等',
    tipBloom: '为高亮光源与发光面板叠加柔和的 HDR 泛光效果。',
    tonemap: '电影色调映射',
    tonemapOff: '关闭',
    tonemapAces: 'ACES 电影曲线',
    tipTonemap: '使用 ACES 色调映射压缩高光过曝，让强光与暗部过渡更自然。',
    dustDensity: '尘埃密度',
    tipDustDensity: '控制体积手电光束与强光束中的漂浮微尘粒子密度（0%–100%）。',
    volumetricBeams: '体积手电光束',
    tipVolumetricBeams: '为手电筒和定向光源开启体积光束散射效果。',
    smoothLighting: '平滑光照',
    tipSmoothLighting: '对空间站光照图层启用平滑插值，柔化格子间的光照过渡边界。',
    hidpiMaptext: '高清地图文字',
    tipHidpiMaptext: '在高分辨率屏幕上以原生清晰度渲染地图浮动文字与标识。',
    atmosphere: '暗角与色带抖动',
    tipAtmosphere: '叠加轻微边缘暗角与抖动处理，减少暗部灰阶色带断层。',
    sharpening: 'CAS 锐化',
    tipSharpening: '启用自适应对比度锐化（CAS），增强缩放后像素精灵的边缘清晰度。',
    directionalSoundHud: '声音方向提示',
    acousticOff: '关闭',
    acousticMinimal: '精简',
    acousticAccessibility: '无障碍',
    tipDirectionalSoundHud: '在画面边缘显示附近重要声源的方位视觉指示器。',
    povRecord: '本地视角录制',
    tipPovRecord: '在本地内存中保留最近 3 分钟（最多 32 MiB）的游戏画面、聊天与状态栏，随时可按快捷键保存回放。',
    autoSaveReplayOnExit: '退出时自动保存整局录像',
    tipAutoSaveReplayOnExit: '进入游戏后自动录制完整会话（不限 3 分钟，最多 256 MiB），在回合结束、断开连接或退出时自动保存 .dmrec 录像。',
    savePovClip: '保存回放 (.dmrec) · Alt+F9',
    floatMode: '悬浮调参',
    dockMode: '停靠侧栏',
    tipFloatMode: '切换悬浮调参模式：可拖动设置窗口且不阻挡画面，点击地图即可边玩边调参数。',
    dragTitleHint: '按住拖动设置窗口（双击复位）',
    smoothCamera: '平滑移动插值',
    tipSmoothCamera: '对角色移动与镜头跟随进行逐帧平滑线性插值，消除按格步进的顿挫感。',
    fogOfWar: '柔和射线光影',
    tipFogOfWar: '基于 GPU 2D DDA 射线步进计算墙体与障碍物后的柔和视野遮挡与战争迷雾效果。',
    vsync: '垂直同步',
    tipVsync: '与帧率上限互斥：开启后自动跟随显示器原生刷新率并消除撕裂；关闭后按下方帧率上限控制渲染帧率。',
    binaryView: '二进制视野协议',
    tipBinaryView: '使用紧凑的 DMRB v1 二进制协议（?view=bin）传输视野数据，大幅降低带宽与解析开销；服务器不支持时自动回退至 JSON 增量视野。',
    movementPrediction: '移动预测',
    tipMovementPrediction: '在本地先行预测角色移动并与服务器权威状态平滑校正，显著降低高延迟网络下的操作滞后感。',
    spatialAudio: '空间音频',
    muteAll: '全部静音',
    tipMuteAll: '一键静音游戏内所有音频总线与内置网页窗口声音。',
    master: '主音量',
    tipMaster: '控制游戏整体输出音量，作用于音乐、音效与环境音。',
    music: '音乐',
    tipMusic: '调节背景音乐、大厅配乐与点唱机音轨音量。',
    sfx: '音效',
    tipSfx: '调节武器、门禁、警报与世界交互等空间音效音量。',
    ambience: '环境音',
    tipAmbience: '调节空间站通风、机械轰鸣与区域背景环境声音量。',
    backgroundAudio: '后台音频',
    backgroundDuck: '降至 25%',
    backgroundMute: '静音',
    backgroundOff: '保持音量',
    tipBackgroundAudio: '窗口切至后台或最小化时的音量策略：自动降至 25%、完全静音或保持原音量。',
    spatialAcoustics: '空间声学',
    tipSpatialAcoustics: '模拟真实空间站声学传播：隔墙低通滤波衰减、走廊空间混响与失压真空环境的音频衰落。',
    wallOcclusion: '隔墙衰减',
    tipWallOcclusion: '调节声音穿过墙体或关闭舱门时的低通闷音与音量衰减强度。',
    hallwayReverb: '走廊混响',
    tipHallwayReverb: '调节狭长走廊与金属舱室内的回声混响比例。',
    audioHost: '音频后端',
    webviewHost: 'TGUI 后端',
    vacuum: '真空',
    air: '空气',
    occluded: '隔墙',
    walls: '堵墙',
    clear: '开阔',
    reverb: '混响',
    pan: '声像',
    occludedCount: '遮挡',
    gpuAtlas: '显卡与 Mega-Atlas',
    avg: '均值',
    drawsLabel: '绘制 / 精灵 / 贴图 / 图层',
    layers: '层',
    entries: '条目',
    evictions: '次逐出',
    gpuParticles: 'GPU 粒子',
    giPass: '全局光照',
    ssoTitle: '社区 SSO 认证源',
    ssoAdd: '添加认证源',
    ssoEmpty: '尚未配置自定义社区 SSO。连接服务器时仍会自动显示服务器公告的 SSO。',
    ssoIdPh: '唯一标识 (如 community-sso)',
    ssoLabelPh: '显示名称 (中文)',
    ssoLabelEnPh: 'English Label (可选)',
    ssoEntryPh: '入口 URL（支持 {port}/{state}/{action}/{callback_url}）',
    ssoLoginPh: '社区登录页 URL（可选）',
    ssoMatchPh: '匹配服务器域名，逗号分隔（留空或 * 匹配全部）',
    ssoSave: '保存认证源',
    ssoUpdated: '已更新 SSO 登录配置。',
    kindHandoff: '服务器回调',
    kindOauth: 'OAuth2 / PKCE',
    kindHub: 'Hub 离线通行证',
    mirrorsTitle: '社区目录镜像',
    mirrorPh: 'https://dmrun.org/api/v1/servers',
    mirrorAdd: '添加镜像',
    mirrorRestore: '恢复默认',
    tipMirrorRestore: '重置为官方内置的中国与全球站点目录镜像源列表。',
    mirrorsUpdated: '已更新站点目录镜像源。',
    prioritize: '置顶',
    remove: '移除',
    cancel: '取消',
    updaterTitle: '应用更新',
    updaterCurrent: '当前版本',
    updaterIdle: '点击下方按钮检查新版本。',
    updaterChecking: '正在检查更新…',
    updaterUpToDate: '已是最新版本',
    updaterAvailable: '发现新版本',
    updaterDownloading: '正在下载更新…',
    updaterVerifying: '正在校验 SHA-256 完整性…',
    updaterInstalling: '正在启动更新并重启客户端…',
    updaterError: '更新检查失败',
    updaterCheckBtn: '检查更新',
    updaterInstallBtn: '立即更新',
    updaterRetryBtn: '重试更新',
    updaterNotesTitle: '更新日志',
  },
  en: {
    title: 'Game Settings',
    titleDev: 'Settings & Telemetry',
    titleWeb: 'Launcher Settings',
    subtitleNative: 'Appearance, display, audio & general preferences',
    subtitleWeb: 'Theme, language, hub mirrors & SSO',
    close: 'Close settings',
    closeNotice: 'Dismiss notification',
    search: 'Search settings',
    searchEmpty: 'No matching settings',
    tabAll: 'All',
    tabGeneral: 'General',
    tabDisplay: 'Display',
    tabAudio: 'Audio',
    tabTelemetry: 'Telemetry',
    tabNetwork: 'SSO & Hubs',
    tabUpdate: 'Updates',
    appearance: 'Appearance & Language',
    themeDark: 'Dark',
    themeLight: 'Light',
    themeSystem: 'System',
    tipThemeDark: 'Use the low-glare dark slate theme.',
    tipThemeLight: 'Use the warm parchment light theme.',
    tipThemeSystem: 'Automatically follow your operating system appearance.',
    themeStyle: 'Style',
    styleDefault: 'Default',
    styleFlat: 'Flat',
    tipThemeStyle: 'Choose how the interface looks, in both the dark and the light theme.',
    uiScale: 'UI Scale',
    tipUiScale: 'Adjust text and control scaling for the launcher, sidebar, and settings drawer (90%–140%).',
    language: 'Language',
    tipLanguage: 'Switch the client interface language and notify the server of your locale.',
    systemGeneral: 'System & General',
    registerProtocol: 'Register dmrun:// Protocol',
    tipRegisterProtocol: 'Register dmrun:// and dmruns:// OS URL handlers so web server links open directly in the desktop client.',
    developerMode: 'Developer Mode',
    tipDeveloperMode: 'Show internal diagnostics including live spatial acoustics telemetry, audio/TGUI backend info, and GPU & Mega-Atlas metrics.',
    rendererQuality: 'Renderer & Network',
    presetPerformance: 'Performance',
    presetCrisp: 'Crisp Pixel',
    presetBalanced: 'Balanced',
    presetUltra: 'Ultra',
    tipPresetPerformance: 'Disables anti-aliasing, soft ray shadows, and global illumination while simplifying map filters for weak or integrated GPUs.',
    tipPresetCrisp: 'Nearest-neighbor crisp pixels with anti-aliasing and global illumination off for classic SS13 clarity.',
    tipPresetBalanced: 'Enables smooth linear texture filtering while keeping high frame rates.',
    tipPresetUltra: 'Enables anti-aliasing and real-time 2D Radiance Cascades Global Illumination for soft lighting.',
    reducePlaneFilters: 'Simplify Map Filters',
    tipReducePlaneFilters: 'Skip heavy multi-pass bloom, ambient occlusion, and blur plane filters to reduce load on low-end GPUs.',
    gpuPreference: 'GPU Preference',
    gpuPrefAuto: 'Auto',
    gpuPrefLowPower: 'Power Saving',
    gpuPrefHighPerf: 'High Performance',
    tipGpuPreference: 'On hybrid-graphics laptops running background 3D games, choose Power Saving to use the integrated GPU and avoid contention. Takes effect on restart.',
    resolutionScale: 'Resolution Scale',
    tipResolutionScale: 'Scale internal viewport rendering resolution (50%–200%). Lower boosts FPS; higher sharpens details.',
    maxFps: 'FPS Limit',
    fpsFollowDisplay: 'Match Display Refresh',
    fpsUnlimited: 'Unlimited',
    tipMaxFps: 'Mutually exclusive with Vertical Sync: selecting Match Display Refresh enables VSync, while choosing a fixed FPS cap or Unlimited disables VSync.',
    radianceCascades: 'Global Illumination',
    tipRadianceCascades: 'Enable real-time 2D Radiance Cascades Global Illumination (press Ctrl+Alt+F8 in-game to toggle; off preserves classic SS13 lighting).',
    giIntensity: 'GI Intensity',
    tipGiIntensity: 'Adjust 2D Radiance Cascades bounce light brightness and ambient occlusion strength (0%–150%).',
    mapScaling: 'Map Scaling',
    scaleFit: 'Fit Window',
    scaleInteger: 'Integer Pixel',
    scalePixel: 'Native 1:1',
    scaleStretch: 'Stretch',
    tipMapScaling: 'Choose how the map scales to the viewport: Fit Window fills proportionally, Integer Pixel snaps to whole multiples, Native 1:1 renders exact logical pixels, or Stretch fills the canvas.',
    antiAliasing: 'Anti-Aliasing',
    aaOff: 'Off',
    aaSmaa: 'SMAA',
    aaSharpBilinear: 'Sharp Bilinear',
    aaXbrLite: 'xBR-Lite',
    tipAntiAliasing: 'Choose pixel upscaling and anti-aliasing: Off keeps crisp nearest pixels, SMAA smooths edges, Sharp Bilinear balances clarity, and xBR-Lite smooths pixel stair-stepping.',
    bloom: 'HDR Bloom',
    bloomOff: 'Off',
    bloomSubtle: 'Subtle',
    bloomMedium: 'Medium',
    tipBloom: 'Add soft HDR glow around bright lights and emissive panels.',
    tonemap: 'Tone Mapping',
    tonemapOff: 'Off',
    tonemapAces: 'ACES Filmic',
    tipTonemap: 'Apply ACES filmic tone mapping to prevent highlight clipping and preserve contrast.',
    dustDensity: 'Dust Density',
    tipDustDensity: 'Adjust floating dust particle density inside volumetric light beams (0%–100%).',
    volumetricBeams: 'Volumetric Flashlight Beams',
    tipVolumetricBeams: 'Render volumetric scattering cones for flashlights and directional lamps.',
    smoothLighting: 'Smooth Lighting',
    tipSmoothLighting: 'Apply smooth interpolation across station lighting tiles to soften harsh grid boundaries.',
    hidpiMaptext: 'HiDPI Map Text',
    tipHidpiMaptext: 'Rasterize floating map text at native display DPI for sharp readability.',
    atmosphere: 'Vignette & Dithering',
    tipAtmosphere: 'Apply subtle edge vignette and dithering to reduce dark color banding.',
    sharpening: 'CAS Sharpening',
    tipSharpening: 'Apply Contrast Adaptive Sharpening (CAS) to restore crisp sprite edge detail.',
    directionalSoundHud: 'Directional Sound HUD',
    acousticOff: 'Off',
    acousticMinimal: 'Minimal',
    acousticAccessibility: 'Accessibility',
    tipDirectionalSoundHud: 'Display visual direction indicators around the viewport for nearby sound cues.',
    povRecord: 'Record Local POV',
    tipPovRecord: 'Keep the last 3 minutes (up to 32 MiB) of gameplay, chat, and status panel on this device for instant clip saving.',
    autoSaveReplayOnExit: 'Auto-save full replay on exit',
    tipAutoSaveReplayOnExit: 'Automatically record the full session (no 3-minute trim, up to 256 MiB) and save a .dmrec replay when the round ends or you exit.',
    savePovClip: 'Save Clip (.dmrec) · Alt+F9',
    floatMode: 'Float & Play',
    dockMode: 'Dock Panel',
    tipFloatMode: 'Toggle floating play-through mode: drag the settings window anywhere and click the game map to play while tweaking settings.',
    dragTitleHint: 'Drag to move settings (double-click to reset)',
    smoothCamera: 'Smooth Movement',
    tipSmoothCamera: 'Smoothly interpolate camera and movement transitions between tile steps for fluid high-FPS motion.',
    fogOfWar: 'Soft Ray Shadows',
    tipFogOfWar: 'Compute soft line-of-sight shadows and fog of war behind walls using GPU 2D DDA raymarching.',
    vsync: 'Vertical Sync',
    tipVsync: 'Mutually exclusive with FPS Limit: locks presentation to your monitor refresh rate without tearing; disable to pick a fixed FPS cap or Unlimited.',
    binaryView: 'Binary View Protocol',
    tipBinaryView: 'Use the compact DMRB v1 binary view protocol (?view=bin) for lower bandwidth and faster decoding, with automatic JSON delta fallback.',
    movementPrediction: 'Movement Prediction',
    tipMovementPrediction: 'Predict player movement locally with walkability checks and smoothly reconcile with server updates to reduce perceived latency.',
    spatialAudio: 'Spatial Audio',
    muteAll: 'Mute All',
    tipMuteAll: 'Mute all in-game audio buses and embedded browser window audio.',
    master: 'Master',
    tipMaster: 'Overall master output volume applied across music, SFX, and ambience.',
    music: 'Music',
    tipMusic: 'Adjust volume for background music, lobby tracks, and jukeboxes.',
    sfx: 'SFX',
    tipSfx: 'Adjust volume for weapons, airlocks, alarms, and world sound effects.',
    ambience: 'Ambience',
    tipAmbience: 'Adjust volume for station ventilation, machinery hum, and area ambience.',
    backgroundAudio: 'Background Audio',
    backgroundDuck: 'Duck to 25%',
    backgroundMute: 'Mute',
    backgroundOff: 'Keep Volume',
    tipBackgroundAudio: 'Audio behavior when the game window loses focus or is minimized: duck to 25%, mute completely, or keep full volume.',
    spatialAcoustics: 'Spatial Acoustics',
    tipSpatialAcoustics: 'Simulate realistic station acoustics including wall occlusion low-pass filtering, hallway reverb, and vacuum attenuation.',
    wallOcclusion: 'Wall Occlusion',
    tipWallOcclusion: 'Control how strongly walls and closed doors muffle and attenuate distant sounds.',
    hallwayReverb: 'Hallway Reverb',
    tipHallwayReverb: 'Control echo and reverb intensity inside metal corridors and station rooms.',
    audioHost: 'Audio Host',
    webviewHost: 'TGUI Host',
    vacuum: 'VACUUM',
    air: 'air',
    occluded: 'OCCLUDED',
    walls: 'walls',
    clear: 'CLEAR',
    reverb: 'Reverb',
    pan: 'Pan',
    occludedCount: 'Occluded',
    gpuAtlas: 'GPU & Mega-Atlas',
    avg: 'avg',
    drawsLabel: 'Draws / Sprites / Textures / Planes',
    layers: 'layers',
    entries: 'entries',
    evictions: 'evictions',
    gpuParticles: 'GPU particles',
    giPass: 'Radiance Cascades',
    ssoTitle: 'Community SSO Providers',
    ssoAdd: 'Add provider',
    ssoEmpty: 'No custom SSO providers configured. Server-advertised SSO still appears automatically.',
    ssoIdPh: 'Provider ID (e.g. community-sso)',
    ssoLabelPh: 'Display label',
    ssoLabelEnPh: 'English label (optional)',
    ssoEntryPh: 'Entry URL (supports {port}/{state}/{action}/{callback_url})',
    ssoLoginPh: 'Portal login URL (optional)',
    ssoMatchPh: 'Server host patterns, comma-separated (* for all)',
    ssoSave: 'Save provider',
    ssoUpdated: 'Saved SSO providers.',
    kindHandoff: 'Server Handoff',
    kindOauth: 'OAuth2 / PKCE',
    kindHub: 'Hub Passport',
    mirrorsTitle: 'Directory Hub Mirrors',
    mirrorPh: 'https://dmrun.org/api/v1/servers',
    mirrorAdd: 'Add mirror',
    mirrorRestore: 'Restore defaults',
    tipMirrorRestore: 'Reset directory mirrors to the built-in regional and global defaults.',
    mirrorsUpdated: 'Updated directory mirrors.',
    prioritize: 'Top',
    remove: 'Remove',
    cancel: 'Cancel',
    updaterTitle: 'App Updates',
    updaterCurrent: 'Current version',
    updaterIdle: 'Click below to check for new releases.',
    updaterChecking: 'Checking for updates…',
    updaterUpToDate: 'Up to date',
    updaterAvailable: 'Update available',
    updaterDownloading: 'Downloading update…',
    updaterVerifying: 'Verifying SHA-256 checksum…',
    updaterInstalling: 'Launching installer and restarting…',
    updaterError: 'Update check failed',
    updaterCheckBtn: 'Check for Updates',
    updaterInstallBtn: 'Update Now',
    updaterRetryBtn: 'Retry Update',
    updaterNotesTitle: 'Release Notes',
  },
  'zh-Hant': {
    title: '遊戲設定',
    titleDev: '設定與硬體遙測',
    titleWeb: '啟動器設定',
    subtitleNative: '外觀、畫面、音訊與一般偏好',
    subtitleWeb: '主題、語言、目錄鏡像與社群 SSO',
    close: '關閉設定',
    closeNotice: '關閉提示',
    search: '搜尋設定',
    searchEmpty: '沒有符合的設定',
    tabAll: '全部',
    tabGeneral: '一般',
    tabDisplay: '畫面',
    tabAudio: '音訊',
    tabTelemetry: '遙測',
    tabNetwork: '認證與鏡像',
    tabUpdate: '更新',
    appearance: '外觀與語言',
    themeDark: '深色',
    themeLight: '淺色',
    themeSystem: '跟隨系統',
    tipThemeDark: '使用低眩光的深色介面主題。',
    tipThemeLight: '使用明亮溫和的淺色介面主題。',
    tipThemeSystem: '自動跟隨作業系統的深色或淺色外觀設定。',
    themeStyle: '風格',
    styleDefault: '預設',
    styleFlat: '扁平',
    tipThemeStyle: '選擇介面的外觀風格，深色和淺色下均可使用。',
    uiScale: '介面縮放',
    tipUiScale: '調整啟動器、側邊欄與設定面板的文字和控制項縮放比例（90%–140%）。',
    language: '介面語言',
    tipLanguage: '切換用戶端介面語言，並向伺服器同步偏好語言。',
    systemGeneral: '系統與一般',
    registerProtocol: '註冊 dmrun:// 協定',
    tipRegisterProtocol: '在作業系統中註冊 dmrun:// 與 dmruns:// 深度連結，點擊網頁伺服器連結即可直接喚起桌面用戶端。',
    developerMode: '開發者模式',
    tipDeveloperMode: '開啟後顯示即時空間聲學遙測、音訊與 TGUI 後端資訊、顯示卡與 Mega-Atlas 硬體效能診斷面板。',
    rendererQuality: '算繪與網路',
    presetPerformance: '極速 / 低配',
    presetCrisp: '像素銳利',
    presetBalanced: '均衡',
    presetUltra: '極致光影',
    tipPresetPerformance: '關閉反鋸齒、射線光影、全域光照並簡化特效濾鏡，大幅降低內顯與低配裝置 GPU 佔用。',
    tipPresetCrisp: '關閉反鋸齒與全域光照，保留原汁原味的銳利像素點陣畫面與最低 GPU 佔用。',
    tipPresetBalanced: '啟用線性濾波反鋸齒，兼顧柔和像素邊緣與流暢高影格率。',
    tipPresetUltra: '啟用反鋸齒與 2D Radiance Cascades 即時全域光照，呈現完整柔和光線漫反射。',
    reducePlaneFilters: '簡化特效濾鏡',
    tipReducePlaneFilters: '略過高開銷的泛光、環境光遮蔽與高斯模糊濾鏡，顯著減輕內顯和低配顯示卡負擔。',
    gpuPreference: '顯示卡偏好',
    gpuPrefAuto: '自動',
    gpuPrefLowPower: '內顯省電',
    gpuPrefHighPerf: '獨顯效能',
    tipGpuPreference: '雙顯示卡筆電同時執行背景 3D 遊戲時建議選擇「內顯省電」以避免搶佔獨顯；重啟用戶端後生效。',
    resolutionScale: '解析度縮放',
    tipResolutionScale: '調整遊戲視埠內部算繪解析度倍率（50%–200%），降低可提升影格率，提高可增強精細度。',
    maxFps: '幀率上限',
    fpsFollowDisplay: '跟隨顯示器更新率',
    fpsUnlimited: '無限制',
    tipMaxFps: '與垂直同步互斥：選擇「跟隨顯示器更新率」會自動開啟垂直同步，選擇固定幀率上限或無限制會自動關閉垂直同步。',
    radianceCascades: '全域光照',
    tipRadianceCascades: '開啟 2D Radiance Cascades 即時全域光照與柔和光線漫反射（遊戲內按 Ctrl+Alt+F8 可快速切換；關閉以保持經典 SS13 光照）。',
    giIntensity: '全域光照強度',
    tipGiIntensity: '調整 2D Radiance Cascades 全域光照的漫反射亮度與環境遮蔽強度（0%–150%）。',
    mapScaling: '地圖縮放',
    scaleFit: '適應視窗',
    scaleInteger: '整數像素',
    scalePixel: '原始像素',
    scaleStretch: '拉伸填滿',
    tipMapScaling: '控制遊戲視埠縮放方式：適應視窗按比例鋪滿，整數像素鎖定整數倍清晰點陣，原始像素按 1:1 邏輯像素顯示，拉伸填滿忽略比例鋪滿畫布。',
    antiAliasing: '像素反鋸齒',
    aaOff: '關閉',
    aaSmaa: 'SMAA 反鋸齒',
    aaSharpBilinear: '銳利雙線性',
    aaXbrLite: 'xBR-Lite 像素平滑',
    tipAntiAliasing: '選擇像素放大與反鋸齒演算法：關閉保持銳利點陣，SMAA 平滑邊緣，銳利雙線性兼顧清晰度，xBR-Lite 平滑像素階梯。',
    bloom: 'HDR 泛光',
    bloomOff: '關閉',
    bloomSubtle: '輕微',
    bloomMedium: '中等',
    tipBloom: '為高亮光源與發光面板疊加柔和的 HDR 泛光效果。',
    tonemap: '電影色調對應',
    tonemapOff: '關閉',
    tonemapAces: 'ACES 電影曲線',
    tipTonemap: '使用 ACES 色調對應壓縮高光過曝，讓強光與暗部過渡更自然。',
    dustDensity: '塵埃密度',
    tipDustDensity: '控制體積手電光束中的漂浮微塵粒子密度（0%–100%）。',
    volumetricBeams: '體積手電光束',
    tipVolumetricBeams: '為手電筒與定向光源開啟體積光束散射效果。',
    smoothLighting: '平滑光照',
    tipSmoothLighting: '對太空站光照圖層啟用平滑插值，柔化格子間的光照過渡邊界。',
    hidpiMaptext: '高畫質地圖文字',
    tipHidpiMaptext: '在高解析度螢幕上以原生清晰度算繪地圖浮動文字。',
    atmosphere: '暗角與色帶抖動',
    tipAtmosphere: '疊加輕微邊緣暗角與抖動處理，減少暗部灰階斷層。',
    sharpening: 'CAS 銳化',
    tipSharpening: '啟用自適應對比度銳化（CAS），增強縮放後像素精靈的邊緣清晰度。',
    directionalSoundHud: '聲音方向提示',
    acousticOff: '關閉',
    acousticMinimal: '精簡',
    acousticAccessibility: '無障礙',
    tipDirectionalSoundHud: '在畫面邊緣顯示附近重要聲源的方位視覺指示器。',
    povRecord: '本機視角錄製',
    tipPovRecord: '在本機記憶體中保留最近 3 分鐘（最多 32 MiB）的畫面、聊天與狀態欄，隨時可按快捷鍵儲存重播。',
    autoSaveReplayOnExit: '離開時自動儲存整局錄影',
    tipAutoSaveReplayOnExit: '連線後自動錄製完整階段（不限 3 分鐘，最多 256 MiB），在回合結束、中斷連線或離開時自動儲存 .dmrec 重播。',
    savePovClip: '儲存重播 (.dmrec) · Alt+F9',
    floatMode: '懸浮調參',
    dockMode: '停靠側欄',
    tipFloatMode: '切換懸浮調參模式：可拖曳設定視窗且不遮擋操作，點擊地圖即可邊玩邊調參數。',
    dragTitleHint: '按住拖曳設定視窗（雙擊重設位置）',
    smoothCamera: '平滑移動插值',
    tipSmoothCamera: '對角色移動與鏡頭跟隨進行逐影格平滑線性插值，消除按格步進的頓挫感。',
    fogOfWar: '柔和射線光影',
    tipFogOfWar: '基於 GPU 2D DDA 射線步進計算牆體與障礙物後的柔和視野遮擋與戰爭迷霧效果。',
    vsync: '垂直同步',
    tipVsync: '與幀率上限互斥：開啟後自動跟隨顯示器原生更新率並消除撕裂；關閉後依下方幀率上限控制算繪幀率。',
    binaryView: '二進位視野協定',
    tipBinaryView: '使用緊湊的 DMRB v1 二進位協定（?view=bin）傳輸視野資料，大幅降低頻寬與解析開銷；伺服器不支援時自動回退至 JSON 增量視野。',
    movementPrediction: '移動預測',
    tipMovementPrediction: '在本機先行預測角色移動並與伺服器權威狀態平滑校正，顯著降低高延遲網路下的操作滯後感。',
    spatialAudio: '空間音訊',
    muteAll: '全部靜音',
    tipMuteAll: '一鍵靜音遊戲內所有音訊匯流排與內建網頁視窗聲音。',
    master: '主音量',
    tipMaster: '控制遊戲整體輸出音量，作用於音樂、音效與環境音。',
    music: '音樂',
    tipMusic: '調整背景音樂、大廳配樂與點唱機音軌音量。',
    sfx: '音效',
    tipSfx: '調整武器、門禁、警報與世界互動等空間音效音量。',
    ambience: '環境音',
    tipAmbience: '調整太空站通風、機械轟鳴與區域背景環境聲音量。',
    backgroundAudio: '背景音訊',
    backgroundDuck: '降至 25%',
    backgroundMute: '靜音',
    backgroundOff: '保持音量',
    tipBackgroundAudio: '視窗切至背景或最小化時的音量策略：自動降至 25%、完全靜音或保持原音量。',
    spatialAcoustics: '空間聲學',
    tipSpatialAcoustics: '模擬真實太空站聲學傳播：隔牆低通濾波衰減、走廊空間混響與失壓真空環境的音訊衰落。',
    wallOcclusion: '隔牆衰減',
    tipWallOcclusion: '調整聲音穿過牆體或關閉艙門時的低通悶音與音量衰減強度。',
    hallwayReverb: '走廊混響',
    tipHallwayReverb: '調整狹長走廊與金屬艙室內的回聲混響比例。',
    audioHost: '音訊後端',
    webviewHost: 'TGUI 後端',
    vacuum: '真空',
    air: '空氣',
    occluded: '隔牆',
    walls: '堵牆',
    clear: '開闊',
    reverb: '混響',
    pan: '聲像',
    occludedCount: '遮擋',
    gpuAtlas: '顯示卡與 Mega-Atlas',
    avg: '均值',
    drawsLabel: '繪製 / 精靈 / 貼圖 / 圖層',
    layers: '層',
    entries: '項目',
    evictions: '次逐出',
    gpuParticles: 'GPU 粒子',
    giPass: '全域光照',
    ssoTitle: '社群 SSO 認證源',
    ssoAdd: '新增認證源',
    ssoEmpty: '尚未設定自訂社群 SSO。連線伺服器時仍會自動顯示伺服器公告的 SSO。',
    ssoIdPh: '唯一識別碼 (如 community-sso)',
    ssoLabelPh: '顯示名稱 (中文)',
    ssoLabelEnPh: 'English Label (選填)',
    ssoEntryPh: '入口 URL（支援 {port}/{state}/{action}/{callback_url}）',
    ssoLoginPh: '社群登入頁 URL（選填）',
    ssoMatchPh: '符合的伺服器網域，逗號分隔（留空或 * 符合全部）',
    ssoSave: '儲存認證源',
    ssoUpdated: '已更新 SSO 登入設定。',
    kindHandoff: '伺服器回呼',
    kindOauth: 'OAuth2 / PKCE',
    kindHub: 'Hub 離線通行證',
    mirrorsTitle: '社群目錄鏡像',
    mirrorPh: 'https://dmrun.org/api/v1/servers',
    mirrorAdd: '新增鏡像',
    mirrorRestore: '還原預設',
    tipMirrorRestore: '重設為官方內建的區域與全球站點目錄鏡像清單。',
    mirrorsUpdated: '已更新站點目錄鏡像源。',
    prioritize: '置頂',
    remove: '移除',
    cancel: '取消',
    updaterTitle: '應用程式更新',
    updaterCurrent: '目前版本',
    updaterIdle: '點擊下方按鈕檢查新版本。',
    updaterChecking: '正在檢查更新…',
    updaterUpToDate: '已是最新版本',
    updaterAvailable: '發現新版本',
    updaterDownloading: '正在下載更新…',
    updaterVerifying: '正在校驗 SHA-256 完整性…',
    updaterInstalling: '正在啟動更新並重啟用戶端…',
    updaterError: '更新檢查失敗',
    updaterCheckBtn: '檢查更新',
    updaterInstallBtn: '立即更新',
    updaterRetryBtn: '重試更新',
    updaterNotesTitle: '更新日誌',
  },
  ja: {
    title: 'ゲーム設定',
    titleDev: '設定とハードウェアテレメトリ',
    titleWeb: 'ランチャー設定',
    subtitleNative: '外観・グラフィック・オーディオ・一般設定',
    subtitleWeb: 'テーマ・言語・ディレクトリミラー・SSO',
    close: '設定を閉じる',
    closeNotice: '通知を閉じる',
    search: '設定を検索',
    searchEmpty: '一致する設定がありません',
    tabAll: 'すべて',
    tabGeneral: '一般',
    tabDisplay: 'グラフィック',
    tabAudio: 'オーディオ',
    tabTelemetry: 'テレメトリ',
    tabNetwork: 'SSO とミラー',
    tabUpdate: 'アップデート',
    appearance: '外観と言語',
    themeDark: 'ダーク',
    themeLight: 'ライト',
    themeSystem: 'システム',
    tipThemeDark: '目に優しいダークスレートテーマを使用します。',
    tipThemeLight: '明るく温かみのあるライトテーマを使用します。',
    tipThemeSystem: 'OS のダーク／ライト外観設定に自動で追従します。',
    themeStyle: 'スタイル',
    styleDefault: 'デフォルト',
    styleFlat: 'フラット',
    tipThemeStyle: '画面の見た目を選びます。ダークとライトのどちらでも使えます。',
    uiScale: 'UI スケール',
    tipUiScale: 'ランチャー、サイドバー、設定ドロワーの文字とコントロール倍率を調整します（90%–140%）。',
    language: '表示言語',
    tipLanguage: 'クライアント UI の言語を切り替え、サーバーへ優先言語を通知します。',
    systemGeneral: 'システムと一般',
    registerProtocol: 'dmrun:// プロトコル登録',
    tipRegisterProtocol: 'OS に dmrun:// と dmruns:// の URL ハンドラを登録し、Web のサーバーリンクから直接クライアントを起動できるようにします。',
    developerMode: '開発者モード',
    tipDeveloperMode: 'リアルタイム空間音響テレメトリ、オーディオ／TGUI バックエンド情報、GPU と Mega-Atlas の診断パネルを表示します。',
    rendererQuality: 'レンダリングと通信',
    presetPerformance: 'パフォーマンス',
    presetCrisp: 'ドットくっきり',
    presetBalanced: 'バランス',
    presetUltra: 'ウルトラ光影',
    tipPresetPerformance: 'アンチエイリアス・ソフトレイ影・GI をオフにし、エフェクトフィルタを簡略化して内蔵 GPU や低スペック環境での負荷を抑えます。',
    tipPresetCrisp: 'アンチエイリアスとグローバルイルミネーションを無効化し、クラシックな SS13 の鮮明なピクセルと低負荷を維持します。',
    tipPresetBalanced: '線形フィルタによる滑らかな輪郭と高いフレームレートを両立します。',
    tipPresetUltra: 'アンチエイリアスと 2D Radiance Cascades リアルタイム GI を有効にし、柔らかな間接光を表現します。',
    reducePlaneFilters: 'マップエフェクト簡略化',
    tipReducePlaneFilters: 'ブルーム・AO・ぼかしなどの重い多段フィルタを省略し、低スペック GPU の負荷を軽減します。',
    gpuPreference: 'GPU 優先設定',
    gpuPrefAuto: '自動',
    gpuPrefLowPower: '省電力内蔵 GPU',
    gpuPrefHighPerf: '高性能 GPU',
    tipGpuPreference: 'ハイブリッド GPU ノート PC で別の 3D ゲームを同時実行する場合は「省電力内蔵 GPU」を推奨します。再起動後に反映されます。',
    resolutionScale: '解像度スケール',
    tipResolutionScale: 'ゲームビューポートの内部レンダリング倍率（50%–200%）を調整します。下げると高速化、上げると高精細になります。',
    maxFps: 'フレームレート上限',
    fpsFollowDisplay: 'モニターのリフレッシュレートに合わせる',
    fpsUnlimited: '無制限',
    tipMaxFps: '垂直同期と排他設定です。モニター同期を選ぶと垂直同期がオンになり、固定上限または無制限を選ぶと垂直同期がオフになります。',
    radianceCascades: 'グローバルイルミネーション',
    tipRadianceCascades: '2D Radiance Cascades リアルタイム GI と柔らかな光拡散を有効にします（ゲーム中 Ctrl+Alt+F8 で切替可能）。',
    giIntensity: 'GI 強度',
    tipGiIntensity: '2D Radiance Cascades グローバルイルミネーションの明るさとアンビエントオクルージョン強度を調整します（0%–150%）。',
    mapScaling: 'マップ拡大縮小',
    scaleFit: 'ウィンドウに合わせる',
    scaleInteger: '整数倍ピクセル',
    scalePixel: '等倍 1:1',
    scaleStretch: '引き伸ばす',
    tipMapScaling: 'マップの表示スケーリング方式を選択します：ウィンドウ合わせ・整数倍ドット・等倍 1:1・引き伸ばし。',
    antiAliasing: 'アンチエイリアス',
    aaOff: 'オフ',
    aaSmaa: 'SMAA',
    aaSharpBilinear: 'シャープバイリニア',
    aaXbrLite: 'xBR-Lite',
    tipAntiAliasing: '拡大補間とアンチエイリアス方式を選択します。',
    bloom: 'HDR ブルーム',
    bloomOff: 'オフ',
    bloomSubtle: '弱',
    bloomMedium: '中',
    tipBloom: '明るい光源の周囲に柔らかな HDR 光彩を追加します。',
    tonemap: 'トーンマッピング',
    tonemapOff: 'オフ',
    tonemapAces: 'ACES フィルミック',
    tipTonemap: 'ACES トーンマッピングで白飛びを抑え自然なコントラストにします。',
    dustDensity: '浮遊塵の密度',
    tipDustDensity: 'ボリューム光線内の塵パーティクル密度を調整します（0%–100%）。',
    volumetricBeams: 'ボリューム懐中電灯光線',
    tipVolumetricBeams: '懐中電灯や指向性ライトにボリューム光線エフェクトを表示します。',
    smoothLighting: '滑らかな照明',
    tipSmoothLighting: '照明レイヤーを滑らかに補間し、タイル境界の段差を和らげます。',
    hidpiMaptext: '高精細マップ文字',
    tipHidpiMaptext: '高 DPI 画面でマップ上のテキストをネイティブ解像度でくっきり描画します。',
    atmosphere: 'ビネット＆ディザリング',
    tipAtmosphere: '軽い周辺減光とディザリングで暗部の色帯を抑えます。',
    sharpening: 'CAS シャープ化',
    tipSharpening: 'コントラスト適応シャープ化（CAS）で輪郭を引き締めます。',
    directionalSoundHud: '音の方向インジケーター',
    acousticOff: 'オフ',
    acousticMinimal: 'シンプル',
    acousticAccessibility: 'アクセシビリティ',
    tipDirectionalSoundHud: '周囲の重要な音源の方向を画面端に表示します。',
    povRecord: 'ローカル視点録画',
    tipPovRecord: '直近 3 分間（最大 32 MiB）の映像・チャット・ステータスを端末内に保持します。',
    autoSaveReplayOnExit: '終了時にセッション全体を自動保存',
    tipAutoSaveReplayOnExit: '接続中ずっと録画を継続（3 分制限なし・最大 256 MiB）し、ラウンド終了・切断・終了時に .dmrec を自動保存します。',
    savePovClip: 'クリップを保存 (.dmrec) · Alt+F9',
    floatMode: 'フローティング',
    dockMode: 'サイド固定',
    tipFloatMode: 'フローティング表示：設定パネルを移動でき、マップをクリックするとプレイしながら設定を調整できます。',
    dragTitleHint: 'ドラッグして移動（ダブルクリックで位置を戻す）',
    smoothCamera: '滑らかな移動補間',
    tipSmoothCamera: 'キャラクター移動とカメラ追従をフレーム補間し、高リフレッシュレートでも滑らかに動かします。',
    fogOfWar: 'ソフトレイ影',
    tipFogOfWar: 'GPU 2D DDA レイマーチングにより壁や障害物背後の柔らかな視界遮蔽を計算します。',
    vsync: '垂直同期',
    tipVsync: 'フレームレート上限と排他設定です。オンにするとモニターのリフレッシュレートに同期し、オフにすると下の上限設定で制御します。',
    binaryView: 'バイナリ視野プロトコル',
    tipBinaryView: '軽量な DMRB v1 バイナリプロトコル（?view=bin）で帯域と解析負荷を削減します。未対応サーバーでは自動で JSON 差分にフォールバックします。',
    movementPrediction: '移動予測',
    tipMovementPrediction: 'ローカルで移動を先行予測しサーバー確定位置と滑らかに補正することで、高遅延時の操作遅延を軽減します。',
    spatialAudio: '空間オーディオ',
    muteAll: 'すべてミュート',
    tipMuteAll: 'ゲーム内のすべての音声バスと内蔵ブラウザウィンドウの音声をミュートします。',
    master: 'マスター',
    tipMaster: '音楽・効果音・環境音すべてに適用される全体音量です。',
    music: '音楽',
    tipMusic: 'BGM、ロビー曲、ジュークボックスの音量を調整します。',
    sfx: '効果音',
    tipSfx: '武器、エアロック、警報、ワールドインタラクションの音量を調整します。',
    ambience: '環境音',
    tipAmbience: 'ステーションの換気音、機械音、エリア環境音の音量を調整します。',
    backgroundAudio: 'バックグラウンド音声',
    backgroundDuck: '25% に低減',
    backgroundMute: 'ミュート',
    backgroundOff: '音量を維持',
    tipBackgroundAudio: 'ウィンドウが非アクティブまたは最小化時の音声動作を設定します。',
    spatialAcoustics: '空間音響',
    tipSpatialAcoustics: '壁越しのローパス減衰、廊下リバーブ、真空環境での音減衰などリアルな音響伝播をシミュレートします。',
    wallOcclusion: '壁遮蔽減衰',
    tipWallOcclusion: '壁や閉じたドアを通過する音の籠もりと減衰の強さを調整します。',
    hallwayReverb: '廊下リバーブ',
    tipHallwayReverb: '金属製の廊下や区画内の残響の強さを調整します。',
    audioHost: 'オーディオバックエンド',
    webviewHost: 'TGUI バックエンド',
    vacuum: '真空',
    air: '大気',
    occluded: '遮蔽',
    walls: '壁',
    clear: '開放',
    reverb: '残響',
    pan: '定位',
    occludedCount: '遮蔽数',
    gpuAtlas: 'GPU と Mega-Atlas',
    avg: '平均',
    drawsLabel: '描画 / スプライト / テクスチャ / プレーン',
    layers: '層',
    entries: '項目',
    evictions: '回退避',
    gpuParticles: 'GPU パーティクル',
    giPass: 'Radiance Cascades',
    ssoTitle: 'コミュニティ SSO プロバイダ',
    ssoAdd: '追加',
    ssoEmpty: 'カスタム SSO は未設定です。サーバーが告知する SSO は自動で表示されます。',
    ssoIdPh: 'プロバイダ ID (例: community-sso)',
    ssoLabelPh: '表示名',
    ssoLabelEnPh: '英語ラベル (任意)',
    ssoEntryPh: 'エントリー URL ({port}/{state}/{action}/{callback_url} 対応)',
    ssoLoginPh: 'ポータルログイン URL (任意)',
    ssoMatchPh: '一致するサーバーホスト（カンマ区切り、* で全て）',
    ssoSave: '保存',
    ssoUpdated: 'SSO 設定を保存しました。',
    kindHandoff: 'サーバーコールバック',
    kindOauth: 'OAuth2 / PKCE',
    kindHub: 'Hub パスポート',
    mirrorsTitle: 'ディレクトリミラー',
    mirrorPh: 'https://dmrun.org/api/v1/servers',
    mirrorAdd: 'ミラー追加',
    mirrorRestore: '既定に戻す',
    tipMirrorRestore: '公式内蔵の地域・グローバルディレクトリミラー一覧にリセットします。',
    mirrorsUpdated: 'ディレクトリミラーを更新しました。',
    prioritize: '最上位へ',
    remove: '削除',
    cancel: 'キャンセル',
    updaterTitle: 'アプリ更新',
    updaterCurrent: '現在のバージョン',
    updaterIdle: '下のボタンで新しいリリースを確認できます。',
    updaterChecking: '更新を確認中…',
    updaterUpToDate: '最新バージョンです',
    updaterAvailable: '新しいバージョンがあります',
    updaterDownloading: '更新をダウンロード中…',
    updaterVerifying: 'SHA-256 チェックサムを検証中…',
    updaterInstalling: 'インストーラーを起動して再起動中…',
    updaterError: '更新の確認に失敗しました',
    updaterCheckBtn: '更新を確認',
    updaterInstallBtn: '今すぐ更新',
    updaterRetryBtn: '再試行',
    updaterNotesTitle: 'リリースノート',
  },
  ko: {
    title: '게임 설정',
    titleDev: '설정 및 하드웨어 텔레메트리',
    titleWeb: '런처 설정',
    subtitleNative: '외형, 그래픽, 오디오 및 일반 환경설정',
    subtitleWeb: '테마, 언어, 디렉터리 미러 및 커뮤니티 SSO',
    close: '설정 닫기',
    closeNotice: '알림 닫기',
    search: '설정 검색',
    searchEmpty: '일치하는 설정 없음',
    tabAll: '전체',
    tabGeneral: '일반',
    tabDisplay: '그래픽',
    tabAudio: '오디오',
    tabTelemetry: '텔레메트리',
    tabNetwork: 'SSO 및 미러',
    tabUpdate: '업데이트',
    appearance: '외형 및 언어',
    themeDark: '다크',
    themeLight: '라이트',
    themeSystem: '시스템',
    tipThemeDark: '눈부심이 적은 어두운 슬레이트 테마를 사용합니다.',
    tipThemeLight: '밝고 따뜻한 라이트 테마를 사용합니다.',
    tipThemeSystem: '운영체제의 다크/라이트 모드 설정을 자동으로 따릅니다.',
    themeStyle: '스타일',
    styleDefault: '기본',
    styleFlat: '플랫',
    tipThemeStyle: '화면의 모양을 선택합니다. 다크와 라이트 테마에서 모두 쓸 수 있습니다.',
    uiScale: 'UI 배율',
    tipUiScale: '런처, 사이드바 및 설정 서랍의 글자와 컨트롤 배율을 조절합니다 (90%–140%).',
    language: '표시 언어',
    tipLanguage: '클라이언트 인터페이스 언어를 전환하고 서버에 선호 언어를 알립니다.',
    systemGeneral: '시스템 및 일반',
    registerProtocol: 'dmrun:// 프로토콜 등록',
    tipRegisterProtocol: '운영체제에 dmrun:// 및 dmruns:// URL 핸들러를 등록해 웹 링크로 데스크톱 클라이언트를 바로 실행합니다.',
    developerMode: '개발자 모드',
    tipDeveloperMode: '실시간 공간 음향 텔레메트리, 오디오/TGUI 백엔드 정보, GPU 및 Mega-Atlas 성능 진단 패널을 표시합니다.',
    rendererQuality: '렌더링 및 네트워크',
    presetPerformance: '성능 우선',
    presetCrisp: '선명한 픽셀',
    presetBalanced: '균형',
    presetUltra: '울트라 광원',
    tipPresetPerformance: '안티앨리어싱·광선 그림자·전역 조명을 끄고 맵 필터를 간소화하여 내장 GPU 및 저사양 기기의 부하를 최소화합니다.',
    tipPresetCrisp: '안티앨리어싱과 전역 조명을 꺼서 클래식 SS13 의 선명한 도트 화질과 최소 GPU 부하를 유지합니다.',
    tipPresetBalanced: '선형 텍스처 필터링으로 부드러운 윤곽과 높은 프레임률을 함께 제공합니다.',
    tipPresetUltra: '안티앨리어싱과 2D Radiance Cascades 실시간 전역 조명을 활성화하여 부드러운 간접광을 구현합니다.',
    reducePlaneFilters: '맵 필터 간소화',
    tipReducePlaneFilters: '무거운 블룸·AO·블러 필터 패스를 생략하여 저사양 GPU 의 프레임 저하를 줄입니다.',
    gpuPreference: 'GPU 선호',
    gpuPrefAuto: '자동',
    gpuPrefLowPower: '내장 절전',
    gpuPrefHighPerf: '외장 고성능',
    tipGpuPreference: '하이브리드 그래픽 노트북에서 백그라운드 3D 게임과 함께 실행할 때는 내장 절전을 권장합니다. 재시작 후 적용됩니다.',
    resolutionScale: '해상도 배율',
    tipResolutionScale: '게임 뷰포트 내부 렌더링 해상도 배율(50%–200%)을 조절합니다. 낮추면 FPS 향상, 높이면 선명도가 증가합니다.',
    maxFps: '프레임 제한',
    fpsFollowDisplay: '모니터 주사율에 맞추기',
    fpsUnlimited: '무제한',
    tipMaxFps: '수직 동기화와 상호 배타적입니다. 모니터 주사율에 맞추기를 선택하면 수직 동기화가 켜지고, 고정 프레임 제한이나 무제한을 선택하면 꺼집니다.',
    radianceCascades: '전역 조명',
    tipRadianceCascades: '실시간 2D Radiance Cascades 전역 조명을 활성화합니다 (게임 중 Ctrl+Alt+F8 로 전환, 끄면 클래식 SS13 조명 유지).',
    giIntensity: '전역 조명 강도',
    tipGiIntensity: '2D Radiance Cascades 전역 조명의 간접광 밝기와 환경 차폐 강도를 조절합니다 (0%–150%).',
    mapScaling: '맵 스케일링',
    scaleFit: '창에 맞춤',
    scaleInteger: '정수 배율',
    scalePixel: '원본 1:1',
    scaleStretch: '늘이기',
    tipMapScaling: '맵 뷰포트 배율 방식을 선택합니다: 창에 맞춤, 정수 배율, 원본 1:1, 또는 화면 늘이기.',
    antiAliasing: '안티앨리어싱',
    aaOff: '끄기',
    aaSmaa: 'SMAA',
    aaSharpBilinear: '선명한 쌍선형',
    aaXbrLite: 'xBR-Lite',
    tipAntiAliasing: '픽셀 업스케일링 및 안티앨리어싱 방식을 선택합니다.',
    bloom: 'HDR 블룸',
    bloomOff: '끄기',
    bloomSubtle: '약하게',
    bloomMedium: '중간',
    tipBloom: '밝은 광원 주위에 부드러운 HDR 빛 번짐 효과를 추가합니다.',
    tonemap: '톤 매핑',
    tonemapOff: '끄기',
    tonemapAces: 'ACES 필름',
    tipTonemap: 'ACES 톤 매핑으로 하이라이트 뭉개짐을 줄이고 명암을 자연스럽게 유지합니다.',
    dustDensity: '먼지 입자 밀도',
    tipDustDensity: '볼류메트릭 광선 안의 부유 먼지 입자 밀도를 조절합니다 (0%–100%).',
    volumetricBeams: '볼류메트릭 손전등 광선',
    tipVolumetricBeams: '손전등과 방향성 조명에 입체 광선 산란 효과를 적용합니다.',
    smoothLighting: '부드러운 조명',
    tipSmoothLighting: '조명 레이어를 부드럽게 보간하여 타일 경계를 자연스럽게 완화합니다.',
    hidpiMaptext: '고해상도 맵 텍스트',
    tipHidpiMaptext: '고해상도 디스플레이에서 맵 위 텍스트를 선명하게 렌더링합니다.',
    atmosphere: '비네트 및 디더링',
    tipAtmosphere: '미세한 가장자리 비네트와 디더링으로 어두운 영역의 계단 현상을 줄입니다.',
    sharpening: 'CAS 선명화',
    tipSharpening: '대비 적응 선명화(CAS)로 스프라이트 윤곽을 또렷하게 보정합니다.',
    directionalSoundHud: '소리 방향 표시',
    acousticOff: '끄기',
    acousticMinimal: '간략히',
    acousticAccessibility: '접근성',
    tipDirectionalSoundHud: '주변 주요 소리의 방향을 화면 가장자리에 시각적으로 표시합니다.',
    povRecord: '로컬 POV 녹화',
    tipPovRecord: '최근 3분(최대 32 MiB)의 화면, 채팅, 상태 패널을 이 기기에 임시 보관합니다.',
    autoSaveReplayOnExit: '종료 시 전체 리플레이 자동 저장',
    tipAutoSaveReplayOnExit: '접속 중 전체 세션을 자동 녹화(3분 제한 없음, 최대 256 MiB)하고 라운드 종료/연결 해제/종료 시 .dmrec 파일로 저장합니다.',
    savePovClip: '클립 저장 (.dmrec) · Alt+F9',
    floatMode: '플로팅',
    dockMode: '사이드 고정',
    tipFloatMode: '플로팅 모드: 설정 창을 자유롭게 이동하고 게임 화면을 클릭해 플레이하면서 실시간으로 설정을 조정할 수 있습니다.',
    dragTitleHint: '드래그하여 이동 (더블클릭으로 위치 초기화)',
    smoothCamera: '부드러운 이동 보간',
    tipSmoothCamera: '타일 간 캐릭터 이동과 카메라 전환을 프레임 단위로 부드럽게 보간합니다.',
    fogOfWar: '부드러운 광선 그림자',
    tipFogOfWar: 'GPU 2D DDA 레이마칭으로 벽과 장애물 뒤의 부드러운 시야 가림과 전장의 안개를 계산합니다.',
    vsync: '수직 동기화',
    tipVsync: '프레임 제한과 상호 배타적입니다. 켜면 모니터 주사율에 맞춰 티어링을 방지하고, 끄면 아래 프레임 제한 값으로 제어합니다.',
    binaryView: '바이너리 뷰 프로토콜',
    tipBinaryView: '경량 DMRB v1 바이너리 프로토콜(?view=bin)로 대역폭과 파싱 부하를 줄입니다. 미지원 서버에서는 자동으로 JSON 델타로 대체됩니다.',
    movementPrediction: '이동 예측',
    tipMovementPrediction: '로컬에서 이동을 먼저 예측하고 서버 확정 상태와 매끄럽게 보정하여 고지연 환경의 반응성을 높입니다.',
    spatialAudio: '공간 오디오',
    muteAll: '전체 음소거',
    tipMuteAll: '게임 내 모든 오디오 버스와 내장 브라우저 창 소리를 한 번에 음소거합니다.',
    master: '마스터',
    tipMaster: '음악, 효과음, 환경음에 공통으로 적용되는 전체 출력 볼륨입니다.',
    music: '음악',
    tipMusic: '배경 음악, 로비 트랙 및 주크박스 볼륨을 조절합니다.',
    sfx: '효과음',
    tipSfx: '무기, 에어록, 경보 및 월드 상호작용 효과음 볼륨을 조절합니다.',
    ambience: '환경음',
    tipAmbience: '정거장 환기, 기계음 및 구역 배경 환경음 볼륨을 조절합니다.',
    backgroundAudio: '백그라운드 오디오',
    backgroundDuck: '25%로 줄임',
    backgroundMute: '음소거',
    backgroundOff: '볼륨 유지',
    tipBackgroundAudio: '창이 비활성화되거나 최소화되었을 때의 오디오 동작을 설정합니다.',
    spatialAcoustics: '공간 음향',
    tipSpatialAcoustics: '벽 통과 저역 통과 감쇠, 복도 잔향, 진공 감쇠 등 사실적인 정거장 음향을 시뮬레이션합니다.',
    wallOcclusion: '벽 차폐 감쇠',
    tipWallOcclusion: '벽이나 닫힌 문을 통과할 때 소리가 먹먹해지고 작아지는 정도를 조절합니다.',
    hallwayReverb: '복도 잔향',
    tipHallwayReverb: '금속 복도와 구획 내부의 울림 및 잔향 비율을 조절합니다.',
    audioHost: '오디오 백엔드',
    webviewHost: 'TGUI 백엔드',
    vacuum: '진공',
    air: '대기',
    occluded: '차폐됨',
    walls: '벽',
    clear: '개방',
    reverb: '잔향',
    pan: '패닝',
    occludedCount: '차폐',
    gpuAtlas: 'GPU 및 Mega-Atlas',
    avg: '평균',
    drawsLabel: '드로우 / 스프라이트 / 텍스처 / 플레인',
    layers: '레이어',
    entries: '항목',
    evictions: '회 퇴출',
    gpuParticles: 'GPU 파티클',
    giPass: 'Radiance Cascades',
    ssoTitle: '커뮤니티 SSO 제공자',
    ssoAdd: '제공자 추가',
    ssoEmpty: '사용자 지정 SSO 제공자가 없습니다. 서버가 알리는 SSO 는 자동으로 표시됩니다.',
    ssoIdPh: '제공자 ID (예: community-sso)',
    ssoLabelPh: '표시 이름',
    ssoLabelEnPh: '영문 라벨 (선택)',
    ssoEntryPh: '진입 URL ({port}/{state}/{action}/{callback_url} 지원)',
    ssoLoginPh: '포털 로그인 URL (선택)',
    ssoMatchPh: '일치할 서버 호스트, 쉼표 구분 (* 는 전체)',
    ssoSave: '저장',
    ssoUpdated: 'SSO 설정을 저장했습니다.',
    kindHandoff: '서버 핸드오프',
    kindOauth: 'OAuth2 / PKCE',
    kindHub: 'Hub 패스포트',
    mirrorsTitle: '디렉터리 허브 미러',
    mirrorPh: 'https://dmrun.org/api/v1/servers',
    mirrorAdd: '미러 추가',
    mirrorRestore: '기본값 복원',
    tipMirrorRestore: '내장된 공식 지역 및 글로벌 디렉터리 미러 목록으로 초기화합니다.',
    mirrorsUpdated: '디렉터리 미러를 업데이트했습니다.',
    prioritize: '맨 위로',
    remove: '제거',
    cancel: '취소',
    updaterTitle: '앱 업데이트',
    updaterCurrent: '현재 버전',
    updaterIdle: '아래 버튼을 눌러 새 릴리스를 확인하세요.',
    updaterChecking: '업데이트 확인 중…',
    updaterUpToDate: '최신 버전입니다',
    updaterAvailable: '새 업데이트 있음',
    updaterDownloading: '업데이트 다운로드 중…',
    updaterVerifying: 'SHA-256 무결성 검증 중…',
    updaterInstalling: '설치 프로그램 실행 및 재시작 중…',
    updaterError: '업데이트 확인 실패',
    updaterCheckBtn: '업데이트 확인',
    updaterInstallBtn: '지금 업데이트',
    updaterRetryBtn: '다시 시도',
    updaterNotesTitle: '릴리스 노트',
  },
  ru: {
    title: 'Настройки игры',
    titleDev: 'Настройки и телеметрия',
    titleWeb: 'Настройки лаунчера',
    subtitleNative: 'Оформление, графика, звук и общие параметры',
    subtitleWeb: 'Тема, язык, зеркала каталога и SSO',
    close: 'Закрыть настройки',
    closeNotice: 'Скрыть уведомление',
    search: 'Поиск настроек',
    searchEmpty: 'Подходящих настроек нет',
    tabAll: 'Все',
    tabGeneral: 'Общие',
    tabDisplay: 'Графика',
    tabAudio: 'Звук',
    tabTelemetry: 'Телеметрия',
    tabNetwork: 'SSO и зеркала',
    tabUpdate: 'Обновления',
    appearance: 'Оформление и язык',
    themeDark: 'Тёмная',
    themeLight: 'Светлая',
    themeSystem: 'Системная',
    tipThemeDark: 'Тёмная графитовая тема со сниженной яркостью.',
    tipThemeLight: 'Светлая тёплая пергаментная тема.',
    tipThemeSystem: 'Автоматически следовать светлой или тёмной теме операционной системы.',
    themeStyle: 'Стиль',
    styleDefault: 'Обычный',
    styleFlat: 'Плоский',
    tipThemeStyle: 'Внешний вид интерфейса, работает и в тёмной, и в светлой теме.',
    uiScale: 'Масштаб интерфейса',
    tipUiScale: 'Масштабирование текста и элементов лаунчера, боковой панели и настроек (90%–140%).',
    language: 'Язык интерфейса',
    tipLanguage: 'Переключить язык интерфейса клиента и передать предпочтение серверу.',
    systemGeneral: 'Система и общие',
    registerProtocol: 'Зарегистрировать dmrun://',
    tipRegisterProtocol: 'Зарегистрировать обработчики dmrun:// и dmruns:// в ОС, чтобы ссылки серверов открывались прямо в клиенте.',
    developerMode: 'Режим разработчика',
    tipDeveloperMode: 'Показать диагностику: живую пространственную акустику, аудио/TGUI бэкенды, GPU и статистику Mega-Atlas.',
    rendererQuality: 'Рендер и сеть',
    presetPerformance: 'Производит.',
    presetCrisp: 'Чёткие пиксели',
    presetBalanced: 'Баланс',
    presetUltra: 'Ультра',
    tipPresetPerformance: 'Отключает сглаживание, тени и GI, а также упрощает фильтры карты для минимальной нагрузки на встроенные и слабые GPU.',
    tipPresetCrisp: 'Отключает сглаживание и глобальное освещение для классической чёткости пикселей и минимальной нагрузки на GPU.',
    tipPresetBalanced: 'Включает линейную фильтрацию текстур при сохранении высокого FPS.',
    tipPresetUltra: 'Включает сглаживание и 2D Radiance Cascades GI в реальном времени для мягкого освещения.',
    reducePlaneFilters: 'Упростить фильтры',
    tipReducePlaneFilters: 'Пропускать тяжёлые фильтры свечения, AO и размытия для снижения нагрузки на слабых GPU.',
    gpuPreference: 'Выбор GPU',
    gpuPrefAuto: 'Авто',
    gpuPrefLowPower: 'Встроенный',
    gpuPrefHighPerf: 'Дискретный',
    tipGpuPreference: 'На ноутбуках с гибридной графикой при запущенных фоновых 3D-играх выберите встроенный GPU. Применяется после перезапуска.',
    resolutionScale: 'Масштаб разрешения',
    tipResolutionScale: 'Множитель внутреннего разрешения игрового окна (50%–200%). Ниже — выше FPS, выше — чётче детали.',
    maxFps: 'Лимит FPS',
    fpsFollowDisplay: 'По частоте монитора',
    fpsUnlimited: 'Без ограничений',
    tipMaxFps: 'Взаимоисключающая настройка с вертикальной синхронизацией: выбор частоты монитора включает VSync, фиксированный лимит или «Без ограничений» отключает его.',
    radianceCascades: 'Глобальное освещение',
    tipRadianceCascades: 'Включить 2D Radiance Cascades GI в реальном времени (в игре переключается по Ctrl+Alt+F8; выкл. сохраняет классический свет SS13).',
    giIntensity: 'Интенсивность GI',
    tipGiIntensity: 'Настройка яркости отражённого света и затенения 2D Radiance Cascades (0%–150%).',
    mapScaling: 'Масштаб карты',
    scaleFit: 'По окну',
    scaleInteger: 'Целочисленный',
    scalePixel: 'Пиксель 1:1',
    scaleStretch: 'Растянуть',
    tipMapScaling: 'Способ масштабирования карты: по окну, целочисленный шаг, масштаб 1:1 или растягивание.',
    antiAliasing: 'Сглаживание',
    aaOff: 'Выкл.',
    aaSmaa: 'SMAA',
    aaSharpBilinear: 'Чёткий билинейный',
    aaXbrLite: 'xBR-Lite',
    tipAntiAliasing: 'Выберите алгоритм масштабирования и сглаживания пикселей.',
    bloom: 'HDR-свечение',
    bloomOff: 'Выкл.',
    bloomSubtle: 'Слабое',
    bloomMedium: 'Среднее',
    tipBloom: 'Мягкое HDR-свечение вокруг ярких источников света.',
    tonemap: 'Тональная коррекция',
    tonemapOff: 'Выкл.',
    tonemapAces: 'ACES (кино)',
    tipTonemap: 'Применяет кривую ACES для естественной передачи ярких и тёмных участков.',
    dustDensity: 'Плотность пыли',
    tipDustDensity: 'Плотность частиц пыли в объёмных лучах света (0%–100%).',
    volumetricBeams: 'Объёмные лучи фонаря',
    tipVolumetricBeams: 'Отображать объёмное рассеяние света от фонарей и прожекторов.',
    smoothLighting: 'Плавное освещение',
    tipSmoothLighting: 'Сглаживать переходы освещения между тайлами станции.',
    hidpiMaptext: 'Чёткий текст на карте',
    tipHidpiMaptext: 'Отрисовывать всплывающий текст на карте в нативном HiDPI-разрешении.',
    atmosphere: 'Виньетка и дизеринг',
    tipAtmosphere: 'Лёгкое затемнение краёв и дизеринг для устранения полос в тенях.',
    sharpening: 'Резкость CAS',
    tipSharpening: 'Адаптивное повышение резкости (CAS) для чётких контуров спрайтов.',
    directionalSoundHud: 'Индикатор направления звука',
    acousticOff: 'Выкл.',
    acousticMinimal: 'Минимальный',
    acousticAccessibility: 'Спец. возможности',
    tipDirectionalSoundHud: 'Показывать визуальные метки направления ближайших источников звука.',
    povRecord: 'Локальная запись POV',
    tipPovRecord: 'Хранить последние 3 минуты (до 32 МиБ) видео, чата и панели статуса на устройстве.',
    autoSaveReplayOnExit: 'Автосохранение полной записи при выходе',
    tipAutoSaveReplayOnExit: 'Автоматически записывать всю сессию (без лимита 3 мин, до 256 МиБ) и сохранять .dmrec при завершении раунда или выходе.',
    savePovClip: 'Сохранить клип (.dmrec) · Alt+F9',
    floatMode: 'Плавающее окно',
    dockMode: 'Закрепить',
    tipFloatMode: 'Плавающий режим: перемещайте окно настроек и кликайте по карте, чтобы играть во время настройки.',
    dragTitleHint: 'Перетащите заголовок (двойной клик — сброс позиции)',
    smoothCamera: 'Плавное движение',
    tipSmoothCamera: 'Плавная покадровая интерполяция шагов и камеры для высокого FPS без рывков по тайлам.',
    fogOfWar: 'Мягкие тени лучами',
    tipFogOfWar: 'Мягкое затенение линии обзора и туман войны за стенами на базе GPU 2D DDA.',
    vsync: 'Вертикальная синхронизация',
    tipVsync: 'Взаимоисключающая настройка с лимитом FPS: синхронизирует кадры с частотой монитора; при отключении действует выбранный лимит FPS.',
    binaryView: 'Бинарный протокол вида',
    tipBinaryView: 'Компактный бинарный протокол DMRB v1 (?view=bin) снижает трафик и нагрузку, с автооткатом на JSON-дельту.',
    movementPrediction: 'Предсказание движения',
    tipMovementPrediction: 'Локальное предсказание шагов с плавной сверкой с сервером уменьшает ощутимую задержку.',
    spatialAudio: 'Пространственный звук',
    muteAll: 'Отключить весь звук',
    tipMuteAll: 'Отключить все игровые аудиошины и звук встроенных веб-окон.',
    master: 'Общая громкость',
    tipMaster: 'Общая громкость вывода для музыки, эффектов и окружения.',
    music: 'Музыка',
    tipMusic: 'Громкость фоновой музыки, лобби и музыкальных автоматов.',
    sfx: 'Эффекты',
    tipSfx: 'Громкость оружия, шлюзов, тревог и звуков взаимодействия.',
    ambience: 'Окружение',
    tipAmbience: 'Громкость вентиляции станции, гула механизмов и фоновых звуков зон.',
    backgroundAudio: 'Звук в фоне',
    backgroundDuck: 'Снизить до 25%',
    backgroundMute: 'Без звука',
    backgroundOff: 'Не менять',
    tipBackgroundAudio: 'Поведение звука при потере фокуса или сворачивании окна: приглушить до 25%, выключить или оставить прежним.',
    spatialAcoustics: 'Пространственная акустика',
    tipSpatialAcoustics: 'Реалистичная акустика станции: глушение за стенами, реверберация коридоров и затухание в вакууме.',
    wallOcclusion: 'Глушение стенами',
    tipWallOcclusion: 'Интенсивность фильтрации и ослабления звуков за стенами и закрытыми дверьми.',
    hallwayReverb: 'Реверберация коридоров',
    tipHallwayReverb: 'Уровень эха и реверберации в металлических коридорах и отсеках.',
    audioHost: 'Аудио бэкенд',
    webviewHost: 'TGUI бэкенд',
    vacuum: 'ВАКУУМ',
    air: 'воздух',
    occluded: 'ПЕРЕКРЫТО',
    walls: 'стен',
    clear: 'ОТКРЫТО',
    reverb: 'Реверб',
    pan: 'Панорама',
    occludedCount: 'Перекрыто',
    gpuAtlas: 'GPU и Mega-Atlas',
    avg: 'ср.',
    drawsLabel: 'Вызовы / Спрайты / Текстуры / Плоскости',
    layers: 'слоёв',
    entries: 'записей',
    evictions: 'вытеснений',
    gpuParticles: 'GPU частицы',
    giPass: 'Radiance Cascades',
    ssoTitle: 'Провайдеры SSO сообщества',
    ssoAdd: 'Добавить',
    ssoEmpty: 'Пользовательские провайдеры SSO не настроены. SSO от сервера показывается автоматически.',
    ssoIdPh: 'ID провайдера (напр. community-sso)',
    ssoLabelPh: 'Отображаемое название',
    ssoLabelEnPh: 'Английское название (необяз.)',
    ssoEntryPh: 'URL входа (поддерживает {port}/{state}/{action}/{callback_url})',
    ssoLoginPh: 'URL страницы входа портала (необяз.)',
    ssoMatchPh: 'Хосты серверов через запятую (* для всех)',
    ssoSave: 'Сохранить',
    ssoUpdated: 'Настройки SSO сохранены.',
    kindHandoff: 'Передача сервера',
    kindOauth: 'OAuth2 / PKCE',
    kindHub: 'Паспорт Hub',
    mirrorsTitle: 'Зеркала каталога',
    mirrorPh: 'https://dmrun.org/api/v1/servers',
    mirrorAdd: 'Добавить зеркало',
    mirrorRestore: 'По умолчанию',
    tipMirrorRestore: 'Сбросить список зеркал каталога к встроенным официальным значениям.',
    mirrorsUpdated: 'Список зеркал каталога обновлён.',
    prioritize: 'Вверх',
    remove: 'Удалить',
    cancel: 'Отмена',
    updaterTitle: 'Обновления приложения',
    updaterCurrent: 'Текущая версия',
    updaterIdle: 'Нажмите ниже, чтобы проверить наличие обновлений.',
    updaterChecking: 'Проверка обновлений…',
    updaterUpToDate: 'Установлена последняя версия',
    updaterAvailable: 'Доступно обновление',
    updaterDownloading: 'Загрузка обновления…',
    updaterVerifying: 'Проверка контрольной суммы SHA-256…',
    updaterInstalling: 'Запуск установщика и перезапуск…',
    updaterError: 'Ошибка проверки обновлений',
    updaterCheckBtn: 'Проверить обновления',
    updaterInstallBtn: 'Обновить сейчас',
    updaterRetryBtn: 'Повторить',
    updaterNotesTitle: 'Список изменений',
  },
  es: {
    title: 'Ajustes del juego',
    titleDev: 'Ajustes y telemetría',
    titleWeb: 'Ajustes del lanzador',
    subtitleNative: 'Apariencia, pantalla, audio y preferencias generales',
    subtitleWeb: 'Tema, idioma, espejos de directorio y SSO',
    close: 'Cerrar ajustes',
    closeNotice: 'Cerrar aviso',
    search: 'Buscar ajustes',
    searchEmpty: 'No hay ajustes que coincidan',
    tabAll: 'Todo',
    tabGeneral: 'General',
    tabDisplay: 'Pantalla',
    tabAudio: 'Audio',
    tabTelemetry: 'Telemetría',
    tabNetwork: 'SSO y espejos',
    tabUpdate: 'Actualizaciones',
    appearance: 'Apariencia e idioma',
    themeDark: 'Oscuro',
    themeLight: 'Claro',
    themeSystem: 'Sistema',
    tipThemeDark: 'Usa el tema oscuro de bajo deslumbramiento.',
    tipThemeLight: 'Usa el tema claro cálido.',
    tipThemeSystem: 'Sigue automáticamente la apariencia clara u oscura del sistema operativo.',
    themeStyle: 'Estilo',
    styleDefault: 'Predeterminado',
    styleFlat: 'Plano',
    tipThemeStyle: 'Elige el aspecto de la interfaz, tanto en el tema oscuro como en el claro.',
    uiScale: 'Escala de interfaz',
    tipUiScale: 'Ajusta el tamaño de texto y controles del lanzador, barra lateral y panel de ajustes (90%–140%).',
    language: 'Idioma',
    tipLanguage: 'Cambia el idioma de la interfaz del cliente y sincroniza tu preferencia con el servidor.',
    systemGeneral: 'Sistema y general',
    registerProtocol: 'Registrar protocolo dmrun://',
    tipRegisterProtocol: 'Registra dmrun:// y dmruns:// en el sistema para abrir enlaces de servidores directamente en el cliente de escritorio.',
    developerMode: 'Modo desarrollador',
    tipDeveloperMode: 'Muestra diagnósticos internos: telemetría acústica espacial, backends de audio/TGUI y métricas de GPU y Mega-Atlas.',
    rendererQuality: 'Renderizado y red',
    presetPerformance: 'Rendimiento',
    presetCrisp: 'Píxel nítido',
    presetBalanced: 'Equilibrado',
    presetUltra: 'Ultra',
    tipPresetPerformance: 'Desactiva antialiasing, sombras suaves y GI y simplifica filtros del mapa para GPU integradas o de gama baja.',
    tipPresetCrisp: 'Píxeles nítidos por vecino más cercano sin antialiasing ni GI para claridad clásica de SS13 y mínimo uso de GPU.',
    tipPresetBalanced: 'Activa filtrado lineal suave manteniendo altos FPS.',
    tipPresetUltra: 'Activa antialiasing e iluminación global 2D Radiance Cascades en tiempo real.',
    reducePlaneFilters: 'Simplificar filtros',
    tipReducePlaneFilters: 'Omite filtros pesados de bloom, AO y desenfoque para reducir la carga en GPU modestas.',
    gpuPreference: 'Preferencia de GPU',
    gpuPrefAuto: 'Automático',
    gpuPrefLowPower: 'Ahorro iGPU',
    gpuPrefHighPerf: 'Alto rendimiento',
    tipGpuPreference: 'En portátiles con gráfica híbrida ejecutando juegos 3D en segundo plano, elige Ahorro iGPU. Se aplica al reiniciar.',
    resolutionScale: 'Escala de resolución',
    tipResolutionScale: 'Escala la resolución interna de renderizado (50%–200%). Menos aumenta FPS; más mejora la nitidez.',
    maxFps: 'Límite de FPS',
    fpsFollowDisplay: 'Igualar frecuencia del monitor',
    fpsUnlimited: 'Sin límite',
    tipMaxFps: 'Excluyente con la sincronización vertical: elegir la frecuencia del monitor activa VSync, mientras que un límite fijo o Sin límite lo desactiva.',
    radianceCascades: 'Iluminación global',
    tipRadianceCascades: 'Activa 2D Radiance Cascades GI en tiempo real (pulsa Ctrl+Alt+F8 en partida para alternar; desactivado conserva la luz clásica).',
    giIntensity: 'Intensidad de GI',
    tipGiIntensity: 'Ajusta el brillo de luz indirecta y oclusión ambiental de 2D Radiance Cascades (0%–150%).',
    mapScaling: 'Escala del mapa',
    scaleFit: 'Ajustar a ventana',
    scaleInteger: 'Píxel entero',
    scalePixel: 'Nativo 1:1',
    scaleStretch: 'Estirar',
    tipMapScaling: 'Elige cómo escalar el mapa: ajustar a la ventana, múltiplos enteros, píxeles 1:1 o estirar.',
    antiAliasing: 'Antialiasing',
    aaOff: 'Desactivado',
    aaSmaa: 'SMAA',
    aaSharpBilinear: 'Bilineal nítido',
    aaXbrLite: 'xBR-Lite',
    tipAntiAliasing: 'Elige el método de escalado y suavizado de bordes de sprites.',
    bloom: 'Resplandor HDR',
    bloomOff: 'Desactivado',
    bloomSubtle: 'Leve',
    bloomMedium: 'Medio',
    tipBloom: 'Añade un resplandor HDR suave alrededor de fuentes de luz brillantes.',
    tonemap: 'Mapeo de tonos',
    tonemapOff: 'Desactivado',
    tonemapAces: 'ACES fílmico',
    tipTonemap: 'Aplica mapeo de tonos ACES para evitar saturación en zonas muy iluminadas.',
    dustDensity: 'Densidad de polvo',
    tipDustDensity: 'Ajusta la densidad de motas de polvo en haces volumétricos (0%–100%).',
    volumetricBeams: 'Haces volumétricos de linterna',
    tipVolumetricBeams: 'Muestra conos de luz volumétrica en linternas y focos direccionales.',
    smoothLighting: 'Iluminación suave',
    tipSmoothLighting: 'Suaviza la transición de luz entre casillas para reducir bordes bruscos.',
    hidpiMaptext: 'Texto de mapa HiDPI',
    tipHidpiMaptext: 'Renderiza el texto flotante del mapa a resolución nativa en pantallas HiDPI.',
    atmosphere: 'Viñeta y tramado',
    tipAtmosphere: 'Aplica una viñeta sutil y tramado para reducir bandas en sombras oscuras.',
    sharpening: 'Nitidez CAS',
    tipSharpening: 'Aplica nitidez adaptativa de contraste (CAS) para realzar bordes de píxeles.',
    directionalSoundHud: 'HUD de dirección de sonido',
    acousticOff: 'Desactivado',
    acousticMinimal: 'Mínimo',
    acousticAccessibility: 'Accesibilidad',
    tipDirectionalSoundHud: 'Muestra indicadores visuales direccionales para sonidos cercanos.',
    povRecord: 'Grabar POV local',
    tipPovRecord: 'Guarda los últimos 3 minutos (hasta 32 MiB) de partida, chat y estado en este dispositivo.',
    autoSaveReplayOnExit: 'Autoguardar grabación completa al salir',
    tipAutoSaveReplayOnExit: 'Graba automáticamente toda la sesión (sin límite de 3 min, hasta 256 MiB) y guarda el archivo .dmrec al terminar la ronda o salir.',
    savePovClip: 'Guardar clip (.dmrec) · Alt+F9',
    floatMode: 'Flotante',
    dockMode: 'Acoplar',
    tipFloatMode: 'Modo flotante: arrastra la ventana de ajustes y haz clic en el mapa para jugar mientras ajustas las opciones.',
    dragTitleHint: 'Arrastra para mover ajustes (doble clic para restablecer)',
    smoothCamera: 'Movimiento suave',
    tipSmoothCamera: 'Interpola suavemente el movimiento y la cámara entre casillas para gran fluidez a altos FPS.',
    fogOfWar: 'Sombras suaves por rayos',
    tipFogOfWar: 'Calcula sombras suaves de línea de visión y niebla de guerra tras los muros con 2D DDA en GPU.',
    vsync: 'Sincronización vertical',
    tipVsync: 'Excluyente con el límite de FPS: sincroniza con la frecuencia nativa del monitor sin tearing; al desactivarla se aplica el límite de FPS inferior.',
    binaryView: 'Protocolo binario de vista',
    tipBinaryView: 'Usa el protocolo binario compacto DMRB v1 (?view=bin) para menor ancho de banda y decodificación rápida con respaldo JSON.',
    movementPrediction: 'Predicción de movimiento',
    tipMovementPrediction: 'Predice el movimiento localmente y lo reconcilia con el servidor para reducir la latencia percibida.',
    spatialAudio: 'Audio espacial',
    muteAll: 'Silenciar todo',
    tipMuteAll: 'Silencia todos los buses de audio del juego y ventanas web integradas.',
    master: 'Maestro',
    tipMaster: 'Volumen general aplicado a música, efectos y ambiente.',
    music: 'Música',
    tipMusic: 'Ajusta el volumen de música de fondo, sala de espera y gramolas.',
    sfx: 'Efectos',
    tipSfx: 'Ajusta el volumen de armas, esclusas, alarmas e interacciones del mundo.',
    ambience: 'Ambiente',
    tipAmbience: 'Ajusta el volumen de ventilación, maquinaria y ambiente de cada zona.',
    backgroundAudio: 'Audio en segundo plano',
    backgroundDuck: 'Reducir al 25%',
    backgroundMute: 'Silenciar',
    backgroundOff: 'Mantener volumen',
    tipBackgroundAudio: 'Comportamiento del audio cuando la ventana pierde foco o se minimiza: reducir al 25%, silenciar o mantener.',
    spatialAcoustics: 'Acústica espacial',
    tipSpatialAcoustics: 'Simula acústica realista: atenuación paso bajo tras muros, reverberación en pasillos y vacío.',
    wallOcclusion: 'Oclusión por muros',
    tipWallOcclusion: 'Controla cuánto amortiguan los muros y puertas cerradas los sonidos lejanos.',
    hallwayReverb: 'Reverberación de pasillos',
    tipHallwayReverb: 'Controla la intensidad del eco en pasillos metálicos y compartimentos.',
    audioHost: 'Backend de audio',
    webviewHost: 'Backend TGUI',
    vacuum: 'VACÍO',
    air: 'aire',
    occluded: 'OCLUIDO',
    walls: 'muros',
    clear: 'DESPEJADO',
    reverb: 'Reverb',
    pan: 'Balance',
    occludedCount: 'Ocluidos',
    gpuAtlas: 'GPU y Mega-Atlas',
    avg: 'prom.',
    drawsLabel: 'Dibujos / Sprites / Texturas / Planos',
    layers: 'capas',
    entries: 'entradas',
    evictions: 'expulsiones',
    gpuParticles: 'Partículas GPU',
    giPass: 'Radiance Cascades',
    ssoTitle: 'Proveedores SSO comunitarios',
    ssoAdd: 'Añadir',
    ssoEmpty: 'No hay proveedores SSO personalizados. El SSO anunciado por el servidor aparece automáticamente.',
    ssoIdPh: 'ID de proveedor (p. ej. community-sso)',
    ssoLabelPh: 'Nombre visible',
    ssoLabelEnPh: 'Etiqueta en inglés (opcional)',
    ssoEntryPh: 'URL de entrada (admite {port}/{state}/{action}/{callback_url})',
    ssoLoginPh: 'URL de inicio de sesión (opcional)',
    ssoMatchPh: 'Dominios de servidor separados por comas (* para todos)',
    ssoSave: 'Guardar',
    ssoUpdated: 'Proveedores SSO guardados.',
    kindHandoff: 'Transferencia de servidor',
    kindOauth: 'OAuth2 / PKCE',
    kindHub: 'Pasaporte Hub',
    mirrorsTitle: 'Espejos de directorio',
    mirrorPh: 'https://dmrun.org/api/v1/servers',
    mirrorAdd: 'Añadir espejo',
    mirrorRestore: 'Restaurar predeterminados',
    tipMirrorRestore: 'Restablece los espejos del directorio a la lista oficial integrada.',
    mirrorsUpdated: 'Espejos de directorio actualizados.',
    prioritize: 'Subir',
    remove: 'Quitar',
    cancel: 'Cancelar',
    updaterTitle: 'Actualizaciones',
    updaterCurrent: 'Versión actual',
    updaterIdle: 'Pulsa abajo para comprobar nuevas versiones.',
    updaterChecking: 'Buscando actualizaciones…',
    updaterUpToDate: 'Estás al día',
    updaterAvailable: 'Actualización disponible',
    updaterDownloading: 'Descargando actualización…',
    updaterVerifying: 'Verificando integridad SHA-256…',
    updaterInstalling: 'Iniciando instalador y reiniciando…',
    updaterError: 'Error al buscar actualizaciones',
    updaterCheckBtn: 'Buscar actualizaciones',
    updaterInstallBtn: 'Actualizar ahora',
    updaterRetryBtn: 'Reintentar',
    updaterNotesTitle: 'Notas de la versión',
  },
} as const;

type CopyKey = keyof typeof COPY.en;

export function defaultSettingsState(locale: Locale = 'zh-Hans'): SettingsOverlayState {
  return {
    themeMode: 'dark',
    themeStyle: 'default',
    uiScale: 1.0,
    locale,
    playerName: 'Spaceman',
    preferBinaryView: true,
    autoSaveReplayOnExit: false,
    developerMode: false,
    render: {
      preset: 'original',
      resolutionScale: 1.0,
      smoothCamera: true,
      antiAliasing: 'off', smoothLighting: false, bloom: 'off', tonemap: 'off',
      sharpening: 0, hidpiMaptext: true, atmosphere: false,
      fogOfWar: true,
      radianceCascades: false,
      giIntensity: 0.7,
      vsync: true,
      maxFps: 0,
      mapScaling: 'fit',
      reducePlaneFilters: false,
      gpuPreference: 'auto',
    },
    audio: {
      muted: false,
      master: 0.85,
      music: 0.70,
      sfx: 0.90,
      ambience: 0.65,
      backgroundAudio: 'duck',
      spatialAcoustics: true,
      occlusionStrength: 1.0,
      reverbAmount: 0.35,
    },
    directoryMirrors: [...DEFAULT_DIRECTORY_MIRRORS],
    ssoProviders: [],
    backends: {
      audio: 'Rodio + Symphonia (3A Spatial DSP)',
      webview: 'Native WebView',
      gpu: 'Hardware GPU',
      gpuBackend: 'GPU',
      gpuDeviceType: 'DiscreteGpu',
    },
  };
}

export function resolveEffectiveTheme(mode: ThemeMode, win: Window = window): 'dark' | 'light' {
  if (mode === 'light') return 'light';
  if (mode === 'dark') return 'dark';
  try {
    return win.matchMedia?.('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  } catch {
    return 'dark';
  }
}

export function applyThemeMode(doc: Document, mode: ThemeMode): 'dark' | 'light' {
  const effective = resolveEffectiveTheme(mode, doc.defaultView ?? window);
  doc.documentElement.dataset.theme = effective;
  doc.documentElement.style.colorScheme = effective;
  return effective;
}

export function applyThemeStyle(doc: Document, raw: unknown): ThemeStyle {
  const style = normalizeThemeStyle(raw);
  // The replay page is built from the game page and keeps its own look
  if (style === 'flat' && !/[?&]replay=/.test(doc.location?.search ?? '')) doc.documentElement.dataset.style = style;
  else delete doc.documentElement.dataset.style;
  return style;
}

export function normalizeThemeStyle(raw: unknown): ThemeStyle {
  return raw === 'flat' ? 'flat' : 'default';
}

/**
 * Subscribe to OS `prefers-color-scheme: light` changes so `system` theme mode updates live.
 */
export function watchSystemTheme(
  win: Window,
  onChange: (effective: 'dark' | 'light') => void,
  signal?: AbortSignal,
): () => void {
  if (typeof win.matchMedia !== 'function') return () => {};
  let mq: MediaQueryList;
  try {
    mq = win.matchMedia('(prefers-color-scheme: light)');
  } catch {
    return () => {};
  }
  const handler = () => onChange(mq.matches ? 'light' : 'dark');
  const cleanup = () => {
    try {
      if (typeof mq.removeEventListener === 'function') mq.removeEventListener('change', handler);
      else if (typeof mq.removeListener === 'function') mq.removeListener(handler);
    } catch { /* ignore */ }
  };
  try {
    if (typeof mq.addEventListener === 'function') mq.addEventListener('change', handler);
    else if (typeof mq.addListener === 'function') mq.addListener(handler);
  } catch {
    return () => {};
  }
  if (signal) {
    if (signal.aborted) {
      cleanup();
      return () => {};
    }
    signal.addEventListener('abort', cleanup, { once: true });
  }
  return cleanup;
}

function normalizePreset(raw: unknown): GraphicsPresetId {
  const s = String(raw ?? '').toLowerCase().replace(/[\s-]+/g, '_');
  if (s === 'performance' || s === 'low' || s === 'fast' || s === 'low_end') return 'performance';
  if (s === 'ultra' || s === 'ultragi') return 'ultra';
  if (s === 'balanced' || s === 'medium' || s === 'high') return 'high';
  return s === 'custom' ? 'custom' : namedPreset(s) ?? 'original';
}

function normalizeGpuPreference(raw: unknown): GpuPreference {
  const s = String(raw ?? '').toLowerCase().replace(/[\s-]+/g, '_');
  if (s === 'low_power' || s === 'lowpower' || s === 'igpu' || s === 'integrated') return 'low_power';
  if (s === 'high_performance' || s === 'highperformance' || s === 'dgpu' || s === 'discrete') return 'high_performance';
  return 'auto';
}

function normalizeMapScaling(raw: unknown): MapScalingMode {
  const s = String(raw ?? '').toLowerCase().trim();
  if (s === 'integer' || s === 'pixel' || s === 'stretch') return s;
  return 'fit';
}

function normalizeBackgroundAudio(raw: unknown): BackgroundAudioMode {
  const s = String(raw ?? '').toLowerCase().trim();
  if (s === 'mute' || s === 'off') return s;
  return 'duck';
}

function normalizeSsoProvider(raw: Record<string, unknown>): SsoProviderConfig {
  const kindRaw = String(raw.kind ?? 'server_handoff');
  const kind: SsoProviderKind = kindRaw === 'oauth2_pkce' || kindRaw === 'hub_passport' ? kindRaw : 'server_handoff';
  const matchRaw = raw.serverMatch ?? raw.server_match;
  const originsRaw = raw.allowedOrigins ?? raw.allowed_origins;
  return {
    id: String(raw.id ?? ''),
    label: String(raw.label ?? ''),
    labelEn: (raw.labelEn ?? raw.label_en ?? null) as string | null,
    kind,
    entryUrl: String(raw.entryUrl ?? raw.entry_url ?? ''),
    loginUrl: (raw.loginUrl ?? raw.login_url ?? null) as string | null,
    serverMatch: Array.isArray(matchRaw) ? matchRaw.map(String).filter(Boolean) : [],
    allowedOrigins: Array.isArray(originsRaw) ? originsRaw.map(String).filter(Boolean) : [],
    iconUrl: (raw.iconUrl ?? raw.icon_url ?? null) as string | null,
  };
}

export class SettingsOverlay {
  readonly doc: Document;
  readonly win: Window;
  readonly isNative: boolean;
  readonly webGame?: SettingsOverlayOptions['webGame'];
  readonly root: HTMLDivElement;
  private readonly drawer: HTMLElement;
  private readonly bodyEl: HTMLElement;
  private readonly searchEl: HTMLInputElement;
  private readonly tooltipEl: HTMLDivElement;
  private readonly toastEl: HTMLDivElement;
  private readonly toastTextEl: HTMLSpanElement;
  private readonly toastCloseBtn: HTMLButtonElement;
  private activeTooltipTarget: HTMLElement | null = null;
  private toastTimer: ReturnType<typeof setTimeout> | undefined;
  private readonly callbacks: SettingsOverlayCallbacks;
  private readonly listeners: AbortController;
  private state: SettingsOverlayState;
  private telemetry: NativeTelemetryMsg | null = null;
  private updaterState: UpdaterStateMsg | null = null;
  private updaterCardEl: HTMLElement | null = null;
  private openState = false;
  private filter: SettingsSectionFilter = 'all';
  private addingSso = false;
  private restoringFocus = false;
  private returnFocus: HTMLElement | null = null;
  private allowFloating = false;
  private preferFloating = true;
  private floatingPos: { left: number; top: number } | null = null;

  // Live DOM references updated without full re-render on 4 Hz telemetry ticks.
  private sparkCanvas: HTMLCanvasElement | null = null;
  private acousticStatusEl: HTMLElement | null = null;
  private acousticBarEl: HTMLElement | null = null;
  private acousticMetaEl: HTMLElement | null = null;
  private gpuBackendEl: HTMLElement | null = null;
  private gpuTypeEl: HTMLElement | null = null;
  private gpuAdapterEl: HTMLElement | null = null;
  private gpuFpsEl: HTMLElement | null = null;
  private gpuDrawsEl: HTMLElement | null = null;
  private atlasHeaderEl: HTMLElement | null = null;
  private atlasBarEl: HTMLElement | null = null;
  private atlasPctEl: HTMLElement | null = null;
  private atlasEvictEl: HTMLElement | null = null;
  private gpuExtrasEl: HTMLElement | null = null;

  constructor(options: SettingsOverlayOptions) {
    this.doc = options.doc ?? document;
    this.win = this.doc.defaultView ?? window;
    installCustomSelectObserver(this.doc);
    this.isNative = options.isNative;
    this.webGame = options.webGame;
    this.allowFloating = options.allowFloating ?? Boolean(options.webGame);
    try {
      const savedFloat = this.win.localStorage?.getItem('dmrun-settings-floating');
      if (savedFloat === '0') this.preferFloating = false;
      const rawPos = this.win.localStorage?.getItem('dmrun-settings-pos');
      if (rawPos) {
        const parsed = JSON.parse(rawPos) as { left?: unknown; top?: unknown };
        if (typeof parsed.left === 'number' && Number.isFinite(parsed.left) && typeof parsed.top === 'number' && Number.isFinite(parsed.top)) {
          this.floatingPos = { left: parsed.left, top: parsed.top };
        }
      }
    } catch { /* ignore storage errors */ }
    this.callbacks = options.callbacks;
    const AbortCtor = (this.win as unknown as { AbortController?: typeof AbortController }).AbortController ?? AbortController;
    this.listeners = new AbortCtor();
    this.state = defaultSettingsState(normalizeLocale(options.locale, 'zh-Hans'));
    this.state.themeStyle = normalizeThemeStyle(this.doc.documentElement.dataset.style);

    this.root = this.doc.createElement('div');
    this.root.id = 'dm-settings-overlay';
    this.root.className = 'dm-settings-backdrop';
    this.root.setAttribute('data-shell-control', '');
    this.root.setAttribute('aria-hidden', 'true');

    this.drawer = this.doc.createElement('section');
    this.drawer.className = 'dm-settings-drawer';
    this.drawer.setAttribute('role', 'dialog');
    this.drawer.setAttribute('aria-modal', 'true');
    this.drawer.setAttribute('aria-label', this.t('title'));

    this.bodyEl = this.doc.createElement('div');
    this.bodyEl.className = 'dm-settings-body';

    this.searchEl = this.el('input', 'dm-setting-input');
    this.searchEl.id = 'dm-settings-search';
    this.searchEl.type = 'search';
    this.searchEl.autocomplete = 'off';
    this.searchEl.spellcheck = false;
    this.searchEl.addEventListener('input', () => {
      if (!this.searchEl.value.trim()) this.render({ resetScroll: true });
      else {
        this.bodyEl.scrollTop = 0;
        this.applySearch();
      }
    });
    const searchRow = this.el('div', 'dm-settings-search');
    searchRow.append(this.searchEl);
    this.drawer.append(searchRow);

    this.tooltipEl = this.el('div', 'dm-settings-tooltip');
    this.tooltipEl.setAttribute('role', 'tooltip');
    this.tooltipEl.setAttribute('aria-hidden', 'true');

    this.toastEl = this.el('div', 'dm-settings-toast');
    this.toastEl.setAttribute('role', 'status');
    this.toastEl.setAttribute('aria-live', 'polite');
    this.toastTextEl = this.el('span', 'dm-settings-toast-text');
    this.toastCloseBtn = this.el('button', 'icon-btn dm-settings-toast-close');
    this.toastCloseBtn.type = 'button';
    this.toastCloseBtn.title = this.t('closeNotice');
    this.toastCloseBtn.setAttribute('aria-label', this.t('closeNotice'));
    this.toastCloseBtn.innerHTML = '<svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7"/></svg>';
    this.toastCloseBtn.addEventListener('click', () => this.hideToast(), { signal: this.listeners.signal });
    this.toastEl.append(this.toastTextEl, this.toastCloseBtn);

    this.root.append(this.drawer, this.tooltipEl, this.toastEl);
    options.mount.append(this.root);

    this.root.addEventListener('pointerdown', (e) => {
      if (e.target === this.root && !this.isFloatingActive()) {
        e.preventDefault(); // Do not blur the restored trigger on pointerdown.
        this.close();
      }
    }, { signal: this.listeners.signal });

    this.drawer.addEventListener('focusin', () => {
      this.syncDrawerFocus();
    }, { signal: this.listeners.signal });
    this.drawer.addEventListener('focusout', () => {
      this.win.setTimeout(() => this.syncDrawerFocus(), 0);
    }, { signal: this.listeners.signal });
    this.doc.addEventListener('pointerdown', (e) => {
      if (this.openState && this.isFloatingActive() && !this.drawer.contains(e.target as Node)) {
        this.root.classList.remove('dm-settings-focused');
      }
    }, { capture: true, signal: this.listeners.signal });
    this.doc.addEventListener('focusin', () => {
      if (this.openState) this.syncDrawerFocus();
    }, { capture: true, signal: this.listeners.signal });
    this.win.addEventListener('resize', () => {
      if (this.openState && this.isFloatingActive()) this.applyFloatingGeometry();
    }, { passive: true, signal: this.listeners.signal });

    this.drawer.addEventListener('mouseover', (e) => {
      const target = (e.target as Element | null)?.closest?.<HTMLElement>('[data-tooltip]') ?? null;
      if (target?.dataset.tooltip) {
        this.showTooltip(target, target.dataset.tooltip);
      }
    }, { signal: this.listeners.signal });

    this.drawer.addEventListener('mouseout', (e) => {
      const target = (e.target as Element | null)?.closest?.<HTMLElement>('[data-tooltip]') ?? null;
      if (!target || target !== this.activeTooltipTarget) return;
      const related = (e as MouseEvent).relatedTarget as Node | null;
      if (related && target.contains(related)) return;
      this.hideTooltip();
    }, { signal: this.listeners.signal });

    this.drawer.addEventListener('focusin', (e) => {
      if (this.restoringFocus) return;
      const target = (e.target as Element | null)?.closest?.<HTMLElement>('[data-tooltip]') ?? null;
      if (target?.dataset.tooltip) {
        this.showTooltip(target, target.dataset.tooltip);
      }
    }, { signal: this.listeners.signal });

    this.drawer.addEventListener('focusout', () => {
      this.hideTooltip();
    }, { signal: this.listeners.signal });

    this.bodyEl.addEventListener('scroll', () => {
      this.hideTooltip();
    }, { passive: true, signal: this.listeners.signal });

    let composing = false;
    this.root.addEventListener('compositionstart', () => { composing = true; }, { signal: this.listeners.signal });
    this.root.addEventListener('compositionend', () => { composing = false; }, { signal: this.listeners.signal });
    this.root.addEventListener('focusout', () => { composing = false; }, { signal: this.listeners.signal });
    this.win.addEventListener('keydown', (e) => {
      if (!this.openState || composing || e.isComposing || e.keyCode === 229) return;
      // In floating play-through mode, keys when focus is on the game map belong to the game.
      if (this.isFloatingActive() && !this.drawer.contains(this.doc.activeElement)) return;
      // A host-requested exit confirmation can open above this drawer.
      if (this.doc.activeElement?.closest('dialog[open]')) return;
      if (e.key === 'Tab') {
        const controls = Array.from(this.drawer.querySelectorAll<HTMLElement>(
          'button:enabled, input:enabled:not([type=hidden]), select:enabled, textarea:enabled, a[href], [tabindex="0"]',
        )).filter(control => control.tabIndex >= 0 && !control.closest('[hidden]') && control.getClientRects().length);
        const first = controls[0], last = controls[controls.length - 1];
        const active = this.doc.activeElement;
        if (first && (!this.drawer.contains(active) || active === (e.shiftKey ? first : last))) {
          e.preventDefault();
          (e.shiftKey ? last : first).focus();
        }
      } else if (e.key === 'Escape') {
        if (this.doc.querySelector('.dm-cselect-menu')) return;
        e.preventDefault();
        e.stopImmediatePropagation();
        if (e.repeat) return;
        if (!this.searchEl.value) return this.close();
        this.searchEl.value = '';
        this.render({ resetScroll: true });
        this.searchEl.focus({ preventScroll: true });
      }
    }, { capture: true, signal: this.listeners.signal });

    watchSystemTheme(this.win, () => {
      if (this.state.themeMode !== 'system') return;
      applyThemeMode(this.doc, 'system');
      if (this.openState && this.telemetry) {
        this.drawSparkline(this.telemetry.frameHistoryMs);
      }
    }, this.listeners.signal);

    this.syncFloatingClasses();
    this.render();
  }

  private isFloatingActive(): boolean {
    return this.allowFloating && this.preferFloating;
  }

  private syncDrawerFocus(): void {
    const inside = this.openState && this.drawer.contains(this.doc.activeElement);
    this.root.classList.toggle('dm-settings-focused', inside);
  }

  private clampFloatingPosition(left: number, top: number): { left: number; top: number } {
    const vw = Math.max(320, this.win.innerWidth || 1280);
    const vh = Math.max(240, this.win.innerHeight || 720);
    const rect = this.drawer.getBoundingClientRect();
    const w = rect.width > 60 ? rect.width : Math.min(408, vw - 24);
    const maxLeft = Math.max(8, vw - w - 8);
    const maxTop = Math.max(8, vh - 68);
    return {
      left: Math.round(Math.max(8, Math.min(maxLeft, left))),
      top: Math.round(Math.max(8, Math.min(maxTop, top))),
    };
  }

  private applyFloatingGeometry(): void {
    if (!this.isFloatingActive()) {
      this.drawer.style.left = '';
      this.drawer.style.top = '';
      this.drawer.style.right = '';
      return;
    }
    if (this.floatingPos) {
      const clamped = this.clampFloatingPosition(this.floatingPos.left, this.floatingPos.top);
      this.floatingPos = clamped;
      this.drawer.style.left = `${clamped.left}px`;
      this.drawer.style.top = `${clamped.top}px`;
      this.drawer.style.right = 'auto';
    } else {
      this.drawer.style.left = '';
      this.drawer.style.top = '';
      this.drawer.style.right = '';
    }
  }

  private syncFloatingClasses(): void {
    const floating = this.isFloatingActive();
    this.root.classList.toggle('dm-settings-floating', floating);
    this.drawer.setAttribute('aria-modal', floating ? 'false' : 'true');
    this.applyFloatingGeometry();
  }

  /** Enable or disable floating play-through mode (e.g. true in-game, false in standalone Launcher). */
  setAllowFloating(allow: boolean): void {
    if (this.allowFloating === allow) return;
    this.allowFloating = allow;
    this.syncFloatingClasses();
    if (this.openState) this.render();
  }

  /** Toggle user preference between floating play-through panel and docked modal drawer. */
  setFloating(floating: boolean): void {
    this.preferFloating = floating;
    try { this.win.localStorage?.setItem('dmrun-settings-floating', floating ? '1' : '0'); } catch { /* ignore */ }
    this.syncFloatingClasses();
    if (this.openState) this.render();
  }

  private t(key: CopyKey): string {
    return resolveLocaleDict(COPY, this.state.locale)[key];
  }

  get isOpen(): boolean {
    return this.openState;
  }

  getState(): SettingsOverlayState {
    return this.state;
  }

  open(section?: SettingsSectionFilter): void {
    const prevFilter = this.filter;
    if (section) {
      this.searchEl.value = '';
      this.filter = section === 'telemetry' && !this.webGame && !this.state.developerMode ? 'all' : section;
    }
    const wasOpen = this.openState;
    if (!wasOpen) this.returnFocus = this.doc.activeElement as HTMLElement | null;
    this.openState = true;
    this.syncFloatingClasses();
    this.root.classList.add('open');
    this.root.setAttribute('aria-hidden', 'false');
    this.render({ resetScroll: !wasOpen || (section !== undefined && this.filter !== prevFilter) });
    if (!wasOpen) this.drawer.querySelector<HTMLButtonElement>('#dm-settings-close')?.focus({ preventScroll: true });
    this.syncDrawerFocus();
    if (this.isFloatingActive()) this.applyFloatingGeometry();
    if (!wasOpen && this.isNative) {
      this.callbacks.onSetTelemetryStream(true);
    }
    if (this.telemetry) this.updateTelemetryDom();
  }

  close(): void {
    if (!this.openState) return;
    this.openState = false;
    this.addingSso = false;
    this.searchEl.value = '';
    this.hideTooltip();
    // Language and theme updates can rebuild the trigger while the drawer is open.
    const previous = this.returnFocus;
    this.returnFocus = null;
    const trigger = previous?.isConnected ? previous : previous?.id ? this.doc.getElementById(previous.id) : null;
    trigger?.focus({ preventScroll: true });
    if (this.root.contains(this.doc.activeElement)) (this.doc.activeElement as HTMLElement)?.blur();
    this.root.classList.remove('open', 'dm-settings-focused');
    this.root.setAttribute('aria-hidden', 'true');
    if (this.isNative) {
      this.callbacks.onSetTelemetryStream(false);
    }
    this.callbacks.onClose?.();
  }

  /** Show a themed, dismissible notification toast (auto-dismisses after ~4s unless ttlMs <= 0). */
  showToast(message: string, severity: ToastSeverity = 'info', ttlMs = 4000): void {
    this.toastTextEl.textContent = message;
    this.toastEl.dataset.severity = severity;
    this.toastCloseBtn.title = this.t('closeNotice');
    this.toastCloseBtn.setAttribute('aria-label', this.t('closeNotice'));
    this.toastEl.classList.add('on');
    clearTimeout(this.toastTimer);
    this.toastTimer = undefined;
    if (ttlMs > 0) {
      this.toastTimer = setTimeout(() => this.hideToast(), ttlMs);
    }
  }

  hideToast(): void {
    clearTimeout(this.toastTimer);
    this.toastTimer = undefined;
    this.toastEl.classList.remove('on');
  }

  toggle(section?: SettingsSectionFilter): void {
    if (this.openState && (!section || section === this.filter)) this.close();
    else this.open(section);
  }

  setLocale(locale: Locale): void {
    const next = normalizeLocale(locale, 'zh-Hans');
    if (this.state.locale === next) return;
    this.state = { ...this.state, locale: next };
    this.render();
  }

  applySettingsState(input: Partial<NativeSettingsStateMsg> | Record<string, unknown>): void {
    const msg = input as Record<string, unknown>;
    const rawRender = (msg.render ?? {}) as Record<string, unknown>;
    const rawAudio = (msg.audio ?? {}) as Record<string, unknown>;
    const rawBackends = (msg.backends ?? {}) as Record<string, unknown>;
    const themeRaw = msg.themeMode ?? msg.theme_mode;
    const themeMode: ThemeMode = themeRaw === 'light' || themeRaw === 'system' || themeRaw === 'dark' ? themeRaw : this.state.themeMode;
    const styleRaw = msg.themeStyle ?? msg.theme_style;
    const uiScaleRaw = Number(msg.uiScale ?? msg.ui_scale ?? this.state.uiScale);
    const uiScale = Number.isFinite(uiScaleRaw) ? Math.max(0.85, Math.min(1.6, uiScaleRaw)) : this.state.uiScale;
    const locRaw = msg.locale;
    const locale: Locale = typeof locRaw === 'string' && locRaw.trim()
      ? normalizeLocale(locRaw, this.state.locale)
      : this.state.locale;
    const mirrorsRaw = msg.directoryMirrors ?? msg.directory_mirrors;
    const ssoRaw = msg.ssoProviders ?? msg.sso_providers;
    const rawMaxFpsVal = rawRender.maxFps ?? rawRender.max_fps;
    const parsedMaxFps = rawMaxFpsVal === '' || rawMaxFpsVal === null || rawMaxFpsVal === undefined || typeof rawMaxFpsVal === 'boolean'
      ? NaN
      : Number(rawMaxFpsVal);
    const maxFps = Number.isFinite(parsedMaxFps) && parsedMaxFps >= 0
      ? Math.round(parsedMaxFps) || 0
      : this.state.render.maxFps;
    const hasRefreshKey = 'displayRefreshHz' in rawRender || 'display_refresh_hz' in rawRender;
    const rawRefreshVal = 'displayRefreshHz' in rawRender ? rawRender.displayRefreshHz : rawRender.display_refresh_hz;
    const parsedRefresh = rawRefreshVal === '' || rawRefreshVal === null || rawRefreshVal === undefined || typeof rawRefreshVal === 'boolean'
      ? NaN
      : Number(rawRefreshVal);
    const displayRefreshHz = hasRefreshKey && rawRefreshVal === null
      ? null
      : (Number.isFinite(parsedRefresh) && parsedRefresh >= 24 && parsedRefresh <= 1000
          ? Math.round(parsedRefresh)
          : this.state.render.displayRefreshHz ?? null);

    const preset = rawRender.preset === undefined ? this.state.render.preset : normalizePreset(rawRender.preset);
    const defaults = qualityPreset(preset);
    const prev = rawRender.preset === undefined || preset === 'custom' ? this.state.render : defaults;
    const scaling = rawRender.scalingMode ?? rawRender.scaling_mode ?? rawRender.mapScaling ?? rawRender.map_scaling;
    const qualityValue = <K extends 'antiAliasing' | 'sharpening' | 'bloom' | 'tonemap' | 'smoothLighting' | 'hidpiMaptext' | 'atmosphere' | 'giIntensity' | 'dustDensity' | 'reducePlaneFilters'>(k: K): GraphicsQuality[K] => {
      const snake = k.replace(/[A-Z]/g, letter => '_' + letter.toLowerCase());
      return overrideQuality(defaults, k, rawRender[k] ?? rawRender[snake] ?? prev[k])[k];
    };
    this.state = {
      themeMode,
      themeStyle: styleRaw === undefined ? this.state.themeStyle : normalizeThemeStyle(styleRaw),
      uiScale,
      locale,
      playerName: typeof (msg.playerName ?? msg.player_name) === 'string'
        ? String(msg.playerName ?? msg.player_name)
        : this.state.playerName,
      preferBinaryView: typeof (msg.preferBinaryView ?? msg.prefer_binary_view) === 'boolean'
        ? Boolean(msg.preferBinaryView ?? msg.prefer_binary_view)
        : this.state.preferBinaryView,
      autoSaveReplayOnExit: typeof (msg.autoSaveReplayOnExit ?? msg.auto_save_replay_on_exit) === 'boolean'
        ? Boolean(msg.autoSaveReplayOnExit ?? msg.auto_save_replay_on_exit)
        : this.state.autoSaveReplayOnExit,
      developerMode: typeof (msg.developerMode ?? msg.developer_mode) === 'boolean'
        ? Boolean(msg.developerMode ?? msg.developer_mode)
        : this.state.developerMode,
      render: {
        preset,
        resolutionScale: resolutionFactor(rawRender.resolutionScale ?? rawRender.resolution_scale ?? this.state.render.resolutionScale),
        smoothCamera: Boolean(rawRender.smoothCamera ?? rawRender.smooth_camera ?? this.state.render.smoothCamera),
        antiAliasing: qualityValue('antiAliasing'), smoothLighting: qualityValue('smoothLighting'),
        bloom: qualityValue('bloom'), tonemap: qualityValue('tonemap'), sharpening: qualityValue('sharpening'),
        hidpiMaptext: qualityValue('hidpiMaptext'), atmosphere: qualityValue('atmosphere'),
        fogOfWar: Boolean(rawRender.fogOfWar ?? rawRender.fog_of_war ?? (prev === defaults ? preset !== 'performance' : this.state.render.fogOfWar)),
        radianceCascades: Boolean(rawRender.gi2d ?? rawRender.radianceCascades ?? rawRender.radiance_cascades ?? (prev === defaults ? defaults.gi2d : this.state.render.radianceCascades)),
        giIntensity: qualityValue('giIntensity'),
        volumetricBeams: overrideQuality(defaults,'volumetric',rawRender.volumetricBeams ?? rawRender.volumetric_beams ??
          rawRender.volumetric ?? (prev === defaults ? defaults.volumetric : this.state.render.volumetricBeams)).volumetric,
        dustDensity: qualityValue('dustDensity'),
        vsync: Boolean(rawRender.vsync ?? this.state.render.vsync),
        maxFps,
        mapScaling: normalizeMapScaling(scaling ?? this.state.render.mapScaling),
        displayRefreshHz,
        reducePlaneFilters: qualityValue('reducePlaneFilters'),
        gpuPreference: (rawRender.gpuPreference ?? rawRender.gpu_preference) !== undefined
          ? normalizeGpuPreference(rawRender.gpuPreference ?? rawRender.gpu_preference)
          : (this.state.render.gpuPreference ?? 'auto'),
      },
      audio: {
        muted: Boolean(rawAudio.muted ?? this.state.audio.muted),
        master: Number(rawAudio.master ?? this.state.audio.master),
        music: Number(rawAudio.music ?? this.state.audio.music),
        sfx: Number(rawAudio.sfx ?? this.state.audio.sfx),
        ambience: Number(rawAudio.ambience ?? this.state.audio.ambience),
        backgroundAudio: (rawAudio.backgroundAudio ?? rawAudio.background_audio ?? rawAudio.background) !== undefined
          ? normalizeBackgroundAudio(rawAudio.backgroundAudio ?? rawAudio.background_audio ?? rawAudio.background)
          : (this.state.audio.backgroundAudio ?? 'duck'),
        spatialAcoustics: Boolean(rawAudio.spatialAcoustics ?? rawAudio.spatial_acoustics ?? this.state.audio.spatialAcoustics),
        occlusionStrength: Number(rawAudio.occlusionStrength ?? rawAudio.occlusion_strength ?? this.state.audio.occlusionStrength),
        reverbAmount: Number(rawAudio.reverbAmount ?? rawAudio.reverb_amount ?? this.state.audio.reverbAmount),
      },
      directoryMirrors: Array.isArray(mirrorsRaw) ? mirrorsRaw.map(String) : this.state.directoryMirrors,
      ssoProviders: Array.isArray(ssoRaw)
        ? ssoRaw.filter((x): x is Record<string, unknown> => !!x && typeof x === 'object').map(normalizeSsoProvider)
        : this.state.ssoProviders,
      backends: {
        audio: String(rawBackends.audio ?? this.state.backends.audio),
        webview: String(rawBackends.webview ?? this.state.backends.webview),
        gpu: String(rawBackends.gpu ?? rawBackends.gpuAdapter ?? this.state.backends.gpu),
        gpuBackend: String(rawBackends.gpuBackend ?? rawBackends.gpu_backend ?? this.state.backends.gpuBackend),
        gpuDeviceType: String(rawBackends.gpuDeviceType ?? rawBackends.gpu_device_type ?? this.state.backends.gpuDeviceType),
      },
    };

    const forcedTabReset = !this.webGame && !this.state.developerMode && this.filter === 'telemetry';
    if (forcedTabReset) {
      this.filter = 'all';
    }
    applyThemeMode(this.doc, this.state.themeMode);
    applyThemeStyle(this.doc, this.state.themeStyle);
    this.applyUiScale(this.state.uiScale);
    if (this.openState) this.render({ resetScroll: forcedTabReset });
  }

  applyTelemetry(input: Partial<NativeTelemetryMsg> | Record<string, unknown>): void {
    const raw = input as Record<string, unknown>;
    const history = (raw.frameHistoryMs ?? raw.frameTimesMs ?? []) as number[];
    const nestedGpu = (raw.gpu && typeof raw.gpu === 'object' ? raw.gpu : null) as Record<string, unknown> | null;
    const nestedRender = (raw.render && typeof raw.render === 'object' ? raw.render : null) as Record<string, unknown> | null;
    const atlas = (raw.megaAtlas ?? raw.mega_atlas ?? {}) as Record<string, unknown>;
    const acoustic = (raw.acoustic ?? {}) as Record<string, unknown>;

    this.telemetry = {
      t: 'native_telemetry',
      fps: Number(raw.fps ?? 0),
      avgFrameMs: Number(raw.avgFrameMs ?? raw.avg_frame_ms ?? 16.6),
      p99FrameMs: Number(raw.p99FrameMs ?? raw.p99_frame_ms ?? 16.6),
      frameHistoryMs: Array.isArray(history) ? history.slice(-MAX_SPARKLINE_SAMPLES).map(Number) : [],
      gpu: typeof raw.gpu === 'string' ? raw.gpu : String(nestedGpu?.adapter ?? this.state.backends.gpu),
      backend: String(raw.backend ?? nestedGpu?.backend ?? this.state.backends.gpuBackend),
      deviceType: String(raw.deviceType ?? raw.device_type ?? nestedGpu?.deviceType ?? this.state.backends.gpuDeviceType),
      drawCalls: Number(raw.drawCalls ?? nestedRender?.drawCalls ?? 0),
      spriteInstances: Number(raw.spriteInstances ?? nestedRender?.spriteInstances ?? 0),
      uploadedTextures: Number(raw.uploadedTextures ?? nestedRender?.uploadedTextures ?? 0),
      activePlanes: Number(raw.activePlanes ?? nestedRender?.activePlanes ?? 0),
      gpuParticlesActive: Number(raw.gpuParticlesActive ?? nestedRender?.gpuParticlesActive ?? 0),
      radianceCascadesEnabled: Boolean(raw.radianceCascadesEnabled ?? nestedRender?.radianceCascadesEnabled ?? false),
      radianceCascadesMs: Number(raw.radianceCascadesMs ?? nestedRender?.radianceCascadesMs ?? 0),
      megaAtlas: {
        activeLayers: Number(atlas.activeLayers ?? atlas.active_layers ?? 0),
        maxLayers: Number(atlas.maxLayers ?? atlas.max_layers ?? 64),
        entries: Number(atlas.entries ?? 0),
        utilization: Number(atlas.utilization ?? 0),
        evictions: Number(atlas.evictions ?? 0),
      },
      acoustic: {
        inVacuum: Boolean(acoustic.inVacuum ?? acoustic.in_vacuum ?? false),
        listenerInVacuum: Boolean(acoustic.listenerInVacuum ?? acoustic.listener_in_vacuum ?? false),
        wallsOccluded: Number(acoustic.wallsOccluded ?? acoustic.walls_occluded ?? 0),
        lowpassCutoffHz: Number(acoustic.lowpassCutoffHz ?? acoustic.lowpass_cutoff_hz ?? CLEAR_LOWPASS_HZ),
        reverbMix: Number(acoustic.reverbMix ?? acoustic.reverb_mix ?? 0),
        vacuumAttenuation: Number(acoustic.vacuumAttenuation ?? acoustic.vacuum_attenuation ?? 1),
        pan: Number(acoustic.pan ?? 0),
        occludedCuesTotal: Number(acoustic.occludedCuesTotal ?? acoustic.occluded_cues_total ?? 0),
        spatialCuesTotal: Number(acoustic.spatialCuesTotal ?? acoustic.spatial_cues_total ?? 0),
      },
    };

    if (this.openState) {
      this.updateTelemetryDom();
    }
  }

  applyUpdaterState(input: UpdaterStateMsg | Record<string, unknown>): void {
    this.updaterState = normalizeUpdaterState(input);
    if (this.openState) {
      this.refreshUpdaterCard();
    }
  }

  getUpdaterState(): UpdaterStateMsg | null {
    return this.updaterState;
  }

  private applyUiScale(scale: number): void {
    const clamped = Math.max(0.85, Math.min(1.6, scale));
    this.doc.documentElement.style.setProperty('--dm-ui-scale', String(clamped));
  }

  private emitPatch(patch: Record<string, unknown>): void {
    const render = patch.render as Partial<OverlayRenderSettings> | undefined;
    const custom = render && !render.preset && render.gpuPreference === undefined;
    if (custom) {
      this.state.render.preset = 'custom';
      for (const button of this.bodyEl.querySelectorAll('[data-preset-option]')) button.setAttribute('aria-pressed', 'false');
    }
    // Rust serializes the AA enum with snake_case, unlike the browser storage schema.
    if (this.isNative && render) {
      const wire = { ...render };
      if (custom) wire.preset = 'custom';
      if (wire.mapScaling) wire.scalingMode = wire.mapScaling;
      patch = { ...patch, render: typeof wire.antiAliasing === 'string'
        ? { ...wire, antiAliasing: wire.antiAliasing.replace('-', '_') } : wire };
    }
    this.callbacks.onUpdateSettings(patch);
  }

  private showSection(sec: Exclude<SettingsSectionFilter, 'all'>): boolean {
    return this.filter === 'all' || this.filter === sec;
  }

  private el<K extends keyof HTMLElementTagNameMap>(tag: K, className?: string, text?: string): HTMLElementTagNameMap[K] {
    const node = this.doc.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  private attachTooltip<T extends HTMLElement>(node: T, tip: string): T {
    if (tip) {
      node.dataset.tooltip = tip;
      node.setAttribute('aria-description', tip);
    }
    return node;
  }

  private showTooltip(target: HTMLElement, text: string): void {
    this.activeTooltipTarget = target;
    this.tooltipEl.textContent = text;
    this.tooltipEl.setAttribute('aria-hidden', 'false');
    this.tooltipEl.classList.add('open');

    const rect = target.getBoundingClientRect?.();
    if (!rect || (rect.width === 0 && rect.height === 0)) return;
    const vw = this.win.innerWidth || 1280;
    const vh = this.win.innerHeight || 720;
    const drawerRect = this.drawer.getBoundingClientRect?.();
    const tipRect = this.tooltipEl.getBoundingClientRect?.();
    const tipW = tipRect?.width || 280;
    const tipH = tipRect?.height || 44;
    const minLeft = drawerRect && drawerRect.width > 0 ? Math.max(10, drawerRect.left + 12) : 10;
    const maxLeft = drawerRect && drawerRect.width > 0
      ? Math.min(vw - tipW - 10, drawerRect.right - tipW - 12)
      : vw - tipW - 10;
    const left = Math.max(minLeft, Math.min(maxLeft, rect.left));
    let top = rect.top - tipH - 8;
    if (top < 10) {
      top = Math.min(vh - tipH - 10, rect.bottom + 8);
    }
    this.tooltipEl.style.left = `${Math.round(left)}px`;
    this.tooltipEl.style.top = `${Math.round(Math.max(10, top))}px`;
  }

  private hideTooltip(): void {
    this.activeTooltipTarget = null;
    this.tooltipEl.classList.remove('open');
    this.tooltipEl.setAttribute('aria-hidden', 'true');
  }

  private captureFocusTarget(): { id?: string; attr?: [string, string] } | null {
    const active = this.doc.activeElement as HTMLElement | null;
    if (!active || !this.drawer.contains(active)) return null;
    if (active.id) return { id: active.id };
    if (active.dataset?.settingsTab) return { attr: ['data-settings-tab', active.dataset.settingsTab] };
    if (active.dataset?.themeOption) return { attr: ['data-theme-option', active.dataset.themeOption] };
    if (active.dataset?.presetOption) return { attr: ['data-preset-option', active.dataset.presetOption] };
    return null;
  }

  private render(opts?: { resetScroll?: boolean }): void {
    this.hideTooltip();
    let resetScroll = Boolean(opts?.resetScroll);
    if (!this.webGame && !this.state.developerMode && this.filter === 'telemetry') {
      this.filter = 'all';
      resetScroll = true;
    }
    const prevScrollTop = resetScroll ? 0 : this.bodyEl.scrollTop;
    const focusTarget = this.openState ? this.captureFocusTarget() : null;
    const headerTitleKey: CopyKey = !this.isNative && !this.webGame
      ? 'titleWeb'
      : this.state.developerMode
        ? 'titleDev'
        : 'title';

    // Taking the search field out would drop its focus, caret and IME composition
    const searchRow = this.searchEl.parentElement!;
    for (const child of [...this.drawer.children]) if (child !== searchRow) child.remove();
    this.searchEl.placeholder = this.t('search');
    this.searchEl.setAttribute('aria-label', this.t('search'));
    this.drawer.setAttribute('aria-label', this.t(headerTitleKey));

    // Header
    const head = this.el('header', 'dm-settings-head');
    const floatingActive = this.isFloatingActive();
    if (floatingActive) {
      head.classList.add('draggable');
      head.title = this.t('dragTitleHint');
      let dragging = false;
      let startX = 0;
      let startY = 0;
      let startLeft = 0;
      let startTop = 0;
      head.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || (e.target as Element | null)?.closest?.('button')) return;
        const rect = this.drawer.getBoundingClientRect();
        dragging = true;
        startX = e.clientX;
        startY = e.clientY;
        startLeft = rect.left;
        startTop = rect.top;
        head.classList.add('dragging');
        try { head.setPointerCapture(e.pointerId); } catch { /* jsdom */ }
        e.preventDefault();
      });
      head.addEventListener('pointermove', (e) => {
        if (!dragging) return;
        const next = this.clampFloatingPosition(startLeft + (e.clientX - startX), startTop + (e.clientY - startY));
        this.floatingPos = next;
        this.drawer.style.left = `${next.left}px`;
        this.drawer.style.top = `${next.top}px`;
        this.drawer.style.right = 'auto';
      });
      const endDrag = (e: PointerEvent) => {
        if (!dragging) return;
        dragging = false;
        head.classList.remove('dragging');
        try { head.releasePointerCapture(e.pointerId); } catch { /* ignore */ }
        if (this.floatingPos) {
          try { this.win.localStorage?.setItem('dmrun-settings-pos', JSON.stringify(this.floatingPos)); } catch { /* ignore */ }
        }
      };
      head.addEventListener('pointerup', endDrag);
      head.addEventListener('pointercancel', endDrag);
      head.addEventListener('dblclick', (e) => {
        if ((e.target as Element | null)?.closest?.('button')) return;
        this.floatingPos = null;
        try { this.win.localStorage?.removeItem('dmrun-settings-pos'); } catch { /* ignore */ }
        this.applyFloatingGeometry();
      });
    }
    const titleWrap = this.el('div', 'dm-settings-title-wrap');
    titleWrap.append(
      this.el('h2', 'dm-settings-title', this.t(headerTitleKey)),
      this.el('span', 'dm-settings-sub', this.t(this.isNative || this.webGame ? 'subtitleNative' : 'subtitleWeb')),
    );
    const headActions = this.el('div', 'dm-settings-head-actions');
    if (this.allowFloating) {
      const floatBtn = this.el('button', 'dm-settings-float-btn', floatingActive ? this.t('dockMode') : this.t('floatMode'));
      floatBtn.id = 'dm-settings-float-toggle';
      floatBtn.type = 'button';
      floatBtn.dataset.tooltip = this.t('tipFloatMode');
      floatBtn.setAttribute('aria-pressed', String(floatingActive));
      floatBtn.addEventListener('click', () => this.setFloating(!this.preferFloating));
      headActions.append(floatBtn);
    }
    const closeBtn = this.el('button', 'icon-btn icon-btn-bordered');
    closeBtn.id = 'dm-settings-close';
    closeBtn.type = 'button';
    closeBtn.title = this.t('close');
    closeBtn.setAttribute('aria-label', this.t('close'));
    closeBtn.innerHTML = '<svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M3 3l8 8M11 3l-8 8"/></svg>';
    closeBtn.addEventListener('click', () => this.close());
    headActions.append(closeBtn);
    head.append(titleWrap, headActions);
    searchRow.before(head);

    // Quick section filter tabs
    const nav = this.el('nav', 'dm-settings-nav');
    const tabs: [SettingsSectionFilter, CopyKey][] = this.isNative
      ? [
          ['all', 'tabAll'],
          ['general', 'tabGeneral'],
          ['display', 'tabDisplay'],
          ['audio', 'tabAudio'],
          ['telemetry', 'tabTelemetry'],
          ['network', 'tabNetwork'],
          ['update', 'tabUpdate'],
        ]
      : [
          ['all', 'tabAll'],
          ['general', 'tabGeneral'],
          ['network', 'tabNetwork'],
        ];
    if (this.webGame) tabs.splice(2, 1, ['display', 'tabDisplay'], ['audio', 'tabAudio'], ['telemetry', 'tabTelemetry']);
    if (this.webGame || this.isNative) tabs.splice(4, 0, ['gameplay', 'systemGeneral']);
    for (const [id, key] of tabs) {
      const name = id === 'gameplay' ? this.gameTab('gameplay') : this.t(key);
      const btn = this.el('button', '', name);
      btn.type = 'button';
      btn.dataset.settingsTab = id;
      btn.setAttribute('aria-pressed', String(this.filter === id));
      if (id === 'telemetry' && !this.webGame && !this.state.developerMode) {
        btn.hidden = true;
        btn.setAttribute('aria-hidden', 'true');
      }
      btn.addEventListener('click', () => {
        const changed = this.filter !== id || this.searchEl.value !== '';
        this.filter = id;
        this.searchEl.value = '';
        this.render({ resetScroll: changed });
      });
      nav.append(btn);
    }
    this.drawer.append(nav);

    // Body cards
    this.bodyEl.replaceChildren();
    this.sparkCanvas = null;
    this.acousticStatusEl = null;
    this.acousticBarEl = null;
    this.acousticMetaEl = null;

    this.bodyEl.append(this.buildAppearanceCard());
    this.bodyEl.append(this.buildSystemCard());
    if (this.isNative) {
      this.updaterCardEl = this.buildUpdaterCard();
      this.bodyEl.append(this.updaterCardEl);
    } else this.updaterCardEl = null;
    if (this.isNative || this.webGame) {
      this.bodyEl.append(this.buildRendererCard(), this.buildAudioCard());
      const card = this.el('section', 'dm-settings-card');
      card.dataset.section = 'gameplay';
      card.hidden = !this.showSection('gameplay');
      card.append(this.el('h3', 'dm-settings-card-title', this.gameTab('gameplay')));
      card.append(this.buildCheckboxRow(
        'dm-opt-binary-view',
        this.t('binaryView'), this.state.preferBinaryView,
        checked => {
          this.state = { ...this.state, preferBinaryView: checked };
          this.emitPatch({ preferBinaryView: checked });
        },
        this.t('tipBinaryView'),
      ));
      const fire = (action: string, enabled?: boolean) => this.doc.dispatchEvent(new CustomEvent('dmrun-pov', { detail: { action, enabled } }));
      let enabled = false;
      let webAutoSave = false;
      try {
        enabled = this.win.localStorage.getItem('dmrun-pov') === '1';
        webAutoSave = this.win.localStorage.getItem('dmrun-pov-autosave') === '1';
      } catch {}
      const autoSaveChecked = this.isNative ? this.state.autoSaveReplayOnExit : webAutoSave;
      card.append(this.buildCheckboxRow('dm-opt-pov', this.t('povRecord'), enabled || autoSaveChecked, value => {
        try { this.win.localStorage.setItem('dmrun-pov', value ? '1' : '0'); } catch {}
        fire('toggle_pov_recorder', value);
      }, this.t('tipPovRecord')));
      card.append(this.buildCheckboxRow('dm-opt-pov-autosave', this.t('autoSaveReplayOnExit'), autoSaveChecked, value => {
        try { this.win.localStorage.setItem('dmrun-pov-autosave', value ? '1' : '0'); } catch {}
        if (this.isNative) {
          this.state = { ...this.state, autoSaveReplayOnExit: value };
          this.emitPatch({ autoSaveReplayOnExit: value });
        } else {
          fire('toggle_auto_save_replay', value);
        }
        if (value) {
          const povCb = this.drawer.querySelector<HTMLInputElement>('#dm-opt-pov');
          if (povCb) povCb.checked = true;
        }
      }, this.t('tipAutoSaveReplayOnExit')));
      const save = this.el('button', 'shell-btn', this.t('savePovClip'));
      save.id = 'dm-save-pov';
      save.onclick = () => fire('save_pov_clip');
      card.append(save);
      this.bodyEl.append(card);
      if (this.isNative) this.bodyEl.append(this.buildTelemetryCard());
      if (this.webGame) {
        const diagnostics = this.el('section', 'dm-settings-card');
        diagnostics.dataset.section = 'telemetry';
        diagnostics.hidden = !this.showSection('telemetry');
        diagnostics.append(this.el('h3', 'dm-settings-card-title', this.t('tabTelemetry')));
        this.bodyEl.append(diagnostics);
        for (const section of this.bodyEl.querySelectorAll<HTMLElement>('[data-section]')) {
          if (section.dataset.section === 'general' && section.id !== 'dm-settings-system-card') continue;
          this.webGame(section.dataset.section as SettingsSectionFilter, section);
        }
      }
    }
    if (!this.webGame) this.bodyEl.append(this.buildSsoCard(), this.buildMirrorsCard());
    this.drawer.append(this.bodyEl);
    this.applySearch();
    this.bodyEl.scrollTop = prevScrollTop;

    if (focusTarget) {
      const candidate = focusTarget.id
        ? this.doc.getElementById(focusTarget.id)
        : focusTarget.attr
          ? this.drawer.querySelector<HTMLElement>(`[${focusTarget.attr[0]}="${focusTarget.attr[1]}"]`)
          : null;
      if (candidate && this.drawer.contains(candidate) && !candidate.hidden && !candidate.closest?.('[hidden], .dm-settings-miss')) {
        if (candidate !== this.doc.activeElement) {
          this.restoringFocus = true;
          try {
            candidate.focus({ preventScroll: true });
          } finally {
            this.restoringFocus = false;
          }
        }
        this.bodyEl.scrollTop = prevScrollTop;
      }
    }

    if (this.telemetry) this.updateTelemetryDom();
  }

  private applySearch(): void {
    const words = this.searchEl.value.toLowerCase().split(/\s+/).filter(Boolean);
    // Rows owned by the game page outlive a rebuild
    for (const row of this.bodyEl.querySelectorAll('.dm-settings-miss')) row.classList.remove('dm-settings-miss');
    if (!words.length) return;
    for (const tab of this.drawer.querySelectorAll('[data-settings-tab]')) tab.setAttribute('aria-pressed', 'false');
    this.bodyEl.querySelector('.dm-settings-none')?.remove();
    let found = false;
    for (const card of this.bodyEl.querySelectorAll<HTMLElement>('[data-section]')) {
      const title = card.querySelector('.dm-settings-card-title')!;
      let shown = false;
      for (const row of card.children as HTMLCollectionOf<HTMLElement>) {
        if (row === title) continue;
        const text = this.searchText(title, row);
        const match = words.every(word => text.includes(word));
        row.classList.toggle('dm-settings-miss', !match);
        shown ||= match && !row.hidden;
      }
      if (shown) card.querySelector('.dm-form-grid')?.classList.remove('dm-settings-miss');
      const rendererPref = card.querySelector('#renderer-pref');
      if (rendererPref && !rendererPref.closest('.dm-settings-miss')) {
        card.querySelector('#renderer-note')?.classList.remove('dm-settings-miss');
        card.querySelector('#apply-renderer')?.classList.remove('dm-settings-miss');
      }
      card.hidden = !shown || (card.dataset.section === 'telemetry' && !this.webGame && !this.state.developerMode);
      if (card.hasAttribute('aria-hidden')) card.setAttribute('aria-hidden', String(card.hidden));
      found ||= !card.hidden;
    }
    if (found) return;
    const none = this.el('p', 'dm-empty-note dm-settings-none', this.t('searchEmpty'));
    none.setAttribute('role', 'status');
    this.bodyEl.append(none);
  }

  private searchText(title: Element, row: HTMLElement): string {
    const parts = [title.textContent, row.dataset.search];
    if (!row.matches('.dm-updater-notes')) parts.push(row.textContent);
    for (const node of [row, ...row.querySelectorAll<HTMLElement>('[data-tooltip], [title]')]) {
      parts.push(node.dataset.tooltip, node.title);
    }
    return parts.join('\n').toLowerCase();
  }

  private buildAppearanceCard(): HTMLElement {
    const card = this.el('section', 'dm-settings-card');
    card.dataset.section = 'general';
    card.hidden = !this.showSection('general');
    card.append(this.el('h3', 'dm-settings-card-title', this.t('appearance')));

    // Theme mode segmented control (system / light / dark)
    const themeSeg = this.el('div', 'dm-seg-group');
    for (const [mode, key, tipKey] of [
      ['system', 'themeSystem', 'tipThemeSystem'],
      ['light', 'themeLight', 'tipThemeLight'],
      ['dark', 'themeDark', 'tipThemeDark'],
    ] as const) {
      const btn = this.el('button', '', this.t(key));
      btn.type = 'button';
      btn.dataset.themeOption = mode;
      btn.setAttribute('aria-pressed', String(this.state.themeMode === mode));
      this.attachTooltip(btn, this.t(tipKey));
      btn.addEventListener('click', () => {
        this.state = { ...this.state, themeMode: mode };
        applyThemeMode(this.doc, mode);
        this.callbacks.onThemeChange?.(mode);
        this.emitPatch({ themeMode: mode });
        this.render();
      });
      themeSeg.append(btn);
    }
    card.append(themeSeg);

    const styleRow = this.attachTooltip(this.el('label', 'dm-setting-row'), this.t('tipThemeStyle'));
    styleRow.append(this.el('span', '', this.t('themeStyle')));
    const styleSel = this.el('select', 'dm-setting-select');
    styleSel.id = 'dm-opt-theme-style';
    for (const [style, key] of [['default', 'styleDefault'], ['flat', 'styleFlat']] as const) {
      const opt = this.doc.createElement('option');
      opt.value = style;
      opt.textContent = this.t(key);
      if (this.state.themeStyle === style) opt.selected = true;
      styleSel.append(opt);
    }
    styleSel.addEventListener('change', () => {
      const themeStyle = applyThemeStyle(this.doc, styleSel.value);
      this.state = { ...this.state, themeStyle };
      this.emitPatch({ themeStyle });
    });
    styleRow.append(styleSel);
    card.append(styleRow);

    // UI Scale
    const scaleRow = this.attachTooltip(this.el('label', 'dm-setting-row'), this.t('tipUiScale'));
    scaleRow.append(this.el('span', '', this.t('uiScale')));
    const scaleSel = this.el('select', 'dm-setting-select');
    scaleSel.id = 'dm-opt-ui-scale';
    for (const pct of [90, 100, 115, 125, 140]) {
      const opt = this.doc.createElement('option');
      opt.value = String(pct / 100);
      opt.textContent = `${pct}%`;
      if (Math.round(this.state.uiScale * 100) === pct) opt.selected = true;
      scaleSel.append(opt);
    }
    scaleSel.addEventListener('change', () => {
      const next = Number(scaleSel.value) || 1.0;
      this.state = { ...this.state, uiScale: next };
      this.applyUiScale(next);
      this.emitPatch({ uiScale: next });
    });
    scaleRow.append(scaleSel);
    card.append(scaleRow);

    // Language (7-language picker)
    const langRow = this.attachTooltip(this.el('label', 'dm-setting-row'), this.t('tipLanguage'));
    langRow.append(this.el('span', '', this.t('language')));
    langRow.dataset.search = Object.values(COPY).map(copy => copy.language).join(' ');
    const langSel = this.el('select', 'dm-setting-select');
    langSel.id = 'dm-opt-locale';
    for (const optInfo of SUPPORTED_LOCALES) {
      const opt = this.doc.createElement('option');
      opt.value = optInfo.code;
      opt.lang = optInfo.code;
      opt.textContent = optInfo.nativeName;
      if (this.state.locale === optInfo.code) opt.selected = true;
      langSel.append(opt);
    }
    langSel.addEventListener('change', () => {
      const next = normalizeLocale(langSel.value, 'zh-Hans');
      this.state = { ...this.state, locale: next };
      this.callbacks.onLocaleChange?.(next);
      this.emitPatch({ locale: next });
      this.render();
    });
    langRow.append(langSel);
    card.append(langRow);

    return card;
  }

  private buildSystemCard(): HTMLElement {
    const card = this.el('section', 'dm-settings-card');
    card.id = 'dm-settings-system-card';
    card.dataset.section = 'general';
    card.hidden = !this.showSection('general');
    card.append(this.el('h3', 'dm-settings-card-title', this.t('systemGeneral')));

    if (this.callbacks.onRegisterProtocol) {
      const regRow = this.el('div', 'dm-form-row');
      const regBtn = this.attachTooltip(
        this.el('button', 'dm-setting-btn', this.t('registerProtocol')),
        this.t('tipRegisterProtocol'),
      );
      regBtn.id = 'dm-opt-register-protocol';
      regBtn.type = 'button';
      regBtn.addEventListener('click', () => this.callbacks.onRegisterProtocol?.());
      regRow.append(regBtn);
      card.append(regRow);
    }

    card.append(
      this.buildCheckboxRow(
        'dm-opt-dev-mode',
        this.t('developerMode'),
        this.state.developerMode,
        (checked) => {
          const forcedTabReset = !this.webGame && !checked && this.filter === 'telemetry';
          this.state = { ...this.state, developerMode: checked };
          if (forcedTabReset) {
            this.filter = 'all';
          }
          this.emitPatch({ developerMode: checked });
          this.render({ resetScroll: forcedTabReset });
        },
        this.t('tipDeveloperMode'),
      ),
    );

    return card;
  }

  private gameTab(id: 'input' | 'gameplay') {
    const labels: Record<string, string[]> = { 'zh-Hans': ['输入', '游戏'], 'zh-Hant': ['輸入', '遊戲'],
      ja: ['入力', 'ゲーム'], ko: ['입력', '게임'], ru: ['Ввод', 'Игра'], es: ['Entrada', 'Juego'] };
    return (labels[this.state.locale] ?? ['Input', 'Gameplay'])[id === 'input' ? 0 : 1];
  }

  private buildRendererCard(): HTMLElement {
    const card = this.el('section', 'dm-settings-card');
    card.dataset.section = 'display';
    card.hidden = !this.showSection('display');
    card.append(this.el('h3', 'dm-settings-card-title', this.t('rendererQuality')));

    // Preset segmented
    const presetSeg = this.el('div', 'dm-seg-group');
    for (const [preset, key, tipKey] of [
      ['performance', 'presetPerformance', 'tipPresetPerformance'],
      ['original', 'presetCrisp', 'tipPresetCrisp'],
      ['high', 'presetBalanced', 'tipPresetBalanced'],
      ['ultra', 'presetUltra', 'tipPresetUltra'],
    ] as const) {
      const btn = this.el('button', '', this.t(key));
      btn.type = 'button';
      btn.dataset.presetOption = preset;
      btn.setAttribute('aria-pressed', String(this.state.render.preset === preset));
      this.attachTooltip(btn, this.t(tipKey));
      btn.addEventListener('click', () => {
        const q = qualityPreset(preset);
        const nextRender: OverlayRenderSettings = {
          ...this.state.render,
          preset, resolutionScale: preset === 'performance' ? Math.min(1, this.state.render.resolutionScale) : this.state.render.resolutionScale,
          antiAliasing: q.antiAliasing, smoothLighting: q.smoothLighting,
          sharpening: q.sharpening, bloom: q.bloom, tonemap: q.tonemap, hidpiMaptext: q.hidpiMaptext,
          volumetricBeams:q.volumetric, dustDensity:q.dustDensity,
          atmosphere: q.atmosphere, radianceCascades: q.gi2d, giIntensity: q.giIntensity,
          reducePlaneFilters: q.reducePlaneFilters, fogOfWar: !q.reducePlaneFilters,
        };
        this.state = { ...this.state, render: nextRender };
        this.emitPatch({ render: nextRender });
        this.render();
      });
      presetSeg.append(btn);
    }
    card.append(presetSeg);

    // Resolution scale slider (0.5..2.0 step 0.25)
    if (!this.webGame) card.append(this.buildSliderRow(
      'dm-opt-res-scale',
      this.t('resolutionScale'),
      this.state.render.resolutionScale,
      0.5,
      2.0,
      0.25,
      (v) => `${Math.round(v * 100)}%`,
      (v) => {
        this.state = { ...this.state, render: { ...this.state.render, resolutionScale: v } };
        this.emitPatch({ render: { resolutionScale: v } });
      },
      undefined,
      this.t('tipResolutionScale'),
    ));

    // VSync & FPS Limit are mutually exclusive:
    // - VSync ON  <=> { vsync: true, maxFps: 0 } (follow monitor's native refresh rate via AutoVsync)
    // - VSync OFF <=> { vsync: false, maxFps: <cap or 0 for Unlimited> }
    const rawDisplayHz = this.state.render.displayRefreshHz;
    const displayHz = typeof rawDisplayHz === 'number' && Number.isFinite(rawDisplayHz) && rawDisplayHz >= 24 && rawDisplayHz <= 1000
      ? Math.round(rawDisplayHz)
      : null;
    const currentMaxFps = this.state.render.maxFps;
    const vsyncActive = this.state.render.vsync && currentMaxFps === 0;

    card.append(this.buildCheckboxRow(
      'dm-opt-vsync',
      this.t('vsync'),
      vsyncActive,
      (checked) => {
        if (checked) {
          this.state = { ...this.state, render: { ...this.state.render, vsync: true, maxFps: 0 } };
          this.emitPatch({ render: { vsync: true, maxFps: 0 } });
        } else {
          const fallbackCap = currentMaxFps > 0 ? currentMaxFps : (displayHz ?? 60);
          this.state = { ...this.state, render: { ...this.state.render, vsync: false, maxFps: fallbackCap } };
          this.emitPatch({ render: { vsync: false, maxFps: fallbackCap } });
        }
        this.render();
      },
      this.t('tipVsync'),
    ));

    // FPS Limit dropdown ('vsync' = Match Display Refresh Rate, fixed caps incl. display Hz, '0' = Unlimited)
    const fpsRow = this.attachTooltip(this.el('label', 'dm-setting-row'), this.t('tipMaxFps'));
    fpsRow.append(this.el('span', '', this.t('maxFps')));
    const fpsSel = this.el('select', 'dm-setting-select');
    fpsSel.id = 'dm-opt-max-fps';

    const vsyncOpt = this.doc.createElement('option');
    vsyncOpt.value = 'vsync';
    vsyncOpt.textContent = displayHz
      ? `${this.t('fpsFollowDisplay')} · ${displayHz} Hz`
      : this.t('fpsFollowDisplay');
    if (vsyncActive) vsyncOpt.selected = true;
    fpsSel.append(vsyncOpt);

    const fpsCaps = new Set<number>([30, 60, 90, 120, 144, 165, 240]);
    if (displayHz) fpsCaps.add(displayHz);
    if (Number.isFinite(currentMaxFps) && currentMaxFps > 0) fpsCaps.add(currentMaxFps);
    const sortedCaps = Array.from(fpsCaps).sort((a, b) => a - b);
    for (const cap of sortedCaps) {
      const opt = this.doc.createElement('option');
      opt.value = String(cap);
      opt.textContent = `${cap} FPS`;
      if (!vsyncActive && currentMaxFps === cap) opt.selected = true;
      fpsSel.append(opt);
    }

    const unlimitedOpt = this.doc.createElement('option');
    unlimitedOpt.value = '0';
    unlimitedOpt.textContent = this.t('fpsUnlimited');
    if (!vsyncActive && currentMaxFps === 0) unlimitedOpt.selected = true;
    fpsSel.append(unlimitedOpt);

    fpsSel.addEventListener('change', () => {
      if (fpsSel.value === 'vsync') {
        this.state = { ...this.state, render: { ...this.state.render, vsync: true, maxFps: 0 } };
        this.emitPatch({ render: { vsync: true, maxFps: 0 } });
      } else {
        const raw = Number(fpsSel.value);
        const v = Number.isFinite(raw) && raw >= 0 ? Math.round(raw) || 0 : 60;
        this.state = { ...this.state, render: { ...this.state.render, vsync: false, maxFps: v } };
        this.emitPatch({ render: { vsync: false, maxFps: v } });
      }
      this.render();
    });
    fpsRow.append(fpsSel);
    card.append(fpsRow);

    // Boolean toggles
    const renderToggle = (id: string, key: keyof NativeRenderSettings, labelKey: CopyKey, tipKey: CopyKey) => {
      return this.buildCheckboxRow(id, this.t(labelKey), Boolean(this.state.render[key]), (checked) => {
        this.state = { ...this.state, render: { ...this.state.render, [key]: checked } };
        this.emitPatch({ render: { [key]: checked } });
      }, this.t(tipKey));
    };

    // GI Intensity slider (0..1.5, enabled whenever Radiance Cascades GI is active)
    const giIntensityRow = this.buildSliderRow(
      'dm-opt-gi-intensity',
      this.t('giIntensity'),
      this.state.render.giIntensity,
      0,
      MAX_GI_INTENSITY,
      0.05,
      (v) => `${Math.round(v * 100)}%`,
      (v) => {
        this.state = { ...this.state, render: { ...this.state.render, giIntensity: v } };
        this.emitPatch({ render: { giIntensity: v } });
      },
      undefined,
      this.t('tipGiIntensity'),
    );
    const giIntensityInput = giIntensityRow.querySelector<HTMLInputElement>('input');
    const syncGiIntensityEnabled = (enabled: boolean) => {
      if (giIntensityInput) giIntensityInput.disabled = !enabled;
      giIntensityRow.classList.toggle('dm-setting-disabled', !enabled);
    };
    syncGiIntensityEnabled(Boolean(this.state.render.radianceCascades));

    const giToggleRow = this.buildCheckboxRow(
      'dm-opt-gi',
      this.t('radianceCascades'),
      Boolean(this.state.render.radianceCascades),
      (checked) => {
        this.state = { ...this.state, render: { ...this.state.render, radianceCascades: checked } };
        syncGiIntensityEnabled(checked);
        this.emitPatch({ render: { radianceCascades: checked } });
      },
      this.t('tipRadianceCascades'),
    );

    // Map Scaling dropdown (fit | integer | pixel | stretch -> ViewportConfig)
    const scalingRow = this.attachTooltip(this.el('label', 'dm-setting-row'), this.t('tipMapScaling'));
    scalingRow.append(this.el('span', '', this.t('mapScaling')));
    const scalingSel = this.el('select', 'dm-setting-select');
    scalingSel.id = 'dm-opt-map-scaling';
    const currentScaling = this.state.render.mapScaling ?? 'fit';
    for (const [mode, key] of [
      ['fit', 'scaleFit'],
      ['integer', 'scaleInteger'],
      ['pixel', 'scalePixel'],
    ] as const) {
      const opt = this.doc.createElement('option');
      opt.value = mode;
      opt.textContent = this.t(key);
      if (currentScaling === mode) opt.selected = true;
      scalingSel.append(opt);
    }
    scalingSel.addEventListener('change', () => {
      const next = normalizeMapScaling(scalingSel.value);
      this.state = { ...this.state, render: { ...this.state.render, mapScaling: next } };
      this.emitPatch({ render: { mapScaling: next } });
    });
    scalingRow.append(scalingSel);

    const stretch = this.el('option', '', this.t('scaleStretch'));
    stretch.value = 'stretch';
    stretch.selected = currentScaling === 'stretch';
    scalingSel.append(stretch);

    // GPU Preference dropdown (hybrid-graphics adapter selection, applied on restart)
    const gpuRow = this.attachTooltip(this.el('label', 'dm-setting-row'), this.t('tipGpuPreference'));
    gpuRow.append(this.el('span', '', this.t('gpuPreference')));
    const gpuSel = this.el('select', 'dm-setting-select');
    gpuSel.id = 'dm-opt-gpu-pref';
    const currentGpuPref = this.state.render.gpuPreference ?? 'auto';
    for (const [pref, key] of [
      ['auto', 'gpuPrefAuto'],
      ['low_power', 'gpuPrefLowPower'],
      ['high_performance', 'gpuPrefHighPerf'],
    ] as const) {
      const opt = this.doc.createElement('option');
      opt.value = pref;
      opt.textContent = this.t(key);
      if (currentGpuPref === pref) opt.selected = true;
      gpuSel.append(opt);
    }
    gpuSel.addEventListener('change', () => {
      const next = normalizeGpuPreference(gpuSel.value);
      this.state = { ...this.state, render: { ...this.state.render, gpuPreference: next } };
      this.emitPatch({ render: { gpuPreference: next } });
    });
    gpuRow.append(gpuSel);

    card.append(giToggleRow, giIntensityRow);
    const choiceLabel = (field: 'antiAliasing' | 'bloom' | 'tonemap', value: string): string => {
      if (field === 'antiAliasing') {
        if (value === 'off') return this.t('aaOff');
        if (value === 'smaa') return this.t('aaSmaa');
        if (value === 'sharp-bilinear') return this.t('aaSharpBilinear');
        if (value === 'xbr-lite') return this.t('aaXbrLite');
      } else if (field === 'bloom') {
        if (value === 'off') return this.t('bloomOff');
        if (value === 'subtle') return this.t('bloomSubtle');
        if (value === 'medium') return this.t('bloomMedium');
      } else if (field === 'tonemap') {
        if (value === 'off') return this.t('tonemapOff');
        if (value === 'aces') return this.t('tonemapAces');
      }
      return value;
    };
    const fieldMeta: Record<'antiAliasing' | 'bloom' | 'tonemap', { label: CopyKey; tip: CopyKey }> = {
      antiAliasing: { label: 'antiAliasing', tip: 'tipAntiAliasing' },
      bloom: { label: 'bloom', tip: 'tipBloom' },
      tonemap: { label: 'tonemap', tip: 'tipTonemap' },
    };
    for (const field of ['antiAliasing', 'bloom', 'tonemap'] as const) {
      const row = this.attachTooltip(this.el('label', 'dm-setting-row'), this.t(fieldMeta[field].tip));
      const select = this.el('select', 'dm-setting-select');
      select.id = 'dm-opt-' + (field === 'antiAliasing' ? 'aa' : field);
      for (const value of choices[field]) {
        const opt = this.el('option', '', choiceLabel(field, value));
        opt.value = value;
        opt.selected = this.state.render[field] === value;
        select.append(opt);
      }
      select.onchange = () => {
        this.state.render = { ...this.state.render, [field]: select.value };
        this.emitPatch({ render: { [field]: select.value } });
      };
      row.append(this.el('span', '', this.t(fieldMeta[field].label)), select);
      card.append(row);
    }
    card.append(this.buildSliderRow('dm-opt-dust', this.t('dustDensity'), this.state.render.dustDensity ?? .35,
      0, 1, .05, v => Math.round(v * 100) + '%', dustDensity => {
        this.state.render.dustDensity = dustDensity;
        this.emitPatch({render:{dustDensity}});
      }, undefined, this.t('tipDustDensity')));
    for (const [field, labelKey, tipKey] of [
      ['volumetricBeams', 'volumetricBeams', 'tipVolumetricBeams'],
      ['smoothLighting', 'smoothLighting', 'tipSmoothLighting'],
      ['hidpiMaptext', 'hidpiMaptext', 'tipHidpiMaptext'],
      ['atmosphere', 'atmosphere', 'tipAtmosphere'],
    ] as const) {
      card.append(this.buildCheckboxRow('dm-opt-' + field, this.t(labelKey), !!this.state.render[field], checked => {
        this.state.render = { ...this.state.render, [field]: checked };
        this.emitPatch({ render: { [field]: checked } });
      }, this.t(tipKey)));
    }
    card.append(this.buildSliderRow('dm-opt-sharpening', this.t('sharpening'), this.state.render.sharpening ?? 0,
      0, 1, 0.05, v => Math.round(v * 100) + '%', v => {
        this.state.render.sharpening = v;
        this.emitPatch({ render: { sharpening: v } });
      }, undefined, this.t('tipSharpening')));
    card.append(
      renderToggle('dm-opt-smooth-cam', 'smoothCamera', 'smoothCamera', 'tipSmoothCamera'),
      renderToggle('dm-opt-fog', 'fogOfWar', 'fogOfWar', 'tipFogOfWar'),
      renderToggle('dm-opt-reduce-filters', 'reducePlaneFilters', 'reducePlaneFilters', 'tipReducePlaneFilters'),
      scalingRow,
      ...(this.isNative ? [gpuRow] : []),
    );

    return card;
  }

  private buildAudioCard(): HTMLElement {
    const card = this.el('section', 'dm-settings-card');
    card.dataset.section = 'audio';
    card.hidden = !this.showSection('audio');
    card.append(this.el('h3', 'dm-settings-card-title', this.t('spatialAudio')));

    card.append(this.buildCheckboxRow(
      'dm-opt-mute',
      this.t('muteAll'),
      this.state.audio.muted,
      (checked) => {
        this.state = { ...this.state, audio: { ...this.state.audio, muted: checked } };
        this.emitPatch({ audio: { muted: checked } });
      },
      this.t('tipMuteAll'),
    ));

    const acousticRow = this.attachTooltip(this.el('label','dm-setting-row'), this.t('tipDirectionalSoundHud'));
    const acoustic = this.el('select','dm-setting-select');
    acoustic.id = 'dm-opt-acoustic-hud';
    for (const [value, labelKey] of [
      ['off', 'acousticOff'],
      ['minimal', 'acousticMinimal'],
      ['accessibility', 'acousticAccessibility'],
    ] as const) {
      const option = this.el('option', '', this.t(labelKey));
      option.value = value;
      acoustic.append(option);
    }
    acoustic.value = hudSettings(this.doc).acoustic;
    acoustic.onchange = () => updateHud(this.doc,{acoustic:acoustic.value as AcousticMode});
    acousticRow.append(this.el('span','',this.t('directionalSoundHud')),acoustic);
    card.append(acousticRow);

    const buses: [string, keyof NativeAudioSettings, CopyKey, CopyKey, string][] = [
      ['dm-opt-vol-master', 'master', 'master', 'tipMaster', 'var(--accent)'],
      ['dm-opt-vol-music', 'music', 'music', 'tipMusic', 'var(--accent-warm)'],
      ['dm-opt-vol-sfx', 'sfx', 'sfx', 'tipSfx', 'var(--ok)'],
      ['dm-opt-vol-ambience', 'ambience', 'ambience', 'tipAmbience', 'var(--warn)'],
    ];
    for (const [id, key, labelKey, tipKey, dotColor] of buses) {
      card.append(this.buildSliderRow(
        id,
        this.t(labelKey),
        Number(this.state.audio[key]),
        0,
        1,
        0.01,
        (v) => `${Math.round(v * 100)}%`,
        (v) => {
          this.state = { ...this.state, audio: { ...this.state.audio, [key]: v } };
          this.emitPatch({ audio: { [key]: v } });
        },
        dotColor,
        this.t(tipKey),
      ));
    }

    // Background Audio policy (duck = 25%, mute = 0%, off = 100%)
    const bgAudioRow = this.attachTooltip(this.el('label', 'dm-setting-row'), this.t('tipBackgroundAudio'));
    bgAudioRow.append(this.el('span', '', this.t('backgroundAudio')));
    const bgAudioSel = this.el('select', 'dm-setting-select');
    bgAudioSel.id = 'dm-opt-bg-audio';
    const currentBgAudio = this.state.audio.backgroundAudio ?? 'duck';
    for (const [mode, key] of [
      ['duck', 'backgroundDuck'],
      ['mute', 'backgroundMute'],
      ['off', 'backgroundOff'],
    ] as const) {
      const opt = this.doc.createElement('option');
      opt.value = mode;
      opt.textContent = this.t(key);
      if (currentBgAudio === mode) opt.selected = true;
      bgAudioSel.append(opt);
    }
    bgAudioSel.addEventListener('change', () => {
      const next = normalizeBackgroundAudio(bgAudioSel.value);
      this.state = { ...this.state, audio: { ...this.state.audio, backgroundAudio: next } };
      this.emitPatch({ audio: { backgroundAudio: next } });
    });
    bgAudioRow.append(bgAudioSel);
    card.append(bgAudioRow);

    card.append(this.buildCheckboxRow(
      'dm-opt-spatial',
      this.t('spatialAcoustics'),
      this.state.audio.spatialAcoustics,
      (checked) => {
        this.state = { ...this.state, audio: { ...this.state.audio, spatialAcoustics: checked } };
        this.emitPatch({ audio: { spatialAcoustics: checked } });
        this.render();
      },
      this.t('tipSpatialAcoustics'),
    ));

    if (this.state.audio.spatialAcoustics) {
      card.append(
        this.buildSliderRow(
          'dm-opt-occlusion',
          this.t('wallOcclusion'),
          this.state.audio.occlusionStrength,
          0,
          1,
          0.01,
          (v) => `${Math.round(v * 100)}%`,
          (v) => {
            this.state = { ...this.state, audio: { ...this.state.audio, occlusionStrength: v } };
            this.emitPatch({ audio: { occlusionStrength: v } });
          },
          'var(--accent-2)',
          this.t('tipWallOcclusion'),
        ),
      );
      if (this.isNative) card.append(
        this.buildSliderRow(
          'dm-opt-reverb',
          this.t('hallwayReverb'),
          this.state.audio.reverbAmount,
          0,
          1,
          0.01,
          (v) => `${Math.round(v * 100)}%`,
          (v) => {
            this.state = { ...this.state, audio: { ...this.state.audio, reverbAmount: v } };
            this.emitPatch({ audio: { reverbAmount: v } });
          },
          'var(--accent-warm)',
          this.t('tipHallwayReverb'),
        ),
      );

      if (this.webGame) return card;
      // Live acoustic indicator box (Developer Mode only)
      const box = this.el('div', 'dm-acoustic-box dm-dev-only');
      box.hidden = !this.state.developerMode;
      box.setAttribute('aria-hidden', String(!this.state.developerMode));
      this.acousticStatusEl = this.el('div', 'dm-acoustic-status');
      const track = this.el('div', 'dm-meter-track');
      this.acousticBarEl = this.el('div', 'dm-meter-fill');
      track.append(this.acousticBarEl);
      this.acousticMetaEl = this.el('div', 'dm-setting-meta');
      box.append(this.acousticStatusEl, track, this.acousticMetaEl);
      card.append(box);
      this.renderAcousticTelemetry(this.telemetry?.acoustic ?? {
        inVacuum: false,
        listenerInVacuum: false,
        wallsOccluded: 0,
        lowpassCutoffHz: CLEAR_LOWPASS_HZ,
        reverbMix: 0,
        vacuumAttenuation: 1,
        pan: 0,
        occludedCuesTotal: 0,
        spatialCuesTotal: 0,
      });
    }

    // Audio / TGUI backend readouts (Developer Mode only)
    const backendsWrap = this.el('div', 'dm-dev-only dm-dev-backends');
    backendsWrap.hidden = !this.state.developerMode;
    backendsWrap.setAttribute('aria-hidden', String(!this.state.developerMode));
    backendsWrap.append(
      this.el('div', 'dm-setting-meta', `${this.t('audioHost')}: ${this.state.backends.audio}`),
      this.el('div', 'dm-setting-meta', `${this.t('webviewHost')}: ${this.state.backends.webview}`),
    );
    card.append(backendsWrap);

    return card;
  }

  private buildTelemetryCard(): HTMLElement {
    const card = this.el('section', 'dm-settings-card dm-dev-only');
    card.dataset.section = 'telemetry';
    card.hidden = !this.state.developerMode || !this.showSection('telemetry');
    card.setAttribute('aria-hidden', String(card.hidden));
    card.append(this.el('h3', 'dm-settings-card-title', this.t('gpuAtlas')));

    const gpuHead = this.el('div', 'dm-gpu-head');
    this.gpuBackendEl = this.el('span', 'dm-gpu-badge', this.state.backends.gpuBackend || 'GPU');
    this.gpuTypeEl = this.el('span', 'dm-setting-meta', `· ${this.state.backends.gpuDeviceType || 'Hardware'}`);
    gpuHead.append(this.gpuBackendEl, this.gpuTypeEl);

    this.gpuAdapterEl = this.el('div', '', this.state.backends.gpu || 'GPU');
    this.gpuAdapterEl.style.fontSize = '12.5px';
    this.gpuAdapterEl.style.fontWeight = '600';

    this.gpuFpsEl = this.el('div', 'dm-gpu-fps', `— FPS · ${this.t('avg')} — ms · p99 — ms`);

    const canvas = this.doc.createElement('canvas');
    canvas.id = 'dm-gpu-sparkline';
    canvas.className = 'dm-sparkline';
    canvas.width = 360;
    canvas.height = 64;
    this.sparkCanvas = canvas;

    this.gpuDrawsEl = this.el('div', 'dm-setting-meta', `${this.t('drawsLabel')}: 0 / 0 / 0 / 0`);

    this.atlasHeaderEl = this.el('div', 'dm-atlas-row');
    const atlasLeft = this.el('span', '', `Mega-Atlas 0 / 64 ${this.t('layers')} · 0 ${this.t('entries')}`);
    this.atlasPctEl = this.el('span', '', '0%');
    this.atlasHeaderEl.append(atlasLeft, this.atlasPctEl);

    const atlasTrack = this.el('div', 'dm-meter-track');
    this.atlasBarEl = this.el('div', 'dm-meter-fill');
    this.atlasBarEl.style.background = 'var(--accent)';
    atlasTrack.append(this.atlasBarEl);

    this.atlasEvictEl = this.el('div', 'dm-evict-pill', `0 ${this.t('evictions')}`);
    this.gpuExtrasEl = this.el('div', 'dm-setting-meta');

    card.append(
      gpuHead,
      this.gpuAdapterEl,
      this.gpuFpsEl,
      canvas,
      this.gpuDrawsEl,
      this.atlasHeaderEl,
      atlasTrack,
      this.atlasEvictEl,
      this.gpuExtrasEl,
    );

    return card;
  }

  private buildSsoCard(): HTMLElement {
    const card = this.el('section', 'dm-settings-card');
    card.dataset.section = 'network';
    card.hidden = !this.showSection('network');

    const title = this.el('h3', 'dm-settings-card-title');
    title.append(this.el('span', '', this.t('ssoTitle')));
    const addBtn = this.el('button', 'dm-setting-btn', this.addingSso ? this.t('cancel') : `+ ${this.t('ssoAdd')}`);
    addBtn.id = 'dm-sso-add-toggle';
    addBtn.type = 'button';
    addBtn.addEventListener('click', () => {
      this.addingSso = !this.addingSso;
      this.render();
    });
    title.append(addBtn);
    card.append(title);

    if (this.state.ssoProviders.length === 0) {
      card.append(this.el('p', 'dm-empty-note', this.t('ssoEmpty')));
    } else {
      for (const provider of this.state.ssoProviders) {
        const item = this.el('div', 'dm-list-item');
        const main = this.el('div', 'dm-list-item-main');
        const isZh = this.state.locale === 'zh-Hans' || this.state.locale === 'zh-Hant';
        const label = !isZh && provider.labelEn ? provider.labelEn : provider.label;
        main.append(
          this.el('div', 'dm-list-item-title', `${label} (${provider.id})`),
          this.el('div', 'dm-list-item-sub', `${provider.kind} · ${provider.serverMatch.join(', ') || '*'}`),
        );
        const rmBtn = this.el('button', 'dm-setting-btn danger', this.t('remove'));
        rmBtn.type = 'button';
        rmBtn.addEventListener('click', () => {
          const next = this.state.ssoProviders.filter((p) => p.id !== provider.id);
          this.state = { ...this.state, ssoProviders: next };
          this.callbacks.onSaveSsoProviders(next);
          this.render();
        });
        item.append(main, rmBtn);
        card.append(item);
      }
    }

    if (this.addingSso) {
      const form = this.el('form', 'dm-form-grid');
      const idIn = this.el('input', 'dm-setting-input');
      idIn.placeholder = this.t('ssoIdPh');
      idIn.required = true;
      const labelIn = this.el('input', 'dm-setting-input');
      labelIn.placeholder = this.t('ssoLabelPh');
      labelIn.required = true;
      const labelEnIn = this.el('input', 'dm-setting-input');
      labelEnIn.placeholder = this.t('ssoLabelEnPh');
      const kindSel = this.el('select', 'dm-setting-select');
      for (const [val, k] of [
        ['server_handoff', 'kindHandoff'],
        ['oauth2_pkce', 'kindOauth'],
        ['hub_passport', 'kindHub'],
      ] as const) {
        const o = this.doc.createElement('option');
        o.value = val;
        o.textContent = this.t(k);
        kindSel.append(o);
      }
      const entryIn = this.el('input', 'dm-setting-input');
      entryIn.placeholder = this.t('ssoEntryPh');
      const loginIn = this.el('input', 'dm-setting-input');
      loginIn.placeholder = this.t('ssoLoginPh');
      const matchIn = this.el('input', 'dm-setting-input');
      matchIn.placeholder = this.t('ssoMatchPh');

      const saveBtn = this.el('button', 'dm-setting-btn primary', this.t('ssoSave'));
      saveBtn.type = 'submit';
      form.append(idIn, labelIn, labelEnIn, kindSel, entryIn, loginIn, matchIn, saveBtn);
      form.addEventListener('submit', (e) => {
        e.preventDefault();
        const id = idIn.value.trim();
        const label = labelIn.value.trim();
        if (!id || !label) return;
        const patterns = matchIn.value.split(',').map((s) => s.trim()).filter(Boolean);
        const provider: SsoProviderConfig = {
          id,
          label,
          labelEn: labelEnIn.value.trim() || null,
          kind: kindSel.value as SsoProviderKind,
          entryUrl: entryIn.value.trim(),
          loginUrl: loginIn.value.trim() || null,
          serverMatch: patterns.length ? patterns : ['*'],
          allowedOrigins: [],
          iconUrl: null,
        };
        const next = [...this.state.ssoProviders.filter((p) => p.id !== id), provider];
        this.state = { ...this.state, ssoProviders: next };
        this.addingSso = false;
        this.callbacks.onSaveSsoProviders(next);
        if (!this.isNative) this.showToast(this.t('ssoUpdated'), 'success', 4000);
        this.render();
      });
      card.append(form);
    }

    return card;
  }

  private buildMirrorsCard(): HTMLElement {
    const card = this.el('section', 'dm-settings-card');
    card.dataset.section = 'network';
    card.hidden = !this.showSection('network');
    card.append(this.el('h3', 'dm-settings-card-title', this.t('mirrorsTitle')));

    for (let i = 0; i < this.state.directoryMirrors.length; i++) {
      const url = this.state.directoryMirrors[i];
      const item = this.el('div', 'dm-list-item');
      const main = this.el('div', 'dm-list-item-main');
      main.append(this.el('div', 'dm-list-item-sub', url));
      const actions = this.el('div', 'dm-list-actions');
      if (i > 0) {
        const topBtn = this.el('button', 'dm-setting-btn', this.t('prioritize'));
        topBtn.type = 'button';
        topBtn.addEventListener('click', () => {
          const next = [url, ...this.state.directoryMirrors.filter((m) => m !== url)];
          this.state = { ...this.state, directoryMirrors: next };
          this.callbacks.onSaveDirectoryMirrors(next, false);
          if (!this.isNative) this.showToast(this.t('mirrorsUpdated'), 'success', 4000);
          this.render();
        });
        actions.append(topBtn);
      }
      const rmBtn = this.el('button', 'dm-setting-btn danger', this.t('remove'));
      rmBtn.type = 'button';
      rmBtn.addEventListener('click', () => {
        const next = this.state.directoryMirrors.filter((_, idx) => idx !== i);
        this.state = { ...this.state, directoryMirrors: next };
        this.callbacks.onSaveDirectoryMirrors(next, false);
        if (!this.isNative) this.showToast(this.t('mirrorsUpdated'), 'success', 4000);
        this.render();
      });
      actions.append(rmBtn);
      item.append(main, actions);
      card.append(item);
    }

    const row = this.el('form', 'dm-form-row');
    const input = this.el('input', 'dm-setting-input');
    input.id = 'dm-mirror-input';
    input.placeholder = this.t('mirrorPh');
    const addBtn = this.el('button', 'dm-setting-btn primary', this.t('mirrorAdd'));
    addBtn.type = 'submit';
    const resetBtn = this.attachTooltip(
      this.el('button', 'dm-setting-btn', this.t('mirrorRestore')),
      this.t('tipMirrorRestore'),
    );
    resetBtn.type = 'button';
    resetBtn.addEventListener('click', () => {
      const defaults = [...DEFAULT_DIRECTORY_MIRRORS];
      this.state = { ...this.state, directoryMirrors: defaults };
      this.callbacks.onSaveDirectoryMirrors(defaults, true);
      if (!this.isNative) this.showToast(this.t('mirrorsUpdated'), 'success', 4000);
      this.render();
    });
    row.append(input, addBtn);
    row.addEventListener('submit', (e) => {
      e.preventDefault();
      const val = input.value.trim();
      if (!val || !/^https?:\/\//i.test(val)) return;
      const next = [val, ...this.state.directoryMirrors.filter((m) => m !== val)];
      this.state = { ...this.state, directoryMirrors: next };
      this.callbacks.onSaveDirectoryMirrors(next, false);
      if (!this.isNative) this.showToast(this.t('mirrorsUpdated'), 'success', 4000);
      this.render();
    });
    card.append(row, resetBtn);

    return card;
  }

  private buildUpdaterCard(): HTMLElement {
    const card = this.el('section', 'dm-settings-card');
    card.id = 'dm-settings-updater-card';
    card.dataset.section = 'update';
    card.hidden = !this.showSection('update');
    this.populateUpdaterCard(card);
    return card;
  }

  private refreshUpdaterCard(): void {
    if (!this.updaterCardEl) return;
    this.updaterCardEl.hidden = !this.showSection('update');
    this.populateUpdaterCard(this.updaterCardEl);
    this.applySearch();
  }

  private populateUpdaterCard(card: HTMLElement): void {
    card.replaceChildren();
    const u = this.updaterState;
    const status: UpdaterStatus = u?.status ?? 'idle';
    const currentVer = u?.currentVersion || '';
    const latestVer = u?.latestVersion || '';
    const fmtVer = (v: string) => (v ? (v.startsWith('v') ? v : `v${v}`) : '');

    const title = this.el('h3', 'dm-settings-card-title');
    title.append(this.el('span', '', this.t('updaterTitle')));
    if (currentVer) {
      title.append(this.el('span', 'dm-updater-badge', fmtVer(currentVer)));
    }
    card.append(title);

    // Status summary row
    const statusRow = this.el('div', 'dm-updater-status-row');
    let statusText = this.t('updaterIdle');
    let badgeClass = 'dm-updater-badge';
    let badgeText = '';

    switch (status) {
      case 'checking':
        statusText = this.t('updaterChecking');
        badgeClass = 'dm-updater-badge accent';
        badgeText = '…';
        break;
      case 'up_to_date':
        statusText = currentVer
          ? `${this.t('updaterUpToDate')} (${fmtVer(currentVer)})`
          : this.t('updaterUpToDate');
        badgeClass = 'dm-updater-badge ok';
        badgeText = '✓';
        break;
      case 'available': {
        const arrow = currentVer && latestVer ? `${fmtVer(currentVer)} → ${fmtVer(latestVer)}` : fmtVer(latestVer);
        statusText = arrow ? `${this.t('updaterAvailable')}: ${arrow}` : this.t('updaterAvailable');
        badgeClass = 'dm-updater-badge accent';
        badgeText = fmtVer(latestVer) || 'NEW';
        break;
      }
      case 'downloading': {
        const pct = typeof u?.progressPct === 'number' ? `${Math.round(Math.max(0, Math.min(100, u.progressPct)))}%` : '';
        const dl = formatByteSize(u?.downloadedBytes);
        const tot = formatByteSize(u?.totalBytes);
        const bytesPart = dl && tot ? ` (${dl} / ${tot})` : (tot ? ` (${tot})` : '');
        statusText = `${this.t('updaterDownloading')}${pct ? ` ${pct}` : ''}${bytesPart}`;
        badgeClass = 'dm-updater-badge accent';
        badgeText = pct || '…';
        break;
      }
      case 'verifying':
        statusText = this.t('updaterVerifying');
        badgeClass = 'dm-updater-badge accent';
        badgeText = 'SHA-256';
        break;
      case 'installing':
        statusText = this.t('updaterInstalling');
        badgeClass = 'dm-updater-badge accent';
        badgeText = 'RUN';
        break;
      case 'error':
        statusText = this.t('updaterError');
        badgeClass = 'dm-updater-badge bad';
        badgeText = '!';
        break;
      default:
        statusText = currentVer
          ? `${this.t('updaterCurrent')}: ${fmtVer(currentVer)} · ${this.t('updaterIdle')}`
          : this.t('updaterIdle');
        break;
    }

    const statusLabel = this.el('span', '', statusText);
    statusLabel.style.fontSize = '12.5px';
    statusRow.append(statusLabel);
    if (badgeText) {
      statusRow.append(this.el('span', badgeClass, badgeText));
    }
    card.append(statusRow);

    if (u?.assetName && (status === 'available' || status === 'downloading' || status === 'verifying' || status === 'installing')) {
      const sz = formatByteSize(u.totalBytes);
      card.append(this.el('div', 'dm-setting-meta', sz ? `${u.assetName} · ${sz}` : u.assetName));
    }

    // Live progress bar during download / verify / install
    if (status === 'downloading' || status === 'verifying' || status === 'installing') {
      const track = this.el('div', 'dm-meter-track');
      const fill = this.el('div', 'dm-meter-fill');
      fill.style.background = 'var(--accent)';
      if (status === 'downloading' && typeof u?.progressPct === 'number') {
        const clamped = Math.max(0, Math.min(100, u.progressPct));
        fill.style.width = `${clamped}%`;
      } else {
        fill.classList.add('indeterminate');
      }
      track.append(fill);
      card.append(track);
    }

    // Error details
    if (status === 'error' && u?.error) {
      card.append(this.el('div', 'dm-updater-error', u.error));
    }

    // Release notes (rendered safely as structured Markdown)
    if (u?.releaseNotes) {
      const notesHead = this.el('div', 'dm-setting-meta', this.t('updaterNotesTitle'));
      const notes = this.el('div', 'dm-updater-notes dm-md-body');
      renderMarkdownInto(this.doc, notes, selectLocalizedReleaseNotes(u.releaseNotes, this.state.locale));
      card.append(notesHead, notes);
    }

    // Actions row
    const actions = this.el('div', 'dm-updater-actions');
    const busy = status === 'checking' || status === 'downloading' || status === 'verifying' || status === 'installing';
    const checkBtn = this.el('button', 'dm-setting-btn', this.t('updaterCheckBtn'));
    checkBtn.id = 'dm-updater-check-btn';
    checkBtn.type = 'button';
    checkBtn.disabled = busy;
    checkBtn.addEventListener('click', () => this.callbacks.onCheckUpdate?.());
    actions.append(checkBtn);

    if (status === 'available' || (status === 'error' && Boolean(latestVer && u?.downloadUrl))) {
      const installBtn = this.el(
        'button',
        'dm-setting-btn primary',
        this.t(status === 'error' ? 'updaterRetryBtn' : 'updaterInstallBtn'),
      );
      installBtn.id = 'dm-updater-install-btn';
      installBtn.type = 'button';
      installBtn.addEventListener('click', () => this.callbacks.onInstallUpdate?.());
      actions.append(installBtn);
    }

    card.append(actions);
  }

  private buildCheckboxRow(
    id: string,
    label: string,
    checked: boolean,
    onChange: (checked: boolean) => void,
    tooltip?: string,
  ): HTMLLabelElement {
    const row = this.el('label', 'dm-setting-check');
    if (tooltip) this.attachTooltip(row, tooltip);
    const input = this.doc.createElement('input');
    input.id = id;
    input.type = 'checkbox';
    input.checked = checked;
    input.addEventListener('change', () => onChange(input.checked));
    row.append(input, this.el('span', '', label));
    return row;
  }

  private buildSliderRow(
    id: string,
    label: string,
    value: number,
    min: number,
    max: number,
    step: number,
    format: (v: number) => string,
    onInput: (v: number) => void,
    dotColor?: string,
    tooltip?: string,
  ): HTMLLabelElement {
    const row = this.el('label', 'dm-setting-row');
    if (tooltip) this.attachTooltip(row, tooltip);
    const left = this.el('span', 'dm-setting-row-left');
    if (dotColor) {
      const dot = this.el('span', 'dm-bus-dot');
      dot.style.background = dotColor;
      left.append(dot);
    }
    left.append(this.el('span', '', label));
    const input = this.doc.createElement('input');
    input.id = id;
    input.type = 'range';
    input.min = String(min);
    input.max = String(max);
    input.step = String(step);
    input.value = String(value);
    const out = this.doc.createElement('output');
    out.htmlFor = id;
    out.textContent = format(value);
    input.addEventListener('input', () => {
      const v = Number(input.value);
      out.textContent = format(v);
      onInput(v);
    });
    row.append(left, input, out);
    return row;
  }

  private renderAcousticTelemetry(ac: AcousticTelemetry): void {
    if (!this.acousticStatusEl || !this.acousticBarEl || !this.acousticMetaEl) return;
    let statusText: string;
    let color: string;
    if (ac.inVacuum || ac.listenerInVacuum) {
      statusText = `${this.t('vacuum')} · ${Math.round(ac.lowpassCutoffHz)} Hz · ${Math.round(ac.vacuumAttenuation * 100)}% ${this.t('air')}`;
      color = 'var(--bad)';
    } else if (ac.wallsOccluded > 0) {
      statusText = `${this.t('occluded')} · ${ac.wallsOccluded} ${this.t('walls')} · ${Math.round(ac.lowpassCutoffHz)} Hz`;
      color = 'var(--warn)';
    } else {
      statusText = `${this.t('clear')} · ${this.t('reverb')} ${Math.round(ac.reverbMix * 100)}% · ${(ac.lowpassCutoffHz / 1000).toFixed(1)} kHz`;
      color = 'var(--ok)';
    }
    this.acousticStatusEl.style.color = color;
    this.acousticStatusEl.textContent = `● ${statusText}`;

    const clampedHz = Math.max(MIN_LOWPASS_HZ, Math.min(CLEAR_LOWPASS_HZ, ac.lowpassCutoffHz || CLEAR_LOWPASS_HZ));
    const norm = (Math.log(clampedHz) - Math.log(MIN_LOWPASS_HZ)) / (Math.log(CLEAR_LOWPASS_HZ) - Math.log(MIN_LOWPASS_HZ));
    this.acousticBarEl.style.width = `${Math.round(Math.max(0, Math.min(1, norm)) * 100)}%`;
    this.acousticBarEl.style.background = color;

    const panStr = `${ac.pan >= 0 ? '+' : ''}${ac.pan.toFixed(2)}`;
    this.acousticMetaEl.textContent =
      `${this.t('reverb')} ${Math.round(ac.reverbMix * 100)}% · ${this.t('pan')} ${panStr} · ${this.t('occludedCount')} ${ac.occludedCuesTotal} / ${ac.spatialCuesTotal}`;
  }

  private updateTelemetryDom(): void {
    const tel = this.telemetry;
    if (!tel) return;
    if (this.gpuBackendEl) this.gpuBackendEl.textContent = tel.backend || 'GPU';
    if (this.gpuTypeEl) this.gpuTypeEl.textContent = `· ${tel.deviceType || 'Hardware'}`;
    if (this.gpuAdapterEl) this.gpuAdapterEl.textContent = tel.gpu || this.state.backends.gpu;
    if (this.gpuFpsEl) {
      this.gpuFpsEl.textContent =
        `${Math.round(tel.fps)} FPS · ${this.t('avg')} ${tel.avgFrameMs.toFixed(1)}ms · p99 ${tel.p99FrameMs.toFixed(1)}ms`;
    }
    if (this.gpuDrawsEl) {
      this.gpuDrawsEl.textContent =
        `${this.t('drawsLabel')}: ${tel.drawCalls} / ${tel.spriteInstances} / ${tel.uploadedTextures} / ${tel.activePlanes}`;
    }
    const atlas = tel.megaAtlas;
    if (this.atlasHeaderEl?.firstElementChild) {
      this.atlasHeaderEl.firstElementChild.textContent =
        `Mega-Atlas ${atlas.activeLayers} / ${atlas.maxLayers} ${this.t('layers')} · ${atlas.entries} ${this.t('entries')}`;
    }
    const pct = Math.round(Math.max(0, Math.min(1, atlas.utilization)) * 100);
    if (this.atlasPctEl) this.atlasPctEl.textContent = `${pct}%`;
    if (this.atlasBarEl) this.atlasBarEl.style.width = `${pct}%`;
    if (this.atlasEvictEl) {
      this.atlasEvictEl.textContent = `${atlas.evictions} ${this.t('evictions')}`;
      this.atlasEvictEl.classList.toggle('warn', atlas.evictions > 0);
    }
    if (this.gpuExtrasEl) {
      const extras: string[] = [];
      if (tel.gpuParticlesActive > 0) extras.push(`${this.t('gpuParticles')}: ${tel.gpuParticlesActive}`);
      if (tel.radianceCascadesEnabled) extras.push(`${this.t('giPass')}: ${tel.radianceCascadesMs.toFixed(2)} ms`);
      this.gpuExtrasEl.textContent = extras.join(' · ');
    }
    this.renderAcousticTelemetry(tel.acoustic);
    this.drawSparkline(tel.frameHistoryMs);
  }

  drawSparkline(samples: readonly number[]): void {
    const canvas = this.sparkCanvas;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const { width, height } = canvas;
    ctx.clearRect(0, 0, width, height);

    const maxMs = 33.3;
    const y60 = height - Math.min(1, 16.6 / maxMs) * height;
    const isLight = this.doc.documentElement.dataset.theme === 'light';
    ctx.strokeStyle = isLight ? 'rgba(135, 68, 13, 0.22)' : 'rgba(255, 197, 138, 0.24)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(0, y60);
    ctx.lineTo(width, y60);
    ctx.stroke();

    if (samples.length < 2) return;
    const stepX = width / (MAX_SPARKLINE_SAMPLES - 1);
    const n = samples.length;
    ctx.strokeStyle = isLight ? '#87440d' : '#ffc58a';
    ctx.lineWidth = 1.6;
    ctx.beginPath();
    for (let i = 0; i < n; i++) {
      const x = width - (n - 1 - i) * stepX;
      const norm = Math.max(0, Math.min(1, samples[i] / maxMs));
      const y = height - norm * (height - 6) - 3;
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    ctx.stroke();
  }

  dispose(): void {
    clearTimeout(this.toastTimer);
    this.toastTimer = undefined;
    this.listeners.abort();
    this.root.remove();
  }
}
