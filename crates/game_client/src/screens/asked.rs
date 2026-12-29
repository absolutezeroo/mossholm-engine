//! What an open screen asks of the player (ADR 0071): its inputs, and the actions that commit the player to what it
//! shows. The server decides; this holds what it last said, and what is on its way to it.
//!
//! - **One choice is under way per input.** One made meanwhile is shown, and the last of them is sent once the first is
//!   answered. What the server sets by itself is shown unless the player is ahead of it.
//! - **An action is pressed for an offer**, which the server numbers. Between the press and the answer it is not to be
//!   pressed again. An offer that takes the place of another without the player having done anything is not to be
//!   pressed for [`HOLD`]: what it says may have changed under the finger.

use std::collections::BTreeMap;

use game_content::screens::ScreenDef;
use game_protocol::{InputAnswer, InputValue};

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

/// One input of the screen.
#[derive(Clone, Debug, Default)]
struct Input {
    name: String,
    options: Vec<String>,
    reasons: Vec<String>,
    /// The option shown as made: the player's last, or the server's.
    shown: u8,
    /// The option the server last said it holds.
    held: u8,
    /// The option the server is to answer for.
    waiting: Option<u8>,
    /// It is still to be sent.
    unsent: bool,
    /// The options refused, and the place of the reason.
    refused: BTreeMap<u8, u8>,
    why: Option<Why>,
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

/// A word of an input, which the language files have.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Said<'a> {
    /// That of this key of this input.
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
}

impl Asked {
    /// What `definition` asks as the screen opens.
    pub(super) fn new(definition: &ScreenDef) -> Self {
        let inputs = definition.inputs.iter().map(|input| Input {
            name: input.name.clone(),
            options: input.options().to_vec(),
            reasons: input.reasons.clone(),
            shown: input.start(),
            held: input.start(),
            ..Input::default()
        });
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
        }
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
        if !known || asked.shown == option || asked.refused.contains_key(&option) {
            return;
        }
        asked.shown = option;
        asked.why = None;
        if asked.waiting.is_none() || asked.unsent {
            asked.waiting = Some(option);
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

    /// The choices to be sent, each an input and its option: once.
    pub(super) fn take_unsent(&mut self) -> Vec<(u8, u8)> {
        let mut sent = Vec::new();
        for (place, input) in (0..).zip(&mut self.inputs) {
            if input.unsent
                && let Some(option) = input.waiting
            {
                input.unsent = false;
                sent.push((place, option));
            }
        }
        sent
    }

    pub(super) fn has_unsent(&self) -> bool {
        self.inputs.iter().any(|input| input.unsent)
    }

    /// The server says what an input holds; `false` for one the screen has not.
    pub(super) fn told(
        &mut self,
        input: u8,
        now: &InputValue,
        answer: Option<InputAnswer>,
    ) -> bool {
        let Some(asked) = self.input(input) else {
            return false;
        };
        let InputValue::Choice(now) = *now else {
            // Nothing draws a list yet, nor what is chosen in it.
            return asked.options.is_empty();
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
                let reason = sent.and_then(|sent| asked.refused.get(&sent));
                Some(reason.map_or(Why::NotAllowed, |reason| Why::Reason(*reason)))
            }
            InputAnswer::TooFast => Some(Why::TooFast),
            InputAnswer::Dead => Some(Why::Dead),
        };
        if same {
            self.came_to_nothing(input);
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
        Some(match (said, input.why) {
            ("choice", _) => of_input(&input.options, input.shown)
                .map_or(Said::Nothing, |word| Said::Of(&input.name, word)),
            ("why", Some(Why::Reason(reason))) => of_input(&input.reasons, reason)
                .map_or(Said::Engine("mossholm.screen.not_allowed"), |word| {
                    Said::Of(&input.name, word)
                }),
            ("why", Some(Why::NotAllowed)) => Said::Engine("mossholm.screen.not_allowed"),
            ("why", Some(Why::TooFast)) => Said::Engine("mossholm.screen.too_fast"),
            ("why", Some(Why::Dead)) => Said::Engine("mossholm.screen.dead"),
            _ => Said::Nothing,
        })
    }

    /// The option an input shows as made, and those refused with the key of the reason.
    pub(super) fn shown(&self, input: u8) -> Option<(u8, Vec<(u8, &str)>)> {
        let input = self.inputs.get(usize::from(input))?;
        let refused = (input.refused.iter()).map(|(option, reason)| {
            let reason = input.reasons.get(usize::from(*reason));
            (*option, reason.map_or("", String::as_str))
        });
        Some((input.shown, refused.collect()))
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
        for (input, option) in self.take_unsent() {
            self.told(
                input,
                &InputValue::Choice(option),
                Some(InputAnswer::Accepted),
            );
        }
        let wanting: Vec<(u8, u32)> = (self.commits.iter())
            .filter(|commit| commit.sent || commit.offer.is_none())
            .map(|commit| (commit.action, commit.offer.unwrap_or_default()))
            .collect();
        for (action, last) in wanting {
            self.offered(action, Some(last.wrapping_add(1)));
        }
    }
}

#[cfg(test)]
mod tests;
