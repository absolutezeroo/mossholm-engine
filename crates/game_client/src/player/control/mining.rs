//! Holding the break button on a block that takes time (ADR 0023): since when it is mined, and
//! when it goes. The server times the same on its own ticks from `ClientIntent::Mine`, so the
//! client sends one each time what it mines changes, and predicts the break once the time is
//! over. Letting go before is told too, for the others to see (ADR 0074).

use bevy::prelude::*;
use game_sim::{TICK_HZ, Tick};
use game_voxel::{BlockId, BlockPos, Cell, ItemTypeId};

/// What is being mined. A change of any of these starts again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Target {
    pub block: BlockPos,
    /// What the cell holds.
    pub cell: Cell,
    /// The block of it that goes: a mixed cell's halves take their own times.
    pub part: BlockId,
    pub item: Option<ItemTypeId>,
}

/// What one frame of holding the button does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Step {
    /// It starts: the server is told.
    Start,
    Wait,
    /// The time is over: the block goes.
    Break,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Progress {
    target: Target,
    since: Tick,
    /// Ticks the block takes ordinary hands, at least 1.
    ticks: u32,
    /// Ticks gone, each times the speed it was mined at, in percent.
    done: u64,
    /// Up to which tick.
    until: Tick,
    /// The speed it is mined at.
    speed: u32,
}

impl Progress {
    /// Ticks it takes in all, from its start, if the speed does not change any more.
    fn needed(&self) -> u32 {
        let (all, speed) = (u64::from(self.ticks) * 100, u64::from(self.speed.max(1)));
        let gone = self.until.0.wrapping_sub(self.since.0);
        let ticks = |ticks: u64| u32::try_from(ticks).unwrap_or(u32::MAX);
        let left = ticks(all.saturating_sub(self.done).div_ceil(speed));
        let over = ticks(self.done.saturating_sub(all) / speed);
        gone.saturating_add(left).saturating_sub(over).max(1)
    }

    fn is_done(&self) -> bool {
        self.done >= u64::from(self.ticks) * 100
    }

    /// It went on up to `now`, at `speed`.
    fn go_on(&mut self, speed: u32, now: Tick) {
        let passed = u64::from(now.0.wrapping_sub(self.until.0));
        self.done = self.done.saturating_add(passed * u64::from(speed));
        (self.until, self.speed) = (now, speed);
    }
}

/// The block being mined, if the button is held on one that takes time.
#[derive(Resource, Default, Debug)]
pub struct Mining {
    progress: Option<Progress>,
    /// The starts so far, wrapping: the last one's number.
    starts: u32,
    /// What it was last mined with.
    item: Option<ItemTypeId>,
    /// The server was told of a start, and not that it ended.
    told: bool,
    /// The blocks gone so far, those that take no time included, wrapping.
    broken: u32,
    /// The button is held by a press made in play.
    held: bool,
}

/// How far the block being mined is along.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UnderWay {
    /// The number of its start: the same block started again has another.
    pub start: u32,
    /// Ticks since then. Past `needed` while the cooldown between breaks holds it.
    pub spent: u32,
    pub needed: u32,
}

impl Mining {
    /// Whether the button breaks this frame: `pressed`, by a press that `begins` or began while the game had
    /// the mouse (`playing`). The click that gives the mouse to the game, or that closed a screen, breaks
    /// nothing however long it is held.
    pub(crate) fn button(&mut self, pressed: bool, begins: bool, playing: bool) -> bool {
        self.held = playing && pressed && (begins || self.held);
        self.held
    }

    /// The controls are off: the button is to be pressed again.
    pub(crate) fn let_go(&mut self) {
        self.held = false;
    }

    /// The button is held on `target`, which takes ordinary hands `ticks`, by hands of that `speed` in percent,
    /// at `now`; `ready` when an edit may be made (the cooldown between breaks). As the server does, each tick
    /// counts at the speed it has.
    pub(crate) fn hold(
        &mut self,
        target: Target,
        (ticks, speed): (u32, u32),
        now: Tick,
        ready: bool,
    ) -> Step {
        match &mut self.progress {
            // One held long past its time was not being driven (the controls were off): the
            // server no longer counts its start.
            Some(progress)
                if progress.target == target
                    && now.0.wrapping_sub(progress.since.0)
                        <= progress.needed().saturating_add(TICK_HZ) =>
            {
                progress.go_on(speed, now);
                if ready && progress.is_done() {
                    // Should the block stay (the server refuses it), it is mined again.
                    self.progress = None;
                    self.gone(target.item);
                    Step::Break
                } else {
                    Step::Wait
                }
            }
            _ => {
                self.starts = self.starts.wrapping_add(1);
                self.told = true;
                self.item = target.item;
                self.progress = Some(Progress {
                    target,
                    since: now,
                    ticks: ticks.max(1),
                    done: 0,
                    until: now,
                    speed,
                });
                Step::Start
            }
        }
    }

    /// Whether the server is to be told (`ClientIntent::StopMining`): once for the starts it was
    /// told of. After a break too: it may never have been sent (too many unanswered), and ends the
    /// mining of a server that got it all the same.
    #[must_use]
    pub(crate) fn stop(&mut self) -> bool {
        self.progress = None;
        std::mem::take(&mut self.told)
    }

    /// `block` just started, at `now`.
    #[cfg(test)]
    pub(crate) fn started(block: BlockPos, now: Tick) -> Self {
        let target = Target {
            block,
            cell: Cell::single(BlockId(1)),
            part: BlockId(1),
            item: None,
        };
        let mut mining = Self::default();
        mining.hold(target, (u32::from(u16::MAX), 100), now, true);
        mining
    }

    /// A block goes, mined with `item`: one more for [`Self::broken`].
    pub(crate) fn gone(&mut self, item: Option<ItemTypeId>) {
        self.item = item;
        self.broken = self.broken.wrapping_add(1);
    }

    /// What is mined with, or was last.
    pub fn item(&self) -> Option<ItemTypeId> {
        self.item
    }

    /// The blocks gone so far: a change is a break.
    pub fn broken(&self) -> u32 {
        self.broken
    }

    /// `None` too once it is held long past its time: the controls are off, nobody mines.
    pub fn under_way(&self, now: Tick) -> Option<UnderWay> {
        let progress = self.progress?;
        let spent = now.0.wrapping_sub(progress.since.0);
        let needed = progress.needed();
        (spent <= needed.saturating_add(TICK_HZ)).then_some(UnderWay {
            start: self.starts,
            spent,
            needed,
        })
    }

    /// The block being mined and how far it is along, from 0 to 1, at `now`.
    pub fn progress(&self, now: Tick) -> Option<(BlockPos, f32)> {
        let block = self.progress?.target.block;
        let UnderWay { spent, needed, .. } = self.under_way(now)?;
        Some((block, spent.min(needed) as f32 / needed as f32))
    }

    /// The client's clock jumped by `delta` ticks. Forward, the start moves with it. Back, the
    /// server has timed less than the client has: it starts again.
    pub(crate) fn shift(&mut self, delta: i32) {
        if delta < 0 {
            self.progress = None;
        } else if let Some(progress) = self.progress.as_mut() {
            for tick in [&mut progress.since, &mut progress.until] {
                *tick = Tick(tick.0.wrapping_add_signed(delta));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(x: i32) -> Target {
        Target {
            block: BlockPos::new(x, 0, 0),
            cell: Cell::single(BlockId(1)),
            part: BlockId(1),
            item: None,
        }
    }

    /// Failed before: the click that gave the mouse back to the game broke the block it pointed at.
    #[test]
    fn only_a_press_made_in_play_breaks() {
        let mut mining = Mining::default();
        // The click that grabs the mouse, then held.
        assert!(!mining.button(true, true, false));
        assert!(!mining.button(true, false, true));
        assert!(!mining.button(true, false, true));
        assert!(!mining.button(false, false, true));
        // The next one.
        assert!(mining.button(true, true, true));
        assert!(mining.button(true, false, true));
        // A screen opens, and is closed with the button down.
        mining.let_go();
        assert!(!mining.button(true, false, true));
        assert!(!mining.button(false, false, true));
        assert!(mining.button(true, true, true));
        // The window loses the mouse.
        assert!(!mining.button(true, false, false));
        assert!(!mining.button(true, false, true));
    }

    #[test]
    fn a_block_goes_after_its_time_and_the_next_one_starts_again() {
        let mut mining = Mining::default();
        assert_eq!(
            mining.hold(target(0), (10, 100), Tick(100), true),
            Step::Start
        );
        assert_eq!(
            mining.hold(target(0), (10, 100), Tick(109), true),
            Step::Wait
        );
        assert_eq!(mining.progress(Tick(105)), Some((target(0).block, 0.5)));
        assert_eq!(
            mining.hold(target(0), (10, 100), Tick(110), true),
            Step::Break
        );
        assert_eq!(mining.progress(Tick(110)), None);
        assert_eq!(mining.broken(), 1);
        assert_eq!(
            mining.hold(target(0), (10, 100), Tick(111), true),
            Step::Start
        );
    }

    /// What was started is ended once, whatever became of it: broken, or lost to a clock that went
    /// back.
    #[test]
    fn the_server_is_told_of_an_end_for_every_start() {
        let mut mining = Mining::default();
        assert!(!mining.stop());
        assert_eq!(
            mining.hold(target(0), (1, 100), Tick(100), true),
            Step::Start
        );
        assert_eq!(
            mining.hold(target(0), (1, 100), Tick(101), true),
            Step::Break
        );
        assert!(mining.stop());
        assert_eq!(
            mining.hold(target(0), (10, 100), Tick(110), true),
            Step::Start
        );
        mining.shift(-20);
        assert!(mining.stop() && !mining.stop());
    }

    #[test]
    fn another_target_or_another_item_starts_again() {
        let mut mining = Mining::default();
        assert_eq!(
            mining.hold(target(0), (10, 100), Tick(100), true),
            Step::Start
        );
        assert_eq!(
            mining.hold(target(1), (10, 100), Tick(105), true),
            Step::Start
        );
        let under_way = UnderWay {
            start: 2,
            spent: 3,
            needed: 10,
        };
        assert_eq!(mining.under_way(Tick(108)), Some(under_way));
        let with_tool = Target {
            item: Some(ItemTypeId(3)),
            ..target(1)
        };
        assert_eq!(
            mining.hold(with_tool, (10, 100), Tick(108), true),
            Step::Start
        );
        assert_eq!(
            mining.hold(with_tool, (10, 100), Tick(117), true),
            Step::Wait
        );
        assert!(mining.stop());
        assert!(!mining.stop(), "told once");
        assert_eq!(
            mining.hold(with_tool, (10, 100), Tick(130), true),
            Step::Start
        );
    }

    #[test]
    fn the_break_waits_for_the_cooldown_and_the_time_follows_the_clock() {
        let mut mining = Mining::default();
        assert_eq!(
            mining.hold(target(0), (4, 100), Tick(100), false),
            Step::Start
        );
        assert_eq!(
            mining.hold(target(0), (4, 100), Tick(104), false),
            Step::Wait
        );
        mining.shift(50);
        assert_eq!(
            mining.hold(target(0), (4, 100), Tick(154), true),
            Step::Break
        );
        // Back: the server has seen less time than this clock says.
        assert_eq!(
            mining.hold(target(0), (4, 100), Tick(200), true),
            Step::Start
        );
        mining.shift(-50);
        assert_eq!(
            mining.hold(target(0), (4, 100), Tick(154), true),
            Step::Start
        );
    }

    #[test]
    fn a_start_left_alone_past_its_time_starts_again() {
        let mut mining = Mining::default();
        assert_eq!(
            mining.hold(target(0), (4, 100), Tick(100), true),
            Step::Start
        );
        let long_after = Tick(100 + 4 + TICK_HZ + 1);
        assert_eq!(mining.under_way(long_after), None);
        assert_eq!(
            mining.hold(target(0), (4, 100), long_after, true),
            Step::Start
        );
    }

    /// Failed before: a block kept the time it had at its start, whatever became of the hands.
    #[test]
    fn each_tick_counts_at_the_speed_it_has() {
        let mut mining = Mining::default();
        assert_eq!(
            mining.hold(target(0), (10, 100), Tick(100), true),
            Step::Start
        );
        for tick in 101..=105 {
            assert_eq!(
                mining.hold(target(0), (10, 100), Tick(tick), true),
                Step::Wait
            );
        }
        // Twice as fast for the other half: three ticks, rounded up.
        assert_eq!(
            mining.hold(target(0), (10, 200), Tick(106), true),
            Step::Wait
        );
        assert_eq!(mining.under_way(Tick(106)).unwrap().needed, 8);
        assert_eq!(
            mining.hold(target(0), (10, 200), Tick(107), true),
            Step::Wait
        );
        assert_eq!(
            mining.hold(target(0), (10, 200), Tick(108), true),
            Step::Break
        );
    }
}
