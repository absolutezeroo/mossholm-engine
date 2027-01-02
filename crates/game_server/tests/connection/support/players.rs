//! The player of the connected client: its inputs, its edits, its state on the server, its session.

use bevy::prelude::*;
use game_net::{IntentChannel, LocalInputMarker, MoveAction, MoveActionState, WriteMoveInput};
use game_protocol::{ClientIntent, MoveInput, WorldToClient};
use game_server::{MainState as _, RealmBlocks};
use game_server::{SessionPlayer, Sessions};
use game_sim::{MoveAbilities, MoveState, PlayerInput, PrevSimPos, SimPos};
use lightyear::prelude::client::Disconnect;
use lightyear::prelude::{Controlled, MessageSender, Predicted};

use super::{Net, Received};
use game_persistence::RealmId;

impl Net {
    /// Server: the player entities (those with a simulated position).
    pub(crate) fn server_players(&mut self) -> Vec<(Entity, SimPos)> {
        self.server
            .world_mut()
            .query::<(Entity, &SimPos)>()
            .iter(self.server.world())
            .map(|(e, p)| (e, *p))
            .collect()
    }

    /// Client: waits for its own predicted player and gives it the simulation components the
    /// client crate adds.
    #[track_caller]
    pub(crate) fn own_player(&mut self) -> Entity {
        let find = |net: &mut Self| {
            net.client
                .world_mut()
                .query_filtered::<Entity, (With<Controlled>, With<Predicted>, With<LocalInputMarker>)>()
                .iter(net.client.world())
                .next()
        };
        self.step_until(|net| find(net).is_some());
        let entity = find(self).unwrap();
        self.client
            .world_mut()
            .entity_mut(entity)
            .insert((PlayerInput::default(), PrevSimPos::default()));
        entity
    }
}

/// Client: sends `buttons` (yaw 0, base fly speed level) at every tick from now on.
pub(crate) fn hold_buttons(net: &mut Net, buttons: u8) {
    hold_input(net, buttons, 0);
}

/// Client: sends `buttons` (yaw 0) requesting the fly speed level `fly_speed` at every tick
/// from now on.
pub(crate) fn hold_input(net: &mut Net, buttons: u8, fly_speed: i8) {
    hold_move(
        net,
        MoveInput {
            yaw: 0,
            buttons,
            fly_speed,
            modes: 0,
            pitch: 0,
        },
    );
}

/// Client: sends `input` at every tick from now on.
pub(crate) fn hold_move(net: &mut Net, input: MoveInput) {
    net.client.add_systems(
        FixedPreUpdate,
        (move |mut inputs: Query<'_, '_, &mut MoveActionState, With<LocalInputMarker>>| {
            for mut action in &mut inputs {
                action.0 = MoveAction(input);
            }
        })
        .in_set(WriteMoveInput),
    );
}

/// Server: the single player's position, movement state and abilities.
pub(crate) fn server_player(net: &mut Net) -> (SimPos, MoveState, MoveAbilities) {
    let world = net.server.world_mut();
    let players: Vec<_> = world
        .query::<(&SimPos, &MoveState, &MoveAbilities)>()
        .iter(world)
        .map(|(pos, state, abilities)| (*pos, *state, *abilities))
        .collect();
    // A helper, not a `#[test]`: `assert!` rather than `panic!` (clippy::panic).
    assert_eq!(players.len(), 1, "one player expected: {players:?}");
    players[0]
}

/// Client: sends `EditRequest { seq, Break { block } }`, at the client's tick.
pub(crate) fn send_break(net: &mut Net, seq: u32, block: game_voxel::BlockPos) {
    let tick = net.client.world().resource::<game_sim::Tick>().0;
    send_break_at(net, seq, block, tick);
}

/// [`send_break`], made at `tick` as the client says.
pub(crate) fn send_break_at(net: &mut Net, seq: u32, block: game_voxel::BlockPos, tick: u32) {
    net.client
        .world_mut()
        .get_mut::<MessageSender<ClientIntent>>(net.client_entity)
        .unwrap()
        .send::<IntentChannel>(ClientIntent::EditRequest {
            seq,
            tick,
            edit: game_protocol::Edit::Break { block },
        });
}

/// Server: the block at `pos`, if its chunk is loaded.
pub(crate) fn server_block(net: &Net, pos: game_voxel::BlockPos) -> Option<game_voxel::BlockId> {
    net.server
        .world()
        .main_state::<RealmBlocks>()
        .unwrap()
        .block(pos)
}

/// Breaks `block` from the client and waits until the server applied it and the world
/// database confirmed everything of its chunk (its journal row and any checkpoint:
/// `ChunkSaves::is_unconfirmed`).
#[track_caller]
pub(crate) fn break_and_save(net: &mut Net, seq: u32, block: game_voxel::BlockPos) {
    use game_protocol::EditResult;
    use game_server::ChunkSaves;
    use game_voxel::BlockId;

    assert!(
        server_block(net, block).is_some_and(|b| b != BlockId::AIR),
        "{block:?} must be a loaded, solid block"
    );
    // The player's edit cooldown (a game rule: `game_sim::EDIT_COOLDOWN_TICKS` between two
    // accepted edits) has passed since any earlier edit of this test. Without it, a test that
    // edits twice in a row raced the rule: when the writer answered fast, fewer ticks passed
    // and the second edit was refused (the flaky timeout of 2026-12-11).
    net.steps(game_sim::EDIT_COOLDOWN_TICKS as usize);
    send_break(net, seq, block);
    // The server's answer first: a refusal fails at once, with its block, never a silent wait.
    let ack = |net: &Net| {
        net.client
            .world()
            .resource::<Received>()
            .messages
            .iter()
            .find_map(|m| match m {
                WorldToClient::EditAck { seq: s, result } if *s == seq => Some(*result),
                _ => None,
            })
    };
    net.step_until(|net| ack(net).is_some());
    assert_eq!(
        ack(net),
        Some(EditResult::Accepted),
        "edit {seq} of {block:?}"
    );
    assert_eq!(server_block(net, block), Some(BlockId::AIR));
    let chunk = block.chunk();
    net.step_until_or(
        |net| {
            !net.server
                .world()
                .resource::<ChunkSaves>()
                .of(RealmId::MAIN)
                .is_unconfirmed(chunk)
        },
        |net| {
            let saves = net.server.world().resource::<ChunkSaves>();
            format!(
                "saves halted {}, accepting edits {}",
                saves.halted(),
                saves.accepts_edits()
            )
        },
    );
    net.steps(2);
    assert!(net.server.world().resource::<ChunkSaves>().accepts_edits());
}

/// The server's `SessionPlayer` (id and session) and feet, `None` before the
/// player is spawned.
pub(crate) fn session_player(net: &mut Net) -> Option<(SessionPlayer, SimPos)> {
    let world = net.server.world_mut();
    let players: Vec<_> = world
        .query::<(&SessionPlayer, &SimPos)>()
        .iter(world)
        .map(|(session, pos)| (*session, *pos))
        .collect();
    assert!(players.len() <= 1, "one player at most: {players:?}");
    players.first().copied()
}

/// The server's join bookkeeping.
pub(crate) fn sessions(net: &Net) -> &Sessions {
    net.server.world().resource::<Sessions>()
}

/// The client disconnects; steps until the server despawned its player (its leave save is
/// recorded then).
pub(crate) fn leave(net: &mut Net) {
    let entity = net.client_entity;
    net.client.world_mut().trigger(Disconnect { entity });
    net.step_until(|net| session_player(net).is_none());
}
