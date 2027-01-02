//! Movement abilities from rights: flight with `mossholm.fly` only, at the rights'
//! quota, never where the world forbids cheats; and the system that keeps them in step with
//! the rights of changed links only; noclip with `mossholm.noclip`, and the rescue of
//! a player that loses it inside blocks.

use crate::realm::{MainState as _, RealmBlocks};
use bevy::prelude::*;
use game_content::bodies::{Body, PackBodies};
use game_persistence::{IdentityProvider, PlayerSession, StoredCapability, StoredGrants};
use game_protocol::{MoveInput, PlayerId};
use game_sim::{
    Blocks, Bodies, BodyId, BodyMotion, BodyState, FLY_SPEED_MAX, MoveAbilities, MoveState,
    PrevSimPos, SimPos, SimVel, Tick, VoxelWorld,
};
use game_voxel::{BlockPos, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos};
use lightyear::prelude::{ControlledBy, Lifetime};

use super::{follow_rights, move_abilities};
use crate::rights::{Rights, ServerRights};
use crate::roles::{ADMIN, BODY, DEFAULT_MAX_FLY_SPEED, FLY, MODERATOR, NOCLIP};
use crate::session::{JoinLimits, Placing, SessionPlayer};
use crate::trail::PlayerTrail;
use crate::world::{ChunkGeneration, SpawnPoint};

fn server(cheats_allowed: bool) -> ServerRights {
    let mut server = ServerRights::builtin();
    server.cheats_allowed = cheats_allowed;
    server
}

fn stored(role: Option<&str>, grants: &[&str]) -> StoredGrants {
    StoredGrants {
        role: role.map(str::to_owned),
        capabilities: grants
            .iter()
            .map(|name| StoredCapability {
                name: (*name).to_owned(),
                expires_ms: None,
            })
            .collect(),
    }
}

fn abilities_of(
    server: &ServerRights,
    provider: IdentityProvider,
    grants: &StoredGrants,
) -> MoveAbilities {
    move_abilities(server, &server.rights_with(provider, grants, 0))
}

fn flying(max_fly_speed: i8) -> MoveAbilities {
    MoveAbilities {
        fly: true,
        max_fly_speed,
        noclip: false,
        inert: false,
        aloft: false,
    }
}

/// Flying at `max_fly_speed` and noclipping (the owner and admins: `mossholm.noclip` is admin's).
fn noclipping(max_fly_speed: i8) -> MoveAbilities {
    MoveAbilities {
        noclip: true,
        ..flying(max_fly_speed)
    }
}

/// In a world that allows cheats: the owner flies at every level, an admin too (its role's
/// quota), a player only with a grant of `mossholm.fly`, at its role's quota; without it, the
/// default abilities whatever the quota.
#[test]
fn flight_comes_with_core_fly_at_the_rights_quota() {
    let server = server(true);
    let none = StoredGrants::default();
    assert_eq!(
        abilities_of(&server, IdentityProvider::LocalHost, &none),
        noclipping(FLY_SPEED_MAX),
        "the owner"
    );
    assert_eq!(
        abilities_of(
            &server,
            IdentityProvider::DevClient,
            &stored(Some(ADMIN), &[])
        ),
        noclipping(FLY_SPEED_MAX),
        "admin's quota"
    );
    assert_eq!(
        abilities_of(&server, IdentityProvider::DevClient, &none),
        MoveAbilities::default(),
        "the default role does not fly"
    );
    assert_eq!(
        abilities_of(&server, IdentityProvider::LanDevice, &stored(None, &[FLY])),
        flying(DEFAULT_MAX_FLY_SPEED),
        "a grant, at the default role's quota"
    );
    assert_eq!(
        abilities_of(
            &server,
            IdentityProvider::DevClient,
            &stored(Some(MODERATOR), &[FLY])
        ),
        flying(DEFAULT_MAX_FLY_SPEED),
        "a grant, at the moderator's quota"
    );
    assert_eq!(
        abilities_of(
            &server,
            IdentityProvider::DevClient,
            &stored(Some(MODERATOR), &["mossholm.kick"])
        ),
        MoveAbilities::default(),
        "another capability gives no flight"
    );
}

/// Flying is a cheat: where the world forbids cheats nobody flies, the owner, an admin and a
/// player granted `mossholm.fly` included.
#[test]
fn nobody_flies_where_the_world_forbids_cheats() {
    let server = server(false);
    for (provider, grants) in [
        (IdentityProvider::LocalHost, StoredGrants::default()),
        (IdentityProvider::DevClient, stored(Some(ADMIN), &[])),
        (IdentityProvider::DevClient, stored(None, &[FLY])),
    ] {
        assert_eq!(
            abilities_of(&server, provider, &grants),
            MoveAbilities::default(),
            "{provider:?} {grants:?}"
        );
    }
}

/// A link and the player it controls, with the default abilities.
fn link_and_player(app: &mut App, raw: u32, rights: Rights) -> (Entity, Entity) {
    let link = app.world_mut().spawn(rights).id();
    let player = app
        .world_mut()
        .spawn((
            SessionPlayer {
                player: PlayerId::new(raw).unwrap(),
                session: PlayerSession::FIRST,
            },
            ControlledBy {
                owner: link,
                lifetime: Lifetime::SessionBased,
            },
            MoveAbilities::default(),
        ))
        .id();
    (link, player)
}

/// `follow_rights` sets the abilities of the player whose link's rights changed, at once, and
/// looks at no other: a player whose rights did not change keeps what it has.
#[test]
fn abilities_follow_the_rights_of_changed_links_only() {
    let mut app = App::new();
    app.insert_resource(server(true))
        .add_systems(Update, follow_rights);
    let (guest, granted) = {
        let server = app.world().resource::<ServerRights>();
        (
            server.rights_with(IdentityProvider::DevClient, &StoredGrants::default(), 0),
            server.rights_with(IdentityProvider::DevClient, &stored(None, &[FLY]), 0),
        )
    };
    let (changing, changing_player) = link_and_player(&mut app, 1, guest.clone());
    let (_, still_player) = link_and_player(&mut app, 2, guest.clone());
    app.update();
    let abilities = |app: &App, player| *app.world().get::<MoveAbilities>(player).unwrap();
    assert_eq!(abilities(&app, changing_player), MoveAbilities::default());
    // A value the system must not touch while its link's rights stay as they are.
    let untouched = flying(-1);
    *app.world_mut()
        .get_mut::<MoveAbilities>(still_player)
        .unwrap() = untouched;

    *app.world_mut().get_mut::<Rights>(changing).unwrap() = granted;
    app.update();
    assert_eq!(
        abilities(&app, changing_player),
        flying(DEFAULT_MAX_FLY_SPEED),
        "granted: flies at once"
    );
    assert_eq!(abilities(&app, still_player), untouched, "rights unchanged");

    // Inserted again (a grant that ended is computed again that way): revoked at once.
    app.world_mut().entity_mut(changing).insert(guest);
    app.update();
    assert_eq!(abilities(&app, changing_player), MoveAbilities::default());
}

/// `mossholm.noclip` gives the noclip ability, with flight or without (then inert: noclip only
/// while flying); nobody noclips where the world forbids cheats.
#[test]
fn noclip_comes_with_core_noclip() {
    let server = server(true);
    assert_eq!(
        abilities_of(
            &server,
            IdentityProvider::DevClient,
            &stored(None, &[NOCLIP])
        ),
        MoveAbilities {
            noclip: true,
            ..MoveAbilities::default()
        }
    );
    assert_eq!(
        abilities_of(
            &server,
            IdentityProvider::DevClient,
            &stored(None, &[FLY, NOCLIP])
        ),
        noclipping(DEFAULT_MAX_FLY_SPEED)
    );
    let forbidden = self::server(false);
    assert_eq!(
        abilities_of(
            &forbidden,
            IdentityProvider::LocalHost,
            &StoredGrants::default()
        ),
        MoveAbilities::default()
    );
}

const U: i32 = SUB_BLOCK_UNITS;

/// An app running `follow_rights` on a world of one chunk (0, 0, 0) with stone at x = 4..=6,
/// every z, from y = 0 up to `stone_top` (inclusive); the spawn point far away.
fn rescue_app(stone_top: i32) -> App {
    let registry = game_content::test_support::shipped_registry();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    for x in 4..=6 {
        for y in 0..=stone_top {
            for z in 0..32 {
                world.set_block(BlockPos::new(x, y, z), stone);
            }
        }
    }
    let mut app = App::new();
    app.insert_resource(server(true))
        .insert_main(RealmBlocks(world))
        .insert_resource(Blocks(registry))
        .init_resource::<Bodies>()
        .insert_resource(Tick(77))
        .insert_resource(ChunkGeneration::default())
        .insert_resource(SpawnPoint(SPAWN))
        .insert_resource(JoinLimits::default())
        .add_systems(Update, follow_rights);
    app
}

const SPAWN: SubBlockPos = SubBlockPos::new(100 * U, 70 * U, 100 * U);

/// A player of an admin link, its feet at block (`x`, 1, 8), with `modes` in effect on its
/// last (flying) tick: returns the link and the player.
fn admin_player(app: &mut App, x: i32, modes: u8) -> (Entity, Entity) {
    admin_player_at(app, feet(x), modes)
}

fn admin_player_at(app: &mut App, at: SubBlockPos, modes: u8) -> (Entity, Entity) {
    let admin = app.world().resource::<ServerRights>().rights_with(
        IdentityProvider::DevClient,
        &stored(Some(ADMIN), &[]),
        0,
    );
    let (link, player) = link_and_player(app, 1, admin);
    app.world_mut().entity_mut(player).insert((
        MoveState {
            prev_buttons: MoveInput::FLY,
            prev_modes: modes,
            ..MoveState::default()
        },
        SimPos(at),
        PrevSimPos(at),
        SimVel(SubBlockPos::new(5, -7, 9)),
    ));
    app.update();
    (link, player)
}

fn feet(x: i32) -> SubBlockPos {
    feet_at(x, 1)
}

fn feet_at(x: i32, y: i32) -> SubBlockPos {
    SubBlockPos::new(x * U + U / 2, y * U, 8 * U + U / 2)
}

fn guest_rights() -> Rights {
    server(true).rights_with(IdentityProvider::DevClient, &StoredGrants::default(), 0)
}

/// ADR 0031: a player losing noclip (or the flight it needs) inside blocks is moved out at
/// once, before the next simulation step: lifted on top of the stone, its velocity zeroed.
#[test]
fn a_player_losing_noclip_inside_blocks_is_lifted_out_at_once() {
    let fly_only = server(true).rights_with(IdentityProvider::DevClient, &stored(None, &[FLY]), 0);
    let noclip_only =
        server(true).rights_with(IdentityProvider::DevClient, &stored(None, &[NOCLIP]), 0);
    // No more flight, no more noclip, or neither.
    for rights in [guest_rights(), fly_only, noclip_only] {
        let mut app = rescue_app(3);
        let (link, player) = admin_player(&mut app, 5, MoveInput::NOCLIP);
        assert_eq!(app.world().get::<SimPos>(player).unwrap().0, feet(5));
        let mut way = PlayerTrail::default();
        for (tick, x) in [(1, 4), (2, 5)] {
            way.follow(tick, feet(x), BodyState::default());
        }
        assert!(way.at(1).is_some());
        app.world_mut().entity_mut(player).insert(way);
        app.world_mut().entity_mut(link).insert(rights.clone());
        app.update();
        let on_top = SubBlockPos::new(feet(5).x, 4 * U, feet(5).z);
        assert_eq!(
            app.world().get::<SimPos>(player).unwrap().0,
            on_top,
            "{rights:?}"
        );
        assert_eq!(app.world().get::<PrevSimPos>(player).unwrap().0, on_top);
        assert_eq!(
            app.world().get::<SimVel>(player).unwrap().0,
            SubBlockPos::new(0, 0, 0)
        );
        assert!(app.world().get::<Placing>(player).is_none());
        // No blow finds it in the blocks it was taken out of.
        let way = app.world().get::<PlayerTrail>(player).unwrap();
        assert_eq!(*way, PlayerTrail::default());
    }
}

/// The rescue measures the players' body (ADR 0055): under a block two above the stone, the ordinary
/// player is lifted between them and one three blocks high above both.
#[test]
fn a_taller_body_is_lifted_higher() {
    let tall = BodyMotion {
        height: 3 * U,
        ..BodyMotion::DEFAULT
    };
    for (body, y) in [(BodyMotion::DEFAULT, 4), (tall, 7)] {
        let mut app = rescue_app(3);
        app.insert_resource(Bodies::with_players(body));
        let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
        let stone = world.block(BlockPos::new(5, 0, 8)).unwrap();
        world.set_block(BlockPos::new(5, 6, 8), stone);
        let (link, player) = admin_player(&mut app, 5, MoveInput::NOCLIP);
        app.world_mut().entity_mut(link).insert(guest_rights());
        app.update();
        assert_eq!(app.world().get::<SimPos>(player).unwrap().0, feet_at(5, y));
    }
}

/// Left alone: a noclipper outside blocks, one whose rights changed but still allow noclip,
/// and a player flying inside blocks without noclipping (put there otherwise: the stay-inside
/// rule never held it, so nothing changes for it).
#[test]
fn only_a_noclipper_inside_blocks_that_loses_noclip_is_moved() {
    let cases = [
        (1, MoveInput::NOCLIP, guest_rights()),
        (
            5,
            MoveInput::NOCLIP,
            server(true).rights_with(IdentityProvider::LocalHost, &StoredGrants::default(), 0),
        ),
        (5, 0, guest_rights()),
    ];
    for (x, modes, rights) in cases {
        let mut app = rescue_app(3);
        let (link, player) = admin_player(&mut app, x, modes);
        app.world_mut().entity_mut(link).insert(rights);
        app.update();
        assert_eq!(
            app.world().get::<SimPos>(player).unwrap().0,
            feet(x),
            "{x} {modes}"
        );
        assert!(app.world().get::<Placing>(player).is_none());
    }
}

/// Deeper in blocks than a player may be lifted: to the spawn point, marked to be checked there
/// too, its noclip mark, if any, gone.
#[test]
fn a_rescue_to_the_spawn_point_is_placed_there() {
    for mark in [None, Some(true)] {
        let mut app = rescue_app(31);
        let (link, player) = admin_player(&mut app, 5, MoveInput::NOCLIP);
        if let Some(noclip) = mark {
            app.world_mut().entity_mut(player).insert(Placing {
                since: Tick(3),
                noclip,
                at_spawn: false,
            });
        }
        app.world_mut().entity_mut(link).insert(guest_rights());
        app.update();
        assert_eq!(app.world().get::<SimPos>(player).unwrap().0, SPAWN);
        assert_eq!(
            app.world().get::<Placing>(player).copied(),
            Some(Placing::at_spawn(Tick(77)))
        );
    }
}

/// The space above is in a chunk not loaded: the player is marked [`Placing`] for
/// `place_players` to finish; a mark already there keeps its start (its timeout never
/// restarts).
#[test]
fn a_rescue_waiting_for_its_chunks_is_left_to_placement() {
    // Stone up to the chunk's top, the player near it: lifting reaches the chunk above,
    // never loaded.
    let mut app = rescue_app(31);
    let (link, player) = admin_player_at(&mut app, feet_at(5, 28), MoveInput::NOCLIP);
    app.world_mut().entity_mut(link).insert(guest_rights());
    app.update();
    assert_eq!(
        app.world()
            .get::<Placing>(player)
            .map(|placing| placing.since),
        Some(Tick(77))
    );
    assert_eq!(app.world().get::<SimPos>(player).unwrap().0, feet_at(5, 28));

    let mut app = rescue_app(31);
    let (link, player) = admin_player_at(&mut app, feet_at(5, 28), MoveInput::NOCLIP);
    // A restored noclipper's mark: it must stand free now (its noclip variant goes).
    app.world_mut().entity_mut(player).insert(Placing {
        since: Tick(3),
        noclip: true,
        at_spawn: false,
    });
    app.world_mut().entity_mut(link).insert(guest_rights());
    app.update();
    assert_eq!(
        app.world().get::<Placing>(player).copied(),
        Some(Placing {
            since: Tick(3),
            noclip: false,
            at_spawn: false,
        })
    );
}

/// A restored noclipper (its mark's noclip variant) that loses noclip and is moved out at
/// once keeps an ordinary mark: placement never leaves it in blocks again.
#[test]
fn a_restored_noclippers_mark_becomes_ordinary_when_it_loses_noclip() {
    let mut app = rescue_app(3);
    let (link, player) = admin_player(&mut app, 5, MoveInput::NOCLIP);
    app.world_mut().entity_mut(player).insert(Placing {
        since: Tick(3),
        noclip: true,
        at_spawn: false,
    });
    app.world_mut().entity_mut(link).insert(guest_rights());
    app.update();
    assert_eq!(
        app.world().get::<SimPos>(player).unwrap().0,
        SubBlockPos::new(feet(5).x, 4 * U, feet(5).z),
        "moved out"
    );
    assert_eq!(
        app.world().get::<Placing>(player).copied(),
        Some(Placing {
            since: Tick(3),
            noclip: false,
            at_spawn: false,
        })
    );
}

/// A player of an admin link at `at` in `modes`, in a pack's body less than a block high, the
/// players' own being the engine's: returns the link and the player.
fn small_player(app: &mut App, at: SubBlockPos, modes: u8) -> (Entity, Entity) {
    let small = Body {
        height: Some(U * 9 / 10),
        eyes: Some(U / 2),
        ..Body::default()
    };
    let bodies = PackBodies::new(vec![("a:small".to_owned(), small)], None).unwrap();
    app.insert_resource(Bodies::of_packs(&bodies).unwrap());
    let (link, player) = admin_player_at(app, at, modes);
    app.world_mut().entity_mut(player).insert(BodyState {
        body: BodyId(1),
        ..BodyState::default()
    });
    (link, player)
}

/// ADR 0055: the body goes with the right that gave it, at once; where it was if the players' own
/// fits there, else out of the blocks.
#[test]
fn a_player_losing_the_right_to_its_body_has_the_players_again() {
    // In the open, then in a gap one block high under the stone's top.
    for (at, to) in [(feet(12), feet(12)), (feet(5), feet_at(5, 4))] {
        let mut app = rescue_app(3);
        app.world_mut()
            .main_state_mut::<RealmBlocks>()
            .unwrap()
            .set_block(BlockPos::new(5, 1, 8), game_voxel::BlockId::AIR);
        let (link, player) = small_player(&mut app, at, 0);
        app.world_mut().entity_mut(link).insert(guest_rights());
        app.update();
        let world = app.world();
        assert_eq!(
            *world.get::<BodyState>(player).unwrap(),
            world.resource::<Bodies>().players()
        );
        assert_eq!(world.get::<SimPos>(player).unwrap().0, to);
        assert!(world.get::<Placing>(player).is_none());
    }
}

#[test]
fn a_change_of_rights_that_leaves_the_body_leaves_it() {
    let mut app = rescue_app(3);
    let (link, player) = small_player(&mut app, feet(12), 0);
    let body_only =
        server(true).rights_with(IdentityProvider::DevClient, &stored(None, &[BODY]), 0);
    app.world_mut().entity_mut(link).insert(body_only);
    app.update();
    assert_eq!(
        app.world().get::<BodyState>(player).unwrap().body,
        BodyId(1)
    );
}

/// Still going through blocks, it is not moved out of them.
#[test]
fn a_noclipper_losing_only_its_body_stays_where_it_is() {
    let mut app = rescue_app(3);
    let (link, player) = small_player(&mut app, feet(5), MoveInput::NOCLIP);
    let still_noclips = server(true).rights_with(
        IdentityProvider::DevClient,
        &stored(None, &[FLY, NOCLIP]),
        0,
    );
    app.world_mut().entity_mut(link).insert(still_noclips);
    app.update();
    let world = app.world();
    assert_eq!(world.get::<BodyState>(player).unwrap().body, BodyId(0));
    assert_eq!(world.get::<SimPos>(player).unwrap().0, feet(5));
}
