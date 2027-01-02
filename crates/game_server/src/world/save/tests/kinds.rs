//! Every kind of row a tick may save, each alone in its tick: a kind that one of the lists of
//! what waits leaves out would be taken from memory and never sent, or let the server stop
//! before it is.

use std::num::{NonZeroU16, NonZeroU32};

use game_persistence::{
    ColumnKey, CooldownSave, CreatureKey, CreatureWrite, FluidRecord, GaugeSave, IdentityKey,
    ItemOp, ItemOwner, ItemSlot, LandGiven, LandLack, LyingPlace, MetaKey, ModSpace, ModWrite,
    ModeSave, NewPlayer, OwedGive, OwedWhat, PermissionActor, PermissionChange, PlayerJoin,
    PlayerSave, PlayerSession, PlayerSnapshot, RealmId, Request, SendError, SkyRow, Stack,
    StatusSave, SurfaceWrite, TimedRecord, WaySave, WorkRecord,
};
use game_protocol::{ItemId, PlayerId};
use game_voxel::SubBlockPos;
use game_voxel::chunk::ColumnMask;

use super::*;
use crate::mechanisms::TimedRows;

/// Its chunk is not read again from the database before the row is there.
const KEEPS: bool = true;
/// No chunk waits for it.
const FREE: bool = false;

struct Kind {
    name: &'static str,
    record: fn(&mut ChunkSaves),
    /// How many rows of it a batch has.
    rows: fn(&TickBatch) -> usize,
    keeps: bool,
}

fn here() -> ChunkPos {
    chunk_x(0)
}

fn key() -> ChunkKey {
    ChunkKey::main(here()).unwrap()
}

fn cell() -> LocalPos {
    LocalPos::from_index(7).unwrap()
}

fn player() -> PlayerId {
    PlayerId::new(4).unwrap()
}

const AT: SubBlockPos = SubBlockPos::new(0, 0, 0);

const SNAPSHOT: PlayerSnapshot = PlayerSnapshot {
    realm: RealmId::MAIN,
    pos: AT,
    yaw: 0,
    flying: false,
    noclip: false,
};

/// What rides the batch of a chunk.
fn of_chunks() -> Vec<Kind> {
    vec![
        Kind {
            name: "edits",
            record: |saves| {
                let pos = here().block(cell());
                saves.of_mut(RealmId::MAIN).record(
                    [record(pos, 1)],
                    DEFAULT_CHECKPOINT_EDITS,
                    Tick(0),
                );
            },
            rows: |batch| batch.edits.len(),
            keeps: KEEPS,
        },
        Kind {
            name: "sky",
            record: |saves| {
                let row = SkyRow {
                    columns: ColumnMask::FULL,
                    generated: ColumnMask::EMPTY,
                };
                saves
                    .of_mut(RealmId::MAIN)
                    .record_sky([(here(), Some(row))]);
            },
            rows: |batch| batch.sky.len(),
            keeps: KEEPS,
        },
        Kind {
            name: "surface",
            record: |saves| {
                let column = ColumnKey::main(0, 0).unwrap();
                saves.record_surface([SurfaceWrite::new(column, Vec::new()).unwrap()]);
            },
            rows: |batch| batch.surface.len(),
            keeps: FREE,
        },
        Kind {
            name: "timed",
            record: |saves| {
                let row = TimedRecord {
                    anchor: 1,
                    progress: 2,
                    speed: 3,
                    seed: 4,
                };
                saves
                    .of_mut(RealmId::MAIN)
                    .record_timed(TimedRows::from([((here(), cell()), Some(row))]));
            },
            rows: |batch| batch.timed.len(),
            keeps: KEEPS,
        },
        Kind {
            name: "released",
            record: |saves| saves.of_mut(RealmId::MAIN).record_release(here(), Some(9)),
            rows: |batch| batch.released.len(),
            keeps: KEEPS,
        },
        Kind {
            name: "data",
            record: |saves| {
                saves
                    .of_mut(RealmId::MAIN)
                    .record_data(here(), cell(), Some(vec![1]));
            },
            rows: |batch| batch.data.len(),
            keeps: KEEPS,
        },
        Kind {
            name: "work",
            record: |saves| {
                let work = WorkRecord {
                    recipe: "a:b".to_owned(),
                    done: 1,
                    burning: 2,
                    burns: 3,
                    at: 4,
                };
                saves
                    .of_mut(RealmId::MAIN)
                    .record_work(here(), cell(), Some(work));
            },
            rows: |batch| batch.work.len(),
            keeps: KEEPS,
        },
        Kind {
            name: "fluids",
            record: |saves| {
                let held = FluidRecord {
                    fluid: "a:b".to_owned(),
                    amount: NonZeroU32::MIN,
                };
                saves
                    .of_mut(RealmId::MAIN)
                    .record_fluid(here(), cell(), Some(held));
            },
            rows: |batch| batch.fluids.len(),
            keeps: KEEPS,
        },
        Kind {
            name: "lying",
            record: |saves| {
                let place = LyingPlace {
                    at: AT,
                    left: None,
                    gathered: None,
                };
                saves
                    .of_mut(RealmId::MAIN)
                    .record_lying(here(), ItemId::new(1).unwrap(), place);
            },
            rows: |batch| batch.lying.len(),
            keeps: KEEPS,
        },
        Kind {
            name: "owed",
            record: |saves| {
                let give = OwedGive {
                    local: cell(),
                    what: OwedWhat::Container,
                };
                saves.of_mut(RealmId::MAIN).record_owed(here(), vec![give]);
            },
            rows: |batch| batch.owed.len(),
            keeps: FREE,
        },
        Kind {
            name: "creatures",
            record: |saves| {
                let gone = CreatureWrite {
                    key: CreatureKey::new(1).unwrap(),
                    from: vec![key()],
                    now: None,
                };
                saves.record_creature(gone, |_| true);
            },
            rows: |batch| batch.creatures.len(),
            keeps: KEEPS,
        },
        Kind {
            name: "land given",
            record: |saves| {
                saves.record_land_given([LandGiven {
                    spawn: "a:b".to_owned(),
                    piece: ColumnKey::main(0, 0).unwrap(),
                }]);
            },
            rows: |batch| batch.land_given.len(),
            keeps: FREE,
        },
        Kind {
            name: "land lacks",
            record: |saves| {
                saves.record_land_lacks([LandLack {
                    spawn: "a:b".to_owned(),
                    region: ColumnKey::main(0, 0).unwrap(),
                    lack: 1,
                    gone: 0,
                    since: 0,
                }]);
            },
            rows: |batch| batch.land_lacks.len(),
            keeps: FREE,
        },
    ]
}

/// What is of no chunk: of the world, and of players.
fn of_no_chunk() -> Vec<Kind> {
    fn kind(
        name: &'static str,
        record: fn(&mut ChunkSaves),
        rows: fn(&TickBatch) -> usize,
    ) -> Kind {
        Kind {
            name,
            record,
            rows,
            keeps: FREE,
        }
    }
    vec![
        kind(
            "meta",
            |saves| {
                assert!(saves.record_meta(RealmId::MAIN, MetaKey::DayAnchor, "0".to_owned()));
            },
            |batch| batch.meta.len(),
        ),
        kind(
            "realm meta",
            |saves| {
                let realm = RealmId::new(3).unwrap();
                for text in ["a:calm", "a:grim"] {
                    assert!(saves.record_meta(realm, MetaKey::Danger, text.to_owned()));
                }
            },
            |batch| batch.realm_meta.len(),
        ),
        kind(
            "mod data",
            |saves| {
                saves.record_mod_data([ModWrite {
                    pack: "a".to_owned(),
                    space: ModSpace::Storage,
                    key: "b".to_owned(),
                    value: None,
                }]);
            },
            |batch| batch.mod_data.len(),
        ),
        kind(
            "new player",
            |saves| {
                assert!(saves.record_new_player(NewPlayer {
                    player: player(),
                    identity: IdentityKey::dev_client(4),
                    snapshot: SNAPSHOT,
                }));
            },
            |batch| batch.new_players.len(),
        ),
        kind(
            "join",
            |saves| {
                let join = PlayerJoin::new(player(), PlayerSession::FIRST).unwrap();
                assert!(saves.record_join(join));
            },
            |batch| batch.joins.len(),
        ),
        kind(
            "player save",
            |saves| {
                assert!(saves.record_player_save(PlayerSave {
                    player: player(),
                    session: PlayerSession::FIRST,
                    snapshot: SNAPSHOT,
                }));
            },
            |batch| batch.player_saves.len(),
        ),
        kind(
            "gauges",
            |saves| {
                assert!(saves.record_gauges(GaugeSave {
                    player: player(),
                    session: PlayerSession::FIRST,
                    gauges: Vec::new(),
                }));
            },
            |batch| batch.gauge_saves.len(),
        ),
        kind(
            "statuses",
            |saves| {
                assert!(saves.record_statuses(StatusSave {
                    player: player(),
                    session: PlayerSession::FIRST,
                    statuses: Vec::new(),
                }));
            },
            |batch| batch.status_saves.len(),
        ),
        kind(
            "cooldowns",
            |saves| {
                assert!(saves.record_cooldowns(CooldownSave {
                    player: player(),
                    session: PlayerSession::FIRST,
                    cooldowns: Vec::new(),
                }));
            },
            |batch| batch.cooldown_saves.len(),
        ),
        kind(
            "mode",
            |saves| {
                assert!(saves.record_mode(ModeSave {
                    player: player(),
                    session: PlayerSession::FIRST,
                    mode: None,
                    holds: String::new(),
                    aside: Vec::new(),
                }));
            },
            |batch| batch.mode_saves.len(),
        ),
        kind(
            "way",
            |saves| {
                assert!(saves.record_way(WaySave {
                    player: player(),
                    session: PlayerSession::FIRST,
                    places: Vec::new(),
                }));
            },
            |batch| batch.way_saves.len(),
        ),
        kind(
            "permission",
            |saves| {
                assert!(saves.record_permission_change(PermissionChange::SetRole {
                    actor: PermissionActor::Console,
                    target: player(),
                    role: "a".to_owned(),
                }));
            },
            |batch| batch.permissions.len(),
        ),
        kind(
            "item",
            |saves| {
                let stack = Stack {
                    item: ItemId::new(1).unwrap(),
                    at: ItemSlot {
                        owner: ItemOwner::Player(player()),
                        slot: 0,
                    },
                    quantity: NonZeroU16::MIN,
                };
                let name = "a:b".to_owned();
                assert!(saves.record_item_op(ItemOp::Create { stack, name }));
            },
            |batch| batch.items.len(),
        ),
    ]
}

/// Saves whose chunk is on disk already, with `kind` alone recorded: no checkpoint comes with it.
fn with(kind: &Kind) -> ChunkSaves {
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_on_disk(here(), 0);
    (kind.record)(&mut saves);
    saves
}

fn send(saves: &mut ChunkSaves, id: u64) -> Option<TickBatch> {
    let mut sent = None;
    saves.send_with(&messages_with(here(), 1, 0), DUE_ONLY, |request| {
        sent = Some(request);
        Ok(RequestId(id))
    });
    match sent {
        Some(Request::CommitTick(batch)) => Some(batch),
        None => None,
        other => panic!("{other:?}"),
    }
}

fn every_kind() -> impl Iterator<Item = Kind> {
    of_chunks().into_iter().chain(of_no_chunk())
}

/// The batch goes for that row alone, a full queue keeps it, and what waits for it waits until it
/// is on disk.
#[test]
fn a_row_of_each_kind_is_sent_alone_and_waited_for() {
    for kind in every_kind() {
        let name = kind.name;
        let mut saves = with(&kind);
        assert!(
            saves.has_unsent(),
            "{name}: the server would stop without it"
        );
        assert_eq!(
            saves.of(RealmId::MAIN).is_unconfirmed(here()),
            kind.keeps,
            "{name}"
        );
        saves.send_with(&messages_with(here(), 1, 0), DUE_ONLY, |request| {
            Err(SendError::Full(Box::new(request)))
        });
        assert!(saves.has_unsent(), "{name}: carried");
        let batch = send(&mut saves, 7).unwrap_or_else(|| panic!("{name}: never sent"));
        assert_eq!((kind.rows)(&batch), 1, "{name}");
        assert!(!batch.is_empty(), "{name}: the writer would leave it out");
        assert!(!saves.has_unsent(), "{name}");
        assert_eq!(
            saves.of(RealmId::MAIN).is_unconfirmed(here()),
            kind.keeps,
            "{name}: sent"
        );
        assert!(saves.on_reply(&committed(7, &[])));
        assert!(
            !saves.of(RealmId::MAIN).is_unconfirmed(here()),
            "{name}: on disk"
        );
        assert!(send(&mut saves, 8).is_none(), "{name}: sent twice");
    }
}

/// No row of a batch has another's: with all the kinds in one tick, each is there once.
#[test]
fn the_kinds_of_a_tick_ride_one_batch() {
    let mut saves = ChunkSaves::default();
    saves.of_mut(RealmId::MAIN).mark_on_disk(here(), 0);
    // A player is either new or back: the others are of the chunks, the world and one player.
    let both = |kind: &Kind| kind.name != "join";
    for kind in every_kind().filter(both) {
        (kind.record)(&mut saves);
    }
    let batch = send(&mut saves, 7).unwrap();
    for kind in every_kind().filter(both) {
        assert_eq!((kind.rows)(&batch), 1, "{}", kind.name);
    }
}

/// A row recorded behind a batch that waits is not confirmed with it.
#[test]
fn a_row_behind_a_carried_batch_keeps_its_chunk_waiting() {
    // An edit, and the sky it opens, are refused while a batch waits.
    let behind = |kind: &Kind| kind.keeps && !matches!(kind.name, "edits" | "sky");
    for kind in of_chunks().into_iter().filter(behind) {
        let name = kind.name;
        let mut saves = with(&kind);
        saves.send_with(&messages_with(here(), 1, 0), DUE_ONLY, |request| {
            Err(SendError::Full(Box::new(request)))
        });
        (kind.record)(&mut saves);
        send(&mut saves, 7).unwrap();
        assert!(saves.on_reply(&committed(7, &[])));
        assert!(
            saves.of(RealmId::MAIN).is_unconfirmed(here()),
            "{name}: its last row waits"
        );
        send(&mut saves, 8).unwrap_or_else(|| panic!("{name}: never sent"));
        assert!(saves.on_reply(&committed(8, &[])));
        assert!(!saves.of(RealmId::MAIN).is_unconfirmed(here()), "{name}");
    }
}

/// Once the saves stop, and without a database, nothing recorded before is kept.
#[test]
fn a_row_of_each_kind_is_dropped_when_nothing_is_saved_any_more() {
    for kind in every_kind() {
        let name = kind.name;
        let mut saves = with(&kind);
        saves.halt("test");
        assert!(send(&mut saves, 7).is_none(), "{name}");
        // What is kept in memory for ever would show once they are not stopped.
        saves.halted = false;
        assert!(!saves.has_unsent(), "{name}: kept after the halt");

        let mut saves = with(&kind);
        saves.discard();
        assert!(!saves.has_unsent(), "{name}: kept without a database");
        assert!(!saves.of(RealmId::MAIN).is_unconfirmed(here()), "{name}");
    }
}
