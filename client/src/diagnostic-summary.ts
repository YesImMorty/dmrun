// Local, explicitly requested snapshot. Keep the output schema closed: accept
// only enumerated literals and coarse ranges, never serialize the source object.
interface DiagnosticState {
  client: 'web' | 'native';
  connected: boolean;
  fullscreen: boolean;
  theme?: string;
  width?: number;
  density?: number;
  uiScale?: number;
  scaling?: string;
  resolution?: number | string;
  preset?: string;
  renderer?: string;
  requested?: string;
  fallback?: string;
  chatOwnedByGame: boolean;
  audio?: string;
  muted?: boolean;
  master?: number;
  music?: number;
  sfx?: number;
  ambience?: number;
  background?: string;
}

function choice(value: unknown, ...values: string[]): string {
  return values.find(allowed => value === allowed) ?? 'unknown';
}

function positive(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0;
}

// Do not include physical dimensions, exact DPR, adapter names or volume values.
function scale(value: unknown, stops: number[]): string {
  if (!positive(value)) return 'unknown';
  // Both hosts use fixed stops. A native f32 may arrive as e.g. 1.149999976.
  const percent = value * 100;
  return stops.reduce((a, b) => Math.abs(percent - a) <= Math.abs(percent - b) ? a : b) + '%';
}

function channel(value: unknown): string {
  return value === 0 ? 'zero' : positive(value) && value <= 1 ? 'nonzero' : 'unknown';
}

function flag(value: unknown): string {
  return value === true ? 'yes' : value === false ? 'no' : 'unknown';
}

function nativeAudio(value: unknown): string {
  switch (value) {
    case 'Rodio':
    case 'Rodio + Symphonia (3A Spatial DSP)':
    case 'Rodio + Symphonia + ProTracker MOD (3A Spatial DSP)': return 'rodio';
    case 'Audio output unavailable (retry pending)': return 'unavailable';
    case 'Software Spatial DSP Mixer + ProTracker MOD (audio feature off)': return 'disabled';
    default: return 'unknown';
  }
}

export function diagnosticSummary(s: DiagnosticState): string {
  const width = !positive(s.width) ? 'unknown' : s.width < 600 ? 'small' : s.width <= 900 ? 'compact' : 'wide';
  const density = !positive(s.density) ? 'unknown' : s.density <= 1 ? '1x-or-less' : s.density < 1.75 ? 'scaled' : 'high';
  const web = s.client === 'web';
  const renderer = web ? choice(s.renderer, 'canvas', 'webgl', 'webgpu')
    : choice(s.renderer, 'Vulkan', 'Metal', 'DX12', 'Dx12', 'OpenGL', 'WebGPU', 'wgpu');
  const resolution = web ? choice(s.resolution, 'auto-integer', '75%', '100%', '125%', '150%', '200%')
    : scale(s.resolution, [50, 75, 100, 125, 150, 175, 200]);
  const lines = [
    'DMRun client diagnostics v1',
    'client=' + choice(s.client, 'web', 'native') + ' connected=' + flag(s.connected),
    'mode=' + (s.fullscreen === true ? 'fullscreen' : s.fullscreen === false ? 'windowed' : 'unknown') +
      ' theme=' + choice(s.theme, 'light', 'dark'),
    'layout=' + width + ' density=' + density,
    'ui-scale~' + scale(s.uiScale, [90, 100, 115, 125, 140]) + ' map=' + choice(s.scaling, 'fit', 'integer', 'pixel', 'stretch'),
    'resolution~' + resolution + ' quality=' + choice(s.preset, 'performance', 'crisp_pixel', 'balanced', 'original', 'high', 'ultra', 'custom'),
    'renderer=' + renderer + (web ? ' requested=' + choice(s.requested, 'auto', 'canvas', 'webgl', 'webgpu') : ''),
  ];
  if (web && renderer === 'canvas' && s.requested !== 'canvas') {
    lines.push('fallback=' + choice(s.fallback, 'gpu_unavailable', 'software_webgl', 'unsupported_scene', 'render_error', 'legacy_view'));
  }
  lines.push(
    'game-chat-input=' + flag(s.chatOwnedByGame),
    web ? 'audio-context=' + choice(s.audio, 'idle', 'running', 'suspended', 'interrupted', 'closed')
      : 'audio-backend=' + nativeAudio(s.audio),
    'muted=' + flag(s.muted) + ' background=' + choice(s.background, 'duck', 'mute', 'off'),
    'master=' + channel(s.master) + ' music=' + channel(s.music),
    'sfx=' + channel(s.sfx) + ' ambience=' + channel(s.ambience),
  );
  return lines.join('\n');
}

/** Install inside the existing help dialog. Preview is a frozen snapshot, so
 * changing state or a late clipboard response cannot change what was approved. */
export function bindDiagnosticSummary(dialog: HTMLDialogElement, read: () => DiagnosticState, signal?: AbortSignal) {
  const get = <T extends HTMLElement>(selector: string) => dialog.querySelector<T>(selector)!;
  const open = get<HTMLButtonElement>('#diagnostic-open');
  if (!open) return () => false;
  const panel = get('#diagnostic-preview');
  const copy = get<HTMLButtonElement>('#diagnostic-copy');
  const field = get<HTMLTextAreaElement>('#diagnostic-text');
  const status = get('#diagnostic-status');
  const copied = get('#diagnostic-copied');
  const manual = get('#diagnostic-manual');
  const list = get('.controls-list');
  let snapshot = '';
  let revision = 0;

  const reset = (focus = false) => {
    if (panel.hidden) return false;
    revision++;
    snapshot = field.value = '';
    copy.disabled = false;
    panel.hidden = manual.hidden = copied.hidden = true;
    list.hidden = open.hidden = false;
    if (focus) open.focus();
    return true;
  };
  open.addEventListener('click', () => {
    if (!dialog.hasAttribute('open') || !panel.hidden) return;
    snapshot = field.value = diagnosticSummary(read());
    list.hidden = open.hidden = true;
    panel.hidden = false;
    field.focus();
    field.setSelectionRange(0, 0);
    field.scrollTop = 0;
  }, { signal });
  get('#diagnostic-cancel').addEventListener('click', () => reset(true), { signal });
  copy.addEventListener('click', async () => {
    if (!snapshot || !dialog.hasAttribute('open') || copy.disabled) return;
    const id = ++revision;
    const focused = dialog.ownerDocument.activeElement === copy;
    if (field.value !== snapshot) field.value = snapshot;
    copy.disabled = true;
    manual.hidden = copied.hidden = true;
    try {
      const clipboard = dialog.ownerDocument.defaultView?.navigator.clipboard;
      if (!clipboard?.writeText) throw new Error();
      await clipboard.writeText(snapshot);
      if (id === revision) copied.hidden = false;
    } catch {
      if (id !== revision) return;
      field.value = snapshot;
      field.focus();
      field.select();
      manual.hidden = false;
    } finally {
      if (id === revision) {
        copy.disabled = false;
        if (focused && dialog.ownerDocument.activeElement === dialog.ownerDocument.body) copy.focus({ preventScroll: true });
        status.scrollIntoView?.({ block: 'nearest' });
      }
    }
  }, { signal });
  dialog.addEventListener('close', () => { if (!dialog.hasAttribute('open')) reset(); }, { signal });
  signal?.addEventListener('abort', () => reset(), { once: true });
  return reset;
}
