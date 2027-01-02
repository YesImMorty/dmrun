import { replayHUD, type ReplayExportFormat } from './replay-ui.js';
import type { ExportProgress } from './replay-export.js';
import { showArchiveList, type ReplayListing } from './replay-browser.js';
// Unified Native UI Shell: runs inside native-client's single transparent
// hardware-composited WebView (DirectComposition WebView2 on Windows 11 /
// GTK Overlay WebKitGTK on Linux), delivering full Web-client & DreamSeeker
// parity for all HTML/CSS/JS UI while the wgpu DX12/Vulkan map shines through
// the transparent #stage hole at full native FPS.

import {
  isDockedBrowserReadyMessage, isDragZonePayload, isIframeDragMovePayload, isIframeDragStartPayload,
  isIframeHotkeyPayload, isIframeWalkMessage, isSubMapSyncPayload,
} from './browse.js';
import { bindChatHistory, bindCommandBar } from './command-panel.js';
import { installCustomSelectObserver } from './custom-select.js';
import { bindDiagnosticSummary } from './diagnostic-summary.js';
import { guardShellInput } from './dom.js';
import {
  byondKeyName, isBlockedBrowserShortcut, isBlockedNonEditableShortcut, isCompositionKey, isFunctionKeyCode,
  macroCommand,
} from './input.js';
import {
  SUPPORTED_LOCALES, TRANSLATE_ICON_SVG, localeInfo, normalizeLocale, resolveLocaleDict, type Locale,
} from './i18n-locales.js';
import { LauncherApp, NativeLauncherAdapter } from './launcher-app.js';
import { ByondAdOverlay } from './byond-ad-overlay.js';
import { loadFonts } from './maptext.js';
import {
  NativeBridge, type HostToShellMsg, type LauncherAuthFeedbackMsg, type LauncherStateMsg, type LauncherToastMsg,
  type NativeInitMsg, type NativeModeMsg, type NativeSettingsStateMsg, type NativeStatusMsg, type NativeTelemetryMsg,
  type NativeViewMetaMsg, type ResizeDir, type ShellToHostMsg, type StageRectMsg, type StudioEmbedOpenMsg,
  type SubmapBatch, type ThemeMode, type ToastSeverity, type UpdaterStateMsg, type WindowStateMsg,
} from './native-bridge.js';
import type { App } from './protocol.js';
import { cacheResourceUrl } from './sanitize.js';
import { serverPath } from './server-path.js';
import { isSettingsShortcut, SettingsOverlay, applyThemeMode, watchSystemTheme, type SettingsSectionFilter } from './settings-overlay.js';
import type { NativePopoutBridge, NativePopoutResizeDir } from './window-popout.js';
import {
  warmRejoinPlan, watchWarmRound, admissionNotice, pausedRetryMessage, type AdmissionNotice, showLastFrame, clampSidebarWidth, labelControl,
  latencyLevel, renderControls, setControlsReader, setLocale, text, type InputMode,
} from './shell.js';
import { parseWinsetParams, skinCommandLines, skinControlDefaults, skinFlag, type Skin } from './skin.js';
import { invalidateSprites, TILE } from './sprites.js';

export { NativeBridge, bridgeWsUrl, readBridgeToken } from './native-bridge.js';
export type { HostToShellMsg, ShellToHostMsg, StageRectMsg, SubmapBatch } from './native-bridge.js';

import { InGameShellController, NativeGameHostAdapter, type GameWindow } from './ingame-shell.js';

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

function isMissingChatState(raw: string | null): boolean {
  if (raw === null) return true;
  try {
    const parsed = JSON.parse(raw);
    return !parsed || typeof parsed !== 'object' || Array.isArray(parsed) || Object.keys(parsed).length === 0;
  } catch {
    return true;
  }
}

/** Compute the top inset reserved for the visible `#game-titlebar` in native desktop mode. */
export function computeTitlebarTopInset(
  fullscreen: boolean,
  frameless: boolean,
  measuredHeight: number,
  viewportHeight: number,
  fallbackHeight = 30,
): number {
  if (fullscreen || !frameless) return 0;
  const raw = Number.isFinite(measuredHeight) && measuredHeight > 0 ? measuredHeight : fallbackHeight;
  const maxTop = Math.max(0, (Number.isFinite(viewportHeight) && viewportHeight > 0 ? viewportHeight : 720) - 40);
  return Math.ceil(Math.min(Math.max(0, raw), maxTop));
}

/** Sanitize stored TGUI window geometry so corrupt storage never traps windows offscreen or behind the titlebar. */
export function sanitizeTguiStorageValue(
  raw: string,
  vw = Math.max(320, globalThis.innerWidth || 1280),
  vh = Math.max(240, globalThis.innerHeight || 720),
  top = 0,
): string {
  try {
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return raw;
    const obj = parsed as { pos?: unknown; size?: unknown };
    if (!Array.isArray(obj.pos) && !Array.isArray(obj.size)) return raw;
    const safeTop = Math.max(0, Math.min(Math.max(0, vh - 80), Number.isFinite(top) ? Math.ceil(top) : 0));
    const availH = Math.max(80, vh - safeTop);
    let changed = false;
    let sw = 400;
    let sh = 400;
    if (Array.isArray(obj.size) && obj.size.length >= 2) {
      const w = Number(obj.size[0]);
      const h = Number(obj.size[1]);
      if (!Number.isFinite(w) || !Number.isFinite(h) || w < 120 || h < 80 || w > vw || h > availH) {
        sw = Math.min(vw, Math.max(150, Number.isFinite(w) ? w : 400));
        sh = Math.min(availH, Math.max(100, Number.isFinite(h) ? h : 400));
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
        obj.pos = [
          Math.round(Math.max(0, (vw - sw) / 2)),
          Math.round(safeTop + Math.max(0, (availH - sh) / 2)),
        ];
        changed = true;
      } else {
        const cx = Math.max(0, Math.min(Math.max(0, vw - sw), x));
        const cy = Math.max(safeTop, Math.min(Math.max(safeTop, vh - sh), y));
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
const PREVENT_DEFAULT_MAP_CODES = new Set([
  'Space', 'Tab', 'Backspace', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'PageUp', 'PageDown', 'Home', 'End',
  'F1', 'F2', 'F3', 'F4', 'F5', 'F6', 'F7', 'F8', 'F9', 'F10', 'F11', 'F12',
  'AltLeft', 'AltRight',
]);

const CONTROL_FOCUS_SELECTOR = 'iframe, .win, .modal, [data-shell-control], input, textarea, select, button, summary, [contenteditable]:not([contenteditable="false"])';
const CHAT_FOCUS_SELECTOR = '#cmd, #cmd-send, #out, #jump-latest, #chat-pane iframe';
const BLOCKING_SELECTOR = '.modal, dialog[open], #player-settings[open], #dm-settings-overlay.open:not(.dm-settings-floating), #dm-settings-overlay.open.dm-settings-focused, .dm-modal-back.open, #gtb-locale-menu:not([hidden]), .dm-cselect-menu, .map-context';

export interface NativeShellOptions {
  doc?: Document;
  bridge?: NativeBridge;
  send?: (msg: ShellToHostMsg) => void;
  autoConnect?: boolean;
}

export class NativeShell extends InGameShellController {
  // The Rust compatibility bootstrap checks this before installing its legacy F4 listener.
  readonly inspectorInstalled = true;
  override toggleInspector() {
    if (!this.developerMode || this.mode !== 'ingame') return;
    if (!this.host.inspector) {
      const map = this.doc.createElement('canvas');
      const masters = new Map<number, App>();
      this.installInspector(() => ({ ops: [], masters, map, output: map }));
    }
    this.host.inspector!.setDeveloperMode(true);
    super.toggleInspector();
  }

  readonly bridge: NativeBridge | null;
  private readonly sendFn: (msg: ShellToHostMsg) => void;
  private readonly byondAdOverlay: ByondAdOverlay;


  // DOM elements
  readonly sideHeadEl: HTMLElement;
  private readonly sendButton: HTMLButtonElement;
  protected readonly appendChat: ReturnType<typeof bindChatHistory>;
  readonly perfHudEl: HTMLElement;

  // Skin, windows, submaps, input state
  // Native host state
  private locale: Locale = 'zh-Hans';
  private themeMode: ThemeMode = 'dark';
  private standaloneGameWindows = true;
  private nativeBridgeToken = '';
  private nativePopoutBridgeCache: NativePopoutBridge | null = null;
  private standalonePrewarmTimer: ReturnType<typeof setTimeout> | undefined;
  private windowPlatform = '';
  protected mode: 'ingame' | 'launcher' = 'ingame';
  protected connected = false;
  private hadSession = false;
  private sessionEnded = false;
  protected muted = false;
  private summarySettingsReady = false;
  private resetSummary?: (focus?: boolean) => boolean;
  protected fullscreen = false;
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
  private imeSuppressed = false;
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
  private submapRafWin: Window | null = null;
  private submapTimer: ReturnType<typeof setTimeout> | undefined;
  private resizeRaf: number | undefined;
  private resizeDirty = false;
  private cachedTitlebarHeight: number | null = null;
  private resizeObserver?: ResizeObserver;
  readonly settingsOverlay: SettingsOverlay;
  private _launcher: LauncherApp | null = null;
  private lastWindowState: WindowStateMsg | null = null;
  private lastSettingsState: Partial<NativeSettingsStateMsg> | null = null;
  private lastLauncherState: LauncherStateMsg | null = null;
  private lastUpdaterState: UpdaterStateMsg | null = null;
  private lastLauncherAuthFeedback: LauncherAuthFeedbackMsg | null = null;

  get launcher(): LauncherApp | null {
    return this._launcher;
  }
  // Advertise the integrated HUD to hosts which inject legacy controls.
  readonly replayInstalled = true;
  private replay?:ReturnType<typeof replayHUD>;
  private replayExportJob?:{
    onProgress: (p: ExportProgress) => void;
    resolve: (res: { filename: string; size: number }) => void;
    reject: (err: unknown) => void;
  };
  private playback?:import('./replay-player.js').ReplayState;
  private recordings = {local_replays:[] as ReplayListing[],server_replays:[] as ReplayListing[]};

  constructor(options: NativeShellOptions = {}) {
    super(new NativeGameHostAdapter(options.doc ?? document, msg => this.send(msg as ShellToHostMsg)));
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
    const datasetPlatform = this.doc.body.dataset.windowPlatform?.toLowerCase() ?? '';
    this.windowPlatform = datasetPlatform || (/\bWindows\b/i.test(this.win.navigator?.userAgent ?? '') ? 'windows' : '');
    this.sideHeadEl = this.el('side-head');
    this.sendButton = this.el<HTMLButtonElement>('cmd-send');
    this.appendChat = bindChatHistory(this.outEl, {
      signal: this.listeners.signal, focus: id => this.focusPanelControl(id),
    });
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

    const initialLocale = this.detectInitialLocale();
    const savedTheme = this.safePrefGet('themeMode');
    if (savedTheme === 'system' || savedTheme === 'light' || savedTheme === 'dark') {
      this.themeMode = savedTheme;
    }
    const savedStandalone = this.safePrefGet('standaloneGameWindows');
    if (savedStandalone === '0' || savedStandalone === 'false') {
      this.standaloneGameWindows = false;
    }
    try {
      this.nativeBridgeToken = new URLSearchParams(this.win.location?.search ?? '').get('token')?.trim() ?? '';
    } catch {
      this.nativeBridgeToken = '';
    }
    this.doc.addEventListener('dmrun-pov',event=>{
      const {action,enabled}=(event as CustomEvent).detail;
      if (action==='toggle_pov_recorder'||action==='save_pov_clip') this.send({t:'native_action',action,payload:{enabled}});
    },{signal:this.listeners.signal});
    this.doc.addEventListener('keydown',e=>{
      if (e.altKey && e.code==='F9' && !e.repeat) this.send({t:'native_action',action:'save_pov_clip'});
    },{signal:this.listeners.signal});
    applyThemeMode(this.doc, this.themeMode);
    this.byondAdOverlay = new ByondAdOverlay({
      doc: this.doc,
      getLocale: () => this.locale,
      onAdDone: () => this.send({ t: 'byond_ad_done', type: 'byond_ad_done' }),
      onOpenExternal: (url) => this.send({ t: 'open_external', url }),
    });
    const settingsMount = this.maybeEl('settings-overlay-root') ?? this.doc.body;
    this.settingsOverlay = new SettingsOverlay({
      doc: this.doc,
      mount: settingsMount,
      isNative: true,
      allowFloating: this.mode === 'ingame',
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
            this.host.inspector?.setDeveloperMode(this.developerMode);
            if (!this.developerMode) this.f3Visible = false;
            this.renderStatus();
            renderControls();
          }
          if (typeof patch.standaloneGameWindows === 'boolean') {
            this.applyStandaloneGameWindowsSetting(patch.standaloneGameWindows);
          }
          this.send({ t: 'native_action', action: 'update_settings', payload: patch });
        },
        onSetTelemetryStream: (enabled) => {
          this.send({ t: 'native_action', action: 'set_telemetry_stream', payload: { enabled } });
        },
        onRegisterProtocol: () => {
          this.send({ t: 'native_action', action: 'register_protocol' });
        },
        onClearAssetCache: () => {
          this.send({ t: 'native_action', action: 'clear_asset_cache' });
        },
        onPickCacheDir: () => {
          this.send({ t: 'native_action', action: 'pick_cache_dir' });
        },
        onSetCacheDir: (path) => {
          this.send({ t: 'native_action', action: 'set_cache_dir', payload: { path } });
        },
        onOpenCacheDir: () => {
          this.send({ t: 'native_action', action: 'open_cache_dir' });
        },
        onSaveSsoProviders: (providers) => {
          this.lastSettingsState = { ...this.lastSettingsState, ssoProviders: providers };
          this._launcher?.applySettingsState({ ssoProviders: providers });
          this.send({ t: 'native_action', action: 'save_sso_providers', payload: { providers } });
        },
        onSaveDirectoryMirrors: (mirrors, restoreDefaults) => {
          this.lastSettingsState = { ...this.lastSettingsState, directoryMirrors: mirrors };
          this._launcher?.applySettingsState({ directoryMirrors: mirrors });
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
          this.refreshInputMode();
          if (this.mode === 'ingame' && this.doc.activeElement === this.doc.body) this.focusMap();
        },
      },
    });

    if (this.mode === 'launcher') {
      this.byondAdOverlay.hide();
      this.ensureLauncher();
    }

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
    this.fitWindows();
    this.refreshInputMode();

    if (this.bridge && options.autoConnect !== false) {
      this.bridge.connect();
    }
  }

  protected send(msg: ShellToHostMsg): void {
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

  private ensureLauncher(): LauncherApp | null {
    if (this._launcher) return this._launcher;
    const launcherMount = this.maybeEl('launcher-root');
    if (!launcherMount) return null;
    const app = new LauncherApp({
      doc: this.doc,
      mount: launcherMount,
      adapter: new NativeLauncherAdapter((msg) => this.send(msg)),
      settingsOverlay: this.settingsOverlay,
      locale: this.locale,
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
    });
    this._launcher = app;
    if (this.lastWindowState) app.applyWindowState(this.lastWindowState);
    if (this.lastSettingsState) app.applySettingsState(this.lastSettingsState);
    if (this.lastUpdaterState) app.applyUpdaterState(this.lastUpdaterState);
    if (this.lastLauncherState) app.applyLauncherState(this.lastLauncherState);
    if (this.lastLauncherAuthFeedback) app.applyAuthFeedback(this.lastLauncherAuthFeedback);
    if (this.recordings.local_replays.length || this.recordings.server_replays.length) {
      const list = this.maybeEl('dm-replay-list');
      if (list) showArchiveList(list, app.adapter, [...this.recordings.local_replays, ...this.recordings.server_replays], this.locale);
    }
    return app;
  }

  protected override useStandaloneGameWindows(): boolean {
    return this.host.native && this.standaloneGameWindows && this.mode === 'ingame' && Boolean(this.nativeBridgeToken);
  }

  protected override shouldPrewarmStandalonePopouts(): boolean {
    return this.windowPlatform !== 'windows';
  }

  protected override getNativePopoutBridge(): NativePopoutBridge | null {
    if (!this.host.native || !this.nativeBridgeToken) return null;
    if (!this.nativePopoutBridgeCache || this.nativePopoutBridgeCache.token !== this.nativeBridgeToken) {
      const token = this.nativeBridgeToken;
      this.nativePopoutBridgeCache = {
        token,
        sendAction: (action, payload) => {
          this.send({ t: 'native_action', action, payload });
        },
      };
    }
    return this.nativePopoutBridgeCache;
  }

  private applyStandaloneGameWindowsSetting(enabled: boolean): void {
    const prev = this.standaloneGameWindows;
    this.standaloneGameWindows = enabled;
    this.safePrefSet('standaloneGameWindows', enabled ? '1' : '0');
    if (prev === enabled) return;
    if (enabled) {
      if (this.mode === 'ingame') {
        this.popOutAllVisibleStandalone();
      }
    } else {
      this.cancelStandalonePopoutPrewarm();
      this.dockBackAllPopOuts();
    }
  }

  private cancelStandalonePopoutPrewarm(): void {
    if (this.standalonePrewarmTimer !== undefined) {
      clearTimeout(this.standalonePrewarmTimer);
      this.standalonePrewarmTimer = undefined;
    }
  }

  private scheduleStandalonePopoutPrewarm(): void {
    if (!this.useStandaloneGameWindows() || this.windowPlatform === 'windows') return;
    if (this.standalonePrewarmTimer !== undefined) return;
    this.standalonePrewarmTimer = setTimeout(() => {
      this.standalonePrewarmTimer = undefined;
      if (this.listeners.signal.aborted || !this.useStandaloneGameWindows() || this.windowPlatform === 'windows') return;
      const bridge = this.getNativePopoutBridge();
      if (bridge) {
        this.nativePopoutPool.prewarm(this.win, bridge);
      }
    }, 300);
    const timerObj = this.standalonePrewarmTimer as unknown as { unref?: () => void };
    if (typeof timerObj?.unref === 'function') timerObj.unref();
  }

  applyLocale(next: Locale): void {
    const normalized = normalizeLocale(next, 'zh-Hans');
    this.locale = normalized;
    setLocale(normalized);
    this.doc.documentElement.lang = normalized;
    this.replay?.setLocale(normalized);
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
    this.skinActionRowCtl?.close();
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
    if (this.playback && (msg.t==='chat' || msg.t==='msg' || msg.t==='output')) {
      this.playback.chat.push({tick:this.playback.tick,text:msg.text});
      if (this.playback.chat.length>500) this.playback.chat.shift();
      this.replay?.update(this.playback);
    }
    switch (msg.t) {
      case 'acoustic_pulse':
        if (!this.muted && !this.sessionEnded) this.acousticHud.pulse(msg);
        return;
      case 'hover_target':
        return;
      case 'local_replays':
      case 'server_replays': {
        this.recordings[msg.t]=msg.replays;
        const list=this.maybeEl('dm-replay-list');
        if (list && this.launcher) showArchiveList(list,this.launcher.adapter,[...this.recordings.local_replays,...this.recordings.server_replays],this.locale);
        return;
      }
      case 'replay_state': {
        if (msg.enabled !== undefined) {
          const toggle=this.doc.querySelector<HTMLInputElement>('#dm-opt-pov');
          if (toggle) toggle.checked=msg.enabled;
          try {this.doc.defaultView?.localStorage.setItem('dmrun-pov',msg.enabled?'1':'0');} catch {}
        }
        if (msg.message) {
          this.launcher?.showToast(msg.message);
          if (this.mode === 'ingame') {
            this.showToast(msg.message, { severity: msg.player === null ? 'error' : 'info', dismissible: true, autoDismissMs: msg.player === null ? 8000 : 4000 });
          }
        }
        if (Array.isArray(msg.replays)) {
          const target = msg.source === 'server' ? 'server_replays' : 'local_replays';
          this.dispatchHostMessage({t: target, replays: msg.replays});
        } else if (msg.files) {
          const remote = msg.source === 'server' || (msg.source !== 'local' && msg.files.some(path=>/^https?:/.test(path)));
          const listings=msg.files.map(path=>({path,name:remote ? path.split('/').slice(-2, -1)[0] || path : path.split(/[\\/]/).at(-1)}));
          this.dispatchHostMessage({t:remote?'server_replays':'local_replays',replays:listings});
        }
        const data=msg.player===undefined?msg.state:msg.player;
        if (data===undefined) return;
        if (data===null) {
          this.replay?.dispose();
          this.replay=this.playback=undefined;
          return;
        }
        const cam = 'camera' in data && Array.isArray(data.camera) ? data.camera : undefined;
        const z = data.z ?? cam?.[2] ?? this.playback?.z ?? 1;
        const x = data.x ?? cam?.[0] ?? this.playback?.x;
        const y = data.y ?? cam?.[1] ?? this.playback?.y;
        const prev = this.playback;
        const mobs = Array.isArray(data.mobs) ? data.mobs : (prev?.mobs ?? []);
        const markers = Array.isArray(data.markers) ? data.markers : (prev?.markers ?? []);
        const chat = Array.isArray(data.chat) ? data.chat : (prev?.chat ?? []);
        const statpanels = ('statpanels' in data && data.statpanels !== undefined
          ? data.statpanels
          : prev?.statpanels) as import('./replay-format.js').ReplayStatSnapshot | undefined;
        const lighting_mode = data.lighting_mode ?? prev?.lighting_mode;
        const z_levels = Array.isArray(data.z_levels) ? data.z_levels : prev?.z_levels;
        const minimap = data.minimap !== undefined ? (data.minimap ?? undefined) : prev?.minimap;
        this.playback={
          first:prev?.first ?? 0,
          last:prev?.last ?? 0,
          tick:prev?.tick ?? 0,
          playing:prev?.playing ?? false,
          speed:prev?.speed ?? 1,
          pov:prev?.pov ?? false,
          ...data,
          mobs,
          markers,
          chat,
          ...(statpanels !== undefined ? { statpanels } : {}),
          ...(lighting_mode !== undefined ? { lighting_mode } : {}),
          ...(z_levels !== undefined ? { z_levels } : {}),
          ...(minimap !== undefined ? { minimap } : { minimap: undefined }),
          ...(x !== undefined ? { x } : {}),
          ...(y !== undefined ? { y } : {}),
          ...(x !== undefined && y !== undefined ? { camera: [x, y, z] } : {}),
          z,
          max_z:data.max_z ?? prev?.max_z ?? Math.max(2,z+1)
        };
        const rawFormats = 'export_formats' in data && Array.isArray(data.export_formats) ? data.export_formats : [];
        const nativeFormats: ReplayExportFormat[] = rawFormats.length
          ? rawFormats.map(f => ({ id: f.id, label: f.label, ext: f.ext }))
          : [{ id: 'av1-mp4', label: 'MP4 (AV1)', ext: 'mp4' }, { id: 'av1-webm', label: 'WebM (AV1)', ext: 'webm' }];
        const nativeRate = 'rate' in data && typeof data.rate === 'number' && data.rate > 0 ? data.rate : 2;
        const nativeRoundId = 'round_id' in data ? data.round_id : undefined;
        const startNativeExport = (
          action: 'replay_export_video' | 'replay_export_dmrec',
          payload: Record<string, unknown>,
          onProgress: (p: ExportProgress) => void,
          signal: AbortSignal,
        ) => new Promise<{ filename: string; size: number }>((resolve, reject) => {
          if (signal.aborted) {
            reject(new DOMException('Export cancelled', 'AbortError'));
            return;
          }
          const onAbort = () => {
            this.send({ t: 'native_action', action: 'replay_export_cancel' });
            if (this.replayExportJob?.reject === reject) this.replayExportJob = undefined;
            reject(new DOMException('Export cancelled', 'AbortError'));
          };
          signal.addEventListener('abort', onAbort, { once: true });
          this.replayExportJob = {
            onProgress,
            resolve: (res) => {
              signal.removeEventListener('abort', onAbort);
              resolve(res);
            },
            reject: (err) => {
              signal.removeEventListener('abort', onAbort);
              reject(err);
            },
          };
          this.send({ t: 'native_action', action, payload });
        });
        this.replay ??= replayHUD(this.doc,c=>{
          const payload = c.action==='pan'
            ? {...c,action:'camera'}
            : c.action==='follow'
              ? (() => {
                  const mob = c.mob_id !== undefined ? this.playback?.mobs?.find(m => m.id === c.mob_id) : undefined;
                  const fx = c.x ?? mob?.x;
                  const fy = c.y ?? mob?.y;
                  const fz = c.z ?? mob?.z;
                  return {
                    action:'follow',
                    id:c.mob_id,
                    ...(fx !== undefined && Number.isFinite(fx) ? { x: Math.round(fx) } : {}),
                    ...(fy !== undefined && Number.isFinite(fy) ? { y: Math.round(fy) } : {}),
                    ...(fz !== undefined && Number.isFinite(fz) ? { z: Math.round(fz) } : {}),
                  };
                })()
              : c.action==='lighting'
                ? {action:'lighting',mode:c.mode}
                : c.action==='minimap'
                  ? {action:'minimap',z:Math.round(c.z ?? 1)}
                  : c.action==='jump'
                    ? {
                        action:'jump',
                        ...(c.x !== undefined ? { x: Math.round(c.x) } : {}),
                        ...(c.y !== undefined ? { y: Math.round(c.y) } : {}),
                        ...(c.z !== undefined ? { z: Math.round(c.z) } : {}),
                        ...(c.tick !== undefined ? { tick: Math.round(c.tick) } : {}),
                      }
                    : c.action==='seek' && (c.x !== undefined || c.y !== undefined || c.z !== undefined)
                      ? {
                          action:'seek',
                          tick: c.tick,
                          ...(c.x !== undefined ? { x: Math.round(c.x) } : {}),
                          ...(c.y !== undefined ? { y: Math.round(c.y) } : {}),
                          ...(c.z !== undefined ? { z: Math.round(c.z) } : {}),
                        }
                      : c;
          this.send({t:'native_action',action:'replay_control',payload});
          if (c.action==='close') {
            this.replayExportJob = undefined;
            this.replay?.dispose();
            this.replay=this.playback=undefined;
          }
        }, this.locale, {
          rate: nativeRate,
          roundId: nativeRoundId,
          formats: nativeFormats,
          openDir: () => this.send({ t: 'native_action', action: 'open_replays_dir' }),
          exportVideo: (opts) => startNativeExport('replay_export_video', {
            startTick: opts.startTick,
            endTick: opts.endTick,
            speed: opts.speed,
            fps: opts.fps,
            bitrateMbps: opts.bitrateMbps,
            watermark: opts.watermark,
            formatId: opts.formatId ?? nativeFormats[0]?.id ?? 'av1-mp4',
          }, opts.onProgress, opts.signal),
          exportDmrec: (opts) => startNativeExport('replay_export_dmrec', {
            startTick: opts.startTick,
            endTick: opts.endTick,
          }, opts.onProgress, opts.signal),
        }, {
          statContainer: this.statPaneEl,
          chatContainer: this.chatPaneEl,
          toggleSidebar: () => {
            const closed = !this.sideEl.classList.contains('collapsed');
            this.setSidebarCollapsed(closed, true);
            this.safePrefSet('sideCollapsed', closed ? '1' : '0');
          },
          isSidebarCollapsed: () => this.sideEl.classList.contains('collapsed'),
        });
        this.replay.update(this.playback);
        return;
      }
      case 'replay_export': {
        const job = this.replayExportJob;
        if (!job) return;
        if (msg.event === 'progress') {
          job.onProgress({
            phase: msg.phase ?? 'recording',
            fraction: typeof msg.fraction === 'number' ? msg.fraction : 0,
            tick: typeof msg.tick === 'number' ? msg.tick : 0,
            startTick: typeof msg.startTick === 'number' ? msg.startTick : 0,
            endTick: typeof msg.endTick === 'number' ? msg.endTick : 0,
          });
        } else if (msg.event === 'done') {
          this.replayExportJob = undefined;
          job.resolve({ filename: msg.filename ?? 'clip', size: msg.size ?? 0 });
        } else if (msg.event === 'cancelled') {
          this.replayExportJob = undefined;
          job.reject(new DOMException(msg.error || 'Export cancelled', 'AbortError'));
        } else {
          this.replayExportJob = undefined;
          job.reject(new Error(msg.error || 'Replay export failed'));
        }
        return;
      }
      case 'native_session_reset':
        this.replay?.dispose();
        this.replay=this.playback=undefined;
        this.resetSessionUi();
        return;
      case 'native_popout_close_requested':
        if (typeof msg.slotId === 'string' && msg.slotId) {
          this.nativePopoutPool.handleNativeCloseRequested(msg.slotId);
        }
        return;
      case 'native_session_connected':
        this.updateConnection(true, true);
        this.scheduleStandalonePopoutPrewarm();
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
      case 'inspect_planes':
        this.host.inspector?.recordPlanes(msg);
        return;
      case 'inspect_reply':
        this.host.onInspectReply(msg);
        return;
      case 'stats':
        if (this.host.inspector?.isInspectorOpen) this.host.inspector.recordServerStats(msg);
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
        this.applyCacheScope(msg.id);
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
        this.output(msg.control, msg.text, msg.single ? true : undefined);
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
        if (this.playback) {
          this.playback.statpanels = { active: msg.active, panels: msg.panels };
          this.replay?.update(this.playback);
        }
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
        renderControls();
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
      case 'byond_ad':
        this.byondAdOverlay.handleEvent(msg);
        return;
      case 'reboot': {
        this.byondAdOverlay.hide();
        if (this.stopWarm) return;
        this.endSession();
        const plan = warmRejoinPlan(msg,this.joinedBoot);
        if (!plan) { this.startRebootRecovery(); return; }
        this.bootProbe?.abort();
        this.bootProbe = undefined;
        this.joinedBoot = plan.previous;
        this.resetSessionUi();
        this.sessionEnded = true;
        this.recoveryMode = 'reboot';
        this.stopWarm = watchWarmRound(this.doc,plan,()=>{
          this.cancelRecovery();
          this.send({t:'native_action',action:'reconnect',payload:{rejoin_from:plan.previous}});
        },()=>this.startRebootRecovery());
        return;
      }
      case 'replaced':
        this.byondAdOverlay.hide();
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
        this.byondAdOverlay.hide();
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
    this.byondAdOverlay.hide();
    this.acousticHud.clear();
    this.host.inspector?.toggleInspector(false);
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
    this.skinActionRowCtl?.close();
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
    this.cancelStandalonePopoutPrewarm();
    this.nativePopoutPool.destroyAll(this.getNativePopoutBridge() ?? undefined);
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
    this.byondAdOverlay.hide();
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

  private stopWarm?: ()=>void;

  private cancelRecovery(): void {
    this.stopWarm?.();
    this.stopWarm = undefined;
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
    this.invalidateTitlebarTopInset();
    if (this.mode === 'launcher') this.host.inspector?.toggleInspector(false);
    this.doc.body.dataset.nativeMode = this.mode;
    this.settingsOverlay.setAllowFloating(this.mode === 'ingame');
    this.refreshSendButton();
    if (this.mode === 'launcher') {
      this.byondAdOverlay.hide();
      this.ensureLauncher();
      this.cancelStandalonePopoutPrewarm();
      this.closeAllPopOuts();
      this.cancelRecovery();
      this.closeExitConfirmDialog(false);
      this.closeControlsHelp(false);
      this.closeLocaleMenu();
      this.releaseHeldMapKeys();
      this.setStageFocus(false);
      this.verbMenu.close();
      this.skinActionRowCtl?.close();
    } else {
      this.reportStageRect(true);
      this.layoutOverlays();
      this.fitWindows();
      this.scheduleStandalonePopoutPrewarm();
    }
  }

  private handleWindowState(m: WindowStateMsg): void {
    const nextMaximized = !!m.maximized;
    const nextFullscreen = !!m.fullscreen;
    const nextFrameless = typeof m.frameless === 'boolean' ? m.frameless : this.windowFrameless;
    const nextPlatform = m.platform ? m.platform.toLowerCase() : this.windowPlatform;
    const layoutChanged =
      !this.lastWindowState ||
      nextMaximized !== this.windowMaximized ||
      nextFullscreen !== this.fullscreen ||
      nextFrameless !== this.windowFrameless ||
      nextPlatform !== this.windowPlatform;
    this.lastWindowState = m;
    this.windowMaximized = nextMaximized;
    this.fullscreen = nextFullscreen;
    this.windowFrameless = nextFrameless;
    if (layoutChanged) {
      this.doc.body.dataset.windowMaximized = String(this.windowMaximized);
      this.doc.body.dataset.windowFullscreen = String(this.fullscreen);
      this.doc.body.dataset.windowFrameless = String(this.windowFrameless);
      if (m.platform) {
        this.windowPlatform = nextPlatform;
        this.doc.body.dataset.windowPlatform = m.platform;
        if (this.windowPlatform === 'windows') {
          this.cancelStandalonePopoutPrewarm();
        }
      }
      this.invalidateTitlebarTopInset();
      this.renderFullscreenButton();
      this.renderChromeLabels();
    }
    this._launcher?.applyWindowState(m);
    if (layoutChanged && this.mode === 'ingame') {
      this.reportStageRect(true);
      this.layoutOverlays();
      this.fitWindows();
    }
  }

  private handleNativeSettingsState(m: NativeSettingsStateMsg): void {
    this.invalidateTitlebarTopInset();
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
      this.host.inspector?.setDeveloperMode(this.developerMode);
      if (!this.developerMode) this.f3Visible = false;
      this.renderStatus();
      renderControls();
    }
    const rawStandalone = rawMsg.standaloneGameWindows ?? rawMsg.standalone_game_windows;
    if (typeof rawStandalone === 'boolean') {
      this.applyStandaloneGameWindowsSetting(rawStandalone);
    }
    this.lastSettingsState = this.lastSettingsState ? { ...this.lastSettingsState, ...m } : { ...m };
    if (this._launcher) this._launcher.applySettingsState(m);
    else this.settingsOverlay.applySettingsState(m);
  }

  private handleNativeTelemetry(m: NativeTelemetryMsg): void {
    this.settingsOverlay.applyTelemetry(m);
  }

  private handleLauncherState(m: LauncherStateMsg): void {
    this.lastLauncherState = m;
    this._launcher?.applyLauncherState(m);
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
    const launcher = this.mode === 'launcher' ? this.ensureLauncher() : null;
    if (launcher) {
      launcher.showToast(m.message, severity, ttlMs);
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
    this.lastLauncherAuthFeedback = m;
    this._launcher?.applyAuthFeedback(m);
  }

  private handleUpdaterState(m: UpdaterStateMsg): void {
    this.lastUpdaterState = m;
    this.settingsOverlay.applyUpdaterState(m);
    this._launcher?.applyUpdaterState(m);
  }

  private handleStudioEmbedOpen(m: StudioEmbedOpenMsg): void {
    const launcher = this.mode === 'launcher' ? this.ensureLauncher() : this._launcher;
    launcher?.openEmbeddedStudio(m);
  }

  private syncIframeMute(muted: boolean): void {
    this.muted = muted;
    this.renderQuickMuteButton();
    for (const w of this.windows.values()) {
      this.postToWindowFrame(w, { dmrunMuted: this.muted });
    }
  }

  protected override notifyPopupBlocked(): void {
    if (!this.recoveryToast) {
      this.showToast(text('windowPopOutBlocked'), {
        severity: 'warning',
        dismissible: true,
        autoDismissMs: 5000,
      });
    } else {
      super.notifyPopupBlocked();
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
    renderControls();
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
    renderControls();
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
    this.replay?.syncSidebar();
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
      let cancelPendingDrag: (() => void) | null = null;
      signal.addEventListener('abort', () => {
        cancelPendingDrag?.();
        cancelPendingDrag = null;
      });
      for (const dragEl of gtb.querySelectorAll<HTMLElement>('[data-drag-region="true"]')) {
        dragEl.addEventListener('mousedown', (e) => {
          if (e.button !== 0 || this.fullscreen || this.windowMaximized || !this.windowFrameless) return;
          if ((e.target as Element | null)?.closest('button, input, select, a')) return;
          cancelPendingDrag?.();
          const startX = e.clientX;
          const startY = e.clientY;
          const onMove = (mv: MouseEvent) => {
            if ((mv.buttons & 1) === 0 || this.fullscreen || this.windowMaximized || !this.windowFrameless) {
              cleanup();
              return;
            }
            if (Math.hypot(mv.clientX - startX, mv.clientY - startY) < 4) return;
            cleanup();
            this.send({ t: 'native_action', action: 'window_drag' });
          };
          const cleanup = () => {
            this.win.removeEventListener('mousemove', onMove);
            this.win.removeEventListener('mouseup', cleanup);
            this.win.removeEventListener('blur', cleanup);
            if (cancelPendingDrag === cleanup) cancelPendingDrag = null;
          };
          cancelPendingDrag = cleanup;
          this.win.addEventListener('mousemove', onMove);
          this.win.addEventListener('mouseup', cleanup);
          this.win.addEventListener('blur', cleanup);
        }, { signal });
        dragEl.addEventListener('dblclick', (e) => {
          if ((e.target as Element | null)?.closest('button, input, select, a')) return;
          cancelPendingDrag?.();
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
    if (this.mode === 'ingame') this.fitWindows();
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
    setControlsReader(() => ({
      macros: this.macros,
      popup: !this.popupMenusEnabled ? 'off' : skinFlag(this.skinWinget('map', 'right-click'), false) ? 'shift' : 'click',
      developerMode: this.developerMode,
    }));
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
    const flushResize = () => {
      this.invalidateTitlebarTopInset();
      this.reportStageRect();
      this.layoutOverlays();
      this.fitWindows();
    };
    const armResizeFrame = () => {
      const raf = typeof this.win.requestAnimationFrame === 'function'
        ? this.win.requestAnimationFrame.bind(this.win)
        : (typeof requestAnimationFrame === 'function' ? requestAnimationFrame : null);
      if (!raf) return;
      this.resizeRaf = raf(() => {
        this.resizeRaf = undefined;
        if (this.listeners.signal.aborted) return;
        if (this.resizeDirty) {
          this.resizeDirty = false;
          flushResize();
          armResizeFrame();
        }
      });
    };
    const onResize = () => {
      if (this.listeners.signal.aborted) return;
      if (this.resizeRaf !== undefined) {
        this.resizeDirty = true;
        return;
      }
      flushResize();
      armResizeFrame();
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
    this.composing = false;
    const active = this.doc.activeElement;
    if (active && active !== this.viewEl) {
      if (active.tagName?.toUpperCase() === 'IFRAME') {
        const frame = active as HTMLIFrameElement;
        const state = this.frameOutput.get(frame);
        try {
          frame.contentWindow?.postMessage(
            { dmrunBlur: true, ...(state ? { generation: state.gen } : {}) },
            '*',
          );
        } catch { /* detached or cross-origin */ }
        frame.blur?.();
      } else if (this.isEditableTarget(active)) {
        (active as HTMLElement).blur?.();
      }
    }
    this.viewEl.focus({ preventScroll: true });
    this.setStageFocus(true);
    this.refreshInputMode();
  }

  protected setStageFocus(focused: boolean, restoreIme = false): void {
    // The body accepts map keys before the first map click. In that case
    // moving to chat must still release them even if stageFocused was false.
    if (!focused) this.releaseHeldMapKeys();
    else this.releaseFrameWalk();
    if (focused) {
      if (this.stageFocused === focused) return;
      this.stageFocused = true;
      this.imeSuppressed = true;
      this.send({ t: 'stage_focus', focused: true });
      return;
    }
    const shouldRestore = restoreIme && this.imeSuppressed;
    if (this.stageFocused === false && !shouldRestore) return;
    this.stageFocused = false;
    if (shouldRestore) {
      this.imeSuppressed = false;
      this.send({ t: 'stage_focus', focused: false, restoreIme: true });
    } else {
      this.send({ t: 'stage_focus', focused: false });
    }
  }

  protected releaseFrameWalk(frame = this.walkFrame): void {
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
    // Prevent Ctrl/Meta+Wheel native WebKitGTK/browser zoom on host-shell chrome while letting
    // TGUI iframes receive and handle their own per-window Ctrl+Wheel zoom.
    this.doc.addEventListener('wheel', (e) => {
      if (e.ctrlKey || e.metaKey) e.preventDefault();
    }, { passive: false, signal });

    this.doc.addEventListener('keydown', e => {
      if (this.mode !== 'ingame' || !isSettingsShortcut(e) || this.composing || this.exitConfirmEl ||
          this.doc.querySelector('.modal, dialog[open], .dm-cselect-menu, .map-context')) return;
      e.preventDefault();
      e.stopPropagation();
      this.toggleSettingsDrawer();
    }, { capture: true, signal });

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
    let moveTimer: ReturnType<typeof setTimeout> | undefined;
    const cancelMoveSchedulers = () => {
      if (moveTimer !== undefined) {
        clearTimeout(moveTimer);
        moveTimer = undefined;
      }
    };
    const flushPendingMove = () => {
      cancelMoveSchedulers();
      if (pendingMove && !signal.aborted) {
        const next = pendingMove;
        pendingMove = null;
        this.send(buildPointerMsg('move', next));
      } else {
        pendingMove = null;
      }
    };
    const pointerButtonMask = (button: number) =>
      button === 0 ? 1 : button === 2 ? 2 : button === 1 ? 4 : 0;
    const getPointerId = (e: Event): number => {
      const pid = (e as PointerEvent).pointerId;
      return typeof pid === 'number' ? pid : 0;
    };
    const matchesPointerId = (press: { pointerId: number }, e: Event): boolean => {
      const pid = (e as PointerEvent).pointerId;
      return typeof pid !== 'number' || pid === press.pointerId;
    };
    let activeViewPress: { pointerId: number; button: number; trackButtons: boolean } | null = null;
    let lastHandledViewEndEvent: Event | null = null;

    const releaseViewCapture = (pointerId: number) => {
      try {
        if (typeof this.viewEl.hasPointerCapture === 'function' && !this.viewEl.hasPointerCapture(pointerId)) return;
        this.viewEl.releasePointerCapture(pointerId);
      } catch { /* ignore */ }
    };

    const cancelActiveViewPress = () => {
      const press = activeViewPress;
      if (!press) return;
      activeViewPress = null;
      releaseViewCapture(press.pointerId);
      cancelMoveSchedulers();
      pendingMove = null;
      const [x, y] = this.mouse;
      this.send({
        t: 'map_pointer',
        kind: 'cancel',
        x,
        y,
        button: press.button,
        buttons: 0,
        deltaY: 0,
        shift: false,
        ctrl: false,
        alt: false,
      });
    };

    signal.addEventListener('abort', () => {
      cancelMoveSchedulers();
      pendingMove = null;
      activeViewPress = null;
      lastHandledViewEndEvent = null;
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
        if (moveTimer === undefined) {
          // Coalesce high-rate OS pointermove into a 125 Hz timer without calling
          // `requestAnimationFrame()`, so bare-map cursor motion never wakes up
          // WebKitGTK's full-window SHM compositor when zero DOM pixels changed.
          moveTimer = setTimeout(() => {
            moveTimer = undefined;
            flushPendingMove();
          }, 8);
        }
        return;
      }
      if (kind === 'leave') {
        this.stageOrigin = null;
      }
      const msg = buildPointerMsg(kind, e);
      if (kind === 'cancel') {
        cancelMoveSchedulers();
        pendingMove = null;
      } else if (kind === 'down' || kind === 'up' || kind === 'wheel' || kind === 'leave') {
        flushPendingMove();
      }
      this.send(msg);
    };

    const finishViewPress = (
      kind: 'up' | 'cancel',
      e: MouseEvent | PointerEvent,
      fromView: boolean,
    ) => {
      if (e === lastHandledViewEndEvent) return;
      const pointerId = getPointerId(e);
      const press = activeViewPress;
      if (fromView) {
        lastHandledViewEndEvent = e;
        if (press && matchesPointerId(press, e)) {
          const btn = e.button ?? 0;
          const btns = e.buttons ?? 0;
          if (kind === 'cancel' || btn === press.button || btns === 0) {
            activeViewPress = null;
            releaseViewCapture(press.pointerId);
          }
        } else {
          releaseViewCapture(pointerId);
        }
        emitPointer(kind, e);
        return;
      }
      if (!press || !matchesPointerId(press, e)) return;
      if (kind === 'up') {
        const btn = e.button ?? 0;
        const btns = e.buttons ?? 0;
        if (btn !== press.button && btns !== 0) return;
      }
      lastHandledViewEndEvent = e;
      activeViewPress = null;
      releaseViewCapture(press.pointerId);
      emitPointer(kind, e);
    };

    this.viewEl.addEventListener('pointerdown', (e) => {
      this.focusMap();
      if (e.button >= 0 && e.button <= 2) {
        const pointerId = getPointerId(e);
        const prev = activeViewPress;
        const prevMask = prev ? pointerButtonMask(prev.button) : 0;
        const prevStillHeld = !!prev && matchesPointerId(prev, e) && prev.button !== e.button
          && typeof e.buttons === 'number' && (e.buttons & prevMask) !== 0;
        if (!prevStillHeld) {
          activeViewPress = {
            pointerId,
            button: e.button,
            trackButtons: typeof e.buttons === 'number' && (e.buttons & pointerButtonMask(e.button)) !== 0,
          };
        }
        try { this.viewEl.setPointerCapture(pointerId); } catch { /* jsdom */ }
      }
      emitPointer('down', e);
    }, { signal });
    this.viewEl.addEventListener('pointerup', (e) => finishViewPress('up', e, true), { signal });
    this.viewEl.addEventListener('pointercancel', (e) => finishViewPress('cancel', e, true), { signal });
    this.viewEl.addEventListener('lostpointercapture', (e) => {
      const press = activeViewPress;
      if (!press || !matchesPointerId(press, e)) return;
      const pe = e as PointerEvent;
      if (typeof pe.clientX === 'number' && Number.isFinite(pe.clientX) &&
          typeof pe.clientY === 'number' && Number.isFinite(pe.clientY)) {
        activeViewPress = null;
        emitPointer('cancel', pe);
      } else {
        cancelActiveViewPress();
      }
    }, { signal });
    this.win.addEventListener('pointerup', (e) => finishViewPress('up', e, false), { signal });
    this.win.addEventListener('pointercancel', (e) => finishViewPress('cancel', e, false), { signal });
    this.viewEl.addEventListener('pointermove', (e) => {
      const press = activeViewPress;
      if (press && matchesPointerId(press, e) && press.trackButtons &&
          typeof e.buttons === 'number' && (e.buttons & pointerButtonMask(press.button)) === 0) {
        activeViewPress = null;
        releaseViewCapture(press.pointerId);
      }
      emitPointer('move', e);
    }, { signal });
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
      const wantsTextIme = !onStage && windowFocused && !this.doc.hidden && this.mode === 'ingame' && (
        this.isEditableTarget(active)
        || active?.tagName?.toUpperCase() === 'IFRAME'
        || !!this.doc.querySelector('.modal input, .modal textarea')
      );
      // The delayed parent blur check can run after a focused iframe has
      // already sent Alt. Don't release that same document's new hold.
      if (!this.walkFrame || this.walkFrame !== active || blocked || !windowFocused) {
        this.setStageFocus(onStage, wantsTextIme);
      }
      this.refreshInputMode(active);
    };

    this.doc.addEventListener('focusin', (e) => {
      const target = e.target as Element | null;
      if (!this.isEditableTarget(target)) this.composing = false;
      updateFocusState(target);
    }, { capture: true, signal });
    this.doc.addEventListener('focusout', (e) => {
      this.composing = false;
      updateFocusState(e.relatedTarget as Element | null);
    }, { capture: true, signal });
    this.win.addEventListener('focus', () => updateFocusState(this.doc.activeElement, true), { signal });
    this.win.addEventListener('blur', () => {
      this.composing = false;
      cancelActiveViewPress();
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
        cancelActiveViewPress();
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
      if (!editable && this.composing) this.composing = false;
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

      if (this.host.inspector?.isInspectorOpen && e.key === 'Escape') {
        e.preventDefault();
        this.host.inspector.toggleInspector(false);
        return;
      }
      if ((e.code === 'F4' || e.key === 'F4') && !e.ctrlKey && !e.metaKey && this.developerMode &&
          (e.shiftKey ? !e.altKey : e.altKey ? !this.macros.has('ALT+F4') : !this.macros.has('F4') && !this.macros.has('ANY'))) {
        e.preventDefault();
        if (!e.repeat) this.toggleInspector();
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
      const isModifierOnly = e.code === 'ShiftLeft' || e.code === 'ShiftRight' ||
        e.code === 'ControlLeft' || e.code === 'ControlRight' ||
        e.key === 'Shift' || e.key === 'Control';
      if (!isModifierOnly && (PREVENT_DEFAULT_MAP_CODES.has(e.code) || fKey || e.ctrlKey || e.metaKey || (e.altKey && !editable) || (isIme && !editable && !inControl))) {
        e.preventDefault();
      }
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

  protected focusPanelControl(id: 'view' | 'cmd'): void {
    if (this.mode !== 'ingame' || this.doc.querySelector(BLOCKING_SELECTOR)) return;
    if (id === 'view') this.focusMap();
    else if (!this.cmdBarEl.hidden) this.cmdEl.focus({ preventScroll: true });
    else if (this.outEl.style.display !== 'none') this.outEl.focus({ preventScroll: true });
  }

  protected canSendLine(): boolean {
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

  protected refreshInputMode(active: Element | null = this.doc.activeElement): void {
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
      const from = this.findWindowBySource(e.source);
      if (!from) return;
      this.handleWindowMessage(from, e.data, from.popout?.frame.contentWindow === e.source);
    }, { signal: this.listeners.signal });
  }

  protected override onPopoutFrameMessage(from: GameWindow, data: unknown): void {
    this.handleWindowMessage(from, data, true);
  }

  private handleWindowMessage(from: GameWindow, rawData: unknown, fromPopout: boolean): void {
    if (!rawData || typeof rawData !== 'object') return;
    const data = rawData as Record<string, any>;
    const activeFrame = fromPopout && from.popout ? from.popout.frame : from.frame;
    const state = this.frameOutput.get(activeFrame);

    if ('dmrunReleaseDirections' in data) {
      if (from.selfManaged && state && state.gen === data.generation &&
          data.dmrunReleaseDirections === true && Object.keys(data).length === 2) this.panelKeys.release(state);
      return;
    }
    if ('dmrunWalk' in data) {
      if (!from.selfManaged || !isIframeWalkMessage(data, state?.gen)) return;
      if (!data.dmrunWalk) {
        this.releaseFrameWalk(activeFrame);
        return;
      }
      // The sandboxed bridge checks its own editable fields and IME. TGUI
      // sends directions via winset; only supply its missing Alt to Rust.
      const frameActive = fromPopout
        ? !from.popout?.closed
        : (!this.doc.hidden && this.doc.hasFocus() && this.doc.activeElement === from.frame && !from.frame.inert && !from.box.inert);
      if (this.walkFrame === activeFrame || !this.canSendLine() || this.composing ||
          !frameActive || !this.shown(from) || this.doc.querySelector(BLOCKING_SELECTOR)) return;
      // Rust releases held keys on stage_focus(false), so finish that handoff first.
      if (this.stageFocused) this.setStageFocus(false);
      else this.releaseFrameWalk();
      this.walkFrame = activeFrame;
      this.send({ t: 'map_key', kind: 'down', code: 'AltLeft', key: 'Alt', shift: false, ctrl: false, alt: true, repeat: false });
      return;
    }

    if (state && data.dmrunDocumentLoaded === state.gen) {
      state.ready = true;
      if (from.id === 'tooltip') this.syncTooltipFonts(from);
      this.postBox(from);
      this.postToWindowFrame(from, { dmrunMuted: this.muted });
      for (const item of state.queue.splice(0)) {
        this.postToWindowFrame(from, { dmrunOutput: item, generation: state.gen });
      }
      if (from.docked === 'stat') {
        state.dockReady = true;
        this.showDocked(from);
      }
      this.focusWindowIfRequested(from);
      return;
    }

    if (data.generation !== undefined && data.generation !== state?.gen) return;

    if (data.dmrunEscape === true && state && data.generation === state.gen && from.overlay && this.shown(from) &&
        !this.doc.querySelector(BLOCKING_SELECTOR)) {
      const macro = this.macros.get('ESCAPE');
      if (macro) {
        this.runCommand(macro.command, 'Escape');
      } else {
        this.send({ t: 'map_key', kind: 'down', code: 'Escape', key: 'Escape', shift: false, ctrl: false, alt: false, repeat: false });
        this.send({ t: 'map_key', kind: 'up', code: 'Escape', key: 'Escape', shift: false, ctrl: false, alt: false, repeat: false });
      }
    }

    if (isIframeHotkeyPayload(data.dmrunHotkey) && state && data.generation === state.gen &&
        this.mode !== 'launcher' && !this.composing && !this.doc.hidden &&
        !this.doc.querySelector(BLOCKING_SELECTOR)) {
      const hk = data.dmrunHotkey;
      if (fromPopout && hk.code === 'F4' && hk.alt) {
        // Do not hijack OS Alt+F4 in standalone popout windows for developer Inspector or map keys.
        return;
      }
      if (hk.code === 'F11' && !hk.ctrl && !hk.alt && !hk.shift && !this.macros.has('F11')) {
        if (hk.kind === 'down' && !hk.repeat) this.toggleFullscreen();
      } else if (hk.code === 'F4' && !hk.ctrl && this.developerMode &&
          (hk.shift ? !hk.alt : hk.alt ? !this.macros.has('ALT+F4') : !this.macros.has('F4') && !this.macros.has('ANY'))) {
        if (hk.kind === 'down' && !hk.repeat) this.toggleInspector();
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

    if (fromPopout && from.popout && !from.popout.closed && from.popout.isNativeManaged && state && data.generation === state.gen) {
      if (data.dmrunNativePopoutDrag === true) {
        from.popout.startNativeDrag();
        return;
      }
      if (typeof data.dmrunNativePopoutResize === 'string') {
        const dir = data.dmrunNativePopoutResize.toLowerCase();
        if (dir === 'n' || dir === 's' || dir === 'e' || dir === 'w' ||
            dir === 'ne' || dir === 'nw' || dir === 'se' || dir === 'sw') {
          from.popout.startNativeResize(dir as NativePopoutResizeDir);
        }
        return;
      }
    }

    if (!fromPopout && data.dmrunFocus === true && state && data.generation === state.gen && !from.box.inert) {
      this.clearFrameHostSelection(from.frame);
      this.floating.focus(from.id);
    }

    if (!fromPopout && !from.popout && 'dmrunDragZone' in data && isDragZonePayload(data.dmrunDragZone) && state && data.generation === state.gen &&
        from.selfManaged && !from.docked && !from.overlay && !from.utility) {
      this.updateWindowDragStrip(from, data.dmrunDragZone);
    }

    if (!fromPopout && !from.popout && isIframeDragStartPayload(data.dmrunDragStart) && state && data.generation === state.gen &&
        from.selfManaged && !from.docked && !from.overlay && !from.utility && !from.box.inert && this.shown(from)) {
      this.startIframeDrag(from, state, data.dmrunDragStart);
    }

    if (!fromPopout && isIframeDragMovePayload(data.dmrunDragMove) && state && data.generation === state.gen &&
        this.activeIframeDrag?.windowId === from.id) {
      const move = data.dmrunDragMove;
      if (typeof move.dx === 'number' && typeof move.dy === 'number') {
        this.activeIframeDrag.moveByDelta(move.dx, move.dy);
      } else if (typeof move.clientX === 'number' && typeof move.clientY === 'number') {
        this.activeIframeDrag.moveByIframeClient(move.clientX, move.clientY, move.seq);
      }
    }

    if (!fromPopout && data.dmrunDragCancel && state && data.generation === state.gen && this.activeIframeDrag?.windowId === from.id) {
      const cancel = typeof data.dmrunDragCancel === 'object' ? data.dmrunDragCancel : null;
      const notify = !!cancel?.notify;
      if (notify && typeof cancel?.dx === 'number' && Number.isFinite(cancel.dx) &&
          typeof cancel?.dy === 'number' && Number.isFinite(cancel.dy)) {
        this.activeIframeDrag.moveByDelta(cancel.dx, cancel.dy);
      }
      this.activeIframeDrag.stop(notify);
    }

    if (from.docked === 'chat' && state && data.generation === state.gen && typeof data.dmrunCommandInput === 'boolean') {
      from.providesInput = data.dmrunCommandInput;
      this.updateCommandBar();
    }

    if (from.docked && state && data.generation === state.gen && isDockedBrowserReadyMessage(data)) {
      state.dockReady = true;
      this.showDocked(from);
    }

    const href = data.dmrunTopic;
    if (typeof href === 'string') {
      this.send({ t: 'topic', href, window: from.id });
    }

    const call = data.dmrunCall;
    if (typeof call === 'string' && data.generation === state?.gen) {
      this.windowCall(from, call, data.geometrySequence);
    }

    if (isSubMapSyncPayload(data.dmrunSubmap) && data.generation === state?.gen) {
      this.applySubMapSync(from, data.dmrunSubmap);
    }

    const lg = data.dmrunLog;
    if (lg && typeof lg.text === 'string') {
      (lg.level === 'error' ? console.error : lg.level === 'warn' ? console.warn : console.log)(`[${from.id}] ${lg.text}`);
    }

    const st = data.dmrunStorage;
    if (st && typeof st.id === 'number') {
      this.postToWindowFrame(from, {
        dmrunStorageReply: { id: st.id, value: this.handleStorage(st) },
        generation: state?.gen,
      });
    }
  }

  // ---------- Skin & fonts ----------

  protected fontsReady = (): void => {
    this.syncTooltipFonts();
  };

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



  // ---------- Browser windows, overlays, docked panels ----------

  private invalidateTitlebarTopInset(): void {
    this.cachedTitlebarHeight = null;
  }

  private titlebarTopInset(viewportHeight = this.win.innerHeight || 720): number {
    const titlebar = this.maybeEl('game-titlebar');
    if (!titlebar) return 0;
    if (this.cachedTitlebarHeight === null) {
      this.cachedTitlebarHeight = typeof titlebar.getBoundingClientRect === 'function'
        ? titlebar.getBoundingClientRect().height
        : 0;
    }
    return computeTitlebarTopInset(this.fullscreen, this.windowFrameless, this.cachedTitlebarHeight, viewportHeight);
  }

  private fitWindows(): void {
    const width = this.win.innerWidth || 1280;
    const height = this.win.innerHeight || 720;
    this.floating.setViewport({
      width,
      height,
      top: this.titlebarTopInset(height),
    });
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

  /** Persistent hubStorage / byondstorage backed by Rust's native JSON store. */
  handleStorage(st: { op: string; key?: unknown; value?: unknown }): string | null {
    const rawKey = String(st.key ?? '');
    const vw = Math.max(320, this.win.innerWidth || 1280);
    const vh = Math.max(240, this.win.innerHeight || 720);
    const top = this.titlebarTopInset(vh);
    if (st.op === 'get') {
      let v: string | null = this.hubStore.get(rawKey) ?? null;
      if (v !== null && isCorruptedTguiGeometry(v)) {
        this.hubStore.delete(rawKey);
        this.send({ t: 'storage_remove', key: rawKey });
        v = null;
      }
      if (rawKey.endsWith('chat-state') && isMissingChatState(v)) {
        return defaultSplurtChatState();
      }
      return v === null ? null : sanitizeTguiStorageValue(v, vw, vh, top);
    }
    if (st.op === 'set') {
      const sanitized = sanitizeTguiStorageValue(String(st.value ?? ''), vw, vh, top);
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

  // ---------- Secondary maps (<ByondUi type="map"> / character_preview_map) ----------

  protected wantsMapContextMenu(e: MouseEvent): boolean {
    return this.popupMenusEnabled && (e.shiftKey || !skinFlag(this.skinWinget('map', 'right-click'), false));
  }

  handleSubmapOps(maps: Record<string, SubmapBatch>): void {
    this.subBatches.clear();
    for (const [id, batch] of Object.entries(maps)) {
      this.subBatches.set(id.toLowerCase(), batch);
    }
    if (!this.hasVisibleSubMap()) return;
    this.scheduleSubmapDraw();
  }

  private cancelSubmapSchedule(): void {
    if (this.submapRaf !== undefined) {
      const cancel = this.submapRafWin?.cancelAnimationFrame
        ?? (typeof cancelAnimationFrame === 'function' ? cancelAnimationFrame : undefined);
      try { cancel?.(this.submapRaf); } catch { /* window already torn down */ }
      this.submapRaf = undefined;
      this.submapRafWin = null;
    }
    if (this.submapTimer !== undefined) {
      clearTimeout(this.submapTimer);
      this.submapTimer = undefined;
    }
  }

  private runSubmapDraw(now: number): void {
    if (this.listeners.signal.aborted || !this.hasVisibleSubMap()) return;
    const keepAnimating = this.drawSubMaps(now);
    if (!keepAnimating || !this.hasVisibleSubMap() || this.listeners.signal.aborted) return;
    const sched = this.lastSubmapSchedule;
    if (sched.needsRaf) {
      this.scheduleSubmapDraw({ targetWin: sched.rafTargetWin });
    } else {
      const delay = Number.isFinite(sched.minDelayMs)
        ? Math.min(250, Math.max(16, Math.ceil(sched.minDelayMs)))
        : 100;
      this.scheduleSubmapDraw({ delayMs: delay });
    }
  }

  protected scheduleSubmapDraw(opts?: { delayMs?: number; targetWin?: Window | null }): void {
    if (this.listeners.signal.aborted || !this.hasVisibleSubMap()) return;
    const delayMs = opts?.delayMs;
    if (delayMs !== undefined && delayMs > 0) {
      if (this.submapRaf !== undefined || this.submapTimer !== undefined) return;
      this.submapTimer = setTimeout(() => {
        this.submapTimer = undefined;
        this.runSubmapDraw(performance.now());
      }, delayMs);
      return;
    }
    if (this.submapTimer !== undefined) {
      clearTimeout(this.submapTimer);
      this.submapTimer = undefined;
    }
    if (this.submapRaf !== undefined) return;

    let targetWin = opts?.targetWin ?? null;
    if (!targetWin) {
      let popWin: Window | null = null;
      let hasMain = false;
      for (const m of this.subMaps.values()) {
        if (m.canvas.hidden) continue;
        if (m.canvas.ownerDocument === this.doc) { hasMain = true; break; }
        const dv = m.canvas.ownerDocument?.defaultView ?? null;
        if (dv && typeof dv.requestAnimationFrame === 'function') popWin = dv;
        else { hasMain = true; break; }
      }
      if (!hasMain && popWin) targetWin = popWin;
    }

    const winRaf = targetWin && typeof targetWin.requestAnimationFrame === 'function'
      ? targetWin.requestAnimationFrame.bind(targetWin)
      : null;
    if (winRaf) {
      this.submapRafWin = targetWin;
      this.submapRaf = winRaf(() => {
        this.submapRaf = undefined;
        this.submapRafWin = null;
        // Always pass host monotonic clock so glide timestamps stay aligned across windows.
        this.runSubmapDraw(performance.now());
      });
    } else {
      this.submapRafWin = null;
      const raf = typeof requestAnimationFrame === 'function'
        ? requestAnimationFrame
        : (fn: FrameRequestCallback) => setTimeout(() => fn(performance.now()), 16) as unknown as number;
      this.submapRaf = raf((now) => {
        this.submapRaf = undefined;
        this.runSubmapDraw(now);
      });
    }
  }

  // ---------- Legacy statpanels, verbs, prompts, links, measure, render_icon ----------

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

  dispose(): void {
    this.byondAdOverlay.dispose();
    this.cancelStandalonePopoutPrewarm();
    this.closeAllPopOuts();
    this.host.inspector?.toggleInspector(false);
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
    if (this.resizeRaf !== undefined) {
      const cancel = typeof this.win.cancelAnimationFrame === 'function'
        ? this.win.cancelAnimationFrame.bind(this.win)
        : (typeof cancelAnimationFrame === 'function' ? cancelAnimationFrame : undefined);
      try { cancel?.(this.resizeRaf); } catch { /* ignore */ }
      this.resizeRaf = undefined;
    }
    this.resizeDirty = false;
    this.cancelSubmapSchedule();
    for (const w of this.windows.values()) {
      const state = this.frameOutput.get(w.frame);
      if (state?.commitRaf !== undefined && typeof cancelAnimationFrame === 'function') {
        cancelAnimationFrame(state.commitRaf);
        state.commitRaf = undefined;
      }
    }
    this.verbMenu.close();
    this.skinActionRowCtl?.dispose();
    this.replay?.dispose();
    this.settingsOverlay.dispose();
    this._launcher?.dispose();
    this._launcher = null;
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
