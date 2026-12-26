//! Light, dampening and sky caps through the snapshot, and past their bounds.

use super::*;

/// ADR 0042: a hostile server's light is refused while decoding: a level past 15, a list
/// neither empty nor one per state.
#[test]
fn a_light_past_its_levels_or_counts_is_refused() {
    let preimage = preimage_of(&typed_lamp());
    let at = preimage
        .windows(7)
        .position(|window| window == [2, 0, 0, 0, 15, 10, 5])
        .unwrap();
    let mut bright = preimage.clone();
    bright[at + 4] = 16;
    assert!(matches!(
        verify_cached(hash_preimage(&bright), &bright),
        Err(SnapshotError::BadLight([16, 10, 5]))
    ));
    let mut short = preimage.clone();
    short[at] = 1;
    assert!(matches!(
        verify_cached(hash_preimage(&short), &short),
        Err(SnapshotError::LightCount {
            lights: 1,
            states: 2
        })
    ));
    // More lights than states: refused by the list's bound, before anything is allocated.
    let mut long = preimage.clone();
    long[at] = 3;
    assert!(matches!(
        verify_cached(hash_preimage(&long), &long),
        Err(SnapshotError::TooMany {
            what: "light of a block type's states",
            ..
        })
    ));
    // Every state dark: the registry keeps no list, so these bytes are not its encoding.
    let mut dark = preimage;
    dark[at + 4..at + 7].copy_from_slice(&[0, 0, 0]);
    assert!(matches!(
        verify_cached(hash_preimage(&dark), &dark),
        Err(SnapshotError::NonCanonical)
    ));
}

/// Review of T1: a hostile sky cap (0, 15, any byte past 14) or option tag is refused, the
/// typed lamp's cap (9) sitting right after its light.
#[test]
fn a_sky_cap_outside_its_levels_or_a_bad_tag_is_refused() {
    let preimage = preimage_of(&typed_lamp());
    let at = preimage
        .windows(6)
        .position(|window| window == [0, 0, 15, 10, 5, 1])
        .unwrap()
        + 5;
    assert_eq!(preimage[at..at + 2], [1, 9]);
    for cap in [0, 15, 200] {
        let mut bad = preimage.clone();
        bad[at + 1] = cap;
        let result = verify_cached(hash_preimage(&bad), &bad);
        assert!(
            matches!(
                result,
                Err(SnapshotError::InvalidRegistry(
                    game_voxel::registry::RegistryError::Type(
                        game_voxel::registry::TypeError::BadSkyCap(_)
                    )
                ))
            ),
            "{cap}: {result:?}"
        );
    }
    let mut tag = preimage;
    tag[at] = 2;
    let result = verify_cached(hash_preimage(&tag), &tag);
    assert!(
        matches!(result, Err(SnapshotError::BadOption(2))),
        "{result:?}"
    );
}

/// ADR 0042's amendment of 2026-12-23: a hostile server's dampening is refused at its byte: a
/// level past 15, a count that is not the states', and a list the registry would not keep.
#[test]
fn a_dampening_is_bounded_and_checked() {
    let registry = crate::blocks::load_engine_pack(
        crate::test_support::ENGINE_DIR,
        crate::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "shade.ron",
                r#"(color: (1, 2, 3), opaque: false, properties: { "shut": bool }, permutations: [
                    (when: { "shut": true }, components: [dampens(level: 7, green: 12, blue: 0)]),
                ])"#,
            ),
        ],
    )
    .unwrap();
    let preimage = preimage_of(&registry);
    // Two states, the open one taking nothing.
    let dampens = [2, 0, 0, 0, 7, 12, 0];
    let at = preimage
        .windows(dampens.len())
        .position(|window| window == dampens)
        .unwrap();
    let verified = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let read = verified(&preimage).unwrap();
    let shut = registry.id_of("mossholm:shade[shut=true]").unwrap();
    assert_eq!(read.registry().dampening(shut).channels(), [7, 12, 0]);
    let refused = |offset: usize, byte: u8| {
        let mut bytes = preimage.clone();
        bytes[at + offset] = byte;
        verified(&bytes).unwrap_err()
    };
    assert_eq!(refused(4, 16), SnapshotError::BadLight([16, 12, 0]));
    assert!(matches!(
        refused(0, 3),
        SnapshotError::TooMany {
            what: "dampening of a block type's states",
            ..
        }
    ));
    let mut none = preimage.clone();
    none[at + 4..at + 7].copy_from_slice(&[0, 0, 0]);
    assert!(matches!(verified(&none), Err(SnapshotError::NonCanonical)));
    // One entry for two states.
    let mut short = preimage;
    short.splice(at..at + 7, [1, 7, 12, 0]);
    assert!(matches!(
        verified(&short),
        Err(SnapshotError::InvalidRegistry(RegistryError::Type(
            game_voxel::registry::TypeError::DampeningCount(_)
        )))
    ));
}
