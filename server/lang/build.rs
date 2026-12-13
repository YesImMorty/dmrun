// The compiled image contains parser and builtin decisions as well as AST
// layouts. Rebuilding any frontend source invalidates older decisions.
use std::{collections::hash_map::DefaultHasher, fs, hash::{Hash, Hasher}, path::Path};

fn hash_sources(path: &Path, hash: &mut DefaultHasher) -> std::io::Result<()> {
    if path.is_dir() {
        let mut children = fs::read_dir(path)?.map(|e| e.map(|e| e.path())).collect::<Result<Vec<_>, _>>()?;
        children.sort();
        for child in children { hash_sources(&child, hash)?; }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        path.hash(hash);
        fs::read(path)?.hash(hash);
    }
    Ok(())
}

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=build.rs");
    let mut hash = DefaultHasher::new();
    hash_sources(Path::new("src"), &mut hash)?;
    println!("cargo:rustc-env=DMRUN_COMPILER_SCHEMA={:016x}", hash.finish());
    Ok(())
}
