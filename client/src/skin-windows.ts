import { serverPath } from './server-path.js';
/** Simple windows and their controls from a BYOND skin. */
import { isDetachedParent, skinFlag as enabled, skinWindowOptions, type Skin, type SkinElem } from './skin.js';
import { compositionGuard } from './input.js';
import { focusGameControl, labelControl } from './shell.js';
import { nameRestoreButton, windowButton, windowRestoreButton } from './window-chrome.js';
import { FloatingWindowManager } from './window-manager.js';

export type SkinElement = SkinElem;
export type SkinDefinition = Pick<Skin, 'windows'>;

interface SkinWindow {
  id: string;
  box: HTMLDivElement;
  body: HTMLDivElement;
  title: HTMLSpanElement;
  close: HTMLButtonElement;
  minimize: HTMLButtonElement;
  restore?: HTMLButtonElement;
  chrome: number;
  controls: Map<string, HTMLElement>;
  elements: Map<string, SkinElement>;
  wantFocus: string | null;
}

interface ResolvedControl {
  name: string;
  defs: SkinElement[];
  id: string;
  isRoot: boolean;
}

const dimensions = (value: string | undefined, separator: string): [number, number] | null => {
  const values = value?.split(separator).map(Number);
  return values?.length === 2 && values.every(Number.isFinite) ? [values[0], values[1]] : null;
};

export class SkinWindows {
  private definitions = new Map<string, SkinElement[]>();
  private clones = new Set<string>();
  private windows = new Map<string, SkinWindow>();
  private pending = new Map<string, Record<string, string>>();

  constructor(
    skin: SkinDefinition,
    private command: (command: string) => void,
    private floating = new FloatingWindowManager({ width: globalThis.innerWidth, height: globalThis.innerHeight }),
    private inputChanged?: () => void,
  ) {
    this.loadDefinitions(skin);
  }

  replace(skin: SkinDefinition) {
    const open = [...this.windows.keys()].filter(name => !this.clones.has(name));
    const pending = new Map(this.pending);
    for (const name of open) this.resetWindow(name);
    for (const name of this.definitions.keys()) if (!this.clones.has(name)) this.definitions.delete(name);
    this.loadDefinitions(skin);
    this.pending = new Map([...pending].filter(([control]) => this.resolve(control)));
    for (const name of open) if (this.definitions.has(name)) this.create(name);
    this.inputChanged?.();
  }

  private loadDefinitions(skin: SkinDefinition) {
    for (const [name, definition] of Object.entries(skin.windows)) {
      const elems = name.toLowerCase() === 'inputwindow'
        ? definition.elems.filter(e => !['input', 'inputwindow.input'].includes(e.id.toLowerCase()))
        : definition.elems;
      // Map, child and browser controls have their own layout and lifecycle.
      if (elems.some((e) => ['MAP', 'CHILD', 'BROWSER'].includes(e.type?.toUpperCase() ?? ''))) continue;
      if (!elems.some((e) => ['BUTTON', 'INPUT', 'LABEL'].includes(e.type?.toUpperCase() ?? ''))) continue;
      this.definitions.set(name.toLowerCase(), elems.map((e) => ({ ...e })));
    }
  }

  private resolve(control: string): ResolvedControl | null {
    const parts = control.toLowerCase().split('.');
    if (parts.length > 2) return null;
    const name = parts[0];
    const defs = this.definitions.get(name);
    if (!defs) return null;
    const root = (defs.find((e) => e.type?.toUpperCase() === 'MAIN') ?? defs[0]).id.toLowerCase();
    const candidate = parts[1] ?? root;
    const match = defs.find((e) => e.id.toLowerCase() === candidate || (parts[1] && e.id.toLowerCase() === control.toLowerCase()));
    if (!match) return null;
    const id = match.id.toLowerCase();
    return { name, defs, id, isRoot: id === root };
  }

  has(control: string): boolean {
    return this.resolve(control) !== null;
  }

  hasVisibleInput(): boolean {
    return [...this.windows.values()].some(window => this.shown(window) && !window.box.inert &&
      [...window.controls.values()].some(control => control instanceof HTMLInputElement &&
        !control.disabled && control.style.display !== 'none'));
  }

  private resetWindow(name: string) {
    const win = this.windows.get(name);
    this.windows.delete(name);
    const prefix = `${name}.`;
    for (const key of this.pending.keys()) {
      if (key.startsWith(prefix)) this.pending.delete(key);
    }
    if (win) {
      this.floating.unregister(win.id);
      win.restore?.remove();
      win.box.remove();
      this.inputChanged?.();
    }
  }

  /** Tear down all managed skin windows, definitions, and pending state. */
  dispose() {
    for (const name of [...this.windows.keys()]) this.resetWindow(name);
    this.definitions.clear();
    this.clones.clear();
    this.pending.clear();
  }

  /** Remove a runtime window, including its controls and queued properties. */
  destroy(control: string): boolean {
    const resolved = this.resolve(control);
    if (!resolved?.isRoot || !this.clones.delete(resolved.name)) return false;
    this.definitions.delete(resolved.name);
    this.resetWindow(resolved.name);
    return true;
  }

  /** Handle winclone() for a managed definition, using its template properties. */
  clone(src: string, dst: string): boolean {
    const srcLower = src.toLowerCase();
    const defs = this.definitions.get(srcLower);
    if (!defs) return false;
    const dstLower = dst.toLowerCase();
    if (this.definitions.has(dstLower) && (!this.clones.has(dstLower) || srcLower === dstLower)) return true;
    this.resetWindow(dstLower);
    const srcPrefix = `${srcLower}.`;
    const main = defs.find((e) => e.type?.toUpperCase() === 'MAIN') ?? defs[0];
    const copy = defs.map((e) => {
      if (e === main) return { ...e, id: dst, 'is-visible': 'false' };
      if (e.id.toLowerCase().startsWith(srcPrefix)) return { ...e, id: `${dst}.${e.id.slice(srcPrefix.length)}` };
      return { ...e };
    });
    this.definitions.set(dstLower, copy);
    this.clones.add(dstLower);
    return true;
  }

  /** Read a live or pending property of a managed skin window or control. */
  get(control: string, prop: string): string | undefined {
    const resolved = this.resolve(control);
    if (!resolved) return undefined;
    const { name, defs, id, isRoot } = resolved;
    const win = this.windows.get(name);
    const merged: SkinElement = win?.elements.get(id)
      ?? { ...(defs.find((e) => e.id.toLowerCase() === id)!), ...(this.pending.get(`${name}.${id}`) ?? {}) };
    const ctrl = win?.controls.get(id);
    switch (prop) {
      case 'is-visible':
        return String(isRoot ? (win ? this.shown(win) : enabled(merged['is-visible'], false)) : (ctrl ? ctrl.style.display !== 'none' : enabled(merged['is-visible'], true)));
      case 'is-minimized':
        return String(isRoot && win ? this.floating.isMinimized(win.id) : enabled(merged['is-minimized'], false));
      case 'is-checked':
        return String(enabled(merged['is-checked'], false));
      case 'is-disabled':
        return String(enabled(merged['is-disabled'], false));
      case 'text':
        if (ctrl && ctrl instanceof HTMLInputElement) return ctrl.value;
        return merged.text ?? '';
      case 'command':
        return merged.command ?? '';
      case 'focus':
        return ctrl && document.activeElement === ctrl ? 'true' : 'false';
      case 'pos':
        if (win && isRoot && this.shown(win)) return `${Math.round(win.box.offsetLeft)},${Math.round(win.box.offsetTop)}`;
        if (ctrl?.style.left) return `${parseInt(ctrl.style.left, 10) || 0},${parseInt(ctrl.style.top, 10) || 0}`;
        return merged.pos ?? '0,0';
      case 'inner-size':
      case 'outer-size':
        if (!isRoot) return '';
        if (win && this.shown(win)) {
          const rect = (prop === 'inner-size' ? win.body : win.box).getBoundingClientRect();
          return `${Math.round(rect.width)}x${Math.round(rect.height)}`;
        }
        return merged.size ?? '';
      case 'size': {
        const target = win ? (isRoot ? win.body : ctrl) : null;
        if (target?.style.width && target.style.height) return `${parseInt(target.style.width, 10) || 0}x${parseInt(target.style.height, 10) || 0}`;
        return merged.size ?? '';
      }
      default:
        return merged[prop] ?? '';
    }
  }

  /** Update a known window or control. Updates before showing are retained. */
  set(control: string, properties: Record<string, string>): boolean {
    const resolved = this.resolve(control);
    if (!resolved) return false;
    const { name, id, isRoot } = resolved;
    if (isRoot && isDetachedParent(properties.parent) && this.destroy(control)) return true;
    const key = `${name}.${id}`;
    this.pending.set(key, { ...this.pending.get(key), ...properties });
    const window = this.windows.get(name);
    if (window) this.apply(window, id, properties);
    else if (isRoot && enabled(properties['is-visible'], false)) this.create(name);
    this.inputChanged?.();
    return true;
  }

  private create(name: string) {
    const defs = this.definitions.get(name)!;
    const main = defs.find((e) => e.type?.toUpperCase() === 'MAIN') ?? defs[0];
    const root = main.id.toLowerCase();
    const box = document.createElement('div');
    box.className = 'win framed';
    box.dataset.skinWindow = name;
    box.style.display = 'none';
    const bar = document.createElement('div');
    bar.className = 'win-bar';
    const title = document.createElement('span');
    const id = `skin:${name}`;
    const { titlebar, canResize, canMinimize, canClose } = skinWindowOptions(main);
    const close = windowButton('×', 'windowClose', () => {
      this.set(name, { 'is-visible': 'false' });
      const command = window.elements.get(root)?.['on-close'];
      if (command) this.command(command);
    });
    const minimize = windowButton('−', 'windowMinimize', () => this.floating.minimize(id));
    close.hidden = !canClose;
    minimize.hidden = !canMinimize;
    bar.hidden = !titlebar;
    bar.append(title, windowButton('+', 'windowRecenter', () => this.floating.recenter(id)), minimize, close);
    const body = document.createElement('div');
    body.className = 'skin-window-body';
    box.tabIndex = -1;
    box.append(bar, body);
    document.body.append(box);
    const chrome = titlebar ? 38 : 2; // Titlebar and frame borders in index.html.
    const window: SkinWindow = { id, box, body, title, close, minimize, chrome,
      controls: new Map(), elements: new Map(), wantFocus: null };
    this.floating.register(id, { x: 24, y: 24, width: 302, height: 150 + chrome }, {
      box, titlebar: titlebar ? bar : undefined, canResize, canMinimize, fitViewport: true, visible: false,
      applyBounds: ({ x, y, width, height }) => {
        Object.assign(box.style, { left: `${x}px`, top: `${y}px`, width: `${width}px`, height: `${height}px` });
        body.style.width = `${Math.max(0, width - 2)}px`;
        body.style.height = `${Math.max(0, height - window.chrome)}px`;
      },
      onMinimizedChange: (minimized, hadFocus) => {
        if (minimized) {
          window.restore = windowRestoreButton(title.textContent || name, () => {
            if (this.floating.restore(id)) box.focus({ preventScroll: true });
          });
          if (hadFocus) window.restore.focus({ preventScroll: true });
        } else {
          window.restore?.remove();
          window.restore = undefined;
          this.focusPending(window);
        }
        this.inputChanged?.();
      },
    });
    this.windows.set(name, window);
    for (const element of defs) {
      const id = element.id.toLowerCase();
      window.elements.set(id, { ...element });
      if (id === root) continue;
      const type = element.type?.toUpperCase();
      const control = type === 'BUTTON'
        ? document.createElement('button')
        : type === 'INPUT'
          ? document.createElement('input')
          : type === 'LABEL'
            ? document.createElement('div')
            : null;
      if (!control) continue;
      control.dataset.skinControl = `${name}.${id}`;
      control.style.position = 'absolute';
      if (control instanceof HTMLButtonElement) {
        control.onclick = () => {
          const el = window.elements.get(id);
          const bt = el?.['button-type']?.toLowerCase();
          if (bt === 'pushbox' || bt === 'checkbox') {
            const next = enabled(el?.['is-checked'], false) ? 'false' : 'true';
            this.recordAndApply(name, window, id, { 'is-checked': next });
          } else if (bt === 'radio') {
            const group = el?.group;
            for (const [otherId, otherEl] of window.elements) {
              if (otherId !== id && otherEl.type?.toUpperCase() === 'BUTTON' && otherEl.group === group) {
                this.recordAndApply(name, window, otherId, { 'is-checked': 'false' });
              }
            }
            this.recordAndApply(name, window, id, { 'is-checked': 'true' });
          }
          const cmd = window.elements.get(id)?.command;
          if (cmd) this.command(cmd);
        };
      } else if (control instanceof HTMLInputElement) {
        control.style.boxSizing = 'border-box';
        for (const event of ['focus', 'blur'] as const) {
          control.addEventListener(event, () => {
            const command = window.elements.get(id)?.[`on-${event}`];
            if (command) this.command(command);
          });
        }
        control.addEventListener('input', () => {
          const el = window.elements.get(id);
          if (el) el.text = control.value;
        });
        const composing = compositionGuard(control);
        control.addEventListener('keydown', (e) => {
          if (composing(e)) return;
          if (e.key === 'Escape') {
            e.preventDefault();
            box.focus({ preventScroll: true });
          }
          if (e.key !== 'Enter' || e.repeat) return;
          e.preventDefault();
          const el = window.elements.get(id);
          if (!el) return;
          const cmd = el.command ?? '';
          const val = control.value;
          control.value = '';
          el.text = '';
          if (!cmd || cmd.startsWith('!')) {
            if (val.trim()) this.command(val);
          } else {
            const sep = !val || cmd.endsWith(' ') || cmd.endsWith('"') ? '' : ' ';
            this.command(`${cmd}${sep}${val}`);
          }
        });
      }
      body.append(control);
      window.controls.set(id, control);
      this.apply(window, id, element);
      this.apply(window, id, this.pending.get(`${name}.${id}`) ?? {});
    }
    this.apply(window, root, main);
    this.apply(window, root, this.pending.get(`${name}.${root}`) ?? {});
  }

  private recordAndApply(name: string, window: SkinWindow, id: string, properties: Record<string, string>) {
    const key = `${name}.${id}`;
    this.pending.set(key, { ...this.pending.get(key), ...properties });
    this.apply(window, id, properties);
  }

  private apply(window: SkinWindow, id: string, properties: Record<string, string>) {
    const element = window.elements.get(id);
    if (!element) return;
    Object.assign(element, properties);
    const root = !window.controls.has(id);
    const control = root ? window.box : window.controls.get(id)!;
    if ('is-visible' in properties) {
      const visible = enabled(properties['is-visible'], true);
      if (root && !visible && window.box.contains(document.activeElement)) focusGameControl('view');
      control.style.display = visible ? '' : 'none';
      if (root) {
        this.floating.setVisible(window.id, visible);
        if (window.restore) window.restore.hidden = !visible;
      }
    }
    if ('is-disabled' in properties) {
      const disabled = enabled(properties['is-disabled'], false);
      if (root) {
        if (disabled && control.contains(document.activeElement)) focusGameControl('view');
        control.inert = disabled;
      } else if (control instanceof HTMLButtonElement || control instanceof HTMLInputElement) control.disabled = disabled;
    }
    const size = dimensions(properties.size, 'x');
    const pos = dimensions(properties.pos, ',');
    if (root && (size || pos)) {
      const bounds = this.floating.getPreferredBounds(window.id)!;
      this.floating.setBounds(window.id, {
        x: pos?.[0] ?? bounds.x, y: pos?.[1] ?? bounds.y,
        width: size ? Math.max(0, size[0]) + 2 : bounds.width,
        height: size ? Math.max(0, size[1]) + window.chrome : bounds.height,
      });
    } else if (!root) {
      if (size) {
        control.style.width = `${Math.max(0, size[0])}px`;
        control.style.height = `${Math.max(0, size[1])}px`;
      }
      if (pos) {
        control.style.left = `${Math.max(0, pos[0])}px`;
        control.style.top = `${Math.max(0, pos[1])}px`;
      }
    }
    if (properties['background-color'] && properties['background-color'] !== 'none' && !root) {
      control.style.backgroundColor = properties['background-color'];
    }
    if (properties['text-color'] && properties['text-color'] !== 'none' && !root) {
      control.style.color = properties['text-color'];
    }
    if (root) {
      if (properties.title !== undefined) {
        window.title.textContent = properties.title;
        if (properties.title) labelControl(window.box, 'windowContentNamed', { name: properties.title });
        else labelControl(window.box, 'windowContent');
        if (window.restore) nameRestoreButton(window.restore, properties.title || element.id);
      }
      const options = skinWindowOptions(element);
      if (properties['can-close'] !== undefined) window.close.hidden = !options.canClose;
      if (properties['can-minimize'] !== undefined) {
        window.minimize.hidden = !options.canMinimize;
        this.floating.setCanMinimize(window.id, options.canMinimize);
      }
      if (properties['can-resize'] !== undefined || properties.can_resize !== undefined) {
        this.floating.setCanResize(window.id, options.canResize);
      }
      if (properties['is-minimized'] !== undefined) {
        if (options.minimized) this.floating.minimize(window.id);
        else this.floating.restore(window.id);
      }
      this.focusPending(window);
    }
    if (control instanceof HTMLButtonElement) {
      if (properties.text !== undefined) control.textContent = properties.text;
      if (properties.image !== undefined) {
        const image = properties.image.replace(/^'|'$/g, '').replace(/\\+/g, '/');
        control.style.backgroundImage = image ? `url('${serverPath('/rsc/')}${image.split('/').map(encodeURIComponent).join('/')}')` : '';
        control.style.backgroundSize = '100% 100%';
      }
      if ('is-checked' in properties || 'button-type' in properties) {
        const bt = element['button-type']?.toLowerCase();
        const checked = enabled(element['is-checked'], false);
        control.dataset.checked = String(checked);
        if (bt === 'pushbox' || bt === 'checkbox' || bt === 'radio') {
          control.setAttribute('aria-pressed', String(checked));
          control.style.outline = checked ? '2px solid #6cb4ee' : '';
        }
      }
      control.setAttribute('aria-label', element.text || element.id.replace(/_/g, ' '));
    } else if (control instanceof HTMLInputElement) {
      control.setAttribute('aria-label', element.id.split('.').at(-1)!.replace(/_/g, ' '));
      if (properties['is-password'] !== undefined) control.type = enabled(properties['is-password'], false) ? 'password' : 'text';
      if (properties.command !== undefined && properties.command.startsWith('!') && properties.text === undefined) {
        control.value = properties.command.slice(1);
        element.text = control.value;
      }
      if (properties.text !== undefined) control.value = properties.text;
      if (properties.focus === 'true' || properties.focus === '1') {
        if (this.shown(window)) this.focusLater(window, control);
        else {
          for (const [k, v] of window.controls) if (v === control) window.wantFocus = k;
        }
      }
    } else if (!root) {
      if (properties.text !== undefined) control.textContent = properties.text;
      if (properties.align) control.style.textAlign = properties.align;
    }
  }

  private shown(window: SkinWindow) {
    return window.box.style.display !== 'none' && !this.floating.isMinimized(window.id);
  }

  private focusPending(window: SkinWindow) {
    if (!window.wantFocus || !this.shown(window)) return;
    const target = window.controls.get(window.wantFocus);
    window.wantFocus = null;
    if (target) this.focusLater(window, target);
  }

  private focusLater(window: SkinWindow, target: HTMLElement) {
    setTimeout(() => {
      if (window.box.isConnected && this.shown(window) && !window.box.inert) target.focus();
    });
  }
}
