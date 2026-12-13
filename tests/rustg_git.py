"""Compare git metadata in an exported game, a worktree and a reflog-only copy."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
WORLD = '''/proc/emit(label, value)
    world.log << "GIT [label] null=[isnull(value)] value=[value]"
/world/New()
    emit("head", call_ext("./librust_g.so", "rg_git_revparse")("HEAD"))
    emit("bad", call_ext("./librust_g.so", "rg_git_revparse")("missing-ref"))
    emit("date", call_ext("./librust_g.so", "rg_git_commit_date")("HEAD", "%F %T %z"))
    emit("reflog", call_ext("./librust_g.so", "rg_git_commit_date_head")("%F"))
    shutdown()
'''
binary = Path(os.environ.get("DMRUN_BIN", ROOT / "server/target/release/dmrun")).resolve()
library = os.environ.get("RUSTG_GIT_LIBRARY")
external = os.environ.get("DMRUN_RUSTG_EXTERNAL") == "1"
if external:
    assert library, "Set RUSTG_GIT_LIBRARY to a 32-bit rust_g library"
expected_date = "2020-04-02 01:23:45 +0000"


def invoke(cmd, cwd, **kwargs):
    return subprocess.run(cmd, cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          text=True, timeout=45, check=True, **kwargs).stdout


with tempfile.TemporaryDirectory() as tmp:
    game = Path(tmp)
    env = os.environ.copy()
    (game / "git.dme").write_text(WORLD)
    if library:
        shutil.copyfile(Path(library).resolve(strict=True), game / "librust_g.so")
        invoke([os.environ["DM"], "git.dme"], game)
    if external:
        env["DMRUN_EXTENSION_DIR"] = str(game)
    for mode in ("export", "worktree", "only-log"):
        if mode == "worktree":
            invoke(["git", "init", "-q"], game)
            (game / "marker").write_text("marker\n")
            invoke(["git", "add", "marker"], game)
            date = "2020-04-02T01:23:45Z"
            invoke(["git", "-c", "user.name=Guest", "-c", "user.email=test@example.test",
                    "-c", "commit.gpgsign=false", "commit", "-qm", "initial"], game,
                   env={**os.environ, "GIT_COMMITTER_DATE": date, "GIT_AUTHOR_DATE": date})
            sha = invoke(["git", "rev-parse", "HEAD"], game).strip()
        elif mode == "only-log":
            # Some deployments ship a single unterminated reflog record.
            entry = (game / ".git/logs/HEAD").read_text().rstrip("\n")
            shutil.rmtree(game / ".git")
            (game / ".git/logs").mkdir(parents=True)
            (game / ".git/logs/HEAD").write_text(entry)
        output = invoke([binary, "run", "git.dme", "--headless", "--fast", "--ticks", "2"], game, env=env)
        result = [s.removeprefix("[world.log] ") for s in output.splitlines() if s.startswith("[world.log] GIT ")]
        if library:
            reference = invoke([os.environ["DD"], "git.dmb", "-trusted", "-close", "-once"], game)
            assert result == [s for s in reference.splitlines() if s.startswith("GIT ")], (mode, result, reference)
        if mode == "worktree":
            expected = [sha, "", expected_date, ""]
        else:
            error = 'failed to open repository: "." does not appear to be a git repository'
            expected = [error, error, error, "2020-04-02" if mode == "only-log" else ""]
        assert result == [f"GIT {key} null=0 value={value}" for key, value in zip(
            ("head", "bad", "date", "reflog"), expected)], (mode, result)
print("PASS rust_g Git metadata" + (" (DreamDaemon differential)" if library else ""))
