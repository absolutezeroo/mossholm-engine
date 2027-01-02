//! What a block holds of a fluid (ADR 0098), when it next moves some, and where that may go: the way through
//! the blocks after it, what stops it, a round nothing leaves. Read as it is asked: no block is woken.

use game_voxel::{BlockId, BlockPos};

use super::{Explains, place, seconds};
use crate::mechanisms::reservoirs::circuit::{Around, Circuit, End, MAX_FOLLOWED, follow};
use crate::mechanisms::reservoirs::{Reservoir, SOURCE_AMOUNT, Way};

/// How many of the places that stop a fluid are told, the nearest first.
const STOPS_TOLD: usize = 2;

impl Explains<'_, '_> {
    /// What the block `state` of `at` holds and does of it, if it keeps a fluid.
    pub(super) fn fluids(&self, at: BlockPos, state: BlockId, lines: &mut Vec<String>) {
        let rules = &self.updates.reservoirs.rules;
        let Some(own) = rules.reservoir(state) else {
            return;
        };
        let held = |pos: BlockPos| {
            let held = self.held.as_deref()?.get(pos)?;
            Some((held.fluid.as_str(), held.amount.get()))
        };
        let here = held(at);
        lines.push(match here {
            None => format!("holds no fluid, {} at most", own.holds),
            Some((fluid, amount)) if amount > own.holds => format!(
                "holds {amount} of {fluid}, more than its {}: it takes none until there is room",
                own.holds
            ),
            Some((fluid, amount)) => format!("holds {amount} of {}, {fluid}", own.holds),
        });
        let fluid = here.map(|(fluid, _)| fluid);
        if fluid.is_some_and(|fluid| rules.source(fluid).is_none()) {
            lines.push("no pack has this fluid any more: it stays here".to_owned());
            return;
        }
        // No block followed is farther than there are blocks followed, nor what is beside it than one more.
        let reach = i32::try_from(MAX_FOLLOWED).unwrap_or(i32::MAX);
        let areas = self.areas.as_deref().map(|areas| areas.near(at, reach));
        let areas = areas.unwrap_or_default();
        let around = Around {
            world: &self.world,
            registry: &self.blocks,
            rules,
            held: &held,
            lets_through: &|from, to| areas.lets_through(from, to),
            lets_flow: &|from, to| areas.lets_flow(from, to),
        };
        if let Some(circuit) = follow(&around, at, fluid) {
            self.circuit(&circuit, lines);
        }
        for way in Way::ALL {
            lines.extend(self.pouring(at, own, way));
        }
    }

    /// When the block `own` of `at` next moves some fluid that `way`, if its state does.
    fn pouring(&self, at: BlockPos, own: &Reservoir, way: Way) -> Option<String> {
        own.way(way)?;
        let does = match way {
            Way::Draws => "fills itself",
            Way::Drains => "empties itself",
        };
        Some(match self.updates.reservoirs.planned(at, way) {
            Some(Some(date)) => {
                let left = date.saturating_sub(self.clock.ticks());
                format!("{does} in {}", seconds(left))
            }
            Some(None) => format!("{does}: asleep until something changes beside it"),
            None => format!("{does}: never, too many such blocks are in this chunk"),
        })
    }

    fn circuit(&self, circuit: &Circuit, lines: &mut Vec<String>) {
        let Circuit { ends, round, cut } = circuit;
        let open: Vec<_> = ends.iter().filter(|(_, end)| end.is_open()).collect();
        // What keeps it or lets it out, before a way that merely ends.
        let first = (open.iter()).find(|(_, end)| matches!(end, End::Room(_) | End::World));
        if let Some(&&(at, end)) = first.or(open.first()) {
            let goes = match end {
                End::World => format!(
                    "can reach the world at {}, a source for each {SOURCE_AMOUNT}",
                    place(at)
                ),
                End::Last(room) => format!(
                    "can reach {}, which has room for {room}, and goes no further",
                    self.named(at)
                ),
                End::Room(room) => {
                    format!("can reach {}, which has room for {room}", self.named(at))
                }
                End::Back => "comes back to this block, which keeps it".to_owned(),
                // Not open.
                _ => "goes no further".to_owned(),
            };
            let others = match open.len() {
                0 | 1 => String::new(),
                all => format!(" (and {} more)", all - 1),
            };
            lines.push(format!("from here a fluid {goes}{others}"));
        } else if *cut || ends.iter().any(|(_, end)| *end == End::Unloaded) {
            lines.push(
                "no way out from here in what was followed, the rest is not known".to_owned(),
            );
        } else if ends.is_empty() && round.is_none() {
            lines.push("nothing beside it takes a fluid from it".to_owned());
        } else {
            lines.push("from here a fluid reaches nothing that takes it".to_owned());
        }
        if let Some((at, blocks)) = round {
            lines.push(format!(
                "it goes round through {blocks} blocks and finds no way out, {} is one",
                place(*at)
            ));
        }
        let mut stops = ends.iter().filter(|(_, end)| !end.is_open());
        for &(at, end) in stops.by_ref().take(STOPS_TOLD) {
            lines.push(self.stop(at, end));
        }
        let others = stops.count();
        if others > 0 {
            lines.push(format!("and {others} more places that stop it"));
        }
        if *cut {
            lines.push(format!("not followed past {MAX_FOLLOWED} blocks"));
        }
    }

    /// The block of `at` and where it is.
    fn named(&self, at: BlockPos) -> String {
        let block = self.world.block(at).map(|id| self.name(id));
        format!("{} at {}", block.unwrap_or_default(), place(at))
    }

    /// Why a fluid goes no further than `at`.
    fn stop(&self, at: BlockPos, end: End) -> String {
        let why = match end {
            End::Unloaded => {
                return format!("{} is not loaded: what is past it is not known", place(at));
            }
            End::Taken => return format!("stopped at {}: a fluid lies there already", place(at)),
            End::Full => "it is full",
            End::Stopped => "in this state it gives nothing further",
            End::Shut => "it is closed on that side",
            End::Area => "a protected area",
            End::Refused => "it does not take this fluid",
            End::Another => "it holds another fluid",
            // Not stops.
            End::Room(_) | End::World | End::Last(_) | End::Back => "it goes in",
        };
        format!("stopped at {}: {why}", self.named(at))
    }
}

#[cfg(test)]
mod tests;
