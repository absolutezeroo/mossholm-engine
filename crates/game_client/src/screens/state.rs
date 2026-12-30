//! What an open screen shows: [`ScreenState`], which only [`ScreenOp`]s change.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::screens::{Element, Screen, ValueKind};
use game_protocol::{InputAnswer, InputValue, ListRow, RowNumber};
use game_sim::TICK_HZ;

use super::asked::Asked;
use super::rows::{RowAt, Rows};

/// One value of a screen, as told to it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ScreenValue {
    Number(i32),
    Flag(bool),
    Text(String),
}

/// A change of an open screen, by the names of its two files; what the server says of its inputs, its actions and its
/// lists, by their places.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ScreenOp {
    /// A value of the definition takes this.
    Set(String, ScreenValue),
    /// A number of the definition goes evenly from one to the other, in so many server ticks.
    Run {
        value: String,
        from: i32,
        to: i32,
        ticks: u32,
    },
    /// A named element of the look is shown.
    Show(String),
    /// A named element of the look is hidden.
    Hide(String),
    /// A named element of the look is shown if hidden, hidden if shown.
    Toggle(String),
    /// An input holds this, the answer to the player's choice or set by the server.
    Input {
        input: u8,
        now: InputValue,
        answer: Option<InputAnswer>,
    },
    /// An option of an input is refused, for the reason of that place, or allowed again.
    Option {
        input: u8,
        option: u8,
        refused: Option<u8>,
    },
    /// What an action commits the player to.
    Offer { action: u8, offer: Option<u32> },
    /// A list shows something from now on: it is empty, and its rows come.
    ListShown { list: u8 },
    /// Rows of a list, new or changed; with `loaded`, all there were have come.
    ListRows {
        list: u8,
        loaded: bool,
        rows: Vec<ListRow>,
    },
    /// Rows of a list are there no more.
    ListGone { list: u8, rows: Vec<RowNumber> },
}

/// Why a [`ScreenOp`] changed nothing.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum OpError {
    #[error("the screen has no value `{0}`")]
    UnknownValue(String),
    #[error("value `{0}` does not hold that kind")]
    WrongKind(String),
    #[error("the screen has no element `{0}`")]
    UnknownElement(String),
    #[error("the screen asks for nothing of that place")]
    NotAsked,
    #[error("the screen has no list of that place, or no such rows in it")]
    NotListed,
}

/// The values of one open screen and which of its named elements are shown. It lives on the
/// screen's root, so it goes with it.
#[derive(Component, Clone, Debug, Default)]
pub struct ScreenState {
    values: BTreeMap<String, (ValueKind, ScreenValue)>,
    shown: BTreeMap<String, bool>,
    /// The numbers on their way, by name.
    running: BTreeMap<String, Running>,
    /// What it asks of the player.
    pub(super) asked: Asked,
    /// What its lists hold.
    pub(super) lists: Rows,
}

/// A number on its way.
#[derive(Clone, Copy, Debug)]
struct Running {
    from: f64,
    to: f64,
    /// In seconds.
    length: f64,
    gone: f64,
}

impl Running {
    fn now(self) -> f64 {
        let part = (self.gone / self.length).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * part
    }
}

impl ScreenState {
    /// `screen` as it opens: every number at its minimum, every flag false, every text empty,
    /// and each element as its look says.
    pub fn new(screen: &Screen) -> Self {
        let values = screen
            .definition
            .values
            .iter()
            .filter_map(|value| {
                let held = match value.kind {
                    ValueKind::Number { min, .. } => ScreenValue::Number(min),
                    ValueKind::Flag => ScreenValue::Flag(false),
                    ValueKind::Text { .. } => ScreenValue::Text(String::new()),
                    // No items yet (roadmap I0).
                    ValueKind::Item => return None,
                };
                Some((value.name.clone(), (value.kind, held)))
            })
            .collect();
        let mut shown = BTreeMap::new();
        if let Some(look) = &screen.look {
            named(&look.root, &mut shown);
        }
        Self {
            values,
            shown,
            running: BTreeMap::new(),
            asked: Asked::new(&screen.definition),
            lists: Rows::new(&screen.definition),
        }
    }

    /// Applies `op`; a number out of its bounds is brought back to them, a text too long is
    /// cut.
    pub fn apply(&mut self, op: ScreenOp) -> Result<(), OpError> {
        match op {
            ScreenOp::Set(name, value) => {
                self.running.remove(&name);
                self.set(name, value)
            }
            ScreenOp::Run {
                value,
                from,
                to,
                ticks,
            } => self.start((value, from, to), ticks),
            ScreenOp::Show(name) => self.element(name).map(|shown| *shown = true),
            ScreenOp::Hide(name) => self.element(name).map(|shown| *shown = false),
            ScreenOp::Toggle(name) => self.element(name).map(|shown| *shown = !*shown),
            ScreenOp::Input { input, now, answer } => {
                let lists = &self.lists;
                let refused = |list, number| lists.refused(RowAt { list, number });
                asked(self.asked.told(input, &now, answer, refused))
            }
            ScreenOp::Option {
                input,
                option,
                refused,
            } => asked(self.asked.refuse(input, option, refused)),
            ScreenOp::Offer { action, offer } => asked(self.asked.offered(action, offer)),
            ScreenOp::ListShown { list } => listed(self.lists.shown(list)),
            ScreenOp::ListRows { list, loaded, rows } => {
                listed(self.lists.told(list, loaded, rows))
            }
            ScreenOp::ListGone { list, rows } => listed(self.lists.gone(list, &rows)),
        }
    }

    fn start(&mut self, (name, from, to): (String, i32, i32), ticks: u32) -> Result<(), OpError> {
        self.running.remove(&name);
        let first = if ticks == 0 { to } else { from };
        self.set(name.clone(), ScreenValue::Number(first))?;
        if ticks > 0 {
            let running = Running {
                from: from.into(),
                to: to.into(),
                length: f64::from(ticks) / f64::from(TICK_HZ),
                gone: 0.0,
            };
            self.running.insert(name, running);
        }
        Ok(())
    }

    /// Whether a number is on its way, or an action waits.
    pub(super) fn runs(&self) -> bool {
        !self.running.is_empty() || self.asked.runs()
    }

    /// Moves the numbers on their way by `seconds`, and what an action waits.
    pub(super) fn run(&mut self, seconds: f64) {
        self.asked.run(seconds);
        for (name, mut running) in std::mem::take(&mut self.running) {
            running.gone += seconds;
            // The bounds are those of an `i32`, so the number is one.
            let now = ScreenValue::Number(running.now().round() as i32);
            if self.set(name.clone(), now).is_ok() && running.gone < running.length {
                self.running.insert(name, running);
            }
        }
    }

    fn element(&mut self, name: String) -> Result<&mut bool, OpError> {
        match self.shown.get_mut(&name) {
            Some(shown) => Ok(shown),
            None => Err(OpError::UnknownElement(name)),
        }
    }

    fn set(&mut self, name: String, value: ScreenValue) -> Result<(), OpError> {
        let Some((kind, held)) = self.values.get_mut(&name) else {
            return Err(OpError::UnknownValue(name));
        };
        *held = match (*kind, value) {
            (ValueKind::Number { min, max }, ScreenValue::Number(number)) => {
                // The loader refuses a definition whose `min` is not below its `max`.
                ScreenValue::Number(number.clamp(min, max))
            }
            (ValueKind::Flag, value @ ScreenValue::Flag(_)) => value,
            (ValueKind::Text { max_length }, ScreenValue::Text(text)) => {
                ScreenValue::Text(text.chars().take(usize::from(max_length)).collect())
            }
            _ => return Err(OpError::WrongKind(name)),
        };
        Ok(())
    }

    pub fn value(&self, name: &str) -> Option<&ScreenValue> {
        self.values.get(name).map(|(_, value)| value)
    }

    /// Whether the flag `name` is true, or the state of that name of an input, of an action or of a list holds.
    pub fn flag(&self, name: &str) -> bool {
        matches!(self.value(name), Some(ScreenValue::Flag(true)))
            || self.asked.holds(name)
            || self.lists.holds(name)
    }

    /// [`Self::flag`] for what is in `row`: what holds of the row first.
    pub(super) fn flag_in(&self, row: Option<RowAt>, name: &str) -> bool {
        let of_row = |at: RowAt| self.lists.holds_of(at, name, self.asked.row_of(at.list));
        row.and_then(of_row).unwrap_or_else(|| self.flag(name))
    }

    /// The player chooses a row, if it is there and may be chosen.
    pub(super) fn choose_row(&mut self, at: RowAt) {
        if self.lists.allows(at) {
            self.asked.choose_row(at.list, at.number);
        }
    }

    /// A text value, or a number's digits.
    pub fn text(&self, name: &str) -> String {
        match self.value(name) {
            Some(ScreenValue::Number(number)) => number.to_string(),
            Some(ScreenValue::Text(text)) => text.clone(),
            Some(ScreenValue::Flag(_)) | None => String::new(),
        }
    }

    /// How far a number is from its minimum to its maximum, 0 to 1.
    pub fn fraction(&self, name: &str) -> f32 {
        match self.values.get(name) {
            Some(&(ValueKind::Number { min, max }, ScreenValue::Number(number))) => {
                // Between two whole numbers while it is on its way: a bar moves smoothly.
                let now = (self.running.get(name)).map_or(f64::from(number), |on| on.now());
                let past = now - f64::from(min);
                (past / (f64::from(max) - f64::from(min))).clamp(0.0, 1.0) as f32
            }
            _ => 0.0,
        }
    }

    /// Whether the element `name` of the look is shown; `None` for a name the look has not.
    pub fn shown(&self, name: &str) -> Option<bool> {
        self.shown.get(name).copied()
    }
}

fn listed(fits: bool) -> Result<(), OpError> {
    fits.then_some(()).ok_or(OpError::NotListed)
}

fn asked(found: bool) -> Result<(), OpError> {
    found.then_some(()).ok_or(OpError::NotAsked)
}

fn named(element: &Element, shown: &mut BTreeMap<String, bool>) {
    if let Some(name) = &element.name {
        shown.insert(name.clone(), element.visible);
    }
    for child in &element.children {
        named(child, shown);
    }
}
