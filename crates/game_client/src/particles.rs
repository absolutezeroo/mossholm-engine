//! Particles (ADR 0083): what the packs' `assets/particles/` say, started by what the client sees.
//!
//! What happens starts effects ([`Starts`]): the blocks and the players ([`events`]), the blocks that
//! give some off by themselves ([`given`]), the air around the camera ([`air`]), and the characters
//! (`character::particles`). [`play`] starts them in the [`pool`], which moves them, and says what is
//! drawn (`shading::particles`). All of it is only seen: nothing here changes the world, and nothing is
//! sent; the server only tells what a rule or a command has start. What the player lets show is [`ParticleSettings`](options::ParticleSettings).

pub(crate) mod air;
mod dice;
pub mod events;
mod given;
pub(crate) mod looks;
pub mod options;
pub(crate) mod paint;
pub(crate) mod pool;
#[cfg(test)]
pub(crate) mod tests;

use bevy::prelude::*;
use game_sim::{Blocks, VoxelWorld};
use game_voxel::appearance::BlockAppearances;

pub(crate) use dice::Dice;

use self::looks::Looks;
use self::options::ParticleSettings;
use self::paint::Paint;
use self::pool::{Around, Land, Pool, Start};
use crate::net::ParticlesTold;
use crate::schedule::ClientSet;
use crate::shading::particles::ShownParticles;
use crate::terrain::chunks::Appearances;
use crate::terrain::light::{BlocksWritten, TerrainLight};
use crate::terrain::textures::BlockPixels;

/// The most effects that start in a frame.
const MOST_STARTS: usize = 512;

/// The effects to start this frame.
#[derive(Resource, Default)]
pub(crate) struct Starts(Vec<Start>);

impl Starts {
    /// Past [`MOST_STARTS`] in a frame, it does not start.
    pub fn push(&mut self, start: Start) {
        if self.0.len() < MOST_STARTS {
            self.0.push(start);
        }
    }
}

/// What starts effects, one system after the other.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct StartsParticles;

/// The windowed client's alone.
pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<Looks>()
        .init_resource::<looks::Reading>()
        .init_resource::<ParticleSettings>()
        .init_resource::<BlocksWritten>()
        .init_resource::<ParticlesTold>()
        .init_resource::<given::Givers>()
        .init_resource::<air::Air>()
        .init_resource::<Starts>()
        .init_resource::<Pool>()
        .add_systems(
            Update,
            (looks::ask_again, looks::take_again)
                .chain()
                .in_set(ClientSet::Controls),
        )
        .add_systems(
            Update,
            (
                (
                    events::server_told,
                    events::blocks_changed,
                    events::players_move
                        // Another player is where this frame draws them.
                        .after(crate::net::players::smoothing::draw_other_players),
                    given::give,
                    air::appear.after(crate::skies::hour::follow),
                )
                    .chain()
                    .in_set(StartsParticles),
                play.after(StartsParticles),
            )
                .run_if(resource_exists::<Blocks>)
                .in_set(ClientSet::Scene),
        );
    crate::session::reset_on_leave::<BlocksWritten>(app);
    crate::session::reset_on_leave::<ParticlesTold>(app);
    crate::session::reset_on_leave::<given::Givers>(app);
    crate::session::reset_on_leave::<air::Air>(app);
    crate::session::reset_on_leave::<Starts>(app);
    crate::session::reset_on_leave::<Pool>(app);
    crate::session::reset_on_leave::<ShownParticles>(app);
}

/// Starts what this frame starts, moves every particle, and says what is drawn.
pub(crate) fn play(
    (time, blocks, world, settings): (
        Res<'_, Time>,
        Res<'_, Blocks>,
        Res<'_, VoxelWorld>,
        Res<'_, ParticleSettings>,
    ),
    looks: Res<'_, Looks>,
    (light, appearances, pixels): (
        Option<Res<'_, TerrainLight>>,
        Option<Res<'_, Appearances>>,
        Option<Res<'_, BlockPixels>>,
    ),
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    (mut starts, mut pool): (ResMut<'_, Starts>, ResMut<'_, Pool>),
    mut shown: ResMut<'_, ShownParticles>,
) {
    if looks.is_changed() || settings.amount.share() <= 0.0 {
        // The pictures may be elsewhere now.
        pool.clear();
    }
    if appearances.as_ref().is_some_and(DetectChanges::is_changed) {
        pool.repaint();
    }
    let starts = std::mem::take(&mut starts.0);
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let around = Around {
        ground: &Land {
            world: &world,
            blocks: &blocks.0,
            light: light.as_deref(),
        },
        looks: &looks,
        paint: Paint {
            looks: appearances
                .as_ref()
                .map(|looks| -> &BlockAppearances { &looks.0 }),
            pixels: pixels.as_deref(),
        },
        settings: &settings,
        eye,
    };
    pool.advance(time.delta_secs(), &around);
    for start in &starts {
        pool.start(start, &around);
    }
    let now = pool.shown(eye);
    if !(now.is_empty() && shown.0.is_empty()) {
        shown.0 = now;
    }
}
