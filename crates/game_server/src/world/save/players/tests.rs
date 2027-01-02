//! Player rows in the tick's batch: they ride the chunk rows' request, each player stays
//! unconfirmed until the exact request carrying its latest row is confirmed, a full queue
//! keeps them unconfirmed until sent, a halt keeps them so for good and drops pending rows.

use std::num::NonZeroU16;

use game_persistence::{
    DbError, IdentityKey, ItemOp, ItemOwner, ItemSlot, NewPlayer, Outcome, PlayerJoin,
    PlayerSession, PlayerSnapshot, RealmId, Reply, Request, RequestId, SendError, Stack, TickBatch,
};
use game_protocol::{ItemId, PlayerId};
use game_sim::Tick;
use game_voxel::{ChunkPos, SubBlockPos};

use crate::world::ChunkMessages;
use crate::world::save::{ChunkSaves, SaveSchedule};

/// The scheduler adds nothing.
const DUE_ONLY: SaveSchedule = SaveSchedule {
    budget: 0,
    age_ticks: u32::MAX,
    max_journal_rows: usize::MAX,
    now: Tick(0),
    clock: None,
};

fn id(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

fn new_player(raw: u32) -> NewPlayer {
    NewPlayer {
        player: id(raw),
        identity: IdentityKey::dev_client(u64::from(raw)),
        snapshot: PlayerSnapshot {
            realm: RealmId::MAIN,
            pos: SubBlockPos::new(0, 0, 0),
            yaw: 0,
            flying: false,
            noclip: false,
        },
    }
}

fn join(raw: u32) -> PlayerJoin {
    PlayerJoin::new(id(raw), PlayerSession::FIRST).unwrap()
}

fn committed(request: u64) -> Reply {
    Reply {
        id: RequestId(request),
        result: Ok(Outcome::TickCommitted(Vec::new())),
    }
}

/// Sends the tick's batch as request `request` and returns it.
fn send(saves: &mut ChunkSaves, request: u64) -> Option<TickBatch> {
    let mut sent = None;
    saves.send_with(&ChunkMessages::default(), DUE_ONLY, |message| {
        let Request::CommitTick(batch) = message else {
            panic!("{message:?}");
        };
        sent = Some(batch);
        Ok(RequestId(request))
    });
    sent
}

#[test]
fn players_ride_the_tick_batch_and_clear_on_their_last_request_only() {
    let mut saves = ChunkSaves::default();
    assert!(saves.record_new_player(new_player(1)));
    assert!(saves.record_join(join(2)));
    assert!(
        saves.has_unsent(),
        "the final save waits for player rows too"
    );
    let batch = send(&mut saves, 5).unwrap();
    assert_eq!(batch.new_players, [new_player(1)]);
    assert_eq!(batch.joins, [join(2)]);
    assert!(!saves.has_unsent());

    // Player 2 again in a later request (past the tick-side guard, as a later save will be):
    // the first one's confirmation leaves it unconfirmed.
    saves.players.join(join(2));
    send(&mut saves, 6).unwrap();
    assert!(saves.is_player_unconfirmed(id(1)) && saves.is_player_unconfirmed(id(2)));
    assert!(saves.on_reply(&committed(5)));
    assert!(!saves.is_player_unconfirmed(id(1)));
    assert!(
        saves.is_player_unconfirmed(id(2)),
        "request 6 carries its latest row"
    );
    assert!(saves.on_reply(&committed(6)));
    assert!(!saves.is_player_unconfirmed(id(2)));
}

/// A full queue keeps the batch, its player rows with it: unconfirmed (not sent) until the
/// carried batch goes, then until its own confirmation.
#[test]
fn a_refused_batch_keeps_its_players_unconfirmed_until_sent_and_confirmed() {
    let mut saves = ChunkSaves::default();
    assert!(saves.record_new_player(new_player(3)));
    saves.send_with(&ChunkMessages::default(), DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    assert!(saves.is_player_unconfirmed(id(3)));
    assert!(saves.has_unsent());
    let carried = send(&mut saves, 9).unwrap();
    assert_eq!(carried.new_players, [new_player(3)]);
    assert!(saves.is_player_unconfirmed(id(3)));
    assert!(saves.on_reply(&committed(9)));
    assert!(!saves.is_player_unconfirmed(id(3)));
}

/// A failed commit leaves its players unconfirmed for good (never loaded back this run), and
/// rows recorded after the halt are never sent.
#[test]
fn a_halt_keeps_players_unconfirmed_and_sends_nothing_more() {
    let mut saves = ChunkSaves::default();
    assert!(saves.record_new_player(new_player(4)));
    send(&mut saves, 2).unwrap();
    assert!(saves.on_reply(&Reply {
        id: RequestId(2),
        result: Err(DbError::JournalHalted),
    }));
    assert!(saves.halted());
    assert!(saves.is_player_unconfirmed(id(4)));
    assert!(!saves.record_join(join(5)), "halted: refused");
    assert!(!saves.record_new_player(new_player(6)), "halted: refused");
    assert!(!saves.has_unsent());
    assert!(send(&mut saves, 3).is_none(), "nothing is sent once halted");
}

/// Without a world database nothing waits for a save: players are never unconfirmed.
#[test]
fn without_a_database_players_are_never_unconfirmed() {
    let mut saves = ChunkSaves::default();
    assert!(saves.record_new_player(new_player(6)));
    saves.discard();
    assert!(!saves.is_player_unconfirmed(id(6)));
    assert!(!saves.has_unsent());
}

/// Review of S4c-5a: a row of a player recorded while an older batch holding it is carried
/// is not in that batch: the carried batch's confirmation must not clear the player, whose
/// latest row is still pending (a join would read an older row, INV-28).
#[test]
fn a_row_recorded_while_its_batch_is_carried_keeps_the_player_unconfirmed() {
    let mut saves = ChunkSaves::default();
    assert!(saves.record_new_player(new_player(8)));
    saves.send_with(&ChunkMessages::default(), DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    // A later row of the same player, recorded behind the carried batch (as S4c-7's saves
    // will be; recorded on the rows directly, past the tick-side guards).
    saves.players.join(join(8));
    let carried = send(&mut saves, 7).unwrap();
    assert_eq!(carried.new_players, [new_player(8)]);
    assert!(saves.on_reply(&committed(7)));
    assert!(
        saves.is_player_unconfirmed(id(8)),
        "its latest row is not sent yet"
    );
    send(&mut saves, 8).unwrap();
    assert!(saves.on_reply(&committed(8)));
    assert!(!saves.is_player_unconfirmed(id(8)));
}

/// A new stack of one item, `item`, in the slot of that number of player `player`.
fn created(item: u16, player: u32) -> ItemOp {
    ItemOp::Create {
        stack: Stack {
            item: ItemId::new(item.into()).unwrap(),
            at: ItemSlot {
                owner: ItemOwner::Player(id(player)),
                slot: item,
            },
            quantity: NonZeroU16::MIN,
        },
        name: "ns:thing".to_owned(),
    }
}

/// An item operation leaves its holder unconfirmed until the request carrying
/// it is committed, one recorded behind a carried batch included: a join would otherwise read
/// stacks without it, and the next give would create into a taken slot.
#[test]
fn a_stack_changed_keeps_its_holder_unconfirmed_until_its_commit() {
    let mut saves = ChunkSaves::default();
    assert!(saves.record_item_op(created(1, 8)));
    assert!(saves.is_player_unconfirmed(id(8)));
    assert!(!saves.record_join(join(8)), "its stacks are not saved yet");
    saves.send_with(&ChunkMessages::default(), DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    assert!(saves.record_item_op(created(2, 8)));
    let carried = send(&mut saves, 7).unwrap();
    assert_eq!(carried.items, [created(1, 8)]);
    assert!(saves.on_reply(&committed(7)));
    assert!(
        saves.is_player_unconfirmed(id(8)),
        "the second operation is not sent yet"
    );
    let next = send(&mut saves, 8).unwrap();
    assert_eq!(next.items, [created(2, 8)]);
    assert!(saves.on_reply(&committed(8)));
    assert!(!saves.is_player_unconfirmed(id(8)));
}

/// What a player picks up straight into a stack that holds stacks: nothing in the operation names the player.
fn gathered(item: u64) -> ItemOp {
    let at = |owner| ItemSlot { owner, slot: 0 };
    ItemOp::Move {
        from: Stack {
            item: ItemId::new(item).unwrap(),
            at: at(ItemOwner::Lying(RealmId::MAIN, ChunkPos::new(0, 0, 0))),
            quantity: NonZeroU16::MIN,
        },
        to: at(ItemOwner::Item(ItemId::new(99).unwrap())),
    }
}

/// Its player waits all the same, one gathered behind a carried batch included.
#[test]
fn what_is_gathered_keeps_its_player_unconfirmed_until_its_commit() {
    let mut saves = ChunkSaves::default();
    assert!(saves.record_inside(gathered(1), id(8)));
    assert!(saves.is_player_unconfirmed(id(8)));
    saves.send_with(&ChunkMessages::default(), DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    assert!(saves.is_player_unconfirmed(id(8)), "the batch is carried");
    assert!(saves.record_inside(gathered(2), id(8)));
    assert!(saves.record_inside(gathered(3), id(9)));
    assert_eq!(send(&mut saves, 7).unwrap().items, [gathered(1)]);
    assert!(saves.on_reply(&committed(7)));
    assert!(saves.is_player_unconfirmed(id(8)), "the second is not sent");
    assert!(saves.is_player_unconfirmed(id(9)));
    assert_eq!(
        send(&mut saves, 8).unwrap().items,
        [gathered(2), gathered(3)]
    );
    assert!(saves.is_player_unconfirmed(id(8)), "sent, not confirmed");
    assert!(saves.on_reply(&committed(8)));
    assert!(!saves.is_player_unconfirmed(id(8)) && !saves.is_player_unconfirmed(id(9)));
}

/// The tick-side guards (review of S4c-5a): rows the writer would refuse, halting the saves
/// for everyone, are never recorded.
#[test]
fn rows_the_writer_would_refuse_are_never_recorded() {
    let mut saves = ChunkSaves::default();
    assert!(saves.record_new_player(new_player(1)));
    // The same id again, or another id for the same identity, in a batch not sent.
    assert!(!saves.record_new_player(new_player(1)));
    let same_identity = NewPlayer {
        player: id(2),
        ..new_player(1)
    };
    assert!(!saves.record_new_player(same_identity));
    // A join of a player not confirmed yet (its creation is pending).
    assert!(!saves.record_join(join(1)));
    send(&mut saves, 3).unwrap();
    assert!(!saves.record_join(join(1)), "sent, not confirmed");
    assert!(saves.on_reply(&committed(3)));
    assert!(saves.record_join(join(1)), "confirmed: it may join");
    assert!(!saves.record_join(join(1)), "one join at a time");
}

/// A request carrying chunk rows and player rows clears both on its confirmation, and a
/// reply that is not a commit halts both.
#[test]
fn a_request_with_chunks_and_players_is_confirmed_or_halted_as_one() {
    let pos = game_voxel::ChunkPos::new(0, 0, 0);
    let chunk = crate::realm::RealmChunk {
        realm: RealmId::MAIN,
        pos,
    };
    let mut saves = ChunkSaves::default();
    saves.confirmations.sent(RequestId(4), vec![chunk]);
    saves.players.confirmations.sent(RequestId(4), vec![id(1)]);
    assert!(saves.on_reply(&committed(4)));
    assert!(!saves.of(RealmId::MAIN).is_unconfirmed(pos) && !saves.is_player_unconfirmed(id(1)));

    saves.confirmations.sent(RequestId(5), vec![chunk]);
    saves.players.confirmations.sent(RequestId(5), vec![id(1)]);
    assert!(saves.on_reply(&Reply {
        id: RequestId(5),
        result: Ok(Outcome::Flushed),
    }));
    assert!(saves.halted());
    assert!(saves.of(RealmId::MAIN).is_unconfirmed(pos) && saves.is_player_unconfirmed(id(1)));
}

fn save(raw: u32, x: i32) -> game_persistence::PlayerSave {
    game_persistence::PlayerSave {
        player: id(raw),
        session: PlayerSession::FIRST,
        snapshot: PlayerSnapshot {
            realm: RealmId::MAIN,
            pos: SubBlockPos::new(x, 0, 0),
            yaw: 0,
            flying: false,
            noclip: false,
        },
    }
}

/// Two saves of one player before a batch keep the newest only (the writer refuses
/// two saves of a player in a batch, which would halt every save).
#[test]
fn a_later_save_of_a_player_replaces_the_pending_one() {
    let mut saves = ChunkSaves::default();
    assert!(saves.record_player_save(save(1, 3)));
    assert!(saves.record_player_save(save(1, 7)));
    assert!(saves.record_player_save(save(2, 1)));
    let batch = send(&mut saves, 1).unwrap();
    assert_eq!(batch.player_saves, [save(1, 7), save(2, 1)]);
}

/// A player leaving while an earlier batch of it is carried (the queue full): its
/// leave save goes in the next batch, never merged with the carried one, and the player stays
/// unconfirmed until that later batch is confirmed.
#[test]
fn a_leave_save_while_a_batch_is_carried_goes_in_the_next_one() {
    let mut saves = ChunkSaves::default();
    assert!(saves.record_player_save(save(1, 3)));
    saves.send_with(&ChunkMessages::default(), DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    // It leaves meanwhile.
    assert!(saves.record_player_save(save(1, 9)));
    let carried = send(&mut saves, 4).unwrap();
    assert_eq!(
        carried.player_saves,
        [save(1, 3)],
        "the carried batch alone"
    );
    let next = send(&mut saves, 5).unwrap();
    assert_eq!(next.player_saves, [save(1, 9)]);
    assert!(saves.on_reply(&committed(4)));
    assert!(
        saves.is_player_unconfirmed(id(1)),
        "its leave save is not confirmed"
    );
    assert!(saves.on_reply(&committed(5)));
    assert!(!saves.is_player_unconfirmed(id(1)));
}

/// A permission change rides the batch after the player rows and keeps its
/// target unconfirmed until the request carrying it is confirmed; a full queue carries it;
/// nothing is recorded once halted.
#[test]
fn a_permission_change_keeps_its_target_unconfirmed_until_confirmed() {
    use game_persistence::{PermissionActor, PermissionChange};
    let change = PermissionChange::SetRole {
        actor: PermissionActor::Console,
        target: id(4),
        role: "moderator".to_owned(),
    };
    let mut saves = ChunkSaves::default();
    assert!(saves.record_permission_change(change.clone()));
    assert!(saves.is_player_unconfirmed(id(4)));
    assert!(saves.has_unsent());
    saves.send_with(&ChunkMessages::default(), DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    assert!(
        saves.is_player_unconfirmed(id(4)),
        "carried, still unconfirmed"
    );
    let batch = send(&mut saves, 9).unwrap();
    assert_eq!(batch.permissions, std::slice::from_ref(&change));
    assert!(saves.is_player_unconfirmed(id(4)), "sent, not confirmed");
    assert!(saves.on_reply(&committed(9)));
    assert!(!saves.is_player_unconfirmed(id(4)));
    saves.halt("test");
    assert!(!saves.record_permission_change(change));
    assert!(!saves.has_unsent());
}

/// Review of D5-5b2: a permission change recorded while a batch of its target is carried
/// keeps the target unconfirmed past that batch's confirmation (`pending` names it).
#[test]
fn a_permission_change_recorded_behind_a_carried_batch_keeps_its_target_unconfirmed() {
    use game_persistence::{PermissionActor, PermissionChange};
    let mut saves = ChunkSaves::default();
    assert!(saves.record_new_player(new_player(8)));
    saves.send_with(&ChunkMessages::default(), DUE_ONLY, |request| {
        Err(SendError::Full(Box::new(request)))
    });
    assert!(saves.record_permission_change(PermissionChange::Grant {
        actor: PermissionActor::Console,
        target: id(8),
        capability: "mossholm.fly".to_owned(),
        expires_ms: None,
    }));
    let carried = send(&mut saves, 7).unwrap();
    assert!(
        carried.permissions.is_empty(),
        "the carried batch goes alone"
    );
    assert!(saves.on_reply(&committed(7)));
    assert!(
        saves.is_player_unconfirmed(id(8)),
        "its change is not sent yet"
    );
    let next = send(&mut saves, 8).unwrap();
    assert_eq!(next.permissions.len(), 1);
    assert!(saves.on_reply(&committed(8)));
    assert!(!saves.is_player_unconfirmed(id(8)));
}
