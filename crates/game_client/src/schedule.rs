//! The stages of a client frame in `Update`, in order: every `Update` system of the client goes in
//! one [`ClientSet`], so the order between stages is written once, here: a system is ordered
//! against what runs in another stage by its stage alone, never by naming that stage's systems.
//!
//! Inside a stage, systems that touch the same data are still ordered (`chain`, `before`,
//! `after`), or `ambiguous_with` with the reason, by the module that adds them; the tests of this
//! module fail on any pair left to the executor, in every schedule of the whole client (assembled
//! without a window nor a GPU). They cannot see a conflict on `Assets<T>` (Bevy allows those) nor
//! one through `Commands`: order these by hand, and what writes an asset in `PostUpdate` runs
//! `.before(AssetEventSystems)`, or it is uploaded a frame late. A test app that adds a single plugin adds [`plugin`] too, or its
//! stages run in no order. The other schedules (`PreUpdate`'s keys, `RunFixedMainLoop`'s camera
//! and edits, `PostUpdate`'s followers) keep their own explicit orders.

use bevy::prelude::*;

/// A stage of the client frame in `Update`, run in declaration order (after the fixed loop's
/// predicted ticks and the camera, before `PostUpdate`'s transforms, layout and sends).
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ClientSet {
    /// The session's life: connect, retry, leave, an invitation answered, the worlds heard on
    /// the local network, the operating system's stop request.
    Session,
    /// The debug keys that change a setting read below (view distance, debug drawings).
    Controls,
    /// The server's messages applied: the world, then the far view's tiles.
    Receive,
    /// What the client asks of the server: view distance, far view, look.
    Send,
    /// Light computed for what arrived, then the chunk and far view meshes: a chunk applied this
    /// frame is lit and queued this frame.
    Terrain,
    /// Characters, falling structures, the aimed block's outline, materials and the camera's far
    /// plane: what is drawn in the world.
    Scene,
    /// Menus, console and crosshair.
    Ui,
    /// What moves in the interface: buttons that pass from a state to another, a menu that opens.
    Motion,
    /// Measures, graphs, the F3 overlay and the debug drawings, last: they show this frame.
    Debug,
}

impl ClientSet {
    /// Every stage, in order (the tests check every `Update` system of the client is in one of
    /// these: a stage missing here fails them).
    #[cfg(test)]
    const ALL: [Self; 9] = [
        Self::Session,
        Self::Controls,
        Self::Receive,
        Self::Send,
        Self::Terrain,
        Self::Scene,
        Self::Ui,
        Self::Motion,
        Self::Debug,
    ];
}

/// Chains the stages.
pub fn plugin(app: &mut App) {
    app.configure_sets(
        Update,
        (
            ClientSet::Session,
            ClientSet::Controls,
            ClientSet::Receive,
            ClientSet::Send,
            ClientSet::Terrain,
            ClientSet::Scene,
            ClientSet::Ui,
            ClientSet::Motion,
            ClientSet::Debug,
        )
            .chain(),
    );
}

#[cfg(test)]
mod tests;
