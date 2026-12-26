//! `characters/<name>.ron` in the blocky format of ADR 0043: body shapes (boxes on the
//! bones and one skin layout each), skin layers drawn in category order, tint channels
//! coloured from palettes of ramps, geometry parts hung from bones, and the default look. Plain data,
//! parsed and checked here: the client composites the layers per pixel ([`composite_texel`]
//! is the reference its shader mirrors), the server validates looks ([`validate_look`]).
//! Other packs add layers, parts, categories and colours to a character ([`add_wardrobes`], ADR 0082):
//! what they add is named `pack:name`, what the character's own file says has no `:` ([`added_by`]).
//! Plan and texel encoding: `docs/specs/characters.md`.

mod composite;
mod resolve;
#[cfg(test)]
mod tests;
mod validate;
mod wardrobe;

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::{
    LoadError, ParseError, animations::BodySlot, parse_hex_color, parse_ron_with,
    particles::PartParticles, sounds::PartSounds,
};

pub use composite::{LayerPixels, Ramp, composite_texel, recode};
pub use resolve::resolve_look;
pub use validate::{LookError, validate_layer_pixels, validate_look, validate_skins};
pub use wardrobe::{
    AddedCategory, MAX_CHARACTER_CATEGORIES, MAX_CHARACTER_CHANNELS, MAX_CHARACTER_LAYERS,
    MAX_CHARACTER_PARTS, MAX_CHARACTER_RAMPS, MAX_CHARACTER_SHAPES, MAX_WARDROBE_FILE_BYTES,
    WardrobeFile, WardrobePack, add_wardrobes, added_by,
};

/// Colours in a ramp, dark to light. A layer texel's shade picks one of them.
pub const RAMP_LEN: usize = 8;
/// Layers in one look: the shader walks at most this many per pixel.
pub const MAX_SKIN_LAYERS: usize = 8;
/// Geometry parts in one look: each is a model of its own beside the body.
pub const MAX_LOOK_PARTS: usize = 6;
/// The most bytes of a part's `.glb`, checked before it is loaded.
pub const MAX_PART_MODEL_BYTES: u64 = 4 * 1024 * 1024;
/// The most bytes of a body shape's `.glb`, checked before it is loaded.
pub const MAX_BODY_MODEL_BYTES: u64 = 8 * 1024 * 1024;
/// Channels of a character's own file, and the colours a look names: one palette choice each.
pub const MAX_TINT_CHANNELS: usize = 16;
/// Largest side of a skin layout, in texels.
pub const MAX_LAYOUT_SIDE: u16 = 256;
/// Ramps per palette, and channels plus fixed ramps: a texel names its channel in one byte, a
/// look its palette entry in one byte.
pub const MAX_RAMPS: usize = 256;
/// Longest name a look carries (a shape, a category, a layer id, a part id, a channel): looks travel by
/// names (ADR 0043 amendment of 2026-12-21), so every name must fit the wire's `LookName`
/// (`game_protocol::MAX_LOOK_NAME_BYTES`, checked equal where both are known).
pub const MAX_LOOK_NAME_BYTES: usize = 32;
// The validation messages spell these out (`&'static str`).
const _: () = assert!(RAMP_LEN == 8 && MAX_TINT_CHANNELS == 16 && MAX_LAYOUT_SIDE == 256);
const _: () = assert!(MAX_RAMPS == 256 && MAX_SKIN_LAYERS == 8 && MAX_LOOK_NAME_BYTES == 32);

/// Contents of a blocky character file. Shortened example (`docs/specs/characters.md` has the
/// full format):
///
/// ```ron
/// (
///     bones: ["root", "body", "head"],
///     secondary_bones: ["hair_tail"],
///     attach_points: ["head_slot"],
///     anatomy: (core: ["root", "body", "head"], torso: "body", head: "head"),
///     shapes: {"slim": (
///         model: "models/player/slim.glb",
///         layout: (64, 64),
///         overlays: ["hair_overlay"],
///         body: {"base": "base/default"},
///     )},
///     channels: ["skin", "hair"],
///     fixed: {"eye_white": ["#2a2a30", "#4a4a52", "#6a6a72", "#8a8a90", "#a8a8ac", "#c4c4c6", "#dcdcdc", "#eeeeea"]},
///     palettes: {
///         "skin": [["#3a2018", "#5a3424", "#7a4c34", "#9a6648", "#b8805c", "#d29a76", "#e2b294", "#eeceb4"]],
///         "hair": [["#1c1410", "#2c1e16", "#3e2a1e", "#523828", "#6b4428", "#845838", "#9c6e4a", "#b4885e"]],
///     },
///     categories: ["base", "hair"],
///     layers: {
///         "base/default": (category: "base", shape: "slim", image: "skins/slim/base/default.png"),
///         "hair/short": (category: "hair", shape: "slim", image: "skins/slim/hair/short.png"),
///     },
///     parts: {"hat/straw": (slot: "head", model: "models/player/hat/straw.glb", attach: "head_slot", hides: ["hair_overlay"])},
///     defaults: (shape: "slim", layers: {"base": "base/default", "hair": "hair/short"}, colors: {"skin": 0, "hair": 0}),
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinsDef {
    /// Bones driven by the animation clips. Names are an API contract: clips address them by
    /// name path.
    pub bones: Vec<String>,
    /// Bones the client drives itself (springs), never the clips.
    pub secondary_bones: Vec<String>,
    /// Empty nodes where equipment attaches.
    pub attach_points: Vec<String>,
    /// What its bones are for, whatever they are called.
    #[serde(default)]
    pub anatomy: Anatomy,
    /// Shape id -> body shape. Other packs add theirs in `wardrobes/`.
    pub shapes: BTreeMap<String, BodyShape>,
    /// The channels a player colours, in texel-code order (`0..`).
    pub channels: Vec<String>,
    /// Name -> a ramp no player chooses; its texel code follows the channels, in name order.
    pub fixed: BTreeMap<String, Vec<String>>,
    /// Channel -> the closed list of ramps a player picks from.
    pub palettes: BTreeMap<String, Vec<Vec<String>>>,
    /// Layer categories in draw order: the first is drawn at the bottom.
    pub categories: Vec<String>,
    /// Layer id -> skin layer. Other packs add theirs in `wardrobes/`.
    pub layers: BTreeMap<String, SkinLayer>,
    /// Part id -> geometry part. Other packs add theirs in `wardrobes/`.
    pub parts: BTreeMap<String, GeometryPart>,
    /// The look of a new character.
    pub defaults: Look,
}

/// What the bones of a character are for: what the game turns by itself, over the clips. What is left
/// out is not turned: a character without a `head` looks ahead with its whole body.
#[derive(Clone, PartialEq, Eq, Default, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anatomy {
    /// The bones an action turns from where the walk holds them, instead of taking them over: one that
    /// swings an arm while walking still leans and sways.
    #[serde(default)]
    pub core: Vec<String>,
    /// The bone that carries the head and the arms: it turns part of the way to the look, and leans.
    #[serde(default)]
    pub torso: Option<String>,
    /// The bone that turns to the look. In first person the eyes are over it, and it is not drawn for its
    /// own player: without it, none of the body is.
    #[serde(default)]
    pub head: Option<String>,
    /// The bones of the arm that mines and strikes, from the one next to the torso to its end: the first
    /// follows the look, and its own player sees them raised in first person.
    #[serde(default)]
    pub right_arm: Vec<String>,
    /// Those of the other arm, seen raised in first person too.
    #[serde(default)]
    pub left_arm: Vec<String>,
    /// The bone or attach point that holds the item in hand. Without it, none is drawn.
    #[serde(default)]
    pub hand: Option<String>,
}

/// Boxes on the bones with one skin layout.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyShape {
    /// glb of the boxes, relative to the pack directory. That of the default shape has the clips too: they
    /// play on every other shape, whose model has the same bones, each under the same one.
    pub model: String,
    /// Size of the skin image, in texels: (width, height).
    pub layout: (u16, u16),
    /// Names of the overlay meshes (inflated boxes with cut-out texels) a part may hide.
    pub overlays: Vec<String>,
    /// The body: category -> the layer every look on this shape wears there. No look changes
    /// or removes it and no part hides it, so every character is drawn (the owner, 2026-12-21:
    /// the base is the player's body, as a Minecraft skin's model; ADR 0043 amendment
    /// "a look always wears its shape's body"). Never empty.
    pub body: BTreeMap<String, String>,
}

/// An image on its shape's layout, drawn over the layers of earlier categories.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinLayer {
    /// The category it belongs to, one the character lists: a look wears one layer of each at most.
    pub category: String,
    /// The body shape its image is laid out for: only a look of that shape wears it.
    pub shape: String,
    /// PNG relative to the pack directory, encoded as `docs/specs/characters.md` says.
    pub image: String,
    /// What the channel codes of its image name, from 0: channels and fixed ramps of the character
    /// (`hair`), or channels a pack adds (`mymod:glow`). Without it, the codes are those of the
    /// character's own file: its channels in order, then its fixed ramps in name order.
    #[serde(default)]
    pub codes: Vec<String>,
}

/// A model hung from a bone or an attach point, for what no skin layer can draw: what stands out of the
/// body. It is only seen: it gives its wearer nothing.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeometryPart {
    /// The place it takes, a name of the pack's own choosing (`head`, `back`, `tail`): of two parts of
    /// one slot, whatever packs they come from, only one is worn.
    pub slot: String,
    /// glb relative to the pack directory. Its origin comes on what it hangs from, its front towards
    /// −Z, a block being one unit.
    pub model: String,
    /// The bone or attach point of the character it hangs from, and moves with.
    pub attach: String,
    /// Overlays of the shape or layer categories hidden while it is worn.
    #[serde(default)]
    pub hides: Vec<String>,
    /// What it plays for each movement of its wearer's body, by the same names as in
    /// `assets/animations/`: `{ idle: (clip: "fold"), fly: (clip: "flap") }`. A movement without a clip
    /// plays that of the one it is nearest to, a run that of the walk, and all of them `idle`'s at last;
    /// without it, the part is held as its model is.
    #[serde(default)]
    pub plays: BTreeMap<BodySlot, PartClip>,
    /// The particles it gives off: `[(effect: "mymod:glitter", per_s: 3, offset: (0, 0.4, 0))]`.
    #[serde(default)]
    pub particles: Vec<PartParticles>,
    /// The sounds it makes: `[(sound: "mymod:clink", per_s: 1.5, moving: true)]`.
    #[serde(default)]
    pub sounds: Vec<PartSounds>,
}

/// A clip of a part's own model: it turns and moves that model's nodes, never the bones of the character.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartClip {
    /// Its name in the part's model.
    pub clip: String,
    /// How far its wearer goes in a cycle, in blocks, for a clip that goes with the steps. Without it,
    /// the clip goes with time.
    #[serde(default)]
    pub stride: Option<f32>,
    /// How long it takes to come in over the last clip; without it, the player's own setting.
    #[serde(default)]
    pub fade_ms: Option<u16>,
}

/// A character's look: a shape, a layer per category, a palette entry per channel, and the geometry
/// parts it wears.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// The body shape, one the character defines.
    pub shape: String,
    /// Category -> layer id.
    pub layers: BTreeMap<String, String>,
    /// Channel -> index into its palette. `"mymod:hair": 1` colours the channel `hair` from the palette
    /// a pack adds to it.
    pub colors: BTreeMap<String, u8>,
    /// The ids of the parts it wears, one of each slot at most.
    #[serde(default)]
    pub parts: BTreeSet<String>,
}

impl SkinsDef {
    /// The texel code of a channel or fixed ramp: the channels in file order, then the fixed
    /// ramps in name order.
    #[must_use]
    pub fn channel_code(&self, name: &str) -> Option<u8> {
        let index = self.channels.iter().position(|c| c == name).or_else(|| {
            self.fixed
                .keys()
                .position(|f| f == name)
                .map(|i| self.channels.len() + i)
        })?;
        u8::try_from(index).ok()
    }

    /// Channels plus fixed ramps: the texel codes in use are `0..ramp_count()`.
    #[must_use]
    pub fn ramp_count(&self) -> usize {
        self.channels.len() + self.fixed.len()
    }

    /// The texel code of each code of the image of `layer`, from 0; `None` when one of its
    /// [`SkinLayer::codes`] names nothing.
    #[must_use]
    pub fn layer_codes(&self, layer: &SkinLayer) -> Option<Vec<u8>> {
        if layer.codes.is_empty() {
            let own = self.own_channels().chain(self.fixed.keys());
            own.map(|name| self.channel_code(name)).collect()
        } else {
            (layer.codes.iter())
                .map(|name| self.channel_code(name))
                .collect()
        }
    }

    /// The channels of the character's own file: a look gives each a colour.
    pub fn own_channels(&self) -> impl Iterator<Item = &String> {
        self.channels.iter().filter(|name| added_by(name).is_none())
    }

    /// The channel of the character's own file that the palette `id` of a pack gives more colours to:
    /// `hair` for `mymod:hair`. A look that names it has its colour there instead of in the character's
    /// own palette.
    #[must_use]
    pub fn recolored_by(&self, id: &str) -> Option<&str> {
        let (_, name) = id.split_once(':')?;
        if !self.palettes.contains_key(id) || self.channels.iter().any(|channel| channel == id) {
            return None;
        }
        (self.channels.iter())
            .find(|channel| *channel == name)
            .map(String::as_str)
    }

    /// The palette `look` colours `channel` from, and the entry it takes there. A channel a pack adds
    /// may be left out of a look: it has its first colour. `None` for one of the character's own.
    #[must_use]
    pub fn color_of<'a>(&'a self, look: &'a Look, channel: &'a str) -> Option<(&'a str, u8)> {
        let mut chosen = look.colors.iter();
        if let Some((id, &entry)) = chosen.find(|(id, _)| self.recolored_by(id) == Some(channel)) {
            return Some((id.as_str(), entry));
        }
        let left_out = added_by(channel).map(|_| 0);
        let entry = look.colors.get(channel).copied().or(left_out)?;
        Some((channel, entry))
    }

    /// The ramp of every texel code for `look` (the player's palette entries, then the fixed
    /// ramps), or `None` when the look or a colour does not resolve: validate first.
    #[must_use]
    pub fn look_ramps(&self, look: &Look) -> Option<Vec<Ramp>> {
        let chosen = self.channels.iter().map(|channel| {
            let (palette, entry) = self.color_of(look, channel)?;
            self.palettes.get(palette)?.get(usize::from(entry))
        });
        chosen
            .chain(self.fixed.values().map(Some))
            .map(|ramp| parse_ramp(ramp?))
            .collect()
    }

    /// The layer ids of `look` in draw order (bottom first). Unknown categories are skipped
    /// (validation reports them).
    pub fn look_layers<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = &'a str> + 'a {
        self.categories
            .iter()
            .filter_map(|category| look.layers.get(category).map(String::as_str))
    }

    /// What the parts of `look` hide: overlays of its shape, and layer categories.
    pub fn hidden_by<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = &'a str> + 'a {
        let parts = look.parts.iter().filter_map(|id| self.parts.get(id));
        parts.flat_map(|part| part.hides.iter().map(String::as_str))
    }

    /// `look` without the layers its parts hide, but for its body: what is drawn of it. The layers stay in the look, and
    /// are seen again once the part is off.
    #[must_use]
    pub fn drawn(&self, look: &Look) -> Look {
        let mut drawn = look.clone();
        let body = self.shapes.get(&look.shape).map(|shape| &shape.body);
        let hidden = self.hidden_by(look);
        for hidden in hidden.filter(|hidden| !body.is_some_and(|body| body.contains_key(*hidden))) {
            drawn.layers.remove(hidden);
        }
        drawn
    }
}

/// A ramp's colours as sRGB bytes, or `None` if one is not `#rrggbb` or the count is wrong.
fn parse_ramp(colors: &[String]) -> Option<Ramp> {
    let mut ramp = [[0; 3]; RAMP_LEN];
    if colors.len() != RAMP_LEN {
        return None;
    }
    for (slot, color) in ramp.iter_mut().zip(colors) {
        *slot = parse_hex_color(color)?;
    }
    Some(ramp)
}

/// Parses a blocky character file (syntax, types, unknown fields). Rules: [`validate_skins`].
pub fn parse_skins(src: &str) -> Result<SkinsDef, ParseError> {
    parse(src)
}

/// A file about a character: it writes `stride: 2.0`, not `Some(2.0)`.
fn parse<T: serde::de::DeserializeOwned>(src: &str) -> Result<T, ParseError> {
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, src)
}

/// Parses and validates the blocky character file `file` (its path as shown to the user,
/// named by a parse error), whose text is `src`.
pub fn load_skins(file: &str, src: &str) -> Result<SkinsDef, LoadError> {
    let def = parse_skins(src).map_err(|error| LoadError::Character {
        file: file.to_owned(),
        error,
    })?;
    let errors = validate_skins(&def);
    if errors.is_empty() {
        Ok(def)
    } else {
        Err(LoadError::Invalid(errors))
    }
}
