mod common;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn dmrun_pack_bin() -> &'static str {
    env!("CARGO_BIN_EXE_dmrun-pack")
}

#[test]
fn build_inspect_verify_unpack_hello_world_bit_for_bit() {
    let root = repo_root();
    let hello_dir = root.join("examples/hello");
    let hello_dme = hello_dir.join("hello.dme");
    let tmp = tempfile::tempdir().unwrap();
    let pkg1 = tmp.path().join("hello-1.dmrunpkg");
    let pkg2 = tmp.path().join("hello-2.dmrunpkg");
    let unpack_dir = tmp.path().join("unpacked");

    // 1. Build twice and assert byte-for-byte determinism.
    for pkg in [&pkg1, &pkg2] {
        let out = Command::new(dmrun_pack_bin())
            .args(["build", hello_dme.to_str().unwrap(), "-o", pkg.to_str().unwrap(), "--json"])
            .output()
            .expect("run dmrun-pack build");
        assert!(
            out.status.success(),
            "build failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let bytes1 = fs::read(&pkg1).unwrap();
    let bytes2 = fs::read(&pkg2).unwrap();
    assert_eq!(bytes1, bytes2, ".dmrunpkg builds must be deterministic");

    // 2. Inspect manifest summary.
    let inspect_out = Command::new(dmrun_pack_bin())
        .args(["inspect", pkg1.to_str().unwrap(), "--json"])
        .output()
        .expect("run dmrun-pack inspect");
    assert!(
        inspect_out.status.success(),
        "inspect failed: {}",
        String::from_utf8_lossy(&inspect_out.stderr)
    );
    let inspect: Value = serde_json::from_slice(&inspect_out.stdout).unwrap();
    assert_eq!(inspect["format_version"], Value::from(1));
    assert_eq!(inspect.pointer("/manifest/world_name"), Some(&Value::from("Hello Station")));
    assert_eq!(inspect.pointer("/manifest/entry_dme"), Some(&Value::from("hello.dme")));
    assert!(inspect.pointer("/manifest/stats/types").unwrap().as_u64().unwrap() >= 30);
    assert!(inspect.pointer("/manifest/stats/procs").unwrap().as_u64().unwrap() >= 300);

    let entries = inspect
        .pointer("/manifest/entries")
        .and_then(Value::as_array)
        .unwrap();
    let entry_paths: Vec<&str> = entries
        .iter()
        .filter_map(|e| e["path"].as_str())
        .collect();
    for expected in [
        "hello.dme",
        "code/helpers.dm",
        "code/world.dm",
        "code/mobs.dm",
        "code/objs.dm",
        "maps/hello.dmm",
        "icons/floors.dmi",
        "icons/walls.dmi",
        "icons/pets.dmi",
        "icons/toy.dmi",
        "dmrun.json",
        "i18n/zh-Hans.json",
    ] {
        assert!(
            entry_paths.contains(&expected),
            "missing expected entry `{expected}` in {entry_paths:?}"
        );
    }

    // Verify BYOND content CRC recorded for icons matches stock DreamMaker IDs.
    let floors_entry = entries
        .iter()
        .find(|e| e["path"].as_str() == Some("icons/floors.dmi"))
        .unwrap();
    assert_eq!(
        floors_entry["byond_crc32"].as_str(),
        Some(format!("{:08x}", dmrun_pack::rsc::byond_content_crc(
            &fs::read(hello_dir.join("icons/floors.dmi")).unwrap()
        )).as_str()),
        "unexpected BYOND CRC for floors.dmi"
    );

    // 3. Verify integrity.
    let verify_out = Command::new(dmrun_pack_bin())
        .args(["verify", pkg1.to_str().unwrap(), "--json"])
        .output()
        .expect("run dmrun-pack verify");
    assert!(
        verify_out.status.success(),
        "verify failed: {}",
        String::from_utf8_lossy(&verify_out.stderr)
    );
    let verify: Value = serde_json::from_slice(&verify_out.stdout).unwrap();
    assert_eq!(
        verify["verified_entries"].as_u64().unwrap() as usize,
        entries.len()
    );
    assert_eq!(
        verify["root_sha256"],
        inspect["manifest"]["root_sha256"]
    );

    // 4. Unpack and verify bit-for-bit match against source tree.
    let unpack_out = Command::new(dmrun_pack_bin())
        .args([
            "unpack",
            pkg1.to_str().unwrap(),
            "-o",
            unpack_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run dmrun-pack unpack");
    assert!(
        unpack_out.status.success(),
        "unpack failed: {}",
        String::from_utf8_lossy(&unpack_out.stderr)
    );
    for rel in &entry_paths {
        let orig = fs::read(hello_dir.join(rel)).unwrap();
        let extracted = fs::read(unpack_dir.join(rel)).unwrap();
        assert_eq!(orig, extracted, "unpacked file differs for {rel}");
    }

    // 5. Boot unpacked self-contained directory directly with `dmrun` if present.
    for rel_bin in [
        "server/target/fast-release/dmrun",
        "server/target/release/dmrun",
    ] {
        let dmrun_bin = root.join(rel_bin);
        if dmrun_bin.is_file() {
            let run = Command::new(&dmrun_bin)
                .args([
                    "run",
                    unpack_dir.join("hello.dme").to_str().unwrap(),
                    "--headless",
                    "--fast",
                    "--ticks",
                    "2",
                    "--no-cache",
                ])
                .output()
                .expect("run dmrun on unpacked bundle");
            assert!(
                run.status.success(),
                "unpacked world failed to run: {}",
                String::from_utf8_lossy(&run.stderr)
            );
            let combined = format!(
                "{}{}",
                String::from_utf8_lossy(&run.stdout),
                String::from_utf8_lossy(&run.stderr)
            );
            assert!(
                combined.contains("Hello Station up: 15x11, 3 kinds of toy"),
                "expected world.log output from unpacked bundle, got: {combined}"
            );
            break;
        }
    }
}

#[test]
fn tamper_detection_rejects_header_manifest_payload_and_trailing_corruption() {
    let hello_dme = repo_root().join("examples/hello/hello.dme");
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("hello.dmrunpkg");

    let build = Command::new(dmrun_pack_bin())
        .args(["build", hello_dme.to_str().unwrap(), "-o", pkg.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(build.status.success());

    let original = fs::read(&pkg).unwrap();
    let manifest_len = u32::from_le_bytes(original[48..52].try_into().unwrap()) as usize;
    let payload_start = 52 + manifest_len;

    // Case A: corrupted magic byte
    let mut bad_magic = original.clone();
    bad_magic[0] ^= 0xff;
    let p_magic = tmp.path().join("bad_magic.dmrunpkg");
    fs::write(&p_magic, &bad_magic).unwrap();
    assert!(
        !Command::new(dmrun_pack_bin())
            .args(["verify", p_magic.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success(),
        "corrupted magic should fail verify"
    );

    // Case B: single flipped byte inside manifest.json
    let mut bad_manifest = original.clone();
    bad_manifest[60] ^= 0x01;
    let p_manifest = tmp.path().join("bad_manifest.dmrunpkg");
    fs::write(&p_manifest, &bad_manifest).unwrap();
    let out_m = Command::new(dmrun_pack_bin())
        .args(["verify", p_manifest.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!out_m.status.success(), "corrupted manifest should fail verify");
    assert!(
        String::from_utf8_lossy(&out_m.stderr).contains("manifest SHA-256 mismatch"),
        "expected manifest SHA-256 mismatch error: {}",
        String::from_utf8_lossy(&out_m.stderr)
    );

    // Case C: single flipped byte inside compressed payload
    let mut bad_payload = original.clone();
    let mid = payload_start + (original.len() - payload_start) / 2;
    bad_payload[mid] ^= 0x01;
    let p_payload = tmp.path().join("bad_payload.dmrunpkg");
    fs::write(&p_payload, &bad_payload).unwrap();
    assert!(
        !Command::new(dmrun_pack_bin())
            .args(["verify", p_payload.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success(),
        "corrupted compressed payload should fail verify"
    );
    assert!(
        !Command::new(dmrun_pack_bin())
            .args([
                "unpack",
                p_payload.to_str().unwrap(),
                "-o",
                tmp.path().join("bad_out").to_str().unwrap(),
            ])
            .output()
            .unwrap()
            .status
            .success(),
        "corrupted payload should fail unpack"
    );

    // Case D: appended trailing garbage byte
    let mut trailing = original.clone();
    trailing.push(0x42);
    let p_trailing = tmp.path().join("trailing.dmrunpkg");
    fs::write(&p_trailing, &trailing).unwrap();
    assert!(
        !Command::new(dmrun_pack_bin())
            .args(["verify", p_trailing.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success(),
        "trailing garbage should fail verify"
    );
}

#[test]
fn build_fails_on_missing_include_or_missing_resource() {
    let tmp = tempfile::tempdir().unwrap();

    // Missing resource literal
    let dme1 = tmp.path().join("missing_res.dme");
    fs::write(
        &dme1,
        "/obj/ghost\n\ticon = 'icons/does_not_exist.dmi'\n",
    )
    .unwrap();
    let out1 = Command::new(dmrun_pack_bin())
        .args([
            "build",
            dme1.to_str().unwrap(),
            "-o",
            tmp.path().join("out1.dmrunpkg").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!out1.status.success(), "missing resource should fail build");
    assert!(
        String::from_utf8_lossy(&out1.stderr).contains("icons/does_not_exist.dmi"),
        "expected missing resource path in error: {}",
        String::from_utf8_lossy(&out1.stderr)
    );

    // Missing #include
    let dme2 = tmp.path().join("missing_inc.dme");
    fs::write(&dme2, "#include \"no_such_file.dm\"\n").unwrap();
    let out2 = Command::new(dmrun_pack_bin())
        .args([
            "build",
            dme2.to_str().unwrap(),
            "-o",
            tmp.path().join("out2.dmrunpkg").to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!out2.status.success(), "missing include should fail build");
    assert!(
        String::from_utf8_lossy(&out2.stderr).contains("no_such_file.dm"),
        "expected missing include name in error: {}",
        String::from_utf8_lossy(&out2.stderr)
    );
}

#[test]
fn inspect_and_extract_stock_hello_rsc() {
    use sha2::{Digest, Sha256};

    let tmp = tempfile::tempdir().unwrap();
    let extract_dir = tmp.path().join("rsc_out");
    let rsc = tmp.path().join("hello.rsc");

    // Rehydrate the captured DreamMaker archive from its four tracked DMIs.
    // Keep the original order, IDs and timestamps, independent of the parser.
    let mut bytes = Vec::new();
    for (file, crc) in [
        ("floors.dmi", 0x639a797e_u32),
        ("walls.dmi", 0x045d028a),
        ("pets.dmi", 0x2744b2d7),
        ("toy.dmi", 0x58e8e372),
    ] {
        let name = format!("icons/{file}\0");
        let payload = common::stock_icon(file);
        let size = (17 + name.len() + payload.len()) as u32;
        bytes.extend(size.to_le_bytes());
        bytes.extend([1, 3]);
        for word in [crc, 1_794_996_122, 1_793_611_960, payload.len() as u32] {
            bytes.extend(word.to_le_bytes());
        }
        bytes.extend(name.as_bytes());
        bytes.extend(payload);
    }
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        "bdc1195f35a11baeb6ca5ca2473efeac40f6ea4e51275819874feac15b43a765",
        "test input must match the original stock hello.rsc byte for byte"
    );
    fs::write(&rsc, bytes).unwrap();

    let out = Command::new(dmrun_pack_bin())
        .args([
            "inspect-rsc",
            rsc.to_str().unwrap(),
            "--extract",
            extract_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run dmrun-pack inspect-rsc");
    assert!(
        out.status.success(),
        "inspect-rsc failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let summary: Value = serde_json::from_slice(&out.stdout).unwrap();
    let active = summary["active_records"].as_u64().unwrap();
    let valid_crc = summary["valid_crc_records"].as_u64().unwrap();
    assert!(active >= 4, "expected at least 4 active records in hello.rsc: {summary}");
    assert_eq!(active, valid_crc, "all active records in stock hello.rsc must pass BYOND CRC");

    // Verify extracted icons match disk copies bit-for-bit.
    let entries = summary["entries"].as_array().unwrap();
    for icon_name in ["floors.dmi", "walls.dmi", "pets.dmi", "toy.dmi"] {
        let found = entries
            .iter()
            .find(|e| e["name"].as_str().is_some_and(|n| n.ends_with(icon_name)))
            .unwrap_or_else(|| panic!("expected {icon_name} in hello.rsc entries: {entries:?}"));
        assert_eq!(found["crc_valid"], Value::from(true));
        let rel = found["name"].as_str().unwrap();
        let extracted_bytes = fs::read(extract_dir.join(rel)).unwrap();
        let disk_bytes = common::stock_icon(icon_name);
        assert_eq!(extracted_bytes, disk_bytes, "extracted RSC icon differs for {icon_name}");
    }
}
