//! `cargo xtask sync-skills`: `.claude/skills` made, or checked to be, the copy of
//! `.agents/skills`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{Result, workspace_root};

pub(super) fn sync_skills(check_only: bool) -> Result<()> {
    let root = workspace_root();
    let src = root.join(".agents").join("skills");
    let dst = root.join(".claude").join("skills");
    if !src.is_dir() {
        return Err(format!("{} not found", src.display()));
    }
    if check_only {
        let diffs = compare_dirs(&src, &dst)?;
        if diffs.is_empty() {
            println!("xtask: .claude/skills is identical to .agents/skills");
            return Ok(());
        }
        return Err(format!(
            ".claude/skills differs from .agents/skills (run `cargo xtask sync-skills`):\n  {}",
            diffs.join("\n  ")
        ));
    }
    if dst.exists() {
        fs::remove_dir_all(&dst).map_err(|e| format!("removing {}: {e}", dst.display()))?;
    }
    copy_dir(&src, &dst)?;
    println!("xtask: skills copied to {}", dst.display());
    Ok(())
}

fn list_files(base: &Path) -> Result<BTreeSet<PathBuf>> {
    let mut files = BTreeSet::new();
    if !base.exists() {
        return Ok(files);
    }
    let mut stack = vec![base.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| format!("reading {}: {e}", dir.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(base) {
                files.insert(rel.to_path_buf());
            }
        }
    }
    Ok(files)
}

fn compare_dirs(a: &Path, b: &Path) -> Result<Vec<String>> {
    let files_a = list_files(a)?;
    let files_b = list_files(b)?;
    let mut diffs = Vec::new();
    for rel in files_a.union(&files_b) {
        let (pa, pb) = (a.join(rel), b.join(rel));
        match (fs::read(&pa), fs::read(&pb)) {
            (Ok(x), Ok(y)) if x == y => {}
            (Ok(_), Ok(_)) => diffs.push(format!("content differs: {}", rel.display())),
            (Ok(_), Err(_)) => {
                diffs.push(format!("missing from .claude/skills: {}", rel.display()));
            }
            (Err(_), _) => diffs.push(format!("missing from .agents/skills: {}", rel.display())),
        }
    }
    Ok(diffs)
}

fn copy_dir(src: &Path, dst: &Path) -> Result<()> {
    for rel in list_files(src)? {
        let target = dst.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("creating {}: {e}", parent.display()))?;
        }
        // fs::copy keeps permissions (the scripts' executable bit) on Unix.
        fs::copy(src.join(&rel), &target)
            .map_err(|e| format!("copying to {}: {e}", target.display()))?;
    }
    Ok(())
}
