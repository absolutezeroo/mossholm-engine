//! The files of the repository a delivered game holds, and those that may not be shared.

use std::fs;
use std::path::Path;

use crate::{Result, output};

/// Files of the top folder a delivered game holds, beside the whole of `content/`.
const TOP_FILES: &[&str] = &["LICENSE", "THIRD_PARTY_NOTICES.md"];

/// Files (from the repository's root) whose licence is not settled, and why: no archive to share
/// holds one. A line leaves this list once the question is answered in the pack's `CREDITS.md`, or
/// once the file is replaced.
const UNSETTLED: &[(&str, &str)] = &[
    (
        "content/mossholm_survival/assets/textures/blocks/fan_front.png",
        "a remake after a mod under the GPL version 2: does it bind the remake?",
    ),
    (
        "content/mossholm_survival/assets/textures/blocks/fan_side.png",
        "a remake after a mod under the GPL version 2: does it bind the remake?",
    ),
    (
        "content/mossholm_survival/assets/textures/blocks/conveyor_belt_top.png",
        "a remake after a mod whose licence asks for permission before its assets are copied",
    ),
    (
        "content/mossholm_survival/assets/textures/blocks/conveyor_belt_side.png",
        "a remake after a mod whose licence asks for permission before its assets are copied",
    ),
    (
        "content/mossholm_survival/assets/textures/blocks/amber_block_side.png",
        "a remake after a mod whose name was not written down",
    ),
    (
        "content/mossholm_survival/assets/textures/blocks/amber_block_side_glow.png",
        "made from `amber_block_side.png`",
    ),
    (
        "content/mossholm_survival/assets/textures/blocks/amber_block_top.png",
        "a remake after a mod whose name was not written down",
    ),
    (
        "content/mossholm_survival/assets/textures/blocks/amber_block_top_glow.png",
        "made from `amber_block_top.png`",
    ),
];

/// A file of the archive that comes from the repository, at the same place in both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// From the repository's root, with `/`.
    pub path: String,
    pub bytes: u64,
}

/// The files of the archive that come from the repository: what git tracks, so that nothing kept
/// out of it on purpose (a purchased asset, a local try) is delivered.
pub fn files(root: &Path) -> Result<Vec<File>> {
    let list = |args: &[&str]| -> Result<Vec<String>> {
        let mut all = vec!["ls-files", "-z"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["--", "content"]);
        all.extend_from_slice(TOP_FILES);
        Ok(names(&output("git", &all)?))
    };
    let forbidden = list(&["--cached", "--ignored", "--exclude-standard"])?;
    if !forbidden.is_empty() {
        return Err(format!(
            "files `.gitignore` keeps out of the repository were added to it all the same (their \
             licence may forbid sharing them):\n  {}",
            forbidden.join("\n  ")
        ));
    }
    let tracked = list(&[])?;
    if let Some(missing) = TOP_FILES
        .iter()
        .find(|file| !tracked.iter().any(|path| path == *file))
    {
        return Err(format!("no {missing} in the repository"));
    }
    let uncredited = uncredited(&tracked, |credits| {
        fs::read_to_string(root.join(credits)).unwrap_or_default()
    });
    if !uncredited.is_empty() {
        return Err(format!(
            "block textures without a line in their pack's CREDITS.md:\n  {}",
            uncredited.join("\n  ")
        ));
    }
    tracked
        .into_iter()
        .map(|path| {
            let bytes = fs::metadata(root.join(&path))
                .map_err(|e| format!("reading {path}: {e}"))?
                .len();
            Ok(File { path, bytes })
        })
        .collect()
}

/// The paths of a `git ls-files -z`.
fn names(listed: &str) -> Vec<String> {
    listed
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The block textures whose file name is nowhere in the `CREDITS.md` of their pack, which `read`
/// gives by its path: nobody could say whether they may be shared.
fn uncredited(tracked: &[String], read: impl Fn(&str) -> String) -> Vec<String> {
    let mut credits: Vec<(String, String)> = Vec::new();
    let mut found = Vec::new();
    for path in tracked {
        let mut parts = path.splitn(3, '/');
        let (Some(top), Some(pack), Some(inside)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let Some(name) = inside
            .strip_prefix("assets/textures/blocks/")
            .filter(|name| name.ends_with(".png"))
        else {
            continue;
        };
        let file = format!("{top}/{pack}/CREDITS.md");
        if !credits.iter().any(|(known, _)| *known == file) {
            let text = read(&file);
            credits.push((file.clone(), text));
        }
        let named = credits
            .iter()
            .any(|(known, text)| *known == file && text.contains(&format!("`{name}`")));
        if !named {
            found.push(path.clone());
        }
    }
    found
}

/// The files of the archive whose licence is not settled, with the reason.
pub fn unsettled(files: &[File]) -> Vec<(&'static str, &'static str)> {
    UNSETTLED
        .iter()
        .filter(|(path, _)| files.iter().any(|file| file.path == *path))
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace_root;

    fn file(path: &str) -> File {
        File {
            path: path.to_owned(),
            bytes: 1,
        }
    }

    #[test]
    fn a_file_whose_licence_is_not_settled_is_told() {
        let (path, why) = UNSETTLED[0];
        let files = [file("content/a/pack.ron"), file(path)];
        assert_eq!(unsettled(&files), [(path, why)]);
        assert!(unsettled(&files[..1]).is_empty());
    }

    /// A line whose file was renamed would let it through under its new name.
    #[test]
    fn every_unsettled_file_is_still_there() {
        for (path, _) in UNSETTLED {
            assert!(workspace_root().join(path).is_file(), "{path} is gone");
        }
    }

    #[test]
    fn a_texture_nobody_credits_is_found() {
        let tracked = [
            "LICENSE",
            "content/a/pack.ron",
            "content/a/assets/textures/blocks/known.png",
            "content/a/assets/textures/blocks/known.mossmeta",
            "content/a/assets/textures/blocks/own.png",
            "content/b/assets/textures/blocks/known.png",
        ]
        .map(str::to_owned);
        let read = |file: &str| match file {
            "content/a/CREDITS.md" => "- `known.png`\n- `my_own.png`".to_owned(),
            _ => String::new(),
        };
        assert_eq!(
            uncredited(&tracked, read),
            [
                "content/a/assets/textures/blocks/own.png",
                "content/b/assets/textures/blocks/known.png"
            ]
        );
    }

    #[test]
    fn a_listing_is_cut_at_its_ends_of_names() {
        assert_eq!(names("a b.png\0c\0"), ["a b.png", "c"]);
        assert!(names("").is_empty());
    }
}
