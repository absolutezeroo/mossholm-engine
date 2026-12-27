//! What the scripts put in the server's log, bounded whatever they do: their lines, so many a
//! tick; what they could not do, counted and said once an interval (never a warning per refusal,
//! as a player could then fill the log through a mod).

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

    pub fn drop_events(&mut self, events: u64) {
        self.missed.dropped = self.missed.dropped.saturating_add(events);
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
        assert_eq!(trouble.due(109, 100), None, "too soon");
        let said = trouble.due(110, 100).expect("the interval passed");
        assert_eq!((said.refused, said.dropped), (1000, 3));
        assert_eq!(said.last, Some(("ns:a".to_owned(), "again".to_owned())));
        assert_eq!(trouble.due(500, 100), None, "said once");
    }
}
