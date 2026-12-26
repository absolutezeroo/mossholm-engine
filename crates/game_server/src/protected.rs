//! The areas mods protect (ADR 0050): inside one, only the players it lists may break or place,
//! and use what is there unless the area says anyone may. The server keeps and applies them,
//! not the script that asked for them: a script that fails opens nothing.
//!
//! It judges what players ask alone, by the cell their edit changes: what the world does on its
//! own (a fall, a flow, a push) and what a script sets are not asked of it.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_protocol::PlayerId;
use game_voxel::BlockPos;

/// The players one area lists, at most.
pub(crate) const MAX_ALLOWED: usize = 64;
/// The first byte of a saved area: what it means never changes.
const FORMAT: u8 = 1;

/// A box of cells, its corners included.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Area {
    min: (i32, i32, i32),
    max: (i32, i32, i32),
    /// Who may act inside, by number.
    allowed: Vec<u32>,
    /// Whether anyone may use what is there: what opens or is pressed.
    usable: bool,
}

impl Area {
    /// The box between two cells, given in any order. Past [`MAX_ALLOWED`], nobody more is
    /// listed.
    pub(crate) fn new(first: BlockPos, second: BlockPos, allowed: &[u32], usable: bool) -> Self {
        Self {
            min: (
                first.x.min(second.x),
                first.y.min(second.y),
                first.z.min(second.z),
            ),
            max: (
                first.x.max(second.x),
                first.y.max(second.y),
                first.z.max(second.z),
            ),
            allowed: allowed.iter().copied().take(MAX_ALLOWED).collect(),
            usable,
        }
    }

    fn holds(&self, at: BlockPos) -> bool {
        (self.min.0..=self.max.0).contains(&at.x)
            && (self.min.1..=self.max.1).contains(&at.y)
            && (self.min.2..=self.max.2).contains(&at.z)
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut saved = vec![FORMAT, u8::from(self.usable)];
        let (min, max) = (self.min, self.max);
        for side in [min.0, min.1, min.2, max.0, max.1, max.2] {
            saved.extend_from_slice(&side.to_le_bytes());
        }
        for player in &self.allowed {
            saved.extend_from_slice(&player.to_le_bytes());
        }
        saved
    }

    fn decode(saved: &[u8]) -> Option<Self> {
        let (&[format, usable], rest) = saved.split_first_chunk::<2>()?;
        let (sides, players) = rest.split_first_chunk::<24>()?;
        let sides = sides.as_chunks::<4>().0;
        let side = |at: usize| sides.get(at).copied().map(i32::from_le_bytes);
        let (players, left) = players.as_chunks::<4>();
        if format != FORMAT || usable > 1 || !left.is_empty() || players.len() > MAX_ALLOWED {
            return None;
        }
        Some(Self {
            min: (side(0)?, side(1)?, side(2)?),
            max: (side(3)?, side(4)?, side(5)?),
            allowed: players.iter().copied().map(u32::from_le_bytes).collect(),
            usable: usable == 1,
        })
    }
}

/// The protected areas, by pack and name.
#[derive(Resource, Default)]
pub(crate) struct Areas(BTreeMap<(String, String), Area>);

impl Areas {
    /// Protects `area` under the name `name` of `pack`, in place of any there. `false`, with
    /// nothing changed, when the pack protects `limit` areas already.
    pub(crate) fn protect(&mut self, limit: usize, pack: &str, name: &str, area: Area) -> bool {
        let key = (pack.to_owned(), name.to_owned());
        let full = !self.0.contains_key(&key)
            && self.0.keys().filter(|(other, _)| other == pack).count() >= limit;
        if !full {
            self.0.insert(key, area);
        }
        !full
    }

    /// Whether there was an area of that name to release.
    pub(crate) fn release(&mut self, pack: &str, name: &str) -> bool {
        let key = (pack.to_owned(), name.to_owned());
        self.0.remove(&key).is_some()
    }

    /// Takes a saved area, at start-up. One that cannot be read is left out, and said so: the
    /// server still starts.
    pub(crate) fn restore(&mut self, pack: &str, name: &str, saved: &[u8]) {
        match Area::decode(saved) {
            Some(area) => {
                self.0.insert((pack.to_owned(), name.to_owned()), area);
            }
            None => error!(pack, "a protected area cannot be read: it protects nothing"),
        }
    }

    /// Whether `player` may not act on the cell `at`: `using` what is there, else breaking or
    /// placing. Every area holding the cell must let it.
    pub(crate) fn forbids(&self, player: Option<PlayerId>, at: BlockPos, using: bool) -> bool {
        self.0.values().any(|area| {
            let listed = player.is_some_and(|player| area.allowed.contains(&player.get()));
            area.holds(at) && !listed && !(using && area.usable)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(allowed: &[u32], usable: bool) -> Area {
        Area::new(
            BlockPos::new(2, 5, -3),
            BlockPos::new(-2, 1, 3),
            allowed,
            usable,
        )
    }

    #[test]
    fn only_the_listed_act_inside_and_anyone_outside() {
        let mut areas = Areas::default();
        assert!(areas.protect(1, "ns", "home", area(&[1], false)));
        let inside = BlockPos::new(-2, 5, 3);
        assert!(!areas.forbids(Some(PlayerId::FIRST), inside, false));
        assert!(areas.forbids(None, inside, false));
        assert!(areas.forbids(PlayerId::new(2), inside, true));
        assert!(!areas.forbids(None, BlockPos::new(-2, 6, 3), false));
        assert!(areas.release("ns", "home"));
        assert!(!areas.release("ns", "home"));
        assert!(!areas.forbids(None, inside, false));
    }

    #[test]
    fn what_is_there_is_used_by_anyone_when_the_area_says_so() {
        let mut areas = Areas::default();
        assert!(areas.protect(1, "ns", "shop", area(&[], true)));
        let inside = BlockPos::new(0, 1, 0);
        assert!(!areas.forbids(None, inside, true));
        assert!(areas.forbids(None, inside, false));
    }

    #[test]
    fn a_pack_protects_so_many_areas_and_no_other_pack_releases_them() {
        let mut areas = Areas::default();
        assert!(areas.protect(1, "ns", "a", area(&[], false)));
        assert!(!areas.protect(1, "ns", "b", area(&[], false)));
        assert!(
            areas.protect(1, "ns", "a", area(&[1], false)),
            "the same name again"
        );
        assert!(areas.protect(1, "other", "b", area(&[], false)));
        assert!(!areas.release("other", "a"));
    }

    #[test]
    fn a_saved_area_is_read_back_and_a_damaged_one_left_out() {
        let kept = area(&[3, 9], true);
        let saved = kept.encode();
        assert_eq!(Area::decode(&saved), Some(kept));
        for damaged in [&saved[..saved.len() - 1], &saved[..20], &[2, 0][..], &[]] {
            assert_eq!(Area::decode(damaged), None, "{damaged:?}");
        }
        let mut areas = Areas::default();
        areas.restore("ns", "a", &saved[..10]);
        assert!(!areas.forbids(None, BlockPos::new(0, 1, 0), false));
    }
}
