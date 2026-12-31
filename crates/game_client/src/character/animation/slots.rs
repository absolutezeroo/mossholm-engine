//! What a character plays in each slot (ADR 0074): the clips its packs name
//! (`game_content::animations::CharacterAnimations`), read for the bones of its model. An entry that cannot be
//! played is told and left out: its slot plays its neighbour's clip, as an empty one.

use std::sync::Arc;
use std::time::Duration;

use bevy::gltf::{Gltf, GltfNode};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_content::skins::SkinsDef;
use game_content::{
    animations::{BodySlot, CharacterAnimations, InHand, Poise},
    items::ItemType,
};
use game_voxel::mining::MAX_TOOL_CLASSES;

use super::clips::{Clip, Skeleton};
use super::stance::Turns;
use super::swing::SwingClip;
use super::weight::Heft;

/// How far apart the lengths of two clips that go together may be, in seconds.
const SAME_LENGTH: f32 = 0.005;

/// The clip of a slot of the body.
#[derive(Clone, Debug)]
pub struct SlotClip {
    pub clip: Clip,
    /// Blocks a cycle goes, for the clips that go on with the distance; the others go on with time.
    pub stride: Option<f32>,
    /// How long it takes to come in; `None`: the player's own setting.
    pub fade: Option<Duration>,
}

/// The clip an item is carried with.
#[derive(Clone, Debug)]
pub struct HoldClip {
    pub clip: Clip,
    /// What its own player sees instead, as long.
    pub first_person: Option<Clip>,
}

/// The clip of an emote, of an item being consumed, or of a status that is borne.
#[derive(Clone, Debug)]
pub struct OverClip {
    pub clip: Clip,
    /// What its own player sees instead, as long; an emote has none.
    pub first_person: Option<Clip>,
    /// As [`SlotClip::fade`]; it goes out in the default one if that is longer.
    pub fade: Option<Duration>,
    /// Stays at its end.
    pub once: bool,
}

impl OverClip {
    /// This with each clip as `other` makes it.
    fn map(&self, other: impl Fn(&Clip) -> Clip) -> Self {
        Self {
            clip: other(&self.clip),
            first_person: self.first_person.as_ref().map(other),
            ..*self
        }
    }
}

/// The loaded models that clips are read from.
#[derive(Clone, Copy)]
pub struct Models<'a> {
    /// The character's own.
    pub body: &'a Gltf,
    /// Those that only give clips, by path; one that did not load is absent.
    pub others: &'a HashMap<String, &'a Gltf>,
    pub nodes: &'a Assets<GltfNode>,
    pub animations: &'a Assets<AnimationClip>,
}

impl<'a> Models<'a> {
    /// The one of [`Self::others`] at `model`; none without a path, for the body's own.
    fn other(&self, model: Option<&str>) -> Result<Option<&'a Gltf>, String> {
        let Some(path) = model else {
            return Ok(None);
        };
        Ok(Some(
            *self.others.get(path).ok_or("its model is not loaded")?,
        ))
    }

    /// The clip `name` of the one at `model`, or of the body's own.
    pub(super) fn find(
        &self,
        model: Option<&str>,
        name: &str,
    ) -> Result<&'a AnimationClip, String> {
        let gltf = self.other(model)?.unwrap_or(self.body);
        clip_named(gltf, self.animations, name)
    }

    fn clip(&self, model: Option<&str>, name: &str, skeleton: &Skeleton) -> Result<Clip, String> {
        let clip = self.find(model, name)?;
        match self.other(model)? {
            None => Clip::read(clip, skeleton),
            Some(other) => Clip::read(clip, &skeleton.in_model(other, self.nodes)),
        }
    }

    /// What the player itself sees in place of `clip`, if its entry names something: as long, since one
    /// place in time serves both.
    fn first_person(
        &self,
        model: Option<&str>,
        name: Option<&str>,
        skeleton: &Skeleton,
        clip: &Clip,
    ) -> Result<Option<Clip>, String> {
        let Some(name) = name else {
            return Ok(None);
        };
        let seen = (self.clip(model, name, skeleton))
            .map_err(|problem| format!("`{name}`, in first person: {problem}"))?;
        let (lasts, expected) = (seen.length(), clip.length());
        if (lasts - expected).abs() > SAME_LENGTH {
            return Err(format!(
                "`{name}`, in first person, lasts {lasts} s, expected {expected} s as its clip"
            ));
        }
        Ok(Some(seen))
    }
}

/// The clip `name` of `gltf`, or what it has instead.
pub fn clip_named<'a>(
    gltf: &Gltf,
    animations: &'a Assets<AnimationClip>,
    name: &str,
) -> Result<&'a AnimationClip, String> {
    (gltf.named_animations.get(name))
        .and_then(|clip| animations.get(clip))
        .ok_or_else(|| {
            let mut names: Vec<_> = gltf.named_animations.keys().collect();
            names.sort();
            format!("its model has no clip of that name, but {names:?}")
        })
}

/// A clip for every slot of the body.
#[derive(Clone, Debug)]
pub struct Slots {
    /// In the order of [`BodySlot::ALL`], each its own or its neighbour's, and whose it is.
    clips: Vec<(BodySlot, Arc<SlotClip>)>,
    idle: Arc<SlotClip>,
}

impl Slots {
    /// Each slot has the clip of the nearest one that is `filled`, `idle` at last.
    pub fn new(filled: &HashMap<BodySlot, Arc<SlotClip>>, idle: Arc<SlotClip>) -> Self {
        let clips = BodySlot::ALL.map(|slot| {
            let owner = slot.nearest(|slot| filled.contains_key(&slot));
            let owner = owner.unwrap_or(BodySlot::Idle);
            (owner, filled.get(&owner).unwrap_or(&idle).clone())
        });
        Self {
            clips: clips.into(),
            idle,
        }
    }

    /// These with each clip as `other` makes it.
    fn map(&self, other: impl Fn(&Clip) -> Clip) -> Self {
        let made = |slot: &SlotClip| {
            Arc::new(SlotClip {
                clip: other(&slot.clip),
                ..*slot
            })
        };
        let clips = self.clips.iter().map(|(owner, slot)| (*owner, made(slot)));
        Self {
            clips: clips.collect(),
            idle: made(&self.idle),
        }
    }

    pub fn of(&self, slot: BodySlot) -> &SlotClip {
        let clip = self.clips.get(slot as usize);
        clip.map_or(&self.idle, |(_, clip)| clip)
    }

    /// The slot that has the clip `slot` plays for its own.
    pub fn owner(&self, slot: BodySlot) -> BodySlot {
        let clip = self.clips.get(slot as usize);
        clip.map_or(BodySlot::Idle, |(owner, _)| *owner)
    }
}

/// The clips of a character's model, read for its bones.
#[derive(Clone, Debug)]
pub struct Clips {
    pub skeleton: Skeleton,
    /// Those of the whole body.
    pub slots: Slots,
    /// Without one that fits, a character mines with its arms at its sides.
    swings: Vec<(Does, InHand, SwingClip)>,
    holds: Vec<(InHand, HoldClip)>,
    /// Of an item that is drawn, or else consumed.
    consumes: Vec<((bool, InHand), OverClip)>,
    /// Sorted by name.
    emotes: Vec<(String, OverClip)>,
    /// Sorted by name.
    statuses: Vec<(String, OverClip)>,
    /// How it holds itself, whatever plays.
    pub turns: Turns,
    pub heft: Heft,
    /// In first person, how far ahead of the neck its eyes are.
    pub eyes_ahead: f32,
}

/// What an arm strikes for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Does {
    Mine,
    /// Places a block, or uses one.
    Use,
    /// Strikes others with so many a blow of its chain, 1 for the first; an entry without a number is for them all.
    Strike(Option<u8>),
}

impl Does {
    /// How precisely an entry for this is about `wanted`, more being better; `None`: it is not.
    fn precision(self, wanted: Self) -> Option<u8> {
        match (self, wanted) {
            (Self::Strike(None), Self::Strike(Some(_))) => Some(0),
            _ => (self == wanted).then_some(1),
        }
    }
}

/// How precisely an entry is about `item` (`None`: the empty hand), more being better; `None` when it
/// is not about it. Of the classes of one tool, the first has it: what is mined is not looked at, since
/// nobody is told what another player mines.
fn precision(with: &InHand, item: Option<&ItemType>) -> Option<usize> {
    match with {
        InHand::Anything => Some(0),
        InHand::Class(class) => {
            let place = item?.tools.iter().position(|tool| tool.class == *class)?;
            Some(MAX_TOOL_CLASSES.saturating_sub(place))
        }
        InHand::Item(name) => (item?.name == *name).then_some(MAX_TOOL_CLASSES + 1),
    }
}

impl Clips {
    /// The clips `said` names, for the bones of the character `def`, and what is wrong with those that
    /// cannot be played. `None` without a clip to stand in: the character is not animated.
    pub fn read(
        models: Models<'_>,
        def: &SkinsDef,
        said: &CharacterAnimations,
    ) -> (Option<Self>, Vec<String>) {
        let skeleton = Skeleton::read(models.body, models.nodes, def);
        let mut problems = Vec::new();
        let mut filled = HashMap::new();
        for (&slot, entry) in &said.body {
            let at = format!("{}: {}: `{}`", entry.file, slot.name(), entry.clip.clip);
            match models.clip(entry.clip.model.as_deref(), &entry.clip.clip, &skeleton) {
                Ok(clip) => {
                    if let Some(gap) = clip.gap().filter(|_| loops(slot)) {
                        problems.push(format!("{at}: it plays in a loop, but {gap}"));
                    }
                    let clip = SlotClip {
                        clip,
                        stride: entry.clip.stride,
                        fade: (entry.clip.fade_ms).map(|ms| Duration::from_millis(ms.into())),
                    };
                    filled.insert(slot, Arc::new(clip));
                }
                Err(problem) => problems.push(format!("{at}: {problem}")),
            }
        }
        let mut swings = Vec::new();
        let mines = (said.mine.iter()).map(|(with, entry)| ("mine", Does::Mine, with, entry));
        let blows = (said.strike.iter())
            .map(|((with, blow), entry)| ("strike", Does::Strike(*blow), with, entry));
        let uses = (said.uses.iter()).map(|(with, entry)| ("use", Does::Use, with, entry));
        for (what, does, with, entry) in mines.chain(blows).chain(uses) {
            let at = format!("{}: {what} with {with}: `{}`", entry.file, entry.clip.clip);
            let contact = entry.clip.contact;
            match models.clip(entry.clip.model.as_deref(), &entry.clip.clip, &skeleton) {
                Ok(clip) if contact >= clip.length() => problems.push(format!(
                    "{at}: a contact at {contact} s, but it lasts {} s",
                    clip.length()
                )),
                Ok(clip) => {
                    let (model, seen) = (entry.clip.model.as_deref(), &entry.clip.first_person);
                    let seen = models.first_person(model, seen.as_deref(), &skeleton, &clip);
                    let swing = SwingClip {
                        first_person: seen.unwrap_or_else(|problem| {
                            problems.push(format!("{at}: {problem}"));
                            None
                        }),
                        clip,
                        contact,
                        fastest: said.holds(Poise::HurryMost),
                    };
                    swings.push((does, with.clone(), swing));
                }
                Err(problem) => problems.push(format!("{at}: {problem}")),
            }
        }
        let mut holds = Vec::new();
        for (with, entry) in &said.hold {
            let at = format!("{}: hold with {with}: `{}`", entry.file, entry.clip.clip);
            match models.clip(entry.clip.model.as_deref(), &entry.clip.clip, &skeleton) {
                Ok(clip) => {
                    if let Some(gap) = clip.gap() {
                        problems.push(format!("{at}: it plays in a loop, but {gap}"));
                    }
                    let (model, seen) = (entry.clip.model.as_deref(), &entry.clip.first_person);
                    let seen = models.first_person(model, seen.as_deref(), &skeleton, &clip);
                    let hold = HoldClip {
                        first_person: seen.unwrap_or_else(|problem| {
                            problems.push(format!("{at}: {problem}"));
                            None
                        }),
                        clip,
                    };
                    holds.push((with.clone(), hold));
                }
                Err(problem) => problems.push(format!("{at}: {problem}")),
            }
        }
        let mut consumes = Vec::new();
        let consumed = said.consume.iter().map(|entry| (false, entry));
        let drawn = said.draw.iter().map(|entry| (true, entry));
        for (draws, (with, entry)) in consumed.chain(drawn) {
            let what = if draws { "draw" } else { "consume" };
            let at = format!("{}: {what} with {with}: `{}`", entry.file, entry.clip.clip);
            match models.clip(entry.clip.model.as_deref(), &entry.clip.clip, &skeleton) {
                Ok(clip) => {
                    if let Some(gap) = clip.gap().filter(|_| !draws) {
                        problems.push(format!("{at}: it plays in a loop, but {gap}"));
                    }
                    let (model, seen) = (entry.clip.model.as_deref(), &entry.clip.first_person);
                    let seen = models.first_person(model, seen.as_deref(), &skeleton, &clip);
                    let look = OverClip {
                        first_person: seen.unwrap_or_else(|problem| {
                            problems.push(format!("{at}: {problem}"));
                            None
                        }),
                        clip,
                        fade: (entry.clip.fade_ms).map(|ms| Duration::from_millis(ms.into())),
                        once: draws,
                    };
                    consumes.push(((draws, with.clone()), look));
                }
                Err(problem) => problems.push(format!("{at}: {problem}")),
            }
        }
        let mut emotes = Vec::new();
        // Sorted, as the map is.
        for (name, entry) in &said.emote {
            let at = format!("{}: emote `{name}`: `{}`", entry.file, entry.clip.clip);
            match models.clip(entry.clip.model.as_deref(), &entry.clip.clip, &skeleton) {
                Ok(clip) => {
                    if let Some(gap) = clip.gap().filter(|_| !entry.clip.once) {
                        problems.push(format!("{at}: it plays in a loop, but {gap}"));
                    }
                    let look = OverClip {
                        clip,
                        first_person: None,
                        fade: (entry.clip.fade_ms).map(|ms| Duration::from_millis(ms.into())),
                        once: entry.clip.once,
                    };
                    emotes.push((name.clone(), look));
                }
                Err(problem) => problems.push(format!("{at}: {problem}")),
            }
        }
        let mut statuses = Vec::new();
        for (name, entry) in &said.status {
            let at = format!("{}: status `{name}`: `{}`", entry.file, entry.clip.clip);
            match models.clip(entry.clip.model.as_deref(), &entry.clip.clip, &skeleton) {
                Ok(clip) => {
                    if let Some(gap) = clip.gap() {
                        problems.push(format!("{at}: it plays in a loop, but {gap}"));
                    }
                    let look = OverClip {
                        clip,
                        first_person: None,
                        fade: (entry.clip.fade_ms).map(|ms| Duration::from_millis(ms.into())),
                        once: false,
                    };
                    statuses.push((name.clone(), look));
                }
                Err(problem) => problems.push(format!("{at}: {problem}")),
            }
        }
        let Some(idle) = filled.get(&BodySlot::Idle).cloned() else {
            return (None, problems);
        };
        let clips = Self {
            skeleton,
            slots: Slots::new(&filled, idle),
            swings,
            holds,
            consumes,
            emotes,
            statuses,
            turns: Turns::of(said),
            heft: Heft::of(said),
            eyes_ahead: said.holds(Poise::EyesAhead),
        };
        (Some(clips), problems)
    }

    /// The bones the clips move, in the order of a pose's.
    pub fn bones(&self) -> impl Iterator<Item = &str> {
        self.skeleton.names()
    }

    /// These for another body, whose bones are `skeleton` ([`Skeleton::of_body`]).
    pub fn on(&self, skeleton: Skeleton) -> Self {
        let moved = |clip: &Clip| clip.on(&self.skeleton, &skeleton);
        let slots = self.slots.map(moved);
        let swings = self.swings.iter().map(|(does, with, swing)| {
            let swing = SwingClip {
                clip: moved(&swing.clip),
                first_person: swing.first_person.as_ref().map(moved),
                ..*swing
            };
            (*does, with.clone(), swing)
        });
        let holds = self.holds.iter().map(|(with, hold)| {
            let hold = HoldClip {
                clip: moved(&hold.clip),
                first_person: hold.first_person.as_ref().map(moved),
            };
            (with.clone(), hold)
        });
        let consumes = (self.consumes.iter()).map(|(with, look)| (with.clone(), look.map(moved)));
        let emotes = (self.emotes.iter()).map(|(name, look)| (name.clone(), look.map(moved)));
        let statuses = (self.statuses.iter()).map(|(name, look)| (name.clone(), look.map(moved)));
        Self {
            slots,
            swings: swings.collect(),
            holds: holds.collect(),
            consumes: consumes.collect(),
            emotes: emotes.collect(),
            statuses: statuses.collect(),
            turns: self.turns,
            heft: self.heft,
            eyes_ahead: self.eyes_ahead,
            skeleton,
        }
    }

    #[cfg(test)]
    pub fn of(&self, slot: BodySlot) -> &SlotClip {
        self.slots.of(slot)
    }

    /// The place, for [`Self::swing`], of the clip that does `does` with `item` (`None`: a hand): the
    /// most precise one that fits. Without any to use it, an item strikes as it mines.
    pub fn swing_with(&self, does: Does, item: Option<&ItemType>) -> Option<usize> {
        let best = |wanted: Does| {
            let fitting = self.swings.iter().enumerate();
            fitting
                .filter_map(|(place, (does, with, _))| {
                    Some((precision(with, item)?, does.precision(wanted)?, place))
                })
                .max()
                .map(|(.., place)| place)
        };
        best(does).or_else(|| best(Does::Mine))
    }

    pub fn swing(&self, place: usize) -> Option<&SwingClip> {
        self.swings.get(place).map(|(.., swing)| swing)
    }

    /// The clip at `place` as if its pack gave none to its own player.
    #[cfg(test)]
    pub fn forget_first_person(&mut self, place: usize) {
        if let Some((.., swing)) = self.swings.get_mut(place) {
            swing.first_person = None;
        }
    }

    /// The place, for [`Self::hold`], of the clip `item` is carried with.
    pub fn hold_with(&self, item: &ItemType) -> Option<usize> {
        let fitting = self.holds.iter().enumerate();
        fitting
            .filter_map(|(place, (with, _))| Some((precision(with, Some(item))?, place)))
            .max()
            .map(|(_, place)| place)
    }

    pub fn hold(&self, place: usize) -> Option<&HoldClip> {
        self.holds.get(place).map(|(_, hold)| hold)
    }

    /// The place, for [`Self::consume`], of the clip `item` is consumed with, or drawn with if it is drawn.
    pub fn consume_with(&self, item: &ItemType) -> Option<usize> {
        let fitting = self.consumes.iter().enumerate();
        fitting
            .filter(|(_, ((draws, _), _))| *draws == item.drawn.is_some())
            .filter_map(|(place, ((_, with), _))| Some((precision(with, Some(item))?, place)))
            .max()
            .map(|(_, place)| place)
    }

    pub fn consume(&self, place: usize) -> Option<&OverClip> {
        self.consumes.get(place).map(|(_, look)| look)
    }

    /// The emotes that can be shown, by name.
    pub fn emotes(&self) -> impl Iterator<Item = &str> {
        self.emotes.iter().map(|(name, _)| name.as_str())
    }

    /// The place, for [`Self::emote`], of the emote `name`.
    pub fn emote_named(&self, name: &str) -> Option<usize> {
        (self.emotes)
            .binary_search_by(|(one, _)| one.as_str().cmp(name))
            .ok()
    }

    pub fn emote(&self, place: usize) -> Option<&OverClip> {
        self.emotes.get(place).map(|(_, look)| look)
    }

    /// The place, for [`Self::status`], of how the status `name` is borne; `None` when it does not show.
    pub fn status_named(&self, name: &str) -> Option<usize> {
        (self.statuses)
            .binary_search_by(|(one, _)| one.as_str().cmp(name))
            .ok()
    }

    pub fn status(&self, place: usize) -> Option<&OverClip> {
        self.statuses.get(place).map(|(_, look)| look)
    }
}

/// Whether the clip of `slot` starts again at its end; the others play once.
pub fn loops(slot: BodySlot) -> bool {
    !matches!(slot, BodySlot::JumpStart | BodySlot::Land)
}

#[cfg(test)]
mod tests;
