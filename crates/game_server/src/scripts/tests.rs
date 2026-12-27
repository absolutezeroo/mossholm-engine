use game_persistence::PlayerSession;
use game_protocol::PlayerId;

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

#[test]
fn what_a_player_did_before_leaving_is_heard_before_its_leaving() {
    let mut app = App::new();
    app.init_resource::<Heard>()
        .init_resource::<FrameEdits>()
        .add_observer(went);
    let player = PlayerId::FIRST;
    let session = PlayerSession::FIRST;
    let entity = app
        .world_mut()
        .spawn(SessionPlayer { player, session })
        .id();
    app.world_mut().resource_mut::<FrameEdits>().did(Deed {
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
            [Happened::Did(_), Happened::Came(Event::PlayersLeft(_))]
        ),
        "{heard:?}"
    );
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
