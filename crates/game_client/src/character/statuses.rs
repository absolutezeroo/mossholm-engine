//! What a character's statuses and the harm that strikes it show on it (ADR 0086): the colour laid over
//! its body ([`Tinted`]), the particles it gives off and the sounds it makes, as the packs'
//! `assets/statuses/` and `assets/harms/` say. The same for every player that is seen, this client's own
//! included.
//!
//! A status is known by its name: given again before it ends it goes on, and only one that counts more
//! times than before starts again. Those a character already has when this client first sees it did not
//! start now.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::status_looks::{BurstFile, LastingFile, StatusLooks};
use game_sim::{Blocks, MoveAbilities, Status, Statuses, Tick};

use super::particles::{Giving, Played, moves};
use super::sounds::Sounding;
use super::spawn::{CharacterBones, CharacterModel};
use crate::local_player::LocalPlayer;
use crate::net::players::Character;
use crate::particles::{Dice, play};
use crate::player::camera::OrbitCamera;
use crate::schedule::ClientSet;
use crate::shading::tints::Tinted;
use crate::statuses::Laid;
use crate::statuses::looks::Looks;
use crate::statuses::struck::Struck;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (color, show.run_if(resource_exists::<Blocks>))
            .chain()
            .in_set(ClientSet::Scene)
            .after(crate::statuses::struck::notice)
            // Each writes what starts.
            .after(super::sounds::sound)
            .after(super::creatures::gives::call)
            .after(super::creatures::struck::burst)
            .before(play),
    );
}

/// The statuses of a character that still hold. `own`: the tick of this client, for its own player, which is
/// ahead of what the server last sent of it; the others are not.
pub(super) fn held(
    statuses: Option<&Statuses>,
    own: Option<Tick>,
) -> impl Iterator<Item = &Status> {
    let all = statuses.into_iter().flat_map(Statuses::iter);
    all.filter(move |status| own.is_none_or(|tick| status.holds(tick)))
}

/// Lays over each character the colours of its statuses, in the order it got them, then that of the harm
/// that struck it.
fn color(
    time: Res<'_, Time>,
    looks: Res<'_, Looks>,
    mut characters: Query<
        '_,
        '_,
        (
            Entity,
            Option<&Statuses>,
            Option<&Struck>,
            Option<&MoveAbilities>,
            Option<&mut Tinted>,
        ),
        With<Character>,
    >,
    mut commands: Commands<'_, '_>,
) {
    let seconds = time.elapsed_secs_wrapped();
    for (character, statuses, struck, abilities, tinted) in &mut characters {
        let alive = !abilities.is_some_and(|abilities| abilities.inert);
        let laid = tint(&looks.0, statuses.filter(|_| alive), struck, seconds);
        let tint = Tinted::new(laid.color, laid.strength);
        match tinted {
            Some(mut tinted) => {
                tinted.set_if_neq(tint);
            }
            None if tint.is_none() => {}
            None => {
                commands.entity(character).try_insert(tint);
            }
        }
    }
}

fn tint(
    looks: &StatusLooks,
    statuses: Option<&Statuses>,
    struck: Option<&Struck>,
    seconds: f32,
) -> Laid {
    let held = statuses.into_iter().flat_map(Statuses::iter);
    let laid = held
        .filter_map(|status| looks.statuses.get(status.name.as_str())?.tint.as_ref())
        .fold(Laid::default(), |laid, tint| laid.tint(tint, seconds));
    let harm = struck
        .and_then(Struck::last)
        .and_then(|(by, ago)| Some((looks.harms.get(by)?.flash.as_ref()?, ago)));
    harm.map_or(laid, |(flash, ago)| laid.flash(flash, ago))
}

/// On a character: its statuses at the last frame, each with how many times it counted.
#[derive(Component, Default, PartialEq, Debug)]
pub(super) struct Had(BTreeMap<String, u8>);

/// What came to a character and what left it since the last frame.
#[derive(Default, PartialEq, Debug)]
struct Changed<'a> {
    started: Vec<&'a str>,
    ended: Vec<&'a str>,
}

impl<'a> Changed<'a> {
    /// `had` is `None` for one seen for the first time: nothing of it changed.
    fn between(had: Option<&'a BTreeMap<String, u8>>, has: &'a BTreeMap<String, u8>) -> Self {
        let Some(had) = had else {
            return Self::default();
        };
        let more = |(name, times): &(&String, &u8)| had.get(*name).is_none_or(|had| had < *times);
        let gone = |name: &&String| !has.contains_key(*name);
        Self {
            started: has
                .iter()
                .filter(more)
                .map(|(name, _)| name.as_str())
                .collect(),
            ended: had.keys().filter(gone).map(String::as_str).collect(),
        }
    }
}

/// A character as its particles and its sounds start from it.
struct Giver<'a> {
    model: Entity,
    bones: &'a CharacterBones,
    /// Seen from its own eyes.
    from_its_eyes: bool,
    carried: Vec3,
    moves: bool,
}

impl Giver<'_> {
    fn bone(&self, name: Option<&String>) -> Option<Entity> {
        match name {
            Some(name) => self.bones.0.get(name).copied(),
            // Its feet.
            None => Some(self.model),
        }
    }

    fn burst(
        &self,
        given: &BurstFile,
        giving: &mut Giving<'_, '_>,
        sounding: &mut Sounding<'_, '_>,
    ) {
        for one in &given.particles {
            if let Some(bone) = self.bone(one.from.as_ref())
                && (one.in_own_view || !self.from_its_eyes)
            {
                giving.start(&one.effect, bone, one.offset, self.carried);
            }
        }
        for one in &given.sounds {
            if let Some(bone) = self.bone(one.from.as_ref()) {
                sounding.start(&one.sound, bone);
            }
        }
    }

    /// `seconds` more of what lasts.
    fn go_on(
        &self,
        lasts: &LastingFile,
        seconds: f32,
        dice: &mut Dice,
        giving: &mut Giving<'_, '_>,
        sounding: &mut Sounding<'_, '_>,
    ) {
        for one in &lasts.particles {
            if !moves(one.moving, self.moves) || (self.from_its_eyes && !one.in_own_view) {
                continue;
            }
            let Some(bone) = self.bone(one.from.as_ref()) else {
                continue;
            };
            for _ in 0..dice.whole(one.per_s * seconds) {
                giving.start(&one.effect, bone, one.offset, self.carried);
            }
        }
        for one in &lasts.sounds {
            let Some(bone) = self.bone(one.from.as_ref()) else {
                continue;
            };
            if moves(one.moving, self.moves) {
                for _ in 0..dice.whole(one.per_s * seconds) {
                    sounding.start(&one.sound, bone);
                }
            }
        }
    }
}

type Characters<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static Statuses>,
        Option<&'static Struck>,
        Option<&'static MoveAbilities>,
        Has<LocalPlayer>,
        Option<&'static mut Had>,
    ),
>;

pub(super) fn show(
    (time, tick): (Res<'_, Time>, Res<'_, Tick>),
    looks: Res<'_, Looks>,
    cameras: Query<'_, '_, &OrbitCamera>,
    models: Query<
        '_,
        '_,
        (Entity, &ChildOf, &CharacterBones, Option<&Played>),
        With<CharacterModel>,
    >,
    mut characters: Characters<'_, '_>,
    mut giving: Giving<'_, '_>,
    mut sounding: Sounding<'_, '_>,
    mut dice: Local<'_, Dice>,
    mut commands: Commands<'_, '_>,
) {
    let seconds = time.delta_secs().min(0.1);
    let first_person = cameras.iter().any(|camera| camera.eyes().is_some());
    for (model, parent, bones, played) in &models {
        let character = parent.parent();
        let Ok((statuses, struck, abilities, own, had)) = characters.get_mut(character) else {
            continue;
        };
        let giver = Giver {
            model,
            bones,
            from_its_eyes: own && first_person,
            carried: played.map_or(Vec3::ZERO, |played| played.speed),
            moves: played.is_some_and(|played| played.moves),
        };
        // The one that kills it too.
        let harm = struck.and_then(Struck::now);
        if let Some(look) = harm.and_then(|by| looks.0.harms.get(by)) {
            giver.burst(&look.given, &mut giving, &mut sounding);
        }

        let dead = abilities.is_some_and(|abilities| abilities.inert);
        let has: BTreeMap<String, u8> = held(statuses.filter(|_| !dead), own.then_some(*tick))
            .map(|status| (status.name.as_str().to_owned(), status.times))
            .collect();
        // What death ends does so without a word.
        let changed = Changed::between(had.as_deref().map(|had| &had.0).filter(|_| !dead), &has);
        let look = |name: &str| looks.0.statuses.get(name);
        for look in changed.started.iter().filter_map(|name| look(name)) {
            giver.burst(&look.starts, &mut giving, &mut sounding);
        }
        for look in changed.ended.iter().filter_map(|name| look(name)) {
            giver.burst(&look.ends, &mut giving, &mut sounding);
        }
        for look in has.keys().filter_map(|name| look(name)) {
            giver.go_on(&look.lasts, seconds, &mut dice, &mut giving, &mut sounding);
        }
        match had {
            Some(mut had) => {
                had.set_if_neq(Had(has));
            }
            None => {
                commands.entity(character).try_insert(Had(has));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use game_content::particles::Rgb;
    use game_content::status_looks::{StatusLook, Tint};
    use game_protocol::{BoundedList, ContentName};
    use game_sim::{BodyChange, HandsChange, Status};

    use super::*;

    fn times(all: &[(&str, u8)]) -> BTreeMap<String, u8> {
        (all.iter())
            .map(|&(name, times)| (name.to_owned(), times))
            .collect()
    }

    #[test]
    fn a_status_starts_when_it_comes_or_counts_more_and_ends_when_it_goes() {
        let had = times(&[("a:gone", 1), ("a:less", 3), ("a:more", 1), ("a:same", 2)]);
        let has = times(&[("a:less", 2), ("a:more", 2), ("a:new", 1), ("a:same", 2)]);
        let changed = Changed::between(Some(&had), &has);
        assert_eq!(changed.started, ["a:more", "a:new"]);
        assert_eq!(changed.ended, ["a:gone"]);
        // Seen for the first time: it had them before.
        assert_eq!(Changed::between(None, &has), Changed::default());
    }

    #[test]
    fn a_body_takes_the_colours_of_its_statuses_the_last_over_the_others() {
        let look = |color: Rgb, strength| {
            let tint = Tint {
                color,
                strength,
                every_s: None,
            };
            StatusLook {
                tint: Some(tint),
                ..StatusLook::default()
            }
        };
        let looks = StatusLooks {
            statuses: BTreeMap::from([
                ("a:blue".to_owned(), look([0, 0, 255], 1.0).into()),
                ("a:half".to_owned(), look([255, 0, 0], 0.5).into()),
                ("a:plain".to_owned(), StatusLook::default().into()),
            ]),
            ..StatusLooks::default()
        };
        let statuses = |names: &[&str]| {
            let status = |name: &&str| Status {
                name: ContentName::new(name).unwrap(),
                times: 1,
                until: None,
                body: BodyChange::default(),
                hands: HandsChange::default(),
            };
            Statuses(BoundedList::new(names.iter().map(status).collect()).unwrap())
        };
        let laid = |names: &[&str]| tint(&looks, Some(&statuses(names)), None, 0.0);
        assert_eq!(laid(&[]), Laid::default());
        assert_eq!(laid(&["a:plain", "a:unknown"]), Laid::default());
        assert_eq!(laid(&["a:half"]).strength, 0.5);
        let both = laid(&["a:blue", "a:half"]);
        assert_eq!(both.strength, 1.0);
        assert_eq!(both.color, Vec3::new(0.5, 0.0, 0.5));
        assert_eq!(laid(&["a:half", "a:blue"]).color, Vec3::Z);
    }
}
