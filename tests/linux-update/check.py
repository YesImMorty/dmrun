"""Run through check.sh. All programs and installers below are synthetic."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
import time


WORK = Path(os.environ["TMPDIR"])
FULL = "dmrun-client-linux-x86_64-installer.run"
PATCH = "dmrun-client-linux-x86_64-1.0.0-to-1.1.0.dmrpatch"
OLD, NEW = "1.0.0", "1.1.0"
if not __debug__ or Path.home() != WORK / "home" or not (WORK / "driver").is_file():
    raise SystemExit("Use bash tests/linux-update/check.sh in a disposable namespace")


def run(*args, env=None, failure=False, stdin=None):
    result = subprocess.run(args, env=env, input=stdin, text=True, timeout=30,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    assert (result.returncode != 0) == failure, (args, result.stdout)
    return result.stdout


def package(version):
    src = WORK / version
    exe = src / "bin/dmrun-client"
    exe.parent.mkdir(parents=True)
    exe.write_text(f'''#!/usr/bin/env bash
echo "dmrun-client {version}"
if [ "$#" = 0 ]; then
    echo "{version}" > "$HOME/opening"
    mv "$HOME/opening" "$HOME/reopened"
fi
''')
    exe.chmod(0o755)
    pkg = WORK / f"{version}.run"
    run("bash", "tools/installers/linux/build-run.sh", "--source", src, "--out", pkg, "--version", version)
    run(pkg, "--verify")
    return exe, pkg


def digest(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


class Mirror(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.server.requests.append(self.path)
        payload = self.server.files.get(self.path)
        if payload is None:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def exercise(case, expected, *, delta=True, bad_patch=False, bad_full=False, version=NEW):
    home = WORK / f"home {case}"
    prefix = home / "DMRun Client"
    env = dict(os.environ, HOME=str(home), DMRUN_CLIENT_HOME=str(prefix), TMPDIR=str(home / "tmp"))
    (home / "tmp").mkdir(parents=True)
    flags = ["--yes", "--cli", "--prefix", prefix]
    run(old_pkg, *flags, env=env)
    exe = prefix / "bin/dmrun-client"
    saved = prefix / "user-note"
    saved.write_text("keep")
    if case == "integration":
        # A regular file in place of the XDG destination breaks desktop registration.
        blocked = home / "blocked"
        blocked.write_text("data")
        output = run(new_pkg, *flags, env=dict(env, XDG_DATA_HOME=str(blocked)), failure=True)
        assert "integration failed; previous installation restored" in output, output
    else:
        server.requests = []
        server.files = {"/releases/" + FULL: b"damaged" if bad_full else new_pkg.read_bytes()}
        artifact = dict(filename=FULL, platform="linux", arch="x86_64", format="run",
                        sha256=digest(new_pkg), size_bytes=new_pkg.stat().st_size, url=base + "/releases/" + FULL)
        manifest = dict(version=version, artifacts=[artifact])
        if delta:
            candidate = broken if case == "spawn" else new
            patch = home / PATCH
            run(WORK / "dmrun-delta", "create", old, candidate, patch)
            entry = dict(filename=PATCH, from_version=OLD, from_sha256=digest(old),
                         to_sha256=digest(candidate), patch_sha256=digest(patch),
                         size_bytes=patch.stat().st_size, format="dmrpatch-v1", url=base + "/releases/" + PATCH)
            manifest["platforms"] = {"linux-x86_64": {"deltas": [entry]}}
            server.files["/releases/" + PATCH] = b"damaged" if bad_patch else patch.read_bytes()
        signed = json.loads(run("node", "--no-warnings", "--experimental-strip-types",
                                "tests/linux-update/sign.mjs", stdin=json.dumps(manifest)))
        env["DMRUN_UPDATER_PUBKEY_HEX"] = signed["pub"]
        if case == "signature":
            signed["manifest"]["version"] = "1.1.1"
        server.files["/api/v1/releases"] = json.dumps(signed["manifest"]).encode()
        output = run(WORK / "driver", base + "/api/v1/releases", env=env,
                     failure=expected not in ("FULL", "DELTA", "UP_TO_DATE"))
        assert expected in output, output
        if case in ("signature", "downgrade"):
            assert server.requests == ["/api/v1/releases"], server.requests
        if case == "delta":
            assert "/releases/" + FULL not in server.requests
        if bad_patch:
            assert "/releases/" + PATCH in server.requests and "/releases/" + FULL in server.requests
    if expected in ("FULL", "DELTA"):
        deadline = time.monotonic() + 15
        marker = home / "reopened"
        while not marker.exists() and time.monotonic() < deadline:
            time.sleep(.05)
        assert marker.read_text().strip() == NEW and digest(exe) == digest(new)
        if expected == "FULL":
            copies = list(prefix.parent.glob(".dmrun-client-previous.*/user-note"))
            assert len(copies) == 1 and copies[0].read_text() == "keep"
    else:
        assert saved.read_text() == "keep" and digest(exe) == digest(old)
        assert OLD in run(prefix / "dmrun-client-launcher.sh", "--version", env=env)
    print("PASS", case)


old, old_pkg = package(OLD)
new, new_pkg = package(NEW)
broken = WORK / "unlaunchable"
broken.write_bytes(b"#!/dmrun-test-missing-interpreter\n")
with ThreadingHTTPServer(("127.0.0.1", 0), Mirror) as server:
    base = f"http://127.0.0.1:{server.server_port}"
    worker = Thread(target=server.serve_forever, daemon=True)
    worker.start()
    try:
        exercise("full", "FULL", delta=False)
        exercise("delta", "DELTA")
        exercise("fallback", "FULL", bad_patch=True)
        exercise("damaged", "SHA-256", bad_patch=True, bad_full=True)
        exercise("signature", "invalid release manifest signature")
        exercise("downgrade", "UP_TO_DATE", version="0.9.0")
        exercise("spawn", "Failed launching")
        exercise("integration", "rollback")
    finally:
        server.shutdown()
        worker.join()
