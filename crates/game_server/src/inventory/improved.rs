//! What a stack carries besides its type (ADR 0107): names and levels, in the compartment of the engine's own pack among
//! its data, so that it is split, joined, moved and saved by the rules of data alone. Here they are read, written, and
//! added up into what they change ([`Improves`]).
//!
//! The compartment is each improvement in name order: the length of its name (one byte), the name, the level (one byte).
//! One whose pack is gone stays there, and does nothing.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::improvements::{
    Carried, Change, ImprovementTable, MAX_ON_A_STACK, MOST_GIVEN, MOST_SPARED, MOST_THROWN,
    NotImproved, PackImprovements, at_level,
};
use game_content::items::ItemRegistry;
use game_content::pack::ENGINE_PACK_ID;
use game_content::renamed::{NameKind, Renames};
use game_protocol::MAX_IMPROVED;
use game_sim::{Items, status_ticks};
use game_voxel::ItemTypeId;

use super::{HeldStack, Inventory, SelectedSlot, StackData};
use crate::gauges::BodyRules;
use crate::gaze::ImprovedHand;
use crate::loot::WHOLE;

// All that a stack carries is told to who holds it.
const _: () = assert!(MAX_ON_A_STACK == MAX_IMPROVED);

/// What the improvements of the packs change, on the world's numbers: by their number.
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct Improves(Vec<Vec<Does>>);

/// [`Change`], the statuses it names by their numbers.
#[derive(Clone, Copy, Debug)]
enum Does {
    Strike(i32, i32),
    Wear(i32, i32),
    AmountGiven(i32, i32),
    ThrowsMore(u8, u8, i32),
    Gives(u16),
    GivesStruck(u16, i32, i32),
}

/// What all that one stack carries comes to.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Betters {
    /// How much more each of its blows takes, in thousandths.
    pub strike: i32,
    /// How many of its uses are spared, in thousandths of a percent.
    spared: u32,
    /// How much more blocks give, in thousandths of a percent.
    pub given: u32,
    /// How many more it throws, and how far each is from the next, in thousandths of a degree.
    pub thrown: (u32, i32),
    /// The statuses its player has, by number, one for each time.
    pub gives: Vec<u16>,
    /// Those who is struck has, and for how many ticks.
    pub struck: Vec<(u16, Option<u32>)>,
}

impl Improves {
    /// `packs` in the order of their table. A status that is not there is given by nobody: the content's loader checked
    /// them.
    pub(crate) fn new(packs: &PackImprovements, bodies: &BodyRules) -> Self {
        let number = |status: &str| bodies.statuses.number(status);
        let does = |change: &Change| {
            Some(match change {
                &Change::Strike { first, each } => Does::Strike(first, each),
                &Change::Wear { first, each } => Does::Wear(first, each),
                &Change::AmountGiven { first, each } => Does::AmountGiven(first, each),
                &Change::ThrowsMore { first, each, apart } => Does::ThrowsMore(first, each, apart),
                Change::Gives(status) => Does::Gives(number(status)?),
                Change::GivesStruck {
                    status,
                    first,
                    each,
                } => Does::GivesStruck(number(status)?, *first, *each),
            })
        };
        let all = packs.iter();
        Self(
            all.map(|(_, rules)| rules.changes.iter().filter_map(does).collect())
                .collect(),
        )
    }

    /// What `held` comes to: nothing for a plain stack, for what its item may not have any more, nor for one that is worn
    /// out. Of a level past those there are, the highest counts.
    pub(crate) fn of(&self, held: &HeldStack, items: &ItemRegistry) -> Betters {
        let mut all = Betters::default();
        if held.data.is_none() {
            return all;
        }
        let Some((id, item)) = (items.id_of(&held.name)).and_then(|id| Some((id, items.get(id)?)))
        else {
            return all;
        };
        if item.is_worn_out(held.wear) {
            return all;
        }
        let table = items.improvements();
        let mut thrown = 0;
        for (number, level) in carried(held.data.as_ref(), table).0 {
            let Some(one) = table.get(number) else {
                continue;
            };
            if one.on.binary_search(&id).is_err() {
                continue;
            }
            let level = level.min(one.levels);
            for &does in self.0.get(usize::from(number)).into_iter().flatten() {
                all.add(does, level, &mut thrown);
            }
        }
        all.spared = all.spared.min(MOST_SPARED * 1_000);
        all.given = all.given.min(MOST_GIVEN * 1_000);
        all.thrown.0 = thrown.min(MOST_THROWN);
        all
    }
}

impl Betters {
    fn add(&mut self, does: Does, level: u8, thrown: &mut u32) {
        let positive = |value: i32| u32::try_from(value).unwrap_or(0);
        match does {
            Does::Strike(first, each) => {
                self.strike = self.strike.saturating_add(at_level(first, each, level));
            }
            Does::Wear(first, each) => {
                let spared = positive(at_level(first, each, level));
                self.spared = self.spared.saturating_add(spared);
            }
            Does::AmountGiven(first, each) => {
                let given = positive(at_level(first, each, level));
                self.given = self.given.saturating_add(given);
            }
            Does::ThrowsMore(first, each, apart) => {
                *thrown += positive(at_level(first.into(), each.into(), level));
                // The widest of them: two would else fly as one.
                self.thrown.1 = self.thrown.1.max(apart);
            }
            Does::Gives(status) => self.gives.extend((0..level).map(|_| status)),
            Does::GivesStruck(status, first, each) => {
                let lasts = status_ticks(positive(at_level(first, each, level)));
                self.struck.push((status, Some(lasts)));
            }
        }
    }

    /// Of `uses` to be taken, those that are, by a number `drawn` under [`WHOLE`]: what is spared of one use is its chance
    /// to go.
    pub(super) fn worn_by(&self, uses: u16, drawn: u32) -> u16 {
        let lost = u64::from(uses) * u64::from(WHOLE - self.spared.min(WHOLE));
        let (whole, rest) = (lost / u64::from(WHOLE), lost % u64::from(WHOLE));
        let taken = whole + u64::from(u64::from(drawn % WHOLE) < rest);
        u16::try_from(taken).unwrap_or(uses).min(uses)
    }
}

/// Each improvement `data` holds, with its level, in name order.
pub(crate) fn kept(data: Option<&StackData>) -> Vec<(&str, u8)> {
    let mut rest = (data.and_then(|data| data.compartment(ENGINE_PACK_ID))).unwrap_or_default();
    let mut all = Vec::new();
    while let Some((name, level, after)) = next(rest) {
        if let Ok(name) = std::str::from_utf8(name) {
            all.push((name, level));
        }
        rest = after;
        if all.len() == MAX_ON_A_STACK {
            break;
        }
    }
    all
}

/// Says which item each player has improved in the slot it picked, when that slot or what it holds changes: the others
/// are shown it.
#[expect(
    clippy::type_complexity,
    reason = "a Bevy query's tuple of components and filters"
)]
pub(super) fn show_improved(
    items: Option<Res<'_, Items>>,
    mut players: Query<
        '_,
        '_,
        (&Inventory, &SelectedSlot, &mut ImprovedHand),
        Or<(Changed<Inventory>, Changed<SelectedSlot>)>,
    >,
) {
    let Some(items) = items else {
        return;
    };
    for (inventory, slot, mut hand) in &mut players {
        let held = (inventory.get(slot.0)).filter(|held| is_improved(held.data.as_ref(), &items.0));
        let item = held.and_then(|held| items.id_of(&held.name));
        hand.set_if_neq(ImprovedHand(item));
    }
}

/// Whether something that the packs have improves the stack of `data`: all that is told of it to who sees it.
pub(super) fn is_improved(data: Option<&StackData>, items: &ItemRegistry) -> bool {
    let table = items.improvements();
    (kept(data).iter()).any(|(name, _)| table.number(name).is_some())
}

fn next(bytes: &[u8]) -> Option<(&[u8], u8, &[u8])> {
    let (&named, rest) = bytes.split_first()?;
    let (name, rest) = rest.split_at_checked(usize::from(named))?;
    let (&level, rest) = rest.split_first()?;
    Some((name, level, rest))
}

/// What `data` holds by the numbers of `table`, and how many more that no pack has.
pub(crate) fn carried(data: Option<&StackData>, table: &ImprovementTable) -> (Vec<Carried>, usize) {
    let all = kept(data);
    let known: Vec<Carried> = (all.iter())
        .filter_map(|&(name, level)| Some((table.number(name)?, level)))
        .collect();
    let others = all.len() - known.len();
    (known, others)
}

/// `data`, of a stack of `item`, with the improvement `number` at `level`, or one more than it has: the level it comes to.
/// Why not, when [`ImprovementTable::raised`] says so.
pub(crate) fn improved(
    data: Option<&StackData>,
    (table, item): (&ImprovementTable, ItemTypeId),
    (number, level): (u16, Option<u8>),
) -> Result<(Option<StackData>, u8), NotImproved> {
    let (known, others) = carried(data, table);
    let level = table.raised(item, (&known, others), (number, level))?;
    let name = &table.get(number).ok_or(NotImproved::Unknown)?.name;
    let mut all: BTreeMap<&str, u8> = kept(data).into_iter().collect();
    all.insert(name, level);
    Ok((written(data, &all), level))
}

/// `data` without the improvement `name`; `None` when it has none of it.
pub(crate) fn without(data: Option<&StackData>, name: &str) -> Option<Option<StackData>> {
    let mut all: BTreeMap<&str, u8> = kept(data).into_iter().collect();
    all.remove(name)?;
    Some(written(data, &all))
}

/// The bytes that the improvement `name` begins with in what a stack carries; `None` for no name of a pack.
pub(crate) fn improvement_bytes(name: &str) -> Option<Vec<u8>> {
    let length = u8::try_from(name.len()).ok()?;
    Some([&[length][..], name.as_bytes()].concat())
}

/// `data` with the names of today for the improvements that `renames` gives another; `None` when it has none of those. One
/// it has under both names has the higher of its levels.
pub(crate) fn improvements_renamed(data: &StackData, renames: &Renames) -> Option<StackData> {
    let was = kept(Some(data));
    let mut all: BTreeMap<&str, u8> = BTreeMap::new();
    for &(name, level) in &was {
        let has = all.entry(renames.today(NameKind::Improvement, name));
        let has = has.or_default();
        *has = level.max(*has);
    }
    if was.iter().all(|(name, _)| all.contains_key(name)) {
        return None;
    }
    written(Some(data), &all)
}

/// What asks an improvement is told when it does not go on a stack.
pub(crate) fn why_not(why: NotImproved) -> &'static str {
    match why {
        NotImproved::Unknown => "no loaded pack has this improvement",
        NotImproved::NotForIt => "this improvement is not for that item",
        NotImproved::NoSuchLevel => "this improvement has no such level",
        NotImproved::Excluded => "it has one that excludes this improvement",
        NotImproved::AlreadyThere => "it has this improvement already, as high",
        NotImproved::TooMany => "it carries as many improvements as one may",
    }
}

fn written(data: Option<&StackData>, all: &BTreeMap<&str, u8>) -> Option<StackData> {
    let mut bytes = Vec::new();
    for (name, &level) in all {
        // A name of a pack is far under what a byte says.
        bytes.extend(improvement_bytes(name).unwrap_or_default());
        bytes.push(level);
    }
    let value = (!bytes.is_empty()).then_some(bytes.as_slice());
    StackData::with(data, ENGINE_PACK_ID, value)
}

#[cfg(test)]
pub(crate) mod tests;
