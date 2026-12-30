//! The particles of characters (ADR 0083): those of the movement and the emote a character plays, of
//! the statuses it bears and of what it consumes, at the moments its files say, and those the parts it
//! wears give off. Each starts from a bone, where the last frame drew it.

use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::animations::{BodySlot, CharacterAnimations, ConsumeClip};
use game_content::particles::ClipParticles;
use game_net::{PlayerAction, PlayerEmote};
use game_sim::{Blocks, Items, MoveAbilities, SimVel, Statuses, TICK_HZ, Tick};
use game_voxel::ItemTypeId;

use super::PlayerSkins;
use super::animation::{Animator, PosesCharacters};
use super::parts::Worn;
use super::spawn::{CharacterBones, CharacterModel};
use super::statuses::held;
use crate::local_player::LocalPlayer;
use crate::net::players::smoothing::OtherPlayer;
use crate::particles::looks::Looks;
use crate::particles::pool::{Place, Start};
use crate::particles::{Dice, Starts, StartsParticles, play};
use crate::player::control::Consuming;
use crate::schedule::ClientSet;
use crate::units::BLOCKS_PER_SECOND_PER_UNIT;

/// Past this speed, in blocks a second, a character moves.
const MOVES: f32 = 0.5;
/// An emote, or an item being consumed, seen for the first time this many seconds after it started is seen from its start.
const LATE_S: f32 = 0.5;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        give_off
            .run_if(resource_exists::<Blocks>)
            .in_set(ClientSet::Scene)
            .after(PosesCharacters)
            // Each writes what starts.
            .after(StartsParticles)
            .before(play),
    );
}

/// On a character's model: how long it has played what it plays, in seconds.
#[derive(Component, Default, PartialEq, Debug)]
pub(super) struct Played {
    body: Option<(BodySlot, f32)>,
    /// By the tick it started at.
    emote: Option<(u32, f32)>,
    /// What it consumes, as the emote.
    consume: Option<(u32, f32)>,
    /// How many items the server says this client's player consumed.
    count: Option<u8>,
    /// What it plays in this frame: its sounds go by the same (`super::sounds`).
    pub body_now: Option<(BodySlot, Moment)>,
    pub emote_now: Option<(String, Moment)>,
    pub consume_now: Option<Moment>,
    /// The statuses it bears in a way its packs say, each with how long it has.
    statuses: BTreeMap<String, f32>,
    pub statuses_now: Vec<(String, Moment)>,
    /// It is done with [`Self::item`] in this frame.
    pub consumed: bool,
    /// What it consumes, or did last.
    pub item: Option<ItemTypeId>,
    pub moves: bool,
    /// How fast it goes, in blocks a second: what it gives off goes with it.
    pub speed: Vec3,
}

impl Played {
    /// It has the statuses `held` in this frame, `seconds` after the last one.
    fn bears<'a>(&mut self, held: impl Iterator<Item = &'a str>, seconds: f32) {
        let before = std::mem::take(&mut self.statuses);
        self.statuses_now.clear();
        for name in held {
            let moment =
                (before.get(name)).map_or((None, 0.0), |time| (Some(*time), time + seconds));
            self.statuses.insert(name.to_owned(), moment.1);
            self.statuses_now.push((name.to_owned(), moment));
        }
    }
}

/// A frame of something that is played, in seconds since it began: the one before, `None` when it begins
/// now, and this one.
pub(super) type Moment = (Option<f32>, f32);

/// Whether something said to start `at_s` seconds after what it goes with began, then every `every_s`,
/// starts in this frame; at most once.
pub(super) fn times(at_s: f32, every_s: Option<f32>, (before, now): Moment) -> bool {
    let times = |seconds: f32| {
        let past = seconds - at_s;
        match every_s {
            _ if past < 0.0 => 0.0,
            Some(every) => (past / every).floor() + 1.0,
            None => 1.0,
        }
    };
    times(now) > before.map_or(0.0, times)
}

pub(super) fn starts(one: &ClipParticles, moment: Moment) -> bool {
    times(one.at_s, one.every_s, moment)
}

/// Goes on by `seconds` in what `key` names: how long it had been played, `None` when it begins now, and
/// how long it has been.
pub(super) fn goes_on<K: PartialEq>(held: &mut Option<(K, f32)>, key: K, seconds: f32) -> Moment {
    match held {
        Some((last, time)) if *last == key => {
            let before = *time;
            *time += seconds;
            (Some(before), *time)
        }
        _ => {
            *held = Some((key, 0.0));
            (None, 0.0)
        }
    }
}

/// As [`goes_on`], for what is played or consumed since `since`, `elapsed` seconds ago as far as is known.
fn plays(held: &mut Option<(u32, f32)>, (since, elapsed): (u32, f32), seconds: f32) -> Moment {
    let moment = goes_on(held, since, seconds);
    if moment.0.is_none() && elapsed > LATE_S {
        // It was there before this client saw it: what it started then is over.
        *held = Some((since, elapsed));
        return (Some(elapsed), elapsed);
    }
    moment
}

/// What this client's player consumes.
#[derive(SystemParam)]
pub(super) struct Consumption<'w> {
    consuming: Option<Res<'w, Consuming>>,
    tick: Option<Res<'w, Tick>>,
    items: Option<Res<'w, Items>>,
}

impl Consumption<'_> {
    /// Puts in `played` what its player consumes in this frame, and whether it is done with one: `other`
    /// as it is drawn, else this client's own, `action` being what the server says of it.
    fn follow(
        &self,
        played: &mut Played,
        other: Option<&OtherPlayer>,
        action: Option<&PlayerAction>,
        seconds: f32,
    ) {
        let (now, item, consumed) = if let Some(other) = other {
            let now = (other.consuming())
                .map(|drawn| (drawn.start, drawn.elapsed as f32 / TICK_HZ as f32));
            (now, other.item(), other.consumed())
        } else {
            let count = action.map(|action| action.consumed);
            let before = std::mem::replace(&mut played.count, count);
            let own = self.consuming.as_deref().zip(self.tick.as_deref());
            let now = own.and_then(|(consuming, tick)| consuming.under_way(*tick));
            (
                now.map(|now| (now.start, 0.0)),
                own.and_then(|(consuming, _)| consuming.item()),
                before.zip(count).is_some_and(|(before, now)| before != now),
            )
        };
        // Its last one is gone from the hand as it is done with.
        if now.is_some() || played.item.is_none() {
            played.item = item;
        }
        played.consumed = consumed;
        played.consume_now = now.map(|now| plays(&mut played.consume, now, seconds));
        if now.is_none() {
            played.consume = None;
        }
    }

    /// What its packs say of consuming `item`.
    pub(super) fn look<'a>(
        &self,
        animations: &'a CharacterAnimations,
        item: Option<ItemTypeId>,
    ) -> Option<&'a ConsumeClip> {
        animations.consumes(self.items.as_ref()?.get(item?)?)
    }
}

/// What starts the effects of a character, and the names no pack here has, each told once.
#[derive(SystemParam)]
pub(super) struct Giving<'w, 's> {
    looks: Res<'w, Looks>,
    starts: ResMut<'w, Starts>,
    bones: Query<'w, 's, &'static GlobalTransform>,
    unknown: Local<'s, BTreeSet<String>>,
}

impl Giving<'_, '_> {
    pub(super) fn start(
        &mut self,
        effect: &str,
        from: Entity,
        offset: (f32, f32, f32),
        carried: Vec3,
    ) {
        let at = (self.bones.get(from)).map(|bone| bone.transform_point(offset.into()));
        if let Ok(at) = at {
            self.start_at(effect, at, carried);
        }
    }

    /// As [`Self::start`], from the place `at`.
    pub(super) fn start_at(&mut self, effect: &str, at: Vec3, carried: Vec3) {
        let Some(found) = self.looks.particles.effects.get(effect) else {
            if !self.unknown.contains(effect) {
                warn!("a character asks for the particles `{effect}`, which no pack here has");
                self.unknown.insert(effect.to_owned());
            }
            return;
        };
        self.starts.push(Start {
            carried,
            ..Start::new(found, Place::point(at), None)
        });
    }
}

type Models<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Animator,
        &'static CharacterBones,
        Option<&'static mut Played>,
    ),
    With<CharacterModel>,
>;

pub(super) fn give_off(
    time: Res<'_, Time>,
    skins: Res<'_, PlayerSkins>,
    mut models: Models<'_, '_>,
    characters: Query<
        '_,
        '_,
        (
            &SimVel,
            Option<&OtherPlayer>,
            (Option<&PlayerEmote>, Option<&PlayerAction>),
            Option<&Worn>,
            Option<&MoveAbilities>,
            Option<&Statuses>,
            Has<LocalPlayer>,
        ),
    >,
    consumption: Consumption<'_>,
    mut giving: Giving<'_, '_>,
    mut dice: Local<'_, Dice>,
    mut commands: Commands<'_, '_>,
) {
    let seconds = time.delta_secs();
    let skins = &skins.0;
    for (model, parent, animator, bones, played) in &mut models {
        let Some(mut played) = played else {
            commands.entity(model).try_insert(Played::default());
            continue;
        };
        let Ok((&simulated, other, (emote, action), worn, abilities, statuses, local)) =
            characters.get(parent.parent())
        else {
            continue;
        };
        // Hidden, a dead one gives off nothing (`super::own_view`), nor is it heard.
        if abilities.is_some_and(|abilities| abilities.inert) {
            played.set_if_neq(Played::default());
            continue;
        }
        let drawn = other.and_then(OtherPlayer::drawn);
        let velocity = drawn.map_or(simulated, |body| body.vel).0;
        let speed = Vec3::new(velocity.x as f32, velocity.y as f32, velocity.z as f32)
            * BLOCKS_PER_SECOND_PER_UNIT;
        let from = |name: Option<&String>| match name {
            Some(name) => bones.0.get(name).copied(),
            // Its feet.
            None => Some(model),
        };
        let clip = |giving: &mut Giving<'_, '_>, all: &[ClipParticles], moment| {
            for one in all.iter().filter(|one| starts(one, moment)) {
                if let Some(bone) = from(one.from.as_ref()) {
                    giving.start(&one.effect, bone, one.offset, speed);
                }
            }
        };

        played.body_now = None;
        if let Some(slot) = skins.animations.played(animator.current()) {
            let moment = goes_on(&mut played.body, slot, seconds);
            played.body_now = Some((slot, moment));
            if let Some(filled) = skins.animations.body.get(&slot) {
                clip(&mut giving, &filled.clip.particles, moment);
            }
        }

        let emoting = match other {
            Some(other) => other
                .emote()
                .map(|(emote, ticks)| (emote, ticks as f32 / TICK_HZ as f32)),
            None => emote
                .and_then(|emote| emote.played.as_ref())
                .map(|emote| (emote, 0.0)),
        };
        if let Some((emote, elapsed)) = emoting {
            let moment = plays(&mut played.emote, (emote.since, elapsed), seconds);
            played.emote_now = Some((emote.emote.as_str().to_owned(), moment));
            let filled = skins.animations.emote.get(emote.emote.as_str());
            if let Some(filled) = filled {
                clip(&mut giving, &filled.clip.particles, moment);
            }
        } else {
            played.emote = None;
            played.emote_now = None;
        }

        if local || other.is_some() {
            consumption.follow(&mut played, other, action, seconds);
            let look = consumption.look(&skins.animations, played.item);
            if let Some((look, moment)) = look.zip(played.consume_now) {
                clip(&mut giving, &look.particles, moment);
            }
            if let Some(look) = look.filter(|_| played.consumed) {
                clip(&mut giving, &look.end_particles, (None, 0.0));
            }
        }

        let own = consumption.tick.as_deref().filter(|_| local).copied();
        let bears = &skins.animations.status;
        let names = held(statuses, own).map(|status| status.name.as_str());
        played.bears(names.filter(|name| bears.contains_key(*name)), seconds);
        for (name, moment) in &played.statuses_now {
            if let Some(filled) = bears.get(name) {
                clip(&mut giving, &filled.clip.particles, *moment);
            }
        }

        let is_moving = speed.length() > MOVES;
        played.moves = is_moving;
        played.speed = speed;
        for part in worn.into_iter().flat_map(|worn| &worn.parts) {
            let Some(part) = skins.def.parts.get(part) else {
                continue;
            };
            let Some(&bone) = bones.0.get(&part.attach) else {
                continue;
            };
            for one in part
                .particles
                .iter()
                .filter(|one| moves(one.moving, is_moving))
            {
                for _ in 0..dice.whole(one.per_s * seconds.min(0.1)) {
                    giving.start(&one.effect, bone, one.offset, speed);
                }
            }
        }
    }
}

/// Whether a part that asks for its wearer to be `moving`, or not, has it so.
pub(super) fn moves(moving: Option<bool>, is_moving: bool) -> bool {
    moving.is_none_or(|moving| moving == is_moving)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(at_s: f32, every_s: Option<f32>) -> ClipParticles {
        ClipParticles {
            effect: "a:b".to_owned(),
            from: None,
            offset: (0.0, 0.0, 0.0),
            at_s,
            every_s,
        }
    }

    /// How many times `one` starts in `seconds`, a sixteenth of a second a frame.
    fn count(one: &ClipParticles, seconds: f32) -> usize {
        let mut held = None;
        (0..(seconds * 16.0) as usize)
            .filter(|_| starts(one, goes_on(&mut held, BodySlot::Walk, 1.0 / 16.0)))
            .count()
    }

    #[test]
    fn once_at_its_moment_or_again_and_again() {
        assert_eq!(count(&at(0.0, None), 5.0), 1);
        assert_eq!(count(&at(1.0, None), 0.9), 0);
        assert_eq!(count(&at(1.0, None), 5.0), 1);
        // At 0, 0.5, 1, 1.5.
        assert_eq!(count(&at(0.0, Some(0.5)), 2.0), 4);
        assert_eq!(count(&at(1.0, Some(0.5)), 2.0), 2);
    }

    /// Seen from its start, it gives what it starts with; seen late, only what comes after.
    #[test]
    fn what_was_there_before_is_joined_where_it_is() {
        let first = at(0.0, None);
        let mut held = None;
        assert!(starts(&first, plays(&mut held, (7, 0.1), 0.1)));
        assert!(!starts(&first, plays(&mut held, (7, 0.2), 0.1)));
        let mut held = None;
        let late = plays(&mut held, (7, 0.9), 0.1);
        assert_eq!(late, (Some(0.9), 0.9));
        assert!(!starts(&first, late));
        assert!(starts(&at(1.0, None), plays(&mut held, (7, 1.0), 0.2)));
    }

    #[test]
    fn a_status_goes_on_as_long_as_it_is_borne() {
        let mut played = Played::default();
        let mut frame = |names: &[&str]| {
            played.bears(names.iter().copied(), 0.5);
            played.statuses_now.clone()
        };
        let is = |name: &str, moment| (name.to_owned(), moment);
        assert_eq!(frame(&["a:b"]), [is("a:b", (None, 0.0))]);
        let both = frame(&["a:b", "a:c"]);
        assert_eq!(both, [is("a:b", (Some(0.0), 0.5)), is("a:c", (None, 0.0))]);
        assert_eq!(frame(&["a:c"]), [is("a:c", (Some(0.0), 0.5))]);
        assert_eq!(frame(&["a:b"]), [is("a:b", (None, 0.0))]);
    }

    #[test]
    fn another_movement_begins_again() {
        let mut held = None;
        goes_on(&mut held, BodySlot::Walk, 0.5);
        assert_eq!(goes_on(&mut held, BodySlot::Walk, 0.5), (Some(0.0), 0.5));
        assert_eq!(goes_on(&mut held, BodySlot::Idle, 0.5), (None, 0.0));
        assert_eq!(goes_on(&mut held, BodySlot::Walk, 0.5), (None, 0.0));
    }

    #[test]
    fn a_part_gives_when_its_wearer_does_as_it_says() {
        assert!(moves(None, true) && moves(None, false));
        assert!(moves(Some(true), true) && !moves(Some(true), false));
    }
}
