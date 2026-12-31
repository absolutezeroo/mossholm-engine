//! What an open screen asks of the player (ADR 0071): its inputs, and the actions that commit the player to what it
//! shows. The server decides; this holds what it last said, and what is on its way to it.
//!
//! - **One choice is under way per input.** One made meanwhile is shown, and the last of them is sent once the first is
//!   answered. What the server sets by itself is shown unless the player is ahead of it.
//! - **An action is pressed for an offer**, which the server numbers. Between the press and the answer it is not to be
//!   pressed again. An offer that takes the place of another without the player having done anything is not to be
//!   pressed for [`HOLD`]: what it says may have changed under the finger.

use std::collections::BTreeMap;

use game_content::screens::{InputDef, InputKind, ScreenDef};
use game_protocol::{InputAnswer, InputValue, RowNumber};

/// The key of what is said of a choice refused without a reason that is known.
pub(super) const NOT_ALLOWED: &str = "mossholm.screen.not_allowed";
/// How long a changed offer waits before it may be pressed, in seconds.
const HOLD: f64 = 0.5;

/// Why the last choice was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Why {
    /// The reason of that place, among the input's.
    Reason(u8),
    NotAllowed,
    TooFast,
    Dead,
}

/// What is chosen in an input, of the kind of the input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Made {
    Option(u8),
    Row(Option<RowNumber>),
}

impl From<&InputValue> for Made {
    fn from(value: &InputValue) -> Self {
        match *value {
            InputValue::Choice(option) => Self::Option(option),
            InputValue::Row(row) => Self::Row(row),
        }
    }
}

impl From<Made> for InputValue {
    fn from(made: Made) -> Self {
        match made {
            Made::Option(option) => Self::Choice(option),
            Made::Row(row) => Self::Row(row),
        }
    }
}

/// One input of the screen.
#[derive(Clone, Debug)]
struct Input {
    name: String,
    options: Vec<String>,
    /// The list it is a row of, by its place.
    list: Option<u8>,
    /// Why a choice is refused, and the name their words are under: its own, or that of its list.
    reasons: Vec<String>,
    words: String,
    /// What is shown as made: the player's last choice, or the server's.
    shown: Made,
    /// What the server last said it holds.
    held: Made,
    /// The choice the server is to answer for.
    waiting: Option<Made>,
    /// It is still to be sent.
    unsent: bool,
    /// The options refused, and the place of the reason. Those of a list say it themselves ([`super::rows`]).
    refused: BTreeMap<u8, u8>,
    why: Option<Why>,
}

impl Input {
    fn new(definition: &ScreenDef, input: &InputDef) -> Self {
        let list = match &input.kind {
            InputKind::Choice { .. } => None,
            InputKind::Row { of } => definition.list(of),
        };
        let start = match &input.kind {
            InputKind::Choice { .. } => Made::Option(input.start()),
            InputKind::Row { .. } => Made::Row(None),
        };
        let (reasons, words) = match list {
            Some((_, list)) => (&list.reasons, &list.name),
            None => (&input.reasons, &input.name),
        };
        Self {
            name: input.name.clone(),
            options: input.options().to_vec(),
            list: list.map(|(place, _)| place),
            reasons: reasons.clone(),
            words: words.clone(),
            shown: start,
            held: start,
            waiting: None,
            unsent: false,
            refused: BTreeMap::new(),
            why: None,
        }
    }

    /// Whether `value` is of its kind.
    fn takes(&self, value: Made) -> bool {
        matches!(value, Made::Row(_)) == matches!(self.shown, Made::Row(_))
    }
}

/// One action that commits the player.
#[derive(Clone, Debug, Default)]
struct Commit {
    name: String,
    action: u8,
    /// The inputs it commits to, by place.
    of: Vec<usize>,
    offer: Option<u32>,
    /// Pressed, and not answered.
    sent: bool,
    /// The next change of the offer comes from what the player did.
    expected: bool,
    /// The offer changed while a choice of the player was on its way: it is not of that choice.
    passed: bool,
    /// There was an offer since the screen opened.
    seen: bool,
    /// Seconds before it may be pressed.
    hold: f64,
}

/// A word of an input or of a list, which the language files have.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Said<'a> {
    /// That of this key of the input or the list of this name.
    Of(&'a str, String),
    /// The engine's own.
    Engine(&'static str),
    Nothing,
}

/// What the open screen asks, by the places of its definition.
#[derive(Clone, Debug, Default)]
pub(super) struct Asked {
    inputs: Vec<Input>,
    commits: Vec<Commit>,
    /// How often the server refused what the player asked for.
    refusals: u32,
}

impl Asked {
    /// What `definition` asks as the screen opens.
    pub(super) fn new(definition: &ScreenDef) -> Self {
        let inputs = (definition.inputs.iter()).map(|input| Input::new(definition, input));
        let commits = definition.confirms.iter().filter_map(|confirm| {
            let of = (definition.inputs.iter().enumerate())
                .filter(|(_, input)| confirm.of.contains(&input.name));
            Some(Commit {
                name: confirm.action.clone(),
                action: definition.action(&confirm.action)?,
                of: of.map(|(place, _)| place).collect(),
                ..Commit::default()
            })
        });
        Self {
            inputs: inputs.collect(),
            commits: commits.collect(),
            refusals: 0,
        }
    }

    /// How often the server refused a choice, or answered a press with another offer than the one pressed for. What the
    /// player sees of it is on the screen: this is for who sounds it, once each.
    pub(super) fn refusals(&self) -> u32 {
        self.refusals
    }

    fn input(&mut self, input: u8) -> Option<&mut Input> {
        self.inputs.get_mut(usize::from(input))
    }

    /// The player makes the option `option` of an input.
    pub(super) fn choose(&mut self, input: u8, option: u8) {
        let Some(asked) = self.input(input) else {
            return;
        };
        let known = usize::from(option) < asked.options.len();
        if known && !asked.refused.contains_key(&option) {
            self.make(input, Made::Option(option));
        }
    }

    /// The player chooses the row `row` of a list, one that may be chosen.
    pub(super) fn choose_row(&mut self, list: u8, row: RowNumber) {
        let input = self
            .inputs
            .iter()
            .position(|input| input.list == Some(list));
        if let Some(input) = input.and_then(|input| u8::try_from(input).ok()) {
            self.make(input, Made::Row(Some(row)));
        }
    }

    fn make(&mut self, input: u8, made: Made) {
        let Some(asked) = self.input(input) else {
            return;
        };
        if asked.shown == made || !asked.takes(made) {
            return;
        }
        asked.shown = made;
        asked.why = None;
        if asked.waiting.is_none() || asked.unsent {
            asked.waiting = Some(made);
            asked.unsent = true;
        }
        for commit in &mut self.commits {
            if commit.of.contains(&usize::from(input)) {
                commit.expected = true;
            }
        }
    }

    /// The last choice made in an input changed nothing on the server: no offer comes of it.
    fn came_to_nothing(&mut self, input: u8) {
        for commit in &mut self.commits {
            if commit.of.contains(&usize::from(input)) {
                commit.expected = false;
                if std::mem::take(&mut commit.passed) {
                    commit.hold = HOLD;
                }
            }
        }
    }

    /// The choices to be sent, each with its input: once.
    pub(super) fn take_unsent(&mut self) -> Vec<(u8, InputValue)> {
        let mut sent = Vec::new();
        for (place, input) in (0..).zip(&mut self.inputs) {
            if input.unsent
                && let Some(made) = input.waiting
            {
                input.unsent = false;
                sent.push((place, made.into()));
            }
        }
        sent
    }

    pub(super) fn has_unsent(&self) -> bool {
        self.inputs.iter().any(|input| input.unsent)
    }

    /// The server says what an input holds; `false` for one the screen has not, or of another kind. `refused` says why a
    /// row of the list of that place is.
    pub(super) fn told(
        &mut self,
        input: u8,
        now: &InputValue,
        answer: Option<InputAnswer>,
        refused: impl Fn(u8, RowNumber) -> Option<u8>,
    ) -> bool {
        let now = Made::from(now);
        let Some(asked) = self.input(input).filter(|asked| asked.takes(now)) else {
            return false;
        };
        let same = std::mem::replace(&mut asked.held, now) == now;
        let Some(answer) = answer else {
            // The answer still to come says what became of the player's.
            if asked.waiting.is_none() {
                asked.shown = now;
                asked.why = None;
            }
            return true;
        };
        let sent = asked.waiting.take();
        asked.unsent = false;
        if sent.is_some_and(|sent| sent != asked.shown) && asked.shown != now {
            // The player is ahead: it is that choice's turn.
            asked.waiting = Some(asked.shown);
            asked.unsent = true;
            return true;
        }
        // Nothing is said of a choice the player has left since.
        let left = sent.is_some_and(|sent| sent != asked.shown);
        asked.shown = now;
        asked.why = match answer {
            _ if left => None,
            InputAnswer::Accepted => None,
            InputAnswer::NotAllowed => {
                let reason = sent.and_then(|sent| match sent {
                    Made::Option(option) => asked.refused.get(&option).copied(),
                    Made::Row(row) => refused(asked.list?, row?),
                });
                Some(reason.map_or(Why::NotAllowed, Why::Reason))
            }
            InputAnswer::TooFast => Some(Why::TooFast),
            InputAnswer::Dead => Some(Why::Dead),
        };
        let refused = asked.why.is_some();
        if same {
            self.came_to_nothing(input);
        }
        if refused {
            self.refusals = self.refusals.wrapping_add(1);
        }
        true
    }

    /// The server refuses an option, for the reason of that place, or allows it again.
    pub(super) fn refuse(&mut self, input: u8, option: u8, why: Option<u8>) -> bool {
        let Some(asked) = self.input(input) else {
            return false;
        };
        match why {
            Some(why) => asked.refused.insert(option, why),
            None => asked.refused.remove(&option),
        };
        true
    }

    /// The server says what the action of that place commits to.
    pub(super) fn offered(&mut self, action: u8, offer: Option<u32>) -> bool {
        let Some(commit) = (self.commits.iter_mut()).find(|commit| commit.action == action) else {
            return false;
        };
        let changed = commit.offer != offer;
        // Another in place of the one just pressed: it may have been on its way before the press, and its price is not
        // the one read. A press that was taken leaves none until a script sets the values again.
        let answered = std::mem::take(&mut commit.sent);
        let crossed = answered && offer.is_some();
        commit.expected |= answered && offer.is_none();
        commit.offer = offer;
        if offer.is_none() || !changed {
            return true;
        }
        let waits = (commit.of.iter())
            .any(|place| (self.inputs.get(*place)).is_some_and(|input| input.waiting.is_some()));
        if waits {
            commit.passed = true;
        } else {
            let moved = commit.seen && (crossed || !commit.expected);
            if crossed {
                self.refusals = self.refusals.wrapping_add(1);
            }
            commit.hold = if moved { HOLD } else { 0.0 };
            commit.expected = false;
            commit.passed = false;
        }
        commit.seen = true;
        true
    }

    /// Whether the action `name` commits the player.
    pub(super) fn commits(&self, name: &str) -> bool {
        self.commits.iter().any(|commit| commit.name == name)
    }

    /// Presses the action `name`, one that commits: the offer it is pressed for, if it may be.
    pub(super) fn press(&mut self, name: &str) -> Option<u32> {
        if self.state(name)? != "ready" {
            return None;
        }
        let commit = (self.commits.iter_mut()).find(|commit| commit.name == name)?;
        commit.sent = true;
        commit.offer
    }

    /// Which of `due`, `ready`, `changed` and `sent` the action `name` is; `None` for one that commits to nothing.
    fn state(&self, name: &str) -> Option<&'static str> {
        let commit = self.commits.iter().find(|commit| commit.name == name)?;
        let waits =
            |place: &usize| (self.inputs.get(*place)).is_some_and(|input| input.waiting.is_some());
        Some(if commit.sent {
            "sent"
        } else if commit.offer.is_none() || commit.of.iter().any(waits) {
            // The offer there is, if any, is of the choice before.
            "due"
        } else if commit.hold > 0.0 {
            "changed"
        } else {
            "ready"
        })
    }

    /// Whether the action `name` may be pressed as far as this goes.
    pub(super) fn is_ready(&self, name: &str) -> bool {
        self.state(name).is_none_or(|state| state == "ready")
    }

    /// Whether `condition` is a state that holds: `<input>.waiting`, `<action>.due`...
    pub(super) fn holds(&self, condition: &str) -> bool {
        let Some((of, state)) = condition.split_once('.') else {
            return false;
        };
        let input = self.inputs.iter().find(|input| input.name == of);
        match state {
            "waiting" => input.is_some_and(|input| input.waiting.is_some()),
            "refused" => input.is_some_and(|input| input.why.is_some()),
            _ => self.state(of) == Some(state),
        }
    }

    /// The word that `value`, `<input>.choice` or `<input>.why`, stands for; `None` for a name that is of no input.
    pub(super) fn said(&self, value: &str) -> Option<Said<'_>> {
        let (of, said) = value.split_once('.')?;
        let input = self.inputs.iter().find(|input| input.name == of)?;
        let of_input = |words: &'_ [String], place: u8| -> Option<String> {
            words.get(usize::from(place)).cloned()
        };
        let choice = match input.shown {
            Made::Option(option) => of_input(&input.options, option),
            Made::Row(_) => None,
        };
        Some(match (said, input.why) {
            ("choice", _) => choice.map_or(Said::Nothing, |word| Said::Of(&input.name, word)),
            ("why", Some(Why::Reason(reason))) => of_input(&input.reasons, reason)
                .map_or(Said::Engine(NOT_ALLOWED), |word| {
                    Said::Of(&input.words, word)
                }),
            ("why", Some(Why::NotAllowed)) => Said::Engine(NOT_ALLOWED),
            ("why", Some(Why::TooFast)) => Said::Engine("mossholm.screen.too_fast"),
            ("why", Some(Why::Dead)) => Said::Engine("mossholm.screen.dead"),
            _ => Said::Nothing,
        })
    }

    /// The option an input shows as made, and those refused with the key of the reason.
    pub(super) fn shown(&self, input: u8) -> Option<(u8, Vec<(u8, &str)>)> {
        let input = self.inputs.get(usize::from(input))?;
        let Made::Option(made) = input.shown else {
            return None;
        };
        let refused = (input.refused.iter()).map(|(option, reason)| {
            let reason = input.reasons.get(usize::from(*reason));
            (*option, reason.map_or("", String::as_str))
        });
        Some((made, refused.collect()))
    }

    /// The row shown as chosen in the list of that place, if one is.
    pub(super) fn row_of(&self, list: u8) -> Option<RowNumber> {
        let mut inputs = self.inputs.iter();
        match inputs.find(|input| input.list == Some(list))?.shown {
            Made::Row(row) => row,
            Made::Option(_) => None,
        }
    }

    /// Whether time changes something of it.
    pub(super) fn runs(&self) -> bool {
        self.commits.iter().any(|commit| commit.hold > 0.0)
    }

    pub(super) fn run(&mut self, seconds: f64) {
        for commit in &mut self.commits {
            commit.hold = (commit.hold - seconds).max(0.0);
        }
    }

    /// Answers itself, for a screen no server has opened: every choice is taken, every action has an offer.
    pub(super) fn play_alone(&mut self) {
        let refusals = self.refusals;
        for (input, made) in self.take_unsent() {
            self.told(input, &made, Some(InputAnswer::Accepted), |_, _| None);
        }
        let wanting: Vec<(u8, u32)> = (self.commits.iter())
            .filter(|commit| commit.sent || commit.offer.is_none())
            .map(|commit| (commit.action, commit.offer.unwrap_or_default()))
            .collect();
        for (action, last) in wanting {
            self.offered(action, Some(last.wrapping_add(1)));
        }
        self.refusals = refusals;
    }
}

#[cfg(test)]
mod tests;
