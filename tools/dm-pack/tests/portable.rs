use dmrun_pack::bundle::{build_bundle, unpack_bundle, BuildOptions};
use dmrun_pack::rsc::{byond_content_crc, extract_rsc, inspect_rsc, sanitize_relative_path};
use std::fs;

#[test]
fn portable_names_reject_aliases_and_device_paths() {
    for name in [
        "",
        ".",
        "../out",
        "/a",
        "a//b",
        "a/./b",
        "a/..",
        "a/b.",
        "a/b ",
        "C:foo",
        "C:/x",
        "file:ads",
        "aux.json",
        "a/NuL",
        "com1.bin",
        "LPT²",
        r"\\?\C:\test",
        r"a\b",
        "a\0b",
    ] {
        assert!(sanitize_relative_path(name).is_err(), "{name:?}");
    }
    assert!(sanitize_relative_path("素材/COM12.png").is_ok());
}

#[test]
fn sorted_bundle_is_root_independent_and_replaces_existing_output() {
    let tmp = tempfile::tempdir().unwrap();
    let mut outputs = Vec::new();
    for root in ["One", "two 空"] {
        let dir = tmp.path().join(root);
        fs::create_dir_all(dir.join("icons")).unwrap();
        let dme = dir.join("world.dme");
        fs::write(&dme, "/obj/item\n\ticon = 'icons\\Test.dmi'\n").unwrap();
        let bytes = vec![123; 3 * 128 * 1024 + 7];
        fs::write(dir.join("icons/Test.dmi"), &bytes).unwrap();
        let pkg = dir.join("out.dmrunpkg");
        fs::write(&pkg, "old").unwrap();
        let report = build_bundle(&dme, &pkg, &BuildOptions::default()).unwrap();
        let entries = report.manifest.entries;
        assert_eq!(
            entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
            ["icons/Test.dmi", "world.dme"]
        );
        assert_eq!(
            entries[0].byond_crc32,
            Some(format!("{:08x}", byond_content_crc(&bytes)))
        );
        unpack_bundle(&pkg, &dir.join("out")).unwrap();
        assert_eq!(fs::read(dir.join("out/icons/Test.dmi")).unwrap(), bytes);
        outputs.push(fs::read(pkg).unwrap());
        let original = fs::read(&dme).unwrap();
        assert!(build_bundle(&dme, &dme, &BuildOptions::default()).is_err());
        assert_eq!(fs::read(&dme).unwrap(), original);
    }
    assert_eq!(outputs[0], outputs[1]);
}

fn record(name: &[u8], data: &[u8]) -> Vec<u8> {
    let mut raw = Vec::from(((17 + name.len() + data.len()) as u32).to_le_bytes());
    raw.extend([1, 3]);
    raw.extend(byond_content_crc(data).to_le_bytes());
    raw.extend([0; 8]);
    raw.extend((data.len() as u32).to_le_bytes());
    raw.extend(name);
    raw.extend(data);
    raw
}

#[test]
fn rsc_crosses_buffers_skips_deleted_and_checks_names_and_lengths() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.rsc");
    let mut raw = record(b"old\0", b"unused");
    raw[4] = 0;
    let data = vec![42; 300_000];
    raw.extend(record(b"icons\\test.dmi\0", &data));
    raw.extend(record(b"empty\0", b""));
    fs::write(&file, raw).unwrap();
    let out = dir.path().join("out");
    let summary = extract_rsc(&file, &out).unwrap();
    assert_eq!((summary.deleted_records, summary.valid_crc_records), (1, 2));
    assert_eq!(fs::read(out.join("icons/test.dmi")).unwrap(), data);
    assert!(out.join("empty").exists());
    let mut bad_len = record(b"a\0", b"");
    bad_len[18] = 10;
    for bad in [
        vec![0; 21],
        vec![255; 22],
        record(b"no-nul", b""),
        record(&[65; 4097], b""),
        bad_len,
    ] {
        fs::write(&file, bad).unwrap();
        assert!(inspect_rsc(&file).is_err());
    }
    fs::write(
        &file,
        [record(b"test\0", b""), record(b"TEST\0", b"")].concat(),
    )
    .unwrap();
    assert!(extract_rsc(&file, &out).is_err());
}

#[cfg(unix)]
#[test]
fn rsc_rejects_linked_parents_and_files() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    fs::create_dir(&out).unwrap();
    let file = dir.path().join("test.rsc");
    let original = dir.path().join("original");
    fs::write(&original, b"safe").unwrap();
    symlink(dir.path(), out.join("parent")).unwrap();
    symlink(&original, out.join("link")).unwrap();
    for name in [b"parent/original\0".as_slice(), b"link\0"] {
        fs::write(&file, record(name, b"new")).unwrap();
        assert!(extract_rsc(&file, &out).is_err());
        assert_eq!(fs::read(&original).unwrap(), b"safe");
    }
}

#[test]
fn crc_failure_reports_corruption_without_replacing_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("bad.rsc");
    let dest = dir.path().join("icon.dmi");
    fs::write(&dest, b"original").unwrap();
    let mut bytes = record(b"icon.dmi\0", b"replacement");
    bytes[6] ^= 1;
    fs::write(&archive, bytes).unwrap();
    assert_eq!(inspect_rsc(&archive).unwrap().valid_crc_records, 0);
    assert!(extract_rsc(&archive, dir.path()).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"original");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn case_collisions_and_escaping_links_fail_before_output_replacement() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("world");
    let locales = root.join("i18n");
    fs::create_dir_all(&locales).unwrap();
    let pkg = dir.path().join("game.dmrunpkg");
    let dme = root.join("game.dme");
    fs::write(&pkg, b"original").unwrap();
    fs::write(&dme, "/world\n\tname = \"Demo\"\n").unwrap();
    fs::write(locales.join("en.json"), "{}").unwrap();
    fs::write(locales.join("EN.json"), "{}").unwrap();
    let err = build_bundle(&dme, &pkg, &BuildOptions::default()).unwrap_err();
    assert!(err.to_string().contains("case-colliding"));
    symlink(&pkg, root.join("dmrun.json")).unwrap();
    let err = build_bundle(&dme, &pkg, &BuildOptions::default()).unwrap_err();
    assert!(err.to_string().contains("escapes world root"));
    assert_eq!(fs::read(&pkg).unwrap(), b"original");
}
