import tokens from './theme-tokens.css';
import settings from './settings-overlay.css';
import selects from './custom-select.css';
import inspector from './inspector.css';
import flat from './flat-theme.css';

// The embedded game server serves the entry bundle even when it has no CSS route.
const sheet = document.createElement('style');
sheet.setAttribute('data-dm-client-styles', '');
sheet.textContent = [tokens, settings, selects, inspector, flat].join('\n');
document.head.append(sheet);
document.documentElement?.setAttribute('data-dm-cselect-css', '1');
