//! The moving parts end to end but for the GPU: the tables written each frame, the meshes naming
//! a slot while a part is on its way, and what the shader shares with them, as text.

use std::time::Duration;

use bevy::mesh::VertexAttributeValues;
use bevy::time::TimeUpdateStrategy;
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{
    AIR_NAME, BlockFlags, BlockId, BlockPos, Cell, ChunkStorage,
    appearance::{
        BlockAppearance, BlockAppearances, Ease, EaseCurve, FaceTexture, MOVING_PHASES, MovingBox,
        MovingLooks, MovingRender, MovingState, Pose, PoseClip, PoseKey, Stance,
    },
    chunk::ColumnMask,
    registry::{BlockDef, BlockTypeDef, PropertyDef},
    shape::CellTurn,
};

use super::*;
use crate::terrain::chunks::{ChunkEntities, ChunkMaterial};
use crate::terrain::light::LightWorker;
use crate::terrain::vertex::TERRAIN_VERTEX;
use crate::terrain::vertex::part::{HeldBy, PartFace};

/// The states of [`panels`]' block: a panel turned by none, a quarter and half of a turn, with a
/// handle it carries.
pub(super) const SHUT: BlockId = BlockId(1);
pub(super) const OPEN: BlockId = BlockId(2);
pub(super) const WIDE: BlockId = BlockId(3);
/// The same shut, spinning once a second, with one more part.
pub(super) const SPUN: BlockId = BlockId(4);
/// Another block, which looks as `SHUT`.
pub(super) const OTHER: BlockId = BlockId(5);
/// How long a panel takes from a state to another, in milliseconds.
pub(super) const EASE_MS: u32 = 100;

/// Turned by `degrees`; it spins if told whether each block shows it at another moment.
fn pose(degrees: i32, spins: Option<bool>, carried_by: Option<u16>) -> Pose {
    let turned = |degrees: i32| Stance {
        turn: [0, degrees * 1000, 0],
        ..Stance::STILL
    };
    let clip = PoseClip {
        ms: 1000,
        keys: [(0, 0), (1000, 360)]
            .map(|(at, degrees)| PoseKey {
                at,
                stance: turned(degrees),
                curve: EaseCurve::Linear,
            })
            .to_vec(),
        ahead_ms: 0,
        scattered: spins == Some(true),
    };
    Pose {
        carried_by,
        pivot: [128; 3],
        stance: turned(degrees),
        clips: spins.map(|_| clip).into_iter().collect(),
        ease: Ease {
            ms: EASE_MS,
            curve: EaseCurve::Linear,
        },
        turn: CellTurn::IDENTITY,
        sixteenths: 0,
    }
}

/// A block whose states hold their parts otherwise, and another block.
pub(super) fn panels() -> (BlockRegistry, BlockAppearances) {
    panels_spun(false)
}

/// The same, whose blocks each show the spin at another moment when it is `scattered`.
pub(super) fn panels_spun(scattered: bool) -> (BlockRegistry, BlockAppearances) {
    let block = |name: &str| BlockDef {
        name: name.into(),
        flags: BlockFlags::default(),
        color: [0; 3],
    };
    let plain = |name: &str| BlockTypeDef {
        name: name.into(),
        ..BlockTypeDef::default()
    };
    let states = ["shut", "open", "wide", "spun"];
    let mut defs = vec![block(AIR_NAME)];
    defs.extend(states.map(|state| block(&format!("t:panel[held={state}]"))));
    defs.push(block("t:other"));
    let panel = BlockTypeDef {
        properties: vec![PropertyDef {
            name: "held".into(),
            values: states.map(String::from).to_vec(),
        }],
        default: vec![0],
        ..plain("t:panel")
    };
    let registry =
        BlockRegistry::with_types(defs, vec![plain(AIR_NAME), panel, plain("t:other")]).unwrap();

    // Of each state: the panel's pose, then its handle's, as each says.
    let poses: Vec<Pose> = [(0, false), (90, false), (180, false), (0, true)]
        .into_iter()
        .zip([0, 2, 4, 6])
        .flat_map(|((degrees, spins), panel)| {
            [
                pose(degrees, spins.then_some(scattered), None),
                pose(0, None, Some(panel)),
            ]
        })
        .collect();
    let one = |part: u8, pose: u16| MovingBox {
        min: [64; 3],
        max: [192; 3],
        painted: [0; 3],
        faces: [FaceTexture::default(); 6],
        tint: [255; 3],
        shown: 0b11_1111,
        render: MovingRender::Opaque,
        part,
        on: (part == 1).then_some(0),
        pose,
        shaded: true,
        reach: 16,
    };
    let state = |poses: &[u16]| {
        Some(MovingState {
            // The handle has two boxes.
            boxes: (0_u8..)
                .zip(poses)
                .flat_map(|(part, &pose)| {
                    let mut second = one(part, pose);
                    second.min[1] = 100;
                    std::iter::once(one(part, pose)).chain((part == 1).then_some(second))
                })
                .collect(),
            alone: true,
        })
    };
    let looks = MovingLooks::new(
        poses,
        vec![
            None,
            state(&[0, 1]),
            state(&[2, 3]),
            state(&[4, 5]),
            // Its third part is held as the still panel.
            state(&[6, 7, 0]),
            state(&[0, 1]),
        ],
    );
    let looks = BlockAppearances::new(vec![BlockAppearance::MISSING; 6]).with_moving(looks);
    (registry, looks)
}

/// The app's pose table.
fn poses(app: &App) -> Vec<Entry> {
    let handle = &app.world().resource::<MovingTables>().poses;
    let buffers = app.world().resource::<Assets<ShaderBuffer>>();
    let buffer = buffers.get(handle).unwrap();
    buffer.cast_slice::<Entry>().unwrap().to_vec()
}

fn tables_app(looks: BlockAppearances) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            10,
        )))
        .init_resource::<Assets<ShaderBuffer>>()
        .insert_resource(Appearances::new(looks))
        .add_plugins(view_plugin);
    app
}

/// The tables hold the looks from the first frame, and only what moves is written after it;
/// nothing does once the option is off.
#[test]
fn only_what_moves_is_written_each_frame() {
    let mut app = tables_app(panels().1);
    app.update();
    let first = poses(&app);
    assert_eq!(first.len(), POSE_ENTRIES);
    // The panel turned a quarter: its x is where -z was.
    let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
    assert!(near(first[2][0][2], 1.0) && near(first[2][2][0], -1.0));
    let boxes = app.world().resource::<MovingTables>().boxes.clone();
    let table = app.world().resource::<Assets<ShaderBuffer>>();
    let boxes = table.get(&boxes).unwrap();
    assert_eq!(
        boxes.cast_slice::<Entry>().unwrap()[0][0],
        [0.25, 0.25, 0.25, 0.0]
    );

    app.update();
    app.update();
    let later = poses(&app);
    let changed: Vec<usize> = (0..POSE_ENTRIES)
        .filter(|&row| first[row] != later[row])
        .collect();
    assert_eq!(changed, [6, 7], "the spinning panel and what it carries");

    app.world_mut()
        .resource_mut::<VideoSettings>()
        .animated_blocks = false;
    app.update();
    app.update();
    assert_eq!(poses(&app), later);
}

/// How the faces in the mesh of the origin's chunk are held, each once in the order found; none
/// without a mesh.
fn held(app: &App) -> Vec<HeldBy> {
    let shown = app.world().resource::<ChunkEntities>();
    let Some(handle) = shown.handle(ChunkPos::new(0, 0, 0)) else {
        return Vec::new();
    };
    let mesh = app.world().resource::<Assets<Mesh>>().get(handle).unwrap();
    let Some(VertexAttributeValues::Uint32x3(words)) = mesh.attribute(TERRAIN_VERTEX) else {
        panic!("no packed vertices");
    };
    let mut held = Vec::new();
    for &words in words {
        let (face, _) = PartFace::unpack(words).expect("nothing but parts");
        if !held.contains(&face.held) {
            held.push(face.held);
        }
    }
    held
}

/// Runs frames until `done`, and says how many it took.
fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) -> u32 {
    for frame in 1..=2000 {
        app.update();
        if done(app) {
            return frame;
        }
        // The meshing tasks run on other threads.
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("never: {what}");
}

/// A block that changes to another of its states is meshed at once with a slot for each part on
/// its way, which the pose table moves; once they are there the chunk is meshed as any other, and
/// the slots are given back.
#[test]
fn a_part_on_its_way_has_a_slot_until_it_is_there() {
    let (registry, looks) = panels();
    let mut app = tables_app(looks);
    app.init_resource::<Assets<Mesh>>()
        .insert_resource(Blocks(registry))
        .init_resource::<VoxelWorld>()
        // What a client that draws has: the others set nothing off.
        .insert_resource(ChunkMaterial(Handle::default()))
        .add_plugins((
            crate::terrain::chunks::plugin,
            crate::terrain::light::plugin,
            crate::terrain::meshing::plugin,
            plugin,
        ));
    let pos = BlockPos::new(3, 4, 5);
    let write = |app: &mut App, block| {
        app.world_mut()
            .resource_scope(|world, mut light: Mut<'_, LightWorker>| {
                let mut voxels = world.resource_mut::<VoxelWorld>();
                light.write(&mut voxels, pos, Cell::single(block), BlockId::AIR);
                light.show_now(pos.chunks_to_remesh());
            });
    };
    app.world_mut()
        .resource_scope(|world, mut light: Mut<'_, LightWorker>| {
            let mut voxels = world.resource_mut::<VoxelWorld>();
            for chunk in ChunkPos::new(0, 0, 0).neighbourhood() {
                let blocks = ChunkStorage::from_fn(|_| BlockId::AIR);
                light.store_chunk(&mut voxels, chunk, blocks, None, None, ColumnMask::FULL);
            }
        });
    write(&mut app, SHUT);
    let still = |app: &App| matches!(held(app)[..], [HeldBy::Pose { .. }]);
    until(&mut app, "the panel shows", still);

    write(&mut app, OPEN);
    app.update();
    // The panel's, then its handle's.
    let on_their_way = [HeldBy::Slot(0), HeldBy::Slot(1)];
    assert_eq!(held(&app), on_their_way, "in the frame of the change");
    let start = poses(&app)[table::LOOK_ROWS];
    assert!(
        // The first ten milliseconds of a quarter turn: 9°.
        (0.98..0.99).contains(&start[0][0]),
        "from where it was: {start:?}"
    );
    app.update();
    assert_ne!(poses(&app)[table::LOOK_ROWS], start, "it moves");
    assert_eq!(held(&app), on_their_way, "with the same mesh");

    let frames = until(&mut app, "the panel is there", still);
    assert!(frames >= 8, "{frames} frames of 10 ms for {EASE_MS} ms");
    assert!(app.world().resource::<MovingParts>().passages.is_empty());

    // Nothing on its way with the option off.
    app.world_mut()
        .resource_mut::<VideoSettings>()
        .animated_blocks = false;
    app.update();
    write(&mut app, SHUT);
    app.update();
    assert!(still(&app));
}

/// The shader's bindings, structs and numbers are these tables', and it puts a part in place as
/// `pose::place` says.
#[test]
fn the_shader_reads_the_tables() {
    let source = include_str!("../terrain.wesl").replace("\r\n", "\n");
    let of = |field: &str| format!("    {field}: vec4<f32>,\n");
    for part in [
        format!(
            "@binding({})\nvar<storage, read> moving_boxes: array<MovingBox>;",
            table::BOXES_BINDING
        ),
        format!(
            "@binding({})\nvar<storage, read> moving_poses: array<MovingPose>;",
            table::POSES_BINDING
        ),
        format!("const MOVING_PHASES: u32 = {MOVING_PHASES}u;"),
        format!("const MOVING_LOOK_ROWS: u32 = {}u;", table::LOOK_ROWS),
        format!("struct MovingPose {{\n{}{}{}}};", of("x"), of("y"), of("z")),
        "let row_of_its_own = MOVING_LOOK_ROWS + corner.held - MOVING_PHASES;".to_owned(),
        "data = place_part(vertex.packed, data);".to_owned(),
    ] {
        assert!(source.contains(&part), "terrain.wesl lost `{part}`");
    }
    let fields: Vec<&str> = source
        .split_once("struct MovingBox {\n")
        .and_then(|(_, rest)| rest.split_once("\n};"))
        .map(|(body, _)| body.lines().map(str::trim))
        .unwrap()
        .filter(|line| !line.starts_with("//"))
        .collect();
    assert_eq!(
        fields,
        ["low: vec4<f32>,", "high: vec4<f32>,", "painted: vec4<f32>,"]
    );
}
