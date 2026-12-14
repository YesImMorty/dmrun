#!/usr/bin/env python3
"""Build the desktop asset manifest and publish only a verified draft."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import struct
import subprocess
import tarfile
import tomllib
import zipfile

SUMS = "SHA256SUMS.txt"
DELTAS = "deltas.json"
WINDOWS = "dmrun-client-windows-x86_64.zip"
LINUX = "dmrun-client-linux-x86_64.tar.gz"
NUMBER = r"(?:0|[1-9][0-9]*)"
IDENTIFIER = r"[0-9A-Za-z-]+"
VERSION = re.compile(
    rf"({NUMBER})\.({NUMBER})\.({NUMBER})(?:-({IDENTIFIER}(?:\.{IDENTIFIER})*))?"
    rf"(?:\+{IDENTIFIER}(?:\.{IDENTIFIER})*)?"
)


def require(ok, message):
    if not ok:
        raise ValueError(message)


def version_key(version):
    """Match the desktop updater's numeric SemVer ordering. Build metadata is not precedence."""
    match = VERSION.fullmatch(version)
    require(match, f"invalid client version: {version}")
    prerelease = match[4]
    parts = []
    if prerelease:
        for part in prerelease.split("."):
            if part.isdecimal():
                require(re.fullmatch(NUMBER, part), f"invalid version identifier: {part}")
                parts.append((0, int(part)))
            else:
                parts.append((1, part))
    return (int(match[1]), int(match[2]), int(match[3]), prerelease is None, tuple(parts))


def tag_version(tag):
    # Keep the original tag for downloads, including historical uppercase tags.
    return tag[1:] if tag.startswith(("v", "V")) else tag


def stable_releases(records):
    for record in records:
        if record["draft"] or record["prerelease"]:
            continue
        tag = record["tag_name"]
        version = tag_version(tag)
        # Ignore unrelated tags and legacy release candidates missing the prerelease flag.
        match = VERSION.fullmatch(version)
        if match and not match[4]:
            yield version_key(version), tag


def previous_tag(version, requested, repo):
    current = version_key(version)
    if requested == "none":
        return ""
    if requested:
        require(version_key(tag_version(requested)) < current, "previous release must be older")
        return requested
    candidates = stable_releases(pages(repo, "releases"))
    return max((item for item in candidates if item[0] < current), default=(None, ""))[1]


def metadata(root, env):
    """Validate the selected revision before scheduling any trusted CI jobs."""
    with (root / "native-client/Cargo.toml").open("rb") as f:
        version = tomllib.load(f)["package"]["version"]
    expected = "v" + version
    ref_type, ref_name = env["GITHUB_REF_TYPE"], env["GITHUB_REF_NAME"]
    publish_release = env.get("INPUT_PUBLISH") or "true"
    require(publish_release in ("true", "false"), "invalid publish_release value")
    require(ref_type in ("branch", "tag"), "unexpected release ref")
    if ref_type == "tag":
        tag = ref_name
        require(tag == expected, f"tag {tag} does not match native-client/Cargo.toml version {version}")
    else:
        tag = env.get("INPUT_TAG") or expected
    ref = "refs/tags/" + tag
    subprocess.run(["git", "check-ref-format", ref], cwd=root, check=True)
    if publish_release == "true":
        require(tag == expected and (ref_type == "tag" or ref_name == env["DEFAULT_BRANCH"]),
                "publish from the default branch or a matching version tag")
        require(env.get("TRUSTED_RUNNER_READY") == "1",
                "stock SDK and discrete GPU qualification required, see DMRUN_RELEASE_RUNNER_READY in docs/release-gates.md")
        commit = env["GITHUB_SHA"]
        require(re.fullmatch("[0-9a-f]{40}", commit), "expected a full commit SHA")
        status = subprocess.run(["git", "show-ref", "--verify", "--quiet", ref], cwd=root)
        require(status.returncode in (0, 1), "could not check existing release tag")
        if status.returncode == 0:
            actual = subprocess.check_output(["git", "rev-parse", ref + "^{commit}"], cwd=root, text=True)
            require(actual.strip() == commit, "existing tag points to a different revision")
        else:
            require(ref_type == "branch", "missing release tag")
    previous = previous_tag(version, env.get("INPUT_PREV_TAG", ""), env["GITHUB_REPOSITORY"])
    return dict(tag=tag, version=version, previous_tag=previous, publish_release=publish_release)


def digest(stream):
    sha = hashlib.sha256()
    for chunk in iter(lambda: stream.read(1024 * 1024), b""):
        sha.update(chunk)
    return sha.hexdigest()


def fingerprint(file):
    with file.open("rb") as stream:
        return file.stat().st_size, digest(stream)


def portable_digest(root, platform):
    # Only read the client entry. Never extract or execute an uploaded archive.
    if platform == "windows":
        with zipfile.ZipFile(root / WINDOWS) as package:
            items = [i for i in package.infolist() if i.filename.casefold() == "dmrun-client.exe"]
            require(len(items) == 1, "expected a single Windows client")
            item = items[0]
            # .NET ZIPs can have only DOS attributes. If a Unix file type
            # is present, it must describe a regular file, not a symlink.
            kind = stat.S_IFMT(item.external_attr >> 16) if item.create_system == 3 else 0
            require(item.filename == "dmrun-client.exe" and item.file_size > 0
                    and not (item.external_attr & 0x10) and kind in (0, stat.S_IFREG),
                    "invalid Windows client entry")
            with package.open(item) as client:
                return item.file_size, digest(client)
    result = None
    # Stream the tarball once, continuing after the client to detect duplicates.
    with tarfile.open(root / LINUX, "r|gz") as package:
        for item in package:
            if item.name.removeprefix("./") != "bin/dmrun-client":
                continue
            require(result is None and item.isfile() and item.size > 0 and item.mode & stat.S_IXUSR,
                    "expected a single executable Linux client")
            with package.extractfile(item) as client:
                result = item.size, digest(client)
    require(result, "missing Linux client")
    return result


def check_delta(root, version, previous, name, files, clients):
    meta = json.loads((root / name).read_bytes())
    platform = meta.get("platform")
    require(platform in ("windows", "linux") and meta.get("arch") == "x86_64", "wrong delta platform")
    prior = tag_version(previous)
    require(prior and version_key(prior) < version_key(version), "missing or invalid previous release")
    patch = f"dmrun-client-{platform}-x86_64-{prior}-to-{version}.dmrpatch"
    require(name == patch + ".json" and patch in files, f"unpaired delta metadata: {name}")
    size, checksum = files[patch]
    with (root / patch).open("rb") as stream:
        header = stream.read(116)
    # See native-client/src/delta_update.rs, PatchHeader::encode.
    magic, codec, flags, old_len, new_len, src, dst, *parts = struct.unpack("<8sB3sQQ32s32sQQQ", header)
    require(magic == b"DMRP0001" and flags == bytes(3) and codec in (1, 2)
            and old_len > 0 and 0 < new_len <= 512 * 1024 * 1024 and size <= 256 * 1024 * 1024
            and sum(parts) + len(header) == size, "invalid delta header")
    expected = {
        "filename": patch, "from_version": prior, "to_version": version,
        "format": "dmrpatch-v1", "codec": {1: "deflate", 2: "brotli"}[codec],
        "from_sha256": src.hex(), "to_sha256": dst.hex(), "patch_sha256": checksum, "size": size,
    }
    for key, value in expected.items():
        require(meta.get(key) == value, f"delta mismatch: {name} {key}")
    require(clients[platform] == (new_len, dst.hex()), f"delta target differs from {platform} archive")
    return meta


def bundle(root, version, previous, *, build):
    """Generate or verify the same byte-for-byte manifest before any remote change."""
    version_key(version)
    files = {}
    for file in sorted(root.iterdir()):
        require(not file.is_symlink() and file.is_file() and file.stat().st_size, f"invalid asset: {file.name}")
        files[file.name] = fingerprint(file)
    names = [
        "DMRun-Client-Setup-x86_64.exe", WINDOWS, "dmrun-client-linux-x86_64-installer.run", LINUX,
        f"dmrun-client_{version}_amd64.deb",
        f"dmrun-client-{version.replace('-', '_')}-1.x86_64.rpm",
    ]
    require(set(names) <= files.keys(), f"missing payload: {sorted(set(names) - files.keys())}")
    clients = {platform: portable_digest(root, platform) for platform in ("windows", "linux")}
    entries = [check_delta(root, version, previous, name, files, clients)
               for name in files if name.endswith(".dmrpatch.json")]
    entries.sort(key=lambda entry: (entry["platform"] != "windows", entry["filename"]))
    platforms = {}
    for entry in entries:
        names.append(entry["filename"])
        platforms[entry["platform"] + "-x86_64"] = {"deltas": [entry]}
    names.extend(entry["filename"] + ".json" for entry in entries)
    required = set(names)
    if not build:
        required.add(SUMS)
        if entries:
            required.add(DELTAS)
    require(required == files.keys(), f"unexpected or missing asset: {sorted(required ^ files.keys())}")

    def manifest(name, data):
        payload = (data + "\n").encode()
        if build:
            with (root / name).open("xb") as out:
                out.write(payload)
        require((root / name).read_bytes() == payload, f"changed manifest: {name}")
        files[name] = len(payload), hashlib.sha256(payload).hexdigest()

    if entries:
        manifest(DELTAS, json.dumps({"version": version, "platforms": platforms, "deltas": entries},
                                    indent=2, allow_nan=False))
        names.append(DELTAS)
    manifest(SUMS, "\n".join(f"{files[name][1]}  {name}" for name in names))
    return files


def gh(*args):
    return subprocess.check_output(["gh", *args], text=True)


def pages(repo, resource):
    result = json.loads(gh("api", f"repos/{repo}/{resource}?per_page=100", "--paginate", "--slurp"))
    require(isinstance(result, list) and result, f"invalid pages: {resource}")
    for page in result:
        require(isinstance(page, list), f"invalid response: {resource}")
        yield from page


def publish(root, tag, commit, files, repo, *, from_branch=False):
    require(re.fullmatch("[0-9a-f]{40}", commit), "expected a full commit SHA")
    require(tag.startswith("v"), "expected a version tag")
    target = version_key(tag[1:])
    preview = not target[3]

    def api(resource, *options):
        return json.loads(gh("api", f"repos/{repo}/{resource}", *options))

    def release(records):
        matches = [r for r in records if r["tag_name"] == tag]
        require(len(matches) <= 1, f"ambiguous release for {tag}")
        if matches:
            require(matches[0]["prerelease"] is preview, "release channel mismatch")
            return matches[0]
        return None

    def verify_tag(allow_create=False):
        ref = "refs/tags/" + tag
        refs = [r for r in api("git/matching-refs/tags/" + tag) if r["ref"] == ref]
        if not refs and allow_create:
            # A concurrent creator gets a conflict, never a forced tag update.
            api("git/refs", "-X", "POST", "-f", "ref=" + ref, "-f", "sha=" + commit)
            return verify_tag()
        require(len(refs) == 1, f"missing or ambiguous tag: {tag}")
        obj, notes, seen = refs[0]["object"], "", set()
        while obj["type"] == "tag":
            require(obj["sha"] not in seen, "circular tag")
            seen.add(obj["sha"])
            annotated = api("git/tags/" + obj["sha"])
            if len(seen) == 1:
                notes = re.split(r"(?m)^-----BEGIN (?:PGP|SSH) SIGNATURE-----", annotated["message"])[0].strip()
            obj = annotated["object"]
        require(obj["type"] == "commit" and obj["sha"] == commit, f"{tag} is not the tested commit")
        return notes

    def missing(record):
        found = set()
        for asset in pages(repo, f"releases/{record['id']}/assets"):
            name = asset["name"]
            require(name in files and name not in found, f"unexpected remote asset: {name}")
            size, checksum = files[name]
            require(asset["state"] == "uploaded" and asset["size"] == size
                    and asset.get("digest") == "sha256:" + checksum, f"unverified remote asset: {name}")
            found.add(name)
        return sorted(files.keys() - found)

    existing = release(pages(repo, "releases"))
    if existing:
        pending = missing(existing)
        if existing["draft"] is False:
            require(not pending, "cannot add assets to a published release")
            verify_tag()
            print(f"{tag} already published with identical assets")
            return
        require(existing["draft"] is True, "invalid release state")
    notes = verify_tag(allow_create=from_branch)
    if not existing:
        body = ["--notes", notes] if notes else ["--generate-notes"]
        gh("release", "create", tag, "-R", repo, "--draft", "--verify-tag", "--target", commit,
           "--title", "DMRun " + tag, *(["--prerelease"] if preview else []), *body)
        existing = release(pages(repo, "releases"))
        require(existing and existing["draft"] is True, "could not confirm release draft")
        pending = missing(existing)
    if pending:
        verify_tag()
        gh("release", "upload", tag, "-R", repo, *(str(root / name) for name in pending))
    draft = release(pages(repo, "releases"))
    require(draft and draft["id"] == existing["id"] and draft["draft"] is True, "draft changed")
    # Read all pages again *after* uploading. Older maintenance and preview builds can still be
    # published by tag, but must not move the stable download channel used by Hub and the client.
    records = list(pages(repo, "releases"))
    require(release(records) == draft, "release changed before publication")
    latest = not preview and all(target > key for key, _ in stable_releases(records))
    # A paginated history scan can take time. Check the actual draft payloads
    # and the protected tag after that scan, immediately before publishing.
    require(not missing(draft), "draft asset set incomplete")
    verify_tag()
    published = api(f"releases/{draft['id']}", "-X", "PATCH", "-F", "draft=false", "-f",
                    "make_latest=" + ("true" if latest else "false"))
    require(published["draft"] is False and published["tag_name"] == tag and published["id"] == draft["id"]
            and published["prerelease"] is preview, "unexpected publication result")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    operations = parser.add_subparsers(dest="operation", required=True)
    operations.add_parser("metadata")
    for operation in ("assemble", "publish"):
        command = operations.add_parser(operation)
        command.add_argument("directory", type=Path)
        command.add_argument("version")
        command.add_argument("--previous", default="")
    args = parser.parse_args()
    if args.operation == "metadata":
        resolved = metadata(Path.cwd(), os.environ)
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            for key, value in resolved.items():
                print(f"{key}={value}", file=output)
        print(f"Resolved release {resolved}")
        return
    assemble = args.operation == "assemble"
    files = bundle(args.directory, args.version, args.previous, build=assemble)
    if not assemble:
        require(os.environ["TAG"] == "v" + args.version, "tag/version mismatch")
        publish(args.directory, os.environ["TAG"], os.environ["GITHUB_SHA"], files, os.environ["GH_REPO"],
                from_branch=os.environ.get("GITHUB_REF_TYPE") == "branch")


if __name__ == "__main__":
    main()
