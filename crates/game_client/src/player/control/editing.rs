//! The block in hand, and the edits the mouse makes, predicted at once.

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use game_net::IntentChannel;
use game_protocol::ClientIntent;
use game_sim::{
    Blocks, Bodies, BodyState, Edit, EditCooldown, PlaceTrace, SimPos, Tick, VoxelWorld,
    try_edit_by, try_edit_traced,
};
use game_voxel::{BlockFlags, BlockId, BlockRegistry};
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, LocalTimelineShift, MessageSender};

use super::LocalPlayer;
use crate::input::{Actions, action};
use crate::net::ChunkRevisions;
use crate::net::edit_trace::{EditTrace, ServerAnswer, TracedEdit};
use crate::net::edits::PredictedEdits;
use crate::player::aim::TargetedBlock;
use crate::player::camera::OrbitCamera;
use crate::terrain::moving::passages::CellWritten;

/// Slot of the block placed by right click, among the placeable blocks of the loaded content
/// in registry order; the slot actions pick the first nine, the previous and next ones step back and forth through all of them, wrapping (until there is an inventory).
#[derive(Resource, Default)]
pub struct SelectedBlock(pub usize);

#[derive(Resource, Default)]
pub struct LocalEditCooldown(pub(super) EditCooldown);

pub(super) fn select_block(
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
pub(super) fn step_slot(current: usize, count: usize, forward: bool) -> usize {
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
pub(super) fn edit_from_mouse(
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
    players: Query<'_, '_, (&SimPos, Option<&BodyState>, Has<LocalPlayer>)>,
    all_bodies: Res<'_, Bodies>,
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
    let box_of = |pos: &SimPos, body| all_bodies.of(body).aabb(pos.0);
    let bodies: Vec<_> = players
        .iter()
        .map(|(pos, body, _)| box_of(pos, body))
        .collect();
    // The local player's own box: an interact opens away from it (ADR 0041), as the server's.
    let actor = players
        .iter()
        .find(|(_, _, local)| *local)
        .map(|(pos, body, _)| box_of(pos, body));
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
pub(super) fn shift_edit_cooldown(
    shift: On<'_, '_, LocalTimelineShift>,
    mut cooldown: ResMut<'_, LocalEditCooldown>,
) {
    if let Some(last) = cooldown.0.last_edit() {
        cooldown.0 = EditCooldown::armed_at(Tick(last.0.wrapping_add_signed(shift.delta)));
    }
}
