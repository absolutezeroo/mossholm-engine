//! `states` in an appearance file (ADR 0022, amendment of 2026-12-23): some states of a block
//! drawn with textures of their own. An entry writes what differs, the rest stays the block's.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::check::EntryAt;
use super::files::TextureSet;
use super::model::Model;
use super::moving::MovingPart;
use super::{AppearanceEntry, FaceName, Overlay, Parts, Textures, Tint};
use crate::{ContentError, blocks::Condition, parse_hex_color};

/// The look of the states `when` names (as a permutation's condition: property to value, or to
/// a list of values), see [`AppearanceEntry::states`]. Each other field is the block's of the
/// same name; one left out stays the block's.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawnStates {
    /// The states drawn this way: each property named has the value, or one of the values, given.
    pub when: BTreeMap<String, Condition>,
    /// The textures of these states.
    #[serde(default)]
    pub textures: Option<Textures>,
    /// The textures of each part of a tapered stack in these states.
    #[serde(default)]
    pub parts: Option<Parts>,
    /// The faces coloured in these states, and their colour.
    #[serde(default)]
    pub tint: Option<Tint>,
    /// The texture drawn over the faces' own in these states.
    #[serde(default)]
    pub overlay: Option<Overlay>,
    /// The faces turned at random in these states.
    #[serde(default)]
    pub random_rotation: Option<Vec<FaceName>>,
    /// Whether these states are drawn blended with what lies behind them.
    #[serde(default)]
    pub translucent: Option<bool>,
    /// `without: [overlay]`: what the block has and these states do not.
    #[serde(default)]
    pub without: Vec<Extra>,
}

/// What a look may have beside its textures ([`DrawnStates::without`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Extra {
    Parts,
    Tint,
    Overlay,
    RandomRotation,
}

/// The extras of one look.
#[derive(Clone, Copy)]
pub(super) struct Extras<'a> {
    pub(super) parts: Option<&'a Parts>,
    pub(super) tint: Option<&'a Tint>,
    pub(super) overlay: Option<&'a Overlay>,
    pub(super) random_rotation: Option<&'a Vec<FaceName>>,
}

impl Extras<'_> {
    pub(super) const NONE: Self = Self {
        parts: None,
        tint: None,
        overlay: None,
        random_rotation: None,
    };

    fn has(&self, extra: Extra) -> bool {
        match extra {
            Extra::Parts => self.parts.is_some(),
            Extra::Tint => self.tint.is_some(),
            Extra::Overlay => self.overlay.is_some(),
            Extra::RandomRotation => self.random_rotation.is_some(),
        }
    }

    fn is_empty(&self) -> bool {
        ![
            Extra::Parts,
            Extra::Tint,
            Extra::Overlay,
            Extra::RandomRotation,
        ]
        .into_iter()
        .any(|extra| self.has(extra))
    }
}

/// Everything one look is drawn from: the block's own fields, or an entry of `states` completed
/// by them.
#[derive(Clone, Copy)]
pub(super) struct Drawing<'a> {
    pub(super) textures: &'a Textures,
    pub(super) extras: Extras<'a>,
    pub(super) translucent: bool,
}

impl<'a> Drawing<'a> {
    /// Its texture sets: `textures`, then its parts'.
    pub(super) fn all_textures(self) -> impl Iterator<Item = &'a Textures> {
        let parts = self.extras.parts.into_iter().flat_map(Parts::all);
        std::iter::once(self.textures).chain(parts.map(|(_, textures)| textures))
    }

    /// For each face its overlay covers, the texture under it and the overlay's own.
    pub(super) fn overlaid(self) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.extras.overlay.into_iter().flat_map(move |overlay| {
            let faces = overlay.faces.iter();
            faces.map(move |face| {
                let under = self.textures.texture_of(face.face());
                (under, overlay.texture.as_str())
            })
        })
    }
}

impl DrawnStates {
    /// The extras it writes.
    fn extras(&self) -> Extras<'_> {
        Extras {
            parts: self.parts.as_ref(),
            tint: self.tint.as_ref(),
            overlay: self.overlay.as_ref(),
            random_rotation: self.random_rotation.as_ref(),
        }
    }
}

impl AppearanceEntry {
    /// The block's own look: that of the states no entry of `states` names.
    pub(super) fn drawing(&self) -> Drawing<'_> {
        Drawing {
            textures: &self.textures,
            extras: Extras {
                parts: self.parts.as_ref(),
                tint: self.tint.as_ref(),
                overlay: self.overlay.as_ref(),
                random_rotation: self.random_rotation.as_ref(),
            },
            translucent: self.translucent,
        }
    }

    /// The look of `states`, an entry of its own: what it leaves out is the block's.
    pub(super) fn drawing_of<'a>(&'a self, states: &'a DrawnStates) -> Drawing<'a> {
        /// `written`, else the block's `own` when it is `kept`.
        fn or<'a, T>(written: Option<&'a T>, own: Option<&'a T>, kept: bool) -> Option<&'a T> {
            written.or(own.filter(|_| kept))
        }
        let (own, written) = (self.drawing(), states.extras());
        let kept = |extra| !states.without.contains(&extra);
        Drawing {
            textures: states.textures.as_ref().unwrap_or(own.textures),
            extras: Extras {
                parts: or(written.parts, own.extras.parts, kept(Extra::Parts)),
                tint: or(written.tint, own.extras.tint, kept(Extra::Tint)),
                overlay: or(written.overlay, own.extras.overlay, kept(Extra::Overlay)),
                random_rotation: or(
                    written.random_rotation,
                    own.extras.random_rotation,
                    kept(Extra::RandomRotation),
                ),
            },
            translucent: states.translucent.unwrap_or(own.translucent),
        }
    }

    /// The block's own look, then each of its `states`', in order.
    pub(super) fn drawings(&self) -> impl Iterator<Item = Drawing<'_>> {
        let states = self.states.iter().map(|states| self.drawing_of(states));
        std::iter::once(self.drawing()).chain(states)
    }

    /// Every texture name it writes prefixed with `pack:`, see [`Textures::qualify`].
    pub(super) fn qualify(&mut self, pack: &str) {
        let own = (
            Some(&mut self.textures),
            self.parts.as_mut(),
            self.overlay.as_mut(),
        );
        let states = self.states.iter_mut().map(|states| {
            (
                states.textures.as_mut(),
                states.parts.as_mut(),
                states.overlay.as_mut(),
            )
        });
        for (textures, parts, overlay) in std::iter::once(own).chain(states) {
            let parts = parts.into_iter().flat_map(Parts::all_mut);
            for textures in textures.into_iter().chain(parts) {
                textures.qualify(pack);
            }
            if let Some(overlay) = overlay {
                overlay.texture = format!("{pack}:{}", overlay.texture);
            }
        }
        if let Some(flow) = self.fluid.as_mut().and_then(|fluid| fluid.flow.as_mut()) {
            *flow = format!("{pack}:{flow}");
        }
        for textures in self.moving.iter_mut().flat_map(MovingPart::written_mut) {
            textures.qualify(pack);
        }
        for texture in self.model.iter_mut().flat_map(Model::written_mut) {
            *texture = format!("{pack}:{texture}");
        }
    }
}

/// The rules of the block's own look and of each of its `states`' that serde cannot check: each
/// field on its own, then what goes together once a state's look is completed by the block's.
pub(super) fn check_looks(
    origin: &EntryAt<'_>,
    entry: &AppearanceEntry,
    textures: &TextureSet,
    errors: &mut Vec<ContentError>,
) {
    let own = entry.drawing();
    let of_block = FieldsAt {
        origin,
        entry: None,
    };
    of_block.check(Some(own.textures), own.extras, textures, errors);
    let clashes_of_block = clashes(own, textures);
    errors.extend(clashes_of_block.iter().map(|clash| clash.error(&of_block)));
    for (i, states) in entry.states.iter().enumerate() {
        let fields = FieldsAt {
            origin,
            entry: Some(i),
        };
        let mut wrong = |needle, field, expected| {
            errors.push(ContentError::OutOfRange {
                at: fields.at(needle, field),
                expected,
            });
        };
        if states.when.is_empty() || states.when.values().any(|values| values.0.is_empty()) {
            wrong(
                "states:",
                "when",
                "a condition in each entry, with a value for each property",
            );
        }
        let written = states.extras();
        if states.textures.is_none()
            && written.is_empty()
            && states.translucent.is_none()
            && states.without.is_empty()
        {
            wrong(
                "states:",
                "when",
                "something drawn otherwise in these states",
            );
        }
        let without = &states.without;
        if without
            .iter()
            .any(|&extra| written.has(extra) || !own.extras.has(extra))
        {
            wrong(
                "without:",
                "without",
                "only what the block has and the entry does not write",
            );
        }
        fields.check(states.textures.as_ref(), written, textures, errors);
        // What clashes in the block's own look was reported there.
        let found = clashes(entry.drawing_of(states), textures);
        errors.extend(
            found
                .iter()
                .filter(|clash| !clashes_of_block.contains(clash))
                .map(|clash| clash.error(&fields)),
        );
    }
}

/// Where the fields of one look are written, for its errors: the block's own, or those of an
/// entry of `states`.
struct FieldsAt<'a> {
    origin: &'a EntryAt<'a>,
    entry: Option<usize>,
}

impl FieldsAt<'_> {
    /// [`EntryAt::at`], or [`EntryAt::at_one`] for an entry of `states`.
    fn at(&self, needle: &str, field: &str) -> String {
        let Some(entry) = self.entry else {
            return self.origin.at(needle, field);
        };
        self.origin
            .at_one(needle, &format!("states[{entry}].{field}"))
    }

    /// Each field on its own: known texture names, a tint with faces and a valid colour,
    /// non-empty face lists.
    fn check(
        &self,
        written: Option<&Textures>,
        extras: Extras<'_>,
        textures: &TextureSet,
        errors: &mut Vec<ContentError>,
    ) {
        let quoted = |name: &str| format!("\"{name}\"");
        let mut known = |name: &str, field: &str| {
            if !textures.contains(name) {
                let at = self.at(&quoted(name), field);
                errors.push(self.origin.unknown_texture(at, name));
            }
        };
        for (field, name, _) in written.into_iter().flat_map(Textures::slots) {
            known(name, field);
        }
        for (part, set) in extras.parts.into_iter().flat_map(Parts::all) {
            for (field, name, _) in set.slots() {
                // `textures.top` written for the base is `parts.base.top`.
                let rest = field.strip_prefix("textures").unwrap_or(field);
                known(name, &format!("parts.{part}{rest}"));
            }
        }
        if let Some(overlay) = extras.overlay {
            known(&overlay.texture, "overlay.texture");
            if overlay.faces.is_empty() {
                errors.push(ContentError::EmptyTable(
                    self.at("overlay:", "overlay.faces"),
                ));
            }
        }
        if let Some(tint) = extras.tint {
            if tint.faces.is_empty() {
                errors.push(ContentError::EmptyTable(self.at("tint:", "tint.faces")));
            }
            if parse_hex_color(&tint.color).is_none() {
                errors.push(ContentError::InvalidColor {
                    at: self.at(&quoted(&tint.color), "tint.color"),
                    value: tint.color.clone(),
                });
            }
        }
        if extras.random_rotation.is_some_and(Vec::is_empty) {
            errors.push(ContentError::EmptyTable(
                self.at("random_rotation:", "random_rotation"),
            ));
        }
    }
}

/// Two things that do not go together in one look.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Clash {
    /// Where the file writes it.
    needle: &'static str,
    field: &'static str,
    expected: &'static str,
}

impl Clash {
    fn error(&self, fields: &FieldsAt<'_>) -> ContentError {
        ContentError::OutOfRange {
            at: fields.at(self.needle, self.field),
            expected: self.expected,
        }
    }
}

fn clashes(look: Drawing<'_>, textures: &TextureSet) -> Vec<Clash> {
    let overlay = |expected| Clash {
        needle: "overlay:",
        field: "overlay",
        expected,
    };
    let overlaid = |wrong: fn(&TextureSet, &str) -> bool| {
        look.overlaid()
            .any(|(under, over)| wrong(textures, under) || wrong(textures, over))
    };
    let mut turned = look.extras.random_rotation.into_iter().flatten();
    let turned_tiles = turned.any(|face| {
        look.all_textures()
            .any(|set| textures.has_tiles(set.texture_of(face.face())))
    });
    let tinted_twice = look
        .extras
        .overlay
        .zip(look.extras.tint)
        .is_some_and(|(overlay, tint)| overlay.faces.iter().any(|face| tint.faces.contains(face)));
    let found = [
        (
            overlaid(TextureSet::glows),
            overlay("no texture with a glow under or in an overlay"),
        ),
        (
            overlaid(TextureSet::is_animated),
            overlay("no animated texture under or in an overlay"),
        ),
        // A tile is chosen in the image's own axes and shown whole.
        (
            overlaid(TextureSet::has_tiles),
            overlay("no texture with tiles under or in an overlay"),
        ),
        // The alpha of the two together says which is seen, not how opaque they are.
        (
            look.translucent && look.extras.overlay.is_some(),
            overlay("no `overlay` on a `translucent` look"),
        ),
        (
            turned_tiles,
            Clash {
                needle: "random_rotation:",
                field: "random_rotation",
                expected: "no face whose texture has tiles",
            },
        ),
        (
            look.extras.parts.is_some() && look.extras.overlay.is_some(),
            Clash {
                needle: "parts:",
                field: "parts",
                expected: "no `overlay` with `parts`: each part draws its own textures",
            },
        ),
        (
            tinted_twice,
            Clash {
                needle: "overlay:",
                field: "overlay.faces",
                expected: "faces not also in tint.faces: an overlaid face tints its overlay only",
            },
        ),
    ];
    found
        .into_iter()
        .filter_map(|(wrong, clash)| wrong.then_some(clash))
        .collect()
}
