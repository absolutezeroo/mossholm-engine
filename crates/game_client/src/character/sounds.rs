//! The sounds of characters (ADR 0084): those of the movement and the emote a character plays, of the
//! statuses it bears and of what it consumes, at the moments its files say, and those the parts it
//! wears make. Each comes from a bone, where the last frame drew it. The steps are not here: they come
//! with the ground (`crate::sounds`).

use std::collections::BTreeSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::sounds::ClipSounds;
use game_sim::Blocks;

use super::PlayerSkins;
use super::particles::{Consumption, Moment, Played, moves, times};
use super::parts::Worn;
use super::spawn::{CharacterBones, CharacterModel};
use crate::particles::Dice;
use crate::schedule::ClientSet;
use crate::sounds::StartsSounds;
use crate::sounds::looks::Looks;
use crate::sounds::voices::{Play, Plays};

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        sound
            .run_if(resource_exists::<Blocks>)
            .in_set(ClientSet::Scene)
            .after(super::particles::give_off)
            // Each writes what starts.
            .after(StartsSounds),
    );
}

/// What starts the sounds of a character, and the names no pack here has, each told once.
#[derive(SystemParam)]
pub(super) struct Sounding<'w, 's> {
    looks: Res<'w, Looks>,
    plays: ResMut<'w, Plays>,
    bones: Query<'w, 's, &'static GlobalTransform>,
    unknown: Local<'s, BTreeSet<String>>,
}

impl Sounding<'_, '_> {
    pub(super) fn start(&mut self, sound: &str, from: Entity) {
        if let Some(at) = self.place(from) {
            self.play(sound, at, (1.0, 0.0));
        }
    }

    /// Where the last frame drew `bone`.
    pub(super) fn place(&self, bone: Entity) -> Option<Vec3> {
        self.bones.get(bone).ok().map(GlobalTransform::translation)
    }

    /// Starts `sound` at `at`, as high as `pitch` says beside its file, `delay_s` seconds from now.
    pub(super) fn play(&mut self, sound: &str, at: Vec3, (pitch, delay_s): (f32, f32)) {
        let Some(found) = self.looks.0.sounds.get(sound) else {
            if !self.unknown.contains(sound) {
                warn!("a character asks for the sound `{sound}`, which no pack here has");
                self.unknown.insert(sound.to_owned());
            }
            return;
        };
        self.plays.push(Play {
            pitch,
            delay_s,
            ..Play::at(found, at)
        });
    }
}

type Models<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static CharacterBones,
        &'static Played,
    ),
    With<CharacterModel>,
>;

pub(super) fn sound(
    time: Res<'_, Time>,
    skins: Res<'_, PlayerSkins>,
    models: Models<'_, '_>,
    characters: Query<'_, '_, Option<&Worn>>,
    consumption: Consumption<'_>,
    mut sounding: Sounding<'_, '_>,
    mut dice: Local<'_, Dice>,
) {
    let seconds = time.delta_secs();
    let skins = &skins.0;
    for (model, parent, bones, played) in &models {
        let from = |name: Option<&String>| match name {
            Some(name) => bones.0.get(name).copied(),
            // Its feet.
            None => Some(model),
        };
        let clip = |sounding: &mut Sounding<'_, '_>, all: &[ClipSounds], moment: Moment| {
            for one in all {
                let starts = times(one.at_s, one.every_s, moment);
                if let Some(bone) = from(one.from.as_ref()).filter(|_| starts) {
                    sounding.start(&one.sound, bone);
                }
            }
        };
        if let Some((slot, moment)) = played.body_now
            && let Some(filled) = skins.animations.body.get(&slot)
        {
            clip(&mut sounding, &filled.clip.sounds, moment);
        }
        if let Some((emote, moment)) = &played.emote_now
            && let Some(filled) = skins.animations.emote.get(emote.as_str())
        {
            clip(&mut sounding, &filled.clip.sounds, *moment);
        }
        for (status, moment) in &played.statuses_now {
            if let Some(filled) = skins.animations.status.get(status) {
                clip(&mut sounding, &filled.clip.sounds, *moment);
            }
        }
        let look = consumption.look(&skins.animations, played.item);
        if let Some((look, moment)) = look.zip(played.consume_now) {
            clip(&mut sounding, &look.sounds, moment);
        }
        if let Some(look) = look.filter(|_| played.consumed) {
            clip(&mut sounding, &look.end_sounds, (None, 0.0));
        }
        let worn = characters.get(parent.parent()).ok().flatten();
        for part in worn.into_iter().flat_map(|worn| &worn.parts) {
            let Some(part) = skins.def.parts.get(part) else {
                continue;
            };
            let Some(&bone) = bones.0.get(&part.attach) else {
                continue;
            };
            for one in part
                .sounds
                .iter()
                .filter(|one| moves(one.moving, played.moves))
            {
                for _ in 0..dice.whole(one.per_s * seconds.min(0.1)) {
                    sounding.start(&one.sound, bone);
                }
            }
        }
    }
}
