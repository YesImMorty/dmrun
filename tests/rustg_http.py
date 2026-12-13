"""Exercise the rust_g HTTP entry points through an actual DM world."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import os
import shutil
import subprocess
import tempfile
import threading

ROOT = Path(__file__).resolve().parents[1]
received = threading.Event()
EXPECTED = ["blocking 201 echo body", "async 201 1 NO SUCH JOB", "bad headers 1", "fire ok"]


class Echo(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        data = self.rfile.read(int(self.headers["Content-Length"]))
        self.send_response(201)
        self.send_header("Example", self.headers["Example"])
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        (folder / "delivered").touch()
        received.set()


WORLD = '''
#define EXT(name) call_ext("./librust_g.so", name)
/world/New()
    var/url = file2text("url.txt")
    var/headers = json_encode(list("Example" = "echo"))
    var/data = EXT("http_request_blocking")("post", url, "body", headers, "")
    var/list/reply = json_decode(data)
    world.log << "blocking [reply["status_code"]] [reply["headers"]["example"]] [reply["body"]]"
    var/options = json_encode(list("body_filename" = "request.bin", "output_filename" = "reply.bin", "timeout_seconds" = 5))
    var/id = EXT("http_request_async")("post", url, "", headers, options)
    for(var/i in 1 to 50)
        data = EXT("http_check_request")(id)
        if(data != "NO RESULTS YET")
            break
        sleep(1)
    reply = json_decode(data)
    world.log << "async [reply["status_code"]] [isnull(reply["body"])] [EXT("http_check_request")(id)]"
    var/bad = EXT("http_request_async")("get", url, "", "not json", "")
    world.log << "bad headers [isnull(text2num(bad)) && length(bad) > 0]"
    world.log << "fire [EXT("http_request_fire_and_forget")("get", url, "", "", "")]"
    for(var/i in 1 to 30)
        if(fexists("delivered"))
            break
        sleep(1)
    shutdown()
'''

with ThreadingHTTPServer(("127.0.0.1", 0), Echo) as server, tempfile.TemporaryDirectory() as scratch:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    folder = Path(scratch)
    (folder / "http.dme").write_text(WORLD)
    (folder / "url.txt").write_text(f"http://127.0.0.1:{server.server_port}/")
    payload = bytes(range(256))
    (folder / "request.bin").write_bytes(payload)
    binary = Path(os.environ.get("DMRUN_BIN", ROOT / "server/target/release/dmrun")).resolve()
    env = os.environ.copy()
    library = os.environ.get("RUSTG_HTTP_LIBRARY")
    external = env.get("DMRUN_RUSTG_EXTERNAL") == "1"
    if external:
        assert library, "Set RUSTG_HTTP_LIBRARY to a 32-bit rust_g library"
        env["DMRUN_EXTENSION_DIR"] = str(folder)
    if library:
        shutil.copyfile(Path(library).resolve(strict=True), folder / "librust_g.so")

    result = subprocess.run([binary, "run", "http.dme", "--headless", "--ticks", "80"],
                            cwd=folder, env=env, capture_output=True, text=True, timeout=20, check=True)
    lines = [line.removeprefix("[world.log] ") for line in result.stdout.splitlines() if line.startswith("[world.log] ")]
    assert lines == EXPECTED, (result.stdout, result.stderr)
    assert (folder / "reply.bin").read_bytes() == payload
    assert received.wait(3)

    if library:
        (folder / "delivered").unlink()
        (folder / "reply.bin").unlink()
        received.clear()
        subprocess.run([os.environ["DM"], "http.dme"], cwd=folder, check=True, timeout=30)
        subprocess.run([os.environ["DD"], "http.dmb", "-trusted", "-close", "-once", "-logself"],
                       cwd=folder, check=True, timeout=30)
        lines = (folder / "http.log").read_text().splitlines()
        lines = lines[next(i for i, line in enumerate(lines) if line.startswith("Welcome BYOND!")) + 1:]
        assert lines == EXPECTED, lines
        assert (folder / "reply.bin").read_bytes() == payload
        assert received.wait(3)
    server.shutdown()
print("PASS rust_g HTTP requests" + (" (DreamDaemon differential)" if library else ""))
