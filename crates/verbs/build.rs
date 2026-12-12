//! Builds the verbs in `guests` into WebAssembly components and lists them
//! for the crate, so every verb that ships is built from its source.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo"));
    let guests = manifest.join("guests");
    let target = out.join("guests");
    println!("cargo::rerun-if-changed=guests");
    println!("cargo::rerun-if-changed=wit");

    // The same cargo and rustc as this build, but none of the flags meant
    // for the machine Trice runs on.
    let built = Command::new(env::var_os("CARGO").expect("set by cargo"))
        .args(["build", "--release", "--target", "wasm32-wasip2"])
        .arg("--manifest-path")
        .arg(guests.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .output()
        .expect("cargo starts");
    if !built.status.success() {
        panic!(
            "building the verbs failed; they need the wasm32-wasip2 target \
             (rustup target add wasm32-wasip2)\n{}",
            String::from_utf8_lossy(&built.stderr)
        );
    }

    let components = target.join("wasm32-wasip2").join("release");
    let verb = |dir: &Path| {
        let name = dir.file_name().expect("a folder").to_string_lossy();
        let wasm = components.join(format!("{}.wasm", name.replace('-', "_")));
        format!(
            "(include_str!({:?}), include_bytes!({:?}))",
            dir.join("verb.json"),
            wasm
        )
    };

    let mut builtin: Vec<PathBuf> = fs::read_dir(guests.join("builtin"))
        .expect("guests/builtin exists")
        .map(|entry| entry.expect("readable").path())
        .collect();
    builtin.sort();
    let listed: Vec<String> = builtin.iter().map(|dir| verb(dir)).collect();
    let code = format!(
        "/// The verbs that ship with Trice: each contract with its component.\n\
         pub(crate) const BUILTIN: &[(&str, &[u8])] = &[{}];\n\
         /// A component that tries what a verb must not manage.\n\
         #[cfg(test)]\n\
         pub(crate) const PROBE: (&str, &[u8]) = {};\n",
        listed.join(", "),
        verb(&guests.join("probe"))
    );
    fs::write(out.join("guests.rs"), code).expect("OUT_DIR is writable");
}
