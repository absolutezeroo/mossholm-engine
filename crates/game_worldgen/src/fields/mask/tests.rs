//! What a mask holds, asked in each of its ways.

use super::super::tests::settings_of;
use super::*;

#[test]
fn a_mask_holds_what_is_above_0() {
    let settings = settings_of(&[("t:a", "x")]);
    let graph = settings.field_graph().unwrap();
    // 0 itself is outside.
    let places = [(-3, 5), (0, 5), (1, 5), (40, 5)];
    for (field, expected) in [
        (None, [true; 4]),
        (Some("t:a"), [false, false, true, true]),
        (Some("t:gone"), [false; 4]),
    ] {
        let mask = Mask::new(42, &graph, field);
        assert_eq!(places.map(|(x, z)| mask.is_at(x, z)), expected, "{field:?}");
        let mut kept = places.to_vec();
        mask.retain(&mut kept, |&place| place);
        let alone = places.into_iter().zip(expected);
        let alone = alone.filter_map(|(place, holds)| holds.then_some(place));
        assert_eq!(kept, alone.collect::<Vec<_>>(), "{field:?}");
    }
}
