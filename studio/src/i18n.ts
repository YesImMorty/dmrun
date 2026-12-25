// 7-language Studio dictionary (zh-Hans, zh-Hant, en, ja, ko, ru, es).
export type Locale = "zh-Hans" | "zh-Hant" | "en" | "ja" | "ko" | "ru" | "es";
export type Language = Locale | "zh";
export const LOCALES: readonly Locale[] = ["zh-Hans", "zh-Hant", "en", "ja", "ko", "ru", "es"];
export const LOCALE_NAMES: Record<Locale, string> = {
  "zh-Hans": "简体中文", "zh-Hant": "繁體中文", en: "English",
  ja: "日本語", ko: "한국어", ru: "Русский", es: "Español",
};
export function normalizeLanguage(raw?: string | null, fb: Locale = "zh-Hans"): Locale {
  const n = (typeof raw === "string" ? raw : "").trim().toLowerCase().replace(/_/g, "-");
  if (/^zh-(?:hant|tw|hk|mo)(?:$|-)/.test(n)) return "zh-Hant";
  if (/^zh(?:$|-)/.test(n)) return "zh-Hans";
  for (const [re, c] of [
    [/^en(?:$|-)/, "en"],
    [/^(?:ja|jp)(?:$|-)/, "ja"],
    [/^(?:ko|kr)(?:$|-)/, "ko"],
    [/^ru(?:$|-)/, "ru"],
    [/^es(?:$|-)/, "es"],
  ] as const) {
    if (re.test(n)) return c;
  }
  return fb;
}
export function matchLanguage(raw?: string | null): Locale | undefined {
  return typeof raw === "string" && /^(?:zh|en|ja|jp|ko|kr|ru|es)(?:$|[-_])/i.test(raw.trim())
    ? normalizeLanguage(raw)
    : undefined;
}
export function browserLanguage(nav: { languages?: readonly string[]; language?: string } | undefined =
  typeof navigator === "undefined" ? undefined : navigator): Locale | undefined {
  for (const raw of [...(nav?.languages ?? []), nav?.language]) {
    const match = matchLanguage(raw);
    if (match) return match;
  }
  return undefined;
}
// Each row contains key, simplified Chinese, English, traditional Chinese,
// Japanese, Korean, Russian and Spanish. Omitted translations inherit English
// (traditional Chinese inherits simplified Chinese).
import { messages } from "./messages.ts";
export const DICT = Object.fromEntries(LOCALES.map(locale => [locale, Object.create(null)])) as
  Record<Language, Record<string, string>>;
DICT.zh = DICT["zh-Hans"];
export function addMessages(raw: string) {
  for (const line of raw.split("\n")) {
    if (!line) continue;
    const [key, zh, en, hant, ...extra] = line.split("|");
    DICT.zh[key] = zh;
    DICT.en[key] = en || zh;
    DICT["zh-Hant"][key] = hant || zh;
    LOCALES.slice(3).forEach((locale, i) => DICT[locale][key] = extra[i] || DICT.en[key]);
  }
}
addMessages(messages);
export let language: Locale = "zh-Hans";
export function setLanguage(value: Language) { language = normalizeLanguage(value); }
export function t(key: string, params: Record<string, string | number> = {}) {
  return (DICT[language][key] ?? DICT.en[key] ?? key).replace(
    /\{(\w+)\}/g,
    (match, name: string) => String(params[name] ?? match),
  );
}
