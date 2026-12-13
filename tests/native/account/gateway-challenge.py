"""Check a local gateway's terminal response to a required Hub certificate.

The upstream uses the synthetic bootstrap from the wire fixture. No registered
account, external service or graphics client is involved.
"""
import argparse
import importlib.util
import json
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile

NATIVE = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("fixture_peer", NATIVE / "dynamic-icon/wire/replay.py")
peer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(peer)

CLIENT = """
const port = process.argv[1];
const output = {denials: [], entered: false};
for (let i = 0; i < 100; i++) {
    try { await fetch('http://127.0.0.1:' + port + '/status'); break; }
    catch { await new Promise(resolve => setTimeout(resolve, 30)); }
}
const ws = new WebSocket('ws://127.0.0.1:' + port + '/?key=Fixture');
ws.onmessage = ({data}) => {
    const msg = JSON.parse(data);
    if (msg.t === 'denied') output.denials.push(msg.reason);
    if (msg.t === 'bridge_entered') output.entered = true;
};
ws.onclose = () => { console.log(JSON.stringify(output)); process.exit(0); };
setTimeout(() => process.exit(2), 5000);
"""


def check(binary):
    with tempfile.TemporaryDirectory() as tmp, socket.create_server(("127.0.0.1", 0)) as upstream:
        with socket.socket() as free:
            free.bind(("127.0.0.1", 0))
            port = str(free.getsockname()[1])
        marker = secrets.token_bytes(32)
        file = Path(tmp) / "local-marker"
        file.write_bytes(marker)
        gateway = subprocess.Popen([binary, "bridge", f"byond://127.0.0.1:{upstream.getsockname()[1]}",
                                    "--auth", file, "--bind", "127.0.0.1", "--http", port, "--ws", port],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            client = subprocess.Popen(["node", "--input-type=module", "-e", CLIENT, port], stdout=subprocess.PIPE)
            try:
                upstream.settimeout(8)
                sock, _ = upstream.accept()
                with sock:
                    sock.settimeout(3)
                    game = peer.Game(sock, marker)
                    game.send(28, b"\x00")
                    try:
                        game.expect(0, b"")
                        quit_received = True
                    except (TimeoutError, EOFError):
                        quit_received = False
                    data, _ = client.communicate(timeout=8)
                    result = json.loads(data) if data else {}
                    result["native_quit"] = quit_received
                    print(json.dumps(result))
                    return result == {"entered": False, "denials": ["hub_certificate_required"], "native_quit": True}
            finally:
                if client.poll() is None:
                    client.kill()
                client.wait()
        finally:
            gateway.terminate()
            gateway.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    raise SystemExit(not check(parser.parse_args().binary.resolve()))
