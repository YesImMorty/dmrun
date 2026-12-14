"""Offline fault injection for save migration. No engine or live data needed."""

import importlib.util
import json
import os
import struct
import subprocess
from pathlib import Path
import tempfile
import time
import unittest
from unittest.mock import patch

script = Path(__file__).resolve().parents[2] / "tools/migrate-savefiles.py"
spec = importlib.util.spec_from_file_location("migration_tool", script)
migration = importlib.util.module_from_spec(spec)
spec.loader.exec_module(migration)


class TestMigration(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        base = Path(tmp.name).resolve()
        self.src = base / "src"
        self.dst = base / "dst"
        self.backup = base / "backup"
        self.manifest = base / "manifest.json"
        self.src.mkdir()
        self.binary = migration._build_synthetic_byond_516_sav()
        self.converted = migration.MARKER + b'\nname = "sample"\n'
        (self.src / "a.sav").write_bytes(self.binary)
        (self.src / "b.sav").write_bytes(b"")
        # Exercise the file transaction independently of the decoder, which
        # has a separate, real-engine self-test in the same verification phase.
        converter = patch.object(migration, "convert_one_savefile", return_value=(self.converted, "passed"))
        self.convert = converter.start()
        self.addCleanup(converter.stop)

    def migrate(self, **kwargs):
        return migration.migrate_directory(
            self.src, self.dst, Path("unused"), self.backup, self.manifest, **kwargs
        )

    def test_cross_verified_requires_a_complete_stock_comparison(self):
        with self.assertRaisesRegex(ValueError, "supplied together"):
            self.migrate(dm=Path("dm"))
        sdk = dict(dm=Path("dm"), dd=Path("dd"), dry_run=True)
        self.assertTrue(self.migrate(**sdk)["byond_cross_verified"])
        self.convert.side_effect = ValueError("stock mismatch")
        self.assertFalse(self.migrate(**sdk, keep_binary_on_unsupported=True)["byond_cross_verified"])
        (self.src / "a.sav").unlink()
        self.assertFalse(self.migrate(**sdk)["byond_cross_verified"])

    def test_mixed_case_files_and_orphaned_sidecars_are_accounted_for(self):
        (self.src / "a.sav").rename(self.src / "a.SAV")
        side = self.src / "deleted.SAV.dmrun-sidecar"
        side.write_bytes(b"progress")
        report = migration.scan_savefiles(self.src)
        self.assertEqual(report["total_files"], 2)
        self.assertEqual(report["sidecars"], [side.name])
        with self.assertRaisesRegex(ValueError, "sidecar"):
            self.migrate(dry_run=True)
        side.unlink()
        self.assertEqual(self.migrate()["summary"]["converted"], 1)
        migration.rollback_from_manifest(self.manifest, self.dst)
        self.assertEqual((self.dst / "a.SAV").read_bytes(), self.binary)

    def test_dry_run_detects_existing_destination_and_empty_input(self):
        self.dst.mkdir()
        (self.dst / "a.sav").write_bytes(b"newer")
        with self.assertRaisesRegex(FileExistsError, "destination already exists"):
            self.migrate(dry_run=True)
        for file in self.src.iterdir():
            file.unlink()
        with self.assertRaisesRegex(ValueError, "no source savefiles"):
            self.migrate()
        self.assertFalse(self.manifest.exists())

    @unittest.skipUnless(os.name == "posix", "requires symlink permissions")
    def test_source_links_do_not_silently_skip_saves(self):
        link = self.src / "alias.SAV"
        link.symlink_to("a.sav")
        with self.assertRaisesRegex(ValueError, "regular source"):
            self.migrate()
        link.unlink()
        link.symlink_to(self.src, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "indirect save directory"):
            self.migrate()
        self.assertFalse(self.manifest.exists())

    def test_no_implicit_unsandboxed_fallback(self):
        with patch.object(migration.shutil, "which", return_value=None), patch.object(migration.subprocess, "run") as run:
            with self.assertRaisesRegex(FileNotFoundError, "bubblewrap missing"):
                migration.run_tool(Path("unused"), [], self.src, True, False)
            run.assert_not_called()

    @unittest.skipUnless(os.name == "posix", "requires symlink permissions")
    def test_redirected_roots_and_manifest_never_overwrite_other_generations(self):
        unrelated = self.src.parent / "prior.SAV"
        unrelated.write_bytes(b"previous")
        self.manifest.symlink_to(unrelated)
        with self.assertRaisesRegex(ValueError, "redirected output"):
            self.migrate(overwrite=True)
        self.assertEqual(unrelated.read_bytes(), b"previous")
        self.manifest.unlink()
        self.dst.symlink_to(self.src, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "redirected output"):
            self.migrate(overwrite=True)
        self.dst.unlink()
        self.migrate()
        redirect = self.src.parent / "redirect"
        redirect.symlink_to(self.dst, target_is_directory=True)
        with self.assertRaisesRegex(ValueError, "redirected output"):
            migration.rollback_from_manifest(self.manifest, redirect)
        self.assertEqual((self.dst / "a.sav").read_bytes(), self.converted)

    def test_interrupted_publish_has_a_complete_set_of_backups(self):
        write = migration.atomic_write_bytes

        def interrupt(path, data, **options):
            if path == self.dst / "b.sav":
                raise OSError("simulated interrupted write")
            write(path, data, **options)

        with patch.object(migration, "atomic_write_bytes", side_effect=interrupt):
            with self.assertRaisesRegex(OSError, "interrupted write"):
                self.migrate()
        plan = json.loads(self.manifest.read_bytes())
        self.assertEqual(plan["phase"], "prepared")
        self.assertEqual(len(plan["files"]), 2)
        self.assertEqual((self.dst / "a.sav").read_bytes(), self.converted)
        self.assertFalse((self.dst / "b.sav").exists())
        report = migration.rollback_from_manifest(self.manifest, self.dst)
        self.assertEqual(report["restored_count"], 2)
        self.assertEqual((self.dst / "a.sav").read_bytes(), self.binary)
        self.assertEqual((self.dst / "b.sav").read_bytes(), b"")

    def test_overwrite_cannot_use_player_data_as_the_manifest(self):
        # An empty save is enough to reach publication without any decoder.
        (self.src / "a.sav").unlink()
        for path, data in (
            (self.src / "preferences.json", b'{"version":52,"character1":{"name":"keep"}}'),
            (self.src.parent / "notes", b"keep this unrelated file"),
            (self.src.parent / "archive", b"\\xff\\x00"),
            (self.src.parent / "array.json", b"[]"),
        ):
            with self.subTest(path=path.name):
                path.write_bytes(data)
                self.manifest = path
                for dry_run in (True, False):
                    with self.assertRaisesRegex(FileExistsError, "manifest"):
                        self.migrate(overwrite=True, dry_run=dry_run)
                    self.assertEqual(path.read_bytes(), data)
                    self.assertFalse(self.dst.exists() or self.backup.exists())
        self.convert.assert_not_called()

    def test_overwrite_manifest_only_retries_the_same_batch(self):
        self.migrate()
        original = self.manifest.read_bytes()
        same = json.loads(original)
        for key, other in (
            ("schema", "unknown"), ("phase", "dry_run"), ("dry_run", True),
            ("source_dir", "unrelated"), ("destination_dir", "unrelated"),
            ("backup_dir", "unrelated"), ("summary", {"total": 1}),
            ("files", same["files"][:-1]),
            ("files", [dict(same["files"][0], original_sha256="0" * 64), same["files"][1]]),
        ):
            with self.subTest(key=key):
                data = json.dumps({**same, key: other}).encode()
                self.manifest.write_bytes(data)
                with patch.object(migration, "atomic_write_bytes", wraps=migration.atomic_write_bytes) as write:
                    with self.assertRaisesRegex(FileExistsError, "manifest"):
                        self.migrate(overwrite=True)
                    write.assert_not_called()
                self.assertEqual(self.manifest.read_bytes(), data)
        self.manifest.write_bytes(original)
        self.assertEqual(self.migrate(overwrite=True, dry_run=True)["phase"], "dry_run")
        self.assertEqual(self.manifest.read_bytes(), original)
        self.assertEqual(self.migrate(overwrite=True)["phase"], "complete")

    def assert_no_clobber(self, target, publish):
        write = migration.atomic_write_bytes
        late_data = migration.MARKER + b"\nlevel = 72\n"

        def race(path, data, **options):
            if path == target:
                path.parent.mkdir(parents=True, exist_ok=True)
                with path.open("xb") as f:
                    f.write(late_data)
            write(path, data, **options)

        with patch.object(migration, "atomic_write_bytes", side_effect=race):
            with self.assertRaises(FileExistsError):
                publish()
        self.assertEqual(target.read_bytes(), late_data)
        self.assertFalse(list(target.parent.glob(".dmrun-sav-*")))

    def test_create_only_manifest_appearing_at_publish(self):
        self.assert_no_clobber(self.manifest, lambda: self.migrate(overwrite=True))
        self.assertFalse(self.dst.exists())

    def test_create_only_backup_appearing_at_publish(self):
        self.assert_no_clobber(self.backup / "b.sav", self.migrate)
        self.assertFalse(self.manifest.exists() or self.dst.exists())

    def test_create_only_target_appearing_at_publish(self):
        self.assert_no_clobber(self.dst / "b.sav", lambda: self.migrate(overwrite=True))
        self.assertEqual(json.loads(self.manifest.read_bytes())["phase"], "prepared")

    def test_create_only_target_appearing_at_rollback(self):
        self.migrate()
        restored = self.dst.parent / "recovery"
        self.assert_no_clobber(restored / "b.sav",
                               lambda: migration.rollback_from_manifest(self.manifest, restored))

    def test_retry_never_discards_progress_since_the_last_migration(self):
        plan = self.migrate()
        for phase in ("prepared", "complete"):
            for dry_run in (False, True):
                for rel in ("a.sav", "b.sav"):
                    with self.subTest(phase=phase, dry_run=dry_run, target=rel):
                        self.manifest.write_text(json.dumps(dict(plan, phase=phase)))
                        target = self.dst / rel
                        previous = target.read_bytes()
                        try:
                            target.write_bytes(migration.MARKER + b'\nlevel = 9\n')
                            paths = [self.manifest, *self.src.iterdir(), *self.dst.iterdir(), *self.backup.iterdir()]
                            before = {p: p.read_bytes() for p in paths}
                            with self.assertRaisesRegex(ValueError, "destination changed"):
                                self.migrate(overwrite=True, dry_run=dry_run)
                            self.assertEqual(before, {p: p.read_bytes() for p in paths})
                        finally:
                            target.write_bytes(previous)

    def test_retry_can_resume_a_partial_publish(self):
        plan = self.migrate()
        self.manifest.write_text(json.dumps(dict(plan, phase="prepared")))
        (self.dst / "a.sav").write_bytes(self.binary)
        (self.dst / "b.sav").unlink()
        self.assertEqual(self.migrate(overwrite=True, dry_run=True)["phase"], "dry_run")
        self.assertFalse((self.dst / "b.sav").exists())
        self.assertEqual(self.migrate(overwrite=True)["phase"], "complete")
        self.assertEqual((self.dst / "a.sav").read_bytes(), self.converted)
        self.assertEqual((self.dst / "b.sav").read_bytes(), b"")

    def test_overwrite_manifest_cannot_reuse_a_removed_save_batch(self):
        self.migrate()
        original = self.manifest.read_bytes()
        (self.src / "b.sav").unlink()
        with self.assertRaisesRegex(FileExistsError, "manifest"):
            self.migrate(overwrite=True)
        self.assertEqual(self.manifest.read_bytes(), original)
        self.assertEqual(migration.rollback_from_manifest(self.manifest, self.dst)["restored_count"], 2)

    def test_conflicting_backup_is_never_replaced_even_on_overwrite(self):
        self.backup.mkdir()
        conflict = self.backup / "b.sav"
        conflict.write_bytes(b"previous")
        with self.assertRaisesRegex(FileExistsError, "conflicting backup"):
            self.migrate(overwrite=True)
        self.assertEqual(conflict.read_bytes(), b"previous")
        self.assertFalse(self.dst.exists())
        self.assertFalse((self.backup / "a.sav").exists())

    def test_source_change_before_backup_blocks_publication(self):
        def change_source(*args):
            (self.src / "a.sav").write_bytes(b"newer")
            return self.converted, "passed"

        self.convert.side_effect = change_source
        with self.assertRaisesRegex(ValueError, "source changed"):
            self.migrate()
        self.assertFalse(self.dst.exists())
        self.assertFalse(self.manifest.exists())

    def test_changes_during_conversion_cannot_be_replaced_even_with_overwrite(self):
        self.dst.mkdir()
        target = self.dst / "b.sav"
        target.write_bytes(b"generation 1")

        def publish_new_progress(*args):
            target.write_bytes(b"generation 2")
            return self.converted, "passed"

        self.convert.side_effect = publish_new_progress
        with self.assertRaisesRegex(ValueError, "destination changed"):
            self.migrate(overwrite=True)
        self.assertEqual(target.read_bytes(), b"generation 2")
        self.assertFalse(self.backup.exists() or self.manifest.exists())

    def test_change_after_first_shard_retains_prepared_manifest_and_fresh_restore(self):
        write = migration.atomic_write_bytes
        early = self.dst / "a.sav"

        def mutate_early_shard(path, data, **options):
            write(path, data, **options)
            if path == self.dst / "b.sav":
                early.write_bytes(b"post-publish progress")

        with patch.object(migration, "atomic_write_bytes", side_effect=mutate_early_shard):
            with self.assertRaisesRegex(ValueError, "before completion"):
                self.migrate()
        self.assertEqual(json.loads(self.manifest.read_bytes())["phase"], "prepared")
        with self.assertRaisesRegex(ValueError, "destination changed"):
            migration.rollback_from_manifest(self.manifest, self.dst)
        fresh = self.dst.parent / "restored"
        migration.rollback_from_manifest(self.manifest, fresh)
        self.assertEqual((fresh / "a.sav").read_bytes(), self.binary)
        self.assertEqual(early.read_bytes(), b"post-publish progress")

    def test_interrupted_in_place_publish_and_restore_retry(self):
        (self.src / "b.sav").write_bytes(self.binary)
        self.dst = self.src
        write = migration.atomic_write_bytes

        def interrupt(path, data, **options):
            if path == self.src / "b.sav":
                raise OSError("simulated power interruption")
            write(path, data, **options)

        with patch.object(migration, "atomic_write_bytes", side_effect=interrupt):
            with self.assertRaisesRegex(OSError, "power interruption"):
                self.migrate()
            self.assertEqual((self.src / "a.sav").read_bytes(), self.converted)
            self.assertEqual((self.src / "b.sav").read_bytes(), self.binary)
            with self.assertRaisesRegex(OSError, "power interruption"):
                migration.rollback_from_manifest(self.manifest, self.src)
        self.assertEqual(migration.rollback_from_manifest(self.manifest, self.src)["restored_count"], 2)
        self.assertEqual(self.migrate(overwrite=True)["phase"], "complete")
        migration.rollback_from_manifest(self.manifest, self.src)
        for name in ("a.sav", "b.sav"):
            self.assertEqual((self.src / name).read_bytes(), self.binary)
            self.assertEqual((self.backup / name).read_bytes(), self.binary)

    def test_conflicting_paths_fail_before_publication(self):
        for backup in [self.src, self.dst, self.dst / "a.sav"]:
            with self.subTest(backup=backup):
                self.backup = backup
                with self.assertRaises(ValueError):
                    self.migrate(overwrite=True)
                self.assertFalse(self.dst.exists())
                self.assertEqual((self.src / "a.sav").read_bytes(), self.binary)

    def test_dry_run_writes_nothing_and_cannot_be_rolled_back(self):
        plan = self.migrate(dry_run=True)
        self.assertEqual(plan["phase"], "dry_run")
        self.assertFalse(self.dst.exists() or self.backup.exists() or self.manifest.exists())
        self.manifest.write_text(json.dumps(plan), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "prepared or completed"):
            migration.rollback_from_manifest(self.manifest, self.dst)

    def test_completed_and_older_v1_manifests_restore_the_same_bytes(self):
        result = self.migrate()
        self.assertEqual(result["phase"], "complete")
        old = json.loads(self.manifest.read_bytes())
        del old["phase"]
        self.manifest.write_text(json.dumps(old), encoding="utf-8")
        migration.rollback_from_manifest(self.manifest, self.dst)
        self.assertEqual((self.dst / "a.sav").read_bytes(), self.binary)

    def test_existing_file_blocking_an_output_directory_is_found_before_writes(self):
        (self.src / "z").mkdir()
        (self.src / "b.sav").rename(self.src / "z/b.sav")
        self.dst.mkdir()
        blocker = self.dst / "z"
        blocker.write_bytes(b"blocker")
        with self.assertRaisesRegex(ValueError, "file and directory"):
            self.migrate()
        self.assertFalse((self.dst / "a.sav").exists())
        self.assertFalse(self.manifest.exists() or self.backup.exists())
        blocker.unlink()
        self.migrate()
        (self.dst / "z/b.sav").unlink()
        blocker.rmdir()
        blocker.write_bytes(b"blocker")
        with self.assertRaisesRegex(ValueError, "file and directory"):
            migration.rollback_from_manifest(self.manifest, self.dst)
        self.assertEqual((self.dst / "a.sav").read_bytes(), self.converted)

    def test_rollback_preserves_new_writes_and_can_restore_elsewhere(self):
        self.migrate()
        (self.dst / "b.sav").write_bytes(b"new save")
        with self.assertRaisesRegex(ValueError, "destination changed"):
            migration.rollback_from_manifest(self.manifest, self.dst)
        self.assertEqual((self.dst / "a.sav").read_bytes(), self.converted)
        self.assertEqual((self.dst / "b.sav").read_bytes(), b"new save")
        fresh = self.dst.parent / "restored"
        migration.rollback_from_manifest(self.manifest, fresh)
        self.assertEqual((fresh / "a.sav").read_bytes(), self.binary)
        self.assertEqual((fresh / "b.sav").read_bytes(), b"")

    def test_rollback_rejects_duplicate_entries_before_writes(self):
        self.migrate()
        plan = json.loads(self.manifest.read_bytes())
        plan["files"][1] = plan["files"][0]
        self.manifest.write_text(json.dumps(plan), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "duplicate"):
            migration.rollback_from_manifest(self.manifest, self.dst)
        self.assertEqual((self.dst / "a.sav").read_bytes(), self.converted)


    def test_sidecar_never_silently_dropped_or_shadowed(self):
        for directory in [self.src, self.dst, self.backup]:
            directory.mkdir(exist_ok=True)
            side = directory / ("a.sav" + migration.SIDECAR_SUFFIX)
            side.write_bytes(b"unmigrated save data")
            with self.assertRaisesRegex(ValueError, "sidecar"):
                self.migrate(overwrite=True)
            self.assertFalse(self.manifest.exists())
            self.assertEqual(side.read_bytes(), b"unmigrated save data")
            side.unlink()
        self.migrate()
        side = self.dst / ("b.sav" + migration.SIDECAR_SUFFIX)
        side.write_bytes(b"new progress")
        with self.assertRaisesRegex(ValueError, "sidecar"):
            migration.rollback_from_manifest(self.manifest, self.dst)
        self.assertEqual((self.dst / "a.sav").read_bytes(), self.converted)

    def test_orphaned_sidecar_and_reserved_manifest_are_rejected(self):
        orphan = self.src / ("deleted.sav" + migration.SIDECAR_SUFFIX)
        orphan.write_bytes(b"last progress")
        with self.assertRaisesRegex(ValueError, "sidecar"):
            self.migrate()
        self.assertEqual(orphan.read_bytes(), b"last progress")
        orphan.unlink()
        self.manifest = self.dst / ("a.sav" + migration.SIDECAR_SUFFIX)
        with self.assertRaisesRegex(ValueError, "reserved sidecar"):
            self.migrate()
        self.assertFalse(self.dst.exists() or self.backup.exists())

    def test_new_source_during_conversion_blocks_all_publication(self):
        def convert(*args, **kwargs):
            (self.src / "later.SAV").write_bytes(b"new progress")
            return self.converted, "passed"
        self.convert.side_effect = convert
        with self.assertRaisesRegex(ValueError, "inventory changed"):
            self.migrate()
        self.assertFalse(self.manifest.exists() or self.dst.exists() or self.backup.exists())

    def test_new_source_or_orphan_during_publication_keeps_prepared(self):
        write = migration.atomic_write_bytes
        for name in ("extra.SAV", "deleted.sav.dmrun-sidecar"):
            def inject(path, data, **options):
                write(path, data, **options)
                if path == self.dst / "b.sav":
                    (self.src / name).write_bytes(b"new progress")
            with patch.object(migration, "atomic_write_bytes", side_effect=inject):
                with self.assertRaisesRegex(ValueError, "inventory changed"):
                    self.migrate(overwrite=True)
            self.assertEqual(json.loads(self.manifest.read_bytes())["phase"], "prepared")
            self.assertEqual((self.src / name).read_bytes(), b"new progress")
            (self.src / name).unlink()

    def test_in_place_default_backup_is_part_of_expected_inventory(self):
        result = migration.migrate_directory(self.src, self.src, Path("unused"))
        self.assertEqual(result["phase"], "complete")
        self.assertEqual((self.src / ".dmrun-migration-backup/a.sav").read_bytes(), self.binary)

    def test_audit_checks_each_half_of_the_pair_against_an_independent_copy(self):
        def add_pair(root, data):
            root.mkdir(exist_ok=True)
            (root / "a.sav").write_bytes(data)
            body = struct.pack("<I", len(data)) + data
            side = root / "a.sav.dmrun-sidecar"
            side.write_bytes(b"DMRUN-SIDE-516\x00\x01" + bytes.fromhex(migration.sha256_bytes(body)) + body)
            return side

        (self.src / "b.sav").unlink()
        original = add_pair(self.src, self.binary)
        expected = migration.scan_savefiles(self.src)
        self.assertEqual(expected["sidecar_files"][0]["sha256"], migration.sha256_file(original))
        self.assertIsNone(expected["sidecar_files"][0]["problem"])
        copy = add_pair(self.backup, self.binary)
        verify = lambda: migration.check_backup(migration.scan_savefiles(self.backup), expected)
        verify()
        with self.assertRaisesRegex(ValueError, "sidecar digests"):
            migration.check_backup(expected, {k: v for k, v in expected.items() if k != "sidecar_files"})
        copy.unlink()
        with self.assertRaisesRegex(ValueError, "sidecar_files mismatch"):
            verify()
        # The copies are mutually consistent but have the wrong generation.
        add_pair(self.backup, migration._build_synthetic_byond_516_sav("different"))
        with self.assertRaisesRegex(ValueError, "files mismatch"):
            verify()
        copy.write_bytes(original.read_bytes())
        with self.assertRaisesRegex(ValueError, "does not match"):
            verify()
        add_pair(self.backup, self.binary)
        copy.write_bytes(copy.read_bytes()[:-1])
        bad = migration.scan_savefiles(self.backup)
        with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
            migration.check_backup(bad, bad)
        add_pair(self.backup, self.binary)
        (self.backup / "extra.SAV").write_bytes(b"")
        with self.assertRaisesRegex(ValueError, "1 extra"):
            verify()
        (self.backup / "a.sav").unlink()
        with self.assertRaisesRegex(ValueError, "no matching"):
            verify()

    def test_backup_comparison_accepts_unpaired_v1_but_rejects_incomplete_reports(self):
        current = migration.scan_savefiles(self.src)
        old = dict(current)
        old.pop("sidecar_files")
        migration.check_backup(current, old)
        for bad in (None, {}, dict(old, files=[]), dict(old, files=[{}, 1]),
                    dict(old, files=[{}, {}]), dict(old, files=[old["files"][0]] * 2)):
            with self.subTest(report=str(bad)[:22]), self.assertRaises(ValueError):
                migration.check_backup(current, bad)

    def test_pack_pair_never_replaces_output_or_uses_a_changed_companion(self):
        source, target = self.src / "a.sav", self.dst / "new.sav"
        side = Path(str(source) + migration.SIDECAR_SUFFIX)
        body = struct.pack("<I", len(self.binary)) + self.binary
        original = b"DMRUN-SIDE-516\x00\x01" + bytes.fromhex(migration.sha256_bytes(body)) + body
        pack = lambda: migration.pack_pair(source, target, Path("unused"))
        with self.assertRaises(FileNotFoundError):
            pack()
        for wrong in (original[:13], original[:-1], b"DMRUN-SAVE-516" + original[14:]):
            side.write_bytes(wrong)
            with self.assertRaisesRegex(ValueError, "sidecar"):
                pack()
        side.write_bytes(original)
        source.write_bytes(migration._build_synthetic_byond_516_sav("newer"))
        with self.assertRaisesRegex(ValueError, "does not match"):
            pack()
        source.write_bytes(self.binary)
        with patch.object(migration, "export_via_dmrun", side_effect=[b"one", b"two"]):
            with self.assertRaisesRegex(ValueError, "readback"):
                pack()
        self.assertFalse(target.exists())

        def late_write(*args, **kwargs):
            side.write_bytes(b"new progress")
            return b"same"

        with patch.object(migration, "export_via_dmrun", side_effect=late_write):
            with self.assertRaisesRegex(ValueError, "pair changed"):
                pack()
        self.assertFalse(target.exists())
        self.assertEqual(side.read_bytes(), b"new progress")
        side.write_bytes(original)
        target.parent.mkdir(exist_ok=True)

        def create_target(*args, **kwargs):
            target.write_bytes(b"already in use")
            return b"same"

        with patch.object(migration, "export_via_dmrun", side_effect=create_target):
            with self.assertRaises(FileExistsError):
                pack()
        self.assertEqual(target.read_bytes(), b"already in use")
        target.unlink()
        Path(str(target) + migration.SIDECAR_SUFFIX).write_bytes(b"unpaired progress")
        with self.assertRaisesRegex(ValueError, "sidecar"):
            pack()
        self.assertFalse(target.exists())
        self.assertEqual(source.read_bytes(), self.binary)
        self.assertEqual(side.read_bytes(), original)

    @unittest.skipUnless(os.name == "posix", "requires symlink permissions")
    def test_pair_audit_rejects_redirected_companion(self):
        side = self.src / "a.sav.dmrun-sidecar"
        side.symlink_to("b.sav")
        with self.assertRaisesRegex(ValueError, "regular"):
            migration.scan_savefiles(self.src)
        with self.assertRaisesRegex(ValueError, "regular"):
            migration.pack_pair(self.src / "a.sav", self.dst / "a.sav", Path("unused"))
        self.assertFalse(self.dst.exists())

    @unittest.skipUnless(os.name == "posix", "requires symlinks")
    def test_audit_rejects_a_redirected_output(self):
        self.migrate()
        link = self.manifest.with_name("audit.json")
        link.symlink_to(self.manifest)
        original = self.manifest.read_bytes()
        with patch("sys.argv", ["audit-test", "audit", str(self.src), "--out", str(link)]):
            with patch("builtins.print"), self.assertRaises(SystemExit) as exited:
                migration.main()
        self.assertEqual(exited.exception.code, 1)
        self.assertTrue(link.is_symlink())
        self.assertEqual(self.manifest.read_bytes(), original)

    def test_audit_cannot_replace_a_manifest_or_existing_audit(self):
        self.migrate()
        report = self.manifest.with_name("audit.json")
        with patch("sys.argv", ["audit-test", "audit", str(self.src), "--out", str(report)]):
            with patch("builtins.print"):
                migration.main()
        self.assertEqual(json.loads(report.read_bytes())["schema"], "dmrun-savefile-audit/v1")
        for existing in (self.manifest, report):
            original = existing.read_bytes()
            with patch("sys.argv", ["audit-test", "audit", str(self.src), "--out", str(existing)]):
                with patch("builtins.print"), self.assertRaises(SystemExit) as exited:
                    migration.main()
            self.assertEqual(exited.exception.code, 1)
            self.assertEqual(existing.read_bytes(), original)

    def test_batch_recovery_with_many_shards(self):
        for i in range(256):
            path = self.src / str(i % 32) / f"player-{i}.sav"
            path.parent.mkdir(exist_ok=True)
            path.write_bytes(self.binary if i % 2 else b"")
        originals = {p.relative_to(self.src): p.read_bytes() for p in self.src.rglob("*.sav")}
        write = migration.atomic_write_bytes
        published = 0

        def interrupt(path, data, **options):
            nonlocal published
            if path.is_relative_to(self.dst):
                if published == 253:
                    raise OSError("late interruption")
                published += 1
            write(path, data, **options)

        with patch.object(migration, "atomic_write_bytes", side_effect=interrupt):
            with self.assertRaisesRegex(OSError, "late interruption"):
                self.migrate()
        self.assertEqual(json.loads(self.manifest.read_bytes())["phase"], "prepared")
        self.assertEqual(len(list(self.backup.rglob("*.sav"))), len(originals))
        self.assertEqual(len(list(self.dst.rglob("*.sav"))), 253)
        migration.rollback_from_manifest(self.manifest, self.dst)
        self.assertEqual({p.relative_to(self.dst): p.read_bytes() for p in self.dst.rglob("*.sav")}, originals)
        self.assertEqual(self.migrate(overwrite=True)["phase"], "complete")
        migration.rollback_from_manifest(self.manifest, self.dst)
        self.assertEqual({p.relative_to(self.dst): p.read_bytes() for p in self.dst.rglob("*.sav")}, originals)


@unittest.skipUnless(os.environ.get("DMRUN_TEST_BINARY"), "set DMRUN_TEST_BINARY to exercise independent engines")
class TestStockProcesses(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.work = Path(tmp.name)
        self.dmrun = Path(os.environ["DMRUN_TEST_BINARY"]).resolve(strict=True)
        fixture = Path(__file__).with_name("stock-516.1689.sav")
        self.raw = fixture.read_bytes()
        self.expected = fixture.with_suffix(".export").read_bytes()
        self.path = self.work / "input.sav"
        self.side = self.work / ("input.sav" + migration.SIDECAR_SUFFIX)
        self.path.write_bytes(self.raw)
        (self.work / "types.dm").write_bytes(fixture.with_name("types.dm").read_bytes())

    def game(self, program, sidecars=False, failure=None, *, lenient=False):
        env = dict(os.environ)
        env.pop("DMRUN_BINARY_SAVEFILE_SIDECARS", None)
        if sidecars:
            env["DMRUN_BINARY_SAVEFILE_SIDECARS"] = "1"
        source = '#include "types.dm"\n/world/New()\n    var/savefile/F = new("input.sav")\n'
        source += "".join(f"    {line}\n" for line in program.splitlines())
        source += '    world.log << "FINISHED"\n    shutdown()\n'
        (self.work / "probe.dme").write_text(source, encoding="utf-8")
        result = subprocess.run(
            [self.dmrun, "run", "probe.dme", "--headless", "--fast", "--ticks", "4",
             *(["--lenient"] if lenient else [])],
            cwd=self.work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=env, timeout=60,
        )
        if failure:
            self.assertIn(failure, result.stdout)
            self.assertNotIn(b"[world.log] FINISHED", result.stdout)
        else:
            self.assertEqual(result.returncode, 0, result.stdout)
            self.assertIn(b"[world.log] FINISHED", result.stdout)
            self.assertNotIn(b"runtime error", result.stdout.lower())
        return result.stdout

    def test_text_stale_handle_cannot_replace_another_engine_or_atomic_restore(self):
        # No timing assumptions about the first save. The disposable writer
        # opens first, then explicitly waits for the other publication.
        writer = self.work / "paused.dme"
        writer.write_text('''/world/New()
    var/savefile/F = new("input.sav")
    text2file("ready", "opened.flag")
    for(var/i = 1; i <= 150 && !fexists("resume.flag"); i++)
        sleep(1)
    if(!fexists("resume.flag"))
        shutdown()
        return
    F["progress"] << 99
    try
        F.Flush()
        world.log << "STALE WRITE ACKNOWLEDGED"
        text2file("unexpected", "rejected.flag")
    catch
        world.log << "STALE WRITE REJECTED"
        text2file("rejected", "rejected.flag")
    shutdown()
''')
        for mode in ("created", "replaced", "restored"):
            with self.subTest(mode=mode):
                self.path.unlink(missing_ok=True)
                if mode != "created":
                    self.path.write_bytes(migration.MARKER + b"\nprogress = 18\n")
                opened, resume = self.work / "opened.flag", self.work / "resume.flag"
                rejected = self.work / "rejected.flag"
                for marker in (opened, resume, rejected):
                    marker.unlink(missing_ok=True)
                with subprocess.Popen(
                    [self.dmrun, "run", writer.name, "--headless", "--ticks", "200"],
                    cwd=self.work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                ) as process:
                    try:
                        until = time.monotonic() + 10
                        while not opened.exists() and time.monotonic() < until and process.poll() is None:
                            time.sleep(.02)
                        self.assertTrue(opened.exists())
                        if mode == "restored":
                            with tempfile.NamedTemporaryFile(dir=self.work, delete=False) as staged:
                                staged.write(migration.MARKER + b"\nprogress = 74\n")
                            os.replace(staged.name, self.path)
                        else:
                            self.game('F["progress"] << 74\nF.Flush()')
                        newer = self.path.read_bytes()
                        resume.touch()
                        # A rejected save can also veto shutdown. Kill only
                        # this disposable writer after observing the outcome.
                        until = time.monotonic() + 10
                        while not rejected.exists() and time.monotonic() < until and process.poll() is None:
                            time.sleep(.02)
                        self.assertTrue(rejected.exists())
                        if process.poll() is None:
                            process.kill()
                        output = process.communicate(timeout=10)[0]
                    finally:
                        if process.poll() is None:
                            process.kill()
                            process.wait(timeout=10)
                self.assertIn(b"text savefile changed externally", output)
                self.assertIn(b"[world.log] STALE WRITE REJECTED", output)
                self.assertNotIn(b"[world.log] STALE WRITE ACKNOWLEDGED", output)
                self.assertEqual(self.path.read_bytes(), newer)
                self.assertIn(b"VALUE=74", self.game(
                    'var/v\nF["progress"] >> v\nworld.log << "VALUE=[v]"'
                ))

    def test_depth_limits_preserve_existing_buffers_and_attached_subtrees(self):
        # Indentation starts at zero. A scalar inside 128 lists and a key
        # 128 components below the root must still be readable by a new VM.
        parent = "/".join(["p"] * 127)
        key = parent + "/child"
        obj = "/".join(["o"] * 126)
        snapshot, _ = migration.convert_one_savefile(self.raw, "byond_binary", self.dmrun, None, None, False)
        for mode in ("text", "snapshot", "sidecar"):
            with self.subTest(mode=mode):
                self.side.unlink(missing_ok=True)
                if mode == "text":
                    self.path.unlink()
                else:
                    self.path.write_bytes(snapshot if mode == "snapshot" else self.raw)
                side = mode == "sidecar"
                target = self.side if side else self.path
                self.game(f'''F["score"] << 52
F.ImportText("{parent}", "child = 63")
var/datum/record/R = new()
R.label = "kept"
F["{obj}"] << R
var/v = 7
for(var/i = 1; i <= 128; i++)
    v = list(v)
F["nested"] << v
F.Flush()''', side)
                good = target.read_bytes()
                check = f'''var/v
F["score"] >> v
world.log << "SCORE=[v]"
F["{key}"] >> v
world.log << "CHILD=[v]"
var/datum/record/R
F["{obj}"] >> R
world.log << "LABEL=[R.label]"
F["nested"] >> v
for(var/i = 1; i <= 128; i++)
    v = v[1]
world.log << "ITEM=[v]"'''
                invalid = [
                    f'F["{key}/extra"] << 8',
                    f'F.cd = "{key}"\nF.dir.Add("extra")',
                    f'F.ImportText("{key}", ". = 5\\nextra = 8")',
                    f'var/datum/record/R = new()\nF["{parent}"] << list(R)',
                    'var/v = 1\nfor(var/i = 1; i <= 129; i++)\n    v = list(v)\nF["score"] << v',
                    'var/v = 1\nfor(var/i = 1; i <= 128; i++)\n    v = list(v)\nF["score"] << list("k" = v)',
                ]
                for program in invalid:
                    self.game(program + "\nF.Flush()", side, b"limit exceeded", lenient=True)
                    self.assertEqual(target.read_bytes(), good)
                reopened = self.game(check + '\nF["score"] << 53\nF.Flush()', side)
                for value in (b"SCORE=52", b"CHILD=63", b"LABEL=kept", b"ITEM=7"):
                    self.assertIn(value, reopened)
                self.assertIn(b"SCORE=53", self.game(check, side))
                if side:
                    self.assertEqual(self.path.read_bytes(), self.raw)

    def test_nested_writes_namespace_object_references_by_file(self):
        with (self.work / "types.dm").open("a") as types:
            types.write('''
var/global/savefile/second
/datum/copier
    var/datum/record/peer
    Write(savefile/F)
        F["peer"] << peer
        second["copy"] << list(peer, peer)
        second.Flush()
    Read(savefile/F)
        F["peer"] >> peer
''')
        write = '''second = new("other.sav")
var/datum/copier/W = new()
W.peer = new()
W.peer.label = 12345
W.peer.peer = W.peer
F["writer"] << W
F.Flush()'''
        check = '''var/datum/copier/W
F["writer"] >> W
second = new("other.sav")
var/list/L
second["copy"] >> L
var/datum/record/Q = L[1]
world.log << "DUAL [W.peer.label] [Q.label] [Q == L[2]] [Q.peer == Q] [W.peer.peer == W.peer]"'''
        snapshot, _ = migration.convert_one_savefile(self.raw, "byond_binary", self.dmrun, None, None, False)
        other = self.work / "other.sav"
        for kind in ("text", "snapshot", "sidecar"):
            with self.subTest(kind=kind):
                self.path.unlink(missing_ok=True)
                other.unlink(missing_ok=True)
                if kind != "text":
                    other.write_bytes(snapshot if kind == "snapshot" else self.raw)
                self.game(write, kind == "sidecar")
                self.assertIn(b"DUAL 12345 12345 1 1 1", self.game(check))
                if kind == "sidecar":
                    self.assertEqual(other.read_bytes(), self.raw)
                    self.assertTrue(Path(str(other) + migration.SIDECAR_SUFFIX).is_file())

    def test_callback_handle_change_rolls_back_without_losing_earlier_keys(self):
        with (self.work / "types.dm").open("a") as types:
            types.write('''
/datum/drop_handle
    var/reopen
    Write(savefile/F)
        F["partial"] << 42
        F.Flush()
        if (reopen)
            F.New("other.sav")
        else
            del(F)
''')
        snapshot, _ = migration.convert_one_savefile(self.raw, "byond_binary", self.dmrun, None, None, False)
        for kind in ("text", "snapshot", "sidecar"):
            for reopen in (0, 1):
                with self.subTest(kind=kind, reopen=reopen):
                    self.side.unlink(missing_ok=True)
                    self.path.unlink(missing_ok=True)
                    if kind != "text":
                        self.path.write_bytes(snapshot if kind == "snapshot" else self.raw)
                    log = self.game(f'''F["old"] << 71
F["obj"] << "previous"
var/datum/drop_handle/D = new()
D.reopen = {reopen}
F["obj"] << D''', kind == "sidecar", b"savefile closed or reopened during Write", lenient=True)
                    self.assertNotIn(b"panicked", log)
                    self.assertNotIn(b"task dropped", log)
                    read = '''var/a
var/b
F["old"] >> a
F["obj"] >> b
world.log << "RETAINED [a] [b]"
F.ExportText("/", file("tree.txt"))'''
                    self.assertIn(b"RETAINED 71 previous", self.game(read))
                    self.assertNotIn(b"partial = 42", (self.work / "tree.txt").read_bytes())
                    if kind == "sidecar":
                        self.assertEqual(self.path.read_bytes(), self.raw)

    def test_callback_stop_only_after_graph_and_callers_finish(self):
        with (self.work / "types.dm").open("a") as types:
            types.write('''
/datum/stopper
    var/action
    Write(savefile/F)
        F["before"] << 41
        F.Flush()
        if (action == 1)
            shutdown()
        else if (action == 2)
            del(world)
        else
            world.Reboot()
        F["tail"] << 67
    Read(savefile/F)
        F["before"] >> action
''')
        for action in (1, 2, 3):
            with self.subTest(action=action):
                self.path.unlink(missing_ok=True)
                self.game(f'''F["earlier"] << 12345
var/datum/stopper/W = new()
W.action = {action}
F["obj"] << W
F["after"] << 91''')
                check = '''var/datum/stopper/W
var/a
var/b
var/c
F["obj"] >> W
F["earlier"] >> a
F["after"] >> b
F["obj/.0/tail"] >> c
world.log << "STOP [a] [W.action] [c] [b]"'''
                self.assertIn(b"STOP 12345 41 67 91", self.game(check))

    def test_unfinished_graph_never_passes_final_barrier(self):
        self.path.unlink()
        self.game('F["obj"] << "previous"\nF.Flush()')
        saved = self.path.read_bytes()
        with (self.work / "types.dm").open("a") as types:
            types.write('''
/datum/sleeper
    Write(savefile/F)
        F["partial"] << 42
        F.Flush()
        sleep(100)
''')
        self.game('F["obj"] << new /datum/sleeper()', failure=b"savefile Write or deferred shutdown still active")
        self.assertEqual(self.path.read_bytes(), saved)


    def test_suspended_write_isolates_cursors_and_duplicate_object_aliases(self):
        with (self.work / "types.dm").open("a") as types:
            types.write('''
/datum/suspended
    var/label = 10
    Write(savefile/S)
        S["label"] << label
        if (label == 10)
            sleep(2)
            S["done"] << 100
    Read(savefile/S)
        S["label"] >> label
''')
        # A sleeping writer keeps a live .N directory. An independent task
        # must not inherit that directory or alias its previous write.
        for kind, handle in (("same", "F"), ("peer", 'new("input.sav")'), ("separate", 'new("other.sav")')):
            for side in (False, True):
                with self.subTest(kind=kind, side=side):
                    self.path.unlink(missing_ok=True)
                    self.side.unlink(missing_ok=True)
                    (self.work / "other.sav").unlink(missing_ok=True)
                    if side:
                        self.path.write_bytes(self.raw)
                    log = self.game(f'''var/savefile/B = {handle}
F["seed"] << 12345
var/datum/suspended/Q = new()
spawn(1)
    world.log << "BEGIN <[B.cd]>"
    Q.label = 20
    B["during"] << Q
    Q.label = 30
    B["during"] << Q
    B["scalar"] << 19
    B.Flush()
    world.log << "END <[B.cd]>"
F["obj"] << Q
F["after"] << 77
F.Flush()''', side)
                    self.assertIn(b"BEGIN </>", log)
                    self.assertIn(b"END </>", log)
                    log = self.game(f'''var/savefile/B = {handle}
var/datum/suspended/Q
var/datum/suspended/P
var/a
var/b
var/c
F["obj"] >> Q
F["seed"] >> a
F["after"] >> b
B["during"] >> P
B["scalar"] >> c
world.log << "OVERLAP [a] [Q.label] [b] [P.label] [c]"''')
                    self.assertIn(b"OVERLAP 12345 10 77 30 19", log)
                    if side:
                        self.assertEqual(self.path.read_bytes(), self.raw)

    def test_suspended_read_does_not_publish_partial_cached_objects(self):
        self.path.unlink()
        with (self.work / "types.dm").open("a") as types:
            types.write('''
var/global/first_reader = 1
var/global/datum/slow_read/child
/datum/slow_read
    var/label
    var/datum/slow_read/peer
    Write(savefile/S)
        S["label"] << label
        S["peer"] << peer
    Read(savefile/S)
        if (first_reader)
            first_reader = 0
            sleep(2)
        S["label"] >> label
        S["peer"] >> peer
''')
        self.game('''var/datum/slow_read/Q = new()
Q.label = 45
Q.peer = Q
F["obj"] << Q''')
        log = self.game('''spawn(1)
    world.log << "READER <[F.cd]>"
    F["/obj"] >> child
    world.log << "CHILD [child.label] [child.peer == child]"
var/datum/slow_read/Q
F["obj"] >> Q
world.log << "READ [Q.label] [Q.peer == Q] [Q == child]"''')
        self.assertIn(b"READER </>", log)
        self.assertIn(b"CHILD 45 1", log)
        self.assertIn(b"READ 45 1 0", log)

    def test_rebind_same_path_cancels_stop_and_rolls_back_failed_writer(self):
        self.path.unlink()
        with (self.work / "types.dm").open("a") as types:
            types.write('''
/datum/rebind
    Write(savefile/S)
        S["partial"] << 888
        S.Flush()
        shutdown()
        S.New("input.sav")
''')
        log = self.game('''F["earlier"] << 77
F["obj"] << "old"
spawn(1)
    var/savefile/R = new("input.sav")
    R["later"] << 99
    R.Flush()
    world.log << "CLEAN <[R.cd]>"
F["obj"] << new /datum/rebind()''', failure=b"savefile closed or reopened", lenient=True)
        self.assertIn(b"deferred world stop cancelled", log)
        self.assertIn(b"CLEAN </>", log)
        self.assertNotIn(b"task dropped", log)
        self.assertNotIn(b"partial", self.path.read_bytes())
        self.assertIn(b"RETAIN 77 old 99", self.game('''var/a
var/b
var/c
F["earlier"] >> a
F["obj"] >> b
F["later"] >> c
world.log << "RETAIN [a] [b] [c]"'''))

    def test_other_task_cannot_replace_the_active_object_directory(self):
        self.path.unlink()
        with (self.work / "types.dm").open("a") as types:
            types.write('''
/datum/active
    var/label
    Write(savefile/S)
        S["label"] << 55
        sleep(2)
        S["tail"] << 66
    Read(savefile/S)
        S["label"] >> label
''')
        log = self.game('''var/savefile/B = new("input.sav")
spawn(1)
    try
        B["obj"] << 123
        world.log << "CONFLICT MISSED"
    catch(var/exception/E)
        world.log << "BLOCKED"
    B["next"] << 234
F["obj"] << new /datum/active()
F.Flush()''')
        self.assertIn(b"BLOCKED", log)
        self.assertNotIn(b"CONFLICT MISSED", log)
        self.assertIn(b"LEFT 55 234", self.game('''var/datum/active/Q
var/n
F["obj"] >> Q
F["next"] >> n
world.log << "LEFT [Q.label] [n]"'''))


    def test_active_object_directories_survive_replacement_and_ancestor_edits(self):
        with (self.work / "types.dm").open("a") as types:
            types.write('''
/datum/property_writer
    var/action
    var/datum/record/peer
    Write(savefile/S)
        S["peer"] << peer
        S["alias"] << peer
        S.Flush()
        if (action == 1)
            peer.label = 34567
            S["peer"] << peer
        else if (action == 2)
            S["/folder/obj"] << 66
        else if (action == 3)
            S.cd = "/"
            S.dir.Remove("folder")
        else if (action == 4)
            S["peer/.0/type"] << null
        else if (action == 5)
            S.cd = "peer/.0/type"
            S.eof = -1
        else if (action == 6)
            S.ImportText("peer/.0", "type = 0")
        else
            S["counter"] << 1
            S["counter"] << 2
            S.ImportText(".", "extra = 91")
    Read(savefile/S)
        S["peer"] >> peer
''')
        save = '''var/datum/property_writer/P = new()
P.action = %d
P.peer = new()
P.peer.label = %d
F["folder/obj"] << P
F.Flush()'''
        read = '''var/datum/property_writer/P
var/c
var/x
var/u
F["folder/obj"] >> P
F["folder/obj/.0/counter"] >> c
F["folder/obj/.0/extra"] >> x
F["folder/unrelated"] >> u
world.log << "PROPERTY [P.peer.label] [c] [x] [u]"'''
        snapshot, _ = migration.convert_one_savefile(self.raw, "byond_binary", self.dmrun, None, None, False)
        for kind in ("text", "snapshot", "sidecar"):
            self.path.unlink(missing_ok=True)
            self.side.unlink(missing_ok=True)
            if kind != "text":
                self.path.write_bytes(snapshot if kind == "snapshot" else self.raw)
            side = kind == "sidecar"
            target = self.side if side else self.path
            self.game('F["folder/unrelated"] << 71\n' + save % (0, 42), side)
            self.assertIn(b"PROPERTY 42 2 91 71", self.game(read))
            before = target.read_bytes()
            for action, message in (
                (1, b"cannot replace an active savefile object reference"),
                (2, b"cannot replace an active savefile object reference"),
                (3, b"savefile directory in use by an active Write"),
                (4, b"cannot replace an active savefile object reference"),
                (5, b"cannot clear an active object type"),
                (6, b"cannot import over an active savefile object type"),
            ):
                with self.subTest(kind=kind, action=action):
                    # Allocate a fresh input after an unexpected failure so the
                    # other subtests still exercise the same baseline.
                    target.write_bytes(before)
                    log = self.game(save % (action, 99), side, message, lenient=True)
                    self.assertNotIn(b"task dropped", log)
                    self.assertEqual(target.read_bytes(), before)
                    self.assertIn(b"PROPERTY 42 2 91 71", self.game(read))
            self.game(save % (0, 73), side)
            self.assertIn(b"PROPERTY 73 2 91 71", self.game(read))
            if side:
                self.assertEqual(self.path.read_bytes(), self.raw)


    def test_nested_callback_flush_rolls_back_rejected_object(self):
        # An inner Write can trigger a DM runtime error without unwinding
        # the outer Write. It must not publish .N, clear the previous buffer
        # or strand a failed generation, even with nested explicit barriers.
        with (self.work / "types.dm").open("a") as types:
            types.write('''
/datum/writer
    var/label
    var/peer
    Write(savefile/F)
        F["label"] << label
        var/r = F.Flush()
        world.log << "BARRIER=[r]"
        F["peer"] << peer
    Read(savefile/F)
        F["label"] >> label
        F["peer"] >> peer
''')
        key = "/".join(["x"] * 126)
        # The parent permits one .N/type but not a second, nested one.
        bad = f'''var/datum/writer/R = new()
R.label = "rejected"
R.peer = new /datum/writer()
F["{key}"] << R'''
        good = f'''var/datum/writer/R = new()
R.label = "kept"
F["{key}/visible"] << 71
F["{key}"] << R
var/datum/writer/Q = new()
Q.label = "second"
R.peer = Q
Q.peer = R
F["pair"] << list(R, Q)'''
        check = f'''var/datum/writer/R
F["{key}"] >> R
var/visible
F["{key}/visible"] >> visible
var/list/L
F["pair"] >> L
var/datum/writer/A = L[1]
var/datum/writer/B = L[2]
world.log << "SAVED=[R.label],[visible],[A.label],[B.label],[A.peer == B],[B.peer == A]"'''
        snapshot, _ = migration.convert_one_savefile(self.raw, "byond_binary", self.dmrun, None, None, False)
        for mode in ("text", "snapshot", "sidecar"):
            with self.subTest(mode=mode):
                self.side.unlink(missing_ok=True)
                if mode == "text":
                    self.path.unlink()
                else:
                    self.path.write_bytes(snapshot if mode == "snapshot" else self.raw)
                side = mode == "sidecar"
                target = self.side if side else self.path
                for first in (True, False):
                    before = target.read_bytes() if target.exists() else None
                    self.game(bad, side, b"directory depth limit exceeded", lenient=True)
                    self.assertEqual(target.read_bytes() if target.exists() else None, before)
                    if first:
                        log = self.game(good, side)
                        self.assertEqual(log.count(b"[world.log] BARRIER="), 3)
                self.assertIn(b"SAVED=kept,71,kept,second,1,1", self.game(check, side))
                if side:
                    self.assertEqual(self.path.read_bytes(), self.raw)

    def test_text_special_keys_reopen_and_export_to_both_file_and_string(self):
        # Include an older raw text tree with literal backslashes and a
        # variable name the historical word parser silently split in two.
        old = 'player name = "before"\nouter\n\t特征 位置 = 9\npath\\dir = "literal"\n'
        self.path.write_bytes(migration.MARKER + b"\n" + old.encode())
        check = r'''var/v
F["player name"] >> v
world.log << "NAME=[v]"
F["outer/特征 位置"] >> v
world.log << "CHILD=[v]"
F["path\\dir"] >> v
world.log << "BACKSLASH=[v]"'''
        first = self.game(check + r'''
F["a,slot"] << "first"
F["test=1"] << 12
F["item(key)"] << 13
F[" leading "] << 14
F["key\tline"] << 15
F["key\nother"] << 16
F["a = 4"] << 17
F.Flush()''')
        for value in (b"NAME=before", b"CHILD=9", b"BACKSLASH=literal"):
            self.assertIn(value, first)
        self.assertIn(b"\n=dmrun-quoted-keys-v1\n", self.path.read_bytes())
        second = self.game(check + r'''
F["a,slot"] >> v
world.log << "SLOT=[v]"
F["test=1"] >> v
world.log << "EQ=[v]"
F["item(key)"] >> v
world.log << "PAREN=[v]"
F[" leading "] >> v
world.log << "PAD=[v]"
F["key\tline"] >> v
world.log << "TAB=[v]"
F["key\nother"] >> v
world.log << "LF=[v]"
F["a = 4"] >> v
world.log << "DELIM=[v]"
F["a,slot"] << "second"
F.Flush()''')
        for value in (b"SLOT=first", b"EQ=12", b"PAREN=13", b"PAD=14", b"TAB=15", b"LF=16", b"DELIM=17"):
            self.assertIn(value, second)
        third = self.game(check + r'''
F["a,slot"] >> v
world.log << "SLOT=[v]"
F.ExportText("/", file("first.txt"))
var/savefile/G = new()
G.ImportText("/", file("first.txt"))
G.ExportText("/", file("from-file.txt"))
var/savefile/H = new()
H.ImportText("/", F.ExportText("/"))
H.ExportText("/", file("from-string.txt"))''')
        for value in (b"NAME=before", b"CHILD=9", b"BACKSLASH=literal", b"SLOT=second"):
            self.assertIn(value, third)
        raw = (self.work / "first.txt").read_bytes()
        self.assertIn(b'player\\ name = "before"', raw)
        self.assertIn(b'test\\=1 = 12', raw)
        self.assertIn(b'path\\\\dir = "literal"', raw)
        for copy in ("from-file.txt", "from-string.txt"):
            self.assertEqual((self.work / copy).read_bytes(), raw)
        self.assertEqual(migration.export_via_dmrun(self.path.read_bytes(), self.dmrun, False), raw)

    def test_text_filedata_and_malformed_rows_fail_before_lenient_writeback(self):
        self.path.unlink()
        (self.work / "payload.bin").write_bytes(b"original")
        (self.work / "empty.bin").write_bytes(b"")
        self.game('F["asset"] << file("payload.bin")\nF["empty"] << file("empty.bin")\nF.Flush()')
        healthy = self.path.read_bytes()
        self.assertIn(b"length=8;crc32=0x6569e15f", healthy)
        self.assertIn(b"length=0;crc32=0xffffffff", healthy)
        self.assertNotIn(b"dmrun-quoted-keys", healthy)
        source = self.work / "corrupt"
        source.mkdir()
        dst = self.work / "unpublished"
        for damaged in (
            healthy.replace(b"b3JpZ2luYWw=", b"Y29ycnVwdCE="),  # same decoded length
            healthy.replace(b"0x6569e15f", b"0x2f727085"),  # IEEE/zlib, not BYOND
            healthy.replace(b"0xffffffff", b"0x00000000"),
            healthy + b"asset = 1\n",
            healthy + b"\t\torphan = 2\n",
            healthy + b"invalid = \"\xff\"\n",
            migration.MARKER + b'\n=dmrun-quoted-keys-v1\n"same" = 1\n"\\u0073ame" = 2\n',
        ):
            with self.subTest(tail=damaged[-35:]):
                self.path.write_bytes(damaged)
                self.game('F["other"] << 3\nF.Flush()', failure=b"[savefile] invalid savefile", lenient=True)
                self.assertEqual(self.path.read_bytes(), damaged)
                (source / "bad.sav").write_bytes(damaged)
                with self.assertRaisesRegex(ValueError, "invalid savefile"):
                    migration.migrate_directory(source, dst, self.dmrun, use_bwrap=False)
                self.assertFalse(dst.exists())
        self.path.write_bytes(healthy)
        self.assertIn(b"VALUE=original", self.game(
            'var/r\nF["asset"] >> r\nworld.log << "VALUE=[file2text(r)]"\nF["other"] << 1\nF.Flush()'
        ))
        self.assertEqual(self.path.read_bytes(), healthy + b"other = 1\n")

    def test_readonly_binary_warns_only_on_changes(self):
        noop = 'F.dir.Remove("not_in_save")\nF.dir.Add("empty")\nF.cd = "empty"\nF.eof = -1'
        self.assertNotIn(b"are in memory only", self.game(noop))
        self.assertIn(b"are in memory only", self.game('F.dir.Remove("objects")'))
        self.assertIn(b"are in memory only", self.game('F.eof = -1'))
        self.assertEqual(self.path.read_bytes(), self.raw)

    def test_sparse_hidden_object_slots_are_not_overwritten_when_appending(self):
        program = '''F.cd = "slots"
F[".1/type"] << /datum/record
F[".1/custom"] << "old"
F.eof = 1
var/datum/record/R = new
R.label = "new"
F << R
F.Flush()'''
        for side in (True, False):
            if not side:
                self.side.unlink()
                snapshot, _ = migration.convert_one_savefile(self.raw, "byond_binary", self.dmrun, None, None, False)
                self.path.write_bytes(snapshot)
            self.game(program, side)
            self.game('F.ExportText("/", file("objects.txt"))', side)
            after = (self.work / "objects.txt").read_bytes()
            self.assertTrue(after.startswith(self.expected))
            self.assertIn(b'slots = object(".2")', after)
            self.assertIn(b'custom = "old"', after)
            self.assertIn(b'custom = "new"', after)

    def test_stock_mutation_reopens_in_new_process_with_aliases(self):
        write = """F["progress"] << 17
F.Flush()
F["progress"] << 42
F.Flush()"""
        probe = """var/list/L
F["objects"] >> L
var/datum/record/A = L[2]
var/datum/record/B = L[3]
var/list/P = L[7]
world.log << "ALIASES [A.peer == B] [B.peer == A] [A.shared == B.shared] [P[1] == A.shared]"
F["cycle"] >> L
world.log << "CYCLE [L[1] == L]"
F.ExportText("/", file("after.txt"))"""
        log = self.game(write)
        self.assertEqual(log.count(b"are in memory only"), 1)
        self.assertFalse(self.side.exists())
        self.game(probe)
        self.assertEqual((self.work / "after.txt").read_bytes(), self.expected)
        for side in (True, False):
            with self.subTest(side=side):
                if not side:
                    self.side.unlink()
                    snapshot, _ = migration.convert_one_savefile(self.raw, "byond_binary", self.dmrun, None, None, False)
                    self.path.write_bytes(snapshot)
                self.assertNotIn(b"are in memory only", self.game(write, side))
                log = self.game(probe, side)
                self.assertIn(b"ALIASES 1 1 1 1", log)
                self.assertIn(b"CYCLE 1", log)
                self.assertEqual((self.work / "after.txt").read_bytes(), self.expected + b"progress = 42\n")
                if side:
                    self.assertEqual(self.path.read_bytes(), self.raw)
                    self.assertTrue(self.side.is_file())
                    saved = self.side.read_bytes()
                    log = self.game(probe, lenient=True)
                    self.assertIn(b"opened read-only", log)
                    self.assertNotIn(b"are in memory only", log)
                    self.assertIn(b"ALIASES 1 1 1 1", log)
                    self.assertEqual((self.work / "after.txt").read_bytes(), self.expected + b"progress = 42\n")
                    log = self.game('F["progress"] << 95\nF.Flush()', lenient=True)
                    self.assertEqual(log.count(b"are in memory only"), 1)
                    self.assertEqual(self.side.read_bytes(), saved)
                    self.assertEqual(self.path.read_bytes(), self.raw)

    def test_non_utf8_payload_and_unused_capacity_survive_and_unknown_tag_blocks_batch(self):
        def stock_record(payload):
            header = migration._build_synthetic_byond_516_sav()[:21]
            masks = bytes(b ^ ((0x3A + i * 9) & 255) for i, b in enumerate(payload))
            body = struct.pack("<IIBI", 0, 0xFFFFFFFF, 0, len(payload)) + masks + bytes(range(256))
            return header + struct.pack("<IB", len(body), 1) + body

        raw_text = bytes(range(1, 256)) + b"\r\n\xff\x15"
        raw = stock_record(b"\x01" + struct.pack("<H", len(raw_text)) + raw_text)
        snapshot, _ = migration.convert_one_savefile(raw, "byond_binary", self.dmrun, None, None, False)
        self.assertTrue(snapshot.endswith(raw))
        expected = migration.export_via_dmrun(raw, self.dmrun, False)
        self.assertIn(b"\xfe\xff", expected)
        self.path.write_bytes(snapshot)
        self.game('F["progress"] << 31\nF.Flush()')
        self.assertIn(raw, self.path.read_bytes())
        self.game('F.ExportText("/", file("after.txt"))')
        self.assertEqual((self.work / "after.txt").read_bytes(), expected + b"progress = 31\n")
        src = self.work / "unsupported"
        src.mkdir()
        (src / "a.sav").write_bytes(raw)
        dst = self.work / "dst"
        for invalid, reason in (
            (stock_record(b"\xfe"), "unsupported value tag"),
            (stock_record(b"\x0b\x02\x00.2"), "dangling object directory"),
            (stock_record(b"\x0c\x00\x00" + struct.pack("<I", 17)), "invalid reference"),
            (raw[:25] + b"\x02" + raw[26:], "invalid block flag"),
            (raw[:9] + struct.pack("<I", 517) + raw[13:], "requires BYOND 517"),
        ):
            with self.subTest(reason=reason):
                (src / "z.sav").write_bytes(invalid)
                with self.assertRaisesRegex(ValueError, reason):
                    migration.migrate_directory(src, dst, self.dmrun, use_bwrap=False)
                self.assertFalse(dst.exists())
                self.assertEqual((src / "z.sav").read_bytes(), invalid)

    def test_pack_pair_reopens_the_latest_overlay_without_a_companion(self):
        self.game('F["progress"] << 73\nF["caption"] << "航站"\nF.Flush()', True)
        pair = self.side.read_bytes()
        target = self.work / "snapshot" / "input.sav"
        before = migration.scan_savefiles(self.work)
        self.assertIsNone(before["sidecar_files"][0]["problem"])
        trial = migration.pack_pair(self.path, target, self.dmrun, use_bwrap=False, dry_run=True)
        self.assertEqual(trial["phase"], "dry_run")
        self.assertFalse(target.parent.exists())
        done = migration.pack_pair(self.path, target, self.dmrun, use_bwrap=False)
        self.assertEqual(done["phase"], "complete")
        self.assertEqual(done["snapshot_sha256"], trial["snapshot_sha256"])
        self.assertEqual(target.read_bytes(), b"DMRUN-SAVE-516\x00\x01" + pair[16:])
        with self.assertRaises(FileExistsError):
            migration.pack_pair(self.path, target, self.dmrun, use_bwrap=False)
        (target.parent / "types.dm").write_bytes((self.work / "types.dm").read_bytes())
        with patch.object(self, "work", target.parent):
            reopened = self.game('var/p\nvar/c\nF["progress"] >> p\nF["caption"] >> c\n'
                                 'world.log << "REOPENED [p] [c]"\nF["progress"] << 91\nF.Flush()')
            self.assertIn("REOPENED 73 航站".encode(), reopened)
            restarted = self.game('var/p\nF["progress"] >> p\nworld.log << "REOPENED [p]"')
            self.assertIn(b"REOPENED 91", restarted)
            identities = self.game("""var/list/L
F["objects"] >> L
var/datum/record/A = L[2]
var/datum/record/B = L[3]
var/list/P = L[7]
world.log << "ALIASES [A.peer == B] [B.peer == A] [A.shared == B.shared] [P[1] == A.shared]"
F["cycle"] >> L
world.log << "CYCLE [L[1] == L]" """)
            self.assertIn(b"ALIASES 1 1 1 1", identities)
            self.assertIn(b"CYCLE 1", identities)
            self.assertFalse(Path(str(target) + migration.SIDECAR_SUFFIX).exists())
        self.assertEqual(self.path.read_bytes(), self.raw)
        self.assertEqual(self.side.read_bytes(), pair)
        self.assertIn(b"ORIGINAL 73", self.game('var/p\nF["progress"] >> p\nworld.log << "ORIGINAL [p]"'))

    def test_pack_pair_requires_engine_validation_of_overlay_tree(self):
        self.game('F["progress"] << 4\nF.Flush()', True)
        pair = self.side.read_bytes()
        # A correct outer digest alone does not make this overlay valid.
        body = pair[48:] + b"\xff"
        broken = pair[:16] + bytes.fromhex(migration.sha256_bytes(body)) + body
        self.side.write_bytes(broken)
        target = self.work / "new.sav"
        with self.assertRaisesRegex(ValueError, "trailing data"):
            migration.pack_pair(self.path, target, self.dmrun, use_bwrap=False)
        self.assertFalse(target.exists())
        self.assertEqual(self.side.read_bytes(), broken)
        self.assertEqual(self.path.read_bytes(), self.raw)

    def test_changed_source_or_damaged_sidecar_cannot_fall_back(self):
        self.game('F["progress"] << 4\nF.Flush()', True)
        committed = self.side.read_bytes()
        other = bytearray(self.raw)
        other[17] ^= 1
        self.path.write_bytes(other)
        self.game('F["progress"] << 99', True, b"refusing stale sidecar")
        self.assertEqual(self.path.read_bytes(), other)
        self.assertEqual(self.side.read_bytes(), committed)
        self.path.write_bytes(self.raw)
        self.side.write_bytes(committed[:-1])
        self.game('F["progress"] << 99', True, b"SHA-256 mismatch")
        self.assertEqual(self.side.read_bytes(), committed[:-1])
        self.assertEqual(self.path.read_bytes(), self.raw)

    def test_pair_never_falls_back_in_lenient_mode_or_after_partial_restore(self):
        self.game('F["progress"] << 12\nF.Flush()', True)
        saved = self.side.read_bytes()
        program = 'F["progress"] << 77\nF.Flush()'
        for source, side, why in (
            (None, saved, b"refusing stale sidecar"),
            (b"", saved, b"refusing stale sidecar"),
            (migration.MARKER, saved, b"refusing stale sidecar"),
            (self.raw, saved[:-2], b"SHA-256 mismatch"),
            (self.raw, saved[:15] + b"\x02" + saved[16:], b"invalid DMRun savefile or sidecar version"),
        ):
            for enabled in (True, False):
                with self.subTest(reason=why, enabled=enabled, missing=source is None):
                    if source is None:
                        self.path.unlink(missing_ok=True)
                    else:
                        self.path.write_bytes(source)
                    self.side.write_bytes(side)
                    log = self.game(program, enabled, why, lenient=True)
                    self.assertIn(b"[savefile] invalid savefile", log)
                    self.assertEqual(self.path.read_bytes() if self.path.exists() else None, source)
                    self.assertEqual(self.side.read_bytes(), side)
        self.path.write_bytes(self.raw)
        self.side.write_bytes(saved)
        self.game('F.ExportText("/", file("restored.txt"))', True)
        self.assertEqual((self.work / "restored.txt").read_bytes(), self.expected + b"progress = 12\n")


if __name__ == "__main__":
    unittest.main()
