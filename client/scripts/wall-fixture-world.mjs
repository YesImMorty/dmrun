// Shared by the Web and native #214 tests. Node built-ins only.
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { crc32, deflateSync } from 'node:zlib';

const directions = ['south', 'north', 'east', 'west'];

function word(value) {
  const data = Buffer.alloc(4);
  data.writeUInt32BE(value);
  return data;
}

function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), data]);
  return Buffer.concat([word(data.length), body, word(crc32(body))]);
}

// One row per DMI state. The original 48-pixel strip sits inside the
// 80-pixel fixture. A second strip is disjoint so losing the ordinary
// overlay, or drawing the emissive mask in its place, cannot pass.
function atlas(states) {
  const stride = 1 + 4 * 128;
  const rows = Buffer.alloc(states.length * 32 * stride);
  let text = 'Description\0# BEGIN DMI\nversion = 4.0\n\twidth = 32\n\theight = 32\n';
  for (const [row, [name, shape]] of states.entries()) {
    text += `state = "${name}"\n\tdirs = 4\n\tframes = 1\n`;
    for (let dir = 0; dir < 4; dir++) {
      for (let x = 0; x < 32; x++) for (let y = 0; y < 32; y++) {
        const u = dir < 2 ? x : y, v = [31 - y, y, 31 - x, x][dir];
        const solid = shape === 'base' ? u >= 6 && u <= 25 && v < 4
          : u >= 8 && u <= 23 && (shape === 'inner' ? v < 3 : v >= 6 && v < 9);
        if (!solid) continue;
        const rgb = shape === 'base' ? [255, 0, 0] : shape === 'marker' ? [0, 0, 255] : [0, 255, 0];
        rows.set([...rgb, 255], (32 * row + y) * stride + 1 + 4 * (dir * 32 + x));
      }
    }
  }
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', Buffer.concat([word(128), word(32 * states.length), Buffer.from([8, 6, 0, 0, 0])])),
    chunk('tEXt', Buffer.from(text + '# END DMI\n')), chunk('IDAT', deflateSync(rows)), chunk('IEND', Buffer.alloc(0)),
  ]);
}

const dirs = [2, 1, 4, 8];
export const cases = ['fixture', 'wall', 'camera', 'airlock'];
const placements = cases.flatMap((type, row) => directions.map((direction, i) =>
  `    new /obj/test/${type}/${direction}(locate(${[2, 4, 6, 9][i]}, ${[5, 2, 3, 7][row]}, 1))`
));

export const fixtureCount = placements.length;

export function fixtures(cwd, relayed) {
  const rows = Array(9).fill('aaaaaaaaa').join('\n');
  writeFileSync(resolve(cwd, 'test.dmm'), `"a" = (/obj/behind,/turf,/area)\n\n(1,1,1) = {"\n${rows}\n"}\n`);
  writeFileSync(resolve(cwd, 'base.dmi'), atlas([['tube', 'base']]));
  writeFileSync(resolve(cwd, 'strip.dmi'), atlas([['tube', 'inner'], ['lit', 'outer']]));
  writeFileSync(resolve(cwd, 'camera.dmi'), atlas([['camera', 'base'], ['camera_on', 'outer']]));
  writeFileSync(resolve(cwd, 'door.dmi'), atlas([
    ['closed', 'base'], ['lights', 'outer'], ...dirs.map(d => [`unres_${d}`, 'marker']),
  ]));
  writeFileSync(resolve(cwd, 'fixture.dme'), `#include "test.dmm"
/world
    name = "Offline Fixture QA"
    view = 6
/mob/Login()
    ..()
    loc = locate(5, 5, 1)
    client.screen += new /obj/pm()
${relayed ? `    client.screen += new /obj/world_pm()
    client.screen += new /obj/world_relay()
    client.screen += new /obj/light_pm()
    client.screen += new /obj/light_relay()` : ''}
${placements.join('\n')}
/turf
    plane = -6
/obj/behind
    plane = -4
    name = "QA back"
    mouse_opacity = 2
/obj/pm
    plane = -46
    appearance_flags = 128
    mouse_opacity = 0
    screen_loc = "CENTER"
${relayed ? '    render_target = "*emit"' : ''}
/obj/world_pm
    plane = -4
    appearance_flags = 128
    render_target = "*game"
    screen_loc = "CENTER"
/obj/world_relay
    plane = -1
    appearance_flags = 1056
    render_source = "*game"
    screen_loc = "1,1"
    layer = 1376
/obj/light_pm
    plane = 11
    appearance_flags = 128
    render_target = "*olight"
    mouse_opacity = 0
    screen_loc = "CENTER"
/obj/light_relay
    plane = 21
    appearance_flags = 1056
    render_source = "*olight"
    screen_loc = "1,1"
    layer = 1391
    mouse_opacity = 0
    blend_mode = 2
/proc/part(file, state, mask = 0)
    var/mutable_appearance/p = new()
    p.icon = file
    p.icon_state = state
    p.plane = -32767
    if(mask)
        p.plane = -46
        p.appearance_flags = 98
        p.color = list(0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,1,1,0,0,0)
    return p
/obj/test
    icon = 'base.dmi'
    icon_state = "tube"
    layer = 4.25
    plane = -4
    var/strip_state = "tube"
/obj/test/wall
    strip_state = "lit"
/obj/test/camera
    icon = 'camera.dmi'
    icon_state = "camera"
/obj/test/airlock
    icon = 'door.dmi'
    icon_state = "closed"
    layer = 3.1
/obj/test/New()
    ..()
    if(istype(src, /obj/test/camera))
        overlays += "camera_on"
        overlays += part(icon, "camera_on", 1)
    else if(istype(src, /obj/test/airlock))
        var/static/list/shared
        if(!shared)
            shared = list(part(icon, "closed"), part(icon, "closed", 1), part(icon, "lights"), part(icon, "lights", 1))
        overlays += shared
        var/mutable_appearance/marker = part(icon, "unres_[dir]")
        marker.plane = 11
        marker.appearance_flags = 66
        if(dir == 8 || dir == 4)
            marker.pixel_w = dir == 8 ? -32 : 32
        else
            marker.pixel_z = dir == 2 ? -32 : 32
        overlays += marker
    else
        overlays = list(part('strip.dmi', strip_state, 1), part('strip.dmi', strip_state))
${cases.map(type => `/obj/test/${type}\n    name = "QA ${type}"\n` +
  directions.map((dir, i) => `/obj/test/${type}/${dir}\n    dir = ${dirs[i]}`).join('\n')).join('\n')}
`);
}
