//! The interest cylinder: which chunks a player should have, and in which order to send them.

use game_voxel::ChunkPos;

/// Extra chunks, horizontally and vertically, a sent chunk is kept before it is unloaded
/// (ADR 0014: load inside `(R, H)`, unload only outside `(R + 2, H + 2)`).
pub const HYSTERESIS: i32 = 2;

/// Largest accepted horizontal radius, in chunks (~3 200 columns per layer).
pub const MAX_STREAMING_RADIUS: i32 = 32;
/// Largest accepted vertical half-height, in chunks: the world is 32 layers high.
pub const MAX_HALF_HEIGHT: i32 = 16;

/// Cylinder of chunks the server sends around a player's chunk (the *sent* region).
///
/// A chunk at offset `(dx, dy, dz)` from the centre chunk is inside when
/// `dx² + dz² <= radius²` (distance between chunk centres, in chunks) and `|dy| <= half_height`,
/// and it is in the world ([`ChunkPos::is_in_world`]).
///
/// The client meshes a chunk only once its 26 neighbours are loaded (ADR 0014), so it draws
/// less than it receives: see [`Interest::drawn`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Interest {
    radius: i32,
    half_height: i32,
}

impl Default for Interest {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Interest {
    /// ADR 0014 starting values: `R = 8`, `H = 4` (1 773 chunks away from the world bounds).
    pub const DEFAULT: Self = Self {
        radius: 8,
        half_height: 4,
    };

    /// `None` unless `2 <= radius <= MAX_STREAMING_RADIUS` and `1 <= half_height <= MAX_HALF_HEIGHT`:
    /// the lower bounds keep [`Interest::drawn`] non-empty.
    pub const fn new(radius: i32, half_height: i32) -> Option<Self> {
        if 2 <= radius
            && radius <= MAX_STREAMING_RADIUS
            && 1 <= half_height
            && half_height <= MAX_HALF_HEIGHT
        {
            Some(Self {
                radius,
                half_height,
            })
        } else {
            None
        }
    }

    pub const fn radius(self) -> i32 {
        self.radius
    }

    pub const fn half_height(self) -> i32 {
        self.half_height
    }

    /// Region the client can draw: every chunk in it has its 26 neighbours in `self` (or out of
    /// the world). One ring less vertically, two horizontally: the diagonal neighbour
    /// `(R, ±1)` of `(R - 1, 0)` is outside the disc of radius `R`, while the neighbours of
    /// a disc of radius `R - 2` stay within `R - 2 + √2 < R`.
    pub const fn drawn(self) -> Self {
        Self {
            radius: self.radius - 2,
            half_height: self.half_height - 1,
        }
    }

    /// Region outside which a chunk the client has is unloaded: `self` grown by [`HYSTERESIS`].
    pub const fn retained(self) -> Self {
        Self {
            radius: self.radius + HYSTERESIS,
            half_height: self.half_height + HYSTERESIS,
        }
    }

    /// Whether `pos` is in this cylinder around `centre`. Total for every `i32`.
    pub fn contains(self, centre: ChunkPos, pos: ChunkPos) -> bool {
        let d = |a: i32, b: i32| i64::from(a) - i64::from(b);
        let (dx, dy, dz) = (d(pos.x, centre.x), d(pos.y, centre.y), d(pos.z, centre.z));
        let radius = i64::from(self.radius);
        pos.is_in_world()
            && dx * dx + dz * dz <= radius * radius
            && dy.abs() <= i64::from(self.half_height)
    }

    /// Every chunk of the cylinder around `centre`, nearest first: sorted by squared distance
    /// between chunk centres, ties broken by `ChunkPos`'s order. Bounded by the radius caps.
    pub fn wanted(self, centre: ChunkPos) -> Vec<ChunkPos> {
        let (r, h) = (self.radius, self.half_height);
        let mut chunks = Vec::new();
        for dy in -h..=h {
            for dz in -r..=r {
                for dx in -r..=r {
                    // Saturation only moves far out of the world, which `contains` rejects.
                    let pos = ChunkPos::new(
                        centre.x.saturating_add(dx),
                        centre.y.saturating_add(dy),
                        centre.z.saturating_add(dz),
                    );
                    if self.contains(centre, pos) {
                        chunks.push(pos);
                    }
                }
            }
        }
        chunks.sort_unstable_by_key(|&pos| (distance_squared(centre, pos), pos));
        chunks
    }
}

/// Squared distance between the centres of two chunks, in chunks. Total for every `i32`.
pub fn distance_squared(a: ChunkPos, b: ChunkPos) -> i64 {
    let d = |a: i32, b: i32| i64::from(a) - i64::from(b);
    let (dx, dy, dz) = (d(a.x, b.x), d(a.y, b.y), d(a.z, b.z));
    dx * dx + dy * dy + dz * dz
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeSet;

    fn any_interest() -> impl Strategy<Value = Interest> {
        (2..=6, 1..=4).prop_map(|(r, h)| Interest::new(r, h).unwrap())
    }

    /// Centres near the origin, near the world bounds and anywhere in `i32`.
    fn any_centre() -> impl Strategy<Value = ChunkPos> {
        let axis = prop_oneof![-3..3, 1020..1030, -1030..-1020, any::<i32>()];
        let layer = prop_oneof![-20..20, any::<i32>()];
        (axis.clone(), layer, axis).prop_map(|(x, y, z)| ChunkPos::new(x, y, z))
    }

    #[test]
    fn default_cylinder_size() {
        // Gauss circle: 197 columns within radius 8, times 9 layers.
        let wanted = Interest::DEFAULT.wanted(ChunkPos::new(0, 0, 0));
        assert_eq!(wanted.len(), 1773);
        assert_eq!(wanted.first(), Some(&ChunkPos::new(0, 0, 0)));
        // Against the floor of the world (layers -16..16): only 5 layers remain.
        assert_eq!(
            Interest::DEFAULT.wanted(ChunkPos::new(0, -16, 0)).len(),
            197 * 5
        );
    }

    #[test]
    fn new_rejects_out_of_range() {
        assert_eq!(Interest::new(1, 4), None);
        assert_eq!(Interest::new(8, 0), None);
        assert_eq!(Interest::new(MAX_STREAMING_RADIUS + 1, 4), None);
        assert_eq!(Interest::new(8, MAX_HALF_HEIGHT + 1), None);
        assert_eq!(Interest::new(8, 4), Some(Interest::DEFAULT));
    }

    proptest! {
        #[test]
        fn wanted_is_in_world(interest in any_interest(), centre in any_centre()) {
            for pos in interest.wanted(centre) {
                prop_assert!(pos.is_in_world(), "{pos:?}");
            }
        }

        #[test]
        fn wanted_is_exactly_the_cylinder(interest in any_interest(), centre in any_centre()) {
            let wanted = interest.wanted(centre);
            let set: BTreeSet<_> = wanted.iter().copied().collect();
            prop_assert_eq!(set.len(), wanted.len(), "duplicates");

            // Brute force over the world bounds near the centre (chunk coords: x, z in
            // -1024..1024, y in -16..16).
            let (r, h) = (interest.radius(), interest.half_height());
            let span = |c: i32, e: i32, lo: i32, hi: i32| {
                let c = c.clamp(lo - e - 1, hi + e);
                (c - e - 1).max(lo)..(c + e + 2).min(hi)
            };
            let mut expected = BTreeSet::new();
            for x in span(centre.x, r, -1024, 1024) {
                for y in span(centre.y, h, -16, 16) {
                    for z in span(centre.z, r, -1024, 1024) {
                        let (dx, dy, dz) = (
                            i64::from(x) - i64::from(centre.x),
                            i64::from(y) - i64::from(centre.y),
                            i64::from(z) - i64::from(centre.z),
                        );
                        let r = i64::from(r);
                        if dx * dx + dz * dz <= r * r && dy.abs() <= i64::from(h) {
                            expected.insert(ChunkPos::new(x, y, z));
                        }
                    }
                }
            }
            prop_assert_eq!(set, expected);
        }

        #[test]
        fn wanted_is_nearest_first(interest in any_interest(), centre in any_centre()) {
            let wanted = interest.wanted(centre);
            for pair in wanted.windows(2) {
                let key = |p: ChunkPos| (distance_squared(centre, p), p);
                prop_assert!(key(pair[0]) < key(pair[1]), "{:?}", pair);
            }
        }

        #[test]
        fn drawn_neighbours_are_sent(interest in any_interest(), centre in any_centre()) {
            let sent: BTreeSet<_> = interest.wanted(centre).into_iter().collect();
            for pos in interest.drawn().wanted(centre) {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        for dx in -1..=1 {
                            let n = ChunkPos::new(pos.x + dx, pos.y + dy, pos.z + dz);
                            prop_assert!(!n.is_in_world() || sent.contains(&n), "{pos:?} {n:?}");
                        }
                    }
                }
            }
        }

        #[test]
        fn retained_contains_sent(
            interest in any_interest(),
            centre in any_centre(),
            step in (-1..=1, -1..=1, -1..=1),
        ) {
            // A player moving to any adjacent chunk keeps every chunk it was sent.
            let next = ChunkPos::new(
                centre.x.saturating_add(step.0),
                centre.y.saturating_add(step.1),
                centre.z.saturating_add(step.2),
            );
            for pos in interest.wanted(centre) {
                prop_assert!(interest.retained().contains(next, pos), "{pos:?}");
            }
        }
    }
}
