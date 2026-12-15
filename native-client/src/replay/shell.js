
// Native-only controls. Use the existing authenticated shell transport.
;(() => {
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
    const root = element('aside', document.body);
    root.id = 'dmrun-replays';
    root.setAttribute('aria-label', 'Round replay');
    element('style', root, `
      #dmrun-replays {position:fixed;right:14px;bottom:12px;z-index:2147483645;pointer-events:auto;
        color:#e5edf6;font:13px/1.5 system-ui;text-align:right}
      #dmrun-replays section {background:#111a26fa;border:1px solid #466780;border-radius:10px;
        width:min(440px,90vw);padding:14px;max-height:72vh;overflow:auto;text-align:left;box-shadow:0 12px 32px #0007}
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
    const toggle = button(root,'▶ Replays',() => {
      panel.hidden = !panel.hidden;
      if (!panel.hidden && !player) send('list_local_replays');
    });
    const browser = element('div',panel);
    element('strong',browser,'Round replays');
    const address = element('input',browser);
    address.placeholder = 'Local .dmrec path, replay URL or server address';
    const assets = element('input',browser);
    assets.placeholder = 'Optional asset server for local rounds';
    const open = path => send('open_replay_file',{path,asset_base_url:assets.value});
    button(browser,'Open',()=>open(address.value));
    button(browser,'Local clips',()=>send('list_local_replays'));
    button(browser,'Server rounds',()=>send('fetch_server_replays',{address:address.value}));
    const list = element('div',browser);
    const record = button(browser,'Enable POV · 3 min / 32 MiB',()=>send('toggle_pov_recorder'));
    const save = button(browser,'Save clip · F9',()=>send('save_pov_clip'));
    save.hidden = true;
    const message = element('p',panel);
    const controls = element('div',panel);
    controls.hidden = true;
    const label = element('strong',controls);
    let player, drag;
    const slider = element('input',controls);
    slider.type = 'range';
    slider.setAttribute('aria-label','Replay tick');
    slider.onchange = () => control('seek',{tick:+slider.value});
    const play = button(controls,'Pause',()=>control(player.playing?'pause':'play'));
    for (const delta of [-1,1]) button(controls,delta<0?'−1':'+1',()=>control('step',{delta}));
    const speed = element('select',controls);
    for (const n of [0.25,0.5,1,2,4,8]) element('option',speed,n+'×').value = n;
    speed.onchange = () => control('speed',{speed:+speed.value});
    button(controls,'Close',()=>control('close'));
    const camera = element('div',controls);
    element('p',camera,'Free camera · WASD, arrows or drag');
    for (const dz of [-1,1]) button(camera,dz<0?'Z−':'Z+',()=>control('z',{dz}));
    const follow = element('select',camera);
    follow.onchange = () => control('follow',{id:+follow.value||null});
    const original = shell.handleHostMessage.bind(shell);
    shell.handleHostMessage = msg => {
      if (msg.t !== 'replay_state') {
        if (msg.t === 'session_reset' || msg.t === 'native_session_reset') {
          player = null;
          controls.hidden = true;
          browser.hidden = false;
          toggle.textContent = '▶ Replays';
        }
        return original(msg);
      }
      record.textContent = msg.enabled?'● Stop POV':'Enable POV · 3 min / 32 MiB';
      save.hidden = !msg.enabled;
      if (msg.files) {
        list.replaceChildren();
        for (const path of msg.files) {
          const b = button(list,path.split(/[\\/]/).slice(-2).join('/'),()=>open(path));
          b.title = path;
        }
        message.textContent = msg.files.length?'':'No recordings found';
      }
      if (msg.message) message.textContent = msg.message;
      if ('player' in msg) {
        if (!player && msg.player) {panel.hidden=false;if (message.textContent==='Opening replay…') message.textContent='';}
        player = msg.player;
        controls.hidden = !player;
        browser.hidden = !!player;
        toggle.textContent = player?'▶ Timeline':'▶ Replays';
        if (!player) return;
        label.textContent = 'Tick '+player.tick+' / '+player.last+(player.pov?' · POV':' · '+player.camera.join(', '));
        slider.min=player.first; slider.max=player.last;
        if (!slider.matches(':active')) slider.value=player.tick;
        play.textContent=player.playing?'Pause':'Play';
        speed.value=player.speed;
        camera.hidden=player.pov;
        if (document.activeElement!==follow) {
          follow.replaceChildren();
          element('option',follow,'Free camera').value='';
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
