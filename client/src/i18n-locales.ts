// Shared multi-language registry, locale normalization, and canonical "Language" (文/A) SVG icon
// unified across DMRun Web Client, Web Launcher, Native Shell, and Settings Overlay.

export type Locale = 'zh-Hans' | 'zh-Hant' | 'en' | 'ja' | 'ko' | 'ru' | 'es';

export interface LocaleOption {
  readonly code: Locale;
  readonly nativeName: string;
  readonly englishName: string;
  readonly shortCode: string;
}

export const SUPPORTED_LOCALES: readonly LocaleOption[] = [
  { code: 'zh-Hans', nativeName: '简体中文', englishName: 'Simplified Chinese', shortCode: '简中' },
  { code: 'zh-Hant', nativeName: '繁體中文', englishName: 'Traditional Chinese', shortCode: '繁中' },
  { code: 'en', nativeName: 'English', englishName: 'English', shortCode: 'EN' },
  { code: 'ja', nativeName: '日本語', englishName: 'Japanese', shortCode: '日本語' },
  { code: 'ko', nativeName: '한국어', englishName: 'Korean', shortCode: '한국어' },
  { code: 'ru', nativeName: 'Русский', englishName: 'Russian', shortCode: 'RU' },
  { code: 'es', nativeName: 'Español', englishName: 'Spanish', shortCode: 'ES' },
];

export const LOCALE_CODES: readonly Locale[] = SUPPORTED_LOCALES.map((l) => l.code);

/**
 * Normalize any browser, OS, or config language tag (e.g. `zh-CN`, `zh_TW`, `ja-JP`, `ru`, `es-MX`)
 * to one of DMRun's supported `Locale` codes.
 */
export function normalizeLocale(raw?: string | null, fallback: Locale = 'zh-Hans'): Locale {
  if (!raw || typeof raw !== 'string') return fallback;
  const norm = raw.trim().toLowerCase().replace(/_/g, '-');
  if (!norm) return fallback;
  if (norm === 'zh-hant' || norm === 'zh-tw' || norm === 'zh-hk' || norm === 'zh-mo' || norm.startsWith('zh-hant-')) {
    return 'zh-Hant';
  }
  if (norm === 'zh' || norm === 'zh-hans' || norm === 'zh-cn' || norm === 'zh-sg' || norm.startsWith('zh-')) {
    return 'zh-Hans';
  }
  if (norm === 'en' || norm.startsWith('en-')) return 'en';
  if (norm === 'ja' || norm.startsWith('ja-') || norm === 'jp') return 'ja';
  if (norm === 'ko' || norm.startsWith('ko-') || norm === 'kr') return 'ko';
  if (norm === 'ru' || norm.startsWith('ru-')) return 'ru';
  if (norm === 'es' || norm.startsWith('es-')) return 'es';
  return fallback;
}

export function localeInfo(locale: Locale): LocaleOption {
  return SUPPORTED_LOCALES.find((item) => item.code === locale) ?? SUPPORTED_LOCALES[0];
}

export function resolveLocaleDict<T extends Record<string, string>>(
  dicts: Partial<Record<Locale, Partial<Record<keyof T, string>>>> & {
    readonly 'zh-Hans': T;
    readonly en: Record<keyof T, string>;
  },
  locale: Locale,
): Record<keyof T, string> {
  if (locale === 'zh-Hans') return dicts['zh-Hans'];
  if (locale === 'en') return dicts.en;
  const fallback: Record<keyof T, string> = locale === 'zh-Hant' ? dicts['zh-Hans'] : dicts.en;
  const specific = dicts[locale];
  if (!specific) return fallback;
  return { ...fallback, ...specific };
}

/**
 * Standard recognizable "Language / Translate" (文/A) glyph icon SVG paths (`viewBox="0 0 24 24"`).
 */
export const TRANSLATE_ICON_SVG =
  '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">'
  + '<path d="M5 8l6 6"/>'
  + '<path d="M4 14l6-6 2-3"/>'
  + '<path d="M2 5h12"/>'
  + '<path d="M7 2h1"/>'
  + '<path d="M22 22l-5-10-5 10"/>'
  + '<path d="M14 18h6"/>'
  + '</svg>';
