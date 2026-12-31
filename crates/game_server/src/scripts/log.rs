//! What the scripts put in the server's log, bounded whatever they do: their lines, so many a
//! tick; what they could not do, counted and said once an interval (never a warning per refusal,
//! as a player could then fill the log through a mod).

use std::collections::BTreeMap;

use bevy::log::warn;
use game_script::Failure;

use super::tell::Lines;

/// Says that a script is stopped, once: it runs no more until a reload.
pub(super) fn say_stopped(failure: &Failure, lines: &mut Lines) {
    warn!(script = %failure.script, "script stopped: {}", failure.why);
    lines.stopped(&failure.script);
}

/// Since it was last said.
#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Missed {
    /// Commands refused, and why the last one was, with whose it was.
    pub refused: u64,
    pub last: Option<(String, String)>,
    /// Events no script heard, too many waiting.
    pub dropped: u64,
    /// Lines of theirs past a tick's share.
    pub lines: u64,
    /// Blocks and creatures that gave without a script being asked, the tick's steps being spent.
    pub not_asked: u64,
    /// Each script that lost events by failing on them and goes on: how many, and why the last one was.
    pub failed: BTreeMap<String, (u64, String)>,
}

#[derive(Default)]
pub(super) struct Trouble {
    missed: Missed,
    /// The commands refused since the runtime was last told of them.
    commands: Vec<(String, String)>,
    said_at: Option<u32>,
}

impl Trouble {
    /// Counts a command of `script` that was not made, for its stats and the log.
    pub fn refuse(&mut self, script: String, command: String, why: String) {
        self.commands.push((script.clone(), command));
        self.missed.refused = self.missed.refused.saturating_add(1);
        self.missed.last = Some((script, why));
    }

    /// The commands refused since last asked, each with its script's name first.
    pub fn take_refused(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.commands)
    }

    /// Counts an event that a script failed on, without being stopped by it.
    pub fn fail(&mut self, script: String, why: String) {
        let (count, last) = self.missed.failed.entry(script).or_default();
        *count = count.saturating_add(1);
        *last = why;
    }

    pub fn drop_events(&mut self, events: u64) {
        self.missed.dropped = self.missed.dropped.saturating_add(events);
    }

    pub fn leave_blocks(&mut self, blocks: u64) {
        self.missed.not_asked = self.missed.not_asked.saturating_add(blocks);
    }

    pub fn leave_lines(&mut self, lines: u64) {
        self.missed.lines = self.missed.lines.saturating_add(lines);
    }

    /// What is to be said at the tick `now`: nothing within `every` ticks of the last time.
    pub fn due(&mut self, now: u32, every: u32) -> Option<Missed> {
        let early = (self.said_at).is_some_and(|said| now.wrapping_sub(said) < every);
        if early || self.missed == Missed::default() {
            return None;
        }
        self.said_at = Some(now);
        Some(std::mem::take(&mut self.missed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_wrong_is_said_once_an_interval() {
        let mut trouble = Trouble::default();
        assert_eq!(trouble.due(10, 100), None, "nothing to say");
        let command = || "blocks.set".to_owned();
        trouble.refuse("ns:a".to_owned(), command(), "first".to_owned());
        let said = trouble.due(10, 100).expect("the first is said at once");
        assert_eq!(said.refused, 1);
        for _ in 0..1000 {
            trouble.refuse("ns:a".to_owned(), command(), "again".to_owned());
        }
        trouble.drop_events(3);
        trouble.leave_blocks(4);
        assert_eq!(trouble.due(109, 100), None, "too soon");
        let said = trouble.due(110, 100).expect("the interval passed");
        assert_eq!((said.refused, said.dropped), (1000, 3));
        assert_eq!(said.not_asked, 4);
        assert_eq!(said.last, Some(("ns:a".to_owned(), "again".to_owned())));
        assert_eq!(trouble.due(500, 100), None, "said once");
        for why in ["first", "last"] {
            trouble.fail("ns:a".to_owned(), why.to_owned());
        }
        trouble.fail("ns:b".to_owned(), "other".to_owned());
        let said = trouble.due(500, 100).expect("failures are said as well");
        let expected = [
            ("ns:a".to_owned(), (2, "last".to_owned())),
            ("ns:b".to_owned(), (1, "other".to_owned())),
        ];
        assert_eq!(said.failed, BTreeMap::from(expected));
    }
}
