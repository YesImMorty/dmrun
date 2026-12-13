#!/usr/bin/env python3
"""Atomically publish a compatible DMRun browser bundle."""
import argparse
import fcntl
import hashlib
import json
from pathlib import Path
import subprocess
import urllib.parse
import urllib.request


def digest(data):
    return hashlib.sha256(data).hexdigest()


def fetch(base, route):
    request = urllib.request.Request(base + route, headers={"Cache-Control": "no-cache"})
    with urllib.request.urlopen(request, timeout=8) as response:
        return response.read()


def external_files(root):
    return {
        path.relative_to(root): digest(path.read_bytes())
        for directory in ("tracker", "node_modules/chiptune3")
        for path in (root / directory).rglob("*") if path.is_file()
    }


def bundle(root):
    return {
        path.relative_to(root): digest(path.read_bytes())
        for path in [root / "index.html", *(root / "dist").rglob("*")] if path.is_file()
    }


def publish(args):
    active, staged = args.active.resolve(), args.staged.resolve()
    if not active.is_dir() or not staged.is_dir() or active == staged:
        raise ValueError("Active and staged must be distinct complete directories")
    if active.stat().st_dev != staged.stat().st_dev:
        raise ValueError("Active and staged must share a filesystem")

    base = args.url.rstrip("/")
    entry = Path("dist/entry.js")
    page = Path("index.html")
    old, new = bundle(active), bundle(staged)
    if old.get(entry) != args.expected_old_entry or new.get(entry) != args.expected_new_entry:
        raise ValueError("Active or staged entry SHA-256 differs from the expected release")
    if page not in new or not old.keys() <= new.keys() or external_files(active) != external_files(staged):
        raise ValueError("Static release removes a previous route or changes a lazy external module")
    if urllib.parse.urlsplit(base).hostname not in ("127.0.0.1", "::1", "localhost"):
        raise ValueError("Use the direct loopback DMRun HTTP origin")
    before = json.loads(fetch(base, "/status"))
    if not before.get("hot_reload", {}).get("client_watch_silent"):
        raise RuntimeError("The running DMRun may broadcast reloads on file changes")
    if digest(fetch(base, "/dist/entry.js")) != old[entry]:
        raise RuntimeError("Loopback does not serve the expected current entry")

    def exchange():
        subprocess.run(["mv", "-T", "--exchange", "--no-copy", str(active), str(staged)], check=True)

    exchange()
    try:
        for path, expected in sorted(new.items()):
            route = "/" if path == page else "/" + urllib.parse.quote(path.as_posix())
            if digest(fetch(base, route)) != expected:
                raise RuntimeError(f"HTTP contents differ from staged release: {route}")
        after = json.loads(fetch(base, "/status"))
        if after.get("boot") != before.get("boot"):
            raise RuntimeError("DMRun boot changed during publish")
    except BaseException:
        exchange()
        raise

    return {"old": old[entry], "new": new[entry], "verified": len(new),
            "rollback_directory": str(staged), "before": before, "after": after}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("active", type=Path)
    parser.add_argument("staged", type=Path)
    parser.add_argument("--url", required=True, help="Direct loopback DMRun HTTP origin")
    parser.add_argument("--expected-old-entry", required=True)
    parser.add_argument("--expected-new-entry", required=True)
    args = parser.parse_args()
    with (args.active.parent / ".dmrun-web-publish.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        print(json.dumps(publish(args), ensure_ascii=False))


if __name__ == "__main__":
    main()
