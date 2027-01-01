//! What is in hand, and the edits the mouse makes, predicted at once: a block that takes time
//! is mined by holding the button (`mining`).

use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use game_net::IntentChannel;
use game_protocol::ClientIntent;
use game_sim::{
    Actor, Blocks, Bodies, BodyState, Edit, EditCooldown, Items, PlaceTrace, Recipes, SimPos, Tick,
    VoxelWorld, breaks_at_once, goes_on, mining_outcome, pace_tick, part_at, try_edit_by,
    try_edit_traced, worked_by,
};
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, ItemTypeId, raycast::RayHit};
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, LocalTimelineShift, MessageSender};

use super::consuming::Consuming;
use super::hotbar::HotbarSlot;
use super::mining::{Mining, Step, Target};
use super::mode::OwnMode;
use super::striking::{Before, Button, Fighting, Striking};
use super::touching::Touching;
use crate::cooldowns::Cooldowns;
use crate::creatures::Creatures;
use crate::input::{Actions, action};
use crate::local_player::{LocalHand, LocalPlayer};
use crate::net::ChunkRevisions;
use crate::net::edit_trace::{EditTrace, ServerAnswer, TracedEdit};
use crate::net::edits::PredictedEdits;
use crate::player::aim::{TargetedBlock, TargetedPlace, TargetedSource};
use crate::player::camera::OrbitCamera;
use crate::player::control::Hotbar;
use crate::terrain::moving::passages::CellWritten;

/// The place picked in the block bar ([`Hotbar`]). The slot actions pick the first nine, the
/// previous and next ones step back and forth through all of them, wrapping.
#[derive(Resource, Default)]
pub struct SelectedBlock(pub usize);

#[derive(Resource, Default)]
pub struct LocalEditCooldown(pub(super) EditCooldown);

pub(super) fn select_block(
    actions: Actions<'_, '_>,
    blocks: Res<'_, Blocks>,
    items: Option<Res<'_, Items>>,
    hotbar: Res<'_, Hotbar>,
    mut selected: ResMut<'_, SelectedBlock>,
) {
    let count = hotbar.slots.len();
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
    let picked = hotbar.get(slot);
    if let Some(block) = picked.block {
        info!("Selected block: {}", blocks.name(block).unwrap_or("?"));
    } else if let Some(item) = picked
        .item
        .zip(items)
        .and_then(|(id, items)| items.get(id).map(|item| item.name.clone()))
    {
        info!("Selected item: {item}");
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

/// Every block a player may place, in registry order.
#[cfg(test)]
pub fn placeable_blocks(registry: &BlockRegistry) -> impl Iterator<Item = BlockId> + '_ {
    registry
        .ids()
        .filter(|&id| registry.is(id, game_voxel::BlockFlags::PLACEABLE))
}

/// The connection the intents go through, if there is one.
pub(super) type Senders<'w, 's> =
    Query<'w, 's, &'static mut MessageSender<ClientIntent>, (With<Client>, With<Connected>)>;

/// Mines no more, and tells the server if it did.
pub(super) fn stop_mining(mining: &mut Mining, tick: Tick, senders: &mut Senders<'_, '_>) {
    if mining.stop()
        && let Ok(mut sender) = senders.single_mut()
    {
        sender.send::<IntentChannel>(ClientIntent::StopMining { tick: tick.0 });
    }
}

/// While the player's controls are off (a menu, the free camera), nothing holds the button.
pub(crate) fn mine_nothing(
    tick: Option<Res<'_, Tick>>,
    mut mining: ResMut<'_, Mining>,
    striking: Option<ResMut<'_, Striking>>,
    mut senders: Senders<'_, '_>,
) {
    mining.let_go();
    if let Some(mut striking) = striking {
        striking.let_go();
    }
    if let Some(tick) = tick {
        stop_mining(&mut mining, *tick, &mut senders);
    }
}

/// Holding the break button, pressed in play ([`Mining::button`]), breaks the targeted block, at once or after its mining time with
/// what is in hand (`mining`), and one after the other in a mode that breaks at once (ADR 0099); right click interacts with a block that has a transition (a gate,
/// ADR 0041), or works it with what is in hand (`worked`), unless sneaking, else places the
/// selected block (its default state) by clicking the targeted face, with the camera's aim
/// (`aim::place_edit`; where it goes is the shared resolver's call, ADR 0035): the edit for
/// [`predict_edit`]. Reach was already checked by the aiming. A press with neither to do goes to what is in hand: consumed (`consuming`), or said to be
/// used (`use_in_hand`). Between the block's own press and the placement, a hand that takes the source of a fluid
/// under the crosshair takes it, and one that holds a fluid pours it (`aim::fluid_edit`). A creature nearer than the block that takes
/// what is in hand has the press before all of it (`touching`). The break button strikes who is nearer than the block
/// (`striking`), and then mines nothing until it is let go.
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system: each parameter is a resource it uses"
)]
pub(crate) fn edit_from_mouse(
    actions: Actions<'_, '_>,
    windows: Query<'_, '_, &CursorOptions, With<PrimaryWindow>>,
    (targeted, source, place): (
        Res<'_, TargetedBlock>,
        Option<Res<'_, TargetedSource>>,
        Option<Res<'_, TargetedPlace>>,
    ),
    (selected, hotbar, recipes): (
        Res<'_, SelectedBlock>,
        Res<'_, Hotbar>,
        Option<Res<'_, Recipes>>,
    ),
    blocks: Res<'_, Blocks>,
    (items, mode): (Option<Res<'_, Items>>, OwnMode<'_, '_>),
    cameras: Query<'_, '_, &OrbitCamera>,
    world: Res<'_, VoxelWorld>,
    tick: Res<'_, Tick>,
    cooldown: Res<'_, LocalEditCooldown>,
    (mut mining, mut consuming, mut cooldowns): (
        ResMut<'_, Mining>,
        ResMut<'_, Consuming>,
        ResMut<'_, Cooldowns>,
    ),
    (mut touching, mut fighting): (Touching<'_>, Fighting<'_, '_>),
    mut senders: Senders<'_, '_>,
) -> Option<Edit> {
    let grabbed = windows
        .single()
        .is_ok_and(|cursor| cursor.grab_mode != CursorGrabMode::None);
    let hit = targeted.0.filter(|_| grabbed);
    let breaking = mining.button(
        actions.pressed(action::BREAK),
        actions.just_pressed(action::BREAK),
        grabbed,
    );
    let pressed = breaking && actions.just_pressed(action::BREAK);
    if pressed {
        // Told first: nobody strikes with a full mouth.
        super::consuming::stop(&mut consuming, *tick, &mut senders);
    }
    let strikes = fighting.press(
        Button {
            held: breaking,
            pressed,
        },
        &Before {
            world: &world,
            blocks: &blocks,
            camera: cameras.single().ok(),
            block: hit.map(|hit| hit.distance),
            hotbar: &hotbar,
            slot: selected.0,
            items: items.as_deref(),
            may: mode.rules().strikes,
            // As the server will count them, that begins the blow at the next tick at the soonest.
            hands: mode.hands(pace_tick(Tick(tick.0.wrapping_add(1)))),
        },
        *tick,
        &mut senders,
    );
    if !breaking || strikes || hit.is_none() {
        stop_mining(&mut mining, *tick, &mut senders);
    }
    let uses = actions.just_pressed(action::USE) && !actions.just_pressed(action::BREAK);
    if uses
        && grabbed
        && !breaking
        && touching.press(hotbar.get(selected.0).item, *tick, &mut senders)
    {
        return None;
    }
    // What waits for its cooldown works nothing, and pours nothing.
    let hand = hotbar.in_use(selected.0).filter(|hand| {
        let kind = items.as_deref().and_then(|items| items.get(hand.item));
        let waits = kind.and_then(|kind| kind.cooldown.as_ref());
        !cooldowns.waits(waits.filter(|_| !hotbar.free_items), *tick)
    });
    let hand = recipes.as_deref().map(|it| it.0.worked()).zip(hand);
    let source = source.and_then(|source| source.0);
    let with_fluid = |hit: Option<&RayHit>| {
        hand.and_then(|hand| crate::player::aim::fluid_edit(&blocks, hit, source, hand))
    };
    // Where the block in hand would go, further or nearer than what is aimed at when its item says how far.
    let place = place.and_then(|place| place.0).unwrap_or(hit);
    let puts = |block| {
        let (hit, held) = (place?, hotbar.get(selected.0));
        let asks = (held.item.zip(items.as_deref()))
            .and_then(|(item, items)| Some(&items.get(item)?.placing));
        if asks.is_some_and(|asks| !mode.rules().free_blocks && held.count < asks.consumes) {
            return None;
        }
        let (sneak, orbit) = (actions.pressed(action::SNEAK), cameras.single().ok()?);
        let edit =
            crate::player::aim::place_edit(&hit, block, orbit.move_yaw(), orbit.pitch, sneak)?;
        let on = asks.map_or(&[][..], |asks| asks.on.as_slice());
        goes_on(&world, &blocks, edit, &[], on).then_some(edit)
    };
    let Some(hit) = hit else {
        if uses && grabbed && !breaking {
            if let Some(edit) = with_fluid(None) {
                return Some(edit);
            }
            if let Some(block) = hotbar.get(selected.0).block
                && place.is_some()
            {
                return puts(block);
            }
            consuming.press();
            use_in_hand(
                (hotbar.get(selected.0), hotbar.free_items),
                items.as_deref(),
                None,
                *tick,
                &mut cooldowns,
                &mut senders,
            );
        }
        return None;
    };
    if uses {
        // Sneaking (the movement's key): placing against an interactive block (unless its
        // `interact` answers a sneaking player), and a
        // `half_cell` block clicked on a side goes vertical.
        let sneak = actions.pressed(action::SNEAK);
        let interact = crate::player::aim::interact_edit(&world, &blocks, &hit, sneak, hand);
        if let Some(interact) = interact {
            return Some(interact);
        }
        if let Some(edit) = with_fluid(Some(&hit)) {
            return Some(edit);
        }
        let Some(block) = hotbar.get(selected.0).block else {
            if !breaking {
                consuming.press();
                use_in_hand(
                    (hotbar.get(selected.0), hotbar.free_items),
                    items.as_deref(),
                    Some(hit.block),
                    *tick,
                    &mut cooldowns,
                    &mut senders,
                );
            }
            return None;
        };
        return puts(block);
    }
    if !breaking || strikes {
        return None;
    }
    let edit = crate::player::aim::break_edit(&world, &hit)?;
    let (cell, block) = broken(&world, &blocks, &hit, edit)?;
    let item = hotbar.tool(selected.0, items.as_deref());
    let tools = item
        .zip(items.as_deref())
        .and_then(|(item, items)| items.get(item))
        .map_or(&[][..], |item| item.tools.as_slice());
    let held = (hotbar.in_use(selected.0))
        .and_then(|hand| items.as_deref().and_then(|items| items.get(hand.item)));
    if breaks_at_once(mode.rules(), held) {
        // One after the other while the button is held, as fast as edits go.
        stop_mining(&mut mining, *tick, &mut senders);
        if !cooldown.0.is_ready(*tick) {
            return None;
        }
        mining.gone(item);
        return Some(edit);
    }
    let ticks = mining_outcome(blocks.mining(block), tools).ticks;
    if ticks == 0 {
        // A block that takes no time goes at the press, one for each.
        stop_mining(&mut mining, *tick, &mut senders);
        if !actions.just_pressed(action::BREAK) {
            return None;
        }
        mining.gone(item);
        return Some(edit);
    }
    let target = Target {
        block: hit.block,
        cell,
        part: block,
        item,
    };
    let pace = (ticks, mode.hands(*tick).speed());
    match mining.hold(target, pace, *tick, cooldown.0.is_ready(*tick)) {
        Step::Start => {
            // Before the break, on the same ordered channel: the server times from it.
            if let Ok(mut sender) = senders.single_mut() {
                sender.send::<IntentChannel>(ClientIntent::Mine {
                    tick: tick.0,
                    block: hit.block,
                    item,
                });
            }
            None
        }
        Step::Wait => None,
        Step::Break => Some(edit),
    }
}

/// The item a press of use tells the server is used: one in hand that places no block and that the button is not held
/// on (`consuming`): consumed, drawn or thrown.
fn used_item(held: HotbarSlot, items: Option<&Items>) -> Option<ItemTypeId> {
    let item = held.item.filter(|_| held.block.is_none())?;
    let kind = items.and_then(|items| items.get(item));
    let held_on =
        kind.is_some_and(|it| it.consumed.is_some() || it.drawn.is_some() || it.throws.is_some());
    (!held_on).then_some(item)
}

/// Tells the server, once a press, that what is in hand was used on the block `at`, or on none
/// (`ClientIntent::UseItem`): what comes of it is a mod's. Nothing while it waits for its cooldown, unless its
/// items are `free`.
fn use_in_hand(
    (held, free): (HotbarSlot, bool),
    items: Option<&Items>,
    at: Option<BlockPos>,
    tick: Tick,
    cooldowns: &mut Cooldowns,
    senders: &mut Senders<'_, '_>,
) {
    let Some(item) = used_item(held, items) else {
        return;
    };
    let cooldown = (items.and_then(|items| items.get(item))).and_then(|it| it.cooldown.as_ref());
    let cooldown = cooldown.filter(|_| !free);
    if cooldowns.waits(cooldown, tick) {
        return;
    }
    if let Ok(mut sender) = senders.single_mut() {
        sender.send::<IntentChannel>(ClientIntent::UseItem {
            tick: tick.0,
            item,
            at,
        });
        if let Some(cooldown) = cooldown {
            cooldowns.sent(cooldown, tick);
        }
    }
}

/// The cell `edit`, a break of `hit`, is aimed at, and the block of it that goes: the cell's, or
/// the part of a mixed cell the hit lands on.
pub(super) fn broken(
    world: &VoxelWorld,
    blocks: &BlockRegistry,
    hit: &RayHit,
    edit: Edit,
) -> Option<(Cell, BlockId)> {
    let cell = world.cell(hit.block)?;
    let block = match edit {
        Edit::BreakPart { face, hit, .. } => part_at(blocks, cell, face, hit)?,
        _ => cell.first,
    };
    Some((cell, block))
}

/// Predicts `edit`: applies it now if the shared rules (`game_sim::try_edit`, the function
/// the server runs) accept it, remeshes, sends it as an `EditRequest`, and lets the server's
/// ack settle it (`net::edits`). Without a connection, or with too many unanswered edits,
/// nothing is edited. The block inspector's [`EditTrace`] keeps each click:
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
    (all_bodies, creatures): (Res<'_, Bodies>, Option<Res<'_, Creatures>>),
    mut cooldown: ResMut<'_, LocalEditCooldown>,
    mut world: ResMut<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    mut predicted: ResMut<'_, PredictedEdits>,
    mut light: ResMut<'_, crate::terrain::light::LightWorker>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>, (With<Client>, With<Connected>)>,
    (trace, revisions, hand): (
        Option<ResMut<'_, EditTrace>>,
        Option<Res<'_, ChunkRevisions>>,
        Option<ResMut<'_, LocalHand>>,
    ),
    // What is in the hand, what that works, and the wait it starts.
    (selected, hotbar, recipes, items, cooldowns): (
        Option<Res<'_, SelectedBlock>>,
        Option<Res<'_, Hotbar>>,
        Option<Res<'_, Recipes>>,
        Option<Res<'_, Items>>,
        Option<ResMut<'_, Cooldowns>>,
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
        .chain(
            creatures
                .iter()
                .flat_map(|creatures| creatures.boxes(&all_bodies)),
        )
        .collect();
    // The local player's own box: an interact opens away from it (ADR 0041), as the server's.
    let body = players
        .iter()
        .find(|(_, _, local)| *local)
        .map(|(pos, body, _)| box_of(pos, body));
    let in_use = (selected.zip(hotbar)).and_then(|(selected, hotbar)| hotbar.in_use(selected.0));
    let in_use = recipes.as_deref().map(|it| it.0.worked()).zip(in_use);
    let actor = body.as_ref().map(|body| Actor { body, hand: in_use });
    // Before it is applied: the block is another after.
    let works = match edit {
        Edit::Interact { block, face, .. } => {
            in_use.filter(|&hand| worked_by(&world, &blocks, block, face, hand).is_some())
        }
        _ => None,
    };
    // Traced only while the inspector keeps edits: `try_edit_by` is the untraced resolver.
    let mut trace = trace.filter(|trace| trace.enabled());
    let mut steps = PlaceTrace::default();
    let result = if trace.is_some() {
        try_edit_traced(
            &mut world,
            &blocks,
            edit,
            &bodies,
            actor,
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
            actor,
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
    // Nothing is waited for where items are free: they are not counted.
    let used = works
        .filter(|(_, hand)| hand.count.is_some())
        .and_then(|(_, hand)| items.as_deref()?.get(hand.item)?.cooldown.as_ref());
    if let Some((cooldown, mut cooldowns)) = used.zip(cooldowns) {
        cooldowns.sent(cooldown, *tick);
    }
    // A break is seen as `Mining` counts it.
    if !matches!(edit, Edit::Break { .. } | Edit::BreakPart { .. })
        && let Some(mut hand) = hand
    {
        hand.used = hand.used.wrapping_add(1);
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
    mut mining: ResMut<'_, Mining>,
) {
    mining.shift(shift.delta);
    if let Some(last) = cooldown.0.last_edit() {
        cooldown.0 = EditCooldown::armed_at(Tick(last.0.wrapping_add_signed(shift.delta)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block in hand is placed, an empty hand uses nothing.
    #[test]
    fn only_an_item_that_places_nothing_is_said_to_be_used() {
        let item = Some(ItemTypeId(3));
        let block = Some(BlockId(1));
        let holding = |block| HotbarSlot {
            block,
            item,
            ..HotbarSlot::default()
        };
        assert_eq!(used_item(holding(None), None), item);
        assert_eq!(used_item(holding(block), None), None);
        assert_eq!(used_item(HotbarSlot::default(), None), None);
    }
}
