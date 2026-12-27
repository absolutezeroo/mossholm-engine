//! A block that swings and one that a press changes: open, closed, never on a player, once for each
//! interact.

use super::*;

/// A gate (ADR 0041): a thin panel across its cell when closed, no collision when open (the same
/// panel still aimed at), swung by an interact.
const GATE: &str = r#"(
    color: (1, 2, 3),
    properties: { "open": enum(["closed", "front", "back"]) },
    components: [
        orientable(family: horizontal),
        swing(property: "open"),
        shape(collision: boxes([(0, 0, 7, 16, 16, 9)])),
    ],
    permutations: [(
        when: { "open": ["front", "back"] },
        components: [shape(collision: empty, selection: boxes([(0, 0, 7, 16, 16, 9)]))],
    )],
)"#;

const GATE_AT: BlockPos = BlockPos::new(1, 1, 1);

/// Stone under x, z in 0..4, an east-facing closed gate at `GATE_AT`.
fn gate_scene() -> (BlockRegistry, VoxelWorld) {
    let registry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("gate.ron", GATE),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let stone = registry.id_of("mossholm:stone").unwrap();
    for x in 0..4 {
        for z in 0..4 {
            world.set_block(BlockPos::new(x, 0, z), stone);
        }
    }
    let gate = registry
        .id_of("mossholm:gate[facing=east,open=closed]")
        .unwrap();
    world.set_block(GATE_AT, gate);
    (registry, world)
}

fn gate(registry: &BlockRegistry, open: &str) -> BlockId {
    registry
        .id_of(&format!("mossholm:gate[facing=east,open={open}]"))
        .unwrap()
}

/// An interact on the gate's east face (its panel's), expecting `expected`.
fn interact(expected: BlockId) -> Edit {
    Edit::Interact {
        block: GATE_AT,
        face: Face::PosX,
        hit: [144, 128, 128],
        expected,
    }
}

fn apply(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    players: &[Aabb],
    actor: Option<&Aabb>,
) -> Result<crate::Applied, EditError> {
    crate::try_edit_by(
        world,
        registry,
        edit,
        players,
        actor.map(|body| crate::Actor { body, hand: None }),
        &mut crate::EditCooldown::default(),
        crate::Tick(0),
    )
}

/// ADR 0041: a closed gate opens away from the player (one standing in front, east of an
/// east-facing gate, opens it toward the back; one behind, toward the front), and closes.
#[test]
fn a_gate_opens_away_from_the_player_and_closes() {
    let (registry, mut world) = gate_scene();
    let closed = gate(&registry, "closed");
    let in_front = player([2.5, 1.0, 1.5]);
    let applied = apply(
        &mut world,
        &registry,
        interact(closed),
        &[in_front],
        Some(&in_front),
    );
    assert_eq!(applied.unwrap().new.first, gate(&registry, "back"));
    let closed_again = apply(
        &mut world,
        &registry,
        interact(gate(&registry, "back")),
        &[in_front],
        Some(&in_front),
    );
    assert_eq!(closed_again.unwrap().new.first, closed);
    let behind = player([0.4, 1.0, 1.5]);
    let applied = apply(
        &mut world,
        &registry,
        interact(closed),
        &[behind],
        Some(&behind),
    );
    assert_eq!(applied.unwrap().new.first, gate(&registry, "front"));
}

/// Two interacts expecting one state (two players in one frame, or a duplicated request): the
/// first applies, the second is refused as stale, never undoing the first.
#[test]
fn a_second_interact_on_the_same_state_is_refused() {
    let (registry, mut world) = gate_scene();
    let closed = gate(&registry, "closed");
    let one = player([2.5, 1.0, 1.5]);
    let other = player([2.5, 1.0, 2.5]);
    apply(
        &mut world,
        &registry,
        interact(closed),
        &[one, other],
        Some(&one),
    )
    .unwrap();
    assert_eq!(
        apply(
            &mut world,
            &registry,
            interact(closed),
            &[one, other],
            Some(&other)
        ),
        Err(EditError::Stale)
    );
    assert_eq!(world.block(GATE_AT), Some(gate(&registry, "back")));
}

/// A gate never closes on anyone, the one closing it included; opening is never refused.
#[test]
fn a_gate_never_closes_on_a_player() {
    let (registry, mut world) = gate_scene();
    let open = gate(&registry, "front");
    world.set_block(GATE_AT, open);
    let inside = player([1.5, 1.0, 1.5]);
    let outside = player([3.5, 1.0, 3.5]);
    for actor in [inside, outside] {
        assert_eq!(
            apply(
                &mut world,
                &registry,
                interact(open),
                &[inside, outside],
                Some(&actor)
            ),
            Err(EditError::ObstructedByPlayer)
        );
    }
    assert_eq!(world.block(GATE_AT), Some(open));
    // Nobody in it: it closes.
    assert!(
        apply(
            &mut world,
            &registry,
            interact(open),
            &[outside],
            Some(&outside)
        )
        .is_ok()
    );
}

/// An interact on a block no transition changes, or whose hit misses the aimed state, changes
/// nothing.
#[test]
fn an_interact_needs_a_transition_and_a_hit_on_the_block() {
    let (registry, mut world) = gate_scene();
    let stone = registry.id_of("mossholm:stone").unwrap();
    let on_stone = Edit::Interact {
        block: BlockPos::new(2, 0, 2),
        face: Face::PosY,
        hit: [128, 255, 128],
        expected: stone,
    };
    assert_eq!(
        apply(&mut world, &registry, on_stone, &[], None),
        Err(EditError::NotInteractive)
    );
    let missed = Edit::Interact {
        block: GATE_AT,
        face: Face::PosX,
        hit: [255, 128, 128],
        expected: gate(&registry, "closed"),
    };
    assert_eq!(
        apply(&mut world, &registry, missed, &[], None),
        Err(EditError::TargetChanged)
    );
}

/// ADR 0041's amendment: a press writes what the block's `interact` says; a second press
/// expecting the first state is stale, one on a face or from a state it does not answer does
/// nothing, and none closes a block on a player.
#[test]
fn a_press_changes_a_block_once() {
    let hatch = r#"(color: (1, 2, 3), properties: { "shut": bool },
        components: [interact(property: "shut", action: set(value: "true"), faces: [up])],
        permutations: [(when: { "shut": false }, components: [shape(
            collision: empty, selection: boxes([(0, 0, 0, 16, 16, 16)]))])])"#;
    let registry = game_content::blocks::load_engine_pack(
        game_content::test_support::ENGINE_DIR,
        game_content::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            ("hatch.ron", hatch),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (open, shut) = (
        id("mossholm:hatch[shut=false]"),
        id("mossholm:hatch[shut=true]"),
    );
    let mut world = VoxelWorld::default();
    world.insert_chunk(
        game_voxel::ChunkPos::new(0, 0, 0),
        game_voxel::ChunkStorage::default(),
    );
    world.set_block(GATE_AT, open);
    let press = |face, expected| Edit::Interact {
        block: GATE_AT,
        face,
        hit: if face == Face::PosY {
            [128, 255, 128]
        } else {
            [255, 128, 128]
        },
        expected,
    };
    let inside = player([1.5, 1.0, 1.5]);
    let mut run = |edit, players: &[Aabb]| apply(&mut world, &registry, edit, players, None);
    let top = press(Face::PosY, open);
    assert_eq!(run(top, &[inside]), Err(EditError::ObstructedByPlayer));
    let side = press(Face::PosX, open);
    assert_eq!(run(side, &[]), Err(EditError::NotInteractive));
    assert_eq!(run(top, &[]).unwrap().new.first, shut);
    assert_eq!(run(top, &[]), Err(EditError::Stale));
    let again = press(Face::PosY, shut);
    assert_eq!(run(again, &[]), Err(EditError::NotInteractive));
}
