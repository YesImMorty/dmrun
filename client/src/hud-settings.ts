import type { AcousticMode } from './acoustic-hud.js';

interface HudSettings { acoustic: AcousticMode; lens: boolean }
const prefs = new WeakMap<Document,HudSettings>();
const key = 'dmrun-settings.hud';

/** Both shells keep these presentation preferences locally, including when
 * a legacy native host cannot persist new settings fields. */
export function hudSettings(doc: Document): Readonly<HudSettings> {
  const cached = prefs.get(doc);
  if (cached) return cached;
  const value: HudSettings = {acoustic:'off',lens:false};
  try {
    const saved = JSON.parse(doc.defaultView?.localStorage.getItem(key) ?? '{}');
    if (saved.acoustic === 'minimal' || saved.acoustic === 'accessibility') value.acoustic = saved.acoustic;
    value.lens = saved.lens === true;
  } catch { /* storage unavailable */ }
  prefs.set(doc,value);
  return value;
}

export function updateHud(doc: Document, patch: Partial<HudSettings>) {
  const value = {...hudSettings(doc),...patch};
  prefs.set(doc,value);
  try { doc.defaultView?.localStorage.setItem(key,JSON.stringify(value)); } catch { /* session only */ }
  doc.dispatchEvent(new doc.defaultView!.Event('dmrun-hud-settings'));
}
