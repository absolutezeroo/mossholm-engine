//! The lines the player sent, recalled with Up and Down in the console's field, pure.

use std::collections::VecDeque;

use bevy::prelude::*;

/// Lines kept: a safety bound on memory, not a tunable (the oldest goes first).
pub const HISTORY_LINES: usize = 32;

/// The lines sent this session, oldest first, and where Up/Down stand in them.
#[derive(Resource, Default, Debug)]
pub struct CommandHistory {
    lines: VecDeque<String>,
    /// The line recalled (an index into `lines`); `None` while the player edits its own line.
    recalled: Option<usize>,
    /// The player's own line, kept while older lines are recalled and given back after the
    /// newest.
    draft: String,
}

impl CommandHistory {
    /// A line was sent: it becomes the newest (unless it repeats the newest), and the next Up
    /// starts from it.
    pub fn push(&mut self, line: &str) {
        self.stop_recalling();
        if self.lines.back().is_some_and(|newest| newest == line) {
            return;
        }
        while self.lines.len() >= HISTORY_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line.to_owned());
    }

    /// Up: the line before the one recalled, or the newest when none is (`current`, the
    /// field's text, is then kept as the draft). `None`: nothing older, the field stays.
    pub fn older(&mut self, current: &str) -> Option<&str> {
        let index = match self.recalled {
            None => {
                let newest = self.lines.len().checked_sub(1)?;
                self.draft = current.to_owned();
                newest
            }
            Some(index) => index.checked_sub(1)?,
        };
        self.recalled = Some(index);
        self.lines.get(index).map(String::as_str)
    }

    /// Down: the line after the one recalled, or the draft after the newest. `None` when no
    /// line is recalled: the field stays.
    pub fn newer(&mut self) -> Option<String> {
        let index = self.recalled?;
        let next = index.saturating_add(1);
        match self.lines.get(next) {
            Some(line) => {
                self.recalled = Some(next);
                Some(line.clone())
            }
            None => {
                self.recalled = None;
                Some(std::mem::take(&mut self.draft))
            }
        }
    }

    /// Up starts from the newest line again (the console opened, a line was sent).
    pub fn stop_recalling(&mut self) {
        self.recalled = None;
        self.draft.clear();
    }

    #[cfg(test)]
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().map(String::as_str)
    }
}
