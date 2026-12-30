//! What a player gives the screen it has open, and what an action commits it to (ADR 0071): the server judges and
//! holds each input, and makes the offers.
//!
//! An offer is a number that stands for what the player was told of the inputs and the values an action commits it
//! to (`confirms` of the definition). It is taken once, and only while it is the last one made. There is none while
//! a value is to be set again (after a choice made in one of those inputs, or the offer before was taken), nor while
//! an input holds an option refused by now, or no row of its list. What is true of the world meanwhile is the script's
//! to check, as it does what was asked.
//!
//! A row stands for all it says ([`Lists::stands`]): when any of it changes, the offer ends in that tick, and there is
//! another once the player was told. A row that is gone, or no longer to be seen by the player, is chosen no more.

use std::collections::{BTreeMap, BTreeSet};

use game_content::screens::{ConfirmDef, InputDef, InputKind, ScreenDef};
use game_protocol::{InputAnswer, InputValue, RowNumber, ScreenValue, UiToClient};

use super::lists::{Lists, Looking};
use super::{Held, MAX_UNTOLD, ScreenSession};

/// The definition of a player's open screen, and the lists its rows are looked up in.
#[derive(Clone, Copy)]
pub(crate) struct OnScreen<'a> {
    pub definition: &'a ScreenDef,
    pub lists: &'a Lists,
}

/// What the open screen holds of its player, by the places of the definition.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(super) struct Given {
    /// The inputs that hold something else than what they start on, or did.
    held: BTreeMap<u8, InputValue>,
    /// The options refused, by input and option: the place of the reason.
    refused: BTreeMap<(u8, u8), u8>,
    /// The inputs that hold a row the player may be committed to, and what it stood for when the offers were settled.
    rows: BTreeMap<u8, u64>,
    /// The values as last told.
    values: BTreeMap<u8, ScreenValue>,
    /// Those set since the offers were settled, and whether that changed them.
    set: BTreeMap<u8, bool>,
    /// One for each of `confirms`, once settled.
    offers: Vec<Offer>,
    last_offer: u32,
    /// Something changed that offers depend on.
    unsettled: bool,
}

/// What an action commits the player to.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Offer {
    number: Option<u32>,
    /// What the client knows of it; `None` when it is to be told whatever that is.
    told: Option<Option<u32>>,
    /// The values to be set before there is another.
    due: BTreeSet<u8>,
}

/// What became of something given.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Taken {
    No,
    /// The input held it already.
    Same,
    New,
}

fn starts_on(input: &InputDef) -> InputValue {
    match &input.kind {
        InputKind::Choice { .. } => InputValue::Choice(input.start()),
        InputKind::Row { .. } => InputValue::Row(None),
    }
}

/// The place among `confirms` of what the action of that place commits to.
fn offer_of(definition: &ScreenDef, action: u8) -> Option<usize> {
    let name = definition.actions.get(usize::from(action))?;
    (definition.confirms.iter()).position(|confirm| confirm.action == *name)
}

/// The places of the values that `confirm` commits to.
fn values_of(definition: &ScreenDef, confirm: &ConfirmDef) -> BTreeSet<u8> {
    (0..)
        .zip(&definition.values)
        .filter(|(_, value)| confirm.of.contains(&value.name))
        .map(|(place, _)| place)
        .collect()
}

impl Given {
    /// Nothing, of a screen that opens.
    pub(super) fn opened() -> Self {
        Self {
            unsettled: true,
            ..Self::default()
        }
    }

    fn holds(&self, input: u8, definition: &InputDef) -> InputValue {
        let held = self.held.get(&input).cloned();
        held.unwrap_or_else(|| starts_on(definition))
    }

    /// Whether the player may be committed to what the input of that place holds.
    fn stands(&self, input: u8, definition: &InputDef) -> bool {
        match self.holds(input, definition) {
            InputValue::Choice(option) => !self.refused.contains_key(&(input, option)),
            InputValue::Row(_) => self.rows.contains_key(&input),
        }
    }

    /// The value of that place was told to be `now`.
    pub(super) fn told(&mut self, value: u8, now: &ScreenValue) {
        let changed = self.values.get(&value) != Some(now);
        if changed {
            self.values.insert(value, now.clone());
        }
        *self.set.entry(value).or_default() |= changed;
        self.unsettled = true;
    }

    /// Ends the offers of the confirmations that `of` says: their values are to be set again.
    fn end_offers(&mut self, definition: &ScreenDef, of: impl Fn(&ConfirmDef) -> bool) {
        for (confirm, offer) in definition.confirms.iter().zip(&mut self.offers) {
            if of(confirm) {
                offer.number = None;
                offer.due = values_of(definition, confirm);
            }
        }
        self.unsettled = true;
    }
}

impl ScreenSession {
    /// What the input of that place holds; `None` for one that `definition`, the open screen's, has not.
    pub(crate) fn input(&self, definition: &ScreenDef, input: u8) -> Option<InputValue> {
        self.open?;
        let asked = definition.inputs.get(usize::from(input))?;
        Some(self.given.holds(input, asked))
    }

    /// What every input of the open screen, that of `on`, holds, in its order.
    pub(crate) fn inputs(&self, on: OnScreen<'_>) -> Vec<Held> {
        (0..)
            .zip(&on.definition.inputs)
            .map(|(place, input)| self.held(on, input, &self.given.holds(place, input)))
            .collect()
    }

    /// `value`, which `input` holds or takes, as scripts go by it.
    pub(crate) fn held(&self, on: OnScreen<'_>, input: &InputDef, value: &InputValue) -> Held {
        match value {
            InputValue::Choice(option) => Held::Choice(*option),
            InputValue::Row(None) => Held::Row(None),
            InputValue::Row(Some(row)) => {
                let looking = self.rows_of(on.definition, input);
                let id = looking.and_then(|looking| on.lists.row(looking, row.0));
                Held::Row(id.map(str::to_owned))
            }
        }
    }

    /// The row of the id `id` in the list that `input` is a row of, if the player may see it.
    pub(crate) fn row_named(
        &self,
        on: OnScreen<'_>,
        input: &InputDef,
        id: &str,
    ) -> Option<RowNumber> {
        let looking = self.rows_of(on.definition, input)?;
        on.lists.number(looking, id).map(RowNumber)
    }

    /// The list that `input` is a row of, as the player looks at it.
    pub(crate) fn rows_of(&self, definition: &ScreenDef, input: &InputDef) -> Option<&Looking> {
        match &input.kind {
            InputKind::Row { of } => self.looking(definition, of),
            InputKind::Choice { .. } => None,
        }
    }

    /// Whether `input` takes `value` at all: an option it has, a row its player may see, or none.
    fn takes(&self, on: OnScreen<'_>, input: &InputDef, value: &InputValue) -> bool {
        match (&input.kind, value) {
            (InputKind::Choice { options, .. }, InputValue::Choice(option)) => {
                usize::from(*option) < options.len()
            }
            (InputKind::Row { .. }, InputValue::Row(None)) => true,
            (InputKind::Row { .. }, InputValue::Row(Some(row))) => {
                let looking = self.rows_of(on.definition, input);
                looking.is_some_and(|looking| on.lists.row(looking, row.0).is_some())
            }
            (InputKind::Choice { .. }, InputValue::Row(_))
            | (InputKind::Row { .. }, InputValue::Choice(_)) => false,
        }
    }

    /// Whether the player may not give `value`, which the input of that place takes.
    fn refuses(
        &self,
        on: OnScreen<'_>,
        (place, input): (u8, &InputDef),
        value: &InputValue,
    ) -> bool {
        match value {
            InputValue::Choice(option) => self.given.refused.contains_key(&(place, *option)),
            InputValue::Row(None) => false,
            InputValue::Row(Some(row)) => {
                let looking = self.rows_of(on.definition, input);
                !looking.is_some_and(|looking| on.lists.may_choose(looking, row.0))
            }
        }
    }

    /// Sees what became of the rows chosen: one that is there no more is chosen no more, and one that says something
    /// else, or that nobody may choose by now, ends the offers it was in.
    pub(crate) fn see_rows(&mut self, on: OnScreen<'_>) {
        if self.given.held.is_empty() {
            return;
        }
        for (place, input) in (0..).zip(&on.definition.inputs) {
            let Some(&InputValue::Row(Some(row))) = self.given.held.get(&place) else {
                continue;
            };
            let looking = self.rows_of(on.definition, input);
            let there = looking.is_some_and(|looking| on.lists.row(looking, row.0).is_some());
            let now = looking.and_then(|looking| on.lists.stands(looking, row.0));
            if !there {
                self.given.held.insert(place, InputValue::Row(None));
                self.tell_input(place, InputValue::Row(None), None);
            }
            if self.given.rows.get(&place).copied() == now {
                continue;
            }
            match now {
                Some(now) => self.given.rows.insert(place, now),
                None => self.given.rows.remove(&place),
            };
            for (confirm, offer) in on.definition.confirms.iter().zip(&mut self.given.offers) {
                if confirm.of.contains(&input.name) {
                    offer.number = None;
                }
            }
            self.given.unsettled = true;
        }
    }

    /// The player gives `value` to an input of the open screen: judged, held, and answered.
    pub(crate) fn give(&mut self, on: OnScreen<'_>, input: u8, value: &InputValue) -> Taken {
        let Some(asked) = on.definition.inputs.get(usize::from(input)) else {
            return Taken::No;
        };
        self.see_rows(on);
        if !self.takes(on, asked, value) || self.refuses(on, (input, asked), value) {
            self.answer(on.definition, input, InputAnswer::NotAllowed);
            return Taken::No;
        }
        let taken = self.hold(on, (input, asked), value);
        self.answer(on.definition, input, InputAnswer::Accepted);
        taken
    }

    fn hold(
        &mut self,
        on: OnScreen<'_>,
        (place, input): (u8, &InputDef),
        value: &InputValue,
    ) -> Taken {
        if self.given.holds(place, input) == *value {
            return Taken::Same;
        }
        self.settle_offers(on);
        self.given.held.insert(place, value.clone());
        // What the row before stood for says nothing of this one.
        self.given.rows.remove(&place);
        self.given
            .end_offers(on.definition, |confirm| confirm.of.contains(&input.name));
        Taken::New
    }

    /// Answers what the player gave an input, whatever else is told in this tick: its client waits for it. Requests are
    /// few, so the answers are.
    pub(crate) fn answer(&mut self, definition: &ScreenDef, input: u8, answer: InputAnswer) {
        if let Some(now) = self.input(definition, input) {
            self.tell_input(input, now, Some(answer));
        }
    }

    fn tell_input(&mut self, input: u8, now: InputValue, answer: Option<InputAnswer>) {
        if let Some((session, _)) = self.open {
            self.untold.push(UiToClient::ScreenInput {
                session,
                input,
                now,
                answer,
            });
        }
    }

    /// Presses an action that commits the player to `offer`: `false` unless that is what stands now. It then stands
    /// no more. The client is told what does, in either case.
    pub(crate) fn confirm(&mut self, on: OnScreen<'_>, action: u8, offer: u32) -> bool {
        let definition = on.definition;
        self.settle_offers(on);
        let Some(place) = offer_of(definition, action) else {
            return false;
        };
        let stands = (self.given.offers.get(place)).is_some_and(|made| made.number == Some(offer));
        if stands {
            let name = definition.actions.get(usize::from(action));
            self.given
                .end_offers(definition, |confirm| Some(&confirm.action) == name);
        }
        self.tell_offer_again(on, action);
        stands
    }

    /// The client is to be told what the action of that place commits to, though it may be as it was: it waits
    /// for it.
    pub(crate) fn tell_offer_again(&mut self, on: OnScreen<'_>, action: u8) {
        if self.given.offers.is_empty() {
            self.settle_offers(on);
        }
        let place = offer_of(on.definition, action);
        if let Some(offer) = place.and_then(|place| self.given.offers.get_mut(place)) {
            offer.told = None;
            self.given.unsettled = true;
        }
    }

    /// Whether [`Self::settle_offers`] may have something to do: a row changes without its player's session knowing.
    pub(super) fn is_unsettled(&self) -> bool {
        self.given.unsettled || self.shows_lists()
    }

    /// Makes the offers that can be made of what the open screen, that of `on`, holds now, and has the client told of
    /// those that changed. After the values and the rows it was told, which they stand for.
    pub(super) fn settle_offers(&mut self, on: OnScreen<'_>) {
        let definition = on.definition;
        self.see_rows(on);
        let Some((session, _)) = self.open.filter(|_| self.given.unsettled) else {
            return;
        };
        let given = &mut self.given;
        given.unsettled = false;
        let set = std::mem::take(&mut given.set);
        let mut offers = std::mem::take(&mut given.offers);
        if offers.len() != definition.confirms.len() {
            offers = (definition.confirms.iter())
                .map(|confirm| Offer {
                    number: None,
                    // As a screen opens.
                    told: Some(None),
                    due: values_of(definition, confirm),
                })
                .collect();
        }
        for (confirm, offer) in definition.confirms.iter().zip(&mut offers) {
            for value in values_of(definition, confirm) {
                if let Some(changed) = set.get(&value) {
                    offer.due.remove(&value);
                    if *changed {
                        offer.number = None;
                    }
                }
            }
            let stands = (0..).zip(&definition.inputs).all(|(place, input)| {
                !confirm.of.contains(&input.name) || given.stands(place, input)
            });
            if !stands || !offer.due.is_empty() {
                offer.number = None;
            } else if offer.number.is_none() {
                // Past four billion of one session, back to the first.
                given.last_offer = given.last_offer.wrapping_add(1);
                offer.number = Some(given.last_offer);
            }
            if offer.told != Some(offer.number)
                && let Some(action) = definition.action(&confirm.action)
            {
                offer.told = Some(offer.number);
                self.untold.push(UiToClient::ScreenOffer {
                    session,
                    action,
                    offer: offer.number,
                });
            }
        }
        given.offers = offers;
    }
}

/// What scripts do with the inputs of an open screen.
impl ScreenSession {
    /// Sets an input of the open screen; `false` if it does not take `value`, or too much is told in this tick. A script
    /// may set what it refuses the player.
    pub(crate) fn set_input(&mut self, on: OnScreen<'_>, input: u8, value: &InputValue) -> bool {
        let asked = on.definition.inputs.get(usize::from(input));
        let Some(asked) = asked.filter(|asked| self.takes(on, asked, value)) else {
            return false;
        };
        if self.open.is_none() || self.untold.len() >= MAX_UNTOLD {
            return false;
        }
        if self.hold(on, (input, asked), value) == Taken::New {
            self.tell_input(input, value.clone(), None);
        }
        true
    }

    /// Refuses an option of an input, for the reason of that place, or allows it again; `false` for one there is not, or
    /// too much told in this tick. The option made stays made.
    pub(crate) fn refuse_option(
        &mut self,
        definition: &ScreenDef,
        (input, option): (u8, u8),
        why: Option<u8>,
    ) -> bool {
        let Some((session, _)) = self.open else {
            return false;
        };
        let known = (definition.inputs.get(usize::from(input))).is_some_and(|asked| {
            usize::from(option) < asked.options().len()
                && why.is_none_or(|why| usize::from(why) < asked.reasons.len())
        });
        if !known {
            return false;
        }
        if self.given.refused.get(&(input, option)).copied() == why {
            return true;
        }
        if self.untold.len() >= MAX_UNTOLD {
            return false;
        }
        match why {
            Some(why) => self.given.refused.insert((input, option), why),
            None => self.given.refused.remove(&(input, option)),
        };
        self.given.unsettled = true;
        self.untold.push(UiToClient::ScreenOption {
            session,
            input,
            option,
            refused: why,
        });
        true
    }
}

#[cfg(test)]
mod tests;
