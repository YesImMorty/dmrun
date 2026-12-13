// Unified DMRun Launcher UI — powers BOTH:
//   1. Native Desktop Launcher inside native-client's transparent WebView (via NativeLauncherAdapter)
//   2. Standalone Web Launcher deployed to Cloudflare Workers on dmrun.org
//      (via WebLauncherAdapter)
//
// Zero hardcoded community SSO brands: all SSO providers come dynamically from
// server `/auth/config`, packager `/launcher-presets.json`, or user `config.json`.

import type {
  DirectoryServerItem,
  DiscoveredMirrorItem,
  FavoriteServerItem,
  LauncherAuthFeedbackMsg,
  LauncherStateMsg,
  LauncherToastMsg,
  NativeActionKind,
  NativeSettingsStateMsg,
  ServerAuthSsoInfo,
  ServerProbeItem,
  ShellToHostMsg,
  SsoProviderConfig,
  StudioEmbedOpenMsg,
  ThemeMode,
  ToastSeverity,
  UpdaterStateMsg,
  UpdaterStatus,
  WindowStateMsg,
} from './native-bridge.js';
import {
  applyThemeMode,
  DEFAULT_DIRECTORY_MIRRORS,
  defaultSettingsState,
  formatByteSize,
  normalizeUpdaterState,
  resolveEffectiveTheme,
  SettingsOverlay,
  type SettingsSectionFilter,
} from './settings-overlay.js';
import {
  type Locale,
  SUPPORTED_LOCALES,
  TRANSLATE_ICON_SVG,
  normalizeLocale,
  resolveLocaleDict,
} from './i18n-locales.js';
import { renderMarkdownInto } from './markdown-lite.js';

export type LauncherTab = 'home' | 'sites' | 'host' | 'studio' | 'download' | 'features';
export type SitesFilter = 'all' | 'saved' | 'directory';
export type DownloadMirrorId = 'cn' | 'global';
export type StudioPersona = 'dmi' | 'gags' | 'dmm' | 'developer' | 'operator';
export type DetectedOs = 'windows' | 'linux-deb' | 'linux-rpm' | 'linux';
export type DownloadArtifactKind = 'win-exe' | 'win-zip' | 'linux-run' | 'linux-deb' | 'linux-rpm' | 'linux-targz' | 'other';

export interface ReleaseArtifact {
  os: 'windows' | 'linux';
  label: string;
  labelZh?: string;
  filename: string;
  url: string;
  sha256?: string;
  sizeBytes?: number;
}

export interface OrderedReleaseArtifact extends ReleaseArtifact {
  kind: DownloadArtifactKind;
  recommended: boolean;
}

export interface ReleaseHistoryItem {
  version: string;
  tag: string;
  publishedAt?: string | null;
  releaseNotes?: string | null;
  isLatest: boolean;
  artifacts: Record<DownloadMirrorId, ReleaseArtifact[]>;
}

export interface ReleasesState {
  version: string;
  publishedAt?: string | null;
  releaseNotes?: string | null;
  loading: boolean;
  mirror: DownloadMirrorId;
  mirrors: Record<DownloadMirrorId, { label: string; labelEn: string; baseUrl: string }>;
  artifacts: Record<DownloadMirrorId, ReleaseArtifact[]>;
  history: ReleaseHistoryItem[];
}

export interface LauncherPresetManifest {
  brand?: {
    name?: string;
    tagline?: string;
    heroBanner?: string;
  };
  favorites?: FavoriteServerItem[];
  defaultServers?: FavoriteServerItem[];
  directoryMirrors?: string[];
  ssoProviders?: SsoProviderConfig[];
  downloadMirrors?: Partial<Record<DownloadMirrorId, string>>;
}

export interface HubPassportClaims {
  iss?: string;
  sub?: string;
  key?: string;
  ckey?: string;
  namespace?: string;
  email?: string | null;
  email_verified?: boolean;
  byond_ckey?: string | null;
  byond_display_key?: string | null;
  byond_verified?: boolean;
  has_dmrun_account?: boolean;
  iat?: number;
  exp?: number;
}

export interface HubAccountSummary {
  sub?: string;
  key: string;
  ckey: string;
  email?: string | null;
  emailVerified?: boolean;
  byondCkey?: string | null;
  byondDisplayKey?: string | null;
  byondVerified: boolean;
  hasDmrunAccount: boolean;
  issuer?: string | null;
  expiresAt?: number | null;
  passport?: string | null;
}

export interface HubByondPendingState {
  sessionId: string;
  mode: 'login' | 'link';
  byondUrl: string;
  hubOrigin?: string | null;
  expiresAt?: number | null;
}

export interface LauncherStateSnapshot extends LauncherStateMsg {
  hubAccount?: HubAccountSummary | null;
  hubByondPending?: HubByondPendingState | null;
}

export interface LauncherHostAdapter {
  readonly mode: 'native' | 'web';
  initialize?(app: LauncherApp): void | Promise<void>;
  dispose?(): void;
  getHubPassport?(): string | null;
  launchGame(opts: { address: string; webUrl?: string | null; title?: string; playerName?: string; viaProtocol?: boolean }): void;
  probeServer(address: string): void;
  refreshDirectory(mirror?: string): void;
  saveFavorite(item: { name: string; address: string; description?: string }): void;
  removeFavorite(address: string): void;
  startSso(opts: { address: string; providerId?: string; action?: 'entry' | 'login' }): void;
  cancelSso(): void;
  logoutSso(address: string): void;
  submitAuth(payload: Record<string, unknown>): void;
  scanLocal(opts: { dir?: string; parent?: boolean }): void;
  runLocalDme(opts: { dmePath: string; port?: number; lenient?: boolean }): void;
  stopLocalDme(): void;
  openStudio(opts: { persona: StudioPersona; workspace?: string; remote?: boolean; remoteUrl?: string; remoteToken?: string }): void;
  openStudioProtocol?(persona: StudioPersona): void;
  probeStudio?(url: string, token?: string): Promise<{ ok: boolean; error?: string; count?: number }>;
  refreshStudio(opts: { workspace?: string; remote?: boolean; remoteUrl?: string; remoteToken?: string }): void;
  openExternal(url: string): void;
  checkUpdate?(): void;
  installUpdate?(): void;
  windowDrag?(): void;
  windowMinimize?(): void;
  windowToggleMaximize?(): void;
  windowClose?(): void;
  updateSettings?(patch: Record<string, unknown>): void;
  saveSsoProviders?(providers: SsoProviderConfig[]): void;
  saveDirectoryMirrors?(mirrors: string[], restoreDefaults?: boolean): void;
}

export interface LauncherAppOptions {
  doc?: Document;
  mount: HTMLElement;
  adapter: LauncherHostAdapter;
  settingsOverlay?: SettingsOverlay;
  locale?: Locale;
  themeMode?: ThemeMode;
  detectedOs?: DetectedOs;
  heroRotateIntervalMs?: number;
  onOpenSettings?: (section?: SettingsSectionFilter) => void;
  onLocaleChange?: (locale: Locale) => void;
  onThemeChange?: (mode: ThemeMode) => void;
}

interface UnifiedStation {
  id: string;
  name: string;
  liveName?: string | null;
  address: string;
  webUrl: string | null;
  httpBase: string;
  description: string;
  bannerUrl?: string | null;
  codebase?: string | null;
  language?: string | null;
  tags: string[];
  players: number | null;
  maxPlayers: number | null;
  online: boolean | null;
  rttMs: number | null;
  authMode?: string | null;
  pubkeyAuth?: boolean;
  ssoLabel?: string | null;
  isFavorite: boolean;
  featured: boolean;
  inDirectory: boolean;
  signedIn: boolean;
  probe?: ServerProbeItem;
}

const DEFAULT_MIRRORS: string[] = [...DEFAULT_DIRECTORY_MIRRORS];
const HERO_ROTATE_INTERVAL_MS = 9000;
const CANONICAL_RELEASES_URL = 'https://dmrun.org/api/v1/releases';
const MIRROR_HOST_TO_RELEASE_ORIGIN: Record<string, string> = {
  'hub.dmrun.org': 'https://dmrun.org',
};

const DEFAULT_DOWNLOAD_BASES: Record<DownloadMirrorId, { label: string; labelEn: string; baseUrl: string }> = {
  cn: {
    label: '社区镜像 (dmrun.org)',
    labelEn: 'Mirror (dmrun.org)',
    baseUrl: 'https://dmrun.org',
  },
  global: {
    label: '全球主站 (dmrun.org)',
    labelEn: 'Global (dmrun.org)',
    baseUrl: 'https://dmrun.org',
  },
};

const COPY_ZH_HANS = {
  tabHome: '首页',
  tabSites: '站点',
  tabHost: '本地与服主',
  tabStudio: '工坊',
  webTabDirectory: '社区目录',
  webTabDownload: '客户端下载',
  webTabFeatures: '桌面特性',
  searchTip: '快速连接与搜索 (Ctrl+K)',
  accountTip: '站点账号与 SSO 认证',
  localeTip: '切换语言',
  themeTip: '外观主题',
  themeSystem: '跟随系统',
  themeLight: '浅色',
  themeDark: '深色',
  themeTipDark: '当前深色主题',
  themeTipLight: '当前浅色主题',
  themeTipSystem: '当前跟随系统主题',
  settingsTip: '游戏设置',
  winMin: '最小化',
  winMax: '最大化',
  winRestore: '还原窗口',
  winClose: '关闭',
  play: '进入游戏',
  playStation: '进入空间站',
  playBrowser: '网页直玩',
  playBrowserDisabled: '该服务器仅支持桌面客户端直连',
  launchNative: '桌面端启动',
  launchNativeTip: '通过 dmrun:// 协议唤起 DMRun 桌面客户端',
  featuredStation: '精选空间站',
  selectedStation: '当前空间站',
  stationDossier: '站点档案',
  stationLine: '站点航线',
  communityDirectory: '社区目录',
  addStationCard: '添加空间站',
  addStationModalTitle: '添加空间站',
  dossierTitle: '站点档案',
  dossierAddress: '服务器地址',
  dossierStatus: '运行状态',
  dossierCodebase: '代码库',
  dossierLanguage: '语言',
  dossierAuth: '身份认证',
  dossierLatency: '延迟',
  playersCountUnit: '名玩家',
  playerCountSingle: '名玩家',
  scrollPrev: '向前浏览',
  scrollNext: '向后浏览',
  heroPrevStation: '上一个推荐站点',
  heroNextStation: '下一个推荐站点',
  heroPauseRotate: '暂停轮换推荐',
  heroResumeRotate: '恢复轮换推荐',
  auth: '认证',
  signedIn: '已登录',
  probe: '探测',
  probing: '探测中…',
  connect: '连接',
  online: '在线',
  offline: '离线',
  unknownStatus: '待探测',
  players: '在线玩家',
  favoriteAdd: '收藏站点',
  favoriteRemove: '取消收藏',
  emptyHeroTitle: '探索 DM 世界',
  emptyHeroDesc: '输入任意 DMRun 或 BYOND 服务器地址直连，或从社区目录发现活跃空间站。',
  goToSites: '浏览站点目录',
  discoveryTitle: '推荐与活跃站点',
  viewAllSites: '查看全部站点',
  downloadTitle: '下载 DMRun 桌面客户端',
  downloadDesc: '原生 DX12 / Vulkan 硬件加速渲染、WebView2 完整 TGUI 支持、3A 空间声学与多开游戏窗口。',
  downloadWin: 'Windows 安装包 (.exe)',
  downloadLinuxRun: 'Linux 安装包 (.run)',
  downloadLinuxDeb: 'Debian / Ubuntu (.deb)',
  directConnectTitle: '直连服务器',
  directPlaceholder: '输入 https://、http://、ws://、dmrun:// 或 byond:// 地址…',
  recentLabel: '最近访问：',
  filterAll: '全部',
  filterSaved: '我的收藏',
  filterDirectory: '社区目录',
  searchPlaceholder: '搜索站点名称、地址、代码库或标签…',
  refresh: '刷新',
  addStation: '添加站点',
  stationNamePh: '站点名称',
  stationAddrPh: 'https://server.example.org',
  stationDescPh: '简短描述（可选）',
  save: '保存',
  cancel: '取消',
  noStations: '未找到匹配的站点。尝试切换目录镜像，或在上方直接输入地址连接。',
  dirLoading: '正在同步社区目录…',
  localTitle: '本地世界与 .dme 运行',
  localCardTitle: '本地世界',
  localDesc: '浏览并一键启动本地 .dme 项目，或快速连接本机测试服。',
  localhostConnect: '连接本机 127.0.0.1:8380',
  runningLocal: '本地世界运行中',
  runningShort: '运行中',
  stopServer: '停止',
  folderPh: '输入包含 .dme 的目录路径…',
  upDir: '上级目录',
  scanDir: '扫描',
  runDme: '启动',
  lenientFlag: '--lenient',
  localWebHint: '网页启动器无法直接启动本机进程。你可以在终端运行以下命令，或下载桌面客户端内置运行：',
  hostFleetTitle: '服主控制台与舰队',
  hostCardTitle: '服主控制台',
  hostFleetDesc: '管理本地或远程 VPS 上的 DMRun Studio 实例、部署分支与 PR 测试合并。',
  fleetLocal: '本地工作区',
  fleetRemote: '远程 VPS Studio',
  fleetCountLabel: '{n} 个实例',
  remoteUrlPh: 'https://studio.example.org',
  remoteTokenPh: 'Studio Token（可选）',
  openConsole: '打开完整服主台',
  noFleet: '暂无运行中的舰队实例。点击刷新或打开完整服主台创建实例。',
  studioTitle: '工坊',
  studioDesc: '在一个原生工坊内管理本地世界、服主控制台以及像素、配色、地图与开发者工具。',
  workspacePh: '选择或输入项目工作区路径…',
  engineReady: '内置引擎与工坊就绪',
  engineMissing: '未检测到本地引擎',
  engineMissingHint: '可连接远程 VPS Studio，或在桌面安装器中勾选引擎与工坊组件。',
  openTool: '打开',
  toolDmiTitle: 'DMI 像素工坊',
  toolDmiDesc: '编辑图标状态、四向/八向帧序列与动画延时，实时预览效果。',
  toolGagsTitle: 'GAGS 配色工坊',
  toolGagsDesc: '可视化调试灰阶着色图层与调色板 JSON 配置。',
  toolDmmTitle: 'DMM 地图工坊',
  toolDmmDesc: '检查区块图层、原子属性与空间站房间布局。',
  toolDevTitle: '开发者工作台',
  toolDevDesc: '完整 DMRun Studio 调试环境、实时日志与 VS Code LSP/DAP 集成。',
  vscodeExt: 'VS Code 扩展路径',
  authTitle: '站点通行证与账号认证',
  authTarget: '目标站点',
  authSsoTitle: '社区账号一键登录 (SSO)',
  authSsoBtn: '使用 {label} 一键登录',
  authSsoPortal: '打开 {label}',
  authSsoWaiting: '正在浏览器中等待认证回传…',
  authSsoEmpty: '当前站点未公告 SSO，也可在「设置 -> 社区 SSO 认证源」中自定义添加。',
  authSignedInAs: '当前站点已保存登录会话。',
  authOtherSignedIn: '已有其他站点保存登录会话。',
  authSignOut: '退出登录',
  authSignOutAll: '退出全部登录',
  authTabKey: '本地密钥',
  authTabEmail: '邮箱账号',
  authTabToken: '通行证 / Token',
  authKeyDesc: '使用本机 Ed25519 密钥对进行无密码 TOFU 身份认证（无需注册）。',
  authKeyFp: '本机密钥指纹',
  authKeyBtn: '使用本机密钥登录',
  authPubkeyDisabled: '该服务器未启用本机密钥指纹登录，请改用邮箱或 BYOND 一键登录。',
  authEmailPh: '邮箱地址',
  authPassPh: '密码',
  authKeyNamePh: '游戏名 / ckey',
  authCodePh: '6 位邮箱验证码',
  authSendCode: '发送验证码',
  authSignIn: '登录',
  authRegister: '注册',
  authReset: '重置密码',
  authTokenLabel: '粘贴 Hub 通行证 (dmrp1...) 或会话 Token',
  authTokenPh: 'dmrp1... 或 session token',
  authApplyToken: '保存并认证',
  quickTitle: '快速连接与切换',
  quickPh: '搜索站点或直接粘贴服务器地址，按 Enter 进入…',
  quickDirectAction: '直连：{addr}',
  quickEmpty: '输入任意服务器地址即可直接启动游戏窗口。',
  mirrorLabel: '目录镜像',
  editMirrors: '管理镜像',
  copied: '已复制',
  studioLaunching: '正在启动创作者工坊…',
  studioOpened: '已在浏览器新标签页打开创作者工坊。',
  studioModalTitle: '启动创作者工坊',
  studioModalSub: '网页端无法直接运行本地编译器与文件编辑进程。选择以下任意方式打开「{tool}」：',
  studioOptDesktopTitle: '1. 唤起本地桌面客户端工坊',
  studioOptDesktopDesc: '通过 dmrun://studio 协议直接唤醒已安装的 DMRun 桌面客户端内置工坊。',
  studioOptDesktopBtn: '唤起本地桌面客户端工坊',
  studioOptDesktopToast: '正在唤起本地桌面客户端工坊（如未弹出请确认已安装桌面端）…',
  studioOptRemoteTitle: '2. 连接本地 / 远程 DMRun Studio 服务',
  studioOptRemoteDesc: '连接到本机运行的 dmrun studio（默认 http://127.0.0.1:8394）或远程 VPS Studio 服务。',
  studioOptRemoteUrlLabel: 'Studio 服务地址',
  studioOptRemoteTokenLabel: '访问 Token（可选）',
  studioOptRemoteBtn: '探测并打开',
  studioOptRemoteProbing: '探测中…',
  studioOptRemoteUnreachable: '无法连接到 {url}/api/v1/instances（{err}）。请确认服务已启动或检查地址与跨域配置。',
  studioOptDownloadTitle: '3. 还没有安装桌面客户端？',
  studioOptDownloadDesc: 'DMRun 桌面客户端内置完整 DM 引擎、像素/配色/地图工坊与 GPU 硬件渲染。',
  studioOptDownloadBtn: '前往下载 DMRun 桌面客户端（内置引擎与工坊）',
  updateBannerAvailable: '发现新版本',
  updateBannerDownloading: '正在下载更新',
  updateBannerDownloadingDelta: '正在增量下载',
  updateBannerVerifying: '正在校验 SHA-256 签名…',
  updateBannerPatching: '正在校验并应用增量补丁…',
  updateBannerInstalling: '正在启动更新并重启…',
  updateBannerReplacing: '正在无缝替换程序并重启…',
  updateDeltaTag: '增量更新',
  updateFullSizeLabel: '完整包',
  updateNowBtn: '立即更新',
  updateDetailsBtn: '更新详情',
  updateDismissTip: '暂时关闭提示',
  changelogTitle: '更新日志',
  changelogBtn: '更新日志',
  changelogEmpty: '暂无更新日志，请前往客户端下载页或版本发布页查看。',
  changelogPublishedAt: '发布时间：',
  changelogOpenSettings: '打开更新设置',
  historyTitle: '历史版本下载',
  historySubtitle: '保留最近 5 个正式版本，如新版遇到兼容问题可随时回退下载。',
  historyLatestBadge: '当前最新',
  historyNotesToggle: '查看更新日志',
  recommended: '推荐',
  detectedOsLabel: '已识别系统：',
  osWindows: 'Windows',
  osLinuxDeb: 'Debian / Ubuntu',
  osLinuxRpm: 'Fedora / RHEL',
  osLinux: 'Linux',
  downloadHighlightsTitle: '桌面客户端核心能力',
  hlGpuTitle: '原生 DX12 / Vulkan 渲染',
  hlGpuDesc: '高帧率硬件合成与 Radiance Cascades 全局光照，告别浏览器内存与帧率上限。',
  hlTguiTitle: '完整 WebView2 / TGUI 兼容',
  hlTguiDesc: '透明叠加硬件视图与完整 TGUI / 聊天 / 状态窗体，保留原版交互习惯。',
  hlAudioTitle: '3A 空间声学与真空衰减',
  hlAudioDesc: '独立音频管线支持墙体遮挡、距离衰减与空间混响，沉浸感大幅提升。',
  hlStudioTitle: '内置引擎与创作者工坊',
  hlStudioDesc: '一键运行本地 .dme 世界，并在应用内直接使用 DMI / GAGS / DMM 与服主控制台。',
  featuresStudioTitle: '内置创作者工坊 (DMRun Studio)',
  featuresStudioDesc: '安装 DMRun 桌面客户端即可在应用内直接使用完整 DM 编译器、DMI 像素、GAGS 配色、DMM 地图与开发者工具链。',
  featuresStudioLaunch: '唤起桌面工坊',
  featuresStudioRemote: '远程连接',
  featuresStudioConnectRemote: '连接远程 Studio 服务',
  featuresDownloadCta: '下载桌面客户端',
  featuresHostTitle: '一键开服与联邦大厅',
  featuresHostDesc: '通过 dmrun init 生成声明式 dmrun.toml 配置，一条命令启动世界并自动向社区联邦目录声明上线与网页直玩地址。',
  featuresHostBullet1: 'dmrun init 交互式向导：自动探测 .dme、生成 dmrun.toml 与默认安全配置',
  featuresHostBullet2: '多 Hub 联邦心跳与 web_url 声明：玩家在目录中可一键网页直玩或桌面端启动',
  featuresHostBullet3: '内置服主控制台 (Operator Console)：应用内管理实例部署、分支与 PR 测试合并',
  featuresOpenOperator: '打开桌面服主台',
  copySnippet: '复制命令',
  embedBackStudio: '← 返回工坊',
  embedBackHost: '← 返回服主台',
  embedReload: '重新加载工作区',
  embedOpenExternal: '外置打开',
  embedClose: '关闭',
  embedLoading: '正在加载工坊工作区…',
  embedOperatorTitle: '服主控制台',
  accountPillLabel: '登录 / 账号',
  byondOneClickTitle: 'BYOND 一键登录',
  byondOneClickDesc: '登录后即可直接游玩并继承原 BYOND ckey，支持随时绑定 DMRun 账号。',
  byondOneClickBtn: 'BYOND 一键登录',
  byondWaiting: '正在等待 DreamSeeker 完成 BYOND 认证…',
  byondReopen: '重新打开 DreamSeeker',
  byondCopyAddr: '复制地址',
  byondCopied: '已复制',
  byondFallbackHint: '如果只弹出了空白的蓝色 BYOND 窗口（未弹出 DreamSeeker）：请打开 BYOND / DreamSeeker → 按 Ctrl+O（Open）→ 粘贴上方地址连接；连接后把聊天栏显示的 8 位验证码粘贴到下方即可完成登录。',
  byondFallbackPh: '8 位备用登录码 (例如 ABCD-EFGH)',
  byondFallbackBtn: '兑换登录码',
  byondVerifiedBadge: 'BYOND 已验证 · {key}',
  hubDmrunBadge: 'DMRun 账号 · {key}',
  hubClaimByondBtn: '认领 / 绑定 BYOND 账号',
  hubBindDmrunBtn: '绑定 DMRun 账号',
  hubBindDmrunTitle: '绑定 DMRun 账号（支持跨设备邮箱登录）',
  hubBindKeyPh: 'DMRun 用户名（可选，留空沿用当前名）',
  hubBindSubmit: '确认绑定',
  hubBoundPill: '已绑定 DMRun 账号 ({email})',
  hubBoundPillNoEmail: '已绑定 DMRun 账号',
  hubLogoutBtn: '退出 DMRun 账号',
  hubApplyToStation: '使用当前通行证登录此站点',
  authEmailScopeHub: 'DMRun 全局账号 (dmrun.org)',
  authEmailScopeServer: '当前服务器账号',
  hubAuthSuccess: '已完成 DMRun / BYOND 认证。',
  hubBindSuccess: '已成功绑定 DMRun 账号。',
  hubCodeSent: '验证码已发送，请查收邮件。',
  hubLoggedOut: '已退出 DMRun 账号。',
  hubByondExpired: 'BYOND 登录会话已过期，请重试。',
  hubAuthFailed: '认证失败，请检查输入信息或稍后重试。',
  hostCkeyNoticeTitle: '服主配置提醒：@dmrun ckey 命名空间规则',
  hostCkeyNoticeBody: '未绑定 BYOND 的纯 dmrun.org 账号进服时会自动附带 @dmrun 后缀（例如 alice@dmrun），以避免与原版 BYOND ckey 冲突；通过「BYOND 一键登录」验证的账号则直接使用原版裸 BYOND ckey（例如 alice）。配置 admins.txt、白名单或服务端 ckey 配置时，纯 dmrun.org 账号请务必写上 @dmrun！',
} as const;

type CopyKey = keyof typeof COPY_ZH_HANS;
type CopyDict = Record<CopyKey, string>;

const COPY: Record<Locale, CopyDict> = {
  'zh-Hans': COPY_ZH_HANS,
  'zh-Hant': {
    tabHome: '首頁',
    tabSites: '站點',
    tabHost: '本機與服主',
    tabStudio: '工坊',
    webTabDirectory: '社群目錄',
    webTabDownload: '用戶端下載',
    webTabFeatures: '桌面特性',
    searchTip: '快速連線與搜尋 (Ctrl+K)',
    accountTip: '站點帳號與 SSO 驗證',
    localeTip: '切換語言',
    themeTip: '外觀主題',
    themeSystem: '跟隨系統',
    themeLight: '淺色',
    themeDark: '深色',
    themeTipDark: '目前深色主題',
    themeTipLight: '目前淺色主題',
    themeTipSystem: '目前跟隨系統主題',
    settingsTip: '遊戲設定',
    winMin: '最小化',
    winMax: '最大化',
    winRestore: '還原視窗',
    winClose: '關閉',
    play: '進入遊戲',
    playStation: '進入空間站',
    playBrowser: '網頁直玩',
    playBrowserDisabled: '此伺服器僅支援桌面用戶端直連',
    launchNative: '桌面端啟動',
    launchNativeTip: '透過 dmrun:// 協定喚起 DMRun 桌面用戶端',
    featuredStation: '精選空間站',
    selectedStation: '目前空間站',
    stationDossier: '站點檔案',
    stationLine: '站點航線',
    communityDirectory: '社群目錄',
    addStationCard: '新增空間站',
    addStationModalTitle: '新增空間站',
    dossierTitle: '站點檔案',
    dossierAddress: '伺服器位址',
    dossierStatus: '執行狀態',
    dossierCodebase: '程式碼庫',
    dossierLanguage: '語言',
    dossierAuth: '身分驗證',
    dossierLatency: '延遲',
    playersCountUnit: '名玩家',
    playerCountSingle: '名玩家',
    scrollPrev: '向前瀏覽',
    scrollNext: '向後瀏覽',
    heroPrevStation: '上一個推薦站點',
    heroNextStation: '下一個推薦站點',
    heroPauseRotate: '暫停輪換推薦',
    heroResumeRotate: '恢復輪換推薦',
    auth: '驗證',
    signedIn: '已登入',
    probe: '探測',
    probing: '探測中…',
    connect: '連線',
    online: '線上',
    offline: '離線',
    unknownStatus: '待探測',
    players: '線上玩家',
    favoriteAdd: '收藏站點',
    favoriteRemove: '取消收藏',
    emptyHeroTitle: '探索 DM 世界',
    emptyHeroDesc: '輸入任意 DMRun 或 BYOND 伺服器位址直連，或從社群目錄探索活躍空間站。',
    goToSites: '瀏覽站點目錄',
    discoveryTitle: '推薦與活躍站點',
    viewAllSites: '檢視全部站點',
    downloadTitle: '下載 DMRun 桌面用戶端',
    downloadDesc: '原生 DX12 / Vulkan 硬體加速算繪、WebView2 完整 TGUI 支援、3A 空間聲學與多開遊戲視窗。',
    downloadWin: 'Windows 安裝檔 (.exe)',
    downloadLinuxRun: 'Linux 安裝檔 (.run)',
    downloadLinuxDeb: 'Debian / Ubuntu (.deb)',
    directConnectTitle: '直連伺服器',
    directPlaceholder: '輸入 https://、http://、ws://、dmrun:// 或 byond:// 位址…',
    recentLabel: '最近造訪：',
    filterAll: '全部',
    filterSaved: '我的收藏',
    filterDirectory: '社群目錄',
    searchPlaceholder: '搜尋站點名稱、位址、程式碼庫或標籤…',
    refresh: '重新整理',
    addStation: '新增站點',
    stationNamePh: '站點名稱',
    stationAddrPh: 'https://server.example.org',
    stationDescPh: '簡短描述（選填）',
    save: '儲存',
    cancel: '取消',
    noStations: '找不到符合條件的站點。請嘗試切換目錄鏡像，或在上方直接輸入位址連線。',
    dirLoading: '正在同步社群目錄…',
    localTitle: '本機世界與 .dme 執行',
    localCardTitle: '本機世界',
    localDesc: '瀏覽並一鍵啟動本機 .dme 專案，或快速連線本機測試服。',
    localhostConnect: '連線本機 127.0.0.1:8380',
    runningLocal: '本機世界執行中',
    runningShort: '執行中',
    stopServer: '停止',
    folderPh: '輸入包含 .dme 的目錄路徑…',
    upDir: '上層目錄',
    scanDir: '掃描',
    runDme: '啟動',
    lenientFlag: '--lenient',
    localWebHint: '網頁啟動器無法直接啟動本機程序。你可在終端機執行以下指令，或下載桌面用戶端內建執行：',
    hostFleetTitle: '服主控制台與艦隊',
    hostCardTitle: '服主控制台',
    hostFleetDesc: '管理本機或遠端 VPS 上的 DMRun Studio 執行個體、部署分支與 PR 測試合併。',
    fleetLocal: '本機工作區',
    fleetRemote: '遠端 VPS Studio',
    fleetCountLabel: '{n} 個執行個體',
    remoteUrlPh: 'https://studio.example.org',
    remoteTokenPh: 'Studio Token（選填）',
    openConsole: '開啟完整服主台',
    noFleet: '尚無執行中的艦隊執行個體。點擊重新整理或開啟完整服主台建立執行個體。',
    studioTitle: '工坊',
    studioDesc: '在單一原生工坊內管理本機世界、服主控制台以及像素、配色、地圖與開發者工具。',
    workspacePh: '選擇或輸入專案工作區路徑…',
    engineReady: '內建引擎與工坊就緒',
    engineMissing: '未偵測到本機引擎',
    engineMissingHint: '可連線遠端 VPS Studio，或在桌面安裝程式中勾選引擎與工坊元件。',
    openTool: '開啟',
    toolDmiTitle: 'DMI 像素工坊',
    toolDmiDesc: '編輯圖示狀態、四向／八向影格序列與動畫延時，即時預覽效果。',
    toolGagsTitle: 'GAGS 配色工坊',
    toolGagsDesc: '視覺化調整灰階著色圖層與調色盤 JSON 設定。',
    toolDmmTitle: 'DMM 地圖工坊',
    toolDmmDesc: '檢視區塊圖層、原子屬性與空間站房間配置。',
    toolDevTitle: '開發者工作台',
    toolDevDesc: '完整 DMRun Studio 除錯環境、即時日誌與 VS Code LSP/DAP 整合。',
    vscodeExt: 'VS Code 擴充套件路徑',
    authTitle: '站點通行證與帳號驗證',
    authTarget: '目標站點',
    authSsoTitle: '社群帳號一鍵登入 (SSO)',
    authSsoBtn: '使用 {label} 一鍵登入',
    authSsoPortal: '開啟 {label}',
    authSsoWaiting: '正在瀏覽器中等待驗證回傳…',
    authSsoEmpty: '目前站點未公告 SSO，也可在「設定 -> 社群 SSO 驗證來源」中自訂新增。',
    authSignedInAs: '目前站點已儲存登入工作階段。',
    authOtherSignedIn: '已有其他站點儲存登入工作階段。',
    authSignOut: '登出',
    authSignOutAll: '登出全部',
    authTabKey: '本機金鑰',
    authTabEmail: '電子郵件',
    authTabToken: '通行證 / Token',
    authKeyDesc: '使用本機 Ed25519 金鑰對進行無密碼 TOFU 身分驗證（免註冊）。',
    authKeyFp: '本機金鑰指紋',
    authKeyBtn: '使用本機金鑰登入',
    authPubkeyDisabled: '該伺服器未啟用本機金鑰指紋登入，請改用電子郵件或 BYOND 一鍵登入。',
    authEmailPh: '電子郵件信箱',
    authPassPh: '密碼',
    authKeyNamePh: '遊戲名稱 / ckey',
    authCodePh: '6 位數信箱驗證碼',
    authSendCode: '傳送驗證碼',
    authSignIn: '登入',
    authRegister: '註冊',
    authReset: '重設密碼',
    authTokenLabel: '貼上 Hub 通行證 (dmrp1...) 或工作階段 Token',
    authTokenPh: 'dmrp1... 或 session token',
    authApplyToken: '儲存並驗證',
    quickTitle: '快速連線與切換',
    quickPh: '搜尋站點或直接貼上伺服器位址，按 Enter 進入…',
    quickDirectAction: '直連：{addr}',
    quickEmpty: '輸入任意伺服器位址即可直接啟動遊戲視窗。',
    mirrorLabel: '目錄鏡像',
    editMirrors: '管理鏡像',
    copied: '已複製',
    studioLaunching: '正在啟動創作者工坊…',
    studioOpened: '已在瀏覽器新分頁開啟創作者工坊。',
    studioModalTitle: '啟動創作者工坊',
    studioModalSub: '網頁端無法直接執行本機編譯器與檔案編輯程序。請選擇以下任一方式開啟「{tool}」：',
    studioOptDesktopTitle: '1. 喚起本機桌面用戶端工坊',
    studioOptDesktopDesc: '透過 dmrun://studio 協定直接喚醒已安裝的 DMRun 桌面用戶端內建工坊。',
    studioOptDesktopBtn: '喚起本機桌面用戶端工坊',
    studioOptDesktopToast: '正在喚起本機桌面用戶端工坊（如未彈出請確認已安裝桌面端）…',
    studioOptRemoteTitle: '2. 連線本機 / 遠端 DMRun Studio 服務',
    studioOptRemoteDesc: '連線至本機執行的 dmrun studio（預設 http://127.0.0.1:8394）或遠端 VPS Studio 服務。',
    studioOptRemoteUrlLabel: 'Studio 服務位址',
    studioOptRemoteTokenLabel: '存取 Token（選填）',
    studioOptRemoteBtn: '探測並開啟',
    studioOptRemoteProbing: '探測中…',
    studioOptRemoteUnreachable: '無法連線至 {url}/api/v1/instances（{err}）。請確認服務已啟動或檢查位址與跨域設定。',
    studioOptDownloadTitle: '3. 尚未安裝桌面用戶端？',
    studioOptDownloadDesc: 'DMRun 桌面用戶端內建完整 DM 引擎、像素／配色／地圖工坊與 GPU 硬體算繪。',
    studioOptDownloadBtn: '前往下載 DMRun 桌面用戶端（內建引擎與工坊）',
    updateBannerAvailable: '發現新版本',
    updateBannerDownloading: '正在下載更新',
    updateBannerDownloadingDelta: '正在增量下載',
    updateBannerVerifying: '正在校驗 SHA-256 簽章…',
    updateBannerPatching: '正在校驗並套用增量修補檔…',
    updateBannerInstalling: '正在啟動更新並重新啟動…',
    updateBannerReplacing: '正在無縫替換程式並重新啟動…',
    updateDeltaTag: '增量更新',
    updateFullSizeLabel: '完整包',
    updateNowBtn: '立即更新',
    updateDetailsBtn: '更新詳情',
    updateDismissTip: '暫時關閉提示',
    changelogTitle: '更新日誌',
    changelogBtn: '更新日誌',
    changelogEmpty: '暫無更新日誌，請前往用戶端下載頁或版本發布頁查看。',
    changelogPublishedAt: '發布時間：',
    changelogOpenSettings: '開啟更新設定',
    historyTitle: '歷史版本下載',
    historySubtitle: '保留最近 5 個正式版本，若新版遇到相容問題可隨時回退下載。',
    historyLatestBadge: '目前最新',
    historyNotesToggle: '檢視更新日誌',
    recommended: '推薦',
    detectedOsLabel: '已偵測系統：',
    osWindows: 'Windows',
    osLinuxDeb: 'Debian / Ubuntu',
    osLinuxRpm: 'Fedora / RHEL',
    osLinux: 'Linux',
    downloadHighlightsTitle: '桌面用戶端核心能力',
    hlGpuTitle: '原生 DX12 / Vulkan 算繪',
    hlGpuDesc: '高影格率硬體合成與 Radiance Cascades 全域照明，擺脫瀏覽器記憶體與影格率上限。',
    hlTguiTitle: '完整 WebView2 / TGUI 相容',
    hlTguiDesc: '透明疊加硬體檢視與完整 TGUI／聊天／狀態視窗，保留原版互動習慣。',
    hlAudioTitle: '3A 空間聲學與真空衰減',
    hlAudioDesc: '獨立音訊管線支援牆體遮蔽、距離衰減與空間殘響，沉浸感大幅提升。',
    hlStudioTitle: '內建引擎與創作者工坊',
    hlStudioDesc: '一鍵執行本機 .dme 世界，並在應用程式內直接使用 DMI / GAGS / DMM 與服主控制台。',
    featuresStudioTitle: '內建創作者工坊 (DMRun Studio)',
    featuresStudioDesc: '安裝 DMRun 桌面用戶端即可在應用程式內直接使用完整 DM 編譯器、DMI 像素、GAGS 配色、DMM 地圖與開發者工具鏈。',
    featuresStudioLaunch: '喚起桌面工坊',
    featuresStudioRemote: '遠端連線',
    featuresStudioConnectRemote: '連線遠端 Studio 服務',
    featuresDownloadCta: '下載桌面用戶端',
    featuresHostTitle: '一鍵開服與聯邦大廳',
    featuresHostDesc: '透過 dmrun init 產生宣告式 dmrun.toml 設定，一行指令啟動世界並自動向社群聯邦目錄公告上線與網頁直玩位址。',
    featuresHostBullet1: 'dmrun init 互動精靈：自動偵測 .dme、產生 dmrun.toml 與預設安全設定',
    featuresHostBullet2: '多 Hub 聯邦心跳與 web_url 宣告：玩家在目錄中可一鍵網頁直玩或桌面端啟動',
    featuresHostBullet3: '內建服主控制台 (Operator Console)：於應用程式內管理執行個體部署、分支與 PR 測試合併',
    featuresOpenOperator: '開啟桌面服主台',
    copySnippet: '複製指令',
    embedBackStudio: '← 返回工坊',
    embedBackHost: '← 返回服主台',
    embedReload: '重新載入工作區',
    embedOpenExternal: '外部開啟',
    embedClose: '關閉',
    embedLoading: '正在載入工坊工作區…',
    embedOperatorTitle: '服主控制台',
    accountPillLabel: '登入 / 帳號',
    byondOneClickTitle: 'BYOND 一鍵登入',
    byondOneClickDesc: '登入後即可直接遊玩並繼承原 BYOND ckey，支援隨時綁定 DMRun 帳號。',
    byondOneClickBtn: 'BYOND 一鍵登入',
    byondWaiting: '正在等待 DreamSeeker 完成 BYOND 驗證…',
    byondReopen: '重新開啟 DreamSeeker',
    byondCopyAddr: '複製地址',
    byondCopied: '已複製',
    byondFallbackHint: '如果只彈出了空白的藍色 BYOND 視窗（未彈出 DreamSeeker）：請打開 BYOND / DreamSeeker → 按 Ctrl+O（Open）→ 貼上上方地址連線；連線後將聊天欄顯示的 8 位驗證碼貼到下方即可完成登入。',
    byondFallbackPh: '8 位數備用登入碼 (例如 ABCD-EFGH)',
    byondFallbackBtn: '兌換登入碼',
    byondVerifiedBadge: 'BYOND 已驗證 · {key}',
    hubDmrunBadge: 'DMRun 帳號 · {key}',
    hubClaimByondBtn: '認領 / 綁定 BYOND 帳號',
    hubBindDmrunBtn: '綁定 DMRun 帳號',
    hubBindDmrunTitle: '綁定 DMRun 帳號（支援跨裝置電子郵件登入）',
    hubBindKeyPh: 'DMRun 使用者名稱（選填，留空沿用目前名稱）',
    hubBindSubmit: '確認綁定',
    hubBoundPill: '已綁定 DMRun 帳號 ({email})',
    hubBoundPillNoEmail: '已綁定 DMRun 帳號',
    hubLogoutBtn: '登出 DMRun 帳號',
    hubApplyToStation: '使用目前通行證登入此站點',
    authEmailScopeHub: 'DMRun 全域帳號 (dmrun.org)',
    authEmailScopeServer: '目前伺服器帳號',
    hubAuthSuccess: '已完成 DMRun / BYOND 驗證。',
    hubBindSuccess: '已成功綁定 DMRun 帳號。',
    hubCodeSent: '驗證碼已傳送，請查收郵件。',
    hubLoggedOut: '已登出 DMRun 帳號。',
    hubByondExpired: 'BYOND 登入工作階段已過期，請重試。',
    hubAuthFailed: '驗證失敗，請檢查輸入資訊或稍後重試。',
    hostCkeyNoticeTitle: '服主設定提醒：@dmrun ckey 命名空間規則',
    hostCkeyNoticeBody: '未綁定 BYOND 的純 dmrun.org 帳號進服時會自動加上 @dmrun 後綴（例如 alice@dmrun），以避免與原版 BYOND ckey 衝突；透過「BYOND 一鍵登入」驗證的帳號則直接使用原版裸 BYOND ckey（例如 alice）。設定 admins.txt、白名單或伺服器端 ckey 設定時，純 dmrun.org 帳號請務必填寫 @dmrun！',
  },
  en: {
    tabHome: 'Home',
    tabSites: 'Sites',
    tabHost: 'Host',
    tabStudio: 'Studio',
    webTabDirectory: 'Directory',
    webTabDownload: 'Download',
    webTabFeatures: 'Features',
    searchTip: 'Quick Connect & Search (Ctrl+K)',
    accountTip: 'Station Passport & SSO',
    localeTip: 'Switch language',
    themeTip: 'Theme',
    themeSystem: 'Follow System',
    themeLight: 'Light',
    themeDark: 'Dark',
    themeTipDark: 'Dark theme',
    themeTipLight: 'Light theme',
    themeTipSystem: 'Following system theme',
    settingsTip: 'Game Settings',
    winMin: 'Minimize',
    winMax: 'Maximize',
    winRestore: 'Restore',
    winClose: 'Close',
    play: 'Play',
    playStation: 'Play station',
    playBrowser: 'Play in Browser',
    playBrowserDisabled: 'This server requires the Desktop Client',
    launchNative: 'Launch Native',
    launchNativeTip: 'Launch via dmrun:// in the DMRun Desktop Client',
    featuredStation: 'Featured station',
    selectedStation: 'Selected station',
    stationDossier: 'Dossier',
    stationLine: 'Station line',
    communityDirectory: 'Directory',
    addStationCard: 'Add station',
    addStationModalTitle: 'Add Station',
    dossierTitle: 'Station Dossier',
    dossierAddress: 'Server Address',
    dossierStatus: 'Status',
    dossierCodebase: 'Codebase',
    dossierLanguage: 'Language',
    dossierAuth: 'Authentication',
    dossierLatency: 'Latency',
    playersCountUnit: 'players',
    playerCountSingle: 'player',
    scrollPrev: 'Scroll back',
    scrollNext: 'Scroll forward',
    heroPrevStation: 'Previous station',
    heroNextStation: 'Next station',
    heroPauseRotate: 'Pause auto-rotation',
    heroResumeRotate: 'Resume auto-rotation',
    auth: 'Auth',
    signedIn: 'Signed in',
    probe: 'Probe',
    probing: 'Probing…',
    connect: 'Connect',
    online: 'Online',
    offline: 'Offline',
    unknownStatus: 'Unprobed',
    players: 'Players',
    favoriteAdd: 'Save station',
    favoriteRemove: 'Remove favorite',
    emptyHeroTitle: 'Explore DM Worlds',
    emptyHeroDesc: 'Connect directly to any DMRun or BYOND server address, or browse active stations in the community directory.',
    goToSites: 'Browse Sites',
    discoveryTitle: 'Featured & Active Stations',
    viewAllSites: 'All Sites',
    downloadTitle: 'Download DMRun Desktop Client',
    downloadDesc: 'Native DX12/Vulkan GPU rendering, full WebView2 TGUI parity, 3A spatial acoustics, and multi-window launch.',
    downloadWin: 'Windows Installer (.exe)',
    downloadLinuxRun: 'Linux Installer (.run)',
    downloadLinuxDeb: 'Debian / Ubuntu (.deb)',
    directConnectTitle: 'Direct Connect',
    directPlaceholder: 'Enter https://, http://, ws://, dmrun://, or byond:// address…',
    recentLabel: 'Recent:',
    filterAll: 'All',
    filterSaved: 'Saved',
    filterDirectory: 'Community',
    searchPlaceholder: 'Filter by name, address, codebase, or tag…',
    refresh: 'Refresh',
    addStation: 'Add Station',
    stationNamePh: 'Station name',
    stationAddrPh: 'https://server.example.org',
    stationDescPh: 'Short description (optional)',
    save: 'Save',
    cancel: 'Cancel',
    noStations: 'No stations match this filter. Try another mirror or enter a server address above.',
    dirLoading: 'Syncing community directory…',
    localTitle: 'Local Worlds & .dme Runner',
    localCardTitle: 'Local Worlds',
    localDesc: 'Browse and launch local .dme projects in one click, or connect to a local dev server.',
    localhostConnect: 'Connect 127.0.0.1:8380',
    runningLocal: 'Local world running',
    runningShort: 'Running',
    stopServer: 'Stop',
    folderPh: 'Directory containing .dme files…',
    upDir: 'Parent folder',
    scanDir: 'Scan',
    runDme: 'Run',
    lenientFlag: '--lenient',
    localWebHint: 'The browser launcher cannot spawn local processes directly. Run the CLI below or use the Desktop Client:',
    hostFleetTitle: 'Operator Console & Fleet',
    hostCardTitle: 'Operator Console',
    hostFleetDesc: 'Manage local or remote VPS DMRun Studio instances, deployments, and PR test merges.',
    fleetLocal: 'Local Workspace',
    fleetRemote: 'Remote VPS Studio',
    fleetCountLabel: '{n} instances',
    remoteUrlPh: 'https://studio.example.org',
    remoteTokenPh: 'Studio Bearer Token (optional)',
    openConsole: 'Open Full Console',
    noFleet: 'No active fleet instances yet. Refresh or open the full Operator Console.',
    studioTitle: 'Workshop',
    studioDesc: 'Manage local worlds, operator fleet console, and built-in sprite, palette, map, and developer tools in one native workspace.',
    workspacePh: 'Select or enter project workspace path…',
    engineReady: 'Engine & Studio Ready',
    engineMissing: 'Local Engine Not Installed',
    engineMissingHint: 'Connect a remote VPS Studio, or include the engine bundle in the desktop installer.',
    openTool: 'Launch',
    toolDmiTitle: 'DMI Sprite Atelier',
    toolDmiDesc: 'Edit icon states, directional frames, and animation delays with live preview.',
    toolGagsTitle: 'GAGS Palette Atelier',
    toolGagsDesc: 'Tune greyscale color layers and JSON palettes interactively.',
    toolDmmTitle: 'DMM Map Atelier',
    toolDmmDesc: 'Inspect map tiles, atom vars, and station layouts.',
    toolDevTitle: 'Developer Studio',
    toolDevDesc: 'Full DMRun Studio workspace with live logs and VS Code LSP/DAP integration.',
    vscodeExt: 'VS Code Extension',
    authTitle: 'Station Passport & Authentication',
    authTarget: 'Target station',
    authSsoTitle: 'Community One-Click SSO',
    authSsoBtn: 'Sign in with {label}',
    authSsoPortal: 'Open {label}',
    authSsoWaiting: 'Waiting for browser sign-in callback…',
    authSsoEmpty: 'No SSO advertised by this server. You can also configure custom SSO providers in Settings.',
    authSignedInAs: 'Active session saved for this station.',
    authOtherSignedIn: 'Active session saved for another station.',
    authSignOut: 'Sign Out',
    authSignOutAll: 'Sign Out All',
    authTabKey: 'Local Key',
    authTabEmail: 'Email',
    authTabToken: 'Passport / Token',
    authKeyDesc: 'Passwordless TOFU authentication using your local Ed25519 keypair.',
    authKeyFp: 'Key fingerprint',
    authKeyBtn: 'Sign in with Local Key',
    authPubkeyDisabled: 'This server does not have local key fingerprint sign-in enabled. Please use Email or BYOND One-Click Sign In instead.',
    authEmailPh: 'Email address',
    authPassPh: 'Password',
    authKeyNamePh: 'Game name / ckey',
    authCodePh: '6-digit verification code',
    authSendCode: 'Send code',
    authSignIn: 'Sign In',
    authRegister: 'Register',
    authReset: 'Reset Password',
    authTokenLabel: 'Paste Hub Passport (dmrp1...) or Session Token',
    authTokenPh: 'dmrp1... or session token',
    authApplyToken: 'Save & Authenticate',
    quickTitle: 'Quick Connect & Switch',
    quickPh: 'Search stations or paste any server URL and press Enter…',
    quickDirectAction: 'Connect directly: {addr}',
    quickEmpty: 'Type any server URL to launch a game window.',
    mirrorLabel: 'Hub Mirror',
    editMirrors: 'Manage mirrors',
    copied: 'Copied',
    studioLaunching: 'Launching Creator Studio…',
    studioOpened: 'Opened Creator Studio in a new tab.',
    studioModalTitle: 'Launch Creator Studio',
    studioModalSub: 'The browser cannot run local DM build/editing tools directly. Choose how to open "{tool}":',
    studioOptDesktopTitle: '1. Launch Local Desktop Client Studio',
    studioOptDesktopDesc: 'Wake your installed DMRun Desktop Client directly via dmrun://studio.',
    studioOptDesktopBtn: 'Open Desktop Client Studio',
    studioOptDesktopToast: 'Opening DMRun Desktop Client Studio via dmrun://studio…',
    studioOptRemoteTitle: '2. Connect Local / Remote DMRun Studio Server',
    studioOptRemoteDesc: 'Connect to a local dmrun studio instance (default http://127.0.0.1:8394) or remote VPS Studio.',
    studioOptRemoteUrlLabel: 'Studio Service URL',
    studioOptRemoteTokenLabel: 'Access Token (optional)',
    studioOptRemoteBtn: 'Probe & Open',
    studioOptRemoteProbing: 'Probing…',
    studioOptRemoteUnreachable: 'Could not reach {url}/api/v1/instances ({err}). Make sure dmrun studio is running and reachable.',
    studioOptDownloadTitle: '3. Need the Desktop Client?',
    studioOptDownloadDesc: 'DMRun Desktop bundles the native DM engine, Creator Studio ateliers, and DX12/Vulkan rendering.',
    studioOptDownloadBtn: 'Download DMRun Desktop Client (Engine & Studio)',
    updateBannerAvailable: 'Update available',
    updateBannerDownloading: 'Downloading update',
    updateBannerDownloadingDelta: 'Downloading delta',
    updateBannerVerifying: 'Verifying SHA-256 checksum…',
    updateBannerPatching: 'Verifying & applying binary patch…',
    updateBannerInstalling: 'Launching installer and restarting…',
    updateBannerReplacing: 'Swapping binary and restarting…',
    updateDeltaTag: 'Incremental',
    updateFullSizeLabel: 'full',
    updateNowBtn: 'Update Now',
    updateDetailsBtn: 'Details',
    updateDismissTip: 'Dismiss notice',
    changelogTitle: 'Changelog',
    changelogBtn: 'Changelog',
    changelogEmpty: 'No release notes available yet.',
    changelogPublishedAt: 'Published: ',
    changelogOpenSettings: 'Update Settings',
    historyTitle: 'Previous Versions',
    historySubtitle: 'The last 5 official releases are kept available in case you need to roll back.',
    historyLatestBadge: 'Latest',
    historyNotesToggle: 'Release notes',
    recommended: 'Recommended',
    detectedOsLabel: 'Detected OS: ',
    osWindows: 'Windows',
    osLinuxDeb: 'Debian / Ubuntu',
    osLinuxRpm: 'Fedora / RHEL',
    osLinux: 'Linux',
    downloadHighlightsTitle: 'Why DMRun Desktop Client',
    hlGpuTitle: 'Native DX12 / Vulkan Rendering',
    hlGpuDesc: 'Hardware-composited rendering with Radiance Cascades GI, free from browser memory limits.',
    hlTguiTitle: 'Full WebView2 / TGUI Parity',
    hlTguiDesc: 'Transparent hardware overlay for all TGUI windows, chat, and stat panels.',
    hlAudioTitle: '3A Spatial Acoustics',
    hlAudioDesc: 'Wall occlusion, vacuum attenuation, and directional soundscape powered by Rodio.',
    hlStudioTitle: 'Built-in Engine & Creator Studio',
    hlStudioDesc: 'Run local .dme worlds in one click and launch DMI / GAGS / DMM & Operator Studio in-app.',
    featuresStudioTitle: 'Built-in Creator Studio',
    featuresStudioDesc: 'DMRun Desktop bundles the DM engine and integrated DMI sprite, GAGS palette, DMM map, and developer ateliers directly inside the app.',
    featuresStudioLaunch: 'Launch Studio',
    featuresStudioRemote: 'Remote',
    featuresStudioConnectRemote: 'Connect Remote Studio',
    featuresDownloadCta: 'Download Desktop Client',
    featuresHostTitle: '1-Click Hosting & Federated Hub',
    featuresHostDesc: 'Generate declarative dmrun.toml with dmrun init, boot your world in one command, and auto-claim your listing across federated Hubs.',
    featuresHostBullet1: 'Interactive dmrun init wizard: auto-detects .dme and generates dmrun.toml',
    featuresHostBullet2: 'Multi-Hub federation & web_url declaration: players join via Browser or Desktop',
    featuresHostBullet3: 'Built-in Operator Console: manage instances, branches, and PR test merges in-app',
    featuresOpenOperator: 'Open Operator Console',
    copySnippet: 'Copy',
    embedBackStudio: '← Back to Workshop',
    embedBackHost: '← Back to Operator',
    embedReload: 'Reload workspace',
    embedOpenExternal: 'Open External',
    embedClose: 'Close',
    embedLoading: 'Loading Workshop…',
    embedOperatorTitle: 'Operator Console',
    accountPillLabel: 'Sign in / Account',
    byondOneClickTitle: 'BYOND One-Click Sign In',
    byondOneClickDesc: 'Play immediately with your original BYOND ckey, and optionally bind a DMRun account anytime.',
    byondOneClickBtn: 'BYOND One-Click Sign In',
    byondWaiting: 'Waiting for DreamSeeker to complete BYOND verification…',
    byondReopen: 'Reopen DreamSeeker',
    byondCopyAddr: 'Copy Address',
    byondCopied: 'Copied',
    byondFallbackHint: 'If only a blank blue BYOND window appears instead of DreamSeeker: open BYOND / DreamSeeker → press Ctrl+O (Open) → paste the address above, then copy the 8-character code shown in chat into the box below.',
    byondFallbackPh: '8-char fallback code (e.g. ABCD-EFGH)',
    byondFallbackBtn: 'Redeem Code',
    byondVerifiedBadge: 'BYOND Verified · {key}',
    hubDmrunBadge: 'DMRun Account · {key}',
    hubClaimByondBtn: 'Claim / Link BYOND Account',
    hubBindDmrunBtn: 'Bind DMRun Account',
    hubBindDmrunTitle: 'Bind a DMRun account for cross-device email sign-in',
    hubBindKeyPh: 'DMRun username (optional)',
    hubBindSubmit: 'Bind Account',
    hubBoundPill: 'Bound DMRun Account ({email})',
    hubBoundPillNoEmail: 'Bound DMRun Account',
    hubLogoutBtn: 'Sign Out DMRun Account',
    hubApplyToStation: 'Apply Passport to This Station',
    authEmailScopeHub: 'DMRun Global Account (dmrun.org)',
    authEmailScopeServer: 'Current Server Account',
    hubAuthSuccess: 'DMRun / BYOND authentication complete.',
    hubBindSuccess: 'DMRun account bound successfully.',
    hubCodeSent: 'Verification code sent. Check your inbox.',
    hubLoggedOut: 'Signed out of DMRun account.',
    hubByondExpired: 'BYOND sign-in session expired. Please try again.',
    hubAuthFailed: 'Authentication failed. Check your details and try again.',
    hostCkeyNoticeTitle: 'Server Host Notice: @dmrun ckey Namespace Rules',
    hostCkeyNoticeBody: 'Unlinked dmrun.org accounts join with the @dmrun suffix (e.g. alice@dmrun) to prevent collisions with BYOND ckeys, whereas BYOND One-Click verified accounts join with their original bare BYOND ckey (e.g. alice). When editing admins.txt, whitelists, or game server ckey configs, remember to include @dmrun for pure dmrun.org accounts!',
  },
  ja: {
    tabHome: 'ホーム',
    tabSites: 'ステーション',
    tabHost: 'ローカル・運営',
    tabStudio: '工房',
    webTabDirectory: 'コミュニティ一覧',
    webTabDownload: 'ダウンロード',
    webTabFeatures: 'デスクトップ機能',
    searchTip: 'クイック接続・検索 (Ctrl+K)',
    accountTip: 'ステーション認証・SSO',
    localeTip: '言語を切り替え',
    themeTip: 'テーマ',
    themeSystem: 'システム設定に従う',
    themeLight: 'ライト',
    themeDark: 'ダーク',
    themeTipDark: 'ダークテーマ',
    themeTipLight: 'ライトテーマ',
    themeTipSystem: 'システムテーマに従う',
    settingsTip: 'ゲーム設定',
    winMin: '最小化',
    winMax: '最大化',
    winRestore: '元に戻す',
    winClose: '閉じる',
    play: 'プレイ',
    playStation: 'ステーションへ入る',
    playBrowser: 'ブラウザで遊ぶ',
    playBrowserDisabled: 'このサーバーはデスクトップクライアント専用です',
    launchNative: 'デスクトップで起動',
    launchNativeTip: 'dmrun:// プロトコルで DMRun デスクトップクライアントを起動',
    featuredStation: '注目ステーション',
    selectedStation: '選択中のステーション',
    stationDossier: 'ステーション情報',
    stationLine: 'ステーション航路',
    communityDirectory: 'コミュニティ一覧',
    addStationCard: 'ステーションを追加',
    addStationModalTitle: 'ステーションを追加',
    dossierTitle: 'ステーション詳細情報',
    dossierAddress: 'サーバーアドレス',
    dossierStatus: 'ステータス',
    dossierCodebase: 'コードベース',
    dossierLanguage: '言語',
    dossierAuth: '認証方式',
    dossierLatency: '応答遅延',
    playersCountUnit: '名のプレイヤー',
    playerCountSingle: '名のプレイヤー',
    scrollPrev: '前へスクロール',
    scrollNext: '次へスクロール',
    heroPrevStation: '前のステーション',
    heroNextStation: '次のステーション',
    heroPauseRotate: '自動切替を一時停止',
    heroResumeRotate: '自動切替を再開',
    auth: '認証',
    signedIn: 'ログイン済み',
    probe: '接続確認',
    probing: '確認中…',
    connect: '接続',
    online: 'オンライン',
    offline: 'オフライン',
    unknownStatus: '未確認',
    players: 'プレイヤー',
    favoriteAdd: 'お気に入りに追加',
    favoriteRemove: 'お気に入りから削除',
    emptyHeroTitle: 'DM の世界を探索しよう',
    emptyHeroDesc: 'DMRun または BYOND サーバーのアドレスを直接入力するか、コミュニティ一覧から稼働中のステーションを見つけましょう。',
    goToSites: 'ステーション一覧を見る',
    discoveryTitle: '注目・稼働中のステーション',
    viewAllSites: 'すべて表示',
    downloadTitle: 'DMRun デスクトップクライアントをダウンロード',
    downloadDesc: 'ネイティブ DX12 / Vulkan GPU 描画、WebView2 完全 TGUI 互換、3A 空間音響、マルチウィンドウ起動に対応。',
    downloadWin: 'Windows インストーラー (.exe)',
    downloadLinuxRun: 'Linux インストーラー (.run)',
    downloadLinuxDeb: 'Debian / Ubuntu (.deb)',
    directConnectTitle: 'ダイレクト接続',
    directPlaceholder: 'https://、http://、ws://、dmrun://、または byond:// を入力…',
    recentLabel: '最近接続：',
    filterAll: 'すべて',
    filterSaved: 'お気に入り',
    filterDirectory: 'コミュニティ',
    searchPlaceholder: 'ステーション名、アドレス、コードベース、タグで検索…',
    refresh: '更新',
    addStation: 'ステーション追加',
    stationNamePh: 'ステーション名',
    stationAddrPh: 'https://server.example.org',
    stationDescPh: '簡単な説明（任意）',
    save: '保存',
    cancel: 'キャンセル',
    noStations: '条件に一致するステーションがありません。ミラーを切り替えるか、上の欄から直接接続してください。',
    dirLoading: 'コミュニティ一覧を同期中…',
    localTitle: 'ローカルワールド・.dme 実行',
    localCardTitle: 'ローカルワールド',
    localDesc: 'ローカルの .dme プロジェクトをワンクリックで起動、またはローカル開発サーバーへ接続します。',
    localhostConnect: 'ローカル 127.0.0.1:8380 へ接続',
    runningLocal: 'ローカルワールド実行中',
    runningShort: '実行中',
    stopServer: '停止',
    folderPh: '.dme を含むディレクトリパスを入力…',
    upDir: '親フォルダ',
    scanDir: 'スキャン',
    runDme: '起動',
    lenientFlag: '--lenient',
    localWebHint: 'ブラウザ版ランチャーからはローカルプロセスを直接起動できません。以下のコマンドを実行するか、デスクトップ版をご利用ください：',
    hostFleetTitle: 'オペレーターコンソール・フリート',
    hostCardTitle: 'オペレーターコンソール',
    hostFleetDesc: 'ローカルまたはリモート VPS の DMRun Studio インスタンス、デプロイ、PR テストマージを管理します。',
    fleetLocal: 'ローカルワークスペース',
    fleetRemote: 'リモート VPS Studio',
    fleetCountLabel: '{n} インスタンス',
    remoteUrlPh: 'https://studio.example.org',
    remoteTokenPh: 'Studio トークン（任意）',
    openConsole: 'フルコンソールを開く',
    noFleet: '稼働中のインスタンスはありません。更新するかオペレーターコンソールを開いて作成してください。',
    studioTitle: '工房',
    studioDesc: 'ローカルワールド、オペレーターコンソール、DMI / GAGS / DMM などの制作ツールをひとつのネイティブ工房で管理します。',
    workspacePh: 'プロジェクトのワークスペースパスを選択または入力…',
    engineReady: '内蔵エンジン・工房 準備完了',
    engineMissing: 'ローカルエンジン未検出',
    engineMissingHint: 'リモート VPS Studio に接続するか、デスクトップインストーラーでエンジンと工房を追加してください。',
    openTool: '開く',
    toolDmiTitle: 'DMI スプライト工房',
    toolDmiDesc: 'アイコン状態、方向別フレーム、アニメーション遅延をリアルタイムプレビューで編集します。',
    toolGagsTitle: 'GAGS パレット工房',
    toolGagsDesc: 'グレースケール着色レイヤーとパレット JSON を視覚的に調整します。',
    toolDmmTitle: 'DMM マップ工房',
    toolDmmDesc: 'マップタイル、アトム変数、ステーション区画レイアウトを確認・検査します。',
    toolDevTitle: '開発者ワークベンチ',
    toolDevDesc: 'ライブログと VS Code LSP/DAP 連携を備えた完全な DMRun Studio 環境。',
    vscodeExt: 'VS Code 拡張機能パス',
    authTitle: 'ステーションパスポート・認証',
    authTarget: '対象ステーション',
    authSsoTitle: 'コミュニティワンクリック SSO',
    authSsoBtn: '{label} でログイン',
    authSsoPortal: '{label} を開く',
    authSsoWaiting: 'ブラウザでの認証コールバックを待機中…',
    authSsoEmpty: 'このサーバーは SSO を公開していません。設定からカスタム SSO プロバイダーを追加できます。',
    authSignedInAs: 'このステーションのログインセッションが保存されています。',
    authOtherSignedIn: '他のステーションのログインセッションが保存されています。',
    authSignOut: 'ログアウト',
    authSignOutAll: 'すべてログアウト',
    authTabKey: 'ローカル鍵',
    authTabEmail: 'メール',
    authTabToken: 'パスポート / トークン',
    authKeyDesc: 'ローカルの Ed25519 鍵ペアでパスワード不要の TOFU 認証を行います。',
    authKeyFp: 'ローカル鍵フィンガープリント',
    authKeyBtn: 'ローカル鍵でログイン',
    authPubkeyDisabled: 'このサーバーではローカル鍵フィンガープリントログインが無効です。メールまたは BYOND ワンクリックログインをご利用ください。',
    authEmailPh: 'メールアドレス',
    authPassPh: 'パスワード',
    authKeyNamePh: 'ゲーム名 / ckey',
    authCodePh: '6桁の確認コード',
    authSendCode: 'コード送信',
    authSignIn: 'ログイン',
    authRegister: '新規登録',
    authReset: 'パスワード再設定',
    authTokenLabel: 'Hub パスポート (dmrp1...) またはセッショントークンを貼り付け',
    authTokenPh: 'dmrp1... またはセッショントークン',
    authApplyToken: '保存して認証',
    quickTitle: 'クイック接続・切り替え',
    quickPh: 'ステーションを検索、またはサーバーURLを貼り付けて Enter…',
    quickDirectAction: '直接接続：{addr}',
    quickEmpty: '任意のサーバーURLを入力するとそのままゲームウィンドウを起動できます。',
    mirrorLabel: 'ディレクトリミラー',
    editMirrors: 'ミラー管理',
    copied: 'コピーしました',
    studioLaunching: 'クリエイター工房を起動中…',
    studioOpened: 'クリエイター工房を新しいタブで開きました。',
    studioModalTitle: 'クリエイター工房を起動',
    studioModalSub: 'ブラウザではローカルのビルド・編集ツールを直接実行できません。「{tool}」の起動方法を選択してください：',
    studioOptDesktopTitle: '1. デスクトップクライアント内蔵工房を起動',
    studioOptDesktopDesc: 'dmrun://studio プロトコルでインストール済みの DMRun デスクトップ工房を起動します。',
    studioOptDesktopBtn: 'デスクトップ工房を起動',
    studioOptDesktopToast: 'dmrun://studio でデスクトップ工房を起動しています…',
    studioOptRemoteTitle: '2. ローカル / リモート DMRun Studio に接続',
    studioOptRemoteDesc: 'ローカルの dmrun studio（既定 http://127.0.0.1:8394）またはリモート VPS Studio に接続します。',
    studioOptRemoteUrlLabel: 'Studio サービス URL',
    studioOptRemoteTokenLabel: 'アクセストークン（任意）',
    studioOptRemoteBtn: '確認して開く',
    studioOptRemoteProbing: '確認中…',
    studioOptRemoteUnreachable: '{url}/api/v1/instances に接続できません（{err}）。サービスが起動しているか確認してください。',
    studioOptDownloadTitle: '3. デスクトップクライアントをお持ちでないですか？',
    studioOptDownloadDesc: 'DMRun デスクトップ版には DM エンジン、制作工房、DX12/Vulkan GPU 描画がすべて内蔵されています。',
    studioOptDownloadBtn: 'DMRun デスクトップクライアントをダウンロード',
    updateBannerAvailable: '新しいバージョンがあります',
    updateBannerDownloading: 'アップデートをダウンロード中',
    updateBannerDownloadingDelta: '差分パッチをダウンロード中',
    updateBannerVerifying: 'SHA-256 署名を検証中…',
    updateBannerPatching: '差分パッチを検証して適用中…',
    updateBannerInstalling: 'インストーラーを起動して再起動します…',
    updateBannerReplacing: 'バイナリを差し替えて再起動します…',
    updateDeltaTag: '差分更新',
    updateFullSizeLabel: '通常',
    updateNowBtn: '今すぐ更新',
    updateDetailsBtn: '詳細',
    updateDismissTip: '通知を閉じる',
    changelogTitle: '更新履歴',
    changelogBtn: '更新履歴',
    changelogEmpty: 'リリースノートはまだありません。',
    changelogPublishedAt: '公開日：',
    changelogOpenSettings: 'アップデート設定',
    historyTitle: '過去のバージョン',
    historySubtitle: '新しいバージョンで問題が発生した場合に備え、直近 5 件の正式版を保持しています。',
    historyLatestBadge: '最新',
    historyNotesToggle: '更新履歴を見る',
    recommended: 'おすすめ',
    detectedOsLabel: '検出された OS：',
    osWindows: 'Windows',
    osLinuxDeb: 'Debian / Ubuntu',
    osLinuxRpm: 'Fedora / RHEL',
    osLinux: 'Linux',
    downloadHighlightsTitle: 'デスクトップクライアントの特長',
    hlGpuTitle: 'ネイティブ DX12 / Vulkan 描画',
    hlGpuDesc: 'Radiance Cascades グローバルイルミネーションと高フレームレート描画でブラウザの制限から解放。',
    hlTguiTitle: 'WebView2 / TGUI 完全互換',
    hlTguiDesc: '透明ハードウェアオーバーレイにより TGUI、チャット、ステータスウィンドウをシームレスに表示。',
    hlAudioTitle: '3A 空間音響と真空減衰',
    hlAudioDesc: '壁遮蔽、距離減衰、残響に対応した独立オーディオパイプラインで没入感を向上。',
    hlStudioTitle: '内蔵エンジン・クリエイター工房',
    hlStudioDesc: 'ローカル .dme ワールドの起動から DMI / GAGS / DMM・運営管理までアプリ内で完結。',
    featuresStudioTitle: '内蔵クリエイター工房 (DMRun Studio)',
    featuresStudioDesc: 'DMRun デスクトップ版をインストールすると、DM コンパイラと DMI / GAGS / DMM 制作ツールをアプリ内で直接利用できます。',
    featuresStudioLaunch: 'デスクトップ工房を起動',
    featuresStudioRemote: 'リモート接続',
    featuresStudioConnectRemote: 'リモート Studio に接続',
    featuresDownloadCta: 'デスクトップ版を入手',
    featuresHostTitle: 'ワンクリック開服・連邦ディレクトリ',
    featuresHostDesc: 'dmrun init で宣言的な dmrun.toml を生成し、1コマンドで起動して連邦ディレクトリに自動登録できます。',
    featuresHostBullet1: '対話型 dmrun init ウィザード：.dme を自動検出し dmrun.toml を生成',
    featuresHostBullet2: 'マルチ Hub 連邦ハートビートと web_url 宣言：ブラウザ・デスクトップ両方から参加可能',
    featuresHostBullet3: '内蔵オペレーターコンソール：デプロイ、ブランチ、PR テストマージをアプリ内で管理',
    featuresOpenOperator: 'オペレーターコンソールを開く',
    copySnippet: 'コピー',
    embedBackStudio: '← 工房へ戻る',
    embedBackHost: '← 運営台へ戻る',
    embedReload: 'ワークスペースを再読み込み',
    embedOpenExternal: '外部で開く',
    embedClose: '閉じる',
    embedLoading: '工房ワークスペースを読み込み中…',
    embedOperatorTitle: 'オペレーターコンソール',
    accountPillLabel: 'ログイン / アカウント',
    byondOneClickTitle: 'BYOND ワンクリックログイン',
    byondOneClickDesc: '元の BYOND ckey のまますぐにプレイでき、いつでも DMRun アカウントを連携できます。',
    byondOneClickBtn: 'BYOND ワンクリックログイン',
    byondWaiting: 'DreamSeeker での BYOND 認証を待機しています…',
    byondReopen: 'DreamSeeker を再度開く',
    byondCopyAddr: 'アドレスをコピー',
    byondCopied: 'コピー済み',
    byondFallbackHint: 'DreamSeeker が開かず青い空白の BYOND ウィンドウだけが表示される場合：BYOND / DreamSeeker を開く → Ctrl+O（Open）を押す → 上のアドレスを貼り付けて接続し、チャット欄に表示される 8 文字のコードを下に貼り付けてログインを完了してください。',
    byondFallbackPh: '8 桁の予備ログインコード (例: ABCD-EFGH)',
    byondFallbackBtn: 'コードを引き換える',
    byondVerifiedBadge: 'BYOND 認証済み · {key}',
    hubDmrunBadge: 'DMRun アカウント · {key}',
    hubClaimByondBtn: 'BYOND アカウントを連携 / 引き継ぐ',
    hubBindDmrunBtn: 'DMRun アカウントを連携',
    hubBindDmrunTitle: 'DMRun アカウントを連携（他端末でのメールログイン対応）',
    hubBindKeyPh: 'DMRun ユーザー名（任意）',
    hubBindSubmit: '連携を確定',
    hubBoundPill: 'DMRun アカウント連携済み ({email})',
    hubBoundPillNoEmail: 'DMRun アカウント連携済み',
    hubLogoutBtn: 'DMRun アカウントからログアウト',
    hubApplyToStation: 'パスポートでこのステーションにログイン',
    authEmailScopeHub: 'DMRun グローバルアカウント (dmrun.org)',
    authEmailScopeServer: '現在のサーバーアカウント',
    hubAuthSuccess: 'DMRun / BYOND 認証が完了しました。',
    hubBindSuccess: 'DMRun アカウントを連携しました。',
    hubCodeSent: '確認コードを送信しました。メールをご確認ください。',
    hubLoggedOut: 'DMRun アカウントからログアウトしました。',
    hubByondExpired: 'BYOND 認証セッションの期限が切れました。再試行してください。',
    hubAuthFailed: '認証に失敗しました。入力内容を確認して再試行してください。',
    hostCkeyNoticeTitle: 'サーバー運営者向け注意：@dmrun ckey 名前空間ルール',
    hostCkeyNoticeBody: 'BYOND 未連携の dmrun.org アカウントは、BYOND ckey との衝突を防ぐため @dmrun 付き（例: alice@dmrun）で参加します。一方、BYOND ワンクリック認証済みアカウントは元の BYOND ckey（例: alice）で参加します。admins.txt、ホワイトリスト、サーバーの ckey 設定では、純 dmrun.org アカウントに必ず @dmrun を付けてください！',
  },
  ko: {
    tabHome: '홈',
    tabSites: '스테이션',
    tabHost: '로컬 및 호스트',
    tabStudio: '공방',
    webTabDirectory: '커뮤니티 목록',
    webTabDownload: '다운로드',
    webTabFeatures: '데스크톱 기능',
    searchTip: '빠른 연결 및 검색 (Ctrl+K)',
    accountTip: '스테이션 계정 및 SSO 인증',
    localeTip: '언어 변경',
    themeTip: '테마',
    themeSystem: '시스템 설정 따름',
    themeLight: '라이트',
    themeDark: '다크',
    themeTipDark: '다크 테마',
    themeTipLight: '라이트 테마',
    themeTipSystem: '시스템 테마 따름',
    settingsTip: '게임 설정',
    winMin: '최소화',
    winMax: '최대화',
    winRestore: '이전 크기로 복원',
    winClose: '닫기',
    play: '플레이',
    playStation: '스테이션 접속',
    playBrowser: '브라우저로 플레이',
    playBrowserDisabled: '이 서버는 데스크톱 클라이언트 전용입니다',
    launchNative: '데스크톱 실행',
    launchNativeTip: 'dmrun:// 프로토콜로 DMRun 데스크톱 클라이언트 실행',
    featuredStation: '추천 스테이션',
    selectedStation: '선택된 스테이션',
    stationDossier: '스테이션 정보',
    stationLine: '스테이션 노선',
    communityDirectory: '커뮤니티 목록',
    addStationCard: '스테이션 추가',
    addStationModalTitle: '스테이션 추가',
    dossierTitle: '스테이션 상세 정보',
    dossierAddress: '서버 주소',
    dossierStatus: '상태',
    dossierCodebase: '코드베이스',
    dossierLanguage: '언어',
    dossierAuth: '인증',
    dossierLatency: '지연 시간',
    playersCountUnit: '명 플레이어',
    playerCountSingle: '명 플레이어',
    scrollPrev: '이전으로 스크롤',
    scrollNext: '다음으로 스크롤',
    heroPrevStation: '이전 스테이션',
    heroNextStation: '다음 스테이션',
    heroPauseRotate: '자동 전환 일시정지',
    heroResumeRotate: '자동 전환 재개',
    auth: '인증',
    signedIn: '로그인됨',
    probe: '상태 확인',
    probing: '확인 중…',
    connect: '연결',
    online: '온라인',
    offline: '오프라인',
    unknownStatus: '미확인',
    players: '플레이어',
    favoriteAdd: '즐겨찾기 추가',
    favoriteRemove: '즐겨찾기 해제',
    emptyHeroTitle: 'DM 세계 탐험하기',
    emptyHeroDesc: 'DMRun 또는 BYOND 서버 주소를 직접 입력해 접속하거나 커뮤니티 디렉터리에서 활성 스테이션을 찾아보세요.',
    goToSites: '스테이션 목록 보기',
    discoveryTitle: '추천 및 활성 스테이션',
    viewAllSites: '전체 보기',
    downloadTitle: 'DMRun 데스크톱 클라이언트 다운로드',
    downloadDesc: '네이티브 DX12 / Vulkan GPU 렌더링, 완벽한 WebView2 TGUI 호환, 3A 공간 음향 및 다중 창 실행을 지원합니다.',
    downloadWin: 'Windows 설치 프로그램 (.exe)',
    downloadLinuxRun: 'Linux 설치 프로그램 (.run)',
    downloadLinuxDeb: 'Debian / Ubuntu (.deb)',
    directConnectTitle: '직접 연결',
    directPlaceholder: 'https://, http://, ws://, dmrun:// 또는 byond:// 주소 입력…',
    recentLabel: '최근 접속:',
    filterAll: '전체',
    filterSaved: '즐겨찾기',
    filterDirectory: '커뮤니티',
    searchPlaceholder: '스테이션 이름, 주소, 코드베이스, 태그 검색…',
    refresh: '새로고침',
    addStation: '스테이션 추가',
    stationNamePh: '스테이션 이름',
    stationAddrPh: 'https://server.example.org',
    stationDescPh: '간단한 설명 (선택 사항)',
    save: '저장',
    cancel: '취소',
    noStations: '일치하는 스테이션이 없습니다. 다른 미러로 전환하거나 위에서 주소를 직접 입력하세요.',
    dirLoading: '커뮤니티 목록 동기화 중…',
    localTitle: '로컬 월드 및 .dme 실행',
    localCardTitle: '로컬 월드',
    localDesc: '로컬 .dme 프로젝트를 한 번에 실행하거나 로컬 테스트 서버에 빠르게 연결합니다.',
    localhostConnect: '로컬 127.0.0.1:8380 연결',
    runningLocal: '로컬 월드 실행 중',
    runningShort: '실행 중',
    stopServer: '중지',
    folderPh: '.dme 파일이 있는 디렉터리 경로 입력…',
    upDir: '상위 폴더',
    scanDir: '스캔',
    runDme: '실행',
    lenientFlag: '--lenient',
    localWebHint: '웹 런처는 로컬 프로세스를 직접 실행할 수 없습니다. 아래 명령을 실행하거나 데스크톱 클라이언트를 사용하세요:',
    hostFleetTitle: '운영자 콘솔 및 플릿',
    hostCardTitle: '운영자 콘솔',
    hostFleetDesc: '로컬 또는 원격 VPS의 DMRun Studio 인스턴스, 배포 브랜치 및 PR 테스트 병합을 관리합니다.',
    fleetLocal: '로컬 워크스페이스',
    fleetRemote: '원격 VPS Studio',
    fleetCountLabel: '{n}개 인스턴스',
    remoteUrlPh: 'https://studio.example.org',
    remoteTokenPh: 'Studio 토큰 (선택 사항)',
    openConsole: '전체 콘솔 열기',
    noFleet: '실행 중인 인스턴스가 없습니다. 새로고침하거나 전체 운영자 콘솔을 열어 생성하세요.',
    studioTitle: '공방',
    studioDesc: '로컬 월드, 운영자 콘솔과 스프라이트·팔레트·맵·개발자 도구를 하나의 네이티브 공방에서 관리하세요.',
    workspacePh: '프로젝트 워크스페이스 경로 선택 또는 입력…',
    engineReady: '내장 엔진 및 공방 준비됨',
    engineMissing: '로컬 엔진 미감지',
    engineMissingHint: '원격 VPS Studio에 연결하거나 데스크톱 설치 관리자에서 엔진과 공방 구성 요소를 선택하세요.',
    openTool: '열기',
    toolDmiTitle: 'DMI 스프라이트 공방',
    toolDmiDesc: '아이콘 상태, 방향 프레임 및 애니메이션 지연을 실시간 미리보기로 편집합니다.',
    toolGagsTitle: 'GAGS 팔레트 공방',
    toolGagsDesc: '그레이스케일 색상 레이어와 JSON 팔레트를 시각적으로 조정합니다.',
    toolDmmTitle: 'DMM 맵 공방',
    toolDmmDesc: '맵 타일, 아톰 속성 및 스테이션 구역 배치를 검사합니다.',
    toolDevTitle: '개발자 워크벤치',
    toolDevDesc: '실시간 로그와 VS Code LSP/DAP 통합을 갖춘 완전한 DMRun Studio 환경.',
    vscodeExt: 'VS Code 확장 경로',
    authTitle: '스테이션 패스포트 및 인증',
    authTarget: '대상 스테이션',
    authSsoTitle: '커뮤니티 원클릭 SSO',
    authSsoBtn: '{label}(으)로 로그인',
    authSsoPortal: '{label} 열기',
    authSsoWaiting: '브라우저 인증 콜백 대기 중…',
    authSsoEmpty: '이 서버는 SSO를 제공하지 않습니다. 설정에서 사용자 지정 SSO 공급자를 추가할 수 있습니다.',
    authSignedInAs: '이 스테이션의 로그인 세션이 저장되어 있습니다.',
    authOtherSignedIn: '다른 스테이션의 로그인 세션이 저장되어 있습니다.',
    authSignOut: '로그아웃',
    authSignOutAll: '모두 로그아웃',
    authTabKey: '로컬 키',
    authTabEmail: '이메일',
    authTabToken: '패스포트 / 토큰',
    authKeyDesc: '로컬 Ed25519 키 쌍으로 비밀번호 없는 TOFU 인증을 수행합니다.',
    authKeyFp: '로컬 키 지문',
    authKeyBtn: '로컬 키로 로그인',
    authPubkeyDisabled: '이 서버에서는 로컬 키 지문 로그인이 비활성화되어 있습니다. 이메일 또는 BYOND 원클릭 로그인을 이용해 주세요.',
    authEmailPh: '이메일 주소',
    authPassPh: '비밀번호',
    authKeyNamePh: '게임 이름 / ckey',
    authCodePh: '6자리 인증 코드',
    authSendCode: '코드 전송',
    authSignIn: '로그인',
    authRegister: '회원가입',
    authReset: '비밀번호 재설정',
    authTokenLabel: 'Hub 패스포트 (dmrp1...) 또는 세션 토큰 붙여넣기',
    authTokenPh: 'dmrp1... 또는 세션 토큰',
    authApplyToken: '저장 및 인증',
    quickTitle: '빠른 연결 및 전환',
    quickPh: '스테이션 검색 또는 서버 URL을 붙여넣고 Enter…',
    quickDirectAction: '직접 연결: {addr}',
    quickEmpty: '서버 URL을 입력하면 즉시 게임 창을 실행합니다.',
    mirrorLabel: '디렉터리 미러',
    editMirrors: '미러 관리',
    copied: '복사됨',
    studioLaunching: '크리에이터 공방 시작 중…',
    studioOpened: '새 탭에서 크리에이터 공방을 열었습니다.',
    studioModalTitle: '크리에이터 공방 열기',
    studioModalSub: '브라우저에서는 로컬 빌드/편집 도구를 직접 실행할 수 없습니다. "{tool}"을(를) 여는 방법을 선택하세요:',
    studioOptDesktopTitle: '1. 로컬 데스크톱 클라이언트 공방 실행',
    studioOptDesktopDesc: 'dmrun://studio 프로토콜로 설치된 DMRun 데스크톱 내장 공방을 바로 실행합니다.',
    studioOptDesktopBtn: '데스크톱 공방 열기',
    studioOptDesktopToast: 'dmrun://studio로 데스크톱 공방을 여는 중…',
    studioOptRemoteTitle: '2. 로컬 / 원격 DMRun Studio 서버 연결',
    studioOptRemoteDesc: '로컬 dmrun studio(기본 http://127.0.0.1:8394) 또는 원격 VPS Studio에 연결합니다.',
    studioOptRemoteUrlLabel: 'Studio 서비스 URL',
    studioOptRemoteTokenLabel: '액세스 토큰 (선택 사항)',
    studioOptRemoteBtn: '확인 후 열기',
    studioOptRemoteProbing: '확인 중…',
    studioOptRemoteUnreachable: '{url}/api/v1/instances에 연결할 수 없습니다 ({err}). 서비스 실행 여부를 확인하세요.',
    studioOptDownloadTitle: '3. 데스크톱 클라이언트가 아직 없으신가요?',
    studioOptDownloadDesc: 'DMRun 데스크톱에는 네이티브 DM 엔진, 제작 공방, DX12/Vulkan 렌더링이 모두 포함됩니다.',
    studioOptDownloadBtn: 'DMRun 데스크톱 클라이언트 다운로드',
    updateBannerAvailable: '새 업데이트 사용 가능',
    updateBannerDownloading: '업데이트 다운로드 중',
    updateBannerDownloadingDelta: '증분 패치 다운로드 중',
    updateBannerVerifying: 'SHA-256 서명 확인 중…',
    updateBannerPatching: '증분 패치 검증 및 적용 중…',
    updateBannerInstalling: '설치 프로그램을 실행하고 재시작하는 중…',
    updateBannerReplacing: '실행 파일 교체 및 재시작 중…',
    updateDeltaTag: '증분 업데이트',
    updateFullSizeLabel: '전체',
    updateNowBtn: '지금 업데이트',
    updateDetailsBtn: '자세히',
    updateDismissTip: '알림 닫기',
    changelogTitle: '업데이트 내역',
    changelogBtn: '업데이트 내역',
    changelogEmpty: '아직 릴리스 노트가 없습니다.',
    changelogPublishedAt: '배포일: ',
    changelogOpenSettings: '업데이트 설정',
    historyTitle: '이전 버전 다운로드',
    historySubtitle: '새 버전에 호환성 문제가 있을 경우 롤백할 수 있도록 최근 5개의 정식 버전을 보관합니다.',
    historyLatestBadge: '최신',
    historyNotesToggle: '업데이트 내역 보기',
    recommended: '추천',
    detectedOsLabel: '감지된 OS: ',
    osWindows: 'Windows',
    osLinuxDeb: 'Debian / Ubuntu',
    osLinuxRpm: 'Fedora / RHEL',
    osLinux: 'Linux',
    downloadHighlightsTitle: '데스크톱 클라이언트 핵심 기능',
    hlGpuTitle: '네이티브 DX12 / Vulkan 렌더링',
    hlGpuDesc: 'Radiance Cascades 전역 조명과 고속 하드웨어 합성으로 브라우저 제약을 뛰어넘습니다.',
    hlTguiTitle: '완벽한 WebView2 / TGUI 호환',
    hlTguiDesc: '투명 하드웨어 오버레이로 모든 TGUI 창, 채팅, 상태 패널을 그대로 제공합니다.',
    hlAudioTitle: '3A 공간 음향 및 진공 감쇠',
    hlAudioDesc: '벽 차폐, 거리 감쇠 및 잔향을 지원하는 독립 오디오 파이프라인으로 몰입감을 높입니다.',
    hlStudioTitle: '내장 엔진 및 크리에이터 공방',
    hlStudioDesc: '로컬 .dme 실행부터 DMI / GAGS / DMM 및 운영자 콘솔까지 앱 내에서 바로 사용합니다.',
    featuresStudioTitle: '내장 크리에이터 공방 (DMRun Studio)',
    featuresStudioDesc: 'DMRun 데스크톱 클라이언트를 설치하면 DM 컴파일러와 DMI / GAGS / DMM 제작 도구를 앱 안에서 바로 사용할 수 있습니다.',
    featuresStudioLaunch: '데스크톱 공방 열기',
    featuresStudioRemote: '원격 연결',
    featuresStudioConnectRemote: '원격 Studio 연결',
    featuresDownloadCta: '데스크톱 클라이언트 다운로드',
    featuresHostTitle: '원클릭 호스팅 및 연합 로비',
    featuresHostDesc: 'dmrun init으로 선언형 dmrun.toml을 생성하고 한 줄 명령으로 서버를 시작해 연합 디렉터리에 자동 등록하세요.',
    featuresHostBullet1: '대화형 dmrun init 마법사: .dme 자동 감지 및 dmrun.toml 생성',
    featuresHostBullet2: '멀티 Hub 연합 하트비트 및 web_url 선언: 웹·데스크톱 원클릭 접속 지원',
    featuresHostBullet3: '내장 운영자 콘솔: 앱 내에서 인스턴스 배포, 브랜치 및 PR 테스트 병합 관리',
    featuresOpenOperator: '운영자 콘솔 열기',
    copySnippet: '복사',
    embedBackStudio: '← 공방으로 돌아가기',
    embedBackHost: '← 운영 콘솔로 돌아가기',
    embedReload: '워크스페이스 새로고침',
    embedOpenExternal: '외부에서 열기',
    embedClose: '닫기',
    embedLoading: '공방 워크스페이스 불러오는 중…',
    embedOperatorTitle: '운영자 콘솔',
    accountPillLabel: '로그인 / 계정',
    byondOneClickTitle: 'BYOND 원클릭 로그인',
    byondOneClickDesc: '기존 BYOND ckey 를 그대로 유지하며 바로 플레이하고, 언제든 DMRun 계정을 연결할 수 있습니다.',
    byondOneClickBtn: 'BYOND 원클릭 로그인',
    byondWaiting: 'DreamSeeker 에서 BYOND 인증 완료를 기다리는 중…',
    byondReopen: 'DreamSeeker 다시 열기',
    byondCopyAddr: '주소 복사',
    byondCopied: '복사됨',
    byondFallbackHint: 'DreamSeeker 대신 빈 파란색 BYOND 창만 뜨는 경우: BYOND / DreamSeeker 열기 → Ctrl+O (Open) 누르기 → 위 주소를 붙여넣어 접속한 뒤, 채팅창에 표시된 8자리 코드를 아래에 붙여넣어 로그인을 완료하세요.',
    byondFallbackPh: '8자리 예비 로그인 코드 (예: ABCD-EFGH)',
    byondFallbackBtn: '코드 사용',
    byondVerifiedBadge: 'BYOND 인증됨 · {key}',
    hubDmrunBadge: 'DMRun 계정 · {key}',
    hubClaimByondBtn: 'BYOND 계정 연결 / 소유권 확인',
    hubBindDmrunBtn: 'DMRun 계정 연결',
    hubBindDmrunTitle: 'DMRun 계정 연결 (다른 기기에서 이메일 로그인 지원)',
    hubBindKeyPh: 'DMRun 사용자 이름 (선택 사항)',
    hubBindSubmit: '연결 확인',
    hubBoundPill: 'DMRun 계정 연결됨 ({email})',
    hubBoundPillNoEmail: 'DMRun 계정 연결됨',
    hubLogoutBtn: 'DMRun 계정 로그아웃',
    hubApplyToStation: '현재 패스포트로 이 스테이션 로그인',
    authEmailScopeHub: 'DMRun 통합 계정 (dmrun.org)',
    authEmailScopeServer: '현재 서버 계정',
    hubAuthSuccess: 'DMRun / BYOND 인증이 완료되었습니다.',
    hubBindSuccess: 'DMRun 계정이 연결되었습니다.',
    hubCodeSent: '인증 코드를 전송했습니다. 이메일을 확인하세요.',
    hubLoggedOut: 'DMRun 계정에서 로그아웃했습니다.',
    hubByondExpired: 'BYOND 로그인 세션이 만료되었습니다. 다시 시도하세요.',
    hubAuthFailed: '인증에 실패했습니다. 입력 내용을 확인하고 다시 시도하세요.',
    hostCkeyNoticeTitle: '서버 운영자 안내: @dmrun ckey 네임스페이스 규칙',
    hostCkeyNoticeBody: 'BYOND 에 연결되지 않은 순수 dmrun.org 계정은 BYOND ckey 충돌을 방지하기 위해 @dmrun 접미사(예: alice@dmrun)로 접속하며, BYOND 원클릭 인증 계정은 원래의 순수 BYOND ckey(예: alice)로 접속합니다. admins.txt, 화이트리스트 또는 서버 ckey 설정 시 순수 dmrun.org 계정에는 반드시 @dmrun 을 포함하세요!',
  },
  ru: {
    tabHome: 'Главная',
    tabSites: 'Станции',
    tabHost: 'Сервер',
    tabStudio: 'Мастерская',
    webTabDirectory: 'Каталог',
    webTabDownload: 'Скачать',
    webTabFeatures: 'Возможности',
    searchTip: 'Быстрое подключение и поиск (Ctrl+K)',
    accountTip: 'Паспорт станции и SSO',
    localeTip: 'Сменить язык',
    themeTip: 'Тема оформления',
    themeSystem: 'Как в системе',
    themeLight: 'Светлая',
    themeDark: 'Тёмная',
    themeTipDark: 'Тёмная тема',
    themeTipLight: 'Светлая тема',
    themeTipSystem: 'Системная тема',
    settingsTip: 'Настройки игры',
    winMin: 'Свернуть',
    winMax: 'Развернуть',
    winRestore: 'Восстановить',
    winClose: 'Закрыть',
    play: 'Играть',
    playStation: 'Войти на станцию',
    playBrowser: 'Играть в браузере',
    playBrowserDisabled: 'Этот сервер доступен только через десктоп-клиент',
    launchNative: 'Запуск в клиенте',
    launchNativeTip: 'Открыть через протокол dmrun:// в десктоп-клиенте DMRun',
    featuredStation: 'Рекомендуемая станция',
    selectedStation: 'Выбранная станция',
    stationDossier: 'Досье станции',
    stationLine: 'Линия станций',
    communityDirectory: 'Каталог сообщества',
    addStationCard: 'Добавить станцию',
    addStationModalTitle: 'Добавить станцию',
    dossierTitle: 'Досье станции',
    dossierAddress: 'Адрес сервера',
    dossierStatus: 'Статус',
    dossierCodebase: 'Кодовая база',
    dossierLanguage: 'Язык',
    dossierAuth: 'Авторизация',
    dossierLatency: 'Задержка',
    playersCountUnit: 'игроков',
    playerCountSingle: 'игрок',
    scrollPrev: 'Прокрутить назад',
    scrollNext: 'Прокрутить вперёд',
    heroPrevStation: 'Предыдущая станция',
    heroNextStation: 'Следующая станция',
    heroPauseRotate: 'Приостановить смену',
    heroResumeRotate: 'Возобновить смену',
    auth: 'Вход',
    signedIn: 'Вы вошли',
    probe: 'Проверить',
    probing: 'Проверка…',
    connect: 'Подключиться',
    online: 'В сети',
    offline: 'Не в сети',
    unknownStatus: 'Не проверено',
    players: 'Игроки',
    favoriteAdd: 'В избранное',
    favoriteRemove: 'Убрать из избранного',
    emptyHeroTitle: 'Исследуйте миры DM',
    emptyHeroDesc: 'Подключайтесь напрямую к любому серверу DMRun или BYOND либо выберите активную станцию из каталога сообщества.',
    goToSites: 'Открыть каталог',
    discoveryTitle: 'Рекомендуемые и активные станции',
    viewAllSites: 'Все станции',
    downloadTitle: 'Скачать десктоп-клиент DMRun',
    downloadDesc: 'Нативный рендер DX12 / Vulkan, полная совместимость WebView2 TGUI, 3A-пространственный звук и многооконный режим.',
    downloadWin: 'Установщик Windows (.exe)',
    downloadLinuxRun: 'Установщик Linux (.run)',
    downloadLinuxDeb: 'Debian / Ubuntu (.deb)',
    directConnectTitle: 'Прямое подключение',
    directPlaceholder: 'Введите адрес https://, http://, ws://, dmrun:// или byond://…',
    recentLabel: 'Недавние:',
    filterAll: 'Все',
    filterSaved: 'Избранные',
    filterDirectory: 'Сообщество',
    searchPlaceholder: 'Поиск по названию, адресу, базе кода или тегам…',
    refresh: 'Обновить',
    addStation: 'Добавить станцию',
    stationNamePh: 'Название станции',
    stationAddrPh: 'https://server.example.org',
    stationDescPh: 'Краткое описание (необязательно)',
    save: 'Сохранить',
    cancel: 'Отмена',
    noStations: 'Подходящие станции не найдены. Попробуйте другое зеркало или введите адрес сервера выше.',
    dirLoading: 'Синхронизация каталога сообщества…',
    localTitle: 'Локальные миры и запуск .dme',
    localCardTitle: 'Локальные миры',
    localDesc: 'Запускайте локальные проекты .dme в один клик или подключайтесь к локальному тестовому серверу.',
    localhostConnect: 'Подключиться к 127.0.0.1:8380',
    runningLocal: 'Локальный мир запущен',
    runningShort: 'Работает',
    stopServer: 'Остановить',
    folderPh: 'Путь к каталогу с файлами .dme…',
    upDir: 'На уровень вверх',
    scanDir: 'Сканировать',
    runDme: 'Запустить',
    lenientFlag: '--lenient',
    localWebHint: 'Веб-лаунчер не может напрямую запускать локальные процессы. Выполните команду ниже или используйте десктоп-клиент:',
    hostFleetTitle: 'Консоль оператора и флот',
    hostCardTitle: 'Консоль оператора',
    hostFleetDesc: 'Управляйте локальными и удалёнными VPS-инстансами DMRun Studio, ветками и тест-мержами PR.',
    fleetLocal: 'Локальная рабочая область',
    fleetRemote: 'Удалённый VPS Studio',
    fleetCountLabel: '{n} инстансов',
    remoteUrlPh: 'https://studio.example.org',
    remoteTokenPh: 'Токен Studio (необязательно)',
    openConsole: 'Открыть полную консоль',
    noFleet: 'Нет активных инстансов. Обновите список или откройте консоль оператора.',
    studioTitle: 'Мастерская',
    studioDesc: 'Управляйте локальными мирами, консолью оператора и встроенными редакторами спрайтов, палитр и карт в едином пространстве.',
    workspacePh: 'Выберите или введите путь к рабочей области…',
    engineReady: 'Движок и мастерская готовы',
    engineMissing: 'Локальный движок не найден',
    engineMissingHint: 'Подключитесь к удалённому VPS Studio или выберите компоненты движка в установщике клиента.',
    openTool: 'Открыть',
    toolDmiTitle: 'Ателье спрайтов DMI',
    toolDmiDesc: 'Редактируйте состояния иконок, направления и задержки кадров с предпросмотром в реальном времени.',
    toolGagsTitle: 'Ателье палитр GAGS',
    toolGagsDesc: 'Интерактивная настройка слоёв оттенков серого и JSON-палитр.',
    toolDmmTitle: 'Ателье карт DMM',
    toolDmmDesc: 'Просматривайте тайлы карты, свойства атомов и планировку отсеков станции.',
    toolDevTitle: 'Студия разработчика',
    toolDevDesc: 'Полная среда DMRun Studio с живыми логами и интеграцией VS Code LSP/DAP.',
    vscodeExt: 'Путь расширения VS Code',
    authTitle: 'Паспорт станции и авторизация',
    authTarget: 'Целевая станция',
    authSsoTitle: 'Быстрый вход сообщества (SSO)',
    authSsoBtn: 'Войти через {label}',
    authSsoPortal: 'Открыть {label}',
    authSsoWaiting: 'Ожидание ответа авторизации из браузера…',
    authSsoEmpty: 'Этот сервер не объявил SSO. Вы можете добавить провайдеры SSO вручную в настройках.',
    authSignedInAs: 'Для этой станции сохранена активная сессия.',
    authOtherSignedIn: 'Сохранена активная сессия для другой станции.',
    authSignOut: 'Выйти',
    authSignOutAll: 'Выйти везде',
    authTabKey: 'Локальный ключ',
    authTabEmail: 'Почта',
    authTabToken: 'Паспорт / Токен',
    authKeyDesc: 'Беспарольная TOFU-авторизация с помощью локальной ключевой пары Ed25519.',
    authKeyFp: 'Отпечаток ключа',
    authKeyBtn: 'Войти по локальному ключу',
    authPubkeyDisabled: 'На этом сервере вход по отпечатку локального ключа отключён. Используйте вход по почте или BYOND в один клик.',
    authEmailPh: 'Электронная почта',
    authPassPh: 'Пароль',
    authKeyNamePh: 'Игровое имя / ckey',
    authCodePh: '6-значный код подтверждения',
    authSendCode: 'Отправить код',
    authSignIn: 'Войти',
    authRegister: 'Регистрация',
    authReset: 'Сбросить пароль',
    authTokenLabel: 'Вставьте паспорт Hub (dmrp1...) или токен сессии',
    authTokenPh: 'dmrp1... или токен сессии',
    authApplyToken: 'Сохранить и войти',
    quickTitle: 'Быстрое подключение и переход',
    quickPh: 'Найдите станцию или вставьте URL сервера и нажмите Enter…',
    quickDirectAction: 'Подключиться напрямую: {addr}',
    quickEmpty: 'Введите URL любого сервера, чтобы сразу запустить игровое окно.',
    mirrorLabel: 'Зеркало каталога',
    editMirrors: 'Управление зеркалами',
    copied: 'Скопировано',
    studioLaunching: 'Запуск мастерской…',
    studioOpened: 'Мастерская открыта в новой вкладке браузера.',
    studioModalTitle: 'Запуск мастерской',
    studioModalSub: 'Браузер не может напрямую запускать локальные инструменты сборки и редактирования. Выберите способ открыть «{tool}»:',
    studioOptDesktopTitle: '1. Открыть в десктоп-клиенте DMRun',
    studioOptDesktopDesc: 'Запустить встроенную мастерскую установленного клиента через протокол dmrun://studio.',
    studioOptDesktopBtn: 'Открыть мастерскую клиента',
    studioOptDesktopToast: 'Открытие мастерской десктоп-клиента через dmrun://studio…',
    studioOptRemoteTitle: '2. Подключиться к локальному / удалённому DMRun Studio',
    studioOptRemoteDesc: 'Подключитесь к локальному dmrun studio (по умолчанию http://127.0.0.1:8394) или удалённому VPS Studio.',
    studioOptRemoteUrlLabel: 'URL сервиса Studio',
    studioOptRemoteTokenLabel: 'Токен доступа (необязательно)',
    studioOptRemoteBtn: 'Проверить и открыть',
    studioOptRemoteProbing: 'Проверка…',
    studioOptRemoteUnreachable: 'Не удалось связаться с {url}/api/v1/instances ({err}). Убедитесь, что dmrun studio запущен.',
    studioOptDownloadTitle: '3. Нет десктоп-клиента?',
    studioOptDownloadDesc: 'Десктоп-версия DMRun включает нативный движок DM, мастерскую и рендер DX12/Vulkan.',
    studioOptDownloadBtn: 'Скачать десктоп-клиент DMRun (движок и мастерская)',
    updateBannerAvailable: 'Доступно обновление',
    updateBannerDownloading: 'Загрузка обновления',
    updateBannerDownloadingDelta: 'Загрузка дельта-патча',
    updateBannerVerifying: 'Проверка подписи SHA-256…',
    updateBannerPatching: 'Проверка и применение патча…',
    updateBannerInstalling: 'Запуск установщика и перезапуск…',
    updateBannerReplacing: 'Замена бинарника и перезапуск…',
    updateDeltaTag: 'Дельта-обновление',
    updateFullSizeLabel: 'полный',
    updateNowBtn: 'Обновить сейчас',
    updateDetailsBtn: 'Подробнее',
    updateDismissTip: 'Скрыть уведомление',
    changelogTitle: 'Список изменений',
    changelogBtn: 'Изменения',
    changelogEmpty: 'Описание изменений пока недоступно.',
    changelogPublishedAt: 'Опубликовано: ',
    changelogOpenSettings: 'Настройки обновлений',
    historyTitle: 'Предыдущие версии',
    historySubtitle: 'Хранятся последние 5 официальных версий на случай необходимости отката.',
    historyLatestBadge: 'Текущая',
    historyNotesToggle: 'Список изменений',
    recommended: 'Рекомендуется',
    detectedOsLabel: 'Определена ОС: ',
    osWindows: 'Windows',
    osLinuxDeb: 'Debian / Ubuntu',
    osLinuxRpm: 'Fedora / RHEL',
    osLinux: 'Linux',
    downloadHighlightsTitle: 'Преимущества десктоп-клиента',
    hlGpuTitle: 'Нативный рендер DX12 / Vulkan',
    hlGpuDesc: 'Аппаратная композиция и глобальное освещение Radiance Cascades без ограничений браузера.',
    hlTguiTitle: 'Полная поддержка WebView2 / TGUI',
    hlTguiDesc: 'Прозрачный аппаратный оверлей для всех окон TGUI, чата и панелей состояния.',
    hlAudioTitle: '3A-пространственный звук',
    hlAudioDesc: 'Окклюзия стен, вакуумное затухание и объёмная реверберация на базе Rodio.',
    hlStudioTitle: 'Встроенный движок и мастерская',
    hlStudioDesc: 'Запускайте локальные .dme и работайте с DMI / GAGS / DMM и консолью оператора прямо в приложении.',
    featuresStudioTitle: 'Встроенная мастерская (DMRun Studio)',
    featuresStudioDesc: 'Установите десктоп-клиент DMRun, чтобы получить встроенный компилятор DM и инструменты DMI / GAGS / DMM прямо внутри приложения.',
    featuresStudioLaunch: 'Запустить мастерскую',
    featuresStudioRemote: 'Удалённо',
    featuresStudioConnectRemote: 'Подключить удалённый Studio',
    featuresDownloadCta: 'Скачать десктоп-клиент',
    featuresHostTitle: 'Запуск сервера в 1 клик и федерация',
    featuresHostDesc: 'Создайте декларативный dmrun.toml командой dmrun init, запустите мир и автоматически зарегистрируйтесь в федеративном каталоге.',
    featuresHostBullet1: 'Интерактивный мастер dmrun init: автопоиск .dme и генерация dmrun.toml',
    featuresHostBullet2: 'Федерация мульти-хабов и web_url: вход игроков через браузер или десктоп-клиент',
    featuresHostBullet3: 'Встроенная консоль оператора: деплой, ветки и тест-мержи PR внутри приложения',
    featuresOpenOperator: 'Открыть консоль оператора',
    copySnippet: 'Копировать',
    embedBackStudio: '← Назад в мастерскую',
    embedBackHost: '← Назад к консоли',
    embedReload: 'Перезагрузить область',
    embedOpenExternal: 'Открыть снаружи',
    embedClose: 'Закрыть',
    embedLoading: 'Загрузка мастерской…',
    embedOperatorTitle: 'Консоль оператора',
    accountPillLabel: 'Вход / Аккаунт',
    byondOneClickTitle: 'Вход BYOND в один клик',
    byondOneClickDesc: 'Играйте сразу с вашим оригинальным BYOND ckey и привяжите аккаунт DMRun в любой момент.',
    byondOneClickBtn: 'Вход BYOND в один клик',
    byondWaiting: 'Ожидание подтверждения BYOND в DreamSeeker…',
    byondReopen: 'Открыть DreamSeeker снова',
    byondCopyAddr: 'Копировать адрес',
    byondCopied: 'Скопировано',
    byondFallbackHint: 'Если вместо DreamSeeker открылось только пустое синее окно BYOND: откройте BYOND / DreamSeeker → нажмите Ctrl+O (Open) → вставьте адрес выше и подключитесь, затем скопируйте 8-значный код из чата в поле ниже.',
    byondFallbackPh: '8-значный резервный код (напр. ABCD-EFGH)',
    byondFallbackBtn: 'Активировать код',
    byondVerifiedBadge: 'BYOND подтверждён · {key}',
    hubDmrunBadge: 'Аккаунт DMRun · {key}',
    hubClaimByondBtn: 'Привязать аккаунт BYOND',
    hubBindDmrunBtn: 'Привязать аккаунт DMRun',
    hubBindDmrunTitle: 'Привязать аккаунт DMRun для входа по почте на любом устройстве',
    hubBindKeyPh: 'Имя DMRun (необязательно)',
    hubBindSubmit: 'Привязать',
    hubBoundPill: 'Привязан аккаунт DMRun ({email})',
    hubBoundPillNoEmail: 'Привязан аккаунт DMRun',
    hubLogoutBtn: 'Выйти из аккаунта DMRun',
    hubApplyToStation: 'Войти на станцию с этим паспортом',
    authEmailScopeHub: 'Глобальный аккаунт DMRun (dmrun.org)',
    authEmailScopeServer: 'Аккаунт текущего сервера',
    hubAuthSuccess: 'Аутентификация DMRun / BYOND выполнена.',
    hubBindSuccess: 'Аккаунт DMRun успешно привязан.',
    hubCodeSent: 'Код подтверждения отправлен. Проверьте почту.',
    hubLoggedOut: 'Вы вышли из аккаунта DMRun.',
    hubByondExpired: 'Сессия входа BYOND истекла. Повторите попытку.',
    hubAuthFailed: 'Ошибка аутентификации. Проверьте данные и попробуйте снова.',
    hostCkeyNoticeTitle: 'Памятка хостам: правила пространства имён @dmrun для ckey',
    hostCkeyNoticeBody: 'Непривязанные аккаунты dmrun.org заходят с суффиксом @dmrun (например, alice@dmrun), чтобы исключить коллизии с ckey BYOND, тогда как подтверждённые через вход BYOND в один клик используют исходный ckey BYOND (например, alice). При настройке admins.txt, вайтлистов и списков ckey не забывайте указывать @dmrun для чистых аккаунтов dmrun.org!',
  },
  es: {
    tabHome: 'Inicio',
    tabSites: 'Estaciones',
    tabHost: 'Servidor',
    tabStudio: 'Taller',
    webTabDirectory: 'Directorio',
    webTabDownload: 'Descargar',
    webTabFeatures: 'Funciones',
    searchTip: 'Conexión rápida y búsqueda (Ctrl+K)',
    accountTip: 'Pasaporte de estación y SSO',
    localeTip: 'Cambiar idioma',
    themeTip: 'Tema',
    themeSystem: 'Seguir al sistema',
    themeLight: 'Claro',
    themeDark: 'Oscuro',
    themeTipDark: 'Tema oscuro',
    themeTipLight: 'Tema claro',
    themeTipSystem: 'Siguiendo el tema del sistema',
    settingsTip: 'Ajustes del juego',
    winMin: 'Minimizar',
    winMax: 'Maximizar',
    winRestore: 'Restaurar',
    winClose: 'Cerrar',
    play: 'Jugar',
    playStation: 'Entrar a la estación',
    playBrowser: 'Jugar en navegador',
    playBrowserDisabled: 'Este servidor requiere el cliente de escritorio',
    launchNative: 'Abrir en escritorio',
    launchNativeTip: 'Abrir mediante dmrun:// en el cliente de escritorio DMRun',
    featuredStation: 'Estación destacada',
    selectedStation: 'Estación seleccionada',
    stationDossier: 'Ficha técnica',
    stationLine: 'Ruta de estaciones',
    communityDirectory: 'Directorio',
    addStationCard: 'Añadir estación',
    addStationModalTitle: 'Añadir estación',
    dossierTitle: 'Ficha de la estación',
    dossierAddress: 'Dirección del servidor',
    dossierStatus: 'Estado',
    dossierCodebase: 'Código base',
    dossierLanguage: 'Idioma',
    dossierAuth: 'Autenticación',
    dossierLatency: 'Latencia',
    playersCountUnit: 'jugadores',
    playerCountSingle: 'jugador',
    scrollPrev: 'Desplazar atrás',
    scrollNext: 'Desplazar adelante',
    heroPrevStation: 'Estación anterior',
    heroNextStation: 'Siguiente estación',
    heroPauseRotate: 'Pausar rotación automática',
    heroResumeRotate: 'Reanudar rotación automática',
    auth: 'Acceso',
    signedIn: 'Conectado',
    probe: 'Sondear',
    probing: 'Sondeando…',
    connect: 'Conectar',
    online: 'En línea',
    offline: 'Desconectado',
    unknownStatus: 'Sin sondear',
    players: 'Jugadores',
    favoriteAdd: 'Guardar estación',
    favoriteRemove: 'Quitar de favoritos',
    emptyHeroTitle: 'Explora mundos DM',
    emptyHeroDesc: 'Conéctate directamente a cualquier servidor DMRun o BYOND, o explora estaciones activas en el directorio comunitario.',
    goToSites: 'Explorar estaciones',
    discoveryTitle: 'Estaciones destacadas y activas',
    viewAllSites: 'Todas las estaciones',
    downloadTitle: 'Descargar cliente de escritorio DMRun',
    downloadDesc: 'Renderizado nativo DX12 / Vulkan, paridad completa de WebView2 TGUI, acústica espacial 3A y múltiples ventanas.',
    downloadWin: 'Instalador Windows (.exe)',
    downloadLinuxRun: 'Instalador Linux (.run)',
    downloadLinuxDeb: 'Debian / Ubuntu (.deb)',
    directConnectTitle: 'Conexión directa',
    directPlaceholder: 'Introduce una dirección https://, http://, ws://, dmrun:// o byond://…',
    recentLabel: 'Recientes:',
    filterAll: 'Todas',
    filterSaved: 'Guardadas',
    filterDirectory: 'Comunidad',
    searchPlaceholder: 'Filtrar por nombre, dirección, código base o etiqueta…',
    refresh: 'Actualizar',
    addStation: 'Añadir estación',
    stationNamePh: 'Nombre de la estación',
    stationAddrPh: 'https://server.example.org',
    stationDescPh: 'Descripción breve (opcional)',
    save: 'Guardar',
    cancel: 'Cancelar',
    noStations: 'No hay estaciones que coincidan. Prueba otro espejo o introduce una dirección arriba.',
    dirLoading: 'Sincronizando directorio comunitario…',
    localTitle: 'Mundos locales y ejecutor .dme',
    localCardTitle: 'Mundos locales',
    localDesc: 'Explora y ejecuta proyectos .dme locales en un clic o conéctate a tu servidor local de pruebas.',
    localhostConnect: 'Conectar a 127.0.0.1:8380',
    runningLocal: 'Mundo local en ejecución',
    runningShort: 'En ejecución',
    stopServer: 'Detener',
    folderPh: 'Directorio con archivos .dme…',
    upDir: 'Carpeta superior',
    scanDir: 'Escanear',
    runDme: 'Ejecutar',
    lenientFlag: '--lenient',
    localWebHint: 'El lanzador web no puede iniciar procesos locales directamente. Ejecuta este comando o usa el cliente de escritorio:',
    hostFleetTitle: 'Consola de operador y flota',
    hostCardTitle: 'Consola de operador',
    hostFleetDesc: 'Administra instancias locales o VPS remotas de DMRun Studio, despliegues y pruebas de PR.',
    fleetLocal: 'Espacio local',
    fleetRemote: 'VPS Studio remoto',
    fleetCountLabel: '{n} instancias',
    remoteUrlPh: 'https://studio.example.org',
    remoteTokenPh: 'Token de Studio (opcional)',
    openConsole: 'Abrir consola completa',
    noFleet: 'No hay instancias activas. Actualiza o abre la consola completa para crear una.',
    studioTitle: 'Taller',
    studioDesc: 'Gestiona mundos locales, la consola de operador y las herramientas integradas de sprites, paletas, mapas y desarrollo.',
    workspacePh: 'Selecciona o escribe la ruta del espacio de trabajo…',
    engineReady: 'Motor y taller listos',
    engineMissing: 'Motor local no instalado',
    engineMissingHint: 'Conéctate a un VPS Studio remoto o incluye el motor en el instalador de escritorio.',
    openTool: 'Abrir',
    toolDmiTitle: 'Taller de sprites DMI',
    toolDmiDesc: 'Edita estados de iconos, direcciones y retrasos de animación con vista previa en vivo.',
    toolGagsTitle: 'Taller de paletas GAGS',
    toolGagsDesc: 'Ajusta capas de color en escala de grises y paletas JSON de forma interactiva.',
    toolDmmTitle: 'Taller de mapas DMM',
    toolDmmDesc: 'Inspecciona casillas, variables de átomos y distribución de la estación.',
    toolDevTitle: 'Estudio de desarrollo',
    toolDevDesc: 'Entorno completo DMRun Studio con registros en vivo e integración VS Code LSP/DAP.',
    vscodeExt: 'Extensión de VS Code',
    authTitle: 'Pasaporte de estación y autenticación',
    authTarget: 'Estación de destino',
    authSsoTitle: 'Acceso comunitario en un clic (SSO)',
    authSsoBtn: 'Iniciar sesión con {label}',
    authSsoPortal: 'Abrir {label}',
    authSsoWaiting: 'Esperando confirmación de acceso desde el navegador…',
    authSsoEmpty: 'Este servidor no anuncia SSO. También puedes configurar proveedores SSO en Ajustes.',
    authSignedInAs: 'Sesión activa guardada para esta estación.',
    authOtherSignedIn: 'Hay una sesión activa guardada para otra estación.',
    authSignOut: 'Cerrar sesión',
    authSignOutAll: 'Cerrar todas las sesiones',
    authTabKey: 'Clave local',
    authTabEmail: 'Correo',
    authTabToken: 'Pasaporte / Token',
    authKeyDesc: 'Autenticación TOFU sin contraseña usando tu par de claves local Ed25519.',
    authKeyFp: 'Huella de clave',
    authKeyBtn: 'Acceder con clave local',
    authPubkeyDisabled: 'Este servidor no tiene activado el acceso por huella de clave local. Usa el inicio de sesión por correo o BYOND en un clic.',
    authEmailPh: 'Correo electrónico',
    authPassPh: 'Contraseña',
    authKeyNamePh: 'Nombre en el juego / ckey',
    authCodePh: 'Código de verificación de 6 dígitos',
    authSendCode: 'Enviar código',
    authSignIn: 'Iniciar sesión',
    authRegister: 'Registrarse',
    authReset: 'Restablecer contraseña',
    authTokenLabel: 'Pega el pasaporte Hub (dmrp1...) o token de sesión',
    authTokenPh: 'dmrp1... o token de sesión',
    authApplyToken: 'Guardar y autenticar',
    quickTitle: 'Conexión rápida y cambio',
    quickPh: 'Busca estaciones o pega una URL de servidor y pulsa Enter…',
    quickDirectAction: 'Conectar directamente: {addr}',
    quickEmpty: 'Escribe cualquier URL de servidor para abrir una ventana de juego.',
    mirrorLabel: 'Espejo de directorio',
    editMirrors: 'Gestionar espejos',
    copied: 'Copiado',
    studioLaunching: 'Iniciando taller de creadores…',
    studioOpened: 'Taller abierto en una nueva pestaña.',
    studioModalTitle: 'Abrir taller de creadores',
    studioModalSub: 'El navegador no puede ejecutar herramientas locales directamente. Elige cómo abrir "{tool}":',
    studioOptDesktopTitle: '1. Abrir el taller del cliente de escritorio',
    studioOptDesktopDesc: 'Inicia directamente tu cliente de escritorio DMRun instalado mediante dmrun://studio.',
    studioOptDesktopBtn: 'Abrir taller de escritorio',
    studioOptDesktopToast: 'Abriendo taller de escritorio DMRun mediante dmrun://studio…',
    studioOptRemoteTitle: '2. Conectar a un servidor DMRun Studio local / remoto',
    studioOptRemoteDesc: 'Conéctate a una instancia local (por defecto http://127.0.0.1:8394) o un VPS Studio remoto.',
    studioOptRemoteUrlLabel: 'URL del servicio Studio',
    studioOptRemoteTokenLabel: 'Token de acceso (opcional)',
    studioOptRemoteBtn: 'Sondear y abrir',
    studioOptRemoteProbing: 'Sondeando…',
    studioOptRemoteUnreachable: 'No se pudo conectar a {url}/api/v1/instances ({err}). Comprueba que dmrun studio esté activo.',
    studioOptDownloadTitle: '3. ¿Aún no tienes el cliente de escritorio?',
    studioOptDownloadDesc: 'DMRun de escritorio incluye el motor DM nativo, el taller de creadores y renderizado DX12/Vulkan.',
    studioOptDownloadBtn: 'Descargar cliente de escritorio DMRun',
    updateBannerAvailable: 'Actualización disponible',
    updateBannerDownloading: 'Descargando actualización',
    updateBannerDownloadingDelta: 'Descargando parche incremental',
    updateBannerVerifying: 'Verificando firma SHA-256…',
    updateBannerPatching: 'Verificando y aplicando parche…',
    updateBannerInstalling: 'Iniciando instalador y reiniciando…',
    updateBannerReplacing: 'Actualizando binario y reiniciando…',
    updateDeltaTag: 'Incremental',
    updateFullSizeLabel: 'completo',
    updateNowBtn: 'Actualizar ahora',
    updateDetailsBtn: 'Detalles',
    updateDismissTip: 'Ocultar aviso',
    changelogTitle: 'Registro de cambios',
    changelogBtn: 'Cambios',
    changelogEmpty: 'Aún no hay notas de la versión disponibles.',
    changelogPublishedAt: 'Publicado: ',
    changelogOpenSettings: 'Ajustes de actualización',
    historyTitle: 'Versiones anteriores',
    historySubtitle: 'Se conservan las últimas 5 versiones oficiales por si necesitas volver atrás.',
    historyLatestBadge: 'Actual',
    historyNotesToggle: 'Notas de la versión',
    recommended: 'Recomendado',
    detectedOsLabel: 'SO detectado: ',
    osWindows: 'Windows',
    osLinuxDeb: 'Debian / Ubuntu',
    osLinuxRpm: 'Fedora / RHEL',
    osLinux: 'Linux',
    downloadHighlightsTitle: 'Ventajas del cliente de escritorio',
    hlGpuTitle: 'Renderizado nativo DX12 / Vulkan',
    hlGpuDesc: 'Composición por hardware con iluminación global Radiance Cascades sin límites del navegador.',
    hlTguiTitle: 'Compatibilidad total WebView2 / TGUI',
    hlTguiDesc: 'Superposición transparente por hardware para todas las ventanas TGUI, chat y paneles.',
    hlAudioTitle: 'Acústica espacial 3A',
    hlAudioDesc: 'Oclusión por paredes, atenuación en vacío y reverberación direccional impulsada por Rodio.',
    hlStudioTitle: 'Motor y taller integrados',
    hlStudioDesc: 'Ejecuta mundos .dme locales en un clic y abre DMI / GAGS / DMM y la consola de operador en la app.',
    featuresStudioTitle: 'Taller integrado (DMRun Studio)',
    featuresStudioDesc: 'Instala el cliente de escritorio DMRun para usar el compilador DM y las herramientas DMI / GAGS / DMM dentro de la aplicación.',
    featuresStudioLaunch: 'Abrir taller',
    featuresStudioRemote: 'Remoto',
    featuresStudioConnectRemote: 'Conectar Studio remoto',
    featuresDownloadCta: 'Descargar cliente',
    featuresHostTitle: 'Alojamiento en 1 clic y directorio federado',
    featuresHostDesc: 'Genera dmrun.toml con dmrun init, inicia tu mundo en un comando y publica tu estación automáticamente en directorios federados.',
    featuresHostBullet1: 'Asistente interactivo dmrun init: detecta .dme y genera dmrun.toml',
    featuresHostBullet2: 'Federación multi-Hub y web_url: acceso directo desde navegador o escritorio',
    featuresHostBullet3: 'Consola de operador integrada: gestiona despliegues, ramas y pruebas de PR en la app',
    featuresOpenOperator: 'Abrir consola de operador',
    copySnippet: 'Copiar',
    embedBackStudio: '← Volver al taller',
    embedBackHost: '← Volver a operador',
    embedReload: 'Recargar espacio',
    embedOpenExternal: 'Abrir externamente',
    embedClose: 'Cerrar',
    embedLoading: 'Cargando taller…',
    embedOperatorTitle: 'Consola de operador',
    accountPillLabel: 'Acceso / Cuenta',
    byondOneClickTitle: 'Acceso BYOND en un clic',
    byondOneClickDesc: 'Juega al instante con tu ckey original de BYOND y vincula una cuenta DMRun cuando quieras.',
    byondOneClickBtn: 'Acceso BYOND en un clic',
    byondWaiting: 'Esperando verificación BYOND en DreamSeeker…',
    byondReopen: 'Reabrir DreamSeeker',
    byondCopyAddr: 'Copiar dirección',
    byondCopied: 'Copiado',
    byondFallbackHint: 'Si solo aparece una ventana azul vacía de BYOND en lugar de DreamSeeker: abre BYOND / DreamSeeker → pulsa Ctrl+O (Open) → pega la dirección de arriba para conectar y luego copia el código de 8 caracteres del chat en el campo de abajo.',
    byondFallbackPh: 'Código de 8 caracteres (ej. ABCD-EFGH)',
    byondFallbackBtn: 'Canjear código',
    byondVerifiedBadge: 'BYOND verificado · {key}',
    hubDmrunBadge: 'Cuenta DMRun · {key}',
    hubClaimByondBtn: 'Reclamar / Vincular cuenta BYOND',
    hubBindDmrunBtn: 'Vincular cuenta DMRun',
    hubBindDmrunTitle: 'Vincula una cuenta DMRun para iniciar sesión por correo en cualquier dispositivo',
    hubBindKeyPh: 'Usuario DMRun (opcional)',
    hubBindSubmit: 'Vincular cuenta',
    hubBoundPill: 'Cuenta DMRun vinculada ({email})',
    hubBoundPillNoEmail: 'Cuenta DMRun vinculada',
    hubLogoutBtn: 'Cerrar sesión DMRun',
    hubApplyToStation: 'Usar pasaporte en esta estación',
    authEmailScopeHub: 'Cuenta global DMRun (dmrun.org)',
    authEmailScopeServer: 'Cuenta del servidor actual',
    hubAuthSuccess: 'Autenticación DMRun / BYOND completada.',
    hubBindSuccess: 'Cuenta DMRun vinculada correctamente.',
    hubCodeSent: 'Código de verificación enviado. Revisa tu correo.',
    hubLoggedOut: 'Sesión de cuenta DMRun cerrada.',
    hubByondExpired: 'La sesión BYOND caducó. Inténtalo de nuevo.',
    hubAuthFailed: 'Error de autenticación. Revisa los datos e inténtalo de nuevo.',
    hostCkeyNoticeTitle: 'Aviso para anfitriones: regla de espacio de nombres @dmrun para ckey',
    hostCkeyNoticeBody: 'Las cuentas de dmrun.org sin BYOND vinculado entran con el sufijo @dmrun (p. ej. alice@dmrun) para evitar colisiones con ckeys de BYOND, mientras que las cuentas verificadas con Acceso BYOND en un clic usan su ckey original de BYOND (p. ej. alice). Al configurar admins.txt, listas blancas o ckeys del servidor, recuerda incluir @dmrun para las cuentas puras de dmrun.org.',
  },
};

export const LAUNCHER_COPY = COPY;

const ICONS = {
  orbit: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true"><circle cx="12" cy="12" r="4.2" fill="var(--accent)" stroke="none"/><ellipse cx="12" cy="12" rx="10" ry="4.5" transform="rotate(-24 12 12)" stroke="var(--accent)"/><circle cx="19.2" cy="8.7" r="1.5" fill="var(--accent-warm)" stroke="none"/></svg>`,
  home: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.2 7.4 8 2.5l5.8 4.9M3.8 6.4V13.5h8.4V6.4"/></svg>`,
  sites: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="8" cy="8" r="5.8"/><path d="M2.4 8h11.2M8 2.2c1.8 1.7 2.5 3.7 2.5 5.8S9.8 12.1 8 13.8C6.2 12.1 5.5 10.1 5.5 8S6.2 3.9 8 2.2Z"/></svg>`,
  host: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.2" y="2.5" width="11.6" height="4.4" rx="1.2"/><rect x="2.2" y="9.1" width="11.6" height="4.4" rx="1.2"/><circle cx="4.8" cy="4.7" r=".7" fill="currentColor" stroke="none"/><circle cx="4.8" cy="11.3" r=".7" fill="currentColor" stroke="none"/></svg>`,
  studio: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5.2 4.6 2 8l3.2 3.4M10.8 4.6 14 8l-3.2 3.4M9.1 3.2 6.9 12.8"/></svg>`,
  palette: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.2a5.8 5.8 0 1 0 0 11.6h.8a1.4 1.4 0 0 0 1.4-1.4c0-.4-.15-.75-.4-1a1.3 1.3 0 0 1 1-2.2h1.3A1.9 1.9 0 0 0 14 7.3 5.4 5.4 0 0 0 8 2.2Z"/><circle cx="5.4" cy="6.4" r=".7" fill="currentColor" stroke="none"/><circle cx="8" cy="5.1" r=".7" fill="currentColor" stroke="none"/><circle cx="10.7" cy="6.5" r=".7" fill="currentColor" stroke="none"/></svg>`,
  search: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.5"/><path d="m10.6 10.6 3.1 3.1"/></svg>`,
  account: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="8" cy="5.4" r="2.7"/><path d="M3 13.4c.8-2.4 2.7-3.6 5-3.6s4.2 1.2 5 3.6"/></svg>`,
  moon: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M13 9.7A5.3 5.3 0 0 1 6.3 3a5.5 5.5 0 1 0 6.7 6.7Z"/></svg>`,
  sun: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" aria-hidden="true"><circle cx="8" cy="8" r="2.8"/><path d="M8 1.8v1.6M8 12.6v1.6M1.8 8h1.6M12.6 8h1.6M3.6 3.6l1.1 1.1M11.3 11.3l1.1 1.1M12.4 3.6l-1.1 1.1M4.7 11.3l-1.1 1.1"/></svg>`,
  themeSystem: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="1.8" y="2.5" width="12.4" height="8.4" rx="1.4"/><path d="M5.6 13.5h4.8M8 10.9v2.6"/><path d="M8 4.4v4.6a2.3 2.3 0 0 0 0-4.6Z" fill="currentColor" stroke="none"/></svg>`,
  check: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.2 8.4 6.4 11.6 12.8 4.8"/></svg>`,
  plus: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M8 3.2v9.6M3.2 8h9.6"/></svg>`,
  arrowUpRight: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.8 11.2 11.2 4.8M6.2 4.8h5v5"/></svg>`,
  chevLeft: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9.8 3.6 5.4 8l4.4 4.4"/></svg>`,
  chevRight: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6.2 3.6 10.6 8l-4.4 4.4"/></svg>`,
  settings: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 4h3.3M8.3 4H14M2 8h6.9M11.9 8H14M2 12h1.9M6.9 12H14"/><circle cx="6.8" cy="4" r="1.5"/><circle cx="10.4" cy="8" r="1.5"/><circle cx="5.4" cy="12" r="1.5"/></svg>`,
  min: `<svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" aria-hidden="true"><path d="M2 6h8"/></svg>`,
  max: `<svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.3" aria-hidden="true"><rect x="2.2" y="2.2" width="7.6" height="7.6" rx="1"/></svg>`,
  restore: `<svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.25" aria-hidden="true"><rect x="2" y="3.4" width="6.4" height="6.4" rx=".8"/><path d="M3.8 3.4V2.2h6v6H8.4"/></svg>`,
  close: `<svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M2.5 2.5 9.5 9.5M9.5 2.5 2.5 9.5"/></svg>`,
  play: `<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M4.2 3.1a.8.8 0 0 1 1.2-.68l8 4.9a.8.8 0 0 1 0 1.36l-8 4.9a.8.8 0 0 1-1.2-.68V3.1Z"/></svg>`,
  pause: `<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><rect x="3.6" y="2.8" width="3.1" height="10.4" rx=".8"/><rect x="9.3" y="2.8" width="3.1" height="10.4" rx=".8"/></svg>`,
  star: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true"><path d="m8 2.2 1.8 3.6 4 .6-2.9 2.8.7 4L8 11.3l-3.6 1.9.7-4-2.9-2.8 4-.6L8 2.2Z"/></svg>`,
  starFill: `<svg viewBox="0 0 16 16" fill="var(--warn)" stroke="var(--warn)" stroke-width="1.2" stroke-linejoin="round" aria-hidden="true"><path d="m8 2.2 1.8 3.6 4 .6-2.9 2.8.7 4L8 11.3l-3.6 1.9.7-4-2.9-2.8 4-.6L8 2.2Z"/></svg>`,
  refresh: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M13.2 8a5.2 5.2 0 1 1-1.4-3.5M13.2 2.8v2.7h-2.7"/></svg>`,
  download: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.4v7.4M5 7.4 8 10.4l3-3M2.8 12.6h10.4"/></svg>`,
  key: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="5.5" cy="8" r="2.7"/><path d="M8.2 8h5.5M11.6 8v2.2M13.5 8v1.6"/></svg>`,
  folder: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true"><path d="M2 4.2a1.2 1.2 0 0 1 1.2-1.2h3l1.4 1.5h5.2A1.2 1.2 0 0 1 14 5.7v6.1a1.2 1.2 0 0 1-1.2 1.2H3.2A1.2 1.2 0 0 1 2 11.8V4.2Z"/></svg>`,
  file: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" aria-hidden="true"><path d="M4 2.2h5.2L12.8 5.8v8H4V2.2Z"/><path d="M9.2 2.2v3.6h3.6"/></svg>`,
  external: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9.4 2.6h4v4M13.2 2.8 7.5 8.5M12 9.2v3.6a.8.8 0 0 1-.8.8H3.4a.8.8 0 0 1-.8-.8V5a.8.8 0 0 1 .8-.8H7"/></svg>`,
  desktop: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="1.8" y="2.4" width="12.4" height="8.6" rx="1.4"/><path d="M5.6 13.6h4.8M8 11v2.6"/></svg>`,
  copy: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="5.4" y="5.4" width="8.2" height="8.2" rx="1.4"/><path d="M10.6 5.4V3.8a1.4 1.4 0 0 0-1.4-1.4H3.8a1.4 1.4 0 0 0-1.4 1.4v5.4a1.4 1.4 0 0 0 1.4 1.4h1.6"/></svg>`,
  warn: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.2 14.2 13H1.8L8 2.2Z"/><path d="M8 6.2v3.3"/><circle cx="8" cy="11.4" r=".6" fill="currentColor" stroke="none"/></svg>`,
  bolt: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8.8 1.8 3.4 9h4.1l-.4 5.2L12.6 7H8.5l.3-5.2Z"/></svg>`,
  osWin: `<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M1.5 2.7 7.3 1.9v5.5H1.5V2.7Zm6.7-.9L14.5 1v6.4H8.2V1.8ZM1.5 8.6h5.8v5.5l-5.8-.8V8.6Zm6.7 0h6.3V15l-6.3-.9V8.6Z"/></svg>`,
  osLinux: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 1.8c-2 0-3.1 1.4-3.1 3.3 0 1-.2 1.7-.9 2.8-.8 1.2-1.1 2.5-.6 3.7.4 1 1.4 1.6 2.6 1.8h4c1.2-.2 2.2-.8 2.6-1.8.5-1.2.2-2.5-.6-3.7-.7-1.1-.9-1.8-.9-2.8 0-1.9-1.1-3.3-3.1-3.3Z"/><circle cx="6.8" cy="4.4" r=".6" fill="currentColor" stroke="none"/><circle cx="9.2" cy="4.4" r=".6" fill="currentColor" stroke="none"/><path d="M6.9 5.7c.7.45 1.5.45 2.2 0"/><path d="M4.5 13.7c.8.5 1.8.6 2.7.2M11.5 13.7c-.8.5-1.8.6-2.7.2"/></svg>`,
  osDeb: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" aria-hidden="true"><path d="M9.6 13.6A6 6 0 1 1 13.9 7.8c0 2.5-1.8 4.2-4 4.2-1.9 0-3.2-1.3-3.2-3 0-1.5 1.1-2.5 2.5-2.5 1.1 0 1.9.8 1.9 1.8 0 .8-.6 1.4-1.3 1.4-.6 0-1-.4-1-1"/></svg>`,
  osRpm: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 1.8A6.2 6.2 0 1 1 1.8 8v4.5A1.7 1.7 0 0 0 3.5 14.2H8"/><path d="M8.8 10.6V6.4a1.9 1.9 0 0 1 3.8 0c0 1.1-.9 1.9-1.9 1.9H6.5a1.9 1.9 0 0 0-1.9 1.9 1.9 1.9 0 0 0 3.8 0"/></svg>`,
  osArchive: `<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.2 5.2 8 2.2l5.8 3v5.6L8 13.8l-5.8-3V5.2Z"/><path d="M2.2 5.2 8 8.2l5.8-3M8 8.2v5.6M5.1 3.7l5.8 3"/></svg>`,
  orbitalGlobeThumb: `<svg viewBox="0 0 112 68" fill="none" xmlns="http://www.w3.org/2000/svg" aria-hidden="true"><rect width="112" height="68" fill="#131d27"/><circle cx="14" cy="12" r=".8" fill="#54d2c2" fill-opacity=".45"/><circle cx="28" cy="48" r=".7" fill="#54d2c2" fill-opacity=".35"/><circle cx="96" cy="14" r=".9" fill="#ffc58a" fill-opacity=".42"/><circle cx="22" cy="26" r=".6" fill="#54d2c2" fill-opacity=".3"/><circle cx="102" cy="54" r=".7" fill="#54d2c2" fill-opacity=".38"/><circle cx="42" cy="10" r=".6" fill="#ffc58a" fill-opacity=".32"/><circle cx="72" cy="33" r="38" stroke="#54d2c2" stroke-opacity=".16" stroke-width=".9"/><circle cx="72" cy="33" r="29" stroke="#54d2c2" stroke-opacity=".2" stroke-width=".9"/><circle cx="72" cy="33" r="22" fill="#54d2c2" fill-opacity=".12" stroke="#54d2c2" stroke-opacity=".86" stroke-width="1.2"/><g transform="rotate(-16 72 33)" stroke="#54d2c2" stroke-width=".85"><ellipse cx="72" cy="33" rx="6" ry="22" stroke-opacity=".5"/><ellipse cx="72" cy="33" rx="13.5" ry="22" stroke-opacity=".46"/><ellipse cx="72" cy="33" rx="19" ry="22" stroke-opacity=".34"/><line x1="50" y1="33" x2="94" y2="33" stroke-opacity=".45"/><line x1="52" y1="24" x2="92" y2="24" stroke-opacity=".38"/><line x1="52" y1="42" x2="92" y2="42" stroke-opacity=".38"/><line x1="57" y1="16" x2="87" y2="16" stroke-opacity=".32"/><line x1="57" y1="50" x2="87" y2="50" stroke-opacity=".32"/></g><circle cx="52" cy="53" r="2.2" fill="#ffc58a"/></svg>`,
};

/** Default built-in station hero artwork URL for native vs web mode. */
export function defaultHeroStationArtUrl(mode: 'native' | 'web'): string {
  return mode === 'web' ? './brand/hero-station.webp' : './hero-station.webp';
}

/** Resolve Hero Stage artwork URL with priority: server bannerUrl -> presetBrand.heroBanner -> built-in station art. */
export function resolveHeroArtUrl(opts: {
  bannerUrl?: string | null;
  presetBanner?: string | null;
  mode: 'native' | 'web';
}): string {
  return safeImageUrl(opts.bannerUrl)
    || safeImageUrl(opts.presetBanner)
    || defaultHeroStationArtUrl(opts.mode);
}

/** Detect loopback/local host addresses (used to display the orbital wireframe globe thumbnail in Station Line). */
export function isLocalHostAddress(address: string): boolean {
  const host = hostOf(address);
  return host === '127.0.0.1'
    || host === 'localhost'
    || host === '::1'
    || host === '[::1]'
    || host === '0.0.0.0'
    || host.startsWith('127.');
}

/** Detect the legacy auto-seeded "Local DMRun Server" default entry (never matches user-named custom favorites). */
export function isLegacyDefaultLocalFavorite(
  fav: Pick<FavoriteServerItem, 'name' | 'address' | 'description'> | null | undefined,
): boolean {
  if (!fav) return false;
  const base = normalizeHttpBase(fav.address || '');
  if (base !== 'http://127.0.0.1:8380' && base !== 'http://localhost:8380') return false;
  const name = (fav.name ?? '').trim();
  const desc = (fav.description ?? '').trim();
  return name === 'Local DMRun Server' || desc.startsWith('Local development instance');
}

function deriveReleaseManifestUrl(mirrorUrl: string): string | null {
  const trimmed = mirrorUrl.trim();
  if (!trimmed) return null;
  try {
    const u = new URL(trimmed);
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
    const mappedOrigin = MIRROR_HOST_TO_RELEASE_ORIGIN[u.hostname.toLowerCase()];
    return `${mappedOrigin ?? u.origin}/api/v1/releases`;
  } catch {
    return null;
  }
}

/** Build a deduplicated failover list of `/api/v1/releases` manifest URLs across primary, mirrors, and dmrun.org. */
export function buildReleaseManifestUrls(primaryUrl: string, directoryMirrors: readonly string[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const add = (url: string | null | undefined) => {
    const trimmed = url?.trim() ?? '';
    if (!trimmed || seen.has(trimmed)) return;
    seen.add(trimmed);
    out.push(trimmed);
  };
  add(primaryUrl);
  for (const mirror of directoryMirrors) {
    add(deriveReleaseManifestUrl(mirror));
  }
  add(CANONICAL_RELEASES_URL);
  return out;
}

/** Derive a deduplicated failover list of Hub API origins (`<scheme>://<host>[:port]`)
 * from `directoryMirrors` (mapping `hub.*` hosts to their canonical portal origins),
 * optionally prioritizing the current Web page origin and always ending with `https://dmrun.org`. */
export function deriveHubApiOrigins(mirrors: readonly string[], pageOrigin?: string | null): string[] {
  const canonical = 'https://dmrun.org';
  const out: string[] = [];
  const seen = new Set<string>();
  const normalizeOrigin = (raw: string | null | undefined): string | null => {
    const trimmed = raw?.trim() ?? '';
    if (!trimmed) return null;
    try {
      const u = new URL(trimmed);
      if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
      const mapped = MIRROR_HOST_TO_RELEASE_ORIGIN[u.hostname.toLowerCase()];
      return (mapped ?? u.origin).replace(/\/+$/, '');
    } catch {
      return null;
    }
  };
  const add = (raw: string | null | undefined) => {
    const origin = normalizeOrigin(raw);
    if (!origin || seen.has(origin)) return;
    seen.add(origin);
    out.push(origin);
  };
  add(pageOrigin);
  for (const mirror of mirrors) {
    add(mirror);
  }
  add(canonical);
  return out;
}

/** Decode the non-secret JSON payload claims from a `dmrp1.<payload>.<sig>` Hub Passport
 * for display purposes (returns null if malformed or expired). */
export function decodeHubPassportSummary(
  passport: string,
  nowSec: number = Math.floor(Date.now() / 1000),
): HubAccountSummary | null {
  const trimmed = passport.trim();
  const parts = trimmed.split('.');
  if (parts.length !== 3 || parts[0] !== 'dmrp1' || !parts[1]) return null;
  try {
    let b64 = parts[1].replace(/-/g, '+').replace(/_/g, '/');
    while (b64.length % 4 !== 0) b64 += '=';
    const bin = atob(b64);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    const parsed = JSON.parse(new TextDecoder('utf-8').decode(bytes)) as Record<string, unknown>;
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return null;
    const exp = typeof parsed.exp === 'number' && Number.isFinite(parsed.exp) ? parsed.exp : null;
    if (exp !== null && exp <= nowSec) return null;
    const key = String(parsed.key ?? parsed.display_key ?? parsed.ckey ?? '').trim();
    const ckey = String(parsed.ckey ?? '').trim();
    if (!key && !ckey) return null;
    const email = typeof parsed.email === 'string' && parsed.email.trim() ? parsed.email.trim() : null;
    const byondCkey = typeof parsed.byond_ckey === 'string' && parsed.byond_ckey.trim() ? parsed.byond_ckey.trim() : null;
    const byondDisplayKey = typeof parsed.byond_display_key === 'string' && parsed.byond_display_key.trim()
      ? parsed.byond_display_key.trim()
      : null;
    const byondVerified = Boolean(parsed.byond_verified);
    const hasDmrunAccount = typeof parsed.has_dmrun_account === 'boolean'
      ? parsed.has_dmrun_account
      : Boolean(email);
    return {
      sub: typeof parsed.sub === 'string' ? parsed.sub : undefined,
      key: key || ckey,
      ckey: ckey || key.toLowerCase().replace(/[^a-z0-9]/g, ''),
      email,
      emailVerified: Boolean(parsed.email_verified),
      byondCkey,
      byondDisplayKey,
      byondVerified,
      hasDmrunAccount,
      issuer: typeof parsed.iss === 'string' ? parsed.iss : null,
      expiresAt: exp,
    };
  } catch {
    return null;
  }
}

function normalizeHubAccount(raw: unknown): HubAccountSummary | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  const key = String(obj.key ?? obj.display_key ?? obj.displayKey ?? obj.ckey ?? '').trim();
  const ckey = String(obj.ckey ?? '').trim();
  if (!key && !ckey) return null;
  const emailRaw = obj.email;
  const email = typeof emailRaw === 'string' && emailRaw.trim() ? emailRaw.trim() : null;
  const byondCkeyRaw = obj.byondCkey ?? obj.byond_ckey;
  const byondCkey = typeof byondCkeyRaw === 'string' && byondCkeyRaw.trim() ? byondCkeyRaw.trim() : null;
  const byondDisplayRaw = obj.byondDisplayKey ?? obj.byond_display_key;
  const byondDisplayKey = typeof byondDisplayRaw === 'string' && byondDisplayRaw.trim() ? byondDisplayRaw.trim() : null;
  const byondVerified = Boolean(obj.byondVerified ?? obj.byond_verified);
  const rawHasDmrun = obj.hasDmrunAccount ?? obj.has_dmrun_account;
  const hasDmrunAccount = typeof rawHasDmrun === 'boolean' ? rawHasDmrun : Boolean(email);
  const expNum = Number(obj.expiresAt ?? obj.expires_at ?? obj.exp);
  return {
    sub: typeof obj.sub === 'string' ? obj.sub : undefined,
    key: key || ckey,
    ckey: ckey || key.toLowerCase().replace(/[^a-z0-9]/g, ''),
    email,
    emailVerified: Boolean(obj.emailVerified ?? obj.email_verified),
    byondCkey,
    byondDisplayKey,
    byondVerified,
    hasDmrunAccount,
    issuer: typeof (obj.issuer ?? obj.iss) === 'string' ? String(obj.issuer ?? obj.iss) : null,
    expiresAt: Number.isFinite(expNum) && expNum > 0 ? expNum : null,
    passport: typeof obj.passport === 'string' && obj.passport.trim() ? obj.passport.trim() : null,
  };
}

function normalizeHubByondPending(raw: unknown): HubByondPendingState | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const obj = raw as Record<string, unknown>;
  const sessionId = String(obj.sessionId ?? obj.session_id ?? '').trim();
  const byondUrl = String(obj.byondUrl ?? obj.byond_url ?? '').trim();
  if (!sessionId && !byondUrl) return null;
  const expNum = Number(obj.expiresAt ?? obj.expires_at);
  return {
    sessionId,
    mode: obj.mode === 'link' ? 'link' : 'login',
    byondUrl,
    hubOrigin: typeof (obj.hubOrigin ?? obj.hub_origin) === 'string' ? String(obj.hubOrigin ?? obj.hub_origin) : null,
    expiresAt: Number.isFinite(expNum) && expNum > 0 ? expNum : null,
  };
}

function isValidReleasesManifest(raw: unknown): raw is Record<string, unknown> {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return false;
  const obj = raw as Record<string, unknown>;
  const hasVersion = typeof obj.version === 'string' && obj.version.trim().length > 0;
  const hasArtifacts = Array.isArray(obj.artifacts) && obj.artifacts.length > 0;
  const hasMirrors = Boolean(obj.mirrors && typeof obj.mirrors === 'object' && !Array.isArray(obj.mirrors));
  return hasVersion || hasArtifacts || hasMirrors;
}

function displayHostWithPort(address: string): string {
  const trimmed = address.trim();
  if (/^byond:\/\//i.test(trimmed)) {
    return trimmed.replace(/^byond:\/\//i, '').replace(/\/+$/, '');
  }
  const base = normalizeHttpBase(trimmed);
  try {
    return new URL(base).host;
  } catch {
    return trimmed.replace(/^https?:\/\//i, '').replace(/\/+$/, '');
  }
}

/** Normalize any user/server address into an HTTP(S) base URL suitable as session/probe key. */
export function normalizeHttpBase(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return '';
  if (/^dmrun:\/\//i.test(trimmed)) {
    try {
      const u = new URL(trimmed);
      const nested = u.searchParams.get('server') || u.searchParams.get('url') || u.searchParams.get('address');
      if (nested) return normalizeHttpBase(nested);
      if (u.host) return `https://${u.host}`;
    } catch {
      return '';
    }
  }
  if (/^byond:\/\//i.test(trimmed)) {
    return trimmed.replace(/\/+$/, '').toLowerCase();
  }
  const withProto = /^[a-z][a-z0-9+.-]*:\/\//i.test(trimmed)
    ? trimmed
    : (/^(localhost|127\.0\.0\.1|\[::1\]|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/i.test(trimmed)
      ? `http://${trimmed}`
      : `https://${trimmed}`);
  try {
    const u = new URL(withProto);
    if (u.protocol === 'ws:') u.protocol = 'http:';
    else if (u.protocol === 'wss:') u.protocol = 'https:';
    else if (u.protocol !== 'http:' && u.protocol !== 'https:') return trimmed.replace(/\/+$/, '');
    const path = u.pathname === '/' ? '' : u.pathname.replace(/\/+$/, '');
    return `${u.protocol}//${u.host}${path}`;
  } catch {
    return trimmed.replace(/\/+$/, '');
  }
}

/** Build a `dmrun://` deep link for launching the native desktop client from the Web Launcher. */
export function buildDmrunProtocolUrl(address: string, title?: string): string {
  const base = normalizeHttpBase(address) || address.trim();
  const params = new URLSearchParams({ url: base });
  if (title) params.set('title', title);
  return `dmrun://connect?${params.toString()}`;
}

/** Map Launcher StudioPersona to the canonical `tool`/`persona` query value. */
export function studioPersonaToolParam(persona: StudioPersona): string {
  return persona === 'developer' ? 'dev' : persona;
}

/** Build a `dmrun://studio?tool=<tool>` deep link for waking the native desktop Studio. */
export function buildDmrunStudioProtocolUrl(persona: StudioPersona): string {
  return `dmrun://studio?tool=${encodeURIComponent(studioPersonaToolParam(persona))}`;
}

/** Build a direct remote Studio web URL (`<remoteUrl>/?persona=<tool>[&token=...]`). */
export function buildStudioRemoteUrl(baseUrl: string, persona: StudioPersona, token?: string): string {
  const base = (normalizeHttpBase(baseUrl) || baseUrl.trim()).replace(/\/+$/, '');
  const tool = studioPersonaToolParam(persona);
  const params = new URLSearchParams({ persona: tool });
  const tok = token?.trim();
  if (tok) params.set('token', tok);
  const hash = persona === 'operator' ? 'operator' : persona === 'developer' ? 'developer' : 'atelier';
  return `${base}/?${params.toString()}#${hash}`;
}

/** Validate banner/icon image URLs before setting `<img src>` to prevent `javascript:` URLs. */
export function safeImageUrl(raw: string | null | undefined): string {
  if (!raw) return '';
  const s = raw.trim();
  if (/^https?:\/\//i.test(s) || s.startsWith('/') || s.startsWith('./')) return s;
  return '';
}

/** Resolve the HTTP(S) browser-playable URL for a server, or null for BYOND-only servers without a webUrl. */
export function resolveServerWebUrl(address: string, webUrl?: string | null): string | null {
  const explicit = webUrl?.trim() ?? '';
  if (explicit) {
    try {
      const u = new URL(explicit);
      if (u.protocol === 'http:' || u.protocol === 'https:') return explicit;
    } catch {
      /* ignore invalid explicit webUrl */
    }
  }
  const trimmed = address.trim();
  if (!trimmed || /^byond:\/\//i.test(trimmed)) return null;
  if (/^https?:\/\//i.test(trimmed)) {
    try {
      const u = new URL(trimmed);
      if (u.protocol === 'http:' || u.protocol === 'https:') return trimmed;
    } catch {
      return null;
    }
  }
  const norm = normalizeHttpBase(trimmed);
  return /^https?:\/\//i.test(norm) ? norm : null;
}

/** Detect the visitor's OS/distro from navigator.userAgentData, userAgent, and platform. */
export function detectUserOs(env?: {
  userAgentDataPlatform?: string;
  userAgent?: string;
  platform?: string;
}): DetectedOs {
  const nav = typeof navigator !== 'undefined'
    ? (navigator as Navigator & { userAgentData?: { platform?: string } })
    : undefined;
  const uad = String(env?.userAgentDataPlatform ?? nav?.userAgentData?.platform ?? '').toLowerCase();
  const ua = String(env?.userAgent ?? nav?.userAgent ?? '').toLowerCase();
  const plat = String(env?.platform ?? nav?.platform ?? '').toLowerCase();
  const combined = `${uad} ${plat} ${ua}`;

  if (/\b(windows|win32|win64|wow64)\b/.test(combined) || uad === 'windows' || uad.startsWith('win')) {
    return 'windows';
  }
  if (/ubuntu|debian|linuxmint|\bmint\b|pop!_os|pop_os|popos|\bpop\b|kali/.test(combined)) {
    return 'linux-deb';
  }
  if (/fedora|rhel|centos|rocky|alma|opensuse|suse/.test(combined)) {
    return 'linux-rpm';
  }
  if (/\blinux\b|\bx11\b|nixos|\barch\b|manjaro|gentoo|wayland/.test(combined) || uad === 'linux') {
    return 'linux';
  }
  return 'windows';
}

const ARTIFACT_ORDER_RANK: Record<DownloadArtifactKind, number> = {
  'win-exe': 0,
  'win-zip': 1,
  'linux-run': 2,
  'linux-deb': 3,
  'linux-rpm': 4,
  'linux-targz': 5,
  other: 6,
};

const OS_PRIMARY_ARTIFACT_KIND: Record<DetectedOs, DownloadArtifactKind> = {
  windows: 'win-exe',
  'linux-deb': 'linux-deb',
  'linux-rpm': 'linux-rpm',
  linux: 'linux-run',
};

const CANONICAL_ARTIFACT_LABELS: Partial<Record<DownloadArtifactKind, { en: string; zh: string }>> = {
  'win-exe': { en: 'Windows Installer (.exe)', zh: 'Windows 一键安装程序 (.exe)' },
  'win-zip': { en: 'Windows Portable (.zip)', zh: 'Windows 绿色便携版 (.zip)' },
  'linux-run': { en: 'Linux Universal Installer (.run)', zh: 'Linux 通用一键安装程序 (.run)' },
  'linux-deb': { en: 'Debian / Ubuntu Package (.deb)', zh: 'Debian / Ubuntu 安装包 (.deb)' },
  'linux-rpm': { en: 'Fedora / RHEL Package (.rpm)', zh: 'Fedora / RHEL 安装包 (.rpm)' },
  'linux-targz': { en: 'Linux Portable Archive (.tar.gz)', zh: 'Linux 便携压缩包 (.tar.gz)' },
};

/** Classify a release artifact by filename/URL into a canonical download package kind. */
export function classifyReleaseArtifact(
  art: Pick<ReleaseArtifact, 'filename' | 'url' | 'label' | 'os'>,
): DownloadArtifactKind {
  const hay = `${art.filename || ''} ${art.url || ''} ${art.label || ''}`.toLowerCase();
  if (/\.exe\b/.test(hay)) return 'win-exe';
  if (/\.zip\b/.test(hay)) return 'win-zip';
  if (/\.run\b/.test(hay)) return 'linux-run';
  if (/\.deb\b/.test(hay)) return 'linux-deb';
  if (/\.rpm\b/.test(hay)) return 'linux-rpm';
  if (/(\.tar\.gz|\.tgz)\b/.test(hay)) return 'linux-targz';
  return 'other';
}

/** Order release artifacts deterministically with the detected OS primary package FIRST, followed by fixed logical order. */
export function orderReleaseArtifacts(
  artifacts: readonly ReleaseArtifact[],
  detectedOs: DetectedOs,
): OrderedReleaseArtifact[] {
  const primaryKind = OS_PRIMARY_ARTIFACT_KIND[detectedOs];
  const classified: OrderedReleaseArtifact[] = artifacts.map((art) => {
    const kind = classifyReleaseArtifact(art);
    return {
      ...art,
      kind,
      recommended: kind === primaryKind,
    };
  });
  let primaryAssigned = false;
  for (const item of classified) {
    if (item.recommended) {
      if (primaryAssigned) item.recommended = false;
      else primaryAssigned = true;
    }
  }
  return classified.sort((a, b) => {
    if (a.recommended !== b.recommended) return a.recommended ? -1 : 1;
    const rankDiff = ARTIFACT_ORDER_RANK[a.kind] - ARTIFACT_ORDER_RANK[b.kind];
    if (rankDiff !== 0) return rankDiff;
    return (a.filename || a.label).localeCompare(b.filename || b.label);
  });
}

function artifactOsIconSvg(kind: DownloadArtifactKind): { icon: string; name: string } {
  switch (kind) {
    case 'win-exe': return { icon: ICONS.osWin, name: 'windows' };
    case 'win-zip': return { icon: ICONS.osArchive, name: 'archive' };
    case 'linux-run': return { icon: ICONS.osLinux, name: 'linux' };
    case 'linux-deb': return { icon: ICONS.osDeb, name: 'debian' };
    case 'linux-rpm': return { icon: ICONS.osRpm, name: 'fedora' };
    case 'linux-targz': return { icon: ICONS.osArchive, name: 'archive' };
    default: return { icon: ICONS.download, name: 'download' };
  }
}

function hostOf(address: string): string {
  const base = normalizeHttpBase(address);
  try {
    return new URL(base).hostname.toLowerCase();
  } catch {
    return address.toLowerCase();
  }
}

/** Match configured SSO providers against a target server address. */
export function matchSsoProviders(address: string, providers: readonly SsoProviderConfig[]): SsoProviderConfig[] {
  const host = hostOf(address);
  return providers.filter((p) => {
    if (!p.entryUrl && !p.loginUrl) return false;
    if (!p.serverMatch || p.serverMatch.length === 0) return true;
    return p.serverMatch.some((pattern) => {
      const pat = pattern.trim().toLowerCase();
      if (!pat || pat === '*') return true;
      if (pat.startsWith('*.')) {
        const suffix = pat.slice(1);
        return host.endsWith(suffix) || host === pat.slice(2);
      }
      return host === pat || address.toLowerCase().includes(pat);
    });
  });
}

function defaultLauncherState(): LauncherStateSnapshot {
  return {
    t: 'launcher_state',
    version: '',
    presetBrand: null,
    favorites: [],
    recentAddresses: [],
    directory: {
      loading: false,
      activeMirror: DEFAULT_MIRRORS[0],
      error: null,
      servers: [],
      discoveredMirrors: [],
    },
    probes: {},
    sessions: {},
    ssoPending: null,
    hubAccount: null,
    hubByondPending: null,
    localIdentityFingerprint: null,
    local: {
      dir: '',
      entries: [],
      error: null,
      runningDme: null,
    },
    studio: {
      workspace: '',
      remoteUrl: '',
      remoteTokenSet: false,
      detectedWorkspaces: [],
      assetCounts: null,
      engineAvailable: false,
      enginePath: null,
      studioDistAvailable: false,
      vscodeExtPath: null,
      fleet: {
        remote: false,
        loading: false,
        error: null,
        instances: [],
      },
    },
  };
}

function defaultReleasesState(locale: Locale, bases?: Partial<Record<DownloadMirrorId, string>>): ReleasesState {
  const cnBase = (bases?.cn || DEFAULT_DOWNLOAD_BASES.cn.baseUrl).replace(/\/+$/, '');
  const globalBase = (bases?.global || DEFAULT_DOWNLOAD_BASES.global.baseUrl).replace(/\/+$/, '');
  const makeArtifacts = (base: string): ReleaseArtifact[] => [
    {
      os: 'windows',
      label: 'Windows Installer (.exe)',
      labelZh: 'Windows 一键安装程序 (.exe)',
      filename: 'DMRun-Client-Setup-x86_64.exe',
      url: `${base}/releases/DMRun-Client-Setup-x86_64.exe`,
    },
    {
      os: 'windows',
      label: 'Windows Portable (.zip)',
      labelZh: 'Windows 绿色便携版 (.zip)',
      filename: 'dmrun-client-windows-x86_64.zip',
      url: `${base}/releases/dmrun-client-windows-x86_64.zip`,
    },
    {
      os: 'linux',
      label: 'Linux Universal Installer (.run)',
      labelZh: 'Linux 通用一键安装程序 (.run)',
      filename: 'dmrun-client-linux-x86_64-installer.run',
      url: `${base}/releases/dmrun-client-linux-x86_64-installer.run`,
    },
    {
      os: 'linux',
      label: 'Debian / Ubuntu Package (.deb)',
      labelZh: 'Debian / Ubuntu 安装包 (.deb)',
      filename: 'dmrun-client_0.1.3_amd64.deb',
      url: `${base}/releases/dmrun-client_0.1.3_amd64.deb`,
    },
    {
      os: 'linux',
      label: 'Fedora / RHEL Package (.rpm)',
      labelZh: 'Fedora / RHEL 安装包 (.rpm)',
      filename: 'dmrun-client-0.1.3-1.x86_64.rpm',
      url: `${base}/releases/dmrun-client-0.1.3-1.x86_64.rpm`,
    },
    {
      os: 'linux',
      label: 'Linux Portable Archive (.tar.gz)',
      labelZh: 'Linux 便携压缩包 (.tar.gz)',
      filename: 'dmrun-client-linux-x86_64.tar.gz',
      url: `${base}/releases/dmrun-client-linux-x86_64.tar.gz`,
    },
  ];
  return {
    version: 'latest',
    loading: false,
    mirror: locale === 'zh-Hans' ? 'cn' : 'global',
    mirrors: {
      cn: { ...DEFAULT_DOWNLOAD_BASES.cn, baseUrl: cnBase },
      global: { ...DEFAULT_DOWNLOAD_BASES.global, baseUrl: globalBase },
    },
    artifacts: {
      cn: makeArtifacts(cnBase),
      global: makeArtifacts(globalBase),
    },
    history: [],
  };
}

/** Native Desktop Launcher adapter — communicates exclusively over UiBridge v2 `native_action`. */
export class NativeLauncherAdapter implements LauncherHostAdapter {
  readonly mode = 'native' as const;
  constructor(private readonly send: (msg: ShellToHostMsg) => void) {}

  private act(action: NativeActionKind, payload?: Record<string, unknown>): void {
    this.send(payload ? { t: 'native_action', action, payload } : { t: 'native_action', action });
  }

  launchGame(opts: { address: string; title?: string; playerName?: string }): void {
    this.act('launcher_launch_game', {
      address: opts.address,
      ...(opts.title ? { title: opts.title } : {}),
      ...(opts.playerName ? { playerName: opts.playerName } : {}),
    });
  }

  probeServer(address: string): void {
    this.act('launcher_probe_server', { address });
  }

  refreshDirectory(mirror?: string): void {
    this.act('launcher_refresh_directory', mirror ? { mirror } : {});
  }

  saveFavorite(item: { name: string; address: string; description?: string }): void {
    this.act('launcher_save_favorite', item);
  }

  removeFavorite(address: string): void {
    this.act('launcher_remove_favorite', { address });
  }

  startSso(opts: { address: string; providerId?: string; action?: 'entry' | 'login' }): void {
    this.act('launcher_start_sso', opts);
  }

  cancelSso(): void {
    this.act('launcher_cancel_sso', {});
  }

  logoutSso(address: string): void {
    this.act('launcher_logout_sso', { address });
  }

  submitAuth(payload: Record<string, unknown>): void {
    this.act('launcher_auth_submit', payload);
  }

  scanLocal(opts: { dir?: string; parent?: boolean }): void {
    this.act('launcher_scan_local', opts);
  }

  runLocalDme(opts: { dmePath: string; port?: number; lenient?: boolean }): void {
    this.act('launcher_run_local_dme', opts);
  }

  stopLocalDme(): void {
    this.act('launcher_stop_local_dme');
  }

  openStudio(opts: { persona: StudioPersona; workspace?: string; remote?: boolean; remoteUrl?: string; remoteToken?: string }): void {
    this.act('launcher_open_studio', opts);
  }

  refreshStudio(opts: { workspace?: string; remote?: boolean; remoteUrl?: string; remoteToken?: string }): void {
    this.act('launcher_refresh_studio', opts);
  }

  openExternal(url: string): void {
    this.send({ t: 'open_external', url });
  }

  checkUpdate(): void {
    this.act('check_update');
  }

  installUpdate(): void {
    this.act('install_update');
  }

  windowDrag(): void {
    this.act('window_drag');
  }

  windowMinimize(): void {
    this.act('window_minimize');
  }

  windowToggleMaximize(): void {
    this.act('window_toggle_maximize');
  }

  windowClose(): void {
    this.act('window_close');
  }

  updateSettings(patch: Record<string, unknown>): void {
    this.act('update_settings', patch);
  }

  saveSsoProviders(providers: SsoProviderConfig[]): void {
    this.act('save_sso_providers', { providers });
  }

  saveDirectoryMirrors(mirrors: string[], restoreDefaults?: boolean): void {
    this.act('save_directory_mirrors', { mirrors, ...(restoreDefaults ? { restoreDefaults: true } : {}) });
  }
}

export interface WebLauncherAdapterOptions {
  fetchImpl?: typeof fetch;
  storage?: Storage;
  openUrl?: (url: string, newTab?: boolean) => void;
  presetsUrl?: string;
  releasesUrl?: string;
  defaultMirrors?: string[];
  /** Optional explicit Hub API origin override (defaults to current page `http(s)` origin in Web mode). */
  hubOrigin?: string | null;
  /** Optional polling interval in ms for BYOND One-Click status checks (default 1500ms). */
  hubPollIntervalMs?: number;
}

const WEB_STORE_PREFIX = 'dmrun-web-launcher:';
const HUB_PASSPORT_STORAGE_KEY = 'hubPassport';
const DEFAULT_HUB_POLL_INTERVAL_MS = 1500;

/** Standalone Web Launcher adapter for Cloudflare Workers (`dmrun.org`). */
export function appendPassportHandoffFragment(
  targetUrl: string,
  passport: string,
  hubOrigin?: string | null,
): string {
  const trimmedPassport = passport.trim();
  if (!trimmedPassport.startsWith('dmrp1.')) return targetUrl;
  try {
    const parsed = new URL(targetUrl);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return targetUrl;
    const frag = new URLSearchParams(parsed.hash.startsWith('#') ? parsed.hash.slice(1) : parsed.hash);
    frag.set('dmrun_passport', trimmedPassport);
    const cleanOrigin = hubOrigin?.trim().replace(/\/+$/, '');
    if (cleanOrigin && /^https?:\/\//i.test(cleanOrigin)) {
      frag.set('dmrun_hub', cleanOrigin);
    }
    parsed.hash = frag.toString();
    return parsed.toString();
  } catch {
    return targetUrl;
  }
}

export function normalizePassportReturnUrl(raw: string | null | undefined): string | null {
  const trimmed = raw?.trim() ?? '';
  if (!trimmed) return null;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
    if (parsed.username || parsed.password) return null;
    parsed.hash = '';
    return parsed.toString();
  } catch {
    return null;
  }
}

export class WebLauncherAdapter implements LauncherHostAdapter {
  readonly mode = 'web' as const;
  private app: LauncherApp | null = null;
  private readonly fetchImpl: typeof fetch;
  private readonly storage: Storage | null;
  private readonly openUrl: (url: string, newTab?: boolean) => void;
  private readonly presetsUrl: string;
  private readonly releasesUrl: string;
  private readonly defaultMirrors: string[];
  private readonly explicitHubOrigin: string | null | undefined;
  private readonly hubPollIntervalMs: number;
  private state: LauncherStateSnapshot = defaultLauncherState();
  private mirrors: string[];
  private ssoProviders: SsoProviderConfig[] = [];
  private hubPassport: string | null = null;
  private passportReturnTarget: string | null = null;
  private hubByondPollTimer: ReturnType<typeof setInterval> | null = null;
  private hubByondPollInFlight = false;
  private hubByondPollSessionId: string | null = null;
  private disposed = false;

  constructor(options: WebLauncherAdapterOptions = {}) {
    this.fetchImpl = options.fetchImpl ?? ((...args) => globalThis.fetch(...args));
    this.storage = options.storage ?? (typeof localStorage !== 'undefined' ? localStorage : null);
    this.openUrl = options.openUrl ?? ((url, newTab) => {
      if (typeof window === 'undefined') return;
      if (newTab) window.open(url, '_blank', 'noopener,noreferrer');
      else if (/^(?:byond|dmrun):\/\//i.test(url) && typeof document !== 'undefined' && document.body) {
        const a = document.createElement('a');
        a.href = url;
        a.style.display = 'none';
        document.body.append(a);
        a.click();
        a.remove();
      } else {
        window.location.href = url;
      }
    });
    this.presetsUrl = options.presetsUrl ?? '/launcher-presets.json';
    this.releasesUrl = options.releasesUrl ?? '/api/v1/releases';
    this.defaultMirrors = options.defaultMirrors ? [...options.defaultMirrors] : [...DEFAULT_MIRRORS];
    this.explicitHubOrigin = options.hubOrigin;
    this.hubPollIntervalMs = typeof options.hubPollIntervalMs === 'number' && options.hubPollIntervalMs >= 5
      ? options.hubPollIntervalMs
      : DEFAULT_HUB_POLL_INTERVAL_MS;
    this.mirrors = this.loadJson<string[]>('mirrors', this.defaultMirrors);
    this.ssoProviders = this.loadJson<SsoProviderConfig[]>('ssoProviders', []);
    const storedFavorites = this.loadJson<FavoriteServerItem[]>('favorites', []);
    const cleanedFavorites = Array.isArray(storedFavorites)
      ? storedFavorites.filter((fav) => fav && typeof fav === 'object' && !isLegacyDefaultLocalFavorite(fav))
      : [];
    this.state.favorites = cleanedFavorites;
    if (Array.isArray(storedFavorites) && cleanedFavorites.length !== storedFavorites.length) {
      this.saveJson('favorites', cleanedFavorites);
    }
    this.state.recentAddresses = this.loadJson<string[]>('recents', []);
    this.state.studio.remoteUrl = this.loadJson<string>('remoteStudioUrl', '');
    this.state.directory.activeMirror = this.mirrors[0] ?? DEFAULT_MIRRORS[0];
    this.restoreHubPassport();
  }

  private restoreHubPassport(): void {
    try {
      const raw = this.storage?.getItem(WEB_STORE_PREFIX + HUB_PASSPORT_STORAGE_KEY);
      if (!raw) return;
      let token = raw.trim();
      if (token.startsWith('"') && token.endsWith('"')) {
        try { token = String(JSON.parse(token)); } catch { /* keep raw */ }
      }
      const summary = decodeHubPassportSummary(token);
      if (!summary) {
        try { this.storage?.removeItem(WEB_STORE_PREFIX + HUB_PASSPORT_STORAGE_KEY); } catch { /* ignore */ }
        this.hubPassport = null;
        this.state.hubAccount = null;
        return;
      }
      this.hubPassport = token;
      this.state.hubAccount = summary;
    } catch {
      this.hubPassport = null;
      this.state.hubAccount = null;
    }
  }

  private persistHubPassport(passport: string, claims?: unknown, user?: unknown): boolean {
    const trimmed = passport.trim();
    const decoded = decodeHubPassportSummary(trimmed);
    const mergedRaw = {
      ...(user && typeof user === 'object' ? (user as Record<string, unknown>) : {}),
      ...(claims && typeof claims === 'object' ? (claims as Record<string, unknown>) : {}),
    };
    const fromClaims = normalizeHubAccount(mergedRaw);
    const summary: HubAccountSummary | null = decoded
      ? {
          ...decoded,
          ...(fromClaims
            ? {
                email: decoded.email ?? fromClaims.email ?? null,
                byondCkey: decoded.byondCkey ?? fromClaims.byondCkey ?? null,
                byondDisplayKey: decoded.byondDisplayKey ?? fromClaims.byondDisplayKey ?? null,
                byondVerified: decoded.byondVerified || fromClaims.byondVerified,
                hasDmrunAccount: typeof mergedRaw.has_dmrun_account === 'boolean'
                  ? mergedRaw.has_dmrun_account
                  : decoded.hasDmrunAccount,
              }
            : {}),
        }
      : fromClaims;
    if (!summary) return false;
    this.hubPassport = trimmed;
    try {
      this.storage?.setItem(WEB_STORE_PREFIX + HUB_PASSPORT_STORAGE_KEY, trimmed);
    } catch {
      /* ignore quota/private mode */
    }
    this.state.hubAccount = summary;
    this.state.hubByondPending = null;
    this.pushState();
    if (this.passportReturnTarget) {
      void this.tryCompletePassportReturn(trimmed);
    }
    return true;
  }

  private takePassportReturnFromLocation(): string | null {
    try {
      if (typeof window === 'undefined' || !window.location) return null;
      const params = new URLSearchParams(window.location.search);
      const raw = params.get('passport_return');
      if (!raw) return null;
      const clean = normalizePassportReturnUrl(raw);
      params.delete('passport_return');
      const nextSearch = params.toString();
      const nextUrl = window.location.pathname + (nextSearch ? `?${nextSearch}` : '') + window.location.hash;
      window.history?.replaceState?.(window.history.state, '', nextUrl);
      return clean;
    } catch {
      return null;
    }
  }

  private lookupProbeFor(address: string, webUrl?: string | null): LauncherStateSnapshot['probes'][string] | undefined {
    const keys = [
      address.trim(),
      normalizeHttpBase(address),
      webUrl?.trim() ?? '',
      webUrl ? normalizeHttpBase(webUrl) : '',
    ].filter(Boolean);
    for (const key of keys) {
      if (this.state.probes[key]) return this.state.probes[key];
      const noSlash = key.replace(/\/+$/, '');
      if (this.state.probes[noSlash]) return this.state.probes[noSlash];
      const withSlash = `${noSlash}/`;
      if (this.state.probes[withSlash]) return this.state.probes[withSlash];
    }
    return undefined;
  }

  private passportIssuerMatches(authConfig: Record<string, unknown> | null | undefined, passport: string): boolean {
    if (!authConfig || typeof authConfig !== 'object') return false;
    const rawHub = (authConfig.passportHub ?? authConfig.passport_hub) as Record<string, unknown> | null | undefined;
    if (!rawHub || typeof rawHub !== 'object' || !rawHub.enabled) return false;
    const serverIssuer = typeof rawHub.issuer === 'string' ? normalizeHttpBase(rawHub.issuer) : '';
    const decoded = decodeHubPassportSummary(passport);
    const passportIssuer = decoded?.issuer ? normalizeHttpBase(decoded.issuer) : '';
    if (serverIssuer && passportIssuer && serverIssuer !== passportIssuer) return false;
    return true;
  }

  private async tryCompletePassportReturn(passport: string): Promise<void> {
    const target = this.passportReturnTarget;
    if (!target || this.disposed) return;
    const base = normalizeHttpBase(target);
    if (!base) {
      this.passportReturnTarget = null;
      return;
    }
    try {
      const res = await this.fetchImpl(`${base}/auth/config`, { cache: 'no-store' });
      if (!res.ok) return;
      const authCfg = (await res.json()) as Record<string, unknown>;
      if (!this.passportIssuerMatches(authCfg, passport)) return;
      this.passportReturnTarget = null;
      const handoffUrl = appendPassportHandoffFragment(
        target,
        passport,
        this.resolvePageOrigin() ?? 'https://dmrun.org',
      );
      this.openUrl(handoffUrl, false);
    } catch {
      /* target server unreachable or CORS unavailable; keep user on Hub */
    }
  }

  private clearHubPassport(): void {
    this.stopHubByondPoll();
    this.hubPassport = null;
    this.state.hubAccount = null;
    this.state.hubByondPending = null;
    try {
      this.storage?.removeItem(WEB_STORE_PREFIX + HUB_PASSPORT_STORAGE_KEY);
    } catch {
      /* ignore */
    }
    this.pushState();
  }

  getHubPassport(): string | null {
    if (!this.hubPassport) return null;
    if (!decodeHubPassportSummary(this.hubPassport)) {
      this.clearHubPassport();
      return null;
    }
    return this.hubPassport;
  }

  dispose(): void {
    this.disposed = true;
    this.stopHubByondPoll();
  }

  private resolvePageOrigin(): string | null {
    if (this.explicitHubOrigin !== undefined) return this.explicitHubOrigin;
    try {
      if (typeof window !== 'undefined' && window.location) {
        const proto = window.location.protocol;
        if (proto === 'http:' || proto === 'https:') {
          return window.location.origin;
        }
      }
    } catch {
      /* ignore */
    }
    return null;
  }

  private hubApiOrigins(preferredOrigin?: string | null): string[] {
    const base = deriveHubApiOrigins(
      this.mirrors.length > 0 ? this.mirrors : this.defaultMirrors,
      this.resolvePageOrigin(),
    );
    const pref = preferredOrigin?.trim().replace(/\/+$/, '');
    if (pref && /^https?:\/\//i.test(pref)) {
      return [pref, ...base.filter((o) => o !== pref)];
    }
    return base;
  }

  private stopHubByondPoll(): void {
    if (this.hubByondPollTimer !== null) {
      clearInterval(this.hubByondPollTimer);
      this.hubByondPollTimer = null;
    }
    this.hubByondPollInFlight = false;
    this.hubByondPollSessionId = null;
  }

  private notifyAuth(message: string, isError: boolean, cooldownSecs?: number): void {
    this.app?.applyAuthFeedback({
      t: 'launcher_auth_feedback',
      message,
      isError,
      ...(typeof cooldownSecs === 'number' && cooldownSecs > 0 ? { cooldownSecs } : {}),
    });
  }

  private tHub(key: CopyKey): string {
    const loc = this.app?.getLocale() ?? 'zh-Hans';
    return resolveLocaleDict(COPY, loc)[key];
  }

  private async hubFetchJson(
    path: string,
    opts: {
      method: 'GET' | 'POST';
      body?: Record<string, unknown>;
      bearer?: string | null;
      preferredOrigin?: string | null;
    },
  ): Promise<{ ok: true; origin: string; status: number; data: Record<string, unknown> } | { ok: false; status: number; error: string; retryAfter?: number }> {
    const origins = this.hubApiOrigins(opts.preferredOrigin);
    let lastError = 'unavailable';
    let lastStatus = 0;
    for (const origin of origins) {
      try {
        const headers: Record<string, string> = {};
        if (opts.body) headers['Content-Type'] = 'application/json';
        if (opts.bearer) headers.Authorization = `Bearer ${opts.bearer}`;
        const res = await this.fetchImpl(`${origin}${path}`, {
          method: opts.method,
          headers,
          body: opts.body ? JSON.stringify(opts.body) : undefined,
          cache: 'no-store',
        });
        const data = (await res.json().catch(() => ({}))) as Record<string, unknown>;
        if (res.ok) {
          return { ok: true, origin, status: res.status, data };
        }
        lastStatus = res.status;
        const errCode = typeof data.error === 'string' && data.error.trim() ? data.error.trim() : `HTTP ${res.status}`;
        lastError = errCode;
        // Fail over to next mirror on 404 (older mirror) or 5xx upstream outages.
        if (res.status === 404 || res.status >= 500) {
          continue;
        }
        const retryAfterRaw = Number(data.retry_after ?? res.headers?.get?.('Retry-After'));
        return {
          ok: false,
          status: res.status,
          error: errCode,
          ...(Number.isFinite(retryAfterRaw) && retryAfterRaw > 0 ? { retryAfter: retryAfterRaw } : {}),
        };
      } catch (err) {
        lastError = err instanceof Error ? err.message : 'network_error';
      }
    }
    return { ok: false, status: lastStatus, error: lastError };
  }

  private startHubByondPoll(sessionId: string, origin: string, expiresAt: number): void {
    this.stopHubByondPoll();
    this.hubByondPollSessionId = sessionId;
    const pollOnce = async () => {
      if (this.disposed || this.hubByondPollSessionId !== sessionId || this.hubByondPollInFlight) return;
      if (Date.now() > expiresAt) {
        this.stopHubByondPoll();
        this.state.hubByondPending = null;
        this.pushState();
        this.notifyAuth(this.tHub('hubByondExpired'), true);
        return;
      }
      this.hubByondPollInFlight = true;
      try {
        const res = await this.fetchImpl(
          `${origin}/api/v1/auth/byond/poll?session_id=${encodeURIComponent(sessionId)}`,
          { method: 'GET', cache: 'no-store' },
        );
        if (this.disposed || this.hubByondPollSessionId !== sessionId) return;
        const data = (await res.json().catch(() => ({}))) as Record<string, unknown>;
        const status = String(data.status ?? '');
        if (status === 'verified' && typeof data.passport === 'string' && data.passport.trim()) {
          this.stopHubByondPoll();
          this.persistHubPassport(data.passport, data.claims, data.user);
          this.notifyAuth(this.tHub('hubAuthSuccess'), false);
        } else if (status === 'expired') {
          this.stopHubByondPoll();
          this.state.hubByondPending = null;
          this.pushState();
          this.notifyAuth(this.tHub('hubByondExpired'), true);
        } else if (status === 'error') {
          this.stopHubByondPoll();
          this.state.hubByondPending = null;
          this.pushState();
          const detail = typeof data.error === 'string' && data.error ? data.error : this.tHub('hubAuthFailed');
          this.notifyAuth(detail, true);
        }
      } catch {
        /* ignore transient poll error and retry on next tick */
      } finally {
        this.hubByondPollInFlight = false;
      }
    };
    this.hubByondPollTimer = setInterval(() => { void pollOnce(); }, this.hubPollIntervalMs);
  }

  private loadJson<T>(key: string, fallback: T): T {
    try {
      const raw = this.storage?.getItem(WEB_STORE_PREFIX + key);
      return raw ? (JSON.parse(raw) as T) : fallback;
    } catch {
      return fallback;
    }
  }

  private saveJson(key: string, value: unknown): void {
    try {
      this.storage?.setItem(WEB_STORE_PREFIX + key, JSON.stringify(value));
    } catch {
      /* ignore quota/private mode */
    }
  }

  private pushState(): void {
    this.app?.applyLauncherState(this.state);
  }

  async initialize(app: LauncherApp): Promise<void> {
    this.app = app;
    // Load optional packager/domain preset manifest (`/launcher-presets.json`).
    try {
      const res = await this.fetchImpl(this.presetsUrl, { cache: 'no-cache' });
      if (res.ok) {
        const preset = (await res.json()) as LauncherPresetManifest;
        if (preset.brand) this.state.presetBrand = preset.brand;
        const presetFavs = preset.favorites ?? preset.defaultServers;
        if (Array.isArray(presetFavs) && this.state.favorites.length === 0) {
          this.state.favorites = presetFavs.filter((fav) => fav && typeof fav === 'object' && !isLegacyDefaultLocalFavorite(fav));
        }
        if (Array.isArray(preset.directoryMirrors) && preset.directoryMirrors.length > 0 && !this.storage?.getItem(WEB_STORE_PREFIX + 'mirrors')) {
          this.mirrors = preset.directoryMirrors;
        }
        if (Array.isArray(preset.ssoProviders) && this.ssoProviders.length === 0) {
          this.ssoProviders = preset.ssoProviders;
        }
        if (preset.downloadMirrors) {
          app.updateReleasesBases(preset.downloadMirrors);
        }
      }
    } catch {
      /* graceful fallback when /launcher-presets.json is absent */
    }

    const savedTheme = this.loadJson<ThemeMode>('themeMode', 'dark');
    const savedLocale = normalizeLocale(this.loadJson<string>('locale', app.getLocale()), app.getLocale());
    const savedDevMode = this.loadJson<boolean>('developerMode', false);
    app.applySettingsState({
      ...defaultSettingsState(savedLocale),
      t: 'native_settings_state',
      themeMode: savedTheme,
      locale: savedLocale,
      developerMode: Boolean(savedDevMode),
      directoryMirrors: this.mirrors,
      ssoProviders: this.ssoProviders,
    });
    this.pushState();
    void this.fetchReleases();
    this.refreshDirectory(this.mirrors[0]);

    const returnTarget = this.takePassportReturnFromLocation();
    if (returnTarget) {
      this.passportReturnTarget = returnTarget;
      const existing = this.getHubPassport();
      if (existing) {
        void this.tryCompletePassportReturn(existing);
      } else {
        app.openAuthModal('');
      }
    }
  }

  private async fetchReleases(): Promise<void> {
    if (!this.app) return;
    const candidates = buildReleaseManifestUrls(
      this.releasesUrl,
      this.mirrors.length > 0 ? this.mirrors : this.defaultMirrors,
    );
    for (const url of candidates) {
      try {
        const res = await this.fetchImpl(url, { cache: 'no-cache' });
        if (!res.ok || (typeof res.status === 'number' && res.status !== 200)) continue;
        const data = await res.json();
        if (!isValidReleasesManifest(data)) continue;
        this.app.applyReleasesManifest(data);
        return;
      } catch {
        /* try next failover mirror */
      }
    }
  }

  launchGame(opts: { address: string; webUrl?: string | null; title?: string; viaProtocol?: boolean }): void {
    const trimmed = opts.address.trim();
    if (!trimmed) return;
    const norm = normalizeHttpBase(trimmed) || trimmed;
    this.state.recentAddresses = [norm, ...this.state.recentAddresses.filter((a) => a !== norm)].slice(0, 12);
    this.saveJson('recents', this.state.recentAddresses);
    this.pushState();

    if (opts.viaProtocol || /^dmrun:\/\//i.test(trimmed)) {
      const target = /^dmrun:\/\//i.test(trimmed)
        ? trimmed
        : buildDmrunProtocolUrl(norm, opts.title);
      this.openUrl(target, false);
      return;
    }
    const browserTarget = resolveServerWebUrl(trimmed, opts.webUrl);
    if (browserTarget) {
      const passport = this.getHubPassport();
      const probe = this.lookupProbeFor(trimmed, browserTarget);
      const authCfg = probe?.authConfig as Record<string, unknown> | null | undefined;
      const finalUrl = passport && this.passportIssuerMatches(authCfg, passport)
        ? appendPassportHandoffFragment(
            browserTarget,
            passport,
            this.resolvePageOrigin() ?? 'https://dmrun.org',
          )
        : browserTarget;
      this.openUrl(finalUrl, true);
      return;
    }
    this.openUrl(buildDmrunProtocolUrl(norm, opts.title), false);
  }

  probeServer(address: string): void {
    const base = normalizeHttpBase(address);
    if (!base || /^byond:\/\//i.test(base)) {
      this.state.probes[address] = {
        online: false,
        error: 'BYOND protocol probing requires the DMRun Desktop Client.',
      };
      this.pushState();
      return;
    }
    const t0 = performance.now();
    void (async () => {
      try {
        const [statusRes, authRes] = await Promise.all([
          this.fetchImpl(`${base}/status`, { cache: 'no-store' }),
          this.fetchImpl(`${base}/auth/config`, { cache: 'no-store' }).catch(() => null),
        ]);
        const rttMs = Math.max(1, Math.round(performance.now() - t0));
        if (!statusRes.ok) throw new Error(`HTTP ${statusRes.status}`);
        const st = (await statusRes.json()) as Record<string, unknown>;
        const authConfig = authRes && authRes.ok ? await authRes.json() : null;
        this.state.probes[base] = {
          online: true,
          rttMs,
          name: typeof st.name === 'string' ? st.name : null,
          players: typeof st.players === 'number' ? st.players : null,
          tagline: typeof st.tagline === 'string' ? st.tagline : null,
          bannerUrl: typeof st.banner_url === 'string' ? st.banner_url : (typeof st.bannerUrl === 'string' ? st.bannerUrl : null),
          codebase: typeof st.codebase === 'string' ? st.codebase : null,
          language: typeof st.language === 'string' ? st.language : null,
          tags: Array.isArray(st.tags) ? st.tags.map(String) : [],
          authConfig,
        };
      } catch (err) {
        this.state.probes[base] = {
          online: false,
          error: err instanceof Error ? err.message : 'Unreachable',
        };
      }
      this.pushState();
    })();
  }

  refreshDirectory(mirror?: string): void {
    const candidates = mirror ? [mirror, ...this.mirrors.filter((m) => m !== mirror)] : [...this.mirrors];
    if (candidates.length === 0) candidates.push(...DEFAULT_MIRRORS);
    this.state.directory = {
      ...this.state.directory,
      loading: true,
      error: null,
      activeMirror: candidates[0],
    };
    this.pushState();

    void (async () => {
      let lastError = 'Directory unreachable';
      for (const url of candidates) {
        try {
          const res = await this.fetchImpl(url, { cache: 'no-store' });
          if (!res.ok) {
            lastError = `HTTP ${res.status}`;
            continue;
          }
          const json = (await res.json()) as Record<string, unknown>;
          const rawServers = Array.isArray(json.servers) ? json.servers : [];
          const servers: DirectoryServerItem[] = rawServers
            .filter((s): s is Record<string, unknown> => !!s && typeof s === 'object')
            .map((s) => ({
              id: String(s.id ?? s.address ?? ''),
              name: String(s.name ?? s.address ?? 'DMRun Server'),
              address: String(s.address ?? ''),
              webUrl: (s.web_url ?? s.webUrl ?? null) as string | null,
              tagline: (s.tagline ?? null) as string | null,
              bannerUrl: (s.banner_url ?? s.bannerUrl ?? null) as string | null,
              codebase: (s.codebase ?? null) as string | null,
              language: (s.language ?? null) as string | null,
              tags: Array.isArray(s.tags) ? s.tags.map(String) : [],
              players: Number(s.players ?? 0),
              maxPlayers: s.max_players !== undefined ? Number(s.max_players) : (s.maxPlayers !== undefined ? Number(s.maxPlayers) : undefined),
              authMode: (s.auth_mode ?? s.authMode) as string | undefined,
              pubkeyAuth: Boolean(s.pubkey_auth ?? s.pubkeyAuth ?? false),
              ssoLabel: (s.sso_label ?? s.ssoLabel ?? null) as string | null,
              online: s.online !== false,
              lastSeenMs: Number(s.last_seen_ms ?? s.lastSeenMs ?? 0) || undefined,
            }))
            .filter((s) => s.address.length > 0);
          const rawMirrors = Array.isArray(json.mirrors) ? json.mirrors : [];
          const discoveredMirrors: DiscoveredMirrorItem[] = rawMirrors
            .filter((m): m is Record<string, unknown> => !!m && typeof m === 'object' && typeof m.url === 'string')
            .map((m) => ({
              url: String(m.url),
              operator: typeof m.operator === 'string' ? m.operator : undefined,
              region: typeof m.region === 'string' ? m.region : undefined,
              lastVerifiedMs: Number(m.last_verified_ms ?? m.lastVerifiedMs ?? 0) || undefined,
            }));
          this.state.directory = {
            loading: false,
            activeMirror: url,
            error: null,
            servers,
            discoveredMirrors,
          };
          this.pushState();
          // Warm-probe online web-playable stations so passport_hub eligibility is known
          // synchronously when the player clicks "Play in Browser" (zero popup-blocker delay).
          let warmed = 0;
          for (const srv of servers) {
            if (warmed >= 8) break;
            if (!srv.online) continue;
            const webTarget = resolveServerWebUrl(srv.address, srv.webUrl);
            if (!webTarget) continue;
            const normAddr = normalizeHttpBase(webTarget);
            if (!normAddr || this.state.probes[normAddr]) continue;
            warmed += 1;
            this.probeServer(normAddr);
          }
          return;
        } catch (err) {
          lastError = err instanceof Error ? err.message : 'Network error';
        }
      }
      this.state.directory = {
        ...this.state.directory,
        loading: false,
        error: lastError,
      };
      this.pushState();
    })();
  }

  saveFavorite(item: { name: string; address: string; description?: string }): void {
    const norm = normalizeHttpBase(item.address) || item.address.trim();
    if (!norm) return;
    const entry: FavoriteServerItem = {
      name: item.name.trim() || norm,
      address: norm,
      description: (item.description ?? '').trim(),
    };
    const idx = this.state.favorites.findIndex((f) => normalizeHttpBase(f.address) === norm);
    if (idx >= 0) this.state.favorites[idx] = { ...this.state.favorites[idx], ...entry };
    else this.state.favorites = [...this.state.favorites, entry];
    this.saveJson('favorites', this.state.favorites);
    this.pushState();
  }

  removeFavorite(address: string): void {
    const norm = normalizeHttpBase(address) || address.trim();
    this.state.favorites = this.state.favorites.filter((f) => normalizeHttpBase(f.address) !== norm);
    this.saveJson('favorites', this.state.favorites);
    this.pushState();
  }

  startSso(opts: { address: string }): void {
    const base = normalizeHttpBase(opts.address);
    if (base) this.openUrl(base, true);
  }

  cancelSso(): void {
    this.state.ssoPending = null;
    this.pushState();
  }

  logoutSso(address: string): void {
    if (!address) {
      this.state.sessions = {};
      this.pushState();
      return;
    }
    const base = normalizeHttpBase(address);
    for (const key of Object.keys(this.state.sessions)) {
      if (key === address || (base && (key === base || key === `${base}/` || normalizeHttpBase(key) === base))) {
        delete this.state.sessions[key];
      }
    }
    this.pushState();
  }

  submitAuth(payload: Record<string, unknown>): void {
    const kind = String(payload.kind ?? '');
    if (kind === 'hub_byond_cancel') {
      this.stopHubByondPoll();
      this.state.hubByondPending = null;
      this.pushState();
      return;
    }
    if (kind === 'hub_logout') {
      this.clearHubPassport();
      this.notifyAuth(this.tHub('hubLoggedOut'), false);
      return;
    }
    if (kind === 'hub_byond_start') {
      const mode: 'login' | 'link' = payload.mode === 'link' ? 'link' : 'login';
      const bearer = mode === 'link' ? this.getHubPassport() : null;
      if (mode === 'link' && !bearer) {
        this.notifyAuth(this.tHub('hubAuthFailed'), true);
        return;
      }
      this.stopHubByondPoll();
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/byond/start', {
          method: 'POST',
          body: { mode },
          bearer,
        });
        if (this.disposed) return;
        if (!res.ok) {
          this.notifyAuth(res.error || this.tHub('hubAuthFailed'), true);
          return;
        }
        const sessionId = String(res.data.session_id ?? '').trim();
        const byondUrl = String(res.data.byond_url ?? '').trim();
        const expiresIn = Math.max(30, Number(res.data.expires_in ?? 300) || 300);
        if (!sessionId || !/^byond:\/\//i.test(byondUrl)) {
          this.notifyAuth(this.tHub('hubAuthFailed'), true);
          return;
        }
        const expiresAt = Date.now() + expiresIn * 1000;
        this.state.hubByondPending = {
          sessionId,
          mode,
          byondUrl,
          hubOrigin: res.origin,
          expiresAt,
        };
        this.pushState();
        this.openUrl(byondUrl, false);
        this.startHubByondPoll(sessionId, res.origin, expiresAt);
      })();
      return;
    }
    if (kind === 'hub_byond_redeem') {
      const code = String(payload.code ?? '').trim();
      if (!code) return;
      const mode: 'login' | 'link' = payload.mode === 'link'
        ? 'link'
        : (this.state.hubByondPending?.mode ?? 'login');
      const bearer = mode === 'link' ? this.getHubPassport() : null;
      const preferredOrigin = this.state.hubByondPending?.hubOrigin ?? null;
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/byond/redeem', {
          method: 'POST',
          body: { code, mode },
          bearer,
          preferredOrigin,
        });
        if (this.disposed) return;
        if (!res.ok || typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(!res.ok ? res.error : this.tHub('hubAuthFailed'), true);
          return;
        }
        this.stopHubByondPoll();
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubAuthSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_send_code') {
      const email = String(payload.email ?? '').trim();
      const rawPurpose = String(payload.purpose ?? 'register');
      const purpose = rawPurpose === 'bind' || rawPurpose === 'reset' ? rawPurpose : 'register';
      if (!email) return;
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/send-code', {
          method: 'POST',
          body: { email, purpose },
        });
        if (this.disposed) return;
        if (!res.ok) {
          this.notifyAuth(res.error || this.tHub('hubAuthFailed'), true, res.retryAfter);
          return;
        }
        const cooldown = Number(res.data.cooldown ?? 60) || 60;
        this.notifyAuth(this.tHub('hubCodeSent'), false, cooldown);
      })();
      return;
    }
    if (kind === 'hub_bind_dmrun') {
      const bearer = this.getHubPassport();
      if (!bearer) {
        this.notifyAuth(this.tHub('hubAuthFailed'), true);
        return;
      }
      const email = String(payload.email ?? '').trim();
      const code = String(payload.code ?? '').trim();
      const password = String(payload.password ?? '');
      const key = typeof payload.key === 'string' && payload.key.trim() ? payload.key.trim() : undefined;
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/byond/bind-dmrun', {
          method: 'POST',
          body: { email, code, password, ...(key ? { key } : {}) },
          bearer,
        });
        if (this.disposed) return;
        if (!res.ok || typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(!res.ok ? res.error : this.tHub('hubAuthFailed'), true);
          return;
        }
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubBindSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_email_login') {
      const email = String(payload.email ?? '').trim();
      const password = String(payload.password ?? '');
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/login', {
          method: 'POST',
          body: { email, password },
        });
        if (this.disposed) return;
        if (!res.ok || typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(!res.ok ? res.error : this.tHub('hubAuthFailed'), true);
          return;
        }
        this.stopHubByondPoll();
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubAuthSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_email_register') {
      const email = String(payload.email ?? '').trim();
      const code = String(payload.code ?? '').trim();
      const key = String(payload.key ?? '').trim();
      const password = String(payload.password ?? '');
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/register', {
          method: 'POST',
          body: { email, code, key, password },
        });
        if (this.disposed) return;
        if (!res.ok || typeof res.data.passport !== 'string' || !res.data.passport.trim()) {
          this.notifyAuth(!res.ok ? res.error : this.tHub('hubAuthFailed'), true);
          return;
        }
        this.stopHubByondPoll();
        this.persistHubPassport(res.data.passport, res.data.claims, res.data.user);
        this.notifyAuth(this.tHub('hubAuthSuccess'), false);
      })();
      return;
    }
    if (kind === 'hub_reset_password') {
      const email = String(payload.email ?? '').trim();
      const code = String(payload.code ?? '').trim();
      const password = String(payload.password ?? '');
      void (async () => {
        const res = await this.hubFetchJson('/api/v1/auth/reset-password', {
          method: 'POST',
          body: { email, code, new_password: password },
        });
        if (this.disposed) return;
        if (!res.ok) {
          this.notifyAuth(res.error || this.tHub('hubAuthFailed'), true);
          return;
        }
        this.notifyAuth(this.tHub('hubAuthSuccess'), false);
      })();
      return;
    }
    const address = String(payload.address ?? '');
    if (address) this.openUrl(normalizeHttpBase(address) || address, true);
  }

  scanLocal(): void {
    /* Not available in browser Web mode */
  }

  runLocalDme(): void {
    /* Not available in browser Web mode */
  }

  stopLocalDme(): void {
    /* Not available in browser Web mode */
  }

  openStudioProtocol(persona: StudioPersona): void {
    this.openUrl(buildDmrunStudioProtocolUrl(persona), false);
  }

  async probeStudio(url: string, token?: string): Promise<{ ok: boolean; error?: string; count?: number }> {
    const base = normalizeHttpBase(url);
    if (!base || !/^https?:\/\//i.test(base)) {
      return { ok: false, error: 'Invalid URL' };
    }
    try {
      const headers: Record<string, string> = {};
      if (token?.trim()) headers.Authorization = `Bearer ${token.trim()}`;
      const res = await this.fetchImpl(`${base}/api/v1/instances`, { headers, cache: 'no-store' });
      if (!res.ok) return { ok: false, error: `HTTP ${res.status}` };
      let count = 0;
      try {
        const raw = (await res.json()) as { instances?: unknown[] } | unknown[];
        count = Array.isArray(raw) ? raw.length : (Array.isArray(raw?.instances) ? raw.instances.length : 0);
      } catch {
        /* 200 OK without JSON body is still reachable */
      }
      this.state.studio.remoteUrl = base;
      this.saveJson('remoteStudioUrl', base);
      this.pushState();
      return { ok: true, count };
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : 'Network error' };
    }
  }

  openStudio(opts: { persona: StudioPersona; remoteUrl?: string; remoteToken?: string }): void {
    const rawUrl = (opts.remoteUrl ?? this.state.studio.remoteUrl ?? '').trim();
    const base = rawUrl ? normalizeHttpBase(rawUrl) : '';
    if (!base) {
      this.app?.openStudioModal(opts.persona);
      return;
    }
    void this.probeStudio(base, opts.remoteToken).then((probe) => {
      if (probe.ok) {
        this.openUrl(buildStudioRemoteUrl(base, opts.persona, opts.remoteToken), true);
        this.app?.notifyStudioOpened();
      } else {
        this.app?.openStudioModal(opts.persona, {
          initialUrl: base,
          initialToken: opts.remoteToken,
          error: probe.error || 'Unreachable',
        });
      }
    });
  }

  refreshStudio(opts: { remoteUrl?: string; remoteToken?: string }): void {
    const remoteUrl = normalizeHttpBase(opts.remoteUrl || '');
    if (!remoteUrl) return;
    this.state.studio.remoteUrl = remoteUrl;
    this.saveJson('remoteStudioUrl', remoteUrl);
    this.state.studio.fleet = { ...this.state.studio.fleet, remote: true, loading: true, error: null };
    this.pushState();
    void (async () => {
      try {
        const headers: Record<string, string> = {};
        if (opts.remoteToken) headers.Authorization = `Bearer ${opts.remoteToken}`;
        const res = await this.fetchImpl(`${remoteUrl}/api/v1/instances`, { headers, cache: 'no-store' });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const raw = (await res.json()) as { instances?: Record<string, unknown>[] } | Record<string, unknown>[];
        const list = Array.isArray(raw) ? raw : (Array.isArray(raw.instances) ? raw.instances : []);
        this.state.studio.fleet = {
          remote: true,
          loading: false,
          error: null,
          instances: list.map((it) => {
            const runtime = (it.runtime && typeof it.runtime === 'object' ? it.runtime : null) as Record<string, unknown> | null;
            const telemetry = (runtime?.telemetry && typeof runtime.telemetry === 'object' ? runtime.telemetry : null) as Record<string, unknown> | null;
            const stateStr = String(runtime?.state ?? it.state ?? (it.online ? 'running' : 'stopped'));
            return {
              id: String(it.id ?? it.name ?? ''),
              name: String(it.name ?? 'instance'),
              state: stateStr,
              online: Boolean(it.online ?? stateStr === 'running'),
              branch: typeof it.branch === 'string' ? it.branch : undefined,
              commit: typeof (runtime?.git_commit ?? it.commit) === 'string' ? String(runtime?.git_commit ?? it.commit) : null,
              players: Number(telemetry?.players ?? it.players ?? 0),
              httpPort: Number(it.httpPort ?? it.http_port ?? 8380),
              connectUrl: String(it.connectUrl ?? it.connect_url ?? remoteUrl),
              pendingDeploy: Boolean(it.pendingDeploy ?? it.pending_deploy ?? false),
              activeTestMerges: Number(it.activeTestMerges ?? it.active_test_merges ?? 0),
            };
          }),
        };
      } catch (err) {
        this.state.studio.fleet = {
          remote: true,
          loading: false,
          error: err instanceof Error ? err.message : 'Failed to load fleet',
          instances: [],
        };
      }
      this.pushState();
    })();
  }

  openExternal(url: string): void {
    this.openUrl(url, true);
  }

  updateSettings(patch: Record<string, unknown>): void {
    if (patch.themeMode === 'dark' || patch.themeMode === 'light' || patch.themeMode === 'system') {
      this.saveJson('themeMode', patch.themeMode);
    }
    if (typeof patch.locale === 'string' && patch.locale.trim()) {
      this.saveJson('locale', normalizeLocale(patch.locale));
    }
    if (typeof patch.developerMode === 'boolean') {
      this.saveJson('developerMode', patch.developerMode);
    }
  }

  saveSsoProviders(providers: SsoProviderConfig[]): void {
    this.ssoProviders = providers;
    this.saveJson('ssoProviders', providers);
  }

  saveDirectoryMirrors(mirrors: string[], restoreDefaults?: boolean): void {
    this.mirrors = restoreDefaults ? [...this.defaultMirrors] : [...mirrors];
    this.saveJson('mirrors', this.mirrors);
    this.refreshDirectory(this.mirrors[0]);
  }
}

export class LauncherApp {
  readonly doc: Document;
  readonly win: Window;
  readonly root: HTMLDivElement;
  readonly adapter: LauncherHostAdapter;
  private readonly settingsOverlay?: SettingsOverlay;
  private readonly options: LauncherAppOptions;
  private readonly listeners: AbortController;

  private tab: LauncherTab = 'home';
  private studioSubView: 'hub' | 'local' | 'host' = 'hub';
  private locale: Locale;
  private themeMode: ThemeMode;
  private readonly detectedOs: DetectedOs;
  private readonly cachedBridgeToken: string;
  private windowMaximized = false;
  private state: LauncherStateSnapshot = defaultLauncherState();
  private updaterState: UpdaterStateMsg | null = null;
  private updaterDeltaMeta: { isDelta: boolean; fullTotalBytes: number | null } = {
    isDelta: false,
    fullTotalBytes: null,
  };
  private updaterBannerDismissed = false;
  private initialTabApplied = false;
  private ssoProviders: SsoProviderConfig[] = [];
  private directoryMirrors: string[] = [...DEFAULT_MIRRORS];
  private releases: ReleasesState;
  private embeddedStudio: {
    url: string;
    persona: StudioPersona;
    title: string;
    rawUrl?: string;
    loading: boolean;
    returnTab: LauncherTab;
    returnSubView: 'hub' | 'host';
  } | null = null;

  // UI view state
  private selectedAddress = '';
  private directAddress = '';
  private sitesFilter: SitesFilter = 'all';
  private sitesSearch = '';
  private addingStation = false;
  private localPort = 8380;
  private localLenient = true;
  private hostFleetRemote = false;
  private remoteStudioUrl = '';
  private remoteStudioToken = '';
  private workspaceInput = '';

  // Home Hero carousel auto-rotation state
  private readonly heroRotateIntervalMs: number;
  private heroRotateTimer: ReturnType<typeof setInterval> | null = null;
  private heroRotationPaused = false;
  private heroUserPinned = false;
  private disposed = false;

  // Titlebar dropdown popovers & Modals
  private openMenu: 'locale' | 'theme' | null = null;
  private authModalAddress: string | null = null;
  private authTab: 'keypair' | 'email' | 'token' = 'keypair';
  private authEmailMode: 'login' | 'register' | 'reset' = 'login';
  private authEmailScope: 'hub' | 'server' = 'server';
  private authEmailDraft = '';
  private hubBindFormOpen = false;
  private hubBindEmail = '';
  private hubBindCode = '';
  private hubBindPassword = '';
  private hubBindKey = '';
  private hubFallbackCode = '';
  private authFeedback: { text: string; isError: boolean } | null = null;
  private lastAuthSubmitKind: string | null = null;
  private authCooldownUntil = 0;
  private quickOpen = false;
  private quickQuery = '';
  private dossierAddress: string | null = null;
  private addStationModalOpen = false;
  private changelogModalOpen = false;
  private studioModalPersona: StudioPersona | null = null;
  private studioModalUrl = 'http://127.0.0.1:8394';
  private studioModalToken = '';
  private studioModalBusy = false;
  private studioModalError: string | null = null;

  // Containers
  private readonly barEl: HTMLElement;
  private readonly updaterBannerEl: HTMLElement;
  private readonly bodyEl: HTMLElement;
  private readonly studioEmbedEl: HTMLElement;
  private readonly modalBackEl: HTMLDivElement;
  private readonly toastEl: HTMLDivElement;
  private toastTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(options: LauncherAppOptions) {
    this.options = options;
    this.doc = options.doc ?? document;
    this.win = this.doc.defaultView ?? window;
    this.adapter = options.adapter;
    this.settingsOverlay = options.settingsOverlay;
    this.locale = normalizeLocale(options.locale, 'zh-Hans');
    this.themeMode = options.themeMode ?? 'dark';
    this.detectedOs = options.detectedOs ?? detectUserOs();
    this.heroRotateIntervalMs =
      typeof options.heroRotateIntervalMs === 'number' &&
      Number.isFinite(options.heroRotateIntervalMs) &&
      options.heroRotateIntervalMs >= 0
        ? options.heroRotateIntervalMs
        : HERO_ROTATE_INTERVAL_MS;
    this.cachedBridgeToken = this.extractBridgeTokenFromWindow();
    this.releases = defaultReleasesState(this.locale);
    const AbortCtor = (this.win as unknown as { AbortController?: typeof AbortController }).AbortController ?? AbortController;
    this.listeners = new AbortCtor();

    this.doc.documentElement.lang = this.locale;
    applyThemeMode(this.doc, this.themeMode);

    // Real-time OS color-scheme sync when following system theme.
    try {
      const mql = this.win.matchMedia?.('(prefers-color-scheme: light)');
      if (mql) {
        const onSchemeChange = () => {
          if (this.themeMode !== 'system') return;
          applyThemeMode(this.doc, 'system');
          this.renderTitlebar();
          this.syncEmbeddedStudioContext();
        };
        if (typeof mql.addEventListener === 'function') {
          mql.addEventListener('change', onSchemeChange, { signal: this.listeners.signal });
        } else {
          const legacy = mql as MediaQueryList & {
            addListener?: (fn: () => void) => void;
            removeListener?: (fn: () => void) => void;
          };
          if (typeof legacy.addListener === 'function') {
            legacy.addListener(onSchemeChange);
            this.listeners.signal.addEventListener('abort', () => legacy.removeListener?.(onSchemeChange), { once: true });
          }
        }
      }
    } catch {
      /* matchMedia unavailable in minimal test DOMs */
    }

    this.root = this.doc.createElement('div');
    this.root.className = 'dm-launcher-root';
    this.root.dataset.launcherHost = this.adapter.mode;

    this.barEl = this.doc.createElement('header');
    this.barEl.id = 'dm-launcher-bar';
    this.barEl.className = 'dm-lbar';

    this.updaterBannerEl = this.doc.createElement('div');
    this.updaterBannerEl.id = 'dm-update-banner';
    this.updaterBannerEl.className = 'dm-update-banner';
    this.updaterBannerEl.setAttribute('role', 'status');
    this.updaterBannerEl.setAttribute('aria-live', 'polite');
    this.updaterBannerEl.hidden = true;

    this.bodyEl = this.doc.createElement('main');
    this.bodyEl.className = 'dm-lbody';

    this.studioEmbedEl = this.doc.createElement('section');
    this.studioEmbedEl.id = 'dm-studio-embed';
    this.studioEmbedEl.className = 'dm-studio-embed';
    this.studioEmbedEl.hidden = true;

    this.modalBackEl = this.doc.createElement('div');
    this.modalBackEl.className = 'dm-modal-back';
    this.modalBackEl.setAttribute('aria-hidden', 'true');
    this.modalBackEl.addEventListener('pointerdown', (e) => {
      if (e.target === this.modalBackEl) this.closeModals();
    }, { signal: this.listeners.signal });

    this.toastEl = this.doc.createElement('div');
    this.toastEl.className = 'dm-ltoast';
    this.toastEl.setAttribute('role', 'status');
    this.toastEl.setAttribute('aria-live', 'polite');

    this.root.append(this.barEl, this.updaterBannerEl, this.bodyEl, this.studioEmbedEl, this.modalBackEl, this.toastEl);
    options.mount.append(this.root);

    this.doc.addEventListener('pointerdown', (e) => {
      if (!this.openMenu) return;
      if ((e.target as Element | null)?.closest('.dm-lbar-menu-wrap')) return;
      this.openMenu = null;
      this.renderTitlebar();
    }, { signal: this.listeners.signal });

    this.win.addEventListener('keydown', (e) => {
      // Only handle launcher shortcuts when launcher is visible.
      if (!this.isVisible()) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        this.openQuickConnect();
        return;
      }
      if (e.key === 'Escape') {
        if (this.openMenu !== null) {
          e.preventDefault();
          this.openMenu = null;
          this.renderTitlebar();
          return;
        }
        if (this.hasOpenModal()) {
          e.preventDefault();
          this.closeModals();
        }
        return;
      }
      const target = (e.composedPath?.()[0] ?? e.target) as Element | null;
      const inEditable = !!target?.closest?.('input, textarea, select, [contenteditable]:not([contenteditable="false"])');
      const code = e.code || e.key || '';
      const keyLower = (e.key || '').toLowerCase();
      if (code === 'F3' || code === 'F5' || code === 'F7' ||
          (e.altKey && !e.ctrlKey && !e.metaKey && (code === 'ArrowLeft' || code === 'ArrowRight' || e.key === 'ArrowLeft' || e.key === 'ArrowRight')) ||
          ((e.ctrlKey || e.metaKey) && !e.altKey && (
            /^(?:Key[BDEFGHJKLNOPRSTUW])$/.test(code) || (!code && keyLower.length === 1 && 'bdefghjklnoprstuw'.includes(keyLower)) ||
            (!inEditable && (/^(?:Key[AQVXYZ])$/.test(code) || (!code && keyLower.length === 1 && 'aqvxyz'.includes(keyLower))))
          ))) {
        e.preventDefault();
      }
    }, { signal: this.listeners.signal });

    this.doc.addEventListener('dragover', (e) => {
      if (this.isVisible()) e.preventDefault();
    }, { signal: this.listeners.signal });
    this.doc.addEventListener('drop', (e) => {
      if (this.isVisible()) e.preventDefault();
    }, { signal: this.listeners.signal });

    this.win.addEventListener('message', (ev: MessageEvent) => {
      if (!this.embeddedStudio) return;
      const origin = this.win.location?.origin;
      if (!origin || origin === 'null' || ev.origin !== origin) return;
      const frame = this.studioEmbedEl.querySelector<HTMLIFrameElement>('#dm-studio-embed-frame');
      if (frame?.contentWindow && ev.source !== frame.contentWindow) return;
      const data = ev.data as Record<string, unknown> | null;
      if (!data || typeof data !== 'object') return;
      if (data.type === 'dmrun-studio-ready') {
        this.embeddedStudio.loading = false;
        const loadingEl = this.studioEmbedEl.querySelector<HTMLElement>('#dm-studio-embed-loading');
        if (loadingEl) loadingEl.hidden = true;
        this.syncEmbeddedStudioContext();
      } else if (data.type === 'dmrun-studio-launch-game' && typeof data.address === 'string' && data.address.trim()) {
        this.adapter.launchGame({
          address: data.address.trim(),
          title: typeof data.title === 'string' ? data.title : undefined,
        });
      }
    }, { signal: this.listeners.signal });

    this.render();
    void this.adapter.initialize?.(this);
  }

  private extractBridgeTokenFromWindow(): string {
    try {
      const search = this.win.location?.search ?? '';
      if (search) {
        const sp = new URLSearchParams(search);
        const fromQuery = (sp.get('dmrun_tok') || sp.get('token') || '').trim();
        if (fromQuery) return fromQuery;
      }
    } catch {
      /* ignore opaque/invalid location */
    }
    try {
      const cookies = this.doc.cookie || '';
      const port = this.win.location?.port || '';
      const names = port ? [`dmrun_tok_${port}`, 'dmrun_tok'] : ['dmrun_tok'];
      for (const name of names) {
        const re = new RegExp(`(?:^|;\\s*)${name}=([^;]+)`);
        const m = re.exec(cookies);
        if (m?.[1]) return decodeURIComponent(m[1].trim());
      }
    } catch {
      /* ignore cookie access failure */
    }
    return '';
  }

  private readBridgeToken(): string {
    return this.cachedBridgeToken || this.extractBridgeTokenFromWindow();
  }

  private decorateStudioProxyUrl(rawUrl: string): string {
    const trimmed = rawUrl.trim();
    if (!trimmed) return trimmed;
    try {
      const baseHref = this.win.location?.href && /^https?:/i.test(this.win.location.href)
        ? this.win.location.href
        : 'http://127.0.0.1/';
      const parsed = new URL(trimmed, baseHref);
      if (!parsed.pathname.startsWith('/studio-proxy')) {
        return trimmed;
      }
      parsed.searchParams.set('embed', '1');
      parsed.searchParams.set('theme', resolveEffectiveTheme(this.themeMode, this.win));
      parsed.searchParams.set('lang', this.locale);
      const winOrigin = this.win.location?.origin;
      const isSameOrigin = trimmed.startsWith('/') || (!!winOrigin && winOrigin !== 'null' && parsed.origin === winOrigin);
      if (isSameOrigin && !parsed.searchParams.has('dmrun_tok')) {
        const tok = this.readBridgeToken();
        if (tok) parsed.searchParams.set('dmrun_tok', tok);
      }
      return parsed.toString();
    } catch {
      return trimmed;
    }
  }

  private syncEmbeddedStudioContext(): void {
    if (!this.embeddedStudio) return;
    const frame = this.studioEmbedEl.querySelector<HTMLIFrameElement>('#dm-studio-embed-frame');
    const targetWin = frame?.contentWindow;
    const origin = this.win.location?.origin;
    if (!targetWin || !origin || origin === 'null') return;
    try {
      const parsed = new URL(this.embeddedStudio.url, this.win.location.href);
      if (parsed.origin !== origin) return;
      targetWin.postMessage({
        type: 'dmrun-studio-sync',
        theme: resolveEffectiveTheme(this.themeMode, this.win),
        lang: this.locale,
      }, origin);
    } catch {
      /* ignore postMessage failure */
    }
  }

  private isVisible(): boolean {
    if (this.adapter.mode === 'web') return true;
    return this.doc.body.dataset.nativeMode === 'launcher';
  }

  private t(key: CopyKey): string {
    return resolveLocaleDict(COPY, this.locale)[key];
  }

  private formatPlayersCount(count: number): string {
    const unit = count === 1 ? this.t('playerCountSingle') : this.t('playersCountUnit');
    return `${count} ${unit}`;
  }

  getLocale(): Locale {
    return this.locale;
  }

  getTab(): LauncherTab {
    return this.tab;
  }

  getStudioSubView(): 'hub' | 'local' | 'host' {
    return this.studioSubView;
  }

  openStudioSubView(subView: 'hub' | 'local' | 'host'): void {
    const targetTab: LauncherTab = this.adapter.mode === 'web' ? 'features' : 'studio';
    if (this.embeddedStudio) this.closeEmbeddedStudio();
    this.tab = targetTab;
    this.studioSubView = subView;
    if (this.adapter.mode === 'native') {
      if (subView === 'local' && this.state.local.entries.length === 0) {
        this.adapter.scanLocal({});
      } else if (subView === 'host' && !this.hostFleetRemote && this.state.studio.fleet.instances.length === 0 && !this.state.studio.fleet.loading) {
        this.adapter.refreshStudio({ workspace: this.workspaceInput || this.state.studio.workspace, remote: false });
      }
    }
    this.render();
  }

  selectTab(tab: LauncherTab): void {
    const isHostAlias = tab === 'host';
    const resolved: LauncherTab = this.adapter.mode === 'web'
      ? (tab === 'download' ? 'download' : (tab === 'features' || tab === 'studio' || isHostAlias) ? 'features' : 'home')
      : (tab === 'download' ? 'home' : (tab === 'features' || tab === 'studio' || isHostAlias) ? 'studio' : tab);
    const nextSubView: 'hub' | 'local' | 'host' = isHostAlias
      ? 'host'
      : (resolved === 'studio' || resolved === 'features')
        ? 'hub'
        : this.studioSubView;
    const hadEmbed = this.embeddedStudio !== null;
    if (hadEmbed) this.closeEmbeddedStudio();
    const tabChanged = this.tab !== resolved;
    const subChanged = this.studioSubView !== nextSubView;
    if (!tabChanged && !subChanged) {
      if (hadEmbed) this.renderTitlebar();
      return;
    }
    this.tab = resolved;
    this.studioSubView = nextSubView;
    if (isHostAlias && this.adapter.mode === 'native') {
      if (this.state.local.entries.length === 0) this.adapter.scanLocal({});
      if (!this.hostFleetRemote && this.state.studio.fleet.instances.length === 0 && !this.state.studio.fleet.loading) {
        this.adapter.refreshStudio({ workspace: this.workspaceInput || this.state.studio.workspace, remote: false });
      }
    }
    this.render();
  }

  getDetectedOs(): DetectedOs {
    return this.detectedOs;
  }

  getEmbeddedStudio(): { url: string; persona: StudioPersona; title: string; rawUrl?: string } | null {
    if (!this.embeddedStudio) return null;
    const { url, persona, title, rawUrl } = this.embeddedStudio;
    return { url, persona, title, rawUrl };
  }

  openEmbeddedStudio(msg: Pick<StudioEmbedOpenMsg, 'url' | 'persona' | 'title' | 'rawUrl'>): void {
    const rawTarget = (msg.url || '').trim();
    if (!/^https?:\/\//i.test(rawTarget) && !rawTarget.startsWith('/')) return;
    const decoratedUrl = this.decorateStudioProxyUrl(rawTarget);
    const rawPersona = String(msg.persona ?? 'developer').toLowerCase();
    const persona: StudioPersona = rawPersona === 'dmi' || rawPersona === 'gags' || rawPersona === 'dmm' || rawPersona === 'operator'
      ? rawPersona
      : 'developer';
    const returnTab: LauncherTab = this.adapter.mode === 'web' ? 'features' : 'studio';
    const returnSubView: 'hub' | 'host' = persona === 'operator' ? 'host' : 'hub';
    const title = msg.title?.trim() || this.studioPersonaTitle(persona);
    const prevUrl = this.embeddedStudio?.url;
    this.closeModals();
    this.stopHeroRotation();
    this.tab = returnTab;
    this.studioSubView = returnSubView;
    this.embeddedStudio = {
      url: decoratedUrl,
      persona,
      title,
      rawUrl: msg.rawUrl?.trim() || undefined,
      loading: prevUrl !== decoratedUrl,
      returnTab,
      returnSubView,
    };
    this.renderTitlebar();
    this.renderEmbeddedStudio(prevUrl !== decoratedUrl);
  }

  closeEmbeddedStudio(): void {
    if (!this.embeddedStudio) return;
    const frame = this.studioEmbedEl.querySelector<HTMLIFrameElement>('#dm-studio-embed-frame');
    if (frame) {
      try { frame.src = 'about:blank'; } catch { /* ignore */ }
    }
    this.embeddedStudio = null;
    this.studioEmbedEl.hidden = true;
    this.studioEmbedEl.replaceChildren();
  }

  private workspaceBadgeLabel(persona: StudioPersona): string {
    if (persona === 'operator' && this.hostFleetRemote && this.remoteStudioUrl.trim()) {
      return hostOf(this.remoteStudioUrl);
    }
    const raw = (this.workspaceInput || this.state.studio.workspace || '').trim().replace(/[\\/]+$/, '');
    if (!raw || raw === '.') return '';
    const parts = raw.split(/[\\/]/).filter(Boolean);
    return parts[parts.length - 1] || '';
  }

  private renderEmbeddedStudio(reloadFrame: boolean): void {
    const cur = this.embeddedStudio;
    if (!cur) {
      this.studioEmbedEl.hidden = true;
      this.studioEmbedEl.replaceChildren();
      return;
    }
    this.studioEmbedEl.hidden = false;
    this.studioEmbedEl.dataset.studioPersona = cur.persona;

    const existingFrame = !reloadFrame
      ? this.studioEmbedEl.querySelector<HTMLIFrameElement>('#dm-studio-embed-frame')
      : null;

    // Clean minimal native app breadcrumb bar blending directly into the app surface (no browser chrome).
    const bar = this.doc.createElement('header');
    bar.className = 'dm-studio-embed-bar';

    const backBtn = this.doc.createElement('button');
    backBtn.id = 'dm-studio-embed-back';
    backBtn.type = 'button';
    backBtn.className = 'dm-studio-embed-back';
    backBtn.textContent = this.t(cur.persona === 'operator' ? 'embedBackHost' : 'embedBackStudio');
    backBtn.addEventListener('click', () => {
      const targetTab = cur.returnTab;
      const targetSub = cur.returnSubView;
      this.closeEmbeddedStudio();
      this.tab = targetTab;
      this.studioSubView = targetSub;
      this.render();
    });

    const sep = this.doc.createElement('span');
    sep.className = 'dm-crumb-sep';
    sep.setAttribute('aria-hidden', 'true');
    sep.textContent = '/';

    const badge = this.doc.createElement('span');
    badge.id = 'dm-studio-embed-badge';
    badge.className = 'dm-studio-embed-tool';
    badge.textContent = cur.persona === 'operator' ? this.t('embedOperatorTitle') : this.studioPersonaTitle(cur.persona);

    const titleEl = this.doc.createElement('span');
    titleEl.id = 'dm-studio-embed-title';
    titleEl.className = 'dm-studio-embed-title';
    titleEl.textContent = cur.title;

    const wsName = this.workspaceBadgeLabel(cur.persona);
    const wsEl = wsName ? this.makePill(wsName, 'mono dm-studio-embed-ws') : null;
    if (wsEl) wsEl.id = 'dm-studio-embed-workspace';

    bar.append(backBtn, sep, badge);
    if (cur.title !== badge.textContent) bar.append(titleEl);
    if (wsEl) bar.append(wsEl);

    if (existingFrame) {
      const oldBar = this.studioEmbedEl.querySelector('.dm-studio-embed-bar');
      if (oldBar) oldBar.replaceWith(bar);
      else this.studioEmbedEl.prepend(bar);
      const loadingEl = this.studioEmbedEl.querySelector<HTMLElement>('#dm-studio-embed-loading');
      if (loadingEl) loadingEl.textContent = this.t('embedLoading');
      this.syncEmbeddedStudioContext();
      return;
    }

    const stage = this.doc.createElement('div');
    stage.className = 'dm-studio-embed-stage';

    const loadingEl = this.doc.createElement('div');
    loadingEl.id = 'dm-studio-embed-loading';
    loadingEl.className = 'dm-studio-embed-loading';
    loadingEl.textContent = this.t('embedLoading');
    loadingEl.hidden = !cur.loading;

    // Keep same-origin cookies enabled (no opaque-origin sandbox) and pass embed/theme/lang/dmrun_tok.
    const iframe = this.doc.createElement('iframe');
    iframe.id = 'dm-studio-embed-frame';
    iframe.className = 'dm-studio-frame';
    iframe.setAttribute('allow', 'clipboard-read; clipboard-write');
    iframe.title = cur.title;
    iframe.addEventListener('load', () => {
      if (this.embeddedStudio) this.embeddedStudio.loading = false;
      loadingEl.hidden = true;
      this.syncEmbeddedStudioContext();
    });
    iframe.src = cur.url;

    stage.append(loadingEl, iframe);
    this.studioEmbedEl.replaceChildren(bar, stage);
  }

  setLocale(locale: Locale): void {
    const norm = normalizeLocale(locale, this.locale);
    this.locale = norm;
    this.doc.documentElement.lang = norm;
    this.releases.mirror = norm === 'zh-Hans' ? 'cn' : 'global';
    this.settingsOverlay?.setLocale(norm);
    this.render();
    if (this.embeddedStudio) {
      this.renderEmbeddedStudio(false);
      this.syncEmbeddedStudioContext();
    }
  }

  getThemeMode(): ThemeMode {
    return this.themeMode;
  }

  setThemeMode(mode: ThemeMode): void {
    this.themeMode = mode;
    applyThemeMode(this.doc, mode);
    this.renderTitlebar();
    this.syncEmbeddedStudioContext();
  }

  applyWindowState(msg: WindowStateMsg): void {
    this.windowMaximized = !!msg.maximized;
    this.renderTitlebar();
  }

  applySettingsState(msg: Partial<NativeSettingsStateMsg>): void {
    if (typeof msg.locale === 'string' && msg.locale.trim()) {
      this.locale = normalizeLocale(msg.locale, this.locale);
      this.doc.documentElement.lang = this.locale;
    }
    if (msg.themeMode === 'dark' || msg.themeMode === 'light' || msg.themeMode === 'system') {
      this.themeMode = msg.themeMode;
      applyThemeMode(this.doc, this.themeMode);
    }
    if (Array.isArray(msg.ssoProviders)) this.ssoProviders = msg.ssoProviders;
    if (Array.isArray(msg.directoryMirrors) && msg.directoryMirrors.length > 0) {
      this.directoryMirrors = msg.directoryMirrors;
    }
    this.settingsOverlay?.applySettingsState(msg);
    this.render();
    this.syncEmbeddedStudioContext();
  }

  applyLauncherState(next: LauncherStateSnapshot): void {
    const rawNext = next as LauncherStateSnapshot & {
      hub_account?: unknown;
      hub_byond_pending?: unknown;
    };
    const nextHubAccount = normalizeHubAccount(rawNext.hubAccount ?? rawNext.hub_account);
    const nextHubPending = normalizeHubByondPending(rawNext.hubByondPending ?? rawNext.hub_byond_pending);
    this.state = {
      ...defaultLauncherState(),
      ...next,
      hubAccount: nextHubAccount,
      hubByondPending: nextHubPending,
      directory: { ...defaultLauncherState().directory, ...(next.directory ?? {}) },
      local: { ...defaultLauncherState().local, ...(next.local ?? {}) },
      studio: {
        ...defaultLauncherState().studio,
        ...(next.studio ?? {}),
        fleet: { ...defaultLauncherState().studio.fleet, ...(next.studio?.fleet ?? {}) },
      },
    };
    if (nextHubAccount?.hasDmrunAccount) {
      this.hubBindFormOpen = false;
      this.hubBindCode = '';
      this.hubBindPassword = '';
    }
    if (!nextHubPending) {
      this.hubFallbackCode = '';
    }
    if (!this.initialTabApplied) {
      this.initialTabApplied = true;
      const initTab = next.initialTab;
      if (initTab === 'host') {
        this.tab = this.adapter.mode === 'web' ? 'features' : 'studio';
        this.studioSubView = 'host';
      } else if (initTab === 'studio') {
        this.tab = this.adapter.mode === 'web' ? 'features' : 'studio';
        this.studioSubView = 'hub';
      } else if (initTab === 'home' || initTab === 'sites') {
        this.tab = this.adapter.mode === 'web' ? 'home' : initTab;
      }
    }
    if (!this.workspaceInput && this.state.studio.workspace) {
      this.workspaceInput = this.state.studio.workspace;
    }
    if (!this.remoteStudioUrl && this.state.studio.remoteUrl) {
      this.remoteStudioUrl = this.state.studio.remoteUrl;
    }
    const stations = this.buildUnifiedStations();
    if (
      stations.length > 0 &&
      (!this.selectedAddress || !stations.some((s) => s.httpBase === this.selectedAddress || s.address === this.selectedAddress))
    ) {
      this.selectedAddress = stations[0].httpBase || stations[0].address;
    }
    if (this.authModalAddress !== null) {
      this.ensureValidAuthTab(this.authModalAddress);
    } else if (this.selectedAddress) {
      this.ensureValidAuthTab(this.selectedAddress);
    }
    this.render();
  }

  applyUpdaterState(input: UpdaterStateMsg | Record<string, unknown>): void {
    const raw = input as Record<string, unknown>;
    const next = normalizeUpdaterState(input);
    const prev = this.updaterState;
    const rawDeltaFlag = raw.isDelta ?? raw.is_delta;
    const rawMode = typeof (raw.updateMode ?? raw.update_mode) === 'string'
      ? String(raw.updateMode ?? raw.update_mode).toLowerCase()
      : '';
    const isDelta = typeof rawDeltaFlag === 'boolean'
      ? rawDeltaFlag
      : rawMode === 'delta' || Boolean(next.assetName && next.assetName.toLowerCase().endsWith('.dmrpatch'));
    const rawFull = raw.fullTotalBytes ?? raw.full_total_bytes;
    const fullNum = Number(rawFull);
    const fullTotalBytes = rawFull !== undefined && rawFull !== null && rawFull !== '' && Number.isFinite(fullNum) && fullNum > 0
      ? fullNum
      : null;
    this.updaterDeltaMeta = { isDelta, fullTotalBytes };
    if (
      next.status === 'downloading' ||
      next.status === 'verifying' ||
      next.status === 'installing' ||
      (next.status === 'available' && next.latestVersion && next.latestVersion !== prev?.latestVersion)
    ) {
      this.updaterBannerDismissed = false;
    }
    this.updaterState = next;
    this.renderUpdateBanner();
    if (this.changelogModalOpen) this.renderModal();
  }

  getUpdaterState(): UpdaterStateMsg | null {
    return this.updaterState;
  }

  updateReleasesBases(bases: Partial<Record<DownloadMirrorId, string>>): void {
    this.releases = defaultReleasesState(this.locale, bases);
    if (this.tab === 'home' || this.tab === 'download') this.renderBody();
  }

  applyReleasesManifest(raw: Record<string, unknown>): void {
    const version = typeof raw.version === 'string' && raw.version ? raw.version : this.releases.version;
    const parseArtifactList = (
      mirrorsObj: Record<string, Record<string, unknown>> | null,
      topArtifacts: unknown[] | null,
      id: DownloadMirrorId,
      allowDefaultFallback: boolean,
    ): ReleaseArtifact[] => {
      const entry = mirrorsObj?.[id] ?? (id === 'cn' ? mirrorsObj?.china : undefined);
      const files = Array.isArray(entry?.files) ? entry.files : (Array.isArray(entry?.artifacts) ? entry.artifacts : null);
      if (files && files.length > 0) {
        return files
          .filter((f): f is Record<string, unknown> => !!f && typeof f === 'object' && typeof f.url === 'string')
          .map((f) => {
            const rawSize = Number(f.sizeBytes ?? f.size_bytes ?? 0);
            return {
              os: String(f.os ?? f.platform ?? '').toLowerCase() === 'linux' ? 'linux' : 'windows',
              label: String(f.label ?? f.filename ?? 'Download'),
              labelZh: typeof (f.labelZh ?? f.label_zh) === 'string' ? String(f.labelZh ?? f.label_zh) : undefined,
              filename: String(f.filename ?? ''),
              url: String(f.url),
              sha256: typeof f.sha256 === 'string' ? f.sha256 : undefined,
              sizeBytes: Number.isFinite(rawSize) && rawSize > 0 ? rawSize : undefined,
            };
          });
      }
      if (topArtifacts && topArtifacts.length > 0) {
        const mapped = topArtifacts
          .filter((f): f is Record<string, unknown> => !!f && typeof f === 'object')
          .map((f): ReleaseArtifact | null => {
            const urls = (f.urls && typeof f.urls === 'object' ? f.urls : null) as Record<string, unknown> | null;
            const url = String(urls?.[id] ?? f.url ?? '');
            if (!url) return null;
            const rawSize = Number(f.sizeBytes ?? f.size_bytes ?? 0);
            return {
              os: String(f.platform ?? f.os ?? '').toLowerCase() === 'linux' ? 'linux' : 'windows',
              label: String(f.label ?? f.filename ?? 'Download'),
              labelZh: typeof (f.labelZh ?? f.label_zh) === 'string' ? String(f.labelZh ?? f.label_zh) : undefined,
              filename: String(f.filename ?? ''),
              url,
              sha256: typeof f.sha256 === 'string' ? f.sha256 : undefined,
              sizeBytes: Number.isFinite(rawSize) && rawSize > 0 ? rawSize : undefined,
            };
          })
          .filter((x): x is ReleaseArtifact => x !== null);
        if (mapped.length > 0) return mapped;
      }
      if (!allowDefaultFallback) return [];
      const base = typeof (entry?.baseUrl ?? entry?.base_url) === 'string'
        ? String(entry?.baseUrl ?? entry?.base_url)
        : this.releases.mirrors[id].baseUrl;
      return defaultReleasesState(this.locale, { [id]: base }).artifacts[id];
    };

    const mirrorsObj = (raw.mirrors && typeof raw.mirrors === 'object' ? raw.mirrors : null) as Record<string, Record<string, unknown>> | null;
    const topArtifacts = Array.isArray(raw.artifacts) ? raw.artifacts : null;
    const publishedAt = typeof (raw.published_at ?? raw.publishedAt) === 'string'
      ? String(raw.published_at ?? raw.publishedAt).trim() || null
      : this.releases.publishedAt ?? null;
    const rawNotes = raw.release_notes ?? raw.releaseNotes ?? raw.notes ?? raw.body;
    const releaseNotes = typeof rawNotes === 'string' && rawNotes.trim()
      ? rawNotes
      : this.releases.releaseNotes ?? null;

    let history = this.releases.history;
    if (Array.isArray(raw.history)) {
      const seenTags = new Set<string>();
      const parsed: ReleaseHistoryItem[] = [];
      for (const item of raw.history) {
        if (!item || typeof item !== 'object') continue;
        const rec = item as Record<string, unknown>;
        const itemVersion = typeof rec.version === 'string' && rec.version.trim()
          ? rec.version.trim().replace(/^v/i, '')
          : '';
        const itemTag = typeof rec.tag === 'string' && rec.tag.trim()
          ? rec.tag.trim()
          : (itemVersion ? `v${itemVersion}` : '');
        if (!itemTag || seenTags.has(itemTag)) continue;
        const itemMirrors = (rec.mirrors && typeof rec.mirrors === 'object' ? rec.mirrors : null) as Record<string, Record<string, unknown>> | null;
        const itemArtifacts = Array.isArray(rec.artifacts) ? rec.artifacts : null;
        const cnFiles = parseArtifactList(itemMirrors, itemArtifacts, 'cn', false);
        const globalFiles = parseArtifactList(itemMirrors, itemArtifacts, 'global', false);
        if (cnFiles.length === 0 && globalFiles.length === 0) continue;
        seenTags.add(itemTag);
        const itemPublished = typeof (rec.published_at ?? rec.publishedAt) === 'string'
          ? String(rec.published_at ?? rec.publishedAt).trim() || null
          : null;
        const itemRawNotes = rec.release_notes ?? rec.releaseNotes ?? rec.notes ?? rec.body;
        const itemNotes = typeof itemRawNotes === 'string' && itemRawNotes.trim() ? itemRawNotes : null;
        const cleanVersion = itemVersion || itemTag.replace(/^v/i, '');
        const isLatest = typeof (rec.is_latest ?? rec.isLatest) === 'boolean'
          ? Boolean(rec.is_latest ?? rec.isLatest)
          : (cleanVersion === version.replace(/^v/i, ''));
        parsed.push({
          version: cleanVersion,
          tag: itemTag,
          publishedAt: itemPublished,
          releaseNotes: itemNotes,
          isLatest,
          artifacts: {
            cn: cnFiles.length > 0 ? cnFiles : globalFiles,
            global: globalFiles.length > 0 ? globalFiles : cnFiles,
          },
        });
        if (parsed.length >= 5) break;
      }
      history = parsed;
    }

    this.releases = {
      ...this.releases,
      version,
      publishedAt,
      releaseNotes,
      loading: false,
      artifacts: {
        cn: parseArtifactList(mirrorsObj, topArtifacts, 'cn', true),
        global: parseArtifactList(mirrorsObj, topArtifacts, 'global', true),
      },
      history,
    };
    this.renderTitlebar();
    if (this.tab === 'home' || this.tab === 'download') this.renderBody();
    if (this.changelogModalOpen) this.renderModal();
  }

  showToast(message: string, severity: ToastSeverity = 'info', ttlMs = 4200): void {
    this.toastEl.replaceChildren();
    const msg = this.doc.createElement('span');
    msg.className = 'dm-ltoast-text';
    msg.textContent = message;
    const closeBtn = this.doc.createElement('button');
    closeBtn.type = 'button';
    closeBtn.className = 'dm-ltoast-close';
    closeBtn.title = this.t('winClose');
    closeBtn.setAttribute('aria-label', this.t('winClose'));
    closeBtn.textContent = '×';
    closeBtn.addEventListener('click', () => this.hideToast());
    this.toastEl.append(msg, closeBtn);
    this.toastEl.dataset.severity = severity;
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

  private serverSupportsPubkeyAuth(address: string, probe?: ServerProbeItem): boolean {
    if (this.adapter.mode === 'web') return false;
    const resolved = probe ?? (address ? this.getProbeFor(address) : undefined);
    const authCfg = resolved?.authConfig;
    if (authCfg) {
      const explicit = authCfg.pubkeyAuth ?? authCfg.pubkey_auth;
      if (typeof explicit === 'boolean') return explicit;
      return authCfg.mode === 'pubkey';
    }
    const base = normalizeHttpBase(address) || address.trim();
    if (base) {
      const dir = (this.state.directory?.servers ?? []).find(
        (s) => (normalizeHttpBase(s.address) || s.address) === base,
      );
      if (dir?.pubkeyAuth === true) return true;
    }
    return false;
  }

  private preferredFallbackAuthTab(probe?: ServerProbeItem): 'email' | 'token' {
    const mode = (probe?.authConfig?.mode ?? '').toLowerCase();
    const supportsHub = Boolean(
      probe?.authConfig?.passportHub?.enabled ?? probe?.authConfig?.passport_hub?.enabled,
    );
    if ((mode === 'token' || mode === 'passport') && !supportsHub) {
      return 'token';
    }
    return 'email';
  }

  private ensureValidAuthTab(address: string, probe?: ServerProbeItem): boolean {
    const pubkeyAllowed = this.serverSupportsPubkeyAuth(address, probe);
    if (!pubkeyAllowed && this.authTab === 'keypair') {
      this.authTab = this.preferredFallbackAuthTab(
        probe ?? (address ? this.getProbeFor(address) : undefined),
      );
    }
    return pubkeyAllowed;
  }

  private dispatchAuthSubmit(payload: Record<string, unknown>): void {
    this.lastAuthSubmitKind = typeof payload.kind === 'string' ? payload.kind : null;
    this.adapter.submitAuth(payload);
  }

  private formatAuthFeedbackMessage(msg: LauncherAuthFeedbackMsg): string {
    const raw = msg.message ?? '';
    if (!msg.isError) return raw;
    const trimmed = raw.trim();
    if (/\bpubkey_disabled\b/i.test(trimmed)) {
      return this.t('authPubkeyDisabled');
    }
    const looksNotFound = /\bnot_found\b|\bhttp\s*404\b|\b404\s+not\s+found\b/i.test(trimmed);
    if (looksNotFound) {
      const mentionsPubkey = /pubkey|\/auth\/pubkey/i.test(trimmed);
      const isPubkeyContext =
        this.lastAuthSubmitKind === 'pubkey' ||
        (this.lastAuthSubmitKind === null && this.authTab === 'keypair');
      if (mentionsPubkey || isPubkeyContext) {
        return this.t('authPubkeyDisabled');
      }
    }
    return raw;
  }

  applyAuthFeedback(msg: LauncherAuthFeedbackMsg): void {
    const formatted = this.formatAuthFeedbackMessage(msg);
    if (msg.openModal) {
      const target = normalizeHttpBase(msg.address ?? '') || (msg.address ?? '').trim();
      if (this.authModalAddress === null || (target && this.authModalAddress !== target)) {
        this.openAuthModal(target);
      }
    }
    this.authFeedback = { text: formatted, isError: !!msg.isError };
    if (typeof msg.cooldownSecs === 'number' && msg.cooldownSecs > 0) {
      this.authCooldownUntil = Date.now() + msg.cooldownSecs * 1000;
    }
    if (this.authModalAddress !== null) this.renderModal();
    else this.showToast(formatted, msg.isError ? 'error' : 'success');
  }

  openAuthModal(address: string): void {
    const target = normalizeHttpBase(address) || address.trim();
    this.openMenu = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.authModalAddress = target;
    this.lastAuthSubmitKind = null;
    const targetProbe = target ? this.getProbeFor(target) : undefined;
    const supportsHub = Boolean(
      targetProbe?.authConfig?.passportHub?.enabled ?? targetProbe?.authConfig?.passport_hub?.enabled,
    );
    this.authEmailScope = this.adapter.mode === 'web' || !target || supportsHub ? 'hub' : 'server';
    this.ensureValidAuthTab(target, targetProbe);
    this.hubBindFormOpen = false;
    this.hubBindCode = '';
    this.hubBindPassword = '';
    this.authFeedback = null;
    if (target && !this.getProbeFor(target)) {
      this.adapter.probeServer(target);
    }
    this.renderModal();
  }

  openDossierModal(address: string): void {
    const target = normalizeHttpBase(address) || address.trim();
    if (!target) return;
    this.openMenu = null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.dossierAddress = target;
    this.renderModal();
  }

  openAddStationModal(): void {
    this.openMenu = null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.changelogModalOpen = false;
    this.addStationModalOpen = true;
    this.renderModal();
    const input = this.modalBackEl.querySelector<HTMLInputElement>('#dm-add-station-name');
    input?.focus();
  }

  openChangelogModal(): void {
    this.openMenu = null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = true;
    this.renderModal();
  }

  openQuickConnect(): void {
    this.openMenu = null;
    this.authModalAddress = null;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.quickOpen = true;
    this.quickQuery = '';
    this.renderModal();
    const input = this.modalBackEl.querySelector<HTMLInputElement>('#dm-quick-input');
    input?.focus();
  }

  openStudioModal(
    persona: StudioPersona,
    opts?: { initialUrl?: string; initialToken?: string; error?: string },
  ): void {
    this.openMenu = null;
    this.authModalAddress = null;
    this.quickOpen = false;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.studioModalPersona = persona;
    this.studioModalUrl = (opts?.initialUrl || this.remoteStudioUrl || 'http://127.0.0.1:8394').trim();
    this.studioModalToken = opts?.initialToken ?? this.remoteStudioToken;
    this.studioModalBusy = false;
    this.studioModalError = opts?.error
      ? this.t('studioOptRemoteUnreachable')
          .replace('{url}', this.studioModalUrl)
          .replace('{err}', opts.error)
      : null;
    this.renderModal();
  }

  notifyStudioOpened(): void {
    this.showToast(this.t('studioOpened'), 'success');
  }

  closeModals(): void {
    this.authModalAddress = null;
    this.quickOpen = false;
    this.studioModalPersona = null;
    this.dossierAddress = null;
    this.addStationModalOpen = false;
    this.changelogModalOpen = false;
    this.studioModalBusy = false;
    this.studioModalError = null;
    this.hubBindFormOpen = false;
    this.hubBindCode = '';
    this.hubBindPassword = '';
    this.lastAuthSubmitKind = null;
    this.modalBackEl.classList.remove('open');
    this.modalBackEl.setAttribute('aria-hidden', 'true');
    this.modalBackEl.replaceChildren();
  }

  private hasSessionFor(address: string): boolean {
    const sessions = this.state.sessions ?? {};
    const base = normalizeHttpBase(address);
    if (base && (sessions[base] || sessions[`${base}/`])) return true;
    if (address && sessions[address]) return true;
    if (!base) return false;
    for (const [k, v] of Object.entries(sessions)) {
      if (v && normalizeHttpBase(k) === base) return true;
    }
    return false;
  }

  private hasAnySession(): boolean {
    return Object.values(this.state.sessions ?? {}).some(Boolean);
  }

  private clearLocalSession(address: string): void {
    const sessions = this.state.sessions ?? {};
    if (!address) {
      this.state.sessions = {};
      return;
    }
    const base = normalizeHttpBase(address);
    const next: Record<string, boolean> = {};
    for (const [k, v] of Object.entries(sessions)) {
      if (!v) continue;
      if (k === address || (base && (k === base || k === `${base}/` || normalizeHttpBase(k) === base))) continue;
      next[k] = v;
    }
    this.state.sessions = next;
  }

  private getProbeFor(address: string): ServerProbeItem | undefined {
    const probes = this.state.probes ?? {};
    const base = normalizeHttpBase(address);
    if (base && probes[base]) return probes[base];
    if (base && probes[`${base}/`]) return probes[`${base}/`];
    if (address && probes[address]) return probes[address];
    if (!base) return undefined;
    for (const [k, v] of Object.entries(probes)) {
      if (normalizeHttpBase(k) === base) return v;
    }
    return undefined;
  }

  private isHomeTab(): boolean {
    if (this.embeddedStudio) return false;
    return this.adapter.mode === 'web'
      ? (this.tab !== 'download' && this.tab !== 'features')
      : this.tab === 'home';
  }

  private hasOpenModal(): boolean {
    return (
      this.authModalAddress !== null ||
      this.quickOpen ||
      this.studioModalPersona !== null ||
      this.dossierAddress !== null ||
      this.addStationModalOpen ||
      this.changelogModalOpen
    );
  }

  private getHeroRotationStations(stations: UnifiedStation[]): UnifiedStation[] {
    if (stations.length <= 1) return stations;
    const online = stations.filter((s) => s.online === true);
    if (online.length >= 2) return online;
    return stations;
  }

  private syncHeroRotation(shouldRun: boolean): void {
    if (this.disposed || !shouldRun || !this.isHomeTab() || this.heroRotateIntervalMs <= 0) {
      this.stopHeroRotation();
      return;
    }
    if (this.heroRotateTimer !== null) return;
    this.heroRotateTimer = setInterval(() => this.onHeroRotateTick(), this.heroRotateIntervalMs);
  }

  private stopHeroRotation(): void {
    if (this.heroRotateTimer !== null) {
      clearInterval(this.heroRotateTimer);
      this.heroRotateTimer = null;
    }
  }

  private resetHeroRotationTimer(): void {
    this.stopHeroRotation();
    const rotationList = this.getHeroRotationStations(this.buildUnifiedStations());
    this.syncHeroRotation(rotationList.length > 1);
  }

  private onHeroRotateTick(): void {
    if (this.disposed) {
      this.stopHeroRotation();
      return;
    }
    if (
      !this.isHomeTab() ||
      this.heroRotationPaused ||
      this.heroUserPinned ||
      this.hasOpenModal() ||
      this.doc.hidden ||
      this.doc.body.dataset.nativeMode === 'game' ||
      this.addingStation
    ) {
      return;
    }
    const activeEl = this.doc.activeElement;
    if (
      activeEl &&
      this.bodyEl.contains(activeEl) &&
      (activeEl.tagName === 'INPUT' || activeEl.tagName === 'TEXTAREA' || activeEl.tagName === 'SELECT')
    ) {
      return;
    }
    const stations = this.buildUnifiedStations();
    const rotationList = this.getHeroRotationStations(stations);
    if (rotationList.length <= 1) {
      this.stopHeroRotation();
      return;
    }
    const curIdx = rotationList.findIndex(
      (s) => s.httpBase === this.selectedAddress || s.address === this.selectedAddress,
    );
    const next = rotationList[(curIdx + 1 + rotationList.length) % rotationList.length];
    if (!next) return;
    this.selectedAddress = next.httpBase || next.address;
    this.renderBody();
  }

  private stepHeroStation(delta: number): void {
    const stations = this.buildUnifiedStations();
    const rotationList = this.getHeroRotationStations(stations);
    if (rotationList.length <= 1) return;
    const curIdx = rotationList.findIndex(
      (s) => s.httpBase === this.selectedAddress || s.address === this.selectedAddress,
    );
    const nextIdx = curIdx < 0
      ? (delta < 0 ? rotationList.length - 1 : 0)
      : (curIdx + delta + rotationList.length) % rotationList.length;
    const next = rotationList[nextIdx];
    if (!next) return;
    this.heroUserPinned = false;
    this.selectedAddress = next.httpBase || next.address;
    this.resetHeroRotationTimer();
    this.renderBody();
  }

  private selectHeroRotationIndex(index: number): void {
    const stations = this.buildUnifiedStations();
    const rotationList = this.getHeroRotationStations(stations);
    const target = rotationList[index];
    if (!target) return;
    this.heroUserPinned = false;
    this.selectedAddress = target.httpBase || target.address;
    this.resetHeroRotationTimer();
    this.renderBody();
  }

  private buildUnifiedStations(): UnifiedStation[] {
    const map = new Map<string, UnifiedStation>();

    for (const fav of this.state.favorites ?? []) {
      if (isLegacyDefaultLocalFavorite(fav)) continue;
      const base = normalizeHttpBase(fav.address) || fav.address;
      const probe = this.getProbeFor(fav.address);
      const probePubkey = probe?.authConfig?.pubkeyAuth ?? probe?.authConfig?.pubkey_auth;
      map.set(base, {
        id: base,
        name: fav.name || probe?.name || fav.address,
        liveName: probe?.name ?? null,
        address: fav.address,
        webUrl: resolveServerWebUrl(fav.address, fav.webUrl),
        httpBase: base,
        description: fav.description || probe?.tagline || '',
        bannerUrl: probe?.bannerUrl ?? null,
        codebase: probe?.codebase ?? null,
        language: probe?.language ?? null,
        tags: probe?.tags ?? [],
        players: probe?.players ?? null,
        maxPlayers: null,
        online: probe ? probe.online : null,
        rttMs: probe?.rttMs ?? null,
        authMode: probe?.authConfig?.mode ?? null,
        pubkeyAuth: probePubkey === true,
        ssoLabel: probe?.authConfig?.sso?.enabled ? probe.authConfig.sso.label : null,
        isFavorite: true,
        featured: !!fav.featured,
        inDirectory: false,
        signedIn: this.hasSessionFor(fav.address),
        probe,
      });
    }

    for (const dir of this.state.directory?.servers ?? []) {
      const base = normalizeHttpBase(dir.address) || dir.address;
      const probe = this.getProbeFor(dir.address);
      const probePubkey = probe?.authConfig?.pubkeyAuth ?? probe?.authConfig?.pubkey_auth;
      const existing = map.get(base);
      if (existing) {
        existing.inDirectory = true;
        existing.liveName = existing.liveName || probe?.name || null;
        existing.webUrl = existing.webUrl || resolveServerWebUrl(dir.address, dir.webUrl);
        existing.description = existing.description || dir.tagline || '';
        existing.bannerUrl = existing.bannerUrl || dir.bannerUrl || null;
        existing.codebase = existing.codebase || dir.codebase || null;
        existing.language = existing.language || dir.language || null;
        if (existing.tags.length === 0 && dir.tags) existing.tags = dir.tags;
        if (existing.players === null) existing.players = dir.players;
        existing.maxPlayers = dir.maxPlayers ?? existing.maxPlayers;
        if (existing.online === null) existing.online = dir.online;
        existing.authMode = existing.authMode || dir.authMode || null;
        existing.pubkeyAuth = typeof probePubkey === 'boolean' ? probePubkey : (existing.pubkeyAuth || dir.pubkeyAuth === true);
        existing.ssoLabel = existing.ssoLabel || dir.ssoLabel || null;
        existing.signedIn = existing.signedIn || this.hasSessionFor(dir.address);
      } else {
        map.set(base, {
          id: dir.id || base,
          name: dir.name || dir.address,
          liveName: probe?.name ?? null,
          address: dir.address,
          webUrl: resolveServerWebUrl(dir.address, dir.webUrl),
          httpBase: base,
          description: dir.tagline || '',
          bannerUrl: dir.bannerUrl ?? null,
          codebase: dir.codebase ?? null,
          language: dir.language ?? null,
          tags: dir.tags ?? [],
          players: probe?.players ?? dir.players,
          maxPlayers: dir.maxPlayers ?? null,
          online: probe ? probe.online : dir.online,
          rttMs: probe?.rttMs ?? null,
          authMode: probe?.authConfig?.mode ?? dir.authMode ?? null,
          pubkeyAuth: typeof probePubkey === 'boolean' ? probePubkey : dir.pubkeyAuth === true,
          ssoLabel: probe?.authConfig?.sso?.enabled ? probe.authConfig.sso.label : (dir.ssoLabel ?? null),
          isFavorite: false,
          featured: false,
          inDirectory: true,
          signedIn: this.hasSessionFor(dir.address),
          probe,
        });
      }
    }

    return [...map.values()].sort((a, b) => {
      if (a.featured !== b.featured) return a.featured ? -1 : 1;
      if (a.isFavorite !== b.isFavorite) return a.isFavorite ? -1 : 1;
      const aOn = a.online === true ? 1 : 0;
      const bOn = b.online === true ? 1 : 0;
      if (aOn !== bOn) return bOn - aOn;
      return (b.players ?? -1) - (a.players ?? -1);
    });
  }

  private render(): void {
    this.renderTitlebar();
    this.renderUpdateBanner();
    this.renderBody();
    if (this.hasOpenModal()) {
      this.renderModal();
    }
  }

  private renderUpdateBanner(): void {
    const u = this.updaterState;
    const status: UpdaterStatus | null = u?.status ?? null;
    const active = status === 'available' || status === 'downloading' || status === 'verifying' || status === 'installing';
    if (!u || !active || (status === 'available' && this.updaterBannerDismissed)) {
      this.updaterBannerEl.hidden = true;
      this.updaterBannerEl.replaceChildren();
      return;
    }

    this.updaterBannerEl.hidden = false;
    this.updaterBannerEl.dataset.updaterStatus = status;
    this.updaterBannerEl.replaceChildren();

    const fmtVer = (v: string | null | undefined) => (v ? (v.startsWith('v') ? v : `v${v}`) : '');
    const cur = fmtVer(u.currentVersion);
    const lat = fmtVer(u.latestVersion);
    const verPair = cur && lat ? `${cur} → ${lat}` : (lat || cur);

    const main = this.doc.createElement('div');
    main.className = 'dm-update-banner-main';

    const iconWrap = this.doc.createElement('span');
    iconWrap.className = 'dm-update-banner-icon';
    this.setIcon(iconWrap, ICONS.download);

    const copy = this.doc.createElement('div');
    copy.className = 'dm-update-banner-copy';

    const textRow = this.doc.createElement('div');
    textRow.className = 'dm-update-banner-text';
    const titleSpan = this.doc.createElement('span');
    const metaSpan = this.doc.createElement('span');
    metaSpan.className = 'dm-update-banner-meta';

    const { isDelta, fullTotalBytes } = this.updaterDeltaMeta;

    if (status === 'available') {
      titleSpan.textContent = verPair
        ? `${this.t('updateBannerAvailable')} ${verPair}`
        : this.t('updateBannerAvailable');
      const sz = formatByteSize(u.totalBytes);
      const fullSz = formatByteSize(fullTotalBytes);
      if (isDelta && sz) {
        const deltaSummary = fullSz
          ? `${this.t('updateDeltaTag')} ${sz} (${this.t('updateFullSizeLabel')} ${fullSz})`
          : `${this.t('updateDeltaTag')} ${sz}`;
        metaSpan.textContent = deltaSummary;
      } else {
        const parts = [u.assetName || '', sz].filter(Boolean);
        if (parts.length > 0) metaSpan.textContent = parts.join(' · ');
      }
    } else if (status === 'downloading') {
      const pct = typeof u.progressPct === 'number' ? Math.round(Math.max(0, Math.min(100, u.progressPct))) : null;
      const dlTitle = isDelta ? this.t('updateBannerDownloadingDelta') : this.t('updateBannerDownloading');
      titleSpan.textContent = `${dlTitle}${lat ? ` ${lat}` : ''}`;
      const dl = formatByteSize(u.downloadedBytes);
      const tot = formatByteSize(u.totalBytes);
      const bits = [pct !== null ? `${pct}%` : '', dl && tot ? `${dl} / ${tot}` : tot].filter(Boolean);
      metaSpan.textContent = bits.join(' · ');
    } else if (status === 'verifying') {
      titleSpan.textContent = isDelta ? this.t('updateBannerPatching') : this.t('updateBannerVerifying');
      if (u.assetName) metaSpan.textContent = u.assetName;
    } else {
      titleSpan.textContent = isDelta ? this.t('updateBannerReplacing') : this.t('updateBannerInstalling');
      if (lat) metaSpan.textContent = lat;
    }

    textRow.append(titleSpan);
    if (metaSpan.textContent) textRow.append(metaSpan);
    copy.append(textRow);

    if (status === 'downloading' || status === 'verifying' || status === 'installing') {
      const bar = this.doc.createElement('div');
      bar.className = 'dm-update-progress';
      const fill = this.doc.createElement('div');
      fill.className = 'dm-update-progress-fill';
      if (status === 'downloading' && typeof u.progressPct === 'number') {
        fill.style.width = `${Math.max(0, Math.min(100, u.progressPct))}%`;
      } else {
        fill.classList.add('indeterminate');
      }
      bar.append(fill);
      copy.append(bar);
    }

    main.append(iconWrap, copy);

    const actions = this.doc.createElement('div');
    actions.className = 'dm-update-banner-actions';

    if (status === 'available') {
      const detailsBtn = this.doc.createElement('button');
      detailsBtn.id = 'dm-update-details-btn';
      detailsBtn.type = 'button';
      detailsBtn.className = 'dm-btn dm-btn-sm';
      detailsBtn.textContent = this.t('updateDetailsBtn');
      detailsBtn.addEventListener('click', () => {
        if (u.releaseNotes && u.releaseNotes.trim()) {
          this.openChangelogModal();
        } else if (this.options.onOpenSettings) {
          this.options.onOpenSettings('update');
        } else {
          this.settingsOverlay?.open('update');
        }
      });

      const installBtn = this.doc.createElement('button');
      installBtn.id = 'dm-update-install-btn';
      installBtn.type = 'button';
      installBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      installBtn.textContent = this.t('updateNowBtn');
      installBtn.addEventListener('click', () => {
        this.adapter.installUpdate?.();
      });

      const dismissBtn = this.doc.createElement('button');
      dismissBtn.id = 'dm-update-dismiss-btn';
      dismissBtn.type = 'button';
      dismissBtn.className = 'icon-btn';
      dismissBtn.title = this.t('updateDismissTip');
      dismissBtn.setAttribute('aria-label', this.t('updateDismissTip'));
      this.setIcon(dismissBtn, ICONS.close);
      dismissBtn.addEventListener('click', () => {
        this.updaterBannerDismissed = true;
        this.renderUpdateBanner();
      });

      actions.append(detailsBtn, installBtn, dismissBtn);
    } else {
      const pill = this.doc.createElement('span');
      pill.className = 'dm-pill accent mono';
      pill.textContent = status === 'downloading' && typeof u.progressPct === 'number'
        ? `${Math.round(Math.max(0, Math.min(100, u.progressPct)))}%`
        : status === 'verifying'
          ? 'SHA-256'
          : '…';
      actions.append(pill);
    }

    this.updaterBannerEl.append(main, actions);
  }

  private setIcon(el: HTMLElement, svg: string): void {
    el.innerHTML = svg;
  }

  private renderTitlebar(): void {
    this.barEl.replaceChildren();

    const brand = this.doc.createElement('div');
    brand.className = 'dm-lbar-brand';
    const logoWrap = this.doc.createElement('span');
    this.setIcon(logoWrap, ICONS.orbit);
    const brandName = this.doc.createElement('span');
    brandName.textContent = this.state.presetBrand?.name || 'DMRun';
    brand.append(logoWrap, brandName);
    const displayVersion = this.state.version
      || (this.adapter.mode === 'web' && this.releases.version && this.releases.version !== 'latest' ? this.releases.version : '');
    if (displayVersion) {
      const ver = this.doc.createElement('button');
      ver.id = 'dm-lbar-changelog';
      ver.type = 'button';
      ver.className = 'dm-lbar-ver';
      ver.textContent = displayVersion.startsWith('v') ? displayVersion : `v${displayVersion}`;
      ver.title = this.t('changelogTitle');
      ver.setAttribute('aria-label', this.t('changelogTitle'));
      ver.addEventListener('click', () => this.openChangelogModal());
      brand.append(ver);
    }

    const nav = this.doc.createElement('nav');
    nav.className = 'dm-lbar-nav';
    nav.setAttribute('role', 'tablist');
    const tabs: Array<{ id: LauncherTab; label: CopyKey; icon: string }> = this.adapter.mode === 'web'
      ? [
          { id: 'home', label: 'webTabDirectory', icon: ICONS.sites },
          { id: 'download', label: 'webTabDownload', icon: ICONS.download },
          { id: 'features', label: 'webTabFeatures', icon: ICONS.studio },
        ]
      : [
          { id: 'home', label: 'tabHome', icon: ICONS.home },
          { id: 'sites', label: 'tabSites', icon: ICONS.sites },
          { id: 'studio', label: 'tabStudio', icon: ICONS.studio },
        ];
    for (const item of tabs) {
      const btn = this.doc.createElement('button');
      btn.type = 'button';
      btn.className = 'dm-nav-tab';
      btn.dataset.launcherTab = item.id;
      btn.setAttribute('role', 'tab');
      btn.setAttribute('aria-selected', String(this.tab === item.id));
      const ico = this.doc.createElement('span');
      ico.style.display = 'inline-flex';
      this.setIcon(ico, item.icon);
      const txt = this.doc.createElement('span');
      txt.textContent = this.t(item.label);
      btn.append(ico, txt);
      btn.addEventListener('click', () => this.selectTab(item.id));
      nav.append(btn);
    }

    const drag = this.doc.createElement('div');
    drag.className = 'dm-lbar-drag';
    drag.dataset.dragRegion = 'true';
    if (this.adapter.mode === 'native') {
      const bindDragTarget = (el: HTMLElement) => {
        el.addEventListener('mousedown', (e) => {
          if (e.button !== 0) return;
          if ((e.target as Element | null)?.closest('button, input, select, a')) return;
          this.adapter.windowDrag?.();
        });
        el.addEventListener('dblclick', (e) => {
          if ((e.target as Element | null)?.closest('button, input, select, a')) return;
          this.adapter.windowToggleMaximize?.();
        });
      };
      bindDragTarget(drag);
      bindDragTarget(brand);
    }

    const actions = this.doc.createElement('div');
    actions.className = 'dm-lbar-actions';

    const mkIconBtn = (id: string, tip: string, svg: string, onClick: () => void): HTMLButtonElement => {
      const b = this.doc.createElement('button');
      b.id = id;
      b.type = 'button';
      b.className = 'icon-btn';
      b.title = tip;
      b.setAttribute('aria-label', tip);
      this.setIcon(b, svg);
      b.addEventListener('click', onClick);
      return b;
    };

    const searchBtn = mkIconBtn('dm-lbar-search', this.t('searchTip'), ICONS.search, () => this.openQuickConnect());
    const anySession = this.hasAnySession();
    const hubAccount = this.state.hubAccount ?? null;
    const anySignedIn = anySession || Boolean(hubAccount);
    const openAccount = () => {
      const target = this.selectedAddress || this.directAddress || this.buildUnifiedStations()[0]?.httpBase || '';
      this.openAuthModal(target);
    };
    const accountLabel = hubAccount
      ? (hubAccount.byondVerified
          ? (hubAccount.byondDisplayKey || hubAccount.key)
          : (hubAccount.key.endsWith('@dmrun') ? hubAccount.key : `${hubAccount.key}@dmrun`))
      : this.t('accountPillLabel');
    let accountBtn: HTMLButtonElement;
    if (this.adapter.mode === 'web') {
      accountBtn = this.doc.createElement('button');
      accountBtn.id = 'dm-lbar-account';
      accountBtn.type = 'button';
      accountBtn.className = 'dm-btn dm-btn-sm dm-lbar-account dm-lbar-account-pill';
      accountBtn.title = hubAccount ? `${this.t('accountTip')} · ${accountLabel}` : this.t('accountTip');
      accountBtn.setAttribute('aria-label', accountBtn.title);
      const ico = this.doc.createElement('span');
      ico.style.display = 'inline-flex';
      this.setIcon(ico, ICONS.account);
      const txt = this.doc.createElement('span');
      txt.className = 'dm-lbar-account-label';
      txt.textContent = accountLabel;
      accountBtn.append(ico, txt);
      accountBtn.addEventListener('click', openAccount);
    } else {
      const tip = hubAccount ? `${this.t('accountTip')} · ${accountLabel}` : this.t('accountTip');
      accountBtn = mkIconBtn('dm-lbar-account', tip, ICONS.account, openAccount);
      accountBtn.classList.add('dm-lbar-account');
    }
    accountBtn.dataset.signedIn = String(anySignedIn);

    // 7-language picker button with canonical 文/A icon + dropdown popover
    const localeWrap = this.doc.createElement('div');
    localeWrap.className = 'dm-lbar-menu-wrap';

    const localeBtn = this.doc.createElement('button');
    localeBtn.id = 'dm-lbar-locale';
    localeBtn.type = 'button';
    localeBtn.className = 'icon-btn dm-lbar-locale';
    localeBtn.title = this.t('localeTip');
    localeBtn.setAttribute('aria-label', this.t('localeTip'));
    localeBtn.setAttribute('aria-haspopup', 'menu');
    localeBtn.setAttribute('aria-expanded', String(this.openMenu === 'locale'));
    localeBtn.dataset.locale = this.locale;
    this.setIcon(localeBtn, TRANSLATE_ICON_SVG);
    localeBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      this.openMenu = this.openMenu === 'locale' ? null : 'locale';
      this.renderTitlebar();
    });
    localeWrap.append(localeBtn);

    if (this.openMenu === 'locale') {
      const menu = this.doc.createElement('div');
      menu.id = 'dm-locale-menu';
      menu.className = 'dm-lbar-popover';
      menu.setAttribute('role', 'menu');
      menu.setAttribute('aria-label', this.t('localeTip'));
      for (const opt of SUPPORTED_LOCALES) {
        const active = opt.code === this.locale;
        const item = this.doc.createElement('button');
        item.type = 'button';
        item.className = 'dm-popover-item';
        item.setAttribute('role', 'menuitemradio');
        item.setAttribute('aria-checked', String(active));
        item.dataset.localeOption = opt.code;
        const lbl = this.doc.createElement('span');
        lbl.textContent = opt.nativeName;
        item.append(lbl);
        if (active) {
          const chk = this.doc.createElement('span');
          chk.className = 'dm-popover-check';
          this.setIcon(chk, ICONS.check);
          item.append(chk);
        }
        item.addEventListener('click', (e) => {
          e.stopPropagation();
          this.openMenu = null;
          this.setLocale(opt.code);
          this.adapter.updateSettings?.({ locale: opt.code });
          this.options.onLocaleChange?.(opt.code);
        });
        menu.append(item);
      }
      localeWrap.append(menu);
    }

    // 3-state Theme picker (Follow System / Light / Dark) with distinct icons & dropdown popover
    const effectiveTheme = resolveEffectiveTheme(this.themeMode, this.win);
    const themeWrap = this.doc.createElement('div');
    themeWrap.className = 'dm-lbar-menu-wrap';

    const themeIconKey = this.themeMode === 'system' ? 'system' : (this.themeMode === 'light' ? 'sun' : 'moon');
    const themeSvg = this.themeMode === 'system'
      ? ICONS.themeSystem
      : (this.themeMode === 'light' ? ICONS.sun : ICONS.moon);
    const themeTipKey: CopyKey = this.themeMode === 'system'
      ? 'themeTipSystem'
      : (this.themeMode === 'light' ? 'themeTipLight' : 'themeTipDark');

    const themeBtn = mkIconBtn(
      'dm-lbar-theme',
      this.t(themeTipKey),
      themeSvg,
      () => {
        this.openMenu = this.openMenu === 'theme' ? null : 'theme';
        this.renderTitlebar();
      },
    );
    themeBtn.dataset.themeIcon = themeIconKey;
    themeBtn.dataset.themeMode = this.themeMode;
    themeBtn.dataset.effectiveTheme = effectiveTheme;
    themeBtn.setAttribute('aria-haspopup', 'menu');
    themeBtn.setAttribute('aria-expanded', String(this.openMenu === 'theme'));
    themeWrap.append(themeBtn);

    if (this.openMenu === 'theme') {
      const menu = this.doc.createElement('div');
      menu.id = 'dm-theme-menu';
      menu.className = 'dm-lbar-popover';
      menu.setAttribute('role', 'menu');
      menu.setAttribute('aria-label', this.t('themeTip'));
      const themeOpts: Array<{ mode: ThemeMode; label: CopyKey; icon: string }> = [
        { mode: 'system', label: 'themeSystem', icon: ICONS.themeSystem },
        { mode: 'light', label: 'themeLight', icon: ICONS.sun },
        { mode: 'dark', label: 'themeDark', icon: ICONS.moon },
      ];
      for (const opt of themeOpts) {
        const active = opt.mode === this.themeMode;
        const item = this.doc.createElement('button');
        item.type = 'button';
        item.className = 'dm-popover-item';
        item.setAttribute('role', 'menuitemradio');
        item.setAttribute('aria-checked', String(active));
        item.dataset.themeOption = opt.mode;

        const main = this.doc.createElement('span');
        main.className = 'dm-popover-item-main';
        const ico = this.doc.createElement('span');
        ico.className = 'dm-popover-ico';
        this.setIcon(ico, opt.icon);
        const lbl = this.doc.createElement('span');
        lbl.textContent = this.t(opt.label);
        main.append(ico, lbl);
        item.append(main);

        if (active) {
          const chk = this.doc.createElement('span');
          chk.className = 'dm-popover-check';
          this.setIcon(chk, ICONS.check);
          item.append(chk);
        }
        item.addEventListener('click', (e) => {
          e.stopPropagation();
          this.openMenu = null;
          this.setThemeMode(opt.mode);
          this.adapter.updateSettings?.({ themeMode: opt.mode });
          this.options.onThemeChange?.(opt.mode);
        });
        menu.append(item);
      }
      themeWrap.append(menu);
    }

    const settingsBtn = mkIconBtn('dm-lbar-settings', this.t('settingsTip'), ICONS.settings, () => {
      this.openMenu = null;
      if (this.options.onOpenSettings) this.options.onOpenSettings('all');
      else this.settingsOverlay?.toggle('all');
    });

    actions.append(searchBtn, accountBtn);
    if (this.adapter.mode === 'native' && anySession) {
      const logoutBtn = this.doc.createElement('button');
      logoutBtn.id = 'dm-lbar-logout';
      logoutBtn.type = 'button';
      logoutBtn.className = 'dm-btn dm-btn-danger dm-btn-sm dm-lbar-logout';
      logoutBtn.textContent = this.t('authSignOut');
      logoutBtn.title = this.t('authSignOut');
      logoutBtn.addEventListener('click', () => {
        const currentTarget = this.selectedAddress || this.directAddress || '';
        const target = currentTarget && this.hasSessionFor(currentTarget)
          ? (normalizeHttpBase(currentTarget) || currentTarget)
          : '';
        this.clearLocalSession(target);
        this.adapter.logoutSso(target);
        this.render();
      });
      actions.append(logoutBtn);
    }
    actions.append(localeWrap, themeWrap, settingsBtn);

    if (this.adapter.mode === 'native') {
      const sep = this.doc.createElement('span');
      sep.className = 'dm-lbar-sep';
      const ctrls = this.doc.createElement('div');
      ctrls.className = 'dm-win-ctrls';

      const minBtn = this.doc.createElement('button');
      minBtn.id = 'dm-win-min';
      minBtn.type = 'button';
      minBtn.className = 'dm-win-btn';
      minBtn.title = this.t('winMin');
      minBtn.setAttribute('aria-label', this.t('winMin'));
      this.setIcon(minBtn, ICONS.min);
      minBtn.addEventListener('click', () => this.adapter.windowMinimize?.());

      const maxBtn = this.doc.createElement('button');
      maxBtn.id = 'dm-win-max';
      maxBtn.type = 'button';
      maxBtn.className = 'dm-win-btn';
      const maxTip = this.t(this.windowMaximized ? 'winRestore' : 'winMax');
      maxBtn.title = maxTip;
      maxBtn.setAttribute('aria-label', maxTip);
      this.setIcon(maxBtn, this.windowMaximized ? ICONS.restore : ICONS.max);
      maxBtn.addEventListener('click', () => this.adapter.windowToggleMaximize?.());

      const closeBtn = this.doc.createElement('button');
      closeBtn.id = 'dm-win-close';
      closeBtn.type = 'button';
      closeBtn.className = 'dm-win-btn close';
      closeBtn.title = this.t('winClose');
      closeBtn.setAttribute('aria-label', this.t('winClose'));
      this.setIcon(closeBtn, ICONS.close);
      closeBtn.addEventListener('click', () => this.adapter.windowClose?.());

      ctrls.append(minBtn, maxBtn, closeBtn);
      actions.append(sep, ctrls);
    }

    this.barEl.append(brand, nav, drag, actions);
  }

  private renderBody(): void {
    this.bodyEl.replaceChildren();
    const isHome = this.isHomeTab();
    this.bodyEl.dataset.tab = isHome ? 'home' : this.tab;

    if (isHome) {
      const shell = this.doc.createElement('div');
      shell.className = 'dm-home-stage-shell';
      this.renderHomeTab(shell);
      this.bodyEl.append(shell);
      return;
    }

    this.stopHeroRotation();
    this.heroRotationPaused = false;

    const wrap = this.doc.createElement('div');
    wrap.className = 'dm-lwrap';
    if (this.adapter.mode === 'web') {
      if (this.tab === 'download') this.renderWebDownloadTab(wrap);
      else this.renderWebFeaturesTab(wrap);
    } else {
      if (this.tab === 'sites') this.renderSitesTab(wrap);
      else this.renderStudioTab(wrap);
    }
    this.bodyEl.append(wrap);
  }

  /* ==================== TAB 1: HOME (Full-Bleed Editorial Hero Stage + Station Ribbon) ==================== */
  private renderHomeTab(shell: HTMLElement): void {
    const stations = this.buildUnifiedStations();
    const rotationList = this.getHeroRotationStations(stations);
    this.syncHeroRotation(rotationList.length > 1);
    const heroStation = stations.find((s) => s.httpBase === this.selectedAddress || s.address === this.selectedAddress)
      ?? stations[0]
      ?? null;

    const defaultArt = defaultHeroStationArtUrl(this.adapter.mode);
    const artUrl = resolveHeroArtUrl({
      bannerUrl: heroStation?.bannerUrl,
      presetBanner: this.state.presetBrand?.heroBanner,
      mode: this.adapter.mode,
    });

    // 1. Full-Bleed Edge-to-Edge Hero Stage
    const hero = this.doc.createElement('section');
    hero.className = 'dm-hero-stage';
    hero.id = 'dm-home-hero';
    hero.dataset.featured = String(Boolean(heroStation?.featured));
    hero.addEventListener('mouseenter', () => {
      this.heroRotationPaused = true;
    });
    hero.addEventListener('mouseleave', () => {
      this.heroRotationPaused = false;
    });

    const media = this.doc.createElement('div');
    media.className = 'dm-hero-stage-media';
    const artImg = this.doc.createElement('img');
    artImg.id = 'dm-hero-art-img';
    artImg.className = 'dm-hero-stage-img';
    artImg.src = artUrl;
    artImg.alt = '';
    artImg.addEventListener('error', () => {
      if (artImg.dataset.fallbackApplied === 'true') return;
      artImg.dataset.fallbackApplied = 'true';
      artImg.src = defaultArt;
    });
    const scrim = this.doc.createElement('div');
    scrim.className = 'dm-hero-stage-scrim';
    scrim.setAttribute('aria-hidden', 'true');
    media.append(artImg, scrim);

    const viewfinder = this.doc.createElement('div');
    viewfinder.className = 'dm-hero-viewfinder';
    viewfinder.setAttribute('aria-hidden', 'true');
    for (const pos of ['tl', 'tr', 'bl', 'br'] as const) {
      const corner = this.doc.createElement('span');
      corner.className = `dm-vf-corner ${pos}`;
      viewfinder.append(corner);
    }

    const content = this.doc.createElement('div');
    content.className = 'dm-hero-content';

    // Editorial Eyebrow: warm amber bar + Featured / Selected station
    const eyebrow = this.doc.createElement('div');
    eyebrow.className = 'dm-hero-eyebrow';
    const eyebrowBar = this.doc.createElement('span');
    eyebrowBar.className = 'dm-hero-eyebrow-bar';
    eyebrowBar.setAttribute('aria-hidden', 'true');
    const eyebrowTxt = this.doc.createElement('span');
    eyebrowTxt.className = 'dm-hero-eyebrow-text';
    const showFeaturedEyebrow = Boolean(
      heroStation && (heroStation.featured || (rotationList.length > 1 && !this.heroUserPinned)),
    );
    eyebrowTxt.textContent = showFeaturedEyebrow ? this.t('featuredStation') : this.t('selectedStation');
    eyebrow.append(eyebrowBar, eyebrowTxt);

    if (heroStation) {
      const headline = this.doc.createElement('h1');
      headline.className = 'dm-hero-headline';
      headline.textContent = heroStation.name.replace(/\s*·\s*DMRun$/i, '');

      const liveSub = heroStation.liveName && heroStation.liveName !== heroStation.name
        ? (heroStation.description && heroStation.description !== heroStation.liveName
          ? `${heroStation.liveName} · ${heroStation.description}`
          : heroStation.liveName)
        : (heroStation.description || this.state.presetBrand?.tagline || '');

      const subtitle = this.doc.createElement('p');
      subtitle.className = 'dm-hero-subtitle';
      subtitle.textContent = liveSub;

      // Live colored status dot + slash-separated metadata row
      const metaRow = this.doc.createElement('div');
      metaRow.className = 'dm-hero-meta';
      const dot = this.doc.createElement('span');
      dot.className = `dm-status-dot ${heroStation.online === true ? 'online' : heroStation.online === false ? 'offline' : ''}`;
      dot.setAttribute('aria-hidden', 'true');

      const metaParts: string[] = [
        this.t(heroStation.online === true ? 'online' : heroStation.online === false ? 'offline' : 'unknownStatus'),
      ];
      if (heroStation.players !== null) {
        metaParts.push(this.formatPlayersCount(heroStation.players));
      }
      if (heroStation.rttMs !== null) {
        metaParts.push(`${Math.round(heroStation.rttMs)} ms`);
      }
      if (heroStation.codebase) {
        metaParts.push(heroStation.codebase);
      }
      for (const tag of heroStation.tags.slice(0, 3)) {
        if (tag && tag !== heroStation.codebase && !metaParts.includes(tag)) {
          metaParts.push(tag);
        }
      }

      const metaItems = this.doc.createElement('div');
      metaItems.className = 'dm-hero-meta-items';
      metaParts.forEach((part, idx) => {
        if (idx > 0) {
          const slash = this.doc.createElement('span');
          slash.className = 'dm-hero-meta-slash';
          slash.setAttribute('aria-hidden', 'true');
          slash.textContent = '/';
          metaItems.append(slash);
        }
        const span = this.doc.createElement('span');
        span.className = 'dm-hero-meta-val';
        span.textContent = part;
        metaItems.append(span);
      });
      metaRow.append(dot, metaItems);

      // Action buttons: Primary CTA + Dossier + Secondary (Launch Native on Web, Auth/Signed-in pill on Native)
      const actions = this.doc.createElement('div');
      actions.className = 'dm-hero-actions';

      const playBtn = this.doc.createElement('button');
      playBtn.id = 'dm-hero-play';
      playBtn.type = 'button';
      playBtn.className = 'dm-btn dm-btn-primary dm-hero-cta';
      const playIco = this.doc.createElement('span');
      playIco.style.display = 'inline-flex';
      this.setIcon(playIco, ICONS.play);
      const playTxt = this.doc.createElement('span');
      playTxt.textContent = this.adapter.mode === 'web' ? this.t('playBrowser') : this.t('playStation');
      playBtn.append(playIco, playTxt);
      if (this.adapter.mode === 'web' && !heroStation.webUrl) {
        playBtn.disabled = true;
        playBtn.title = this.t('playBrowserDisabled');
      }
      playBtn.addEventListener('click', () => {
        if (this.adapter.mode === 'web' && !heroStation.webUrl) return;
        this.adapter.launchGame({ address: heroStation.address, webUrl: heroStation.webUrl, title: heroStation.name });
      });

      const dossierBtn = this.doc.createElement('button');
      dossierBtn.id = 'dm-hero-dossier';
      dossierBtn.type = 'button';
      dossierBtn.className = 'dm-btn dm-hero-btn-outline';
      dossierBtn.textContent = this.t('stationDossier');
      dossierBtn.addEventListener('click', () => this.openDossierModal(heroStation.httpBase || heroStation.address));

      actions.append(playBtn, dossierBtn);

      if (this.adapter.mode === 'web') {
        const nativeBtn = this.doc.createElement('button');
        nativeBtn.id = 'dm-hero-native';
        nativeBtn.type = 'button';
        nativeBtn.className = 'dm-btn dm-hero-btn-outline';
        nativeBtn.title = this.t('launchNativeTip');
        const natIco = this.doc.createElement('span');
        natIco.style.display = 'inline-flex';
        this.setIcon(natIco, ICONS.desktop);
        const natTxt = this.doc.createElement('span');
        natTxt.textContent = this.t('launchNative');
        nativeBtn.append(natIco, natTxt);
        nativeBtn.addEventListener('click', () => {
          this.adapter.launchGame({ address: heroStation.address, title: heroStation.name, viaProtocol: true });
        });
        actions.append(nativeBtn);
      } else {
        const authBtn = this.doc.createElement('button');
        authBtn.id = 'dm-hero-auth';
        authBtn.type = 'button';
        authBtn.className = `dm-btn dm-hero-auth-pill${heroStation.signedIn ? ' signed-in' : ''}`;
        const kIco = this.doc.createElement('span');
        kIco.style.display = 'inline-flex';
        this.setIcon(kIco, ICONS.key);
        const kTxt = this.doc.createElement('span');
        kTxt.textContent = heroStation.signedIn ? this.t('signedIn') : this.t('auth');
        authBtn.append(kIco, kTxt);
        authBtn.addEventListener('click', () => this.openAuthModal(heroStation.httpBase));
        actions.append(authBtn);
      }

      content.append(eyebrow, headline);
      if (liveSub) content.append(subtitle);
      content.append(metaRow, actions);
    } else {
      const headline = this.doc.createElement('h1');
      headline.className = 'dm-hero-headline';
      headline.textContent = this.state.presetBrand?.name || this.t('emptyHeroTitle');
      const subtitle = this.doc.createElement('p');
      subtitle.className = 'dm-hero-subtitle';
      subtitle.textContent = this.state.presetBrand?.tagline || this.t('emptyHeroDesc');
      const actions = this.doc.createElement('div');
      actions.className = 'dm-hero-actions';
      const browseBtn = this.doc.createElement('button');
      browseBtn.id = 'dm-hero-play';
      browseBtn.type = 'button';
      browseBtn.className = 'dm-btn dm-btn-primary dm-hero-cta';
      if (this.adapter.mode === 'web') {
        browseBtn.textContent = this.t('featuresDownloadCta');
        browseBtn.addEventListener('click', () => this.selectTab('download'));
      } else {
        browseBtn.textContent = this.t('goToSites');
        browseBtn.addEventListener('click', () => this.selectTab('sites'));
      }
      actions.append(browseBtn);
      content.append(eyebrow, headline, subtitle, actions);
    }

    hero.append(media, viewfinder, content);

    if (rotationList.length > 1) {
      const activeIdx = heroStation
        ? rotationList.findIndex((s) => s.httpBase === heroStation.httpBase || s.address === heroStation.address)
        : -1;
      const carousel = this.doc.createElement('div');
      carousel.id = 'dm-hero-carousel-controls';
      carousel.className = 'dm-hero-carousel';
      carousel.setAttribute('role', 'group');
      carousel.setAttribute('aria-label', this.t('featuredStation'));

      const prevBtn = this.doc.createElement('button');
      prevBtn.id = 'dm-hero-prev';
      prevBtn.type = 'button';
      prevBtn.className = 'dm-hero-carousel-btn';
      prevBtn.title = this.t('heroPrevStation');
      prevBtn.setAttribute('aria-label', this.t('heroPrevStation'));
      this.setIcon(prevBtn, ICONS.chevLeft);
      prevBtn.addEventListener('click', () => this.stepHeroStation(-1));

      const dotsWrap = this.doc.createElement('div');
      dotsWrap.className = 'dm-hero-dots';
      const maxDots = 10;
      let startIdx = 0;
      let endIdx = rotationList.length;
      if (rotationList.length > maxDots) {
        const windowSize = 7;
        const center = activeIdx >= 0 ? activeIdx : 0;
        startIdx = Math.max(0, Math.min(rotationList.length - windowSize, center - Math.floor(windowSize / 2)));
        endIdx = startIdx + windowSize;
      }
      for (let i = startIdx; i < endIdx; i++) {
        const item = rotationList[i];
        const dotBtn = this.doc.createElement('button');
        dotBtn.type = 'button';
        dotBtn.className = i === activeIdx ? 'dm-hero-dot active' : 'dm-hero-dot';
        dotBtn.dataset.heroDotIndex = String(i);
        dotBtn.title = item.name;
        dotBtn.setAttribute('aria-label', item.name);
        if (i === activeIdx) dotBtn.setAttribute('aria-current', 'true');
        dotBtn.addEventListener('click', () => this.selectHeroRotationIndex(i));
        dotsWrap.append(dotBtn);
      }

      const countEl = this.doc.createElement('span');
      countEl.className = 'dm-hero-carousel-count';
      countEl.textContent = `${activeIdx >= 0 ? activeIdx + 1 : '—'} / ${rotationList.length}`;

      const nextBtn = this.doc.createElement('button');
      nextBtn.id = 'dm-hero-next';
      nextBtn.type = 'button';
      nextBtn.className = 'dm-hero-carousel-btn';
      nextBtn.title = this.t('heroNextStation');
      nextBtn.setAttribute('aria-label', this.t('heroNextStation'));
      this.setIcon(nextBtn, ICONS.chevRight);
      nextBtn.addEventListener('click', () => this.stepHeroStation(1));

      const toggleBtn = this.doc.createElement('button');
      toggleBtn.id = 'dm-hero-rotate-toggle';
      toggleBtn.type = 'button';
      toggleBtn.className = 'dm-hero-carousel-btn dm-hero-rotate-toggle';
      const isRotating = !this.heroUserPinned;
      const toggleTip = this.t(isRotating ? 'heroPauseRotate' : 'heroResumeRotate');
      toggleBtn.title = toggleTip;
      toggleBtn.setAttribute('aria-label', toggleTip);
      toggleBtn.setAttribute('aria-pressed', String(isRotating));
      this.setIcon(toggleBtn, isRotating ? ICONS.pause : ICONS.play);
      toggleBtn.addEventListener('click', () => {
        this.heroUserPinned = !this.heroUserPinned;
        if (!this.heroUserPinned) this.resetHeroRotationTimer();
        this.renderBody();
      });

      carousel.append(prevBtn, dotsWrap, countEl, nextBtn, toggleBtn);
      hero.append(carousel);
    }

    shell.append(hero);

    // 2. Bottom Station Line Ribbon (`#dm-station-ribbon`)
    const ribbon = this.doc.createElement('section');
    ribbon.id = 'dm-station-ribbon';
    ribbon.className = 'dm-ribbon';

    const ribbonHead = this.doc.createElement('div');
    ribbonHead.className = 'dm-ribbon-head';
    const ribbonTitle = this.doc.createElement('h2');
    ribbonTitle.className = 'dm-ribbon-title';
    ribbonTitle.textContent = this.t('stationLine');

    const ribbonRight = this.doc.createElement('div');
    ribbonRight.className = 'dm-ribbon-head-right';

    const rail = this.doc.createElement('div');
    rail.className = 'dm-ribbon-rail';

    if (stations.length >= 3) {
      const prevBtn = this.doc.createElement('button');
      prevBtn.type = 'button';
      prevBtn.className = 'dm-ribbon-scroll-btn';
      prevBtn.title = this.t('scrollPrev');
      prevBtn.setAttribute('aria-label', this.t('scrollPrev'));
      this.setIcon(prevBtn, ICONS.chevLeft);
      prevBtn.addEventListener('click', () => {
        rail.scrollBy?.({ left: -320, behavior: 'smooth' });
      });

      const nextBtn = this.doc.createElement('button');
      nextBtn.type = 'button';
      nextBtn.className = 'dm-ribbon-scroll-btn';
      nextBtn.title = this.t('scrollNext');
      nextBtn.setAttribute('aria-label', this.t('scrollNext'));
      this.setIcon(nextBtn, ICONS.chevRight);
      nextBtn.addEventListener('click', () => {
        rail.scrollBy?.({ left: 320, behavior: 'smooth' });
      });
      ribbonRight.append(prevBtn, nextBtn);
    }

    const dirLink = this.doc.createElement('button');
    dirLink.id = 'dm-ribbon-dir-link';
    dirLink.type = 'button';
    dirLink.className = 'dm-ribbon-dir-link';
    const dirTxt = this.doc.createElement('span');
    dirTxt.textContent = this.t('communityDirectory');
    const dirIco = this.doc.createElement('span');
    dirIco.style.display = 'inline-flex';
    this.setIcon(dirIco, ICONS.arrowUpRight);
    dirLink.append(dirTxt, dirIco);
    dirLink.addEventListener('click', () => {
      if (this.adapter.mode === 'web') {
        const target = this.doc.getElementById('dm-sites-grid-host') ?? this.doc.getElementById('dm-direct-connect');
        target?.scrollIntoView?.({ behavior: 'smooth', block: 'start' });
      } else {
        this.selectTab('sites');
      }
    });
    ribbonRight.append(dirLink);
    ribbonHead.append(ribbonTitle, ribbonRight);

    for (const st of stations) {
      const isSelected = Boolean(heroStation && (st.httpBase === heroStation.httpBase || st.address === heroStation.address));
      const card = this.doc.createElement('div');
      card.className = isSelected ? 'dm-ribbon-card selected' : 'dm-ribbon-card';
      card.setAttribute('role', 'button');
      card.tabIndex = 0;
      card.dataset.ribbonStation = st.httpBase || st.address;
      if (isSelected) card.setAttribute('aria-current', 'true');
      card.title = st.name;

      const thumb = this.doc.createElement('div');
      thumb.className = 'dm-ribbon-thumb';
      const customBanner = safeImageUrl(st.bannerUrl);
      const isLocal = isLocalHostAddress(st.address);
      if (customBanner) {
        const img = this.doc.createElement('img');
        img.className = 'dm-ribbon-thumb-img';
        img.src = customBanner;
        img.alt = '';
        img.loading = 'lazy';
        img.dataset.thumbKind = 'banner';
        img.addEventListener('error', () => {
          if (isLocal) {
            const svgWrap = this.doc.createElement('div');
            svgWrap.className = 'dm-ribbon-thumb-svg';
            svgWrap.dataset.thumbKind = 'orbital-local';
            this.setIcon(svgWrap, ICONS.orbitalGlobeThumb);
            thumb.replaceChildren(svgWrap);
          } else if (img.dataset.fallbackApplied !== 'true') {
            img.dataset.fallbackApplied = 'true';
            img.src = defaultArt;
          }
        });
        thumb.append(img);
      } else if (isLocal) {
        const svgWrap = this.doc.createElement('div');
        svgWrap.className = 'dm-ribbon-thumb-svg';
        svgWrap.dataset.thumbKind = 'orbital-local';
        this.setIcon(svgWrap, ICONS.orbitalGlobeThumb);
        thumb.append(svgWrap);
      } else {
        const img = this.doc.createElement('img');
        img.className = 'dm-ribbon-thumb-img';
        img.src = defaultArt;
        img.alt = '';
        img.loading = 'lazy';
        img.dataset.thumbKind = 'station-art';
        thumb.append(img);
      }

      const info = this.doc.createElement('div');
      info.className = 'dm-ribbon-info';
      const infoTop = this.doc.createElement('div');
      infoTop.className = 'dm-ribbon-info-top';
      const nm = this.doc.createElement('span');
      nm.className = 'dm-ribbon-name';
      nm.textContent = st.name;
      const dot = this.doc.createElement('span');
      dot.className = `dm-status-dot dm-ribbon-dot ${st.online === true ? 'online' : st.online === false ? 'offline' : ''}`;
      dot.setAttribute('aria-hidden', 'true');
      infoTop.append(nm, dot);

      const hostEl = this.doc.createElement('div');
      hostEl.className = 'dm-ribbon-host';
      hostEl.textContent = displayHostWithPort(st.address);
      info.append(infoTop, hostEl);

      card.append(thumb, info);

      const selectStation = () => {
        this.heroUserPinned = true;
        this.selectedAddress = st.httpBase || st.address;
        this.renderBody();
      };
      card.addEventListener('click', selectStation);
      card.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          selectStation();
        }
      });
      card.addEventListener('dblclick', () => {
        this.selectedAddress = st.httpBase || st.address;
        this.adapter.launchGame({ address: st.address, webUrl: st.webUrl, title: st.name });
      });
      rail.append(card);
    }

    // Trailing "+ Add station" card
    const addCard = this.doc.createElement('button');
    addCard.id = 'dm-ribbon-add';
    addCard.type = 'button';
    addCard.className = 'dm-ribbon-card dm-ribbon-add';
    const addCircle = this.doc.createElement('span');
    addCircle.className = 'dm-ribbon-add-circle';
    this.setIcon(addCircle, ICONS.plus);
    const addLabel = this.doc.createElement('span');
    addLabel.className = 'dm-ribbon-add-label';
    addLabel.textContent = this.t('addStationCard');
    addCard.append(addCircle, addLabel);
    addCard.addEventListener('click', () => this.openAddStationModal());
    rail.append(addCard);

    ribbon.append(ribbonHead, rail);
    shell.append(ribbon);

    // Web Mode: Direct Connect + Full Live Directory (Download card lives exclusively in the Download nav tab).
    if (this.adapter.mode === 'web') {
      const below = this.doc.createElement('div');
      below.className = 'dm-home-web-below';
      const webWrap = this.doc.createElement('div');
      webWrap.className = 'dm-lwrap';
      this.appendDirectConnectBar(webWrap);
      this.appendSitesDirectorySection(webWrap);
      below.append(webWrap);
      shell.append(below);
    }
  }

  private detectedOsLabel(os: DetectedOs): string {
    switch (os) {
      case 'linux-deb': return this.t('osLinuxDeb');
      case 'linux-rpm': return this.t('osLinuxRpm');
      case 'linux': return this.t('osLinux');
      default: return this.t('osWindows');
    }
  }

  private buildWebDownloadCard(): HTMLElement {
    const card = this.doc.createElement('section');
    card.id = 'dm-web-download-card';
    card.className = 'dm-download-card';
    card.dataset.detectedOs = this.detectedOs;

    // Top header row: Title + version pill + detected OS chip on left, China Mirror / Global toggle on right
    const headRow = this.doc.createElement('div');
    headRow.className = 'dm-download-head';

    const titleGroup = this.doc.createElement('div');
    titleGroup.className = 'dm-download-title-group';
    const title = this.doc.createElement('h2');
    title.className = 'dm-sec-title';
    title.textContent = this.t('downloadTitle');
    const ver = this.doc.createElement('span');
    ver.className = 'dm-pill accent mono';
    ver.textContent = this.releases.version && this.releases.version !== 'latest' && !this.releases.version.startsWith('v')
      ? `v${this.releases.version}`
      : this.releases.version;
    const osBadge = this.doc.createElement('span');
    osBadge.id = 'dm-download-detected-os';
    osBadge.className = 'dm-pill';
    osBadge.textContent = `${this.t('detectedOsLabel')}${this.detectedOsLabel(this.detectedOs)}`;
    titleGroup.append(title, ver, osBadge);
    if (this.releases.releaseNotes) {
      const notesBtn = this.doc.createElement('button');
      notesBtn.id = 'dm-download-changelog-btn';
      notesBtn.type = 'button';
      notesBtn.className = 'dm-btn dm-btn-sm dm-changelog-pill-btn';
      notesBtn.textContent = this.t('changelogBtn');
      notesBtn.addEventListener('click', () => this.openChangelogModal());
      titleGroup.append(notesBtn);
    }

    const mirrorSeg = this.doc.createElement('div');
    mirrorSeg.className = 'dm-seg';
    mirrorSeg.id = 'dm-download-mirror-seg';

    const mirrorOpts: DownloadMirrorId[] = ['cn', 'global'];
    for (const mid of mirrorOpts) {
      const mBtn = this.doc.createElement('button');
      mBtn.type = 'button';
      mBtn.dataset.downloadMirror = mid;
      mBtn.setAttribute('aria-pressed', String(this.releases.mirror === mid));
      mBtn.textContent = (this.locale === 'zh-Hans' || this.locale === 'zh-Hant')
        ? this.releases.mirrors[mid].label
        : this.releases.mirrors[mid].labelEn;
      mBtn.addEventListener('click', () => {
        this.releases.mirror = mid;
        this.renderBody();
      });
      mirrorSeg.append(mBtn);
    }

    headRow.append(titleGroup, mirrorSeg);

    // Full-width subtitle description
    const desc = this.doc.createElement('p');
    desc.className = 'dm-download-desc';
    desc.textContent = this.t('downloadDesc');

    // Ordered download grid: detected OS primary card FIRST with warm copper accent + crisp OS SVG icons!
    const links = this.doc.createElement('div');
    links.className = 'dm-download-links';
    const rawArtifacts = this.releases.artifacts[this.releases.mirror] ?? [];
    const ordered = orderReleaseArtifacts(rawArtifacts, this.detectedOs);
    ordered.forEach((art, idx) => {
      const isPrimary = art.recommended || (idx === 0 && !ordered.some((a) => a.recommended));
      const a = this.doc.createElement('a');
      a.className = isPrimary ? 'dm-btn dm-btn-primary dm-download-btn' : 'dm-btn dm-download-btn';
      a.href = art.url;
      a.target = '_blank';
      a.rel = 'noopener noreferrer';
      a.dataset.artifactOs = art.os;
      a.dataset.artifactKind = art.kind;
      a.dataset.recommended = String(art.recommended);
      if (art.filename) a.title = art.filename;

      const { icon, name } = artifactOsIconSvg(art.kind);
      const ico = this.doc.createElement('span');
      ico.className = 'dm-download-os-ico';
      ico.dataset.osIcon = name;
      this.setIcon(ico, icon);

      const textWrap = this.doc.createElement('span');
      textWrap.className = 'dm-download-btn-text';

      const topLine = this.doc.createElement('span');
      topLine.className = 'dm-download-btn-top';
      const lbl = this.doc.createElement('span');
      lbl.className = 'dm-download-btn-label';
      const canonical = CANONICAL_ARTIFACT_LABELS[art.kind];
      lbl.textContent = (this.locale === 'zh-Hans' || this.locale === 'zh-Hant')
        ? (art.labelZh || canonical?.zh || art.label)
        : (canonical?.en || art.label);
      topLine.append(lbl);
      if (art.recommended) {
        const recTag = this.doc.createElement('span');
        recTag.className = 'dm-download-rec-tag';
        recTag.textContent = this.t('recommended');
        topLine.append(recTag);
      }
      textWrap.append(topLine);

      const sizeStr = formatByteSize(art.sizeBytes);
      if (sizeStr) {
        const meta = this.doc.createElement('span');
        meta.className = 'dm-download-btn-meta';
        meta.textContent = sizeStr;
        textWrap.append(meta);
      }
      a.append(ico, textWrap);
      links.append(a);
    });

    card.append(headRow, desc, links);
    return card;
  }

  private buildWebReleaseHistoryCard(): HTMLElement | null {
    const items = this.releases.history;
    if (!items || items.length <= 1) return null;

    const card = this.doc.createElement('section');
    card.id = 'dm-web-history-card';
    card.className = 'dm-card dm-history-card';

    const head = this.doc.createElement('div');
    head.className = 'dm-sec-head dm-history-head';
    const left = this.doc.createElement('div');
    left.className = 'dm-download-title-group';
    const title = this.doc.createElement('h2');
    title.className = 'dm-sec-title';
    title.textContent = this.t('historyTitle');
    const countPill = this.doc.createElement('span');
    countPill.className = 'dm-pill mono';
    countPill.textContent = `${items.length}`;
    left.append(title, countPill);
    head.append(left);

    const sub = this.doc.createElement('p');
    sub.className = 'dm-history-sub';
    sub.textContent = this.t('historySubtitle');

    const list = this.doc.createElement('div');
    list.className = 'dm-history-list';

    const firstPreviousIdx = items.findIndex((entry) => !entry.isLatest);

    items.forEach((entry, idx) => {
      const details = this.doc.createElement('details');
      details.className = 'dm-history-item';
      details.dataset.historyTag = entry.tag;
      details.dataset.historyVersion = entry.version;
      if (idx === firstPreviousIdx) details.open = true;

      const summary = this.doc.createElement('summary');
      summary.className = 'dm-history-summary';

      const sumLeft = this.doc.createElement('span');
      sumLeft.className = 'dm-history-sum-left';
      const verPill = this.doc.createElement('span');
      verPill.className = entry.isLatest ? 'dm-pill accent mono' : 'dm-pill mono';
      verPill.textContent = entry.tag.startsWith('v') ? entry.tag : `v${entry.version}`;
      sumLeft.append(verPill);
      if (entry.isLatest) {
        const latestBadge = this.doc.createElement('span');
        latestBadge.className = 'dm-history-latest-tag';
        latestBadge.textContent = this.t('historyLatestBadge');
        sumLeft.append(latestBadge);
      }

      const sumRight = this.doc.createElement('span');
      sumRight.className = 'dm-history-sum-right';
      if (entry.publishedAt) {
        const dateEl = this.doc.createElement('span');
        dateEl.className = 'dm-changelog-date';
        dateEl.textContent = entry.publishedAt.slice(0, 10);
        sumRight.append(dateEl);
      }
      const chev = this.doc.createElement('span');
      chev.className = 'dm-history-chev';
      chev.setAttribute('aria-hidden', 'true');
      chev.textContent = '▾';
      sumRight.append(chev);

      summary.append(sumLeft, sumRight);

      const body = this.doc.createElement('div');
      body.className = 'dm-history-body';

      const links = this.doc.createElement('div');
      links.className = 'dm-history-links';
      const rawArtifacts = entry.artifacts[this.releases.mirror] ?? [];
      const ordered = orderReleaseArtifacts(rawArtifacts, this.detectedOs);
      for (const art of ordered) {
        const a = this.doc.createElement('a');
        a.className = art.recommended ? 'dm-btn dm-btn-sm dm-history-btn is-rec' : 'dm-btn dm-btn-sm dm-history-btn';
        a.href = art.url;
        a.target = '_blank';
        a.rel = 'noopener noreferrer';
        a.dataset.artifactOs = art.os;
        a.dataset.artifactKind = art.kind;
        a.dataset.historyArtifact = entry.tag;
        const shaHint = art.sha256 ? ` · SHA256 ${art.sha256.slice(0, 12)}` : '';
        a.title = `${art.filename || art.label}${shaHint}`;

        const { icon, name } = artifactOsIconSvg(art.kind);
        const ico = this.doc.createElement('span');
        ico.className = 'dm-download-os-ico dm-history-os-ico';
        ico.dataset.osIcon = name;
        this.setIcon(ico, icon);

        const lbl = this.doc.createElement('span');
        lbl.className = 'dm-history-btn-label';
        const canonical = CANONICAL_ARTIFACT_LABELS[art.kind];
        lbl.textContent = (this.locale === 'zh-Hans' || this.locale === 'zh-Hant')
          ? (art.labelZh || canonical?.zh || art.label)
          : (canonical?.en || art.label);

        a.append(ico, lbl);
        const sizeStr = formatByteSize(art.sizeBytes);
        if (sizeStr) {
          const sz = this.doc.createElement('span');
          sz.className = 'dm-history-btn-size';
          sz.textContent = sizeStr;
          a.append(sz);
        }
        links.append(a);
      }
      body.append(links);

      if (entry.releaseNotes) {
        const notesWrap = this.doc.createElement('details');
        notesWrap.className = 'dm-history-notes';
        const notesSum = this.doc.createElement('summary');
        notesSum.className = 'dm-history-notes-summary';
        notesSum.textContent = this.t('historyNotesToggle');
        const notesBody = this.doc.createElement('div');
        notesBody.className = 'dm-history-notes-body dm-md-body';
        renderMarkdownInto(this.doc, notesBody, entry.releaseNotes);
        notesWrap.append(notesSum, notesBody);
        body.append(notesWrap);
      }

      details.append(summary, body);
      list.append(details);
    });

    card.append(head, sub, list);
    return card;
  }

  /* ==================== WEB TAB 2: DOWNLOAD ==================== */
  private renderWebDownloadTab(wrap: HTMLElement): void {
    wrap.append(this.buildWebDownloadCard());

    if (this.releases.releaseNotes) {
      const clCard = this.doc.createElement('section');
      clCard.id = 'dm-web-changelog-card';
      clCard.className = 'dm-card dm-changelog-card';

      const clHead = this.doc.createElement('div');
      clHead.className = 'dm-sec-head dm-changelog-head';
      const clLeft = this.doc.createElement('div');
      clLeft.className = 'dm-download-title-group';
      const clTitle = this.doc.createElement('h2');
      clTitle.className = 'dm-sec-title';
      clTitle.textContent = this.t('changelogTitle');
      clLeft.append(clTitle);
      if (this.releases.version && this.releases.version !== 'latest') {
        const vPill = this.doc.createElement('span');
        vPill.className = 'dm-pill accent mono';
        vPill.textContent = this.releases.version.startsWith('v') ? this.releases.version : `v${this.releases.version}`;
        clLeft.append(vPill);
      }
      clHead.append(clLeft);
      if (this.releases.publishedAt) {
        const pub = this.doc.createElement('span');
        pub.className = 'dm-changelog-date';
        pub.textContent = `${this.t('changelogPublishedAt')}${this.releases.publishedAt.slice(0, 10)}`;
        clHead.append(pub);
      }

      const clBody = this.doc.createElement('div');
      clBody.id = 'dm-web-changelog-body';
      clBody.className = 'dm-changelog-body dm-md-body';
      renderMarkdownInto(this.doc, clBody, this.releases.releaseNotes);

      clCard.append(clHead, clBody);
      wrap.append(clCard);
    }

    const historyCard = this.buildWebReleaseHistoryCard();
    if (historyCard) wrap.append(historyCard);

    const head = this.doc.createElement('div');
    head.className = 'dm-sec-head';
    const hTitle = this.doc.createElement('h2');
    hTitle.className = 'dm-sec-title';
    hTitle.textContent = this.t('downloadHighlightsTitle');
    head.append(hTitle);
    wrap.append(head);

    const highlights: Array<{ title: CopyKey; desc: CopyKey; icon: string }> = [
      { title: 'hlGpuTitle', desc: 'hlGpuDesc', icon: ICONS.orbit },
      { title: 'hlTguiTitle', desc: 'hlTguiDesc', icon: ICONS.desktop },
      { title: 'hlAudioTitle', desc: 'hlAudioDesc', icon: ICONS.sites },
      { title: 'hlStudioTitle', desc: 'hlStudioDesc', icon: ICONS.studio },
    ];
    const grid = this.doc.createElement('div');
    grid.className = 'dm-feature-grid';
    for (const hl of highlights) {
      const card = this.doc.createElement('article');
      card.className = 'dm-feature-card';
      const ico = this.doc.createElement('div');
      ico.className = 'dm-atelier-icon';
      this.setIcon(ico, hl.icon);
      const h = this.doc.createElement('h3');
      h.textContent = this.t(hl.title);
      const p = this.doc.createElement('p');
      p.textContent = this.t(hl.desc);
      card.append(ico, h, p);
      grid.append(card);
    }
    wrap.append(grid);
  }

  /* ==================== WEB TAB 3: DESKTOP FEATURES (Workshop Cards & 1-Click Hosting Showcase) ==================== */
  private renderWebFeaturesTab(wrap: HTMLElement): void {
    if (this.studioSubView === 'local') {
      wrap.append(this.buildStudioSubViewBar(this.t('localCardTitle')));
      const guide = this.doc.createElement('section');
      guide.className = 'dm-card';
      guide.id = 'dm-web-local-guide';
      guide.style.display = 'flex';
      guide.style.flexDirection = 'column';
      guide.style.gap = '12px';

      const head = this.doc.createElement('div');
      head.className = 'dm-sec-head';
      const headText = this.doc.createElement('div');
      const title = this.doc.createElement('h2');
      title.className = 'dm-sec-title';
      title.textContent = this.t('localTitle');
      const sub = this.doc.createElement('p');
      sub.className = 'dm-sec-sub';
      sub.textContent = this.t('localWebHint');
      headText.append(title, sub);
      const actRow = this.doc.createElement('div');
      actRow.className = 'dm-atelier-actions';
      const connLocal = this.doc.createElement('button');
      connLocal.type = 'button';
      connLocal.className = 'dm-btn dm-btn-sm';
      connLocal.textContent = this.t('localhostConnect');
      connLocal.addEventListener('click', () => {
        this.adapter.launchGame({ address: `http://127.0.0.1:${this.localPort}`, title: 'Localhost' });
      });
      const dlBtn = this.doc.createElement('button');
      dlBtn.type = 'button';
      dlBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      dlBtn.textContent = this.t('featuresDownloadCta');
      dlBtn.addEventListener('click', () => this.selectTab('download'));
      actRow.append(connLocal, dlBtn);
      head.append(headText, actRow);

      const cmdText = 'dmrun run path/to/world.dme --lenient --http 8380';
      const codeBox = this.doc.createElement('div');
      codeBox.className = 'dm-code-box';
      const codeHead = this.doc.createElement('div');
      codeHead.className = 'dm-code-head';
      const codeLbl = this.doc.createElement('span');
      codeLbl.textContent = 'CLI';
      const copyBtn = this.doc.createElement('button');
      copyBtn.type = 'button';
      copyBtn.className = 'dm-btn dm-btn-sm';
      copyBtn.textContent = this.t('copySnippet');
      copyBtn.addEventListener('click', () => {
        void this.win.navigator?.clipboard?.writeText?.(cmdText).catch(() => {});
        this.showToast(this.t('copied'), 'success');
      });
      codeHead.append(codeLbl, copyBtn);
      const pre = this.doc.createElement('pre');
      pre.className = 'dm-code-pre';
      pre.textContent = cmdText;
      codeBox.append(codeHead, pre);

      guide.append(head, codeBox);
      wrap.append(guide);
      return;
    }

    if (this.studioSubView === 'host') {
      wrap.append(this.buildStudioSubViewBar(this.t('hostCardTitle')));
      wrap.append(this.buildHostFleetCard());
      wrap.append(this.buildWebHostingShowcaseCard());
      return;
    }

    // Showcase 1: Unified Workshop Cards (Local Worlds / Operator Console / DMI / GAGS / DMM / Dev)
    const studioIntro = this.doc.createElement('section');
    studioIntro.className = 'dm-card';
    studioIntro.id = 'dm-web-features-studio';
    studioIntro.style.display = 'flex';
    studioIntro.style.flexDirection = 'column';
    studioIntro.style.gap = '12px';

    const sHead = this.doc.createElement('div');
    sHead.className = 'dm-sec-head';
    const sLeft = this.doc.createElement('div');
    const sTitle = this.doc.createElement('h2');
    sTitle.className = 'dm-sec-title';
    sTitle.textContent = this.t('featuresStudioTitle');
    const sSub = this.doc.createElement('p');
    sSub.className = 'dm-sec-sub';
    sSub.textContent = this.t('featuresStudioDesc');
    sLeft.append(sTitle, sSub);

    const sActions = this.doc.createElement('div');
    sActions.className = 'dm-atelier-actions';
    const wakeStudioBtn = this.doc.createElement('button');
    wakeStudioBtn.id = 'dm-features-wake-studio';
    wakeStudioBtn.type = 'button';
    wakeStudioBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
    wakeStudioBtn.textContent = `${this.t('featuresStudioLaunch')} (dmrun://studio)`;
    wakeStudioBtn.addEventListener('click', () => {
      if (this.adapter.openStudioProtocol) this.adapter.openStudioProtocol('developer');
      else this.adapter.openExternal(buildDmrunStudioProtocolUrl('developer'));
      this.showToast(this.t('studioOptDesktopToast'), 'info');
    });
    const remoteStudioBtn = this.doc.createElement('button');
    remoteStudioBtn.id = 'dm-features-remote-studio';
    remoteStudioBtn.type = 'button';
    remoteStudioBtn.className = 'dm-btn dm-btn-sm';
    remoteStudioBtn.textContent = this.t('featuresStudioConnectRemote');
    remoteStudioBtn.addEventListener('click', () => this.openStudioModal('developer'));

    const dlDesktopBtn = this.doc.createElement('button');
    dlDesktopBtn.id = 'dm-features-download-btn';
    dlDesktopBtn.type = 'button';
    dlDesktopBtn.className = 'dm-btn dm-btn-sm';
    dlDesktopBtn.textContent = this.t('featuresDownloadCta');
    dlDesktopBtn.addEventListener('click', () => this.selectTab('download'));

    sActions.append(wakeStudioBtn, remoteStudioBtn, dlDesktopBtn);
    sHead.append(sLeft, sActions);
    studioIntro.append(sHead);

    const atelierGrid = this.doc.createElement('div');
    atelierGrid.className = 'dm-atelier-grid';

    // First-class Workshop cards: Local Worlds & Operator Console (mirrors desktop Workshop)
    const builtInCards: Array<{ key: 'local' | 'host'; title: CopyKey; desc: CopyKey; icon: string }> = [
      { key: 'local', title: 'localCardTitle', desc: 'localDesc', icon: ICONS.folder },
      { key: 'host', title: 'hostCardTitle', desc: 'hostFleetDesc', icon: ICONS.host },
    ];
    for (const item of builtInCards) {
      const card = this.doc.createElement('article');
      card.className = 'dm-atelier-card';
      card.dataset.studioCard = item.key;
      const ico = this.doc.createElement('div');
      ico.className = 'dm-atelier-icon';
      this.setIcon(ico, item.icon);
      const title = this.doc.createElement('h3');
      title.className = 'dm-atelier-title';
      title.textContent = this.t(item.title);
      const desc = this.doc.createElement('p');
      desc.className = 'dm-atelier-desc';
      desc.textContent = this.t(item.desc);
      const actRow = this.doc.createElement('div');
      actRow.className = 'dm-atelier-actions';
      const openBtn = this.doc.createElement('button');
      openBtn.type = 'button';
      openBtn.dataset.studioOpenCard = item.key;
      openBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      openBtn.textContent = this.t('openTool');
      openBtn.addEventListener('click', () => this.openStudioSubView(item.key));
      actRow.append(openBtn);
      card.append(ico, title, desc, actRow);
      atelierGrid.append(card);
    }

    const ateliers: Array<{ persona: StudioPersona; title: CopyKey; desc: CopyKey; icon: string }> = [
      { persona: 'dmi', title: 'toolDmiTitle', desc: 'toolDmiDesc', icon: ICONS.orbit },
      { persona: 'gags', title: 'toolGagsTitle', desc: 'toolGagsDesc', icon: ICONS.palette },
      { persona: 'dmm', title: 'toolDmmTitle', desc: 'toolDmmDesc', icon: ICONS.sites },
      { persona: 'developer', title: 'toolDevTitle', desc: 'toolDevDesc', icon: ICONS.studio },
    ];
    for (const item of ateliers) {
      const card = this.doc.createElement('article');
      card.className = 'dm-atelier-card';
      card.dataset.studioCard = item.persona;
      const ico = this.doc.createElement('div');
      ico.className = 'dm-atelier-icon';
      this.setIcon(ico, item.icon);
      const title = this.doc.createElement('h3');
      title.className = 'dm-atelier-title';
      title.textContent = this.t(item.title);
      const desc = this.doc.createElement('p');
      desc.className = 'dm-atelier-desc';
      desc.textContent = this.t(item.desc);

      const actRow = this.doc.createElement('div');
      actRow.className = 'dm-atelier-actions';

      const launch = this.doc.createElement('button');
      launch.type = 'button';
      launch.dataset.studioPersona = item.persona;
      launch.className = 'dm-btn dm-btn-primary dm-btn-sm';
      launch.textContent = this.t('featuresStudioLaunch');
      launch.title = buildDmrunStudioProtocolUrl(item.persona);
      launch.addEventListener('click', () => {
        if (this.adapter.openStudioProtocol) this.adapter.openStudioProtocol(item.persona);
        else this.adapter.openExternal(buildDmrunStudioProtocolUrl(item.persona));
        this.showToast(this.t('studioOptDesktopToast'), 'info');
      });

      const remoteB = this.doc.createElement('button');
      remoteB.type = 'button';
      remoteB.dataset.studioRemote = item.persona;
      remoteB.className = 'dm-btn dm-btn-sm';
      remoteB.textContent = this.t('featuresStudioRemote');
      remoteB.addEventListener('click', () => {
        this.adapter.openStudio({
          persona: item.persona,
          remote: true,
          remoteUrl: this.remoteStudioUrl,
          remoteToken: this.remoteStudioToken || undefined,
        });
      });

      actRow.append(launch, remoteB);
      card.append(ico, title, desc, actRow);
      atelierGrid.append(card);
    }
    studioIntro.append(atelierGrid);
    wrap.append(studioIntro);
    wrap.append(this.buildWebHostingShowcaseCard());
  }

  private buildWebHostingShowcaseCard(): HTMLElement {
    // Showcase 2: 1-Click Hosting (`dmrun init` & `dmrun.toml`) — NO fake local-filesystem inputs!
    const hostCard = this.doc.createElement('section');
    hostCard.className = 'dm-card';
    hostCard.id = 'dm-web-features-hosting';
    hostCard.style.display = 'flex';
    hostCard.style.flexDirection = 'column';
    hostCard.style.gap = '14px';

    const hHead = this.doc.createElement('div');
    hHead.className = 'dm-sec-head';
    const hLeft = this.doc.createElement('div');
    const hTitle = this.doc.createElement('h2');
    hTitle.className = 'dm-sec-title';
    hTitle.textContent = this.t('featuresHostTitle');
    const hSub = this.doc.createElement('p');
    hSub.className = 'dm-sec-sub';
    hSub.textContent = this.t('featuresHostDesc');
    hLeft.append(hTitle, hSub);

    const hActions = this.doc.createElement('div');
    hActions.className = 'dm-atelier-actions';
    const openOpBtn = this.doc.createElement('button');
    openOpBtn.id = 'dm-features-open-operator';
    openOpBtn.type = 'button';
    openOpBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
    openOpBtn.textContent = this.t('featuresOpenOperator');
    openOpBtn.title = buildDmrunStudioProtocolUrl('operator');
    openOpBtn.addEventListener('click', () => {
      if (this.adapter.openStudioProtocol) this.adapter.openStudioProtocol('operator');
      else this.adapter.openExternal(buildDmrunStudioProtocolUrl('operator'));
      this.showToast(this.t('studioOptDesktopToast'), 'info');
    });
    const hostDlBtn = this.doc.createElement('button');
    hostDlBtn.type = 'button';
    hostDlBtn.className = 'dm-btn dm-btn-sm';
    hostDlBtn.textContent = this.t('featuresDownloadCta');
    hostDlBtn.addEventListener('click', () => this.selectTab('download'));
    hActions.append(openOpBtn, hostDlBtn);
    hHead.append(hLeft, hActions);

    const showcaseBody = this.doc.createElement('div');
    showcaseBody.className = 'dm-host-showcase';

    const bullets = this.doc.createElement('div');
    bullets.style.display = 'flex';
    bullets.style.flexDirection = 'column';
    bullets.style.gap = '8px';
    for (const key of ['featuresHostBullet1', 'featuresHostBullet2', 'featuresHostBullet3'] as const) {
      const box = this.doc.createElement('div');
      box.className = 'dm-feedback-box';
      box.textContent = `• ${this.t(key)}`;
      bullets.append(box);
    }

    const snippetText = [
      '# 1. Initialize declarative dmrun.toml',
      'dmrun init',
      '',
      '# 2. Launch server & auto-claim Hub listing',
      'dmrun run',
      '',
      '# dmrun.toml',
      '[server]',
      'name = "My Station"',
      'web_url = "https://play.example.org"',
      '[hub]',
      'urls = ["https://dmrun.org", "https://mirror.example.org"]',
    ].join('\n');

    const codeBox = this.doc.createElement('div');
    codeBox.className = 'dm-code-box';
    const codeHead = this.doc.createElement('div');
    codeHead.className = 'dm-code-head';
    const codeLabel = this.doc.createElement('span');
    codeLabel.textContent = 'dmrun init · dmrun.toml';
    const copyBtn = this.doc.createElement('button');
    copyBtn.id = 'dm-features-copy-snippet';
    copyBtn.type = 'button';
    copyBtn.className = 'dm-btn dm-btn-sm';
    const copyIco = this.doc.createElement('span');
    copyIco.style.display = 'inline-flex';
    this.setIcon(copyIco, ICONS.copy);
    const copyTxt = this.doc.createElement('span');
    copyTxt.textContent = this.t('copySnippet');
    copyBtn.append(copyIco, copyTxt);
    copyBtn.addEventListener('click', () => {
      void this.win.navigator?.clipboard?.writeText?.('dmrun init && dmrun run').catch(() => {});
      this.showToast(this.t('copied'), 'success');
    });
    codeHead.append(codeLabel, copyBtn);

    const pre = this.doc.createElement('pre');
    pre.className = 'dm-code-pre';
    pre.textContent = snippetText;
    codeBox.append(codeHead, pre);

    showcaseBody.append(bullets, codeBox);
    hostCard.append(hHead, showcaseBody, this.buildHostCkeyNotice());
    return hostCard;
  }

  private buildHostCkeyNotice(): HTMLElement {
    const notice = this.doc.createElement('aside');
    notice.id = 'dm-host-ckey-notice';
    notice.className = 'dm-host-ckey-notice';
    notice.setAttribute('role', 'note');

    const head = this.doc.createElement('div');
    head.className = 'dm-host-ckey-notice-head';
    const ico = this.doc.createElement('span');
    ico.className = 'dm-host-ckey-notice-ico';
    this.setIcon(ico, ICONS.warn);
    const title = this.doc.createElement('strong');
    title.textContent = this.t('hostCkeyNoticeTitle');
    head.append(ico, title);

    const body = this.doc.createElement('p');
    body.className = 'dm-host-ckey-notice-body';
    body.textContent = this.t('hostCkeyNoticeBody');

    const example = this.doc.createElement('code');
    example.className = 'dm-host-ckey-notice-code selectable';
    example.textContent = 'admins.txt:  alice@dmrun = Host  |  alice = Host (BYOND)';

    notice.append(head, body, example);
    return notice;
  }

  /* ==================== TAB 2: SITES (Direct Connect + Directory) ==================== */
  private renderSitesTab(wrap: HTMLElement): void {
    this.appendDirectConnectBar(wrap);
    this.appendSitesDirectorySection(wrap);
  }

  private appendDirectConnectBar(wrap: HTMLElement): void {
    // 1. Integrated Direct Connect Bar at top (NO modal popup!)
    const directCard = this.doc.createElement('section');
    directCard.className = 'dm-direct-bar';
    directCard.id = 'dm-direct-connect';

    const row = this.doc.createElement('form');
    row.className = 'dm-direct-row';
    const input = this.doc.createElement('input');
    input.id = 'dm-direct-input';
    input.type = 'text';
    input.className = 'dm-input dm-direct-input';
    input.placeholder = this.t('directPlaceholder');
    input.value = this.directAddress;
    input.addEventListener('input', () => { this.directAddress = input.value; });

    const probeBtn = this.doc.createElement('button');
    probeBtn.id = 'dm-direct-probe';
    probeBtn.type = 'button';
    probeBtn.className = 'dm-btn';
    probeBtn.textContent = this.t('probe');
    probeBtn.addEventListener('click', () => {
      const addr = input.value.trim();
      if (!addr) return;
      this.directAddress = addr;
      this.adapter.probeServer(addr);
    });

    const connectBtn = this.doc.createElement('button');
    connectBtn.id = 'dm-direct-go';
    connectBtn.type = 'submit';
    connectBtn.className = 'dm-btn dm-btn-primary';
    const goIco = this.doc.createElement('span');
    goIco.style.display = 'inline-flex';
    this.setIcon(goIco, ICONS.play);
    const goTxt = this.doc.createElement('span');
    goTxt.textContent = this.adapter.mode === 'web' ? this.t('playBrowser') : this.t('connect');
    connectBtn.append(goIco, goTxt);

    row.append(input, probeBtn);
    if (this.adapter.mode === 'native') {
      const authBtn = this.doc.createElement('button');
      authBtn.id = 'dm-direct-auth';
      authBtn.type = 'button';
      authBtn.className = 'dm-btn';
      authBtn.textContent = this.t('auth');
      authBtn.addEventListener('click', () => {
        const addr = input.value.trim();
        if (addr) this.openAuthModal(addr);
      });
      row.append(authBtn, connectBtn);
    } else {
      const nativeDirectBtn = this.doc.createElement('button');
      nativeDirectBtn.id = 'dm-direct-native';
      nativeDirectBtn.type = 'button';
      nativeDirectBtn.className = 'dm-btn';
      nativeDirectBtn.title = this.t('launchNativeTip');
      nativeDirectBtn.textContent = this.t('launchNative');
      nativeDirectBtn.addEventListener('click', () => {
        const addr = input.value.trim();
        if (!addr) return;
        this.directAddress = addr;
        this.adapter.launchGame({ address: addr, viaProtocol: true });
      });
      row.append(connectBtn, nativeDirectBtn);
    }

    row.addEventListener('submit', (e) => {
      e.preventDefault();
      const addr = input.value.trim();
      if (!addr) return;
      this.directAddress = addr;
      this.adapter.launchGame({ address: addr });
    });
    directCard.append(row);

    // Live probe strip for typed direct address
    const directNorm = normalizeHttpBase(this.directAddress);
    const directProbe = directNorm ? this.getProbeFor(this.directAddress) : undefined;
    if (directProbe) {
      const strip = this.doc.createElement('div');
      strip.className = 'dm-probe-strip';
      const left = this.doc.createElement('div');
      left.style.display = 'flex';
      left.style.alignItems = 'center';
      left.style.gap = '8px';
      left.append(this.makeStatusPill(directProbe.online));
      const label = this.doc.createElement('span');
      if (directProbe.online) {
        const bits = [
          directProbe.name || directNorm,
          directProbe.players !== null && directProbe.players !== undefined ? `${directProbe.players} ${this.t('players')}` : '',
          directProbe.rttMs ? `${Math.round(directProbe.rttMs)}ms` : '',
          directProbe.authConfig?.mode ? `auth:${directProbe.authConfig.mode}` : '',
        ].filter(Boolean);
        label.textContent = bits.join(' · ');
      } else {
        label.textContent = directProbe.error || this.t('offline');
        label.style.color = 'var(--bad)';
      }
      left.append(label);
      strip.append(left);
      directCard.append(strip);
    }

    // Recent chips
    if ((this.state.recentAddresses ?? []).length > 0) {
      const recents = this.doc.createElement('div');
      recents.className = 'dm-recent-chips';
      const lbl = this.doc.createElement('span');
      lbl.className = 'muted';
      lbl.style.fontSize = '11.5px';
      lbl.textContent = this.t('recentLabel');
      recents.append(lbl);
      for (const addr of this.state.recentAddresses.slice(0, 6)) {
        const chip = this.doc.createElement('button');
        chip.type = 'button';
        chip.className = 'dm-chip-btn';
        chip.textContent = addr.replace(/^https?:\/\//i, '');
        chip.title = addr;
        chip.addEventListener('click', () => {
          this.directAddress = addr;
          this.adapter.probeServer(addr);
          this.renderBody();
        });
        recents.append(chip);
      }
      directCard.append(recents);
    }

    wrap.append(directCard);
  }

  private appendSitesDirectorySection(wrap: HTMLElement): void {

    // 2. Filter, Search, Mirror Selector & Add Station Toolbar
    const toolbar = this.doc.createElement('div');
    toolbar.className = 'dm-sites-toolbar';

    const seg = this.doc.createElement('div');
    seg.className = 'dm-seg';
    const filters: Array<{ id: SitesFilter; label: CopyKey }> = [
      { id: 'all', label: 'filterAll' },
      { id: 'saved', label: 'filterSaved' },
      { id: 'directory', label: 'filterDirectory' },
    ];
    for (const f of filters) {
      const b = this.doc.createElement('button');
      b.type = 'button';
      b.dataset.sitesFilter = f.id;
      b.setAttribute('aria-pressed', String(this.sitesFilter === f.id));
      b.textContent = this.t(f.label);
      b.addEventListener('click', () => {
        this.sitesFilter = f.id;
        this.renderBody();
      });
      seg.append(b);
    }

    const search = this.doc.createElement('input');
    search.id = 'dm-sites-search';
    search.type = 'search';
    search.className = 'dm-input dm-search-box';
    search.placeholder = this.t('searchPlaceholder');
    search.value = this.sitesSearch;
    search.addEventListener('input', () => {
      this.sitesSearch = search.value;
      this.renderSitesGridOnly();
    });

    const mirrorSelect = this.doc.createElement('select');
    mirrorSelect.id = 'dm-mirror-select';
    mirrorSelect.className = 'dm-select';
    mirrorSelect.title = this.t('mirrorLabel');
    mirrorSelect.setAttribute('aria-label', this.t('mirrorLabel'));
    const allMirrors = new Set<string>([
      ...this.directoryMirrors,
      ...(this.state.directory.discoveredMirrors ?? []).map((m) => m.url),
      ...(this.state.directory.activeMirror ? [this.state.directory.activeMirror] : []),
    ]);
    for (const url of allMirrors) {
      const opt = this.doc.createElement('option');
      opt.value = url;
      opt.textContent = hostOf(url);
      if (url === this.state.directory.activeMirror) opt.selected = true;
      mirrorSelect.append(opt);
    }
    mirrorSelect.addEventListener('change', () => {
      this.adapter.refreshDirectory(mirrorSelect.value);
    });

    const refreshBtn = this.doc.createElement('button');
    refreshBtn.id = 'dm-dir-refresh';
    refreshBtn.type = 'button';
    refreshBtn.className = 'icon-btn icon-btn-bordered';
    refreshBtn.title = this.t('refresh');
    refreshBtn.setAttribute('aria-label', this.t('refresh'));
    this.setIcon(refreshBtn, ICONS.refresh);
    refreshBtn.addEventListener('click', () => this.adapter.refreshDirectory(mirrorSelect.value));

    const addBtn = this.doc.createElement('button');
    addBtn.id = 'dm-add-station-toggle';
    addBtn.type = 'button';
    addBtn.className = 'dm-btn';
    addBtn.textContent = `+ ${this.t('addStation')}`;
    addBtn.addEventListener('click', () => {
      this.addingStation = !this.addingStation;
      this.renderBody();
    });

    toolbar.append(seg, search, mirrorSelect, refreshBtn, addBtn);
    wrap.append(toolbar);

    if (this.addingStation) {
      const form = this.doc.createElement('form');
      form.className = 'dm-add-form';
      const nameIn = this.doc.createElement('input');
      nameIn.className = 'dm-input';
      nameIn.placeholder = this.t('stationNamePh');
      nameIn.required = true;
      const addrIn = this.doc.createElement('input');
      addrIn.className = 'dm-input';
      addrIn.placeholder = this.t('stationAddrPh');
      addrIn.required = true;
      const descIn = this.doc.createElement('input');
      descIn.className = 'dm-input';
      descIn.placeholder = this.t('stationDescPh');
      const btns = this.doc.createElement('div');
      btns.style.display = 'flex';
      btns.style.gap = '6px';
      const saveB = this.doc.createElement('button');
      saveB.type = 'submit';
      saveB.className = 'dm-btn dm-btn-primary';
      saveB.textContent = this.t('save');
      const cancelB = this.doc.createElement('button');
      cancelB.type = 'button';
      cancelB.className = 'dm-btn';
      cancelB.textContent = this.t('cancel');
      cancelB.addEventListener('click', () => { this.addingStation = false; this.renderBody(); });
      btns.append(saveB, cancelB);
      form.append(nameIn, addrIn, descIn, btns);
      form.addEventListener('submit', (e) => {
        e.preventDefault();
        if (!addrIn.value.trim()) return;
        this.adapter.saveFavorite({
          name: nameIn.value.trim() || addrIn.value.trim(),
          address: addrIn.value.trim(),
          description: descIn.value.trim(),
        });
        this.addingStation = false;
        this.renderBody();
      });
      wrap.append(form);
    }

    if (this.state.directory.error) {
      const errBox = this.doc.createElement('div');
      errBox.className = 'dm-feedback-box err';
      errBox.textContent = `${this.state.directory.activeMirror ?? ''}: ${this.state.directory.error}`;
      wrap.append(errBox);
    }

    const gridHost = this.doc.createElement('div');
    gridHost.id = 'dm-sites-grid-host';
    wrap.append(gridHost);
    this.populateSitesGrid(gridHost);
  }

  private renderSitesGridOnly(): void {
    const host = this.bodyEl.querySelector<HTMLElement>('#dm-sites-grid-host');
    if (host) this.populateSitesGrid(host);
  }

  private populateSitesGrid(host: HTMLElement): void {
    host.replaceChildren();
    const q = this.sitesSearch.trim().toLowerCase();
    const filtered = this.buildUnifiedStations().filter((st) => {
      if (this.sitesFilter === 'saved' && !st.isFavorite) return false;
      if (this.sitesFilter === 'directory' && !st.inDirectory) return false;
      if (!q) return true;
      const hay = `${st.name} ${st.address} ${st.description} ${st.codebase ?? ''} ${st.tags.join(' ')}`.toLowerCase();
      return hay.includes(q);
    });

    if (filtered.length === 0) {
      const empty = this.doc.createElement('div');
      empty.className = 'dm-empty';
      empty.textContent = this.state.directory.loading ? this.t('dirLoading') : this.t('noStations');
      host.append(empty);
      return;
    }

    const grid = this.doc.createElement('div');
    grid.className = 'dm-station-grid';
    for (const st of filtered) {
      grid.append(this.buildStationCard(st));
    }
    host.append(grid);
  }

  private buildStationCard(st: UnifiedStation): HTMLElement {
    const card = this.doc.createElement('article');
    card.className = 'dm-station-card';
    if (st.httpBase === this.selectedAddress) card.classList.add('selected');

    const head = this.doc.createElement('div');
    head.className = 'dm-station-head';
    const titleWrap = this.doc.createElement('div');
    titleWrap.className = 'dm-station-title-wrap';
    const nameRow = this.doc.createElement('div');
    nameRow.className = 'dm-station-name';
    const dot = this.doc.createElement('span');
    dot.className = `dm-status-dot ${st.online === true ? 'online' : st.online === false ? 'offline' : ''}`;
    const nameTxt = this.doc.createElement('span');
    nameTxt.textContent = st.name;
    nameRow.append(dot, nameTxt);
    const addrTxt = this.doc.createElement('div');
    addrTxt.className = 'dm-station-addr';
    addrTxt.textContent = st.address;
    titleWrap.append(nameRow, addrTxt);

    const favBtn = this.doc.createElement('button');
    favBtn.type = 'button';
    favBtn.className = 'icon-btn';
    const favTip = this.t(st.isFavorite ? 'favoriteRemove' : 'favoriteAdd');
    favBtn.title = favTip;
    favBtn.setAttribute('aria-label', favTip);
    this.setIcon(favBtn, st.isFavorite ? ICONS.starFill : ICONS.star);
    favBtn.addEventListener('click', () => {
      if (st.isFavorite) this.adapter.removeFavorite(st.address);
      else this.adapter.saveFavorite({ name: st.name, address: st.address, description: st.description });
    });
    head.append(titleWrap, favBtn);

    const desc = this.doc.createElement('p');
    desc.className = 'dm-station-desc';
    desc.textContent = st.description || '—';

    const tags = this.doc.createElement('div');
    tags.className = 'dm-station-tags';
    if (st.codebase) tags.append(this.makePill(st.codebase));
    if (st.language) tags.append(this.makePill(st.language));
    if (st.signedIn) tags.append(this.makePill(this.t('signedIn'), 'ok'));
    else if (st.ssoLabel) tags.append(this.makePill(`SSO · ${st.ssoLabel}`, 'accent'));
    else if (st.pubkeyAuth) tags.append(this.makePill('Ed25519', 'accent'));
    for (const tag of st.tags.slice(0, 3)) {
      tags.append(this.makePill(tag));
    }

    const foot = this.doc.createElement('div');
    foot.className = 'dm-station-foot';
    const stats = this.doc.createElement('div');
    stats.className = 'dm-station-stats';
    const statBits: string[] = [];
    if (st.players !== null) statBits.push(`${st.players}${st.maxPlayers ? `/${st.maxPlayers}` : ''}p`);
    if (st.rttMs !== null) statBits.push(`${Math.round(st.rttMs)}ms`);
    stats.textContent = statBits.join(' · ') || this.t(st.online === true ? 'online' : st.online === false ? 'offline' : 'unknownStatus');

    const btns = this.doc.createElement('div');
    btns.className = 'dm-station-btns';
    if (this.adapter.mode === 'native') {
      const authB = this.doc.createElement('button');
      authB.type = 'button';
      authB.className = 'dm-btn dm-btn-sm';
      authB.textContent = this.t('auth');
      authB.addEventListener('click', () => this.openAuthModal(st.httpBase));
      const playB = this.doc.createElement('button');
      playB.type = 'button';
      playB.className = 'dm-btn dm-btn-primary dm-btn-sm';
      playB.textContent = this.t('play');
      playB.addEventListener('click', () => {
        this.selectedAddress = st.httpBase || st.address;
        this.adapter.launchGame({ address: st.address, title: st.name });
      });
      btns.append(authB, playB);
    } else {
      const webB = this.doc.createElement('button');
      webB.type = 'button';
      webB.dataset.stationAction = 'play-web';
      webB.className = 'dm-btn dm-btn-primary dm-btn-sm';
      webB.textContent = this.t('playBrowser');
      if (!st.webUrl) {
        webB.disabled = true;
        webB.title = this.t('playBrowserDisabled');
      }
      webB.addEventListener('click', () => {
        if (!st.webUrl) return;
        this.selectedAddress = st.httpBase || st.address;
        this.adapter.launchGame({ address: st.address, webUrl: st.webUrl, title: st.name });
      });

      const nativeB = this.doc.createElement('button');
      nativeB.type = 'button';
      nativeB.dataset.stationAction = 'launch-native';
      nativeB.className = 'dm-btn dm-btn-sm';
      nativeB.textContent = this.t('launchNative');
      nativeB.title = this.t('launchNativeTip');
      nativeB.addEventListener('click', () => {
        this.selectedAddress = st.httpBase || st.address;
        this.adapter.launchGame({ address: st.address, title: st.name, viaProtocol: true });
      });
      btns.append(webB, nativeB);
    }
    foot.append(stats, btns);

    card.append(head, desc, tags, foot);
    return card;
  }

  /* ==================== WORKSHOP SUB-VIEW PANELS (Local World + Operator Fleet) ==================== */
  private buildStudioSubViewBar(title: string, statusPill?: HTMLElement | null): HTMLElement {
    const bar = this.doc.createElement('div');
    bar.className = 'dm-studio-subview-bar';
    bar.id = 'dm-studio-subview-bar';

    const backBtn = this.doc.createElement('button');
    backBtn.id = 'dm-studio-subview-back';
    backBtn.type = 'button';
    backBtn.className = 'dm-btn dm-btn-sm';
    backBtn.textContent = this.t('embedBackStudio');
    backBtn.addEventListener('click', () => {
      this.studioSubView = 'hub';
      this.renderBody();
    });

    const sep = this.doc.createElement('span');
    sep.className = 'dm-crumb-sep';
    sep.setAttribute('aria-hidden', 'true');
    sep.textContent = '/';

    const titleEl = this.doc.createElement('span');
    titleEl.className = 'dm-studio-subview-title';
    titleEl.textContent = title;

    bar.append(backBtn, sep, titleEl);
    if (statusPill) bar.append(statusPill);
    return bar;
  }

  private buildLocalWorldCard(): HTMLElement {
    // Panel A: Local Worlds & .dme Runner
    const localCard = this.doc.createElement('section');
    localCard.className = 'dm-card';
    localCard.id = 'dm-host-local';
    localCard.style.display = 'flex';
    localCard.style.flexDirection = 'column';
    localCard.style.gap = '12px';

    const lHead = this.doc.createElement('div');
    lHead.className = 'dm-sec-head';
    const lHeadText = this.doc.createElement('div');
    const lTitle = this.doc.createElement('h2');
    lTitle.className = 'dm-sec-title';
    lTitle.textContent = this.t('localTitle');
    const lSub = this.doc.createElement('p');
    lSub.className = 'dm-sec-sub';
    lSub.textContent = this.t('localDesc');
    lHeadText.append(lTitle, lSub);
    const localQuickBtn = this.doc.createElement('button');
    localQuickBtn.type = 'button';
    localQuickBtn.className = 'dm-btn dm-btn-sm';
    localQuickBtn.textContent = this.t('localhostConnect');
    localQuickBtn.addEventListener('click', () => {
      this.adapter.launchGame({ address: `http://127.0.0.1:${this.localPort}`, title: 'Localhost' });
    });
    lHead.append(lHeadText, localQuickBtn);
    localCard.append(lHead);

    if (this.adapter.mode === 'native') {
      if (this.state.local.runningDme) {
        const running = this.state.local.runningDme;
        const banner = this.doc.createElement('div');
        banner.className = 'dm-running-banner';
        const info = this.doc.createElement('div');
        const bTitle = this.doc.createElement('strong');
        bTitle.textContent = this.t('runningLocal');
        const bMeta = this.doc.createElement('div');
        bMeta.className = 'muted selectable';
        bMeta.style.fontSize = '11.5px';
        bMeta.style.fontFamily = 'var(--mono)';
        bMeta.textContent = `${running.path} · ${running.httpUrl}`;
        info.append(bTitle, bMeta);
        const rBtns = this.doc.createElement('div');
        rBtns.style.display = 'flex';
        rBtns.style.gap = '6px';
        const connB = this.doc.createElement('button');
        connB.type = 'button';
        connB.className = 'dm-btn dm-btn-primary dm-btn-sm';
        connB.textContent = this.t('play');
        connB.addEventListener('click', () => this.adapter.launchGame({ address: running.httpUrl, title: running.path }));
        const stopB = this.doc.createElement('button');
        stopB.type = 'button';
        stopB.className = 'dm-btn dm-btn-danger dm-btn-sm';
        stopB.textContent = this.t('stopServer');
        stopB.addEventListener('click', () => this.adapter.stopLocalDme());
        rBtns.append(connB, stopB);
        banner.append(info, rBtns);
        localCard.append(banner);
      }

      const dirRow = this.doc.createElement('div');
      dirRow.style.display = 'flex';
      dirRow.style.gap = '6px';
      dirRow.style.flexWrap = 'wrap';
      const dirInput = this.doc.createElement('input');
      dirInput.className = 'dm-input';
      dirInput.style.flex = '1 1 200px';
      dirInput.placeholder = this.t('folderPh');
      dirInput.value = this.state.local.dir || '';
      const upBtn = this.doc.createElement('button');
      upBtn.type = 'button';
      upBtn.className = 'dm-btn dm-btn-sm';
      upBtn.textContent = '↑';
      upBtn.title = this.t('upDir');
      upBtn.addEventListener('click', () => this.adapter.scanLocal({ dir: dirInput.value, parent: true }));
      const scanBtn = this.doc.createElement('button');
      scanBtn.type = 'button';
      scanBtn.className = 'dm-btn dm-btn-sm';
      scanBtn.textContent = this.t('scanDir');
      scanBtn.addEventListener('click', () => this.adapter.scanLocal({ dir: dirInput.value }));
      dirRow.append(dirInput, upBtn, scanBtn);

      const optRow = this.doc.createElement('div');
      optRow.style.display = 'flex';
      optRow.style.alignItems = 'center';
      optRow.style.gap = '10px';
      optRow.style.fontSize = '12px';
      const portLbl = this.doc.createElement('label');
      portLbl.style.display = 'inline-flex';
      portLbl.style.alignItems = 'center';
      portLbl.style.gap = '6px';
      portLbl.textContent = 'HTTP Port';
      const portIn = this.doc.createElement('input');
      portIn.type = 'number';
      portIn.className = 'dm-input';
      portIn.style.width = '84px';
      portIn.style.height = '26px';
      portIn.value = String(this.localPort);
      portIn.addEventListener('change', () => {
        const n = Number(portIn.value);
        if (Number.isFinite(n) && n >= 1024 && n <= 65535) this.localPort = n;
      });
      portLbl.append(portIn);

      const lenLbl = this.doc.createElement('label');
      lenLbl.style.display = 'inline-flex';
      lenLbl.style.alignItems = 'center';
      lenLbl.style.gap = '5px';
      const lenChk = this.doc.createElement('input');
      lenChk.type = 'checkbox';
      lenChk.checked = this.localLenient;
      lenChk.addEventListener('change', () => { this.localLenient = lenChk.checked; });
      lenLbl.append(lenChk, this.t('lenientFlag'));
      optRow.append(portLbl, lenLbl);

      localCard.append(dirRow, optRow);

      if (this.state.local.error) {
        const err = this.doc.createElement('div');
        err.className = 'dm-feedback-box err';
        err.textContent = this.state.local.error;
        localCard.append(err);
      }

      const fileList = this.doc.createElement('div');
      fileList.className = 'dm-file-list';
      if ((this.state.local.entries ?? []).length === 0) {
        const e = this.doc.createElement('div');
        e.className = 'dm-empty';
        e.textContent = this.t('scanDir');
        fileList.append(e);
      } else {
        for (const entry of this.state.local.entries) {
          const row = this.doc.createElement('div');
          row.className = 'dm-file-row';
          if (entry.isDir) {
            const btn = this.doc.createElement('button');
            btn.type = 'button';
            btn.className = 'dm-file-dir-btn';
            const ico = this.doc.createElement('span');
            ico.style.display = 'inline-flex';
            this.setIcon(ico, ICONS.folder);
            const txt = this.doc.createElement('span');
            txt.textContent = entry.name;
            btn.append(ico, txt);
            btn.addEventListener('click', () => this.adapter.scanLocal({ dir: entry.path }));
            row.append(btn);
          } else {
            const nameWrap = this.doc.createElement('span');
            nameWrap.className = 'dm-file-name';
            const ico = this.doc.createElement('span');
            ico.style.display = 'inline-flex';
            this.setIcon(ico, ICONS.file);
            const txt = this.doc.createElement('span');
            txt.textContent = entry.name;
            nameWrap.append(ico, txt);
            const runB = this.doc.createElement('button');
            runB.type = 'button';
            runB.className = 'dm-btn dm-btn-primary dm-btn-sm';
            runB.textContent = this.t('runDme');
            runB.addEventListener('click', () => this.adapter.runLocalDme({
              dmePath: entry.path,
              port: this.localPort,
              lenient: this.localLenient,
            }));
            row.append(nameWrap, runB);
          }
          fileList.append(row);
        }
      }
      localCard.append(fileList);
    } else {
      const hint = this.doc.createElement('p');
      hint.className = 'muted';
      hint.style.margin = '0';
      hint.textContent = this.t('localWebHint');
      const code = this.doc.createElement('code');
      code.className = 'dm-feedback-box selectable';
      code.style.fontFamily = 'var(--mono)';
      code.textContent = 'dmrun run path/to/world.dme --lenient --http 8380';
      localCard.append(hint, code);
    }
    return localCard;
  }

  private buildHostFleetCard(): HTMLElement {
    // Panel B: Operator Console & Fleet (Local / Remote VPS)
    const fleetCard = this.doc.createElement('section');
    fleetCard.className = 'dm-card';
    fleetCard.id = 'dm-host-fleet';
    fleetCard.style.display = 'flex';
    fleetCard.style.flexDirection = 'column';
    fleetCard.style.gap = '12px';

    const fHead = this.doc.createElement('div');
    fHead.className = 'dm-sec-head';
    const fHeadText = this.doc.createElement('div');
    const fTitle = this.doc.createElement('h2');
    fTitle.className = 'dm-sec-title';
    fTitle.textContent = this.t('hostFleetTitle');
    const fSub = this.doc.createElement('p');
    fSub.className = 'dm-sec-sub';
    fSub.textContent = this.t('hostFleetDesc');
    fHeadText.append(fTitle, fSub);

    const openOpBtn = this.doc.createElement('button');
    openOpBtn.id = 'dm-open-operator';
    openOpBtn.type = 'button';
    openOpBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
    openOpBtn.textContent = this.t('openConsole');
    openOpBtn.addEventListener('click', () => {
      if (this.adapter.mode === 'native') {
        this.showToast(this.t('studioLaunching'), 'info');
      }
      this.adapter.openStudio({
        persona: 'operator',
        workspace: this.workspaceInput || this.state.studio.workspace,
        remote: this.adapter.mode === 'web' || this.hostFleetRemote,
        remoteUrl: this.remoteStudioUrl,
        remoteToken: this.remoteStudioToken || undefined,
      });
    });
    fHead.append(fHeadText, openOpBtn);
    fleetCard.append(fHead);

    const isRemote = this.adapter.mode === 'web' || this.hostFleetRemote;
    if (this.adapter.mode === 'native') {
      const modeSeg = this.doc.createElement('div');
      modeSeg.className = 'dm-seg';
      modeSeg.style.alignSelf = 'flex-start';
      const localBtn = this.doc.createElement('button');
      localBtn.type = 'button';
      localBtn.setAttribute('aria-pressed', String(!this.hostFleetRemote));
      localBtn.textContent = this.t('fleetLocal');
      localBtn.addEventListener('click', () => {
        this.hostFleetRemote = false;
        this.adapter.refreshStudio({ workspace: this.workspaceInput || this.state.studio.workspace, remote: false });
        this.renderBody();
      });
      const remoteBtn = this.doc.createElement('button');
      remoteBtn.type = 'button';
      remoteBtn.setAttribute('aria-pressed', String(this.hostFleetRemote));
      remoteBtn.textContent = this.t('fleetRemote');
      remoteBtn.addEventListener('click', () => {
        this.hostFleetRemote = true;
        this.renderBody();
      });
      modeSeg.append(localBtn, remoteBtn);
      fleetCard.append(modeSeg);
    }

    if (isRemote) {
      const rRow = this.doc.createElement('div');
      rRow.style.display = 'flex';
      rRow.style.gap = '6px';
      rRow.style.flexWrap = 'wrap';
      const urlIn = this.doc.createElement('input');
      urlIn.className = 'dm-input';
      urlIn.style.flex = '1 1 180px';
      urlIn.placeholder = this.t('remoteUrlPh');
      urlIn.value = this.remoteStudioUrl;
      urlIn.addEventListener('input', () => { this.remoteStudioUrl = urlIn.value; });
      const tokIn = this.doc.createElement('input');
      tokIn.type = 'password';
      tokIn.className = 'dm-input';
      tokIn.style.flex = '1 1 130px';
      tokIn.placeholder = this.t('remoteTokenPh');
      tokIn.value = this.remoteStudioToken;
      tokIn.addEventListener('input', () => { this.remoteStudioToken = tokIn.value; });
      const refB = this.doc.createElement('button');
      refB.type = 'button';
      refB.className = 'dm-btn dm-btn-sm';
      refB.textContent = this.t('refresh');
      refB.addEventListener('click', () => this.adapter.refreshStudio({
        remote: true,
        remoteUrl: this.remoteStudioUrl,
        remoteToken: this.remoteStudioToken || undefined,
      }));
      rRow.append(urlIn, tokIn, refB);
      fleetCard.append(rRow);
    }

    if (this.state.studio.fleet.error) {
      const err = this.doc.createElement('div');
      err.className = 'dm-feedback-box err';
      err.textContent = this.state.studio.fleet.error;
      fleetCard.append(err);
    }

    const fleetList = this.doc.createElement('div');
    fleetList.className = 'dm-fleet-list';
    const instances = this.state.studio.fleet.instances ?? [];
    if (instances.length === 0) {
      const empty = this.doc.createElement('div');
      empty.className = 'dm-empty';
      empty.textContent = this.t('noFleet');
      fleetList.append(empty);
    } else {
      for (const inst of instances) {
        const item = this.doc.createElement('div');
        item.className = 'dm-fleet-item';
        const left = this.doc.createElement('div');
        left.style.display = 'flex';
        left.style.flexDirection = 'column';
        left.style.gap = '4px';
        const row1 = this.doc.createElement('div');
        row1.style.display = 'flex';
        row1.style.alignItems = 'center';
        row1.style.gap = '7px';
        const nm = this.doc.createElement('strong');
        nm.textContent = inst.name;
        row1.append(this.makeStatusPill(inst.online), nm);
        if (inst.branch) row1.append(this.makePill(`${inst.branch}${inst.commit ? `@${inst.commit.slice(0, 7)}` : ''}`, 'mono'));
        if (inst.activeTestMerges && inst.activeTestMerges > 0) {
          row1.append(this.makePill(`PR×${inst.activeTestMerges}`, 'accent'));
        }
        const row2 = this.doc.createElement('div');
        row2.className = 'muted mono';
        row2.style.fontSize = '11.5px';
        row2.textContent = `:${inst.httpPort} · ${inst.players} ${this.t('players')} · ${inst.state}`;
        left.append(row1, row2);

        const playB = this.doc.createElement('button');
        playB.type = 'button';
        playB.className = 'dm-btn dm-btn-primary dm-btn-sm';
        playB.textContent = this.t('play');
        playB.addEventListener('click', () => this.adapter.launchGame({ address: inst.connectUrl, title: inst.name }));
        item.append(left, playB);
        fleetList.append(item);
      }
    }
    fleetCard.append(fleetList);
    if (this.adapter.mode === 'native') {
      fleetCard.append(this.buildHostCkeyNotice());
    }
    return fleetCard;
  }

  /* ==================== TAB 3: WORKSHOP (Local World + Operator + DMI / GAGS / DMM / Dev Cards) ==================== */
  private renderStudioTab(wrap: HTMLElement): void {
    if (this.studioSubView === 'local') {
      const runningPill = this.state.local.runningDme ? this.makePill(this.t('runningShort'), 'ok') : null;
      wrap.append(this.buildStudioSubViewBar(this.t('localCardTitle'), runningPill));
      wrap.append(this.buildLocalWorldCard());
      return;
    }

    if (this.studioSubView === 'host') {
      const count = (this.state.studio.fleet.instances ?? []).length;
      const countPill = count > 0
        ? this.makePill(this.t('fleetCountLabel').replace('{n}', String(count)), 'accent mono')
        : null;
      wrap.append(this.buildStudioSubViewBar(this.t('hostCardTitle'), countPill));
      wrap.append(this.buildHostFleetCard());
      return;
    }

    const st = this.state.studio;

    const topCard = this.doc.createElement('section');
    topCard.className = 'dm-card';
    topCard.id = 'dm-studio-header';
    topCard.style.display = 'flex';
    topCard.style.flexDirection = 'column';
    topCard.style.gap = '12px';

    const head = this.doc.createElement('div');
    head.className = 'dm-sec-head';
    const hLeft = this.doc.createElement('div');
    const hTitle = this.doc.createElement('h2');
    hTitle.className = 'dm-sec-title';
    hTitle.textContent = this.t('studioTitle');
    const hSub = this.doc.createElement('p');
    hSub.className = 'dm-sec-sub';
    hSub.textContent = this.t('studioDesc');
    hLeft.append(hTitle, hSub);

    const badge = this.doc.createElement('span');
    if (this.adapter.mode === 'native') {
      const ready = st.engineAvailable && st.studioDistAvailable;
      badge.className = ready ? 'dm-pill ok' : 'dm-pill warn';
      badge.textContent = this.t(ready ? 'engineReady' : 'engineMissing');
      if (st.enginePath) badge.title = st.enginePath;
    } else {
      badge.className = 'dm-pill accent';
      badge.textContent = this.t('fleetRemote');
    }
    head.append(hLeft, badge);
    topCard.append(head);

    if (this.adapter.mode === 'native') {
      if (!st.engineAvailable || !st.studioDistAvailable) {
        const hint = this.doc.createElement('div');
        hint.className = 'dm-feedback-box';
        hint.textContent = this.t('engineMissingHint');
        topCard.append(hint);
      }

      const wsRow = this.doc.createElement('div');
      wsRow.style.display = 'flex';
      wsRow.style.gap = '8px';
      wsRow.style.flexWrap = 'wrap';
      const wsIn = this.doc.createElement('input');
      wsIn.id = 'dm-studio-workspace';
      wsIn.className = 'dm-input';
      wsIn.style.flex = '1 1 260px';
      wsIn.placeholder = this.t('workspacePh');
      wsIn.value = this.workspaceInput || st.workspace || '';
      wsIn.addEventListener('input', () => { this.workspaceInput = wsIn.value; });
      const scanB = this.doc.createElement('button');
      scanB.type = 'button';
      scanB.className = 'dm-btn';
      scanB.textContent = this.t('scanDir');
      scanB.addEventListener('click', () => this.adapter.refreshStudio({ workspace: wsIn.value }));
      wsRow.append(wsIn, scanB);
      topCard.append(wsRow);

      if ((st.detectedWorkspaces ?? []).length > 0) {
        const chips = this.doc.createElement('div');
        chips.className = 'dm-recent-chips';
        for (const ws of st.detectedWorkspaces) {
          const b = this.doc.createElement('button');
          b.type = 'button';
          b.className = 'dm-chip-btn';
          b.textContent = ws.label;
          b.title = ws.path;
          b.addEventListener('click', () => {
            this.workspaceInput = ws.path;
            this.adapter.refreshStudio({ workspace: ws.path });
            this.renderBody();
          });
          chips.append(b);
        }
        topCard.append(chips);
      }

      if (st.assetCounts) {
        const counts = st.assetCounts;
        const plus = counts.truncated ? '+' : '';
        const pills = this.doc.createElement('div');
        pills.className = 'dm-station-tags';
        pills.append(
          this.makePill(`.dmi ${counts.dmi}${plus}`, 'mono'),
          this.makePill(`.dmm ${counts.dmm}${plus}`, 'mono'),
          this.makePill(`.dme ${counts.dme}${plus}`, 'mono'),
          this.makePill(`GAGS ${counts.gags}${plus}`, 'mono'),
        );
        topCard.append(pills);
      }
    } else {
      const rRow = this.doc.createElement('div');
      rRow.style.display = 'flex';
      rRow.style.gap = '8px';
      rRow.style.flexWrap = 'wrap';
      const urlIn = this.doc.createElement('input');
      urlIn.className = 'dm-input';
      urlIn.style.flex = '1 1 260px';
      urlIn.placeholder = this.t('remoteUrlPh');
      urlIn.value = this.remoteStudioUrl;
      urlIn.addEventListener('input', () => { this.remoteStudioUrl = urlIn.value; });
      rRow.append(urlIn);
      topCard.append(rRow);
    }

    wrap.append(topCard);

    // Unified 6-card Workshop Grid: Local Worlds + Operator Console + DMI + GAGS + DMM + Developer
    const grid = this.doc.createElement('div');
    grid.className = 'dm-atelier-grid';

    const counts = st.assetCounts;
    const plus = counts?.truncated ? '+' : '';
    const fleetCount = (st.fleet.instances ?? []).length;

    const makeCardHead = (iconSvg: string, pill?: HTMLElement | null): HTMLElement => {
      const row = this.doc.createElement('div');
      row.className = 'dm-atelier-card-head';
      const ico = this.doc.createElement('div');
      ico.className = 'dm-atelier-icon';
      this.setIcon(ico, iconSvg);
      row.append(ico);
      if (pill) row.append(pill);
      return row;
    };

    // Card 1: Local Worlds (in-app native runner)
    {
      const card = this.doc.createElement('article');
      card.className = 'dm-atelier-card';
      card.dataset.studioCard = 'local';
      const pill = this.state.local.runningDme
        ? this.makePill(this.t('runningShort'), 'ok')
        : counts
          ? this.makePill(`.dme ${counts.dme}${plus}`, 'mono')
          : null;
      const title = this.doc.createElement('h3');
      title.className = 'dm-atelier-title';
      title.textContent = this.t('localCardTitle');
      const desc = this.doc.createElement('p');
      desc.className = 'dm-atelier-desc';
      desc.textContent = this.t('localDesc');
      const launch = this.doc.createElement('button');
      launch.type = 'button';
      launch.dataset.studioOpenCard = 'local';
      launch.className = 'dm-btn dm-btn-primary dm-btn-sm';
      launch.style.alignSelf = 'flex-start';
      launch.textContent = this.t('openTool');
      launch.addEventListener('click', () => this.openStudioSubView('local'));
      card.append(makeCardHead(ICONS.folder, pill), title, desc, launch);
      grid.append(card);
    }

    // Card 2: Operator Console (in-app native fleet console + Studio #operator)
    {
      const card = this.doc.createElement('article');
      card.className = 'dm-atelier-card';
      card.dataset.studioCard = 'host';
      const pill = fleetCount > 0
        ? this.makePill(this.t('fleetCountLabel').replace('{n}', String(fleetCount)), 'accent mono')
        : null;
      const title = this.doc.createElement('h3');
      title.className = 'dm-atelier-title';
      title.textContent = this.t('hostCardTitle');
      const desc = this.doc.createElement('p');
      desc.className = 'dm-atelier-desc';
      desc.textContent = this.t('hostFleetDesc');
      const launch = this.doc.createElement('button');
      launch.type = 'button';
      launch.dataset.studioOpenCard = 'host';
      launch.className = 'dm-btn dm-btn-primary dm-btn-sm';
      launch.style.alignSelf = 'flex-start';
      launch.textContent = this.t('openTool');
      launch.addEventListener('click', () => this.openStudioSubView('host'));
      card.append(makeCardHead(ICONS.host, pill), title, desc, launch);
      grid.append(card);
    }

    // Cards 3–6: Built-in Studio Ateliers & Developer Workbench
    const ateliers: Array<{ persona: StudioPersona; title: CopyKey; desc: CopyKey; icon: string; pill?: HTMLElement | null }> = [
      { persona: 'dmi', title: 'toolDmiTitle', desc: 'toolDmiDesc', icon: ICONS.orbit, pill: counts ? this.makePill(`.dmi ${counts.dmi}${plus}`, 'mono') : null },
      { persona: 'gags', title: 'toolGagsTitle', desc: 'toolGagsDesc', icon: ICONS.palette, pill: counts ? this.makePill(`GAGS ${counts.gags}${plus}`, 'mono') : null },
      { persona: 'dmm', title: 'toolDmmTitle', desc: 'toolDmmDesc', icon: ICONS.sites, pill: counts ? this.makePill(`.dmm ${counts.dmm}${plus}`, 'mono') : null },
      { persona: 'developer', title: 'toolDevTitle', desc: 'toolDevDesc', icon: ICONS.studio },
    ];
    for (const item of ateliers) {
      const card = this.doc.createElement('article');
      card.className = 'dm-atelier-card';
      card.dataset.studioCard = item.persona;
      const title = this.doc.createElement('h3');
      title.className = 'dm-atelier-title';
      title.textContent = this.t(item.title);
      const desc = this.doc.createElement('p');
      desc.className = 'dm-atelier-desc';
      desc.textContent = this.t(item.desc);
      const launch = this.doc.createElement('button');
      launch.type = 'button';
      launch.dataset.studioPersona = item.persona;
      launch.className = 'dm-btn dm-btn-primary dm-btn-sm';
      launch.style.alignSelf = 'flex-start';
      launch.textContent = this.t('openTool');
      launch.addEventListener('click', () => {
        if (this.adapter.mode === 'native') {
          this.showToast(this.t('studioLaunching'), 'info');
        }
        this.adapter.openStudio({
          persona: item.persona,
          workspace: this.workspaceInput || st.workspace,
          remote: this.adapter.mode === 'web',
          remoteUrl: this.remoteStudioUrl,
          remoteToken: this.remoteStudioToken || undefined,
        });
      });
      card.append(makeCardHead(item.icon, item.pill), title, desc, launch);
      grid.append(card);
    }
    wrap.append(grid);

    if (st.vscodeExtPath) {
      const ext = this.doc.createElement('div');
      ext.className = 'dm-feedback-box selectable';
      ext.style.fontFamily = 'var(--mono)';
      ext.textContent = `${this.t('vscodeExt')}: ${st.vscodeExtPath}`;
      wrap.append(ext);
    }
  }

  /* ==================== MODALS (Station Dossier + Add Station + Auth + Quick Connect + Web Studio Launch) ==================== */
  private renderModal(): void {
    this.modalBackEl.replaceChildren();
    if (this.quickOpen) {
      this.renderQuickConnectModal();
      this.modalBackEl.classList.add('open');
      this.modalBackEl.setAttribute('aria-hidden', 'false');
      return;
    }
    if (this.dossierAddress !== null) {
      this.renderDossierModal(this.dossierAddress);
      this.modalBackEl.classList.add('open');
      this.modalBackEl.setAttribute('aria-hidden', 'false');
      return;
    }
    if (this.addStationModalOpen) {
      this.renderAddStationModal();
      this.modalBackEl.classList.add('open');
      this.modalBackEl.setAttribute('aria-hidden', 'false');
      return;
    }
    if (this.changelogModalOpen) {
      this.renderChangelogModal();
      this.modalBackEl.classList.add('open');
      this.modalBackEl.setAttribute('aria-hidden', 'false');
      return;
    }
    if (this.studioModalPersona !== null) {
      this.renderStudioModal(this.studioModalPersona);
      this.modalBackEl.classList.add('open');
      this.modalBackEl.setAttribute('aria-hidden', 'false');
      return;
    }
    if (this.authModalAddress !== null) {
      this.renderAuthModal(this.authModalAddress);
      this.modalBackEl.classList.add('open');
      this.modalBackEl.setAttribute('aria-hidden', 'false');
      return;
    }
    this.closeModals();
  }

  private renderChangelogModal(): void {
    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card dm-changelog-modal';
    card.id = 'dm-changelog-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const u = this.updaterState;
    const versionRaw = u?.latestVersion || this.releases.version || this.state.version || '';
    const verText = versionRaw && versionRaw !== 'latest'
      ? (versionRaw.startsWith('v') ? versionRaw : `v${versionRaw}`)
      : '';
    const notesMd = (u?.releaseNotes && u.releaseNotes.trim())
      || (this.releases.releaseNotes && this.releases.releaseNotes.trim())
      || '';

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const titleWrap = this.doc.createElement('div');
    titleWrap.className = 'dm-download-title-group';
    const h = this.doc.createElement('h3');
    h.textContent = this.t('changelogTitle');
    titleWrap.append(h);
    if (verText) {
      const vp = this.doc.createElement('span');
      vp.className = 'dm-pill accent mono';
      vp.textContent = verText;
      titleWrap.append(vp);
    }
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(titleWrap, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';
    if (this.releases.publishedAt) {
      const pub = this.doc.createElement('div');
      pub.className = 'dm-changelog-date';
      pub.textContent = `${this.t('changelogPublishedAt')}${this.releases.publishedAt.slice(0, 10)}`;
      body.append(pub);
    }

    const mdWrap = this.doc.createElement('div');
    mdWrap.id = 'dm-changelog-modal-body';
    mdWrap.className = 'dm-changelog-body dm-changelog-modal-scroll dm-md-body';
    if (notesMd) {
      renderMarkdownInto(this.doc, mdWrap, notesMd);
    } else {
      const empty = this.doc.createElement('p');
      empty.className = 'dm-md-p';
      empty.textContent = this.t('changelogEmpty');
      mdWrap.append(empty);
    }
    body.append(mdWrap);

    const footer = this.doc.createElement('div');
    footer.className = 'dm-modal-actions';
    if (this.adapter.mode === 'native' && u?.status === 'available') {
      const installBtn = this.doc.createElement('button');
      installBtn.type = 'button';
      installBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      installBtn.textContent = this.t('updateNowBtn');
      installBtn.addEventListener('click', () => {
        this.closeModals();
        this.adapter.installUpdate?.();
      });
      footer.append(installBtn);
    }
    if (this.adapter.mode === 'native') {
      const settingsBtn = this.doc.createElement('button');
      settingsBtn.type = 'button';
      settingsBtn.className = 'dm-btn dm-btn-sm';
      settingsBtn.textContent = this.t('changelogOpenSettings');
      settingsBtn.addEventListener('click', () => {
        this.closeModals();
        if (this.options.onOpenSettings) this.options.onOpenSettings('update');
        else this.settingsOverlay?.open('update');
      });
      footer.append(settingsBtn);
    }
    const okBtn = this.doc.createElement('button');
    okBtn.type = 'button';
    okBtn.className = 'dm-btn dm-btn-sm';
    okBtn.textContent = this.t('winClose');
    okBtn.addEventListener('click', () => this.closeModals());
    footer.append(okBtn);
    body.append(footer);

    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private renderDossierModal(address: string): void {
    const stations = this.buildUnifiedStations();
    const norm = normalizeHttpBase(address) || address;
    const st = stations.find((s) => s.httpBase === norm || s.address === address) ?? null;
    if (!st) {
      this.closeModals();
      return;
    }

    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card';
    card.id = 'dm-dossier-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.textContent = this.t('dossierTitle');
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';

    // Banner preview strip
    const bannerWrap = this.doc.createElement('div');
    bannerWrap.className = 'dm-dossier-banner';
    const defaultArt = defaultHeroStationArtUrl(this.adapter.mode);
    const artUrl = resolveHeroArtUrl({
      bannerUrl: st.bannerUrl,
      presetBanner: this.state.presetBrand?.heroBanner,
      mode: this.adapter.mode,
    });
    const img = this.doc.createElement('img');
    img.src = artUrl;
    img.alt = '';
    img.addEventListener('error', () => {
      if (img.dataset.fallbackApplied === 'true') return;
      img.dataset.fallbackApplied = 'true';
      img.src = defaultArt;
    });
    const overlay = this.doc.createElement('div');
    overlay.className = 'dm-dossier-banner-overlay';
    const titleEl = this.doc.createElement('h4');
    titleEl.className = 'dm-dossier-banner-title';
    titleEl.textContent = st.name;
    overlay.append(titleEl, this.makeStatusPill(st.online));
    bannerWrap.append(img, overlay);
    body.append(bannerWrap);

    // Description / live name
    if (st.liveName && st.liveName !== st.name) {
      const liveEl = this.doc.createElement('div');
      liveEl.style.fontWeight = '620';
      liveEl.style.fontSize = '13px';
      liveEl.textContent = st.liveName;
      body.append(liveEl);
    }
    if (st.description) {
      const descEl = this.doc.createElement('p');
      descEl.className = 'muted';
      descEl.style.margin = '0';
      descEl.style.fontSize = '12.5px';
      descEl.textContent = st.description;
      body.append(descEl);
    }

    // Metadata key-value grid
    const grid = this.doc.createElement('div');
    grid.className = 'dm-dossier-grid';

    const addKv = (label: string, value: string, opts?: { full?: boolean; mono?: boolean; copyValue?: string }) => {
      const kv = this.doc.createElement('div');
      kv.className = opts?.full ? 'dm-dossier-kv full' : 'dm-dossier-kv';
      const k = this.doc.createElement('span');
      k.className = 'dm-dossier-k';
      k.textContent = label;
      kv.append(k);
      if (opts?.copyValue) {
        const row = this.doc.createElement('div');
        row.className = 'dm-dossier-addr-row';
        const v = this.doc.createElement('span');
        v.className = `dm-dossier-v selectable${opts.mono ? ' mono' : ''}`;
        v.textContent = value;
        const copyB = this.doc.createElement('button');
        copyB.type = 'button';
        copyB.className = 'icon-btn';
        copyB.title = this.t('copySnippet');
        copyB.setAttribute('aria-label', this.t('copySnippet'));
        this.setIcon(copyB, ICONS.copy);
        copyB.addEventListener('click', () => {
          void this.win.navigator?.clipboard?.writeText?.(opts.copyValue!).catch(() => {});
          this.showToast(this.t('copied'), 'success');
        });
        row.append(v, copyB);
        kv.append(row);
      } else {
        const v = this.doc.createElement('span');
        v.className = `dm-dossier-v selectable${opts?.mono ? ' mono' : ''}`;
        v.textContent = value;
        kv.append(v);
      }
      grid.append(kv);
    };

    addKv(this.t('dossierAddress'), st.address, { full: true, mono: true, copyValue: st.address });

    const playerVal = st.players !== null
      ? (st.maxPlayers ? `${st.players} / ${st.maxPlayers}` : this.formatPlayersCount(st.players))
      : '—';
    addKv(this.t('players'), playerVal, { mono: true });
    addKv(this.t('dossierLatency'), st.rttMs !== null ? `${Math.round(st.rttMs)} ms` : '—', { mono: true });
    if (st.codebase) addKv(this.t('dossierCodebase'), st.codebase);
    if (st.language) addKv(this.t('dossierLanguage'), st.language);

    const authBits: string[] = [];
    if (st.signedIn) authBits.push(this.t('signedIn'));
    if (st.ssoLabel) authBits.push(`SSO · ${st.ssoLabel}`);
    if (st.authMode) authBits.push(st.authMode);
    if (st.pubkeyAuth) authBits.push('Ed25519');
    if (authBits.length > 0) {
      addKv(this.t('dossierAuth'), authBits.join(' · '), { full: !st.codebase || !st.language });
    }
    body.append(grid);

    if (st.tags.length > 0) {
      const tags = this.doc.createElement('div');
      tags.className = 'dm-station-tags';
      for (const tag of st.tags) tags.append(this.makePill(tag, 'accent'));
      body.append(tags);
    }

    // Dossier actions
    const actions = this.doc.createElement('div');
    actions.className = 'dm-dossier-actions';

    const playB = this.doc.createElement('button');
    playB.id = 'dm-dossier-play';
    playB.type = 'button';
    playB.className = 'dm-btn dm-btn-primary';
    const playIco = this.doc.createElement('span');
    playIco.style.display = 'inline-flex';
    this.setIcon(playIco, ICONS.play);
    const playTxt = this.doc.createElement('span');
    playTxt.textContent = this.adapter.mode === 'web' ? this.t('playBrowser') : this.t('playStation');
    playB.append(playIco, playTxt);
    if (this.adapter.mode === 'web' && !st.webUrl) {
      playB.disabled = true;
      playB.title = this.t('playBrowserDisabled');
    }
    playB.addEventListener('click', () => {
      if (this.adapter.mode === 'web' && !st.webUrl) return;
      this.closeModals();
      this.adapter.launchGame({ address: st.address, webUrl: st.webUrl, title: st.name });
    });

    const probeB = this.doc.createElement('button');
    probeB.id = 'dm-dossier-probe';
    probeB.type = 'button';
    probeB.className = 'dm-btn';
    const probeIco = this.doc.createElement('span');
    probeIco.style.display = 'inline-flex';
    this.setIcon(probeIco, ICONS.refresh);
    const probeTxt = this.doc.createElement('span');
    probeTxt.textContent = this.t('probe');
    probeB.append(probeIco, probeTxt);
    probeB.addEventListener('click', () => {
      this.adapter.probeServer(st.address);
    });

    const favB = this.doc.createElement('button');
    favB.id = 'dm-dossier-fav';
    favB.type = 'button';
    favB.className = 'dm-btn';
    const favIco = this.doc.createElement('span');
    favIco.style.display = 'inline-flex';
    this.setIcon(favIco, st.isFavorite ? ICONS.starFill : ICONS.star);
    const favTxt = this.doc.createElement('span');
    favTxt.textContent = this.t(st.isFavorite ? 'favoriteRemove' : 'favoriteAdd');
    favB.append(favIco, favTxt);
    favB.addEventListener('click', () => {
      if (st.isFavorite) this.adapter.removeFavorite(st.address);
      else this.adapter.saveFavorite({ name: st.name, address: st.address, description: st.description });
    });

    actions.append(playB, probeB, favB);

    if (this.adapter.mode === 'native') {
      const authB = this.doc.createElement('button');
      authB.id = 'dm-dossier-auth';
      authB.type = 'button';
      authB.className = 'dm-btn';
      const kIco = this.doc.createElement('span');
      kIco.style.display = 'inline-flex';
      this.setIcon(kIco, ICONS.key);
      const kTxt = this.doc.createElement('span');
      kTxt.textContent = st.signedIn ? `${this.t('auth')} (${this.t('signedIn')})` : this.t('auth');
      authB.append(kIco, kTxt);
      authB.addEventListener('click', () => this.openAuthModal(st.httpBase));
      actions.append(authB);
    } else {
      const natB = this.doc.createElement('button');
      natB.id = 'dm-dossier-native';
      natB.type = 'button';
      natB.className = 'dm-btn';
      natB.textContent = this.t('launchNative');
      natB.addEventListener('click', () => {
        this.closeModals();
        this.adapter.launchGame({ address: st.address, title: st.name, viaProtocol: true });
      });
      actions.append(natB);
    }

    body.append(actions);
    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private renderAddStationModal(): void {
    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card';
    card.id = 'dm-add-station-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.textContent = this.t('addStationModalTitle');
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const form = this.doc.createElement('form');
    form.id = 'dm-add-station-form';
    form.className = 'dm-modal-body';

    const nameField = this.doc.createElement('div');
    nameField.className = 'dm-field';
    const nameLbl = this.doc.createElement('label');
    nameLbl.htmlFor = 'dm-add-station-name';
    nameLbl.textContent = this.t('stationNamePh');
    const nameIn = this.doc.createElement('input');
    nameIn.id = 'dm-add-station-name';
    nameIn.type = 'text';
    nameIn.className = 'dm-input';
    nameIn.placeholder = this.t('stationNamePh');
    nameField.append(nameLbl, nameIn);

    const addrField = this.doc.createElement('div');
    addrField.className = 'dm-field';
    const addrLbl = this.doc.createElement('label');
    addrLbl.htmlFor = 'dm-add-station-addr';
    addrLbl.textContent = this.t('dossierAddress');
    const addrIn = this.doc.createElement('input');
    addrIn.id = 'dm-add-station-addr';
    addrIn.type = 'text';
    addrIn.className = 'dm-input';
    addrIn.placeholder = this.t('stationAddrPh');
    addrIn.required = true;
    addrField.append(addrLbl, addrIn);

    const descField = this.doc.createElement('div');
    descField.className = 'dm-field';
    const descLbl = this.doc.createElement('label');
    descLbl.htmlFor = 'dm-add-station-desc';
    descLbl.textContent = this.t('stationDescPh');
    const descIn = this.doc.createElement('input');
    descIn.id = 'dm-add-station-desc';
    descIn.type = 'text';
    descIn.className = 'dm-input';
    descIn.placeholder = this.t('stationDescPh');
    descField.append(descLbl, descIn);

    const btnRow = this.doc.createElement('div');
    btnRow.className = 'dm-dossier-actions';
    btnRow.style.justifyContent = 'flex-end';
    const cancelB = this.doc.createElement('button');
    cancelB.type = 'button';
    cancelB.className = 'dm-btn';
    cancelB.textContent = this.t('cancel');
    cancelB.addEventListener('click', () => this.closeModals());
    const saveB = this.doc.createElement('button');
    saveB.id = 'dm-add-station-submit';
    saveB.type = 'submit';
    saveB.className = 'dm-btn dm-btn-primary';
    saveB.textContent = this.t('save');
    btnRow.append(cancelB, saveB);

    form.append(nameField, addrField, descField, btnRow);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const addr = addrIn.value.trim();
      if (!addr) return;
      const name = nameIn.value.trim() || displayHostWithPort(addr) || addr;
      const desc = descIn.value.trim();
      this.selectedAddress = normalizeHttpBase(addr) || addr;
      this.adapter.saveFavorite({ name, address: addr, description: desc });
      this.adapter.probeServer(addr);
      this.closeModals();
      this.renderBody();
    });

    card.append(head, form);
    this.modalBackEl.append(card);
  }

  private studioPersonaTitle(persona: StudioPersona): string {
    switch (persona) {
      case 'dmi': return this.t('toolDmiTitle');
      case 'gags': return this.t('toolGagsTitle');
      case 'dmm': return this.t('toolDmmTitle');
      case 'operator': return this.t('hostFleetTitle');
      default: return this.t('toolDevTitle');
    }
  }

  private renderStudioModal(persona: StudioPersona): void {
    const toolLabel = this.studioPersonaTitle(persona);
    const protocolUrl = buildDmrunStudioProtocolUrl(persona);

    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card';
    card.id = 'dm-studio-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.textContent = `${toolLabel} · ${this.t('studioModalTitle')}`;
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';

    const sub = this.doc.createElement('p');
    sub.className = 'dm-studio-option-desc';
    sub.textContent = this.t('studioModalSub').replace('{tool}', toolLabel);
    body.append(sub);

    // Action 1: Wake installed Desktop Client Studio via dmrun://studio?tool=<tool>
    const opt1 = this.doc.createElement('div');
    opt1.className = 'dm-studio-option';
    const opt1Head = this.doc.createElement('div');
    opt1Head.className = 'dm-studio-option-head';
    opt1Head.append(
      this.doc.createTextNode(this.t('studioOptDesktopTitle')),
      this.makePill(protocolUrl, 'mono accent'),
    );
    const opt1Desc = this.doc.createElement('p');
    opt1Desc.className = 'dm-studio-option-desc';
    opt1Desc.textContent = this.t('studioOptDesktopDesc');
    const protoBtn = this.doc.createElement('button');
    protoBtn.id = 'dm-studio-modal-protocol';
    protoBtn.type = 'button';
    protoBtn.className = 'dm-btn dm-btn-primary';
    protoBtn.textContent = this.t('studioOptDesktopBtn');
    protoBtn.addEventListener('click', () => {
      if (this.adapter.openStudioProtocol) this.adapter.openStudioProtocol(persona);
      else this.adapter.openExternal(protocolUrl);
      this.showToast(this.t('studioOptDesktopToast'), 'info');
    });
    opt1.append(opt1Head, opt1Desc, protoBtn);

    // Action 2: Connect Local / Remote DMRun Studio service (probes /api/v1/instances)
    const opt2 = this.doc.createElement('form');
    opt2.className = 'dm-studio-option';
    const opt2Head = this.doc.createElement('div');
    opt2Head.className = 'dm-studio-option-head';
    opt2Head.textContent = this.t('studioOptRemoteTitle');
    const opt2Desc = this.doc.createElement('p');
    opt2Desc.className = 'dm-studio-option-desc';
    opt2Desc.textContent = this.t('studioOptRemoteDesc');

    const urlField = this.doc.createElement('div');
    urlField.className = 'dm-field';
    const urlLbl = this.doc.createElement('label');
    urlLbl.htmlFor = 'dm-studio-modal-url';
    urlLbl.textContent = this.t('studioOptRemoteUrlLabel');
    const urlIn = this.doc.createElement('input');
    urlIn.id = 'dm-studio-modal-url';
    urlIn.type = 'text';
    urlIn.className = 'dm-input';
    urlIn.placeholder = 'http://127.0.0.1:8394';
    urlIn.value = this.studioModalUrl;
    urlIn.addEventListener('input', () => { this.studioModalUrl = urlIn.value; });
    urlField.append(urlLbl, urlIn);

    const tokField = this.doc.createElement('div');
    tokField.className = 'dm-field';
    const tokLbl = this.doc.createElement('label');
    tokLbl.htmlFor = 'dm-studio-modal-token';
    tokLbl.textContent = this.t('studioOptRemoteTokenLabel');
    const tokIn = this.doc.createElement('input');
    tokIn.id = 'dm-studio-modal-token';
    tokIn.type = 'password';
    tokIn.className = 'dm-input';
    tokIn.placeholder = this.t('remoteTokenPh');
    tokIn.value = this.studioModalToken;
    tokIn.addEventListener('input', () => { this.studioModalToken = tokIn.value; });
    tokField.append(tokLbl, tokIn);

    const probeBtn = this.doc.createElement('button');
    probeBtn.id = 'dm-studio-modal-probe';
    probeBtn.type = 'submit';
    probeBtn.className = 'dm-btn dm-btn-primary';
    probeBtn.disabled = this.studioModalBusy;
    probeBtn.textContent = this.t(this.studioModalBusy ? 'studioOptRemoteProbing' : 'studioOptRemoteBtn');

    opt2.append(opt2Head, opt2Desc, urlField, tokField);
    if (this.studioModalError) {
      const errBox = this.doc.createElement('div');
      errBox.id = 'dm-studio-modal-error';
      errBox.className = 'dm-feedback-box err';
      errBox.textContent = this.studioModalError;
      opt2.append(errBox);
    }
    opt2.append(probeBtn);

    opt2.addEventListener('submit', (e) => {
      e.preventDefault();
      if (this.studioModalBusy) return;
      const candidate = (urlIn.value.trim() || 'http://127.0.0.1:8394');
      const base = normalizeHttpBase(candidate) || candidate;
      this.studioModalUrl = base;
      this.studioModalToken = tokIn.value;
      this.studioModalBusy = true;
      this.studioModalError = null;
      this.renderModal();

      const probePromise: Promise<{ ok: boolean; error?: string; count?: number }> = this.adapter.probeStudio
        ? this.adapter.probeStudio(base, this.studioModalToken || undefined)
        : Promise.resolve({ ok: true });

      void probePromise.then((res) => {
        if (this.studioModalPersona !== persona) return;
        this.studioModalBusy = false;
        if (res.ok) {
          this.remoteStudioUrl = base;
          this.remoteStudioToken = this.studioModalToken;
          const targetUrl = buildStudioRemoteUrl(base, persona, this.studioModalToken || undefined);
          this.closeModals();
          this.adapter.openExternal(targetUrl);
          this.notifyStudioOpened();
        } else {
          this.studioModalError = this.t('studioOptRemoteUnreachable')
            .replace('{url}', base)
            .replace('{err}', res.error || 'Unreachable');
          this.renderModal();
        }
      });
    });

    // Action 3: Go to Desktop Client Download section
    const opt3 = this.doc.createElement('div');
    opt3.className = 'dm-studio-option';
    const opt3Head = this.doc.createElement('div');
    opt3Head.className = 'dm-studio-option-head';
    opt3Head.textContent = this.t('studioOptDownloadTitle');
    const opt3Desc = this.doc.createElement('p');
    opt3Desc.className = 'dm-studio-option-desc';
    opt3Desc.textContent = this.t('studioOptDownloadDesc');
    const dlBtn = this.doc.createElement('button');
    dlBtn.id = 'dm-studio-modal-download';
    dlBtn.type = 'button';
    dlBtn.className = 'dm-btn';
    dlBtn.textContent = this.t('studioOptDownloadBtn');
    dlBtn.addEventListener('click', () => {
      this.closeModals();
      this.tab = this.adapter.mode === 'web' ? 'download' : 'home';
      this.render();
      const dlCard = this.doc.getElementById('dm-web-download-card');
      dlCard?.scrollIntoView?.({ behavior: 'smooth', block: 'center' });
    });
    opt3.append(opt3Head, opt3Desc, dlBtn);

    body.append(opt1, opt2, opt3);
    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private renderQuickConnectModal(): void {
    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.textContent = this.t('quickTitle');
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';
    const input = this.doc.createElement('input');
    input.id = 'dm-quick-input';
    input.type = 'text';
    input.className = 'dm-input';
    input.placeholder = this.t('quickPh');
    input.value = this.quickQuery;

    const list = this.doc.createElement('div');
    list.className = 'dm-palette-list';

    const updateList = () => {
      list.replaceChildren();
      const q = input.value.trim();
      const ql = q.toLowerCase();
      const stations = this.buildUnifiedStations().filter((s) => {
        if (!ql) return true;
        return `${s.name} ${s.address} ${s.description}`.toLowerCase().includes(ql);
      });

      if (q) {
        const directBtn = this.doc.createElement('button');
        directBtn.type = 'button';
        directBtn.className = 'dm-palette-item';
        const left = this.doc.createElement('strong');
        left.textContent = this.t('quickDirectAction').replace('{addr}', q);
        const right = this.doc.createElement('span');
        right.className = 'dm-pill accent';
        right.textContent = 'Enter';
        directBtn.append(left, right);
        directBtn.addEventListener('click', () => {
          this.closeModals();
          this.adapter.launchGame({ address: q });
        });
        list.append(directBtn);
      }

      for (const st of stations.slice(0, 10)) {
        const item = this.doc.createElement('button');
        item.type = 'button';
        item.className = 'dm-palette-item';
        const left = this.doc.createElement('div');
        const nm = this.doc.createElement('div');
        nm.style.fontWeight = '650';
        nm.textContent = st.name;
        const ad = this.doc.createElement('div');
        ad.className = 'muted mono';
        ad.style.fontSize = '11px';
        ad.textContent = st.address;
        left.append(nm, ad);
        const right = this.makeStatusPill(st.online);
        item.append(left, right);
        item.addEventListener('click', () => {
          this.selectedAddress = st.httpBase;
          this.closeModals();
          this.adapter.launchGame({ address: st.address, title: st.name });
        });
        list.append(item);
      }
      if (!q && stations.length === 0) {
        const empty = this.doc.createElement('div');
        empty.className = 'dm-empty';
        empty.textContent = this.t('quickEmpty');
        list.append(empty);
      }
    };

    input.addEventListener('input', () => {
      this.quickQuery = input.value;
      updateList();
    });
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && input.value.trim()) {
        e.preventDefault();
        const target = input.value.trim();
        this.closeModals();
        this.adapter.launchGame({ address: target });
      }
    });

    updateList();
    body.append(input, list);
    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private renderAuthModal(address: string): void {
    const base = normalizeHttpBase(address) || address;
    const probe = this.getProbeFor(address);
    const signedIn = this.hasSessionFor(base);
    const pending = !!this.state.ssoPending && (!base || normalizeHttpBase(this.state.ssoPending.address) === base);

    const card = this.doc.createElement('div');
    card.className = 'dm-modal-card';
    card.id = 'dm-auth-modal';
    card.setAttribute('role', 'dialog');
    card.setAttribute('aria-modal', 'true');

    const head = this.doc.createElement('div');
    head.className = 'dm-modal-head';
    const h = this.doc.createElement('h3');
    h.textContent = this.t('authTitle');
    const closeB = this.doc.createElement('button');
    closeB.type = 'button';
    closeB.className = 'icon-btn';
    closeB.setAttribute('aria-label', this.t('winClose'));
    this.setIcon(closeB, ICONS.close);
    closeB.addEventListener('click', () => this.closeModals());
    head.append(h, closeB);

    const body = this.doc.createElement('div');
    body.className = 'dm-modal-body';

    // Target station input
    const targetRow = this.doc.createElement('div');
    targetRow.style.display = 'flex';
    targetRow.style.gap = '6px';
    const targetIn = this.doc.createElement('input');
    targetIn.className = 'dm-input';
    targetIn.style.flex = '1';
    targetIn.value = base;
    targetIn.placeholder = this.t('stationAddrPh');
    const probeB = this.doc.createElement('button');
    probeB.type = 'button';
    probeB.className = 'dm-btn dm-btn-sm';
    probeB.textContent = this.t('probe');
    probeB.addEventListener('click', () => {
      this.authModalAddress = normalizeHttpBase(targetIn.value) || targetIn.value.trim();
      if (this.authModalAddress) this.adapter.probeServer(this.authModalAddress);
      this.renderModal();
    });
    targetRow.append(targetIn, probeB);
    body.append(targetRow);

    if (signedIn) {
      const box = this.doc.createElement('div');
      box.className = 'dm-feedback-box ok';
      box.style.display = 'flex';
      box.style.alignItems = 'center';
      box.style.justifyContent = 'space-between';
      box.style.gap = '8px';
      const txt = this.doc.createElement('span');
      txt.textContent = this.t('authSignedInAs');
      const outB = this.doc.createElement('button');
      outB.id = 'dm-auth-signout';
      outB.type = 'button';
      outB.className = 'dm-btn dm-btn-danger dm-btn-sm';
      outB.textContent = this.t('authSignOut');
      outB.addEventListener('click', () => {
        this.clearLocalSession(base);
        this.adapter.logoutSso(base);
        this.renderTitlebar();
        this.renderBody();
        this.renderModal();
      });
      box.append(txt, outB);
      body.append(box);
    } else if (this.hasAnySession()) {
      const box = this.doc.createElement('div');
      box.className = 'dm-feedback-box ok';
      box.style.display = 'flex';
      box.style.alignItems = 'center';
      box.style.justifyContent = 'space-between';
      box.style.gap = '8px';
      const txt = this.doc.createElement('span');
      txt.textContent = this.t('authOtherSignedIn');
      const outAllB = this.doc.createElement('button');
      outAllB.id = 'dm-auth-signout-all';
      outAllB.type = 'button';
      outAllB.className = 'dm-btn dm-btn-danger dm-btn-sm';
      outAllB.textContent = this.t('authSignOutAll');
      outAllB.addEventListener('click', () => {
        this.clearLocalSession('');
        this.adapter.logoutSso('');
        this.renderTitlebar();
        this.renderBody();
        this.renderModal();
      });
      box.append(txt, outAllB);
      body.append(box);
    }

    // Prominent BYOND One-Click & DMRun Global Account Card
    body.append(this.buildHubByondCard(base, probe, signedIn));

    // Dynamic Community SSO Section (server advertised + configured ssoProviders; ZERO hardcoded brands!)
    const ssoSection = this.doc.createElement('div');
    ssoSection.id = 'dm-auth-sso-section';
    ssoSection.style.display = 'flex';
    ssoSection.style.flexDirection = 'column';
    ssoSection.style.gap = '8px';
    const ssoHeading = this.doc.createElement('strong');
    ssoHeading.style.fontSize = '12.5px';
    ssoHeading.textContent = this.t('authSsoTitle');
    ssoSection.append(ssoHeading);

    const serverSso: ServerAuthSsoInfo | null | undefined = probe?.authConfig?.sso?.enabled ? probe.authConfig.sso : null;
    const matchedProviders = matchSsoProviders(base, this.ssoProviders);

    const isZh = this.locale === 'zh-Hans' || this.locale === 'zh-Hant';
    const renderedIds = new Set<string>();
    if (serverSso) {
      const label = (!isZh ? (serverSso.labelEn || serverSso.label_en || serverSso.label) : serverSso.label) || 'SSO';
      renderedIds.add(label.toLowerCase());
      ssoSection.append(this.buildSsoActionRow(base, label, undefined, serverSso.loginUrl || serverSso.login_url || undefined));
    }
    for (const p of matchedProviders) {
      const label = (!isZh ? (p.labelEn || p.label) : p.label) || p.id;
      if (renderedIds.has(label.toLowerCase())) continue;
      renderedIds.add(label.toLowerCase());
      ssoSection.append(this.buildSsoActionRow(base, label, p.id, p.loginUrl || undefined));
    }
    if (renderedIds.size === 0) {
      const hint = this.doc.createElement('div');
      hint.className = 'muted';
      hint.style.fontSize = '12px';
      hint.textContent = this.t('authSsoEmpty');
      ssoSection.append(hint);
    }

    if (pending) {
      const waitBox = this.doc.createElement('div');
      waitBox.className = 'dm-feedback-box';
      waitBox.style.display = 'flex';
      waitBox.style.alignItems = 'center';
      waitBox.style.justifyContent = 'space-between';
      const wTxt = this.doc.createElement('span');
      wTxt.textContent = this.t('authSsoWaiting');
      const cancelB = this.doc.createElement('button');
      cancelB.id = 'dm-auth-sso-cancel';
      cancelB.type = 'button';
      cancelB.className = 'dm-btn dm-btn-sm';
      cancelB.textContent = this.t('cancel');
      cancelB.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        this.state.ssoPending = null;
        this.authFeedback = null;
        this.adapter.cancelSso();
        this.renderModal();
      });
      waitBox.append(wTxt, cancelB);
      ssoSection.append(waitBox);
    }
    body.append(ssoSection);

    // Secondary Auth Tabs (Keypair only when explicitly enabled on server / Email / Passport & Token)
    const pubkeyAllowed = this.ensureValidAuthTab(base, probe);
    const tabSeg = this.doc.createElement('div');
    tabSeg.className = 'dm-seg';
    const authTabs: Array<{ id: 'keypair' | 'email' | 'token'; label: CopyKey }> = [
      ...(pubkeyAllowed ? [{ id: 'keypair' as const, label: 'authTabKey' as const }] : []),
      { id: 'email', label: 'authTabEmail' },
      { id: 'token', label: 'authTabToken' },
    ];
    for (const item of authTabs) {
      const b = this.doc.createElement('button');
      b.type = 'button';
      b.dataset.authTab = item.id;
      b.setAttribute('aria-pressed', String(this.authTab === item.id));
      b.textContent = this.t(item.label);
      b.addEventListener('click', () => {
        this.authTab = item.id;
        this.renderModal();
      });
      tabSeg.append(b);
    }
    body.append(tabSeg);

    if (this.authTab === 'keypair' && pubkeyAllowed) {
      const desc = this.doc.createElement('p');
      desc.className = 'muted';
      desc.style.margin = '0';
      desc.style.fontSize = '12px';
      desc.textContent = this.t('authKeyDesc');
      body.append(desc);
      if (this.state.localIdentityFingerprint) {
        const fp = this.doc.createElement('div');
        fp.className = 'dm-feedback-box selectable';
        fp.style.fontFamily = 'var(--mono)';
        fp.textContent = `${this.t('authKeyFp')}: ${this.state.localIdentityFingerprint}`;
        body.append(fp);
      }
      const keyBtn = this.doc.createElement('button');
      keyBtn.id = 'dm-auth-pubkey-btn';
      keyBtn.type = 'button';
      keyBtn.className = 'dm-btn dm-btn-primary';
      keyBtn.textContent = this.t('authKeyBtn');
      keyBtn.addEventListener('click', () => {
        this.dispatchAuthSubmit({ address: base, kind: 'pubkey' });
      });
      body.append(keyBtn);
    } else if (this.authTab === 'email') {
      const scopeSeg = this.doc.createElement('div');
      scopeSeg.id = 'dm-auth-email-scope';
      scopeSeg.className = 'dm-seg dm-auth-scope-seg';
      for (const sc of [
        { id: 'hub' as const, label: 'authEmailScopeHub' as const },
        { id: 'server' as const, label: 'authEmailScopeServer' as const },
      ]) {
        const b = this.doc.createElement('button');
        b.type = 'button';
        b.dataset.emailScope = sc.id;
        b.setAttribute('aria-pressed', String(this.authEmailScope === sc.id));
        b.textContent = this.t(sc.label);
        b.addEventListener('click', () => {
          this.authEmailScope = sc.id;
          this.renderModal();
        });
        scopeSeg.append(b);
      }

      const modeRow = this.doc.createElement('div');
      modeRow.style.display = 'flex';
      modeRow.style.gap = '6px';
      for (const m of ['login', 'register', 'reset'] as const) {
        const b = this.doc.createElement('button');
        b.type = 'button';
        b.className = 'dm-btn dm-btn-sm';
        b.setAttribute('aria-pressed', String(this.authEmailMode === m));
        b.textContent = this.t(m === 'login' ? 'authSignIn' : m === 'register' ? 'authRegister' : 'authReset');
        b.addEventListener('click', () => { this.authEmailMode = m; this.renderModal(); });
        modeRow.append(b);
      }
      const form = this.doc.createElement('form');
      form.style.display = 'flex';
      form.style.flexDirection = 'column';
      form.style.gap = '8px';
      const emailIn = this.doc.createElement('input');
      emailIn.type = 'email';
      emailIn.className = 'dm-input';
      emailIn.placeholder = this.t('authEmailPh');
      emailIn.value = this.authEmailDraft;
      emailIn.required = true;
      emailIn.addEventListener('input', () => { this.authEmailDraft = emailIn.value; });
      form.append(emailIn);

      let keyIn: HTMLInputElement | null = null;
      if (this.authEmailMode === 'register') {
        keyIn = this.doc.createElement('input');
        keyIn.className = 'dm-input';
        keyIn.placeholder = this.t('authKeyNamePh');
        keyIn.maxLength = 24;
        keyIn.required = true;
        form.append(keyIn);
      }

      const passIn = this.doc.createElement('input');
      passIn.type = 'password';
      passIn.className = 'dm-input';
      passIn.placeholder = this.t('authPassPh');
      passIn.required = true;
      form.append(passIn);

      let codeIn: HTMLInputElement | null = null;
      if (this.authEmailMode === 'register' || this.authEmailMode === 'reset') {
        const cRow = this.doc.createElement('div');
        cRow.style.display = 'flex';
        cRow.style.gap = '6px';
        codeIn = this.doc.createElement('input');
        codeIn.className = 'dm-input';
        codeIn.style.flex = '1';
        codeIn.placeholder = this.t('authCodePh');
        const sendB = this.doc.createElement('button');
        sendB.type = 'button';
        sendB.className = 'dm-btn dm-btn-sm';
        const secs = Math.max(0, Math.ceil((this.authCooldownUntil - Date.now()) / 1000));
        sendB.disabled = secs > 0;
        sendB.textContent = secs > 0 ? `${this.t('authSendCode')} (${secs}s)` : this.t('authSendCode');
        sendB.addEventListener('click', () => {
          const emailVal = emailIn.value.trim();
          if (!emailVal) return;
          const isHub = this.authEmailScope === 'hub';
          this.dispatchAuthSubmit({
            ...(isHub ? {} : { address: base }),
            kind: isHub ? 'hub_send_code' : 'send_code',
            email: emailVal,
            purpose: this.authEmailMode === 'reset' ? 'reset' : 'register',
          });
        });
        cRow.append(codeIn, sendB);
        form.append(cRow);
      }

      const subB = this.doc.createElement('button');
      subB.type = 'submit';
      subB.className = 'dm-btn dm-btn-primary';
      subB.textContent = this.t(this.authEmailMode === 'login' ? 'authSignIn' : this.authEmailMode === 'register' ? 'authRegister' : 'authReset');
      form.append(subB);
      form.addEventListener('submit', (e) => {
        e.preventDefault();
        const isHub = this.authEmailScope === 'hub';
        const kind = isHub
          ? (this.authEmailMode === 'login'
              ? 'hub_email_login'
              : this.authEmailMode === 'register' ? 'hub_email_register' : 'hub_reset_password')
          : (this.authEmailMode === 'login'
              ? 'email_login'
              : this.authEmailMode === 'register' ? 'email_register' : 'reset_password');
        this.dispatchAuthSubmit({
          ...(base ? { address: base } : {}),
          kind,
          email: emailIn.value.trim(),
          password: passIn.value,
          ...(keyIn ? { key: keyIn.value.trim() } : {}),
          ...(codeIn?.value.trim() ? { code: codeIn.value.trim() } : {}),
        });
      });
      body.append(scopeSeg, modeRow, form);
    } else {
      const field = this.doc.createElement('div');
      field.className = 'dm-field';
      const lbl = this.doc.createElement('label');
      lbl.textContent = this.t('authTokenLabel');
      const area = this.doc.createElement('textarea');
      area.placeholder = this.t('authTokenPh');
      const applyB = this.doc.createElement('button');
      applyB.type = 'button';
      applyB.className = 'dm-btn dm-btn-primary';
      applyB.textContent = this.t('authApplyToken');
      applyB.addEventListener('click', () => {
        const raw = area.value.trim();
        if (!raw) return;
        const kind = raw.startsWith('dmrp1.') ? 'paste_passport' : 'paste_token';
        this.dispatchAuthSubmit({ address: base, kind, value: raw });
      });
      field.append(lbl, area, applyB);
      body.append(field);
    }

    if (this.authFeedback) {
      const fb = this.doc.createElement('div');
      fb.className = `dm-feedback-box ${this.authFeedback.isError ? 'err' : 'ok'}`;
      fb.textContent = this.authFeedback.text;
      body.append(fb);
    }

    card.append(head, body);
    this.modalBackEl.append(card);
  }

  private buildHubByondCard(base: string, probe: ServerProbeItem | undefined, signedIn: boolean): HTMLElement {
    const card = this.doc.createElement('section');
    card.id = 'dm-auth-byond-card';
    card.className = 'dm-byond-card';

    const hubAccount = this.state.hubAccount ?? null;
    const hubPending = this.state.hubByondPending ?? null;

    if (!hubAccount) {
      const head = this.doc.createElement('div');
      head.className = 'dm-byond-card-head';
      const titleWrap = this.doc.createElement('div');
      titleWrap.className = 'dm-byond-card-title';
      const ico = this.doc.createElement('span');
      ico.className = 'dm-byond-ico';
      this.setIcon(ico, ICONS.bolt);
      const title = this.doc.createElement('strong');
      title.textContent = this.t('byondOneClickTitle');
      titleWrap.append(ico, title);
      head.append(titleWrap, this.makePill('dmrun.org', 'accent mono'));

      const desc = this.doc.createElement('p');
      desc.className = 'dm-byond-card-desc';
      desc.textContent = this.t('byondOneClickDesc');

      card.append(head, desc);

      if (hubPending) {
        card.append(this.buildByondWaitBox(hubPending, base));
      } else {
        const cta = this.doc.createElement('button');
        cta.id = 'dm-btn-byond-oneclick';
        cta.type = 'button';
        cta.className = 'dm-btn dm-btn-primary dm-byond-cta';
        const ctaIco = this.doc.createElement('span');
        ctaIco.style.display = 'inline-flex';
        this.setIcon(ctaIco, ICONS.bolt);
        const ctaTxt = this.doc.createElement('span');
        ctaTxt.textContent = this.t('byondOneClickBtn');
        cta.append(ctaIco, ctaTxt);
        cta.addEventListener('click', () => {
          this.authFeedback = null;
          this.dispatchAuthSubmit({
            kind: 'hub_byond_start',
            mode: 'login',
            ...(base ? { address: base } : {}),
          });
        });
        card.append(cta);
      }
      return card;
    }

    // Signed in to Hub (BYOND One-Click verified and/or DMRun global account)
    const acctCard = this.doc.createElement('div');
    acctCard.id = 'dm-hub-account-card';
    acctCard.className = 'dm-hub-account-card';

    const badges = this.doc.createElement('div');
    badges.className = 'dm-hub-account-badges';
    if (hubAccount.byondVerified) {
      const displayKey = hubAccount.byondDisplayKey || hubAccount.key;
      badges.append(this.makePill(this.t('byondVerifiedBadge').replace('{key}', displayKey), 'ok'));
    } else {
      const suffixed = hubAccount.key.endsWith('@dmrun') ? hubAccount.key : `${hubAccount.key}@dmrun`;
      badges.append(this.makePill(this.t('hubDmrunBadge').replace('{key}', suffixed), 'accent'));
    }
    if (hubAccount.hasDmrunAccount) {
      const label = hubAccount.email
        ? this.t('hubBoundPill').replace('{email}', hubAccount.email)
        : this.t('hubBoundPillNoEmail');
      badges.append(this.makePill(label, 'ok'));
    }
    acctCard.append(badges);

    const actions = this.doc.createElement('div');
    actions.className = 'dm-hub-account-actions';

    if (!hubAccount.byondVerified && !(hubPending && hubPending.mode === 'link')) {
      const claimBtn = this.doc.createElement('button');
      claimBtn.id = 'dm-btn-claim-byond';
      claimBtn.type = 'button';
      claimBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      claimBtn.textContent = this.t('hubClaimByondBtn');
      claimBtn.addEventListener('click', () => {
        this.authFeedback = null;
        this.dispatchAuthSubmit({
          kind: 'hub_byond_start',
          mode: 'link',
          ...(base ? { address: base } : {}),
        });
      });
      actions.append(claimBtn);
    }

    if (hubAccount.byondVerified && !hubAccount.hasDmrunAccount) {
      const bindToggle = this.doc.createElement('button');
      bindToggle.id = 'dm-btn-open-bind-dmrun';
      bindToggle.type = 'button';
      bindToggle.className = 'dm-btn dm-btn-sm';
      bindToggle.setAttribute('aria-expanded', String(this.hubBindFormOpen));
      bindToggle.textContent = this.t('hubBindDmrunBtn');
      bindToggle.addEventListener('click', () => {
        this.hubBindFormOpen = !this.hubBindFormOpen;
        this.renderModal();
      });
      actions.append(bindToggle);
    }

    const stationSupportsPassport = Boolean(
      probe?.authConfig?.passportHub?.enabled ?? probe?.authConfig?.passport_hub?.enabled,
    );
    const hubPassport = hubAccount.passport || this.adapter.getHubPassport?.() || null;
    if (base && stationSupportsPassport && !signedIn && (hubPassport || this.adapter.mode === 'native')) {
      const applyBtn = this.doc.createElement('button');
      applyBtn.id = 'dm-btn-apply-hub-passport';
      applyBtn.type = 'button';
      applyBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
      applyBtn.textContent = this.t('hubApplyToStation');
      applyBtn.addEventListener('click', () => {
        this.dispatchAuthSubmit({
          address: base,
          kind: 'paste_passport',
          ...(hubPassport ? { value: hubPassport, passport: hubPassport } : { useHubPassport: true }),
        });
      });
      actions.append(applyBtn);
    }

    const logoutBtn = this.doc.createElement('button');
    logoutBtn.id = 'dm-btn-hub-logout';
    logoutBtn.type = 'button';
    logoutBtn.className = 'dm-btn dm-btn-danger dm-btn-sm';
    logoutBtn.textContent = this.t('hubLogoutBtn');
    logoutBtn.addEventListener('click', () => {
      this.state.hubAccount = null;
      this.state.hubByondPending = null;
      this.hubBindFormOpen = false;
      this.hubBindCode = '';
      this.hubBindPassword = '';
      this.dispatchAuthSubmit({ kind: 'hub_logout' });
      this.renderTitlebar();
      this.renderBody();
      this.renderModal();
    });
    actions.append(logoutBtn);
    acctCard.append(actions);

    if (!hubAccount.byondVerified && hubPending && hubPending.mode === 'link') {
      acctCard.append(this.buildByondWaitBox(hubPending, base));
    }

    if (hubAccount.byondVerified && !hubAccount.hasDmrunAccount && this.hubBindFormOpen) {
      acctCard.append(this.buildBindDmrunForm());
    }

    card.append(acctCard);
    return card;
  }

  private async copyText(text: string): Promise<boolean> {
    try {
      if (this.win.navigator?.clipboard?.writeText) {
        await this.win.navigator.clipboard.writeText(text);
        return true;
      }
    } catch { /* fall through to textarea copy fallback */ }
    try {
      const ta = this.doc.createElement('textarea');
      ta.value = text;
      ta.setAttribute('readonly', '');
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      ta.style.pointerEvents = 'none';
      this.doc.body.append(ta);
      ta.focus();
      ta.select();
      const ok = typeof this.doc.execCommand === 'function' ? this.doc.execCommand('copy') : false;
      ta.remove();
      return ok;
    } catch {
      return false;
    }
  }

  private buildByondWaitBox(pending: HubByondPendingState, base: string): HTMLElement {
    const box = this.doc.createElement('div');
    box.className = 'dm-byond-wait';

    const topRow = this.doc.createElement('div');
    topRow.className = 'dm-byond-wait-head';
    const statusWrap = this.doc.createElement('div');
    statusWrap.className = 'dm-byond-wait-status';
    const pulse = this.doc.createElement('span');
    pulse.className = 'dm-byond-pulse';
    const statusText = this.doc.createElement('span');
    statusText.textContent = this.t('byondWaiting');
    statusWrap.append(pulse, statusText);

    const hasByondUrl = /^byond:\/\//i.test(pending.byondUrl);
    const btns = this.doc.createElement('div');
    btns.className = 'dm-byond-wait-btns';
    if (hasByondUrl) {
      const reopen = this.doc.createElement('a');
      reopen.id = 'dm-btn-byond-reopen';
      reopen.className = 'dm-btn dm-btn-sm';
      reopen.href = pending.byondUrl;
      reopen.textContent = this.t('byondReopen');
      reopen.addEventListener('click', (e) => {
        if (this.adapter.mode === 'native') {
          e.preventDefault();
          this.adapter.openExternal(pending.byondUrl);
        }
      });
      btns.append(reopen);
    }
    const cancelBtn = this.doc.createElement('button');
    cancelBtn.id = 'dm-btn-byond-cancel';
    cancelBtn.type = 'button';
    cancelBtn.className = 'dm-btn dm-btn-sm';
    cancelBtn.textContent = this.t('cancel');
    cancelBtn.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      this.state.hubByondPending = null;
      this.hubFallbackCode = '';
      this.authFeedback = null;
      this.dispatchAuthSubmit({ kind: 'hub_byond_cancel' });
      this.renderModal();
    });
    btns.append(cancelBtn);
    topRow.append(statusWrap, btns);

    let addrRow: HTMLElement | null = null;
    if (hasByondUrl) {
      addrRow = this.doc.createElement('div');
      addrRow.className = 'dm-byond-addr-row';
      const addrIn = this.doc.createElement('input');
      addrIn.id = 'dm-byond-addr';
      addrIn.type = 'text';
      addrIn.readOnly = true;
      addrIn.className = 'dm-input dm-byond-addr-input';
      addrIn.value = pending.byondUrl;
      addrIn.addEventListener('focus', () => addrIn.select());
      addrIn.addEventListener('click', () => addrIn.select());

      const copyBtn = this.doc.createElement('button');
      copyBtn.id = 'dm-btn-byond-copy';
      copyBtn.type = 'button';
      copyBtn.className = 'dm-btn dm-btn-sm';
      copyBtn.textContent = this.t('byondCopyAddr');
      let resetTimer: ReturnType<typeof setTimeout> | undefined;
      copyBtn.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        void this.copyText(pending.byondUrl).then((copied) => {
          if (!copied || !copyBtn.isConnected) return;
          copyBtn.textContent = this.t('byondCopied');
          if (resetTimer) clearTimeout(resetTimer);
          resetTimer = setTimeout(() => {
            if (copyBtn.isConnected) copyBtn.textContent = this.t('byondCopyAddr');
          }, 1800);
        });
      });
      addrRow.append(addrIn, copyBtn);
    }

    const fbHint = this.doc.createElement('div');
    fbHint.className = 'dm-byond-fallback-hint';
    fbHint.textContent = this.t('byondFallbackHint');

    const fbForm = this.doc.createElement('form');
    fbForm.className = 'dm-byond-fallback-row';
    const codeIn = this.doc.createElement('input');
    codeIn.id = 'dm-byond-fallback-code';
    codeIn.type = 'text';
    codeIn.className = 'dm-input';
    codeIn.style.flex = '1';
    codeIn.maxLength = 16;
    codeIn.placeholder = this.t('byondFallbackPh');
    codeIn.value = this.hubFallbackCode;
    codeIn.addEventListener('input', () => { this.hubFallbackCode = codeIn.value; });

    const redeemBtn = this.doc.createElement('button');
    redeemBtn.id = 'dm-btn-byond-redeem';
    redeemBtn.type = 'submit';
    redeemBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
    redeemBtn.textContent = this.t('byondFallbackBtn');

    fbForm.append(codeIn, redeemBtn);
    fbForm.addEventListener('submit', (e) => {
      e.preventDefault();
      const code = codeIn.value.trim();
      if (!code) return;
      this.dispatchAuthSubmit({
        kind: 'hub_byond_redeem',
        code,
        mode: pending.mode,
        ...(base ? { address: base } : {}),
      });
    });

    if (addrRow) box.append(topRow, addrRow, fbHint, fbForm);
    else box.append(topRow, fbHint, fbForm);
    return box;
  }

  private buildBindDmrunForm(): HTMLElement {
    const form = this.doc.createElement('form');
    form.id = 'dm-bind-dmrun-form';
    form.className = 'dm-bind-form';

    const title = this.doc.createElement('div');
    title.className = 'dm-bind-form-title';
    title.textContent = this.t('hubBindDmrunTitle');

    const emailIn = this.doc.createElement('input');
    emailIn.id = 'dm-bind-email';
    emailIn.name = 'email';
    emailIn.type = 'email';
    emailIn.className = 'dm-input';
    emailIn.placeholder = this.t('authEmailPh');
    emailIn.value = this.hubBindEmail;
    emailIn.required = true;
    emailIn.addEventListener('input', () => { this.hubBindEmail = emailIn.value; });

    const codeRow = this.doc.createElement('div');
    codeRow.className = 'dm-bind-code-row';
    const codeIn = this.doc.createElement('input');
    codeIn.id = 'dm-bind-code';
    codeIn.name = 'code';
    codeIn.type = 'text';
    codeIn.className = 'dm-input';
    codeIn.style.flex = '1';
    codeIn.inputMode = 'numeric';
    codeIn.maxLength = 6;
    codeIn.placeholder = this.t('authCodePh');
    codeIn.value = this.hubBindCode;
    codeIn.required = true;
    codeIn.addEventListener('input', () => { this.hubBindCode = codeIn.value; });

    const sendBtn = this.doc.createElement('button');
    sendBtn.id = 'dm-btn-bind-send-code';
    sendBtn.type = 'button';
    sendBtn.className = 'dm-btn dm-btn-sm';
    const secs = Math.max(0, Math.ceil((this.authCooldownUntil - Date.now()) / 1000));
    sendBtn.disabled = secs > 0;
    sendBtn.textContent = secs > 0 ? `${this.t('authSendCode')} (${secs}s)` : this.t('authSendCode');
    sendBtn.addEventListener('click', () => {
      const email = emailIn.value.trim();
      if (!email) return;
      this.hubBindEmail = email;
      this.dispatchAuthSubmit({
        kind: 'hub_send_code',
        email,
        purpose: 'bind',
      });
    });
    codeRow.append(codeIn, sendBtn);

    const passIn = this.doc.createElement('input');
    passIn.id = 'dm-bind-password';
    passIn.name = 'password';
    passIn.type = 'password';
    passIn.className = 'dm-input';
    passIn.minLength = 8;
    passIn.placeholder = this.t('authPassPh');
    passIn.value = this.hubBindPassword;
    passIn.required = true;
    passIn.addEventListener('input', () => { this.hubBindPassword = passIn.value; });

    const keyIn = this.doc.createElement('input');
    keyIn.id = 'dm-bind-key';
    keyIn.name = 'key';
    keyIn.type = 'text';
    keyIn.className = 'dm-input';
    keyIn.maxLength = 24;
    keyIn.placeholder = this.t('hubBindKeyPh');
    keyIn.value = this.hubBindKey;
    keyIn.addEventListener('input', () => { this.hubBindKey = keyIn.value; });

    const submitBtn = this.doc.createElement('button');
    submitBtn.id = 'dm-btn-bind-submit';
    submitBtn.type = 'submit';
    submitBtn.className = 'dm-btn dm-btn-primary dm-btn-sm';
    submitBtn.textContent = this.t('hubBindSubmit');

    form.append(title, emailIn, codeRow, passIn, keyIn, submitBtn);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const email = emailIn.value.trim();
      const code = codeIn.value.trim();
      const password = passIn.value;
      const key = keyIn.value.trim();
      if (!email || !code || !password) return;
      this.dispatchAuthSubmit({
        kind: 'hub_bind_dmrun',
        email,
        code,
        password,
        ...(key ? { key } : {}),
      });
    });
    return form;
  }

  private buildSsoActionRow(address: string, label: string, providerId?: string, loginUrl?: string): HTMLElement {
    const row = this.doc.createElement('div');
    row.style.display = 'flex';
    row.style.gap = '6px';
    const btn = this.doc.createElement('button');
    btn.type = 'button';
    btn.className = 'dm-btn dm-btn-primary';
    btn.style.flex = '1';
    btn.dataset.ssoProvider = providerId ?? 'server';
    btn.textContent = this.t('authSsoBtn').replace('{label}', label);
    btn.addEventListener('click', () => {
      this.adapter.startSso({ address, ...(providerId ? { providerId } : {}), action: 'entry' });
    });
    row.append(btn);
    if (loginUrl) {
      const portal = this.doc.createElement('button');
      portal.type = 'button';
      portal.className = 'icon-btn icon-btn-bordered';
      const tip = this.t('authSsoPortal').replace('{label}', label);
      portal.title = tip;
      portal.setAttribute('aria-label', tip);
      this.setIcon(portal, ICONS.external);
      portal.addEventListener('click', () => this.adapter.openExternal(loginUrl));
      row.append(portal);
    }
    return row;
  }

  private makePill(text: string, variant = ''): HTMLSpanElement {
    const p = this.doc.createElement('span');
    p.className = variant ? `dm-pill ${variant}` : 'dm-pill';
    p.textContent = text;
    return p;
  }

  private makeStatusPill(online: boolean | null): HTMLSpanElement {
    const p = this.doc.createElement('span');
    p.className = `dm-pill ${online === true ? 'ok' : online === false ? 'bad' : ''}`;
    const dot = this.doc.createElement('span');
    dot.className = `dm-status-dot ${online === true ? 'online' : online === false ? 'offline' : ''}`;
    const txt = this.doc.createElement('span');
    txt.textContent = this.t(online === true ? 'online' : online === false ? 'offline' : 'unknownStatus');
    p.append(dot, txt);
    return p;
  }

  dispose(): void {
    this.disposed = true;
    this.stopHeroRotation();
    this.adapter.dispose?.();
    clearTimeout(this.toastTimer);
    this.listeners.abort();
    this.root.remove();
  }
}

/** Standalone entry point for `client/dist/launcher-web/` (Cloudflare deployment). */
export function bootWebLauncher(doc: Document = document): { app: LauncherApp; settings: SettingsOverlay; adapter: WebLauncherAdapter } {
  const initialLocale: Locale = normalizeLocale(typeof navigator !== 'undefined' ? navigator.language : 'zh-Hans');
  const mount = doc.getElementById('launcher-root') ?? doc.body;
  const settingsMount = doc.getElementById('settings-overlay-root') ?? doc.body;

  const adapter = new WebLauncherAdapter();
  let appRef: LauncherApp | null = null;

  const settings = new SettingsOverlay({
    doc,
    mount: settingsMount,
    isNative: false,
    locale: initialLocale,
    callbacks: {
      onUpdateSettings: (patch) => adapter.updateSettings(patch),
      onSetTelemetryStream: () => {},
      onSaveSsoProviders: (providers) => {
        adapter.saveSsoProviders(providers);
        appRef?.applySettingsState({ ssoProviders: providers });
      },
      onSaveDirectoryMirrors: (mirrors, restoreDefaults) => {
        adapter.saveDirectoryMirrors(mirrors, restoreDefaults);
        appRef?.applySettingsState({ directoryMirrors: mirrors });
      },
      onLocaleChange: (loc) => appRef?.setLocale(loc),
      onThemeChange: (mode) => appRef?.setThemeMode(mode),
    },
  });

  const app = new LauncherApp({
    doc,
    mount,
    adapter,
    settingsOverlay: settings,
    locale: initialLocale,
    onOpenSettings: (section) => settings.toggle(section),
    onThemeChange: (mode) => settings.applySettingsState({ themeMode: mode }),
  });
  appRef = app;
  (doc.defaultView as unknown as { dmrunWebLauncher?: LauncherApp }) &&
    ((doc.defaultView as unknown as { dmrunWebLauncher?: LauncherApp }).dmrunWebLauncher = app);
  return { app, settings, adapter };
}

const noAutoBoot = (globalThis as { __DMRUN_LAUNCHER_NO_AUTO_BOOT__?: boolean }).__DMRUN_LAUNCHER_NO_AUTO_BOOT__;
if (!noAutoBoot && typeof document !== 'undefined' && document.body?.dataset?.launcherMode === 'web') {
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', () => bootWebLauncher(), { once: true });
  } else {
    bootWebLauncher();
  }
}
