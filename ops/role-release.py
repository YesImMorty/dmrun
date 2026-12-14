#!/usr/bin/env python3
"""Stage and verify a single Linux DMRun service without touching system services."""
import argparse
import contextlib
import ctypes
import errno
import fcntl
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import time

CHANNEL = "dmrun-deploy-v1"
HOST = "127.0.0.1"
REVIEW = "user.dmrun.role_review"


class Blocked(RuntimeError):
    pass


def require(condition, message):
    if not condition:
        raise Blocked(message)


def name(value):
    require(isinstance(value, str) and re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._+-]{0,95}", value),
            "invalid name, version or tag")
    return value


def canonical(path):
    path = Path(path)
    require(path.is_absolute() and path == path.resolve(strict=True), "use an absolute path without links or ..")
    return path


def directory(path, create=False):
    if create:
        path.mkdir(mode=0o700, exist_ok=True)
    info = path.lstat()
    require(stat.S_ISDIR(info.st_mode) and info.st_uid == os.geteuid() and not info.st_mode & 0o022,
            f"need owned, private directory: {path}")
    return path


def regular(path):
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1, f"expected independent regular file: {path}")
    return path


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def sync(directory):
    fd = os.open(directory, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def write(path, data):
    with path.open("xb") as f:
        f.write(json.dumps(data, sort_keys=True, separators=(",", ":")).encode() + b"\n")
        f.flush()
        os.fsync(f.fileno())


def publish(path, data):
    tmp = path.with_name(".tmp-" + secrets.token_hex(12))
    try:
        if isinstance(data, str):
            tmp.symlink_to(data)
        else:
            write(tmp, data)
        os.replace(tmp, path)
        sync(path.parent)
    finally:
        tmp.unlink(missing_ok=True)


def copy(source, dest, mode=0o444):
    require(stat.S_ISREG(source.lstat().st_mode), "only regular input files accepted")
    with source.open("rb") as src, dest.open("xb") as dst:
        shutil.copyfileobj(src, dst, length=1024 * 1024)
        dst.flush()
        os.fchmod(dst.fileno(), mode)
        os.fsync(dst.fileno())


def resources(root, dest=None):
    # Never follow symlinks, FIFOs, devices or shared state trees.
    hashes = {}
    def visit(path):
        require(stat.S_ISDIR(path.lstat().st_mode), f"linked or invalid resource tree: {path}")
        if dest:
            (dest / path.relative_to(root)).mkdir()
        for child in sorted(path.iterdir()):
            if stat.S_ISDIR(child.lstat().st_mode):
                visit(child)
            else:
                key = str(child.relative_to(root))
                regular(child)
                if dest:
                    copy(child, dest / key)
                hashes[key] = digest((dest or root) / key)
        if dest:
            target = dest / path.relative_to(root)
            target.chmod(0o555)
            sync(target)
    visit(root)
    return hashes


def settings(role, config):
    defaults = {
        "game": {"http": 8380, "world": "world.dme", "lenient": False, "defines": []},
        "verify": {"http": 8386, "native": 8382},
        "hub": {"http": 8385, "native": 8382},
    }[role]
    require(isinstance(config, dict) and config.keys() <= defaults.keys(), "unsupported settings")
    values = defaults | config
    for port in ("http", "native"):
        if port in values:
            require(type(values[port]) is int and 1024 <= values[port] <= 65535, "invalid port")
    require(values.get("native") != values["http"], "duplicate port")
    if role == "game":
        require(name(values["world"]).endswith(".dme") and type(values["lenient"]) is bool,
                "invalid game settings")
        require(isinstance(values["defines"], list) and all(isinstance(v, str) and
                re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", v) for v in values["defines"]), "invalid macro")
    return values


def isolated():
    require({ifname for _, ifname in socket.if_nameindex()} == {"lo"},
            "run staging and activation in a fresh, private loopback-only network namespace")


def child_setup(parent):
    # Synthetic probes only. A launcher crash must not leave a test server.
    if ctypes.CDLL(None).prctl(1, signal.SIGKILL, 0, 0, 0) != 0 or os.getppid() != parent:
        os._exit(125)


def precheck(binary):
    isolated()
    with tempfile.TemporaryDirectory() as tmp:
        opts = dict(cwd=tmp, env={"HOME": tmp, "LC_ALL": "C"}, timeout=15,
                    stdin=subprocess.DEVNULL, stderr=subprocess.STDOUT, stdout=subprocess.PIPE)
        tool = shutil.which("readelf")
        require(tool is not None, "GNU readelf required")
        result = subprocess.run([tool, "-hlW", binary], **opts)
        require(result.returncode == 0 and re.search(rb"Type:\s+(?:EXEC|DYN)\b", result.stdout),
                "expected executable ELF")
        match = re.search(rb"Requesting program interpreter: ([^\]]+)", result.stdout)
        if b" INTERP " in result.stdout:
            require(match and os.path.isabs(match[1]) and os.access(match[1], os.X_OK),
                    "ELF interpreter missing")
        result = subprocess.run([binary, "--help"], **opts)
        # DMRun prints usage and returns 2 for --help. A missing loader/library
        # or a crash is not a successful launch, even if some output matched.
        require(result.returncode in (0, 2) and b"usage: dmrun" in result.stdout, "DMRun execution failed")
        return match[1].decode() if match else None


@contextlib.contextmanager
def locked(args):
    root = directory(canonical(args.root))
    path = root
    for part in ("roles", args.role, name(args.instance)):
        path = directory(path / part, create=True)
    fd = os.open(path, os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise Blocked("instance busy or supervised process still running")
        directory(path / "releases", create=True)
        yield Release(args, path, fd)
    finally:
        os.close(fd)


def review_token(fd):
    try:
        return os.getxattr(fd, REVIEW)
    except OSError as error:
        if error.errno not in (errno.ENODATA, errno.EOPNOTSUPP):
            raise
        return None


def clear_review(fd, claim, *, allow_missing=False):
    token = review_token(fd)
    if token is not None or not allow_missing:
        require(token == claim["token"].encode(), "unexpected work review marker")
        os.removexattr(fd, REVIEW)
    os.fsync(fd)


@contextlib.contextmanager
def workspace(work, roles, claim=None):
    """Match dmrun-core's Linux workspace locks, independent of instance, port and root."""
    work = directory(canonical(work))
    require(not work.is_relative_to(roles) and not roles.is_relative_to(work),
            "work directory must be independent of releases")
    with contextlib.ExitStack() as stack:
        fds = []
        for path in (work, *work.parents):
            fd = os.open(path, os.O_DIRECTORY | os.O_NOFOLLOW)
            stack.callback(os.close, fd)
            fds.append(fd)
            try:
                fcntl.flock(fd, fcntl.LOCK_NB | (fcntl.LOCK_EX if path == work else fcntl.LOCK_SH))
            except BlockingIOError:
                raise Blocked("work directory busy or supervised process still running")
            info = os.fstat(fd)
            require(os.path.samestat(info, path.lstat()), "work directory changed")
            token = review_token(fd)
            if path == work and claim is not None:
                require((info.st_dev, info.st_ino) == (claim["dev"], claim["ino"]),
                        "work directory changed since startup")
                require(token is None or token == claim["token"].encode(), "unexpected work review marker")
            else:
                require(token is None, "work directory pending storage review")
            if claim is None:
                require(not any(os.path.lexists(path / lock) for lock in (".world.lock", ".studio.lock")),
                        "work directory reserved for Studio")
        if claim is None:
            require(not (work / "data").is_symlink(), "linked work data directory")
        # Never issue LOCK_UN: an admitted orphan can still use this open
        # file description after the supervisor closes its own copies.
        yield work, tuple(fds)


class Release:
    def __init__(self, args, path, fd):
        self.args, self.path, self.fd = args, path, fd
        self.role = args.role
        self.tx = path / "transaction.json"

    def release(self, tag):
        return self.path / "releases" / name(tag)

    def stage(self):
        args = self.args
        final = self.release(args.tag)
        require(not os.path.lexists(final), "tag already exists, never overwrite published releases")
        require(re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", args.commit), "full commit required")
        require(1 <= args.protocol_min <= args.protocol_max, "invalid protocol range")
        config = settings(self.role, json.loads(regular(canonical(args.settings)).read_bytes()) if args.settings else {})
        assets = canonical(args.assets)
        require(not self.path.is_relative_to(assets) and not assets.is_relative_to(self.path),
                "asset input must be separate from release tree")
        version = name(args.version)
        require(not args.smoke_world or args.role == "game", "--smoke-world is game-only")
        # An unpublished scratch directory may survive a power loss. No public
        # tag, pointer or rollback version ever names such a directory.
        tmp = Path(tempfile.mkdtemp(prefix=".staging-", dir=final.parent))
        try:
            copy(canonical(args.binary), tmp / "dmrun", 0o555)
            interp = precheck(tmp / "dmrun")
            files = resources(assets, tmp / "client")
            required = "auth.dme" if self.role == "verify" else "index.html"
            require(required in files and (tmp / "client" / required).stat().st_size > 0,
                    f"missing or empty {required}")
            write(tmp / "settings.json", config)
            if args.smoke_world:
                copy(regular(canonical(args.smoke_world)), tmp / "probe.dme")
            manifest = dict(schema=1, role=self.role, instance=args.instance, tag=args.tag,
                            version=version, commit=args.commit, interpreter=interp,
                            protocol=[args.protocol_min, args.protocol_max],
                            smoke_sha256=digest(tmp / "probe.dme") if args.smoke_world else None,
                            binary_sha256=digest(tmp / "dmrun"), settings_sha256=digest(tmp / "settings.json"),
                            assets_sha256=files)
            write(tmp / "manifest.json", manifest)
            for file in ("manifest.json", "settings.json"):
                (tmp / file).chmod(0o444)
            tmp.chmod(0o555)
            sync(tmp)
            os.rename(tmp, final)
            sync(final.parent)
            return manifest
        finally:
            if tmp.exists():
                for base, _, _ in os.walk(tmp):
                    Path(base).chmod(0o700)
                shutil.rmtree(tmp)

    def check(self, tag):
        path = directory(self.release(tag))
        data = json.loads(regular(path / "manifest.json").read_bytes())
        require((data["schema"], data["role"], data["instance"], data["tag"]) ==
                (1, self.role, self.args.instance, tag), "wrong release identity")
        expected = {"manifest.json", "dmrun", "client", "settings.json"}
        if data["smoke_sha256"] is not None:
            expected.add("probe.dme")
            require(self.role == "game" and data["smoke_sha256"] == digest(regular(path / "probe.dme")),
                    "smoke fixture mismatch")
        require(set(p.name for p in path.iterdir()) == expected
                and data["binary_sha256"] == digest(regular(path / "dmrun"))
                and data["settings_sha256"] == digest(regular(path / "settings.json"))
                and data["assets_sha256"] == resources(path / "client"), "release checksum mismatch")
        require(os.access(path / "dmrun", os.X_OK), "release no longer executable")
        return settings(self.role, json.loads((path / "settings.json").read_bytes()))

    def pointer(self, key):
        path = self.path / key
        if not os.path.lexists(path):
            return None
        require(path.is_symlink(), f"refusing non-link {key}")
        target = os.readlink(path)
        require(target == "releases/" + name(Path(target).name), "link escapes release tree")
        return Path(target).name

    def point(self, key, tag):
        if tag is None:
            (self.path / key).unlink(missing_ok=True)
            sync(self.path)
        else:
            publish(self.path / key, "releases/" + name(tag))

    def finish(self):
        self.tx.unlink()
        sync(self.path)

    def recover(self):
        data = json.loads(regular(self.tx).read_bytes())
        require(data["phase"] == "switch", "startup state uncertain, review process and storage before acknowledgement")
        old, prev, new = data["current"], data["previous"], data["candidate"]
        restore = None if data["damaged"] else old
        require(self.pointer("current") in (old, new, restore) and self.pointer("previous") in (prev, restore),
                "pointers changed outside transaction")
        for tag in (restore, prev):
            if tag is not None:
                self.check(tag)
        self.point("current", restore)
        self.point("previous", prev)
        self.finish()
        return {"restored": restore}

    def activate(self, tag, rollback=False):
        isolated()
        old, prev = self.pointer("current"), self.pointer("previous")
        require(old != tag, "already selected")
        if prev:
            self.check(prev)
        damaged = False
        if old:
            try:
                self.check(old)
            except (Blocked, OSError, ValueError, TypeError, KeyError):
                # Explicit rollback can escape a corrupt current release.
                # Never name it as a fallback, even after a second interruption.
                if not rollback:
                    raise
                damaged = True
        self.probe(tag)
        publish(self.tx, dict(phase="switch", current=old, previous=prev, candidate=tag, damaged=damaged))
        try:
            self.point("previous", None if damaged else old)
            self.point("current", tag)
            require(self.pointer("current") == tag, "unexpected active link")
            self.probe(tag, through_pointer=True)
        except BaseException:
            self.recover()
            raise
        self.finish()
        return {"current": tag, "previous": None if damaged else old}

    def probe(self, tag, through_pointer=False):
        isolated()
        cfg = self.check(tag)
        release = self.path / "current" if through_pointer else self.release(tag)
        precheck(release / "dmrun")
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            if self.role == "hub":
                (work / "servers.json").write_text("[]")
            elif self.role == "verify":
                copy(release / "client/auth.dme", work / "auth.dme")
            elif (release / "probe.dme").exists():
                copy(release / "probe.dme", work / cfg["world"])
            else:
                (work / cfg["world"]).write_text('/world\n    name = "Release smoke"\n    fps = 20\n')
            cfg["http"], cfg["native"] = unique_ports()
            self.launch(tag, release, cfg, work, smoke=True)
        return {"verified": tag}

    def launch(self, tag, release, cfg, work, smoke, work_fds=()):
        role = self.role
        binary = release / "dmrun"
        parent = os.getpid()
        env = {"HOME": str(work), "TMPDIR": str(work)} if smoke else dict(os.environ)
        args = [binary]
        plan = secrets.randbelow(2**52 - 1) + 1
        if role == "hub":
            regular(work / "servers.json")
            args += ["hub", "--bind", HOST, "--data", "data", "--web", release / "client",
                     "--servers", "servers.json", "--byond-port", str(cfg["native"])]
        else:
            world = cfg.get("world", "auth.dme")
            regular(work / world)
            if role == "verify":
                require(digest(work / world) == digest(release / "client/auth.dme"), "verification world mismatch")
            flags = ["--lenient"] if cfg.get("lenient") else []
            for macro in cfg.get("defines", []):
                flags.extend(["-D", macro])
            if smoke:
                result = subprocess.run([binary, "prewarm", world, *flags], cwd=work, env=env,
                                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=30)
                require(result.returncode == 0, "parse prewarm failed")
            env.update(DMRUN_BIND=HOST, DMRUN_DEPLOY_CHANNEL=CHANNEL, DMRUN_DEPLOY_HOLD=str(plan),
                       DMRUN_REBOOT_EXE=str(binary), DMRUN_CLIENT_DIR=str(release / "client"))
            args += ["run", world, *flags]
            if role == "verify":
                args += ["--byond-native", str(cfg["native"]), "--auth-mode", "email"]
        args += ["--http", str(cfg["http"])]
        output = subprocess.DEVNULL if smoke else None
        started_open = role == "hub"
        if not smoke:
            info = os.fstat(work_fds[0])
            claim = dict(path=str(work), dev=info.st_dev, ino=info.st_ino, token=secrets.token_hex(16))
            # Journal first so even a crash at the very next instruction
            # leaves enough information to review and remove our own marker.
            publish(self.tx, dict(phase="starting", current=tag, work=claim))
            os.setxattr(work_fds[0], REVIEW, claim["token"].encode(), os.XATTR_CREATE)
            os.fsync(work_fds[0])
        proc = monitor = None
        try:
            # The service inherits the flock so an orphan cannot be replaced by
            # another launcher. Never signal an unverified or opened service.
            proc = subprocess.Popen(args, cwd=work, env=env, stdin=subprocess.PIPE,
                                    stdout=output, stderr=output, pass_fds=(self.fd, *work_fds),
                                    preexec_fn=(lambda: child_setup(parent)) if smoke else None)
            if not smoke:
                publish(self.tx, dict(phase="starting", current=tag, pid=proc.pid, work=claim))
            monitor = Monitor(role, proc, cfg, release, timeout=15 if smoke else self.args.timeout)
            held = monitor.healthy(plan, opened=False)
            if role != "hub":
                if not smoke:
                    publish(self.tx, dict(phase="opening", current=tag, pid=proc.pid, epoch=held["epoch"], work=claim))
                started_open = True  # even a short write/timeout has an unknown outcome
                command = f"{CHANNEL} open {held['epoch']} {held['serial']} {held['tick']} {plan} {time.time_ns()//1000000}\n"
                proc.stdin.write(command.encode("ascii"))
                proc.stdin.flush()
                monitor.healthy(plan, opened=True)
            if not smoke:
                clear_review(work_fds[0], claim)
                self.finish()
                print(json.dumps(dict(serving=tag, pid=proc.pid)), flush=True)
                return proc.wait()
        except BaseException:
            if not smoke and not started_open and monitor is not None and proc.poll() is None:
                monitor.stop_if_held()
            if not smoke and not started_open and (proc is None or proc.poll() is not None):
                # No open request was sent. Restore only the executable pointer,
                # and prohibit reusing the candidate's possibly modified data.
                prev = self.pointer("previous")
                if prev:
                    self.check(prev)
                publish(self.tx, dict(phase="storage-review", current=prev, failed=tag, work=claim))
                self.point("current", prev)
                self.point("previous", None)
            raise
        finally:
            if smoke and proc is not None:
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        proc.kill()
                        proc.wait()
                proc.stdin.close()

    def execute(self):
        args = self.args
        action = args.action
        current = self.pointer("current")
        previous = self.pointer("previous")
        if action == "status":
            record = json.loads(regular(self.tx).read_bytes()) if os.path.lexists(self.tx) else None
            return dict(current=current, previous=previous, transaction=record)
        if action == "recover":
            return self.recover()
        if action == "acknowledge":
            data = json.loads(regular(self.tx).read_bytes())
            claim = data.get("work")  # Older journals predate cross-instance locking.
            with contextlib.ExitStack() as stack:
                if claim is not None:
                    _, fds = stack.enter_context(workspace(claim["path"], self.path.parents[1], claim))
                if data["phase"] == "storage-review" and current == data["failed"]:
                    require(previous == data["current"], "unexpected rollback target")
                    if previous:
                        self.check(previous)
                    require(args.reviewed_process_and_storage and (previous or "-") == args.tag,
                            "confirm rollback target after manual review")
                    self.point("current", previous)
                    current = previous
                require(data["phase"] in ("opening", "starting", "storage-review")
                        and (current or "-") == args.tag and data["current"] == current
                        and args.reviewed_process_and_storage, "manual review and matching selection required")
                if current:
                    self.check(current)
                if data["phase"] == "storage-review" and self.pointer("previous") == current:
                    self.point("previous", None)
                if claim is not None:
                    # A previous attempt may have stopped after clearing the marker.
                    clear_review(fds[0], claim, allow_missing=True)
                self.finish()
                return dict(acknowledged=current)
        require(not os.path.lexists(self.tx), "pending transaction, inspect status")
        if action == "stage":
            return self.stage()
        if action == "verify":
            return self.probe(args.tag)
        if action == "activate":
            return self.activate(args.tag)
        if action == "rollback":
            require(previous, "no previous release")
            return self.activate(previous, rollback=True)
        require(current, "no active release")
        cfg = self.check(current)
        if action == "legacy-link":
            # Install a compatibility alias once. Never repoint an existing
            # shared installation or infer a destination from /opt defaults.
            path = self.path.parents[2] / "dmrun"
            require(self.role == "game" and args.single_game_only, "only for dedicated single-game installations")
            path.symlink_to((self.path / "current/dmrun").relative_to(path.parent))
            sync(path.parent)
            return dict(alias=str(path))
        with workspace(args.work, self.path.parents[1]) as (work, fds):
            return self.launch(current, self.release(current), cfg, work, smoke=False, work_fds=fds)


def unique_ports():
    with socket.socket() as a, socket.socket() as b:
        a.bind((HOST, 0))
        b.bind((HOST, 0))
        return a.getsockname()[1], b.getsockname()[1]


class Monitor:
    def __init__(self, role, proc, config, release, timeout):
        self.role, self.proc, self.config, self.release = role, proc, config, release
        self.timeout = timeout
        self.identity = None

    def owns_listeners(self):
        # A successful HTTP request alone can accidentally sample an older process.
        require(self.proc.poll() is None, "candidate exited")
        proc = Path("/proc") / str(self.proc.pid)
        require((proc / "exe").samefile(self.release / "dmrun"), "candidate executable changed")
        ports = {self.config["http"]}
        if self.role == "verify":
            ports.add(self.config["native"])
        sockets = set()
        for item in (proc / "fd").iterdir():
            try:
                sockets.add(os.readlink(item))
            except FileNotFoundError:
                pass
        for line in (proc / "net/tcp").read_text().splitlines()[1:]:
            fields = line.split()
            if fields[3] == "0A" and f"socket:[{fields[9]}]" in sockets:
                addr, port = fields[1].split(":")
                if addr == "0100007F":
                    ports.discard(int(port, 16))
        return not ports

    def get(self, path, status=200):
        conn = http.client.HTTPConnection(HOST, self.config["http"], timeout=2)
        try:
            conn.request("GET", path)
            response = conn.getresponse()
            data = response.read(8 * 1024 * 1024 + 1)
            require(len(data) <= 8 * 1024 * 1024 and response.status == status, f"unexpected {path} response")
            return data if path == "/" else json.loads(data)
        finally:
            conn.close()

    def stop_if_held(self):
        # Only our direct child with a fresh, positive acknowledgement that
        # admission remains closed. Called before any open write is attempted.
        with contextlib.suppress(Exception):
            if self.identity is None or not self.owns_listeners():
                return
            ready = self.get("/readyz", 503)
            health = self.get("/healthz")
            dep = health["deployment"]
            if (ready["phase"] == "verifying" and ready["ready"] is False and ready["players"] == 0
                    and (health["boot"], dep["epoch"]) == self.identity and health["pid"] == self.proc.pid
                    and dep["protocol"] == CHANNEL and dep["holding"] is True and dep["idle"] is True
                    and dep["serial"] == 0 and self.owns_listeners()):
                self.proc.terminate()
                self.proc.wait(timeout=10)

    def healthy(self, plan, opened):
        deadline = time.monotonic() + self.timeout
        ticks = []
        while time.monotonic() < deadline:
            time.sleep(.05)
            if not self.owns_listeners():
                continue
            if self.role == "hub":
                info = self.get("/api/hub")
                require(info["service"] == "dmrun-hub" and info["protocol"] == "dmrun-hub/v1"
                        and info["endpoints"]["directory"] == "/api/v1/servers"
                        and isinstance(self.get("/api/v1/servers")["servers"], list)
                        and self.get("/api/config")["federation_enabled"] is True, "Hub identity or directory failed")
                ticks.append(None)
                if len(ticks) == 3:
                    require(self.owns_listeners(), "Hub listener disappeared")
                    return
                continue
            health = self.get("/healthz")
            dep = health["deployment"]
            boot = (health["boot"], dep["epoch"])
            if self.identity is None:
                self.identity = boot
            require(health["status"] == "ok" and health["pid"] == self.proc.pid and boot == self.identity
                    and dep["protocol"] == CHANNEL and dep["epoch"] > 0 and dep["save_warnings"] == 0
                    and dep["runtime_errors"] == 0, "candidate changed or has runtime errors")
            if opened and dep["holding"]:
                require(dep["result"] in ("", "opened"), "open rejected")
                continue
            if opened and dep["result"] == "":
                continue
            require(dep["holding"] is not opened, "unexpected admission state")
            ready = self.get("/readyz", 200 if opened else 503)
            if not opened and ready.get("phase") == "booting":
                continue
            if opened:
                require(ready["ready"] is True and dep["plan"] == plan and dep["result"] == "opened",
                        "unable to verify admission")
            else:
                require(ready["phase"] == "verifying" and ready["ready"] is False and ready["players"] == 0
                        and dep["idle"] is True and dep["serial"] == 0, "unverified or busy candidate")
            tick = ready["tick"]
            if ticks and tick < ticks[-1]:
                raise Blocked("tick regressed")
            if tick and (not ticks or tick > ticks[-1]):
                ticks.append(tick)
            if len(ticks) == 3:
                if self.role == "game":
                    require(self.get("/") == (self.release / "client/index.html").read_bytes(),
                            "client resource mismatch")
                require(self.owns_listeners(), "candidate listener disappeared")
                return dict(dep, tick=tick)
        raise Blocked("candidate did not make sustained progress")


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--root", required=True)
    parser.add_argument("--role", choices=["game", "hub", "verify"], required=True)
    parser.add_argument("--instance", required=True)
    actions = parser.add_subparsers(dest="action", required=True)
    stage = actions.add_parser("stage")
    for option in ("tag", "version", "commit", "binary", "assets"):
        stage.add_argument("--" + option, required=True)
    stage.add_argument("--settings", help="Nonsecret launch settings JSON")
    stage.add_argument("--smoke-world", help="Optional self-contained synthetic game .dme for isolated probes")
    stage.add_argument("--protocol-min", type=int, default=1)
    stage.add_argument("--protocol-max", type=int, default=1)
    for action in ("verify", "activate"):
        actions.add_parser(action).add_argument("tag")
    actions.add_parser("recover")
    actions.add_parser("rollback")
    actions.add_parser("status")
    alias = actions.add_parser("legacy-link", allow_abbrev=False)
    alias.add_argument("--single-game-only", action="store_true")
    ack = actions.add_parser("acknowledge", allow_abbrev=False)
    ack.add_argument("tag")
    ack.add_argument("--reviewed-process-and-storage", action="store_true")
    run = actions.add_parser("run")
    run.add_argument("--work", required=True)
    run.add_argument("--timeout", type=int, choices=range(2, 1801), default=120, metavar="SECONDS")
    args = parser.parse_args()
    with locked(args) as instance:
        output = instance.execute()
        if isinstance(output, int):
            return output
        print(json.dumps(output, sort_keys=True))
        return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (Blocked, OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError,
            http.client.HTTPException, KeyboardInterrupt) as error:
        print(f"release blocked: {error}", file=sys.stderr)
        sys.exit(1)
