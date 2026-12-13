// Node 22.4+. The only clients are JSON WebSockets and HTTP resource readers.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createHash, randomBytes} from 'node:crypto';
import {copyFile, mkdtemp, rm, writeFile} from 'node:fs/promises';
import {createServer} from 'node:net';
import {tmpdir} from 'node:os';
import {basename, join, resolve} from 'node:path';
import {setTimeout as pause} from 'node:timers/promises';
import {fileURLToPath} from 'node:url';

const defaultBin = fileURLToPath(new URL('../../../server/target/release/dmrun', import.meta.url));
const upstreamBin = resolve(process.env.UPSTREAM_BIN || defaultBin);
const bridgeBin = resolve(process.env.BRIDGE_BIN || defaultBin);
const dir = await mkdtemp(join(tmpdir(), 'late-icons-'));
const children = [];
const sessions = [];
const colors = {red: [244,44,55,255], blue: [37,109,246,255], green: [16,176,96,255]};
const strictHud = process.argv.includes('--hud');

async function until(label, check) {
    const deadline = Date.now() + 8000;
    do {
        const result = await check();
        if (result) return result;
        await pause(25);
    } while (Date.now() < deadline);
    throw new Error('Timed out waiting for ' + label);
}

async function ports() {
    const reservations = [];
    try {
        for (let i = 0; i < 3; ++i) {
            const server = createServer();
            await new Promise((ok, fail) => server.once('error', fail).listen(0, '127.0.0.1', ok));
            reservations.push(server);
        }
        return reservations.map(server => server.address().port);
    } finally {
        await Promise.all(reservations.map(server => new Promise(ok => server.close(ok))));
    }
}

async function launch(binary, args, origin) {
    const child = spawn(binary, args, {cwd: dir, stdio: 'ignore'});
    const exited = new Promise(ok => child.once('close', ok));
    children.push({child, exited});
    let error;
    child.once('error', e => { error = e; });
    await until(args[0] + ' listener', async () => {
        if (error) throw error;
        assert.equal(child.exitCode, null, args[0] + ' exited during startup');
        return fetch(origin + '/status').then(r => r.ok, () => false);
    });
}

function updateRows(cache, rows, order) {
    if (!order) cache.clear();
    else {
        const keep = new Set(order);
        for (const id of cache.keys()) if (!keep.has(id)) cache.delete(id);
    }
    for (const row of rows) cache.set(row[0], row);
}

async function connect(origin, ticket, x, delta) {
    const ws = new WebSocket(origin.replace('http:', 'ws:') + '/?key=Fixture' + (delta ? '&view=delta' : ''));
    const s = {ws, x, scope: '', verbs: [], atoms: new Map(), screen: new Map(), types: new Set(), messages: [], error: null};
    sessions.push(s);
    ws.onerror = () => { s.error = new Error('WebSocket error'); };
    ws.onmessage = ({data}) => {
        try {
            const m = JSON.parse(data);
            if (m.t === 'bridge_login') ws.send(JSON.stringify({t:'bridge_login', ticket}));
            if (m.t === 'cache_scope') s.scope = m.id;
            if (m.t === 'verbs') s.verbs = m.list;
            if (m.t === 'msg') s.messages.push(m.text);
            if (m.t === 'denied') throw new Error('Bridge denied fixture: ' + m.reason);
            if (m.t === 'view' || m.t === 'view_delta') {
                s.types.add(m.t);
                updateRows(s.atoms, m.atoms, m.atom_order);
                updateRows(s.screen, m.screen, m.screen_order);
                for (const row of s.atoms.values()) {
                    if (row[5]?.s === 'body') assert.equal(row[1], x, 'other room visible');
                }
            }
        } catch (error) { s.error = error; }
    };
    s.app = () => [...s.atoms.values()].find(row => row[5]?.s === 'body')?.[5];
    s.wait = (label, check) => until(label, () => {
        if (s.error) throw s.error;
        assert.notEqual(ws.readyState, WebSocket.CLOSED, 'gateway closed during ' + label);
        return check();
    });
    try {
        await s.wait('initial static DMI and verbs', () => s.scope && s.app()?.i && s.verbs.includes('equipred'));
    } catch (error) {
        console.error('Startup', {scopeReceived: !!s.scope, verbs:s.verbs, rows:[...s.atoms.values()].filter(r => r[5]?.s !== 'floor').map(r => [r[1], r[2], r[5]?.s])});
        throw error;
    }
    assert.equal(s.app().i.split('/')[0], s.scope);
    assert.ok(!s.app().o?.length, 'new wearer unexpectedly equipped');
    return s;
}

async function command(s, verb, ack) {
    const index = s.messages.length;
    s.ws.send(JSON.stringify({t:'cmd', verb, arg:''}));
    await s.wait(verb + ' acknowledgment', () => s.messages.slice(index).includes('done ' + ack));
}

function scoped(s, filename) { return s.scope + '/icons/' + filename; }
async function status(origin, kind, path) {
    const r = await fetch(origin + '/' + kind + '/' + path);
    await r.arrayBuffer();
    return r.status;
}
async function absent(origin, path) {
    for (const kind of ['rsc','meta','rgba']) assert.equal(await status(origin, kind, path), 404, kind + '/' + path);
}

// Match the native resource name to the file itself, independently of the view.
function dmiName(bytes) {
    let id = 0xffffffff;
    for (const byte of bytes) {
        id ^= byte << 24;
        for (let bit = 0; bit < 8; ++bit) id = (id << 1) ^ ((id >>> 31) ? 0xaf : 0);
    }
    return (id >>> 0).toString(16).padStart(8, '0') + '.dmi';
}

async function verifyPixels(origin, path, color) {
    const [dmi, meta, rgba] = await Promise.all(['rsc','meta','rgba'].map(route => fetch(origin + '/' + route + '/' + path)));
    for (const r of [dmi,meta,rgba]) assert.equal(r.status, 200, r.url);
    const bytes = Buffer.from(await dmi.arrayBuffer());
    assert.equal(basename(path), dmiName(bytes));
    const m = await meta.json();
    assert.deepEqual([m.w, m.h, m.cols, Object.keys(m.states)], [32,32,1,['']]);
    assert.deepEqual([m.states[''].o, m.states[''].d, m.states[''].f], [0,1,1]);
    const pixels = Buffer.from(await rgba.arrayBuffer());
    assert.deepEqual([pixels.readUInt32LE(0),pixels.readUInt32LE(4),pixels.length], [32,32,8+4096]);
    for (let y = 1; y <= 32; ++y) for (let x = 1; x <= 32; ++x) {
        const offset = 8 + ((32-y)*32+x-1)*4;
        const expected = x >= 21 && x <= 28 && y >= 11 && y <= 19 ? colors[color] : [0,0,0,0];
        assert.deepEqual([...pixels.subarray(offset, offset+4)], expected, color + ' pixel ' + x + ',' + y);
    }
}

async function equip(origin, s, color, previous) {
    await command(s, 'equip' + color, color);
    const path = await s.wait(color + ' late overlay DMI after acknowledged equip', () => {
        const path = s.app()?.o?.[0]?.i;
        return path && path !== previous && path;
    });
    assert.equal(path.split('/')[0], s.scope);
    await verifyPixels(origin, path, color);
    return path;
}

async function close(s) {
    if (s.ws.readyState === WebSocket.CLOSED) return;
    const closed = new Promise(ok => s.ws.addEventListener('close', ok, {once:true}));
    s.ws.close();
    await closed;
}

try {
    const [http, native, bridge] = await ports();
    const up = 'http://127.0.0.1:' + http;
    const origin = 'http://127.0.0.1:' + bridge;
    await copyFile(new URL('room.dme', import.meta.url), join(dir,'room.dme'));
    await copyFile(new URL('../equipment.dmi', import.meta.url), join(dir,'equipment.dmi'));
    const tickets = [randomBytes(32).toString('hex'), randomBytes(32).toString('hex')];
    const profiles = [];
    for (const [i,ticket] of tickets.entries()) {
        const file = join(dir,'fixture-' + i);
        await writeFile(file, 'local dmrun test guest ' + i, {mode:0o600});
        profiles.push({ticket_sha256:createHash('sha256').update(ticket).digest('hex'), auth_file:file});
    }
    await writeFile(join(dir,'profiles.json'), JSON.stringify(profiles), {mode:0o600});
    await launch(upstreamBin, ['run','room.dme','--http',String(http),'--byond-native',String(native)], up);
    await launch(bridgeBin, ['bridge','127.0.0.1:' + native,'--auth-profiles','profiles.json','--http',String(bridge)], origin);
    const a = await connect(origin, tickets[0], 4, true);
    const b = await connect(origin, tickets[1], 18, false);
    assert.notEqual(a.scope,b.scope);
    console.log('PASS both sessions have the preloaded body in disjoint views');
    const red = await equip(origin, a, 'red');
    await absent(origin, scoped(b, basename(red)));
    const blueB = await equip(origin, b, 'blue');
    await absent(origin, scoped(a, basename(blueB)));
    assert.notEqual(basename(red), basename(blueB));
    const blueA = await equip(origin, a, 'blue', red);
    assert.equal(basename(blueA), basename(blueB));
    assert.notEqual(blueA, blueB);
    await command(a, 'stow', 'stow');
    await a.wait('empty equipment', () => !a.app()?.o?.length);
    assert.equal(await equip(origin, a, 'red'), red);
    assert.equal(b.app().o[0].i, blueB);
    console.log('PASS isolated first late slots, change, stow and re-equip:', basename(red), basename(blueB));

    await command(a, 'privategreen', 'green');
    const oracle = await fetch(up + '/rsc/oracle/green.dmi');
    assert.equal(oracle.status, 200);
    const greenName = dmiName(new Uint8Array(await oracle.arrayBuffer()));
    const green = scoped(a, greenName);
    await a.wait('HUD-only DMI on owner', async () => await status(origin, 'meta', green) === 200);
    await verifyPixels(origin, green, 'green');
    await absent(origin, scoped(b, greenName));
    console.log('PASS owner-only HUD DMI:', greenName);
    if (strictHud) {
        const row = await a.wait('private HUD screen row', () => [...a.screen.values()].find(row => row[2] === 'private hand' && row[3].i === green));
        assert.equal(row[1], '1,1');
        assert.ok(![...b.screen.values()].some(row => row[2] === 'private hand'));
        const click = JSON.stringify({t:'click', id:row[0], ix:24, iy:15, button:'left', sl:'1:24,1:15'});
        a.ws.send(click);
        await a.wait('HUD click identity, null location, control and screen-loc',
            () => a.messages.includes('click 1 private hand 1 mapwindow.map 1:24,1:15'));
        b.ws.send(click);
        await command(b, 'clickcount', 'count 0');
        await command(a, 'removehud', 'remove');
        await a.wait('HUD removal', () => !a.screen.has(row[0]));
        a.ws.send(click);
        await command(a, 'clickcount', 'count 1');
        console.log('PASS private hand click, null location, mapwindow.map, screen-loc 1:24,1:15; peer and removed ID rejected');
    }
    assert.ok(a.types.has('view_delta'));
    assert.deepEqual([...b.types], ['view']);
    await close(a);
    await until('retired scope removal', async () => await status(origin, 'rsc', red) === 404);
    for (const path of [red, blueA, green]) await absent(origin, path);
    const again = await connect(origin, tickets[0], 4, true);
    assert.notEqual(again.scope, a.scope);
    for (const path of [red, blueA, green]) await absent(origin, scoped(again, basename(path)));
    await verifyPixels(origin, blueB, 'blue');
    const freshRed = await equip(origin, again, 'red');
    assert.equal(basename(freshRed), basename(red));
    await absent(origin, scoped(b, basename(red)));
    await absent(origin, scoped(again, greenName));
    await command(b, 'stow', 'stow');
    await b.wait('surviving session still handles views', () => !b.app()?.o?.length);
    assert.equal(await equip(origin, b, 'blue'), blueB);
    console.log('PASS private HUD DMI, peer survival and cold reconnect' + (strictHud ? ', including HUD row' : ''));
} finally {
    for (const s of sessions) s.ws.close();
    for (const {child} of children.toReversed()) child.kill();
    await Promise.all(children.map(c => c.exited));
    await rm(dir, {recursive:true, force:true});
}
