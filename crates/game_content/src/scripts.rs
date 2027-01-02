//! The scripts of a set of packs (ADR 0050): `scripts/<name>.luau` is the script `pack:name`,
//! whose text the server runs.
//!
//! Read by the server alone: neither in the content hash nor sent to clients (INV-17). What a
//! text means is the runtime's business (`game_script`): only names and sizes are judged here.

use crate::{ContentError, LoadError, file_stem, pack::PackManifest};

/// The most scripts a set of packs may have.
pub const MAX_SCRIPTS: usize = 64;
/// The most bytes one script may have.
pub const MAX_SCRIPT_BYTES: usize = 64 * 1024;

/// One pack's `scripts/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct ScriptSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// The `(file name, text)` pairs of the folder, sorted by name.
    pub files: &'a [(S, S)],
}

/// One script of a pack.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PackScript {
    /// `pack:name`.
    pub name: String,
    pub source: String,
    /// Its pack's `data_version`.
    pub data_version: u32,
    /// Whether its pack knows of other realms than the main one.
    pub realms: bool,
}

/// The scripts of `packs`, in the order given, those of one pack by name.
///
/// # Errors
///
/// Every file that is not a script's, too large, or one script too many.
pub fn load_scripts<S: AsRef<str>>(
    packs: &[ScriptSource<'_, S>],
) -> Result<Vec<PackScript>, LoadError> {
    let mut errors = Vec::new();
    let mut scripts = Vec::new();
    for pack in packs {
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/scripts/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "luau") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "luau",
                });
                continue;
            };
            if text.len() > MAX_SCRIPT_BYTES {
                let message = format!("{} bytes, at most {MAX_SCRIPT_BYTES}", text.len());
                errors.push(ContentError::Script { at: file, message });
                continue;
            }
            scripts.push(PackScript {
                name: format!("{}:{stem}", pack.manifest.id),
                source: text.to_owned(),
                data_version: pack.manifest.data_version,
                realms: pack.manifest.realms,
            });
        }
    }
    if scripts.len() > MAX_SCRIPTS {
        errors.push(ContentError::Script {
            at: "scripts".to_owned(),
            message: format!("{} scripts, at most {MAX_SCRIPTS}", scripts.len()),
        });
    }
    if errors.is_empty() {
        Ok(scripts)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_manifest;

    fn loaded(files: &[(&str, &str)]) -> Result<Vec<PackScript>, LoadError> {
        let manifest =
            parse_manifest(r#"(id: "ns", version: "0.1.0", api_version: 1)"#).expect("a manifest");
        load_scripts(&[ScriptSource {
            dir: "content/ns",
            manifest: &manifest,
            files,
        }])
    }

    #[test]
    fn a_script_is_named_by_its_pack_and_file() {
        let scripts = loaded(&[("rules.luau", "print(1)")]).expect("loads");
        assert_eq!(
            scripts,
            [PackScript {
                name: "ns:rules".to_owned(),
                source: "print(1)".to_owned(),
                data_version: 0,
                realms: false,
            }]
        );
    }

    #[test]
    fn what_is_no_script_is_refused_with_every_fault() {
        let large = " ".repeat(MAX_SCRIPT_BYTES + 1);
        let error =
            loaded(&[("a.lua", ""), ("large.luau", &large), ("B.luau", "")]).expect_err("refused");
        let text = error.to_string();
        for file in ["a.lua", "large.luau", "B.luau"] {
            assert!(text.contains(file), "{text}");
        }
    }

    #[test]
    fn too_many_scripts_are_refused() {
        let names: Vec<String> = (0..=MAX_SCRIPTS).map(|n| format!("s{n}.luau")).collect();
        let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "")).collect();
        assert!(loaded(&files).is_err());
    }
}
