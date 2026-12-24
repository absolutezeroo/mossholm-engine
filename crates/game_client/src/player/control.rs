//! Local player: actions (`crate::input`) + camera yaw sampled into the networked input at each tick, which
//! game_net hands to `game_sim` (prediction) and sends to the server; drawn interpolated
//! between ticks; block editing; the fly toggle (double tap of the jump, ADR 0026) and the fly
//! speed level (mouse wheel while flying, ADR 0026 amendment of 2026-12-09).
//!
//! The local player entity comes from the server (`net::players` attaches [`LocalPlayer`]).
//! System order follows Bevy's `physics_in_fixed_timestep` example: camera yaw before the
//! fixed main loop, interpolation and camera after it.

use std::time::Duration;

use bevy::{
    input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine},
    prelude::*,
    window::{CursorGrabMode, CursorOptions, PrimaryWindow},
};
use game_net::{IntentChannel, LocalInputMarker, MoveAction, MoveActionState, WriteMoveInput};
use game_protocol::{ClientIntent, CommandOutcome, MoveInput};
use game_sim::{
    Blocks, Edit, EditCooldown, MoveAbilities, MoveState, PlaceTrace, PrevSimPos, SimPos, Tick,
    VoxelWorld, fly_speed_level, player_aabb, try_edit_by, try_edit_traced,
};
use game_voxel::{BlockFlags, BlockId, BlockRegistry};
use lightyear::prelude::client::Client;
use lightyear::prelude::{
    Connected, LocalTimelineShift, MessageSender, PredictionSystems, is_in_rollback,
};

use crate::console::CommandReplied;
use crate::coords::sub_block_to_vec3;
use crate::input::{Actions, action};
use crate::net::ChunkRevisions;
use crate::net::edit_trace::{EditTrace, ServerAnswer, TracedEdit};
use crate::net::edits::PredictedEdits;
use crate::player::PlayerControlSystems;
use crate::player::aim::TargetedBlock;
use crate::player::camera::{self, OrbitCamera, OrbitCameraSettings};
use crate::player::correction::EasedCorrection;
use crate::player::input_gate::{PlayerControls, player_controls_active};
use crate::terrain::moving::passages::CellWritten;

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

/// The local "wants to fly" toggle (ADR 0026), sent as `MoveInput::FLY` at every tick while
/// on. Only a wish: the simulation flies only with the server-granted [`MoveAbilities`], so the
/// toggle works only while the local player has it, and is cleared when it does not.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct FlyToggle {
    wanted: bool,
    /// Real time of the last Space press not yet part of a double tap.
    last_tap: Option<Duration>,
}

impl FlyToggle {
    /// A Space press at real time `now`: a second press within `window` of the first is a
    /// double tap, which toggles flight if `allowed`. Returns whether it toggled. A third press
    /// starts a new double tap (it never toggles back at once).
    pub fn tap(&mut self, now: Duration, window: Duration, allowed: bool) -> bool {
        match self.last_tap.take() {
            Some(first) if now.saturating_sub(first) <= window => {
                self.wanted = allowed && !self.wanted;
                allowed
            }
            _ => {
                self.last_tap = Some(now);
                false
            }
        }
    }

    /// The local player appeared already flying (step S4c-8: it was saved flying and the
    /// server restored it): the toggle starts on, so the client keeps sending the fly bit
    /// instead of dropping it, and the player does not fall.
    pub fn seed(&mut self, flying: bool) {
        self.wanted = flying;
        self.last_tap = None;
    }

    /// Whether `MoveInput::FLY` is sent, once the ability is known: without it the toggle
    /// turns off (a revoked ability does not come back on by itself).
    pub fn wanted(&mut self, allowed: bool) -> bool {
        self.wanted &= allowed;
        self.wanted
    }
}

/// The local "wants to noclip" toggle (ADR 0031, step D5-8b), sent as `MoveInput::NOCLIP` in
/// `MoveInput::modes` at every tick while on. Set by the server's answer to this client's
/// `/noclip` (`mossholm.noclip.on` or `mossholm.noclip.off`, [`follow_noclip_replies`]): no key yet (a
/// later decision, the keys near the movement ones are taken). Only a wish, like the fly
/// toggle: the simulation noclips only while flying and with the server-granted
/// `MoveAbilities::noclip`, and the toggle turns off when the ability is missing.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct NoclipToggle {
    wanted: bool,
}

impl NoclipToggle {
    /// The server said which way to turn (or the local player appeared noclipping).
    pub fn set(&mut self, on: bool) {
        self.wanted = on;
    }

    /// The wish as set, before the ability is checked (the debug channel's answer).
    #[cfg(feature = "debug_remote")]
    pub fn is_wanted(&self) -> bool {
        self.wanted
    }

    /// Whether `MoveInput::NOCLIP` is sent, once the ability is known: without it the toggle
    /// turns off (a revoked ability does not come back on by itself).
    pub fn wanted(&mut self, allowed: bool) -> bool {
        self.wanted &= allowed;
        self.wanted
    }
}

/// Fly controls. `Default` is the code default; the `fly` section of the client's `client.ron`
/// (`crate::settings`) overrides it.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct FlyControls {
    /// Longest gap between the two Space presses of a double tap (Minecraft: 7 ticks at
    /// 20 Hz, 350 ms).
    pub double_tap_window: Duration,
}

impl Default for FlyControls {
    fn default() -> Self {
        Self {
            double_tap_window: Duration::from_millis(300),
        }
    }
}

/// The fly speed level this client requests (`MoveInput::fly_speed`, ADR 0026 amendment):
/// the mouse wheel changes it while the local player flies ([`scroll_fly_speed`]). Only a
/// wish, sent at every tick: the simulation caps it at the server-granted
/// `MoveAbilities::max_fly_speed`, so the client never decides its speed. Starts at 0, the
/// base fly speed, so nothing changes until the wheel is used, and again in each session.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct FlySpeed {
    level: i8,
    /// Fraction of a wheel line not turned into a level yet (pixel scrolling, touchpads).
    pending_lines: f32,
}

impl FlySpeed {
    /// The requested level, within `game_sim::FLY_SPEED_MIN..=` the last grant it was
    /// scrolled against.
    pub fn level(&self) -> i8 {
        self.level
    }

    /// Scrolls by `lines` wheel lines (up is positive: faster), one level per whole line,
    /// within the table and the granted maximum `max` (`game_sim::fly_speed_level`), so
    /// scrolling past the grant is not stored to surprise later. Returns whether the level
    /// changed.
    pub fn scroll(&mut self, lines: f32, max: i8) -> bool {
        // NaN or infinity would make the cast below meaningless: drop it.
        if !lines.is_finite() {
            return false;
        }
        self.pending_lines += lines;
        let steps = self.pending_lines.trunc();
        self.pending_lines -= steps;
        // `as` saturates; a frame never scrolls 127 lines.
        let stepped = self.level.saturating_add(steps as i8);
        let level = fly_speed_level(stepped, max);
        let changed = level != self.level;
        self.level = level;
        changed
    }

    /// Sets the requested level directly (the debug channel's `game/fly`), within the table;
    /// the simulation still caps it at the server's grant, as for the wheel.
    #[cfg(feature = "debug_remote")]
    pub fn set_level(&mut self, level: i8) {
        self.level = level.clamp(game_sim::FLY_SPEED_MIN, game_sim::FLY_SPEED_MAX);
        self.pending_lines = 0.0;
    }

    /// Forgets a partial line, when the wheel goes back to the orbit camera zoom.
    fn reset_pending(&mut self) {
        self.pending_lines = 0.0;
    }
}

/// Whether the mouse wheel sets the fly speed rather than the orbit camera zoom: the local
/// player's last simulated tick flew (`MoveState::flying`, which `game_sim` sets only with the
/// server's ability). Read by [`scroll_fly_speed`] and by `camera::mouse_look`, so exactly one
/// of them uses each wheel line.
pub(crate) fn wheel_sets_fly_speed(players: &Query<'_, '_, &MoveState, With<LocalPlayer>>) -> bool {
    players.single().is_ok_and(MoveState::flying)
}

/// Slot of the block placed by right click, among the placeable blocks of the loaded content
/// in registry order; the slot actions pick the first nine, the previous and next ones step back and forth through all of them, wrapping (until there is an inventory).
#[derive(Resource, Default)]
pub struct SelectedBlock(pub usize);

#[derive(Resource, Default)]
pub struct LocalEditCooldown(EditCooldown);

pub fn plugin(app: &mut App) {
    crate::input::ensure(app);
    // A session's input state; `SelectedBlock` indexes the session's registry (ADR 0028).
    crate::session::reset_on_leave::<JumpLatch>(app);
    crate::session::reset_on_leave::<FlyToggle>(app);
    crate::session::reset_on_leave::<NoclipToggle>(app);
    crate::session::reset_on_leave::<FlySpeed>(app);
    crate::session::reset_on_leave::<LocalEditCooldown>(app);
    crate::session::reset_on_leave::<SelectedBlock>(app);
    app.init_resource::<JumpLatch>()
        .init_resource::<FlyToggle>()
        .init_resource::<NoclipToggle>()
        // Also registered by the console and `world_sync`: whichever plugin a headless app has.
        .add_message::<CommandReplied>()
        .init_resource::<FlySpeed>()
        .init_resource::<FlyControls>()
        .init_resource::<LocalEditCooldown>()
        .add_observer(shift_edit_cooldown)
        .init_resource::<OrbitCameraSettings>()
        .init_resource::<SelectedBlock>()
        .add_systems(
            RunFixedMainLoop,
            (
                // Before `grab_cursor`, so the click that grabs the cursor edits nothing.
                (select_block, edit_from_mouse.pipe(predict_edit))
                    // A block picked in the frame of the click is the one placed.
                    .chain()
                    // Not before the handshake installs the registry (step N8-5).
                    .run_if(resource_exists::<Blocks>)
                    .before(camera::grab_cursor),
                latch_jump,
                toggle_fly,
                scroll_fly_speed,
            )
                // Off while the F4 free camera owns the keys and the mouse, the pause menu is
                // open, or a text field has focus (`input_gate`).
                .run_if(player_controls_active)
                .in_set(PlayerControlSystems)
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

/// A double tap of Space toggles flight, while the local player may fly (ADR 0026). Under
/// `player_controls_active` like the jump: the free camera owns Space.
fn toggle_fly(
    actions: Actions<'_, '_>,
    time: Res<'_, Time<Real>>,
    controls: Res<'_, FlyControls>,
    players: Query<'_, '_, &MoveAbilities, With<LocalPlayer>>,
    mut fly: ResMut<'_, FlyToggle>,
) {
    if actions.just_pressed(action::JUMP) {
        let allowed = players.single().is_ok_and(|abilities| abilities.fly);
        if fly.tap(time.elapsed(), controls.double_tap_window, allowed) {
            info!(flying = fly.wanted, "fly mode toggled");
        }
    }
}

/// When the local player appears, the fly toggle takes its replicated flying mode (step
/// S4c-8): a player the server restored flying keeps flying, one that was not starts with the
/// toggle off (also after a reconnection that ended a flight).
fn seed_fly_toggle(
    players: Query<'_, '_, &MoveState, Added<LocalPlayer>>,
    mut fly: ResMut<'_, FlyToggle>,
    mut noclip: ResMut<'_, NoclipToggle>,
) {
    if let Ok(state) = players.single() {
        fly.seed(state.flying());
        noclip.set(state.noclipping());
    }
}

/// The server's answer to this client's `/noclip` turns the noclip toggle (ADR 0031, step
/// D5-8b): `mossholm.noclip.on` also turns flight on (noclip works only while flying),
/// `mossholm.noclip.off` leaves flight as it is. Only a `Done` answer counts (a refusal changes
/// nothing); replies only ever answer this client's own commands.
pub(crate) fn follow_noclip_replies(
    mut replies: MessageReader<'_, '_, CommandReplied>,
    mut fly: ResMut<'_, FlyToggle>,
    mut noclip: ResMut<'_, NoclipToggle>,
) {
    for reply in replies.read() {
        let CommandOutcome::Done(text) = &reply.outcome else {
            continue;
        };
        match text.key.as_str() {
            "mossholm.noclip.on" => {
                noclip.set(true);
                fly.seed(true);
                info!("noclip on");
            }
            "mossholm.noclip.off" => {
                noclip.set(false);
                info!("noclip off");
            }
            _ => {}
        }
    }
}

/// While the local player flies, the mouse wheel changes the requested fly speed level
/// instead of zooming the orbit camera (ADR 0026 amendment). Under `player_controls_active`:
/// the F4 free camera uses the wheel for its own speed.
pub(crate) fn scroll_fly_speed(
    scroll: Res<'_, AccumulatedMouseScroll>,
    pixels_per_line: Res<'_, MouseScrollPixelsPerLine>,
    players: Query<'_, '_, &MoveState, With<LocalPlayer>>,
    abilities: Query<'_, '_, &MoveAbilities, With<LocalPlayer>>,
    mut fly_speed: ResMut<'_, FlySpeed>,
) {
    if !wheel_sets_fly_speed(&players) {
        if fly_speed.pending_lines != 0.0 {
            fly_speed.reset_pending();
        }
        return;
    }
    let lines = scroll.to_lines(&pixels_per_line).delta.y;
    if lines == 0.0 {
        return;
    }
    let max = abilities
        .single()
        .map_or(0, |abilities| abilities.max_fly_speed);
    if fly_speed.scroll(lines, max) {
        info!(
            level = fly_speed.level(),
            max_level = max,
            "fly speed level changed"
        );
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
    mut players: Query<
        '_,
        '_,
        (&mut MoveActionState, Option<&MoveAbilities>),
        With<LocalInputMarker>,
    >,
) {
    let (Ok(orbit), Ok((mut sent, abilities))) = (cameras.single(), players.single_mut()) else {
        return;
    };
    let flying = fly.wanted(abilities.is_some_and(|abilities| abilities.fly));
    let noclipping = noclip.wanted(abilities.is_some_and(|abilities| abilities.noclip));
    let active = controls.active();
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

fn select_block(
    actions: Actions<'_, '_>,
    blocks: Res<'_, Blocks>,
    mut selected: ResMut<'_, SelectedBlock>,
) {
    let count = placeable_blocks(&blocks).count();
    let slot = if let Some(slot) = action::SLOTS
        .iter()
        .position(|slot| actions.just_pressed(slot))
    {
        slot
    } else if actions.just_pressed(action::NEXT_BLOCK) {
        step_slot(selected.0, count, true)
    } else if actions.just_pressed(action::PREVIOUS_BLOCK) {
        step_slot(selected.0, count, false)
    } else {
        return;
    };
    selected.0 = slot;
    if let Some(block) = placeable_blocks(&blocks).nth(slot) {
        info!("Selected block: {}", blocks.name(block).unwrap_or("?"));
    }
}

/// The slot after (`forward`) or before `current` among `count` placeable blocks, wrapping; a
/// slot past the end (a digit beyond the blocks there are) steps from the last one.
fn step_slot(current: usize, count: usize, forward: bool) -> usize {
    let Some(last) = count.checked_sub(1) else {
        return 0;
    };
    let current = current.min(last);
    match (forward, current == last, current == 0) {
        (true, true, _) => 0,
        (true, false, _) => current + 1,
        (false, _, true) => last,
        (false, _, false) => current - 1,
    }
}

/// Blocks the player may place, in registry order: the hotbar until there is an inventory.
pub fn placeable_blocks(registry: &BlockRegistry) -> impl Iterator<Item = BlockId> + '_ {
    registry
        .ids()
        .filter(|&id| registry.is(id, BlockFlags::PLACEABLE))
}

/// Left click breaks the targeted block, right click interacts with a block that has a
/// transition (a gate, ADR 0041) unless sneaking, else places the selected block (its default
/// state) by clicking the targeted face, with the camera's aim (`aim::place_edit`; where it
/// goes is the shared resolver's call, ADR 0035): the edit for [`predict_edit`]. Reach was
/// already checked by the aiming.
fn edit_from_mouse(
    actions: Actions<'_, '_>,
    windows: Query<'_, '_, &CursorOptions, With<PrimaryWindow>>,
    targeted: Res<'_, TargetedBlock>,
    selected: Res<'_, SelectedBlock>,
    blocks: Res<'_, Blocks>,
    cameras: Query<'_, '_, &OrbitCamera>,
    world: Res<'_, VoxelWorld>,
) -> Option<Edit> {
    let grabbed = windows
        .single()
        .is_ok_and(|cursor| cursor.grab_mode != CursorGrabMode::None);
    let hit = targeted.0.filter(|_| grabbed)?;
    if actions.just_pressed(action::BREAK) {
        crate::player::aim::break_edit(&world, &hit)
    } else if actions.just_pressed(action::USE) {
        // Sneaking (the movement's key): placing against an interactive block (unless its
        // `interact` answers a sneaking player), and a
        // `half_cell` block clicked on a side goes vertical (step M1).
        let sneak = actions.pressed(action::SNEAK);
        if let Some(interact) = crate::player::aim::interact_edit(&world, &blocks, &hit, sneak) {
            return Some(interact);
        }
        let orbit = cameras.single().ok()?;
        crate::player::aim::place_edit(
            &hit,
            placeable_blocks(&blocks).nth(selected.0)?,
            orbit.move_yaw(),
            orbit.pitch,
            sneak,
        )
    } else {
        None
    }
}

/// Predicts `edit`: applies it now if the shared rules (`game_sim::try_edit`, the function
/// the server runs) accept it, remeshes, sends it as an `EditRequest`, and lets the server's
/// ack settle it (`net::edits`). Without a connection, or with too many unanswered edits,
/// nothing is edited. The block inspector's [`EditTrace`] keeps each click (audit D12 O02-b):
/// the prediction with a placement's resolver steps (`game_sim::try_edit_traced`, the same
/// rules), or the client's own refusal, which is never sent.
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system: each parameter is a resource it uses"
)]
pub fn predict_edit(
    In(edit): In<Option<Edit>>,
    tick: Res<'_, Tick>,
    players: Query<'_, '_, (&SimPos, Has<LocalPlayer>)>,
    mut cooldown: ResMut<'_, LocalEditCooldown>,
    mut world: ResMut<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut predicted: ResMut<'_, PredictedEdits>,
    mut light: ResMut<'_, crate::terrain::light::LightWorker>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>, (With<Client>, With<Connected>)>,
    (trace, revisions): (
        Option<ResMut<'_, EditTrace>>,
        Option<Res<'_, ChunkRevisions>>,
    ),
) {
    let (Some(edit), Ok(mut sender)) = (edit, senders.single_mut()) else {
        return;
    };
    if predicted.is_full() {
        return;
    }
    let bodies: Vec<_> = players.iter().map(|(pos, _)| player_aabb(pos.0)).collect();
    // The local player's own box: an interact opens away from it (ADR 0041), as the server's.
    let actor = players
        .iter()
        .find(|(_, local)| *local)
        .map(|(pos, _)| player_aabb(pos.0));
    // Traced only while the inspector keeps edits: `try_edit_by` is the untraced resolver.
    let mut trace = trace.filter(|trace| trace.enabled());
    let mut steps = PlaceTrace::default();
    let result = if trace.is_some() {
        try_edit_traced(
            &mut world,
            &blocks,
            edit,
            &bodies,
            actor.as_ref(),
            &mut cooldown.0,
            *tick,
            &mut steps,
        )
    } else {
        try_edit_by(
            &mut world,
            &blocks,
            edit,
            &bodies,
            actor.as_ref(),
            &mut cooldown.0,
            *tick,
        )
    };
    let mut traced = |seq: Option<u32>, answer: ServerAnswer, held_revision: Option<u32>| {
        if let Some(trace) = trace.as_mut() {
            trace.record(TracedEdit {
                tick: tick.0,
                edit,
                seq,
                prediction: result.clone(),
                steps: std::mem::take(&mut steps.steps),
                held_revision,
                answer,
                confirmed: None,
            });
        }
    };
    let Ok(applied) = &result else {
        // A refusal by the client's own rules is not sent: the inspector says so.
        traced(None, ServerAnswer::NotSent, None);
        return;
    };
    // The light follows each cell written, on the light thread (ADR 0042), and what moves in
    // its look (ADR 0059).
    for change in applied.cells() {
        let (pos, old, new) = (change.pos, change.old, change.new);
        light.written(CellWritten { pos, old, new }, change.new_fluid);
    }
    let seq = predicted.predict(applied);
    // Applied after this tick, before the next one is simulated: so will the server (ADR 0070).
    sender.send::<IntentChannel>(ClientIntent::EditRequest {
        seq,
        tick: tick.0,
        edit,
    });
    let held = revisions
        .as_ref()
        .and_then(|revisions| revisions.get(applied.pos.chunk()))
        .map(|revision| revision.0);
    traced(Some(seq), ServerAnswer::Awaiting, held);
    // Within this frame, so the edit shows at once on every chunk it touches, then again
    // with its light once it lands (`terrain::light::apply_light_results`, ADR 0042).
    light.show_now(
        applied
            .cells()
            .flat_map(|change| change.pos.chunks_to_remesh()),
    );
}

/// The client's clock jumped: the ticks counted so far moved with it, as lightyear's own.
fn shift_edit_cooldown(
    shift: On<'_, '_, LocalTimelineShift>,
    mut cooldown: ResMut<'_, LocalEditCooldown>,
) {
    if let Some(last) = cooldown.0.last_edit() {
        cooldown.0 = EditCooldown::armed_at(Tick(last.0.wrapping_add_signed(shift.delta)));
    }
}

#[cfg(test)]
mod tests {
    /// Q and E step through every placeable block, wrapping both ways; nothing to select, slot
    /// 0; a digit past the blocks there are steps from the last one.
    #[test]
    fn the_block_bar_steps_through_every_block_and_wraps() {
        assert_eq!(super::step_slot(0, 13, true), 1);
        assert_eq!(super::step_slot(12, 13, true), 0);
        assert_eq!(super::step_slot(0, 13, false), 12);
        assert_eq!(super::step_slot(5, 13, false), 4);
        assert_eq!(super::step_slot(8, 4, false), 2, "from the last one, 3");
        assert_eq!(super::step_slot(8, 4, true), 0);
        assert_eq!(super::step_slot(3, 0, true), 0);
        assert_eq!(super::step_slot(0, 1, false), 0);
    }

    use bevy::camera_controller::free_camera::FreeCameraState;

    use super::*;

    /// The client's clock jumping back (it ran too far ahead) moves the last edit with it: a
    /// click a cooldown later is accepted, never sooner. Failed before: the last edit stayed at a
    /// tick to come, and every click passed here that the server then refused.
    #[test]
    fn the_edit_cooldown_follows_the_clocks_jump() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, crate::app_state::plugin, plugin))
            .insert_resource(LocalEditCooldown(EditCooldown::armed_at(Tick(25))));
        app.world_mut().trigger(LocalTimelineShift { delta: -20 });
        let cooldown = app.world().resource::<LocalEditCooldown>().0;
        assert_eq!(cooldown.last_edit(), Some(Tick(5)));
        assert!(!cooldown.is_ready(Tick(5 + game_sim::EDIT_COOLDOWN_TICKS - 1)));
        assert!(cooldown.is_ready(Tick(5 + game_sim::EDIT_COOLDOWN_TICKS)));
    }

    #[test]
    fn a_tap_is_read_by_exactly_one_tick() {
        let mut latch = JumpLatch::default();
        latch.press();
        // Frames without a tick read nothing: the press waits.
        assert!(latch.take(), "the next tick jumps");
        assert!(!latch.take(), "the tick after does not");
    }

    /// During a rollback lightyear replays recorded inputs: sampling there would consume a
    /// tap for a replayed tick that is never sent.
    #[test]
    fn rollback_ticks_neither_sample_nor_consume_the_jump() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<TargetedBlock>()
            .add_plugins(plugin);
        app.world_mut().spawn(OrbitCamera::default());
        let player = app
            .world_mut()
            .spawn((MoveActionState::default(), LocalInputMarker::default()))
            .id();
        let jump = |app: &App| {
            app.world()
                .get::<MoveActionState>(player)
                .unwrap()
                .0
                .0
                .buttons
                & MoveInput::JUMP
        };
        app.world_mut().resource_mut::<JumpLatch>().press();

        app.insert_resource(lightyear::prelude::Rollback::FromState);
        app.world_mut().run_schedule(FixedPreUpdate);
        assert_eq!(jump(&app), 0, "not sampled during a rollback");
        assert!(
            app.world_mut().resource_mut::<JumpLatch>().take(),
            "tap kept"
        );

        app.world_mut().resource_mut::<JumpLatch>().press();
        app.world_mut()
            .remove_resource::<lightyear::prelude::Rollback>();
        app.world_mut().run_schedule(FixedPreUpdate);
        assert_eq!(jump(&app), MoveInput::JUMP);
    }

    const WINDOW: Duration = Duration::from_millis(300);
    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn a_double_tap_toggles_flight_only_when_allowed() {
        let mut fly = FlyToggle::default();
        assert!(!fly.tap(ms(1000), WINDOW, true), "a single tap is a jump");
        assert!(
            fly.tap(ms(1250), WINDOW, true),
            "second tap within the window"
        );
        assert!(fly.wanted(true));
        // A third tap starts a new double tap; too slow a second one does not toggle.
        assert!(!fly.tap(ms(1400), WINDOW, true));
        assert!(!fly.tap(ms(1800), WINDOW, true));
        assert!(fly.wanted(true));
        assert!(fly.tap(ms(2000), WINDOW, true), "toggles back off");
        assert!(!fly.wanted(true));
        // Without the ability, a double tap does nothing.
        assert!(!fly.tap(ms(3000), WINDOW, false));
        assert!(!fly.tap(ms(3100), WINDOW, false));
        assert!(!fly.wanted(false));
    }

    #[test]
    fn a_revoked_ability_turns_the_toggle_off_for_good() {
        let mut fly = FlyToggle::default();
        fly.tap(ms(0), WINDOW, true);
        fly.tap(ms(100), WINDOW, true);
        assert!(fly.wanted(true));
        assert!(!fly.wanted(false), "revoked");
        assert!(!fly.wanted(true), "granted again: off until toggled");
    }

    /// The FLY bit follows the toggle and the replicated ability, and is sent even while the
    /// F4 free camera owns the keys; so is the requested fly speed level.
    #[test]
    fn the_fly_bit_is_sent_with_the_ability_even_with_the_free_camera() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<TargetedBlock>()
            .add_plugins(plugin);
        let camera = app.world_mut().spawn(OrbitCamera::default()).id();
        let player = app
            .world_mut()
            .spawn((
                MoveActionState::default(),
                LocalInputMarker::default(),
                MoveAbilities {
                    fly: true,
                    ..MoveAbilities::default()
                },
            ))
            .id();
        let mut fly = app.world_mut().resource_mut::<FlyToggle>();
        fly.tap(ms(0), WINDOW, true);
        fly.tap(ms(100), WINDOW, true);
        let sent = |app: &mut App| {
            app.world_mut().run_schedule(FixedPreUpdate);
            app.world().get::<MoveActionState>(player).unwrap().0.0
        };
        let buttons = |app: &mut App| sent(app).buttons;
        assert_eq!(buttons(&mut app), MoveInput::FLY);
        assert_eq!(sent(&mut app).fly_speed, 0, "the base level by default");
        app.world_mut()
            .resource_mut::<FlySpeed>()
            .scroll(3.0, game_sim::FLY_SPEED_MAX);
        assert_eq!(sent(&mut app).fly_speed, 3);
        // A private field: no struct literal.
        let mut free = FreeCameraState::default();
        free.enabled = true;
        app.world_mut().entity_mut(camera).insert(free);
        assert_eq!(
            sent(&mut app),
            MoveInput {
                yaw: 0,
                buttons: MoveInput::FLY,
                fly_speed: 3,
                modes: 0,
            },
            "free camera: still flying, at the same speed"
        );
        app.world_mut()
            .entity_mut(player)
            .insert(MoveAbilities::default());
        assert_eq!(buttons(&mut app), 0, "revoked: not sent");
    }

    /// Step S4c-8: a local player that appears flying (restored by the server) starts with the
    /// toggle on, so the fly bit is sent from the first tick and it does not fall; one that
    /// appears on the ground starts with it off, whatever an earlier session left.
    /// ADR 0031 (step D5-8b): the server's answer to `/noclip` turns the toggle; `on` also
    /// turns flight on; a refusal changes nothing; without the ability nothing is sent.
    #[test]
    fn the_answer_to_noclip_turns_the_noclip_toggle() {
        use game_protocol::{CommandFailure, ReplyText};

        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<TargetedBlock>()
            .add_plugins(plugin);
        app.world_mut().spawn(OrbitCamera::default());
        let player = app
            .world_mut()
            .spawn((
                MoveState::default(),
                LocalPlayer,
                MoveActionState::default(),
                LocalInputMarker::default(),
                MoveAbilities {
                    fly: true,
                    noclip: true,
                    ..MoveAbilities::default()
                },
            ))
            .id();
        let reply = |app: &mut App, outcome: CommandOutcome| {
            app.world_mut().write_message(CommandReplied {
                request_id: 1,
                outcome,
            });
            app.world_mut().run_schedule(FixedPreUpdate);
            app.world().get::<MoveActionState>(player).unwrap().0.0
        };
        let done = |key: &str| CommandOutcome::Done(ReplyText::new(key, &[]));
        let sent = reply(&mut app, done("mossholm.noclip.on"));
        assert_eq!(
            (sent.buttons, sent.modes),
            (MoveInput::FLY, MoveInput::NOCLIP)
        );
        let refused = CommandOutcome::Failed {
            failure: CommandFailure::Refused(ReplyText::new("mossholm.noclip.off", &[])),
            start: 0,
            end: 0,
        };
        let sent = reply(&mut app, refused);
        assert_eq!(sent.modes, MoveInput::NOCLIP, "a refusal changes nothing");
        let sent = reply(&mut app, done("mossholm.noclip.off"));
        assert_eq!(
            (sent.buttons, sent.modes),
            (MoveInput::FLY, 0),
            "flight kept"
        );
        // Without the ability the toggle turns off and stays off.
        let _ = reply(&mut app, done("mossholm.noclip.on"));
        app.world_mut()
            .get_mut::<MoveAbilities>(player)
            .unwrap()
            .noclip = false;
        app.world_mut().run_schedule(FixedPreUpdate);
        app.world_mut()
            .get_mut::<MoveAbilities>(player)
            .unwrap()
            .noclip = true;
        app.world_mut().run_schedule(FixedPreUpdate);
        let sent = app.world().get::<MoveActionState>(player).unwrap().0.0;
        assert_eq!(sent.modes, 0, "a revoked ability does not come back on");
    }

    #[test]
    fn the_fly_toggle_starts_from_the_appearing_players_flying_mode() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<TargetedBlock>()
            .add_plugins(plugin);
        app.world_mut().spawn(OrbitCamera::default());
        let flying = MoveState {
            prev_buttons: MoveInput::FLY,
            ..MoveState::default()
        };
        let player = app
            .world_mut()
            .spawn((
                flying,
                LocalPlayer,
                MoveActionState::default(),
                LocalInputMarker::default(),
                MoveAbilities {
                    fly: true,
                    ..MoveAbilities::default()
                },
            ))
            .id();
        app.world_mut().run_schedule(FixedPreUpdate);
        let sent = app.world().get::<MoveActionState>(player).unwrap().0.0;
        assert_eq!(sent.buttons, MoveInput::FLY, "flying from the first tick");

        // A later appearance on the ground (a reconnection): the toggle starts off.
        app.world_mut().despawn(player);
        let grounded = app
            .world_mut()
            .spawn((
                MoveState::default(),
                LocalPlayer,
                MoveActionState::default(),
                LocalInputMarker::default(),
                MoveAbilities {
                    fly: true,
                    ..MoveAbilities::default()
                },
            ))
            .id();
        app.world_mut().run_schedule(FixedPreUpdate);
        let sent = app.world().get::<MoveActionState>(grounded).unwrap().0.0;
        assert_eq!(sent.buttons, 0);
    }

    /// Failed before (audit A75): a game started at the fly speed of the one before.
    #[test]
    fn the_fly_speed_is_forgotten_with_the_session() {
        use crate::app_state::AppState;

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, crate::app_state::plugin, plugin));
        app.world_mut()
            .resource_mut::<FlySpeed>()
            .scroll(3.0, game_sim::FLY_SPEED_MAX);
        app.world_mut().run_schedule(OnExit(AppState::Session));
        assert_eq!(*app.world().resource::<FlySpeed>(), FlySpeed::default());
    }

    #[test]
    fn the_fly_speed_level_steps_per_whole_line_within_the_grant() {
        let mut speed = FlySpeed::default();
        assert_eq!(speed.level(), 0);
        assert!(!speed.scroll(0.4, 6), "less than a line");
        assert!(speed.scroll(0.6, 6), "a whole line");
        assert_eq!(speed.level(), 1);
        assert!(!speed.scroll(3.0, 1), "already at the grant");
        assert!(speed.scroll(-2.5, 1));
        assert_eq!(speed.level(), -1);
        // Junk deltas change nothing.
        for junk in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(!speed.scroll(junk, 6));
            assert_eq!(speed.level(), -1);
        }
        // The half line left over from -2.5 still counts.
        assert!(speed.scroll(-0.5, 6));
        assert_eq!(speed.level(), -2);
    }
}
