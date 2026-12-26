//! `cargo xtask script-guest`: builds the script runtime's guest again, after a change of its
//! C++ sources, of `wit/mossholm.wit` or of the Luau release (`tools/script_guest`). It needs
//! wasi-sdk, in `target/tools/` or where `WASI_SDK_PATH` says: nothing else of the repository
//! does, the built file being committed.

use std::path::PathBuf;
use std::process::Command;

use crate::{Result, workspace_root};

pub(super) fn script_guest() -> Result<()> {
    let root = workspace_root();
    let sdk = sdk().ok_or(
        "no wasi-sdk: put one in target/tools/ (github.com/WebAssembly/wasi-sdk releases) \
         or name its folder in WASI_SDK_PATH",
    )?;
    let manifest = root.join("tools/script_guest/Cargo.toml");
    let mut command = Command::new("cargo");
    command
        .args(["run", "--release", "--locked", "--manifest-path"])
        .arg(manifest)
        .arg("--")
        .arg(sdk);
    let status = command.status().map_err(|e| format!("cargo run: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("the guest was not built".to_owned())
    }
}

fn sdk() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("WASI_SDK_PATH") {
        return Some(named.into());
    }
    let tools = workspace_root().join("target/tools");
    let mut found: Vec<PathBuf> = std::fs::read_dir(tools)
        .ok()?
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("wasi-sdk-"))
                && path.join("bin").is_dir()
        })
        .collect();
    found.sort();
    found.pop()
}
