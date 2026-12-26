//! The particles of characters (ADR 0083): those of the movement and the emote a character plays, at
//! the moments its files say, and those the parts it wears give off. Each starts from a bone, where the
//! last frame drew it.

use std::collections::BTreeSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::animations::BodySlot;
use game_content::particles::{ClipParticles, PartParticles};
use game_net::PlayerEmote;
use game_sim::{Blocks, SimVel, TICK_HZ};

use super::PlayerSkins;
use super::animation::{Animator, PosesCharacters};
use super::parts::Worn;
use super::spawn::{CharacterBones, CharacterModel};
use crate::net::players::smoothing::OtherPlayer;
use crate::particles::looks::Looks;
use crate::particles::pool::{Place, Start};
use crate::particles::{Dice, Starts, StartsParticles, play};
use crate::schedule::ClientSet;
use crate::units::BLOCKS_PER_SECOND_PER_UNIT;

/// Past this speed, in blocks a second, a character moves.
const MOVES: f32 = 0.5;
/// An emote seen for the first time this many seconds after it started is seen from its start.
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
#[derive(Component, Default, Debug)]
struct Played {
    body: Option<(BodySlot, f32)>,
    /// By the tick it started at.
    emote: Option<(u32, f32)>,
}

/// How many times `one` starts after `before` and until `now`, in seconds since what it goes with began;
/// at most once.
fn starts(one: &ClipParticles, before: Option<f32>, now: f32) -> bool {
    let times = |seconds: f32| {
        let past = seconds - one.at_s;
        match one.every_s {
            _ if past < 0.0 => 0.0,
            Some(every) => (past / every).floor() + 1.0,
            None => 1.0,
        }
    };
    times(now) > before.map_or(0.0, times)
}

/// Goes on by `seconds` in what `key` names: how long it had been played, `None` when it begins now, and
/// how long it has been.
fn goes_on<K: PartialEq + Copy>(
    held: &mut Option<(K, f32)>,
    key: K,
    seconds: f32,
) -> (Option<f32>, f32) {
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

/// What starts the effects of a character, and the names no pack here has, each told once.
#[derive(SystemParam)]
struct Giving<'w, 's> {
    looks: Res<'w, Looks>,
    starts: ResMut<'w, Starts>,
    bones: Query<'w, 's, &'static GlobalTransform>,
    unknown: Local<'s, BTreeSet<String>>,
}

impl Giving<'_, '_> {
    fn start(&mut self, effect: &str, from: Entity, offset: (f32, f32, f32), carried: Vec3) {
        let Some(found) = self.looks.particles.effects.get(effect) else {
            if !self.unknown.contains(effect) {
                warn!("a character asks for the particles `{effect}`, which no pack here has");
                self.unknown.insert(effect.to_owned());
            }
            return;
        };
        let Ok(bone) = self.bones.get(from) else {
            return;
        };
        let at = bone.transform_point(offset.into());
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

fn give_off(
    time: Res<'_, Time>,
    skins: Res<'_, PlayerSkins>,
    mut models: Models<'_, '_>,
    characters: Query<
        '_,
        '_,
        (
            &SimVel,
            Option<&OtherPlayer>,
            Option<&PlayerEmote>,
            Option<&Worn>,
        ),
    >,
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
        let Ok((&simulated, other, emote, worn)) = characters.get(parent.parent()) else {
            continue;
        };
        let drawn = other.and_then(OtherPlayer::drawn);
        let velocity = drawn.map_or(simulated, |body| body.vel).0;
        let speed = Vec3::new(velocity.x as f32, velocity.y as f32, velocity.z as f32)
            * BLOCKS_PER_SECOND_PER_UNIT;
        let from = |name: Option<&String>| match name {
            Some(name) => bones.0.get(name).copied(),
            // Its feet.
            None => Some(model),
        };
        let clip = |giving: &mut Giving<'_, '_>, all: &[ClipParticles], before, now| {
            for one in all.iter().filter(|one| starts(one, before, now)) {
                if let Some(bone) = from(one.from.as_ref()) {
                    giving.start(&one.effect, bone, one.offset, speed);
                }
            }
        };

        if let Some(slot) = skins.animations.played(animator.current()) {
            let (before, now) = goes_on(&mut played.body, slot, seconds);
            if let Some(filled) = skins.animations.body.get(&slot) {
                clip(&mut giving, &filled.clip.particles, before, now);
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
            let (mut before, mut now) = goes_on(&mut played.emote, emote.since, seconds);
            if before.is_none() && elapsed > LATE_S {
                // It was there before this client saw it: what it started then is over.
                (before, now) = (Some(elapsed), elapsed);
                played.emote = Some((emote.since, elapsed));
            }
            let filled = skins.animations.emote.get(emote.emote.as_str());
            if let Some(filled) = filled {
                clip(&mut giving, &filled.clip.particles, before, now);
            }
        } else {
            played.emote = None;
        }

        let moves = speed.length() > MOVES;
        for part in worn.into_iter().flat_map(|worn| &worn.parts) {
            let Some(part) = skins.def.parts.get(part) else {
                continue;
            };
            let Some(&bone) = bones.0.get(&part.attach) else {
                continue;
            };
            for one in part.particles.iter().filter(|one| gives(one, moves)) {
                for _ in 0..dice.whole(one.per_s * seconds.min(0.1)) {
                    giving.start(&one.effect, bone, one.offset, speed);
                }
            }
        }
    }
}

fn gives(one: &PartParticles, moves: bool) -> bool {
    one.moving.is_none_or(|moving| moving == moves)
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
            .filter(|_| {
                let (before, now) = goes_on(&mut held, BodySlot::Walk, 1.0 / 16.0);
                starts(one, before, now)
            })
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
        let part = |moving| PartParticles {
            effect: "a:b".to_owned(),
            offset: (0.0, 0.0, 0.0),
            per_s: 1.0,
            moving,
        };
        assert!(gives(&part(None), true) && gives(&part(None), false));
        assert!(gives(&part(Some(true)), true) && !gives(&part(Some(true)), false));
    }
}
