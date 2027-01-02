//! Another land is shown to the player, in the same session (ADR 0109): the server says so
//! (`WorldToClient::EnterRealm`), and everything of the land left is forgotten at once.
//!
//! What a session keeps is of one of two kinds. What is of the land (its chunks, its light, its creatures, its weather)
//! goes when the land is left **and** with the session: [`reset_with_land`], [`forget_with_land`], and [`OfLand`] on what
//! is drawn of it. What is of the player or of the server (what is carried, the screens, the looks) goes with the session
//! alone: `super::reset_on_leave`. A new resource says which of the two it is by the one that registers it.
//!
//! What the server tells comes on three channels that keep no order between them. That of the world says when the land
//! changes; the two others, the creatures' and the far land's, each bear a mark of the same epoch, and what comes on them
//! before it is of the land left ([`ShownRealm::awaits`]).

use bevy::ecs::component::Mutable;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;
use game_protocol::EnterRealm;
use game_sim::Skies;
use game_voxel::{ChunkPos, LandEdge};

/// Run once the land shown is left, before anything of the next one is applied.
#[derive(ScheduleLabel, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LeaveLand;

/// Run right after [`LeaveLand`], once [`ShownRealm`] says what the next land is.
#[derive(ScheduleLabel, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct EnterLand;

/// What is drawn of the land: despawned with it.
#[derive(Component, Clone, Copy, Default, Debug)]
pub struct OfLand;

/// A channel whose messages are told apart by a mark.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Marked {
    Creatures,
    Far,
}

/// The realm the player was put in since it joined; nothing while it is still in the one it joined in, which the client
/// is told nothing of.
#[derive(Resource, Default, Debug)]
pub struct ShownRealm {
    now: Option<Shown>,
    /// The epoch whose mark is awaited, of the creatures' channel and of the far one.
    creatures: Option<u32>,
    far: Option<u32>,
}

#[derive(Debug)]
struct Shown {
    told: EnterRealm,
    /// The sky of the world, by its place: that of the land may be another.
    home: Option<u16>,
}

impl ShownRealm {
    /// Whether what comes on that channel is still of a land left: nothing is done of it.
    #[must_use]
    pub fn awaits(&self, channel: Marked) -> bool {
        match channel {
            Marked::Creatures => self.creatures.is_some(),
            Marked::Far => self.far.is_some(),
        }
    }

    /// The mark of `epoch` came on that channel. One that is not the last told is of a land left since.
    pub fn marked(&mut self, channel: Marked, epoch: u32) {
        let awaited = match channel {
            Marked::Creatures => &mut self.creatures,
            Marked::Far => &mut self.far,
        };
        if *awaited == Some(epoch) {
            *awaited = None;
        }
    }

    /// The name of the realm, as its pack's files have it; `None` in the main one.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        Some(self.now.as_ref()?.told.realm.as_ref()?.as_str())
    }

    /// The chunk its player was put in.
    #[must_use]
    pub fn arrival(&self) -> Option<ChunkPos> {
        Some(self.now.as_ref()?.told.arrival)
    }

    /// Where its land ends.
    #[must_use]
    pub fn edge(&self) -> LandEdge {
        let chunks = self.now.as_ref().and_then(|shown| shown.told.edge);
        chunks.and_then(LandEdge::at).unwrap_or_default()
    }

    /// Whether its hour is its own, in a day where it stands still.
    #[must_use]
    pub fn has_own_day(&self) -> bool {
        self.now.as_ref().is_some_and(|shown| shown.told.own_day)
    }

    /// The place of the sky of the world among `skies`, whichever is over the land shown.
    #[must_use]
    pub fn home_sky(&self, skies: &Skies) -> Option<u16> {
        match &self.now {
            Some(shown) => shown.home,
            None => skies.world_index(),
        }
    }
}

/// Resets the resource `R` to its default when the land it is of is left, and when the session ends.
pub fn reset_with_land<R: Resource<Mutability = Mutable> + Default>(app: &mut App) {
    super::reset_on_leave::<R>(app);
    app.add_systems(LeaveLand, super::reset::<R>);
}

/// Has `forget` take out of the resource `R` what is of the land that is left. With the session it is reset whole.
pub fn forget_with_land<R: Resource<Mutability = Mutable> + Default>(
    app: &mut App,
    forget: fn(&mut R),
) {
    super::reset_on_leave::<R>(app);
    app.add_systems(LeaveLand, move |resource: Option<ResMut<'_, R>>| {
        if let Some(mut resource) = resource {
            forget(&mut resource);
        }
    });
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ShownRealm>()
        .init_schedule(LeaveLand)
        .init_schedule(EnterLand)
        .add_systems(
            LeaveLand,
            |drawn: Query<'_, '_, Entity, With<OfLand>>, mut commands: Commands<'_, '_>| {
                for entity in &drawn {
                    commands.entity(entity).despawn();
                }
            },
        );
    super::reset_on_leave::<ShownRealm>(app);
}

/// The land shown is left for the one `told` is of: a command, in its place among those of the world's messages.
pub(crate) fn enter(world: &mut World, told: EnterRealm) {
    // A schedule that is not there has nothing to do.
    let _ = world.try_run_schedule(LeaveLand);
    let home = match (world.get_resource::<ShownRealm>(), world.get_resource()) {
        (Some(shown), Some(skies)) => shown.home_sky(skies),
        _ => None,
    };
    // Written even when it is the same one: what is made from the names of its biomes starts again with the land.
    if let Some(mut skies) = world.get_resource_mut::<Skies>() {
        // One that is not listed is none: the world's.
        let over = told.sky.filter(|&sky| skies.at(sky).is_some());
        skies.0.show(over.or(home));
    }
    debug!(epoch = told.epoch, realm = ?told.realm, "another land");
    let awaited = Some(told.epoch);
    world.insert_resource(ShownRealm {
        now: Some(Shown { told, home }),
        creatures: awaited,
        far: awaited,
    });
    let _ = world.try_run_schedule(EnterLand);
}

#[cfg(test)]
pub(crate) mod tests;
