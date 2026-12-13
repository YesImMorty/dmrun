"""Compare the rust_g UUID wire values, with an optional stock BYOND oracle."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
EXPECTED = "uuid 1 1 1 1"
WORLD = r"""
/world/New()
    var/lib = "./librust_g.so"
    var/regex/uuid_v4 = regex(@"^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")
    var/regex/uuid_v7 = regex(@"^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")
    var/random_id = call_ext(lib, "uuid_v4")()
    var/ordered_id = call_ext(lib, "uuid_v7")()
    var/next_ordered_id = call_ext(lib, "uuid_v7")()
    world.log << "uuid [uuid_v4.Find(random_id)] [uuid_v7.Find(ordered_id)] [uuid_v7.Find(next_ordered_id)] [ordered_id != next_ordered_id]"
    world.log << "rust_g [call_ext(lib, "get_version")()]"
    sleep(600)
"""


def main():
    with tempfile.TemporaryDirectory(prefix="dmrun-rustg-uuid-") as tmp:
        work = Path(tmp)
        (work / "uuid.dme").write_text(WORLD)
        binary = Path(os.environ.get("DMRUN_BIN", ROOT / "server/target/release/dmrun")).resolve()
        env = os.environ.copy()
        library = env.get("RUSTG_UUID_LIBRARY")
        external = env.get("DMRUN_RUSTG_EXTERNAL") == "1"
        if library:
            shutil.copyfile(Path(library).resolve(strict=True), work / "librust_g.so")
        if external:
            assert library, "Set RUSTG_UUID_LIBRARY to a 32-bit rust_g library"
            env["DMRUN_EXTENSION_DIR"] = str(work)
        result = subprocess.run(
            [binary, "run", "uuid.dme", "--headless", "--fast", "--ticks", "2"],
            cwd=work, env=env, capture_output=True, text=True, timeout=15, check=True,
        )
        assert f"[world.log] {EXPECTED}" in result.stdout.splitlines(), result.stdout + result.stderr

        if library:
            subprocess.run([os.environ.get("DM", "DreamMaker"), "uuid.dme"], cwd=work, check=True, timeout=15)
            cmd = [os.environ.get("DD", "DreamDaemon"), "uuid.dmb", "-trusted", "-close", "-once", "-logself"]
            with subprocess.Popen(cmd, cwd=work, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as stock:
                try:
                    log = work / "uuid.log"
                    for _ in range(150):
                        if log.is_file():
                            lines = log.read_text().splitlines()
                            version = next((line for line in lines if line.startswith("rust_g ")), None)
                            if EXPECTED in lines and version:
                                if external:
                                    assert version != "rust_g dmrun-rustg-subset"
                                    assert f"[world.log] {version}" in result.stdout.splitlines(), result.stdout
                                break
                        if stock.poll() is not None:
                            raise RuntimeError(f"DreamDaemon exited before the UUID check ({stock.returncode})")
                        time.sleep(0.1)
                    else:
                        raise RuntimeError("Timed out waiting for the stock UUID check")
                finally:
                    if stock.poll() is None:
                        stock.terminate()
                    try:
                        stock.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        stock.kill()
                        stock.wait()

    print("PASS rust_g UUID v4 and v7")


if __name__ == "__main__":
    main()
