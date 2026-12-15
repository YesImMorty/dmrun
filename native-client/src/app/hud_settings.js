// The shell keeps these preferences per origin. Each native window gets a
// fresh loopback port, so seed its mode before the shell first reads storage.
(mode => {
  const key = 'dmrun-settings.hud';
  try {
    const saved = JSON.parse(localStorage.getItem(key) || '{}');
    localStorage.setItem(key, JSON.stringify({ ...saved, acoustic: mode }));
  } catch { /* The WebView can disable persistent storage. */ }
  document.addEventListener('change', event => {
    if (event.target?.id !== 'dm-opt-acoustic-hud') return;
    window.dmrunNativeShell?.send({
      t: 'native_action', action: 'update_settings',
      payload: { audio: { acousticHud: event.target.value } }
    });
  });
})
