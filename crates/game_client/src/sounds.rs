//! Sounds (ADR 0084): what the packs' `assets/sounds/`, `sound_sets/` and `ambiences/` say, started by
//! what the client sees.
//!
//! What starts one ([`Plays`]): what happens to blocks and what players do ([`events`], from
//! `crate::happened`), what blocks make by themselves ([`given`]), the place one is in ([`places`]), the
//! strikes of a storm ([`weather`]), the menus ([`interface`]) and the characters (`character::sounds`).
//! [`voices`] follows each until it ends, as the place lets it through and gives it back
//! ([`acoustics`]), and has the [`engine`] play it; [`subtitles`] writes it for who asks. All of it is only heard: nothing here changes the
//! world, and nothing is sent; the server only tells what a rule or a command has start.

pub(crate) mod acoustics;
pub(crate) mod engine;
mod events;
mod given;
mod interface;
pub(crate) mod looks;
pub mod options;
pub(crate) mod places;
pub(crate) mod recordings;
pub(crate) mod speaker;
pub mod subtitles;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod voices;
mod weather;

use bevy::prelude::*;
use bevy::time::Real;
use game_sim::{Blocks, VoxelWorld};

use self::looks::{Files, Looks};
use self::options::SoundSettings;
use self::places::Surroundings;
use self::speaker::Speaker;
use self::subtitles::{SubtitleSettings, Subtitles};
use self::voices::{Ear, Frame, Place, Plays, Voices};
use crate::ClientPhase;
use crate::happened::Watches;
use crate::net::SoundsTold;
use crate::schedule::ClientSet;

/// What starts sounds, one system after the other.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct StartsSounds;

/// The windowed client's alone.
pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<Looks>()
        .init_resource::<Files>()
        .init_resource::<looks::Reading>()
        .init_resource::<SoundSettings>()
        .init_resource::<SubtitleSettings>()
        .init_resource::<Subtitles>()
        .init_resource::<SoundsTold>()
        .init_resource::<Plays>()
        .init_resource::<Voices>()
        .init_resource::<Speaker>()
        .init_resource::<Surroundings>()
        .init_resource::<given::Makers>()
        .init_resource::<places::Ambiences>()
        .init_resource::<weather::Struck>()
        .add_plugins(interface::plugin)
        .add_systems(
            Update,
            (looks::ask_again, looks::take_again)
                .chain()
                .in_set(ClientSet::Controls),
        )
        .add_systems(
            Update,
            (
                places::follow_room,
                events::server_told,
                events::blocks_changed,
                events::structures_fell,
                events::players_do,
                given::make,
                places::sound
                    .after(crate::skies::hour::follow)
                    .after(crate::skies::now::show),
                weather::thunder,
            )
                .chain()
                .after(Watches)
                .run_if(resource_exists::<Blocks>)
                .in_set(StartsSounds)
                .in_set(ClientSet::Scene),
        )
        // After the menus: what they start is heard in the frame it is pressed.
        .add_systems(
            Update,
            (
                interface::sound,
                speaker::open,
                play,
                subtitles::follow.run_if(in_state(ClientPhase::InGame)),
            )
                .chain()
                .in_set(ClientSet::Debug),
        );
    crate::session::land::reset_with_land::<SoundsTold>(app);
    crate::session::reset_on_leave::<given::Makers>(app);
    crate::session::reset_on_leave::<places::Ambiences>(app);
    crate::session::land::reset_with_land::<Surroundings>(app);
    crate::session::land::reset_with_land::<weather::Struck>(app);
    crate::session::reset_on_leave::<Subtitles>(app);
    let left = OnExit(crate::app_state::AppState::Session);
    app.add_systems(
        left,
        looks::leave_world.in_set(crate::session::SessionReset),
    );
}

/// Starts what this frame starts, and follows what is heard.
fn play(
    time: Res<'_, Time<Real>>,
    (blocks, world): (Option<Res<'_, Blocks>>, Option<Res<'_, VoxelWorld>>),
    (settings, subtitles): (Res<'_, SoundSettings>, Res<'_, SubtitleSettings>),
    around: Res<'_, Surroundings>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    windows: Query<'_, '_, &Window, With<bevy::window::PrimaryWindow>>,
    mut files: ResMut<'_, Files>,
    (mut plays, mut voices): (ResMut<'_, Plays>, ResMut<'_, Voices>),
    mut speaker: ResMut<'_, Speaker>,
    mut in_world: Local<'_, bool>,
) {
    let (_, looks, at) = cameras.iter().next().map_or_else(
        || (Vec3::ONE, Quat::IDENTITY, Vec3::ZERO),
        GlobalTransform::to_scale_rotation_translation,
    );
    let world = world.as_deref().filter(|_| blocks.is_some());
    if *in_world && world.is_none() {
        voices.leave_world();
    }
    *in_world = world.is_some();
    let in_front = windows.iter().next().is_none_or(|window| window.focused);
    let whole = if in_front || !settings.only_in_front {
        settings.whole()
    } else {
        0.0
    };
    let frame = Frame {
        now_s: time.elapsed_secs_f64(),
        seconds: time.delta_secs(),
        ear: Ear {
            at,
            under: world.is_some() && around.fluid.is_some(),
        },
        place: Place {
            world,
            walls: &around.walls,
            room: &around.room,
        },
        settings: &settings,
        in_words: subtitles.shown,
    };
    let mut engine = speaker.engine();
    if let Some(engine) = engine.as_deref_mut() {
        engine.listen(at, looks, whole);
    }
    voices.follow(&frame, &mut plays, &mut files.0, engine);
}
