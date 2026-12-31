//! Which clip a character plays for each of its movements, for what it does with an item in hand and
//! for its emotes (ADR 0074), read from packs.
//!
//! `assets/animations/<name>.ron` ([`AnimationsFile`]) fills **slots** of one character: a
//! movement of its body ([`BodySlot`]), holding, mining or using done with an item, a class of
//! items or anything ([`InHand`]), an emote or a status by its name. The engine decides which slot plays; a pack says what it looks like. An
//! empty slot plays a neighbour's clip ([`BodySlot::instead`]). It also says how the character holds
//! itself whatever plays ([`Poise`]).
//!
//! Looks only: neither in the content hash nor sent to clients. The clips themselves are in the
//! character's model or in `.glb` files of the pack, which the client reads and bounds.
//!
//! Two files that fill one slot are refused, both named, unless the pack of one depends on the
//! other's: then it replaces the whole entry.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{
    emotes::PackEmotes,
    items::{ItemRegistry, ItemType},
    pack::PackManifest,
    particles::ClipParticles,
    sounds::ClipSounds,
};

mod load;
mod poise;
#[cfg(test)]
mod tests;

pub use load::load_animations;
pub use poise::Poise;

/// The most bytes one animations file may have, checked before it is parsed.
pub const MAX_ANIMATIONS_FILE_BYTES: usize = 64 * 1024;
/// The most bytes of a `.glb` that only gives clips, checked before it is loaded.
pub const MAX_CLIP_MODEL_BYTES: u64 = 4 * 1024 * 1024;
/// The most `mine` entries of one character, all packs together; as many `use`, `hold`, `consume`
/// and `draw`.
pub const MAX_HAND_CLIPS: usize = 256;
/// The most `status` entries of one character, all packs together.
pub const MAX_STATUS_CLIPS: usize = 256;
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
    /// Glides, as a status allows: down slowly, and across.
    Glide,
}

impl BodySlot {
    pub const ALL: [Self; 13] = [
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
        Self::Glide,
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
            Self::Glide => "glide",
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
            Self::Glide => Some(Self::Fly),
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
///     body: { walk: (clip: "stroll", model: "assets/models/animations/walks.glb", stride: 2.0) },
///     mine: [(clip: "dig", contact: 0.3, with: class("mymod:digger"))],
///     use: [(clip: "put", contact: 0.1)],
///     hold: [(clip: "carry", first_person: "carry_seen", with: item("mymod:banner"))],
///     consume: [(clip: "sip", first_person: "sip_seen", with: item("mymod:broth"))],
///     draw: [(clip: "pull", first_person: "pull_seen", with: item("mymod:launcher"))],
///     emote: { "mymod:bow": (clip: "bow", once: true) },
///     poise: { head_most: 40, lean: 0 },
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationsFile {
    /// `pack:name` of `player/characters/<name>.ron`: this pack's, or one it depends on.
    pub character: String,
    /// The clip of each movement of the whole body, by its name.
    #[serde(default)]
    pub body: BTreeMap<BodySlot, BodyClip>,
    /// What an arm plays as it mines, by what is in hand: an entry for the item goes before one for
    /// its class, and that before one for anything.
    #[serde(default)]
    pub mine: Vec<StrikeClip>,
    /// A blow at others with what is in hand (`strikes` in its file), by what that is, then by which blow of its
    /// chain: an entry for the item goes before one for its class, and that before one for anything, whichever blow
    /// they are for. Without one, the arm strikes as it mines.
    #[serde(default)]
    pub strike: Vec<BlowClip>,
    /// Placing a block, or using one. Without one, the arm goes as it mines.
    #[serde(default, rename = "use")]
    pub uses: Vec<StrikeClip>,
    /// Added to what the arms do, as long as an item is in hand.
    #[serde(default)]
    pub hold: Vec<HoldClip>,
    /// As long as the item in hand is being consumed (`consumed` in its file). Without one, the arm goes
    /// on carrying it.
    #[serde(default)]
    pub consume: Vec<ConsumeClip>,
    /// As long as the item in hand is being drawn (`drawn` in its file), before it is let go. The clip goes from its
    /// start to its end as the item gathers all its power, and stays there; what is let go is heard and seen by the
    /// item that flies (`ground: (flies: ...)` of its look), so an entry has no `end_particles` nor `end_sounds`.
    #[serde(default)]
    pub draw: Vec<ConsumeClip>,
    /// By the emote's name, `pack:name` of `player/emotes/<name>.ron`: this pack's, or one it depends on.
    #[serde(default)]
    pub emote: BTreeMap<String, EmoteClip>,
    /// How it bears each status it has, by the status's name, `pack:name` of `rules/statuses/<name>.ron`: this
    /// pack's, or one it depends on. Those of several at once add up.
    #[serde(default)]
    pub status: BTreeMap<String, StatusClip>,
    /// How the character holds itself whatever clip plays, a number each: how far it turns to its
    /// look, how it leans and lands, where its own player sees it from.
    #[serde(default)]
    pub poise: BTreeMap<Poise, f32>,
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
    /// The particles that go with this movement: `[(effect: "mymod:trail", from: "back", every_s: 0.1)]`.
    #[serde(default)]
    pub particles: Vec<ClipParticles>,
    /// The sounds that go with this movement: `[(sound: "mymod:flap", every_s: 0.5)]`. Its steps come with
    /// the ground, not from here.
    #[serde(default)]
    pub sounds: Vec<ClipSounds>,
}

/// The clip of an arm that strikes once, or again and again: it mines, places or uses.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrikeClip {
    /// The clip's name in its model.
    pub clip: String,
    /// As [`BodyClip::model`].
    #[serde(default)]
    pub model: Option<String>,
    /// When it touches, in seconds from its start: the engine makes this fall on the tick the
    /// block goes.
    pub contact: f32,
    /// The clip its own player sees in first person, in the same model and as long: the arms it keys
    /// are held from the eyes, as a character that stands and looks ahead sees its own. Without one,
    /// it sees `clip`.
    #[serde(default)]
    pub first_person: Option<String>,
    /// What must be in hand for it; anything, without it.
    #[serde(default)]
    pub with: InHand,
}

/// The clip of a blow.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlowClip {
    /// The clip's name in its model.
    pub clip: String,
    /// As [`BodyClip::model`].
    #[serde(default)]
    pub model: Option<String>,
    /// When it touches, in seconds from its start: the engine makes this fall on the tick the blow lands
    /// (`lands_s` in the item's file).
    pub contact: f32,
    /// As [`StrikeClip::first_person`].
    #[serde(default)]
    pub first_person: Option<String>,
    /// What must be in hand for it; anything, without it.
    #[serde(default)]
    pub with: InHand,
    /// Which blow of the chain it is for, 1 for the first, up to 8; all of them, without it.
    #[serde(default)]
    pub blow: Option<u8>,
}

/// What a clip of a blow is for: what is in hand, and which blow of its chain, all of them without a number.
pub type OfBlow = (InHand, Option<u8>);

/// How an item is carried: what the clip turns from the rest is added to what the arms do, which go
/// on swinging with the gait. Played in a loop; two equal keys
/// make a pose.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HoldClip {
    /// The clip's name in its model.
    pub clip: String,
    /// As [`BodyClip::model`].
    #[serde(default)]
    pub model: Option<String>,
    /// As [`StrikeClip::first_person`]; not added to what the arms do, but where they are.
    #[serde(default)]
    pub first_person: Option<String>,
    /// [`InHand::Anything`] is any item, never the empty hand.
    #[serde(default)]
    pub with: InHand,
}

/// What consuming an item, or drawing it, looks like: over what the body does on the bones it keys. Of one that is
/// consumed, played in a loop, however long the item takes.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsumeClip {
    /// The clip's name in its model.
    pub clip: String,
    /// As [`BodyClip::model`].
    #[serde(default)]
    pub model: Option<String>,
    /// As [`StrikeClip::first_person`]. Without one, its own player sees its arms down.
    #[serde(default)]
    pub first_person: Option<String>,
    /// How long it takes to come in and to leave; without it, the player's own setting.
    #[serde(default)]
    pub fade_ms: Option<u16>,
    /// What must be in hand for it; anything, without it.
    #[serde(default)]
    pub with: InHand,
    /// As [`BodyClip::particles`]: while it lasts.
    #[serde(default)]
    pub particles: Vec<ClipParticles>,
    /// As [`BodyClip::sounds`]: while it lasts.
    #[serde(default)]
    pub sounds: Vec<ClipSounds>,
    /// The particles given off once, as one is consumed: without `at_s` nor `every_s`.
    #[serde(default)]
    pub end_particles: Vec<ClipParticles>,
    /// The sounds made once, as one is consumed: without `at_s` nor `every_s`.
    #[serde(default)]
    pub end_sounds: Vec<ClipSounds>,
}

/// What an emote looks like: over what the body does on the bones it keys, under what an arm strikes
/// for.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmoteClip {
    /// The clip's name in its model.
    pub clip: String,
    /// As [`BodyClip::model`].
    #[serde(default)]
    pub model: Option<String>,
    /// How long it takes to come in and to leave; without it, the player's own setting.
    #[serde(default)]
    pub fade_ms: Option<u16>,
    /// Stays at its end rather than starting again there.
    #[serde(default)]
    pub once: bool,
    /// As [`BodyClip::particles`].
    #[serde(default)]
    pub particles: Vec<ClipParticles>,
    /// As [`BodyClip::sounds`].
    #[serde(default)]
    pub sounds: Vec<ClipSounds>,
}

/// How a status shows in how a character holds itself: what the clip turns from the rest is added to what the
/// body does, which goes on walking, falling and holding. Played in a loop, but while it swims.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusClip {
    /// The clip's name in its model.
    pub clip: String,
    /// As [`BodyClip::model`].
    #[serde(default)]
    pub model: Option<String>,
    /// How long it takes to come in and to leave; without it, the player's own setting.
    #[serde(default)]
    pub fade_ms: Option<u16>,
    /// As [`BodyClip::particles`]: as long as it has the status, on the same beat as the clip. What comes
    /// at no set moment goes in the status's look, `assets/statuses/`.
    #[serde(default)]
    pub particles: Vec<ClipParticles>,
    /// As [`Self::particles`], what it is heard with.
    #[serde(default)]
    pub sounds: Vec<ClipSounds>,
}

/// What is in the hand a clip is for. The most precise one that fits is played.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InHand {
    /// Any item, or the hand.
    #[default]
    Anything,
    /// Any item whose `tool` is of this class.
    Class(String),
    /// This item.
    Item(String),
}

impl std::fmt::Display for InHand {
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
    /// Its clip, or its number for a [`Poise`].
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
    pub mine: BTreeMap<InHand, Filled<StrikeClip>>,
    pub strike: BTreeMap<OfBlow, Filled<StrikeClip>>,
    pub uses: BTreeMap<InHand, Filled<StrikeClip>>,
    pub hold: BTreeMap<InHand, Filled<HoldClip>>,
    pub consume: BTreeMap<InHand, Filled<ConsumeClip>>,
    /// As `consume`, of the items that are drawn.
    pub draw: BTreeMap<InHand, Filled<ConsumeClip>>,
    /// By the emote's name.
    pub emote: BTreeMap<String, Filled<EmoteClip>>,
    /// By the status's name.
    pub status: BTreeMap<String, Filled<StatusClip>>,
    /// What its packs say of how it holds itself; [`Self::holds`] gives the rest too.
    pub poise: BTreeMap<Poise, Filled<f32>>,
}

impl CharacterAnimations {
    /// The slot whose clip plays for `slot`: itself, or the nearest one filled.
    #[must_use]
    pub fn played(&self, slot: BodySlot) -> Option<BodySlot> {
        slot.nearest(|slot| self.body.contains_key(&slot))
    }

    /// What goes with consuming `item`, or drawing it if it is drawn: the entry for it, else for its class, else for anything.
    #[must_use]
    pub fn consumes(&self, item: &ItemType) -> Option<&ConsumeClip> {
        let entries = if item.drawn.is_some() {
            &self.draw
        } else {
            &self.consume
        };
        let classes = (item.tools.iter()).map(|tool| InHand::Class(tool.class.clone()));
        std::iter::once(InHand::Item(item.name.clone()))
            .chain(classes)
            .chain([InHand::Anything])
            .find_map(|with| entries.get(&with))
            .map(|filled| &filled.clip)
    }

    /// The models that only give clips, from the content folder, each with a file that names it.
    #[must_use]
    pub fn models(&self) -> BTreeMap<&str, &str> {
        let body = (self.body.values()).map(|filled| (&filled.clip.model, &filled.file));
        let arms = self.mine.values().chain(self.strike.values());
        let strikes =
            (arms.chain(self.uses.values())).map(|filled| (&filled.clip.model, &filled.file));
        let hold = (self.hold.values()).map(|filled| (&filled.clip.model, &filled.file));
        let consume = (self.consume.values().chain(self.draw.values()))
            .map(|filled| (&filled.clip.model, &filled.file));
        let emote = (self.emote.values()).map(|filled| (&filled.clip.model, &filled.file));
        let status = (self.status.values()).map(|filled| (&filled.clip.model, &filled.file));
        body.chain(strikes)
            .chain(hold)
            .chain(consume)
            .chain(emote)
            .chain(status)
            .filter_map(|(model, file)| Some((model.as_deref()?, file.as_str())))
            .collect()
    }

    /// The entries of the hand: what each is (its name in the files), what it is with, its clip's
    /// name and where it comes from.
    fn of_the_hand(&self) -> impl Iterator<Item = (&'static str, &InHand, &str, &str, &[String])> {
        fn all<'a, T>(
            what: &'static str,
            entries: &'a BTreeMap<InHand, Filled<T>>,
            clip: fn(&T) -> &str,
        ) -> impl Iterator<Item = (&'static str, &'a InHand, &'a str, &'a str, &'a [String])>
        {
            entries.iter().map(move |(with, filled)| {
                let clip = clip(&filled.clip);
                (
                    what,
                    with,
                    clip,
                    filled.file.as_str(),
                    filled.replaced.as_slice(),
                )
            })
        }
        let blows = self.strike.iter().map(|((with, _), filled)| {
            (
                "strike",
                with,
                filled.clip.clip.as_str(),
                filled.file.as_str(),
                filled.replaced.as_slice(),
            )
        });
        all("mine", &self.mine, |entry| &entry.clip)
            .chain(blows)
            .chain(all("use", &self.uses, |entry| &entry.clip))
            .chain(all("hold", &self.hold, |entry| &entry.clip))
            .chain(all("consume", &self.consume, |entry| &entry.clip))
            .chain(all("draw", &self.draw, |entry| &entry.clip))
    }

    /// The entries of the hand that name an item or a class `items` has none of, one line each, its
    /// file first. They never play; a world without the pack they are about has them too.
    #[must_use]
    pub fn about_nothing(&self, items: &ItemRegistry) -> Vec<String> {
        let known = |with: &InHand| match with {
            InHand::Anything => true,
            InHand::Class(class) => items.iter().any(|(_, item)| item.is_tool(class, 0)),
            InHand::Item(name) => items.id_of(name).is_some(),
        };
        self.of_the_hand()
            .filter(|(_, with, ..)| !known(with))
            .map(|(what, with, _, file, _)| format!("{file}: {what} with {with}: no item is that"))
            .collect()
    }

    /// What does not go together between the looks and the `emotes` there are, one line each: a look
    /// of none, and an emote without a look, which nobody would see.
    #[must_use]
    pub fn unmatched_emotes(&self, emotes: &PackEmotes) -> Vec<String> {
        let of_none = (self.emote.iter())
            .filter(|(name, _)| emotes.get(name).is_none())
            .map(|(name, filled)| format!("{}: emote `{name}`: no pack has it", filled.file));
        let unseen = (emotes.iter())
            .filter(|(name, _)| !self.emote.contains_key(*name))
            .map(|(name, _)| format!("emote `{name}`: no `emote` entry says what it looks like"));
        of_none.chain(unseen).collect()
    }

    /// One line a slot: what plays, from which file, and which ones lost. Answers "why does my
    /// animation not play?".
    #[must_use]
    pub fn report(&self) -> Vec<String> {
        fn origin(file: &str, replaced: &[String]) -> String {
            if replaced.is_empty() {
                file.to_owned()
            } else {
                format!("{file}, over {}", replaced.join(", "))
            }
        }
        let body = BodySlot::ALL.map(|slot| match self.body.get(&slot) {
            Some(filled) => format!(
                "{}: `{}` ({})",
                slot.name(),
                filled.clip.clip,
                origin(&filled.file, &filled.replaced)
            ),
            None => format!(
                "{}: empty, plays {}",
                slot.name(),
                self.played(slot).map_or("nothing", BodySlot::name)
            ),
        });
        let hand = self
            .of_the_hand()
            .map(|(what, with, clip, file, replaced)| {
                format!("{what} with {with}: `{clip}` ({})", origin(file, replaced))
            });
        let emote = self.emote.iter().map(|(name, filled)| {
            let origin = origin(&filled.file, &filled.replaced);
            format!("emote {name}: `{}` ({origin})", filled.clip.clip)
        });
        let status = self.status.iter().map(|(name, filled)| {
            let origin = origin(&filled.file, &filled.replaced);
            format!("status {name}: `{}` ({origin})", filled.clip.clip)
        });
        let poise = self.poise.iter().map(|(poise, filled)| {
            let origin = origin(&filled.file, &filled.replaced);
            format!("poise {}: {} ({origin})", poise.name(), filled.clip)
        });
        body.into_iter()
            .chain(hand)
            .chain(emote)
            .chain(status)
            .chain(poise)
            .collect()
    }
}
