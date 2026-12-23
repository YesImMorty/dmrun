export type SkinElem = { id: string; [param: string]: string };
type SkinEntry = { id?: string; [param: string]: string | undefined };
export type SkinMacro = SkinEntry & { name?: string; command?: string; 'is-disabled'?: string };
export type SkinMenuItem = SkinEntry & { name?: string; command?: string; category?: string };
type SkinSection<T> = { elems: T[] };
export type Skin = {
  windows: Record<string, SkinSection<SkinElem>>;
  macros?: Record<string, SkinSection<SkinMacro>>;
  menus?: Record<string, SkinSection<SkinMenuItem>>;
  fonts?: string[];
};

/** Defaults supplied by the active DMF. Live winset overrides belong to the
 * connection and continue to apply when the authored skin is replaced. */
export function skinControlDefaults(skin: Skin, aliases: ReadonlyMap<string, string> = new Map()) {
  const defaults = new Map<string, SkinElem>();
  for (const [window, win] of Object.entries(skin.windows)) {
    for (const elem of win.elems) {
      defaults.set(elem.id.toLowerCase(), elem);
      defaults.set(qualifiedControl(window, elem.id), elem);
    }
  }
  for (const [name, id] of aliases) {
    const child = defaults.get(name);
    if (child?.type?.toUpperCase() === 'BROWSER') defaults.set(id, { ...child, ...defaults.get(id) });
  }
  return defaults;
}

function qualifiedControl(window: string, id: string): string {
  window = window.toLowerCase();
  id = id.toLowerCase();
  return id.startsWith(window + '.') ? id : `${window}.${id}`;
}

/** A parent value that removes a runtime-created skin control. */
export function isDetachedParent(parent: string | undefined): boolean {
  return parent !== undefined && ['', 'null', 'none'].includes(parent.trim().toLowerCase());
}

export function skinFlag(value: string | undefined, fallback: boolean): boolean {
  return value === undefined ? fallback : !/^(?:false|0)$/i.test(value.trim());
}

type MacroSet = { id: string; elems: readonly SkinMacro[] };
type SkinMacros = {
  main: string;
  mainId: string;
  active: string;
  sets: ReadonlyMap<string, MacroSet>;
};

export function loadSkinMacros(skin?: Skin): SkinMacros {
  const roots = Object.entries(skin?.windows ?? {}).flatMap(([window, { elems }]) =>
    elems.filter(e => e.type?.toUpperCase() === 'MAIN' && !skinFlag(e['is-pane'], false))
      .map(elem => ({ window, elem })));
  const root = roots.find(({ elem }) => skinFlag(elem['is-default'], false))
    ?? roots.find(({ window }) => window.toLowerCase() === 'mainwindow')
    ?? roots.find(({ elem }) => elem.macro !== undefined) ?? roots[0];
  const main = root?.window.toLowerCase() ?? 'mainwindow';
  return {
    // Skins without an explicit set can still add runtime bindings to default.
    main, mainId: root?.elem.id.toLowerCase() || main, active: root?.elem.macro ?? 'default',
    sets: new Map(Object.entries(skin?.macros ?? {}).map(([id, { elems }]) => [id.toLowerCase(), { id, elems }])),
  };
}

const macroId = (elem: SkinMacro) => elem.id ?? elem.name ?? '';

export function isMacroMainControl(state: SkinMacros, control: string): boolean {
  const id = control.toLowerCase();
  return id === state.main || id === state.mainId || id === `${state.main}.${state.mainId}`;
}

export interface ActiveMacro { control: string; command: string; repeat?: boolean }

export function activeSkinMacros(state: SkinMacros): Map<string, ActiveMacro> {
  const bindings = new Map<string, ActiveMacro>();
  const set = state.sets.get(state.active.toLowerCase());
  if (!set) return bindings;
  for (const elem of set.elems) {
    if (!elem.name || skinFlag(elem['is-disabled'], false)) continue;
    const { key, repeat } = parseMacroName(elem.name);
    const old = bindings.get(key);
    if (repeat && old && !old.repeat) continue;
    bindings.set(key, { control: `${set.id}.${macroId(elem)}`, command: elem.command ?? '', ...(repeat && { repeat }) });
  }
  return bindings;
}

/** The lookup key, with modifiers in the order macroCommand builds them. */
function parseMacroName(name: string): { key: string; repeat: boolean } {
  const [, base, suffix = ''] = /^(.+?)(\+UP|\+REP)?$/s.exec(name.toUpperCase())!;
  const held = /^(?:(?:ALT|CTRL|SHIFT)\+)+(?=.)/.exec(base)?.[0] ?? '';
  const mods = ['ALT+', 'CTRL+', 'SHIFT+'].filter(mod => held.includes(mod)).join('');
  const repeat = suffix === '+REP';
  return { key: mods + base.slice(held.length) + (repeat ? '' : suffix), repeat };
}

function macroEntry(state: SkinMacros, control: string, parent?: string) {
  const dot = control.indexOf('.');
  const id = dot < 0 ? control : control.slice(dot + 1);
  const matches = (elem: SkinMacro) => macroId(elem).toLowerCase() === id.toLowerCase();
  const set = dot < 0 ? parent : control.slice(0, dot);
  if (set !== undefined) {
    const key = set.toLowerCase();
    return { key, id, index: state.sets.get(key)?.elems.findIndex(matches) ?? -1 };
  }
  const found = [...state.sets].flatMap(([key, { elems }]) => {
    const index = elems.findIndex(matches);
    return index < 0 ? [] : [{ key, id, index }];
  });
  return found.length === 1 ? found[0] : undefined;
}

/** Apply winset to the current skin state. Undefined means it targets another kind of control. */
export function editSkinMacros(state: SkinMacros, control: string, props: Record<string, string>): SkinMacros | undefined {
  const { parent, ...attrs } = props;
  if (props.macro !== undefined && isMacroMainControl(state, control)) return { ...state, active: props.macro };
  if (props.type !== undefined && props.type.toUpperCase() !== 'MACRO') return undefined;
  const detached = isDetachedParent(parent);
  const setKey = control.toLowerCase();
  const wholeSet = state.sets.get(setKey);
  if (wholeSet && detached) {
    const sets = new Map(state.sets).set(setKey, { ...wholeSet, elems: [] });
    return { ...state, sets };
  }
  const entry = macroEntry(state, control, detached ? undefined : parent);
  const source = entry && state.sets.get(entry.key);
  const old = entry && source?.elems[entry.index];
  if (!entry || !entry.id) return undefined;
  const destination = parent ?? source?.id;
  if (!old && (detached || !destination || !attrs.name)) return source && detached ? state : undefined;

  const sets = new Map(state.sets);
  if (source) {
    const elems = source.elems.slice();
    if (old && !detached && destination?.toLowerCase() === entry.key) {
      elems[entry.index] = { ...old, ...attrs, id: old.id };
      return { ...state, sets: sets.set(entry.key, { ...source, elems }) };
    }
    if (old) {
      elems.splice(entry.index, 1);
      sets.set(entry.key, { ...source, elems });
    }
  }
  if (!detached && destination) {
    const key = destination.toLowerCase();
    const set = sets.get(key) ?? { id: destination, elems: [] };
    const elem = { ...old, ...attrs, id: old ? old.id : entry.id };
    sets.set(key, { ...set, elems: [...set.elems, elem] });
  }
  return { ...state, sets };
}

function quoteByondString(value: string): string {
  return `"${value.replace(/"/g, '\\"')}"`;
}

/** Expand wildcard `set.*` with property `*` into flat quoted keys expected by BYOND / tgui-core hotkeys. */
export function skinMacroWildcardProperties(state: SkinMacros, control: string): Record<string, string> | undefined {
  const key = control.toLowerCase();
  if (!key.endsWith('.*')) return undefined;
  const set = state.sets.get(key.slice(0, -2));
  if (!set) return undefined;
  const out: Record<string, string> = {};
  for (const elem of set.elems) {
    const id = macroId(elem);
    if (!id) continue;
    out[`${set.id}.${id}.name`] = quoteByondString(elem.name ?? '');
    out[`${set.id}.${id}.command`] = quoteByondString(elem.command ?? '');
    out[`${set.id}.${id}.is-disabled`] = String(skinFlag(elem['is-disabled'], false));
  }
  return out;
}

export function skinMacroProperty(state: SkinMacros, control: string, prop: string): string | undefined {
  const key = control.toLowerCase();
  if (prop === 'macro' && isMacroMainControl(state, control)) return state.active;
  if (!key && prop === 'macros') return [...state.sets.values()].map(set => set.id).join(';');
  if (key.endsWith('.*')) {
    const set = state.sets.get(key.slice(0, -2));
    if (!set) return undefined;
    // The server returns this single query value to DM for params2list().
    const result = new URLSearchParams();
    if (prop === '*') {
      for (const [k, v] of Object.entries(skinMacroWildcardProperties(state, control) ?? {})) {
        result.append(k, v);
      }
      return result.toString();
    }
    for (const elem of set.elems) {
      const id = macroId(elem);
      if (id) result.append(`${set.id}.${id}.${prop}`, macroProperty(elem, prop));
    }
    return result.toString();
  }
  const set = state.sets.get(key);
  if (set && prop === 'children') return set.elems.map(macroId).filter(Boolean).join(';');
  const entry = macroEntry(state, control);
  const elem = entry && state.sets.get(entry.key)?.elems[entry.index];
  return elem && macroProperty(elem, prop);
}

function macroProperty(elem: SkinMacro, prop: string): string {
  if (prop === 'id') return macroId(elem);
  if (prop === 'is-disabled') return String(skinFlag(elem[prop], false));
  return elem[prop] ?? '';
}

/** Window chrome attributes used by the host layout. */
export function skinWindowOptions(properties: Record<string, string>) {
  return {
    titlebar: skinFlag(properties.titlebar, true),
    canResize: skinFlag(properties['can-resize'] ?? properties.can_resize, true),
    canMinimize: skinFlag(properties['can-minimize'], true),
    canClose: skinFlag(properties['can-close'], true),
    minimized: skinFlag(properties['is-minimized'], false),
  };
}
/** A browser control placed over the map, with its skin geometry. */
export interface MapControl {
  id: string;
  /** Position, size and anchors as designed, in the host window's design size. */
  pos: [number, number]; size: [number, number];
  anchor1: [number, number] | null; anchor2: [number, number] | null;
  design: [number, number];
  visible: boolean;
  transparent?: boolean;
  /** The skin window holding the control */
  host?: string;
  /** Created by winset, so `parent=""` removes it */
  runtime?: boolean;
}

const pair = (s: string | undefined, sep: string): [number, number] | null => {
  const m = s?.split(sep).map(Number);
  return m && m.length === 2 && m.every(Number.isFinite) ? [m[0], m[1]] : null;
};

/** Browser controls declared in the windows that share the map's area */
export function mapOverlayControls(skin: Skin): MapControl[] {
  return mapAreaWindows(skin).flatMap((host) => skin.windows[host].elems
    .filter((e) => e.type === 'BROWSER')
    .map((e) => browserMapControl(e.id, e, host, windowDesign(skin, host))));
}

/** A browser that `winset(..., "parent=<pane>;type=browser")` creates in a window sharing the map's area */
export function runtimeMapControl(skin: Skin, id: string, props: Record<string, string>): MapControl | undefined {
  const parent = props.parent?.trim().toLowerCase();
  const host = mapAreaWindows(skin).find((name) => name.toLowerCase() === parent);
  return host ? { ...browserMapControl(id, props, host, windowDesign(skin, host)), runtime: true } : undefined;
}

/** False once a CHILD that shows this pane over the map's area switches to another pane */
export function mapPaneShown(skin: Skin, pane: string, overrides: ReadonlyMap<string, Record<string, string>>): boolean {
  for (const [window, child, side] of coveringChildren(skin)) {
    if (child[side] !== pane) continue;
    const live = { ...overrides.get(child.id.toLowerCase()), ...overrides.get(qualifiedControl(window, child.id)) }[side];
    if (live !== undefined && live.trim().toLowerCase() !== pane.toLowerCase()) return false;
  }
  return true;
}

/**
 * The window holding the MAP control, panes that show a map window over their
 * whole area (Nova's mapwindow shows map_screen through a CHILD control) and
 * panes such a CHILD shows instead of the map (lobby screens)
 */
function mapAreaWindows(skin: Skin): string[] {
  const windows = Object.entries(skin.windows);
  const mapWindow = windows.find(([, w]) => w.elems.some((e) => e.type === 'MAP'))?.[0];
  if (!mapWindow) return [];
  const hosts = [mapWindow];
  const shown = (name: string) => windows.some(([, w]) => w.elems.some((e) => e.type === 'CHILD' && (e.left === name || e.right === name)));
  const mapPane = skin.windows[mapWindow].elems.find((e) => e.id === mapWindow);
  if (!shown(mapWindow) && skinFlag(mapPane?.['is-pane'], false)) {
    // A pane no CHILD shows is swapped in at runtime, and dmrun draws the map in the main split's left pane.
    const main = loadSkinMacros(skin).main;
    const root = windows.find(([name]) => name.toLowerCase() === main)?.[1];
    const left = root?.elems.find((e) => e.type === 'CHILD' && e.left && e.right)?.left;
    if (left && skin.windows[left]) hosts.push(left);
  }
  const children = coveringChildren(skin);
  for (let i = 0; i < hosts.length; i++) {
    for (const [window, child, side] of children) {
      const pane = child[side];
      if (pane === hosts[i] && !hosts.includes(window)) hosts.push(window);
      if (window === hosts[i] && !hosts.includes(pane) && skin.windows[pane]) hosts.push(pane);
    }
  }
  return hosts;
}

function coveringChildren(skin: Skin): [string, SkinElem, 'left' | 'right'][] {
  return Object.entries(skin.windows).flatMap(([window, w]) => w.elems
    .filter((e) => e.type === 'CHILD' && !(e.left && e.right) && (e.left || e.right) && e.anchor1 === '0,0' && e.anchor2 === '100,100')
    .map((e): [string, SkinElem, 'left' | 'right'] => [window, e, e.left ? 'left' : 'right']));
}

function windowDesign(skin: Skin, window: string): [number, number] {
  return pair(skin.windows[window].elems.find((e) => e.id === window)?.size, 'x') ?? [640, 480];
}

function browserMapControl(id: string, e: Record<string, string | undefined>, host: string, design: [number, number]): MapControl {
  const anchor = (s?: string) => { const a = pair(s, ','); return a && a[0] >= 0 && a[1] >= 0 ? a : null; };
  return {
    id, pos: pair(e.pos, ',') ?? [0, 0], size: pair(e.size, 'x') ?? design,
    anchor1: anchor(e.anchor1), anchor2: anchor(e.anchor2), design, visible: skinFlag(e['is-visible'], true),
    transparent: ['none', 'transparent'].includes(e['inner-background-color'] ?? e['background-color'] ?? ''), host,
  };
}

/** A control's box at the host's actual size, following BYOND's anchors. */
export function controlBox(c: MapControl, width: number, height: number, live?: Record<string, string>): [number, number, number, number] {
  const dx = width - c.design[0], dy = height - c.design[1];
  const pos = pair(live?.pos, ',') ?? c.pos, size = pair(live?.size, 'x') ?? c.size;
  const a1 = c.anchor1, a2 = c.anchor2 ?? c.anchor1;
  const left = pos[0] + (a1 ? (a1[0] / 100) * dx : 0);
  const top = pos[1] + (a1 ? (a1[1] / 100) * dy : 0);
  const right = pos[0] + size[0] + (a2 ? (a2[0] / 100) * dx : 0);
  const bottom = pos[1] + size[1] + (a2 ? (a2[1] / 100) * dy : 0);
  return [left, top, Math.max(0, right - left), Math.max(0, bottom - top)];
}

/** Dock the traditional browser outputs and browser controls in status panes. */
export function dockedBrowserPanel(id: string, skin: Skin | null): 'stat' | 'chat' | undefined {
  if (id === 'browseroutput') return 'chat';
  if (id === 'statbrowser') return 'stat';
  const statusName = /^(?:stat|status|info)(?:browser|window|pane)?$/i;
  for (const [name, { elems }] of Object.entries(skin?.windows ?? {})) {
    if (elems.some(e => e.type?.toUpperCase() === 'BROWSER' && e.id.toLowerCase() === id &&
      (statusName.test(e.id) || statusName.test(name)))) return 'stat';
  }
}

/** Resolve browser names before a document is mounted. A dedicated browser
 * window and its only browser child share one document. Embedded controls
 * in map and split windows retain their own identity. */
export function skinBrowserAliases(skin: Skin, overlays: ReadonlyMap<string, MapControl>): Map<string, string> {
  const aliases = new Map<string, string>();
  const leaves = new Map<string, string[]>();
  const duplicateIds = new Set<string>();
  const browserIds = new Set<string>();
  for (const { elems } of Object.values(skin.windows)) {
    for (const elem of elems) {
      if (elem.type?.toUpperCase() !== 'BROWSER') continue;
      const leaf = elem.id.toLowerCase().split('.').at(-1)!;
      if (browserIds.has(leaf)) duplicateIds.add(leaf);
      browserIds.add(leaf);
    }
  }
  for (const [name, { elems }] of Object.entries(skin.windows)) {
    const window = name.toLowerCase();
    const browsers = elems.filter(e => e.type?.toUpperCase() === 'BROWSER');
    const dedicated = browsers.length === 1 &&
      elems.some(e => e.type?.toUpperCase() === 'MAIN') &&
      !elems.some(e => ['CHILD', 'MAP', 'OUTPUT'].includes(e.type?.toUpperCase()));
    for (const browser of browsers) {
      const qualified = qualifiedControl(window, browser.id);
      const leaf = qualified.slice(qualified.lastIndexOf('.') + 1);
      const overlay = overlays.has(qualified) ? qualified : overlays.has(leaf) ? leaf : undefined;
      const conventional = dockedBrowserPanel(leaf, skin) || (window === 'mainwindow' && leaf === 'tooltip');
      let id = overlay ?? leaf;
      if (!overlay && !conventional) {
        if (dedicated) id = window;
        else if (duplicateIds.has(leaf)) id = qualified;
      }
      aliases.set(qualified, id);
      if (dedicated) aliases.set(window, id);
      const targets = leaves.get(leaf) ?? [];
      targets.push(id);
      leaves.set(leaf, targets);
    }
  }
  for (const [leaf, targets] of leaves) {
    if (targets.length === 1 && !aliases.has(leaf)) aliases.set(leaf, targets[0]);
  }
  return aliases;
}

function unescapeSkinText(text: string): string {
  return text.replace(/\\([\\"nrt])/g, (_, char: string) => {
    if (char === 'n') return '\n';
    if (char === 'r') return '\r';
    if (char === 't') return '\t';
    return char;
  });
}

/** A command may arrive as DMF text, a quoted winset value or decoded text. */
export function skinCommandLines(command: string): string[] {
  if (command.startsWith('"') && command.endsWith('"')) command = unescapeSkinText(command.slice(1, -1));
  else command = command.replace(/\\\\|\\[nr]/g, value => value === '\\n' ? '\n' : value === '\\r' ? '\r' : value);
  return command.split(/\r\n?|\n/).map(line => line.trim()).filter(Boolean);
}

const DIRECTION_COMMANDS: Record<string, number> = {
  '.north': 1, '.south': 2, '.east': 4, '.west': 8,
  '.northeast': 5, '.southeast': 6, '.northwest': 9, '.southwest': 10,
};

/** The direction of a macro that only walks, or 0. */
export function directionCommand(command: string): number {
  const lines = skinCommandLines(command);
  const line = lines.length === 1 ? lines[0].toLowerCase() : '';
  return Object.hasOwn(DIRECTION_COMMANDS, line) ? DIRECTION_COMMANDS[line] : 0;
}

export function parseParams(s: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const kv of s.split(/[;&]/)) {
    if (!kv) continue;
    const i = kv.indexOf('=');
    const [k, v] = i < 0 ? [kv, ''] : [kv.slice(0, i), kv.slice(i + 1)];
    const dec = (x: string) => {
      try {
        return decodeURIComponent(x);
      } catch {
        return x;
      }
    };
    out[dec(k).trim()] = dec(v).trim().replace(/^"(.*)"$/s, '$1');
  }
  return out;
}

/** Associative-list winsets use list2params' form encoding. */
export function parseWinsetParams(s: string): Record<string, string> {
  const params: Record<string, string> = {};
  if (!/[\s";]/.test(s) && (s.includes('&') || /%[\da-f]{2}/i.test(s))) {
    Object.assign(params, Object.fromEntries(new URLSearchParams(s)));
  } else {
    const fields = /(?:^|[;&])\s*([^=;&\s]+)\s*=\s*(?:"((?:\\[\s\S]|[^"\\])*)"(?=\s*(?:[;&]|$))|([^;&]*))/g;
    for (const [, key, quoted, bare] of s.matchAll(fields)) {
      // Raw macro payloads contain percent-encoded arguments for .output.
      const value = quoted === undefined ? bare.trim() : unescapeSkinText(quoted);
      const name = key.toLowerCase();
      params[name] = value;
      if (name !== 'command') {
        try { params[name] = decodeURIComponent(value); } catch { /* Keep malformed escapes literal. */ }
      }
    }
  }
  // Existing dynamic browser/map handlers already accept an empty parent.
  if (isDetachedParent(params.parent)) params.parent = '';
  return params;
}

export interface SkinActionButton {
  id: string;
  qualifiedId: string;
  label: string;
  command: string;
  isChecked: boolean;
  tooltip?: string;
  backgroundColor?: string;
  textColor?: string;
}

const SAFE_SKIN_COLOR = /^(?:#(?:[0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})|[a-z]{3,20})$/i;

function validSkinColor(raw: string | undefined): string | undefined {
  if (!raw) return undefined;
  const v = raw.trim();
  if (!v || /^(?:none|transparent|default)$/i.test(v)) return undefined;
  return SAFE_SKIN_COLOR.test(v) ? v : undefined;
}

const ACTION_BUTTON_PROPS = new Set([
  'is-visible', 'is-disabled', 'is-checked', 'text', 'command',
  'tooltip', 'background-color', 'text-color', 'left', 'right', 'parent',
]);

export function isSkinActionPropertyUpdate(props: Record<string, string>): boolean {
  for (const key of Object.keys(props)) {
    if (ACTION_BUTTON_PROPS.has(key.toLowerCase())) return true;
  }
  return false;
}

/**
 * Project live DMF `BUTTON` controls from host-embedded toolbar/info panes
 * (`infobuttons`, `toolbar`, `topbuttons`, `buttons`, `rpane`, etc.) into a
 * host command strip, respecting live `winset` overrides (`is-visible`,
 * `is-disabled`, `is-checked`, `text`, `command`, `tooltip`, colors, `CHILD` panes).
 */
export function skinTopActionButtons(
  skin: Skin | null,
  overrides?: ReadonlyMap<string, Record<string, string>>,
): SkinActionButton[] {
  if (!skin?.windows) return [];
  const windowsByKey = new Map<string, { name: string; elems: SkinElem[] }>();
  for (const [name, section] of Object.entries(skin.windows)) {
    if (!section?.elems) continue;
    windowsByKey.set(name.toLowerCase(), { name, elems: section.elems });
  }
  if (windowsByKey.size === 0) return [];

  const mergedProps = (winKey: string, elem: SkinElem): Record<string, string> => {
    const qual = qualifiedControl(winKey, elem.id);
    const leaf = elem.id.toLowerCase();
    const leafLive = overrides?.get(leaf);
    const qualLive = qual !== leaf ? overrides?.get(qual) : undefined;
    if (!leafLive && !qualLive) return elem;
    return { ...elem, ...leafLive, ...qualLive };
  };

  const embedded = new Set<string>();
  const queue: string[] = [];
  const mainWin = loadSkinMacros(skin).main;
  for (const seed of ['mainwindow', 'mapwindow', 'default', mainWin]) {
    const k = seed.toLowerCase();
    if (!embedded.has(k)) {
      embedded.add(k);
      queue.push(k);
    }
  }
  while (queue.length > 0) {
    const winKey = queue.shift()!;
    const win = windowsByKey.get(winKey);
    if (!win) continue;
    const mainElem = win.elems.find((e) => e.type?.toUpperCase() === 'MAIN');
    if (mainElem) {
      const mp = mergedProps(winKey, mainElem);
      if (!skinFlag(mp['is-visible'], true) || skinFlag(mp['is-disabled'], false)) continue;
    }
    for (const elem of win.elems) {
      if (elem.type?.toUpperCase() !== 'CHILD') continue;
      const cp = mergedProps(winKey, elem);
      if (!skinFlag(cp['is-visible'], true)) continue;
      for (const side of ['left', 'right'] as const) {
        const target = cp[side]?.trim().toLowerCase();
        if (target && !embedded.has(target)) {
          embedded.add(target);
          queue.push(target);
        }
      }
    }
  }

  const panePriority = (key: string): number => {
    if (key === 'infobuttons' || key === 'toolbar' || key === 'topbuttons' || key === 'buttons') return 0;
    if (key === 'rpane') return 1;
    return 2;
  };
  const panes = [...windowsByKey.keys()]
    .filter((k) => embedded.has(k))
    .sort((a, b) => panePriority(a) - panePriority(b));

  const seen = new Set<string>();
  const buttons: SkinActionButton[] = [];
  for (const paneKey of panes) {
    if (paneKey === 'inputbuttons' || paneKey.endsWith('.inputbuttons')) continue;
    const win = windowsByKey.get(paneKey);
    if (!win) continue;
    const mainElem = win.elems.find((e) => e.type?.toUpperCase() === 'MAIN');
    if (mainElem) {
      const mp = mergedProps(paneKey, mainElem);
      if (!skinFlag(mp['is-visible'], true) || skinFlag(mp['is-disabled'], false)) continue;
    }
    for (const elem of win.elems) {
      if (elem.type?.toUpperCase() !== 'BUTTON') continue;
      const props = mergedProps(paneKey, elem);
      if (!skinFlag(props['is-visible'], true) || skinFlag(props['is-disabled'], false)) continue;
      const label = (props.text ?? '').trim();
      const command = (props.command ?? '').trim();
      if (!label || !command) continue;
      const commandLower = command.toLowerCase();
      if ((props['button-type'] ?? '').trim().toLowerCase() === 'pushbox' &&
          commandLower.includes('input.command')) {
        continue;
      }
      const dedupeKey = `${label.toLowerCase()}\0${commandLower}`;
      if (seen.has(dedupeKey)) continue;
      seen.add(dedupeKey);
      buttons.push({
        id: elem.id,
        qualifiedId: qualifiedControl(paneKey, elem.id),
        label,
        command,
        isChecked: skinFlag(props['is-checked'], false),
        tooltip: props.tooltip?.trim() || undefined,
        backgroundColor: validSkinColor(props['background-color']),
        textColor: validSkinColor(props['text-color']),
      });
    }
  }
  return buttons;
}
