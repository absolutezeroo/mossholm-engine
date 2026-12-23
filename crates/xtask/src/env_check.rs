//! `cargo xtask env-check`: the mechanical part of INV-22 (ADR 0020). Environment variables are
//! read only by the configuration layers, which allowlist them, validate them with every other
//! value and report them all at once; anywhere else a `std::env::var` would be a hidden,
//! unvalidated tunable.
//!
//! A text scan of every `.rs` file under `crates/`, comments skipped: it finds `env::var`,
//! `env::var_os`, `env::vars` and `env::vars_os`, written in full or imported (`use std::env::{var,
//! ..}`). An alias that hides the path (`use std::env as e;`) is for review to catch. Compile-time
//! `env!` and `option_env!` read the build's environment, not the player's: allowed.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{Result, workspace_root};

/// Where reading the environment is allowed, as paths relative to the workspace root with `/`.
const ALLOWED: &[(&str, &str)] = &[
    (
        "crates/game_server/src/config/",
        "the server's configuration layer (`server.ron`, `VOXEL_*` allowlist)",
    ),
    (
        "crates/game_client/src/settings/",
        "the client's settings layer (`client.ron`, `VOXEL_*` allowlist)",
    ),
    (
        "crates/game_content/src/config/",
        "the content packs' configuration source",
    ),
    (
        "crates/xtask/",
        "workspace automation, not the game: it has no tunables",
    ),
];

pub fn run() -> Result<()> {
    let root = workspace_root();
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files)?;
    files.sort();
    let mut violations = Vec::new();
    for file in &files {
        let relative = relative_path(&root, file);
        if allowed(&relative) {
            continue;
        }
        let text =
            fs::read_to_string(file).map_err(|e| format!("reading {}: {e}", file.display()))?;
        for line in env_reads(&text) {
            violations.push(format!("{relative}:{line}"));
        }
    }
    if violations.is_empty() {
        println!(
            "xtask: environment read only by the configuration layers ({} files scanned)",
            files.len()
        );
        return Ok(());
    }
    let allowed = ALLOWED
        .iter()
        .map(|(path, why)| format!("  {path}  ({why})"))
        .collect::<Vec<_>>()
        .join("\n");
    Err(format!(
        "environment variable read outside the configuration layers (INV-22, ADR 0020):\n{}\n\
         Add the value to the scope's config file and its `VOXEL_*` allowlist instead. Allowed \
         in:\n{allowed}",
        violations.join("\n")
    ))
}

/// Every `.rs` file under `dir`.
pub(crate) fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    files_with(dir, &["rs"], files)
}

/// Every file under `dir` whose extension is one of `extensions`.
pub(crate) fn files_with(dir: &Path, extensions: &[&str], files: &mut Vec<PathBuf>) -> Result<()> {
    let entries = fs::read_dir(dir).map_err(|e| format!("reading {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("reading {}: {e}", dir.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("reading {}: {e}", path.display()))?;
        if kind.is_dir() {
            files_with(&path, extensions, files)?;
        } else if path
            .extension()
            .is_some_and(|ext| extensions.iter().any(|wanted| ext == *wanted))
        {
            files.push(path);
        }
    }
    Ok(())
}

pub(crate) fn relative_path(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

fn allowed(relative: &str) -> bool {
    ALLOWED.iter().any(|(path, _)| relative.starts_with(path))
}

/// The 1-based lines of `text` that read the environment at run time.
fn env_reads(text: &str) -> Vec<usize> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| {
            let code = line.split("//").next().unwrap_or_default();
            code.contains("env::var") || (code.contains("env::{") && imports_var(code))
        })
        .map(|(index, _)| index + 1)
        .collect()
}

/// Whether a `use std::env::{...}` group names `var`, `var_os`, `vars` or `vars_os`.
fn imports_var(code: &str) -> bool {
    code.split(['{', '}', ',', ' ', ';'])
        .any(|item| matches!(item, "var" | "var_os" | "vars" | "vars_os"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_runtime_read() {
        let text = "fn a() {\n\
                    let x = std::env::var(\"VOXEL_X\");\n\
                    let y = env::var_os(\"Y\");\n\
                    for (k, v) in std::env::vars() {}\n\
                    }\n\
                    use std::env::{self, var};\n\
                    use std::env::vars_os;\n";
        assert_eq!(env_reads(text), [2, 3, 4, 6, 7]);
    }

    #[test]
    fn ignores_comments_build_time_reads_and_other_env_items() {
        let text = "// std::env::var(\"X\") in a comment\n\
                    /// `|name| std::env::var(name).ok()` in a doc comment\n\
                    let dir = env!(\"CARGO_MANIFEST_DIR\");\n\
                    let tag = option_env!(\"GIT_TAG\");\n\
                    let args = std::env::args();\n\
                    let tmp = std::env::temp_dir();\n\
                    use std::env::{self, VarError};\n\
                    let name = env::CONNECT_ADDR;\n";
        assert!(env_reads(text).is_empty(), "{:?}", env_reads(text));
    }

    #[test]
    fn only_the_configuration_layers_are_allowed() {
        assert!(allowed("crates/game_server/src/config/disk.rs"));
        assert!(allowed("crates/game_client/src/settings/disk.rs"));
        assert!(allowed("crates/game_content/src/config/source.rs"));
        assert!(allowed("crates/xtask/src/main.rs"));
        assert!(!allowed("crates/game_server/src/world.rs"));
        assert!(!allowed("crates/game_client/src/settings.rs"));
        assert!(!allowed("crates/game_sim/src/lib.rs"));
    }

    #[test]
    fn paths_are_relative_with_forward_slashes() {
        let root = Path::new("/w");
        let file = Path::new("/w/crates/a/src/b.rs");
        assert_eq!(relative_path(root, file), "crates/a/src/b.rs");
    }
}
