use sha2::{Digest, Sha256};
use std::path::Path;

// Studio can edit examples/hello in place. Keep testing the captured DreamMaker
// bytes even in a dirty worktree, without writing to it or requiring Git in a
// clean source distribution.
pub fn stock_icon(name: &str) -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = format!("examples/hello/icons/{name}");
    let bytes = std::fs::read(root.join(&path)).unwrap();
    if name == "floors.dmi"
        && format!("{:x}", Sha256::digest(&bytes))
            != "7330354afbd49a6a25c65c719aca065f201db97be2395d1585a3c9633a40d517"
    {
        let out = std::process::Command::new("git")
            .current_dir(root)
            .args(["show", &format!("HEAD:{path}")])
            .output()
            .unwrap();
        assert!(out.status.success(), "missing stock {path}");
        return out.stdout;
    }
    bytes
}
