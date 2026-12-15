// Unified Native UI Shell: runs inside native-client's single transparent
// hardware-composited WebView (DirectComposition WebView2 on Windows 11 /
// GTK Overlay WebKitGTK on Linux), delivering full Web-client & DreamSeeker
// parity for all HTML/CSS/JS UI while the wgpu DX12/Vulkan map shines through
// the transparent #stage hole at full native FPS.

import {
  browserGeometry,
  createReplacementFrame,
  extractExternalIframe,
  extractExternalRedirect,
  floatingPosition,
  hiddenBrowserGeometry,
  isDockedBrowserReadyMessage,
  isDragZonePayload,
  isIframeDragMovePayload,
  isIframeDragStartPayload,
  isIframeHotkeyPayload,
  isIframeWalkMessage,
  TguiDirections,
  isSubMapSyncPayload,
  prepareDocument,
  startIframeMoveDrag,
  startParentWindowDrag,
  windowBox,
  type DragZoneRect,
  type IframeDragStartPayload,
  type IframeMoveDragHandle,
  type SubMap,
  type SubMapSyncPayload,
  type Win,
} from './browse.js';
import { applyColorMatrix, colorMatrix } from './color.js';
import { bindChatHistory, bindCommandBar, showCommands } from './command-panel.js';
import { ContextMenu } from './context-menu.js';
import { installCustomSelectObserver } from './custom-select.js';
import { bindDiagnosticSummary } from './diagnostic-summary.js';
import { guardShellInput } from './dom.js';
import {
  byondKeyName,
  compositionGuard,
  isBlockedBrowserShortcut,
  isBlockedNonEditableShortcut,
  isCompositionKey,
  isFunctionKeyCode,
  macroCommand,
} from './input.js';
import {
  SUPPORTED_LOCALES,
  TRANSLATE_ICON_SVG,
  localeInfo,
  normalizeLocale,
  resolveLocaleDict,
  type Locale,
} from './i18n-locales.js';
import { orderGroupedDrawOps, sortDrawOps } from './layer.js';
import {
  LauncherApp,
  NativeLauncherAdapter,
} from './launcher-app.js';
import { MapCursor } from './map-cursor.js';
import { decodeInlineImages, loadFonts, maptextStyle, skinFontFaces, tooltipFontFaces } from './maptext.js';
import {
  NativeBridge,
  type HostToShellMsg,
  type LauncherAuthFeedbackMsg,
  type LauncherStateMsg,
  type LauncherToastMsg,
  type NativeInitMsg,
  type NativeModeMsg,
  type NativeSettingsStateMsg,
  type NativeStatusMsg,
  type NativeTelemetryMsg,
  type NativeViewMetaMsg,
  type ResizeDir,
  type ShellToHostMsg,
  type StageRectMsg,
  type StudioEmbedOpenMsg,
  type SubmapBatch,
  type ThemeMode,
  type ToastSeverity,
  type UpdaterStateMsg,
  type WindowStateMsg,
} from './native-bridge.js';
import { buildPromptList } from './prompt-list.js';
import type { App, Atom, ServerMsg } from './protocol.js';
import { cacheResourceUrl, safeStyle, sanitize } from './sanitize.js';
import { serverPath } from './server-path.js';
import {
  SettingsOverlay,
  applyThemeMode,
  watchSystemTheme,
  type SettingsSectionFilter,
} from './settings-overlay.js';
import {
  admissionNotice,
  pausedRetryMessage,
  type AdmissionNotice,
  showLastFrame,
  clampSidebarWidth,
  labelControl,
  latencyLevel,
  setLocale,
  text,
  translatedText,
  type InputMode,
} from './shell.js';
import {
  activeSkinMacros,
  controlBox,
  dockedBrowserPanel,
  editSkinMacros,
  isDetachedParent,
  isMacroMainControl,
  isSkinActionPropertyUpdate,
  loadSkinMacros,
  mapOverlayControls,
  parseParams,
  parseWinsetParams,
  skinBrowserAliases,
  skinCommandLines,
  skinControlDefaults,
  skinFlag,
  skinMacroProperty,
  skinMacroWildcardProperties,
  skinTopActionButtons,
  skinWindowOptions,
  type MapControl,
  type Skin,
} from './skin.js';
import { SkinWindows } from './skin-windows.js';
import {
  assetRevision,
  blendMode,
  failedIcon,
  flatten,
  frameIndex,
  icon,
  icons,
  invalidateSprites,
  opFrameIndex,
  TILE,
  tint,
  type DrawOp,
  type LoadedIcon,
} from './sprites.js';
import { drawSubmapFrame, submapClip, withSurfaceClip } from './submap-renderer.js';
import { withTransform } from './transform.js';
import { subMapFitBox } from './view.js';
import { nameRestoreButton, windowButton, windowRestoreButton } from './window-chrome.js';
import { FloatingWindowManager, type WindowBounds } from './window-manager.js';

export { NativeBridge, bridgeWsUrl, readBridgeToken } from './native-bridge.js';
export type { HostToShellMsg, ShellToHostMsg, StageRectMsg, SubmapBatch } from './native-bridge.js';

interface NativeWindow extends Win {
  id: string;
  title?: string;
  browseSize?: string;
  restoreButton?: HTMLButtonElement;
  minimizeButton?: HTMLButtonElement;
  closeButton?: HTMLButtonElement;
  canClose?: boolean;
  disabled?: boolean;
  providesInput?: boolean;
}

type FrameOutput = { func: string; text: string; single?: true };
type FrameState = {
  gen: number;
  ready: boolean;
  dockReady: boolean;
  queue: FrameOutput[];
  geometrySequence: number;
  geometryRevision: number;
  commitRaf?: number;
};

type NativeTextKey =
  | 'launcher'
  | 'reconnect'
  | 'retryNow'
  | 'cancel'
  | 'settings'
  | 'fullscreen'
  | 'exitFullscreen'
  | 'sidebarShow'
  | 'sidebarHide'
  | 'winMinimize'
  | 'winMaximize'
  | 'winRestore'
  | 'winClose'
  | 'audioSection'
  | 'masterVolume'
  | 'muteAll'
  | 'displaySection'
  | 'qualityPreset'
  | 'qualityHigh'
  | 'qualityMedium'
  | 'qualityLow'
  | 'perfHud'
  | 'language'
  | 'moreSettings'
  | 'cmdPlaceholder'
  | 'connected'
  | 'disconnected'
  | 'connecting'
  | 'metricsHint'
  | 'closeToast'
  | 'rebootNotice'
  | 'rebootTimeout'
  | 'reconnectingNotice'
  | 'replacedNotice'
  | 'exitConfirmTitle'
  | 'exitConfirmBody'
  | 'exitConfirmAction'
  | 'exitStayAction'
  | 'controlsFullscreen'
  | 'controlsTelemetry'
  | 'controlsGiToggle';

const NATIVE_STRINGS: Record<Locale, Record<NativeTextKey, string>> = {
  'zh-Hans': {
    launcher: '启动器',
    reconnect: '重连',
    retryNow: '立即重试',
    cancel: '取消',
    settings: '游戏设置',
    fullscreen: '全屏',
    exitFullscreen: '退出全屏',
    sidebarShow: '展开侧边栏',
    sidebarHide: '收起侧边栏',
    winMinimize: '最小化',
    winMaximize: '最大化',
    winRestore: '还原窗口',
    winClose: '关闭',
    audioSection: '音频',
    masterVolume: '主音量',
    muteAll: '全部静音',
    displaySection: '画面与性能',
    qualityPreset: '画质预设',
    qualityHigh: '高',
    qualityMedium: '中',
    qualityLow: '低',
    perfHud: '性能 HUD (F3 / Alt+F3)',
    language: '语言',
    moreSettings: '客户端详细设置…',
    cmdPlaceholder: '输入命令或对话…',
    connected: '已连接',
    disconnected: '已断开',
    connecting: '连接中',
    metricsHint: '点击切换性能监控 (F3 / Alt+F3)',
    closeToast: '关闭提示',
    rebootNotice: '世界正在重启，正在等待新一局启动…',
    rebootTimeout: '等待世界重启超时，请手动重试或返回启动器。',
    reconnectingNotice: '连接已断开，正在尝试自动重连…',
    replacedNotice: '该账号已在其他会话登录。',
    exitConfirmTitle: '确认退出游戏？',
    exitConfirmBody: '当前仍在游戏对局中。确定要关闭游戏窗口吗？再次按关闭快捷键可直接退出。',
    exitConfirmAction: '确认退出',
    exitStayAction: '继续游戏',
    controlsFullscreen: '切换全屏',
    controlsTelemetry: '性能监控',
    controlsGiToggle: '全局光照切换',
  },
  'zh-Hant': {
    launcher: '啟動器',
    reconnect: '重連',
    retryNow: '立即重試',
    cancel: '取消',
    settings: '遊戲設定',
    fullscreen: '全螢幕',
    exitFullscreen: '退出全螢幕',
    sidebarShow: '展開側邊欄',
    sidebarHide: '收起側邊欄',
    winMinimize: '最小化',
    winMaximize: '最大化',
    winRestore: '還原視窗',
    winClose: '關閉',
    audioSection: '音訊',
    masterVolume: '主音量',
    muteAll: '全部靜音',
    displaySection: '畫面與效能',
    qualityPreset: '畫質預設',
    qualityHigh: '高',
    qualityMedium: '中',
    qualityLow: '低',
    perfHud: '效能 HUD (F3 / Alt+F3)',
    language: '語言',
    moreSettings: '用戶端詳細設定…',
    cmdPlaceholder: '輸入命令或對話…',
    connected: '已連線',
    disconnected: '已中斷連線',
    connecting: '連線中',
    metricsHint: '點擊切換效能監控 (F3 / Alt+F3)',
    closeToast: '關閉提示',
    rebootNotice: '世界正在重啟，正在等待新一局啟動…',
    rebootTimeout: '等待世界重啟逾時，請手動重試或返回啟動器。',
    reconnectingNotice: '連線已中斷，正在嘗試自動重連…',
    replacedNotice: '該帳號已在其他工作階段登入。',
    exitConfirmTitle: '確認退出遊戲？',
    exitConfirmBody: '目前仍在遊戲對局中。確定要關閉遊戲視窗嗎？再次按關閉快捷鍵可直接退出。',
    exitConfirmAction: '確認退出',
    exitStayAction: '繼續遊戲',
    controlsFullscreen: '切換全螢幕',
    controlsTelemetry: '效能監控',
    controlsGiToggle: '全域光照切換',
  },
  en: {
    launcher: 'Launcher',
    reconnect: 'Reconnect',
    retryNow: 'Retry Now',
    cancel: 'Cancel',
    settings: 'Game Settings',
    fullscreen: 'Fullscreen',
    exitFullscreen: 'Exit fullscreen',
    sidebarShow: 'Show sidebar',
    sidebarHide: 'Hide sidebar',
    winMinimize: 'Minimize',
    winMaximize: 'Maximize',
    winRestore: 'Restore',
    winClose: 'Close',
    audioSection: 'Audio',
    masterVolume: 'Master volume',
    muteAll: 'Mute all',
    displaySection: 'Display & Performance',
    qualityPreset: 'Quality preset',
    qualityHigh: 'High',
    qualityMedium: 'Medium',
    qualityLow: 'Low',
    perfHud: 'Performance HUD (F3 / Alt+F3)',
    language: 'Language',
    moreSettings: 'Native settings…',
    cmdPlaceholder: 'Enter command or say…',
    connected: 'Connected',
    disconnected: 'Disconnected',
    connecting: 'Connecting',
    metricsHint: 'Click to toggle Performance HUD (F3 / Alt+F3)',
    closeToast: 'Dismiss notification',
    rebootNotice: 'The world is rebooting. Waiting for the next round…',
    rebootTimeout: 'Timed out waiting for reboot. Retry manually or return to launcher.',
    reconnectingNotice: 'Connection lost. Reconnecting automatically…',
    replacedNotice: 'Another session logged in with this account.',
    exitConfirmTitle: 'Exit Game?',
    exitConfirmBody: 'You are currently connected to a live round. Close this game window? Press Close again to exit immediately.',
    exitConfirmAction: 'Confirm Exit',
    exitStayAction: 'Stay in Game',
    controlsFullscreen: 'Toggle fullscreen',
    controlsTelemetry: 'Performance HUD',
    controlsGiToggle: 'Toggle Global Illumination',
  },
  ja: {
    launcher: 'ランチャー',
    reconnect: '再接続',
    retryNow: '今すぐ再試行',
    cancel: 'キャンセル',
    settings: 'ゲーム設定',
    fullscreen: '全画面',
    exitFullscreen: '全画面終了',
    sidebarShow: 'サイドバーを開く',
    sidebarHide: 'サイドバーを閉じる',
    winMinimize: '最小化',
    winMaximize: '最大化',
    winRestore: '元に戻す',
    winClose: '閉じる',
    audioSection: 'オーディオ',
    masterVolume: 'マスター音量',
    muteAll: 'すべてミュート',
    displaySection: '表示とパフォーマンス',
    qualityPreset: '画質プリセット',
    qualityHigh: '高',
    qualityMedium: '中',
    qualityLow: '低',
    perfHud: 'パフォーマンス HUD (F3 / Alt+F3)',
    language: '言語',
    moreSettings: '詳細設定…',
    cmdPlaceholder: 'コマンドまたは発言を入力…',
    connected: '接続済み',
    disconnected: '切断',
    connecting: '接続中',
    metricsHint: 'クリックでパフォーマンス HUD (F3 / Alt+F3) を切替',
    closeToast: '通知を閉じる',
    rebootNotice: 'ワールド再起動中。次のラウンド開始を待機しています…',
    rebootTimeout: '再起動の待機がタイムアウトしました。手動で再試行してください。',
    reconnectingNotice: '接続が切れました。自動再接続を試みています…',
    replacedNotice: '別のセッションがこのアカウントでログインしました。',
    exitConfirmTitle: 'ゲームを終了しますか？',
    exitConfirmBody: '現在ラウンドに接続中です。ウィンドウを閉じますか？もう一度閉じると即座に終了します。',
    exitConfirmAction: '終了する',
    exitStayAction: 'ゲームを続ける',
    controlsFullscreen: '全画面切替',
    controlsTelemetry: 'パフォーマンス HUD',
    controlsGiToggle: 'グローバルイルミネーション切替',
  },
  ko: {
    launcher: '런처',
    reconnect: '재연결',
    retryNow: '지금 다시 시도',
    cancel: '취소',
    settings: '게임 설정',
    fullscreen: '전체 화면',
    exitFullscreen: '전체 화면 종료',
    sidebarShow: '사이드바 펼치기',
    sidebarHide: '사이드바 접기',
    winMinimize: '최소화',
    winMaximize: '최대화',
    winRestore: '창 복원',
    winClose: '닫기',
    audioSection: '오디오',
    masterVolume: '마스터 볼륨',
    muteAll: '전체 음소거',
    displaySection: '그래픽 및 성능',
    qualityPreset: '화질 프리셋',
    qualityHigh: '높음',
    qualityMedium: '중간',
    qualityLow: '낮음',
    perfHud: '성능 HUD (F3 / Alt+F3)',
    language: '언어',
    moreSettings: '클라이언트 상세 설정…',
    cmdPlaceholder: '명령어 또는 대화 입력…',
    connected: '연결됨',
    disconnected: '연결 끊김',
    connecting: '연결 중',
    metricsHint: '클릭하여 성능 HUD (F3 / Alt+F3) 전환',
    closeToast: '알림 닫기',
    rebootNotice: '월드가 재시작 중입니다. 새 라운드를 기다리는 중…',
    rebootTimeout: '월드 재시작 대기 시간이 초과되었습니다. 수동으로 재시도하세요.',
    reconnectingNotice: '연결이 끊어졌습니다. 자동 재연결을 시도 중…',
    replacedNotice: '다른 세션에서 이 계정으로 로그인했습니다.',
    exitConfirmTitle: '게임을 종료할까요?',
    exitConfirmBody: '현재 라운드에 접속 중입니다. 게임 창을 닫으시겠습니까? 닫기를 한 번 더 누르면 즉시 종료됩니다.',
    exitConfirmAction: '종료 확인',
    exitStayAction: '계속 플레이',
    controlsFullscreen: '전체 화면 전환',
    controlsTelemetry: '성능 HUD',
    controlsGiToggle: '전역 조명 전환',
  },
  ru: {
    launcher: 'Лаунчер',
    reconnect: 'Переподключиться',
    retryNow: 'Повторить сейчас',
    cancel: 'Отмена',
    settings: 'Настройки игры',
    fullscreen: 'Полный экран',
    exitFullscreen: 'Выйти из полного экрана',
    sidebarShow: 'Показать панель',
    sidebarHide: 'Скрыть панель',
    winMinimize: 'Свернуть',
    winMaximize: 'Развернуть',
    winRestore: 'Восстановить',
    winClose: 'Закрыть',
    audioSection: 'Звук',
    masterVolume: 'Общая громкость',
    muteAll: 'Отключить звук',
    displaySection: 'Графика и производительность',
    qualityPreset: 'Профиль качества',
    qualityHigh: 'Высокое',
    qualityMedium: 'Среднее',
    qualityLow: 'Низкое',
    perfHud: 'Панель производительности (F3 / Alt+F3)',
    language: 'Язык',
    moreSettings: 'Подробные настройки…',
    cmdPlaceholder: 'Введите команду или сообщение…',
    connected: 'Подключено',
    disconnected: 'Отключено',
    connecting: 'Подключение',
    metricsHint: 'Нажмите для переключения HUD производительности (F3 / Alt+F3)',
    closeToast: 'Закрыть уведомление',
    rebootNotice: 'Мир перезагружается. Ожидание запуска нового раунда…',
    rebootTimeout: 'Время ожидания перезагрузки истекло. Повторите попытку вручную.',
    reconnectingNotice: 'Соединение потеряно. Автоматическое переподключение…',
    replacedNotice: 'Выполнен вход в этот аккаунт из другой сессии.',
    exitConfirmTitle: 'Выйти из игры?',
    exitConfirmBody: 'Вы подключены к активному раунду. Закрыть окно игры? Повторное закрытие завершит работу сразу.',
    exitConfirmAction: 'Выйти',
    exitStayAction: 'Остаться',
    controlsFullscreen: 'Полный экран',
    controlsTelemetry: 'Панель производительности',
    controlsGiToggle: 'Глобальное освещение',
  },
  es: {
    launcher: 'Lanzador',
    reconnect: 'Reconectar',
    retryNow: 'Reintentar ahora',
    cancel: 'Cancelar',
    settings: 'Ajustes del juego',
    fullscreen: 'Pantalla completa',
    exitFullscreen: 'Salir de pantalla completa',
    sidebarShow: 'Mostrar barra lateral',
    sidebarHide: 'Ocultar barra lateral',
    winMinimize: 'Minimizar',
    winMaximize: 'Maximizar',
    winRestore: 'Restaurar',
    winClose: 'Cerrar',
    audioSection: 'Audio',
    masterVolume: 'Volumen maestro',
    muteAll: 'Silenciar todo',
    displaySection: 'Pantalla y rendimiento',
    qualityPreset: 'Perfil de calidad',
    qualityHigh: 'Alta',
    qualityMedium: 'Media',
    qualityLow: 'Baja',
    perfHud: 'HUD de rendimiento (F3 / Alt+F3)',
    language: 'Idioma',
    moreSettings: 'Ajustes detallados…',
    cmdPlaceholder: 'Escribe un comando o mensaje…',
    connected: 'Conectado',
    disconnected: 'Desconectado',
    connecting: 'Conectando',
    metricsHint: 'Clic para alternar el HUD de rendimiento (F3 / Alt+F3)',
    closeToast: 'Cerrar aviso',
    rebootNotice: 'El mundo se está reiniciando. Esperando la nueva ronda…',
    rebootTimeout: 'Tiempo de espera agotado. Reintenta manualmente o vuelve al lanzador.',
    reconnectingNotice: 'Conexión perdida. Reconectando automáticamente…',
    replacedNotice: 'Otra sesión inició sesión con esta cuenta.',
    exitConfirmTitle: '¿Salir del juego?',
    exitConfirmBody: 'Estás conectado a una partida activa. ¿Cerrar la ventana? Pulsa Cerrar otra vez para salir de inmediato.',
    exitConfirmAction: 'Confirmar salida',
    exitStayAction: 'Seguir jugando',
    controlsFullscreen: 'Pantalla completa',
    controlsTelemetry: 'HUD de rendimiento',
    controlsGiToggle: 'Alternar iluminación global',
  },
};

const RECONNECT_BACKOFF_MS = [3000, 6000, 12000, 24000, 30000] as const;
const REBOOT_POLL_MS = 3000;
const REBOOT_POLL_TIMEOUT_MS = 180_000;

interface NativeDisconnectedMsg {
  t: 'native_disconnected';
  reason?: string;
  intentional?: boolean;
  suppressed?: boolean;
}
interface NativeSessionConnectedMsg {
  t: 'native_session_connected';
}
interface ConfirmExitMsg {
  t: 'confirm_exit';
}
type ExtraHostMsg = NativeDisconnectedMsg | NativeSessionConnectedMsg | ConfirmExitMsg;

function parseServerBoot(value: unknown): number | null {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  const boot = (value as { boot?: unknown }).boot;
  return typeof boot === 'number' && Number.isSafeInteger(boot) && boot > 0 ? boot : null;
}

function sanitizeSubmapColor(raw: string | undefined): string {
  const s = (raw ?? '').trim();
  if (!s || s.toLowerCase() === 'none') return '#000';
  if (/^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i.test(s)) return s;
  if (/^rgb\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}\s*\)$/i.test(s)) return s;
  return '#000';
}

/** Default SPLURT v5 chat-state seeded when hubStorage has no saved chat layout. */
export function defaultSplurtChatState(): string {
  return JSON.stringify({
    version: 5,
    currentPageId: 'main',
    scrollTracking: true,
    pages: ['main'],
    pageById: {
      main: {
        id: 'main',
        isMain: true,
        name: 'Main',
        acceptedTypes: {
          system: true,
          localchat: true,
          radio: true,
          entertainment: true,
          info: true,
          warning: true,
          deadchat: true,
          ooc: true,
          looc: true,
          subtle: true,
          mentor: true,
          adminpm: true,
          combat: true,
          unknown: true,
          adminchat: true,
          modchat: true,
          prayer: true,
          adminlog: true,
          attacklog: true,
          debug: true,
          rlooc: true,
        },
        unreadCount: 0,
        hideUnreadCount: false,
        createdAt: Date.now(),
      },
    },
  });
}

/** Sanitize stored TGUI window geometry so corrupt storage never traps windows offscreen. */
export function sanitizeTguiStorageValue(raw: string, vw = Math.max(320, globalThis.innerWidth || 1280), vh = Math.max(240, globalThis.innerHeight || 720)): string {
  try {
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return raw;
    const obj = parsed as { pos?: unknown; size?: unknown };
    if (!Array.isArray(obj.pos) && !Array.isArray(obj.size)) return raw;
    let changed = false;
    let sw = 400;
    let sh = 400;
    if (Array.isArray(obj.size) && obj.size.length >= 2) {
      const w = Number(obj.size[0]);
      const h = Number(obj.size[1]);
      if (!Number.isFinite(w) || !Number.isFinite(h) || w < 120 || h < 80 || w > vw || h > vh) {
        sw = Math.min(vw, Math.max(150, Number.isFinite(w) ? w : 400));
        sh = Math.min(vh, Math.max(100, Number.isFinite(h) ? h : 400));
        obj.size = [Math.round(sw), Math.round(sh)];
        changed = true;
      } else {
        sw = w;
        sh = h;
      }
    }
    if (Array.isArray(obj.pos) && obj.pos.length >= 2) {
      const x = Number(obj.pos[0]);
      const y = Number(obj.pos[1]);
      if (!Number.isFinite(x) || !Number.isFinite(y) || Math.abs(x) > 10000 || Math.abs(y) > 10000) {
        obj.pos = [Math.round(Math.max(0, (vw - sw) / 2)), Math.round(Math.max(0, (vh - sh) / 2))];
        changed = true;
      } else {
        const cx = Math.max(0, Math.min(Math.max(0, vw - sw), x));
        const cy = Math.max(0, Math.min(Math.max(0, vh - sh), y));
        if (cx !== x || cy !== y) {
          obj.pos = [Math.round(cx), Math.round(cy)];
          changed = true;
        }
      }
    }
    return changed ? JSON.stringify(obj) : raw;
  } catch {
    return raw;
  }
}

export function isCorruptedTguiGeometry(raw: string): boolean {
  try {
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return false;
    const obj = parsed as { pos?: unknown; size?: unknown };
    if (obj.pos !== undefined) {
      if (!Array.isArray(obj.pos) || obj.pos.length < 2) return true;
      const x = obj.pos[0];
      const y = obj.pos[1];
      if (typeof x !== 'number' || typeof y !== 'number' || !Number.isFinite(x) || !Number.isFinite(y) ||
          Math.abs(x) > 20000 || Math.abs(y) > 20000) return true;
    }
    if (obj.size !== undefined) {
      if (!Array.isArray(obj.size) || obj.size.length < 2) return true;
      const w = obj.size[0];
      const h = obj.size[1];
      if (typeof w !== 'number' || typeof h !== 'number' || !Number.isFinite(w) || !Number.isFinite(h) ||
          w <= 0 || h <= 0 || w > 10000 || h > 10000) return true;
    }
    return false;
  } catch {
    return false;
  }
}

// Runs inside each sandboxed browse iframe to enforce global mute state.
function installFrameMute(muted: boolean) {
  const changed = new Set<HTMLMediaElement>();
  function mute(media: HTMLMediaElement) {
    if (muted && !media.muted) {
      changed.add(media);
      media.muted = true;
    }
  }
  function update() {
    if (muted) document.querySelectorAll<HTMLMediaElement>('audio,video').forEach(mute);
    else {
      for (const media of changed) media.muted = false;
      changed.clear();
    }
  }
  document.addEventListener('play', (e) => { if (e.target instanceof HTMLMediaElement) mute(e.target); }, true);
  window.addEventListener('message', (e) => {
    if (e.source !== parent || typeof e.data?.dmrunMuted !== 'boolean') return;
    muted = e.data.dmrunMuted;
    update();
  });
  update();
}

function encodeWinsetParams(params: Record<string, string>): string {
  return Object.entries(params)
    .map(([k, v]) => {
      const needsQuotes = /[;\s"=]/.test(v);
      return `${k}=${needsQuotes ? `"${v.replace(/\\/g, '\\\\').replace(/"/g, '\\"')}"` : v}`;
    })
    .join(';');
}

const PREVENT_DEFAULT_MAP_CODES = new Set([
  'Space', 'Tab', 'Backspace', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'PageUp', 'PageDown', 'Home', 'End',
  'F1', 'F2', 'F3', 'F4', 'F5', 'F6', 'F7', 'F8', 'F9', 'F10', 'F11', 'F12',
  'AltLeft', 'AltRight',
]);

const CONTROL_FOCUS_SELECTOR = 'iframe, .win, .modal, [data-shell-control], input, textarea, select, button, summary, [contenteditable]:not([contenteditable="false"])';
const CHAT_FOCUS_SELECTOR = '#cmd, #cmd-send, #out, #jump-latest, #chat-pane iframe';
const BLOCKING_SELECTOR = '.modal, dialog[open], #player-settings[open], #dm-settings-overlay.open, .dm-modal-back.open, #gtb-locale-menu:not([hidden]), .dm-cselect-menu';

export interface NativeShellOptions {
  doc?: Document;
  bridge?: NativeBridge;
  send?: (msg: ShellToHostMsg) => void;
  autoConnect?: boolean;
}

export class NativeShell {
  readonly doc: Document;
  readonly win: Window;
  readonly bridge: NativeBridge | null;
  private readonly sendFn: (msg: ShellToHostMsg) => void;
  private readonly listeners: AbortController;

  // DOM elements
  readonly gameEl: HTMLElement;
  readonly stageEl: HTMLElement;
  readonly viewEl: HTMLElement;
  readonly overlaysEl: HTMLElement;
  readonly sideEl: HTMLElement;
  readonly sideHeadEl: HTMLElement;
  readonly statPaneEl: HTMLElement;
  readonly chatPaneEl: HTMLElement;
  readonly verbsEl: HTMLElement;
  readonly outEl: HTMLElement;
  readonly cmdBarEl: HTMLElement;
  readonly cmdEl: HTMLInputElement;
  private readonly sendButton: HTMLButtonElement;
  private readonly appendChat: ReturnType<typeof bindChatHistory>;
  readonly maptextEl: HTMLElement;
  readonly perfHudEl: HTMLElement;

  // Skin, windows, submaps, input state
  readonly windows = new Map<string, NativeWindow>();
  readonly subMaps = new Map<string, SubMap>();
  readonly subBatches = new Map<string, SubmapBatch>();
  private readonly subMapBg = new Map<string, string>();
  private readonly frameOutput = new WeakMap<HTMLIFrameElement, FrameState>();
  private activeIframeDrag?: IframeMoveDragHandle;
  private readonly subFrames = new WeakMap<SubMap, { batch?: SubmapBatch; assets: number; width: number; height: number }>();
  private readonly subOrders = new WeakMap<DrawOp[], { ops: DrawOp[]; subAnchors: Map<number, DrawOp> }>();
  readonly mapControls = new Map<string, MapControl>();
  readonly controlVisible = new Map<string, boolean>();
  readonly controlOverrides = new Map<string, Record<string, string>>();
  private controlDefaults = skinControlDefaults({ windows: {} });
  private browserControlAliases = new Map<string, string>();
  private skinWindows: SkinWindows | null = null;
  private skin: Skin | null = null;
  private mainMapId = 'map';
  private mainMapQualifiedId = 'map';
  private skinRevision = 0;
  private skinStyle?: HTMLStyleElement;
  private skinClasses = new Set<string>();
  private declaredFonts: ReturnType<typeof skinFontFaces> = [];
  private skinFontsReady: Promise<unknown> = Promise.resolve();
  private tooltipFontDefaults = '';
  private tooltipFontFamily = '';
  private cacheScope = '';
  private inputCommand = '';
  private verbs: string[] = [];
  private statTab: string | null = null;
  // Only fallback chat participates. Never retain skin inputs or command arguments.
  private readonly chatHistory: string[] = [];
  private historyCursor = 0;
  private chatDraft = '';
  private macroState = loadSkinMacros();
  readonly macros = activeSkinMacros(this.macroState);
  private readonly panelKeys = new TguiDirections(this.macros, text => this.send({ t: 'command', text }));

  // Native host state
  private locale: Locale = 'zh-Hans';
  private themeMode: ThemeMode = 'dark';
  private mode: 'ingame' | 'launcher' = 'ingame';
  private connected = false;
  private hadSession = false;
  private sessionEnded = false;
  private muted = false;
  private summarySettingsReady = false;
  private resetSummary?: (focus?: boolean) => boolean;
  private fullscreen = false;
  private windowMaximized = false;
  private windowFrameless = true;
  private developerMode = false;
  private f3Visible = false;
  private toastTimer: ReturnType<typeof setTimeout> | undefined;
  private recoveryMode: 'none' | 'disconnect' | 'reboot' = 'none';
  private recoveryTimer: ReturnType<typeof setTimeout> | undefined;
  private recoveryTickTimer: ReturnType<typeof setInterval> | undefined;
  private recoveryAbort: AbortController | undefined;
  private recoveryDeadline = 0;
  private recoveryProbing = false;
  private recoveryPaused = false;
  private admissionNotice?: AdmissionNotice;
  private recoveryStartedAt = 0;
  private recoveryWentOffline = false;
  private recoveryObservedBoot: number | null = null;
  private reconnectAttempt = 0;
  private joinedBoot: number | null = null;
  private bootProbe: AbortController | undefined;
  private exitConfirmEl: HTMLDialogElement | null = null;
  private exitReturnFocus: HTMLElement | null = null;
  private recoveryToast = false;
  private serverName = 'DMRun';
  private playerKey = '';
  private lastStatus: NativeStatusMsg = { t: 'native_status', connected: false };
  private viewMeta: NativeViewMetaMsg = { t: 'view_meta', width: 480, height: 480, iconSize: TILE };
  private mouse: [number, number] = [0, 0];
  private stageFocused = false;
  private lastStageRectKey = '';
  private stageOrigin: [number, number] | null = null;
  private composing = false;
  private readonly heldMapKeys = new Map<string, string>();
  private walkFrame?: HTMLIFrameElement;
  private readonly hubStore = new Map<string, string>();
  private popupMenusEnabled = true;
  private sideWidth = 460;
  private statSplit = 38;
  private submapRaf: number | undefined;
  private resizeObserver?: ResizeObserver;
  private readonly floating: FloatingWindowManager;
  private readonly verbMenu: ContextMenu;
  private readonly mapCursor: MapCursor;
  readonly settingsOverlay: SettingsOverlay;
  readonly launcher: LauncherApp | null;

  constructor(options: NativeShellOptions = {}) {
    this.doc = options.doc ?? document;
    this.win = this.doc.defaultView ?? window;
    installCustomSelectObserver(this.doc);
    const urlMode = (() => {
      try {
        return new URLSearchParams(this.win.location?.search ?? '').get('mode');
      } catch {
        return null;
      }
    })();
    if (urlMode === 'launcher' || this.doc.body.dataset.nativeMode === 'launcher') {
      this.mode = 'launcher';
      this.doc.body.dataset.nativeMode = 'launcher';
    }
    const AbortCtor = (this.win as unknown as { AbortController?: typeof AbortController }).AbortController ?? AbortController;
    this.listeners = new AbortCtor();
    this.gameEl = this.el('game');
    this.stageEl = this.el('stage');
    this.viewEl = this.el('view');
    this.overlaysEl = this.el('overlays');
    this.sideEl = this.el('side');
    this.sideHeadEl = this.el('side-head');
    this.statPaneEl = this.el('stat-pane');
    this.chatPaneEl = this.el('chat-pane');
    this.verbsEl = this.el('verbs');
    this.outEl = this.el('out');
    this.cmdBarEl = this.el('cmdbar');
    this.cmdEl = this.el<HTMLInputElement>('cmd');
    this.sendButton = this.el<HTMLButtonElement>('cmd-send');
    this.appendChat = bindChatHistory(this.outEl, {
      signal: this.listeners.signal, focus: id => this.focusPanelControl(id),
    });
    this.maptextEl = this.el('maptext');
    this.perfHudEl = this.el('performance-hud');

    if (options.send) {
      this.bridge = options.bridge ?? null;
      this.sendFn = options.send;
    } else {
      this.bridge = options.bridge ?? new NativeBridge({
        onMessage: (msg) => this.handleHostMessage(msg),
        onOpen: () => this.onBridgeOpen(),
        onClose: () => this.onBridgeClose(),
      });
      this.sendFn = (msg) => this.bridge!.send(msg);
    }

    this.floating = new FloatingWindowManager(
      { width: this.win.innerWidth || 1280, height: this.win.innerHeight || 720 },
      10,
      (id) => this.updateFramelessActions(id),
    );
    this.verbMenu = new ContextMenu(this.viewEl, (id, proc, holder) => {
      this.send({
        t: 'context_menu_select',
        id,
        proc,
        holder,
        verb: proc,
        target: String(id),
      });
    });
    this.mapCursor = new MapCursor((css) => {
      this.viewEl.style.cursor = css;
    });

    const initialLocale = this.detectInitialLocale();
    const savedTheme = this.safePrefGet('themeMode');
    if (savedTheme === 'system' || savedTheme === 'light' || savedTheme === 'dark') {
      this.themeMode = savedTheme;
    }
    applyThemeMode(this.doc, this.themeMode);
    const settingsMount = this.maybeEl('settings-overlay-root') ?? this.doc.body;
    this.settingsOverlay = new SettingsOverlay({
      doc: this.doc,
      mount: settingsMount,
      isNative: true,
      locale: initialLocale,
      callbacks: {
        onUpdateSettings: (patch) => {
          const audioPatch = patch.audio as { muted?: boolean } | undefined;
          if (audioPatch && typeof audioPatch.muted === 'boolean') {
            this.syncIframeMute(audioPatch.muted);
          }
          if (typeof patch.locale === 'string' && patch.locale.trim()) {
            const loc = normalizeLocale(patch.locale, this.locale);
            this.safePrefSet('locale', loc);
            this.applyLocale(loc);
          }
          if (patch.themeMode === 'system' || patch.themeMode === 'light' || patch.themeMode === 'dark') {
            this.themeMode = patch.themeMode;
            this.safePrefSet('themeMode', patch.themeMode);
            applyThemeMode(this.doc, patch.themeMode);
          }
          if (typeof patch.developerMode === 'boolean') {
            this.developerMode = patch.developerMode;
            if (!this.developerMode) this.f3Visible = false;
            this.renderStatus();
          }
          this.send({ t: 'native_action', action: 'update_settings', payload: patch });
        },
        onSetTelemetryStream: (enabled) => {
          this.send({ t: 'native_action', action: 'set_telemetry_stream', payload: { enabled } });
        },
        onRegisterProtocol: () => {
          this.send({ t: 'native_action', action: 'register_protocol' });
        },
        onSaveSsoProviders: (providers) => {
          this.launcher?.applySettingsState({ ssoProviders: providers });
          this.send({ t: 'native_action', action: 'save_sso_providers', payload: { providers } });
        },
        onSaveDirectoryMirrors: (mirrors, restoreDefaults) => {
          this.launcher?.applySettingsState({ directoryMirrors: mirrors });
          this.send({
            t: 'native_action',
            action: 'save_directory_mirrors',
            payload: { mirrors, ...(restoreDefaults ? { restoreDefaults: true } : {}) },
          });
        },
        onCheckUpdate: () => {
          this.send({ t: 'native_action', action: 'check_update' });
        },
        onInstallUpdate: () => {
          this.send({ t: 'native_action', action: 'install_update' });
        },
        onLocaleChange: (loc) => {
          const normalized = normalizeLocale(loc, this.locale);
          this.safePrefSet('locale', normalized);
          this.applyLocale(normalized);
        },
        onThemeChange: (mode) => {
          this.themeMode = mode;
          this.safePrefSet('themeMode', mode);
          applyThemeMode(this.doc, mode);
          this.launcher?.setThemeMode(mode);
        },
        onClose: () => {
          this.renderSettingsButtons();
          if (this.mode === 'ingame' && this.doc.activeElement === this.doc.body) this.focusMap();
        },
      },
    });

    const launcherMount = this.maybeEl('launcher-root');
    this.launcher = launcherMount
      ? new LauncherApp({
          doc: this.doc,
          mount: launcherMount,
          adapter: new NativeLauncherAdapter((msg) => this.send(msg)),
          settingsOverlay: this.settingsOverlay,
          locale: initialLocale,
          themeMode: this.themeMode,
          onOpenSettings: (section) => this.toggleSettingsDrawer(section),
          onLocaleChange: (loc) => {
            const normalized = normalizeLocale(loc, this.locale);
            this.safePrefSet('locale', normalized);
            this.applyLocale(normalized);
          },
          onThemeChange: (mode) => {
            this.themeMode = mode;
            this.safePrefSet('themeMode', mode);
            applyThemeMode(this.doc, mode);
            this.settingsOverlay.applySettingsState({ themeMode: mode });
          },
        })
      : null;

    watchSystemTheme(this.win, () => {
      if (this.themeMode !== 'system') return;
      applyThemeMode(this.doc, 'system');
      this.launcher?.setThemeMode('system');
    }, this.listeners.signal);

    this.setupFramelessChrome();
    this.setupSidebar();
    this.setupHeaderControls();
    this.applyLocale(initialLocale);
    this.setupStageInput();
    this.setupIframeBridge();
    this.setupResizeObservers();
    this.refreshInputMode();

    if (this.bridge && options.autoConnect !== false) {
      this.bridge.connect();
    }
  }

  private el<T extends HTMLElement = HTMLElement>(id: string): T {
    const node = this.doc.getElementById(id);
    if (!node) throw new Error(`NativeShell missing required element #${id}`);
    return node as T;
  }

  private maybeEl<T extends HTMLElement = HTMLElement>(id: string): T | null {
    return this.doc.getElementById(id) as T | null;
  }

  private send(msg: ShellToHostMsg): void {
    this.sendFn(msg);
  }

  private detectInitialLocale(): Locale {
    const saved = this.safePrefGet('locale');
    if (saved) return normalizeLocale(saved, 'zh-Hans');
    const nav = typeof navigator !== 'undefined' ? navigator.language : null;
    return normalizeLocale(nav, 'zh-Hans');
  }

  private t(key: NativeTextKey): string {
    return resolveLocaleDict(NATIVE_STRINGS, this.locale)[key];
  }

  private safePrefGet(key: string): string | null {
    try { return this.win.localStorage?.getItem(`dmrun-native:${key}`) ?? null; }
    catch { return null; }
  }

  private safePrefSet(key: string, value: string): void {
    try { this.win.localStorage?.setItem(`dmrun-native:${key}`, value); }
    catch { /* storage unavailable */ }
  }

  applyLocale(next: Locale): void {
    const normalized = normalizeLocale(next, 'zh-Hans');
    this.locale = normalized;
    setLocale(normalized);
    this.doc.documentElement.lang = normalized;
    const dict = resolveLocaleDict(NATIVE_STRINGS, normalized);
    for (const node of this.doc.querySelectorAll<HTMLElement>('[data-native-i18n]')) {
      const key = node.dataset.nativeI18n as NativeTextKey | undefined;
      if (key && Object.hasOwn(dict, key)) {
        node.textContent = dict[key];
      }
    }
    this.cmdEl.placeholder = this.t('cmdPlaceholder');
    const localeSelect = this.maybeEl<HTMLSelectElement>('live-locale');
    if (localeSelect) localeSelect.value = normalized;
    this.settingsOverlay.setLocale(normalized);
    this.launcher?.setLocale(normalized);
    if (this.recoveryToast && this.recoveryMode !== 'none') {
      this.el('toast-action').textContent = this.t('retryNow');
      this.el('toast-cancel').textContent = this.t('cancel');
      this.updateRecoveryCountdown();
    }
    this.renderStatus();
    this.renderChromeLabels();
    this.renderLocaleMenu();
    this.renderFullscreenButton();
    this.renderQuickMuteButton();
    this.renderControlsHelp();
    this.updateCenterWindowsButton();
    this.renderSidebarToggle();
    this.refreshInputMode();
  }

  private onBridgeOpen(): void {
    this.hideToast();
    this.reportStageRect(true);
    this.layoutOverlays();
  }

  private onBridgeClose(): void {
    this.panelKeys.reset();
    this.connected = false;
    this.renderStatus();
    this.releaseHeldMapKeys();
    for (const w of this.windows.values()) w.box.classList.remove('overlay-blur');
    this.verbMenu.close();
  }

  /** Entry point for every Rust -> Shell NativeBridge v2 packet. */
  handleHostMessage(m: HostToShellMsg): void {
    try {
      this.dispatchHostMessage(m);
    } catch (err) {
      console.error('[native-shell] handleHostMessage error:', (m as { t?: unknown })?.t, err);
    }
  }

  private dispatchHostMessage(m: HostToShellMsg): void {
    const msg = m as HostToShellMsg | ExtraHostMsg;
    switch (msg.t) {
      case 'native_session_reset':
        this.resetSessionUi();
        return;
      case 'native_session_connected':
        this.updateConnection(true, true);
        return;
      case 'native_disconnected':
        this.handleNativeDisconnected(msg);
        return;
      case 'confirm_exit':
        this.showExitConfirmDialog();
        return;
      case 'native_init':
        this.handleNativeInit(msg);
        return;
      case 'native_status':
        this.handleNativeStatus(msg);
        return;
      case 'native_mode':
        this.handleNativeMode(msg);
        return;
      case 'window_state':
        this.handleWindowState(msg);
        return;
      case 'native_settings_state':
        this.handleNativeSettingsState(msg);
        return;
      case 'native_telemetry':
        this.handleNativeTelemetry(msg);
        return;
      case 'launcher_state':
        this.handleLauncherState(msg);
        return;
      case 'launcher_toast':
        this.handleLauncherToast(msg);
        return;
      case 'launcher_auth_feedback':
        this.handleLauncherAuthFeedback(msg);
        return;
      case 'updater_state':
        this.handleUpdaterState(msg);
        return;
      case 'studio_embed_open':
        this.handleStudioEmbedOpen(msg);
        return;
      case 'studio_embed_close':
        this.launcher?.closeEmbeddedStudio();
        return;
      case 'native_submap_ops':
        this.handleSubmapOps(msg.maps);
        return;
      case 'view_meta':
        this.viewMeta = { ...this.viewMeta, ...msg };
        return;
      case 'browse_rsc':
        return;
      case 'chat':
      case 'msg':
        this.print(msg.text);
        return;
      case 'skin':
        this.installSkin(msg.skin);
        return;
      case 'reload_skin':
        void this.loadSkinFromLoopback(msg.rev);
        return;
      case 'reload_assets':
        invalidateSprites(msg.paths, msg.rev);
        this.scheduleSubmapDraw();
        return;
      case 'world_cache_scope':
      case 'cache_scope':
        if (/^[a-f0-9]{8}(-[a-f0-9]{4}){3}-[a-f0-9]{12}$/i.test(msg.id)) {
          this.cacheScope = msg.id;
        }
        return;
      case 'font_resource': {
        if (!this.cacheScope) return;
        const url = cacheResourceUrl(this.cacheScope, msg.file.split('/').map(encodeURIComponent).join('/'));
        const families = this.declaredFonts
          .filter((face) => face.file === `browse/${msg.file}` || face.file === `browse/${msg.name}`)
          .map((face) => face.family);
        void loadFonts([msg.name], () => url, this.fontsReady, families);
        return;
      }
      case 'browse':
        this.browse(msg.options, msg.html);
        return;
      case 'output':
        this.output(msg.control, msg.text);
        return;
      case 'winset':
        this.winset(msg.control, parseWinsetParams(msg.params), false);
        return;
      case 'winclone':
        this.winclone(String(msg.src), String(msg.id));
        return;
      case 'winget': {
        const values: Record<string, string> = {};
        for (const c of msg.controls) for (const p of msg.props) values[`${c}.${p}`] = this.skinWinget(c, p);
        this.send({ t: 'winget_reply', id: msg.id, values });
        return;
      }
      case 'statpanels':
        this.renderStatPanels(msg.panels, msg.active);
        return;
      case 'verbs':
        this.renderVerbs(msg.list);
        return;
      case 'prompt':
        this.prompt(msg);
        return;
      case 'context_menu':
        if (this.popupMenusEnabled) {
          const req = this.verbMenu.begin();
          this.verbMenu.show(req, msg.x, msg.y, msg.items);
        }
        return;
      case 'popup_mode':
        this.popupMenusEnabled = msg.enabled;
        if (!msg.enabled) this.verbMenu.close();
        return;
      case 'map_cursor':
        void this.mapCursor.set(msg.cursor);
        return;
      case 'link':
        this.handleLink(String(msg.url ?? ''));
        return;
      case 'ftp':
        this.handleFtp(msg.url, msg.name);
        return;
      case 'run':
        this.handleRun(msg.url);
        return;
      case 'measure':
        this.handleMeasure(msg);
        return;
      case 'render_icon':
        void this.renderIcon(msg.app).then((dataUrl) => {
          const png = dataUrl.split(',')[1] ?? '';
          this.send({ t: 'render_icon_reply', id: msg.id, dataUrl, png });
        });
        return;
      case 'locale':
        if (typeof msg.locale === 'string' && msg.locale.trim()) {
          this.applyLocale(normalizeLocale(msg.locale, this.locale));
        }
        return;
      case 'reboot':
        this.endSession();
        this.startRebootRecovery();
        return;
      case 'replaced':
        this.endSession();
        this.cancelRecovery();
        this.showToast(this.t('replacedNotice'), {
          actionLabel: this.t('reconnect'),
          onAction: () => {
            this.cancelRecovery();
            this.send({ t: 'native_action', action: 'reconnect' });
          },
          severity: 'warning',
          showLauncher: true,
          autoDismissMs: 0,
        });
        return;
      case 'denied':
        this.endSession();
        this.cancelRecovery();
        this.showToast(msg.message || msg.reason || this.t('disconnected'), {
          actionLabel: this.t('reconnect'),
          onAction: () => {
            this.cancelRecovery();
            this.send({ t: 'native_action', action: 'reconnect' });
          },
          severity: 'error',
          showLauncher: true,
          autoDismissMs: 0,
        });
        return;
      default:
        return;
    }
  }

  private handleNativeInit(m: NativeInitMsg): void {
    if (m.serverName) this.serverName = m.serverName;
    if (m.playerKey !== undefined) this.playerKey = m.playerKey;
    if (typeof m.locale === 'string' && m.locale.trim()) {
      this.applyLocale(normalizeLocale(m.locale, this.locale));
    }
    if (m.storage && typeof m.storage === 'object') {
      this.hubStore.clear();
      for (const [k, v] of Object.entries(m.storage)) {
        if (typeof v === 'string') this.hubStore.set(k, v);
      }
    }
    this.renderIdentity();
    this.reportStageRect(true);
  }

  /** Tear down all session-scoped windows, docked iframes (`statbrowser`, `browseroutput`),
   *  skin controls, overrides, and caches before starting a fresh session or returning to launcher. */
  resetSessionUi(): void {
    this.panelKeys.reset();
    this.connected = false;
    this.hadSession = false;
    this.sessionEnded = false;
    if (this.recoveryPaused) this.hideToast();
    this.cancelRecovery();
    this.renderStatus();
    if (this.activeIframeDrag) {
      this.activeIframeDrag.stop(false);
      this.activeIframeDrag = undefined;
    }
    this.releaseHeldMapKeys();
    this.verbMenu.close();
    for (const w of this.windows.values()) {
      const state = this.frameOutput.get(w.frame);
      if (state?.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
        cancelAnimationFrame(state.commitRaf);
      }
      this.frameOutput.delete(w.frame);
    }
    for (const id of [...this.windows.keys()]) {
      this.closeWindow(id, false);
    }
    for (const m of this.subMaps.values()) {
      m.canvas.remove();
    }
    this.subMaps.clear();
    this.subMapBg.clear();
    this.skinWindows?.dispose();
    this.skinWindows = null;
    this.skin = null;
    this.controlDefaults = skinControlDefaults({ windows: {} });
    this.controlVisible.clear();
    this.controlOverrides.clear();
    this.browserControlAliases.clear();
    this.mapControls.clear();
    this.lastSkinActionsKey = '';
    this.renderSkinActionButtons();
    this.skinStyle?.remove();
    this.skinStyle = undefined;
    for (const cls of this.skinClasses) this.doc.documentElement.classList.remove(cls);
    this.skinClasses.clear();
    this.cacheScope = '';
    this.inputCommand = '';
    this.verbs = [];
    this.statTab = null;
    this.maybeEl('stat-tabs')?.remove();
    this.maybeEl('stat-body')?.remove();
    this.cmdEl.value = '';
    this.chatHistory.length = this.historyCursor = 0;
    this.chatDraft = '';
    this.verbsEl.innerHTML = '';
    this.verbsEl.style.display = '';
    this.outEl.style.display = '';
    this.appendChat.resize();
    this.updateCommandBar();
    this.updateCenterWindowsButton();
  }

  private endSession(): void {
    // A reboot or refusal can precede socket closure by several telemetry ticks.
    // Cancelling a retry does not turn the old socket into a new session.
    this.sessionEnded = true;
    this.updateConnection(false);
    this.closeExitConfirmDialog(false);
  }

  private handleNativeStatus(m: NativeStatusMsg): void {
    this.lastStatus = m;
    this.updateConnection(!!m.connected && !this.sessionEnded);
  }

  private updateConnection(connected: boolean, newSession = false): void {
    const wasConnected = this.connected;
    if (newSession || (!connected && wasConnected)) this.panelKeys.reset();
    if (!connected || newSession) this.releaseFrameWalk();
    this.connected = connected;
    if ((!wasConnected || newSession) && connected) {
      this.onSessionConnected();
    }
    this.renderStatus();
    // Only re-layout overlays when connection state transitions (which can toggle `.overlay-blur`);
    // running `layoutOverlays()` on every periodic status tick forces synchronous reflow + iframe IPC.
    if (wasConnected !== this.connected) {
      this.layoutOverlays();
    }
  }

  private onSessionConnected(): void {
    this.sessionEnded = false;
    this.hadSession = true;
    this.cancelRecovery();
    this.reconnectAttempt = 0;
    this.closeExitConfirmDialog(false);
    // The retry handler stops the timer *before* the new session connects.
    // Only clear a connection notice, never an unrelated launcher notification.
    if (this.recoveryToast) this.hideToast();
    this.captureCurrentServerBoot();
  }

  private captureCurrentServerBoot(): void {
    if (typeof fetch !== 'function' || this.listeners.signal.aborted) return;
    this.bootProbe?.abort();
    const AbortCtor = (this.win as unknown as { AbortController?: typeof AbortController }).AbortController ?? AbortController;
    const ctrl = new AbortCtor();
    this.bootProbe = ctrl;
    void this.probeRemoteBoot(ctrl.signal).then((boot) => {
      if (this.bootProbe === ctrl && boot !== null) {
        this.joinedBoot = boot;
      }
    }).catch(() => {});
  }

  private async probeRemoteBoot(signal: AbortSignal): Promise<number | null> {
    if (typeof fetch !== 'function') return null;
    const AbortCtor = (this.win as unknown as { AbortController?: typeof AbortController }).AbortController ?? AbortController;
    const ctrl = new AbortCtor();
    const onAbort = () => ctrl.abort();
    if (signal.aborted) return null;
    signal.addEventListener('abort', onAbort, { once: true });
    const timer = setTimeout(() => ctrl.abort(), 3500);
    try {
      const resp = await fetch(serverPath('/status'), { cache: 'no-store', signal: ctrl.signal });
      if (!resp.ok) return null;
      return parseServerBoot(await resp.json());
    } catch {
      return null;
    } finally {
      clearTimeout(timer);
      signal.removeEventListener('abort', onAbort);
    }
  }

  private handleNativeDisconnected(m: NativeDisconnectedMsg): void {
    this.updateConnection(false);
    this.closeExitConfirmDialog(false);
    if (m.intentional || m.suppressed || this.recoveryPaused || this.recoveryMode === 'reboot') return;
    this.startDisconnectBackoff(m.reason);
  }

  private startDisconnectBackoff(reason?: string): void {
    this.cancelRecovery();
    this.recoveryMode = 'disconnect';
    const delayMs = RECONNECT_BACKOFF_MS[Math.min(this.reconnectAttempt, RECONNECT_BACKOFF_MS.length - 1)];
    this.recoveryDeadline = Date.now() + delayMs;
    this.recoveryProbing = false;
    const msg = reason && reason.trim() && reason !== 'Disconnected'
      ? `${this.t('reconnectingNotice')} (${reason.trim()})`
      : this.t('reconnectingNotice');
    this.showToast(msg, {
      actionLabel: this.t('retryNow'),
      onAction: () => {
        this.cancelRecovery();
        this.reconnectAttempt = 0;
        this.send({ t: 'native_action', action: 'reconnect' });
      },
      cancelLabel: this.t('cancel'),
      onCancel: () => this.pauseRecovery(),
      severity: 'error',
      showLauncher: true,
      autoDismissMs: 0,
    });
    this.updateRecoveryCountdown();
    this.recoveryTickTimer = setInterval(() => this.updateRecoveryCountdown(), 500);
    this.recoveryTimer = setTimeout(() => {
      if (this.recoveryMode !== 'disconnect' || this.listeners.signal.aborted) return;
      this.reconnectAttempt = Math.min(this.reconnectAttempt + 1, RECONNECT_BACKOFF_MS.length - 1);
      this.cancelRecovery();
      this.send({ t: 'native_action', action: 'reconnect' });
    }, delayMs);
  }

  private startRebootRecovery(): void {
    this.cancelRecovery();
    this.recoveryMode = 'reboot';
    this.recoveryStartedAt = Date.now();
    this.recoveryWentOffline = false;
    this.recoveryObservedBoot = null;
    this.recoveryProbing = false;
    this.recoveryDeadline = Date.now() + REBOOT_POLL_MS;
    this.showToast(this.t('rebootNotice'), {
      actionLabel: this.t('retryNow'),
      onAction: () => {
        if (this.checkRebootBeforeRetry()) return;
        this.cancelRecovery();
        this.send({ t: 'native_action', action: 'reconnect' });
      },
      cancelLabel: this.t('cancel'),
      onCancel: () => this.pauseRecovery(),
      severity: 'warning',
      showLauncher: true,
      autoDismissMs: 0,
    });
    this.updateRecoveryCountdown();
    this.recoveryTickTimer = setInterval(() => this.updateRecoveryCountdown(), 500);
    this.scheduleRebootPoll();
  }

  private checkRebootBeforeRetry(): boolean {
    if (this.recoveryMode !== 'reboot' || (!this.recoveryPaused && !this.admissionNotice)) return false;
    if (!this.recoveryProbing) void this.runRebootProbe();
    return true;
  }

  private scheduleRebootPoll(): void {
    clearTimeout(this.recoveryTimer);
    if (this.recoveryMode !== 'reboot' || this.listeners.signal.aborted) return;
    if (this.recoveryPaused) {
      // A manual check failed. Keep the action, never restart polling.
      this.admissionNotice ??= 'admissionWait';
      this.updateRecoveryCountdown();
      return;
    }
    if (Date.now() - this.recoveryStartedAt >= REBOOT_POLL_TIMEOUT_MS) {
      this.cancelRecovery();
      this.setToastCountdown(this.t('rebootTimeout'));
      return;
    }
    this.recoveryDeadline = Date.now() + REBOOT_POLL_MS;
    this.updateRecoveryCountdown();
    this.recoveryTimer = setTimeout(() => void this.runRebootProbe(), REBOOT_POLL_MS);
  }

  private async runRebootProbe(): Promise<void> {
    if (this.recoveryMode !== 'reboot' || this.listeners.signal.aborted) return;
    const AbortCtor = (this.win as unknown as { AbortController?: typeof AbortController }).AbortController ?? AbortController;
    this.recoveryAbort?.abort();
    const ctrl = new AbortCtor();
    this.recoveryAbort = ctrl;
    this.recoveryProbing = true;
    this.updateRecoveryCountdown();

    let ok = false;
    let notice: AdmissionNotice | undefined;
    let boot: number | null = null;
    if (typeof fetch === 'function') {
      const timeout = setTimeout(() => ctrl.abort(), 3500);
      try {
        const resp = await fetch(serverPath('/status'), { cache: 'no-store', signal: ctrl.signal });
        if (resp.ok) {
          const status: unknown = await resp.json();
          ok = true;
          notice = admissionNotice(status);
          boot = parseServerBoot(status);
        }
      } catch {
        ok = false;
      } finally {
        clearTimeout(timeout);
      }
    }
    if (this.recoveryAbort !== ctrl || this.recoveryMode !== 'reboot' || this.listeners.signal.aborted) return;
    this.recoveryAbort = undefined;
    this.recoveryProbing = false;

    if (!ok) {
      this.recoveryWentOffline = true;
      if (this.admissionNotice) this.admissionNotice = 'admissionWait';
      this.scheduleRebootPoll();
      return;
    }
    this.admissionNotice = notice;
    if (notice) {
      this.scheduleRebootPoll();
      return;
    }
    let ready = false;
    if (this.joinedBoot !== null) {
      ready = boot !== null && boot !== this.joinedBoot;
    } else if (this.recoveryWentOffline || Date.now() - this.recoveryStartedAt >= 12_000) {
      ready = true;
    } else if (boot !== null) {
      if (this.recoveryObservedBoot !== null && boot !== this.recoveryObservedBoot) {
        ready = true;
      } else {
        this.recoveryObservedBoot = boot;
      }
    }
    if (ready) {
      this.cancelRecovery();
      this.send({ t: 'native_action', action: 'reconnect' });
    } else {
      this.scheduleRebootPoll();
    }
  }

  private renderRebootNotice(): void {
    if (this.recoveryMode !== 'reboot' || !this.recoveryToast) return;
    const label = this.maybeEl('toast-text');
    const message = this.admissionNotice ? text(this.admissionNotice) : this.t('rebootNotice');
    if (label && label.textContent !== message) label.textContent = message;
  }

  private updateRecoveryCountdown(): void {
    if (this.recoveryMode === 'none') return;
    if (this.recoveryPaused) {
      if (this.recoveryToast) {
        this.el('toast-text').textContent = pausedRetryMessage(this.hadSession, this.recoveryProbing, this.admissionNotice);
        this.el('toast-action').setAttribute('aria-disabled', String(this.recoveryProbing));
      }
      return;
    }
    this.renderRebootNotice();
    if (this.recoveryProbing) {
      this.setToastCountdown(text('checkingRetry'));
      return;
    }
    const seconds = Math.max(1, Math.ceil((this.recoveryDeadline - Date.now()) / 1000));
    const retryPart = text('retryIn', { seconds });
    const full = this.recoveryMode === 'reboot' && !this.admissionNotice
      ? `${text('waitingForBoot')} · ${retryPart}`
      : retryPart;
    this.setToastCountdown(full);
  }

  private setToastCountdown(message: string): void {
    const el = this.maybeEl('toast-countdown');
    if (!el) return;
    el.hidden = !message;
    el.textContent = message;
  }

  private pauseRecovery(): void {
    if (this.recoveryMode === 'none') return;
    this.recoveryPaused = true;
    this.admissionNotice = undefined;
    this.stopRecoveryTimers();
    this.updateRecoveryCountdown();
    this.maybeEl('toast-action')?.focus();
  }

  private cancelRecovery(): void {
    showLastFrame(this.doc, false);
    this.admissionNotice = undefined;
    if (this.recoveryPaused) this.maybeEl('toast-action')?.removeAttribute('aria-disabled');
    else this.renderRebootNotice();
    this.recoveryPaused = false;
    this.recoveryMode = 'none';
    this.stopRecoveryTimers();
  }

  private stopRecoveryTimers(): void {
    this.recoveryProbing = false;
    clearTimeout(this.recoveryTimer);
    this.recoveryTimer = undefined;
    if (this.recoveryTickTimer !== undefined) {
      clearInterval(this.recoveryTickTimer);
      this.recoveryTickTimer = undefined;
    }
    this.recoveryAbort?.abort();
    this.recoveryAbort = undefined;
    this.setToastCountdown('');
    const cancelBtn = this.maybeEl<HTMLButtonElement>('toast-cancel');
    if (cancelBtn && this.doc.activeElement === cancelBtn) this.maybeEl('toast-action')?.focus();
    if (cancelBtn) cancelBtn.hidden = true;
  }

  private showExitConfirmDialog(): void {
    if (this.exitConfirmEl && this.exitConfirmEl.isConnected) {
      this.exitConfirmEl.querySelector<HTMLButtonElement>('#confirm-exit-cancel')?.focus();
      return;
    }
    // The host can request exit while help is already in the browser's top
    // layer. A z-index on an ordinary element cannot place it above help.
    this.exitReturnFocus = this.doc.activeElement as HTMLElement | null;
    const back = this.doc.createElement('dialog');
    back.id = 'confirm-exit-modal';
    back.className = 'modal';
    back.setAttribute('data-shell-control', '');
    back.setAttribute('aria-modal', 'true');
    back.setAttribute('aria-labelledby', 'confirm-exit-title');
    back.setAttribute('aria-describedby', 'confirm-exit-description');
    const box = this.doc.createElement('div');
    box.className = 'modal-box';

    const discard = this.launcher?.studioDiscardPrompt();
    const title = this.doc.createElement('div');
    title.id = 'confirm-exit-title';
    title.style.fontWeight = '700';
    title.style.fontSize = '15px';
    title.textContent = discard ? this.t('winClose') + ' DMRun' : this.t('exitConfirmTitle');
    const body = this.doc.createElement('p');
    body.id = 'confirm-exit-description';
    body.className = 'muted';
    body.textContent = discard ?? this.t('exitConfirmBody');

    const actions = this.doc.createElement('div');
    actions.className = 'modal-buttons modal-actions';
    const confirmBtn = this.doc.createElement('button');
    confirmBtn.id = 'confirm-exit-ok';
    confirmBtn.type = 'button';
    confirmBtn.className = 'modal-btn-danger';
    confirmBtn.textContent = this.t('exitConfirmAction');
    confirmBtn.onclick = () => {
      this.closeExitConfirmDialog(false);
      this.send({ t: 'native_action', action: 'quit' });
    };

    const cancelBtn = this.doc.createElement('button');
    cancelBtn.id = 'confirm-exit-cancel';
    cancelBtn.type = 'button';
    cancelBtn.autofocus = true;
    cancelBtn.textContent = this.t(discard ? 'cancel' : 'exitStayAction');
    cancelBtn.onclick = () => this.closeExitConfirmDialog(true);

    actions.append(confirmBtn, cancelBtn);
    box.append(title, body, actions);
    back.append(box);

    back.addEventListener('click', (e) => {
      if (e.target === back) this.closeExitConfirmDialog(true);
    });
    back.addEventListener('cancel', (e) => {
      e.preventDefault();
      this.closeExitConfirmDialog(true);
    });
    back.addEventListener('keydown', (e) => {
      if (isCompositionKey(e) || this.composing) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (!e.repeat) this.closeExitConfirmDialog(true);
      } else if (e.key === 'Tab' && !e.altKey && !e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        (this.doc.activeElement === cancelBtn ? confirmBtn : cancelBtn).focus();
      }
    });

    this.exitConfirmEl = back;
    this.doc.body.append(back);
    this.releaseHeldMapKeys();
    this.setStageFocus(false);
    if (typeof back.showModal === 'function') back.showModal();
    else back.setAttribute('open', '');
    this.refreshInputMode();
    cancelBtn.focus();
  }

  private closeExitConfirmDialog(notifyCancel: boolean): void {
    const el = this.exitConfirmEl;
    this.exitConfirmEl = null;
    if (!el) return;
    const previous = this.exitReturnFocus;
    this.exitReturnFocus = null;
    if (el.open) el.close?.();
    el.remove();
    if (notifyCancel) {
      this.send({ t: 'native_action', action: 'window_close', payload: { cancel: true } });
    }
    if (previous && previous !== this.doc.body && this.doc.activeElement === this.doc.body) {
      (previous.isConnected ? previous : this.maybeEl(previous.id))?.focus({ preventScroll: true });
    }
    if (this.mode === 'ingame' && this.doc.activeElement === this.doc.body && !this.doc.querySelector(BLOCKING_SELECTOR)) {
      this.focusMap();
    }
    this.refreshInputMode();
  }

  private handleNativeMode(m: NativeModeMsg): void {
    this.mode = m.mode === 'launcher' ? 'launcher' : 'ingame';
    this.doc.body.dataset.nativeMode = this.mode;
    this.refreshSendButton();
    if (this.mode === 'launcher') {
      this.cancelRecovery();
      this.closeExitConfirmDialog(false);
      this.closeControlsHelp(false);
      this.closeLocaleMenu();
      this.releaseHeldMapKeys();
      this.setStageFocus(false);
      this.verbMenu.close();
    } else {
      this.reportStageRect(true);
      this.layoutOverlays();
      this.fitWindows();
    }
  }

  private handleWindowState(m: WindowStateMsg): void {
    this.windowMaximized = !!m.maximized;
    this.fullscreen = !!m.fullscreen;
    if (typeof m.frameless === 'boolean') this.windowFrameless = m.frameless;
    this.doc.body.dataset.windowMaximized = String(this.windowMaximized);
    this.doc.body.dataset.windowFullscreen = String(this.fullscreen);
    this.doc.body.dataset.windowFrameless = String(this.windowFrameless);
    if (m.platform) this.doc.body.dataset.windowPlatform = m.platform;
    this.renderFullscreenButton();
    this.renderChromeLabels();
    this.launcher?.applyWindowState(m);
    if (this.mode === 'ingame') {
      this.reportStageRect(true);
      this.layoutOverlays();
      this.fitWindows();
    }
  }

  private handleNativeSettingsState(m: NativeSettingsStateMsg): void {
    // Avoid reporting the settings drawer's illustrative defaults as live data.
    if (m.render && m.audio && m.backends) this.summarySettingsReady = true;
    const rawMsg = m as unknown as Record<string, unknown>;
    const themeRaw = rawMsg.themeMode ?? rawMsg.theme_mode;
    if (themeRaw === 'system' || themeRaw === 'light' || themeRaw === 'dark') {
      this.themeMode = themeRaw;
      this.safePrefSet('themeMode', themeRaw);
      applyThemeMode(this.doc, themeRaw);
    }
    if (typeof m.locale === 'string' && m.locale.trim()) {
      const nextLocale = normalizeLocale(m.locale, this.locale);
      if (nextLocale !== this.locale) {
        this.locale = nextLocale;
        setLocale(nextLocale);
        this.doc.documentElement.lang = nextLocale;
        const dict = resolveLocaleDict(NATIVE_STRINGS, nextLocale);
        for (const node of this.doc.querySelectorAll<HTMLElement>('[data-native-i18n]')) {
          const key = node.dataset.nativeI18n as NativeTextKey | undefined;
          if (key && Object.hasOwn(dict, key)) node.textContent = dict[key];
        }
        this.cmdEl.placeholder = this.t('cmdPlaceholder');
        this.renderStatus();
        this.renderChromeLabels();
        this.renderLocaleMenu();
        this.renderFullscreenButton();
        this.renderQuickMuteButton();
        this.renderControlsHelp();
        this.updateCenterWindowsButton();
        this.renderSidebarToggle();
        this.refreshInputMode();
      }
    }
    if (m.audio && typeof m.audio.muted === 'boolean') {
      this.syncIframeMute(m.audio.muted);
    }
    const rawDev = rawMsg.developerMode ?? rawMsg.developer_mode;
    if (typeof rawDev === 'boolean') {
      this.developerMode = rawDev;
      if (!this.developerMode) this.f3Visible = false;
      this.renderStatus();
    }
    this.settingsOverlay.applySettingsState(m);
    this.launcher?.applySettingsState(m);
  }

  private handleNativeTelemetry(m: NativeTelemetryMsg): void {
    this.settingsOverlay.applyTelemetry(m);
  }

  private handleLauncherState(m: LauncherStateMsg): void {
    this.launcher?.applyLauncherState(m);
    if (m.version && !this.settingsOverlay.getUpdaterState()) {
      this.settingsOverlay.applyUpdaterState({
        t: 'updater_state',
        status: 'idle',
        currentVersion: m.version,
      });
    }
  }

  private handleLauncherToast(m: LauncherToastMsg): void {
    const severity = m.severity ?? 'info';
    const defaultTtl = severity === 'error' ? 6000 : 4000;
    const ttlMs = m.persistent ? 0 : (typeof m.ttlMs === 'number' ? m.ttlMs : defaultTtl);
    if (this.mode === 'launcher' && this.launcher) {
      this.launcher.showToast(m.message, severity, ttlMs);
    } else {
      const action = typeof m.action === 'string' && m.action.trim()
        ? (m.action.trim() as import('./native-bridge.js').NativeActionKind)
        : undefined;
      const actionLabel = typeof m.actionLabel === 'string' && m.actionLabel.trim()
        ? m.actionLabel.trim()
        : undefined;
      this.showToast(m.message, {
        severity,
        actionLabel: action && actionLabel ? actionLabel : undefined,
        onAction: action && actionLabel
          ? () => {
              this.hideToast();
              this.send({ t: 'native_action', action });
            }
          : undefined,
        showLauncher: false,
        dismissible: m.dismissible ?? true,
        autoDismissMs: ttlMs,
      });
    }
  }

  private handleLauncherAuthFeedback(m: LauncherAuthFeedbackMsg): void {
    this.launcher?.applyAuthFeedback(m);
  }

  private handleUpdaterState(m: UpdaterStateMsg): void {
    this.settingsOverlay.applyUpdaterState(m);
    this.launcher?.applyUpdaterState(m);
  }

  private handleStudioEmbedOpen(m: StudioEmbedOpenMsg): void {
    this.launcher?.openEmbeddedStudio(m);
  }

  private syncIframeMute(muted: boolean): void {
    this.muted = muted;
    this.renderQuickMuteButton();
    for (const w of this.windows.values()) {
      w.frame.contentWindow?.postMessage({ dmrunMuted: this.muted }, '*');
    }
  }

  private renderQuickMuteButton(): void {
    const btn = this.maybeEl<HTMLButtonElement>('quick-mute');
    if (!btn) return;
    const label = text(this.muted ? 'quickUnmute' : 'quickMute');
    btn.setAttribute('aria-pressed', String(this.muted));
    btn.title = label;
    btn.setAttribute('aria-label', label);
    btn.innerHTML = this.muted
      ? '<svg viewBox="0 0 16 16" width="13" height="13" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 6h3l4-3v10l-4-3H2zM11.5 6l3 4M14.5 6l-3 4"/></svg>'
      : '<svg viewBox="0 0 16 16" width="13" height="13" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 6h3l4-3v10l-4-3H2zM12 6a3 3 0 0 1 0 4"/></svg>';
  }

  private centerableFloatingWindows(): { game: NativeWindow[]; skinIds: string[] } {
    const game: NativeWindow[] = [];
    const skinIds: string[] = [];
    for (const id of this.floating.visibleIds) {
      const w = this.windows.get(id);
      if (w) {
        if (!w.docked && !w.overlay && !w.utility && !w.box.inert && this.shown(w)) game.push(w);
      } else if (!this.floating.isInert(id)) {
        skinIds.push(id);
      }
    }
    return { game, skinIds };
  }

  private updateCenterWindowsButton(): void {
    const btn = this.maybeEl<HTMLButtonElement>('btn-center-windows');
    if (!btn) return;
    const label = text('centerWindows');
    btn.title = label;
    btn.setAttribute('aria-label', label);
    const { game, skinIds } = this.centerableFloatingWindows();
    btn.disabled = game.length === 0 && skinIds.length === 0;
  }

  centerFloatingWindows(): void {
    const { game, skinIds } = this.centerableFloatingWindows();
    for (const w of game) this.centerWindow(w);
    if (skinIds.length) {
      const stage = this.stageEl.getBoundingClientRect();
      const area = stage.width && stage.height
        ? { x: stage.left, y: stage.top, width: stage.width, height: stage.height }
        : undefined;
      for (const id of skinIds) this.floating.recenter(id, area);
    }
  }

  private isControlsHelpOpen(): boolean {
    const dialog = this.maybeEl<HTMLDialogElement>('controls-help');
    return !!dialog && (dialog.open || dialog.hasAttribute('open'));
  }

  private openControlsHelp(): void {
    const dialog = this.maybeEl<HTMLDialogElement>('controls-help');
    const button = this.maybeEl('help-toggle');
    if (!dialog || this.isControlsHelpOpen()) return;
    if (this.doc.querySelector(BLOCKING_SELECTOR)) return;
    this.renderControlsHelp();
    button?.setAttribute('aria-expanded', 'true');
    if (typeof dialog.showModal === 'function') {
      try { dialog.showModal(); } catch { dialog.setAttribute('open', ''); }
    } else {
      dialog.setAttribute('open', '');
    }
    this.releaseHeldMapKeys();
    this.setStageFocus(false);
    this.refreshInputMode();
  }

  private closeControlsHelp(returnFocus = true): void {
    const dialog = this.maybeEl<HTMLDialogElement>('controls-help');
    const button = this.maybeEl('help-toggle');
    if (!dialog || !this.isControlsHelpOpen()) return;
    this.resetSummary?.();
    if (typeof dialog.close === 'function') {
      try { dialog.close(); } catch { dialog.removeAttribute('open'); }
    } else {
      dialog.removeAttribute('open');
    }
    button?.setAttribute('aria-expanded', 'false');
    if (returnFocus && this.mode === 'ingame' && !this.doc.querySelector(BLOCKING_SELECTOR)) {
      this.focusMap();
    }
    this.refreshInputMode();
  }

  private renderControlsHelp(): void {
    const btn = this.maybeEl('help-toggle');
    if (btn) {
      const label = text('controlsHelp');
      btn.title = `${label} (F1)`;
      btn.setAttribute('aria-label', label);
    }
    const title = this.maybeEl('controls-title');
    if (title) title.textContent = text('controlsHelp');
    const note = this.maybeEl('controls-note');
    if (note) note.textContent = text('controlsWorldNote');
    const close = this.maybeEl('help-close');
    if (close) {
      const closeLbl = text('closeControlsHelp');
      close.title = closeLbl;
      close.setAttribute('aria-label', closeLbl);
    }
    const dialog = this.maybeEl('controls-help');
    if (dialog) {
      for (const el of dialog.querySelectorAll<HTMLElement>('[data-help-i18n]')) {
        const key = el.dataset.helpI18n as Parameters<typeof text>[0] | undefined;
        if (key) el.textContent = text(key);
      }
    }
  }

  private renderIdentity(): void {
    const who = this.maybeEl('who');
    const whoLabel = this.playerKey || this.serverName || 'DMRun';
    if (who && who.textContent !== whoLabel) who.textContent = whoLabel;
    const gtbTitle = this.maybeEl('gtb-title');
    const gtbLabel = this.serverName || this.playerKey || 'DMRun';
    if (gtbTitle && gtbTitle.textContent !== gtbLabel) gtbTitle.textContent = gtbLabel;
    const title = this.serverName ? `${this.serverName} · DMRun` : 'DMRun';
    if (this.doc.title !== title) this.doc.title = title;
  }

  private renderStatus(): void {
    this.refreshSendButton();
    this.renderIdentity();
    const dot = this.maybeEl('conn');
    const dotCls = this.connected ? 'dot ok' : 'dot bad';
    if (dot && dot.className !== dotCls) dot.className = dotCls;
    const gtbDot = this.maybeEl('gtb-conn');
    if (gtbDot && gtbDot.className !== dotCls) gtbDot.className = dotCls;
    const connText = this.maybeEl('conn-text');
    if (connText) {
      const label = this.connected ? this.t('connected') : this.t('disconnected');
      if (connText.textContent !== label) connText.textContent = label;
      if (gtbDot && gtbDot.title !== label) gtbDot.title = label;
    }
    const { backend, fps, gpu, frameMs, pingMs, protocol } = this.lastStatus;
    const gtbMetrics = this.maybeEl('gtb-metrics');
    if (gtbMetrics) {
      const hidden = !this.developerMode;
      if (gtbMetrics.hidden !== hidden) gtbMetrics.hidden = hidden;
      if (this.developerMode) {
        const b = backend || 'GPU';
        const fpsStr = typeof fps === 'number' && Number.isFinite(fps) ? `${Math.round(fps)} fps` : '— fps';
        const msStr = typeof frameMs === 'number' && Number.isFinite(frameMs) ? ` · ${frameMs.toFixed(1)}ms` : '';
        const metricsLabel = `${b} · ${fpsStr}${msStr}`;
        if (gtbMetrics.textContent !== metricsLabel) gtbMetrics.textContent = metricsLabel;
        const metricsTitle = [gpu, protocol ? `Protocol: ${protocol}` : '', this.t('metricsHint')].filter(Boolean).join('\n');
        if (gtbMetrics.title !== metricsTitle) gtbMetrics.title = metricsTitle;
      }
    }
    const rttEl = this.maybeEl('player-rtt');
    if (rttEl) {
      const ms = this.connected && typeof pingMs === 'number' && Number.isFinite(pingMs) && pingMs >= 0 ? pingMs : null;
      const level = latencyLevel(ms);
      const rttLabel = ms === null ? '— ms' : `${Math.round(ms)}ms`;
      if (rttEl.textContent !== rttLabel) rttEl.textContent = rttLabel;
      const rttCls = `latency ${level}`;
      if (rttEl.className !== rttCls) rttEl.className = rttCls;
    }
    this.renderPerformanceHud();
  }

  private renderPerformanceHud(): void {
    this.perfHudEl.hidden = !this.f3Visible;
    if (!this.f3Visible) return;
    const { backend, fps, gpu, frameMs, pingMs, protocol } = this.lastStatus;
    const parts = [
      backend || 'wgpu',
      gpu || '',
      typeof fps === 'number' ? `${Math.round(fps)} FPS` : '— FPS',
      typeof frameMs === 'number' ? `${frameMs.toFixed(2)} ms` : '',
      typeof pingMs === 'number' ? `RTT ${Math.round(pingMs)} ms` : '',
      protocol || '',
    ].filter(Boolean);
    const label = parts.join(' · ');
    if (this.perfHudEl.textContent !== label) this.perfHudEl.textContent = label;
  }

  private showToast(
    message: string,
    opts: {
      actionLabel?: string;
      onAction?: () => void;
      cancelLabel?: string;
      onCancel?: () => void;
      severity?: ToastSeverity;
      showLauncher?: boolean;
      dismissible?: boolean;
      autoDismissMs?: number;
    } = {},
  ): void {
    const toast = this.maybeEl('toast');
    if (!toast) return;
    clearTimeout(this.toastTimer);
    this.toastTimer = undefined;

    const severity = opts.severity ?? 'info';
    this.recoveryToast = !!opts.showLauncher;
    showLastFrame(this.doc, this.mode === 'ingame' && this.hadSession && this.recoveryToast && this.recoveryMode !== 'none');
    toast.inert = false;
    toast.dataset.severity = severity;
    const msgEl = this.maybeEl('toast-text');
    if (msgEl) msgEl.textContent = message;
    if (this.recoveryMode === 'none') this.setToastCountdown('');

    const btn = this.maybeEl<HTMLButtonElement>('toast-action');
    if (btn) {
      btn.hidden = !opts.actionLabel;
      btn.textContent = opts.actionLabel ?? '';
      btn.onclick = opts.onAction ?? null;
    }

    const cancelBtn = this.maybeEl<HTMLButtonElement>('toast-cancel');
    if (cancelBtn) {
      if (opts.cancelLabel) labelControl(cancelBtn, 'cancelRetry');
      cancelBtn.hidden = !opts.cancelLabel;
      cancelBtn.textContent = opts.cancelLabel ?? '';
      cancelBtn.onclick = opts.onCancel ?? null;
    }

    const launcherBtn = this.maybeEl<HTMLButtonElement>('toast-launcher');
    if (launcherBtn) {
      launcherBtn.hidden = !opts.showLauncher;
    }

    const closeBtn = this.maybeEl<HTMLButtonElement>('toast-close');
    if (closeBtn) {
      closeBtn.hidden = opts.dismissible === false;
    }

    toast.classList.add('on');

    const autoMs = opts.autoDismissMs ?? (severity === 'error' ? 6000 : 4000);
    if (autoMs > 0) {
      this.toastTimer = setTimeout(() => this.hideToast(), autoMs);
    }
  }

  private hideToast(): void {
    clearTimeout(this.toastTimer);
    this.toastTimer = undefined;
    this.setToastCountdown('');
    this.recoveryToast = false;
    showLastFrame(this.doc, false);
    const toast = this.maybeEl('toast');
    if (!toast) return;
    if (toast.contains(this.doc.activeElement)) this.focusPanelControl('view');
    toast.inert = true;
    toast.classList.remove('on');
  }

  private setupSidebar(): void {
    const vsplit = this.el('vsplit');
    const hsplit = this.el('hsplit');
    hsplit.setAttribute('aria-valuemin', '12');
    hsplit.setAttribute('aria-valuemax', '80');
    const savedWidth = Number(this.safePrefGet('sideWidth'));
    if (Number.isFinite(savedWidth) && savedWidth > 0) this.sideWidth = savedWidth;
    const savedSplit = Number(this.safePrefGet('statSplit'));
    if (Number.isFinite(savedSplit) && savedSplit > 0) this.statSplit = savedSplit;

    const applyWidth = () => {
      const vw = this.win.innerWidth || 1280;
      const width = clampSidebarWidth(this.sideWidth, vw);
      const max = Math.round(vw * 0.75);
      this.sideEl.style.width = `${width}px`;
      vsplit.setAttribute('aria-valuenow', String(width));
      vsplit.setAttribute('aria-valuemin', String(Math.min(160, max)));
      vsplit.setAttribute('aria-valuemax', String(max));
    };
    const resizeWidth = (width: number) => {
      this.sideWidth = clampSidebarWidth(width, this.win.innerWidth || 1280);
      applyWidth();
      this.reportStageRect();
      this.layoutOverlays();
      this.fitWindows();
    };
    const setSplit = (pct: number) => {
      this.statSplit = Math.round(Math.max(12, Math.min(80, pct)));
      this.statPaneEl.style.flexBasis = `${this.statSplit}%`;
      hsplit.setAttribute('aria-valuenow', String(this.statSplit));
      hsplit.setAttribute('aria-valuetext', this.statSplit + '%');
    };

    applyWidth();
    setSplit(this.statSplit);
    this.setSidebarCollapsed(this.safePrefGet('sideCollapsed') === '1', false);

    this.maybeEl('side-toggle')?.addEventListener('click', () => {
      const closed = !this.sideEl.classList.contains('collapsed');
      this.setSidebarCollapsed(closed, true);
      this.safePrefSet('sideCollapsed', closed ? '1' : '0');
    }, { signal: this.listeners.signal });

    const bindDrag = (el: HTMLElement, move: (e: PointerEvent) => void, done: () => void) => {
      el.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || el.classList.contains('dragging')) return;
        e.preventDefault();
        el.focus({ preventScroll: true });
        try { el.setPointerCapture(e.pointerId); } catch { /* jsdom */ }
        el.classList.add('dragging');
        this.doc.body.classList.add('splitting');
        const onMove = (ev: PointerEvent) => { if (ev.pointerId === e.pointerId) move(ev); };
        const onEnd = () => {
          el.removeEventListener('pointermove', onMove);
          el.removeEventListener('lostpointercapture', onEnd);
          el.removeEventListener('pointerup', onEnd);
          el.removeEventListener('pointercancel', onEnd);
          el.classList.remove('dragging');
          this.doc.body.classList.remove('splitting');
          done();
        };
        el.addEventListener('pointermove', onMove);
        el.addEventListener('lostpointercapture', onEnd);
        el.addEventListener('pointerup', onEnd);
        el.addEventListener('pointercancel', onEnd);
      }, { signal: this.listeners.signal });
    };

    bindDrag(vsplit, (e) => resizeWidth((this.win.innerWidth || 1280) - e.clientX - 3), () => {
      this.safePrefSet('sideWidth', String(this.sideWidth));
      this.reportStageRect(true);
    });
    bindDrag(hsplit, (e) => {
      const panes = this.el('side-panes').getBoundingClientRect();
      if (panes.height > 0) setSplit(((e.clientY - panes.top) / panes.height) * 100);
    }, () => {
      this.safePrefSet('statSplit', String(this.statSplit));
    });

    const bindResize = (split: HTMLElement, increase: string, decrease: string, step: number,
      apply: (value: number) => void) => {
      split.addEventListener('keydown', (e) => {
        if (isCompositionKey(e) || e.ctrlKey || e.metaKey || e.altKey) return;
        const delta = e.shiftKey ? 1 : step;
        const value = Number(split.getAttribute('aria-valuenow'));
        const next = e.key === increase ? value + delta : e.key === decrease ? value - delta
          : e.key === 'Home' ? Number(split.getAttribute('aria-valuemin'))
          : e.key === 'End' ? Number(split.getAttribute('aria-valuemax')) : null;
        if (next === null) return;
        e.preventDefault();
        apply(next);
      }, { signal: this.listeners.signal });
    };
    bindResize(vsplit, 'ArrowLeft', 'ArrowRight', 16, (value) => {
      resizeWidth(value);
      this.safePrefSet('sideWidth', String(this.sideWidth));
    });
    bindResize(hsplit, 'ArrowDown', 'ArrowUp', 4, (value) => {
      setSplit(value);
      this.safePrefSet('statSplit', String(this.statSplit));
    });

    this.win.addEventListener('resize', () => {
      applyWidth();
      this.reportStageRect();
      this.layoutOverlays();
      this.fitWindows();
    }, { signal: this.listeners.signal });
  }

  setSidebarWidth(width: number): void {
    this.sideWidth = clampSidebarWidth(width, this.win.innerWidth || 1280);
    this.sideEl.style.width = `${this.sideWidth}px`;
    this.el('vsplit').setAttribute('aria-valuenow', String(this.sideWidth));
    this.reportStageRect();
    this.layoutOverlays();
    this.fitWindows();
  }

  setSidebarCollapsed(closed: boolean, report = true): void {
    const moveFocus = closed && this.sideEl.contains(this.doc.activeElement);
    this.sideEl.classList.toggle('collapsed', closed);
    this.gameEl.classList.toggle('side-collapsed', closed);
    this.statPaneEl.inert = closed;
    this.chatPaneEl.inert = closed;
    this.cmdBarEl.inert = closed;
    if (closed) {
      const settings = this.maybeEl<HTMLDetailsElement>('player-settings');
      if (settings) settings.open = false;
      if (moveFocus) this.maybeEl('side-toggle')?.focus({ preventScroll: true });
    }
    this.renderSidebarToggle();
    if (report) {
      this.reportStageRect(true);
      this.layoutOverlays();
      this.fitWindows();
    }
  }

  private renderSidebarToggle(): void {
    const toggle = this.maybeEl('side-toggle');
    if (!toggle) return;
    const closed = this.sideEl.classList.contains('collapsed');
    toggle.setAttribute('aria-expanded', String(!closed));
    toggle.title = this.t(closed ? 'sidebarShow' : 'sidebarHide');
    toggle.setAttribute('aria-label', toggle.title);
  }

  private renderFullscreenButton(): void {
    const label = this.t(this.fullscreen ? 'exitFullscreen' : 'fullscreen');
    const btn = this.maybeEl('gtb-fullscreen');
    if (btn) {
      btn.title = label;
      btn.setAttribute('aria-label', label);
      btn.setAttribute('aria-pressed', String(this.fullscreen));
    }
    if (!this.fullscreen) {
      this.maybeEl('game-titlebar')?.classList.remove('fs-reveal');
    }
  }

  private renderSettingsButtons(): void {
    const open = this.settingsOverlay.isOpen;
    const btn = this.maybeEl('gtb-settings');
    if (btn) {
      btn.setAttribute('aria-pressed', String(open));
      btn.title = this.t('settings');
      btn.setAttribute('aria-label', this.t('settings'));
    }
  }

  private isLocaleMenuOpen(): boolean {
    const menu = this.maybeEl('gtb-locale-menu');
    return !!menu && !menu.hidden;
  }

  private closeLocaleMenu(): void {
    const menu = this.maybeEl('gtb-locale-menu');
    const btn = this.maybeEl('gtb-locale');
    if (menu) menu.hidden = true;
    if (btn) btn.setAttribute('aria-expanded', 'false');
  }

  private toggleLocaleMenu(): void {
    const menu = this.maybeEl('gtb-locale-menu');
    const btn = this.maybeEl('gtb-locale');
    if (!menu || !btn) return;
    const nextOpen = menu.hidden;
    menu.hidden = !nextOpen;
    btn.setAttribute('aria-expanded', String(nextOpen));
    if (nextOpen) {
      this.releaseHeldMapKeys();
      this.setStageFocus(false);
    }
  }

  private renderLocaleMenu(): void {
    const btn = this.maybeEl('gtb-locale');
    const menu = this.maybeEl('gtb-locale-menu');
    const info = localeInfo(this.locale);
    if (btn) {
      const lbl = `${this.t('language')} (${info.nativeName})`;
      btn.title = lbl;
      btn.setAttribute('aria-label', lbl);
    }
    if (!menu) return;
    for (const item of menu.querySelectorAll<HTMLButtonElement>('[data-locale]')) {
      const active = item.dataset.locale === this.locale;
      item.setAttribute('aria-checked', String(active));
      item.setAttribute('aria-pressed', String(active));
    }
  }

  private renderChromeLabels(): void {
    const setTip = (id: string, key: NativeTextKey) => {
      const el = this.maybeEl(id);
      if (!el) return;
      const lbl = this.t(key);
      el.title = lbl;
      el.setAttribute('aria-label', lbl);
    };
    setTip('gtb-launcher', 'launcher');
    setTip('gtb-reconnect', 'reconnect');
    setTip('gtb-win-min', 'winMinimize');
    setTip('gtb-win-close', 'winClose');
    setTip('toast-close', 'closeToast');
    const maxBtn = this.maybeEl('gtb-win-max');
    if (maxBtn) {
      const lbl = this.t(this.windowMaximized ? 'winRestore' : 'winMaximize');
      maxBtn.title = lbl;
      maxBtn.setAttribute('aria-label', lbl);
      maxBtn.innerHTML = this.windowMaximized
        ? '<svg viewBox="0 0 12 12" width="11" height="11" fill="none" stroke="currentColor" stroke-width="1.25" aria-hidden="true"><rect x="2" y="3.4" width="6.4" height="6.4" rx=".8"/><path d="M3.8 3.4V2.2h6v6H8.4"/></svg>'
        : '<svg viewBox="0 0 12 12" width="11" height="11" fill="none" stroke="currentColor" stroke-width="1.3" aria-hidden="true"><rect x="2.2" y="2.2" width="7.6" height="7.6" rx="1"/></svg>';
    }
    this.renderLocaleMenu();
    this.renderSettingsButtons();
  }

  toggleSettingsDrawer(section?: SettingsSectionFilter): void {
    this.settingsOverlay.toggle(section);
    this.renderSettingsButtons();
    if (this.settingsOverlay.isOpen) {
      this.releaseHeldMapKeys();
      this.setStageFocus(false);
    }
    this.refreshInputMode();
  }

  private setupFramelessChrome(): void {
    const { signal } = this.listeners;
    // Outer 5px invisible resize strips
    const edges = this.maybeEl('window-resize-edges');
    if (edges) {
      for (const edge of edges.querySelectorAll<HTMLElement>('[data-resize-dir]')) {
        edge.addEventListener('mousedown', (e) => {
          if (e.button !== 0 || this.windowMaximized || this.fullscreen || !this.windowFrameless) return;
          const dir = edge.dataset.resizeDir as ResizeDir | undefined;
          if (!dir) return;
          e.preventDefault();
          this.send({ t: 'native_action', action: 'window_resize', payload: { dir } });
        }, { signal });
      }
    }

    // Game Window 30px custom titlebar drag + double-click maximize + window buttons
    const gtb = this.maybeEl('game-titlebar');
    if (gtb) {
      for (const dragEl of gtb.querySelectorAll<HTMLElement>('[data-drag-region="true"]')) {
        dragEl.addEventListener('mousedown', (e) => {
          if (e.button !== 0) return;
          if ((e.target as Element | null)?.closest('button, input, select, a')) return;
          this.send({ t: 'native_action', action: 'window_drag' });
        }, { signal });
        dragEl.addEventListener('dblclick', (e) => {
          if ((e.target as Element | null)?.closest('button, input, select, a')) return;
          this.send({ t: 'native_action', action: 'window_toggle_maximize' });
        }, { signal });
      }
    }

    this.maybeEl('gtb-win-min')?.addEventListener('click', () => {
      this.send({ t: 'native_action', action: 'window_minimize' });
    }, { signal });
    this.maybeEl('gtb-win-max')?.addEventListener('click', () => {
      this.send({ t: 'native_action', action: 'window_toggle_maximize' });
    }, { signal });
    this.maybeEl('gtb-win-close')?.addEventListener('click', () => {
      this.send({ t: 'native_action', action: 'window_close' });
    }, { signal });
  }

  private toggleFullscreen(): void {
    this.fullscreen = !this.fullscreen;
    this.doc.body.dataset.windowFullscreen = String(this.fullscreen);
    this.renderFullscreenButton();
    this.send({ t: 'native_action', action: 'fullscreen' });
    this.reportStageRect(true);
  }

  private setupHeaderControls(): void {
    const { signal } = this.listeners;
    const openLauncher = () => this.send({ t: 'native_action', action: 'open_launcher_window' });
    const reconnect = () => this.send({ t: 'native_action', action: 'reconnect' });

    this.maybeEl('gtb-launcher')?.addEventListener('click', openLauncher, { signal });
    this.maybeEl('toast-launcher')?.addEventListener('click', openLauncher, { signal });
    this.maybeEl('toast-close')?.addEventListener('click', () => {
      this.cancelRecovery();
      this.hideToast();
    }, { signal });
    this.maybeEl('gtb-reconnect')?.addEventListener('click', () => {
      if (this.checkRebootBeforeRetry()) return;
      this.cancelRecovery();
      reconnect();
    }, { signal });
    this.maybeEl('gtb-fullscreen')?.addEventListener('click', () => this.toggleFullscreen(), { signal });

    // Sidebar toolbar: Center All Windows, Quick Mute, Controls Help (F1).
    this.maybeEl('btn-center-windows')?.addEventListener('click', () => this.centerFloatingWindows(), { signal });
    this.maybeEl('quick-mute')?.addEventListener('click', () => {
      const next = !this.muted;
      this.syncIframeMute(next);
      this.settingsOverlay.applySettingsState({ audio: { muted: next } });
      this.send({ t: 'native_action', action: 'update_settings', payload: { audio: { muted: next } } });
    }, { signal });
    this.maybeEl('help-toggle')?.addEventListener('click', () => {
      if (this.isControlsHelpOpen()) this.closeControlsHelp();
      else this.openControlsHelp();
    }, { signal });
    this.maybeEl('help-close')?.addEventListener('click', () => this.closeControlsHelp(), { signal });
    const helpDialog = this.maybeEl<HTMLDialogElement>('controls-help');
    if (helpDialog) {
      this.resetSummary = bindDiagnosticSummary(helpDialog, () => {
        const settings = this.summarySettingsReady ? this.settingsOverlay.getState() : undefined;
        const audio = settings?.audio;
        return {
          client: 'native', connected: this.connected, fullscreen: this.fullscreen,
          theme: this.doc.documentElement.dataset.theme, width: this.win.innerWidth, density: this.win.devicePixelRatio,
          uiScale: settings?.uiScale, scaling: settings?.render.mapScaling,
          resolution: settings?.render.resolutionScale, preset: settings?.render.preset,
          renderer: this.lastStatus.backend ?? settings?.backends.gpuBackend,
          chatOwnedByGame: this.cmdBarEl.hidden, audio: settings?.backends.audio,
          muted: audio ? this.muted : undefined, master: audio?.master, background: audio?.backgroundAudio,
          music: audio?.music, sfx: audio?.sfx, ambience: audio?.ambience,
        };
      }, signal);
      helpDialog.addEventListener('cancel', (e) => {
        e.preventDefault();
        if (!this.resetSummary?.(true)) this.closeControlsHelp();
      }, { signal });
      helpDialog.addEventListener('click', (e) => {
        if (e.target === helpDialog) this.closeControlsHelp();
      }, { signal });
    }
    this.win.addEventListener('keydown', (e) => {
      if (this.exitConfirmEl || !this.isControlsHelpOpen() || this.composing || isCompositionKey(e)) return;
      if (e.key === 'Escape' || ((e.code === 'F1' || e.key === 'F1') && !e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey)) {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (!e.repeat && !(e.key === 'Escape' && this.resetSummary?.(true))) this.closeControlsHelp();
      }
    }, { capture: true, signal });
    this.renderQuickMuteButton();
    this.renderControlsHelp();
    this.updateCenterWindowsButton();

    // In-game settings ALWAYS opens the WebView SettingsOverlay drawer — NEVER hides WebView to expose egui!
    this.maybeEl('gtb-settings')?.addEventListener('click', () => this.toggleSettingsDrawer('all'), { signal });
    this.maybeEl('gtb-metrics')?.addEventListener('click', () => this.toggleF3Hud(), { signal });

    // In-game titlebar 7-language dropdown popover with classic 文/A icon.
    const localeBtn = this.maybeEl('gtb-locale');
    const localeMenu = this.maybeEl('gtb-locale-menu');
    const localeWrap = this.maybeEl('gtb-locale-wrap');
    if (localeBtn && localeMenu) {
      localeBtn.innerHTML = TRANSLATE_ICON_SVG;
      localeMenu.replaceChildren();
      for (const opt of SUPPORTED_LOCALES) {
        const item = this.doc.createElement('button');
        item.type = 'button';
        item.className = 'gtb-locale-item';
        item.setAttribute('role', 'menuitemradio');
        item.dataset.locale = opt.code;
        item.lang = opt.code;
        const nameEl = this.doc.createElement('span');
        nameEl.className = 'gtb-locale-name';
        nameEl.textContent = opt.nativeName;
        const checkEl = this.doc.createElement('span');
        checkEl.className = 'gtb-locale-check';
        checkEl.setAttribute('aria-hidden', 'true');
        checkEl.textContent = '✓';
        item.append(nameEl, checkEl);
        item.addEventListener('click', () => {
          this.closeLocaleMenu();
          localeBtn.focus();
          this.safePrefSet('locale', opt.code);
          this.applyLocale(opt.code);
          this.send({ t: 'native_action', action: 'update_settings', payload: { locale: opt.code } });
        }, { signal });
        localeMenu.append(item);
      }
      localeBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        this.toggleLocaleMenu();
        if (e.detail === 0 && this.isLocaleMenuOpen()) {
          localeMenu.querySelector<HTMLButtonElement>('[aria-checked=true]')?.focus();
        }
      }, { signal });
      localeWrap?.addEventListener('keydown', (e) => {
        if (isCompositionKey(e) || e.ctrlKey || e.metaKey || e.altKey) return;
        if (!['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(e.key)) return;
        const items = [...localeMenu.querySelectorAll('button')];
        if (!items.length) return;
        e.preventDefault();
        if (!this.isLocaleMenuOpen()) this.toggleLocaleMenu();
        const index = items.findIndex(item => item === this.doc.activeElement);
        const next = e.key === 'Home' ? 0 : e.key === 'End' ? items.length - 1
          : e.key === 'ArrowDown' ? (index + 1) % items.length
          : ((index < 0 ? 0 : index) + items.length - 1) % items.length;
        items[next].focus();
      }, { signal });
      localeWrap?.addEventListener('focusout', (e) => {
        if (e.relatedTarget && !localeWrap.contains(e.relatedTarget as Node)) this.closeLocaleMenu();
      }, { signal });
      this.doc.addEventListener('pointerdown', (e) => {
        if (!this.isLocaleMenuOpen()) return;
        const target = e.target as Node | null;
        if (localeWrap && target && localeWrap.contains(target)) return;
        this.closeLocaleMenu();
      }, { capture: true, signal });
      this.win.addEventListener('keydown', (e) => {
        if (e.key === 'Escape' && !isCompositionKey(e) && this.isLocaleMenuOpen()) {
          e.preventDefault();
          e.stopImmediatePropagation();
          this.closeLocaleMenu();
          localeBtn.focus();
        }
      }, { capture: true, signal });
      this.renderLocaleMenu();
    }

    // Fullscreen top-edge hover reveal for #game-titlebar so users can access actions or exit fullscreen cleanly.
    const hotzone = this.maybeEl('fullscreen-hotzone');
    const titlebar = this.maybeEl('game-titlebar');
    if (hotzone && titlebar) {
      hotzone.addEventListener('mouseenter', () => {
        if (this.fullscreen) titlebar.classList.add('fs-reveal');
      }, { signal });
      titlebar.addEventListener('mouseleave', () => {
        if (this.fullscreen && !this.isLocaleMenuOpen()) titlebar.classList.remove('fs-reveal');
      }, { signal });
    }
  }

  private toggleF3Hud(): void {
    this.f3Visible = !this.f3Visible;
    const check = this.maybeEl<HTMLInputElement>('toggle-f3-check');
    if (check) check.checked = this.f3Visible;
    this.renderPerformanceHud();
    this.send({ t: 'native_action', action: 'toggle_f3', payload: { visible: this.f3Visible } });
  }

  private setupResizeObservers(): void {
    const onResize = () => {
      this.reportStageRect();
      this.layoutOverlays();
      this.fitWindows();
    };
    if (typeof ResizeObserver === 'function') {
      this.resizeObserver = new ResizeObserver(onResize);
      this.resizeObserver.observe(this.stageEl);
    }
    this.win.addEventListener('resize', onResize, { signal: this.listeners.signal });
    this.win.visualViewport?.addEventListener('resize', onResize, { signal: this.listeners.signal });
    this.reportStageRect(true);
  }

  computeStageRect(): StageRectMsg {
    const rect = this.stageEl.getBoundingClientRect();
    const dpr = this.win.devicePixelRatio || 1;
    const left = Number.isFinite(rect.left) ? rect.left : 0;
    const top = Number.isFinite(rect.top) ? rect.top : 0;
    const rawW = rect.width || this.stageEl.clientWidth || 0;
    const rawH = rect.height || this.stageEl.clientHeight || 0;
    const rawVw = this.win.innerWidth || this.doc.documentElement?.clientWidth || 0;
    const rawVh = this.win.innerHeight || this.doc.documentElement?.clientHeight || 0;
    const vw = Number.isFinite(rawVw) && rawVw > 0 ? Math.round(rawVw * 100) / 100 : 0;
    const vh = Number.isFinite(rawVh) && rawVh > 0 ? Math.round(rawVh * 100) / 100 : 0;
    this.stageOrigin = rect.width > 0 && rect.height > 0 ? [left, top] : null;
    const x = Math.round(left);
    const y = Math.round(top);
    const w = Math.max(0, Math.round(rawW));
    const h = Math.max(0, Math.round(rawH));
    return {
      t: 'stage_rect',
      x,
      y,
      w,
      h,
      dpr,
      vw,
      vh,
      physX: Math.round(left * dpr),
      physY: Math.round(top * dpr),
      physW: Math.max(0, Math.round(rawW * dpr)),
      physH: Math.max(0, Math.round(rawH * dpr)),
    };
  }

  reportStageRect(force = false): void {
    const msg = this.computeStageRect();
    const key = `${msg.x},${msg.y},${msg.w},${msg.h},${msg.dpr},${msg.vw ?? 0},${msg.vh ?? 0},${msg.physX},${msg.physY},${msg.physW},${msg.physH}`;
    if (!force && key === this.lastStageRectKey) return;
    this.lastStageRectKey = key;
    this.send(msg);
  }

  focusMap(): void {
    this.viewEl.focus({ preventScroll: true });
    this.setStageFocus(true);
    this.refreshInputMode();
  }

  private setStageFocus(focused: boolean): void {
    // The body accepts map keys before the first map click. In that case
    // moving to chat must still release them even if stageFocused was false.
    if (!focused) this.releaseHeldMapKeys();
    else this.releaseFrameWalk();
    if (this.stageFocused === focused) return;
    this.stageFocused = focused;
    this.send({ t: 'stage_focus', focused });
  }

  private releaseFrameWalk(frame = this.walkFrame): void {
    if (!frame || frame !== this.walkFrame) return;
    this.walkFrame = undefined;
    this.send({ t: 'map_key', kind: 'up', code: 'AltLeft', key: 'Alt', shift: false, ctrl: false, alt: false, repeat: false });
  }

  private releaseHeldMapKeys(): void {
    this.releaseFrameWalk();
    if (!this.heldMapKeys.size) return;
    const entries = [...this.heldMapKeys.entries()];
    this.heldMapKeys.clear();
    for (const [code, key] of entries) {
      this.send({
        t: 'map_key',
        kind: 'up',
        code,
        key,
        shift: false,
        ctrl: false,
        alt: false,
        repeat: false,
      });
    }
  }

  private isEditableTarget(el: Element | null): boolean {
    return !!el?.closest?.('#cmd, input, textarea, select, [contenteditable]:not([contenteditable="false"])');
  }

  private isMapOnlyWindow(w: NativeWindow): boolean {
    return !w.docked && !w.overlay && !this.frameOutput.has(w.frame) &&
      !w.frame.hasAttribute('srcdoc') && !w.frame.hasAttribute('src');
  }

  private isMapOnlyPopupElement(el: Element | null): boolean {
    if (!el || el.closest?.('button, a, input, textarea, select, [contenteditable]:not([contenteditable="false"])')) {
      return false;
    }
    const winEl = el.closest?.<HTMLElement>('.win');
    const id = winEl?.dataset.controlId;
    if (!id) return false;
    const w = this.windows.get(id);
    return !!w && this.isMapOnlyWindow(w);
  }

  private stagePoint(e: Pick<MouseEvent, 'clientX' | 'clientY'>, allowCachedOrigin = false): [number, number] {
    let origin = allowCachedOrigin ? this.stageOrigin : null;
    if (!origin) {
      const rect = this.stageEl.getBoundingClientRect();
      const left = Number.isFinite(rect.left) ? rect.left : 0;
      const top = Number.isFinite(rect.top) ? rect.top : 0;
      if (rect.width > 0 && rect.height > 0) {
        this.stageOrigin = [left, top];
      }
      origin = [left, top];
    }
    const x = e.clientX - origin[0];
    const y = e.clientY - origin[1];
    return [x, y];
  }

  private setupStageInput(): void {
    const { signal } = this.listeners;
    guardShellInput(this.doc, () => this.focusMap());

    // Prevent browser native context menu, middle-click autoscroll, side-button nav, and drag/drop navigation.
    this.doc.addEventListener('contextmenu', (e) => {
      const target = e.target as Element | null;
      if (target?.closest('input, textarea, [contenteditable]')) return;
      e.preventDefault();
    }, { signal });
    this.doc.addEventListener('mousedown', (e) => {
      if (e.button === 1) e.preventDefault();
    }, { signal });
    this.doc.addEventListener('auxclick', (e) => {
      if (e.button >= 1) e.preventDefault();
    }, { signal });
    this.doc.addEventListener('dragover', (e) => {
      e.preventDefault();
    }, { signal });
    this.doc.addEventListener('drop', (e) => {
      e.preventDefault();
    }, { signal });

    // Bubble-phase browser shortcut shield for shell controls stopped by guardShellInput at document.
    this.doc.addEventListener('keydown', (e) => {
      if (e.defaultPrevented || this.composing || isCompositionKey(e)) return;
      if (!isBlockedBrowserShortcut(e)) return;
      const target = (e.composedPath()[0] ?? e.target) as Element | null;
      const inGame = this.mode !== 'launcher' && !!target?.closest?.('#game') && !this.doc.querySelector(BLOCKING_SELECTOR);
      if (inGame && isFunctionKeyCode(e.code, e.key)) return;
      if (target?.closest?.('[data-shell-control]')) e.preventDefault();
    }, { signal });

    // Close right-click verb menu on outside click or Escape.
    this.doc.addEventListener('pointerdown', (e) => this.verbMenu.outside(e.target), { capture: true, signal });
    this.win.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && this.verbMenu.escape()) {
        e.preventDefault();
        e.stopImmediatePropagation();
      }
    }, { capture: true, signal });

    // Transparent #view pointer forwarding -> map_pointer (coalescing raw pointermove per rAF
    // without calling `getBoundingClientRect()` on every high-rate OS pointer event).
    const buildPointerMsg = (
      kind: 'down' | 'up' | 'cancel' | 'move' | 'enter' | 'leave' | 'wheel',
      e: Pick<MouseEvent, 'clientX' | 'clientY' | 'button' | 'buttons' | 'shiftKey' | 'ctrlKey' | 'altKey'> & { deltaX?: number; deltaY?: number },
    ) => {
      const [x, y] = this.stagePoint(e, kind === 'move');
      this.mouse = [Math.floor(x), Math.floor(y)];
      const deltaY = kind === 'wheel' ? (e.deltaY ?? 0) : 0;
      const deltaX = kind === 'wheel' ? (e.deltaX ?? 0) : 0;
      return {
        t: 'map_pointer' as const,
        kind,
        x,
        y,
        button: e.button ?? 0,
        buttons: e.buttons ?? 0,
        deltaY,
        ...(deltaX ? { deltaX } : {}),
        shift: !!e.shiftKey,
        ctrl: !!e.ctrlKey,
        alt: !!e.altKey,
      };
    };

    type PendingMoveRaw = {
      clientX: number;
      clientY: number;
      button: number;
      buttons: number;
      shiftKey: boolean;
      ctrlKey: boolean;
      altKey: boolean;
    };
    let pendingMove: PendingMoveRaw | null = null;
    let moveRaf: number | undefined;
    const flushPendingMove = () => {
      if (moveRaf !== undefined) {
        if (typeof cancelAnimationFrame === 'function') cancelAnimationFrame(moveRaf);
        moveRaf = undefined;
      }
      if (pendingMove) {
        const next = pendingMove;
        pendingMove = null;
        this.send(buildPointerMsg('move', next));
      }
    };
    signal.addEventListener('abort', () => {
      if (moveRaf !== undefined && typeof cancelAnimationFrame === 'function') cancelAnimationFrame(moveRaf);
      moveRaf = undefined;
      pendingMove = null;
    }, { once: true });

    const emitPointer = (kind: 'down' | 'up' | 'cancel' | 'move' | 'enter' | 'leave' | 'wheel', e: MouseEvent | PointerEvent | WheelEvent) => {
      if (kind === 'move') {
        pendingMove = {
          clientX: e.clientX,
          clientY: e.clientY,
          button: e.button ?? 0,
          buttons: e.buttons ?? 0,
          shiftKey: !!e.shiftKey,
          ctrlKey: !!e.ctrlKey,
          altKey: !!e.altKey,
        };
        if (moveRaf === undefined) {
          if (typeof requestAnimationFrame === 'function') {
            moveRaf = requestAnimationFrame(() => {
              moveRaf = undefined;
              if (pendingMove && !signal.aborted) {
                const next = pendingMove;
                pendingMove = null;
                this.send(buildPointerMsg('move', next));
              }
            });
          } else {
            flushPendingMove();
          }
        }
        return;
      }
      if (kind === 'leave') {
        this.stageOrigin = null;
      }
      const msg = buildPointerMsg(kind, e);
      if (kind === 'cancel') {
        if (moveRaf !== undefined && typeof cancelAnimationFrame === 'function') cancelAnimationFrame(moveRaf);
        moveRaf = undefined;
        pendingMove = null;
      } else if (kind === 'down' || kind === 'up' || kind === 'wheel' || kind === 'leave') {
        flushPendingMove();
      }
      this.send(msg);
    };

    this.viewEl.addEventListener('pointerdown', (e) => {
      this.focusMap();
      if (e.button <= 2) {
        try { this.viewEl.setPointerCapture(e.pointerId); } catch { /* jsdom */ }
      }
      emitPointer('down', e);
    }, { signal });
    this.viewEl.addEventListener('pointerup', (e) => {
      try { this.viewEl.releasePointerCapture(e.pointerId); } catch { /* ignore */ }
      emitPointer('up', e);
    }, { signal });
    this.viewEl.addEventListener('pointercancel', (e) => {
      try { this.viewEl.releasePointerCapture(e.pointerId); } catch { /* ignore */ }
      emitPointer('cancel', e);
    }, { signal });
    this.viewEl.addEventListener('pointermove', (e) => emitPointer('move', e), { signal });
    this.viewEl.addEventListener('pointerenter', (e) => emitPointer('enter', e), { signal });
    this.viewEl.addEventListener('pointerleave', (e) => emitPointer('leave', e), { signal });
    this.viewEl.addEventListener('wheel', (e) => {
      e.preventDefault();
      emitPointer('wheel', e);
    }, { passive: false, signal });

    // IME guards (strictly scoped to editable controls so Chinese IME active mode never blocks map hotkeys).
    this.doc.addEventListener('compositionstart', (e) => {
      const target = (e.composedPath()[0] ?? e.target) as Element | null;
      if (!this.isEditableTarget(target)) return;
      this.composing = true;
      this.releaseHeldMapKeys();
    }, { capture: true, signal });
    this.doc.addEventListener('compositionend', () => {
      this.composing = false;
    }, { capture: true, signal });

    // Focus tracking -> stage_focus + input-mode indicator.
    const updateFocusState = (active: Element | null = this.doc.activeElement, windowFocused = this.doc.hasFocus()) => {
      const blocked = this.mode === 'launcher' || this.doc.hidden || !!this.doc.querySelector(BLOCKING_SELECTOR);
      const onStage = !blocked && windowFocused && (
        active === this.viewEl || active === this.stageEl || active === this.doc.body || active === null ||
        this.isMapOnlyPopupElement(active)
      );
      // The delayed parent blur check can run after a focused iframe has
      // already sent Alt. Don't release that same document's new hold.
      if (!this.walkFrame || this.walkFrame !== active || blocked || !windowFocused) this.setStageFocus(onStage);
      this.refreshInputMode(active);
    };

    this.doc.addEventListener('focusin', (e) => updateFocusState(e.target as Element | null), { capture: true, signal });
    this.doc.addEventListener('focusout', (e) => updateFocusState(e.relatedTarget as Element | null), { capture: true, signal });
    this.win.addEventListener('focus', () => updateFocusState(this.doc.activeElement, true), { signal });
    this.win.addEventListener('blur', () => {
      this.composing = false;
      this.releaseHeldMapKeys();
      // Focus moving into an iframe blurs the parent briefly; check activeElement next tick.
      setTimeout(() => {
        const frame = this.doc.activeElement;
        for (const w of this.windows.values()) {
          if (w.frame === frame && !w.box.inert && !this.isMapOnlyWindow(w)) this.floating.focus(w.id);
        }
        updateFocusState(this.doc.activeElement, this.doc.hasFocus());
      }, 0);
    }, { signal });
    this.doc.addEventListener('visibilitychange', () => {
      if (this.doc.hidden) {
        this.composing = false;
        this.setStageFocus(false);
      } else {
        updateFocusState();
      }
    }, { signal });

    // Map keyboard forwarding (composition guard restricted to editable controls; non-editable stage
    // & map-only popups resolve physical e.code even when Chinese IME emits keyCode 229 / Process).
    this.win.addEventListener('keydown', (e) => {
      if (this.mode === 'launcher') return;
      if (e.defaultPrevented) return;
      if (this.doc.hidden || this.doc.querySelector(BLOCKING_SELECTOR)) return;

      const target = (e.composedPath()[0] ?? e.target) as Element | null;
      const editable = this.isEditableTarget(target);
      const inMapOnlyPopup = !editable && this.isMapOnlyPopupElement(target);
      const inControl = !inMapOnlyPopup && (!!target?.closest?.(CONTROL_FOCUS_SELECTOR) || !!target?.closest?.(CHAT_FOCUS_SELECTOR));
      const isIme = this.composing || isCompositionKey(e);
      if (editable || inControl) {
        if (isIme) {
          this.releaseHeldMapKeys();
          return;
        }
      }
      const hasPhysicalCode = typeof e.code === 'string' && e.code.length > 0;
      if (isIme && !hasPhysicalCode) {
        this.releaseHeldMapKeys();
        return;
      }
      if (!isIme && (e.key === 'Unidentified' || e.key === 'Dead') && !hasPhysicalCode) return;

      const fKey = isFunctionKeyCode(e.code, e.key);

      // F11 fullscreen fallback (works even if sidebar has focus, unless shadowed by a game macro).
      if (e.code === 'F11' && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey && !this.macros.has('F11')) {
        e.preventDefault();
        if (!e.repeat) this.toggleFullscreen();
        return;
      }

      // F1 Controls Help fallback (opens cheat sheet when not shadowed by game macros).
      if ((e.code === 'F1' || e.key === 'F1') && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey &&
          !editable && !this.macros.has('F1') && !this.macros.has('ANY')) {
        e.preventDefault();
        if (!e.repeat) this.openControlsHelp();
        return;
      }

      const allowFKeyInControl = fKey && !!target?.closest?.('#cmd, #side, .win');
      if (inControl && !allowFKeyInControl) return;

      if (e.key === 'Tab' && !e.ctrlKey && !e.metaKey && !e.altKey && !isIme && !inMapOnlyPopup) {
        // Don't move focus on a network event. Offer retry on the player's
        // next Tab instead. In a live game preserve down, up and ANY macros.
        if (!this.connected && this.recoveryToast && !e.shiftKey) {
          e.preventDefault();
          this.maybeEl('toast-action')?.focus();
          return;
        }
        if (!macroCommand(this.macros, e, false) && !macroCommand(this.macros, e, true)) return;
      }

      // Local F3 / Alt+F3 HUD toggle in developer mode (bare F3 yields to game macros; Alt+F3 always works as fallback).
      const isF3 = e.code === 'F3' || e.key === 'F3';
      if (isF3 && !e.ctrlKey && !e.metaKey && !e.shiftKey && this.developerMode) {
        const bareF3 = !e.altKey && !this.macros.has('F3') && !this.macros.has('ANY');
        const altF3 = e.altKey && !this.macros.has('ALT+F3');
        if (bareF3 || altF3) {
          e.preventDefault();
          if (!e.repeat) this.toggleF3Hud();
          return;
        }
      }

      const code = e.code || `key:${e.key}`;
      // map_key carries Alt/Ctrl/Shift only. Keep AltGr and OS shortcuts out
      // of direct movement without stealing a game's down or release macro.
      if ((e.metaKey || e.key === 'AltGraph' || e.getModifierState?.('AltGraph')) &&
          /^(?:[WASD]|North|South|East|West|Alt)$/.test(byondKeyName(e)) &&
          !macroCommand(this.macros, e, false, true, true) && !macroCommand(this.macros, e, true, true, true)) return;
      if (PREVENT_DEFAULT_MAP_CODES.has(e.code) || fKey || e.ctrlKey || e.metaKey || (e.altKey && !editable) || (isIme && !editable && !inControl)) e.preventDefault();
      this.heldMapKeys.set(code, e.key);
      this.send({
        t: 'map_key',
        kind: 'down',
        code,
        key: e.key,
        shift: e.shiftKey,
        ctrl: e.ctrlKey,
        alt: e.altKey,
        repeat: e.repeat,
      });
    }, { signal });

    // Global bubble-phase browser-shortcut shield active across ALL modes (Launcher, Settings, Controls, In-Game).
    this.win.addEventListener('keydown', (e) => {
      if (e.defaultPrevented || this.composing || isCompositionKey(e)) return;
      const target = (e.composedPath()[0] ?? e.target) as Element | null;
      const editable = this.isEditableTarget(target);
      if (isBlockedBrowserShortcut(e) || (!editable && isBlockedNonEditableShortcut(e))) e.preventDefault();
    }, { signal });

    this.win.addEventListener('keyup', (e) => {
      const code = e.code || `key:${e.key}`;
      const savedKey = this.heldMapKeys.get(code);
      if (!this.heldMapKeys.delete(code)) return;
      this.send({
        t: 'map_key',
        kind: 'up',
        code,
        key: e.key === 'Process' && savedKey ? savedKey : e.key,
        shift: e.shiftKey,
        ctrl: e.ctrlKey,
        alt: e.altKey,
        repeat: false,
      });
    }, { capture: true, signal });

    // Fallback command bar (#cmd).
    const cmdComposing = bindCommandBar(
      this.cmdEl, line => this.submitLine(line), e => !!macroCommand(this.macros, e, false, false),
      { signal, focus: id => this.focusPanelControl(id) },
    );
    this.cmdEl.addEventListener('input', () => {
      this.historyCursor = this.chatHistory.length;
      this.chatDraft = '';
    }, { signal });
    this.cmdEl.addEventListener('keydown', (e) => {
      if (cmdComposing(e)) return;
      if (!this.inputCommand && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey &&
          (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
        const end = this.chatHistory.length;
        const next = Math.min(end, Math.max(0, this.historyCursor + (e.key === 'ArrowUp' ? -1 : 1)));
        if (next === this.historyCursor) return;
        e.preventDefault();
        if (this.historyCursor === end) this.chatDraft = this.cmdEl.value;
        this.historyCursor = next;
        this.cmdEl.value = next === end ? this.chatDraft : this.chatHistory[next];
        return;
      }
    }, { signal });
  }

  private focusPanelControl(id: 'view' | 'cmd'): void {
    if (this.mode !== 'ingame' || this.doc.querySelector(BLOCKING_SELECTOR)) return;
    if (id === 'view') this.focusMap();
    else if (!this.cmdBarEl.hidden) this.cmdEl.focus({ preventScroll: true });
    else if (this.outEl.style.display !== 'none') this.outEl.focus({ preventScroll: true });
  }

  private canSendLine(): boolean {
    return this.mode === 'ingame' && this.connected && (!this.bridge || this.bridge.connected);
  }

  private refreshSendButton(): void {
    const disabled = !this.canSendLine();
    if (disabled !== this.sendButton.disabled) this.sendButton.disabled = disabled;
  }

  private submitLine(line: string): boolean {
    // The bridge queues most traffic during a reconnect. Never enqueue a chat
    // line or a command for the next world, and leave the unsent draft intact.
    if (!this.canSendLine() || this.doc.querySelector(BLOCKING_SELECTOR)) return false;
    if (this.inputCommand) {
      const sep = this.inputCommand.endsWith(' ') || this.inputCommand.endsWith('"') ? '' : ' ';
      this.runCommand(`${this.inputCommand}${sep}${line}`);
    } else if (this.verbs.includes(line.split(' ', 1)[0])) {
      this.send({ t: 'command', text: line });
    } else {
      this.send({ t: 'command', text: `say ${line}` });
      if (line !== this.chatHistory.at(-1) && line.length <= 4096) {
        this.chatHistory.push(line);
        if (this.chatHistory.length > 50) this.chatHistory.shift();
      }
    }
    this.historyCursor = this.chatHistory.length;
    this.chatDraft = '';
    return true;
  }

  private refreshInputMode(active: Element | null = this.doc.activeElement): void {
    const pill = this.maybeEl('input-mode');
    if (!pill) return;
    const gameMode: 'map' | 'macros' = this.macros.has('ANY') || this.macros.has('ANY+UP') ? 'macros' : 'map';
    if (pill.dataset.gameMode !== gameMode) pill.dataset.gameMode = gameMode;
    const mode: InputMode = this.doc.querySelector(BLOCKING_SELECTOR) ? 'window'
      : active?.closest?.(CHAT_FOCUS_SELECTOR) ? 'chat'
      : this.isMapOnlyPopupElement(active) ? gameMode
      : active?.closest?.(CONTROL_FOCUS_SELECTOR) ? 'window'
      : gameMode;
    const key = mode === 'macros' ? 'mapMacros' : mode;
    const label = text(key);
    if (pill.textContent !== label) pill.textContent = label;
    pill.title = text('inputMode', { mode: label });
    pill.setAttribute('aria-label', pill.title);
  }

  private setupIframeBridge(): void {
    this.win.addEventListener('message', (e) => {
      const from = [...this.windows.values()].find((w) => w.frame.contentWindow === e.source);
      if (!from || !e.data || typeof e.data !== 'object') return;
      const state = this.frameOutput.get(from.frame);

      if ('dmrunReleaseDirections' in e.data) {
        if (e.source && from.selfManaged && state && state.gen === e.data.generation &&
            e.data.dmrunReleaseDirections === true && Object.keys(e.data).length === 2) this.panelKeys.release(state);
        return;
      }
      if ('dmrunWalk' in e.data) {
        if (!e.source || !from.selfManaged || !isIframeWalkMessage(e.data, state?.gen)) return;
        if (!e.data.dmrunWalk) {
          this.releaseFrameWalk(from.frame);
          return;
        }
        // The sandboxed bridge checks its own editable fields and IME. TGUI
        // sends directions via winset; only supply its missing Alt to Rust.
        if (this.walkFrame === from.frame || !this.canSendLine() || this.composing ||
            this.doc.hidden || !this.doc.hasFocus() || this.doc.activeElement !== from.frame ||
            !this.shown(from) || from.frame.inert || from.box.inert || this.doc.querySelector(BLOCKING_SELECTOR)) return;
        // Rust releases held keys on stage_focus(false), so finish that handoff first.
        if (this.stageFocused) this.setStageFocus(false);
        else this.releaseFrameWalk();
        this.walkFrame = from.frame;
        this.send({ t: 'map_key', kind: 'down', code: 'AltLeft', key: 'Alt', shift: false, ctrl: false, alt: true, repeat: false });
        return;
      }

      if (state && e.data.dmrunDocumentLoaded === state.gen) {
        state.ready = true;
        if (from.id === 'tooltip') this.syncTooltipFonts(from);
        this.postBox(from);
        from.frame.contentWindow?.postMessage({ dmrunMuted: this.muted }, '*');
        for (const item of state.queue.splice(0)) {
          from.frame.contentWindow?.postMessage({ dmrunOutput: item, generation: state.gen }, '*');
        }
        if (from.docked === 'stat') {
          state.dockReady = true;
          this.showDocked(from);
        }
        this.focusWindowIfRequested(from);
        return;
      }

      if (e.data.generation !== undefined && e.data.generation !== state?.gen) return;

      if (e.data.dmrunEscape === true && state && e.data.generation === state.gen && from.overlay && this.shown(from) &&
          !this.doc.querySelector(BLOCKING_SELECTOR)) {
        const macro = this.macros.get('ESCAPE');
        if (macro) {
          this.runCommand(macro.command, 'Escape');
        } else {
          this.send({ t: 'map_key', kind: 'down', code: 'Escape', key: 'Escape', shift: false, ctrl: false, alt: false, repeat: false });
          this.send({ t: 'map_key', kind: 'up', code: 'Escape', key: 'Escape', shift: false, ctrl: false, alt: false, repeat: false });
        }
      }

      if (isIframeHotkeyPayload(e.data.dmrunHotkey) && state && e.data.generation === state.gen &&
          this.mode !== 'launcher' && !this.composing && !this.doc.hidden &&
          !this.doc.querySelector(BLOCKING_SELECTOR)) {
        const hk = e.data.dmrunHotkey;
        if (hk.code === 'F11' && !hk.ctrl && !hk.alt && !hk.shift && !this.macros.has('F11')) {
          if (hk.kind === 'down' && !hk.repeat) this.toggleFullscreen();
        } else if ((hk.code === 'F3' || hk.key === 'F3') && !hk.ctrl && !hk.shift && this.developerMode &&
            ((!hk.alt && !this.macros.has('F3') && !this.macros.has('ANY')) ||
             (hk.alt && !this.macros.has('ALT+F3')))) {
          if (hk.kind === 'down' && !hk.repeat) this.toggleF3Hud();
        } else {
          if (hk.kind === 'down') this.heldMapKeys.set(hk.code, hk.key);
          else this.heldMapKeys.delete(hk.code);
          this.send({
            t: 'map_key',
            kind: hk.kind,
            code: hk.code,
            key: hk.key,
            shift: !!hk.shift,
            ctrl: !!hk.ctrl,
            alt: !!hk.alt,
            repeat: !!hk.repeat,
          });
        }
      }

      if (e.data.dmrunFocus === true && state && e.data.generation === state.gen && !from.box.inert) {
        this.floating.focus(from.id);
      }

      if ('dmrunDragZone' in e.data && isDragZonePayload(e.data.dmrunDragZone) && state && e.data.generation === state.gen &&
          from.selfManaged && !from.docked && !from.overlay && !from.utility) {
        this.updateWindowDragStrip(from, e.data.dmrunDragZone);
      }

      if (isIframeDragStartPayload(e.data.dmrunDragStart) && state && e.data.generation === state.gen &&
          from.selfManaged && !from.docked && !from.overlay && !from.utility && !from.box.inert && this.shown(from)) {
        this.startIframeDrag(from, state, e.data.dmrunDragStart);
      }

      if (isIframeDragMovePayload(e.data.dmrunDragMove) && state && e.data.generation === state.gen &&
          this.activeIframeDrag?.windowId === from.id) {
        const move = e.data.dmrunDragMove;
        if (typeof move.dx === 'number' && typeof move.dy === 'number') {
          this.activeIframeDrag.moveByDelta(move.dx, move.dy);
        } else if (typeof move.clientX === 'number' && typeof move.clientY === 'number') {
          this.activeIframeDrag.moveByIframeClient(move.clientX, move.clientY, move.seq);
        }
      }

      if (e.data.dmrunDragCancel && state && e.data.generation === state.gen && this.activeIframeDrag?.windowId === from.id) {
        const cancel = typeof e.data.dmrunDragCancel === 'object' ? e.data.dmrunDragCancel : null;
        const notify = !!cancel?.notify;
        if (notify && typeof cancel?.dx === 'number' && Number.isFinite(cancel.dx) &&
            typeof cancel?.dy === 'number' && Number.isFinite(cancel.dy)) {
          this.activeIframeDrag.moveByDelta(cancel.dx, cancel.dy);
        }
        this.activeIframeDrag.stop(notify);
      }

      if (from.docked === 'chat' && state && e.data.generation === state.gen && typeof e.data.dmrunCommandInput === 'boolean') {
        from.providesInput = e.data.dmrunCommandInput;
        this.updateCommandBar();
      }

      if (from.docked && state && e.data.generation === state.gen && isDockedBrowserReadyMessage(e.data)) {
        state.dockReady = true;
        this.showDocked(from);
      }

      const href = e.data.dmrunTopic;
      if (typeof href === 'string') {
        this.send({ t: 'topic', href, window: from.id });
      }

      const call = e.data.dmrunCall;
      if (typeof call === 'string' && e.data.generation === state?.gen) {
        this.windowCall(from, call, e.data.geometrySequence);
      }

      if (isSubMapSyncPayload(e.data.dmrunSubmap) && e.data.generation === state?.gen) {
        this.applySubMapSync(from, e.data.dmrunSubmap);
      }

      const lg = e.data.dmrunLog;
      if (lg && typeof lg.text === 'string') {
        (lg.level === 'error' ? console.error : lg.level === 'warn' ? console.warn : console.log)(`[${from.id}] ${lg.text}`);
      }

      const st = e.data.dmrunStorage;
      if (st && typeof st.id === 'number') {
        from.frame.contentWindow?.postMessage(
          { dmrunStorageReply: { id: st.id, value: this.handleStorage(st) }, generation: state?.gen },
          '*',
        );
      }
    }, { signal: this.listeners.signal });
  }

  // ---------- Skin & fonts ----------

  private tooltipFontCss(): string {
    const origin = typeof location !== 'undefined' ? location.origin : 'http://127.0.0.1';
    return `${tooltipFontFaces(origin)}\n:where(body){${this.tooltipFontDefaults}}\n:where(#wrap.wrap) > .content[id="content"]{${this.tooltipFontFamily}}`;
  }

  private syncTooltipFonts(w = this.findWindow('tooltip')): void {
    if (!w) return;
    const state = this.frameOutput.get(w.frame);
    if (state?.ready) {
      w.frame.contentWindow?.postMessage({ dmrunTooltipFonts: this.tooltipFontCss(), generation: state.gen }, '*');
    }
  }

  private fontsReady = (): void => {
    this.syncTooltipFonts();
  };

  private sanitizeOutput(html: string, onTopic: (href: string) => void = () => {}): DocumentFragment {
    return sanitize(html, onTopic, { allowStyle: true, classes: this.skinClasses, cacheScope: this.cacheScope });
  }

  private async loadSkinFromLoopback(rev: number): Promise<void> {
    if (rev < this.skinRevision) return;
    this.skinRevision = rev;
    try {
      const response = await fetch(serverPath(rev ? `/skin?v=${rev}` : '/skin'), { cache: 'no-cache' });
      if (!response.ok) return;
      const skin = (await response.json()) as Skin;
      if (this.skinRevision === rev) this.installSkin(skin);
    } catch {
      // Native host may push updated skin directly over WS.
    }
  }

  installSkin(skin: Skin): void {
    const firstSkin = this.skin === null;
    this.skin = skin;
    if (this.skinWindows) this.skinWindows.replace(skin);
    else this.skinWindows = new SkinWindows(skin, (command) => this.runCommand(command), this.floating, () => this.updateCommandBar());

    const maps = Object.entries(skin.windows).flatMap(([winName, w]) =>
      w.elems.filter((e) => e.type?.toUpperCase() === 'MAP').map((e) => ({ winName, elem: e })));
    const chosen = maps.find(({ elem }) => skinFlag(elem['is-default'], false))
      ?? maps.find(({ elem }) => elem.style) ?? maps[0];
    const map = chosen?.elem;
    this.mainMapId = map?.id.toLowerCase() ?? 'map';
    this.mainMapQualifiedId = chosen
      ? (this.mainMapId.startsWith(chosen.winName.toLowerCase() + '.')
        ? this.mainMapId
        : `${chosen.winName.toLowerCase()}.${this.mainMapId}`)
      : 'map';

    const family = map?.['font-family'];
    const familyCss = family && (/^[\w-]+$/.test(family) || family.includes(',') ? family : JSON.stringify(family));
    this.tooltipFontFamily = familyCss ? safeStyle(`font-family:${familyCss}`) : '';
    const defaults = safeStyle([
      familyCss && `font-family:${familyCss}`,
      map?.['font-size'] && `font-size:${/^\d+(?:\.\d+)?$/.test(map['font-size']) ? map['font-size'] + 'pt' : map['font-size']}`,
    ].filter(Boolean).join(';'));
    this.tooltipFontDefaults = defaults;
    this.skinClasses = new Set();

    const rules = map?.style ?? '';
    const css = (defaults ? `#maptext{${defaults}}\n` : '') + maptextStyle(rules, '#maptext', this.skinClasses);
    this.skinStyle?.remove();
    this.skinStyle = undefined;
    if (css) {
      this.skinStyle = this.doc.createElement('style');
      this.skinStyle.textContent = `${css}\n${maptextStyle(rules, '#out')}`;
      this.doc.head.append(this.skinStyle);
    }

    const resourceUrl = (path: string) => serverPath(`/rsc/${path.split('/').map(encodeURIComponent).join('/')}`);
    const fonts = new Set(skin.fonts ?? []);
    this.declaredFonts = skinFontFaces(rules);
    const aliases = new Map<string, string[]>();
    for (const { family: faceFamily, file } of this.declaredFonts) {
      if (file.startsWith('browse/')) continue;
      const path = fonts.has(file) ? file : [...fonts].find((p) => p.endsWith('/' + file)) ?? file;
      const list = aliases.get(path) ?? [];
      list.push(faceFamily);
      aliases.set(path, list);
      fonts.add(path);
    }
    this.skinFontsReady = Promise.all([...fonts].map((path) =>
      loadFonts([path], resourceUrl, this.fontsReady, aliases.get(path))));
    this.syncTooltipFonts();

    this.mapControls.clear();
    for (const c of mapOverlayControls(skin)) {
      this.mapControls.set(c.id.toLowerCase(), c);
    }
    this.browserControlAliases = skinBrowserAliases(skin, this.mapControls);
    this.controlDefaults = skinControlDefaults(skin, this.browserControlAliases);
    if (firstSkin) {
      const input = this.controlDefaults.get('inputwindow.input') ?? this.controlDefaults.get('input');
      if (input) this.winset('input', input, false);
    }

    // Reconcile any existing windows with updated skin overlay/dock classifications.
    for (const [id, w] of this.windows) {
      const control = this.mapControls.get(id);
      if (w.overlay) {
        if (!control) {
          this.closeWindow(id);
          continue;
        }
        w.overlay = control;
        this.show(w, this.visibleControl(id) ?? control.visible);
      } else if (control && !w.docked) {
        this.upgradeWindowToOverlay(w, control);
      }
    }

    this.layoutOverlays();
    this.macroState = loadSkinMacros(skin);
    this.refreshMacros();
    this.renderSkinActionButtons();
  }

  private lastSkinActionsKey = '';

  private renderSkinActionButtons(): void {
    const bar = this.maybeEl('skin-actions');
    if (!bar) return;
    const buttons = skinTopActionButtons(this.skin, this.controlOverrides);
    const key = JSON.stringify(buttons);
    if (key === this.lastSkinActionsKey) return;
    this.lastSkinActionsKey = key;
    bar.replaceChildren(...buttons.map((btn) => {
      const el = this.doc.createElement('button');
      el.type = 'button';
      el.className = 'skin-action-btn';
      el.textContent = btn.label;
      el.dataset.skinActionId = btn.qualifiedId;
      el.dataset.skinCommand = btn.command;
      el.setAttribute('aria-pressed', btn.isChecked ? 'true' : 'false');
      if (btn.tooltip) el.title = btn.tooltip;
      if (btn.backgroundColor) el.style.backgroundColor = btn.backgroundColor;
      if (btn.textColor) el.style.color = btn.textColor;
      el.addEventListener('click', () => {
        this.runCommand(btn.command);
        if (this.doc.activeElement === el) {
          el.blur();
          this.focusMap();
        }
      });
      return el;
    }));
  }

  private upgradeWindowToOverlay(w: NativeWindow, control: MapControl): void {
    this.panelKeys.release(this.frameOutput.get(w.frame));
    this.releaseFrameWalk(w.frame);
    this.floating.unregister(w.id);
    w.restoreButton?.remove();
    w.restoreButton = undefined;
    w.box.querySelector('.win-bar')?.remove();
    w.box.className = 'overlay';
    w.box.style.display = '';
    w.frame.style.width = '';
    w.frame.style.height = '';
    w.overlay = control;
    w.selfManaged = false;
    w.keep = true;
    this.overlaysEl.append(w.box);
    this.layoutOverlays();
    this.show(w, this.visibleControl(w.id) ?? control.visible);
  }

  private refreshMacros(): void {
    this.macros.clear();
    for (const [name, macro] of activeSkinMacros(this.macroState)) this.macros.set(name, macro);
    this.refreshInputMode();
  }

  private isMainMap(control: string): boolean {
    const id = control.replace(/^:+/, '').toLowerCase();
    return id === 'map' || id === this.mainMapId || id === this.mainMapQualifiedId || id.endsWith('.' + this.mainMapId);
  }

  private controlProps(id: string): Record<string, string> | undefined {
    const base = this.controlDefaults.get(id);
    const live = this.controlOverrides.get(id);
    return live ? { ...base, ...live } : base;
  }

  private visibleControl(id: string): boolean | undefined {
    const live = this.controlVisible.get(id);
    if (live !== undefined) return live;
    // SPLURT opens its initially hidden statbrowser via browse alone.
    const value = id === 'statbrowser' ? undefined : this.controlDefaults.get(id)?.['is-visible'];
    return value === undefined ? undefined : skinFlag(value, true);
  }

  private browserControlId(control: string): string {
    const lower = control.toLowerCase();
    const declared = this.browserControlAliases.get(lower);
    if (declared) return declared;
    if (this.windows.has(lower)) return lower;
    const name = lower.replace(/\.browser$/, '');
    const parent = this.browserControlAliases.get(name);
    if (parent) return parent;
    const leaf = name.split('.').at(-1)!;
    if (this.windows.has(name)) return name;
    if (this.windows.has(leaf) || this.mapControls.has(leaf) || dockedBrowserPanel(leaf, this.skin)) return leaf;
    return name;
  }

  findWindow(control: string): NativeWindow | undefined {
    return this.windows.get(this.browserControlId(control.split(':')[0]));
  }

  private isUtilityBrowser(props: Record<string, string>, frameless: boolean): boolean {
    const inMap = props.parent?.toLowerCase() === 'mapwindow';
    const width = (inMap && this.stageEl.clientWidth) || this.win.innerWidth || 1280;
    const height = (inMap && this.stageEl.clientHeight) || this.win.innerHeight || 720;
    return hiddenBrowserGeometry(props, width, height, frameless);
  }

  // ---------- Browser windows, overlays, docked panels ----------

  createOverlay(id: string, control: MapControl): NativeWindow {
    const box = this.doc.createElement('div');
    box.className = 'overlay';
    box.dataset.controlId = id;
    const frame = this.doc.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-scripts allow-modals');
    labelControl(frame, id === 'statbrowser' ? 'stat' : 'chat');
    box.append(frame);
    this.overlaysEl.append(box);
    const w: NativeWindow = { id, box, frame, keep: true, overlay: control };
    this.windows.set(id, w);
    this.layoutOverlays();
    return w;
  }

  layoutOverlays(): void {
    const stageW = this.stageEl.clientWidth || Math.round(this.stageEl.getBoundingClientRect().width);
    const stageH = this.stageEl.clientHeight || Math.round(this.stageEl.getBoundingClientRect().height);
    for (const w of this.windows.values()) {
      if (!w.overlay) continue;
      const [x, y, width, height] = controlBox(w.overlay, stageW, stageH, this.controlOverrides.get(w.id));
      Object.assign(w.box.style, floatingPosition(x, y), { width: `${width}px`, height: `${height}px` });
      this.postBox(w);
      this.syncSubMaps(w);
      const covering = stageW > 0 && stageH > 0 && x <= 0 && y <= 0 && x + width >= stageW && y + height >= stageH;
      w.box.classList.toggle(
        'overlay-blur',
        covering && this.shown(w) && this.connected && (w.id === 'escape_menu' || !!w.overlay.transparent),
      );
    }
  }

  createDocked(id: string, docked: 'stat' | 'chat'): NativeWindow {
    const box = this.doc.createElement('div');
    // Keep docked iframes laid out under `.win-hidden` (never `display: none`) so
    // WebKitGTK inherits the parent DPI page-zoom factor when revealed.
    box.className = `docked docked-${docked} win-hidden`;
    box.dataset.controlId = id;
    const frame = this.doc.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-scripts allow-modals');
    if (docked === 'chat') frame.allow = 'focus-without-user-activation *';
    labelControl(frame, 'windowContentNamed', { name: id });
    box.append(frame);
    (docked === 'stat' ? this.verbsEl : this.outEl).before(box);
    const w: NativeWindow = { id, box, frame, docked, wantFocus: skinFlag(this.controlProps(id)?.focus, false) };
    this.windows.set(id, w);
    return w;
  }

  createWindow(id: string, title: string, titlebar: boolean, props: Record<string, string> = {}, selfManaged = false, visible = true): NativeWindow {
    const box = this.doc.createElement('div');
    box.className = titlebar ? 'win framed' : 'win';
    box.dataset.controlId = id;
    const frame = this.doc.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-scripts allow-modals');
    if (selfManaged) frame.allow = 'focus-without-user-activation *';
    const w: NativeWindow = { id, box, frame, selfManaged, wantFocus: skinFlag(props.focus, false) };
    if (props['is-disabled'] !== undefined) w.disabled = skinFlag(props['is-disabled'], false);
    if (!visible) box.classList.add('win-hidden');
    this.updateWindowInput(w, visible);
    box.tabIndex = -1;
    const options = skinWindowOptions(props);
    w.canClose = options.canClose;
    if (titlebar) {
      const bar = this.doc.createElement('div');
      bar.className = 'win-bar';
      bar.append(this.doc.createElement('span'));
      w.minimizeButton = windowButton('−', 'windowMinimize', () => this.floating.minimize(id));
      w.closeButton = windowButton('×', 'windowClose', () => this.closeWindow(id, true));
      w.minimizeButton.hidden = !options.canMinimize;
      w.closeButton.hidden = !options.canClose;
      bar.append(windowButton('+', 'windowRecenter', () => this.centerWindow(w)), w.minimizeButton, w.closeButton);
      box.append(bar);
    }
    this.titleWindow(w, title);
    frame.addEventListener('focus', () => { if (!box.inert) this.floating.focus(id); });
    box.append(frame);
    this.doc.body.append(box);
    this.windows.set(id, w);
    this.registerWindow(w, props);
    if (options.minimized) this.floating.minimize(id);
    return w;
  }

  browse(options: string, html: string): void {
    const p = parseParams(options);
    const id = this.browserControlId(p.window || 'browser');
    if (!html) {
      this.closeWindow(id);
      return;
    }
    // asset_cache's arrival confirmation probe: reply immediately.
    const probe = html.match(/byond:\/\/\?asset_cache_confirm_arrival=(\d+)/);
    if (probe) {
      this.send({ t: 'topic', href: `?asset_cache_confirm_arrival=${probe[1]}`, window: id });
      return;
    }
    const dock = dockedBrowserPanel(id, this.skin);
    if (dock) {
      const w = this.windows.get(id) ?? this.createDocked(id, dock);
      this.setWindowHtml(w, html);
      return;
    }
    const control = this.mapControls.get(id);
    if (control) {
      const w = this.windows.get(id) ?? this.createOverlay(id, control);
      w.wantFocus ??= skinFlag(this.controlProps(id)?.focus, false);
      w.utility = hiddenBrowserGeometry({ size: control.size.join('x') }, this.win.innerWidth || 1280, this.win.innerHeight || 720, false);
      this.setWindowHtml(w, html);
      this.show(w, this.visibleControl(id) ?? control.visible);
      return;
    }
    const saved = this.controlProps(id);
    const tgui = Boolean(p.file) || id.startsWith('tgui-window-');
    const assetCache = id === 'asset_cache_browser';
    if (!tgui && !assetCache && p.display !== '0') {
      const redir = extractExternalRedirect(html);
      if (redir) {
        this.send({ t: 'open_external', url: redir.url });
        this.closeWindow(id);
        return;
      }
    }
    const size = p.size || saved?.size || (tgui ? '400x600' : '400x300');
    const props: Record<string, string> = { ...saved, ...p, size };
    const frameless = assetCache || tgui || !skinWindowOptions(props).titlebar ||
      (saved?.type?.toLowerCase() === 'browser' && props.titlebar === undefined);
    const utility = assetCache || this.isUtilityBrowser(props, frameless && !tgui);
    const visible = !assetCache && p.display !== '0' && skinFlag(p['is-visible'], this.visibleControl(id) ?? !tgui);
    const existing = this.windows.get(id);
    const wasShown = existing ? this.shown(existing) : false;
    const w = existing ?? this.createWindow(id, p.title || id, !frameless && !utility, props, tgui, false);
    w.utility = utility;
    if (p.focus !== undefined) w.wantFocus = !w.utility && skinFlag(p.focus, false);
    if (tgui && !w.selfManaged) {
      this.floating.restore(id);
      w.box.querySelector('.win-bar')?.remove();
      w.box.classList.remove('framed');
      w.minimizeButton = undefined;
      w.closeButton = undefined;
      w.selfManaged = true;
      w.frame.allow = 'focus-without-user-activation *';
      this.registerWindow(w, props);
    }
    if (tgui || frameless || !visible || utility) w.keep = true;
    if (w.browseSize !== size) {
      w.browseSize = size;
      const [sw, sh] = size.split('x').map(Number);
      this.resizeWindow(w, sw, sh);
    }
    if (p.title !== undefined) this.titleWindow(w, p.title);
    if (props.pos && !w.placed && !utility) {
      this.setBrowserBounds(w, { pos: props.pos }, props.parent);
    } else if (!w.placed && visible && !utility) {
      this.centerWindow(w);
    }
    this.setWindowHtml(w, html);
    this.show(w, visible);
    if (!wasShown && visible && !w.docked && !w.overlay && !w.utility && !w.box.inert && props.focus === undefined) {
      w.wantFocus = true;
      this.focusWindowIfRequested(w);
    }
  }

  private setWindowHtml(w: NativeWindow, html: string): void {
    if (this.activeIframeDrag?.windowId === w.id) this.activeIframeDrag.stop(false);
    const oldFrame = w.frame;
    this.panelKeys.release(this.frameOutput.get(oldFrame));
    this.releaseFrameWalk(oldFrame);
    const prev = this.frameOutput.get(oldFrame);
    if (prev?.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(prev.commitRaf);
    }
    const hadFocus = this.doc.activeElement === oldFrame;
    const geometry = this.browserBox(w);
    const gen = (prev?.gen ?? 0) + 1;
    const state: FrameState = {
      gen,
      ready: false,
      dockReady: prev?.dockReady ?? false,
      queue: [],
      geometrySequence: 0,
      geometryRevision: 0,
    };

    // Replace the <iframe> element on reloads so an in-flight opaque-origin
    // about:srcdoc navigation in Chromium / WebView2 cannot commit over or
    // suppress the newer document (e.g. back-to-back refresh_tgui +
    // stat_panel.initialize() browse packets during initial flush or reconnect).
    const replacing = prev !== undefined || oldFrame.hasAttribute('srcdoc') || oldFrame.hasAttribute('src');
    const frame = replacing
      ? createReplacementFrame(
          this.doc,
          oldFrame,
          !w.docked && !w.overlay
            ? () => { if (!w.box.inert) this.floating.focus(w.id); }
            : undefined,
        )
      : oldFrame;
    if (replacing) {
      if (w.overlay) labelControl(frame, w.id === 'statbrowser' ? 'stat' : 'chat');
      else if (w.docked) labelControl(frame, 'windowContentNamed', { name: w.id });
      else if (w.title) labelControl(frame, 'windowContentNamed', { name: w.title });
      else labelControl(frame, 'windowContent');
      this.frameOutput.delete(oldFrame);
      w.frame = frame;
      if (w.dragStrip) w.dragStrip.style.display = 'none';
      if (hadFocus) w.wantFocus = true;
      for (const [mapId, m] of this.subMaps) {
        if (m.parent === w.id) {
          m.canvas.remove();
          this.subMaps.delete(mapId);
        }
      }
    }
    this.frameOutput.set(frame, state);
    this.updateWindowInput(w, this.shown(w));

    const mountReplacement = () => {
      if (!replacing) return;
      if (oldFrame.parentNode) oldFrame.replaceWith(frame);
      else w.box.append(frame);
    };

    const ext = !w.selfManaged && !w.docked && !w.overlay
      ? extractExternalIframe(html, this.win.location?.protocol === 'https:')
      : null;
    const bar = w.box.querySelector('.win-bar');
    bar?.querySelector('.dmrun-ext-link')?.remove();
    if (ext) {
      if (ext.title) this.titleWindow(w, ext.title);
      const crossOrigin = typeof location === 'undefined' || new URL(ext.url).origin !== location.origin;
      const sandbox = crossOrigin
        ? 'allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox'
        : 'allow-scripts allow-forms allow-popups';
      if (frame.getAttribute('sandbox') !== sandbox) frame.setAttribute('sandbox', sandbox);
      if (frame.hasAttribute('srcdoc')) frame.removeAttribute('srcdoc');
      mountReplacement();
      frame.src = ext.url;
      if (bar) {
        const openTab = this.doc.createElement('button');
        openTab.type = 'button';
        openTab.className = 'dmrun-ext-link';
        openTab.textContent = '↗';
        openTab.title = ext.url;
        openTab.setAttribute('aria-label', ext.url);
        openTab.onclick = () => this.send({ t: 'open_external', url: ext.url });
        bar.append(openTab);
      }
      return;
    }

    const sandbox = 'allow-scripts allow-modals';
    if (frame.getAttribute('sandbox') !== sandbox) frame.setAttribute('sandbox', sandbox);
    if (frame.hasAttribute('src')) frame.removeAttribute('src');
    const audio = `<script>(${installFrameMute.toString()})(${this.muted})</script>`;
    const ids = w.selfManaged
      ? [w.id, `${w.id}.browser`, ...[...this.browserControlAliases].filter(([, id]) => id === w.id).map(([alias]) => alias)]
      : undefined;
    const tooltipCss = w.id === 'tooltip' ? this.tooltipFontCss() : undefined;
    // Attach the replacement iframe to the live DOM before assigning `srcdoc`
    // so Chromium/WebView2/WebKit never aborts or stalls a detached `about:srcdoc` load.
    mountReplacement();
    frame.srcdoc = prepareDocument(html + audio, w, gen, this.cacheScope, geometry, ids, tooltipCss);
  }

  output(control: string, content: string, single?: true): void {
    const func = control.split(':')[1] ?? '';
    const w = this.findWindow(control);
    if (func) {
      if (!w) return;
      const item: FrameOutput = { func, text: content, ...(single && { single }) };
      const state = this.frameOutput.get(w.frame);
      if (state && !state.ready) {
        state.queue.push(item);
        return;
      }
      w.frame.contentWindow?.postMessage({ dmrunOutput: item, generation: state?.gen }, '*');
    } else if (!w) {
      this.print(content);
    }
  }

  print(html: string, muted = false): void {
    const div = this.doc.createElement('div');
    div.append(this.sanitizeOutput(html, (href) => this.send({ t: 'topic', href })));
    if (muted) div.className = 'muted';
    this.appendChat(div);
  }

  private updateFramelessActions(id = this.floating.activeId): void {
    let w = id ? this.windows.get(id) : undefined;
    if (w?.box.inert) {
      w = undefined;
      let top = -Infinity;
      for (const candidate of this.windows.values()) {
        const z = this.floating.getZIndex(candidate.id);
        if (!candidate.box.inert && z !== undefined && z > top) {
          w = candidate;
          top = z;
        }
      }
    }
    const bar = this.maybeEl('frameless-actions');
    const center = this.maybeEl<HTMLButtonElement>('frameless-center');
    const minimize = this.maybeEl<HTMLButtonElement>('frameless-minimize');
    const close = this.maybeEl<HTMLButtonElement>('frameless-close');
    this.updateCenterWindowsButton();
    if (!bar || !center || !minimize || !close) return;

    bar.hidden = !w || !!w.minimizeButton;
    if (bar.hidden || !w) {
      center.onclick = minimize.onclick = close.onclick = null;
      return;
    }
    const titleEl = this.maybeEl('frameless-title');
    if (titleEl) titleEl.textContent = w.title || w.id;
    center.onclick = () => this.centerWindow(w!);
    minimize.hidden = !this.floating.canMinimize(w.id, true);
    minimize.onclick = () => {
      const hadFocus = this.doc.activeElement === minimize;
      if (this.floating.minimize(w!.id, true) && hadFocus) w!.restoreButton?.focus({ preventScroll: true });
    };
    close.hidden = !!w.selfManaged || !w.canClose;
    close.onclick = close.hidden ? null : () => {
      const hadFocus = this.doc.activeElement === close;
      this.closeWindow(w!.id, true);
      if (hadFocus) this.focusMap();
    };
  }

  private titleWindow(w: NativeWindow, title: string): void {
    w.title = title;
    const label = w.box.querySelector('.win-bar')?.querySelector('span');
    if (label) label.textContent = title;
    if (title) labelControl(w.frame, 'windowContentNamed', { name: title });
    else labelControl(w.frame, 'windowContent');
    if (w.restoreButton) nameRestoreButton(w.restoreButton, title || w.id);
    if (this.floating.activeId === w.id) this.updateFramelessActions(w.id);
  }

  private registerWindow(w: NativeWindow, props: Record<string, string>): void {
    const { id, box, frame } = w;
    const titlebar = box.querySelector<HTMLElement>('.win-bar') ?? undefined;
    const { canResize, canMinimize } = skinWindowOptions(props);
    w.chrome = w.selfManaged ? undefined : { width: box.offsetWidth - frame.offsetWidth, height: box.offsetHeight - frame.offsetHeight };
    const bounds = this.floating.getPreferredBounds(id) ??
      { x: box.offsetLeft, y: box.offsetTop, width: box.offsetWidth, height: box.offsetHeight };
    this.floating.register(id, bounds, {
      box,
      titlebar,
      canResize,
      canMinimize,
      selfManaged: w.selfManaged,
      fitViewport: true,
      visible: this.shown(w),
      applyBounds: (b) => this.applyWindowBounds(w, b),
      onMinimizedChange: (minimized, hadFocus) => {
        if (minimized) {
          if (this.activeIframeDrag?.windowId === id) this.activeIframeDrag.stop(true);
          w.restoreButton = windowRestoreButton(w.title || id, () => {
            if (this.floating.restore(id)) {
              if (this.isMapOnlyWindow(w)) this.focusMap();
              else w.frame.focus();
            }
          });
          if (hadFocus) w.restoreButton.focus({ preventScroll: true });
        } else {
          w.restoreButton?.remove();
          w.restoreButton = undefined;
        }
        this.updateCenterWindowsButton();
      },
    });
    this.updateCenterWindowsButton();
  }

  private applyWindowBounds(w: NativeWindow, bounds: WindowBounds): void {
    Object.assign(w.box.style, floatingPosition(bounds.x, bounds.y));
    w.frame.style.width = Math.max(0, bounds.width - (w.chrome?.width ?? 0)) + 'px';
    w.frame.style.height = Math.max(0, bounds.height - (w.chrome?.height ?? 0)) + 'px';
    this.syncSubMaps(w);
    if (this.activeIframeDrag?.windowId === w.id) return;
    this.postBox(w);
    if (w.selfManaged) {
      const state = this.frameOutput.get(w.frame);
      if (state && typeof requestAnimationFrame === 'function') {
        if (state.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
          cancelAnimationFrame(state.commitRaf);
        }
        const gen = state.gen;
        state.commitRaf = requestAnimationFrame(() => {
          if (this.listeners.signal.aborted) return;
          const cur = this.frameOutput.get(w.frame);
          if (!cur || cur.gen !== gen) return;
          cur.commitRaf = undefined;
          w.frame.contentWindow?.postMessage({
            dmrunBoxCommitted: this.browserBox(w),
            generation: cur.gen,
            geometrySequence: cur.geometrySequence,
            geometryRevision: cur.geometryRevision,
          }, '*');
        });
      }
    }
  }

  private startIframeDrag(w: NativeWindow, state: FrameState, payload: IframeDragStartPayload): void {
    this.activeIframeDrag?.stop(true);
    if (state.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(state.commitRaf);
      state.commitRaf = undefined;
    }
    this.floating.focus(w.id);
    const initialBox = this.browserBox(w);
    const bounds = this.floating.getBounds(w.id);
    const gen = state.gen;
    const frame = w.frame;
    const drag = startIframeMoveDrag({
      doc: this.doc,
      win: this.win,
      windowId: w.id,
      box: w.box,
      frame,
      generation: gen,
      chromeHeight: w.chrome?.height ?? 0,
      startX: initialBox.x,
      startY: initialBox.y,
      width: bounds?.width || w.box.offsetWidth || initialBox.width,
      height: bounds?.height || w.box.offsetHeight || initialBox.height,
      viewportTop: this.floating.viewportTop,
      clamp: (x, y) => this.floating.clampPosition(w.id, x, y),
      payload,
      onMove: (x, y) => {
        if (this.listeners.signal.aborted || this.windows.get(w.id) !== w || w.frame !== frame ||
            this.frameOutput.get(frame)?.gen !== gen) {
          drag.stop(false);
          return;
        }
        w.placed = true;
        this.setWindowBounds(w, { x, y });
      },
      onEnd: (notifyFrame, offsetX, offsetY) => {
        if (this.activeIframeDrag === drag) this.activeIframeDrag = undefined;
        if (this.listeners.signal.aborted || this.windows.get(w.id) !== w || w.frame !== frame) return;
        this.syncSubMaps(w);
        if (!notifyFrame) return;
        const cur = this.frameOutput.get(frame);
        if (!cur || cur.gen !== gen) return;
        const finalBox = this.browserBox(w);
        frame.contentWindow?.postMessage({
          dmrunBox: finalBox,
          dmrunBoxCommitted: finalBox,
          dmrunDragEnd: { x: finalBox.x, y: finalBox.y, offsetX, offsetY },
          generation: cur.gen,
          geometrySequence: cur.geometrySequence,
          geometryRevision: ++cur.geometryRevision,
        }, '*');
      },
    });
    this.activeIframeDrag = drag;
    frame.contentWindow?.postMessage({ dmrunDragActive: true, generation: gen }, '*');
  }

  private updateWindowDragStrip(w: NativeWindow, zone: DragZoneRect | null): void {
    if (!zone || !w.selfManaged || w.docked || w.overlay || w.utility) {
      if (w.dragStrip) w.dragStrip.style.display = 'none';
      return;
    }
    let strip = w.dragStrip;
    if (!strip) {
      strip = this.doc.createElement('div');
      strip.className = 'tgui-drag-strip';
      strip.addEventListener('pointerdown', (e) => {
        if (e.button !== 0 || e.pointerType !== 'mouse' || w.box.inert || !this.shown(w)) return;
        const state = this.frameOutput.get(w.frame);
        if (!state) return;
        e.preventDefault();
        e.stopPropagation();
        this.activeIframeDrag?.stop(true);
        if (state.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
          cancelAnimationFrame(state.commitRaf);
          state.commitRaf = undefined;
        }
        this.floating.focus(w.id);
        const initialBox = this.browserBox(w);
        const gen = state.gen;
        const frame = w.frame;
        const drag = startParentWindowDrag({
          doc: this.doc,
          win: this.win,
          windowId: w.id,
          strip: strip!,
          pointerEvent: e,
          startX: initialBox.x,
          startY: initialBox.y,
          onMove: (x, y) => {
            if (this.listeners.signal.aborted || this.windows.get(w.id) !== w || w.frame !== frame ||
                this.frameOutput.get(frame)?.gen !== gen) {
              drag.stop(false);
              return;
            }
            w.placed = true;
            this.setWindowBounds(w, { x, y });
          },
          onEnd: (moved, offsetX, offsetY) => {
            if (this.activeIframeDrag === drag) this.activeIframeDrag = undefined;
            if (this.listeners.signal.aborted || this.windows.get(w.id) !== w || w.frame !== frame) return;
            if (!w.box.inert && this.shown(w)) {
              try { frame.focus({ preventScroll: true }); } catch { /* ignore */ }
            }
            this.syncSubMaps(w);
            if (!moved) return;
            const cur = this.frameOutput.get(frame);
            if (!cur || cur.gen !== gen) return;
            const finalBox = this.browserBox(w);
            frame.contentWindow?.postMessage({
              dmrunBox: finalBox,
              dmrunBoxCommitted: finalBox,
              dmrunDragEnd: { x: finalBox.x, y: finalBox.y, offsetX, offsetY, fromParentStrip: true },
              generation: cur.gen,
              geometrySequence: cur.geometrySequence,
              geometryRevision: ++cur.geometryRevision,
            }, '*');
          },
        });
        this.activeIframeDrag = drag;
      });
      w.box.append(strip);
      w.dragStrip = strip;
    }
    strip.style.display = '';
    strip.style.left = `${Math.round(w.frame.offsetLeft + zone.x)}px`;
    strip.style.top = `${Math.round(w.frame.offsetTop + zone.y)}px`;
    strip.style.width = `${Math.round(zone.width)}px`;
    strip.style.height = `${Math.round(zone.height)}px`;
  }

  private setWindowBounds(w: NativeWindow, change: Partial<WindowBounds>): void {
    const current = this.floating.getPreferredBounds(w.id);
    if (!current) return;
    const displayed = w.selfManaged && this.floating.getBounds(w.id);
    if (displayed) ({ x: current.x, y: current.y } = displayed);
    this.floating.setBounds(w.id, { ...current, ...change });
  }

  winclone(src: string, id: string): void {
    if (this.skinWindows?.clone(src, id)) return;
    id = id.toLowerCase();
    const def = this.skin?.windows[src] ??
      Object.entries(this.skin?.windows ?? {}).find(([k]) => k.toLowerCase() === src.toLowerCase())?.[1];
    const main = def?.elems.find((e) => e.type?.toUpperCase() === 'MAIN');
    if (!main || this.windows.has(id)) return;
    const w = this.createWindow(id, main.title ?? '', skinWindowOptions(main).titlebar, main, id.startsWith('tgui-window-'), false);
    w.keep = true;
    this.show(w, false);
    const [x, y] = (main.size ?? '').split('x').map(Number);
    if (Number.isFinite(x) && Number.isFinite(y)) this.resizeWindow(w, x, y);
  }

  show(w: NativeWindow, visible: boolean): void {
    visible &&= !w.utility;
    if (!visible && this.activeIframeDrag?.windowId === w.id) this.activeIframeDrag.stop(true);
    w.box.classList.toggle('win-utility', !!w.utility);
    this.updateWindowInput(w, visible);
    this.floating.setVisible(w.id, visible);
    if (w.restoreButton) w.restoreButton.hidden = !visible;
    if (w.docked) {
      const fallback = w.docked === 'stat' ? this.verbsEl : this.outEl;
      const dockVisible = visible || [...this.windows.values()].some((other) => other !== w && other.docked === w.docked && this.shown(other));
      const moveFocus = dockVisible && (fallback.contains(this.doc.activeElement) ||
        (w.docked === 'chat' && this.doc.activeElement?.id === 'jump-latest'));
      fallback.style.display = dockVisible ? 'none' : '';
      if (w.docked === 'chat') this.appendChat.resize();
      if (moveFocus) this.focusPanelControl('view');
      if (w.docked === 'stat') {
        const tabs = this.maybeEl('stat-tabs');
        const body = this.maybeEl('stat-body');
        if (tabs) tabs.style.display = dockVisible ? 'none' : '';
        if (body) body.style.display = dockVisible ? 'none' : '';
      }
    }
    w.box.classList.toggle('win-hidden', !visible);
    w.box.style.display = (w.keep || w.docked) ? '' : (visible ? '' : 'none');
    if (w.overlay) this.layoutOverlays();
    if (w.docked === 'chat') this.updateCommandBar();
    this.syncSubMaps(w);
    if (visible) {
      const state = this.frameOutput.get(w.frame);
      if (state) w.frame.contentWindow?.postMessage({ dmrunSyncSubmaps: true, generation: state.gen }, '*');
      this.focusWindowIfRequested(w);
    }
    this.updateCenterWindowsButton();
  }

  private updateCommandBar(): void {
    const hasInput = this.skinWindows?.hasVisibleInput() ||
      [...this.windows.values()].some((w) => w.docked === 'chat' && w.providesInput && this.shown(w));
    const moveFocus = hasInput && this.cmdBarEl.contains(this.doc.activeElement);
    this.cmdBarEl.hidden = !!hasInput;
    if (moveFocus) this.focusPanelControl('view');
  }

  private showDocked(w: NativeWindow): void {
    const ready = this.frameOutput.get(w.frame)?.dockReady && (this.visibleControl(w.id) ?? true);
    this.show(w, !!ready);
  }

  private updateWindowInput(w: NativeWindow, visible: boolean): void {
    // Passive popups such as Tooltip must never steal clicks or map hover underneath;
    // empty `about:blank` map-only popups (`winclone("popupwindow", ...)` with no HTML)
    // must keep their iframe inert & non-focusable so keyboard hotkeys are never trapped.
    const disabled = w.disabled ?? skinFlag(this.controlProps(w.id)?.['is-disabled'], w.id === 'tooltip');
    const inert = !!w.utility || (!visible && !w.selfManaged) || disabled;
    const mapOnly = this.isMapOnlyWindow(w);
    if (!visible || inert) {
      this.panelKeys.release(this.frameOutput.get(w.frame));
      this.releaseFrameWalk(w.frame);
    }
    if ((!visible || inert) && w.box.contains(this.doc.activeElement)) this.focusMap();
    if (mapOnly && this.doc.activeElement === w.frame) this.focusMap();
    w.box.inert = inert;
    w.box.style.pointerEvents = disabled ? 'none' : '';
    w.box.classList.toggle('win-map-only', mapOnly);
    w.frame.inert = inert || mapOnly;
    w.frame.tabIndex = visible && !inert && !mapOnly ? 0 : -1;
  }

  private focusWindowIfRequested(w: NativeWindow): void {
    const state = this.frameOutput.get(w.frame);
    // Never auto-focus empty `about:blank` map-only iframes (`!state`).
    if (!state || !w.wantFocus || !this.shown(w) || (!state.ready && !state.dockReady)) return;
    w.wantFocus = false;
    setTimeout(() => {
      if (this.listeners.signal.aborted || this.windows.get(w.id) !== w || !this.shown(w) || w.box.inert || this.isMapOnlyWindow(w)) return;
      if (w.docked) this.setSidebarCollapsed(false);
      this.floating.focus(w.id);
      if (this.doc.activeElement !== w.frame) w.frame.focus({ preventScroll: true });
      const cur = this.frameOutput.get(w.frame);
      if (cur && (cur.ready || cur.dockReady)) {
        w.frame.contentWindow?.postMessage({ dmrunRestoreFocus: true, generation: cur.gen }, '*');
      }
    }, 0);
  }

  shown(w: NativeWindow): boolean {
    return !w.utility && !this.floating.isMinimized(w.id) &&
      w.box.style.display !== 'none' && !w.box.classList.contains('win-hidden');
  }

  centerWindow(w: NativeWindow): void {
    const stage = this.stageEl.getBoundingClientRect();
    this.floating.recenter(
      w.id,
      stage.width && stage.height ? { x: stage.left, y: stage.top, width: stage.width, height: stage.height } : undefined,
    );
    w.placed = true;
  }

  private fitWindows(): void {
    this.floating.setViewport({
      width: this.win.innerWidth || 1280,
      height: this.win.innerHeight || 720,
      top: 0,
    });
  }

  private postBox(w: NativeWindow): void {
    const state = this.frameOutput.get(w.frame);
    if (!state) return;
    w.frame.contentWindow?.postMessage({
      dmrunBox: this.browserBox(w),
      generation: state.gen,
      geometrySequence: state.geometrySequence,
      geometryRevision: ++state.geometryRevision,
    }, '*');
  }

  private browserBox(w: NativeWindow) {
    return windowBox(w, this.floating.getBounds(w.id), this.floating.getPreferredBounds(w.id), this.floating.viewportTop);
  }

  resizeWindow(w: NativeWindow, width: number, height: number): void {
    this.setWindowBounds(w, {
      ...(Number.isFinite(width) && width > 0 && { width: width + (w.chrome?.width ?? 0) }),
      ...(Number.isFinite(height) && height > 0 && { height: height + (w.chrome?.height ?? 0) }),
    });
  }

  private setBrowserBounds(w: NativeWindow, props: Record<string, string>, parent?: string): void {
    const change = browserGeometry(props);
    if (change.width !== undefined) change.width += w.chrome?.width ?? 0;
    if (change.height !== undefined) change.height += w.chrome?.height ?? 0;
    if (change.x !== undefined && change.y !== undefined) {
      const parentId = parent?.toLowerCase() ?? (w.id === 'tooltip' ? 'mapwindow' : undefined);
      if (!w.selfManaged && parentId && (parentId === 'mapwindow' || this.mapControls.has(parentId))) {
        const parentBox = this.windows.get(parentId)?.box ?? this.stageEl;
        const rect = parentBox.getBoundingClientRect();
        if (rect.width > 0 && rect.height > 0) {
          change.x += rect.left;
          change.y += rect.top;
        }
      }
      w.placed = true;
    }
    this.setWindowBounds(w, change);
  }

  winset(control: string, p: Record<string, string>, syncToHost = false): void {
    if (syncToHost && Object.keys(p).length) {
      this.send({ t: 'winset_sync', control, params: encodeWinsetParams(p) });
    }
    if (control === '') {
      const byControl = new Map<string, Record<string, string>>();
      for (const [k, v] of Object.entries(p)) {
        const dot = k.lastIndexOf('.');
        if (dot < 0) continue;
        const [c, prop] = [k.slice(0, dot), k.slice(dot + 1)];
        byControl.set(c, { ...byControl.get(c), [prop]: v });
      }
      for (const [c, props] of byControl) this.winset(c, props, false);
      if (p.command) this.runCommand(p.command);
      return;
    }
    if (this.isMainMap(control) && p['right-click'] !== undefined) {
      this.controlOverrides.set('map', { ...this.controlOverrides.get('map'), 'right-click': p['right-click'] });
    }
    const macros = editSkinMacros(this.macroState, control, p);
    if (macros) {
      if (macros !== this.macroState) {
        this.macroState = macros;
        this.refreshMacros();
      }
      if (p.macro === undefined || !isMacroMainControl(macros, control)) return;
    }
    control = control.toLowerCase();
    const legacyInput = control === 'input' || control === 'inputwindow.input';
    if (!legacyInput && this.skinWindows?.set(control, p)) {
      this.controlOverrides.set(control, { ...this.controlOverrides.get(control), ...p });
      if (isSkinActionPropertyUpdate(p)) this.renderSkinActionButtons();
      return;
    }
    if (legacyInput || control.endsWith('.input')) {
      if (p.command !== undefined) {
        if (p.command.startsWith('!')) {
          this.cmdEl.value = p.command.slice(1);
          this.inputCommand = '';
        } else {
          this.inputCommand = p.command;
        }
      }
      if (p.text !== undefined) this.cmdEl.value = p.text;
      if (p.focus === 'true' || p.focus === '1') {
        this.setSidebarCollapsed(false);
        this.cmdEl.focus({ preventScroll: true });
      } else if (p.focus === 'false' || p.focus === '0') {
        if (this.doc.activeElement === this.cmdEl) {
          this.cmdEl.blur();
          this.focusMap();
        }
      }
      return;
    }
    if (p.type?.toLowerCase() === 'map' || this.subMaps.has(control)) {
      this.subMap(control, p);
      return;
    }
    const id = this.browserControlId(control);
    if (isDetachedParent(p.parent)) {
      const existing = this.windows.get(id);
      if (existing && !existing.docked && !existing.overlay) {
        this.closeWindow(id);
        this.controlOverrides.delete(id);
        this.controlVisible.delete(id);
        return;
      }
    }
    if ((control === 'map' || control.endsWith('.map')) && (p.focus === 'true' || p.focus === '1')) {
      this.focusMap();
      return;
    }
    const leaf = control.split('.').pop() ?? control;
    if (leaf.includes('split') && p.splitter !== undefined) {
      const pct = Number(p.splitter);
      const gameW = this.gameEl.getBoundingClientRect().width || this.win.innerWidth || 1280;
      if (Number.isFinite(pct) && gameW > 0) {
        this.setSidebarWidth(gameW * (1 - pct / 100) - 6);
      }
      this.controlOverrides.set(control, { ...this.controlOverrides.get(control), ...p });
      if (isSkinActionPropertyUpdate(p)) this.renderSkinActionButtons();
      return;
    }
    const props = { ...this.controlProps(id), ...p };
    this.controlOverrides.set(id, { ...this.controlOverrides.get(id), ...p });
    if (id !== leaf && !this.browserControlAliases.has(control) && !this.windows.has(id)) {
      this.controlOverrides.set(leaf, { ...this.controlOverrides.get(leaf), ...p });
    }
    if (p['is-visible'] !== undefined) this.controlVisible.set(id, skinFlag(p['is-visible'], true));
    if (isSkinActionPropertyUpdate(p)) this.renderSkinActionButtons();

    let w = this.windows.get(id);
    if (!w && p.type?.toLowerCase() === 'browser' && props.parent && !isDetachedParent(props.parent) &&
        !this.mapControls.has(id) && !dockedBrowserPanel(id, this.skin)) {
      const framed = skinFlag(props.titlebar, false) && !this.isUtilityBrowser(props, false);
      w = this.createWindow(id, props.title ?? '', framed, props, id.startsWith('tgui-window-'), false);
      w.keep = true;
    }
    if (!w) return;

    const wasShown = this.shown(w);
    const wasUtility = w.utility;
    if (!w.docked && !w.overlay && (p.type || p.size || p.pos || p.titlebar !== undefined)) {
      w.utility = id === 'asset_cache_browser' ||
        this.isUtilityBrowser({ size: w.browseSize ?? '', ...props }, !w.selfManaged && !w.box.classList.contains('framed'));
    }
    if (w.utility !== wasUtility) {
      const state = this.frameOutput.get(w.frame);
      if (state) w.frame.contentWindow?.postMessage({ dmrunUtility: w.utility, generation: state.gen }, '*');
    }

    const options = skinWindowOptions(p);
    if (p['can-resize'] !== undefined || p.can_resize !== undefined) this.floating.setCanResize(w.id, options.canResize);
    if (p['can-close'] !== undefined) {
      w.canClose = options.canClose;
      if (w.closeButton) w.closeButton.hidden = !options.canClose;
    }
    if (p['can-minimize'] !== undefined) {
      if (w.minimizeButton) w.minimizeButton.hidden = !options.canMinimize;
      this.floating.setCanMinimize(w.id, options.canMinimize);
    }
    if (p['is-disabled'] !== undefined) {
      w.disabled = skinFlag(p['is-disabled'], false);
      this.updateWindowInput(w, this.shown(w));
      if (this.floating.activeId === w.id) this.updateFramelessActions();
    }
    if (p.title !== undefined) this.titleWindow(w, p.title);
    if (p['can-close'] !== undefined || p['can-minimize'] !== undefined) this.updateFramelessActions();
    if (p['on-close'] !== undefined) w.onClose = p['on-close'];
    if (p.size || p.pos) {
      if (w.overlay) this.layoutOverlays();
      else if (!w.docked && (!w.utility || w.selfManaged)) this.setBrowserBounds(w, p, props.parent);
    }
    if (p.focus !== undefined) w.wantFocus = !w.utility && skinFlag(p.focus, false);
    if (w.docked) {
      if (p['is-visible'] !== undefined) this.showDocked(w);
      else this.focusWindowIfRequested(w);
      return;
    }
    if (p['is-visible'] !== undefined || w.utility !== wasUtility) {
      const visible = this.visibleControl(id) ?? (wasUtility ? !!this.frameOutput.get(w.frame) : this.shown(w));
      this.show(w, visible);
      if (visible && !w.utility && !w.placed && !w.overlay) this.centerWindow(w);
      if (!wasShown && visible && !w.docked && !w.overlay && !w.utility && !w.box.inert && !this.isMapOnlyWindow(w) && p.focus === undefined) {
        w.wantFocus = true;
      }
    }
    if (p['is-minimized'] !== undefined) {
      if (options.minimized) this.floating.minimize(w.id);
      else this.floating.restore(w.id);
    }
    this.focusWindowIfRequested(w);
  }

  runCommand(command: string, key = ''): void {
    const mapW = this.viewMeta.width ?? (this.stageEl.clientWidth || 480);
    const mapH = this.viewMeta.height ?? (this.stageEl.clientHeight || 480);
    for (let line of skinCommandLines(command)) {
      line = line
        .replace(/\[\[\*\]\]/g, key)
        .replace(/\[\[map\.mouse-pos\]\]/g, `${this.mouse[0]} ${this.mouse[1]}`)
        .replace(/\[\[map\.size\]\]/g, `${mapW} ${mapH}`);
      if (/^\.output(?:\s|$)/i.test(line)) {
        const output = line.match(/^\.output\s+(\S+)(?:\s+(.*))?$/i);
        if (output) this.output(output[1], output[2] ?? '', true);
      } else if (/^\.winset(?:\s|$)/i.test(line)) {
        this.clientWinset(line.slice(7).trim().replace(/^"(.*)"$/, '$1').replace(/\\"/g, '"'));
      } else if (/^\.reconnect(?:\s|$)/i.test(line)) {
        this.send({ t: 'native_action', action: 'reconnect' });
      } else if (['.configure', '.quit'].includes(line)) {
        if (line === '.quit') this.send({ t: 'native_action', action: 'quit' });
      } else {
        this.send({ t: 'command', text: line });
      }
    }
  }

  clientWinset(spec: string): void {
    let i = 0;
    const n = spec.length;
    const skipSep = () => { while (i < n && (spec[i] === ';' || spec[i] === ' ' || spec[i] === '\t')) i++; };
    const readVal = (stopAt: string): string => {
      while (i < n && (spec[i] === ' ' || spec[i] === '\t')) i++;
      if (i < n && spec[i] === '"') {
        i++;
        let out = '';
        while (i < n) {
          const ch = spec[i++];
          if (ch === '\\' && i < n) out += spec[i++];
          else if (ch === '"') break;
          else out += ch;
        }
        return out;
      }
      let out = '';
      while (i < n && !stopAt.includes(spec[i])) out += spec[i++];
      return out.trim();
    };
    const readAssign = (stopAt: string): [string, string, string] | null => {
      skipSep();
      const start = i;
      if (spec.slice(i, i + 5).toLowerCase() === ':map.') i++;
      const lhsStart = i;
      while (i < n && spec[i] !== '=' && !stopAt.includes(spec[i])) i++;
      if (i >= n || spec[i] !== '=') { i = start; return null; }
      const lhs = spec.slice(lhsStart, i).trim();
      i++;
      const val = readVal(stopAt);
      const dot = lhs.lastIndexOf('.');
      if (dot < 0) return null;
      return [lhs.slice(0, dot), lhs.slice(dot + 1).toLowerCase(), val];
    };
    let target = '';
    let properties: Record<string, string> = {};
    const flush = () => {
      if (!target) return;
      this.winset(target, properties, true);
      target = '';
      properties = {};
    };
    const apply = ([control, prop, value]: [string, string, string]) => {
      if (target !== control || Object.hasOwn(properties, prop)) flush();
      target = control;
      properties[prop] = value;
    };
    while (i < n) {
      skipSep();
      if (i >= n) break;
      const first = readAssign('?;:');
      if (!first) break;
      while (i < n && (spec[i] === ' ' || spec[i] === '\t')) i++;
      if (i < n && spec[i] === '?') {
        flush();
        i++;
        const [c, prop, expected] = first;
        const current = this.skinWinget(c, prop) || String(this.winget(c, [prop])[prop] ?? '');
        const expectedValue = /^(?:true|false|0|1)$/i.test(expected) && /^(?:true|false)$/.test(current)
          ? String(skinFlag(expected, false)) : expected;
        const matched = current === expectedValue;
        const applyBranch = (run: boolean, stopChars: string) => {
          while (i < n) {
            while (i < n && (spec[i] === ';' || spec[i] === ' ' || spec[i] === '\t')) i++;
            if (i >= n || (stopChars.includes(spec[i]) && spec.slice(i, i + 5).toLowerCase() !== ':map.')) break;
            if (/^[^\s;=?:"]+\.[^\s;=?:"]+=(?:"(?:\\.|[^"])*"|[^;?:]*)\s*\?/.test(spec.slice(i))) break;
            const assign = readAssign(`${stopChars};`);
            if (!assign) break;
            if (run) apply(assign);
          }
          flush();
        };
        applyBranch(matched, ':');
        if (i < n && spec[i] === ':') {
          i++;
          applyBranch(!matched, '');
        }
      } else {
        apply(first);
      }
    }
    flush();
  }

  skinWinget(control: string, prop: string): string {
    if (this.isMainMap(control) && prop === 'right-click') {
      const value = this.controlOverrides.get('map')?.[prop]
        ?? this.controlDefaults.get(this.mainMapQualifiedId)?.[prop]
        ?? this.controlDefaults.get(this.mainMapId)?.[prop];
      return String(skinFlag(value, false));
    }
    if (!control && prop === 'hwmode') return 'true';
    if (!control && prop === 'dpi') return '1';
    const macroVal = skinMacroProperty(this.macroState, control, prop);
    if (macroVal !== undefined) return macroVal;
    const lower = control.toLowerCase();
    const skinVal = lower === 'input' || lower === 'inputwindow.input' ? undefined : this.skinWindows?.get(control, prop);
    if (skinVal !== undefined) return skinVal;
    const leaf = lower.split('.').pop() ?? '';
    const id = this.browserControlId(control);
    const w = this.windows.get(id);
    const size = (el: Element | null) => {
      const r = el?.getBoundingClientRect();
      return r ? `${Math.round(r.width)}x${Math.round(r.height)}` : '';
    };
    const pos = (el: Element | null) => {
      const r = el?.getBoundingClientRect();
      return r ? `${Math.round(r.left)},${Math.round(r.top)}` : '';
    };
    const known: Record<string, Element | null> = {
      map: this.viewEl,
      mapwindow: this.stageEl,
      mainwindow: this.doc.documentElement,
      split: this.gameEl,
      mainwindow_split: this.gameEl,
      info: this.statPaneEl,
      statwindow: this.statPaneEl,
      output: this.chatPaneEl,
      outputwindow: this.chatPaneEl,
      browseroutput: this.chatPaneEl,
      input: this.cmdEl,
    };
    const el = known[leaf];
    switch (prop) {
      case 'type':
        return (this.controlProps(lower)?.type ?? this.controlProps(id)?.type ?? this.controlProps(leaf)?.type ??
          (this.findWindow(control) ? 'BROWSER' : '')).toUpperCase();
      case 'inner-size':
      case 'outer-size': {
        if (leaf === 'mainwindow') return size(this.doc.documentElement);
        const box = w && this.browserBox(w);
        const outer = w && prop === 'outer-size' && this.floating.getBounds(w.id);
        return outer ? `${Math.round(outer.width)}x${Math.round(outer.height)}` : box ? `${box.width}x${box.height}` : '';
      }
      case 'size':
      case 'pos': {
        if (!w) return prop === 'size' ? size(el) : pos(el);
        const box = this.browserBox(w);
        return prop === 'size' ? `${box.width}x${box.height}` : `${box.x},${box.y}`;
      }
      case 'is-visible':
        return String(w ? this.shown(w) : this.visibleControl(id) ?? this.mapControls.get(id)?.visible ??
          (leaf === 'input' ? !this.cmdBarEl.hidden : !!el));
      case 'is-maximized': return 'true';
      case 'is-minimized': return String(this.floating.isMinimized(this.findWindow(control)?.id ?? control));
      case 'is-fullscreen': return this.fullscreen ? 'true' : 'false';
      case 'zoom': return '0';
      case 'icon-size': return '0';
      case 'zoom-mode': return 'normal';
      case 'focus': return String(this.doc.activeElement === (w?.frame ?? el));
      case 'text':
        return leaf === 'input' ? this.cmdEl.value : (this.controlProps(lower)?.text ?? this.controlProps(leaf)?.text ?? '');
      case 'command':
        return leaf === 'input' ? this.inputCommand : (this.controlProps(lower)?.command ?? this.controlProps(leaf)?.command ?? '');
      case 'splitter': {
        const vw = Math.max(1, this.win.innerWidth || 1280);
        const sw = this.stageEl.getBoundingClientRect().width || this.stageEl.clientWidth;
        return leaf.includes('split') ? String(Math.round((100 * sw) / vw)) : '';
      }
      default:
        return this.controlProps(id)?.[prop] ?? this.controlProps(leaf)?.[prop] ?? '';
    }
  }

  winget(control: string, props: string[]): Record<string, unknown> {
    const out: Record<string, unknown> = {};
    const lower = control.toLowerCase();
    if (lower !== 'input' && lower !== 'inputwindow.input' && this.skinWindows?.has(control)) {
      for (const prop of props) {
        const val = this.skinWindows.get(control, prop) ?? '';
        if (prop === 'pos' || prop === 'size' || prop === 'inner-size' || prop === 'outer-size') {
          const [x, y] = val.split(prop === 'pos' ? ',' : 'x').map(Number);
          if (Number.isFinite(x) && Number.isFinite(y)) out[prop] = { x, y };
        } else if (prop === 'is-visible' || prop === 'is-checked' || prop === 'is-disabled' || prop === 'focus') {
          out[prop] = val === 'true';
        } else {
          out[prop] = val;
        }
      }
      return out;
    }
    const w = this.findWindow(control);
    const box = w && props.some((p) => p === 'pos' || p === 'size') ? this.browserBox(w) : undefined;
    const leaf = lower.split('.').pop() ?? '';
    for (const prop of props) {
      if (leaf === 'map' && (prop === 'size' || prop === 'view-size')) {
        const bounds = this.stageEl.getBoundingClientRect();
        out[prop] = { x: Math.round(bounds.width || this.stageEl.clientWidth), y: Math.round(bounds.height || this.stageEl.clientHeight) };
        continue;
      }
      if (prop === '*' && lower.endsWith('.*')) {
        const expanded = skinMacroWildcardProperties(this.macroState, control);
        if (expanded) {
          Object.assign(out, expanded);
          continue;
        }
      }
      const macroVal = skinMacroProperty(this.macroState, control, prop);
      if (macroVal !== undefined) {
        out[prop] = prop === 'is-disabled' ? macroVal === 'true' : macroVal;
        continue;
      }
      if (this.isMainMap(control) && prop === 'right-click') {
        out[prop] = this.skinWinget(control, prop) === 'true';
        continue;
      }
      if (!control && prop === 'hwmode') {
        out[prop] = true;
        continue;
      }
      if (!control && prop === 'dpi') {
        out[prop] = 1;
        continue;
      }
      if (prop === 'inner-size' || prop === 'outer-size') {
        const dims = this.skinWinget(control, prop);
        if (dims) {
          const [x, y] = dims.split('x').map(Number);
          out[prop] = { x, y };
        }
        continue;
      }
      if (prop === 'is-visible') {
        out[prop] = this.skinWinget(control, prop) === 'true';
        continue;
      }
      if (leaf === 'input' && (prop === 'text' || prop === 'command' || prop === 'focus')) {
        const value = this.skinWinget(control, prop);
        out[prop] = prop === 'focus' ? value === 'true' : value;
        continue;
      }
      if (w) {
        if (prop === 'is-minimized') { out[prop] = this.floating.isMinimized(w.id); continue; }
        if (prop === 'focus') { out[prop] = this.doc.activeElement === w.frame; continue; }
        if (prop === 'pos' && box) { out.pos = { x: box.x, y: box.y }; continue; }
        if (prop === 'size' && box) { out.size = { x: box.width, y: box.height }; continue; }
      }
      const fallback = this.controlProps(this.browserControlId(control))?.[prop] ?? this.controlProps(leaf)?.[prop];
      if (fallback !== undefined) {
        out[prop] = (prop === 'is-visible' || prop === 'is-checked' || prop === 'is-disabled')
          ? (fallback === 'true' || fallback === '1')
          : fallback;
      }
    }
    return out;
  }

  /** Persistent hubStorage / byondstorage backed by Rust's native JSON store. */
  handleStorage(st: { op: string; key?: unknown; value?: unknown }): string | null {
    const rawKey = String(st.key ?? '');
    const vw = Math.max(320, this.win.innerWidth || 1280);
    const vh = Math.max(240, this.win.innerHeight || 720);
    if (st.op === 'get') {
      let v: string | null = this.hubStore.get(rawKey) ?? null;
      if (v !== null && isCorruptedTguiGeometry(v)) {
        this.hubStore.delete(rawKey);
        this.send({ t: 'storage_remove', key: rawKey });
        v = null;
      }
      if (v === null && rawKey.endsWith('chat-state')) {
        return defaultSplurtChatState();
      }
      return v === null ? null : sanitizeTguiStorageValue(v, vw, vh);
    }
    if (st.op === 'set') {
      const sanitized = sanitizeTguiStorageValue(String(st.value ?? ''), vw, vh);
      this.hubStore.set(rawKey, sanitized);
      this.send({ t: 'storage_set', key: rawKey, value: sanitized });
      return null;
    }
    if (st.op === 'remove') {
      this.hubStore.delete(rawKey);
      this.send({ t: 'storage_remove', key: rawKey });
      return null;
    }
    if (st.op === 'clear') {
      this.hubStore.clear();
      this.send({ t: 'storage_clear' });
      return null;
    }
    return null;
  }

  windowCall(from: NativeWindow, url: string, geometrySequence?: unknown): void {
    const rest = url.replace(/^byond:\/\//i, '');
    const q = rest.indexOf('?');
    const path = q < 0 ? rest : rest.slice(0, q);
    const query = q < 0 ? '' : rest.slice(q + 1);
    if (path === '') {
      this.send({ t: 'topic', href: `?${query}`, window: from.id });
      return;
    }
    const p = parseParams(query);
    if (path === 'winset') {
      if (p.id === undefined && p.command === undefined) return;
      const { id = '', ...props } = p;
      const state = this.frameOutput.get(from.frame);
      if (state && from.selfManaged && !id && props.command && Object.keys(props).length === 1 &&
          !this.panelKeys.accept(state, props.command,
            this.canSendLine() && this.doc.hasFocus() && this.doc.activeElement === from.frame &&
            !from.frame.inert && !from.box.inert && this.shown(from))) return;
      if (this.activeIframeDrag?.windowId === from.id && this.findWindow(id) === from && props.pos !== undefined) {
        delete props.pos;
        if (!Object.keys(props).length) return;
      }
      if (state && from.selfManaged && this.findWindow(id) === from &&
          typeof geometrySequence === 'number' && Number.isSafeInteger(geometrySequence) &&
          (props.pos || props.size)) {
        if (geometrySequence <= state.geometrySequence) return;
        state.geometrySequence = geometrySequence;
      }
      this.winset(id, props, true);
    } else if (path === 'winget' && p.callback) {
      const control = p.id ?? '';
      const props = (p.property ?? '').split(',');
      const state = this.frameOutput.get(from.frame);
      const generation = state?.gen;
      const value = this.winget(control, props);
      const seq = from.selfManaged && this.findWindow(control) === from ? state?.geometrySequence : undefined;
      from.frame.contentWindow?.postMessage({
        dmrunCallback: { name: p.callback, value },
        generation,
        ...(seq !== undefined && { geometrySequence: seq }),
      }, '*');
    }
  }

  closeWindow(id: string, byPlayer = false): void {
    if (this.activeIframeDrag?.windowId === id) this.activeIframeDrag.stop(false);
    const w = this.windows.get(id);
    if (w) {
      this.panelKeys.release(this.frameOutput.get(w.frame));
      this.releaseFrameWalk(w.frame);
    }
    if (byPlayer && w?.onClose) this.send({ t: 'command', text: w.onClose });
    if (w && (w.box.contains(this.doc.activeElement) || w.restoreButton === this.doc.activeElement)) this.focusMap();
    if (w?.docked) this.show(w, false);
    this.floating.unregister(id);
    w?.restoreButton?.remove();
    w?.box.remove();
    this.windows.delete(id);
    for (const [mapId, m] of this.subMaps) {
      if (m.parent === id) {
        m.canvas.remove();
        this.subMaps.delete(mapId);
        this.subMapBg.delete(mapId);
      }
    }
    this.updateCenterWindowsButton();
  }

  // ---------- Secondary maps (<ByondUi type="map"> / character_preview_map) ----------

  private syncSubMaps(w: NativeWindow): void {
    const ox = w.frame.offsetLeft;
    const oy = w.frame.offsetTop;
    for (const m of this.subMaps.values()) {
      if (m.parent !== w.id) continue;
      if (m.canvas.parentElement !== w.box) w.box.append(m.canvas);
      const cssW = Math.max(0, Math.round(m.size[0]));
      const cssH = Math.max(0, Math.round(m.size[1]));
      Object.assign(m.canvas.style, {
        left: `${Math.round(ox + m.pos[0])}px`,
        top: `${Math.round(oy + m.pos[1])}px`,
        width: `${cssW}px`,
        height: `${cssH}px`,
        clipPath: m.clip ? `inset(${Math.round(m.clip[0])}px ${Math.round(m.clip[1])}px ${Math.round(m.clip[2])}px ${Math.round(m.clip[3])}px)` : '',
      });
      const width = Math.max(1, cssW);
      const height = Math.max(1, cssH);
      if (m.canvas.width !== width) m.canvas.width = width;
      if (m.canvas.height !== height) m.canvas.height = height;
      m.canvas.hidden = !!m.hidden || cssW <= 0 || cssH <= 0;
    }
  }

  private applySubMapSync(from: NativeWindow, sync: SubMapSyncPayload): void {
    const m = this.subMaps.get(sync.id.toLowerCase());
    if (!m || m.parent !== from.id) return;
    m.pos = [sync.pos[0], sync.pos[1]];
    m.size = [sync.size[0], sync.size[1]];
    m.clip = Array.isArray(sync.clip) && sync.clip.length >= 4
      ? [sync.clip[0], sync.clip[1], sync.clip[2], sync.clip[3]]
      : undefined;
    if (sync.visible !== undefined) m.hidden = !sync.visible;
    this.syncSubMaps(from);
    this.scheduleSubmapDraw();
  }

  subMap(id: string, p: Record<string, string>): void {
    const key = id.toLowerCase();
    let m = this.subMaps.get(key);
    if (isDetachedParent(p.parent)) {
      m?.canvas.remove();
      this.subMaps.delete(key);
      this.subMapBg.delete(key);
      return;
    }
    const parent = p.parent ? this.browserControlId(p.parent) : m?.parent;
    const w = parent ? this.windows.get(parent) : undefined;
    if (!parent || !w) return;
    if (!m) {
      const canvas = this.doc.createElement('canvas');
      canvas.className = 'submap';
      canvas.dataset.mapId = key;
      m = { parent, canvas, pos: [0, 0], size: [0, 0] };
      this.subMaps.set(key, m);
    }
    m.parent = parent;
    if (p.pos) {
      const [x, y] = p.pos.split(',').map(Number);
      if (Number.isFinite(x) && Number.isFinite(y)) {
        m.pos = [x, y];
        m.clip = undefined;
      }
    }
    if (p.size) {
      const [x, y] = p.size.split('x').map(Number);
      if (Number.isFinite(x) && Number.isFinite(y)) {
        m.size = [x, y];
        m.clip = undefined;
      }
    }
    if (p['is-visible'] !== undefined) m.hidden = p['is-visible'] === 'false';
    if (p['background-color'] !== undefined) {
      this.subMapBg.set(key, sanitizeSubmapColor(p['background-color']));
    }
    this.syncSubMaps(w);
    this.scheduleSubmapDraw();
  }

  private subMapBackground(id: string): string {
    return this.subMapBg.get(id) ?? sanitizeSubmapColor(this.controlProps(id)?.['background-color']);
  }

  handleSubmapOps(maps: Record<string, SubmapBatch>): void {
    this.subBatches.clear();
    for (const [id, batch] of Object.entries(maps)) {
      this.subBatches.set(id.toLowerCase(), batch);
    }
    this.scheduleSubmapDraw();
  }

  private scheduleSubmapDraw(): void {
    if (this.submapRaf !== undefined) return;
    const raf = typeof requestAnimationFrame === 'function' ? requestAnimationFrame : (fn: FrameRequestCallback) => setTimeout(() => fn(performance.now()), 16) as unknown as number;
    this.submapRaf = raf((now) => {
      this.submapRaf = undefined;
      const keepAnimating = this.drawSubMaps(now);
      if (keepAnimating && this.subMaps.size > 0 && !this.listeners.signal.aborted) {
        this.scheduleSubmapDraw();
      }
    });
  }

  drawSubMaps(now = performance.now()): boolean {
    const assets = assetRevision();
    let needMoreFrames = false;

    for (const [id, m] of this.subMaps) {
      if (m.canvas.hidden) continue;
      const batch = this.subBatches.get(id);
      const rawOps = batch?.ops;
      const { width, height } = m.canvas;
      const last = this.subFrames.get(m);
      if (last && last.batch === batch && last.assets === assets && last.width === width && last.height === height) {
        continue;
      }
      this.subFrames.delete(m);
      const ctx = m.canvas.getContext('2d');
      if (!ctx) continue;
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.globalAlpha = 1;
      ctx.globalCompositeOperation = 'source-over';
      if (typeof ctx.fillRect === 'function') {
        ctx.fillStyle = this.subMapBackground(id);
        ctx.fillRect(0, 0, width, height);
      } else {
        ctx.clearRect(0, 0, width, height);
      }
      if (!rawOps?.length) {
        this.subFrames.set(m, { batch, assets, width, height });
        continue;
      }

      const tile = batch?.iconSize || TILE;
      let stable = true;
      let order = this.subOrders.get(rawOps);
      if (!order) {
        const presentAnchors = new Map(rawOps.filter((op) => op.groupAnchor).map((op) => [op.group!, op]));
        const groupVisible = (gid: number | undefined): boolean => {
          while (gid !== undefined) {
            const anchor = presentAnchors.get(gid);
            if (!anchor) return false;
            gid = anchor.parentGroup;
          }
          return true;
        };
        const visibleOps = rawOps.filter((op) => op.group === undefined || groupVisible(op.group));
        const ops = visibleOps.some((op) => op.group !== undefined)
          ? orderGroupedDrawOps(visibleOps, (roots) => sortDrawOps(roots), (op) => op.seq)
          : sortDrawOps(visibleOps);
        order = { ops, subAnchors: presentAnchors };
        this.subOrders.set(rawOps, order);
      }

      const { ops, subAnchors } = order;
      const frames: { op: DrawOp; ic: LoadedIcon; sx: number; sy: number; x: number; y: number }[] = [];
      let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
      let [fx0, fy0, fx1, fy1] = [Infinity, Infinity, -Infinity, -Infinity];
      for (const op of ops) {
        if (op.groupAnchor) continue;
        if (op.clip && (op.clip.w <= 0 || op.clip.h <= 0)) continue;
        let w = 0;
        let h = 0;
        if (!op.particleSurface) {
          const ic = icon(op.icon);
          if (!ic) {
            if (op.icon && !failedIcon(op.icon)) {
              stable = false;
              needMoreFrames = true;
            }
            continue;
          }
          const st = ic.meta.states[op.state] ?? ic.meta.states[''];
          if (!st) continue;
          if (st.f > 1) {
            stable = false;
            needMoreFrames = true;
          }
          const idx = opFrameIndex(st, op, now, true, false);
          const { cols } = ic.meta;
          ({ w, h } = ic.meta);
          const x = (op.abs?.[0] ?? op.tx * tile) + op.px;
          const y = (op.abs?.[1] ?? op.ty * tile) + op.py;
          frames.push({ op, ic, sx: (idx % cols) * w, sy: Math.floor(idx / cols) * h, x, y });
          fx0 = Math.min(fx0, Math.floor(x / tile) * tile);
          fy0 = Math.min(fy0, Math.floor(y / tile) * tile);
          fx1 = Math.max(fx1, Math.ceil((x + w) / tile) * tile);
          fy1 = Math.max(fy1, Math.ceil((y + h) / tile) * tile);
        }
        // Fit strictly to tile-grid / screen_loc base rects (ignoring child movable pixel_x/pixel_y
        // and oversized sprite overhang); fall back to full sprite bounds only if no base rect exists.
        const fit = subMapFitBox(op, w, h, tile);
        if (!fit) continue;
        const [bx, by, fitW, fitH] = fit;
        x0 = Math.min(x0, Math.floor(bx / tile) * tile);
        y0 = Math.min(y0, Math.floor(by / tile) * tile);
        x1 = Math.max(x1, Math.ceil((bx + fitW) / tile) * tile);
        y1 = Math.max(y1, Math.ceil((by + fitH) / tile) * tile);
      }
      if (!(x1 > x0 && y1 > y0)) [x0, y0, x1, y1] = [fx0, fy0, fx1, fy1];
      if (stable) this.subFrames.set(m, { batch, assets, width, height });
      if (!frames.length || !(x1 > x0 && y1 > y0)) continue;

      const scale = Math.min(width / (x1 - x0), height / (y1 - y0));
      const ox = (width - (x1 - x0) * scale) / 2;
      const oy = (height - (y1 - y0) * scale) / 2;
      ctx.imageSmoothingEnabled = false;
      ctx.setTransform(scale, 0, 0, scale, ox, oy);
      ctx.save();
      ctx.beginPath();
      ctx.rect(0, 0, x1 - x0, y1 - y0);
      ctx.clip();
      try {
        const frameOf = new Map(frames.map((f) => [f.op, f]));

        for (let index = 0; index < ops.length;) {
          const op = ops[index];
          if (op.groupAnchor && op.group !== undefined) {
            const end = this.groupRunEnd(ops, index, subAnchors);
            if (!op.target?.startsWith('*')) {
              this.drawSubmapGroup(ctx, op, ops.slice(index + 1, end), frameOf, x0, y1, tile);
            }
            index = end;
            continue;
          }
          index++;
          if (op.group !== undefined) continue;
          const frame = frameOf.get(op);
          if (frame) {
            drawSubmapFrame(ctx, frame, x0, y1, (target, image, sw, sh, dx, dy) => {
              const c = this.doc.createElement('canvas');
              c.width = sw;
              c.height = sh;
              const cctx = c.getContext('2d');
              if (!cctx) return null;
              cctx.drawImage(image, 0, 0, sw, sh);
              return { canvas: c, x: dx, y: dy };
            });
          }
        }
      } finally {
        ctx.restore();
        ctx.globalAlpha = 1;
        ctx.globalCompositeOperation = 'source-over';
        ctx.setTransform(1, 0, 0, 1, 0, 0);
      }
    }

    return needMoreFrames;
  }

  private groupRunEnd(ops: readonly DrawOp[], anchorIndex: number, anchors: ReadonlyMap<number, DrawOp>): number {
    const rootId = ops[anchorIndex].group!;
    const belongs = (groupId: number | undefined): boolean => {
      let cur = groupId;
      while (cur !== undefined) {
        if (cur === rootId) return true;
        cur = anchors.get(cur)?.parentGroup;
      }
      return false;
    };
    let end = anchorIndex + 1;
    while (end < ops.length && belongs(ops[end].group)) end++;
    return end;
  }

  private drawSubmapGroup(
    ctx: CanvasRenderingContext2D,
    anchor: DrawOp,
    members: readonly DrawOp[],
    frameOf: ReadonlyMap<DrawOp, { op: DrawOp; ic: LoadedIcon; sx: number; sy: number; x: number; y: number }>,
    x0: number,
    y1: number,
    tile: number,
  ): void {
    const items: { op: DrawOp; image: CanvasImageSource; x: number; y: number; w: number; h: number }[] = [];
    let [left, top, right, bottom] = [Infinity, Infinity, -Infinity, -Infinity];
    for (const member of members) {
      if (member.groupAnchor) continue;
      const f = frameOf.get(member);
      if (!f) continue;
      const { w, h } = f.ic.meta;
      const image = tint(f.ic.img, f.sx, f.sy, w, h, member.colors);
      const x = (member.abs?.[0] ?? member.tx * tile) + member.px - x0;
      const y = y1 - ((member.abs?.[1] ?? member.ty * tile) + member.py) - h;
      items.push({ op: member, image, x, y, w, h });
      left = Math.min(left, Math.floor(x));
      top = Math.min(top, Math.floor(y));
      right = Math.max(right, Math.ceil(x + w));
      bottom = Math.max(bottom, Math.ceil(y + h));
    }
    if (!items.length || !(right > left && bottom > top)) return;
    const cw = right - left;
    const ch = bottom - top;
    const surface = this.doc.createElement('canvas');
    surface.width = cw;
    surface.height = ch;
    const sctx = surface.getContext('2d', { willReadFrequently: true });
    if (!sctx) return;
    for (const item of items) {
      withSurfaceClip(sctx, submapClip(item.op, x0 + left, y1 - top), () => {
        sctx.globalAlpha = item.op.alpha;
        sctx.globalCompositeOperation = blendMode(item.op.blend);
        withTransform(sctx, item.op.transform, item.x - left, item.y - top, item.w, item.h, (dx, dy) => {
          sctx.drawImage(item.image, dx, dy, item.w, item.h);
        });
      });
    }
    sctx.globalAlpha = 1;
    sctx.globalCompositeOperation = 'source-over';
    if (anchor.colors.length) {
      const data = sctx.getImageData(0, 0, cw, ch);
      for (const color of anchor.colors) {
        const matrix = colorMatrix(color);
        if (matrix) applyColorMatrix(data.data, matrix);
      }
      sctx.putImageData(data, 0, 0);
    }
    ctx.globalAlpha = anchor.alpha;
    ctx.globalCompositeOperation = blendMode(anchor.blend);
    withTransform(ctx, anchor.transform, left, top, cw, ch, (dx, dy) => {
      ctx.drawImage(surface, dx, dy, cw, ch);
    });
    ctx.globalAlpha = 1;
    ctx.globalCompositeOperation = 'source-over';
  }

  // ---------- Legacy statpanels, verbs, prompts, links, measure, render_icon ----------

  renderStatPanels(panels: { name: string; lines: [string, string, number?][] }[], active: string | null): void {
    let tabs = this.maybeEl('stat-tabs');
    let body = this.maybeEl('stat-body');
    if (!tabs || !body) {
      tabs = this.doc.createElement('div');
      tabs.id = 'stat-tabs';
      const strip = tabs;
      strip.addEventListener('wheel', event => {
        if (event.ctrlKey || event.shiftKey || event.deltaX || !event.deltaY) return;
        if (strip.scrollWidth <= strip.clientWidth) return;
        event.preventDefault();
        strip.scrollLeft += event.deltaY * (event.deltaMode === 0 ? 1 : 32);
      }, { passive: false });
      body = this.doc.createElement('div');
      body.id = 'stat-body';
      this.statPaneEl.prepend(body);
      this.statPaneEl.prepend(tabs);
    }
    const statDockVisible = [...this.windows.values()].some((w) => w.docked === 'stat' && this.shown(w));
    tabs.style.display = statDockVisible ? 'none' : '';
    body.style.display = statDockVisible ? 'none' : '';

    if (!panels.some(panel => panel.name === this.statTab)) this.statTab = null;
    const current = panels.find(panel => panel.name === (this.statTab ?? active)) ?? panels[0];
    // Status snapshots arrive during play. Keep surviving controls in the DOM
    // so refreshes never steal keyboard focus or reset the horizontal scroll.
    panels.forEach((panel, index) => {
      let button = tabs.children[index] as HTMLButtonElement | undefined;
      if (!button) {
        button = this.doc.createElement('button');
        button.type = 'button';
        button.setAttribute('aria-controls', 'stat-body');
        button.onkeydown = (e) => {
          if (isCompositionKey(e) || e.ctrlKey || e.metaKey || e.altKey) return;
          const count = tabs.childElementCount;
          const next = e.key === 'Home' ? 0 : e.key === 'End' ? count - 1
            : e.key === 'ArrowLeft' ? (index + count - 1) % count
            : e.key === 'ArrowRight' ? (index + 1) % count : null;
          if (next === null) return;
          e.preventDefault();
          (tabs.children[next] as HTMLButtonElement).focus();
        };
        tabs.append(button);
      }
      if (button.textContent !== panel.name) button.textContent = button.title = panel.name;
      const pressed = String(panel === current);
      if (button.getAttribute('aria-pressed') !== pressed) {
        button.classList.toggle('on', panel === current);
        button.setAttribute('aria-pressed', pressed);
      }
      button.onclick = () => {
        this.statTab = panel.name;
        this.send({ t: 'statpanel', name: panel.name });
        this.renderStatPanels(panels, panel.name);
      };
    });
    while (tabs.childElementCount > panels.length) tabs.lastElementChild!.remove();
    const lines = current?.lines ?? [];
    lines.forEach(([label, value, id], index) => {
      let row = body.children[index];
      if (!row) {
        row = this.doc.createElement('div');
        row.className = 'stat-line';
        row.append(this.doc.createElement('span'));
        body.append(row);
      }
      const name = row.children[0];
      if (name.textContent !== label) name.textContent = label;
      // Never reuse a focused action for a different target at the same index.
      const target = typeof id === 'number' && id ? id : null;
      let field = row.children[1] as HTMLElement | undefined;
      if (!field || (field.dataset.statId ?? '') !== String(target ?? '')) {
        field?.remove();
        field = this.doc.createElement(target === null ? 'span' : 'a');
        if (target !== null) {
          field.dataset.statId = String(target);
          field.dataset.shellControl = '';
          field.tabIndex = 0;
          field.setAttribute('role', 'button');
          field.onclick = () => this.send({ t: 'stat_click', id: target });
          field.onkeydown = (e) => {
            if (isCompositionKey(e) || (e.key !== 'Enter' && e.key !== ' ')) return;
            e.preventDefault();
            if (!e.repeat) (e.currentTarget as HTMLElement).click();
          };
        }
        row.append(field);
      }
      if (field.textContent !== value) field.textContent = value;
    });
    while (body.childElementCount > lines.length) body.lastElementChild!.remove();
  }

  renderVerbs(list: string[]): void {
    this.verbs = list;
    showCommands(list, this.verbsEl, verb => {
      if (this.cmdBarEl.hidden || this.verbsEl.style.display === 'none' ||
          this.mode !== 'ingame' || this.doc.querySelector(BLOCKING_SELECTOR)) return;
      this.cmdEl.value = verb + ' ';
      this.historyCursor = this.chatHistory.length;
      this.chatDraft = '';
      if (this.sideEl.classList.contains('collapsed')) this.setSidebarCollapsed(false);
      this.focusPanelControl('cmd');
    });
  }

  prompt(m: Extract<ServerMsg, { t: 'prompt' }>): void {
    const back = this.doc.createElement('div');
    back.className = 'modal';
    const box = this.doc.createElement('div');
    box.className = 'modal-box';
    const title = this.doc.createElement('div');
    title.className = 'muted';
    title.textContent = m.title;
    const messageEl = this.doc.createElement('p');
    messageEl.textContent = m.message;
    box.append(title, messageEl);

    const answer = (value: string | null) => {
      if (!back.classList.contains('modal')) return;
      back.className = 'modal-closing';
      back.remove();
      this.send({ t: 'prompt_reply', id: m.id, value });
      if (!this.doc.querySelector('.modal')) this.focusMap();
      this.refreshInputMode();
    };

    const actions = this.doc.createElement('div');
    actions.className = 'modal-buttons modal-actions';
    let initialFocus: HTMLElement | undefined;

    if (m.kind === 'list' && m.choices.length > 20) {
      const list = buildPromptList(m, answer);
      box.append(...list.controls);
      actions.append(list.confirm);
      initialFocus = list.select;
    } else if (m.kind === 'alert' || m.kind === 'list') {
      const row = this.doc.createElement('div');
      row.className = 'modal-buttons modal-choices';
      m.choices.forEach((choice, i) => {
        const b = this.doc.createElement('button');
        b.type = 'button';
        b.textContent = m.labels?.[i] ?? choice;
        b.onclick = () => answer(choice);
        row.append(b);
      });
      box.append(row);
      initialFocus = row.querySelector('button') ?? undefined;
    } else {
      const input = this.doc.createElement(m.kind === 'message' ? 'textarea' : 'input');
      if (m.kind === 'num') input.setAttribute('type', 'number');
      input.value = m.default ?? '';
      const ok = this.doc.createElement('button');
      ok.type = 'button';
      translatedText(ok, 'confirm');
      ok.onclick = () => answer(input.value);
      const composing = compositionGuard(input);
      input.addEventListener('keydown', (e) => {
        if (!composing(e as KeyboardEvent) && (e as KeyboardEvent).key === 'Enter' && m.kind !== 'message') {
          answer(input.value);
        }
      });
      box.append(input);
      actions.append(ok);
      initialFocus = input;
    }

    if (m.cancelable) {
      const cancel = this.doc.createElement('button');
      cancel.type = 'button';
      translatedText(cancel, 'promptCancel');
      cancel.onclick = () => answer(null);
      actions.append(cancel);
    }
    if (actions.childElementCount) box.append(actions);
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    if (m.title || m.message) box.setAttribute('aria-label', m.title || m.message);

    box.addEventListener('keydown', (e) => {
      if (isCompositionKey(e)) return;
      if (e.key === 'Escape' && m.cancelable) {
        e.preventDefault();
        answer(null);
        return;
      }
      if (e.key !== 'Tab') return;
      const controls = Array.from(box.querySelectorAll<HTMLButtonElement | HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>('button, input, textarea, select'))
        .filter((c) => !c.disabled);
      const first = controls[0];
      const last = controls.at(-1);
      if (!first || !last) return;
      if (this.doc.activeElement === (e.shiftKey ? first : last)) {
        e.preventDefault();
        (e.shiftKey ? last : first).focus();
      }
    });

    back.append(box);
    this.doc.body.append(back);
    this.setStageFocus(false);
    this.refreshInputMode();
    if (m.kind === 'alert' || m.kind === 'list') initialFocus?.focus();
    else setTimeout(() => { if (back.matches('.modal') && back.isConnected) initialFocus?.focus(); }, 0);
  }

  private handleLink(url: string): void {
    if (!url) return;
    if (url.startsWith('?') || /^byond:\/\/\?/i.test(url)) {
      this.send({ t: 'topic', href: url.replace(/^byond:\/\//i, '') });
    } else if (/^https?:\/\//i.test(url)) {
      this.send({ t: 'open_external', url });
    }
  }

  private handleFtp(url: string, name: string): void {
    if (/^https?:\/\//i.test(url)) {
      this.send({ t: 'open_external', url });
      return;
    }
    const a = this.doc.createElement('a');
    a.href = url.split('/').map((part, i) => (i < 2 ? part : encodeURIComponent(part))).join('/');
    a.download = name;
    a.click();
  }

  private handleRun(url: string): void {
    if (!url) return;
    const resolved = /^https?:\/\//i.test(url)
      ? url
      : new URL(url.split('/').map((part, i) => (i < 2 ? part : encodeURIComponent(part))).join('/'), this.win.location?.href ?? 'http://127.0.0.1/').href;
    this.send({ t: 'open_external', url: resolved });
  }

  private handleMeasure(m: Extract<ServerMsg, { t: 'measure' }>): void {
    const box = this.doc.createElement('div');
    box.className = 'mt';
    box.style.cssText = `visibility:hidden;left:-10000px;top:0;width:${m.width ? `${m.width}px` : 'max-content'};`;
    const inner = this.doc.createElement('div');
    inner.setAttribute('style', safeStyle(m.style));
    inner.append(this.sanitizeOutput(m.text));
    box.append(inner);
    this.maptextEl.append(box);
    void Promise.all([this.skinFontsReady, decodeInlineImages(box)]).finally(() => {
      const rect = box.getBoundingClientRect();
      const width = Math.round(box.offsetWidth || rect.width);
      const height = Math.round(box.offsetHeight || rect.height);
      box.remove();
      this.send({ t: 'measure_reply', id: m.id, width, height });
    });
  }

  async renderIcon(app: App): Promise<string> {
    const ops: DrawOp[] = [];
    flatten([0, 0, 0, 3, '', app] as Atom, ops, { n: 0 }, [0, 0]);
    ops.sort((a, b) => a.layer - b.layer || a.seq - b.seq);
    for (let i = 0; i < 100 && ops.some((op) => op.icon && !icons.get(op.icon) && !failedIcon(op.icon)); i++) {
      for (const op of ops) icon(op.icon);
      await new Promise((r) => setTimeout(r, 50));
    }
    const frames: { op: DrawOp; ic: LoadedIcon; sx: number; sy: number }[] = [];
    let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
    for (const op of ops) {
      if (op.groupAnchor) continue;
      const ic = icon(op.icon);
      const st = ic && (ic.meta.states[op.state] ?? ic.meta.states['']);
      if (!ic || !st) continue;
      const idx = frameIndex(st, op.dir, 0);
      const { w, h, cols } = ic.meta;
      frames.push({ op, ic, sx: (idx % cols) * w, sy: Math.floor(idx / cols) * h });
      x0 = Math.min(x0, op.px);
      y0 = Math.min(y0, op.py);
      x1 = Math.max(x1, op.px + w);
      y1 = Math.max(y1, op.py + h);
    }
    const canvas = this.doc.createElement('canvas');
    canvas.width = Math.max(1, frames.length ? x1 - x0 : TILE);
    canvas.height = Math.max(1, frames.length ? y1 - y0 : TILE);
    const ctx = canvas.getContext('2d');
    if (ctx) {
      for (const { op, ic, sx, sy } of frames) {
        const { w, h } = ic.meta;
        ctx.globalAlpha = op.alpha;
        ctx.globalCompositeOperation = blendMode(op.blend);
        withTransform(ctx, op.transform, op.px - x0, y1 - op.py - h, w, h, (tx, ty) => {
          if (op.colors.length) ctx.drawImage(tint(ic.img, sx, sy, w, h, op.colors), tx, ty);
          else ctx.drawImage(ic.img, sx, sy, w, h, tx, ty, w, h);
        });
      }
    }
    try {
      return canvas.toDataURL('image/png');
    } catch {
      return 'data:image/png;base64,';
    }
  }

  dispose(): void {
    this.panelKeys.reset();
    this.releaseFrameWalk();
    this.activeIframeDrag?.stop(false);
    this.cancelRecovery();
    this.bootProbe?.abort();
    this.bootProbe = undefined;
    this.closeExitConfirmDialog(false);
    this.closeControlsHelp(false);
    clearTimeout(this.toastTimer);
    this.toastTimer = undefined;
    this.listeners.abort();
    this.resizeObserver?.disconnect();
    if (this.submapRaf !== undefined && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(this.submapRaf);
      this.submapRaf = undefined;
    }
    for (const w of this.windows.values()) {
      const state = this.frameOutput.get(w.frame);
      if (state?.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
        cancelAnimationFrame(state.commitRaf);
        state.commitRaf = undefined;
      }
    }
    this.verbMenu.close();
    this.settingsOverlay.dispose();
    this.launcher?.dispose();
    this.bridge?.dispose();
  }
}

export function bootNativeShell(): NativeShell {
  const shell = new NativeShell();
  (window as unknown as { dmrunNativeShell?: NativeShell }).dmrunNativeShell = shell;
  return shell;
}

const noAutoBoot = (globalThis as { __DMRUN_NATIVE_SHELL_NO_AUTO_BOOT__?: boolean }).__DMRUN_NATIVE_SHELL_NO_AUTO_BOOT__;
if (!noAutoBoot && typeof document !== 'undefined' && document.body?.dataset?.nativeMode !== undefined && document.getElementById('stage')) {
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', () => bootNativeShell(), { once: true });
  } else {
    bootNativeShell();
  }
}
