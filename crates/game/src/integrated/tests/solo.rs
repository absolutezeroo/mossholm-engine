//! The menus' loop through the Solo adapter: worlds listed, played, played again and deleted, the
//! failures told on the title, and a world missing content.

use std::time::Instant;

use bevy::prelude::*;
use game_client::ClientCorePlugin;

use super::{DEADLINE, TempWorlds, take_server, update_until};
use crate::contents::Contents;
use crate::integrated::ServerSlot;

/// What the player was told.
#[derive(Resource, Default)]
struct Told(Vec<game_client::PlayerMessage>);

fn shipped_contents() -> Contents {
    Contents::new(std::path::PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content"
    )))
}

/// The whole loop the menus drive, through the Solo adapter: an empty
/// folder lists no world, Create makes one that lists with its display name, Play starts it
/// and plays, leaving saves it
/// and returns to the title, Play again plays the same world (reopened: it was closed and
/// unlocked), and Delete removes it from the disk and the list. The screens' buttons only
/// trigger these `SoloRequest`s.
#[test]
fn the_solo_adapter_lists_plays_twice_and_deletes_a_world() {
    let worlds = TempWorlds::new("title");
    let worlds_dir = worlds.0.display().to_string();
    let mut client = App::new();
    client
        .add_plugins((
            MinimalPlugins,
            ClientCorePlugin,
            crate::integrated::plugin,
            crate::solo::plugin,
        ))
        .init_resource::<Assets<Mesh>>()
        .insert_resource(game_client::SoloAvailable)
        .insert_resource(crate::solo::SoloWorld {
            config: Box::new(move || {
                let env = |name: &str| match name {
                    "VOXEL_SPAWN_PREGEN_RADIUS" => Some("1".to_owned()),
                    "VOXEL_WORLDS_DIR" => Some(worlds_dir.clone()),
                    _ => None,
                };
                Ok(game_server::ServerConfig::from_env(&env)?.config)
            }),
            contents: shipped_contents(),
            worlds_dir: worlds.0.clone(),
        });
    client.finish();
    client.cleanup();
    let state = |app: &App| *app.world().resource::<State<game_client::AppState>>().get();
    let in_game = |app: &mut App| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    };
    let listed = |app: &mut App| {
        let list = app.world().resource::<game_client::WorldList>();
        (list.loaded && !list.busy).then(|| list.worlds.clone())
    };
    client.update();
    assert_eq!(state(&client), game_client::AppState::Title);
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Refresh);
    update_until(&mut client, |app| listed(app).is_some());
    assert!(listed(&mut client).unwrap().is_empty());
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Create {
            name: "Mon Monde".to_owned(),
            seed: Some(7),
            allow_cheats: false,
            mode: None,
            on_death: None,
            game: None,
            packs: Vec::new(),
        });
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| !worlds.is_empty())
    });
    let worlds_listed = listed(&mut client).unwrap();
    let id = worlds_listed[0].id.clone();
    assert_eq!(id, "mon-monde");
    assert_eq!(worlds_listed.len(), 1);
    assert_eq!(worlds_listed[0].name, "Mon Monde");
    assert_eq!(worlds_listed[0].status, game_client::WorldStatus::Ready);

    for round in 0..2 {
        client
            .world_mut()
            .trigger(game_client::SoloRequest::Play(id.clone()));
        update_until(&mut client, in_game);
        client.world_mut().trigger(game_client::LeaveSession);
        update_until(&mut client, |app| {
            state(app) == game_client::AppState::Title
        });
        assert!(
            !client
                .world()
                .contains_resource::<game_client::MenuNotice>(),
            "round {round}"
        );
        assert!(take_server(&mut client).is_none(), "round {round}");
    }
    client
        .world()
        .resource::<crate::integrated::ServerSlots>()
        .finish()
        .unwrap();

    client.init_resource::<Told>().add_observer(
        |tell: On<'_, '_, game_client::Tell>, mut told: ResMut<'_, Told>| {
            told.0.push(tell.event().0.clone());
        },
    );
    // Another name, then a copy of it: a world of its own, told and to be brought in sight.
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Rename {
            id: id.clone(),
            name: " Chez moi ".to_owned(),
        });
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Copy(id.clone()));
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| worlds.len() == 2)
    });
    let copied = game_client::PlayerMessage::WorldCopied {
        name: "Chez moi (2)".to_owned(),
    };
    assert_eq!(client.world().resource::<Told>().0, [copied]);
    client.world_mut().resource_mut::<Told>().0.clear();
    let two = listed(&mut client).unwrap();
    let copy = two.iter().find(|world| world.id != id).unwrap();
    assert_eq!(copy.name, "Chez moi (2)");
    assert_eq!(copy.status, game_client::WorldStatus::Ready);
    let list = client.world().resource::<game_client::WorldList>();
    assert_eq!(
        (list.made.as_ref(), list.copying, &list.error),
        (Some(&copy.id), false, &None)
    );
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Delete(id.clone()));
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| worlds.len() == 1)
    });
    assert_eq!(listed(&mut client).unwrap()[0].id, copy.id);
    // Once, by the name the player knows it by.
    let deleted = game_client::PlayerMessage::WorldDeleted {
        name: "Chez moi".to_owned(),
    };
    assert_eq!(client.world().resource::<Told>().0, [deleted]);
    assert!(
        client
            .world()
            .resource::<game_client::WorldList>()
            .error
            .is_none()
    );
    assert!(!worlds.0.join(&id).exists());
}

/// A world that cannot be made is told why, and the list read again behind it, as the screen asks for when it comes back from the form,
/// does not hide it; asked for later, it does.
#[test]
fn why_a_world_was_not_made_stays_to_be_read() {
    let worlds = TempWorlds::new("not-made");
    let mut client = solo_client(&worlds, false);
    let request = |client: &mut App, request| {
        client.world_mut().trigger(request);
    };
    let error = |client: &mut App| {
        update_until(client, |app| {
            let list = app.world().resource::<game_client::WorldList>();
            list.loaded && !list.busy
        });
        let list = client.world().resource::<game_client::WorldList>();
        (list.worlds.len(), list.error.clone())
    };
    request(
        &mut client,
        game_client::SoloRequest::Create {
            name: "Modded".to_owned(),
            seed: Some(3),
            allow_cheats: false,
            mode: None,
            on_death: None,
            game: None,
            packs: vec!["not_installed".to_owned()],
        },
    );
    request(&mut client, game_client::SoloRequest::Refresh);
    let (made, why) = error(&mut client);
    assert_eq!(made, 0);
    assert!(why.unwrap().contains("not_installed"));

    request(&mut client, game_client::SoloRequest::Refresh);
    assert_eq!(error(&mut client), (0, None));
}

/// The picture the client leaves is in the world's folder once the title is back, listed, and read when
/// it is wanted; the next world played has none of it.
#[test]
fn the_picture_of_a_world_is_kept_as_it_closes_and_read_for_its_row() {
    let worlds = TempWorlds::new("picture");
    let mut client = solo_client(&worlds, false);
    let listed = |app: &mut App| {
        let list = app.world().resource::<game_client::WorldList>();
        (list.loaded && !list.busy).then(|| list.worlds.clone())
    };
    let previews = |app: &mut App| -> Vec<Option<game_client::PreviewStamp>> {
        app.world_mut().trigger(game_client::SoloRequest::Refresh);
        update_until(app, |app| listed(app).is_some());
        let worlds = listed(app).unwrap();
        ["one", "two"]
            .into_iter()
            .map(|id| worlds.iter().find(|world| world.id == id).unwrap().preview)
            .collect()
    };
    for name in ["One", "Two"] {
        client
            .world_mut()
            .trigger(game_client::SoloRequest::Create {
                name: name.to_owned(),
                seed: Some(7),
                allow_cheats: false,
                mode: None,
                on_death: None,
                game: None,
                packs: Vec::new(),
            });
        update_until(&mut client, |app| listed(app).is_some());
    }
    assert_eq!(previews(&mut client), [None, None], "never played");

    let bytes = b"who shows it judges it".to_vec();
    for (id, picture) in [("one", Some(bytes.clone())), ("two", None)] {
        client
            .world_mut()
            .trigger(game_client::SoloRequest::Play(id.to_owned()));
        update_until(&mut client, |app| {
            app.world()
                .get_resource::<State<game_client::ClientPhase>>()
                .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
        });
        if let Some(picture) = picture {
            let world = client.world().resource::<game_client::WorldPicture>();
            world.leave(picture);
        }
        client.world_mut().trigger(game_client::LeaveSession);
        update_until(&mut client, |app| {
            *app.world().resource::<State<game_client::AppState>>().get()
                == game_client::AppState::Title
        });
        assert!(
            !client
                .world()
                .contains_resource::<game_client::WorldPicture>()
        );
        assert!(
            !client
                .world()
                .contains_resource::<game_client::MenuNotice>()
        );
    }
    let kept = std::fs::read(worlds.0.join("one").join("preview.png")).unwrap();
    assert_eq!(kept, bytes);
    let of = previews(&mut client);
    let stamp = of[0].expect("listed");
    assert_eq!(stamp.bytes, u64::try_from(bytes.len()).unwrap());
    assert_eq!(of[1], None, "not that of the world before");
    client
        .world()
        .resource::<crate::integrated::ServerSlots>()
        .finish()
        .unwrap();
}

/// A client with the Solo adapter over `worlds`, its menu screens' state added (the menus
/// themselves are windowed), on the Solo screen; `config` fails when `failing`.
fn solo_client(worlds: &TempWorlds, failing: bool) -> App {
    let worlds_dir = worlds.0.display().to_string();
    let mut client = App::new();
    client
        .add_plugins((
            MinimalPlugins,
            ClientCorePlugin,
            crate::integrated::plugin,
            crate::solo::plugin,
            crate::lan::client_plugin,
        ))
        .add_sub_state::<game_client::MenuScreen>()
        .init_resource::<Assets<Mesh>>()
        .insert_resource(game_client::SoloAvailable)
        .insert_resource(crate::solo::SoloWorld {
            config: Box::new(move || {
                anyhow::ensure!(!failing, "the server configuration is broken");
                let env = |name: &str| match name {
                    "VOXEL_SPAWN_PREGEN_RADIUS" => Some("1".to_owned()),
                    "VOXEL_WORLDS_DIR" => Some(worlds_dir.clone()),
                    _ => None,
                };
                Ok(game_server::ServerConfig::from_env(&env)?.config)
            }),
            contents: shipped_contents(),
            worlds_dir: worlds.0.clone(),
        });
    client.finish();
    client.cleanup();
    client.update();
    client
        .world_mut()
        .resource_mut::<NextState<game_client::MenuScreen>>()
        .set(game_client::MenuScreen::Solo);
    client.update();
    client
}

fn on_main_screen_with_a_notice(app: &mut App) -> bool {
    app.world()
        .get_resource::<State<game_client::MenuScreen>>()
        .is_some_and(|screen| *screen.get() == game_client::MenuScreen::Main)
        && app.world().contains_resource::<game_client::MenuNotice>()
}

/// Review of M0-6: a Play of a world deleted since the list was shown is refused and makes
/// nothing (it was made again, empty, before), and the player is back on the main screen
/// with the reason (it stayed on a greyed-out list before, its reason unseen).
#[test]
fn playing_a_deleted_world_creates_nothing_and_shows_why() {
    let worlds = TempWorlds::new("gone");
    let mut client = solo_client(&worlds, false);
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Play("gone".to_owned()));
    update_until(&mut client, on_main_screen_with_a_notice);
    let notice = client.world().resource::<game_client::MenuNotice>();
    assert!(notice.0.contains("no world"), "{notice:?}");
    assert!(!worlds.0.join("gone").exists(), "nothing made again");
}

/// Plays a world that does not exist, and waits until its server thread has failed.
fn play_until_the_thread_failed(world: &mut World) {
    let solo = world.resource::<crate::solo::SoloWorld>();
    let (config, contents) = ((solo.config)(), solo.contents.clone());
    crate::integrated::play(world, config, contents, None);
    let slots = world.resource::<crate::integrated::ServerSlots>().clone();
    let deadline = Instant::now() + DEADLINE;
    while !slots.0.lock().unwrap().iter().all(ServerSlot::is_finished) {
        assert!(Instant::now() < deadline, "the thread did not fail");
        std::thread::yield_now();
    }
}

/// Failed before: a server that failed within the frame of Play took the title to `Leaving`
/// without a session. Nothing its start had inserted was forgotten, and a game joined next on
/// the network offered to open that world to LAN and to save it.
#[test]
fn a_server_failing_in_the_frame_of_play_leaves_nothing_behind() {
    let worlds = TempWorlds::new("atonce");
    let mut client = solo_client(&worlds, false);
    client.add_systems(
        Update,
        play_until_the_thread_failed
            .run_if(run_once)
            .before(crate::integrated::connect_when_started),
    );
    update_until(&mut client, on_main_screen_with_a_notice);
    let world = client.world();
    let notice = world.resource::<game_client::MenuNotice>();
    assert!(notice.0.contains("no world"), "{notice:?}");
    assert!(!world.contains_resource::<game_client::LocalWorld>());
    assert!(!world.contains_resource::<crate::lan::LanClient>());
    assert!(!world.contains_resource::<crate::integrated::PendingConnection>());
}

#[test]
fn a_play_failing_before_its_thread_shows_why_on_the_main_screen() {
    let worlds = TempWorlds::new("brokencfg");
    let mut client = solo_client(&worlds, true);
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Play("any".to_owned()));
    update_until(&mut client, on_main_screen_with_a_notice);
    let notice = client.world().resource::<game_client::MenuNotice>();
    assert!(notice.0.contains("broken"), "{notice:?}");
    assert_eq!(
        *client
            .world()
            .resource::<State<game_client::AppState>>()
            .get(),
        game_client::AppState::Title
    );
}

/// Copies the definitions of the pack `from` into `to`, each file's text through `rewritten`: the
/// `.ron` files of every folder it has but `assets/`, however deep. No folder is named here, because
/// its files name each other: one left out, and the pack is refused.
fn copy_definitions(
    from: &std::path::Path,
    to: &std::path::Path,
    rewritten: impl Fn(String) -> String,
) {
    for folder in std::fs::read_dir(from).unwrap() {
        let folder = folder.unwrap();
        if folder.path().is_dir() && folder.file_name() != "assets" {
            copy_ron(&folder.path(), &to.join(folder.file_name()), &rewritten);
        }
    }
}

/// The `.ron` files of `from` and of the folders in it, as [`copy_definitions`] copies them.
fn copy_ron(from: &std::path::Path, to: &std::path::Path, rewritten: &impl Fn(String) -> String) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let (path, to) = {
            let entry = entry.unwrap();
            (entry.path(), to.join(entry.file_name()))
        };
        if path.is_dir() {
            copy_ron(&path, &to, rewritten);
        } else if path.extension().is_some_and(|extension| extension == "ron") {
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::write(to, rewritten(text)).unwrap();
        }
    }
}

/// The shipped content folder copied under `dir` (without its assets), plus a
/// block `mossholm_survival:zzz` of a pack the next start lacks.
fn content_with_an_extra_block(dir: &std::path::Path) -> std::path::PathBuf {
    let shipped = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let content = dir.join("content");
    let copy_pack = |id: &str| {
        let (from, to) = (shipped.join(id), content.join(id));
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(from.join("pack.ron"), to.join("pack.ron")).unwrap();
        copy_definitions(&from, &to, |text| text);
        to
    };
    copy_pack(game_content::pack::ENGINE_PACK_ID);
    // The game pack (`game_content`'s test support is not a dependency here).
    let game = copy_pack("mossholm_survival");
    std::fs::write(game.join("blocks").join("zzz.ron"), "(color: (1, 2, 3))").unwrap();
    content
}

/// ADR 0037 through the Solo adapter: a world played with a block its pack no longer has is
/// listed as missing content, with the server's token; a plain Play is refused with the
/// reason on the title and nothing written; Play with the panel's token backs the world up,
/// removes the block and plays; the world is then listed as ready.
#[test]
fn a_world_missing_content_plays_only_with_the_panels_token() {
    let worlds = TempWorlds::new("missing");
    std::fs::create_dir_all(&worlds.0).unwrap();
    let content = content_with_an_extra_block(&worlds.0);
    let extra = content.join("mossholm_survival/blocks/zzz.ron");
    let extra_text = std::fs::read_to_string(&extra).unwrap();
    let worlds_dir = worlds.0.join("worlds");
    let solo = |contents: Contents| {
        let dir = worlds_dir.display().to_string();
        crate::solo::SoloWorld {
            config: Box::new(move || {
                let env = |name: &str| match name {
                    "VOXEL_SPAWN_PREGEN_RADIUS" => Some("1".to_owned()),
                    "VOXEL_WORLDS_DIR" => Some(dir.clone()),
                    _ => None,
                };
                Ok(game_server::ServerConfig::from_env(&env)?.config)
            }),
            contents,
            worlds_dir: worlds_dir.clone(),
        }
    };
    let mut client = App::new();
    client
        .add_plugins((
            MinimalPlugins,
            ClientCorePlugin,
            crate::integrated::plugin,
            crate::solo::plugin,
        ))
        .init_resource::<Assets<Mesh>>()
        .insert_resource(game_client::SoloAvailable)
        .insert_resource(solo(Contents::new(content.clone())));
    client.finish();
    client.cleanup();
    let state = |app: &App| *app.world().resource::<State<game_client::AppState>>().get();
    let in_game = |app: &mut App| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    };
    let listed = |app: &mut App| {
        let list = app.world().resource::<game_client::WorldList>();
        (list.loaded && !list.busy).then(|| list.worlds.clone())
    };
    let play_and_leave = |client: &mut App, request: game_client::SoloRequest| {
        client.world_mut().trigger(request);
        update_until(client, in_game);
        client.world_mut().trigger(game_client::LeaveSession);
        update_until(client, |app| state(app) == game_client::AppState::Title);
        assert!(take_server(client).is_none());
    };
    client.update();
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Create {
            name: "Modded".to_owned(),
            seed: Some(3),
            allow_cheats: false,
            mode: None,
            on_death: None,
            game: None,
            packs: Vec::new(),
        });
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| !worlds.is_empty())
    });
    play_and_leave(
        &mut client,
        game_client::SoloRequest::Play("modded".to_owned()),
    );

    // The pack lost: listed as missing content.
    std::fs::remove_file(&extra).unwrap();
    client.insert_resource(solo(Contents::new(content.clone())));
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Refresh);
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| {
            matches!(
                worlds[0].status,
                game_client::WorldStatus::MissingContent(_)
            )
        })
    });
    let game_client::WorldStatus::MissingContent(missing) =
        listed(&mut client).unwrap()[0].status.clone()
    else {
        unreachable!()
    };
    assert_eq!(missing.blocks, ["mossholm_survival:zzz"]);
    let database = worlds_dir.join("modded").join("world.sqlite");
    let before = std::fs::read(&database).unwrap();

    // A plain Play: refused, the reason on the title, nothing written.
    client
        .world_mut()
        .remove_resource::<game_client::MenuNotice>();
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Play("modded".to_owned()));
    update_until(&mut client, |app| {
        state(app) == game_client::AppState::Title
            && app.world().contains_resource::<game_client::MenuNotice>()
    });
    let notice = client.world().resource::<game_client::MenuNotice>();
    assert!(notice.0.contains("mossholm_survival:zzz"), "{notice:?}");
    update_until(&mut client, |app| take_server(app).is_none());
    assert_eq!(std::fs::read(&database).unwrap(), before, "nothing written");
    assert!(!worlds_dir.join("modded").join("backups").exists());

    // The block put back while the panel was open: what is removed is judged by the packs there now,
    // so nothing is (review of ADR 0072; failed before: the block was removed from the world).
    std::fs::write(&extra, extra_text).unwrap();
    client
        .world_mut()
        .remove_resource::<game_client::MenuNotice>();
    client
        .world_mut()
        .trigger(game_client::SoloRequest::PlayRemovingMissing {
            id: "modded".to_owned(),
            token: missing.token.clone(),
        });
    update_until(&mut client, |app| {
        state(app) == game_client::AppState::Title
            && app.world().contains_resource::<game_client::MenuNotice>()
    });
    update_until(&mut client, |app| take_server(app).is_none());
    assert_eq!(std::fs::read(&database).unwrap(), before, "nothing written");
    assert!(!worlds_dir.join("modded").join("backups").exists());
    std::fs::remove_file(&extra).unwrap();

    // With the panel's token: backed up, removed, played.
    play_and_leave(
        &mut client,
        game_client::SoloRequest::PlayRemovingMissing {
            id: "modded".to_owned(),
            token: missing.token.clone(),
        },
    );
    assert_eq!(
        std::fs::read_dir(worlds_dir.join("modded").join("backups"))
            .unwrap()
            .count(),
        1
    );
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Refresh);
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| worlds[0].status == game_client::WorldStatus::Ready)
    });
    // The plain Play's refusal was told on the title: the game itself ends well.
    client
        .world()
        .resource::<crate::integrated::ServerSlots>()
        .finish()
        .unwrap();
}

/// Writes a pack `id` with one block, built on the engine pack, in the content folder `content`.
fn add_pack(content: &std::path::Path, id: &str, block: &str) {
    let blocks = content.join(id).join("blocks");
    std::fs::create_dir_all(&blocks).unwrap();
    std::fs::write(
        content.join(id).join("pack.ron"),
        format!(
            r#"(id: "{id}", version: "1.0.0", api_version: 1,
                depends: [(id: "mossholm", version: "*")])"#
        ),
    )
    .unwrap();
    std::fs::write(blocks.join(block), "(color: (9, 9, 9))").unwrap();
}

/// A second game in `content`: the shipped one's copy under the id `creative`.
fn add_game(content: &std::path::Path) {
    let (from, to) = (content.join("mossholm_survival"), content.join("creative"));
    let rename = |text: String| text.replace("mossholm_survival", "creative");
    copy_definitions(&from, &to, rename);
    let text = std::fs::read_to_string(from.join("pack.ron")).unwrap();
    std::fs::write(to.join("pack.ron"), rename(text)).unwrap();
}

/// Audit 2, MODULARITE-01 and COMPOSANTS-01b, through the Solo adapter: with two games and a
/// pack in one content folder, a world is made of the game and the packs asked for, is listed with
/// their names, and opens with them, whatever its neighbours are made of; its pack taken away, it is
/// listed as missing content, and the other world is still ready. Failed before: two games kept
/// the game from starting, and the pack was in no world.
#[test]
fn each_world_plays_with_its_own_game_and_packs() {
    let worlds = TempWorlds::new("packs");
    std::fs::create_dir_all(&worlds.0).unwrap();
    let content = content_with_an_extra_block(&worlds.0);
    add_game(&content);
    add_pack(&content, "lamps", "lamp.ron");
    let worlds_dir = worlds.0.join("worlds");
    let solo = || {
        let dir = worlds_dir.display().to_string();
        let packs = content.display().to_string();
        crate::solo::SoloWorld {
            config: Box::new(move || {
                let env = |name: &str| match name {
                    "VOXEL_SPAWN_PREGEN_RADIUS" => Some("1".to_owned()),
                    "VOXEL_WORLDS_DIR" => Some(dir.clone()),
                    "VOXEL_CONTENT_DIR" => Some(packs.clone()),
                    _ => None,
                };
                Ok(game_server::ServerConfig::from_env(&env)?.config)
            }),
            // A new one reads the folder again, as the next start of the game does.
            contents: Contents::new(content.clone()),
            worlds_dir: worlds_dir.clone(),
        }
    };
    let manifests = game_server::installed_packs(&content).unwrap();
    let mut client = App::new();
    client
        .add_plugins((
            MinimalPlugins,
            ClientCorePlugin,
            crate::integrated::plugin,
            crate::solo::plugin,
        ))
        .init_resource::<Assets<Mesh>>()
        .insert_resource(game_client::SoloAvailable)
        .insert_resource(crate::contents::installed_games(
            &manifests,
            &game_server::installed_modes(&content, &manifests),
            None,
        ))
        .insert_resource(solo());
    client.finish();
    client.cleanup();
    client.update();
    let listed = |app: &mut App| {
        let list = app.world().resource::<game_client::WorldList>();
        (list.loaded && !list.busy).then(|| list.worlds.clone())
    };
    let create = |client: &mut App, name: &str, game: &str, packs: &[&str]| {
        client
            .world_mut()
            .trigger(game_client::SoloRequest::Create {
                name: name.to_owned(),
                seed: Some(3),
                allow_cheats: false,
                mode: None,
                on_death: None,
                game: Some(game.to_owned()),
                packs: packs.iter().map(|id| (*id).to_owned()).collect(),
            });
    };
    create(&mut client, "Lit", "mossholm_survival", &["lamps"]);
    create(&mut client, "Other", "creative", &[]);
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| worlds.len() == 2)
    });
    let found = |client: &mut App, id: &str| {
        let worlds = listed(client).unwrap();
        worlds.into_iter().find(|world| world.id == id).unwrap()
    };
    let lit = found(&mut client, "lit");
    assert_eq!(lit.status, game_client::WorldStatus::Ready);
    assert_eq!(lit.packs.last().map(String::as_str), Some("Lamps"));
    let other = found(&mut client, "other");
    assert_eq!(other.status, game_client::WorldStatus::Ready);
    assert_eq!(other.packs.len(), 1, "its game alone");

    // Played once: its block table knows the pack's block.
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Play("lit".to_owned()));
    update_until(&mut client, |app| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    });
    client.world_mut().trigger(game_client::LeaveSession);
    update_until(&mut client, |app| {
        *app.world().resource::<State<game_client::AppState>>().get()
            == game_client::AppState::Title
    });
    assert!(take_server(&mut client).is_none());

    // The game started again without the pack's folder.
    std::fs::rename(content.join("lamps"), worlds.0.join("lamps")).unwrap();
    client.insert_resource(solo());
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Refresh);
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| {
            worlds
                .iter()
                .any(|world| world.id == "lit" && world.status != game_client::WorldStatus::Ready)
        })
    });
    let game_client::WorldStatus::MissingContent(missing) = found(&mut client, "lit").status else {
        panic!("{:?}", found(&mut client, "lit").status);
    };
    assert_eq!(missing.blocks, ["lamps:lamp"]);
    let other = found(&mut client, "other");
    assert_eq!(other.status, game_client::WorldStatus::Ready);

    // Put back, as the panel says to: found without starting the game again (review of ADR 0072).
    let lit_is = |app: &mut App, title: &str| {
        listed(app).is_some_and(|worlds| {
            worlds.iter().any(|world| {
                world.id == "lit"
                    && world.status == game_client::WorldStatus::Ready
                    && world.packs.last().map(String::as_str) == Some(title)
            })
        })
    };
    std::fs::rename(worlds.0.join("lamps"), content.join("lamps")).unwrap();
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Refresh);
    update_until(&mut client, |app| lit_is(app, "Lamps"));

    // Renamed by its author, the game started again: the same pack, under its name of today.
    std::fs::rename(content.join("lamps"), content.join("lights")).unwrap();
    let manifest = content.join("lights").join("pack.ron");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let text = text.replace(r#"id: "lamps","#, r#"id: "lights", former_ids: ["lamps"],"#);
    std::fs::write(&manifest, text).unwrap();
    let manifests = game_server::installed_packs(&content).unwrap();
    client.insert_resource(crate::contents::installed_games(
        &manifests,
        &game_server::installed_modes(&content, &manifests),
        None,
    ));
    client.insert_resource(solo());
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Refresh);
    update_until(&mut client, |app| lit_is(app, "Lights"));
    client
        .world()
        .resource::<crate::integrated::ServerSlots>()
        .finish()
        .unwrap();
}

/// Bodies step 9 (ADR 0055): an author changes a body's file, leaves the world and plays it again:
/// both sides move by the new values, the game not started again. A value that cannot be is told on
/// the title, at its file, and nothing starts.
#[test]
fn a_body_edited_between_two_plays_is_the_one_played() {
    let worlds = TempWorlds::new("bodies");
    std::fs::create_dir_all(&worlds.0).unwrap();
    let content_dir = content_with_an_extra_block(&worlds.0);
    let players_file = content_dir.join("mossholm_survival/bodies/player.ron");
    let worlds_dir = worlds.0.join("worlds");
    let dirs = [&worlds_dir, &content_dir].map(|dir| dir.display().to_string());
    let mut client = App::new();
    client
        .add_plugins((
            MinimalPlugins,
            ClientCorePlugin,
            crate::integrated::plugin,
            crate::solo::plugin,
        ))
        .init_resource::<Assets<Mesh>>()
        .insert_resource(game_client::SoloAvailable)
        .insert_resource(crate::solo::SoloWorld {
            contents: Contents::new(content_dir.clone()),
            config: Box::new(move || {
                let [worlds, content] = &dirs;
                let env = |name: &str| match name {
                    "VOXEL_SPAWN_PREGEN_RADIUS" => Some("1".to_owned()),
                    "VOXEL_WORLDS_DIR" => Some(worlds.clone()),
                    "VOXEL_CONTENT_DIR" => Some(content.clone()),
                    _ => None,
                };
                Ok(game_server::ServerConfig::from_env(&env)?.config)
            }),
            worlds_dir,
        });
    client.finish();
    client.cleanup();
    client.update();
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Create {
            name: "Bodies".to_owned(),
            seed: Some(7),
            allow_cheats: false,
            mode: None,
            on_death: None,
            game: None,
            packs: Vec::new(),
        });
    let idle = |app: &mut App| {
        let list = app.world().resource::<game_client::WorldList>();
        list.loaded && !list.busy
    };
    update_until(&mut client, idle);
    let id = client.world().resource::<game_client::WorldList>().worlds[0]
        .id
        .clone();
    let play = |client: &mut App| {
        client
            .world_mut()
            .trigger(game_client::SoloRequest::Play(id.clone()));
    };
    for (text, reach) in [("()", None), ("(reach: 3.0)", Some(3))] {
        std::fs::write(&players_file, text).unwrap();
        play(&mut client);
        update_until(&mut client, |app| {
            let notice = app.world().get_resource::<game_client::MenuNotice>();
            assert!(notice.is_none(), "{:?}", notice.map(|notice| &notice.0));
            app.world()
                .get_resource::<State<game_client::ClientPhase>>()
                .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
        });
        let players = client.world().resource::<game_sim::Bodies>().of(None);
        let wanted = reach.map_or(game_sim::BodyMotion::DEFAULT.reach, |blocks| {
            blocks * game_voxel::SUB_BLOCK_UNITS
        });
        assert_eq!(players.reach, wanted, "{text}");
        client.world_mut().trigger(game_client::LeaveSession);
        update_until(&mut client, |app| {
            *app.world().resource::<State<game_client::AppState>>().get()
                == game_client::AppState::Title
        });
        assert!(take_server(&mut client).is_none(), "{text}");
    }
    std::fs::write(&players_file, "(height: 1, eyes: 2)").unwrap();
    play(&mut client);
    update_until(&mut client, |app| {
        app.world().contains_resource::<game_client::MenuNotice>()
    });
    let notice = &client.world().resource::<game_client::MenuNotice>().0;
    assert!(notice.contains("player.ron"), "{notice}");
    client
        .world()
        .resource::<crate::integrated::ServerSlots>()
        .finish()
        .unwrap();
}
