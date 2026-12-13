import { isCompositionKey } from './input.js';
import { text, translatedText } from './shell.js';
import type { ServerMsg } from './protocol.js';

type ListPrompt = Extract<ServerMsg, { t: 'prompt' }>;
const PAGE_SIZE = 100;

/** Keep browser layout work bounded while addressing every choice by its source index. */
export function buildPromptList(prompt: ListPrompt, answer: (value: string) => void) {
  const select = document.createElement('select');
  select.className = 'modal-list';
  select.size = 12;
  select.setAttribute('aria-label', prompt.message || prompt.title);
  const confirm = document.createElement('button');
  translatedText(confirm, 'confirm');

  const choiceIndices = prompt.choices.map((_, index) => index);
  let matches = choiceIndices;
  let start = 0;
  const label = (index: number) => prompt.labels?.[index] ?? prompt.choices[index];
  const getIndex = () => select.selectedIndex < 0 ? undefined : matches[start + select.selectedIndex];
  const updateSelection = () => { confirm.disabled = getIndex() === undefined; };
  const choose = () => {
    const index = getIndex();
    if (index !== undefined) answer(prompt.choices[index]);
  };
  select.onchange = updateSelection;
  confirm.onclick = choose;

  const controls: HTMLElement[] = [select];
  let pagination: { previous: HTMLButtonElement; next: HTMLButtonElement; status: HTMLSpanElement } | undefined;
  const render = () => {
    const page = matches.slice(start, start + PAGE_SIZE);
    select.replaceChildren(...page.map(index => {
      const option = document.createElement('option');
      option.textContent = label(index);
      return option;
    }));
    select.selectedIndex = -1;
    select.scrollTop = 0;
    updateSelection();
    if (pagination) {
      pagination.previous.disabled = start === 0;
      pagination.next.disabled = start + page.length >= matches.length;
      if (page.length) {
        delete pagination.status.dataset.i18n;
        pagination.status.textContent = `${start + 1}–${start + page.length} / ${matches.length}`;
      } else translatedText(pagination.status, 'promptNoMatches');
    }
  };

  if (choiceIndices.length > PAGE_SIZE) {
    const search = document.createElement('input');
    search.type = 'text';
    search.className = 'modal-filter';
    search.autocomplete = 'off';
    search.spellcheck = false;
    search.dataset.i18nLabel = search.dataset.i18nPlaceholder = 'promptSearch';
    search.setAttribute('aria-label', text('promptSearch'));
    search.placeholder = text('promptSearch');
    search.oninput = () => {
      const query = search.value.trim().toLowerCase();
      matches = query ? choiceIndices.filter(index => label(index).toLowerCase().includes(query) ||
        prompt.choices[index].toLowerCase().includes(query)) : choiceIndices;
      start = 0;
      render();
    };
    const pager = document.createElement('div');
    pager.className = 'modal-buttons modal-pagination';
    const previous = document.createElement('button');
    const next = document.createElement('button');
    const status = document.createElement('span');
    status.setAttribute('role', 'status');
    translatedText(previous, 'promptPrevious');
    translatedText(next, 'promptNext');
    previous.onclick = () => {
      start -= PAGE_SIZE;
      render();
      select.focus();
    };
    next.onclick = () => {
      start += PAGE_SIZE;
      render();
      select.focus();
    };
    pagination = { previous, next, status };
    pager.append(previous, status, next);
    controls.unshift(search);
    controls.push(pager);
  }

  select.onkeydown = event => {
    if (isCompositionKey(event)) return;
    if (event.key === 'Enter') {
      event.preventDefault();
      choose();
    } else if (pagination && (event.key === 'Home' || event.key === 'End') && matches.length) {
      event.preventDefault();
      const last = event.key === 'End';
      start = last ? Math.floor((matches.length - 1) / PAGE_SIZE) * PAGE_SIZE : 0;
      render();
      select.selectedIndex = last ? (matches.length - 1) % PAGE_SIZE : 0;
      select.options[select.selectedIndex]?.scrollIntoView({ block: 'nearest' });
      updateSelection();
    }
  };
  render();
  return { controls, select, confirm };
}
