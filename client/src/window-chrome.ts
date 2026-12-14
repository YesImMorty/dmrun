import { $ } from './dom.js';
import { labelControl, type TextKey } from './shell.js';

export function windowButton(symbol: string, label: TextKey, run: () => void): HTMLButtonElement {
  const button = document.createElement('button');
  button.type = 'button';
  // Use the same font-independent artwork as the toolbar in both shells.
  const icon = label === 'windowRecenter' && document.querySelector('#btn-center-windows svg');
  if (icon) button.append(icon.cloneNode(true));
  else button.textContent = symbol;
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
