use super::*;
use crate::test_support::shipped_registry;
use crate::worldgen::{WorldgenSettings, load_worldgen, validate_worldgen};

const SHIPPED_WORLDGEN: &str =
    include_str!("../../../../../../content/mossholm_survival/world/worldgen.ron");

/// The shipped file with one pool family, changed by `change`.
fn with_pool(change: impl FnOnce(&mut CavePools)) -> WorldgenSettings {
    let mut settings = load_worldgen(SHIPPED_WORLDGEN, &shipped_registry()).unwrap();
    let caves = settings.caves.as_mut().unwrap();
    let mut pool = CavePools {
        fluid: "mossholm_survival:water".into(),
        surfaces: PoolSurfaces {
            lowest: -100,
            highest: -20,
            every: 37,
        },
        depth: MAX_POOL_DEPTH,
        bed: MAX_POOL_BED,
        noise: caves.region.as_ref().unwrap().noise.clone(),
        threshold: 0.0,
        mask: None,
        rim: 2.0,
    };
    pool.noise.salt = "test:pools".into();
    change(&mut pool);
    caves.pools = vec![pool];
    settings
}

fn paths(settings: &WorldgenSettings) -> Vec<String> {
    validate_worldgen(settings, &shipped_registry())
        .iter()
        .map(|error| match error {
            ContentError::OutOfRange { at, .. }
            | ContentError::DuplicateId { at, .. }
            | ContentError::UnknownName { at, .. }
            | ContentError::UnknownBlock { at, .. } => at.clone(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_pool_at_its_bounds_loads() {
    assert!(paths(&with_pool(|_| {})).is_empty());
}

#[test]
fn every_pool_rule_is_reported_at_once() {
    let settings = with_pool(|pool| {
        pool.fluid = "mossholm_survival:stone".into();
        pool.noise.period = f32::NAN;
        pool.surfaces.highest = -101;
        pool.surfaces.every = 15;
        pool.depth = 33;
        pool.bed = 0;
        pool.threshold = f32::NAN;
        pool.rim = 0.0;
    });
    let expected = [
        "fluid",
        "noise.period",
        "surfaces",
        "depth",
        "bed",
        "surfaces.every",
        "threshold",
        "rim",
    ]
    .map(|what| format!("caves.pools[0].{what}"));
    assert_eq!(paths(&settings), expected);
}

/// Two heights of one family never touch: a bowl and its bed fit between them.
#[test]
fn surfaces_are_further_apart_than_a_bowl() {
    let settings = with_pool(|pool| pool.surfaces.every = MAX_POOL_DEPTH + MAX_POOL_BED);
    assert_eq!(paths(&settings), ["caves.pools[0].surfaces.every"]);
}

#[test]
fn a_pool_names_a_known_fluid_and_its_own_salt() {
    let unknown = with_pool(|pool| pool.fluid = "mossholm_survival:nothing".into());
    assert_eq!(paths(&unknown), ["caves.pools[0].fluid"]);
    let mut twice = with_pool(|_| {});
    let pools = &mut twice.caves.as_mut().unwrap().pools;
    pools.push(pools[0].clone());
    assert_eq!(paths(&twice), ["caves.pools[1].noise.salt"]);
    let mut many = with_pool(|_| {});
    let pools = &mut many.caves.as_mut().unwrap().pools;
    for i in 0..MAX_CAVE_POOLS {
        let mut pool = pools[0].clone();
        pool.noise.salt = format!("test:pools_{i}");
        pools.push(pool);
    }
    assert_eq!(paths(&many), ["caves.pools"]);
}

#[test]
fn a_pool_is_told_where_by_a_field_without_a_course() {
    let of = |field: &str| paths(&with_pool(|pool| pool.mask = Some(field.into())));
    assert!(of("mossholm_survival:is_icy").is_empty());
    assert_eq!(of("test:none"), ["caves.pools[0].where"]);
    assert_eq!(of("mossholm_survival:is_delta"), ["caves.pools[0].where"]);
}
