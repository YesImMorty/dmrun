import { $ } from './dom.js';
import { labelControl, type TextKey } from './shell.js';

export function windowButton(symbol: string, label: TextKey, run: () => void): HTMLButtonElement {
  const button = document.createElement('button');
  button.type = 'button';
  button.textContent = symbol;
  labelControl(button, label);
  button.onclick = run;
  return button;
}

export function nameRestoreButton(button: HTMLButtonElement, title: string) {
  button.textContent = title;
  labelControl(button, 'windowRestore', { name: title });
}

export function windowRestoreButton(title: string, restore: () => void): HTMLButtonElement {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'shell-btn';
  nameRestoreButton(button, title);
  button.onclick = restore;
  $('window-shelf').append(button);
  return button;
}
