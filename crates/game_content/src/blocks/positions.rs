//! Where in a pack's files a mistake found after parsing is written: the rules judge blocks already
//! read, which keep no position but their components', so what they say of the rest names the block
//! alone. Looked for again in the text, once there is something to say, so a pack without a mistake
//! pays nothing.

use super::packs::PackSource;
use crate::{ContentError, LoadError, pack::PackManifest};

/// `error` with the file and the line of each mistake that had none. `manifests` are those of
/// `packs`, in the same order.
pub(super) fn placed<S: AsRef<str>>(
    error: LoadError,
    packs: &[PackSource<'_, S>],
    manifests: &[PackManifest],
) -> LoadError {
    let LoadError::Invalid(errors) = error else {
        return error;
    };
    LoadError::Invalid(
        errors
            .into_iter()
            .map(|error| place(error, packs, manifests))
            .collect(),
    )
}

fn place<S: AsRef<str>>(
    mut error: ContentError,
    packs: &[PackSource<'_, S>],
    manifests: &[PackManifest],
) -> ContentError {
    // What to look for: a field, then a text from there on.
    let quoted = |text: &str| format!("\"{text}\"");
    let (block, field, text) = match &mut error {
        // The tag's name ends the string that holds it, `#` before it or not.
        ContentError::UnknownTag { file, tag }
        | ContentError::TagOutOfReach { file, tag, .. }
        | ContentError::DuplicateTag { file, tag } => {
            if let Some(src) = text_of(file, packs) {
                let (line, _) = position(src, "", &format!("{tag}\"")).unwrap_or((1, 1));
                file.push_str(&format!(":{line}"));
            }
            return error;
        }
        // A rule on a whole list or on a flag: `at` starts with the field.
        ContentError::Component {
            file,
            line,
            col,
            at,
            ..
        } if *line == 0 => {
            if let Some(src) = text_of(file, packs) {
                let field = at.split('[').next().unwrap_or_default();
                (*line, *col) = position(src, "", &format!("{field}:")).unwrap_or(start(src));
            }
            return error;
        }
        ContentError::OpaqueCutout(block) => (block.clone(), "", "render:".to_owned()),
        ContentError::NameTooLong { name, .. } | ContentError::Duplicate(name) => {
            (name.clone(), "", "(".to_owned())
        }
        ContentError::StateNameTooLong { block, .. }
        | ContentError::TooManyStates { block, .. } => {
            (block.clone(), "", "properties:".to_owned())
        }
        ContentError::InvalidProperty {
            block, property, ..
        } => (block.clone(), "", quoted(property)),
        ContentError::InvalidDefault {
            block, property, ..
        } => (block.clone(), "default:", quoted(property)),
        ContentError::InvalidAlias { block, alias, .. }
        | ContentError::SharedAlias {
            second: block,
            alias,
            ..
        } => (block.clone(), "aliases:", quoted(alias)),
        _ => return error,
    };
    let Some((pack_id, stem)) = block.split_once(':') else {
        return error;
    };
    let pack = packs
        .iter()
        .zip(manifests)
        .find(|(_, manifest)| manifest.id == pack_id)
        .map(|(pack, _)| pack);
    let Some(pack) = pack else {
        return error;
    };
    let file = format!("{}/blocks/{stem}.ron", pack.dir);
    let Some(src) = text_of(&file, packs) else {
        return error;
    };
    let (file, (line, col)) = match position(src, field, &text) {
        Some(found) => (file, found),
        // A former name its file does not write comes from the pack's `former_ids`.
        None if field == "aliases:" => (
            format!("{}/pack.ron", pack.dir),
            position(pack.manifest, "", "former_ids:").unwrap_or(start(pack.manifest)),
        ),
        None => (file, start(src)),
    };
    ContentError::InFile {
        file,
        line,
        col,
        error: Box::new(error),
    }
}

/// The text of the block file messages call `file`.
fn text_of<'a, S: AsRef<str>>(file: &str, packs: &'a [PackSource<'_, S>]) -> Option<&'a str> {
    packs.iter().find_map(|pack| {
        let path = file.strip_prefix(pack.dir)?.strip_prefix("/blocks/")?;
        let (_, src) = pack
            .block_files
            .iter()
            .find(|(name, _)| name.as_ref() == path)?;
        Some(src.as_ref())
    })
}

/// The 1-based line and column of the first `text` from the line of `field` on, comment lines
/// skipped (the same limits as [`line_of`](crate::line_of): `ron` keeps no positions).
fn position(src: &str, field: &str, text: &str) -> Option<(usize, usize)> {
    src.lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .skip_while(|(_, line)| !line.contains(field))
        .find_map(|(index, line)| {
            let (before, _) = line.split_once(text)?;
            Some((index + 1, before.chars().count() + 1))
        })
}

/// Where the block or the manifest itself starts.
fn start(src: &str) -> (usize, usize) {
    position(src, "", "(").unwrap_or((1, 1))
}
