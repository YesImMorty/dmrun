#!/usr/bin/env python3
"""Exercise real DMRun role releases in one disposable Linux network namespace."""
import argparse
import ctypes
import importlib.util
import json
import os
from pathlib import Path
import runpy
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from unittest.mock import patch

REPO = Path(__file__).resolve().parents[1]
SCRIPT = REPO / "ops/dmrun-stage-bin.sh"
spec = importlib.util.spec_from_file_location("role_release", REPO / "ops/role-release.py")
ops = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ops)
WS = runpy.run_path(str(REPO / "tools/endurance-test.py"))["MiniWebSocket"]


def check(test, reason):
    if not test:
        raise AssertionError(reason)


def cli(*args, fail=None):
    with subprocess.Popen([SCRIPT, *args], stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                          text=True, start_new_session=True) as proc:
        try:
            stdout, stderr = proc.communicate(timeout=65)
        except subprocess.TimeoutExpired:
            # A broken negative run test could have started a full service.
            # Terminate its isolated fixture session, not only the launcher.
            os.killpg(proc.pid, signal.SIGKILL)
            raise
        if fail:
            check(proc.returncode and fail in stderr, f"expected {fail}: {stderr}")
            return None
        check(not proc.returncode, stderr)
        return json.loads(stdout)


def test(root, binary):
    def command(*args, role="game", instance="test", **kwargs):
        return cli("--root", root, "--role", role, "--instance", instance, *args, **kwargs)

    def stage(tag, role="game", *, exe=binary, instance="test", fail=None, smoke=None):
        return command("stage", "--tag", tag, "--version", "1.2.3", "--commit", "a" * 40,
                       "--binary", exe, "--assets", tmp / role, "--settings", tmp / (role + ".json"),
                       *(["--smoke-world", smoke] if smoke else []),
                       role=role, instance=instance, fail=fail)

    tmp = root.parent
    work = tmp / "workspace"
    work.mkdir()
    (work / "world.dme").write_text('/world\n    fps = 20\n/mob/verb/confirm()\n    src << "ROLE_OK"\n')
    port, _ = ops.unique_ports()
    for role in ("game", "hub", "verify"):
        (tmp / role).mkdir()
        (tmp / role / "index.html").write_text("Page for " + role)
        (tmp / (role + ".json")).write_text(json.dumps({"http": port} if role == "game" else {}))
    shutil.copyfile(REPO / "hub/byond-auth/auth.dme", tmp / "verify/auth.dme")
    game = root / "roles/game/test"
    a, b = game / "releases/a", game / "releases/b"
    args = argparse.Namespace(root=root, role="game", instance="test", action="activate", tag="b",
                              work=work, timeout=5)
    cli(binary, "old", fail="Shared activation disabled")
    command("status", instance="..", fail="invalid name")
    stage("../bad", fail="invalid name")
    stage("bad", exe=tmp / "game/index.html", fail="ELF")
    (tmp / "game/escape").symlink_to(tmp / "hub/index.html")
    stage("bad", fail="regular file")
    (tmp / "game/escape").unlink()
    check(not (game / "releases/bad").exists(), "published failed candidate")
    (game.parent / "other").symlink_to(tmp / "hub", target_is_directory=True)
    command("status", instance="other", fail="private directory")
    (game / "current").symlink_to("../test/releases/a")
    command("status", fail="escapes")
    (game / "current").unlink()
    print("PASS invalid ELF, old implicit staging, tag and symlink boundaries", flush=True)

    for role in ("game", "hub", "verify"):
        meta = stage("a", role)
        check(meta["binary_sha256"] == ops.digest(binary) and meta["protocol"] == [1, 1]
              and meta["role"] == role and meta["commit"] == "a" * 40 and meta["settings_sha256"]
              and meta["assets_sha256"], "incomplete metadata")
        check(command("activate", "a", role=role)["current"] == "a", role + " activation failed")
    stage("a", fail="already exists")
    command("legacy-link", role="hub", fail="single-game")
    command("legacy-link", "--single-game-only")
    command("legacy-link", "--single-game-only", fail="File exists")
    check((root / "dmrun").samefile(a / "dmrun"), "wrong legacy link")
    (tmp / "game/index.html").write_text("new client")
    stage("b", smoke=work / "world.dme")
    check((a / "client/index.html").read_text() == "Page for game", "shared release assets")
    def require_status():
        check(command("status") == dict(current="a", previous=None, transaction=None),
              "unexpected transaction or pointer")
    require_status()
    print("PASS immutable copies and true launches for game, Hub and native verification", flush=True)
    other, spare = ops.unique_ports()
    if other == port:
        other = spare
    (tmp / "game.json").write_text(json.dumps({"http": other}))
    stage("a", instance="beta")
    command("activate", "a", instance="beta")
    beta = dict(instance="beta")
    nested, sibling = work / "nested", tmp / "sibling"
    nested.mkdir()
    sibling.mkdir()
    alias = tmp / "alias"
    alias.symlink_to(work, target_is_directory=True)
    command("run", "--work", alias, fail="absolute path", **beta)
    command("run", "--work", game, fail="independent of releases", **beta)
    (sibling / "data").symlink_to(work)
    command("run", "--work", sibling, fail="linked work data", **beta)
    (sibling / "data").unlink()
    lease = tmp / "studio-lease"
    ticket = "1" * 32
    lease.write_text(ticket)
    studio_env = dict(os.environ, DMRUN_STUDIO_WORLD_LEASE=str(lease), DMRUN_STUDIO_WORLD_TICKET=ticket,
                      DMRUN_DEPLOY_CHANNEL=ops.CHANNEL, DMRUN_DEPLOY_HOLD="123",
                      DMRUN_BIND=ops.HOST, DMRUN_CLIENT_DIR=str(a / "client"))
    studio = [a / "dmrun", "run", "world.dme", "--http", str(other)]

    def reject_studio(message):
        out = subprocess.run(studio, cwd=work, env=studio_env, capture_output=True, timeout=5)
        check(out.returncode and message in out.stderr.decode(), f"Studio did not refuse workspace: {out.stderr}")

    with ops.workspace(nested, root / "roles"):
        command("run", "--work", work, fail="work directory busy", **beta)
        with ops.workspace(sibling, root / "roles"):
            pass
    (sibling / ".world.lock").touch()
    command("run", "--work", sibling, fail="reserved for Studio", **beta)
    (sibling / ".world.lock").unlink()
    os.setxattr(work, ops.REVIEW, b"other")
    command("run", "--work", work, fail="pending storage review", **beta)
    check(os.getxattr(work, ops.REVIEW) == b"other", "overwrote existing review marker")
    os.removexattr(work, ops.REVIEW)
    print("PASS sibling workspaces coexist, nested paths, aliases, Studio and release trees excluded", flush=True)

    child = subprocess.Popen(studio, cwd=work, env=studio_env, stdin=subprocess.PIPE)
    try:
        ops.Monitor("game", child, {"http": other}, a, 8).healthy(123, opened=False)
        command("run", "--work", work, fail="work directory busy")
        command("run", "--work", nested, fail="work directory busy", role="verify")
        command("run", "--work", work, fail="work directory busy", role="hub")
        check(child.poll() is None, "Studio child disturbed by conflicting launch")
    finally:
        child.terminate()
        child.wait(timeout=12)
        child.stdin.close()
    require_status()
    print("PASS Studio-owned worktree excludes other controllers and all three roles", flush=True)
    malformed = tmp / "malformed.dme"
    malformed.write_text('#include "missing-fixture.dm"\n')
    stage("invalid", smoke=malformed)
    command("activate", "invalid", fail="parse prewarm failed")
    require_status()
    print("PASS invalid prewarm fixture cannot alter pointers", flush=True)

    with ops.locked(args):
        command("activate", "b", fail="busy")
        command("status", role="hub")
        command("status", instance="other-instance")
    target = b / "client/index.html"
    target.chmod(0o644)
    target.write_text("damaged")
    command("activate", "b", fail="checksum")
    require_status()
    target.write_text("new client")
    target.chmod(0o444)
    # Interrupt immediately after both pointer writes. The committed version
    # must never be inferred from the new symlink alone.
    pid = os.fork()
    if not pid:
        with ops.locked(args) as release:
            probe = release.probe
            def crash(tag, through_pointer=False):
                if through_pointer:
                    os.kill(os.getpid(), signal.SIGKILL)
                return probe(tag)
            release.probe = crash
            release.execute()
        os._exit(9)
    check(os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]) == -signal.SIGKILL, "missed interruption")
    check(command("status")["transaction"]["candidate"] == "b", "missing journal")
    command("run", "--work", work, fail="pending transaction")
    command("recover")
    require_status()
    command("recover", fail="No such file")
    print("PASS per-instance exclusion, tamper detection, interrupted activation and recovery", flush=True)

    healthy = ops.Monitor.healthy
    def fail_candidate(self, plan, opened):
        result = healthy(self, plan, opened)
        if self.release.name == "current":
            self.proc.terminate()
            self.proc.wait(timeout=10)
            raise ops.Blocked("post-switch fixture failure")
        return result
    with ops.locked(args) as release, patch.object(ops.Monitor, "healthy", fail_candidate):
        try:
            release.execute()
            raise AssertionError("bad post-switch process accepted")
        except ops.Blocked as error:
            check("post-switch fixture failure" in str(error), "unexpected failure")
    require_status()
    check(command("activate", "b")["previous"] == "a", "bad previous pointer")
    for role in ("hub", "verify"):
        check(command("status", role=role)["current"] == "a", "other role moved")
    check(command("rollback") == {"current": "a", "previous": "b"}, "rollback failed")
    check(command("rollback") == {"current": "b", "previous": "a"}, "rollback reversal failed")
    print("PASS post-switch process failure restores only this instance, verified rollback both ways", flush=True)

    with socket.socket() as listener:
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        listener.bind((ops.HOST, port))
        listener.listen()
        command("run", "--work", work, "--timeout", "3", fail="candidate exited")
        check(listener.fileno() >= 0 and command("status")["current"] == "a", "bad bind rollback")
    command("run", "--work", work, fail="pending transaction")
    command("acknowledge", "a", fail="manual review")
    command("run", "--work", work, fail="pending storage review", **beta)
    command("run", "--work", nested, fail="pending storage review", role="hub")
    reject_studio("requires role storage review")
    original_token = os.getxattr(work, ops.REVIEW)
    os.setxattr(work, ops.REVIEW, b"someone else")
    command("acknowledge", "a", "--reviewed-process-and-storage", fail="unexpected work review marker")
    check(os.getxattr(work, ops.REVIEW) == b"someone else", "cleared foreign review")
    os.setxattr(work, ops.REVIEW, original_token)
    work.rename(tmp / "moved")
    work.mkdir()
    command("acknowledge", "a", "--reviewed-process-and-storage", fail="changed since startup")
    work.rmdir()
    (tmp / "moved").rename(work)
    command("acknowledge", "a", "--reviewed-process-and-storage")
    check(ops.review_token(work) is None, "marker not cleared")
    print("PASS occupied service port, failed boot restores executable and blocks data reuse", flush=True)

    command("activate", "b")
    original = (work / "world.dme").read_bytes()
    (work / "world.dme").write_text("/world/New()\n    ..()\n    var/mob/m = null\n    world.log << m.type\n")
    args.action = "run"
    watched = []
    def observe_boot(self, plan, opened):
        watched.append(self.proc)
        return healthy(self, plan, opened)
    try:
        with ops.locked(args) as release, patch.object(ops.Monitor, "healthy", observe_boot):
            try:
                release.execute()
            except ops.Blocked as error:
                check("runtime errors" in str(error), str(error))
            else:
                raise AssertionError("runtime error accepted")
        check(watched[0].poll() is not None, "held candidate left running")
        check(command("status")["current"] == "a", "failed to restore release")
        command("acknowledge", "a", "--reviewed-process-and-storage")
    finally:
        if watched:
            if watched[0].poll() is None:
                watched[0].terminate()
                watched[0].wait(timeout=10)
            watched[0].stdin.close()
        (work / "world.dme").write_bytes(original)
    print("PASS held startup runtime error refuses admission and restores previous release", flush=True)

    # Lose the health reply after the server admitted its first player. Retain
    # the exact Popen object so teardown signals only our own test child.
    handles = []
    def lose_reply(self, plan, opened):
        if not handles:
            handles.append(self.proc)
        result = healthy(self, plan, opened)
        if opened:
            ws = WS(ops.HOST, port, "/?key=Fixture")
            handles.append(ws)
            check(ws.recv_message(timeout=3), "no game frame")
            raise ops.Blocked("simulated uncertain acknowledgement")
        return result

    try:
        with ops.locked(args) as release, patch.object(ops.Monitor, "healthy", lose_reply):
            try:
                release.execute()
                raise AssertionError("lost reply not detected")
            except ops.Blocked as error:
                check("uncertain acknowledgement" in str(error), str(error))
        proc, ws = handles
        check(proc.poll() is None, "admitted process killed")
        command("activate", "b", fail="busy")
        command("run", "--work", work, fail="work directory busy", **beta)
        command("run", "--work", nested, fail="work directory busy", role="hub")
        reject_studio("workspace busy")
        command("acknowledge", "a", "--reviewed-process-and-storage", fail="busy")
        ws.send_text('{"t":"cmd","verb":"confirm"}')
        for _ in range(60):
            frame = ws.recv_message(timeout=2)
            if frame and frame[0] == 1 and b"ROLE_OK" in frame[1]:
                break
        else:
            raise AssertionError("existing player lost after uncertain health check")
    finally:
        if len(handles) == 2:
            handles[1].close()
        if handles:
            proc = handles[0]
            if proc.poll() is None:
                proc.terminate()
            proc.wait(timeout=12)
            proc.stdin.close()
    check(command("status")["transaction"]["phase"] == "opening", "unknown outcome forgotten")
    command("run", "--work", work, fail="pending storage review", **beta)
    command("recover", fail="uncertain")
    command("acknowledge", "b", "--reviewed-process-and-storage", fail="manual review")
    command("acknowledge", "a", "--reviewed-process-and-storage")
    print("PASS admitted player survives lost health acknowledgement, orphan lock and review enforced", flush=True)

    # Reap our own deliberately orphaned service after killing its launcher.
    # All processes are in this disposable network namespace and a fresh session.
    PR_SET_CHILD_SUBREAPER = 36
    check(ctypes.CDLL(None).prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) == 0, "cannot enable child subreaper")
    output = tmp / "launcher.out"
    with output.open("wb") as stream:
        launcher = subprocess.Popen([SCRIPT, "--root", root, "--role", "game", "--instance", "test",
                                     "run", "--work", work, "--timeout", "8"], stdout=stream,
                                    start_new_session=True)
    pid = ws = None
    try:
        for _ in range(200):
            check(launcher.poll() is None, "launcher failed before open")
            for line in output.read_bytes().splitlines():
                if line.startswith(b'{"serving":'):
                    pid = json.loads(line)["pid"]
                    break
            if pid:
                break
            time.sleep(.05)
        check(pid and os.getsid(pid) == launcher.pid and Path(f"/proc/{pid}/exe").samefile(a / "dmrun"),
              "no verified child")
        check(ops.review_token(work) is None, "healthy start left a review marker")
        ws = WS(ops.HOST, port, "/?key=Retained")
        check(ws.recv_message(timeout=3), "no player before supervisor exit")
        launcher.kill()
        launcher.wait(timeout=5)
        command("run", "--work", work, fail="work directory busy", **beta)
        command("run", "--work", nested, fail="work directory busy", role="verify")
        reject_studio("workspace busy")
        # A sibling is safe. Launch it on the second port and retire only
        # this fixture process after confirming actual admission.
        (sibling / "world.dme").write_bytes(original)
        other_args = argparse.Namespace(**(vars(args) | beta | dict(work=sibling)))
        second = []
        def finish_sibling(self, plan, opened):
            if not second:
                second.append(self.proc)
            status = healthy(self, plan, opened)
            if opened:
                self.proc.terminate()
            return status
        try:
            with ops.locked(other_args) as release, patch.object(ops.Monitor, "healthy", finish_sibling):
                release.execute()
            check(ops.review_token(sibling) is None, "healthy sibling kept its review marker")
        finally:
            if second:
                if second[0].poll() is None:
                    second[0].terminate()
                second[0].wait(timeout=12)
                second[0].stdin.close()
        ws.send_text('{"t":"cmd","verb":"confirm"}')
        for _ in range(60):
            frame = ws.recv_message(timeout=2)
            if frame and frame[0] == 1 and b"ROLE_OK" in frame[1]:
                break
        else:
            raise AssertionError("admitted player lost after controller SIGKILL")
    finally:
        if ws:
            ws.close()
        try:
            os.killpg(launcher.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        launcher.wait(timeout=12)
        if pid:
            for _ in range(240):
                if os.waitpid(pid, os.WNOHANG)[0] == pid:
                    break
                time.sleep(.05)
            else:
                os.kill(pid, signal.SIGKILL)
                os.waitpid(pid, 0)
                raise AssertionError("orphan fixture did not exit after SIGTERM")
    require_status()
    check(command("status", **beta)["transaction"] is None, "conflict changed other instance")
    with ops.workspace(work, root / "roles"):
        pass
    print("PASS controller SIGKILL leaves the admitted child serving with its workspace lease", flush=True)
    command("activate", "b")
    target.chmod(0o644)
    target.write_text("bad")
    check(command("rollback") == {"current": "a", "previous": None}, "damaged fallback selected")
    require_status()
    print("PASS explicit rollback excludes corrupt current release from future selections", flush=True)


def main():
    ops.isolated()
    if len(sys.argv) != 2:
        raise SystemExit("usage: python3 tests/role-release.py /path/to/dmrun")
    os.umask(0o077)
    for key in list(os.environ):
        if key.startswith("DMRUN_"):
            del os.environ[key]
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "root"
        root.mkdir()
        try:
            test(root, Path(sys.argv[1]).resolve(strict=True))
        finally:
            for base, _, _ in os.walk(root):
                Path(base).chmod(0o700)


if __name__ == "__main__":
    main()
