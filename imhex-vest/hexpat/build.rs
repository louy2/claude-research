//! Optionally embeds a Z3 build in the `hexpat` binary.
//!
//! If `HEXPAT_EMBED_Z3` names a directory at build time, every file in it
//! is compiled into the binary and unpacked to a per-user cache directory
//! the first time a solver is needed (`src/smt.rs`). The directory has to
//! hold the solver itself (`z3`, or `z3.exe` for Windows) and whatever
//! that binary needs next to it; `scripts/fetch-z3.py` fills one.
//! Without the variable nothing is embedded and Z3 is looked for at run
//! time only.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=HEXPAT_EMBED_Z3");
    println!("cargo:rustc-check-cfg=cfg(hexpat_embedded_z3)");

    let Some(dir) = env::var_os("HEXPAT_EMBED_Z3").filter(|d| !d.is_empty()) else { return };
    let dir = fs::canonicalize(&dir).unwrap_or_else(|e| panic!("HEXPAT_EMBED_Z3={}: {}", PathBuf::from(&dir).display(), e));
    println!("cargo:rerun-if-changed={}", dir.display());

    let solver = if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") { "z3.exe" } else { "z3" };
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {}", dir.display(), e)) {
        let entry = entry.expect("directory entry");
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().into_string().unwrap_or_else(|n| panic!("{:?}: file name is not UTF-8", n));
        files.push((name, path));
    }
    files.sort();
    if !files.iter().any(|(n, _)| n == solver) {
        panic!("HEXPAT_EMBED_Z3={}: no `{}` in it (scripts/fetch-z3.py fills such a directory)", dir.display(), solver);
    }

    // The tag names the cache directory, so that two builds with different
    // solvers do not overwrite each other's files. FNV-1a over names and
    // contents.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            hash = (hash ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    let mut list = String::new();
    for (name, path) in &files {
        let bytes = fs::read(path).unwrap_or_else(|e| panic!("{}: {}", path.display(), e));
        feed(name.as_bytes());
        feed(&[0]);
        feed(&(bytes.len() as u64).to_le_bytes());
        feed(&bytes);
        writeln!(list, "    ({:?}, include_bytes!({:?}) as &[u8]),", name, path.display().to_string()).unwrap();
    }
    let code = format!(
        "pub(crate) const SOLVER: &str = {:?};\npub(crate) const TAG: &str = \"{:016x}\";\npub(crate) static FILES: &[(&str, &[u8])] = &[\n{}];\n",
        solver, hash, list
    );
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("embedded_z3.rs");
    fs::write(&out, code).unwrap_or_else(|e| panic!("{}: {}", out.display(), e));
    println!("cargo:rustc-cfg=hexpat_embedded_z3");
}
