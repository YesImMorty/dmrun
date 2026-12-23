export type QualityPreset = 'performance' | 'original' | 'high' | 'ultra' | 'custom';
type NamedPreset = Exclude<QualityPreset, 'custom'>;

export const choices = {
  fpsLimit: ['vsync', '30', '60', '90', '120', '144', '165', '240', 'uncapped'],
  scalingMode: ['fit', 'integer', 'pixel', 'stretch'],
  resolutionScale: ['auto-integer', '50%', '75%', '100%', '125%', '150%', '175%', '200%'],
  antiAliasing: ['off', 'smaa', 'sharp-bilinear', 'xbr-lite'],

  bloom: ['off', 'subtle', 'medium'],
  giQuality: ['fast', 'high'],
  tonemap: ['off', 'aces'],
} as const;
export const toggles = ['reducePlaneFilters', 'smoothLighting', 'gi2d', 'reliefSpecular', 'volumetric', 'hidpiMaptext', 'atmosphere'] as const;
export type GraphicsQuality = {
  preset: QualityPreset;
  sharpening: number;
  giIntensity: number;
  dustDensity: number;
  resolutionScale: 'auto-integer' | `${number}%`;
  fpsLimit: 'vsync' | 'uncapped' | `${number}`;
} & { [K in Exclude<keyof typeof choices, 'resolutionScale' | 'fpsLimit'>]: typeof choices[K][number] }
  & Record<typeof toggles[number], boolean>;
export type GraphicsOption = Exclude<keyof GraphicsQuality, 'preset'>;
export const selectKeys = Object.keys(choices) as (keyof typeof choices)[];
type SettingsStore = Pick<Storage, 'getItem' | 'setItem'>;
const key = 'dmrun-settings.quality';

export const MAX_GI_INTENSITY = 1.5;

export function resolutionFactor(value: unknown): number {
  const factor = typeof value === 'number' ? value
    : typeof value === 'string' && value.endsWith('%') ? Number(value.slice(0, -1)) / 100 : 1;
  return Number.isFinite(factor) ? Math.max(.5, Math.min(2, factor)) : 1;
}

export function namedPreset(name: unknown): NamedPreset | undefined {
  if (typeof name === 'string') name = name.toLowerCase();
  if (name === 'performance' || name === 'low') return 'performance';
  if (name === 'original' || name === 'classic' || name === 'crisp_pixel' || name === 'crisppixel') return 'original';
  if (name === 'high' || name === 'modern' || name === 'balanced') return 'high';
  if (name === 'ultra') return 'ultra';
}

export function qualityPreset(name: QualityPreset | 'classic' | 'modern' | 'low' | 'crisp_pixel' | 'balanced'): GraphicsQuality {
  const preset = name === 'custom' ? name : namedPreset(name) ?? 'original';
  const performance = preset === 'performance';
  const enhanced = preset === 'high' || preset === 'ultra';
  const ultra = preset === 'ultra';
  return { preset, fpsLimit: 'vsync', scalingMode: 'fit', resolutionScale: enhanced ? '100%' : 'auto-integer',
    antiAliasing: ultra ? 'smaa' : enhanced ? 'sharp-bilinear' : 'off', sharpening: ultra ? 0.25 : 0, giIntensity: 0.7,
    reducePlaneFilters: performance, smoothLighting: enhanced, bloom: ultra ? 'medium' : enhanced ? 'subtle' : 'off',
    gi2d: ultra, giQuality: 'fast', reliefSpecular: false, volumetric: ultra, dustDensity: .35,
    tonemap: enhanced ? 'aces' : 'off', hidpiMaptext: !performance, atmosphere: false };
}

export function overrideQuality(q: GraphicsQuality, option: GraphicsOption, value: unknown): GraphicsQuality {
  // A native save may use a fractional resolution or monitor-specific FPS cap.
  if (option === 'resolutionScale' && (typeof value === 'number' || typeof value === 'string' && value.endsWith('%'))) {
    const scale = Number((resolutionFactor(value) * 100).toFixed(5));
    const resolutionScale = `${scale}%` as const;
    return q.resolutionScale === resolutionScale ? q : { ...q, preset:'custom', resolutionScale };
  }
  if (option === 'fpsLimit' && typeof value === 'string' && /^[1-9]\d*$/.test(value) && Number(value) <= 0xffffffff)
    return q.fpsLimit === value ? q : { ...q, preset:'custom', fpsLimit:String(Number(value)) as `${number}` };
  if (option === 'antiAliasing') {
    if (typeof value === 'boolean') value = value ? 'smaa' : 'off';
    if (typeof value === 'string') value = value.replace('_', '-');
  }
  if (option === 'sharpening' && typeof value === 'string') {
    value = ({ low: 0.25, medium: 0.5, high: 1 } as Record<string, number>)[value] ?? Number(value);
  }
  const numeric = option === 'sharpening' || option === 'giIntensity' || option === 'dustDensity';
  if (numeric && typeof value === 'number' && Number.isFinite(value))
    value = Math.max(0, Math.min(option === 'giIntensity' ? MAX_GI_INTENSITY : 1, value));
  const valid = numeric ? Number.isFinite(value) : option in choices
    ? (choices[option as keyof typeof choices] as readonly unknown[]).includes(value)
    : typeof value === 'boolean';
  return valid && q[option] !== value ? { ...q, preset: 'custom', [option]: value } : q;
}

export function worldEffects(q: GraphicsQuality): boolean {
  return q.bloom !== 'off' || q.tonemap === 'aces' || q.gi2d || q.volumetric || q.antiAliasing === 'smaa';
}

export function protectPresentation(q: GraphicsQuality): boolean {
  return q.sharpening > 0 || q.antiAliasing === 'xbr-lite' || q.antiAliasing === 'sharp-bilinear' || q.atmosphere;
}

export function reconstructsWorldPixels(q: GraphicsQuality): boolean {
  return q.antiAliasing === 'xbr-lite' || q.antiAliasing === 'sharp-bilinear';
}

export function hasNativeWorldSurfaces(q: GraphicsQuality): boolean {
  return q.resolutionScale === 'auto-integer' || reconstructsWorldPixels(q);
}

export function applyQualityPreset(current: GraphicsQuality, preset: NamedPreset): GraphicsQuality {
  const next = qualityPreset(preset);
  const { fpsLimit, scalingMode, resolutionScale } = current;
  // Loading a saved Original profile also reads 100% as its default.
  const isDefault = resolutionScale === 'auto-integer' || (preset === 'original' && resolutionScale === '100%');
  return { ...next, fpsLimit, scalingMode,
    resolutionScale: isDefault ? next.resolutionScale
      : preset === 'performance' && parseFloat(resolutionScale) > 100 ? '100%' : resolutionScale };
}

export function normalizeQuality(saved: Record<string, unknown>, legacyScaling = 'fit'): GraphicsQuality {
  const preset = String(saved.preset).toLowerCase() === 'custom' ? 'custom' : namedPreset(saved.preset) ?? 'original';
  let q = qualityPreset(preset);
  q = overrideQuality(q, 'scalingMode', saved.mapScaling ?? saved.map_scaling ?? legacyScaling);
  q = overrideQuality(q, 'gi2d', saved.radiance_cascades);
  if (typeof saved.vsync === 'boolean' || saved.maxFps !== undefined || saved.max_fps !== undefined) {
    const cap = saved.maxFps ?? saved.max_fps;
    q = overrideQuality(q, 'fpsLimit', saved.vsync !== false ? 'vsync' : cap ? String(cap) : 'uncapped');
  }
  // Migrate the previous boolean effects and explicit upscaler.
  for (const [old, option] of Object.entries({ radianceCascades: 'gi2d', lighting: 'smoothLighting', gi: 'gi2d', relief: 'reliefSpecular' } as const))
    q = overrideQuality(q, option, saved[old]);
  if (typeof saved.filmic === 'boolean') q = overrideQuality(q, 'tonemap', saved.filmic ? 'aces' : 'off');
  if (typeof saved.cas === 'boolean') q = overrideQuality(q, 'sharpening', saved.cas ? 'medium' : '0');
  if (typeof saved.bloom === 'boolean') q = overrideQuality(q, 'bloom', saved.bloom ? 'subtle' : 'off');
  const aa = saved.upscaler ?? (typeof saved.sharp === 'boolean' ? (saved.sharp ? 'sharp-bilinear' : 'nearest') : undefined);
  q = overrideQuality(q, 'antiAliasing', aa === 'nearest' ? 'off' : aa);
  for (const option of [...selectKeys, ...toggles, 'sharpening', 'giIntensity', 'dustDensity'] as const) {
    // A named Original profile used to save display resolution as its default.
    // An explicit selection was saved as Custom and should still be restored.
    if (option === 'resolutionScale' && saved.preset === 'original' && saved[option] === '100%') continue;
    const snake = option.replace(/[A-Z]/g, letter => '_' + letter.toLowerCase());
    q = overrideQuality(q, option, saved[option] ?? saved[snake]);
  }
  q = overrideQuality(q, 'volumetric', saved.volumetricBeams ?? saved.volumetric_beams);
  // Saved overrides retain the profile label. Only interactive edits select Custom.
  return { ...q, preset };
}

export function loadQuality(storage?: SettingsStore, legacyScaling = 'fit'): GraphicsQuality {
  try {
    const saved = JSON.parse((storage ?? localStorage).getItem(key) ?? '{}');
    return normalizeQuality(saved ?? {}, legacyScaling);
  } catch { return qualityPreset('original'); }
}

export function saveQuality(quality: GraphicsQuality, storage?: SettingsStore): GraphicsQuality {
  try { (storage ?? localStorage).setItem(key, JSON.stringify(quality)); } catch { /* Storage unavailable. */ }
  return quality;
}

export interface MapSize { width: number; height: number }

/** Limit both the longest side and total fill cost, preserving the aspect ratio. */
export function backingSize(width: number, height: number, dpr: number, maxPixels = 3840 * 2160, maxSide = 4096): MapSize {
  const safeW = Math.max(1, width), safeH = Math.max(1, height);
  const scale = Math.min(Number.isFinite(dpr) && dpr > 0 ? dpr : 1,
    maxSide / Math.max(safeW, safeH), Math.sqrt(maxPixels / (safeW * safeH)));
  return { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) };
}

/** Resolution affects world surfaces; HUD and text keep their display backing. */
export function worldBackingSize(logical: MapSize, display: MapSize | undefined, scale: GraphicsQuality['resolutionScale']): MapSize {
  if (scale === 'auto-integer' || !display) return logical;
  return backingSize(display.width, display.height, resolutionFactor(scale));
}

/** Inverse of the source-texel footprint of one presentation pixel.
 * During minification keep ordinary bilinear sampling. */
export function sharpScale(logical: number, physical: number): number {
  return Math.max(1, physical / logical);
}
