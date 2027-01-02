//! What a tool does to blocks: how long it takes, and what that takes of it. Its tier says which blocks it is tried on, no
//! more: what it is for, what comes out of a block, is a check of its own, that nothing plays yet.

use std::collections::BTreeSet;

use game_content::statuses::StatusRules;
use game_voxel::mining::Tool;

use super::{Asked, failed, given_in_hand, judged, worn};
use crate::pack_lab::Outcome;
use crate::pack_lab::bench::{Bench, Target};

/// What the checks of the classes of a tool begin with, before the name of the class.
pub(super) const TOOL: &str = "tool.";

/// A block that `tool` is for, and how many ticks it takes with it: its own time, divided by the speed, and no tick
/// less.
fn work_of(bench: &mut Bench, asked: &Asked<'_>, tool: &Tool) -> Result<(Target, u32), String> {
    let changes = |status: &StatusRules| status.hands.mine != 0 || status.hands.reach != 0;
    if let Some((status, _)) = given_in_hand(asked).find(|(_, status)| changes(status)) {
        return Err(format!(
            "the status `{status}` that it gives in hand changes how its player mines"
        ));
    }
    let target = bench.target(&tool.class, tool.tier, asked.rules)?;
    let needed = (u32::from(target.ticks) * 100).div_ceil(u32::from(tool.speed.max(1)));
    Ok((target, needed))
}

/// A tool breaks a block of its class once its time is over, and not a tick before.
pub(super) fn takes_its_time(bench: &mut Bench, asked: &Asked<'_>) -> Result<(), Outcome> {
    let class = asked.check.strip_prefix(TOOL).unwrap_or_default();
    let tool = Tool::of_class(&asked.item.tools, class).ok_or(Outcome::Missing)?;
    let (target, needed) = work_of(bench, asked, tool).map_err(Outcome::Blocked)?;
    let expected = || format!("{needed} ticks for `{}`", target.block);
    // Each time with a new one: it may be worn out by the first.
    if needed > 1 {
        let name = &asked.item.name;
        bench.hold(name, 0).map_err(Outcome::Blocked)?;
        if bench.mine(&target, needed - 1) {
            return Err(failed(expected(), "it went a tick before"));
        }
    }
    bench.hold(&asked.item.name, 0).map_err(Outcome::Blocked)?;
    if bench.mine(&target, needed) {
        Ok(())
    } else {
        Err(failed(expected(), "it was still there"))
    }
}

/// A block mined takes what the file says of a new tool, of one that then has a use left, and of one at its last.
pub(super) fn wears(bench: &mut Bench, asked: &Asked<'_>) -> Result<(), Outcome> {
    let item = asked.item;
    let durability = item.durability.as_ref().ok_or(Outcome::Missing)?;
    let mut work = Err("it is no tool".to_owned());
    for tool in &item.tools {
        work = work_of(bench, asked, tool);
        if work.is_ok() {
            break;
        }
    }
    let (target, needed) = work.map_err(Outcome::Blocked)?;
    let (max, cost) = (durability.max, durability.costs.mine);
    let before = [
        0,
        max.saturating_sub(cost.saturating_add(1)),
        max.saturating_sub(1),
    ];
    for wear in BTreeSet::from(before) {
        bench.hold(&item.name, wear).map_err(Outcome::Blocked)?;
        let done = format!("a `{}` mined with {wear} uses taken", target.block);
        if !bench.mine(&target, needed) {
            return Err(failed("a block that goes", format!("it was not {done}")));
        }
        let expected = worn(item, durability, wear, cost);
        judged(&done, expected.as_slice(), bench.slot(0).as_slice())?;
    }
    Ok(())
}
