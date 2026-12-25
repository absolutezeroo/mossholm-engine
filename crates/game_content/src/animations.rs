//! Which clip a character plays for each of its movements, and for what it mines with (ADR 0074),
//! read from packs.
//!
//! `assets/animations/<name>.ron` ([`AnimationsFile`]) fills **slots** of one character: a
//! movement of its body ([`BodySlot`]), or the mining done with an item, a class of items or
//! anything ([`MinedWith`]). The engine decides which slot plays; a pack says what it looks like. An
//! empty slot plays a neighbour's clip ([`BodySlot::instead`]).
//!
//! Looks only: neither in the content hash nor sent to clients. The clips themselves are in the
//! character's model or in `.glb` files of the pack, which the client reads and bounds.
//!
//! Two files that fill one slot are refused, both named, unless the pack of one depends on the
//! other's: then it replaces the whole entry.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{ItemRegistry, PackManifest};

mod load;
#[cfg(test)]
mod tests;

pub use load::load_animations;

/// The most bytes one animations file may have, checked before it is parsed.
pub const MAX_ANIMATIONS_FILE_BYTES: usize = 64 * 1024;
/// The most bytes of a `.glb` that only gives clips, checked before it is loaded.
pub const MAX_CLIP_MODEL_BYTES: u64 = 4 * 1024 * 1024;
/// The most `mine` entries of one character, all packs together.
pub const MAX_MINE_CLIPS: usize = 256;
/// The most bytes of a clip's name.
pub const MAX_CLIP_NAME_BYTES: usize = 64;
/// How far a cycle of a gait may go, in blocks.
pub const STRIDE_RANGE: std::ops::RangeInclusive<f32> = 0.1..=20.0;
/// The longest a clip may take to come in over the last one, in milliseconds.
pub const MAX_CLIP_FADE_MS: u16 = 2000;

/// One pack's animations as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct AnimationPack<'a, S> {
    /// Its folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `assets/animations/`: `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// A movement of a character's whole body. The engine says which one it is in; one clip each.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodySlot {
    /// Standing.
    Idle,
    Walk,
    Run,
    /// Leaves the ground upward, once.
    JumpStart,
    /// In the air, on its way down or long since it left the ground.
    Fall,
    /// Reaches the ground and stays there, once.
    Land,
    /// Goes forward in a fluid, or lies where it is too low to stand.
    Swim,
    /// Stays in place in a fluid.
    Tread,
    /// Goes, sneaking.
    Sneak,
    /// Stands, sneaking.
    SneakIdle,
    Fly,
    Climb,
}

impl BodySlot {
    pub const ALL: [Self; 12] = [
        Self::Idle,
        Self::Walk,
        Self::Run,
        Self::JumpStart,
        Self::Fall,
        Self::Land,
        Self::Swim,
        Self::Tread,
        Self::Sneak,
        Self::SneakIdle,
        Self::Fly,
        Self::Climb,
    ];

    /// Its name in the files.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Walk => "walk",
            Self::Run => "run",
            Self::JumpStart => "jump_start",
            Self::Fall => "fall",
            Self::Land => "land",
            Self::Swim => "swim",
            Self::Tread => "tread",
            Self::Sneak => "sneak",
            Self::SneakIdle => "sneak_idle",
            Self::Fly => "fly",
            Self::Climb => "climb",
        }
    }

    /// The slot whose clip plays when this one is empty; `None` for [`BodySlot::Idle`], which
    /// every character fills.
    #[must_use]
    pub fn instead(self) -> Option<Self> {
        match self {
            Self::Idle => None,
            Self::Run | Self::Sneak => Some(Self::Walk),
            Self::JumpStart => Some(Self::Fall),
            Self::Swim => Some(Self::Tread),
            Self::Fly => Some(Self::Fall),
            Self::Walk | Self::Fall | Self::Land | Self::Tread | Self::SneakIdle | Self::Climb => {
                Some(Self::Idle)
            }
        }
    }

    /// The slot whose clip plays for this one: itself when it is `filled`, else the nearest that is.
    #[must_use]
    pub fn nearest(self, filled: impl Fn(Self) -> bool) -> Option<Self> {
        let mut played = self;
        // Each step goes nearer to `Idle`.
        while !filled(played) {
            played = played.instead()?;
        }
        Some(played)
    }

    /// Whether its clip goes on with the distance travelled: its entry says how far a cycle goes.
    #[must_use]
    pub fn takes_stride(self) -> bool {
        matches!(self, Self::Walk | Self::Run | Self::Sneak | Self::Climb)
    }
}

/// Contents of an `assets/animations/<name>.ron` file.
///
/// ```ron
/// // content/mymod/assets/animations/player.ron
/// (
///     character: "mygame:player",
///     body: { walk: (clip: "stroll", model: "models/animations/walks.glb", stride: 2.0) },
///     mine: [(clip: "dig", contact: 0.3, with: class("mymod:digger"))],
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationsFile {
    /// `pack:name` of `characters/<name>.ron`: this pack's, or one it depends on.
    pub character: String,
    #[serde(default)]
    pub body: BTreeMap<BodySlot, BodyClip>,
    #[serde(default)]
    pub mine: Vec<MineClip>,
}

/// The clip of a slot of the body.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyClip {
    /// Its name in the model.
    pub clip: String,
    /// The `.glb` that holds it, from the pack's folder; without one, the character's own model.
    /// Once loaded, from the content folder.
    #[serde(default)]
    pub model: Option<String>,
    /// How far a cycle goes, in blocks: what its feet were drawn for.
    #[serde(default)]
    pub stride: Option<f32>,
    /// How long it takes to come in over the last clip; without it, the player's own setting.
    #[serde(default)]
    pub fade_ms: Option<u16>,
}

/// The clip of an arm that mines.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MineClip {
    pub clip: String,
    /// As [`BodyClip::model`].
    #[serde(default)]
    pub model: Option<String>,
    /// When it touches, in seconds from its start: the engine makes this fall on the tick the
    /// block goes.
    pub contact: f32,
    #[serde(default)]
    pub with: MinedWith,
}

/// What a clip mines with. The most precise one that fits is played.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MinedWith {
    /// Any item, or the hand.
    #[default]
    Anything,
    /// Any item whose `tool` is of this class.
    Class(String),
    /// This item.
    Item(String),
}

impl std::fmt::Display for MinedWith {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Anything => f.write_str("anything"),
            Self::Class(class) => write!(f, "class(\"{class}\")"),
            Self::Item(item) => write!(f, "item(\"{item}\")"),
        }
    }
}

/// What filled a slot, and what it won over.
#[derive(Clone, PartialEq, Debug)]
pub struct Filled<T> {
    pub clip: T,
    /// The file it is in, as messages show it.
    pub file: String,
    /// The files whose entry it replaced, the first one read first.
    pub replaced: Vec<String>,
}

/// Every clip of one character, from every pack.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct CharacterAnimations {
    /// By slot; [`BodySlot::Idle`] is always there.
    pub body: BTreeMap<BodySlot, Filled<BodyClip>>,
    pub mine: BTreeMap<MinedWith, Filled<MineClip>>,
}

impl CharacterAnimations {
    /// The slot whose clip plays for `slot`: itself, or the nearest one filled.
    #[must_use]
    pub fn played(&self, slot: BodySlot) -> Option<BodySlot> {
        slot.nearest(|slot| self.body.contains_key(&slot))
    }

    /// The models that only give clips, from the content folder, each with a file that names it.
    #[must_use]
    pub fn models(&self) -> BTreeMap<&str, &str> {
        let body = (self.body.values()).map(|filled| (&filled.clip.model, &filled.file));
        let mine = (self.mine.values()).map(|filled| (&filled.clip.model, &filled.file));
        body.chain(mine)
            .filter_map(|(model, file)| Some((model.as_deref()?, file.as_str())))
            .collect()
    }

    /// The `mine` entries that name an item or a class `items` has none of, each with its file.
    /// They never play; a world without the pack they are about has them too.
    #[must_use]
    pub fn about_nothing(&self, items: &ItemRegistry) -> Vec<(&MinedWith, &str)> {
        let known = |with: &MinedWith| match with {
            MinedWith::Anything => true,
            MinedWith::Class(class) => items
                .iter()
                .any(|(_, item)| item.tool.as_ref().is_some_and(|tool| tool.class == *class)),
            MinedWith::Item(name) => items.iter().any(|(_, item)| item.name == *name),
        };
        self.mine
            .iter()
            .filter(|(with, _)| !known(with))
            .map(|(with, filled)| (with, filled.file.as_str()))
            .collect()
    }

    /// One line a slot: what plays, from which file, and which ones lost. Answers "why does my
    /// animation not play?".
    #[must_use]
    pub fn report(&self) -> Vec<String> {
        fn origin<T>(filled: &Filled<T>) -> String {
            if filled.replaced.is_empty() {
                filled.file.clone()
            } else {
                format!("{}, over {}", filled.file, filled.replaced.join(", "))
            }
        }
        let body = BodySlot::ALL.map(|slot| match self.body.get(&slot) {
            Some(filled) => format!(
                "{}: `{}` ({})",
                slot.name(),
                filled.clip.clip,
                origin(filled)
            ),
            None => format!(
                "{}: empty, plays {}",
                slot.name(),
                self.played(slot).map_or("nothing", BodySlot::name)
            ),
        });
        let mine = self.mine.iter().map(|(with, filled)| {
            format!(
                "mine with {with}: `{}` ({})",
                filled.clip.clip,
                origin(filled)
            )
        });
        body.into_iter().chain(mine).collect()
    }
}
