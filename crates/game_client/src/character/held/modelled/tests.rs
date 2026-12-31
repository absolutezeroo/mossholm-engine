use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::RunSystemOnce;
use bevy::gltf::GltfPrimitive;
use bevy::mesh::PrimitiveTopology;

use super::*;

/// A sheet in the plane of its head (+Y) and its edge (-Z), seen from both sides, of one colour.
fn sheet(low: Vec2, high: Vec2, colour: LinearRgba) -> Piece<'static> {
    let at = |up: f32, back: f32| (Vec3::new(0.0, up, back), Vec2::splat(0.5));
    let [a, b, c, d] = [
        at(low.x, low.y),
        at(high.x, low.y),
        at(high.x, high.y),
        at(low.x, high.y),
    ];
    Piece {
        triangles: vec![[a, b, c], [a, c, d]],
        culled: None,
        paint: Paint::Texture {
            colour: colour.to_vec4(),
            texture: None,
            alpha: AlphaMode::Opaque,
        },
    }
}

/// The middle of the pixels where `is` holds, from the upper left, 0 to 1.
fn middle(image: &Image, is: impl Fn(&[u8; 4]) -> bool) -> Vec2 {
    let pixels = image.data.as_ref().unwrap().as_chunks::<4>().0;
    let found: Vec<Vec2> = (pixels.iter().enumerate())
        .filter(|(_, pixel)| pixel[3] == 255 && is(pixel))
        .map(|(at, _)| Vec2::new((at % SIDE) as f32, (at / SIDE) as f32))
        .collect();
    assert!(!found.is_empty());
    found.iter().sum::<Vec2>() / found.len() as f32 / SIDE as f32
}

/// As the picture of an item is drawn: the head at the upper right, the edge at the upper left of it.
#[test]
fn a_model_lies_as_a_picture_does() {
    let pieces = [
        sheet(
            Vec2::new(0.0, -0.05),
            Vec2::new(0.7, 0.05),
            LinearRgba::GREEN,
        ),
        sheet(Vec2::new(0.7, -0.05), Vec2::new(1.0, 0.05), LinearRgba::RED),
        sheet(
            Vec2::new(0.7, -0.3),
            Vec2::new(1.0, -0.05),
            LinearRgba::BLUE,
        ),
    ];
    let place = IconPlace::default();
    let drawn = draw(&pieces, place, &ShadingLook::default()).unwrap();
    let of = |at: usize| middle(&drawn, |pixel| pixel[at] > 60);
    let (head, grip, edge) = (of(0), of(1), of(2));
    assert!(head.x > grip.x && head.y < grip.y, "{head} {grip}");
    assert!(edge.x < head.x && edge.y < head.y, "{edge} {head}");
    // As large as what holds it, and half as large.
    let covered = |image: &Image| {
        let pixels = image.data.as_ref().unwrap().as_chunks::<4>().0;
        pixels.iter().filter(|pixel| pixel[3] > 0).count() as f32
    };
    let half = IconPlace {
        size: Some(0.5),
        ..place
    };
    let smaller = draw(&pieces, half, &ShadingLook::default()).unwrap();
    let share = covered(&smaller) / covered(&drawn);
    assert!((0.2..0.35).contains(&share), "{share}");
    assert!(draw(&[], place, &ShadingLook::default()).is_none());
}

/// The assets of a file whose one mesh is `count` triangles, and that mesh.
fn file_of(count: usize) -> (World, Handle<GltfMesh>) {
    let mut world = World::new();
    let mut meshes = Assets::<Mesh>::default();
    let corners = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![corners; count].concat())
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0, 0.0]; 3 * count]);
    let primitive = GltfPrimitive {
        index: 0,
        parent_mesh_index: 0,
        name: "p".to_owned(),
        mesh: meshes.add(mesh),
        material: None,
        extras: None,
        material_extras: None,
    };
    let mut parts = Assets::<GltfMesh>::default();
    let part = parts.add(GltfMesh {
        index: 0,
        name: "m".to_owned(),
        primitives: vec![primitive],
        extras: None,
    });
    world.insert_resource(meshes);
    world.insert_resource(parts);
    (world, part)
}

fn node(x: f32, children: Vec<Handle<GltfNode>>, mesh: Option<Handle<GltfMesh>>) -> GltfNode {
    GltfNode {
        index: 0,
        name: "n".to_owned(),
        children,
        mesh,
        skin: None,
        transform: Transform::from_xyz(x, 0.0, 0.0),
        is_animation_root: false,
        extras: None,
    }
}

/// Each mesh where the nodes above it put it, once, from the ones that hang from nothing.
#[test]
fn the_meshes_of_a_file_are_in_their_places() {
    let (mut world, part) = file_of(1);
    let mut nodes = Assets::<GltfNode>::default();
    let leaf = nodes.add(node(2.0, Vec::new(), Some(part.clone())));
    let root = nodes.add(node(10.0, vec![leaf.clone()], None));
    let alone = nodes.add(node(5.0, Vec::new(), Some(part)));
    world.insert_resource(nodes);
    let all = [leaf, root, alone];
    let mut found = world
        .run_system_once(move |held: HeldAssets<'_>| {
            let images = Assets::<Image>::default();
            let model = held.model(&all, &images).unwrap();
            let firsts = model.parts.iter().map(|part| part.triangles[0][0].0.x);
            firsts.collect::<Vec<f32>>()
        })
        .unwrap();
    found.sort_by(f32::total_cmp);
    assert_eq!(found, [5.0, 12.0]);
}

/// A small file whose nodes share one large mesh, or one another, says more than is copied.
#[test]
fn a_file_that_says_too_much_is_not_copied() {
    let is_copied = |triangles: usize, shared: usize, doubled: usize| {
        let (mut world, part) = file_of(triangles);
        let mut nodes = Assets::<GltfNode>::default();
        let mut all: Vec<_> = (0..shared)
            .map(|_| nodes.add(node(0.0, Vec::new(), Some(part.clone()))))
            .collect();
        // Each node twice in the one above it.
        let mut last = nodes.add(node(0.0, Vec::new(), None));
        all.push(last.clone());
        for _ in 0..doubled {
            last = nodes.add(node(0.0, vec![last.clone(), last], None));
            all.push(last.clone());
        }
        world.insert_resource(nodes);
        world
            .run_system_once(move |held: HeldAssets<'_>| {
                held.model(&all, &Assets::<Image>::default()).is_some()
            })
            .unwrap()
    };
    assert!(is_copied(MOST_TRIANGLES / 2, 2, 5));
    assert!(!is_copied(MOST_TRIANGLES / 2, 3, 0));
    assert!(!is_copied(1, 1, 25));
}
