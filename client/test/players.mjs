// usage: node players.mjs [ws-port] [comma-separated keys] [latejoin job]
// LOAD_MINUTES enables sustained load and strict checks (LOAD_STRICT=0 to
// collect comparison data). LOAD_PATTERN=dispersed|dense|legacy|burst.
import { readFile, writeFile } from 'node:fs/promises';
import { SocketDecoder } from '../dist/socket.js';
import { ViewAppearances } from '../dist/view-delta.js';
import { monitorEventLoopDelay } from 'node:perf_hooks';

const [port = '8391', list = 'Ann,Ben,Cat', job = 'Assistant'] = process.argv.slice(2);
const env = process.env;
const sustained = !!env.LOAD_MINUTES;
const strict = env.LOAD_STRICT !== '0';
const now = () => performance.now();
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const json = (record) => console.log(JSON.stringify(record));
const decode = (h) => { try { return decodeURIComponent(String(h).replace(/\+/g, ' ')); } catch { return String(h); } };
const strip = (h) => decode(h).replace(/<[^>]+>/g, '').replace(/\s+/g, ' ');
const ckey = (key) => key.replace(/[^\p{L}\p{N}]/gu, '').toLowerCase();
const refId = (value) => Number(/^#(\d+)\s/.exec(value)?.[1]) || null;
const at = (row, x, y) => row?.[1] === x && row[2] === y;
const directions = [[1, 0, 1], [2, 0, -1], [4, 1, 0], [8, -1, 0]];
const keys = list.split(',').map((key) => key.trim());
const expectedKeys = new Set(keys.map(ckey));
const players = [];
const pending = new Map();
const traffic = Object.create(null);
const deltaSample = { messages: 0, field_bytes: Object.create(null) };
// dmrun uses smaller fragments for compressed messages. Server frames are unmasked.
function framedBytes(payload, fragment) {
  const full = Math.floor(payload / fragment), rest = payload % fragment;
  return payload + full * 4 + (rest > 125 ? 4 : rest > 0 ? 2 : 0);
}
let active = false;
let activeDeadline;
let loadStart;
let loadEnd;
let nextLogin = 0;

function setting(name, fallback, minimum, integer = false) {
  const n = Number(env[name] ?? fallback);
  if (!Number.isFinite(n) || n < minimum || (integer && !Number.isInteger(n))) throw new Error(`invalid ${name}`);
  return n;
}

function retain(history, value, limit) {
  if (history.length === limit) history.shift();
  history.push(value);
}

function quantile(sorted, fraction) {
  return sorted.length ? +(sorted[Math.ceil(sorted.length * fraction) - 1]).toFixed(3) : null;
}

function rtts(values) {
  const sorted = [...values].sort((a, b) => a - b);
  return { move_rtt_p50_ms: quantile(sorted, .5), move_rtt_p95_ms: quantile(sorted, .95), move_rtt_max_ms: quantile(sorted, 1) };
}

async function until(p, cond, seconds, stage) {
  const deadline = now() + seconds * (sustained ? 6000 : 1000);
  while (true) {
    const lost = players.find((other) => other.closed || other.error);
    if (lost) throw new Error(`${lost.key} (${lost.stage}): ${lost.error ?? 'disconnected'}`);
    const result = cond();
    if (result) return result;
    if (now() >= deadline) throw new Error(`${p.key}: timed out waiting for ${stage}`);
    await sleep(100);
  }
}

function finishMove(move) {
  pending.delete(move.p.mobId);
  move.p.pending = null;
  if (move.rtt === undefined) {
    if (move.measured) move.p.unmatched++;
    move.p.blockedEdges.set(move.edge, now() + 10_000);
    if (move.p.blockedEdges.size > 128) move.p.blockedEdges.delete(move.p.blockedEdges.keys().next().value);
  } else if (move.measured && move.witnesses?.size) {
    move.p.observerMatches++;
    const bucket = Math.floor((move.sent - measureStart) / 60_000);
    move.p.witnessedMinutes.add(bucket);
    for (const witness of move.witnesses) {
      witness.observedPeers++;
      witness.observedMinutes.add(bucket);
    }
  }
}

function observeView(p, message, received) {
  const before = p.atoms;
  const changed = new Map();
  const removed = new Set();
  for (const row of message.atoms) {
    if (row[3] === 2 && row[7] == null) changed.set(row[0], row);
    else if (before.has(row[0])) removed.add(row[0]);
  }
  for (const pose of message.poses ?? []) {
    const prev = before.get(pose[0]);
    if (prev) changed.set(pose[0], [pose[0], pose[1], pose[2], prev[3], prev[4], { ...prev[5], d: pose[5], ...(pose[3] || pose[4] ? { step: [pose[3], pose[4]] } : {}) }, pose[6]]);
  }
  if (message.t === 'view_delta') {
    if (!p.view) throw new Error('view delta before full view');
    p.atoms = new Map();
    for (const id of message.atom_order) {
      const row = changed.get(id) ?? (removed.has(id) ? undefined : before.get(id));
      if (row) p.atoms.set(id, row);
    }
  } else {
    p.atoms = changed;
  }
  // The driver consumes mob rows only. Keeping HUD and appearance history
  // would add substantial allocation and copy work to every delta.
  p.view = { cx: message.cx, cy: message.cy, tl: message.tl, you: message.you ?? p.view?.you };
  p.views++;
  if (!active) return;
  if (Number.isInteger(message.you) && message.you !== p.mobId) p.error = 'view self ID changed during load';
  const measured = received >= measureStart;
  if (measured) {
    p.activeViews++;
    if (message.tl != null) p.tickLags.add(message.tl);
  }
  const self = p.atoms.get(p.mobId);
  if (self) {
    const tile = `${self[1]},${self[2]}`;
    if (measured) {
      p.visited.add(tile);
      p.maxDistanceFromSpawn = Math.max(p.maxDistanceFromSpawn, Math.abs(self[1] - p.home[0]) + Math.abs(self[2] - p.home[1]));
      if (at(self, ...p.goal)) p.reachedGoal = true;
    }
    if (!at(before.get(p.mobId), self[1], self[2])) {
      p.routeVisits.set(tile, (p.routeVisits.get(tile) ?? 0) + 1);
    }
  }
  for (const [id, row] of changed) {
    const move = pending.get(id);
    if (!move || received > move.expires || !at(before.get(id), move.fromX, move.fromY)) continue;
    if (!at(row, move.x, move.y)) {
      if (p === move.p && move.rtt === undefined && !at(row, move.fromX, move.fromY)) finishMove(move);
      continue;
    }
    if (p === move.p && move.rtt === undefined) {
      move.rtt = received - move.sent;
      if (move.measured) {
        p.rtts.push(move.rtt);
        p.movedMinutes.add(Math.floor((move.sent - measureStart) / 60_000));
      }
    } else if (p !== move.p) {
      move.witnesses ??= new Set();
      move.witnesses.add(p);
    }
  }
}

const emptyStats = () => ({
  close: null, error: null, closed: false, views: 0, activeViews: 0, bytes: 0, messages: 0,
  sent: 0, rtts: [], unmatched: 0, observerMatches: 0, observedPeers: 0, speech: 0, heard: 0,
  skipped: 0, missedSlots: 0, maxScheduleDelay: 0, maxBufferedAmount: 0, lastReceive: null,
  visited: new Set(), tickLags: new Set(), blockedEdges: new Map(), pending: null,
  reachedGoal: false, maxDistanceFromSpawn: 0,
  movedMinutes: new Set(), witnessedMinutes: new Set(), observedMinutes: new Set(),
});

async function connect(p) {
  const slot = Math.max(now(), nextLogin);
  nextLogin = slot + setting('LOAD_RAMP_MS', sustained ? 100 : 0, 0);
  if (slot > now()) await sleep(slot - now());
  p.stage = 'connect';
  const url = `ws://127.0.0.1:${port}/?key=${encodeURIComponent(p.key)}&locale=zh-Hans${env.LOAD_DELTAS ? '&view=delta&appearances=cache&order=runs&layers=cache' : ''}${env.LOAD_POSES === '1' ? '&poses=1' : ''}`;
  // In the isolated fixture only the first player has localhost privileges.
  const compressed = env.LOAD_COMPRESS === '1';
  const options = env.LOAD_ORDINARY_PLAYERS === '1' && p.index > 0
    ? { headers: { 'X-Forwarded-For': `192.0.2.${p.index}` } }
    : [];
  const ws = p.ws = new WebSocket(url + (compressed ? '&compress=deflate' : ''), options);
  ws.binaryType = 'arraybuffer';
  p.send = (data) => {
    if (ws.readyState !== WebSocket.OPEN) throw new Error(`${p.key}: WebSocket is not open`);
    ws.send(JSON.stringify(data));
    p.maxBufferedAmount = Math.max(p.maxBufferedAmount, ws.bufferedAmount);
  };
  p.pages = [];
  p.pageNumber = 0;
  p.chat = [];
  p.sounds = [];
  p.verbs = [];
  p.atoms = new Map();
  p.links = {};
  p.inspected = new Map();
  p.chatSeen = new Map();
  p.view = null;
  p.mobId = null;
  p.self = () => p.atoms.get(p.mobId);
  p.name = () => p.self()?.[4];
  p.newWindow = (since) => {
    for (const [i, opt] of p.pages.slice().reverse()) {
      if (i <= since) break;
      const match = /(?:window=|^)(tgui-window-\d+)(?:[.;:]|$)/.exec(opt);
      if (match) return match[1];
    }
    return null;
  };
  p.hasData = (since, window, pattern) => p.pages.some(
    ([i, control, body]) => i > since && control.startsWith(window) && pattern.test(body));
  p.tgui = (window, type, payload) => {
    const q = new URLSearchParams({ tgui: '1', window_id: window, type });
    if (payload !== undefined) q.set('payload', JSON.stringify(payload));
    p.send({ t: 'topic', href: `?${q}` });
  };
  const savePage = (control, text) => {
    const body = decode(text);
    if (control.includes('tgui-window-')) retain(p.pages, [++p.pageNumber, control, body], 128);
    if (!/character_setup=1|late_join=1|toggle_ready=1/.test(body)) return;
    for (const [href] of body.matchAll(/byond:\/\/\?[^'"\s>]+/g)) {
      const match = /(?:[?;&])(character_setup|late_join|toggle_ready)=1\b/.exec(href);
      if (match) p.links[match[1]] = href.replaceAll('&amp;', '&');
    }
  };
  const saveChat = (text, received) => {
    const line = strip(text);
    if (!active) retain(p.chat, line, 100);
    if (!active) return;
    for (const match of line.matchAll(/DMRUNLOAD ([\p{L}\p{N}]+) (\d+)/gu)) {
      const [, speaker, sequence] = match;
      if (speaker !== p.ckey && expectedKeys.has(speaker) && Number(sequence) > (p.chatSeen.get(speaker) ?? 0)) {
        p.chatSeen.set(speaker, Number(sequence));
        if (received >= measureStart) p.heard++;
      }
    }
  };
  const appearances = new ViewAppearances();
  const receive = (data, bytes, fragment = 4096) => {
    const received = now();
    p.lastReceive = received;
    p.bytes += bytes;
    p.messages++;
    try {
      const m = JSON.parse(data);
      if (active && received >= measureStart && received < activeDeadline) {
        const bucket = traffic[m.t] ??= { messages: 0, json_bytes: 0, payload_bytes: 0, ws_bytes: 0 };
        bucket.messages++;
        bucket.json_bytes += Buffer.byteLength(data);
        bucket.payload_bytes += bytes;
        bucket.ws_bytes += framedBytes(bytes, fragment);
        if (m.t === 'view_delta' && bucket.messages % 256 === 1) {
          deltaSample.messages++;
          for (const [field, value] of Object.entries(m)) {
            const length = Buffer.byteLength(JSON.stringify(value));
            deltaSample.field_bytes[field] = (deltaSample.field_bytes[field] ?? 0) + length;
          }
        }
      }
      if (m.t === 'view' || m.t === 'view_delta') {
        appearances.decode(m);
        observeView(p, m, received);
      }
      else if (m.t === 'verbs') p.verbs = m.list;
      else if (m.t === 'inspect_reply') {
        if (p.waitingInspect === m.id) p.inspected.set(m.id, m);
        if (active && m.id === p.clientId
          && refId(m.vars?.find(([name]) => name === 'mob')?.[1]) !== p.mobId) {
          p.error = 'client mob changed during load';
        }
      }
      else if (m.t === 'sound' && m.file) retain(p.sounds, m.file, 64);
      else if (m.t === 'winget') {
        // A 960x544 map in a maximized window, as a browser page would answer.
        const sizes = { map: '960x544', mapwindow: '960x544', mainwindow: '1400x900', split: '1400x900' };
        const values = {};
        for (const c of m.controls) for (const prop of m.props) {
          const leaf = c.split('.').pop();
          values[`${c}.${prop}`] = prop === 'size' ? (sizes[leaf] ?? '') : prop === 'is-maximized' ? 'true' : prop === 'zoom' ? '0' : '';
        }
        p.send({ t: 'winget_reply', id: m.id, values });
      }
      else if (m.t === 'browse' && m.html) {
        const probe = /asset_cache_confirm_arrival=(\d+)/.exec(m.html);
        if (probe) p.send({ t: 'topic', href: `?asset_cache_confirm_arrival=${probe[1]}` });
        else savePage(m.options ?? '', m.html);
      }
      else if (m.t === 'output' && m.text) {
        if (/browseroutput/.test(m.control ?? '')) saveChat(m.text, received);
        else savePage(m.control ?? '', m.text);
      } else if (m.t === 'msg') saveChat(m.text, received);
      else if (m.t === 'prompt') {
        const choices = m.choices ?? [];
        p.send({ t: 'prompt_reply', id: m.id, value: choices.includes('Yes') ? 'Yes' : (choices[0] ?? '') });
      } else if (['denied', 'replaced', 'reboot'].includes(m.t)) {
        p.error = `${m.t}${m.reason ? `: ${m.reason}` : ''}`;
      }
    } catch (error) {
      p.error = error.message;
    }
  };
  ws.onclose = (event) => {
    p.closed = true;
    if (loadEnd === undefined) p.close = { code: event.code, reason: event.reason, at_ms: Date.now(), stage: p.stage };
  };
  const fail = e => { p.error = String(e); ws.close(); };
  const decoder = compressed ? new SocketDecoder(new DecompressionStream('deflate-raw'), receive, fail) : null;
  ws.onmessage = ({ data }) => {
    if (typeof data === 'string') receive(data, Buffer.byteLength(data), 16384);
    else decoder.write(data).catch(fail);
  };
  if (decoder) ws.addEventListener('close', () => { void decoder.finish().catch(fail); });
  ws.onerror = (event) => { p.error ??= event.message || 'WebSocket error'; };
  await until(p, () => ws.readyState === WebSocket.OPEN, 20, 'WebSocket open');
}

async function inspect(p, id) {
  p.waitingInspect = id;
  p.send({ t: 'inspect', id });
  const reply = await until(p, () => p.inspected.get(id), 10, `inspect reply for id ${id}`);
  p.inspected.delete(id);
  p.waitingInspect = null;
  return reply;
}

async function preferences(p) {
  await connect(p);
  p.stage = 'lobby';
  await until(p, () => p.links.character_setup && (p.links.toggle_ready || p.links.late_join), 60, 'lobby links');
  // The lobby link points to this connection's new-player mob. Follow its
  // client ref now, before latejoin replaces the old mob.
  const href = p.links.late_join ?? p.links.toggle_ready;
  const ref = /(?:[?;&])src=\[0x([0-9a-f]+)\]/i.exec(href);
  if (ref) {
    p.lobbyId = Number.parseInt(ref[1], 16);
    const lobby = await inspect(p, p.lobbyId);
    if (lobby.vars?.some(([name, value]) => name === 'ckey' && value === JSON.stringify(p.ckey))) {
      p.clientId = refId(lobby.vars.find(([name]) => name === 'client')?.[1]);
    }
  }
  p.stage = 'preferences';
  const since = p.pageNumber;
  p.send({ t: 'topic', href: p.links.character_setup });
  const window = await until(p, () => p.newWindow(since), 15, 'character setup window');
  p.tgui(window, 'ready');
  await until(p, () => p.hasData(since, window, /character_preferences/), 30, 'character preferences');
  p.tgui(window, 'close');
}

async function latejoin(p) {
  p.stage = 'latejoin';
  const since = p.pageNumber;
  const href = p.links.late_join ?? p.links.toggle_ready.replace('toggle_ready=1', 'late_join=1');
  p.send({ t: 'topic', href });
  const window = await until(p, () => p.newWindow(since), 15, 'latejoin window');
  p.tgui(window, 'ready');
  await until(p, () => p.hasData(since, window, /JobSelection/), 30, 'latejoin data');
  p.tgui(window, 'act/select_job', { job });
  p.stage = 'identity';
  const assigned = () => p.verbs.length > 0 && !p.verbs.includes('new_player_panel') && p.atoms.size > 0;
  await until(p, assigned, 90, 'character transfer');
  if (p.clientId) {
    const deadline = now() + (sustained ? 90_000 : 15_000);
    while (now() < deadline && !p.mobId) {
      const client = await inspect(p, p.clientId);
      const id = refId(client.vars?.find(([name]) => name === 'mob')?.[1]);
      if (id && id !== p.lobbyId) p.mobId = id;
      else await sleep(250);
    }
  } else if (Number.isInteger(p.view?.you) && p.view.you !== p.lobbyId) {
    p.mobId = p.view.you;
  } else {
    // Older fixtures may lack a client ref. Check exact ckeys on visible
    // candidates, starting with the eye tile to minimize admission traffic.
    const candidates = [...p.atoms.values()].sort(
      (a, b) => Number(at(b, p.view.cx, p.view.cy)) - Number(at(a, p.view.cx, p.view.cy)));
    for (const row of candidates) {
      if (row[0] === p.lobbyId) continue;
      const reply = await inspect(p, row[0]);
      if (reply.vars?.some(([name, value]) => name === 'ckey' && value === JSON.stringify(p.ckey))) {
        p.mobId = row[0];
        break;
      }
    }
  }
  if (!p.mobId) throw new Error(`${p.key}: could not establish an exact character ID`);
  await until(p, p.self, 30, `own mob #${p.mobId} in view`);
  p.stage = 'spawned';
  console.log(`ok   ${p.key} is ${p.name()} (#${p.mobId}) at ${p.self().slice(1, 3)}`);
}

async function inPool(items, concurrency, work) {
  let next = 0;
  let failure;
  await Promise.all(Array.from({ length: Math.min(items.length, concurrency) }, async () => {
    while (!failure && next < items.length) {
      const player = items[next++];
      try { await work(player); } catch (error) { failure ??= error; }
    }
  }));
  if (failure) throw failure;
}

function random(seed) {
  return () => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed / 2 ** 32;
  };
}

function chooseDirection(p, pattern, slot, row) {
  if (pattern === 'legacy') return directions[(slot + p.index) % directions.length];
  const [, x, y] = row;
  const peer = p.partner?.self();
  const goal = pattern === 'dispersed' ? p.goal : p.home;
  // Advance toward a group destination while close to a partner; converge
  // again when separated so there is a client in range to witness movement.
  const rendezvous = peer && Math.max(Math.abs(x - peer[1]), Math.abs(y - peer[2])) > 3;
  const [gx, gy] = rendezvous ? peer.slice(1, 3) : goal;
  let best;
  let bestScore = -Infinity;
  const occupied = new Set([...p.atoms.values()].filter((other) => other[0] !== p.mobId).map((other) => other.slice(1, 3).join(',')));
  for (const direction of directions) {
    const [dir, dx, dy] = direction;
    const tx = x + dx;
    const ty = y + dy;
    const blocked = (p.blockedEdges.get(`${x},${y},${dir}`) ?? 0) > now();
    const tile = `${tx},${ty}`;
    const crowded = occupied.has(tile);
    const revisits = p.routeVisits.get(tile) ?? 0;
    const score = p.random() * 2 - revisits - (blocked ? 50 : 0) - (crowded ? 4 : 0)
      - (Math.abs(tx - gx) + Math.abs(ty - gy)) * (rendezvous ? 3 : 1);
    if (score > bestScore) {
      best = direction;
      bestScore = score;
    }
  }
  return best;
}

function makeMove(p, pattern, slot, expiresAfter) {
  const row = p.self();
  if (p.pending && (p.pending.expires <= now() || p.pending.rtt !== undefined)) finishMove(p.pending);
  if (!row || p.pending) {
    if (now() >= measureStart) p.skipped++;
    return;
  }
  const [, fromX, fromY] = row;
  const [dir, dx, dy] = chooseDirection(p, pattern, slot, row);
  const sent = now();
  if (sent >= activeDeadline) return;
  const measured = sent >= measureStart;
  const move = { p, fromX, fromY, x: fromX + dx, y: fromY + dy, edge: `${fromX},${fromY},${dir}`,
    sent, expires: sent + expiresAfter, measured };
  p.send({ t: 'move', dir });
  if (measured) p.sent++;
  pending.set(p.mobId, move);
  p.pending = move;
}

let measureStart = Infinity;
let loadConfig;
let driverDelay;

async function load() {
  const duration = setting('LOAD_MINUTES', 0, 0) * 60000;
  const warmup = setting('LOAD_WARMUP_SECONDS', 0, 0) * 1000;
  const interval = setting('LOAD_MOVE_MS', 2000, 1);
  const expiresAfter = setting('LOAD_MOVE_TIMEOUT_MS', 500, 1);
  const seed = setting('LOAD_SEED', 1729, 0, true);
  const pattern = env.LOAD_PATTERN ?? 'dense';
  if (!['dispersed', 'dense', 'legacy', 'burst'].includes(pattern)) throw new Error('invalid LOAD_PATTERN');
  if (!Number.isFinite(duration) || warmup >= duration) throw new Error('LOAD_MINUTES must be finite and longer than warmup');
  loadConfig = { pattern, seed, move_ms: interval, move_timeout_ms: expiresAfter, warmup_ms: warmup, requested_ms: duration };
  const unpaired = new Set(players);
  while (unpaired.size) {
    const [p] = unpaired;
    unpaired.delete(p);
    const [, x, y] = p.self();
    const distance = (o) => Math.abs(o.self()[1] - x) + Math.abs(o.self()[2] - y);
    const partner = [...unpaired].sort((a, b) => distance(a) - distance(b))[0];
    if (partner) {
      p.partner = partner;
      partner.partner = p;
      unpaired.delete(partner);
    }
    const rng = random(seed + p.index);
    rng();
    const angle = rng() * 2 * Math.PI;
    const radius = 8 + Math.floor(rng() * 14);
    const goal = [x + Math.round(radius * Math.cos(angle)), y + Math.round(radius * Math.sin(angle))];
    for (const player of [p, partner].filter(Boolean)) {
      player.home = player.self().slice(1, 3);
      player.goal = goal;
      player.random = random(seed + 31 * player.index);
      player.routeVisits = new Map([[player.self().slice(1, 3).join(','), 1]]);
    }
  }
  const lag = monitorEventLoopDelay({ resolution: 10 });
  lag.enable();
  const start = now();
  loadStart = Date.now();
  measureStart = start + warmup;
  activeDeadline = start + duration;
  active = true;
  json({ load_start_ms: loadStart, load_start_monotonic_ms: start });
  let lastSample = start;
  let previous = players.map((p) => ({ bytes: p.bytes, messages: p.messages }));
  const synchronized = pattern === 'legacy' || pattern === 'burst';
  const chatSpacing = Math.min(60_000, duration) / players.length;
  for (const p of players) {
    p.stage = 'active';
    p.nextMove = start + (synchronized ? 0 : interval * p.index / players.length);
    p.nextChat = start + chatSpacing * p.index;
    p.nextAudit = start + Math.min(60_000, duration / 2) * (p.index + 1) / players.length;
    p.chatSequence = 0;
    p.slot = 0;
  }

  async function sample(atTime) {
    const seconds = (atTime - lastSample) / 1000;
    if (seconds <= 0) return;
    let rssKiB = null;
    if (env.LOAD_PID) {
      const status = await readFile(`/proc/${env.LOAD_PID}/status`, 'utf8');
      rssKiB = Number(/VmRSS:\s+(\d+)/.exec(status)?.[1] ?? 0);
    }
    const clients = players.map((p, i) => ({ key: p.key,
      bytes_per_sec: Math.round((p.bytes - previous[i].bytes) / seconds),
      messages_per_sec: +((p.messages - previous[i].messages) / seconds).toFixed(2),
      x: p.view?.cx, y: p.view?.cy }));
    json({ elapsed_sec: Math.round((atTime - start) / 1000), rss_kib: rssKiB, clients });
    previous = players.map((p) => ({ bytes: p.bytes, messages: p.messages }));
    lastSample = atTime;
  }

  try {
    while (now() < activeDeadline) {
      let next = Math.min(activeDeadline, lastSample + 60_000);
      for (const p of players) {
        if (p.closed || p.error) throw new Error(`${p.key}: ${p.error ?? 'disconnected during load'}`);
        const time = now();
        if (time >= activeDeadline) break;
        if (time >= p.nextMove) {
          const delay = time - p.nextMove;
          const missed = Math.floor(delay / interval);
          if (time >= measureStart) {
            p.maxScheduleDelay = Math.max(p.maxScheduleDelay, delay);
            p.missedSlots += missed;
          }
          p.slot += missed;
          p.nextMove += (missed + 1) * interval;
          makeMove(p, pattern, p.slot++, expiresAfter);
        }
        if (time >= p.nextChat) {
          p.nextChat += (Math.floor((time - p.nextChat) / 60_000) + 1) * 60_000;
          p.send({ t: 'cmd', verb: 'say_verb', arg: `DMRUNLOAD ${p.ckey} ${++p.chatSequence}` });
          if (time >= measureStart) p.speech++;
        }
        if (p.clientId && time >= p.nextAudit) {
          p.send({ t: 'inspect', id: p.clientId });
          p.nextAudit = time + 60_000;
        }
        next = Math.min(next, p.nextMove, p.nextChat, p.clientId ? p.nextAudit : Infinity);
      }
      if (now() - lastSample >= 60_000) await sample(now());
      if (now() < activeDeadline) await sleep(Math.max(1, next - now()));
    }
  } finally {
    active = false;
    loadEnd = Date.now();
    const end = now();
    json({ load_end_ms: loadEnd, load_end_monotonic_ms: end });
    for (const move of pending.values()) finishMove(move);
    lag.disable();
    driverDelay = { p95_ms: +(lag.percentile(95) / 1e6).toFixed(3), max_ms: +(lag.max / 1e6).toFixed(3) };
    await sample(end);
  }
}

async function smoke() {
  const failure = [];
  const check = (ok, message) => {
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${message}`);
    if (!ok) failure.push(message);
  };
  for (const p of players) {
    const near = players.filter((o) => o !== p && Math.abs(o.view.cx - p.view.cx) <= 7 && Math.abs(o.view.cy - p.view.cy) <= 7);
    if (near.length) check(near.every((o) => p.atoms.has(o.mobId)), `${p.key} sees ${near.map((o) => o.name()).join(', ')}`);
  }

  const [first] = players;
  const line = `大家好，这里是${first.key}`;
  for (const p of players) p.chat.length = 0;
  first.send({ t: 'cmd', verb: 'say_verb', arg: line });
  await sleep(2500);
  const nearFirst = (p) => Math.abs(p.view.cx - first.view.cx) <= 7 && Math.abs(p.view.cy - first.view.cy) <= 7;
  for (const p of players.filter(nearFirst)) {
    check(p.chat.some((m) => m.includes(line)), `${p.key} hears "${line}"`);
  }

  const mover = players.find((p) => players.some((o) => o !== p && o.atoms.has(p.mobId)));
  const observer = players.find((p) => p !== mover && mover && p.atoms.has(mover.mobId));
  check(!!observer, 'a player can observe another player moving');
  if (observer) {
    const [, x, y] = mover.self();
    let moved = false;
    for (const [dir, dx, dy] of directions) {
      mover.send({ t: 'move', dir });
      await sleep(800);
      if (at(mover.self(), x + dx, y + dy)) {
        await until(observer, () => at(observer.atoms.get(mover.mobId), x + dx, y + dy), 5, `view of ${mover.key} moving`);
        moved = true;
        break;
      }
    }
    check(moved, `${mover.key} can walk`);
  }

  check(players.some((p) => p.sounds.length), `sounds play (${[...new Set(players.flatMap((p) => p.sounds))].slice(0, 4).join(', ')})`);
  for (const p of players) console.log(`     ${p.key}: ${p.views} views, ${p.sounds.length} sounds, ${(p.bytes / 1048576).toFixed(1)} MB received`);
  return failure;
}

async function run() {
  let errors = [];
  const target = setting('LOAD_TARGET_CLIENTS', keys.length, 1, true);
  try {
    if (keys.length !== target || expectedKeys.size !== keys.length || expectedKeys.has('')) {
      throw new Error('expected LOAD_TARGET_CLIENTS distinct nonempty player keys');
    }
    players.push(...keys.map((key, index) => ({ key, index, ckey: ckey(key), stage: 'queued', ...emptyStats() })));
    const concurrency = setting('LOAD_JOIN_CONCURRENCY', sustained ? 2 : 1, 1, true);
    await inPool(players, concurrency, preferences);
    const first = players[0];
    if (!first.links.late_join) {
      first.stage = 'round start';
      first.send({ t: 'command', text: '立即开始' });
      await until(first, () => first.chat.some((m) => /欢迎来到|Welcome to/.test(m) && /站|station/i.test(m)) || first.links.late_join, 120, 'round start');
      await sleep(3000);
    }
    await inPool(players, concurrency, latejoin);
    if (new Set(players.map((p) => p.mobId)).size !== target) throw new Error('players do not have distinct mob IDs');
    await sleep(2000);
    if (players.some((p) => p.closed || p.error || !p.self())) throw new Error('a player lost its connection or character after spawning');
    json({ players_joined_ms: Date.now(), players: target });
    if (sustained) await load();
    else errors = await smoke();
  } catch (error) {
    errors.push(error.message);
  }

  const clients = players.map((p) => ({
    key: p.key, stage: p.stage, mob_id: p.mobId ?? null, mob_name: p.name?.() ?? null, close: p.close, error: p.error,
    disconnects: Number(p.closed || p.ws?.readyState === WebSocket.CLOSING),
    move_sent: p.sent, move_matched: p.rtts.length, unmatched_moves: p.unmatched,
    observer_matches: p.observerMatches, observed_peer_moves: p.observedPeers, ...rtts(p.rtts),
    minutes_with_movement: p.movedMinutes.size, minutes_with_witnesses: p.witnessedMinutes.size,
    minutes_observing_peers: p.observedMinutes.size,
    chat_sent: p.speech, chat_heard_count: p.heard, view_frames_received: sustained ? p.activeViews : p.views,
    visited_tiles: p.visited.size, skipped_move_slots: p.skipped, missed_move_slots: p.missedSlots,
    max_schedule_delay_ms: +p.maxScheduleDelay.toFixed(3), max_buffered_amount: p.maxBufferedAmount,
    last_receive_age_ms: p.lastReceive == null ? null : +(now() - p.lastReceive).toFixed(3),
    route_goal: p.goal ?? null, final_position: p.self?.()?.slice(1, 3) ?? null,
    reached_route_goal: p.reachedGoal, max_distance_from_spawn: p.maxDistanceFromSpawn,
  }));
  const disconnects = clients.reduce((count, p) => count + p.disconnects, 0);
  const activePlayersMoved = clients.filter((p) => p.move_matched > 0).length;
  const activePlayersObserved = clients.filter((p) => p.observer_matches > 0 && p.observed_peer_moves > 0).length;
  const aggregate = rtts(players.flatMap((p) => p.rtts));
  for (const field of ['move_sent', 'move_matched', 'unmatched_moves', 'chat_heard_count', 'view_frames_received']) {
    aggregate[field] = clients.reduce((sum, p) => sum + p[field], 0);
  }
  if (disconnects) errors.push(`${disconnects} player(s) disconnected`);
  if (sustained && strict) {
    const fullMinutes = Math.max(1, Math.floor(((loadConfig?.requested_ms ?? 0) - (loadConfig?.warmup_ms ?? 0)) / 60_000));
    for (const [i, p] of players.entries()) {
      for (let minute = 0; minute < fullMinutes; minute++) {
        if (!p.movedMinutes.has(minute) || (target > 1 && (!p.witnessedMinutes.has(minute) || !p.observedMinutes.has(minute)))) {
          errors.push(`${p.key}: missing matched movement or peer-view evidence in measured minute ${minute + 1}`);
          break;
        }
      }
      if (clients[i].move_rtt_p95_ms > 100) errors.push(`${p.key}: move RTT p95 exceeds 100 ms`);
      if (p.error) errors.push(`${p.key}: ${p.error}`);
    }
  }
  const summary = { type: 'load_summary', traffic, delta_sample: deltaSample, status: errors.length ? 'failed' : 'passed', errors, target_clients: target,
    load_start_ms: loadStart ?? null, load_end_ms: loadEnd ?? null, ...loadConfig, ...aggregate,
    disconnects, active_players_moved: activePlayersMoved, active_players_observed: activePlayersObserved,
    tick_lags_ds: [...new Set(players.flatMap((p) => [...p.tickLags]))].sort((a, b) => a - b),
    driver_event_loop_delay: driverDelay ?? null, clients };
  if (sustained || env.LOAD_STRICT !== undefined || env.LOAD_REPORT_JSON) json(summary);
  if (env.LOAD_REPORT_JSON) await writeFile(env.LOAD_REPORT_JSON, JSON.stringify(summary, null, 2) + '\n');
  for (const error of errors) console.error(`FAIL ${error}`);
  return Number(errors.length > 0);
}

try {
  process.exitCode = await run();
} catch (error) {
  console.error(`FAIL ${error.message}`);
  process.exitCode = 1;
} finally {
  // The end marker precedes deliberate socket teardown.
  for (const p of players) p.ws?.close();
}
