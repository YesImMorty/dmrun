"""Headless stock/dmrun comparison. Set DM, DD and DMRUN_BIN to select executables."""
from contextlib import ExitStack
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import tempfile


HERE = Path(__file__).resolve().parent
DMRUN = Path(os.environ.get("DMRUN_BIN", HERE.parents[1] / "server/target/release/dmrun")).resolve()
ROW = re.compile(r"ENDPOINT (New|tick) port=(\d+) address=(\S*) internet_null=([01]) url_null=([01]) join=(\S+)")


def run(args, folder, *, timeout=20):
    process = subprocess.run(args, cwd=folder, env={**os.environ, "HOME": str(folder)},
                             text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=timeout)
    if process.returncode:
        raise RuntimeError(process.stdout)
    return process.stdout


def rows(log, port):
    result = []
    for line in log.splitlines():
        match = ROW.fullmatch(line.removeprefix("[world.log] "))
        if match:
            phase, number, address, internet_null, url_null, link = match.groups()
            assert int(number) == port and link == f"byond://{address}:{port}", line
            result.append((phase, address, internet_null, url_null))
    assert [row[0] for row in result] == ["New", "tick"], log
    return result


def main():
    pinned = next(Path("/nix/store").glob("*-byond-516.1689/bin"), None)
    compiler = os.environ.get("DM") or (pinned / "DreamMaker" if pinned else "DreamMaker")
    daemon = os.environ.get("DD") or (pinned / "DreamDaemon" if pinned else "DreamDaemon")
    # Reserve distinct unused ports together, then let each process bind its own.
    with ExitStack() as stack:
        ports = []
        for _ in range(3):
            sock = stack.enter_context(socket.socket())
            sock.bind(("0.0.0.0", 0))
            ports.append(sock.getsockname()[1])
    game, http, topic = ports
    with tempfile.TemporaryDirectory(prefix="dmrun-world-endpoint-") as tmp:
        folder = Path(tmp)
        shutil.copy(HERE / "world-endpoint.dme", folder / "room.dme")
        run([compiler, "room.dme"], folder)
        # An offline 516.1689 daemon can emit both rows and still take
        # 21 seconds to exit. Keep the shorter limit for the engine.
        stock = rows(run([daemon, "room.dmb", str(game),
                          "-invisible", "-safe", "-once"], folder, timeout=40), game)
        print(f"stock game={game}: {stock}")
        for mode, native, flags, expected in (
            ("split", game, ["--byond-topic", str(topic)], game),
            ("shared", game, ["--byond-topic", str(game)], game),
            ("browser", None, [], http),
            ("native-zero", 0, ["--byond-topic", str(topic)], http),
            ("headless", game, ["--headless", "--fast"], 0),
        ):
            args = [DMRUN, "run", "room.dme", "--http", str(http), *flags]
            if native is not None:
                args += ["--byond-native", str(native)]
            log = run(args, folder)
            actual = rows(log, expected)
            native_active = mode in ("split", "shared")
            assert ("BYOND native sessions on port" in log) == native_active, log
            for actual_row, stock_row in zip(actual, stock):
                assert actual_row[1] == (stock_row[1] if native_active else ""), actual_row
                assert actual_row[2:] == ("1", "1"), actual_row
            print(f"PASS {mode} port={expected}: {actual}")


if __name__ == "__main__":
    main()
