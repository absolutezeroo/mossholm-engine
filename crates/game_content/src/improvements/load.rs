//! Reads the improvements of a set of packs (`rules/improvements/<name>.ron`), every error collected. The items they are
//! on and the statuses they give are looked for once those are read ([`crate::pack_rules`]).

use std::collections::BTreeMap;

use super::{ImprovementRules, MAX_IMPROVEMENT_FILE_BYTES, MAX_IMPROVEMENTS, PackImprovements};
use crate::pack::PackManifest;
use crate::{ContentError, LoadError, file_stem, parse_ron_with};

/// One pack's `rules/improvements/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct ImprovementSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Every improvement of `packs`, each sound by itself.
pub fn read_improvements<S: AsRef<str>>(
    packs: &[ImprovementSource<'_, S>],
) -> Result<PackImprovements, LoadError> {
    let mut errors = Vec::new();
    let mut read = BTreeMap::new();
    for pack in packs {
        for (path, text) in pack.files {
            let (path, text) = (path.as_ref(), text.as_ref());
            let file = format!("{}/rules/improvements/{path}", pack.dir);
            let Some(stem) = file_stem(path, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let rules = match parse(&file, text) {
                Ok(rules) => rules,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            let found = rules.problems(pack.manifest);
            errors.extend(found.into_iter().map(|message| wrong(&file, message)));
            read.insert(format!("{}:{stem}", pack.manifest.id), rules);
        }
    }
    if read.len() > MAX_IMPROVEMENTS {
        let message = format!("{}, at most {MAX_IMPROVEMENTS}", read.len());
        errors.push(wrong("improvements", message));
    }
    if errors.is_empty() {
        Ok(PackImprovements(read))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn wrong(at: &str, message: String) -> ContentError {
    ContentError::Improvement {
        at: at.to_owned(),
        message,
    }
}

fn parse(file: &str, text: &str) -> Result<ImprovementRules, ContentError> {
    if text.len() > MAX_IMPROVEMENT_FILE_BYTES {
        let message = format!("a file of more than {MAX_IMPROVEMENT_FILE_BYTES} bytes");
        return Err(wrong(file, message));
    }
    // `implicit_some`: the file writes `group: "mymod:edge"`, not `Some("mymod:edge")`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}
