//! The actions a behaviour may send ([`IntentKind`]), how often, what the server answers
//! ([`Answer`]) and what became of them ([`IntentCounts`]).

use std::collections::BTreeMap;

use game_protocol::{ClientIntent, CommandOutcome, EditResult, WorldToClient};
use game_sim::EDIT_COOLDOWN_TICKS;
use serde::Serialize;

/// A kind of `ClientIntent` a behaviour may send.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentKind {
    EditRequest,
    SetViewDistance,
    Command,
    SetAppearance,
    SetFarView,
    Mine,
    StopMining,
    SlotAction,
}

impl IntentKind {
    pub const ALL: [Self; 8] = [
        Self::EditRequest,
        Self::SetViewDistance,
        Self::Command,
        Self::SetAppearance,
        Self::SetFarView,
        Self::Mine,
        Self::StopMining,
        Self::SlotAction,
    ];

    /// Its name in the stats' rows (the one `serde` writes: a test compares them).
    pub fn name(self) -> &'static str {
        match self {
            Self::EditRequest => "edit_request",
            Self::SetViewDistance => "set_view_distance",
            Self::Command => "command",
            Self::SetAppearance => "set_appearance",
            Self::SetFarView => "set_far_view",
            Self::Mine => "mine",
            Self::StopMining => "stop_mining",
            Self::SlotAction => "slot_action",
        }
    }

    /// `None` for the acknowledgements: they are the bot's own (`bot.rs`), never a
    /// behaviour's, since a missed or doubled one changes the load of every scenario. `None`
    /// too for the screens' actions, and for what a hand holds: of items, a bot only has the blocks
    /// it places.
    ///
    /// No `_` arm: an action added to the protocol does not compile here until it is placed.
    pub fn of(intent: &ClientIntent) -> Option<Self> {
        match intent {
            ClientIntent::EditRequest { .. } => Some(Self::EditRequest),
            ClientIntent::SetViewDistance { .. } => Some(Self::SetViewDistance),
            ClientIntent::Command { .. } => Some(Self::Command),
            ClientIntent::SetAppearance(_) => Some(Self::SetAppearance),
            ClientIntent::SetFarView { .. } => Some(Self::SetFarView),
            ClientIntent::Mine { .. } => Some(Self::Mine),
            ClientIntent::StopMining { .. } => Some(Self::StopMining),
            ClientIntent::Slot(_) => Some(Self::SlotAction),
            ClientIntent::ChunkAck { .. }
            | ClientIntent::TileAck { .. }
            | ClientIntent::Hold { .. }
            | ClientIntent::Emote { .. }
            | ClientIntent::ComeBack
            | ClientIntent::Consume { .. }
            | ClientIntent::LetGo { .. }
            | ClientIntent::UseItem { .. }
            | ClientIntent::UseOn { .. }
            | ClientIntent::Strike { .. }
            | ClientIntent::OpenInventory
            | ClientIntent::ScreenAction { .. }
            | ClientIntent::ScreenInput { .. }
            | ClientIntent::ScreenConfirm { .. }
            | ClientIntent::CloseScreen { .. }
            | ClientIntent::RealmEntered { .. } => None,
        }
    }

    /// Ticks between two of them at least: the server's own default limits (the test
    /// `tests/pace.rs` compares them), so that a bot loads the server as a player who keeps to
    /// the rules. Beyond, the server refuses them, and a run would measure refusals.
    pub fn interval_ticks(self) -> u64 {
        match self {
            // One start for each block broken, or one stop.
            Self::EditRequest | Self::Mine | Self::StopMining => u64::from(EDIT_COOLDOWN_TICKS),
            Self::Command => 10,
            Self::SlotAction => 3,
            Self::SetViewDistance | Self::SetFarView => 15,
            Self::SetAppearance => 30,
        }
    }
}

/// The server's answer to something this bot sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Edit {
        seq: u32,
        result: EditResult,
    },
    Command {
        request_id: u32,
        outcome: CommandOutcome,
    },
    /// The view distance it applied.
    ViewDistance {
        chunks: u8,
    },
}

impl Answer {
    /// `None` for the world's news, which no behaviour needs yet: in a crowd it would copy
    /// every change of the world into every bot.
    pub fn of(message: WorldToClient) -> Option<Self> {
        match message {
            WorldToClient::EditAck { seq, result } => Some(Self::Edit { seq, result }),
            WorldToClient::CommandReply {
                request_id,
                outcome,
            } => Some(Self::Command {
                request_id,
                outcome,
            }),
            WorldToClient::ViewDistance { chunks } => Some(Self::ViewDistance { chunks }),
            _ => None,
        }
    }

    /// What it answers, and whether the server did it.
    fn verdict(&self) -> (IntentKind, bool) {
        match self {
            Self::Edit { result, .. } => (
                IntentKind::EditRequest,
                matches!(result, EditResult::Accepted),
            ),
            Self::Command { outcome, .. } => (
                IntentKind::Command,
                matches!(outcome, CommandOutcome::Done(_)),
            ),
            Self::ViewDistance { .. } => (IntentKind::SetViewDistance, true),
        }
    }
}

/// What became of the actions of one kind. The server answers neither looks nor far view
/// requests on the world's channel: those stay without a verdict.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct IntentCounts {
    pub sent: u64,
    pub accepted: u64,
    pub rejected: u64,
    /// Asked faster than [`IntentKind::interval_ticks`]: never sent. A behaviour that keeps to
    /// the rules has none.
    pub held_back: u64,
}

impl IntentCounts {
    pub fn add(&mut self, other: Self) {
        self.sent += other.sent;
        self.accepted += other.accepted;
        self.rejected += other.rejected;
        self.held_back += other.held_back;
    }
}

/// The counts of every kind sent or asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct IntentTable(BTreeMap<IntentKind, IntentCounts>);

impl IntentTable {
    pub fn get(&self, kind: IntentKind) -> IntentCounts {
        self.0.get(&kind).copied().unwrap_or_default()
    }

    pub fn iter(&self) -> impl Iterator<Item = (IntentKind, IntentCounts)> {
        self.0.iter().map(|(&kind, &counts)| (kind, counts))
    }

    pub fn merge(&mut self, other: &Self) {
        for (kind, counts) in other.iter() {
            self.of(kind).add(counts);
        }
    }

    pub(super) fn of(&mut self, kind: IntentKind) -> &mut IntentCounts {
        self.0.entry(kind).or_default()
    }

    pub(super) fn answered(&mut self, answer: &Answer) {
        let (kind, done) = answer.verdict();
        let counts = self.of(kind);
        if done {
            counts.accepted += 1;
        } else {
            counts.rejected += 1;
        }
    }
}
