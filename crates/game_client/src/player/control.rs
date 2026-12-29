//! Local player: actions (`crate::input`) + camera yaw sampled into the networked input at each tick, which
//! game_net hands to `game_sim` (prediction) and sends to the server; drawn interpolated
//! between ticks; block editing; the fly toggle (double tap of the jump, ADR 0026) and the fly
//! speed level (mouse wheel while flying, ADR 0026 amendment of 2026-12-09).
//!
//! The local player entity comes from the server (`net::players` attaches [`LocalPlayer`]).
//! System order follows Bevy's `physics_in_fixed_timestep` example: camera yaw before the
//! fixed main loop, interpolation and camera after it.

mod consuming;
mod editing;
mod flight;
mod hand;
mod hotbar;
mod mining;
mod mode;
mod picking;
mod striking;
mod throwing;
mod touching;

use bevy::prelude::*;
use game_net::{LocalInputMarker, MoveAction, MoveActionState, WriteMoveInput};
use game_protocol::MoveInput;
use game_sim::{Blocks, PrevSimPos, SimPos, Tick};
use lightyear::prelude::{PredictionSystems, is_in_rollback};

use crate::console::CommandReplied;
use crate::coords::sub_block_to_vec3;
use crate::input::{Actions, action};
use crate::player::PlayerControlSystems;
use crate::player::camera::{self, OrbitCamera, OrbitCameraSettings};
use crate::player::correction::EasedCorrection;
use crate::player::input_gate::{PlayerControls, player_controls_active, player_walks};

pub use consuming::Consuming;
use consuming::{consume_in_hand, consume_nothing};
#[cfg(test)]
pub use editing::placeable_blocks;
pub use editing::{LocalEditCooldown, SelectedBlock, predict_edit};
pub(crate) use editing::{edit_from_mouse, mine_nothing};
use editing::{select_block, shift_edit_cooldown};
pub use flight::{FlyControls, FlySpeed, FlyToggle, NoclipToggle};
use flight::{MayFly, may_fly, seed_fly_toggle, toggle_fly};
pub(crate) use flight::{follow_noclip_replies, scroll_fly_speed, wheel_sets_fly_speed};
pub use hand::LocalHand;
pub use hotbar::Hotbar;
#[cfg(test)]
pub use hotbar::HotbarSlot;
use hotbar::{fill_hotbar, tell_selected};
pub use mining::{Mining, UnderWay};
pub(crate) use mode::OwnMode;
pub(crate) use striking::PlayersHarmPlayers;
pub use striking::Striking;

/// The locally controlled player.
#[derive(Component)]
#[require(EasedCorrection)]
pub struct LocalPlayer;

/// A jump pressed in a frame, kept until a tick has read it. Without it, a tap shorter than
/// a tick (33 ms) could fall in a frame that runs no tick and be missed.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct JumpLatch {
    pending: bool,
}

impl JumpLatch {
    pub fn press(&mut self) {
        self.pending = true;
    }

    /// Called by each tick's input sampling: whether a press is waiting, which this tick
    /// consumes.
    pub fn take(&mut self) -> bool {
        std::mem::take(&mut self.pending)
    }
}

pub fn plugin(app: &mut App) {
    crate::input::ensure(app);
    // A session's input state; `SelectedBlock` indexes the session's registry (ADR 0028).
    crate::session::reset_on_leave::<JumpLatch>(app);
    crate::session::reset_on_leave::<FlyToggle>(app);
    crate::session::reset_on_leave::<NoclipToggle>(app);
    crate::session::reset_on_leave::<FlySpeed>(app);
    crate::session::reset_on_leave::<LocalEditCooldown>(app);
    crate::session::reset_on_leave::<SelectedBlock>(app);
    crate::session::reset_on_leave::<Hotbar>(app);
    crate::session::reset_on_leave::<Mining>(app);
    hand::plugin(app);
    consuming::plugin(app);
    striking::plugin(app);
    app.init_resource::<JumpLatch>()
        .init_resource::<FlyToggle>()
        .init_resource::<NoclipToggle>()
        // Also registered by the console and `world_sync`: whichever plugin a headless app has.
        .add_message::<CommandReplied>()
        .init_resource::<FlySpeed>()
        .init_resource::<FlyControls>()
        .init_resource::<LocalEditCooldown>()
        // Also registered by `net::inventory`, which a headless app may not have.
        .init_resource::<crate::cooldowns::Cooldowns>()
        .add_observer(shift_edit_cooldown)
        .init_resource::<OrbitCameraSettings>()
        .init_resource::<SelectedBlock>()
        .init_resource::<Hotbar>()
        .init_resource::<Mining>()
        .add_systems(
            RunFixedMainLoop,
            // With the controls off too: the inventory changes while its screen is open, and
            // what is in hand follows.
            fill_hotbar
                .run_if(resource_exists::<Blocks>)
                .before(PlayerControlSystems)
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
        )
        .add_systems(
            RunFixedMainLoop,
            (
                // Before `grab_cursor`, so the click that grabs the cursor edits nothing.
                (
                    mode::begin_again,
                    select_block,
                    picking::pick_block,
                    tell_selected,
                    edit_from_mouse.pipe(predict_edit),
                    consume_in_hand,
                    throwing::throw_in_hand,
                )
                    // A block picked in the frame of the click is the one placed.
                    .chain()
                    // Not before the handshake installs the registry.
                    .run_if(resource_exists::<Blocks>)
                    .before(camera::grab_cursor),
                toggle_fly,
                scroll_fly_speed,
            )
                // Off while the F4 free camera owns the keys and the mouse, the pause menu is
                // open, or a text field has focus (`input_gate`).
                .run_if(player_controls_active)
                .in_set(PlayerControlSystems)
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
        )
        .add_systems(
            RunFixedMainLoop,
            latch_jump
                .run_if(player_walks)
                .in_set(PlayerControlSystems)
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
        )
        .add_systems(
            RunFixedMainLoop,
            (mine_nothing, consume_nothing)
                .chain()
                .run_if(not(player_controls_active))
                .before(PlayerControlSystems)
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
        )
        // Each tick, after this frame's camera yaw (`mouse_look`, before the fixed loop). Not
        // during a rollback: lightyear replays the recorded input there, and sampling would
        // consume the jump latch for a tick that is not sent.
        .add_systems(
            FixedPreUpdate,
            (seed_fly_toggle, follow_noclip_replies, write_move_input)
                .chain()
                .in_set(WriteMoveInput)
                .run_if(not(is_in_rollback))
                // That runs only in a rollback, these never do.
                .ambiguous_with(PredictionSystems::SnapToConfirmed),
        )
        .add_systems(
            RunFixedMainLoop,
            interpolate_player
                .before(camera::follow_target)
                .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
}

fn latch_jump(actions: Actions<'_, '_>, mut latch: ResMut<'_, JumpLatch>) {
    if actions.just_pressed(action::JUMP) {
        latch.press();
    }
}

/// This tick's input into the local player's networked input state: game_net copies it into
/// `PlayerInput` for prediction, lightyear sends it to the server. A held jump is sent held
/// at every tick; a tap at the first tick after it.
///
/// While the player's controls are off (the F4 free camera owns the keys, the pause menu is
/// open, a text field has focus: `input_gate`), the input is still sent every tick (the server
/// and prediction keep ticking), with no button, so the player stands still. The fly toggle
/// and the fly speed level are modes, not keys: they are still sent, so a flying player keeps
/// hovering.
fn write_move_input(
    actions: Actions<'_, '_>,
    cameras: Query<'_, '_, &OrbitCamera>,
    controls: PlayerControls<'_, '_>,
    mut latch: ResMut<'_, JumpLatch>,
    mut fly: ResMut<'_, FlyToggle>,
    mut noclip: ResMut<'_, NoclipToggle>,
    fly_speed: Res<'_, FlySpeed>,
    mut players: Query<'_, '_, (&mut MoveActionState, MayFly), With<LocalInputMarker>>,
    tick: Option<Res<'_, Tick>>,
) {
    let (Ok(orbit), Ok((mut sent, (abilities, statuses)))) =
        (cameras.single(), players.single_mut())
    else {
        return;
    };
    let flying = fly.wanted(may_fly(abilities, statuses, tick.as_deref()));
    let noclipping = noclip.wanted(abilities.is_some_and(|abilities| abilities.noclip));
    let active = controls.walks();
    // Consumed either way: a tap from before F4 or the pause must not jump after it.
    let jump = latch.take() || actions.pressed(action::JUMP);
    let bit = |held: bool, button: u8| if held && active { button } else { 0 };
    let buttons = bit(actions.pressed(action::FORWARD), MoveInput::FORWARD)
        | bit(actions.pressed(action::BACK), MoveInput::BACK)
        | bit(actions.pressed(action::LEFT), MoveInput::LEFT)
        | bit(actions.pressed(action::RIGHT), MoveInput::RIGHT)
        | bit(jump, MoveInput::JUMP)
        | bit(actions.pressed(action::SPRINT), MoveInput::SPRINT)
        | bit(actions.pressed(action::SNEAK), MoveInput::SNEAK)
        | if flying { MoveInput::FLY } else { 0 };
    sent.0 = MoveAction(MoveInput {
        yaw: orbit.move_yaw(),
        buttons,
        fly_speed: fly_speed.level(),
        modes: if noclipping { MoveInput::NOCLIP } else { 0 },
        pitch: orbit.move_pitch(),
    });
}

/// Draws the player between its last two simulated positions, so motion is smooth at any
/// frame rate while the simulation runs at 30 Hz; and, after a correction, on its way there
/// from where it was drawn ([`EasedCorrection`]).
fn interpolate_player(
    time: Res<'_, Time<Fixed>>,
    frame: Res<'_, Time<Virtual>>,
    settings: Res<'_, OrbitCameraSettings>,
    mut players: Query<
        '_,
        '_,
        (&PrevSimPos, &SimPos, &mut EasedCorrection, &mut Transform),
        With<LocalPlayer>,
    >,
) {
    let t = time.overstep_fraction();
    let (dt, rate) = (frame.delta_secs(), settings.correction_smoothing_rate);
    for (prev, current, mut correction, mut transform) in &mut players {
        let eased = correction.leave(current.0, dt, rate);
        transform.translation =
            sub_block_to_vec3(prev.0).lerp(sub_block_to_vec3(current.0), t) + eased;
    }
}

#[cfg(test)]
mod tests;
