//! What the packs say of every item, whatever it is: `assets/ui/items.ron`. An item says its own in its look.

use serde::Deserialize;

use crate::lying_looks::LyingMoment;
use crate::pack::PackManifest;
use crate::{ContentError, LoadError, parse_ron_with};

/// The most bytes one `assets/ui/items.ron` may have, checked before it is parsed.
pub const MAX_EVERY_ITEM_FILE_BYTES: usize = 16 * 1024;

/// Contents of a pack's `assets/ui/items.ron`: what every item sounds and looks like when something happens to it,
/// over what the packs read before say.
///
/// ```ron
/// // content/mymod/assets/ui/items.ron: whatever breaks rings
/// (breaks: (sounds: ["ring"]))
/// ```
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EveryItem {
    /// Where its player stands, as the last use of an item is taken.
    pub breaks: Option<LyingMoment>,
}

/// What `files` say, each the `assets/ui/items.ron` of a pack, its folder as messages show it, in the order the
/// packs are read; every error collected.
pub fn load_every_item<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a PackManifest, &'a str)>,
) -> Result<EveryItem, LoadError> {
    let mut every = EveryItem::default();
    let mut errors = Vec::new();
    for (dir, manifest, text) in files {
        match read(&manifest.id, &format!("{dir}/assets/ui/items.ron"), text) {
            Ok(file) => every.breaks = file.breaks.or(every.breaks),
            Err(error) => errors.push(error),
        }
    }
    if errors.is_empty() {
        Ok(every)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn read(pack: &str, at: &str, text: &str) -> Result<EveryItem, ContentError> {
    let refused = |message: String| ContentError::ItemLook {
        at: at.to_owned(),
        message,
    };
    if text.len() > MAX_EVERY_ITEM_FILE_BYTES {
        let count = text.len();
        return Err(refused(format!(
            "{count} bytes, at most {MAX_EVERY_ITEM_FILE_BYTES}"
        )));
    }
    // `implicit_some`: a file writes `breaks: (...)`, not `Some((...))`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let mut file: EveryItem =
        parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
            file: at.to_owned(),
            error,
        })?;
    if let Some(moment) = &mut file.breaks {
        moment.check(pack, "breaks").map_err(refused)?;
    }
    Ok(file)
}
