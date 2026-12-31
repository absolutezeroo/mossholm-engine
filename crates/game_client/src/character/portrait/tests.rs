use std::collections::{BTreeMap, BTreeSet};

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::render::render_resource::Face;

use super::super::looks::LookTable;
use super::super::skin::{LookRow, SkinData};
use super::super::skin_material::{SkinExtension, SkinInfo};
use super::*;
use crate::content::{default_content_dir, load_player_skins};

const SIZE: UVec2 = UVec2::new(40, 80);

/// The four corners of a side of a box from `low` to `high`, seen from `towards` (-1 or 1) along Z, the way
/// round a model has them.
fn side(low: Vec3, high: Vec3, towards: f32) -> [Vec3; 4] {
    let z = if towards > 0.0 { high.z } else { low.z };
    let corners = [
        Vec3::new(low.x, low.y, z),
        Vec3::new(high.x, low.y, z),
        Vec3::new(high.x, high.y, z),
        Vec3::new(low.x, high.y, z),
    ];
    if towards > 0.0 {
        corners
    } else {
        let [a, b, c, d] = corners;
        [b, a, d, c]
    }
}

fn painted(corners: [Vec3; 4], colour: LinearRgba, culled: Option<Face>) -> Piece<'static> {
    let [a, b, c, d] = corners.map(|at| (at, Vec2::splat(0.5)));
    Piece {
        triangles: vec![[a, b, c], [a, c, d]],
        culled,
        paint: Paint::Texture {
            colour: colour.to_vec4(),
            texture: None,
            alpha: AlphaMode::Opaque,
        },
    }
}

/// Someone whose face is red and whose back is blue: models face -Z.
fn someone() -> Vec<Piece<'static>> {
    let (low, high) = (Vec3::new(-0.3, 0.0, -0.1), Vec3::new(0.3, 1.8, 0.1));
    vec![
        painted(side(low, high, -1.0), LinearRgba::RED, Some(Face::Back)),
        painted(side(low, high, 1.0), LinearRgba::BLUE, Some(Face::Back)),
    ]
}

fn seen(pieces: &[Piece<'_>], turn: f32) -> Vec<[u8; 4]> {
    let pixels = draw(pieces, turn, SIZE, &ShadingLook::default());
    assert_eq!(pixels.len(), (SIZE.x * SIZE.y * 4) as usize);
    pixels.as_chunks::<4>().0.to_vec()
}

fn at(pixels: &[[u8; 4]], x: u32, y: u32) -> [u8; 4] {
    pixels[(y * SIZE.x + x) as usize]
}

/// It faces the one who looks, shows its back when turned round, and never both.
#[test]
fn it_faces_the_one_who_looks() {
    let middle = |turn: f32| at(&seen(&someone(), turn), SIZE.x / 2, SIZE.y / 2);
    let [red, _, blue, there] = middle(0.0);
    assert!(red > 100 && blue == 0 && there == 255);
    let [red, _, blue, there] = middle(PI);
    assert!(blue > 100 && red == 0 && there == 255);
}

/// More turned is turned to the right of the screen: what is in front goes that way.
#[test]
fn it_turns_to_the_right() {
    let mut pieces = someone();
    // Its nose, far before its face.
    let nose = side(
        Vec3::new(-0.05, 0.85, -0.6),
        Vec3::new(0.05, 0.95, -0.5),
        -1.0,
    );
    pieces.push(painted(nose, LinearRgba::GREEN, None));
    let place = |turn: f32| {
        let pixels = seen(&pieces, turn);
        let green = |pixel: &usize| pixels[*pixel][1] > 100;
        let across: Vec<usize> = (0..pixels.len())
            .filter(green)
            .map(|pixel| pixel % SIZE.x as usize)
            .collect();
        assert!(!across.is_empty(), "{turn}");
        across.iter().sum::<usize>() / across.len()
    };
    let (left, middle, right) = (place(-0.6), place(0.0), place(0.6));
    assert!(left < middle && middle < right, "{left} {middle} {right}");
}

/// It is whole in its picture whichever way it is turned, as large each time, and nothing is drawn round it.
#[test]
fn it_is_whole_whichever_way_it_is_turned() {
    let pieces = someone();
    let mut heights = Vec::new();
    for step in 0_u8..8 {
        let pixels = seen(&pieces, f32::from(step) * PI / 4.0);
        let is_there = |x: u32, y: u32| at(&pixels, x, y)[3] > 0;
        for (x, y) in [(0, 0), (SIZE.x - 1, 0), (0, SIZE.y - 1)] {
            assert!(!is_there(x, y), "{step}");
        }
        let rows = (0..SIZE.y).filter(|&y| (0..SIZE.x).any(|x| is_there(x, y)));
        heights.push(rows.count());
    }
    // From the side, its two sheets are only lines.
    let turned: Vec<_> = (heights.iter().enumerate())
        .filter(|(step, _)| step % 4 != 2)
        .map(|(_, &height)| height)
        .collect();
    let (least, most) = (turned.iter().min(), turned.iter().max());
    assert!(most.unwrap() - least.unwrap() <= 4, "{heights:?}");
}

#[test]
fn nothing_to_draw_is_an_empty_picture() {
    assert!(seen(&[], 0.0).iter().all(|pixel| pixel[3] == 0));
}

/// A picture has the pixels of its place, but a very large one; a node not shown has none.
#[test]
fn a_picture_is_as_large_as_its_place() {
    assert_eq!(size_of(Vec2::new(128.0, 240.0)), Some(UVec2::new(128, 240)));
    assert_eq!(
        size_of(Vec2::new(640.0, 1280.0)),
        Some(UVec2::new(160, 320))
    );
    assert_eq!(size_of(Vec2::ZERO), None);
    assert_eq!(size_of(Vec2::new(100.0, 0.0)), None);
}

/// A triangle on the ground, its texture read at `uv`.
fn mesh(uv: Vec2) -> Mesh {
    let corners = vec![[-0.3, 0.0, 0.0], [0.0, 1.8, 0.0], [0.3, 0.0, 0.0]];
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, corners)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![uv.to_array(); 3])
    .with_inserted_indices(Indices::U32(vec![0, 1, 2]))
}

/// A corner goes where the joints it follows are, each by its weight.
#[test]
fn a_corner_follows_its_joints() {
    let mesh = mesh(Vec2::ZERO)
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(vec![[0, 1, 0, 0]; 3]),
        )
        .with_inserted_attribute(
            Mesh::ATTRIBUTE_JOINT_WEIGHT,
            vec![
                [1.0, 0.0, 0.0, 0.0],
                [0.5, 0.5, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
            ],
        );
    let joints = [Affine3A::IDENTITY, Affine3A::from_translation(Vec3::Z)];
    let elsewhere = Affine3A::from_translation(Vec3::X * 9.0);
    let moved = triangles(&mesh, elsewhere, Some(&joints)).unwrap();
    assert_eq!(moved[0].map(|(at, _)| at.z), [0.0, 0.5, 1.0]);
    // Without joints, all of it goes with its node.
    let moved = triangles(&mesh, elsewhere, None).unwrap();
    assert_eq!(moved[0].map(|(at, _)| at.x), [8.7, 9.0, 9.3]);
}

/// A place of the skin that `row` covers.
fn covered(data: &SkinData, row: &LookRow) -> Vec2 {
    let (width, height) = data.layout;
    let mut texels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let (x, y) = texels
        .find(|&(x, y)| data.texel(row, x, y).is_some())
        .unwrap();
    let place = |at: u16, side: u16| (f32::from(at) + 0.5) / f32::from(side);
    Vec2::new(place(x, width), place(y, height))
}

/// This client's player with a body of two meshes, one of them an overlay its look hides, and a screen that shows
/// it. Gives the node and the mesh seen.
fn world() -> (App, Entity, Entity) {
    let skins = load_player_skins(&default_content_dir(), "mossholm_survival", "player").unwrap();
    let data = SkinData::build(&skins.def, "slim", &skins.images).unwrap();
    let row = data
        .look_row(&skins.def, &skins.def.drawn(&skins.def.defaults))
        .unwrap();
    let uv = covered(&data, &row);

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Assets<Image>>()
        .init_resource::<Assets<SkinnedMeshInverseBindposes>>()
        .init_resource::<Assets<SkinMaterial>>()
        .init_resource::<Assets<CharacterMaterial>>()
        .init_resource::<ShadingSettings>()
        .insert_resource(CharacterKit {
            scene: Handle::default(),
            clips: None,
            material: Handle::default(),
            others: BTreeMap::new(),
        });
    plugin(&mut app);
    let world = app.world_mut();
    let info = SkinInfo {
        layout_size: UVec2::ONE,
        channels: data.channels,
        fixed_base: data.fixed_base,
    };
    world.insert_resource(SkinLooks {
        materials: Vec::new(),
        buffer: Handle::default(),
        bodies: [("slim".to_owned(), data)].into(),
        table: LookTable::new(row),
    });
    let material = world
        .resource_mut::<Assets<SkinMaterial>>()
        .add(SkinMaterial {
            base: StandardMaterial::default(),
            extension: SkinExtension {
                shading: ShadingLook::default(),
                frame_light: Handle::default(),
                layers: Handle::default(),
                ramps: Handle::default(),
                looks: Handle::default(),
                info,
            },
        });
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh(uv));
    let worn = Worn {
        shape: "slim".to_owned(),
        parts: BTreeSet::new(),
        overlays_hidden: ["hat".to_owned()].into(),
    };
    let player = world.spawn((LocalPlayer, LookSlot(0), worn)).id();
    let model = world.spawn((CharacterModel, ChildOf(player))).id();
    let drawn = |world: &mut World, parent: Entity| {
        let look = (Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()));
        world
            .spawn((look, Transform::default(), ChildOf(parent)))
            .id()
    };
    let body = drawn(world, model);
    let hat = world.spawn((Transform::default(), ChildOf(model))).id();
    drawn(world, hat);
    world.entity_mut(model).insert((
        CharacterBones(BTreeMap::new()),
        Overlays([("hat".to_owned(), hat)].into()),
        PartsOn::default(),
    ));
    let node = world.spawn((Figure { turn: 0.0 }, shown(SIZE))).id();
    (app, node, body)
}

fn shown(size: UVec2) -> ComputedNode {
    ComputedNode {
        size: size.as_vec2(),
        ..ComputedNode::DEFAULT
    }
}

fn picture(app: &App, node: Entity) -> Option<Handle<Image>> {
    (app.world().get::<ImageNode>(node)).map(|picture| picture.image.clone())
}

/// It is drawn as its look has it, without the overlays that hides, and only again when something of it
/// changed.
#[test]
fn it_is_drawn_when_it_changes() {
    let (mut app, node, body) = world();
    app.update();
    let first = picture(&app, node).expect("a picture");
    let image = app.world().resource::<Assets<Image>>().get(&first).unwrap();
    assert_eq!(image.size(), SIZE);
    let there = image.data.as_ref().unwrap().as_chunks::<4>().0;
    assert!(there.iter().any(|pixel| pixel[3] == 255));
    assert_eq!(app.world().get::<Painted>(node).unwrap().meshes, [body]);

    app.update();
    assert_eq!(
        picture(&app, node).as_ref(),
        Some(&first),
        "nothing changed"
    );
    app.world_mut().get_mut::<Figure>(node).unwrap().turn = 1.0;
    app.update();
    assert_ne!(picture(&app, node).as_ref(), Some(&first), "turned");
}

/// A picture is held only while it is seen: not in a panel that is closed, nor once the player is gone.
#[test]
fn no_picture_is_kept_of_what_is_not_shown() {
    let (mut app, node, _) = world();
    app.update();
    assert!(picture(&app, node).is_some());
    app.world_mut().entity_mut(node).insert(shown(UVec2::ZERO));
    app.update();
    assert!(picture(&app, node).is_none());
    app.world_mut().entity_mut(node).insert(shown(SIZE));
    app.update();
    assert!(picture(&app, node).is_some());

    let world = app.world_mut();
    let mut players = world.query_filtered::<Entity, With<LocalPlayer>>();
    let player = players.single(world).unwrap();
    world.entity_mut(player).despawn();
    app.update();
    assert!(picture(&app, node).is_none());
}
