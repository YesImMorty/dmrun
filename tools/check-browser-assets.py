#!/usr/bin/env python3
"""Check local browser assets before a game is staged or admitted.

Run on an isolated, quiescent copy. A trusted spec names required files and
maps the flat names used by each dedicated font stylesheet to game files.
No game scripts, network requests or player data are needed.
"""

import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import stat
import sys

MAX_BYTES = 32 * 1024 * 1024
URL = re.compile(r"""url\s*\(\s*(?P<quote>['"]?)(?P<url>[^()'"\s]+)(?P=quote)\s*\)""", re.I)


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate key {key!r}")
        result[key] = value
    return result


def relative(name):
    # Asset specs use forward slashes on every host.
    if not isinstance(name, str) or not all(
        re.fullmatch(r"[\w.-]+", item) and not item.endswith(".") for item in name.split("/")
    ):
        raise ValueError(f"invalid relative asset name {name!r}")
    return name


def inputs(spec):
    if not isinstance(spec, dict) or set(spec) != {"files", "font_styles"}:
        raise ValueError("spec needs files and font_styles")
    files, styles = spec["files"], spec["font_styles"]
    if not isinstance(files, list) or not isinstance(styles, dict):
        raise ValueError("expected a file list and a font_styles object")
    paths = {relative(name) for name in files}
    if len(paths) != len(files):
        raise ValueError("duplicate asset path")
    for css, fonts in styles.items():
        if not relative(css).endswith(".css") or not isinstance(fonts, dict) or not fonts:
            raise ValueError(f"invalid font stylesheet {css!r}")
        paths.add(css)
        for alias, source in fonts.items():
            if "/" in relative(alias) or not alias.endswith((".woff2", ".ttf")):
                raise ValueError(f"invalid flat font alias {alias!r}")
            if Path(relative(source)).suffix != Path(alias).suffix:
                raise ValueError(f"font extension mismatch for {alias}")
            paths.add(source)
    if not paths:
        raise ValueError("empty browser asset list")
    return sorted(paths)


def read_asset(root, name):
    path = root
    for part in name.split("/"):
        path /= part
        if path.is_symlink() or (hasattr(path, "is_junction") and path.is_junction()):
            raise ValueError("linked path")
    info = path.stat()
    if not stat.S_ISREG(info.st_mode) or not 0 < info.st_size <= MAX_BYTES:
        raise ValueError("expected a nonempty regular file up to 32 MiB")
    with path.open("rb") as source:
        data = source.read(MAX_BYTES + 1)
    if len(data) != info.st_size:
        raise ValueError("size changed during read")
    if data.startswith(b"version https://git-lfs.github.com/spec/"):
        raise ValueError("Git LFS pointer in place of asset")
    if name.endswith(".woff2"):
        if (len(data) <= 48 or data[:4] != b"wOF2"
                or int.from_bytes(data[8:12], "big") != len(data)
                or int.from_bytes(data[12:14], "big") == 0
                or not 0 < int.from_bytes(data[20:24], "big") <= len(data) - 48):
            raise ValueError("invalid WOFF2 header or length")
    elif name.endswith(".ttf"):
        count = int.from_bytes(data[4:6], "big")
        if data[:4] not in (b"\0\1\0\0", b"true") or not count or 12 + count * 16 >= len(data):
            raise ValueError("invalid TrueType header or directory")
    elif name.endswith((".js", ".css", ".html")):
        text = data.decode("utf-8-sig").strip()
        if not text or "\0" in text:
            raise ValueError("empty or binary text asset")
        if not name.endswith(".html") and text.lower().startswith(("<!doctype", "<html")):
            raise ValueError("HTML in place of script or stylesheet")
    return data


def check_stylesheet(data, fonts):
    # Only the simple URL syntax in dedicated font sheets is supported.
    # Query strings from svgtofont are cache busters, not part of the DM alias.
    text = re.sub(r"/\*.*?\*/", "", data.decode("utf-8-sig"), flags=re.S)
    faces = re.findall(r"@font-face\s*{([^{}]*)}", text, re.I)
    sources = [src for face in faces for src in re.findall(r"(?:^|;)\s*src\s*:\s*([^;]+)", face, re.I)]
    found = [match for src in sources for match in URL.finditer(src)]
    if len(found) != len(re.findall(r"\burl\s*\(", text, re.I)):
        raise ValueError("unsupported URL or reference outside a font-face source")
    aliases = {re.split("[?#]", match["url"], maxsplit=1)[0] for match in found}
    if aliases != set(fonts):
        raise ValueError(f"CSS font names differ, expected {sorted(fonts)}, found {sorted(aliases)}")


def inspect(root, spec):
    if not root.is_dir():
        raise ValueError("missing game root")
    files, errors = {}, []
    for name in inputs(spec):
        try:
            data = read_asset(root, name)
            if name in spec["font_styles"]:
                check_stylesheet(data, spec["font_styles"][name])
            files[name] = sha256(data).hexdigest()
        except (OSError, ValueError) as exc:
            errors.append(f"{name}: {exc.strerror if isinstance(exc, OSError) else exc}")
    if errors:
        raise ValueError("\n".join(errors))
    normalized = json.dumps(spec, sort_keys=True, separators=(",", ":")).encode()
    return {"format": "dmrun-browser-assets-v1", "spec": sha256(normalized).hexdigest(), "files": files}


def compare(actual, expected):
    if (not isinstance(expected, dict) or set(expected) != set(actual)
            or expected["format"] != actual["format"] or expected["spec"] != actual["spec"]
            or not isinstance(expected["files"], dict)):
        raise ValueError("manifest format or asset spec mismatch")
    a, b = actual["files"], expected["files"]
    changed = sorted(k for k in a.keys() | b.keys() if k not in a or a[k] != b.get(k))
    if changed:
        raise ValueError("manifest mismatch: " + ", ".join(changed))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path, help="assembled offline game directory")
    p.add_argument("--spec", type=Path, required=True, help="trusted JSON asset specification")
    action = p.add_mutually_exclusive_group()
    action.add_argument("--write-manifest", type=Path, help="create a new reference file after all checks")
    action.add_argument("--against", type=Path, help="verify all required paths against a trusted manifest")
    args = p.parse_args()
    try:
        spec = json.loads(args.spec.read_bytes(), object_pairs_hook=unique)
        result = inspect(args.root.resolve(strict=True), spec)
        if args.against:
            compare(result, json.loads(args.against.read_bytes(), object_pairs_hook=unique))
        if args.write_manifest:
            with args.write_manifest.open("x", encoding="utf-8", newline="\n") as output:
                json.dump(result, output, indent=2, sort_keys=True)
                output.write("\n")
    except (OSError, ValueError) as exc:
        print(f"Browser asset check failed: {exc}", file=sys.stderr)
        return 1
    print(f"PASS {len(result['files'])} browser assets, {len(spec['font_styles'])} font stylesheets"
          + (", verified against manifest" if args.against else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main())
