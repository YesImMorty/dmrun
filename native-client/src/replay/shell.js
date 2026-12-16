
// Native-only controls. Use the existing authenticated shell transport.
;(() => {
  const I18N = {
    zh: {
      aria: '回合回放',
      replays: '▶ 回放',
      timeline: '▶ 时间轴',
      title: '回合回放',
      addressPh: '本地 .dmrec 路径、回放链接或服务器地址',
      assetsPh: '可选：用于本地回合的资源服务器',
      open: '打开',
      localClips: '本地片段',
      serverRounds: '服务器回合',
      enablePov: '开启视角录制 · 3 分钟 / 32 MiB',
      stopPov: '● 停止录制',
      saveClip: '保存片段 · F9',
      tickAria: '回放进度',
      play: '播放',
      pause: '暂停',
      hide: '隐藏',
      dragHint: '拖动位置（双击重置）',
      close: '关闭',
      freeCamHint: '自由视角 · WASD、方向键或拖拽',
      freeCam: '自由视角',
      noRecordings: '暂无回放记录',
      tick: (t, l) => `帧 ${t} / ${l}`,
      pov: '视角',
    },
    en: {
      aria: 'Round replay',
      replays: '▶ Replays',
      timeline: '▶ Timeline',
      title: 'Round replays',
      addressPh: 'Local .dmrec path, replay URL or server address',
      assetsPh: 'Optional asset server for local rounds',
      open: 'Open',
      localClips: 'Local clips',
      serverRounds: 'Server rounds',
      enablePov: 'Enable POV · 3 min / 32 MiB',
      stopPov: '● Stop POV',
      saveClip: 'Save clip · F9',
      tickAria: 'Replay tick',
      play: 'Play',
      pause: 'Pause',
      hide: 'Hide',
      dragHint: 'Drag to move (double-click to reset)',
      close: 'Close',
      freeCamHint: 'Free camera · WASD, arrows or drag',
      freeCam: 'Free camera',
      noRecordings: 'No recordings found',
      tick: (t, l) => `Tick ${t} / ${l}`,
      pov: 'POV',
    },
  };
  const copy = () => ((document.documentElement.lang || navigator.language || 'zh').toLowerCase().startsWith('zh') ? I18N.zh : I18N.en);

  function install() {
    const shell = window.dmrunNativeShell;
    if (!shell || shell.replayInstalled) return;
    shell.replayInstalled = true;
    const send = (action, payload = {}) => shell.send({t:'native_action', action, payload});
    const control = (action, data = {}) => send('replay_control', { action, ...data });
    const element = (tag, parent, text = '') => {
      const node = document.createElement(tag);
      node.textContent = text;
      parent.append(node);
      return node;
    };
    let tr = copy();
    const root = element('aside', document.body);
    root.id = 'dmrun-replays';
    root.setAttribute('aria-label', tr.aria);
    element('style', root, `
      #dmrun-replays {position:fixed;right:14px;bottom:12px;z-index:2147483645;pointer-events:auto;
        color:#e5edf6;font:13px/1.5 system-ui;text-align:right;user-select:none}
      #dmrun-replays section {background:#111a26fa;border:1px solid #466780;border-radius:10px;
        width:min(440px,90vw);padding:12px 14px;max-height:72vh;overflow:auto;text-align:left;box-shadow:0 12px 32px #0007}
      #dmrun-replays .head {display:flex;align-items:center;gap:6px;margin-bottom:6px}
      #dmrun-replays .head .spacer {flex:1}
      #dmrun-replays .grip {cursor:grab;background:transparent;border:none;padding:2px 6px;margin:0;opacity:.75;touch-action:none}
      #dmrun-replays .grip:hover {background:#ffffff1a;opacity:1}
      #dmrun-replays.dragging .grip {cursor:grabbing}
      #dmrun-replays button,#dmrun-replays input,#dmrun-replays select {color:inherit;background:#20344b;
        border:1px solid #4d6982;border-radius:5px;padding:5px 9px;margin:3px;cursor:pointer;max-width:100%}
      #dmrun-replays button:hover {background:#315477}
      #dmrun-replays input {width:95%;cursor:text;accent-color:#ffc279}
      #dmrun-replays input[type=range]{cursor:ew-resize}
      #dmrun-replays [hidden]{display:none!important}
      #dmrun-replays p{overflow-wrap:anywhere;margin:6px 0}
    `);
    const button = (parent, text, click) => {
      const b = element('button',parent,text);
      b.onclick = click;
      return b;
    };
    const panel = element('section',root);
    panel.hidden = true;
    const head = element('div', panel);
    head.className = 'head';
    const grip = element('button', head, '⋮⋮');
    grip.type = 'button';
    grip.className = 'grip';
    grip.title = tr.dragHint;
    const headSpacer = element('span', head);
    headSpacer.className = 'spacer';
    const hideBtn = button(head, '▾ ' + tr.hide, () => { panel.hidden = true; });
    const toggle = button(root, tr.replays, () => {
      panel.hidden = !panel.hidden;
      if (!panel.hidden && !player) send('list_local_replays');
    });
    let boxDrag = null;
    const resetPos = () => {
      root.style.left = '';
      root.style.top = '';
      root.style.right = '14px';
      root.style.bottom = '12px';
    };
    grip.ondblclick = resetPos;
    const startBoxDrag = e => {
      if (e.button !== 0) return;
      const rect = root.getBoundingClientRect();
      boxDrag = { id: e.pointerId, sx: e.clientX, sy: e.clientY, ox: rect.left, oy: rect.top };
      root.classList.add('dragging');
      try { root.setPointerCapture(e.pointerId); } catch {}
      e.preventDefault();
    };
    grip.addEventListener('pointerdown', startBoxDrag);
    root.addEventListener('pointermove', e => {
      if (!boxDrag || e.pointerId !== boxDrag.id) return;
      const rect = root.getBoundingClientRect();
      const l = Math.min(Math.max(8, window.innerWidth - rect.width - 8), Math.max(8, boxDrag.ox + e.clientX - boxDrag.sx));
      const t = Math.min(Math.max(8, window.innerHeight - rect.height - 8), Math.max(8, boxDrag.oy + e.clientY - boxDrag.sy));
      root.style.left = l + 'px';
      root.style.top = t + 'px';
      root.style.right = 'auto';
      root.style.bottom = 'auto';
    });
    const endBoxDrag = e => {
      if (!boxDrag || e.pointerId !== boxDrag.id) return;
      boxDrag = null;
      root.classList.remove('dragging');
      try { root.releasePointerCapture(e.pointerId); } catch {}
    };
    root.addEventListener('pointerup', endBoxDrag);
    root.addEventListener('pointercancel', endBoxDrag);
    const browser = element('div',panel);
    const titleEl = element('strong',browser,tr.title);
    const address = element('input',browser);
    address.placeholder = tr.addressPh;
    const assets = element('input',browser);
    assets.placeholder = tr.assetsPh;
    const open = path => send('open_replay_file',{path,asset_base_url:assets.value});
    const openBtn = button(browser,tr.open,()=>open(address.value));
    const localBtn = button(browser,tr.localClips,()=>send('list_local_replays'));
    const serverBtn = button(browser,tr.serverRounds,()=>send('fetch_server_replays',{address:address.value}));
    const list = element('div',browser);
    let povEnabled = false;
    const record = button(browser,tr.enablePov,()=>send('toggle_pov_recorder'));
    const save = button(browser,tr.saveClip,()=>send('save_pov_clip'));
    save.hidden = true;
    const message = element('p',panel);
    const controls = element('div',panel);
    controls.hidden = true;
    const label = element('strong',controls);
    let player, drag;
    const slider = element('input',controls);
    slider.type = 'range';
    slider.setAttribute('aria-label',tr.tickAria);
    slider.onchange = () => control('seek',{tick:+slider.value});
    const play = button(controls,tr.pause,()=>control(player.playing?'pause':'play'));
    for (const delta of [-1,1]) button(controls,delta<0?'−1':'+1',()=>control('step',{delta}));
    const speed = element('select',controls);
    for (const n of [0.25,0.5,1,2,4,8]) element('option',speed,n+'×').value = n;
    speed.onchange = () => control('speed',{speed:+speed.value});
    const closeBtn = button(controls,tr.close,()=>control('close'));
    const camera = element('div',controls);
    const cameraHint = element('p',camera,tr.freeCamHint);
    for (const dz of [-1,1]) button(camera,dz<0?'Z−':'Z+',()=>control('z',{dz}));
    const follow = element('select',camera);
    follow.onchange = () => control('follow',{id:+follow.value||null});

    function refreshCopy() {
      tr = copy();
      root.setAttribute('aria-label', tr.aria);
      toggle.textContent = player ? tr.timeline : tr.replays;
      titleEl.textContent = tr.title;
      address.placeholder = tr.addressPh;
      assets.placeholder = tr.assetsPh;
      openBtn.textContent = tr.open;
      localBtn.textContent = tr.localClips;
      serverBtn.textContent = tr.serverRounds;
      record.textContent = povEnabled ? tr.stopPov : tr.enablePov;
      save.textContent = tr.saveClip;
      slider.setAttribute('aria-label', tr.tickAria);
      play.textContent = player?.playing ? tr.pause : tr.play;
      hideBtn.textContent = '▾ ' + tr.hide;
      grip.title = tr.dragHint;
      closeBtn.textContent = tr.close;
      cameraHint.textContent = tr.freeCamHint;
    }

    const original = shell.handleHostMessage.bind(shell);
    shell.handleHostMessage = msg => {
      if (msg.t === 'native_init' || msg.t === 'locale') {
        const res = original(msg);
        refreshCopy();
        return res;
      }
      if (msg.t !== 'replay_state') {
        if (msg.t === 'session_reset' || msg.t === 'native_session_reset') {
          player = null;
          controls.hidden = true;
          browser.hidden = false;
          toggle.textContent = tr.replays;
        }
        return original(msg);
      }
      tr = copy();
      povEnabled = !!msg.enabled;
      record.textContent = povEnabled ? tr.stopPov : tr.enablePov;
      save.hidden = !povEnabled;
      if (msg.files) {
        list.replaceChildren();
        for (const path of msg.files) {
          const b = button(list,path.split(/[\\/]/).slice(-2).join('/'),()=>open(path));
          b.title = path;
        }
        message.textContent = msg.files.length ? '' : tr.noRecordings;
      }
      if (msg.message) message.textContent = msg.message;
      if ('player' in msg) {
        if (!player && msg.player) {panel.hidden=false;message.textContent='';}
        player = msg.player;
        controls.hidden = !player;
        browser.hidden = !!player;
        toggle.textContent = player ? tr.timeline : tr.replays;
        if (!player) return;
        label.textContent = tr.tick(player.tick, player.last) + (player.pov ? ' · ' + tr.pov : ' · ' + player.camera.join(', '));
        slider.min=player.first; slider.max=player.last;
        if (!slider.matches(':active')) slider.value=player.tick;
        play.textContent=player.playing ? tr.pause : tr.play;
        speed.value=player.speed;
        camera.hidden=player.pov;
        if (document.activeElement!==follow) {
          follow.replaceChildren();
          element('option',follow,tr.freeCam).value='';
          for (const m of player.mobs) element('option',follow,m.name+' #'+m.id).value=m.id;
          follow.value=player.follow||'';
        }
      }
    };
    window.addEventListener('keydown',e=>{
      if (e.target.matches('input,textarea,select,[contenteditable=true]')) return;
      if (e.key==='F9' && !save.hidden) {
        e.preventDefault();e.stopImmediatePropagation();
        if (!e.repeat) send('save_pov_clip');
      }
    },true);
    window.addEventListener('pointerdown',e=>{
      if (player && !player.pov && !root.contains(e.target) && !e.button) drag=[e.clientX,e.clientY];
    },true);
    window.addEventListener('pointermove',e=>{
      if (!drag || !player || !(e.buttons&1)) return;
      const dx=Math.trunc((drag[0]-e.clientX)/32),dy=Math.trunc((e.clientY-drag[1])/32);
      if(dx||dy){control('camera',{dx,dy});drag[0]-=dx*32;drag[1]+=dy*32;}
    },true);
    window.addEventListener('pointerup',()=>drag=null,true);
  }
  if(document.readyState==='loading') document.addEventListener('DOMContentLoaded',install,{once:true});
  else install();
})();
