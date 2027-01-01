use std::collections::BTreeMap;

use bevy::mesh::MeshTag;
use game_content::item_looks::ItemLook;
use game_sim::Bodies;

use super::super::material::CharacterMaterials;
use super::*;
use crate::content::{default_content_dir, load_block_textures, load_player_characters};
use crate::net::players::Character;
use crate::shading::ShadingSettings;

/// This client's player in the shipped world, its hand empty, and the bone it holds with.
fn world() -> (App, Entity) {
    let shipped = game_content::test_support::shipped();
    let looks = load_player_characters(&default_content_dir())
        .unwrap()
        .items;
    let textures = load_block_textures(&default_content_dir()).unwrap();
    let appearances = Appearances::new(textures.pack.resolve(&shipped.registry).blocks);
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<StandardMaterial>>()
        .init_resource::<Assets<CharacterMaterial>>()
        .init_resource::<CharacterMaterials>()
        .init_resource::<ShadingSettings>()
        .init_resource::<Bodies>()
        .init_resource::<LocalHand>()
        .insert_resource(textures.pixels())
        .insert_resource(appearances)
        .insert_resource(Blocks(shipped.registry))
        .insert_resource(Items(shipped.items))
        .init_resource::<Drawn>()
        .insert_resource(ItemLooks(looks))
        .add_systems(Update, (forget_items, hold_items).chain());
    super::super::light::plugin(&mut app);
    let character = app
        .world_mut()
        .spawn((Character, LocalPlayer, GlobalTransform::default()))
        .id();
    let bone = player(&mut app, character);
    settle(&mut app);
    (app, bone)
}

/// Until hands hold again.
fn settle(app: &mut App) {
    for _ in 0..=EMPTIED_FRAMES {
        app.update();
    }
}

/// The model of `character`; its hand.
fn player(app: &mut App, character: Entity) -> Entity {
    let world = app.world_mut();
    let model = world.spawn((CharacterModel, ChildOf(character))).id();
    let bone = world.spawn((Transform::default(), ChildOf(model))).id();
    let bones = KeyBones {
        hand: Some(bone),
        ..default()
    };
    world.entity_mut(model).insert(bones);
    bone
}

fn item(app: &App, which: impl Fn(&game_content::items::ItemType) -> bool) -> ItemTypeId {
    let items = app.world().resource::<Items>();
    let (id, _) = items.iter().find(|(_, item)| which(item)).unwrap();
    id
}

fn hold(app: &mut App, item: Option<ItemTypeId>) {
    app.world_mut().resource_mut::<LocalHand>().item = item;
    app.update();
}

/// What hangs from `bone`: at most one thing, lit, whose tag says so.
fn in_hand(app: &App, bone: Entity) -> Option<Handle<Mesh>> {
    let world = app.world();
    let children = world.get::<Children>(bone).map(|children| &children[..]);
    match children.unwrap_or_default() {
        [] => None,
        [child] => {
            let drawn = world.entity(*child);
            assert!(drawn.contains::<MeshMaterial3d<CharacterMaterial>>());
            assert!(drawn.contains::<MeshTag>(), "it is lit as its player");
            Some(drawn.get::<Mesh3d>().unwrap().0.clone())
        }
        more => panic!("{more:?}"),
    }
}

/// A tool, a block, nothing, and an item the world has not: the hand holds the one it says.
#[test]
fn a_hand_holds_what_it_says_and_nothing_else() {
    let (mut app, bone) = world();
    app.update();
    assert_eq!(in_hand(&app, bone), None);
    let tool = item(&app, |item| !item.tools.is_empty());
    let block = item(&app, |item| item.places.is_some());
    hold(&mut app, Some(tool));
    let first = in_hand(&app, bone).unwrap();
    hold(&mut app, Some(block));
    let second = in_hand(&app, bone).unwrap();
    assert_ne!(first, second);
    hold(&mut app, Some(ItemTypeId(u16::MAX)));
    assert_eq!(in_hand(&app, bone), None);
    hold(&mut app, Some(tool));
    assert_eq!(in_hand(&app, bone), Some(first), "built once");
    hold(&mut app, None);
    assert_eq!(in_hand(&app, bone), None);
}

/// One that is improved has its own picture when its look says one; a look that says none is as before.
#[test]
fn an_improved_item_is_held_as_its_look_says() {
    let (mut app, bone) = world();
    let tool = item(&app, |item| !item.tools.is_empty());
    let name = app.world().resource::<Items>().get(tool).unwrap();
    let name = name.name.clone();
    hold(&mut app, Some(tool));
    let plain = in_hand(&app, bone).unwrap();
    let improve = |app: &mut App, improved| {
        app.world_mut().resource_mut::<LocalHand>().improved = improved;
        app.update();
    };
    improve(&mut app, true);
    assert_eq!(in_hand(&app, bone), Some(plain));

    let other = {
        let looks = &app.world().resource::<ItemLooks>().0;
        let own = looks.looks[&name].pictures().next().unwrap().to_owned();
        looks.pictures.keys().find(|path| **path != own).cloned()
    };
    let mut looks = app.world_mut().resource_mut::<ItemLooks>();
    looks.0.looks.get_mut(&name).unwrap().improved = other;
    settle(&mut app);
    let improved = in_hand(&app, bone).unwrap();
    improve(&mut app, false);
    let plain = in_hand(&app, bone).unwrap();
    assert_ne!(improved, plain);
    improve(&mut app, true);
    assert_eq!(in_hand(&app, bone), Some(improved));
}

/// Drawn, it goes through its pictures; let go, it is as it was.
#[test]
fn an_item_that_is_drawn_changes_with_its_power() {
    let (mut app, bone) = world();
    let bow = item(&app, |item| item.name == "mossholm_survival:bow");
    app.insert_resource(Tick(1000));
    hold(&mut app, Some(bow));
    let still = in_hand(&app, bone).unwrap();
    let mut drawn = Vec::new();
    for ticks in [0, 20, 60] {
        app.insert_resource(Consuming::drawing(bow, Tick(1000 - ticks)));
        app.update();
        drawn.push(in_hand(&app, bone).unwrap());
    }
    drawn.push(still.clone());
    let different: HashSet<_> = drawn.iter().map(Handle::id).collect();
    assert_eq!(different.len(), 4, "{drawn:?}");
    app.insert_resource(Consuming::default());
    app.update();
    assert_eq!(in_hand(&app, bone), Some(still));
}

/// Two hands with one item share its mesh and its material.
#[test]
fn an_item_is_built_once_for_every_hand() {
    let (mut app, bone) = world();
    let other = app
        .world_mut()
        .spawn((Character, LocalPlayer, GlobalTransform::default()))
        .id();
    let other = player(&mut app, other);
    let tool = item(&app, |item| !item.tools.is_empty());
    hold(&mut app, Some(tool));
    assert_eq!(in_hand(&app, bone), in_hand(&app, other));
    assert_eq!(app.world().resource::<Assets<CharacterMaterial>>().len(), 1);
}

/// The packs' files read again, and another world: the hand is drawn anew, and what was built before
/// is let go.
#[test]
fn looks_read_again_are_drawn_and_the_old_ones_let_go() {
    let (mut app, bone) = world();
    let tool = item(&app, |item| !item.tools.is_empty());
    hold(&mut app, Some(tool));
    let first = in_hand(&app, bone).unwrap();
    app.world_mut().resource_mut::<ItemLooks>().set_changed();
    app.update();
    assert_eq!(
        in_hand(&app, bone),
        None,
        "until its file can be read again"
    );
    settle(&mut app);
    let second = in_hand(&app, bone).unwrap();
    assert_ne!(first, second);
    let kept = app.world().resource::<CharacterMaterials>();
    assert_eq!(kept.materials().count(), 1);

    // Its look taken away: nothing says how it is drawn.
    app.world_mut().resource_mut::<ItemLooks>().0.looks.clear();
    settle(&mut app);
    assert_eq!(in_hand(&app, bone), None);
    app.world_mut().remove_resource::<Items>();
    app.update();
    let kept = app.world().resource::<CharacterMaterials>();
    assert_eq!(kept.materials().count(), 0);
}

/// A pack's model once spawned: lit as its player, without the camera and the light its editor left
/// in it; its material goes with the others.
#[test]
fn a_model_is_lit_and_brings_nothing_but_shapes() {
    let (mut app, bone) = world();
    let source = app
        .world_mut()
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial::default());
    let character = {
        let mut players = app.world_mut().query_filtered::<Entity, With<Character>>();
        players.single(app.world()).unwrap()
    };
    let world = app.world_mut();
    let item = world.spawn((Transform::default(), ChildOf(bone))).id();
    let shape = (Mesh3d::default(), MeshMaterial3d(source), ChildOf(item));
    let shape = world.spawn(shape).id();
    let others = [
        world.spawn((Camera3d::default(), ChildOf(item))).id(),
        world.spawn((PointLight::default(), ChildOf(shape))).id(),
    ];
    world
        .run_system_cached_with(light_model, (item, character))
        .unwrap();
    app.update();
    let world = app.world();
    assert!(world.entity(shape).contains::<MeshTag>());
    assert!(
        world
            .get::<MeshMaterial3d<StandardMaterial>>(shape)
            .is_none()
    );
    assert!(
        world
            .get::<MeshMaterial3d<CharacterMaterial>>(shape)
            .is_some()
    );
    for other in others {
        assert!(!world.entity(other).contains::<Camera>());
        assert!(!world.entity(other).contains::<PointLight>());
    }
    let kept = |app: &App| {
        app.world()
            .resource::<CharacterMaterials>()
            .materials()
            .count()
    };
    assert_eq!(kept(&app), 1);
    app.world_mut().resource_mut::<ItemLooks>().set_changed();
    app.update();
    assert_eq!(kept(&app), 0);
}

/// Every item of the game is seen in the hand: its pack's look, or the block it places.
#[test]
fn every_shipped_item_is_drawn() {
    let (mut app, bone) = world();
    let items = app.world().resource::<Items>().clone();
    for (id, item) in items.iter() {
        hold(&mut app, Some(id));
        assert!(in_hand(&app, bone).is_some(), "{}", item.name);
    }
}

/// Seen from its eyes, then from outside, the same block in the same hand is held as each view has it, and
/// built once.
#[test]
fn an_item_is_held_another_way_in_first_person() {
    let (mut app, bone) = world();
    let camera = app.world_mut().spawn(OrbitCamera::default()).id();
    let block = item(&app, |item| item.places.is_some());
    hold(&mut app, Some(block));
    let mesh = in_hand(&app, bone);
    let held = |app: &App| {
        let child = app.world().get::<Children>(bone).unwrap()[0];
        *app.world().get::<Transform>(child).unwrap()
    };
    let places = Places::new(None, BLOCK);
    assert_ne!(places.hand, places.first_person);
    assert_eq!(held(&app), places.hand);
    for (eyes, wanted) in [
        (Some(Vec3::Y), places.first_person),
        (None, places.hand),
        (Some(Vec3::Y), places.first_person),
    ] {
        let mut seen = app.world_mut().get_mut::<OrbitCamera>(camera).unwrap();
        seen.see_from(eyes);
        app.update();
        assert_eq!(held(&app), wanted);
        assert_eq!(in_hand(&app, bone), mesh);
    }
    // Another item, taken while in first person.
    let tool = item(&app, |item| !item.tools.is_empty());
    hold(&mut app, Some(tool));
    assert_eq!(held(&app), Places::new(None, UPRIGHT).first_person);
}

/// In first person: what its file says there, then what it says of the hand, then what its kind has.
#[test]
fn the_first_person_falls_back_on_the_hand() {
    let look = ItemLook {
        drawn: game_content::item_looks::ItemDrawn::Block,
        by_power: Vec::new(),
        improved: None,
        hand: HandPlace {
            offset: Some([0.0, 1.0, 0.0]),
            size: Some(2.0),
            turn: None,
        },
        first_person: HandPlace {
            size: Some(0.5),
            ..HandPlace::default()
        },
        icon: game_content::item_looks::IconPlace::default(),
        ground: game_content::lying_looks::LyingLook::default(),
        words: None,
        name_color: None,
        breaks: None,
        light: None,
        worn: game_content::skins::WornLook::default(),
        worn_improved: None,
        file: String::new(),
    };
    let places = Places::new(Some(&look), BLOCK);
    assert_eq!(places.hand.scale, Vec3::splat(2.0));
    assert_eq!(places.first_person.scale, Vec3::splat(0.5));
    assert_eq!(places.first_person.translation, Vec3::Y);
    let own = Places::new(None, BLOCK).first_person;
    assert_eq!(places.first_person.rotation, own.rotation);
}

/// A block was shown its top to its player, a side up: held still, it is the right way up on the screen,
/// and so are the tools, whose head is ahead of their grip.
#[test]
fn a_held_item_is_the_right_way_up_from_its_eyes() {
    let hand = super::super::carrying_hand();
    let block = hand * place(HandPlace::default(), BLOCK[1]).rotation;
    assert!((block * Vec3::Y).y > 0.95, "{}", block * Vec3::Y);
    let tool = hand * place(HandPlace::default(), UPRIGHT[1]).rotation;
    let head = tool * Vec3::Y;
    assert!(head.y > 0.5 && head.z < 0.0, "{head}");
}

/// How it is held: what its file says over what its kind has.
#[test]
fn a_look_changes_only_what_it_says_of_the_hand() {
    let said = HandPlace {
        size: Some(2.0),
        ..HandPlace::default()
    };
    let held = place(said, UPRIGHT[0]);
    assert_eq!(held.scale, Vec3::splat(2.0));
    // Head up becomes forward, and the edge down.
    assert!(held.rotation.mul_vec3(Vec3::Y).distance(Vec3::NEG_Z) < 1e-6);
    assert!(held.rotation.mul_vec3(Vec3::NEG_Z).distance(Vec3::NEG_Y) < 1e-6);
    let looks: BTreeMap<String, ItemLook> = load_player_characters(&default_content_dir())
        .unwrap()
        .items
        .looks;
    assert!(!looks.is_empty());
}
