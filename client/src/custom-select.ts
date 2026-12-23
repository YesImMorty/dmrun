const SVG_NS = 'http://www.w3.org/2000/svg';
const NATIVE_CLASS = 'dm-cselect-native';
const TRIGGER_CLASS = 'dm-cselect-trigger';
const MENU_CLASS = 'dm-cselect-menu';
const FALLBACK_STYLE_ID = 'dm-cselect-fallback-style';

const STYLE_PROPS = ['flex', 'width', 'minWidth', 'maxWidth'] as const;
const OBSERVED_ATTRS = [
  'disabled',
  'hidden',
  'class',
  'title',
  'aria-label',
  'aria-labelledby',
  'aria-describedby',
  'style',
  'lang',
  'id',
  'multiple',
  'size',
  'data-native-select',
  'label',
  'selected',
];

// Fallback stylesheet injected automatically when a host page (such as the
// single-file Web Game Client `client/index.html`) does not bundle
// `client/src/custom-select.css`. Matches `custom-select.css` identically.
const FALLBACK_CSS = `
select.dm-cselect-native {
  position: absolute !important;
  width: 1px !important;
  height: 1px !important;
  opacity: 0 !important;
  pointer-events: none !important;
  margin: 0 !important;
  padding: 0 !important;
  border: 0 !important;
  clip-path: inset(50%) !important;
  overflow: hidden !important;
}
button.dm-cselect-trigger {
  position: relative;
  box-sizing: border-box;
  display: inline-flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
  height: 32px;
  padding: 0 9px 0 10px;
  border-radius: 8px;
  border: 1px solid var(--line-2);
  background: var(--bg-2);
  color: var(--fg);
  font: inherit;
  font-size: 12.5px;
  font-weight: 500;
  line-height: 1.25;
  text-align: left;
  cursor: pointer;
  background-image: none;
  transition: border-color .12s ease, background .12s ease, box-shadow .12s ease, color .12s ease;
}
button.dm-cselect-trigger:hover:not(:disabled) {
  border-color: var(--accent);
  background: var(--panel);
}
button.dm-cselect-trigger[aria-expanded="true"],
button.dm-cselect-trigger:focus-visible {
  outline: none;
  border-color: var(--accent);
  box-shadow: 0 0 0 3px rgb(var(--accent-rgb) / .18);
}
button.dm-cselect-trigger:disabled {
  opacity: .48;
  cursor: default;
  pointer-events: none;
}
button.dm-cselect-trigger.select {
  height: 30px;
  padding: 0 8px 0 10px;
  border-radius: 7px;
  background-image: none;
  font-size: 12.5px;
}
.account-row button.dm-cselect-trigger {
  min-width: 0;
  flex: 1;
  height: 34px;
}
#settings-panel button.dm-cselect-trigger {
  margin-inline-start: auto;
  max-width: 100%;
  min-width: 0;
  height: 30px;
}
.modal-box button.dm-cselect-trigger {
  height: 36px;
  width: 100%;
  border-radius: 7px;
}
button.dm-cselect-trigger[data-select-id="login-theme"] {
  min-height: 36px;
  height: auto;
  max-width: 45%;
  padding: 4px 9px 4px 11px;
  border-radius: 8px;
  color: #e8f9ff;
  background: #081929cd;
  border: 1px solid #95b9d263;
  font-size: 13px;
}
button.dm-cselect-trigger[data-select-id="login-theme"]:hover:not(:disabled),
button.dm-cselect-trigger[data-select-id="login-theme"][aria-expanded="true"],
button.dm-cselect-trigger[data-select-id="login-theme"]:focus-visible {
  background: #0d253be6;
  border-color: #66e6dc;
  color: #ffffff;
  box-shadow: 0 0 0 2px rgb(102 230 220 / .24);
}
button.dm-cselect-trigger[data-select-id="login-theme"] .dm-cselect-caret { color: #acc2d2; }
button.dm-cselect-trigger[data-select-id="login-theme"]:hover .dm-cselect-caret,
button.dm-cselect-trigger[data-select-id="login-theme"][aria-expanded="true"] .dm-cselect-caret { color: #66e6dc; }
.dm-cselect-label {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.dm-cselect-label:empty::before { content: "\\00a0"; }
.dm-cselect-caret {
  flex: none;
  display: inline-grid;
  place-items: center;
  width: 14px;
  height: 14px;
  color: var(--muted);
  transition: transform .16s ease, color .12s ease;
}
button.dm-cselect-trigger:hover .dm-cselect-caret,
button.dm-cselect-trigger[aria-expanded="true"] .dm-cselect-caret { color: var(--accent); }
button.dm-cselect-trigger[aria-expanded="true"] .dm-cselect-caret { transform: rotate(180deg); }
.dm-cselect-menu {
  position: fixed;
  z-index: 10050;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 5px;
  margin: 0;
  border-radius: var(--radius, 10px);
  border: 1px solid var(--line-2);
  background: var(--panel);
  color: var(--fg);
  box-shadow: var(--shadow);
  max-height: 260px;
  overflow-y: auto;
  overflow-x: hidden;
  scrollbar-width: thin;
  scrollbar-color: var(--line-2) transparent;
  font: 12.5px/1.35 var(--font);
  animation: dm-cselect-pop .11s ease-out;
}
.dm-cselect-menu::-webkit-scrollbar { width: 6px; }
.dm-cselect-menu::-webkit-scrollbar-thumb { background: var(--line-2); border-radius: 999px; }
.dm-cselect-menu::-webkit-scrollbar-track { background: transparent; }
.dm-cselect-group { display: flex; flex-direction: column; gap: 2px; }
.dm-cselect-group + .dm-cselect-group,
.dm-cselect-option + .dm-cselect-group,
.dm-cselect-group + .dm-cselect-option {
  margin-top: 3px;
  padding-top: 4px;
  border-top: 1px solid var(--line);
}
.dm-cselect-group-label {
  padding: 4px 9px 2px;
  font-size: 10.5px;
  font-weight: 650;
  letter-spacing: .04em;
  text-transform: uppercase;
  color: var(--faint);
  user-select: none;
}
button.dm-cselect-option {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  width: 100%;
  min-height: 30px;
  padding: 4px 9px;
  border: 1px solid transparent;
  border-radius: 7px;
  background: transparent;
  color: var(--fg);
  font: inherit;
  font-weight: 520;
  text-align: left;
  cursor: pointer;
  transition: background .1s ease, color .1s ease, border-color .1s ease;
}
button.dm-cselect-option:hover:not(:disabled),
button.dm-cselect-option.is-active:not(:disabled) {
  background: var(--hover);
  border-color: transparent;
}
button.dm-cselect-option[aria-selected="true"] {
  background: rgb(var(--accent-rgb) / .14);
  border-color: rgb(var(--accent-rgb) / .32);
  color: var(--accent);
  font-weight: 640;
}
button.dm-cselect-option[aria-selected="true"].is-active:not(:disabled),
button.dm-cselect-option[aria-selected="true"]:hover:not(:disabled) {
  background: rgb(var(--accent-rgb) / .22);
  border-color: rgb(var(--accent-rgb) / .45);
}
button.dm-cselect-option:disabled { opacity: .42; cursor: default; pointer-events: none; }
.dm-cselect-option-label {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.dm-cselect-check {
  flex: none;
  display: inline-grid;
  place-items: center;
  width: 14px;
  height: 14px;
  color: var(--accent);
  opacity: 0;
}
button.dm-cselect-option[aria-selected="true"] .dm-cselect-check { opacity: 1; }
@keyframes dm-cselect-pop {
  from { opacity: 0; transform: translateY(-3px) scale(.99); }
  to { opacity: 1; transform: translateY(0) scale(1); }
}
.dm-cselect-menu[data-placement="top"] { animation-name: dm-cselect-pop-up; }
@keyframes dm-cselect-pop-up {
  from { opacity: 0; transform: translateY(3px) scale(.99); }
  to { opacity: 1; transform: translateY(0) scale(1); }
}
@media (max-height: 610px) {
  button.dm-cselect-trigger[data-select-id="login-theme"] { min-height: 32px; }
}
@media (prefers-reduced-motion: reduce) {
  .dm-cselect-menu, .dm-cselect-menu[data-placement="top"], .dm-cselect-caret,
  button.dm-cselect-trigger, button.dm-cselect-option {
    animation: none !important;
    transition: none !important;
  }
}
`;

let nextUid = 0;

interface OptionItem {
  option: HTMLOptionElement;
  button: HTMLButtonElement;
  index: number;
  disabled: boolean;
  label: string;
}

interface CustomSelectBinding {
  readonly select: HTMLSelectElement;
  readonly trigger: HTMLButtonElement;
  readonly labelEl: HTMLSpanElement;
  isOpen(): boolean;
  mount(): void;
  unmount(): void;
  demote(): void;
  syncAll(): void;
  syncLabel(): void;
  syncMenuSelection(): void;
  open(initialTarget?: 'selected' | 'first' | 'last'): void;
  close(restoreFocus?: boolean): void;
  handleOpenKeydown(e: KeyboardEvent): void;
}

interface NativeSelectAccessors {
  valueDesc?: PropertyDescriptor;
  indexDesc?: PropertyDescriptor;
}

const installedDocs = new WeakSet<Document>();
const bindings = new WeakMap<HTMLSelectElement, CustomSelectBinding>();
const activeOpenByDoc = new WeakMap<Document, CustomSelectBinding>();
const patchedProtos = new WeakMap<object, NativeSelectAccessors>();

function isElementNode(node: Node | null | undefined): node is Element {
  return !!node && node.nodeType === 1;
}

function isSelectElement(node: Node | null | undefined): node is HTMLSelectElement {
  return isElementNode(node) && node.tagName === 'SELECT';
}

function shouldSkipSelect(selectEl: HTMLSelectElement): boolean {
  if (!selectEl || selectEl.tagName !== 'SELECT') return true;
  if (typeof selectEl.options === 'undefined') return true;
  if (selectEl.multiple) return true;
  if (Number(selectEl.size) > 1) return true;
  if (selectEl.dataset?.nativeSelect === 'true') return true;
  return false;
}

function ensureClientStyles(doc: Document): void {
  if (!doc.head || !doc.defaultView || typeof doc.createElement !== 'function') return;
  if (doc.getElementById(FALLBACK_STYLE_ID)) return;
  if (
    doc.documentElement?.hasAttribute?.('data-dm-cselect-css') ||
    doc.querySelector?.('style[data-dm-client-styles]')
  ) {
    return;
  }
  // Standalone Web Launcher (`style.css`) and Native Shell (`native-shell.css`) bundle `custom-select.css`.
  if (
    doc.body?.hasAttribute?.('data-launcher-mode') ||
    doc.body?.hasAttribute?.('data-native-mode')
  ) {
    return;
  }
  // Check existing inline <style> blocks without calling `getComputedStyle`, which would
  // force a synchronous RecalcStyle + Layout flush right after boot injects game styles.
  if (typeof doc.querySelectorAll === 'function') {
    const styles = doc.querySelectorAll('style');
    for (let i = 0; i < styles.length; i++) {
      if (styles[i]?.textContent?.includes('--dm-cselect-css')) return;
    }
  }
  const style = doc.createElement('style');
  style.id = FALLBACK_STYLE_ID;
  style.textContent = FALLBACK_CSS;
  doc.head.appendChild(style);
}

function ensurePrototypeAccessors(selectEl: HTMLSelectElement): NativeSelectAccessors {
  const win = selectEl.ownerDocument?.defaultView as
    | (Window & { HTMLSelectElement?: typeof HTMLSelectElement })
    | null;
  const proto: object | null = win?.HTMLSelectElement?.prototype ?? Object.getPrototypeOf(selectEl);
  if (!proto) return {};
  const cached = patchedProtos.get(proto);
  if (cached) return cached;

  const valueDesc = Object.getOwnPropertyDescriptor(proto, 'value');
  const indexDesc = Object.getOwnPropertyDescriptor(proto, 'selectedIndex');
  const accessors: NativeSelectAccessors = { valueDesc, indexDesc };
  patchedProtos.set(proto, accessors);

  if (valueDesc?.get && valueDesc?.set) {
    try {
      Object.defineProperty(proto, 'value', {
        configurable: true,
        enumerable: valueDesc.enumerable ?? true,
        get() {
          return valueDesc.get!.call(this);
        },
        set(v: string) {
          valueDesc.set!.call(this, v);
          const b = bindings.get(this as HTMLSelectElement);
          if (b) {
            b.syncLabel();
            if (b.isOpen()) b.syncMenuSelection();
          }
        },
      });
    } catch {
      // Non-configurable prototype property in exotic environment
    }
  }
  if (indexDesc?.get && indexDesc?.set) {
    try {
      Object.defineProperty(proto, 'selectedIndex', {
        configurable: true,
        enumerable: indexDesc.enumerable ?? true,
        get() {
          return indexDesc.get!.call(this);
        },
        set(v: number) {
          indexDesc.set!.call(this, v);
          const b = bindings.get(this as HTMLSelectElement);
          if (b) {
            b.syncLabel();
            if (b.isOpen()) b.syncMenuSelection();
          }
        },
      });
    } catch {
      // Non-configurable prototype property in exotic environment
    }
  }
  return accessors;
}

function createChevronSvg(doc: Document): SVGSVGElement {
  const svg = doc.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 12 12');
  svg.setAttribute('width', '12');
  svg.setAttribute('height', '12');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.65');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  const path = doc.createElementNS(SVG_NS, 'path');
  path.setAttribute('d', 'M2.5 4.25 6 7.75 9.5 4.25');
  svg.appendChild(path);
  return svg;
}

function createCheckSvg(doc: Document): SVGSVGElement {
  const svg = doc.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 14 14');
  svg.setAttribute('width', '13');
  svg.setAttribute('height', '13');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '2');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  const path = doc.createElementNS(SVG_NS, 'path');
  path.setAttribute('d', 'M2.5 7.4 5.5 10.4 11.5 3.8');
  svg.appendChild(path);
  return svg;
}

function optionText(opt: HTMLOptionElement | null | undefined): string {
  if (!opt) return '';
  return (opt.label || opt.textContent || '').trim();
}

function createBinding(selectEl: HTMLSelectElement): CustomSelectBinding {
  const doc = selectEl.ownerDocument ?? document;
  const win = doc.defaultView ?? (typeof window !== 'undefined' ? window : null);
  const uid = ++nextUid;
  const menuId = `dm-cselect-menu-${uid}`;

  const { valueDesc, indexDesc } = ensurePrototypeAccessors(selectEl);

  const readSelectedIndex = (): number => {
    if (indexDesc?.get) return Number(indexDesc.get.call(selectEl));
    return selectEl.selectedIndex;
  };

  const readValue = (): string => {
    if (valueDesc?.get) return String(valueDesc.get.call(selectEl));
    return selectEl.value;
  };

  const writeNativeSelection = (opt: HTMLOptionElement, optIndex: number): boolean => {
    const prevIdx = readSelectedIndex();
    const prevVal = readValue();
    if (valueDesc?.set) {
      valueDesc.set.call(selectEl, opt.value);
    } else {
      selectEl.value = opt.value;
    }
    if (readSelectedIndex() !== optIndex) {
      if (indexDesc?.set) {
        indexDesc.set.call(selectEl, optIndex);
      } else {
        selectEl.selectedIndex = optIndex;
      }
    }
    return readSelectedIndex() !== prevIdx || readValue() !== prevVal;
  };

  const trigger = doc.createElement('button');
  trigger.type = 'button';
  trigger.className = TRIGGER_CLASS;
  trigger.setAttribute('aria-haspopup', 'listbox');
  trigger.setAttribute('aria-expanded', 'false');
  trigger.setAttribute('data-shell-control', '');

  const labelEl = doc.createElement('span');
  labelEl.className = 'dm-cselect-label';

  const caretEl = doc.createElement('span');
  caretEl.className = 'dm-cselect-caret';
  caretEl.setAttribute('aria-hidden', 'true');
  caretEl.appendChild(createChevronSvg(doc));

  trigger.append(labelEl, caretEl);

  let openState = false;
  let menuEl: HTMLDivElement | null = null;
  let menuHost: Element | null = null;
  let optionItems: OptionItem[] = [];
  let activePos = -1;
  let openAbort: AbortController | null = null;
  let selectObserver: MutationObserver | null = null;
  let observingSelect = false;
  let syncingNative = false;
  let ignoreNextSelectClick = false;
  let typeBuffer = '';
  let typeTimer: ReturnType<typeof setTimeout> | undefined;

  const clearTypeahead = () => {
    typeBuffer = '';
    if (typeTimer !== undefined) {
      clearTimeout(typeTimer);
      typeTimer = undefined;
    }
  };

  const getSelectedOption = (): HTMLOptionElement | null => {
    const idx = readSelectedIndex();
    if (idx >= 0 && idx < selectEl.options.length) {
      return selectEl.options[idx] ?? null;
    }
    const val = readValue();
    for (let i = 0; i < selectEl.options.length; i++) {
      const opt = selectEl.options[i];
      if (opt && opt.value === val) return opt;
    }
    return selectEl.options[0] ?? null;
  };

  const syncLabel = () => {
    const selected = getSelectedOption();
    labelEl.textContent = optionText(selected);
    const optLang = selected?.getAttribute('lang');
    if (optLang) labelEl.setAttribute('lang', optLang);
    else labelEl.removeAttribute('lang');
  };

  const syncClassesAndAttrs = () => {
    const mirrored: string[] = [TRIGGER_CLASS];
    if (selectEl.classList) {
      selectEl.classList.forEach((cls) => {
        if (cls && cls !== NATIVE_CLASS && cls !== TRIGGER_CLASS) {
          mirrored.push(cls);
        }
      });
    }
    const nextClass = mirrored.join(' ');
    if (trigger.className !== nextClass) {
      trigger.className = nextClass;
    }

    trigger.disabled = Boolean(selectEl.disabled);
    trigger.hidden = Boolean(selectEl.hidden);
    trigger.title = selectEl.title || '';

    if (selectEl.id) trigger.dataset.selectId = selectEl.id;
    else delete trigger.dataset.selectId;

    for (const attr of ['aria-label', 'aria-labelledby', 'aria-describedby'] as const) {
      const val = selectEl.getAttribute(attr);
      if (val !== null) trigger.setAttribute(attr, val);
      else trigger.removeAttribute(attr);
    }

    for (const prop of STYLE_PROPS) {
      const val = selectEl.style?.[prop] ?? '';
      if (trigger.style[prop] !== val) {
        trigger.style[prop] = val;
      }
    }

    if (openState && (trigger.disabled || trigger.hidden)) {
      close(false);
    }
  };

  const ensureNativeHidden = () => {
    if (syncingNative) return;
    syncingNative = true;
    try {
      if (!selectEl.classList.contains(NATIVE_CLASS)) {
        selectEl.classList.add(NATIVE_CLASS);
      }
      if (selectEl.tabIndex !== -1) {
        selectEl.tabIndex = -1;
      }
      if (selectEl.getAttribute('aria-hidden') !== 'true') {
        selectEl.setAttribute('aria-hidden', 'true');
      }
    } finally {
      syncingNative = false;
    }
  };

  const syncMenuSelection = () => {
    if (!openState || !menuEl) return;
    const curIdx = readSelectedIndex();
    for (let i = 0; i < optionItems.length; i++) {
      const item = optionItems[i];
      const isSel = item.index === curIdx;
      item.button.setAttribute('aria-selected', String(isSel));
      item.button.classList.toggle('is-selected', isSel);
    }
  };

  const setActivePos = (pos: number, scroll = true) => {
    if (pos < 0 || pos >= optionItems.length) {
      if (activePos >= 0 && activePos < optionItems.length) {
        optionItems[activePos].button.classList.remove('is-active');
      }
      activePos = -1;
      trigger.removeAttribute('aria-activedescendant');
      return;
    }
    if (activePos >= 0 && activePos < optionItems.length && activePos !== pos) {
      optionItems[activePos].button.classList.remove('is-active');
    }
    activePos = pos;
    const item = optionItems[pos];
    item.button.classList.add('is-active');
    trigger.setAttribute('aria-activedescendant', item.button.id);
    if (scroll && typeof item.button.scrollIntoView === 'function') {
      item.button.scrollIntoView({ block: 'nearest' });
    }
  };

  const findNextEnabled = (start: number, step: 1 | -1): number => {
    const len = optionItems.length;
    if (len === 0) return -1;
    let i = start;
    while (i >= 0 && i < len) {
      if (!optionItems[i].disabled) return i;
      i += step;
    }
    return -1;
  };

  const findFirstEnabled = (): number => findNextEnabled(0, 1);
  const findLastEnabled = (): number => findNextEnabled(optionItems.length - 1, -1);

  const commitItem = (item: OptionItem, restoreFocus = true) => {
    if (item.disabled) return;
    const changed = writeNativeSelection(item.option, item.index);
    syncLabel();
    close(restoreFocus);
    if (changed) {
      const EventCtor =
        (win as (Window & { Event?: typeof Event }) | null)?.Event ?? Event;
      selectEl.dispatchEvent(new EventCtor('input', { bubbles: true }));
      selectEl.dispatchEvent(new EventCtor('change', { bubbles: true }));
    }
  };

  const populateMenu = () => {
    if (!menuEl) return;
    menuEl.replaceChildren();
    optionItems = [];
    const curIdx = readSelectedIndex();
    let itemSeq = 0;

    const appendOption = (
      container: HTMLElement,
      opt: HTMLOptionElement,
      groupDisabled: boolean,
    ) => {
      if (opt.hidden) return;
      const disabled = Boolean(groupDisabled || opt.disabled);
      const label = optionText(opt);
      const idx = opt.index;
      const btn = doc.createElement('button');
      btn.type = 'button';
      btn.id = `${menuId}-opt-${itemSeq++}`;
      btn.className = 'dm-cselect-option';
      btn.setAttribute('role', 'option');
      btn.dataset.value = opt.value;
      const isSelected = idx === curIdx;
      btn.setAttribute('aria-selected', String(isSelected));
      if (isSelected) btn.classList.add('is-selected');
      btn.tabIndex = -1;
      if (disabled) {
        btn.disabled = true;
        btn.setAttribute('aria-disabled', 'true');
      }
      if (opt.title) btn.title = opt.title;
      const optLang = opt.getAttribute('lang');
      if (optLang) btn.setAttribute('lang', optLang);

      const textSpan = doc.createElement('span');
      textSpan.className = 'dm-cselect-option-label';
      textSpan.textContent = label;

      const checkSpan = doc.createElement('span');
      checkSpan.className = 'dm-cselect-check';
      checkSpan.setAttribute('aria-hidden', 'true');
      checkSpan.appendChild(createCheckSvg(doc));

      btn.append(textSpan, checkSpan);

      const itemPos = optionItems.length;
      const item: OptionItem = {
        option: opt,
        button: btn,
        index: idx,
        disabled,
        label,
      };
      optionItems.push(item);

      btn.addEventListener('pointerenter', () => {
        if (!disabled) setActivePos(itemPos, false);
      });
      btn.addEventListener('pointerdown', (e) => {
        e.preventDefault();
      });
      btn.addEventListener('click', (e) => {
        e.preventDefault();
        e.stopPropagation();
        commitItem(item, true);
      });

      container.appendChild(btn);
    };

    for (let i = 0; i < selectEl.children.length; i++) {
      const child = selectEl.children[i];
      if (!child) continue;
      if (child.tagName === 'OPTGROUP') {
        const group = child as HTMLOptGroupElement;
        if (group.hidden) continue;
        const groupEl = doc.createElement('div');
        groupEl.className = 'dm-cselect-group';
        groupEl.setAttribute('role', 'presentation');
        if (group.label) {
          const groupLabel = doc.createElement('div');
          groupLabel.className = 'dm-cselect-group-label';
          groupLabel.setAttribute('role', 'presentation');
          groupLabel.textContent = group.label;
          groupEl.appendChild(groupLabel);
        }
        for (let j = 0; j < group.children.length; j++) {
          const optChild = group.children[j];
          if (optChild && optChild.tagName === 'OPTION') {
            appendOption(groupEl, optChild as HTMLOptionElement, Boolean(group.disabled));
          }
        }
        if (groupEl.childElementCount > 0) {
          menuEl.appendChild(groupEl);
        }
      } else if (child.tagName === 'OPTION') {
        appendOption(menuEl, child as HTMLOptionElement, false);
      }
    }
  };

  const positionMenu = () => {
    if (!menuEl || !openState) return;
    const rect = trigger.getBoundingClientRect();
    const vw = win?.innerWidth || doc.documentElement.clientWidth || 1024;
    const vh = win?.innerHeight || doc.documentElement.clientHeight || 768;

    if (rect.width === 0 && rect.height === 0) {
      close(false);
      return;
    }

    const gap = 4;
    const margin = 8;
    const maxMenuHeight = 260;

    const minWidth = Math.min(Math.max(rect.width, 120), Math.max(120, vw - margin * 2));
    menuEl.style.minWidth = `${Math.round(minWidth)}px`;
    menuEl.style.maxWidth = `${Math.max(120, vw - margin * 2)}px`;
    menuEl.style.maxHeight = `${maxMenuHeight}px`;
    menuEl.style.left = '0px';
    menuEl.style.top = '0px';

    const measuredRect = menuEl.getBoundingClientRect();
    const menuW = Math.min(
      Math.max(measuredRect.width || minWidth, minWidth),
      Math.max(120, vw - margin * 2),
    );
    const naturalH = Math.min(
      Math.max(menuEl.scrollHeight + 2, measuredRect.height || 0),
      maxMenuHeight,
    );

    let left = rect.left;
    if (left + menuW > vw - margin) {
      left = vw - margin - menuW;
    }
    left = Math.max(margin, left);

    const spaceBelow = vh - rect.bottom - gap - margin;
    const spaceAbove = rect.top - gap - margin;
    const openAbove = spaceBelow < naturalH && spaceAbove > spaceBelow;
    const availH = openAbove ? spaceAbove : spaceBelow;
    const cappedMaxH = Math.max(72, Math.min(maxMenuHeight, Math.floor(availH)));
    menuEl.style.maxHeight = `${cappedMaxH}px`;
    menuEl.dataset.placement = openAbove ? 'top' : 'bottom';

    const finalH = Math.min(naturalH, cappedMaxH);
    let top = openAbove ? rect.top - gap - finalH : rect.bottom + gap;
    top = Math.max(margin, Math.min(vh - margin - finalH, top));

    const targetLeft = Math.round(left);
    const targetTop = Math.round(top);
    menuEl.style.left = `${targetLeft}px`;
    menuEl.style.top = `${targetTop}px`;

    // Compensate if mountHost (e.g. a transformed <dialog>) establishes a fixed containing block
    const placed = menuEl.getBoundingClientRect();
    if (
      Number.isFinite(placed.left) &&
      Number.isFinite(placed.top) &&
      (Math.abs(placed.left - targetLeft) > 1 || Math.abs(placed.top - targetTop) > 1)
    ) {
      menuEl.style.left = `${Math.round(targetLeft - (placed.left - targetLeft))}px`;
      menuEl.style.top = `${Math.round(targetTop - (placed.top - targetTop))}px`;
    }
  };

  const close = (restoreFocus = false) => {
    if (!openState) return;
    openState = false;
    clearTypeahead();
    if (activeOpenByDoc.get(doc) === binding) {
      activeOpenByDoc.delete(doc);
    }
    openAbort?.abort();
    openAbort = null;
    if (menuEl) {
      menuEl.remove();
      menuEl = null;
    }
    menuHost = null;
    optionItems = [];
    activePos = -1;
    trigger.setAttribute('aria-expanded', 'false');
    trigger.removeAttribute('aria-controls');
    trigger.removeAttribute('aria-activedescendant');
    if (restoreFocus && trigger.isConnected && !trigger.disabled && !trigger.hidden) {
      trigger.focus({ preventScroll: true });
    }
  };

  const open = (initialTarget: 'selected' | 'first' | 'last' = 'selected') => {
    if (trigger.disabled || trigger.hidden || !trigger.isConnected) return;

    const existing = activeOpenByDoc.get(doc);
    if (existing && existing !== binding) {
      existing.close(false);
    }
    if (openState) {
      positionMenu();
      return;
    }

    menuEl = doc.createElement('div');
    menuEl.id = menuId;
    menuEl.className = MENU_CLASS;
    menuEl.setAttribute('role', 'listbox');
    menuEl.setAttribute('data-shell-control', '');
    const ariaLabel = trigger.getAttribute('aria-label');
    if (ariaLabel) menuEl.setAttribute('aria-label', ariaLabel);
    const ariaLabelledBy = trigger.getAttribute('aria-labelledby');
    if (ariaLabelledBy) menuEl.setAttribute('aria-labelledby', ariaLabelledBy);

    populateMenu();
    if (optionItems.length === 0) {
      menuEl = null;
      return;
    }

    // Mount inside closest open <dialog> (top-layer above ::backdrop) or open
    // Web Client #player-settings (keeps composedPath inside <details>) or body.
    menuHost =
      selectEl.closest('dialog[open]') ??
      selectEl.closest('#player-settings[open]') ??
      doc.body;
    if (!menuHost) {
      menuEl = null;
      return;
    }

    openState = true;
    activeOpenByDoc.set(doc, binding);
    menuEl.style.visibility = 'hidden';
    menuHost.appendChild(menuEl);
    trigger.setAttribute('aria-expanded', 'true');
    trigger.setAttribute('aria-controls', menuId);

    positionMenu();
    menuEl.style.visibility = '';

    const curIdx = readSelectedIndex();
    let initialPos = -1;
    if (initialTarget === 'first') {
      initialPos = findFirstEnabled();
    } else if (initialTarget === 'last') {
      initialPos = findLastEnabled();
    } else {
      initialPos = optionItems.findIndex((it) => it.index === curIdx && !it.disabled);
      if (initialPos < 0) initialPos = findFirstEnabled();
    }
    setActivePos(initialPos, true);

    const AbortCtor =
      (win as (Window & { AbortController?: typeof AbortController }) | null)?.AbortController ??
      AbortController;
    openAbort = new AbortCtor();
    const { signal } = openAbort;

    doc.addEventListener(
      'pointerdown',
      (e) => {
        const target = e.target as Node | null;
        if (!target) return;
        if (menuEl?.contains(target)) return;
        if (trigger === target || trigger.contains(target)) return;
        const labels = selectEl.labels;
        if (labels) {
          for (let i = 0; i < labels.length; i++) {
            if (labels[i]?.contains(target)) return;
          }
        }
        close(false);
      },
      { capture: true, signal },
    );

    win?.addEventListener('blur', () => close(false), { signal });
    win?.addEventListener('resize', () => positionMenu(), { passive: true, signal });
    doc.addEventListener(
      'scroll',
      (e) => {
        const target = e.target as Node | null;
        if (target && menuEl && (target === menuEl || menuEl.contains(target))) return;
        const rect = trigger.getBoundingClientRect();
        const vh = win?.innerHeight || doc.documentElement.clientHeight || 768;
        if (rect.bottom < 0 || rect.top > vh || (rect.width === 0 && rect.height === 0)) {
          close(false);
        } else {
          positionMenu();
        }
      },
      { capture: true, passive: true, signal },
    );

    if (menuHost.tagName === 'DIALOG') {
      menuHost.addEventListener(
        'cancel',
        (e) => {
          if (!openState) return;
          e.preventDefault();
          close(true);
        },
        { signal },
      );
    }
  };

  const matchTypeahead = (ch: string): number => {
    const lower = ch.toLowerCase();
    typeBuffer += lower;
    if (typeTimer !== undefined) clearTimeout(typeTimer);
    typeTimer = setTimeout(() => {
      typeBuffer = '';
      typeTimer = undefined;
    }, 650);

    const allSame = typeBuffer.length > 1 && [...typeBuffer].every((c) => c === lower);
    const query = allSame ? lower : typeBuffer;

    const list = openState
      ? optionItems.map((it, pos) => ({ pos, label: it.label.toLowerCase(), disabled: it.disabled }))
      : Array.from(selectEl.options)
          .filter((o) => !o.hidden)
          .map((o) => ({
            pos: o.index,
            label: optionText(o).toLowerCase(),
            disabled: Boolean(
              o.disabled ||
                (o.parentElement?.tagName === 'OPTGROUP' &&
                  (o.parentElement as HTMLOptGroupElement).disabled),
            ),
          }));

    if (list.length === 0) return -1;
    const currentIdx = openState
      ? activePos
      : list.findIndex((item) => item.pos === readSelectedIndex());
    const startOffset =
      allSame || query.length === 1 ? (currentIdx + 1) % list.length : Math.max(0, currentIdx);

    for (let step = 0; step < list.length; step++) {
      const entry = list[(startOffset + step) % list.length];
      if (!entry.disabled && entry.label.startsWith(query)) {
        return entry.pos;
      }
    }
    return -1;
  };

  const handleOpenKeydown = (e: KeyboardEvent) => {
    if (!openState) return;
    if (e.isComposing || e.keyCode === 229) return;

    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopImmediatePropagation();
      close(true);
      return;
    }
    if (e.key === 'Tab') {
      close(false);
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      e.stopPropagation();
      const next = activePos < 0 ? findFirstEnabled() : findNextEnabled(activePos + 1, 1);
      if (next >= 0) setActivePos(next, true);
      return;
    }
    if (e.key === 'ArrowUp') {
      e.preventDefault();
      e.stopPropagation();
      const prev = activePos < 0 ? findLastEnabled() : findNextEnabled(activePos - 1, -1);
      if (prev >= 0) setActivePos(prev, true);
      return;
    }
    if (e.key === 'Home' || e.key === 'PageUp') {
      e.preventDefault();
      e.stopPropagation();
      const first = findFirstEnabled();
      if (first >= 0) setActivePos(first, true);
      return;
    }
    if (e.key === 'End' || e.key === 'PageDown') {
      e.preventDefault();
      e.stopPropagation();
      const last = findLastEnabled();
      if (last >= 0) setActivePos(last, true);
      return;
    }
    if (e.key === 'Enter' || (e.key === ' ' && typeBuffer === '')) {
      e.preventDefault();
      e.stopPropagation();
      if (activePos >= 0 && activePos < optionItems.length) {
        commitItem(optionItems[activePos], true);
      } else {
        close(true);
      }
      return;
    }
    if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      e.stopPropagation();
      const found = matchTypeahead(e.key);
      if (found >= 0) setActivePos(found, true);
    }
  };

  trigger.addEventListener('pointerdown', () => {
    ignoreNextSelectClick = true;
    queueMicrotask(() => {
      ignoreNextSelectClick = false;
    });
  });

  trigger.addEventListener('click', (e) => {
    e.preventDefault();
    e.stopPropagation();
    if (trigger.disabled) return;
    trigger.focus({ preventScroll: true });
    if (openState) close(true);
    else open('selected');
  });

  trigger.addEventListener('keydown', (e) => {
    if (openState) return;
    if (e.isComposing || e.keyCode === 229) return;
    if (trigger.disabled) return;

    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      e.stopPropagation();
      open('selected');
      return;
    }
    if (e.key === 'Home') {
      e.preventDefault();
      e.stopPropagation();
      open('first');
      return;
    }
    if (e.key === 'End') {
      e.preventDefault();
      e.stopPropagation();
      open('last');
      return;
    }
    if (e.key === 'Enter' || (e.key === ' ' && typeBuffer === '')) {
      e.preventDefault();
      e.stopPropagation();
      open('selected');
      return;
    }
    if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      e.stopPropagation();
      const optIndex = matchTypeahead(e.key);
      if (optIndex >= 0 && optIndex < selectEl.options.length) {
        const opt = selectEl.options[optIndex];
        if (opt && !opt.disabled) {
          const changed = writeNativeSelection(opt, optIndex);
          syncLabel();
          if (changed) {
            const EventCtor =
              (win as (Window & { Event?: typeof Event }) | null)?.Event ?? Event;
            selectEl.dispatchEvent(new EventCtor('input', { bubbles: true }));
            selectEl.dispatchEvent(new EventCtor('change', { bubbles: true }));
          }
        }
      }
    }
  });

  // Clicking an associated <label> activates selectEl; redirect cleanly to trigger
  selectEl.addEventListener('click', (e) => {
    if (!selectEl.classList.contains(NATIVE_CLASS)) return;
    if (ignoreNextSelectClick) return;
    e.preventDefault();
    e.stopPropagation();
    if (trigger.disabled || !trigger.isConnected) return;
    trigger.focus({ preventScroll: true });
    if (openState) close(true);
    else open('selected');
  });

  selectEl.addEventListener('focus', () => {
    if (!selectEl.classList.contains(NATIVE_CLASS)) return;
    if (trigger.isConnected && !trigger.disabled && !trigger.hidden) {
      trigger.focus({ preventScroll: true });
    }
  });

  selectEl.addEventListener('change', () => {
    syncLabel();
    syncMenuSelection();
  });

  selectEl.addEventListener('input', () => {
    syncLabel();
    syncMenuSelection();
  });

  const MutationObserverCtor =
    (win as (Window & { MutationObserver?: typeof MutationObserver }) | null)?.MutationObserver ??
    (typeof MutationObserver !== 'undefined' ? MutationObserver : undefined);

  const syncAll = () => {
    if (shouldSkipSelect(selectEl)) {
      demote();
      return;
    }
    ensureNativeHidden();
    syncClassesAndAttrs();
    syncLabel();
    if (openState) {
      populateMenu();
      if (optionItems.length === 0) {
        close(false);
      } else {
        positionMenu();
        const curIdx = readSelectedIndex();
        const pos = optionItems.findIndex((it) => it.index === curIdx && !it.disabled);
        setActivePos(pos >= 0 ? pos : findFirstEnabled(), false);
      }
    }
  };

  if (MutationObserverCtor) {
    selectObserver = new MutationObserverCtor(() => {
      if (syncingNative) return;
      syncAll();
    });
  }

  const startObservingSelect = () => {
    if (observingSelect || !selectObserver) return;
    observingSelect = true;
    selectObserver.observe(selectEl, {
      childList: true,
      subtree: true,
      characterData: true,
      attributes: true,
      attributeFilter: OBSERVED_ATTRS,
    });
  };

  const stopObservingSelect = () => {
    if (!observingSelect || !selectObserver) return;
    observingSelect = false;
    selectObserver.disconnect?.();
  };

  const mount = () => {
    if (shouldSkipSelect(selectEl)) {
      demote();
      return;
    }
    const parent = selectEl.parentNode;
    if (!parent) {
      syncLabel();
      return;
    }
    ensureNativeHidden();
    syncClassesAndAttrs();
    syncLabel();
    if (selectEl.nextSibling !== trigger) {
      parent.insertBefore(trigger, selectEl.nextSibling);
    }
    startObservingSelect();
  };

  const unmount = () => {
    close(false);
    stopObservingSelect();
    trigger.remove();
  };

  const demote = () => {
    close(false);
    stopObservingSelect();
    trigger.remove();
    syncingNative = true;
    try {
      selectEl.classList.remove(NATIVE_CLASS);
      if (selectEl.tabIndex === -1) selectEl.removeAttribute('tabindex');
      if (selectEl.getAttribute('aria-hidden') === 'true') {
        selectEl.removeAttribute('aria-hidden');
      }
    } finally {
      syncingNative = false;
    }
  };

  const binding: CustomSelectBinding = {
    select: selectEl,
    trigger,
    labelEl,
    isOpen: () => openState,
    mount,
    unmount,
    demote,
    syncAll,
    syncLabel,
    syncMenuSelection,
    open,
    close,
    handleOpenKeydown,
  };

  return binding;
}

export function enhanceSelect(selectEl: HTMLSelectElement): void {
  if (!selectEl || selectEl.tagName !== 'SELECT') return;
  const existing = bindings.get(selectEl);
  if (shouldSkipSelect(selectEl)) {
    existing?.demote();
    return;
  }
  const binding = existing ?? createBinding(selectEl);
  if (!existing) bindings.set(selectEl, binding);
  binding.mount();
}

const IGNORED_CONTAINER_IDS = new Set([
  'out', 'maptext', 'view-feedback', 'telemetry', 'stat', 'stat-body',
  'stat-pane', 'verbs', 'performance-hud', 'overlays', 'view-wrap',
]);

const LEAF_TAGS_NO_SELECT = new Set([
  'SPAN', 'P', 'A', 'IMG', 'BR', 'HR', 'CANVAS', 'SVG', 'PATH',
  'BUTTON', 'INPUT', 'OPTION', 'TEXTAREA', 'STYLE', 'SCRIPT', 'LINK', 'META', 'IFRAME',
]);

function isIgnoredContainer(node: Node | null): boolean {
  let cur: Node | null = node;
  while (cur && cur.nodeType === 1) {
    const el = cur as Element;
    if (el.id && IGNORED_CONTAINER_IDS.has(el.id)) return true;
    cur = el.parentNode;
  }
  return false;
}

function collectSelects(node: Node, out: Set<HTMLSelectElement>) {
  if (!isElementNode(node)) return;
  if (isSelectElement(node)) {
    out.add(node);
    return;
  }
  if (node.id && IGNORED_CONTAINER_IDS.has(node.id)) return;
  if (LEAF_TAGS_NO_SELECT.has(node.tagName)) return;
  if ('childElementCount' in node && node.childElementCount === 0) return;
  if (typeof node.querySelectorAll === 'function') {
    const list = node.querySelectorAll('select');
    for (let i = 0; i < list.length; i++) {
      const sel = list[i];
      if (sel && sel.tagName === 'SELECT') out.add(sel as HTMLSelectElement);
    }
  }
}

export function installCustomSelectObserver(
  doc: Document | undefined = typeof document !== 'undefined' ? document : undefined,
): () => void {
  if (!doc || !doc.documentElement) return () => {};
  if (installedDocs.has(doc)) return () => {};
  installedDocs.add(doc);

  ensureClientStyles(doc);

  const win = doc.defaultView ?? (typeof window !== 'undefined' ? window : null);

  // Upgrade any existing <select> elements in the document
  if (typeof doc.querySelectorAll === 'function') {
    const existing = doc.querySelectorAll('select');
    for (let i = 0; i < existing.length; i++) {
      enhanceSelect(existing[i] as HTMLSelectElement);
    }
  }

  // Register a single lightweight capture keydown handler so Escape / Arrow keys
  // inside an open custom select ALWAYS precede modal/drawer/game handlers.
  const onKeydown = (e: KeyboardEvent) => {
    const active = activeOpenByDoc.get(doc);
    if (active) active.handleOpenKeydown(e);
  };
  win?.addEventListener('keydown', onKeydown, { capture: true });

  const MutationObserverCtor =
    (win as (Window & { MutationObserver?: typeof MutationObserver }) | null)?.MutationObserver ??
    (typeof MutationObserver !== 'undefined' ? MutationObserver : undefined);

  let docObserver: MutationObserver | null = null;
  if (MutationObserverCtor) {
    docObserver = new MutationObserverCtor((records) => {
      let added: Set<HTMLSelectElement> | undefined;
      let removed: Set<HTMLSelectElement> | undefined;
      for (let i = 0; i < records.length; i++) {
        const rec = records[i];
        if (!rec || isIgnoredContainer(rec.target)) continue;
        if (rec.addedNodes.length) {
          for (let j = 0; j < rec.addedNodes.length; j++) {
            const node = rec.addedNodes[j];
            if (!isElementNode(node)) continue;
            if (isSelectElement(node)) {
              (added ??= new Set()).add(node);
            } else if (!LEAF_TAGS_NO_SELECT.has(node.tagName) && !(node.id && IGNORED_CONTAINER_IDS.has(node.id)) && (!('childElementCount' in node) || node.childElementCount > 0)) {
              collectSelects(node, added ??= new Set());
            }
          }
        }
        if (rec.removedNodes.length) {
          for (let j = 0; j < rec.removedNodes.length; j++) {
            const node = rec.removedNodes[j];
            if (!isElementNode(node)) continue;
            if (isSelectElement(node)) {
              (removed ??= new Set()).add(node);
            } else if (!LEAF_TAGS_NO_SELECT.has(node.tagName) && !(node.id && IGNORED_CONTAINER_IDS.has(node.id)) && (!('childElementCount' in node) || node.childElementCount > 0)) {
              collectSelects(node, removed ??= new Set());
            }
          }
        }
      }
      if (removed) {
        for (const sel of removed) {
          if (!sel.isConnected) {
            bindings.get(sel)?.unmount();
          }
        }
      }
      if (added) {
        for (const sel of added) {
          if (sel.isConnected) {
            enhanceSelect(sel);
          }
        }
      }
    });
    docObserver.observe(doc.documentElement, { childList: true, subtree: true });
  }

  return () => {
    docObserver?.disconnect?.();
    win?.removeEventListener('keydown', onKeydown, { capture: true });
    activeOpenByDoc.get(doc)?.close(false);
    installedDocs.delete(doc);
  };
}
