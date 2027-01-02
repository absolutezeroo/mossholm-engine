use crate::realm::MainState as _;
use game_content::modes::{ModeRules, ModeTable};
use game_persistence::{PlayerSession, RealmId};
use game_protocol::PlayerId;
use game_sim::GameModes;

use super::*;
use crate::edit::Did;
use game_voxel::{BlockId, BlockPos, ChunkRevision};

#[test]
fn who_comes_and_goes_is_kept_in_order() {
    let mut app = App::new();
    app.init_resource::<Heard>()
        .add_observer(came)
        .add_observer(went);
    let player = PlayerId::FIRST;
    let session = PlayerSession::FIRST;
    let entity = app
        .world_mut()
        .spawn(SessionPlayer { player, session })
        .id();
    app.world_mut().despawn(entity);
    let heard = &app.world().resource::<Heard>().0;
    assert!(
        matches!(
            heard.as_slice(),
            [
                Happened::Came(Event::PlayersJoined(PlayersJoinedEvent { player: 1 })),
                Happened::Came(Event::PlayersLeft(PlayersLeftEvent { player: 1 }))
            ]
        ),
        "{heard:?}"
    );
}

/// What has a place in another realm says which: only the packs that know of realms are told it, for its coordinates would be
/// taken for those of the main one. What has none is for all.
#[test]
fn what_happens_somewhere_in_another_realm_is_heard_as_of_that_realm() {
    use crate::inventory::ContainerUsed;

    for (realm, of_realms) in [(0, 0), (4, 2)] {
        let mut app = App::new();
        app.init_resource::<Heard>()
            .add_observer(used_item)
            .add_observer(used_container);
        let session = SessionPlayer {
            player: PlayerId::FIRST,
            session: PlayerSession::FIRST,
        };
        let realm = InRealm(RealmId::new(realm).unwrap_or_default());
        let player = app.world_mut().spawn((session, realm)).id();
        let cell = BlockPos::new(1, 2, 3);
        for at in [None, Some(cell)] {
            let item = "ns:horn".to_owned();
            app.world_mut().trigger(ItemUsed { player, item, at });
        }
        app.world_mut().trigger(ContainerUsed {
            player,
            cell,
            item: "ns:horn".to_owned(),
            count: 1,
            put: true,
        });
        let heard = &app.world().resource::<Heard>().0;
        let of_realm =
            |one: &&Happened| matches!(one, Happened::Came(event) if event.is_of_realms());
        let counts = (heard.len(), heard.iter().filter(of_realm).count());
        assert_eq!(counts, (3, of_realms), "{heard:?}");
    }
}

#[test]
fn what_a_player_did_before_leaving_is_heard_before_its_leaving() {
    let mut app = App::new();
    app.init_resource::<Heard>()
        .init_main::<FrameEdits>()
        .add_observer(went);
    let player = PlayerId::FIRST;
    let session = PlayerSession::FIRST;
    let entity = app
        .world_mut()
        .spawn(SessionPlayer { player, session })
        .id();
    app.world_mut()
        .main_state_mut::<FrameEdits>()
        .unwrap()
        .did(Deed {
            did: Did::Broke,
            player,
            pos: BlockPos::new(1, 2, 3),
            was: BlockId::AIR,
            block: BlockId::AIR,
            revision: ChunkRevision(1),
        });
    app.world_mut().despawn(entity);
    let heard = &app.world().resource::<Heard>().0;
    assert!(
        matches!(
            heard.as_slice(),
            [Happened::Did(..), Happened::Came(Event::PlayersLeft(_))]
        ),
        "{heard:?}"
    );
}

/// A change of mode is heard by names, after what the player did in the mode it left.
#[test]
fn a_change_of_mode_is_heard_after_what_was_done_before() {
    let mut app = App::new();
    let named = ["ns:first", "ns:other"].map(|name| (name.to_owned(), ModeRules::default()));
    app.init_resource::<Heard>()
        .init_main::<FrameEdits>()
        .insert_resource(GameModes(ModeTable::new(named.into(), Some(0)).unwrap()))
        .add_observer(changed_mode);
    let player = PlayerId::FIRST;
    let session = PlayerSession::FIRST;
    let entity = app
        .world_mut()
        .spawn(SessionPlayer { player, session })
        .id();
    app.world_mut()
        .main_state_mut::<FrameEdits>()
        .unwrap()
        .did(Deed {
            did: Did::Broke,
            player,
            pos: BlockPos::new(1, 2, 3),
            was: BlockId::AIR,
            block: BlockId::AIR,
            revision: ChunkRevision(1),
        });
    let change = |from, to| ModeChanged {
        player: entity,
        from,
        to,
    };
    // The last is no mode's number: nothing to tell.
    for changed in [change(Some(0), 1), change(None, 0), change(Some(0), 9)] {
        app.world_mut().trigger(changed);
    }
    let heard = &app.world().resource::<Heard>().0;
    let [
        Happened::Did(..),
        Happened::Came(Event::ModesChanged(first)),
        Happened::Came(Event::ModesChanged(second)),
    ] = heard.as_slice()
    else {
        panic!("{heard:?}");
    };
    assert_eq!(
        (first.player, first.was.as_deref(), first.mode.as_str()),
        (1, Some("ns:first"), "ns:other")
    );
    assert_eq!(
        (second.was.as_deref(), second.mode.as_str()),
        (None, "ns:first")
    );
}

/// By the slot as scripts count them, from 1.
#[test]
fn what_is_worn_otherwise_is_heard_in_its_order() {
    let mut app = App::new();
    app.init_resource::<Heard>().add_observer(worn_otherwise);
    let session = SessionPlayer {
        player: PlayerId::FIRST,
        session: PlayerSession::FIRST,
    };
    let player = app.world_mut().spawn(session).id();
    for on in [false, true] {
        app.world_mut().trigger(WornChanged {
            player,
            item: "ns:ring".to_owned(),
            place: "ns:finger".to_owned(),
            slot: 8192,
            on,
        });
    }
    let heard = &app.world().resource::<Heard>().0;
    let [
        Happened::Came(Event::ItemsTakenOff(off)),
        Happened::Came(Event::ItemsWorn(on)),
    ] = heard.as_slice()
    else {
        panic!("{heard:?}");
    };
    assert_eq!(
        (off.player, off.item.as_str(), off.slot),
        (1, "ns:ring", 8193)
    );
    assert_eq!((on.place.as_str(), on.slot), ("ns:finger", 8193));
}

#[test]
fn no_script_adds_nothing() {
    let mut app = App::new();
    insert_scripts(&mut app, &[], &[]);
    assert!(app.world().get_resource::<Scripts>().is_none());
}

#[test]
fn a_script_that_does_not_load_is_left_out_and_the_others_stay() {
    let mut app = App::new();
    app.init_resource::<ScriptSettings>();
    let script = |name: &str, source: &str| PackScript {
        name: format!("ns:{name}"),
        source: source.to_owned(),
        data_version: 0,
        realms: false,
    };
    insert_scripts(
        &mut app,
        &[
            script("broken", "this is not Luau ("),
            script("sound", "blocks.on_broken(function() end)"),
        ],
        &[],
    );
    let scripts = app.world().resource::<Scripts>();
    let host = scripts.0.lock().expect("not poisoned");
    assert!(host.hears(game_script::Hook::BlocksBroken));
}

/// A script hears who struck a player and with what, by their names; of any other harm, that nobody did.
#[test]
fn a_blow_is_heard_with_who_struck_and_with_what() {
    use game_content::pack_rules::{HarmSource, load_harms};
    use game_content::test_support::{GAME_DIR, GAME_HARM_FILES, GAME_PACK_ID, shipped};

    let loaded = shipped();
    let harms = HarmSource {
        dir: GAME_DIR,
        manifest: loaded.manifest(GAME_PACK_ID).unwrap(),
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[harms], &loaded).unwrap();
    let touch = crate::mechanisms::TouchRules::new(&loaded.rules.touch, &harms, &loaded.registry);
    let names = GaugeNames(loaded.gauges.table());
    let harm = touch.named("blow").unwrap();
    let bodies = BodyRules::new(
        crate::mechanisms::FlowRules::default().into(),
        touch.into(),
        &names,
    );
    let sword = loaded.items.id_of("mossholm_survival:iron_sword");
    let items = Items(loaded.items);
    let hears = |source| {
        let dealt = News::Dealt {
            harm,
            amount: 4_500,
            source,
        };
        match news_event(1, dealt, (&names, &bodies, Some(&items))) {
            Some(Event::HarmsDealt(event)) => {
                assert_eq!((event.player, event.amount), (1, 4.5));
                assert_eq!(event.harm, "mossholm_survival:blow");
                (event.source, event.by, event.item)
            }
            other => panic!("{other:?}"),
        }
    };
    let by = PlayerId::new(9).unwrap();
    let struck = |with| hears(Source::Player { by, with });
    let item = Some("mossholm_survival:iron_sword".to_owned());
    assert_eq!(struck(sword), ("player".to_owned(), Some(9), item));
    assert_eq!(struck(None), ("player".to_owned(), Some(9), None));
    assert_eq!(hears(Source::Fall), ("fall".to_owned(), None, None));
    let died = News::Died {
        harm: Some(harm),
        by: Some(by),
    };
    let died = news_event(1, died, (&names, &bodies, Some(&items)));
    assert!(matches!(
        died,
        Some(Event::HarmsDied(HarmsDiedEvent { by: Some(9), .. }))
    ));
}
