//! What marks the player of this client and what is its own, for whoever looks for it: the network
//! puts the marks, `player` controls and draws it.

use bevy::prelude::*;
use game_voxel::{ItemTypeId, SubBlockPos};

/// The locally controlled player.
#[derive(Component)]
#[require(EasedCorrection)]
pub struct LocalPlayer;

/// The entity the camera orbits around; its `Transform` translation is at its feet.
#[derive(Component)]
pub struct CameraTarget;

/// The camera the player looks through: the one that follows it, or the F4 free camera, which is the
/// same entity.
#[derive(Component, Clone, Copy, Default, Debug)]
pub struct PlayerCamera;

/// The hand of this client's player.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct LocalHand {
    /// `None`: nothing, or a block that no item places.
    pub item: Option<ItemTypeId>,
    /// Whether the stack it is of is improved (ADR 0107).
    pub improved: bool,
    /// The blocks it placed or used so far, wrapping: a change is one more.
    pub used: u32,
}

/// How far from its simulated position the local player is still drawn.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct EasedCorrection {
    /// In blocks, from the simulated position to the drawn one.
    pub(crate) offset: Vec3,
    /// Its position when this frame's ticks were done: nothing but a correction changes it
    /// before the next frame's.
    pub(crate) left_at: Option<SubBlockPos>,
}
