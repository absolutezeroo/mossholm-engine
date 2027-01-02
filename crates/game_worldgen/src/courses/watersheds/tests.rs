//! The watersheds of the frozen land, held against its courses.

use std::collections::BTreeMap;

use crate::WorldGenerator;
use crate::courses::tests::with;
use crate::tests::{registry, settings};

#[test]
fn a_course_stays_in_the_watershed_of_its_mouth() {
    let generator = WorldGenerator::new(42, &with(|_| {}), &registry()).unwrap();
    let (courses, sheds) = (
        generator.courses().unwrap(),
        generator.watersheds().unwrap(),
    );
    assert_eq!(sheds.grid(), courses.grid());
    let of = |node: u32| sheds.outlets()[node as usize];
    // From the sea up: the mouth each course ends at is known before what flows to it.
    let mut mouths = BTreeMap::new();
    for reach in courses.reaches() {
        let mouth = match mouths.get(&reach.to.node) {
            Some(&mouth) if !reach.to.outlet => mouth,
            _ => reach.to.node,
        };
        mouths.insert(reach.from.node, mouth);
        assert_eq!(of(reach.from.node), Some(mouth), "{reach:?}");
    }
    assert!(mouths.len() > 100, "{}", mouths.len());
}

#[test]
fn all_the_land_drains_into_the_sea_and_the_sea_nowhere() {
    let generator = WorldGenerator::new(42, &with(|_| {}), &registry()).unwrap();
    let (courses, sheds) = (
        generator.courses().unwrap(),
        generator.watersheds().unwrap(),
    );
    let outlets = sheds.outlets();
    assert_eq!(outlets.len(), (courses.side() * courses.side()) as usize);
    let land: Vec<u32> = outlets.iter().flatten().copied().collect();
    assert_eq!(land.len(), courses.land());
    assert!(land.iter().all(|&end| outlets[end as usize].is_none()));
    assert_eq!(generator.watersheds(), Some(sheds));
}

#[test]
fn a_land_without_courses_has_no_watershed() {
    let generator = WorldGenerator::new(42, &settings(), &registry()).unwrap();
    assert_eq!(generator.watersheds(), None);
}
