use game_voxel::mining::{MAX_MINING_PERCENT, MAX_MINING_TICKS, MIN_MINING_PERCENT, Mining, Tool};
use proptest::prelude::*;

use super::*;

const CLASS: &str = "ns:pick";

fn block(ticks: u16, tier: u8, requires_tool: bool) -> Mining {
    Mining {
        ticks,
        tool: Some(CLASS.to_owned()),
        tier,
        requires_tool,
        wrong_tool: 300,
    }
}

fn tool(class: &str, tier: u8, speed: u16) -> Tool {
    Tool {
        class: class.to_owned(),
        tier,
        speed,
    }
}

fn outcome(ticks: u32, harvest: bool) -> MiningOutcome {
    MiningOutcome { ticks, harvest }
}

#[test]
fn a_block_without_rules_breaks_at_once() {
    assert_eq!(mining_outcome(None, None), outcome(0, true));
    let pick = tool(CLASS, 3, 800);
    assert_eq!(mining_outcome(None, Some(&pick)), outcome(0, true));
}

#[test]
fn the_tool_of_its_class_divides_and_anything_else_multiplies() {
    let block = block(30, 1, false);
    let pick = tool(CLASS, 1, 200);
    let other = tool("ns:shovel", 1, 200);
    assert_eq!(mining_outcome(Some(&block), Some(&pick)), outcome(15, true));
    assert_eq!(mining_outcome(Some(&block), None), outcome(90, true));
    assert_eq!(
        mining_outcome(Some(&block), Some(&other)),
        outcome(90, true)
    );
    // Rounded up: a time never becomes nothing.
    let quick = tool(CLASS, 1, MAX_MINING_PERCENT);
    let short = self::block(1, 0, false);
    assert_eq!(mining_outcome(Some(&short), Some(&quick)), outcome(1, true));
}

#[test]
fn a_block_that_requires_its_tool_yields_nothing_without_it() {
    let block = block(30, 2, true);
    let weak = tool(CLASS, 1, 200);
    let enough = tool(CLASS, 2, 200);
    assert_eq!(mining_outcome(Some(&block), None), outcome(90, false));
    // The class still speeds it up; only the tier decides what it yields.
    assert_eq!(
        mining_outcome(Some(&block), Some(&weak)),
        outcome(15, false)
    );
    assert_eq!(
        mining_outcome(Some(&block), Some(&enough)),
        outcome(15, true)
    );
}

#[test]
fn a_block_that_names_no_tool_takes_its_time_with_anything() {
    let block = Mining {
        tool: None,
        ..block(30, 0, false)
    };
    let pick = tool(CLASS, 3, 800);
    assert_eq!(mining_outcome(Some(&block), Some(&pick)), outcome(30, true));
    assert_eq!(mining_outcome(Some(&block), None), outcome(30, true));
}

proptest! {
    /// Over every value the registry accepts: the tool of the class is never slower than the
    /// block's time, a hand never faster, and neither is ever nothing.
    #[test]
    fn a_fitting_tool_is_never_slower_than_a_hand(
        ticks in 1..=MAX_MINING_TICKS,
        wrong_tool in MIN_MINING_PERCENT..=MAX_MINING_PERCENT,
        speed in MIN_MINING_PERCENT..=MAX_MINING_PERCENT,
    ) {
        let block = Mining { wrong_tool, ..block(ticks, 0, false) };
        let fitting = tool(CLASS, 0, speed);
        let with = mining_outcome(Some(&block), Some(&fitting)).ticks;
        let without = mining_outcome(Some(&block), None).ticks;
        prop_assert!((1..=u32::from(ticks)).contains(&with));
        prop_assert!(without >= u32::from(ticks));
    }
}
