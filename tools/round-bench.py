#!/usr/bin/env python3
"""Compare cold and warm DMRun boots using disposable maps and loopback clients.

Run inside a network namespace with only lo. The optional local Git source
supplies aggregate map statistics. Never runs that game or accepts a player
account, external endpoint or credentials. Reports JSON lines.
"""
import argparse
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import math
import os
from pathlib import Path
import random
import re
import runpy
import socket
import statistics
import subprocess
import sys
import tempfile
import time
import urllib.request

WebSocket = runpy.run_path(str(Path(__file__).with_name("endurance-test.py")))["MiniWebSocket"]
http = urllib.request.build_opener(urllib.request.ProxyHandler({}))
now = time.monotonic


def p95(values):
    return sorted(values)[math.ceil(len(values) * .95) - 1] if values else None


def first_view_metrics(joined, expected):
    # pool.map returns submission order. Each participant's first complete
    # view precedes their own ACK, but the two cohorts' rankings may differ.
    if len(joined) != expected or any(
            view is None or ack is None or not 0 <= view <= ack < math.inf for view, ack, *_ in joined):
        raise RuntimeError("incomplete or inconsistent initial view cohort")
    times = [row[0] for row in joined]
    return dict(first_view_ms=min(times, default=None), first_view_p95_ms=p95(times),
                last_view_ms=max(times, default=None))


# This is a statistics extractor for one pinned public map, not a general DMM
# loader. Nothing from it is copied into the temporary world as source text.
REVISION = "d228fded1011efddf52b6b16701a0bdfa9784c80"
STATION = "_maps/map_files/NorthStar/north_star.dmm"
SHA256 = "93417de0ff224c22168515af4fce4adc176eadaacb88df29f3a4872b8725b0db"


def station_fixture(repo, mode):
    source = subprocess.check_output(
        ["git", "-C", str(repo.resolve()), "show", f"{REVISION}:{STATION}"],
        env={"PATH": os.environ["PATH"], "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
             "GIT_NO_LAZY_FETCH": "1", "GIT_ALLOW_PROTOCOL": "",
             "GIT_NO_REPLACE_OBJECTS": "1", "GIT_OPTIONAL_LOCKS": "0"})
    if hashlib.sha256(source).hexdigest() != SHA256:
        raise ValueError("unexpected map digest")
    result = anonymize(source, 255, 4, mode)
    if result["profile"]["keys"] != 13021 or result["profile"]["devices"] != 18322:
        raise ValueError("incomplete station statistics")
    result["profile"].update(revision=REVISION, sha256=SHA256)
    return result


def anonymize(source, side, levels, mode="none"):
    """Discard locations, names, values and links. Keep counts and layer frequencies."""
    definitions, _, grid = source.partition(b"\n(1,1,1)")
    parts = re.split(rb'^"([a-zA-Z]{3})"\s*=\s*\(\n', definitions, flags=re.M)
    types = defaultdict(dict)
    groups = {b"obj": "part", b"area": "zone", b"turf": "tile", b"mob": "actor"}
    roots = {"part": "/obj", "zone": "/area", "tile": "/turf", "actor": "/mob",
             "device": "/obj", "frame": "/obj"}
    cells = {}
    for key, row in zip(parts[1::2], parts[2::2]):
        elements = re.split(rb'^(/[^\n,{)\s]+)', row, flags=re.M)
        items = []
        for name, props in zip(elements[1::2], elements[2::2]):
            group = groups[name.split(b"/")[1]]
            if name.startswith(b"/obj/machinery/"):
                group = "device"
            elif name.startswith(b"/obj/structure/"):
                group = "frame"
            n = len(re.findall(rb'^\s*\w+\s*=', props, re.M))
            types[group][name] = types[group].get(name, 0) + 1
            items.append((group, n))
        if key in cells or sum(g == "tile" for g, _ in items) != 1 or sum(g == "zone" for g, _ in items) != 1:
            raise ValueError("duplicate key or invalid base layers")
        cells[key] = items
    # Keep no spatial adjacency, even within a column. Each layer is rebuilt
    # from a histogram. Shuffle type multiplicities separately within classes.
    histograms = [Counter() for _ in range(levels)]
    columns = set()
    for x, z, body in re.findall(rb'^\((\d+),1,(\d+)\)\s*=\s*\{"\n(.*?)\n"\}',
                                b"(1,1,1)" + grid, re.S | re.M):
        col = (int(x), int(z))
        if not (1 <= col[0] <= side and 1 <= col[1] <= levels and col not in columns):
            raise ValueError("unexpected column")
        columns.add(col)
        values = body.splitlines()
        if len(values) != side or not set(values).issubset(cells):
            raise ValueError("invalid station column")
        histograms[col[1] - 1].update(values)
    if len(columns) != side * levels or set().union(*histograms) != cells.keys():
        raise ValueError("incomplete layer coverage")
    rng = random.Random(7)
    palette, code, dmm = {}, [], []
    active, active_paths = set(), set()
    for group, counts in sorted(types.items()):
        base = f"{roots[group]}/{group}"
        code.append(base)
        if group != "zone":
            code.append("    mouse_opacity = 2")
        for v in range(max(n for row in cells.values() for g, n in row if g == group)):
            code.append(f"    var/field{v} = 0")
        paths = [f"{base}/k{i}" for i in range(len(counts))]
        code.extend(paths)
        palette[group] = [p for p, n in zip(paths, sorted(counts.values())) for _ in range(n)]
        rng.shuffle(palette[group])
    order = list(cells)
    rng.shuffle(order)
    labels = {}
    for i, key in enumerate(order):
        label = f"{i:04x}"
        labels[key] = label
        atoms = []
        for group, n in cells[key]:
            path = palette[group].pop()
            if group == "tile" and (mode == "all" or (mode == "mixed" and len(cells[key]) > 2)):
                active.add(key)
                path = path.replace("/turf/tile/", "/turf/tile/custom/")
                active_paths.add(path)
            if n:
                path += "{" + "; ".join(f"field{j} = {rng.randrange(1, 32)}" for j in range(n)) + "}"
            atoms.append(path)
        dmm.append('"' + label + '" = (' + ",".join(atoms) + ")")
    if active_paths:
        code.extend(["var/custom_tiles = 0", "/turf/tile/custom/New()", "    ..()",
                     "    custom_tiles++", *sorted(active_paths)])
    layers = []
    for z, hist in enumerate(histograms, 1):
        totals = Counter()
        values = []
        for key in order:
            count = hist[key]
            values.extend([labels[key]] * count)
            for group, n in cells[key]:
                totals[group] += count
                totals["overrides"] += n * count
        rng.shuffle(values)
        for x in range(side):
            dmm.append(f'({x+1},1,{z}) = {{"')
            dmm.extend(values[x * side:(x + 1) * side])
            dmm.append('"}')
        layers.append(dict(totals, keys=len(hist), most_frequent=max(hist.values())))
    text = "\n".join(dmm) + "\n"
    custom = sum(hist[k] for k in active for hist in histograms)
    profile = dict(side=side, levels=levels, layers=layers, keys=len(cells), custom_turfs=custom,
                   types={g: len(t) for g, t in types.items()}, devices=sum(h["device"] for h in layers),
                   synthetic_sha256=hashlib.sha256(text.encode()).hexdigest())
    return dict(profile=profile, code="\n".join(code), map=text)


def make_world(path, size, timers, fps, burst, draw, same_spawn, station=None, layout=None, clients=0):
    action = f"""
    if(!work)
        for(var/i = 0, i < {burst}, i++)
            work++
    if(work != {burst})
        return""" if burst else ""
    declaration = "var/work = 0\n" if burst else ""
    # A fully mouse-opaque tile is always serialized, even without a DMI.
    # The default case deliberately covers objects with empty visual output.
    visual = "\n    mouse_opacity = 2" if draw else ""
    position = "0" if same_spawn else "arrivals++"
    z, types, check = "1", f"/area/hall\n/turf/floor{visual}\n/obj/fixture{visual}\n    var/v = 0", ""
    verify = ""
    if station:
        size = station["profile"]["side"]
        z = "1 + n % world.maxz"
        expected = station["profile"]["devices"]
        if station["profile"]["custom_turfs"]:
            verify = '\n    world.log << "ROUND_CUSTOM [custom_tiles]"'
        types = station["code"] + f"""
var/assembled = 0
var/online = 0
/obj/device/New()
    ..()
    assembled++
    spawn(1 + (assembled % 8))
        online++
        if(online == {expected})
            world.log << "ROUND_ONLINE [online]"
"""
        check = f"""
    while(online < {expected})
        sleep(1)"""
    spawn = f"5 + (n * 10) % (world.maxx - 10), 5 + (round(n / 8) * 10) % (world.maxy - 10), {z}"
    cleanup = ""
    if layout:
        # Revisit the identical set of positions on each wave. Keep the same
        # center for the 8x8 group and vary only the separation between eyes.
        stride = {"apart": 18, "overlap": 4, "same": 0}[layout]
        start = 128 - 7 * stride // 2
        position = f"(arrivals++) % {clients}"
        spawn = f"{start} + (n % 8) * {stride}, {start} + (round(n / 8) % 8) * {stride}, 1 + round(n / 64)"
        cleanup = "\n/mob/Logout()\n    del(src)"
    (path / "world.dme").write_text(f'''
/world
    name = "Round fixture"
    fps = {fps}
    view = {7 if station else 4}
{types}
var/late = 0
var/arrivals = 0
{declaration}/world/New()
    ..()
    for(var/i = 1, i <= {timers}, i++)
        spawn(36000)
            late++
    world.log << "ROUND_FIXTURE [maxx]x[maxy] deferred={timers}"{verify}
/mob/Login()
    ..()
    var/n = {position}
    loc = locate({spawn}){cleanup}
/mob/verb/confirm(){check}{action}
    src << "ROUND_ACK [late]"
#include "map.dmm"
''', encoding="utf-8")
    row = "a" * size
    (path / "map.dmm").write_text(
        station["map"] if station else '"a" = (/obj/fixture{v = 7},/turf/floor,/area/hall)\n(1,1,1) = {"\n'
        + (row + "\n") * size + '"}\n', encoding="utf-8")


def resource_samples(output):
    # Linux emits these only for budget misses. Missing samples on older
    # binaries are unknown, not zero CPU use. Match the actual server tick.
    rows = re.findall(
        r"\[tick-resource\] tick=(\d+) user_us=(\d+) system_us=(\d+) voluntary=(\d+) "
        r"involuntary=(\d+) minor_faults=(\d+) major_faults=(\d+)", output)
    return {tick: dict(thread_cpu_ms=(user + system) / 1000, voluntary=voluntary,
                       involuntary=involuntary, minor_faults=minor, major_faults=major)
            for tick, user, system, voluntary, involuntary, minor, major in (map(int, row) for row in rows)}


def sample(args, path, binary, cache, station):
    if cache == "fallback":
        # Only this run's disposable compiler image is damaged.
        image, = (path / "data/dmrun-cache").glob("*.dmrunc")
        if image.is_symlink() or not image.resolve().is_relative_to(path.resolve()):
            raise RuntimeError("unexpected cache location")
        image.write_bytes(b"truncated")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    env = {k: v for k, v in os.environ.items() if not k.startswith("DMRUN_")}
    env.update(DMRUN_TRACE_PHASES="1", DMRUN_TRACE_TICKS="1", DMRUN_RANDOM_SEED="7",
               DMRUN_BIND="127.0.0.1", HOME=str(path))
    if args.view_threads:
        env["DMRUN_VIEW_THREADS"] = str(args.view_threads)
    clients = []
    log = path / "server.log"
    with log.open("w") as output:
        start = now()
        proc = subprocess.Popen([binary, "run", "world.dme", "--http", str(port), "--fast-init"],
                                cwd=path, env=env, stdout=output, stderr=subprocess.STDOUT)
        def elapsed():
            return round((now() - start) * 1000, 3)

        def join(i):
            flags = "&appearances=cache&order=runs&layers=cache&edge=guard&sight=shade&sight_turf=1&poses=1" if args.compact else ""
            ws = WebSocket("127.0.0.1", port, f"/?key=RoundX{i}&view=delta&locale=en{flags}")
            clients.append(ws)
            first = None
            until = now() + 12
            while now() < until:
                frame = ws.recv_message(timeout=2)
                if frame is None:
                    continue
                op, data = frame
                if op == 8:
                    raise RuntimeError("client disconnected")
                if op != 1:
                    continue
                message = json.loads(data)
                if message.get("t") == "view" and first is None:
                    first = elapsed()
                    frame_bytes = len(data)
                    eye = (message.get("cx"), message.get("cy"))
                    ws.send_text('{"t":"cmd","verb":"confirm"}')
                elif first is not None and message.get("t") == "msg" and b"ROUND_ACK 0" in data:
                    return first, elapsed(), frame_bytes, eye
            raise RuntimeError(f"no command response, full view received={first is not None}")

        def metrics():
            with http.open(f"http://127.0.0.1:{port}/metrics", timeout=2) as response:
                return {k: float(v) for k, v in (line.split() for line in response.read().decode().splitlines()
                                                if line.startswith("dmrun_"))}

        def confirm(ws):
            sent = now()
            ws.send_text('{"t":"cmd","verb":"confirm"}')
            while now() - sent < 10:
                frame = ws.recv_message(timeout=2)
                if frame is None:
                    continue
                op, data = frame
                if op == 8:
                    raise RuntimeError("client disconnected during steady play")
                if op == 1 and b"ROUND_ACK 0" in data and json.loads(data).get("t") == "msg":
                    return round((now() - sent) * 1000, 3)
            raise RuntimeError("command timeout")

        try:
            while proc.poll() is None and now() - start < 60:
                try:
                    initial = metrics()
                    break
                except OSError:
                    time.sleep(.003)
            else:
                raise RuntimeError("fixture did not start")
            serving = elapsed()
            if args.after_fast_init:
                until = now() + 30
                while initial.get("dmrun_round_ms_to_normal", 0) <= 0:
                    if proc.poll() is not None or now() >= until:
                        raise RuntimeError("normal scheduling milestone missing")
                    time.sleep(.005)
                    initial = metrics()
            join_start = elapsed() if args.clients else None
            with ThreadPoolExecutor(max_workers=max(1, args.clients)) as pool:
                joined = list(pool.map(join, range(args.clients)))
                initial_views = first_view_metrics(joined, args.clients)
                waves = [(0, joined)] if joined else []
                rejoined = []
                for _ in range(args.reconnect_waves):
                    for ws in clients:
                        ws.close()
                    clients.clear()
                    until = now() + 8
                    while metrics()["dmrun_players_online"] != 0:
                        if now() >= until:
                            raise RuntimeError("initial batch did not leave")
                        time.sleep(.01)
                    restart = elapsed()
                    batch = list(pool.map(join, range(args.clients)))
                    waves.append((restart, batch))
                    rejoined.extend(round(t[1] - restart, 3) for t in batch)
                rtts = []
                limit = now() + args.seconds
                while now() < limit:
                    time.sleep(max(0, min(1, limit - now())))
                    rtts.extend(pool.map(confirm, clients))
            end = metrics()
            if end["dmrun_players_online"] != args.clients or end["dmrun_runtime_errors_total"]:
                raise RuntimeError("lost clients or observed runtime errors")
            if args.clients and end.get("dmrun_round_ms_to_first_view", 1) <= 0:
                raise RuntimeError("missing first view milestone")
        except Exception:
            print(log.read_text(errors="replace")[-3000:], file=sys.stderr)
            raise
        finally:
            for ws in clients:
                ws.close()
            if proc.poll() is None:
                proc.terminate()
            try:
                proc.wait(timeout=12)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
                raise
    output = log.read_text(errors="replace")
    if proc.returncode or f"ROUND_FIXTURE {args.size}x{args.size} deferred={args.timers}" not in output:
        raise RuntimeError("invalid fixture or unclean shutdown: " + output[-1500:])
    if ("[cache] hit" if cache in ("warm", "recovered") else "[cache] stored") not in output:
        raise RuntimeError("unexpected cache state")
    if cache == "fallback" and "[cache] miss: truncated image" not in output:
        raise RuntimeError("expected damaged cache rejection")
    if station:
        custom = station["profile"]["custom_turfs"]
        if ("ROUND_ONLINE 18322" not in output or "unknown types skipped" in output
                or "loaded: 255x255x4" not in output
                or (custom and not re.search(rf"ROUND_CUSTOM {custom}$", output, re.M))):
            raise RuntimeError("station setup incomplete")
    # Fast-init may finish in fewer host ticks when a player arrives. Compare
    # normal-play timing separately so those extra cheap ticks cannot dilute p95.
    done = re.search(r"\[boot\] fast-init complete .*?\((\d+) ticks, reason=(\w+)\)", output)
    if not done:
        raise RuntimeError("fast-init never completed during the measurement")
    burst = int(done[1])
    measured = slice(burst, int(end["dmrun_ticks_total"]))
    ticks = [tuple(map(int, row)) for row in re.findall(
        r"\[tick-trace\].*?tick=(\d+).*?work_us=(\d+)", output)]
    resources = resource_samples(output)
    work = [duration / 1000 for _, duration in ticks[measured]]
    fast = [duration / 1000 for _, duration in ticks[:burst]]
    phases = [tuple(map(int, row)) for row in re.findall(
        r"\[tick-phases\].*?input_us=(\d+) tick_us=(\d+) views_us=(\d+) periodic_us=(\d+) "
        r"oldest_input_ms=(\d+) input_events=(\d+)", output)][measured]
    if not work or len(phases) != len(work) or len(work) != measured.stop - burst:
        raise RuntimeError("missing tick samples")
    timers = [tuple(map(float, row)) for row in re.findall(
        r"\[tick-phases\].*?timers_pending=(\d+) timers_ready=(\d+) earliest_late_ds=([0-9.]+) spawns_skipped=(\d+)",
        output)][measured]
    if timers and len(timers) != len(work):
        raise RuntimeError("incomplete timer trace")
    # The fixture sets a fixed fps. Report budget misses *after* fast-init
    # independently, including on binaries without the per-phase counters.
    normal_overruns = sum(t > 1000 / args.fps for t in work)
    keys = ("input", "vm", "views", "periodic")
    worst = work.index(max(work))
    def describe(i):
        tick = ticks[burst + i][0]
        return dict(sample=i, tick=tick, work_ms=work[i], oldest_input_ms=phases[i][4], events=phases[i][5],
                    **resources.get(tick, {}),
                    **(dict(zip(("timers_pending", "timers_ready", "earliest_late_ds", "spawns_skipped"), timers[i]))
                       if timers else {}),
                    **{k + "_ms": v / 1000 for k, v in zip(keys, phases[i])})
    acks = [v[1] for v in joined]
    details = []
    if args.view_layout:
        online = [int(n) for n in re.findall(r"\[tick-phases\] tick=\d+ clients=(\d+)", output)][measured]
        starts = [i for i, n in enumerate(online) if n and (not i or not online[i - 1])]
        if len(starts) != len(waves):
            raise RuntimeError("unexpected number of connection waves")
        for (offset, participants), begin in zip(waves, starts):
            # Exclude idle ticks and do not count later keep-alives as login.
            stop = begin
            while stop < len(online) and online[stop] and stop < begin + 4:
                stop += 1
            eyes = {t[3] for t in participants}
            if None in {axis for eye in eyes for axis in eye} or len(eyes) != (
                    1 if args.view_layout == "same" else min(64, args.clients)):
                raise RuntimeError("wrong initial camera positions")
            latencies = [round(t[1] - offset, 3) for t in participants]
            details.append(dict(eyes=len(eyes), bytes=sum(t[2] for t in participants),
                                first_ms=min(latencies), p95_ms=p95(latencies), last_ms=max(latencies),
                                views_ms=sum(p[2] for p in phases[begin:stop]) / 1000,
                                worst=describe(max(range(begin, stop), key=work.__getitem__))))
    return dict(cache=cache, serving_ms=serving, join_start_ms=join_start,
                **initial_views, ack_p95_ms=p95(acks),
                first_ack_ms=min(acks, default=None), last_ack_ms=max(acks, default=None),
                rejoin_first_ms=min(rejoined, default=None), rejoin_p95_ms=p95(rejoined),
                rejoin_last_ms=max(rejoined, default=None),
                parse_ms=end.get("dmrun_round_ms_to_parsed"), boot_ms=end.get("dmrun_round_ms_to_world_boot"),
                normal_ms=end.get("dmrun_round_ms_to_normal"),
                ack_count=len(joined), followup_count=len(rtts), followup_p95_ms=p95(rtts),
                rss_bytes=end["dmrun_process_rss_bytes"],
                samples=int(end["dmrun_ticks_total"]), overruns=int(end["dmrun_tick_overruns_total"]),
                fast_ticks=burst, fast_exit=done[2], normal_ticks=len(work),
                fast_work_ms=round(sum(fast), 3), fast_max_ms=max(fast, default=None),
                normal_overruns=normal_overruns, normal_overrun_pct=100 * normal_overruns / len(work),
                max_timer_late_ds=max((t[2] for t in timers), default=None),
                max_spawns_skipped=max((t[3] for t in timers), default=None),
                worst=describe(worst), waves=details,
                worst_misses=[describe(i) for i in sorted(range(len(work)), key=work.__getitem__, reverse=True)[:8]
                              if work[i] > 1000 / args.fps],
                work_p95_ms=p95(work), work_max_ms=max(work),
                **{k + "_p95_ms": p95(list(col)) / 1000 for k, col in
                   zip(keys, zip(*phases))},
                phases={k: v for k, v in end.items() if k.startswith("dmrun_round_")})


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("binaries", nargs="+", type=Path)
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--size", type=int, default=128)
    ap.add_argument("--clients", type=int, default=16)
    ap.add_argument("--station-root", type=Path, help="local Git checkout containing the pinned public NorthStar map")
    ap.add_argument("--turf-new", choices=("none", "mixed", "all"), default="none",
                    help="inherited DM New on no tiles, occupied tiles, or all station tiles")
    ap.add_argument("--cache-fallback", action="store_true", help="also test a truncated image and its warm replacement")
    ap.add_argument("--reconnect", action="store_true", help="disconnect and rejoin the entire batch after the first ACKs")
    ap.add_argument("--after-fast-init", action="store_true",
                    help="wait for normal scheduling before synthetic clients connect, keeping the process start clock")
    ap.add_argument("--reconnect-waves", type=int, default=0, help="repeat complete disconnect / reconnect cycles")
    ap.add_argument("--view-layout", choices=("apart", "overlap", "same"), help="probe fixed 15x15 station windows")
    ap.add_argument("--view-threads", type=int, choices=(1, 2, 4, 8), help="override view worker count")
    ap.add_argument("--compact", action="store_true", help="request cached appearance and order features on text delta")
    ap.add_argument("--timers", type=int, default=30000)
    ap.add_argument("--fps", type=int, default=20)
    ap.add_argument("--burst", type=int, default=0, help="one DM work burst on the first command")
    ap.add_argument("--draw", action="store_true", help="force full wire rows for turfs and fixtures")
    ap.add_argument("--same-spawn", action="store_true", help="place all clients on the same tile")
    ap.add_argument("--max-overrun-pct", type=float, help="fail on any run exceeding this post-init rate")
    ap.add_argument("--max-ack-ms", type=float, help="fail on any run exceeding this command p95")
    ap.add_argument("--max-last-ms", type=float, help="deadline for the slowest initial ACK")
    ap.add_argument("--max-rejoin-ms", type=float, help="deadline for the slowest reconnect ACK")
    ap.add_argument("--max-work-ms", type=float, help="limit the worst post-init frame")
    ap.add_argument("--max-serving-ms", type=float, help="deadline for a responding HTTP service, including empty worlds")
    ap.add_argument("--seconds", type=float, default=2)
    ap.add_argument("--cold-only", action="store_true", help="skip the warm restart during long runs")
    args = ap.parse_args()
    if any(name != "lo" for _, name in socket.if_nameindex()):
        ap.error("run in an isolated network namespace with only loopback")
    if args.cold_only and args.cache_fallback:
        ap.error("--cache-fallback requires warm restarts")
    if args.turf_new != "none" and not args.station_root:
        ap.error("--turf-new requires --station-root")
    if args.after_fast_init and not args.clients:
        ap.error("--after-fast-init requires clients")
    if args.view_layout and (not args.station_root or args.same_spawn or not 1 <= args.clients <= 64):
        ap.error("--view-layout requires a station, 1 to 64 clients and no --same-spawn")
    if not 0 <= args.reconnect_waves <= 8:
        ap.error("--reconnect-waves must be in [0, 8]")
    args.reconnect_waves = args.reconnect_waves or int(args.reconnect)
    if args.max_rejoin_ms is not None and not args.reconnect_waves:
        ap.error("--max-rejoin-ms requires --reconnect")
    if not 0 <= args.burst <= 500000 or (not args.clients and (args.burst or args.reconnect_waves or
            args.max_ack_ms is not None or args.max_last_ms is not None)):
        ap.error("burst and command threshold require clients, burst must be in [0, 500000]")
    limits = dict(normal_overrun_pct=args.max_overrun_pct, ack_p95_ms=args.max_ack_ms, last_ack_ms=args.max_last_ms,
                  rejoin_last_ms=args.max_rejoin_ms, work_max_ms=args.max_work_ms, serving_ms=args.max_serving_ms)
    if ((args.max_overrun_pct is not None and not 0 <= args.max_overrun_pct <= 100)
            or any(v is not None and not 0 <= v < math.inf for v in limits.values())):
        ap.error("invalid threshold")
    if not (1 <= args.runs <= 100 and 16 <= args.size <= 512 and 0 <= args.clients <= 256
            and 0 <= args.timers <= 500000 and 1 <= args.fps <= 100 and .2 <= args.seconds <= 1800):
        ap.error("fixture arguments outside allowed range")
    station = station_fixture(args.station_root, args.turf_new) if args.station_root else None
    if station:
        args.size, args.draw = station["profile"]["side"], True
    print(json.dumps({"fixture": {**vars(args), "station_root": station and station["profile"]}}, default=str), flush=True)
    rows = []
    caches = ("cold",) if args.cold_only else ("cold", "warm")
    if args.cache_fallback:
        caches += ("fallback", "recovered")
    for i in range(args.runs):
        for binary in (args.binaries if i % 2 == 0 else args.binaries[::-1]):
            with tempfile.TemporaryDirectory() as temp:
                path = Path(temp)
                make_world(path, args.size, args.timers, args.fps, args.burst, args.draw, args.same_spawn,
                           station, args.view_layout, args.clients)
                for cache in caches:
                    row = dict(run=i, binary=str(binary), **sample(args, path, binary.resolve(), cache, station))
                    rows.append(row)
                    print(json.dumps(row), flush=True)
    for binary in args.binaries:
        for cache in caches:
            group = [r for r in rows if r["binary"] == str(binary) and r["cache"] == cache]
            totals = sum(r["samples"] for r in group)
            overruns = sum(r["overruns"] for r in group)
            normal = sum(r["normal_ticks"] for r in group)
            misses = sum(r["normal_overruns"] for r in group)
            medians = {k: statistics.median(r[k] for r in group) for k in group[0]
                       if k.endswith(("_ms", "_bytes")) and all(r[k] is not None for r in group)}
            print(json.dumps(dict(binary=str(binary), cache=cache, medians=medians, samples=totals,
                                  normal_ticks=normal, normal_overruns=misses, normal_overrun_pct=100 * misses / normal,
                                  overruns=overruns, overrun_pct=100 * overruns / totals)))
    violations = [dict(binary=r["binary"], run=r["run"], cache=r["cache"], metric=key, actual=r[key], limit=limit)
                  for r in rows for key, limit in limits.items()
                  if limit is not None and r[key] > limit]
    if violations:
        print(json.dumps({"threshold_failures": violations}))
        sys.exit(3)


if __name__ == "__main__":
    main()
