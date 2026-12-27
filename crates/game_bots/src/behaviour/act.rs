//! What a behaviour does ([`Act`]): the one way its actions leave, which numbers them,
//! keeps them within the server's pace and counts them, so that no behaviour does it itself.

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use game_protocol::{ClientIntent, CommandLine, Edit, MoveInput, SlotAction};
use game_voxel::ItemTypeId;

use super::intents::{Answer, IntentKind, IntentTable};

/// What one bot has sent since it plays: the last numbers used, when each kind may be sent
/// again, the counts.
#[derive(Clone, Debug, Default)]
pub(super) struct Desk {
    last_edit: u32,
    last_command: u32,
    /// The first tick each kind may be sent again.
    free_at: BTreeMap<IntentKind, u64>,
    pub(super) counts: IntentTable,
}

impl Desk {
    pub(super) fn hear(&mut self, answers: &[Answer]) {
        for answer in answers {
            self.counts.answered(answer);
        }
    }
}

/// What a bot does this tick: nothing, unless its behaviour says otherwise.
pub struct Act<'a> {
    /// The movement input, sent at this tick. Standing still by default.
    pub input: MoveInput,
    tick: u64,
    desk: &'a mut Desk,
    intents: Vec<ClientIntent>,
}

impl<'a> Act<'a> {
    pub(super) fn new(tick: u64, desk: &'a mut Desk) -> Self {
        Self {
            input: MoveInput::default(),
            tick,
            desk,
            intents: Vec::new(),
        }
    }

    /// Asks for `edit`. Its number, which its [`Answer::Edit`] repeats; `None` if it was held
    /// back.
    pub fn edit(&mut self, edit: Edit) -> Option<u32> {
        let seq = self.desk.last_edit.wrapping_add(1);
        // `drive` writes the tick when it sends: a decision knows no clock but its own.
        let request = ClientIntent::EditRequest { seq, tick: 0, edit };
        if !self.post(request) {
            return None;
        }
        self.desk.last_edit = seq;
        Some(seq)
    }

    /// Runs the command `line` (without its `/`). Its number, which its [`Answer::Command`]
    /// repeats; `None` if it was held back.
    pub fn command(&mut self, line: CommandLine) -> Option<u32> {
        let request_id = self.desk.last_command.wrapping_add(1);
        if !self.post(ClientIntent::Command { request_id, line }) {
            return None;
        }
        self.desk.last_command = request_id;
        Some(request_id)
    }

    /// Takes a new stack of `count` items `item` from the catalogue, where the server finds room. Whether it
    /// was asked for: not if it was held back.
    pub(super) fn take(&mut self, item: ItemTypeId, count: NonZeroU16) -> bool {
        self.post(ClientIntent::Slot(SlotAction::Take {
            item,
            count,
            to: None,
            // Of what a named slot held: none is named.
            revision: 0,
        }))
    }

    /// Sends any other action. Whether it was sent: not if it was held back. An edit or a
    /// command given here is numbered like the others. An acknowledgement is never a
    /// behaviour's to send ([`IntentKind::of`]).
    pub fn send(&mut self, intent: ClientIntent) -> bool {
        match intent {
            ClientIntent::EditRequest { edit, .. } => self.edit(edit).is_some(),
            ClientIntent::Command { line, .. } => self.command(line).is_some(),
            other => self.post(other),
        }
    }

    fn post(&mut self, intent: ClientIntent) -> bool {
        let Some(kind) = IntentKind::of(&intent) else {
            debug_assert!(false, "a behaviour sends no acknowledgement: {intent:?}");
            return false;
        };
        let free_at = self.desk.free_at.entry(kind).or_default();
        let counts = self.desk.counts.of(kind);
        if self.tick < *free_at {
            counts.held_back += 1;
            return false;
        }
        *free_at = self.tick + kind.interval_ticks();
        counts.sent += 1;
        self.intents.push(intent);
        true
    }

    pub(super) fn done(self) -> Decision {
        Decision {
            input: self.input,
            intents: self.intents,
        }
    }
}

/// What one tick's decision sends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decision {
    pub input: MoveInput,
    /// In the order the behaviour asked for them.
    pub intents: Vec<ClientIntent>,
}
