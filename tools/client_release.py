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
import time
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
    run_trusted = "true" if publish_release == "true" and env.get("TRUSTED_RUNNER_READY") == "1" else "false"
    if publish_release == "true":
        require(tag == expected and (ref_type == "tag" or ref_name == env["DEFAULT_BRANCH"]),
                "publish from the default branch or a matching version tag")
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
    return dict(tag=tag, version=version, previous_tag=previous, publish_release=publish_release,
                run_trusted=run_trusted)


def digest(stream):
    sha = hashlib.sha256()
    for chunk in iter(lambda: stream.read(1024 * 1024), b""):
        sha.update(chunk)
    return sha.hexdigest()


def fingerprint(file):
    with file.open("rb") as stream:
        return file.stat().st_size, digest(stream)


def portable_digest(root, platform, version):
    """Hash the shipped bytes, including post-link changes, without extracting the archive."""
    windows = platform == "windows"
    binary = "dmrun-client.exe" if windows else "bin/dmrun-client"
    sums = "SHA256SUMS.txt" if windows else "SHA256SUMS"
    label = f"{platform.title()} client"
    files, metadata, seen = {}, {}, set()

    def record(name, size, stream):
        key = name.casefold() if windows else name
        require(not any(part in ("", ".", "..") for part in name.split("/"))
                and "\\" not in name and key not in seen, f"invalid or duplicate {label} path: {name}")
        seen.add(key)
        if name in (sums, "manifest.json"):
            require(0 < size <= 4 * 1024 * 1024, f"invalid {label} metadata size")
            metadata[name] = stream.read()
            checksum = hashlib.sha256(metadata[name]).hexdigest()
        else:
            checksum = digest(stream)
        files[name] = size, checksum

    if windows:
        with zipfile.ZipFile(root / WINDOWS) as package:
            for item in package.infolist():
                if item.is_dir():
                    continue
                # .NET ZIPs can have only DOS attributes. Reject links and special files.
                kind = stat.S_IFMT(item.external_attr >> 16) if item.create_system == 3 else 0
                require(not (item.external_attr & 0x10) and kind in (0, stat.S_IFREG),
                        "invalid Windows client entry")
                with package.open(item) as stream:
                    record(item.filename, item.file_size, stream)
    else:
        with tarfile.open(root / LINUX, "r|gz") as package:
            for item in package:
                if item.isdir():
                    continue
                name = item.name.removeprefix("./")
                require(item.isfile() and (name != binary or item.mode & stat.S_IXUSR),
                        "invalid Linux client entry")
                with package.extractfile(item) as stream:
                    record(name, item.size, stream)

    require(binary in files and files[binary][0] > 0, f"missing or empty {label}")
    require(sums in metadata and "manifest.json" in metadata, f"missing {label} metadata")
    # The checksum file covers the manifest too. The manifest lists only payload files.
    lines = metadata[sums].decode("utf-8").splitlines()
    require(sorted(lines) == sorted(f"{sha}  {name}" for name, (_, sha) in files.items() if name != sums),
            f"stale {label} {sums}")
    manifest = json.loads(metadata["manifest.json"])
    require(isinstance(manifest, dict) and manifest.get("version") == version
            and manifest.get("platform") == platform and manifest.get("arch") == "x86_64"
            and manifest.get("binary_path") == binary and manifest.get("binary_size_bytes") == files[binary][0],
            f"wrong {label} manifest metadata")
    listed = manifest.get("files")
    expected = {name: fp for name, fp in files.items() if name not in metadata}
    require(isinstance(listed, list) and len(listed) == len(expected)
            and all(isinstance(entry, dict) and isinstance(entry.get("path"), str) for entry in listed)
            and {e["path"]: (e.get("size_bytes"), e.get("sha256")) for e in listed} == expected,
            f"stale {label} manifest files")
    return files[binary]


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
    clients = {platform: portable_digest(root, platform, version) for platform in ("windows", "linux")}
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


def resolve_tag_commit(repo, tag):
    """Return (commit_sha, unsigned_notes) for an existing remote tag."""
    ref = "refs/tags/" + tag
    refs = [r for r in json.loads(gh("api", f"repos/{repo}/git/matching-refs/tags/{tag}")) if r["ref"] == ref]
    require(len(refs) == 1, f"missing or ambiguous tag: {tag}")
    obj, notes, seen = refs[0]["object"], "", set()
    while obj["type"] == "tag":
        require(obj["sha"] not in seen, "circular tag")
        seen.add(obj["sha"])
        annotated = json.loads(gh("api", f"repos/{repo}/git/tags/{obj['sha']}"))
        if len(seen) == 1:
            notes = re.sub(
                r"\s*-----BEGIN (?:PGP|SSH) SIGNATURE-----[\s\S]*?(?:-----END (?:PGP|SSH) SIGNATURE-----|\Z)",
                "",
                annotated["message"],
            ).strip()
        obj = annotated["object"]
    require(obj["type"] == "commit" and re.fullmatch("[0-9a-f]{40}", obj["sha"]), f"invalid tag target: {tag}")
    return obj["sha"], notes


def verify_run(run_id, repo, env):
    """Verify a prior release-client run passed all checks & builds before republishing its artifacts."""
    require(re.fullmatch("[1-9][0-9]*", str(run_id)), f"invalid run id: {run_id}")
    run = json.loads(gh("api", f"repos/{repo}/actions/runs/{run_id}"))
    require(run.get("path") == ".github/workflows/release-client.yml",
            f"run {run_id} is not release-client.yml ({run.get('path')})")
    commit = run.get("head_sha", "")
    require(re.fullmatch("[0-9a-f]{40}", commit), f"invalid head_sha on run {run_id}")
    tag = env.get("INPUT_TAG") or run.get("head_branch", "")
    require(tag.startswith("v"), f"expected a version tag, got {tag!r}")
    version = tag_version(tag)
    version_key(version)
    tag_commit, _ = resolve_tag_commit(repo, tag)
    require(tag_commit == commit, f"tag {tag} points to {tag_commit}, not run {run_id} commit {commit}")

    raw_jobs = json.loads(gh("api", f"repos/{repo}/actions/runs/{run_id}/jobs?per_page=100", "--paginate", "--slurp"))
    require(isinstance(raw_jobs, list) and raw_jobs, f"could not list jobs for run {run_id}")
    jobs = {}
    for page in raw_jobs:
        items = page.get("jobs") if isinstance(page, dict) else page
        require(isinstance(items, list), f"invalid jobs page for run {run_id}")
        for job in items:
            jobs[job["name"]] = job.get("conclusion")

    required_jobs = [
        "Resolve version and required release checks",
        "Prepare verified frontend bundles",
        "Build & package Windows x86_64",
        "Build & package Linux x86_64",
    ]
    for name in required_jobs:
        require(jobs.get(name) == "success", f"required job did not succeed in run {run_id}: {name} ({jobs.get(name)})")

    check_jobs = {name: conclusion for name, conclusion in jobs.items() if name.startswith("checks / ")}
    require(len(check_jobs) >= 4, f"expected at least 4 check jobs in run {run_id}, found {len(check_jobs)}")
    for name, conclusion in sorted(check_jobs.items()):
        require(conclusion == "success", f"check job did not succeed in run {run_id}: {name} ({conclusion})")

    trusted_name = "Stock 516.1689, 32-bit rust-g and discrete GPU"
    trusted_conclusion = jobs.get(trusted_name)
    if env.get("TRUSTED_RUNNER_READY") == "1":
        require(trusted_conclusion == "success", f"trusted job did not succeed in run {run_id}: {trusted_conclusion}")
    else:
        require(trusted_conclusion in ("success", "skipped", None),
                f"trusted job failed in run {run_id}: {trusted_conclusion}")

    previous = previous_tag(version, env.get("INPUT_PREV_TAG", ""), repo)
    return dict(tag=tag, version=version, previous_tag=previous, commit_sha=commit)


def publish(root, tag, commit, files, repo, *, from_branch=False):
    require(re.fullmatch("[0-9a-f]{40}", commit), "expected a full commit SHA")
    require(tag.startswith("v"), "expected a version tag")
    target = version_key(tag[1:])
    preview = not target[3]

    # GitHub's paginated list and gh's lookup by tag can lag independently.
    # Only poll reads. A failed write may already have taken effect.
    def attempts(delays=(1, 2, 4, 8, 8)):
        yield
        for delay in delays:
            time.sleep(delay)
            yield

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
                notes = re.sub(
                    r"\s*-----BEGIN (?:PGP|SSH) SIGNATURE-----[\s\S]*?(?:-----END (?:PGP|SSH) SIGNATURE-----|\Z)",
                    "",
                    annotated["message"],
                ).strip()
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

    # Give a previous interrupted run's draft a chance to appear before creating one.
    for _ in attempts((2, 4)):
        existing = release(pages(repo, "releases"))
        if existing:
            break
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
        # Omit --target because verify_tag() already pinned and verified the remote tag;
        # sending target_commitish on a draft release triggers GitHub's workflows=write
        # guard (HTTP 403 for GITHUB_TOKEN) whenever .github/workflows/ changed on main
        # after the tagged commit.
        gh("release", "create", tag, "-R", repo, "--draft", "--verify-tag",
           "--title", "DMRun " + tag, *(["--prerelease"] if preview else []), *body)
        for _ in attempts():
            existing = release(pages(repo, "releases"))
            if existing:
                break
        require(existing and existing["draft"] is True, "could not confirm release draft")
        pending = missing(existing)
    if pending:
        # upload resolves the tag itself. Confirm it sees the same draft first.
        for _ in attempts():
            try:
                view = json.loads(gh("release", "view", tag, "-R", repo, "--json",
                                     "databaseId,tagName,isDraft,isPrerelease"))
            except subprocess.CalledProcessError:
                continue
            require(view["databaseId"] == existing["id"] and view["tagName"] == tag
                    and view["isDraft"] is True and view["isPrerelease"] is preview, "draft changed")
            break
        else:
            raise ValueError("could not confirm release draft for upload")
        verify_tag()
        gh("release", "upload", tag, "-R", repo, *(str(root / name) for name in pending))
    for _ in attempts():
        draft = release(pages(repo, "releases"))
        if draft is None:
            continue
        require(draft["id"] == existing["id"] and draft["draft"] is True
                and draft["author"]["id"] == existing["author"]["id"], "draft changed")
        # Recompute promotion from a complete scan after any visibility delay.
        records = list(pages(repo, "releases"))
        current = release(records)
        if current is None:
            continue
        require(current == draft, "release changed before publication")
        if not missing(draft):
            break
    else:
        raise ValueError("could not confirm release draft or draft asset set incomplete")
    latest = not preview and all(target > key for key, _ in stable_releases(records))
    verify_tag()
    published = api(f"releases/{draft['id']}", "-X", "PATCH", "-F", "draft=false", "-f", "tag_name=" + tag, "-f",
                    "make_latest=" + ("true" if latest else "false"))
    require(published["draft"] is False and published["tag_name"] == tag and published["id"] == draft["id"]
            and published["prerelease"] is preview, "unexpected publication result")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    operations = parser.add_subparsers(dest="operation", required=True)
    operations.add_parser("metadata")
    verify_cmd = operations.add_parser("verify-run")
    verify_cmd.add_argument("run_id")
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
    if args.operation == "verify-run":
        resolved = verify_run(args.run_id, os.environ["GH_REPO"], os.environ)
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            for key, value in resolved.items():
                print(f"{key}={value}", file=output)
        print(f"Verified run {args.run_id}: {resolved}")
        return
    assemble = args.operation == "assemble"
    files = bundle(args.directory, args.version, args.previous, build=assemble)
    if not assemble:
        require(os.environ["TAG"] == "v" + args.version, "tag/version mismatch")
        commit = os.environ.get("COMMIT_SHA") or os.environ["GITHUB_SHA"]
        publish(args.directory, os.environ["TAG"], commit, files, os.environ["GH_REPO"],
                from_branch=os.environ.get("GITHUB_REF_TYPE") == "branch" and not os.environ.get("COMMIT_SHA"))


if __name__ == "__main__":
    main()
