import tokens from './theme-tokens.css';
import settings from './settings-overlay.css';
import selects from './custom-select.css';
import inspector from './inspector.css';

// The embedded game server serves the entry bundle even when it has no CSS route.
const sheet = document.createElement('style');
sheet.textContent = [tokens, settings, selects, inspector].join('\n');
document.head.append(sheet);
