export type QualityPreset = 'performance' | 'original' | 'high' | 'ultra' | 'custom';
type NamedPreset = Exclude<QualityPreset, 'custom'>;

export const choices = {
  fpsLimit: ['vsync', '30', '60', '90', '120', '144', '165', '240', 'uncapped'],
  scalingMode: ['fit', 'integer', 'pixel', 'stretch'],
  resolutionScale: ['auto-integer', '75%', '100%', '125%', '150%', '200%'],
  antiAliasing: ['off', 'smaa', 'sharp-bilinear', 'xbr-lite'],
  sharpening: ['0', 'low', 'medium', 'high'],
  bloom: ['off', 'subtle', 'medium'],
  giQuality: ['fast', 'high'],
  tonemap: ['off', 'aces'],
} as const;
export const toggles = ['reducePlaneFilters', 'smoothLighting', 'gi2d', 'reliefSpecular', 'volumetric', 'hidpiMaptext', 'atmosphere'] as const;
export type GraphicsQuality = {
  preset: QualityPreset;
} & { [K in keyof typeof choices]: typeof choices[K][number] }
  & Record<typeof toggles[number], boolean>;
export type GraphicsOption = Exclude<keyof GraphicsQuality, 'preset'>;
export const selectKeys = Object.keys(choices) as (keyof typeof choices)[];
type SettingsStore = Pick<Storage, 'getItem' | 'setItem'>;
const key = 'dmrun-settings.quality';

export function namedPreset(name: unknown): NamedPreset | undefined {
  if (name === 'performance' || name === 'low') return 'performance';
  if (name === 'original' || name === 'classic') return 'original';
  if (name === 'high' || name === 'modern') return 'high';
  if (name === 'ultra') return 'ultra';
}

export function qualityPreset(name: NamedPreset | 'classic' | 'modern' | 'low'): GraphicsQuality {
  const preset = namedPreset(name) ?? 'original';
  const performance = preset === 'performance';
  const enhanced = preset === 'high' || preset === 'ultra';
  const ultra = preset === 'ultra';
  return { preset, fpsLimit: 'vsync', scalingMode: 'fit', resolutionScale: enhanced ? '100%' : 'auto-integer',
    antiAliasing: 'off', sharpening: ultra ? 'medium' : enhanced ? 'low' : '0',
    reducePlaneFilters: performance, smoothLighting: enhanced, bloom: enhanced ? 'subtle' : 'off',
    gi2d: ultra, giQuality: 'fast', reliefSpecular: ultra, volumetric: ultra,
    tonemap: enhanced ? 'aces' : 'off', hidpiMaptext: !performance, atmosphere: false };
}

export function overrideQuality(q: GraphicsQuality, option: GraphicsOption, value: unknown): GraphicsQuality {
  const valid = option in choices
    ? (choices[option as keyof typeof choices] as readonly unknown[]).includes(value)
    : typeof value === 'boolean';
  return valid && q[option] !== value ? { ...q, preset: 'custom', [option]: value } : q;
}

export function worldEffects(q: GraphicsQuality): boolean {
  return q.bloom !== 'off' || q.tonemap === 'aces' || q.gi2d || q.reliefSpecular || q.volumetric || q.antiAliasing === 'smaa';
}

export function protectPresentation(q: GraphicsQuality): boolean {
  return q.sharpening !== '0' || q.antiAliasing === 'xbr-lite' || q.antiAliasing === 'sharp-bilinear' || q.atmosphere;
}

export function reconstructsWorldPixels(q: GraphicsQuality): boolean {
  return q.antiAliasing === 'xbr-lite' || q.antiAliasing === 'sharp-bilinear';
}

export function hasNativeWorldSurfaces(q: GraphicsQuality): boolean {
  return q.resolutionScale === 'auto-integer' || reconstructsWorldPixels(q);
}

export function loadQuality(storage?: SettingsStore, legacyScaling = 'fit'): GraphicsQuality {
  try {
    const saved = JSON.parse((storage ?? localStorage).getItem(key) ?? '{}');
    let q = qualityPreset(namedPreset(saved?.preset) ?? 'original');
    if (saved?.scalingMode === undefined) q = overrideQuality(q, 'scalingMode', legacyScaling);
    if (!saved || saved.preset === 'classic') return q;
    if (saved.preset === 'custom') q.preset = 'custom';
    // Migrate the previous boolean effects and explicit upscaler.
    for (const [old, option] of Object.entries({ lighting: 'smoothLighting', gi: 'gi2d', relief: 'reliefSpecular' } as const))
      q = overrideQuality(q, option, saved[old]);
    if (typeof saved.filmic === 'boolean') q = overrideQuality(q, 'tonemap', saved.filmic ? 'aces' : 'off');
    if (typeof saved.cas === 'boolean') q = overrideQuality(q, 'sharpening', saved.cas ? 'medium' : '0');
    if (typeof saved.bloom === 'boolean') q = overrideQuality(q, 'bloom', saved.bloom ? 'subtle' : 'off');
    const aa = saved.upscaler ?? (typeof saved.sharp === 'boolean' ? (saved.sharp ? 'sharp-bilinear' : 'nearest') : undefined);
    q = overrideQuality(q, 'antiAliasing', aa === 'nearest' ? 'off' : aa);
    for (const option of [...selectKeys, ...toggles]) {
      // A named Original profile used to save display resolution as its default.
      // An explicit selection was saved as Custom and should still be restored.
      if (option === 'resolutionScale' && saved.preset === 'original' && saved[option] === '100%') continue;
      q = overrideQuality(q, option, saved[option]);
    }
    return q;
  } catch { return qualityPreset('original'); }
}

export function saveQuality(quality: GraphicsQuality, storage?: SettingsStore): GraphicsQuality {
  try { (storage ?? localStorage).setItem(key, JSON.stringify(quality)); } catch { /* Storage unavailable. */ }
  return quality;
}

export interface MapSize { width: number; height: number }

/** Limit both the longest side and total fill cost, preserving the aspect ratio. */
export function backingSize(width: number, height: number, dpr: number): MapSize {
  const scale = Math.min(Number.isFinite(dpr) && dpr > 0 ? dpr : 1,
    4096 / Math.max(width, height), Math.sqrt((3840 * 2160) / (width * height)));
  return { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) };
}

/** Resolution affects world surfaces; HUD and text keep their display backing. */
export function worldBackingSize(logical: MapSize, display: MapSize | undefined, scale: GraphicsQuality['resolutionScale']): MapSize {
  if (scale === 'auto-integer' || !display) return logical;
  return backingSize(display.width, display.height, parseInt(scale) / 100);
}

/** Inverse of the source-texel footprint of one presentation pixel.
 * During minification keep ordinary bilinear sampling. */
export function sharpScale(logical: number, physical: number): number {
  return Math.max(1, physical / logical);
}
