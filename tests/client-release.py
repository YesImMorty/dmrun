"""Exercise the workflow against disposable archives and a paginated local GitHub double."""

import hashlib
import io
import json
import os
from pathlib import Path
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import client_release as release

VERSION = "1.2.3"
TAG = "v" + VERSION
PREVIOUS = "v1.2.2"
SHA = "1" * 40
TAG_OBJ = "a" * 40


class Assets(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.bin = {"windows": b"Windows portable", "linux": b"Linux portable"}
        for file in ["DMRun-Client-Setup-x86_64.exe", "dmrun-client-linux-x86_64-installer.run",
                     "dmrun-client_1.2.3_amd64.deb", "dmrun-client-1.2.3-1.x86_64.rpm"]:
            (self.root / file).write_bytes(file.encode())
        self.windows_archive()
        self.linux_archive()

    @staticmethod
    def inventory(platform, name, payload, *, stale=None):
        size = len(payload)
        sha = hashlib.sha256(payload).hexdigest()
        manifest = {
            "version": VERSION, "platform": platform, "arch": "x86_64",
            "binary_path": name, "binary_size_bytes": size,
            "files": [{"path": name, "size_bytes": size, "sha256": "0" * 64 if stale == "files" else sha}],
        }
        if stale == "version":
            manifest["version"] = "1.2.2"
        raw = json.dumps(manifest).encode()
        sums = "SHA256SUMS.txt" if platform == "windows" else "SHA256SUMS"
        lines = f"{sha}  {name}\n{hashlib.sha256(raw).hexdigest()}  manifest.json\n"
        return {"manifest.json": raw, sums: lines.encode() if stale != "checksums" else b"stale\n"}

    def windows_archive(self, *, name="dmrun-client.exe", data=None, symlink=False, stale=None):
        with zipfile.ZipFile(self.root / release.WINDOWS, "w") as package:
            item = zipfile.ZipInfo(name)
            # .NET on Windows need not record any POSIX file permissions.
            item.create_system = 3 if symlink else 0
            item.external_attr = ((stat.S_IFLNK | 0o777) << 16) if symlink else 0x20
            payload = self.bin["windows"] if data is None else data
            package.writestr(item, payload)
            for path, value in self.inventory("windows", name, payload, stale=stale).items():
                package.writestr(path, value)

    def linux_archive(self, *, mode=0o755, data=None, paths=("./bin/dmrun-client",), stale=None):
        with tarfile.open(self.root / release.LINUX, "w:gz") as tar:
            payload = self.bin["linux"] if data is None else data
            for path in paths:
                info = tarfile.TarInfo(path)
                info.size = len(payload)
                info.mode = mode
                tar.addfile(info, io.BytesIO(payload))
            inventory = self.inventory("linux", "bin/dmrun-client", payload, stale=stale)
            for path, value in inventory.items():
                info = tarfile.TarInfo("./" + path)
                info.size = len(value)
                tar.addfile(info, io.BytesIO(value))

    def delta(self, platform="linux", target=None):
        name = f"dmrun-client-{platform}-x86_64-1.2.2-to-1.2.3.dmrpatch"
        target = target or self.bin[platform]
        src, dst = hashlib.sha256(b"old"), hashlib.sha256(target)
        header = struct.pack("<8sB3xQQ32s32sQQQ", b"DMRP0001", 2, 3, len(target), src.digest(),
                             dst.digest(), 1, 1, 1)
        raw = header + b"abc"
        (self.root / name).write_bytes(raw)
        meta = {
            "platform": platform, "arch": "x86_64", "from_version": "1.2.2", "to_version": VERSION,
            "filename": name, "from_sha256": src.hexdigest(), "to_sha256": dst.hexdigest(),
            "patch_sha256": hashlib.sha256(raw).hexdigest(), "size": len(raw), "format": "dmrpatch-v1",
            "codec": "brotli",
        }
        (self.root / (name + ".json")).write_text(json.dumps(meta))
        return name

    def assemble(self, prev=PREVIOUS, build=True):
        return release.bundle(self.root, VERSION, prev, build=build)


class Manifest(Assets):
    def test_rejects_stale_inner_inventory_before_publishing_outer_checksums(self):
        for build in (self.linux_archive, self.windows_archive):
            for stale in ("checksums", "files", "version"):
                with self.subTest(platform=build.__name__, stale=stale):
                    build(stale=stale)
                    with self.assertRaisesRegex(ValueError, "stale|wrong"):
                        self.assemble("")
                    self.assertFalse((self.root / release.SUMS).exists())
            build()

    def test_both_deltas_are_checksummed_and_match_the_portable_clients(self):
        self.delta()
        self.delta("windows")
        files = self.assemble()
        self.assertEqual(self.assemble(build=False), files)
        items = json.loads((self.root / release.DELTAS).read_bytes())["deltas"]
        self.assertEqual([d["platform"] for d in items], ["windows", "linux"])
        listed = dict(line.split("  ")[::-1] for line in (self.root / release.SUMS).read_text().splitlines())
        self.assertEqual(listed, {n: digest for n, (_, digest) in files.items() if n != release.SUMS})

    def test_full_only_has_no_leftover_manifest(self):
        files = self.assemble("")
        self.assertEqual(len(files), 7)
        self.assertNotIn(release.DELTAS, files)
        (self.root / release.DELTAS).write_text("{}")
        with self.assertRaisesRegex(ValueError, "unexpected"):
            self.assemble("", False)

    def test_first_release_needs_a_nonempty_regular_windows_client(self):
        for changes in (dict(name="README"), dict(data=b""), dict(symlink=True)):
            with self.subTest(changes=changes):
                self.windows_archive(**changes)
                with self.assertRaisesRegex(ValueError, "Windows client"):
                    self.assemble("")
                self.assertFalse((self.root / release.SUMS).exists())

    def test_full_only_linux_client_must_be_unique_nonempty_and_executable(self):
        for changes in (dict(mode=0o644), dict(data=b""), dict(paths=("./README",)),
                        dict(paths=("./bin/dmrun-client", "bin/dmrun-client"))):
            with self.subTest(changes=changes):
                self.linux_archive(**changes)
                with self.assertRaisesRegex(ValueError, "Linux client"):
                    self.assemble("")
                self.assertFalse((self.root / release.SUMS).exists())

    def test_a_valid_delta_does_not_skip_the_other_platform(self):
        self.delta("linux")
        self.windows_archive(data=b"")
        with self.assertRaisesRegex(ValueError, "Windows client"):
            self.assemble()
        self.assertFalse((self.root / release.DELTAS).exists())

    def test_previous_uppercase_tag_still_matches_unprefixed_delta_names(self):
        self.linux_archive(paths=("bin/dmrun-client",))
        self.delta("linux")
        self.delta("windows")
        self.assertEqual(self.assemble("V1.2.2"), self.assemble("V1.2.2", False))

    def test_mismatched_patch_or_sidecar_stops_assembly(self):
        name = self.delta()
        side = self.root / (name + ".json")
        data = json.loads(side.read_bytes())
        for key in ("arch", "codec", "from_sha256", "to_sha256", "to_version", "filename", "patch_sha256", "size"):
            with self.subTest(key=key):
                side.write_text(json.dumps(dict(data, **{key: "unexpected"})))
                with self.assertRaises(ValueError):
                    self.assemble()
        side.write_text(json.dumps(data))
        with self.assertRaisesRegex(ValueError, "previous release"):
            self.assemble("")
        with self.assertRaisesRegex(ValueError, "unpaired"):
            self.assemble("v1.2.1")
        (self.root / name).unlink()
        with self.assertRaisesRegex(ValueError, "unpaired"):
            self.assemble()
        self.assertFalse((self.root / release.SUMS).exists())

    def test_wrong_portable_target_rejected_even_if_patch_header_and_metadata_agree(self):
        self.delta("windows", b"wrong target")
        with self.assertRaisesRegex(ValueError, "differs from"):
            self.assemble()

    def test_orphan_delta_and_missing_installer_are_rejected(self):
        file = self.root / self.delta()
        (self.root / (file.name + ".json")).unlink()
        with self.assertRaisesRegex(ValueError, "unexpected"):
            self.assemble()
        file.unlink()
        (self.root / release.LINUX).unlink()
        with self.assertRaisesRegex(ValueError, "missing payload"):
            self.assemble()

    def test_asset_change_between_build_and_publish_is_rejected(self):
        self.assemble()
        self.windows_archive(data=b"different")
        with self.assertRaisesRegex(ValueError, "changed manifest"):
            self.assemble(build=False)


@unittest.skipUnless(os.getenv("DMRUN_TEST_DELTA"), "run the native release gate to exercise the Rust codec")
class RealDelta(Assets):
    def test_apply_and_assemble_for_both_platforms(self):
        exe = Path(os.environ["DMRUN_TEST_DELTA"]).resolve(strict=True)
        with tempfile.TemporaryDirectory() as scratch:
            for platform, codec in (("windows", "deflate"), ("linux", "brotli")):
                old = Path(scratch, "source")
                new = Path(scratch, "destination")
                old.write_bytes(b"old " + platform.encode())
                new.write_bytes(self.bin[platform])
                name = f"dmrun-client-{platform}-x86_64-1.2.2-to-1.2.3.dmrpatch"
                delta = self.root / name
                result = subprocess.check_output([exe, "create", old, new, delta, "--codec", codec])
                meta = dict(json.loads(result), platform=platform, arch="x86_64",
                            from_version="1.2.2", to_version=VERSION, filename=name)
                (self.root / (name + ".json")).write_text(json.dumps(meta))
                applied = Path(scratch, platform)
                subprocess.check_output([exe, "apply", old, delta, applied])
                self.assertEqual(applied.read_bytes(), new.read_bytes())
        self.assertEqual(self.assemble(), self.assemble(build=False))


class Metadata(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        manifest = self.root / "native-client" / "Cargo.toml"
        manifest.parent.mkdir()
        manifest.write_text('[workspace]\n[package]\nversion = "1.2.3"\n[dependencies]\nother = "3.4.5"\n')
        self.env = dict(GITHUB_REF_TYPE="branch", GITHUB_REF_NAME="main", INPUT_PREV_TAG="none",
                        GITHUB_REPOSITORY="local/example", DEFAULT_BRANCH="main", TRUSTED_RUNNER_READY="1")
        self.git("init", "-q", "--template=", "--object-format=sha1")
        self.env["GITHUB_SHA"] = self.commit()
        no_api = patch.object(release, "gh", side_effect=AssertionError("unexpected API request"))
        no_api.start()
        self.addCleanup(no_api.stop)

    def git(self, *args):
        env = {key: val for key, val in os.environ.items() if not key.startswith("GIT_")}
        env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1")
        return subprocess.check_output(["git", "-c", "core.hooksPath=/dev/null", "-c", "user.name=Local QA",
                                        "-c", "user.email=qa@example.invalid", *args],
                                       cwd=self.root, env=env, text=True).strip()

    def commit(self):
        self.git("commit", "--allow-empty", "-qm", "test revision")
        return self.git("rev-parse", "HEAD")

    def check(self, **changes):
        return release.metadata(self.root, dict(self.env, **changes))

    def test_rehearsal_does_not_require_trusted_runner_or_publish_permission(self):
        expected = dict(tag=TAG, version=VERSION, previous_tag="", publish_release="false", run_trusted="false")
        self.assertEqual(self.check(INPUT_PUBLISH="false", TRUSTED_RUNNER_READY="", GITHUB_REF_NAME="try"), expected)

    def test_publication_requires_matching_source_and_enables_trusted_runner_when_ready(self):
        self.assertEqual(self.check()["publish_release"], "true")
        self.assertEqual(self.check()["run_trusted"], "true")
        hosted = self.check(TRUSTED_RUNNER_READY="")
        self.assertEqual(hosted["publish_release"], "true")
        self.assertEqual(hosted["run_trusted"], "false")
        for changes in [dict(INPUT_PUBLISH="yes"),
                        dict(GITHUB_REF_NAME="other"), dict(INPUT_TAG=PREVIOUS),
                        dict(GITHUB_REF_TYPE="tag", GITHUB_REF_NAME=PREVIOUS),
                        dict(GITHUB_REF_TYPE="tag", GITHUB_REF_NAME=TAG)]:
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                self.check(**changes)

    def test_existing_annotated_tag_must_still_point_to_tested_commit(self):
        self.git("tag", "-a", TAG, "-m", "test release notes")
        self.assertEqual(self.check(GITHUB_REF_TYPE="tag", GITHUB_REF_NAME=TAG)["tag"], TAG)
        with self.assertRaisesRegex(ValueError, "different revision"):
            self.check(GITHUB_SHA=self.commit())

    def test_cli_outputs_only_resolved_fields(self):
        scratch = self.root / "release.env"
        env = dict(self.env, PATH=os.environ["PATH"], GITHUB_OUTPUT=str(scratch), INPUT_PUBLISH="false")
        subprocess.run([sys.executable, "-B", release.__file__, "metadata"], cwd=self.root,
                       env=env, check=True, stdout=subprocess.PIPE)
        self.assertEqual(scratch.read_text().splitlines(),
                         ["tag=" + TAG, "version=" + VERSION, "previous_tag=", "publish_release=false",
                          "run_trusted=false"])


class Publication(Assets):
    def setUp(self):
        super().setUp()
        self.files = self.assemble("")
        self.record = None
        self.latest = None
        self.history = [dict(tag_name="unrelated", draft=False, prerelease=False)]
        self.release_tag = TAG
        self.tag = SHA
        self.assets = {}
        self.log = []
        self.change = None
        sleeper = patch.object(release.time, "sleep")
        self.sleep = sleeper.start()
        self.addCleanup(sleeper.stop)
        fake = patch.object(release, "gh", side_effect=self.respond)
        fake.start()
        self.addCleanup(fake.stop)

    def publish(self, *, from_branch=False):
        release.publish(self.root, self.release_tag, SHA, self.files, "local/example", from_branch=from_branch)

    def respond(self, *args):
        self.assertNotIn("--clobber", args)
        if args[0] == "release":
            self.assertEqual(args[2:5], (self.release_tag, "-R", "local/example"))
            if args[1] == "view":
                self.assertEqual(args[5:], ("--json", "databaseId,tagName,isDraft,isPrerelease"))
                return json.dumps(dict(databaseId=self.record["id"], tagName=self.record["tag_name"],
                                       isDraft=self.record["draft"], isPrerelease=self.record["prerelease"]))
            self.log.append(args[1])
            if args[1] == "create":
                self.assertIsNone(self.record)
                self.assertIn("--draft", args)
                self.assertIn("--verify-tag", args)
                self.assertNotIn("--target", args)
                if self.tag == TAG_OBJ:
                    self.assertEqual(args[args.index("--notes") + 1], "existing notes")
                self.record = {"id": 37, "author": {"id": 9}, "draft": True, "tag_name": self.release_tag,
                               "prerelease": "--prerelease" in args}
            else:
                self.assertTrue(self.record["draft"])
                self.assertEqual(args[1], "upload")
                for file in map(Path, args[5:]):
                    self.assertNotIn(file.name, self.assets)
                    size, checksum = release.fingerprint(file)
                    self.assets[file.name] = {"name": file.name, "size": size, "digest": "sha256:" + checksum,
                                              "state": "uploaded"}
                if self.change:
                    self.change()
            return ""
        self.assertEqual(args[0], "api")
        endpoint = args[1].removeprefix("repos/local/example/")
        if endpoint == "git/refs":
            self.assertEqual(args[2:], ("-X", "POST", "-f", "ref=refs/tags/" + self.release_tag, "-f", "sha=" + SHA))
            self.assertIsNone(self.tag)
            self.log.append("tag")
            self.tag = SHA
            return "{}"
        if endpoint == "git/matching-refs/tags/" + self.release_tag:
            matches = [{"ref": "refs/tags/" + self.release_tag + "0", "object": {"type": "commit", "sha": "0" * 40}}]
            if self.tag:
                kind = "tag" if self.tag == TAG_OBJ else "commit"
                matches.append({"ref": "refs/tags/" + self.release_tag, "object": {"type": kind, "sha": self.tag}})
            return json.dumps(matches)
        if endpoint == "git/tags/" + TAG_OBJ:
            return json.dumps({"message": "existing notes-----BEGIN PGP SIGNATURE-----\nstub\n-----END PGP SIGNATURE-----\n",
                               "object": {"type": "commit", "sha": SHA}})
        if endpoint == "releases/37":
            self.assertEqual(args[2:-1], ("-X", "PATCH", "-F", "draft=false", "-f",
                                          "tag_name=" + self.release_tag, "-f"))
            self.assertIn(args[-1], ("make_latest=true", "make_latest=false"))
            self.latest = args[-1] == "make_latest=true"
            self.assertTrue(self.record["draft"])
            self.assertEqual(set(self.assets), set(self.files))
            self.log.append("publish")
            self.record["draft"] = False
            return json.dumps(self.record)
        self.assertEqual(args[2:], ("--paginate", "--slurp"))
        if endpoint == "releases?per_page=100":
            return json.dumps([self.history, [self.record] if self.record else []])
        self.assertEqual(endpoint, "releases/37/assets?per_page=100")
        assets = list(self.assets.values())
        return json.dumps([assets[:2], assets[2:]])

    def test_delayed_maintenance_build_does_not_supersede_newer_stable(self):
        self.history.append(dict(tag_name="v1.10.0", draft=False, prerelease=False))
        self.publish()
        self.assertFalse(self.latest)

    def test_uppercase_legacy_tag_prevents_rollback_and_preserves_download_spelling(self):
        self.history.append(dict(tag_name="V1.10.0", draft=False, prerelease=False))
        self.publish()
        self.assertFalse(self.latest)
        for requested in ("", "V1.10.0"):
            self.assertEqual(release.previous_tag("1.11.0", requested, "local/example"), "V1.10.0")

    def test_late_release_during_upload_changes_the_promotion_decision(self):
        self.change = lambda: self.history.append(dict(tag_name="v1.2.4", draft=False, prerelease=False))
        self.publish()
        self.assertFalse(self.latest)

    def test_prerelease_tag_uses_preview_channel_even_without_any_other_builds(self):
        self.release_tag = "v1.2.3-rc.1"
        self.publish()
        self.assertTrue(self.record["prerelease"])
        self.assertFalse(self.latest)
        self.log.clear()
        self.publish()
        self.assertEqual(self.log, [])

    def test_equal_version_with_other_build_metadata_is_not_newer(self):
        self.history.append(dict(tag_name="v1.2.3+old", draft=False, prerelease=False))
        self.publish()
        self.assertFalse(self.latest)

    def test_preview_or_draft_does_not_block_newer_stable(self):
        self.history.extend([dict(tag_name="v2.0.0-rc.1", draft=False, prerelease=True),
                             dict(tag_name="v3.0.0", draft=True, prerelease=False),
                             dict(tag_name="v1.1.9", draft=False, prerelease=False)])
        self.publish()
        self.assertTrue(self.latest)

    def test_manual_switch_to_preview_leaves_draft_untouched(self):
        self.change = lambda: self.record.update(prerelease=True)
        with self.assertRaisesRegex(ValueError, "channel"):
            self.publish()
        self.assertTrue(self.record["draft"])
        self.log.clear()
        with self.assertRaisesRegex(ValueError, "channel"):
            self.publish()
        self.assertEqual(self.log, [])

    def test_previous_auto_is_highest_older_stable_and_manual_must_be_older(self):
        self.history.extend([dict(tag_name="v1.10.0", draft=False, prerelease=False),
                             dict(tag_name="v1.2.3", draft=False, prerelease=False),
                             dict(tag_name="v1.2.2", draft=False, prerelease=True),
                             dict(tag_name="v1.2.1", draft=True, prerelease=False),
                             dict(tag_name="v1.1.10", draft=False, prerelease=False),
                             dict(tag_name="v1.1.9", draft=False, prerelease=False)])
        self.assertEqual(release.previous_tag(VERSION, "", "local/example"), "v1.1.10")
        self.assertEqual(release.previous_tag(VERSION, "none", "local/example"), "")
        self.assertEqual(release.previous_tag(VERSION, "v1.2.3-rc.2", "local/example"), "v1.2.3-rc.2")
        for prev in ("-p", "v01.2.3", "v1.2.3+old", "v1.2.4", "v1.2.3", "v1.2.3-rc.02"):
            with self.subTest(prev=prev), self.assertRaises(ValueError):
                release.previous_tag(VERSION, prev, "local/example")

    def test_semantic_version_order_does_not_sort_numbers_as_strings(self):
        ordered = ["1.2.3-rc.1", "1.2.3-rc.2", "1.2.3-rc.11", "1.2.3-rc.beta", "1.2.3", "1.10.0"]
        for lower, higher in zip(ordered, ordered[1:]):
            self.assertLess(release.version_key(lower), release.version_key(higher))
        self.assertEqual(release.version_key("1.2.3"), release.version_key("1.2.3+build-9"))

    def test_missing_tag_is_pinned_before_draft_and_rerun_is_idempotent(self):
        self.tag = None
        self.publish(from_branch=True)
        self.assertEqual(self.log, ["tag", "create", "upload", "publish"])
        self.log.clear()
        self.publish()
        self.assertEqual(self.log, [])

    def test_annotated_tag_uses_its_commit_and_unsigned_notes(self):
        self.tag = TAG_OBJ
        self.publish()
        self.assertEqual(self.log, ["create", "upload", "publish"])

    def test_tag_run_does_not_recreate_a_deleted_tag(self):
        self.tag = None
        with self.assertRaisesRegex(ValueError, "missing or ambiguous"):
            self.publish()
        self.assertEqual(self.log, [])

    def test_different_commit_is_never_published(self):
        self.tag = "0" * 40
        with self.assertRaisesRegex(ValueError, "tested commit"):
            self.publish()
        self.assertEqual(self.log, [])

    def test_delayed_reads_never_repeat_writes(self):
        delays = ["create", "create", "view", "upload", "assets"]

        def delayed(*args):
            if delays and self.log and args[1].endswith("/releases?per_page=100") and self.log[-1] == delays[0]:
                delays.pop(0)
                return "[[]]"
            if delays and args[:2] == ("release", "view") and delays[0] == "view":
                delays.pop(0)
                raise subprocess.CalledProcessError(1, args)
            if delays and args[1].endswith("/assets?per_page=100") and delays[0] == "assets":
                delays.pop(0)
                return "[[]]"
            return self.respond(*args)

        release.gh.side_effect = delayed
        self.publish()
        self.assertEqual(delays, [])
        self.assertEqual(self.log, ["create", "upload", "publish"])

    def test_invisible_draft_times_out_without_recreating(self):
        def invisible(*args):
            if args[1].endswith("/releases?per_page=100"):
                return "[[]]"
            return self.respond(*args)

        release.gh.side_effect = invisible
        with self.assertRaisesRegex(ValueError, "could not confirm"):
            self.publish()
        self.assertLessEqual(self.sleep.call_count, 10)
        self.assertEqual(self.log, ["create"])

    def test_recent_draft_becomes_visible_before_create(self):
        self.record = dict(id=37, author={"id": 9}, tag_name=TAG, draft=True, prerelease=False)

        def stale(*args):
            if args[1].endswith("/releases?per_page=100") and not self.sleep.called:
                return "[[]]"
            return self.respond(*args)

        release.gh.side_effect = stale
        self.publish()
        self.assertEqual(self.log, ["upload", "publish"])

    def test_lost_upload_response_does_not_retry_write(self):
        def interrupted(*args):
            response = self.respond(*args)
            if args[:2] == ("release", "upload"):
                raise subprocess.CalledProcessError(1, args)
            return response

        release.gh.side_effect = interrupted
        with self.assertRaises(subprocess.CalledProcessError):
            self.publish()
        self.assertEqual(self.log, ["create", "upload"])
        self.publish()
        self.assertEqual(self.log, ["create", "upload", "publish"])

    def test_wrong_draft_resolved_by_upload_lookup_is_rejected(self):
        def redirected(*args):
            if args[:2] == ("release", "view"):
                return json.dumps(dict(databaseId=38, tagName=TAG, isDraft=True, isPrerelease=False))
            return self.respond(*args)

        release.gh.side_effect = redirected
        with self.assertRaisesRegex(ValueError, "draft changed"):
            self.publish()
        self.assertEqual(self.log, ["create"])

    def test_changed_author_during_upload_is_rejected(self):
        self.change = lambda: self.record["author"].update(id=10)
        with self.assertRaisesRegex(ValueError, "draft changed"):
            self.publish()
        self.assertEqual(self.log, ["create", "upload"])

    def test_changed_tag_during_upload_leaves_a_draft(self):
        self.change = lambda: setattr(self, "tag", "0" * 40)
        with self.assertRaisesRegex(ValueError, "tested commit"):
            self.publish()
        self.assertTrue(self.record["draft"])
        self.assertNotIn("publish", self.log)

    def test_final_history_scan_precedes_tag_and_asset_checks(self):
        original = self.respond
        for change, message in (("tag", "tested commit"), ("asset", "unverified remote asset")):
            with self.subTest(change=change):
                self.tag, self.record, self.assets, self.log = SHA, None, {}, []
                after_upload = 0

                def during_scan(*args):
                    nonlocal after_upload
                    if args[1].endswith("/releases?per_page=100") and "upload" in self.log:
                        after_upload += 1
                        if after_upload == 2:
                            if change == "tag":
                                self.tag = "0" * 40
                            else:
                                self.assets[release.LINUX]["digest"] = None
                    return original(*args)

                release.gh.side_effect = during_scan
                with self.assertRaisesRegex(ValueError, message):
                    self.publish()
                self.assertTrue(self.record["draft"])
                self.assertNotIn("publish", self.log)

    def test_missing_upload_can_resume_without_replacing_any_assets(self):
        self.change = lambda: self.assets.pop(release.WINDOWS)
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.publish()
        self.assertTrue(self.record["draft"])
        self.change = None
        self.log.clear()
        self.publish()
        self.assertEqual(self.log, ["upload", "publish"])

    def test_published_assets_are_immutable_and_stale_delta_blocks_draft(self):
        self.publish()
        self.log.clear()
        self.assets.pop(release.SUMS)
        with self.assertRaisesRegex(ValueError, "cannot add"):
            self.publish()
        self.record["draft"] = True
        self.assets["delta.dmrpatch.json"] = {"name": "delta.dmrpatch.json"}
        with self.assertRaisesRegex(ValueError, "unexpected remote asset"):
            self.publish()
        self.assertEqual(self.log, [])

    def test_changed_or_unverified_remote_payload_is_not_replaced(self):
        self.publish()
        self.log.clear()
        for digest in ("sha256:" + "0" * 64, None):
            self.assets[release.LINUX]["digest"] = digest
            with self.assertRaisesRegex(ValueError, "unverified remote asset"):
                self.publish()
        self.assertEqual(self.log, [])


class VerifyRun(unittest.TestCase):
    def setUp(self):
        self.run_record = {
            "path": ".github/workflows/release-client.yml",
            "head_branch": TAG,
            "head_sha": SHA,
        }
        self.jobs = [
            {"name": "Resolve version and required release checks", "conclusion": "success"},
            {"name": "checks / Full runtime, workspace and deployment checks", "conclusion": "success"},
            {"name": "checks / Native library, protocol, live view and shader checks", "conclusion": "success"},
            {"name": "checks / Interpreter, bytecode and Cranelift parity", "conclusion": "success"},
            {"name": "checks / Web, shell, Studio, CF Hub, extension and registry", "conclusion": "success"},
            {"name": "Prepare verified frontend bundles", "conclusion": "success"},
            {"name": "Stock 516.1689, 32-bit rust-g and discrete GPU", "conclusion": "skipped"},
            {"name": "Build & package Windows x86_64", "conclusion": "success"},
            {"name": "Build & package Linux x86_64", "conclusion": "success"},
            {"name": "Assemble checksums, deltas.json & publish GitHub Release", "conclusion": "failure"},
        ]
        self.tag_target = SHA
        fake = patch.object(release, "gh", side_effect=self.respond)
        fake.start()
        self.addCleanup(fake.stop)

    def respond(self, *args):
        self.assertEqual(args[0], "api")
        endpoint = args[1].removeprefix("repos/local/example/")
        if endpoint == "actions/runs/42":
            return json.dumps(self.run_record)
        if endpoint == "actions/runs/42/jobs?per_page=100":
            return json.dumps([{"jobs": self.jobs}])
        if endpoint == "git/matching-refs/tags/" + TAG:
            return json.dumps([{"ref": "refs/tags/" + TAG, "object": {"type": "tag", "sha": TAG_OBJ}}])
        if endpoint == "git/tags/" + TAG_OBJ:
            return json.dumps({"message": "notes", "object": {"type": "commit", "sha": self.tag_target}})
        if endpoint == "releases?per_page=100":
            return json.dumps([[dict(tag_name=PREVIOUS, draft=False, prerelease=False)]])
        raise AssertionError(f"unexpected gh call: {args}")

    def test_accepts_verified_run_where_only_publish_failed(self):
        resolved = release.verify_run("42", "local/example", {})
        self.assertEqual(resolved, dict(tag=TAG, version=VERSION, previous_tag=PREVIOUS, commit_sha=SHA))

    def test_rejects_wrong_workflow_failed_job_or_mismatched_tag(self):
        self.run_record["path"] = ".github/workflows/ci.yml"
        with self.assertRaisesRegex(ValueError, "release-client.yml"):
            release.verify_run("42", "local/example", {})
        self.run_record["path"] = ".github/workflows/release-client.yml"

        self.tag_target = "0" * 40
        with self.assertRaisesRegex(ValueError, "not run 42 commit"):
            release.verify_run("42", "local/example", {})
        self.tag_target = SHA

        self.jobs[1]["conclusion"] = "failure"
        with self.assertRaisesRegex(ValueError, "check job did not succeed"):
            release.verify_run("42", "local/example", {})
        self.jobs[1]["conclusion"] = "success"

        with self.assertRaisesRegex(ValueError, "trusted job did not succeed"):
            release.verify_run("42", "local/example", {"TRUSTED_RUNNER_READY": "1"})


if __name__ == "__main__":
    unittest.main()
