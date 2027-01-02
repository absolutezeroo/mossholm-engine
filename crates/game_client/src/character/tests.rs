use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy::tasks::{IoTaskPool, TaskPool};
use game_content::animations::BodySlot;
use game_content::pack::ENGINE_PACK_ID;
use game_content::test_support::GAME_PACK_ID;

use super::*;
use crate::content::{ItemsInHand, default_content_dir, load_player_characters};

/// A content folder of its own, removed with it: the shipped packs with nothing but what draws a
/// player, beside those a test writes.
pub(crate) struct Packs(pub PathBuf);

impl Packs {
    /// `name` tells the folders of two tests apart.
    pub fn shipped(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("game_client_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let packs = Self(dir);
        for file in [
            format!("{ENGINE_PACK_ID}/pack.ron"),
            format!("{GAME_PACK_ID}/pack.ron"),
            format!("{GAME_PACK_ID}/player/characters"),
            format!("{GAME_PACK_ID}/assets/skins"),
            format!("{GAME_PACK_ID}/assets/models/player"),
            format!("{GAME_PACK_ID}/assets/animations"),
        ] {
            copy(&default_content_dir().join(&file), &packs.0.join(&file));
        }
        packs
    }

    /// The file `path`, from this folder.
    pub fn write(&self, path: &str, contents: impl AsRef<[u8]>) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    /// A pack made for the shipped game.
    pub fn add_on(&self, id: &str) {
        self.write(
            &format!("{id}/pack.ron"),
            format!(
                r#"(id: "{id}", version: "1.0.0", api_version: 1,
                    depends: [(id: "{GAME_PACK_ID}", version: "*")])"#
            ),
        );
    }
}

impl Drop for Packs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        for entry in std::fs::read_dir(from).unwrap() {
            let name = entry.unwrap().file_name();
            copy(&from.join(&name), &to.join(&name));
        }
    } else {
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from, to).unwrap();
    }
}

fn set(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|&id| id.to_owned()).collect()
}

/// A client that knows `known`, and reads the rest from `content`.
fn client(known: PlayerCharacters, content: Option<&Path>) -> App {
    IoTaskPool::get_or_init(TaskPool::new);
    let mut app = App::new();
    app.insert_resource(PlayerSkins(known.first.clone()))
        .insert_resource(KnownCharacters(known))
        .init_resource::<held::ItemLooks>()
        .init_resource::<reload::Reading>()
        .add_systems(
            Update,
            (
                follow_the_worlds_game.run_if(resource_exists_and_changed::<ServerPacks>),
                reload::take_again,
            )
                .chain(),
        );
    if let Some(content) = content {
        app.insert_resource(ContentDir(content.to_owned()));
    }
    app
}

/// Enters a world that plays with `packs`; what players are drawn from, once all is read.
fn enter(app: &mut App, packs: &[&str]) -> PlayerCharacter {
    app.insert_resource(ServerPacks(set(packs)));
    app.update();
    let started = Instant::now();
    while app.world().resource::<reload::Reading>().is_reading() {
        assert!(started.elapsed() < Duration::from_secs(20), "never read");
        std::thread::yield_now();
        app.update();
    }
    app.world().resource::<PlayerSkins>().0.clone()
}

/// With several games installed, players are drawn as the world's game says; a game built on
/// another before that other; one this client has not changes nothing.
#[test]
fn players_are_drawn_as_the_worlds_game_says() {
    let shipped = load_player_characters(&default_content_dir())
        .unwrap()
        .first;
    let of = |pack: &str, packs: &[&str]| PlayerCharacter {
        pack: pack.to_owned(),
        packs: set(packs),
        ..shipped.clone()
    };
    let known = PlayerCharacters {
        first: of("deluxe", &["deluxe", "survival"]),
        others: vec![of("creative", &["creative"]), of("survival", &["survival"])],
        items: ItemsInHand::default(),
        installed: set(&["creative", "deluxe", "survival"]),
    };
    let mut app = client(known, None);
    app.update();
    assert_eq!(app.world().resource::<PlayerSkins>().0.pack, "deluxe");
    let worlds: [(&[&str], &str); 4] = [
        (&["survival"], "survival"),
        (&["elsewhere"], "survival"),
        (&["creative"], "creative"),
        (&["deluxe", "survival"], "deluxe"),
    ];
    for (world, drawn) in worlds {
        assert_eq!(enter(&mut app, world).pack, drawn, "{world:?}");
    }
}

/// What a pack brings to a player is seen in the worlds that play with it alone. Two that cannot go
/// together stop neither the game, nor the world that has both: its players are drawn without them.
#[test]
fn only_the_worlds_packs_change_its_players() {
    let packs = Packs::shipped("worlds_packs");
    for id in ["calm", "restless"] {
        packs.add_on(id);
        packs.write(
            &format!("{id}/assets/animations/player.ron"),
            format!(r#"(character: "{GAME_PACK_ID}:player", body: {{ idle: (clip: "{id}") }})"#),
        );
    }
    let known = load_player_characters(&packs.0).unwrap();
    let own = known.first.packs.clone();
    assert_eq!(own, set(&[ENGINE_PACK_ID, GAME_PACK_ID]));
    let mut app = client(known, Some(&packs.0));
    let idle =
        |character: &PlayerCharacter| character.animations.body[&BodySlot::Idle].clip.clip.clone();
    let game = [ENGINE_PACK_ID, GAME_PACK_ID];
    let with = |more: &[&'static str]| [&game[..], more].concat();

    assert_eq!(idle(&enter(&mut app, &game)), "idle");
    let calm = enter(&mut app, &with(&["calm", "not_installed"]));
    assert_eq!(idle(&calm), "calm");
    assert_eq!(calm.packs, set(&with(&["calm"])));
    assert_eq!(idle(&enter(&mut app, &with(&["restless"]))), "restless");
    let both = enter(&mut app, &with(&["calm", "restless"]));
    assert_eq!((idle(&both), &both.packs), ("idle".to_owned(), &own));
    assert_eq!(idle(&enter(&mut app, &with(&["calm"]))), "calm");
    // A world whose game this client has not: its own game's players, and nothing of the last world's.
    let elsewhere = enter(&mut app, &["elsewhere"]);
    assert_eq!(
        (idle(&elsewhere), &elsewhere.packs),
        ("idle".to_owned(), &own)
    );
    assert_eq!(idle(&enter(&mut app, &with(&["calm"]))), "calm");
    assert_eq!(idle(&enter(&mut app, &game)), "idle");
}

/// A world's packs add layers to the skin of its players, drawn from their own images, and parts; in a
/// world without them there are none. An image of another size, or a model that is not there, keeps the
/// game's own character.
#[test]
fn a_worlds_packs_dress_its_players() {
    let packs = Packs::shipped("wardrobes");
    let hair = |image: &str| {
        format!(
            r#"(character: "{GAME_PACK_ID}:player", layers: {{
                "hair/tail": (category: "hair", shape: "slim", image: "{image}"),
            }})"#
        )
    };
    let long = std::fs::read(
        default_content_dir()
            .join(GAME_PACK_ID)
            .join("assets/skins/slim/hair/long.png"),
    )
    .unwrap();
    for id in ["barber", "faulty"] {
        packs.add_on(id);
        packs.write(
            &format!("{id}/player/wardrobes/player.ron"),
            hair("assets/skins/tail.png"),
        );
    }
    for id in ["winged", "clipped"] {
        packs.add_on(id);
        packs.write(
            &format!("{id}/player/wardrobes/player.ron"),
            format!(
                r#"(character: "{GAME_PACK_ID}:player", parts: {{
                    "wings": (slot: "back", model: "assets/models/wings.glb", attach: "back_slot"),
                }})"#
            ),
        );
    }
    packs.write("winged/assets/models/wings.glb", "");
    packs.add_on("broad");
    packs.write(
        "broad/player/wardrobes/player.ron",
        format!(
            r#"(character: "{GAME_PACK_ID}:player",
                shapes: {{"giant": (model: "assets/models/giant.glb", layout: (256, 128), overlays: [],
                    body: {{"base": "broad:body"}})}},
                layers: {{"body": (category: "base", shape: "broad:giant", image: "assets/skins/body.png")}})"#
        ),
    );
    packs.write("broad/assets/models/giant.glb", "");
    packs.write("broad/assets/skins/body.png", long.clone());
    packs.write("barber/assets/skins/tail.png", long);
    let mut small = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(2, 2)
        .write_to(&mut small, image::ImageFormat::Png)
        .unwrap();
    packs.write("faulty/assets/skins/tail.png", small.into_inner());

    let mut app = client(load_player_characters(&packs.0).unwrap(), Some(&packs.0));
    let game = [ENGINE_PACK_ID, GAME_PACK_ID];
    let own = enter(&mut app, &game);
    let dressed = enter(&mut app, &[&game[..], &["barber"]].concat());
    assert_eq!(dressed.def.layers.len(), own.def.layers.len() + 1);
    assert_eq!(
        dressed.images["barber:hair/tail"].rgba,
        own.images["hair/long"].rgba
    );
    // What the shader is given holds it too.
    let data = skin::SkinData::build(&dressed.def, "slim", &dressed.images).unwrap();
    let mut look = dressed.def.defaults.clone();
    look.layers
        .insert("hair".to_owned(), "barber:hair/tail".to_owned());
    data.look_row(&dressed.def, &look).unwrap();

    let faulty = enter(&mut app, &[&game[..], &["faulty"]].concat());
    assert_eq!(faulty.def, own.def);
    // Parts too, whose model must be there.
    let winged = enter(&mut app, &[&game[..], &["winged"]].concat());
    assert_eq!(winged.def.parts["winged:wings"].attach, "back_slot");
    let clipped = enter(&mut app, &[&game[..], &["clipped"]].concat());
    assert_eq!(clipped.def, own.def);
    // And bodies, each with the layers laid out for it.
    let broad = enter(&mut app, &[&game[..], &["broad"]].concat());
    let data = skin::SkinData::build(&broad.def, "broad:giant", &broad.images).unwrap();
    assert_eq!(data.layer_ids, ["broad:body"]);
    assert_eq!(enter(&mut app, &game).def, own.def);
}

/// The files asked for again while a world is entered are read again for that world.
#[test]
fn files_asked_for_again_are_read_in_the_world_entered() {
    let packs = Packs::shipped("asked_again");
    let mut known = load_player_characters(&packs.0).unwrap();
    // As if the files had changed since.
    known.first.animations.mine.clear();
    let mut app = client(known, Some(&packs.0));
    let game = [ENGINE_PACK_ID, GAME_PACK_ID];
    app.world_mut().resource_mut::<reload::Reading>().start(
        packs.0.clone(),
        GAME_PACK_ID.to_owned(),
        set(&game),
        true,
    );
    let read = enter(&mut app, &game);
    assert!(!read.animations.mine.is_empty());
    let known = &app.world().resource::<KnownCharacters>().0;
    assert!(!known.first.animations.mine.is_empty());
}
