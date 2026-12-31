//! What differs from one creature of a kind to another (ADR 0102): each `traits` of its file is a number that multiplies
//! what it moves, for all of its life. One that was born has it from its parents ([`super::breeds`]) and keeps it with its
//! row; any other draws it from its number, the same whenever it comes back.

use game_persistence::StoredTrait;
use game_worldgen::splitmix64;

use super::rules::{Moves, Rules, Trait};

/// The whole of it, in thousandths.
const WHOLE: i32 = 1000;

/// What each trait of a kind of `rules` is for one that was `born` with these, in thousandths, in the order of its kind.
/// The others are drawn from `seed`.
pub(super) fn worked(rules: &Rules, born: &[StoredTrait], seed: u64) -> Vec<i32> {
    let drawn = |one: &Trait| {
        let bytes = one.name.bytes();
        one.drawn(bytes.fold(seed, |seed, byte| splitmix64(seed ^ u64::from(byte))))
    };
    let of = |one: &Trait| {
        // A pack that changed what there may be holds for those that were there.
        let had = born.iter().find(|born| born.name == *one.name);
        had.map_or_else(|| drawn(one), |born| born.value.clamp(one.from, one.to))
    };
    rules.traits.iter().map(of).collect()
}

/// `amount` of what the traits of a kind of `rules` that move `moves` multiply, for one that has `traits`.
pub(super) fn by_traits(rules: &Rules, traits: &[i32], moves: Moves, amount: i32) -> i32 {
    let all = rules.traits.iter().zip(traits);
    all.filter(|(one, _)| one.moves == moves)
        .fold(amount, |amount, (_, times)| {
            let amount = i64::from(amount) * i64::from(*times) / i64::from(WHOLE);
            i32::try_from(amount).unwrap_or(if amount < 0 { i32::MIN } else { i32::MAX })
        })
}

/// How fast the gauges of one go by themselves that its traits move (`game_sim::Sway::paces`).
pub(super) fn paces(rules: &Rules, traits: &[i32]) -> Vec<(usize, i32)> {
    let mut paces: Vec<(usize, i32)> = Vec::new();
    for one in &rules.traits {
        if let Moves::Needs(gauge) = one.moves
            && !paces.iter().any(|(there, _)| *there == gauge)
        {
            paces.push((gauge, by_traits(rules, traits, one.moves, WHOLE)));
        }
    }
    paces
}

#[cfg(test)]
mod tests;
