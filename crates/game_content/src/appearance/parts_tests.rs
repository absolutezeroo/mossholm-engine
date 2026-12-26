//! A speleothem's parts each drawn with their own textures (`parts`, ADR 0022 amendment of
//! 2026-12-21): the look follows the part the stack gives, as the shapes do, and is refused
//! where no stack names a part.

use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, Face,
    appearance::{BlockAppearance, FaceFlags},
    mesher::{PaddedChunk, mesh_greedy, mesh_naive},
    shape::ShapeVariant,
};

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST, game_looks, shipped_registry};

/// The layer of the shipped packs' texture `name`.
fn layer(resolved: &ResolvedAppearances, name: &str) -> u16 {
    let name = format!("mossholm_survival:{name}");
    let i = resolved.textures.iter().position(|t| *t == name).unwrap();
    u16::try_from(i + 1).unwrap()
}

fn id(registry: &BlockRegistry, name: &str) -> BlockId {
    registry.id_of(name).unwrap()
}

/// Bit 0 below, bit 1 above: the stack's vertical mask (`variant_at`).
fn connected(below: bool, above: bool) -> Option<ShapeVariant> {
    Some(ShapeVariant::Connected(
        u8::from(below) | u8::from(above) << 1,
    ))
}

#[test]
fn a_speleothems_parts_follow_its_stack() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    let [base, middle, tip] =
        ["base", "middle", "tip"].map(|part| layer(&resolved, &format!("dripstone_spike_{part}")));
    let side = |id: BlockId, variant| resolved.blocks.get_variant(id, variant).face(Face::PosX);
    let up = id(&registry, "mossholm_survival:dripstone_spike[half=bottom]");
    let down = id(&registry, "mossholm_survival:dripstone_spike[half=top]");
    // A stalagmite: more stack above only is the base (rock below), both the middle, nothing
    // above the tip, alone a tip; the same part as its shapes take.
    assert_eq!(side(up, connected(false, true)).layer, base);
    assert_eq!(side(up, connected(true, true)).layer, middle);
    assert_eq!(side(up, connected(true, false)).layer, tip);
    assert_eq!(side(up, connected(false, false)).layer, tip);
    // A stalactite hangs: the stack below only is its base.
    assert_eq!(side(down, connected(true, false)).layer, base);
    assert_eq!(side(down, connected(false, true)).layer, tip);
    // Painted as a stalagmite: a hanging one's sides turn half a turn, its caps do not.
    for face in [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ] {
        let look = resolved.blocks.get_variant(down, connected(true, false));
        assert_eq!(look.face(face).flags.quarter_turns(), 2, "{face:?}");
        let look = resolved.blocks.get_variant(up, connected(false, true));
        assert_eq!(look.face(face).flags.quarter_turns(), 0, "{face:?}");
    }
    let cap = layer(&resolved, "dripstone_block");
    for state in [up, down] {
        for variant in [connected(false, true), connected(true, true), None] {
            let look = resolved.blocks.get_variant(state, variant);
            for face in [Face::PosY, Face::NegY] {
                assert_eq!(look.face(face).layer, cap);
                assert_eq!(look.face(face).flags.quarter_turns(), 0);
            }
        }
    }
    // Without a variant (an item, a reader that knows no stack): the file's own `textures`.
    assert_eq!(side(up, None).layer, middle);
    // The stone spike draws its own grey parts.
    let stone = id(&registry, "mossholm_survival:stone_spike[half=bottom]");
    assert_eq!(
        side(stone, connected(false, true)).layer,
        layer(&resolved, "stone_spike_base")
    );
    // A client resolving the server's registry draws the same.
    let tolerant = parse_appearances(&[game_looks()])
        .unwrap()
        .resolve(&registry);
    assert_eq!(tolerant.blocks, resolved.blocks);
}

/// End to end: a stalagmite of three on stone, meshed by both meshers, shows its base, middle
/// and tip on its sides from the bottom up.
#[test]
fn a_meshed_stack_shows_its_three_parts() {
    let registry = shipped_registry();
    let resolved = load_appearances(&[game_looks()], &registry).unwrap();
    let [base, middle, tip] =
        ["base", "middle", "tip"].map(|part| layer(&resolved, &format!("dripstone_spike_{part}")));
    let spike = id(&registry, "mossholm_survival:dripstone_spike[half=bottom]");
    let stone = id(&registry, "mossholm_survival:stone");
    let sample = PaddedChunk::sample(ChunkPos::new(0, 0, 0), |pos| match pos {
        BlockPos { x: 4, y: 4, z: 4 } => stone,
        BlockPos {
            x: 4,
            y: 5..=7,
            z: 4,
        } => spike,
        _ => BlockId::AIR,
    });
    for mesh in [
        mesh_naive(&sample, &registry, &resolved.blocks),
        mesh_greedy(&sample, &registry, &resolved.blocks),
    ] {
        // The layers of the faces looking +X in each cell of the stack: every quad's four
        // vertices, its cell the floor of its centre's height (a face on a cell's boundary
        // belongs to one cell only).
        let layers_at = |y: i32| -> BTreeSet<u16> {
            (0..mesh.positions.len() / 4)
                .filter(|&quad| {
                    let corners = &mesh.positions[quad * 4..quad * 4 + 4];
                    let centre_y = corners.iter().map(|p| p[1]).sum::<f32>() / 4.0;
                    mesh.normals[quad * 4] == [1.0, 0.0, 0.0]
                        && centre_y.floor() == y as f32
                        && corners.iter().all(|p| p[0] > 4.0 && p[0] < 5.0)
                })
                .map(|quad| mesh.textures[quad * 4].layer)
                .collect()
        };
        assert_eq!(layers_at(5), BTreeSet::from([base]));
        assert_eq!(layers_at(6), BTreeSet::from([middle]));
        assert_eq!(layers_at(7), BTreeSet::from([tip]));
    }
}

/// A registry of air and `mossholm:a`, a plain block, and `mossholm:spike`, a speleothem.
fn small_registry() -> BlockRegistry {
    let files = [
        ("a.ron", "(color: (1, 2, 3))"),
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "spike.ron",
            r#"(color: (1, 2, 3), opaque: false, components: [
                half,
                connects(group: "mossholm:spikes"),
                tapered(base: [(2, 0, 2, 14, 16, 14)], middle: [(4, 0, 4, 12, 16, 12)],
                    tip: [(6, 0, 6, 10, 16, 10)]),
            ])"#,
        ),
    ];
    crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
}

const TEXTURES: &[&str] = &["dirt.png", "grass_top.png", "stone.png"];
const PARTS: &str = r#"parts: (base: all("dirt"), middle: all("stone"), tip: all("dirt"))"#;

fn errors(files: &[(&str, &str)]) -> Vec<ContentError> {
    match load_engine_appearances(ENGINE_DIR, &small_registry(), files, TEXTURES) {
        Err(LoadError::Invalid(errors)) => errors,
        other => panic!("expected errors, got {other:?}"),
    }
}

#[test]
fn parts_are_refused_where_no_stack_names_them() {
    let spike = format!("(textures: all(\"stone\"),\n{PARTS})");
    let a = ("a.ron", r#"(textures: all("stone"))"#);
    // On a speleothem: loads.
    let resolved = load_engine_appearances(
        ENGINE_DIR,
        &small_registry(),
        &[a, ("spike.ron", &spike)],
        TEXTURES,
    )
    .unwrap();
    let down = small_registry().id_of("mossholm:spike[half=top]").unwrap();
    let look = resolved.blocks.get_variant(down, connected(true, false));
    assert_eq!(look.face(Face::PosX).layer, 1, "the base: dirt");
    // On a plain block: refused at its line.
    let plain = format!("(textures: all(\"stone\"),\n{PARTS})");
    let found = errors(&[("a.ron", &plain), ("spike.ron", &spike)]);
    assert!(
        matches!(&found[..], [ContentError::OutOfRange { at, .. }]
            if at == "content/mossholm/assets/blocks/a.ron:2: parts"),
        "{found:?}"
    );
    // With an overlay: refused, each part draws its own textures.
    let overlaid = format!(
        "(textures: all(\"stone\"),\noverlay: (texture: \"grass_top\", faces: [north]),\n{PARTS})"
    );
    let found = errors(&[a, ("spike.ron", &overlaid)]);
    assert!(
        matches!(&found[..], [ContentError::OutOfRange { at, .. }]
            if at == "content/mossholm/assets/blocks/spike.ron:3: parts"),
        "{found:?}"
    );
    // An unknown texture names its part and face.
    let unknown = "(textures: all(\"stone\"),\nparts: (base: all(\"dirt\"), middle: \
                   all(\"stone\"), tip: top_bottom_side(top: \"dirt\", bottom: \"dirt\", \
                   side: \"rock\")))";
    let found = errors(&[a, ("spike.ron", unknown)]);
    assert!(
        matches!(&found[..], [ContentError::UnknownTexture { at, texture, .. }]
            if at == "content/mossholm/assets/blocks/spike.ron:2: parts.tip.side"
                && texture == "rock"),
        "{found:?}"
    );
    // A server's registry without the speleothem: a local file's parts are ignored, the block
    // keeps its whole look.
    let pack = parse_engine_appearances(ENGINE_DIR, &[a, ("spike.ron", &plain)], TEXTURES).unwrap();
    let tolerant = pack.resolve(&small_registry());
    let a_id = small_registry().id_of("mossholm:a").unwrap();
    assert_eq!(
        tolerant.blocks.get_variant(a_id, connected(true, true)),
        tolerant.blocks.get(a_id)
    );
    assert_ne!(tolerant.blocks.get(a_id), BlockAppearance::MISSING);
    assert!(
        !tolerant
            .blocks
            .get(a_id)
            .face(Face::PosX)
            .flags
            .contains(FaceFlags::OVERLAY)
    );
}
