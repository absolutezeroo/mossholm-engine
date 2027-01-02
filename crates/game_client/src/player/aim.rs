//! Block targeting in either view (first person or the orbit): the ray goes from the camera
//! through the screen centre, but starts at the character's depth and the reach is measured
//! from the character's eye
//! (report "Local playable voxel loop", third-person targeting section).

use bevy::prelude::*;
use game_content::recipes::{InHand, WorkedTable};
use game_protocol::{CreatureId, Edit, PlaceAim};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Face,
    appearance::Moved,
    raycast::{RayCell, RayHit, raycast_cells},
    shape::{Box16, Ramp, Shape},
};

use crate::creatures::Creatures;
use crate::local_player::{CameraTarget, EasedCorrection};
use crate::player::camera::OrbitCamera;
use crate::player::control::{Hotbar, Mining, OwnMode, SelectedBlock};
use game_sim::{
    Blocks, Bodies, BodyMotion, BodyState, HandsChange, Items, Recipes, Tick, VoxelWorld, body_in,
    worked_by,
};

use crate::coords::block_min;
use crate::terrain::chunks;
use crate::units::to_blocks_f32;

/// Block under the crosshair and the face the ray entered through, if within reach.
#[derive(Resource, Default)]
pub struct TargetedBlock(pub Option<RayHit>);

/// The source of a fluid that what is in hand takes, met by the ray before any block (ADR 0047): its cell and its
/// state. Nothing for a hand that takes none.
#[derive(Resource, Default, PartialEq, Eq, Debug)]
pub struct TargetedSource(pub Option<(BlockPos, BlockId)>);

/// What a placement by what is in hand is aimed at, when its item says how far it places (`Placing::range`): nothing
/// within that is `Some(None)`. `None`: as [`TargetedBlock`].
#[derive(Resource, Default)]
pub struct TargetedPlace(pub Option<Option<RayHit>>);

/// The creature under the crosshair, nearer than any block and within reach (ADR 0102).
#[derive(Resource, Default, PartialEq, Eq, Debug)]
pub struct TargetedCreature(pub Option<CreatureId>);

pub fn plugin(app: &mut App) {
    crate::session::land::reset_with_land::<TargetedBlock>(app);
    crate::session::land::reset_with_land::<TargetedSource>(app);
    crate::session::land::reset_with_land::<TargetedPlace>(app);
    crate::session::land::reset_with_land::<TargetedCreature>(app);
    keep_aiming(app);
    app.add_systems(
        Update,
        draw_target
            .run_if(resource_exists::<Blocks>)
            .in_set(crate::schedule::ClientSet::Scene),
    );
}

fn keep_aiming(app: &mut App) {
    app.init_resource::<TargetedBlock>()
        .init_resource::<TargetedSource>()
        .init_resource::<TargetedPlace>()
        .init_resource::<TargetedCreature>()
        .add_systems(
            RunFixedMainLoop,
            // After the camera has been placed for this frame. No aiming from the F4 free
            // camera (the ray would not start behind the player), nor while the pause menu is
            // open or a text field has focus. While an emote is picked the player walks on: so does
            // what it aims at, or the first click after it would be for a block left behind.
            update_target
                .run_if(crate::player::input_gate::player_walks)
                .run_if(resource_exists::<Blocks>)
                .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop)
                .after(crate::player::camera::follow_target),
        );
}

fn update_target(
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    bodies: Res<'_, Bodies>,
    cameras: Query<'_, '_, &Transform, With<OrbitCamera>>,
    targets: Query<
        '_,
        '_,
        (&Transform, Option<&EasedCorrection>, Option<&BodyState>),
        With<CameraTarget>,
    >,
    (selected, hotbar, recipes, items): (
        Option<Res<'_, SelectedBlock>>,
        Option<Res<'_, Hotbar>>,
        Option<Res<'_, Recipes>>,
        Option<Res<'_, Items>>,
    ),
    (mode, tick): (OwnMode<'_, '_>, Option<Res<'_, Tick>>),
    creatures: Option<Res<'_, Creatures>>,
    (mut targeted, mut source, mut place, mut creature): (
        ResMut<'_, TargetedBlock>,
        ResMut<'_, TargetedSource>,
        ResMut<'_, TargetedPlace>,
        ResMut<'_, TargetedCreature>,
    ),
) {
    let (Ok(camera), Ok((target, correction, body))) = (cameras.single(), targets.single()) else {
        return;
    };
    let hands = tick.map_or_else(HandsChange::default, |tick| mode.hands(*tick));
    let body = hands.on(body_in(mode.rules(), bodies.of(body)));
    // The reach is measured from where the player is, not from where it is still drawn.
    let feet = target.translation - correction.map_or(Vec3::ZERO, EasedCorrection::offset);
    let eye = feet + Vec3::Y * to_blocks_f32(body.eyes);
    let (from, dir, reach) = (
        camera.translation,
        *camera.forward(),
        to_blocks_f32(body.reach),
    );
    targeted.0 = aim(from, dir, eye, reach, |p| {
        chunks::ray_cell(&world, &blocks.0, p)
    });
    let nearer = creatures.and_then(|creatures| {
        let from = ray_start(from, dir, eye);
        let most = targeted.0.map_or(f32::INFINITY, |hit| hit.distance);
        creatures.aimed((from, dir, most), (eye, reach), &bodies)
    });
    creature.set_if_neq(TargetedCreature(nearer));
    let hand = selected.zip(hotbar);
    let held = (hand.as_ref()).and_then(|(selected, hotbar)| hotbar.get(selected.0).item);
    let range = held.and_then(|item| items.as_ref()?.get(item)?.placing.range);
    // As the server counts it: in place of the body's own reach, and changed as that is.
    let range = range.map(|reach| hands.on(BodyMotion { reach, ..body }).reach);
    place.0 = range.map(|reach| {
        aim(from, dir, eye, to_blocks_f32(reach), |p| {
            chunks::ray_cell(&world, &blocks.0, p)
        })
    });
    let item = hand
        .and_then(|(selected, hotbar)| hotbar.in_use(selected.0))
        .map(|hand| hand.item);
    let taken = item.zip(recipes.as_deref()).and_then(|(item, recipes)| {
        let pours = recipes.0.worked().pours();
        // Most hands take no fluid: no second ray for them.
        pours.takes(item).then_some(())?;
        let takes = |fluid| pours.filled(&blocks.0, item, fluid).is_some();
        aim_source(&world, &blocks.0, (from, dir, eye, reach), takes)
    });
    source.set_if_neq(TargetedSource(taken));
}

/// The first source of a fluid that `takes` along the ray of [`aim`], its cell and its state, when no block
/// stands before it. A flow, and a fluid that is not taken, are gone through.
pub fn aim_source(
    world: &VoxelWorld,
    blocks: &BlockRegistry,
    (camera, dir, eye, reach): (Vec3, Vec3, Vec3, f32),
    takes: impl Fn(BlockId) -> bool,
) -> Option<(BlockPos, BlockId)> {
    let source = |pos| {
        let fluid = world.fluid(pos).filter(|&fluid| takes(fluid))?;
        Some((fluid, blocks.fluid(fluid)?))
    };
    let hit = aim(camera, dir, eye, reach, |pos| {
        let Some((fluid, state)) = source(pos) else {
            return chunks::ray_cell(world, blocks, pos);
        };
        // As it is drawn: up to its surface, or all of its cell under the same fluid.
        let above = world.fluid(Face::PosY.neighbor(pos));
        let under = above.is_some_and(|above| blocks.block_type(above) == blocks.block_type(fluid));
        if under {
            return RayCell::Full;
        }
        let surface = Box16 {
            min: [0; 3],
            max: [16, state.surface(), 16],
        };
        // What stands in it, above its surface, stops the ray too: it is taken all the same.
        let mut boxes = vec![surface];
        match chunks::ray_cell(world, blocks, pos) {
            RayCell::Full | RayCell::Unknown => return RayCell::Full,
            RayCell::Boxes(stands) => boxes.extend(stands.iter().copied()),
            RayCell::Empty | RayCell::Ramp(_) => {}
        }
        RayCell::Boxes(boxes.into())
    })?;
    Some((hit.block, source(hit.block)?.0))
}

/// Outlines the targeted block's selection boxes (a half-cell block's half, a full
/// cube's whole cell as before), in each of its cells when it fills several (ADR 0056).
fn draw_target(
    targeted: Res<'_, TargetedBlock>,
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    looks: Option<Res<'_, chunks::Appearances>>,
    mining: Option<Res<'_, Mining>>,
    tick: Option<Res<'_, Tick>>,
    mut gizmos: Gizmos<'_, '_>,
) {
    let Some(hit) = targeted.0 else {
        return;
    };
    let Some(cell) = world.cell(hit.block) else {
        return;
    };
    let progress = mining
        .zip(tick)
        .and_then(|(mining, tick)| mining.progress(*tick));
    if let Some((block, share)) = progress
        && block == hit.block
    {
        let selection = game_sim::selection_in(&world, &blocks.0, cell.first, hit.block);
        draw_progress(&mut gizmos, &hit, selection.ramp(), share);
    }
    // A mixed cell: only the part the hit lands on, the one a click breaks.
    if cell.is_mixed() {
        let part = hit
            .face
            .and_then(|face| game_sim::part_at(&blocks.0, cell, face, hit_fraction(&hit)));
        if let Some(part) = part {
            let selection = blocks.0.selection(part);
            outline(&mut gizmos, hit.block, Moved::default(), selection);
        }
        return;
    }
    // What a click breaks or presses: every cell of the block.
    let others = game_sim::standing_parts(&world, &blocks.0, cell.first, hit.block);
    for (pos, block) in std::iter::once((hit.block, cell.first)).chain(others) {
        // Around the look where it stands (`offset`, a fine turn), though the ray meets the shape
        // in its place.
        let moved = looks
            .as_ref()
            .map(|looks| looks.0.moved(block, pos))
            .unwrap_or_default();
        let selection = game_sim::selection_in(&world, &blocks.0, block, pos);
        outline(&mut gizmos, pos, moved, &selection);
    }
}

/// A square on the face being mined, growing to most of it as `share` goes from 0 to 1; lying on
/// the incline of a `ramp` mined from above.
fn draw_progress(gizmos: &mut Gizmos<'_, '_>, hit: &RayHit, ramp: Option<Ramp>, share: f32) {
    let Some(face) = hit.face else {
        return;
    };
    let [x, y, z] = face.offset();
    let normal = Vec3::new(x as f32, y as f32, z as f32);
    let middle = block_min(hit.block) + Vec3::splat(0.5);
    if let (Face::PosY, Some(ramp)) = (face, ramp) {
        let corners = incline(ramp);
        let on_it = corners.iter().sum::<Vec3>() / 4.0;
        let normal = (corners[1] - corners[0])
            .cross(corners[3] - corners[0])
            .normalize();
        gizmos.rect(
            Isometry3d::new(
                block_min(hit.block) + on_it + normal * 0.005,
                Quat::from_rotation_arc(Vec3::Z, normal),
            ),
            Vec2::splat(0.8 * share),
            Color::WHITE,
        );
        return;
    }
    // On the plane the ray met (a half block's face is inside its cell), just off it.
    let depth = (Vec3::from(hit.point) - middle).dot(normal) + 0.005;
    gizmos.rect(
        Isometry3d::new(
            middle + normal * depth,
            Quat::from_rotation_arc(Vec3::Z, normal),
        ),
        Vec2::splat(0.8 * share),
        Color::WHITE,
    );
}

/// The corners of the incline of `ramp` in its cell, counter-clockwise from above, the two of its
/// low side first.
fn incline(ramp: Ramp) -> [Vec3; 4] {
    let (from, to) = ramp.heights();
    let (from, to) = (f32::from(from) / 16.0, f32::from(to) / 16.0);
    let [x, _, z] = ramp.toward().offset().map(|axis| axis as f32);
    let up_it = Vec3::new(x, 0.0, z);
    let beside = up_it.cross(Vec3::Y);
    let middle = Vec3::new(0.5, 0.0, 0.5);
    let corner = |along: f32, across: f32, height: f32| {
        middle + (up_it * along + beside * across) / 2.0 + Vec3::Y * height
    };
    [
        corner(-1.0, -1.0, from),
        corner(-1.0, 1.0, from),
        corner(1.0, 1.0, to),
        corner(1.0, -1.0, to),
    ]
}

/// Outlines the boxes of `selection` in the cell `pos`, with what `moved` does to its look.
fn outline(gizmos: &mut Gizmos<'_, '_>, pos: BlockPos, moved: Moved, selection: &Shape) {
    let middle = block_min(pos) + Vec3::splat(0.5) + Vec3::from(moved.by.map(f32::from)) / 16.0;
    // The boxes made the quarter turns; what is left turns them about the middle of the cell.
    let turn = Quat::from_rotation_y(f32::from(moved.sixteenths) * std::f32::consts::TAU / 16.0);
    if let Some(ramp) = selection.ramp() {
        let place = |corner: Vec3| middle + turn * (corner - Vec3::splat(0.5)) * 1.002;
        let top = incline(ramp);
        let bottom = top.map(|corner| corner.with_y(0.0));
        for i in 0..4 {
            let next = (i + 1) % 4;
            gizmos.line(place(top[i]), place(top[next]), Color::BLACK);
            gizmos.line(place(bottom[i]), place(bottom[next]), Color::BLACK);
            gizmos.line(place(bottom[i]), place(top[i]), Color::BLACK);
        }
        return;
    }
    for one in selection.boxes() {
        let one = moved.turned(*one);
        let min = Vec3::from(one.min.map(f32::from)) / 16.0;
        let max = Vec3::from(one.max.map(f32::from)) / 16.0;
        // Slightly larger than the box to avoid z-fighting with its faces.
        gizmos.cube(
            Transform::from_translation(middle + turn * ((min + max) / 2.0 - Vec3::splat(0.5)))
                .with_rotation(turn)
                .with_scale(max - min + Vec3::splat(0.004)),
            Color::BLACK,
        );
    }
}

/// First block along the camera ray (`dir`: unit vector) whose cell `cell_of` gives something
/// to hit (`RayCell::Unknown`, an unloaded cell, stops the ray without a hit), ignoring what
/// lies between the camera and the character's depth, accepted only if [`within_reach`] of
/// `eye`, whose body reaches `reach` blocks away. The game passes `chunks::ray_cell` (each block's
/// selection shape).
pub fn aim<'a>(
    camera: Vec3,
    dir: Vec3,
    eye: Vec3,
    reach: f32,
    cell_of: impl FnMut(BlockPos) -> RayCell<'a>,
) -> Option<RayHit> {
    let origin = ray_start(camera, dir, eye);
    // `origin` is the ray point closest to the eye, so a block within reach is entered less
    // than `reach` + √3 (block diagonal) from it.
    let hit = raycast_cells(origin.into(), dir.into(), reach + 2.0, cell_of)?;
    within_reach(eye, hit.block, reach).then_some(hit)
}

/// Where the ray of the camera begins to meet things: at the depth of the character's `eye`.
fn ray_start(camera: Vec3, dir: Vec3, eye: Vec3) -> Vec3 {
    camera + dir * (eye - camera).dot(dir).max(0.0)
}

/// The aim of a placement against `hit` with the camera turned by `yaw` and `pitch` (radians,
/// negative looks down): the entry point in 1/256 of the hit block per axis, the heading in
/// `MoveInput`'s units, the pitch in quarter turns of 16,384 (ADR 0033). The server
/// computes the placed state from it with the same `game_sim::placement_state`.
pub fn place_aim(hit: &RayHit, yaw: u16, pitch: f32, sneak: bool) -> PlaceAim {
    PlaceAim {
        hit: hit_fraction(hit),
        yaw,
        pitch: (pitch / std::f32::consts::FRAC_PI_2 * 16_384.0)
            .round()
            .clamp(-16_384.0, 16_384.0) as i16,
        sneak,
    }
}

/// The ray's entry point in the hit block, in 1/256 of the block per axis: the hit the
/// placement's aim and a part's break carry (ADR 0033).
pub fn hit_fraction(hit: &RayHit) -> [u8; 3] {
    let min = block_min(hit.block);
    let fraction = |axis: usize, low: f32| {
        // `as` saturates and maps NaN to 0: always a byte.
        ((hit.point[axis] - low) * 256.0).floor().clamp(0.0, 255.0) as u8
    };
    [fraction(0, min.x), fraction(1, min.y), fraction(2, min.z)]
}

/// The break for a click on `hit`: a mixed cell's part the hit lands on
/// (`Edit::BreakPart`, the server's `game_sim::part_at` decides which), else the whole block.
/// A mixed cell hit without a face (the ray started inside it) breaks nothing.
pub fn break_edit(world: &VoxelWorld, hit: &RayHit) -> Option<Edit> {
    if world.cell(hit.block).is_some_and(|cell| cell.is_mixed()) {
        return Some(Edit::BreakPart {
            block: hit.block,
            face: hit.face?,
            hit: hit_fraction(hit),
        });
    }
    Some(Edit::Break { block: hit.block })
}

/// The interact for a click on `hit` (ADR 0041) when the aimed block answers it (a `swing` for
/// a player who does not sneak, an `interact` on this face as its `sneaking` says), or when `hand`,
/// what a player who does not sneak may use, works it; it carries the state the client sees there.
/// `None` for any other block (the click then places), a mixed cell, or a hit without a face. A
/// press that would change nothing is still a press: it never places a block instead.
pub fn interact_edit(
    world: &VoxelWorld,
    blocks: &BlockRegistry,
    hit: &RayHit,
    sneak: bool,
    hand: Option<(&WorkedTable, InHand)>,
) -> Option<Edit> {
    let cell = world.cell(hit.block)?;
    if cell.is_mixed() {
        return None;
    }
    let face = hit.face?;
    let swings = blocks
        .block_type(cell.first)
        .and_then(|block| blocks.type_swing(block))
        .is_some();
    let answers = (swings && !sneak)
        || blocks
            .interact_on(cell.first, face)
            .is_some_and(|interact| interact.sneaking.answers(sneak))
        || hand.is_some_and(|hand| {
            !sneak && worked_by(world, blocks, hit.block, face, hand).is_some()
        });
    if !answers {
        return None;
    }
    Some(Edit::Interact {
        block: hit.block,
        face,
        hit: hit_fraction(hit),
        expected: cell.first,
    })
}

/// What a click does with a fluid (ADR 0047): `source`, one that what is in `hand` takes, is taken, whatever is
/// behind it; else what `hand` holds is poured against `hit`. `None` for a hand that has nothing to do with fluids,
/// and for a hit without a face.
pub fn fluid_edit(
    blocks: &BlockRegistry,
    hit: Option<&RayHit>,
    source: Option<(BlockPos, BlockId)>,
    (table, hand): (&WorkedTable, InHand),
) -> Option<Edit> {
    let pours = table.pours();
    if let Some((cell, expected)) = source
        && pours.filled(blocks, hand.item, expected).is_some()
    {
        return Some(Edit::Scoop { cell, expected });
    }
    let (poured, _) = pours.poured_by(hand.item)?;
    let hit = hit?;
    Some(Edit::Pour {
        against: hit.block,
        face: hit.face?,
        fluid: poured.source(blocks)?,
    })
}

/// The placement of `block` (its default state) for a click on `hit` (ADR 0035):
/// `against` is the aimed cell itself, never rewritten (the shared resolver decides whether the
/// block goes into it, a replaceable block or the other half of a half-cell block, or beside
/// it), with the hit point in that cell. `None` without a face (the ray started inside the
/// block).
pub fn place_edit(hit: &RayHit, block: BlockId, yaw: u16, pitch: f32, sneak: bool) -> Option<Edit> {
    let face = hit.face?;
    Some(Edit::Place {
        against: hit.block,
        face,
        block,
        aim: place_aim(hit, yaw, pitch, sneak),
    })
}

/// Whether the closest point of `block` is at most `reach` blocks from `eye`. The server will
/// replay the same check from its own eye position (with one more block, for latency).
pub fn within_reach(eye: Vec3, block: BlockPos, reach: f32) -> bool {
    let min = block_min(block);
    eye.clamp(min, min + 1.0).distance_squared(eye) <= reach * reach
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ordinary player's.
    const REACH: f32 = to_blocks_f32(game_sim::BodyMotion::DEFAULT.reach);

    fn full_if(solid: bool) -> RayCell<'static> {
        if solid { RayCell::Full } else { RayCell::Empty }
    }

    /// The aim's bytes: the entry point within the block, the heading as given, the pitch in
    /// quarter turns, NaN and out-of-range values kept within their range.
    #[test]
    fn a_place_aim_is_quantized_within_its_ranges() {
        let hit = |point: [f32; 3]| RayHit {
            block: BlockPos::new(-2, 5, 3),
            face: Some(game_voxel::Face::PosX),
            point,
            distance: 1.0,
        };
        let aim = place_aim(
            &hit([-1.0, 5.875, 3.5]),
            1234,
            -std::f32::consts::FRAC_PI_4,
            true,
        );
        assert_eq!(aim.hit, [255, 224, 128]);
        assert_eq!((aim.yaw, aim.pitch), (1234, -8192));
        let aim = place_aim(&hit([f32::NAN, 4.0, 9.0]), 0, 10.0, false);
        assert_eq!(aim.hit, [0, 0, 255]);
        assert_eq!(aim.pitch, 16_384);
        assert_eq!(
            place_aim(&hit([-2.0, 5.0, 3.0]), 0, -10.0, false).pitch,
            -16_384
        );
    }

    /// ADR 0035: a click names the aimed cell itself, whatever block it holds (the
    /// shared resolver decides where the block goes), with the hit point measured in that cell.
    #[test]
    fn a_click_names_the_aimed_cell_and_its_hit_in_it() {
        use game_voxel::Face;
        // Looking down at (3, 1, 0) from above: the ray entered through its top face.
        let hit = RayHit {
            block: BlockPos::new(3, 1, 0),
            face: Some(Face::PosY),
            point: [3.5, 2.0, 0.25],
            distance: 1.0,
        };
        let block = BlockId(7);
        let Some(Edit::Place {
            against, face, aim, ..
        }) = place_edit(&hit, block, 0, 0.0, false)
        else {
            panic!("a placement");
        };
        assert_eq!((against, face), (BlockPos::new(3, 1, 0), Face::PosY));
        assert_eq!(aim.hit, [128, 255, 64]);
        assert_eq!(
            place_edit(&RayHit { face: None, ..hit }, block, 0, 0.0, false),
            None
        );
    }

    /// What is in hand works a block as a press of use; sneaking, or with nothing that works it, it does not.
    #[test]
    fn a_click_with_what_works_a_block_is_an_interact() {
        use game_content::test_support::{shipped, shipped_recipes};
        use game_voxel::{ChunkPos, ChunkStorage, Face};
        let (packs, recipes) = (shipped(), shipped_recipes());
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        let at = BlockPos::new(1, 1, 1);
        let there = packs.registry.id_of("mossholm_survival:coarse_dirt");
        world.set_block(at, there.unwrap());
        let press = |face, sneak, item: Option<&str>| {
            let hit = RayHit {
                block: at,
                face: Some(face),
                point: [1.5, 2.0, 1.5],
                distance: 1.0,
            };
            let hand = item.map(|item| InHand {
                item: packs.items.id_of(item).unwrap(),
                count: Some(1),
            });
            let hand = hand.map(|hand| (recipes.worked(), hand));
            interact_edit(&world, &packs.registry, &hit, sneak, hand).is_some()
        };
        let hoe = Some("mossholm_survival:wooden_hoe");
        assert!(press(Face::PosY, false, hoe));
        assert!(!press(Face::PosY, true, hoe));
        assert!(!press(Face::PosX, false, hoe));
        assert!(!press(
            Face::PosY,
            false,
            Some("mossholm_survival:wooden_axe")
        ));
        assert!(!press(Face::PosY, false, None));
    }

    /// A hand that takes a fluid meets its source before the block behind it, up to the surface that is drawn; it
    /// goes through flows and through what it does not take, and not through a block.
    #[test]
    fn the_source_of_a_fluid_is_aimed_at_by_a_hand_that_takes_it() {
        use game_content::test_support::{shipped, shipped_recipes};
        use game_voxel::{ChunkPos, ChunkStorage};
        let (packs, recipes) = (shipped(), shipped_recipes());
        let blocks = &packs.registry;
        let pours = recipes.worked().pours();
        let fluid = |name: &str, level: u8| {
            let key = format!("mossholm_survival:{name}[fluid_falling=false,fluid_level={level}]");
            blocks.id_of(&key).unwrap()
        };
        let stone = blocks.id_of("mossholm_survival:stone").unwrap();
        let empty = VoxelWorld::default();
        let world = |fluids: &[(i32, BlockId)], block: Option<i32>| {
            let mut world = empty.clone();
            world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
            for &(x, id) in fluids {
                world.set_fluid(BlockPos::new(x, 1, 1), id);
            }
            if let Some(x) = block {
                world.set_block(BlockPos::new(x, 1, 1), stone);
            }
            world
        };
        let item = |name: &str| {
            let name = format!("mossholm_survival:{name}");
            packs.items.id_of(&name).unwrap()
        };
        // From (0.5, `height`, 1.5) to the east.
        let taken = |world: &VoxelWorld, height: f32, name: &str| {
            let (eye, item) = (Vec3::new(0.5, height, 1.5), item(name));
            aim_source(world, blocks, (eye, Vec3::X, eye, REACH), |fluid| {
                pours.filled(blocks, item, fluid).is_some()
            })
            .map(|(cell, fluid)| (cell.x, fluid))
        };
        let (water, lava, flow) = (fluid("water", 0), fluid("lava", 0), fluid("water", 2));
        let sources = world(&[(1, flow), (2, water), (3, lava)], Some(4));
        assert_eq!(taken(&sources, 1.25, "bucket"), Some((2, water)));
        assert_eq!(taken(&sources, 1.25, "stick"), None);
        assert_eq!(taken(&sources, 1.25, "water_bucket"), None);
        // Over its surface, and beyond a block.
        assert_eq!(taken(&sources, 1.99, "bucket"), None);
        assert_eq!(taken(&world(&[(2, water)], Some(1)), 1.25, "bucket"), None);
        // From within: the eye's own cell.
        assert_eq!(
            taken(&world(&[(0, water)], None), 1.25, "bucket"),
            Some((0, water))
        );
        // Too far.
        assert_eq!(taken(&world(&[(20, water)], None), 1.25, "bucket"), None);

        // What a press then asks for.
        let hit = RayHit {
            block: BlockPos::new(4, 1, 1),
            face: Some(Face::NegX),
            point: [4.0, 1.25, 1.5],
            distance: 3.5,
        };
        let press = |hit: Option<&RayHit>, source, name: &str| {
            let hand = InHand {
                item: item(name),
                count: Some(1),
            };
            fluid_edit(blocks, hit, source, (recipes.worked(), hand))
        };
        let cell = BlockPos::new(2, 1, 1);
        let scoop = Some(Edit::Scoop {
            cell,
            expected: water,
        });
        assert_eq!(press(Some(&hit), Some((cell, water)), "bucket"), scoop);
        assert_eq!(press(None, Some((cell, water)), "bucket"), scoop);
        assert_eq!(press(Some(&hit), None, "bucket"), None);
        let pour = Some(Edit::Pour {
            against: hit.block,
            face: Face::NegX,
            fluid: water,
        });
        assert_eq!(press(Some(&hit), None, "water_bucket"), pour);
        assert_eq!(press(None, None, "water_bucket"), None);
        let inside = RayHit { face: None, ..hit };
        assert_eq!(press(Some(&inside), None, "water_bucket"), None);
        assert_eq!(press(Some(&hit), None, "stick"), None);
    }

    /// ADR 0070: while a correction is eased in, the player is drawn away from where it is, and so
    /// is its eye; what it reaches is still measured from where the server knows it to be.
    #[test]
    fn a_correction_eased_in_changes_nothing_to_the_reach() {
        use bevy::ecs::system::RunSystemOnce as _;
        use game_voxel::{BlockFlags, ChunkPos, ChunkStorage, registry::BlockDef};

        let def = |name: &str, flags| BlockDef {
            name: name.to_owned(),
            flags,
            color: [0; 3],
        };
        let registry = BlockRegistry::new(vec![
            def(game_voxel::AIR_NAME, BlockFlags::default()),
            def("test:wall", BlockFlags::SOLID.union(BlockFlags::OPAQUE)),
        ])
        .unwrap();
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        let wall = BlockPos::new(12, 5, 4);
        world.set_block(wall, BlockId(1));

        // The player stands `gap` blocks from the wall, and is drawn a block closer.
        let targeted = |gap: f32| {
            let mut app = App::new();
            let drawn = Vec3::new(12.0 - gap + 1.0, 5.5 - 2.75, 4.5);
            app.insert_resource(world.clone())
                .insert_resource(Blocks(registry.clone()))
                // Its own eyes and reach, not the ordinary player's.
                .insert_resource(crate::units::tall_body())
                .init_resource::<TargetedBlock>()
                .init_resource::<TargetedCreature>()
                .init_resource::<TargetedPlace>()
                .init_resource::<TargetedSource>();
            app.world_mut().spawn((
                CameraTarget,
                Transform::from_translation(drawn),
                EasedCorrection::at(Vec3::X),
            ));
            app.world_mut().spawn((
                OrbitCamera::default(),
                Transform::from_translation(drawn + Vec3::Y * 2.75).looking_to(Vec3::X, Vec3::Y),
            ));
            app.world_mut().run_system_once(update_target).unwrap();
            app.world()
                .resource::<TargetedBlock>()
                .0
                .map(|hit| hit.block)
        };
        assert_eq!(targeted(6.75), Some(wall));
        assert_eq!(targeted(7.25), None);
    }

    /// The player walks on while it picks an emote: the block it aimed at when the wheel opened is
    /// not the one its next click is for. A menu clears the aim itself.
    #[test]
    fn the_aim_follows_the_player_while_it_picks_an_emote() {
        let mut app = App::new();
        app.init_resource::<VoxelWorld>()
            .insert_resource(Blocks(
                BlockRegistry::new(vec![game_voxel::registry::BlockDef {
                    name: game_voxel::AIR_NAME.to_owned(),
                    flags: game_voxel::BlockFlags::default(),
                    color: [0; 3],
                }])
                .unwrap(),
            ))
            .insert_resource(crate::units::tall_body());
        keep_aiming(&mut app);
        let behind = RayHit {
            block: BlockPos::new(0, 0, 0),
            face: None,
            point: [0.0; 3],
            distance: 0.0,
        };
        app.insert_resource(TargetedBlock(Some(behind)));
        app.world_mut().spawn((CameraTarget, Transform::default()));
        app.world_mut()
            .spawn((OrbitCamera::default(), Transform::default()));
        app.world_mut().spawn(crate::player::input_gate::MouseTaken);
        app.world_mut().run_schedule(RunFixedMainLoop);
        assert!(app.world().resource::<TargetedBlock>().0.is_none());
    }

    /// The crosshair hits a slab's own top at half height, and goes through its
    /// empty half to the block behind (each block's selection shape, `chunks::ray_cell`).
    #[test]
    fn the_crosshair_hits_a_slab_only_in_its_half() {
        use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
        use game_voxel::{ChunkPos, ChunkStorage, Face};
        let registry = game_content::blocks::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "slab.ron",
                    "(color: (1, 1, 1), components: [shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
                ),
                ("stone.ron", "(color: (1, 1, 1))"),
            ],
        )
        .unwrap();
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        world.set_block(
            BlockPos::new(1, 1, 1),
            registry.id_of("mossholm:slab").unwrap(),
        );
        world.set_block(
            BlockPos::new(3, 1, 1),
            registry.id_of("mossholm:stone").unwrap(),
        );
        let cell = |p| chunks::ray_cell(&world, &registry, p);
        // Looking down from above the slab: its top, at y = 1.5.
        let eye = Vec3::new(1.5, 3.5, 1.5);
        let hit = aim(eye, Vec3::NEG_Y, eye, REACH, cell).unwrap();
        assert_eq!(
            (hit.block, hit.face),
            (BlockPos::new(1, 1, 1), Some(Face::PosY))
        );
        assert!((hit.point[1] - 1.5).abs() < 1e-5, "{hit:?}");
        // Level with its empty upper half: the stone behind it.
        let eye = Vec3::new(0.5, 1.75, 1.5);
        let hit = aim(eye, Vec3::X, eye, REACH, cell).unwrap();
        assert_eq!(
            (hit.block, hit.face),
            (BlockPos::new(3, 1, 1), Some(Face::NegX))
        );
        // Level with its lower half: the slab's side.
        let eye = Vec3::new(0.5, 1.25, 1.5);
        let hit = aim(eye, Vec3::X, eye, REACH, cell).unwrap();
        assert_eq!(
            (hit.block, hit.face),
            (BlockPos::new(1, 1, 1), Some(Face::NegX))
        );
    }

    /// ADR 0047: a fluid never stops the crosshair: one aims from outside, or from
    /// inside, at the block behind it, and a block standing in it is hit as itself.
    #[test]
    fn the_crosshair_goes_through_a_fluid() {
        use game_voxel::{ChunkPos, ChunkStorage, Face};
        let registry = crate::content::load_shipped_registry().expect("shipped content loads");
        let fluid = registry
            .type_of("mossholm_survival:water")
            .and_then(|block| registry.default_state(block))
            .expect("the pack's fluid");
        let stone = registry.id_of("mossholm_survival:stone").expect("a cube");
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        for x in 1..4 {
            assert!(world.set_fluid(BlockPos::new(x, 1, 1), fluid).is_some());
        }
        world.set_block(BlockPos::new(4, 1, 1), stone);
        let cell = |p| chunks::ray_cell(&world, &registry, p);
        for x in [0.5, 2.5] {
            let eye = Vec3::new(x, 1.5, 1.5);
            let hit = aim(eye, Vec3::X, eye, REACH, cell).unwrap();
            assert_eq!(
                (hit.block, hit.face),
                (BlockPos::new(4, 1, 1), Some(Face::NegX))
            );
        }
    }

    #[test]
    fn reach_is_measured_to_the_closest_point() {
        let eye = Vec3::new(0.5, 1.62, 0.5);
        // Block x in [5, 6): closest point 4.5 away, centre 5 away.
        assert!(within_reach(eye, BlockPos::new(5, 1, 0), REACH));
        // Block x in [6, 7): 5.5 away.
        assert!(!within_reach(eye, BlockPos::new(6, 1, 0), REACH));
        // Diagonal: closest corner (5, 5) is (4.5, 4.5) away, about 6.36.
        assert!(!within_reach(eye, BlockPos::new(5, 1, 5), REACH));
        // The block the eye is in.
        assert!(within_reach(eye, BlockPos::new(0, 1, 0), REACH));
    }

    #[test]
    fn blocks_between_the_camera_and_the_character_are_ignored() {
        // Camera at z = 10.5 looking towards -Z; eye at z = 4.5. A block at z = 7 is between
        // them, the one at z = 1 is in front of the character.
        let hit = aim(
            Vec3::new(0.5, 1.5, 10.5),
            Vec3::NEG_Z,
            Vec3::new(0.5, 1.5, 4.5),
            REACH,
            |p| full_if(p.z == 7 || p.z == 1),
        );
        assert_eq!(hit.map(|h| h.block), Some(BlockPos::new(0, 1, 1)));
    }

    #[test]
    fn out_of_reach_blocks_are_rejected() {
        let hit = aim(
            Vec3::new(0.5, 1.5, 10.5),
            Vec3::NEG_Z,
            Vec3::new(0.5, 1.5, 4.5),
            REACH,
            |p| full_if(p.z == -2),
        );
        // Closest point z = -1 is 5.5 from the eye.
        assert_eq!(hit, None);
    }

    /// A click on a mixed cell breaks the part its hit lands on (`BreakPart` with
    /// the entry point in 1/256 of the cell), a click on a single block the whole block, and a
    /// mixed cell hit from inside (no face) breaks nothing.
    /// ADR 0041: a click on a block with a transition (a gate) is an interact carrying the
    /// state seen there; on any other block, nothing (the click places).
    #[test]
    fn a_click_on_a_gate_is_an_interact_with_the_state_seen() {
        use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
        use game_voxel::{ChunkPos, ChunkStorage, Face};
        let gate = r#"(color: (1, 2, 3),
            properties: { "open": enum(["closed", "front", "back"]) },
            components: [orientable(family: horizontal), swing(property: "open")])"#;
        let registry = game_content::blocks::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("gate.ron", gate),
                ("stone.ron", "(color: (1, 1, 1))"),
            ],
        )
        .unwrap();
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        let (at_gate, at_stone) = (BlockPos::new(1, 1, 1), BlockPos::new(2, 1, 1));
        let closed = registry
            .id_of("mossholm:gate[facing=north,open=closed]")
            .unwrap();
        world.set_block(at_gate, closed);
        world.set_block(at_stone, registry.id_of("mossholm:stone").unwrap());
        let hit = |block: BlockPos| RayHit {
            block,
            face: Some(Face::PosY),
            point: [block.x as f32 + 0.5, 2.0, block.z as f32 + 0.25],
            distance: 1.0,
        };
        assert_eq!(
            interact_edit(&world, &registry, &hit(at_gate), false, None),
            Some(Edit::Interact {
                block: at_gate,
                face: Face::PosY,
                hit: [128, 255, 64],
                expected: closed,
            })
        );
        // Sneaking places against it.
        assert_eq!(
            interact_edit(&world, &registry, &hit(at_gate), true, None),
            None
        );
        assert_eq!(
            interact_edit(&world, &registry, &hit(at_stone), false, None),
            None
        );
    }

    /// ADR 0041's amendment: a click presses a block where its `interact` answers, sneaking as
    /// it says, also when nothing is left to change; anywhere else the click places.
    #[test]
    fn a_click_presses_where_the_block_answers() {
        use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
        use game_voxel::{ChunkPos, ChunkStorage, Face};
        let at = BlockPos::new(1, 1, 1);
        let presses = |sneaking: &str, face: Face, sneak: bool, on: bool| {
            let block = format!(
                r#"(color: (1, 2, 3), properties: {{ "on": bool }}, components: [interact(
                    property: "on", action: set(value: "true"), faces: [up],
                    sneaking: {sneaking})])"#
            );
            let files = [
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("switch.ron", block.as_str()),
            ];
            let registry =
                game_content::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files)
                    .unwrap();
            let mut world = VoxelWorld::default();
            world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
            let state = registry
                .id_of(&format!("mossholm:switch[on={on}]"))
                .unwrap();
            world.set_block(at, state);
            let hit = RayHit {
                block: at,
                face: Some(face),
                point: [1.5, 1.5, 1.5],
                distance: 1.0,
            };
            interact_edit(&world, &registry, &hit, sneak, None).is_some()
        };
        for (sneaking, standing, sneaks) in [
            ("refused", true, false),
            ("either", true, true),
            ("required", false, true),
        ] {
            for on in [false, true] {
                assert_eq!(
                    presses(sneaking, Face::PosY, false, on),
                    standing,
                    "{sneaking}"
                );
                assert_eq!(
                    presses(sneaking, Face::PosY, true, on),
                    sneaks,
                    "{sneaking}"
                );
                assert!(!presses(sneaking, Face::PosX, false, on), "{sneaking}");
            }
        }
    }

    #[test]
    fn a_click_on_a_mixed_cell_breaks_the_part_it_hits() {
        use game_voxel::{Cell, ChunkPos, ChunkStorage, Face};
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        let (mixed, single) = (BlockPos::new(1, 1, 1), BlockPos::new(2, 1, 1));
        world.set_cell(
            mixed,
            Cell {
                first: BlockId(3),
                second: BlockId(4),
            },
        );
        world.set_block(single, BlockId(3));
        let hit = |block: BlockPos, face, point| RayHit {
            block,
            face,
            point,
            distance: 1.0,
        };
        assert_eq!(
            break_edit(&world, &hit(mixed, Some(Face::PosY), [1.5, 2.0, 1.25])),
            Some(Edit::BreakPart {
                block: mixed,
                face: Face::PosY,
                hit: [128, 255, 64],
            })
        );
        assert_eq!(
            break_edit(&world, &hit(single, Some(Face::PosY), [2.5, 2.0, 1.5])),
            Some(Edit::Break { block: single })
        );
        assert_eq!(break_edit(&world, &hit(mixed, None, [1.5, 1.5, 1.5])), None);
    }

    /// Flipped on purpose (ADR 0035; the test that
    /// characterized it said a side click needed a support behind the plant). A plant at
    /// (0, 1, 0) on solid ground, air all around: clicked on its east face or from above, the
    /// placement names the plant's cell and the shared rules replace the plant there.
    #[test]
    fn a_side_click_on_a_plant_replaces_it() {
        use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
        use game_sim::{EditCooldown, Tick, VoxelWorld};
        use game_voxel::{BlockFlags, ChunkPos, ChunkStorage, Face};
        let registry = game_content::blocks::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "plant.ron",
                    "(solid: false, opaque: false, color: (0, 9, 0), components: [replaceable])",
                ),
                ("stone.ron", "(color: (1, 1, 1))"),
            ],
        )
        .unwrap();
        let (stone, plant) = (
            registry.id_of("mossholm:stone").unwrap(),
            registry.id_of("mossholm:plant").unwrap(),
        );
        assert!(registry.is(plant, BlockFlags::REPLACEABLE));
        let fresh = || {
            let mut world = VoxelWorld::default();
            for x in [-1, 0] {
                world.insert_chunk(ChunkPos::new(x, 0, 0), ChunkStorage::default());
            }
            world.set_block(BlockPos::new(0, 0, 0), stone);
            world.set_block(BlockPos::new(0, 1, 0), plant);
            world
        };
        let click = |face, point| RayHit {
            block: BlockPos::new(0, 1, 0),
            face: Some(face),
            point,
            distance: 1.0,
        };
        let place = |world: &mut VoxelWorld, hit: RayHit| {
            let edit = place_edit(&hit, stone, 0, 0.0, false).unwrap();
            let result = game_sim::try_edit(
                world,
                &registry,
                edit,
                &[],
                &mut EditCooldown::default(),
                Tick(100),
            );
            (
                edit,
                result.map(|applied| (applied.pos, applied.old.first, applied.new.first)),
            )
        };
        let replaced = Ok((BlockPos::new(0, 1, 0), plant, stone));
        // From the east side: the plant's cell, though (-1, 1, 0) behind it is air.
        let (edit, result) = place(&mut fresh(), click(Face::PosX, [1.0, 1.5, 0.5]));
        assert_eq!(edit.targeted(), BlockPos::new(0, 1, 0));
        assert_eq!(result, replaced);
        // From above: the same.
        let (_, result) = place(&mut fresh(), click(Face::PosY, [0.5, 2.0, 0.5]));
        assert_eq!(result, replaced);
    }

    /// Its corners turn counter-clockwise seen from above, so what lies on it is over it.
    #[test]
    fn an_incline_looks_up() {
        for toward in [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ] {
            let shape = Shape::rising(toward, 4, 12).unwrap();
            let corners = incline(shape.ramp().unwrap());
            let normal = (corners[1] - corners[0]).cross(corners[3] - corners[0]);
            assert!(normal.y > 0.0, "{toward:?}");
            let [low, _, high, _] = corners.map(|corner| corner.y);
            assert_eq!((low, high), (0.25, 0.75), "{toward:?}");
        }
    }
}
