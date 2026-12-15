
// Loaded after the packaged native shell. Keep all server text out of HTML.
;(() => {
  function install() {
    const shell = window.dmrunNativeShell;
    if (!shell || shell.inspectorInstalled) return;
    shell.inspectorInstalled = true;
    const panel = document.createElement('aside');
    panel.setAttribute('aria-label', 'Live inspector');
    panel.style.cssText = 'pointer-events:auto;position:fixed;top:5vh;right:1rem;z-index:2147483647;width:min(440px,90vw);max-height:88vh;overflow:auto;padding:14px;color:#e5edf6;background:#111a26fa;border:1px solid #466780;border-radius:8px;font:13px/1.5 monospace;user-select:text';
    panel.hidden = true;
    document.body.append(panel);
    const heading = document.createElement('strong');
    heading.textContent = 'F4 · Live inspector';
    const input = document.createElement('input');
    input.placeholder = 'Atom ID or hover';
    input.setAttribute('aria-label', 'Atom ID');
    input.inputMode = 'numeric';
    const output = document.createElement('pre');
    output.style.cssText = 'white-space:pre-wrap;overflow-wrap:anywhere;color:inherit;font:inherit';
    const button = (text, action) => {
      const el = document.createElement('button');
      el.textContent = text;
      el.onclick = action;
      el.style.cssText = 'margin:3px;padding:4px 8px;background:#25384d;color:#e5edf6;border:1px solid #56738e;border-radius:4px;cursor:pointer';
      return el;
    };
    let tab = 'Atom', selected = 0, timer;
    let pages = {};
    const enabled = () => shell.developerMode && shell.mode === 'ingame';
    function draw() {
      heading.textContent = 'F4 · Live inspector' + (selected ? ' · #' + selected : '');
      for (const el of tabs.children) {
        el.style.background = tab === el.textContent ? '#14655c' : '#25384d';
      }
      const data = pages[tab];
      output.textContent = typeof data === 'string' ? data : JSON.stringify(data ?? 'Waiting for reply…', null, 2);
    }
    function close() {
      panel.hidden = true;
      clearInterval(timer);
      pages = {};
      selected = 0;
      input.value = '';
    }
    function refresh() {
      if (!enabled()) return close();
      const id = Number(input.value.trim());
      if (!Number.isSafeInteger(id) || id < 0) {
        output.textContent = 'Enter a non-negative integer ID.';
        return;
      }
      shell.send({ t: 'inspect', id });
    }
    const tabs = document.createElement('div');
    for (const label of ['Atom', 'Vars', 'Plane graph', 'VM']) {
      tabs.append(button(label, () => { tab = label; draw(); }));
    }
    panel.append(heading, button('Close', close), document.createElement('br'), input,
                 button('Refresh', refresh), tabs, output);
    input.addEventListener('keydown', e => { if (e.key === 'Enter') refresh(); });
    const original = shell.handleHostMessage.bind(shell);
    shell.handleHostMessage = msg => {
      if (msg?.t === 'inspect_reply' || msg?.t === 'inspect_planes' || msg?.t === 'stats') {
        if (panel.hidden || !enabled()) return;
        if (msg.t === 'inspect_planes') {
          if (selected !== msg.id) pages = {};
          selected = msg.id;
          pages['Plane graph'] = msg.graph.map(p =>
            'Plane ' + p.plane + ' · #' + p.id + ' · blend ' + p.blend + '\n' +
            (p.source || 'sprites') + ' → ' + (p.target || 'screen') +
            (p.filters || []).map(f => '\n  ' + f.type + (f.render_source ? ' ← ' + f.render_source : '')).join('')
          ).join('\n\n') || 'No plane masters or relays.';
        } else if (msg.t === 'stats') {
          pages.VM = msg.vm ?? msg;
        } else if (!selected || !msg.id || selected === msg.id) {
          const { vars, ...atom } = msg;
          pages.Atom = atom;
          pages.Vars = msg.error || (vars || []).map(([k,v]) => k + ' = ' + v).join('\n') || 'No variables.';
        }
        draw();
        return;
      }
      const result = original(msg);
      if (!panel.hidden && !enabled()) close();
      return result;
    };
    window.addEventListener('keydown', e => {
      if (e.key === 'F4' && enabled() && !e.altKey && !e.ctrlKey && !e.metaKey) {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (e.repeat) return;
        if (!panel.hidden) return close();
        panel.hidden = false;
        draw();
        refresh();
        timer = setInterval(refresh, 1500);
      } else if (!panel.hidden && e.key === 'Escape') {
        e.preventDefault();
        e.stopImmediatePropagation();
        close();
      }
    }, true);
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', install, { once:true });
  else install();
})();
