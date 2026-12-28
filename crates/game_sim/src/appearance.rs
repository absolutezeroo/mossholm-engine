//! Players' looks by names (ADR 0043 amendment of 2026-12-21), shared by the server, which
//! resolves what a client declares, and the client, which resolves what the server replicates
//! against its own files: the wire's `Appearance` read as `game_content`'s `Look` and back.

use game_content::skins::{Look, SkinsDef};
use game_protocol::{Appearance, BoundedList, ColorChoice, LayerChoice, LookName};

// The wire's caps are the content's: a resolved look always fits the wire, and a look the
// wire carries is never cut by the content's caps.
const _: () = assert!(
    game_protocol::MAX_LOOK_LAYERS == game_content::skins::MAX_SKIN_LAYERS
        && game_protocol::MAX_LOOK_COLORS == game_content::skins::MAX_TINT_CHANNELS
        && game_protocol::MAX_LOOK_NAME_BYTES == game_content::skins::MAX_LOOK_NAME_BYTES
        && game_protocol::MAX_LOOK_PARTS == game_content::skins::MAX_LOOK_PARTS
        && game_protocol::MAX_WORN == game_content::screens::MAX_WORN_SLOTS as usize
);

/// The look `declared` resolves to on `def` (`game_content::skins::resolve_look`: never refused,
/// unknown names fall back to `def`'s defaults), by names again; `None` only if a resolved name
/// does not fit the wire (never for a `def` that `validate_skins` accepted).
#[must_use]
pub fn resolve_appearance(def: &SkinsDef, declared: &Appearance) -> Option<Appearance> {
    appearance_of(&game_content::skins::resolve_look(def, &look_of(declared)))
}

/// A look by names as the content reads it: a category or channel named twice keeps its last
/// choice.
#[must_use]
pub fn look_of(appearance: &Appearance) -> Look {
    Look {
        shape: appearance.shape.as_str().to_owned(),
        layers: appearance
            .layers
            .as_slice()
            .iter()
            .map(|c| (c.category.as_str().to_owned(), c.layer.as_str().to_owned()))
            .collect(),
        colors: appearance
            .colors
            .as_slice()
            .iter()
            .map(|c| (c.channel.as_str().to_owned(), c.entry))
            .collect(),
        parts: (appearance.parts.as_slice().iter())
            .map(|part| part.as_str().to_owned())
            .collect(),
    }
}

/// `look` on the wire, layers, colours and parts in name order; `None` if a name does not fit the
/// wire or a list is past its cap. Of parts whose names are so long that the look would not fit a message
/// ([`game_protocol::MAX_APPEARANCE_BYTES`]), the last ones stay out.
#[must_use]
pub fn appearance_of(look: &Look) -> Option<Appearance> {
    let layers = look
        .layers
        .iter()
        .map(|(category, layer)| {
            Some(LayerChoice {
                category: LookName::new(category)?,
                layer: LookName::new(layer)?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let colors = look
        .colors
        .iter()
        .map(|(channel, &entry)| {
            Some(ColorChoice {
                channel: LookName::new(channel)?,
                entry,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let mut appearance = Appearance {
        shape: LookName::new(&look.shape)?,
        layers: BoundedList::new(layers)?,
        colors: BoundedList::new(colors)?,
        parts: BoundedList::new(Vec::new())?,
    };
    let mut room = appearance.room();
    let mut parts = Vec::new();
    for part in &look.parts {
        let part = LookName::new(part)?;
        let Some(left) = room.checked_sub(part.size()) else {
            break;
        };
        room = left;
        parts.push(part);
    }
    appearance.parts = BoundedList::new(parts)?;
    Some(appearance)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long(c: char, i: usize) -> String {
        let end = format!("{i:02}");
        c.to_string()
            .repeat(game_protocol::MAX_LOOK_NAME_BYTES - end.len())
            + &end
    }

    /// A look with the longest names everywhere keeps the parts that fit a message, and is read again.
    #[test]
    fn the_largest_look_fits_a_message() {
        let mut look = Look {
            shape: long('s', 0),
            layers: (0..game_protocol::MAX_LOOK_LAYERS)
                .map(|i| (long('c', i), long('l', i)))
                .collect(),
            colors: (0..game_protocol::MAX_LOOK_COLORS)
                .map(|i| (long('h', i), u8::MAX))
                .collect(),
            parts: (0..game_protocol::MAX_LOOK_PARTS)
                .map(|i| long('p', i))
                .collect(),
        };
        let sent = appearance_of(&look).unwrap();
        assert!(sent.size() <= game_protocol::MAX_APPEARANCE_BYTES);
        assert_eq!(sent.parts.as_slice().len(), 2);
        look.parts = [long('p', 0), long('p', 1)].into();
        assert_eq!(look_of(&sent), look);
        // Names as they are: all of them.
        look.layers.clear();
        look.parts = (0..game_protocol::MAX_LOOK_PARTS)
            .map(|i| long('p', i))
            .collect();
        assert_eq!(look_of(&appearance_of(&look).unwrap()), look);
        // A list past its cap.
        look.parts.insert("one_more".to_owned());
        assert_eq!(appearance_of(&look), None);
    }
}
