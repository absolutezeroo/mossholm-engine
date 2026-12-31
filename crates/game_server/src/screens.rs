//! Screen sessions (ADR 0071): only the server opens a screen, a player has at most one, and
//! what a client asks of it names its session, so that nothing asked of a closed screen is ever
//! done. The requests themselves are queued and applied with the inventory's
//! (`inventory::requests`), in the order asked. Whoever changes a session, a player's request
//! or a mod's script, leaves here what the client is to be told, and [`send_screens`] sends it:
//! one path, so the messages keep the order of the changes. What a player gives a screen, and what its
//! actions commit it to, is `inputs`; the lists it shows are `shown`, and what scripts put in them `lists`. The screens
//! shown over the game, which have no session, are `displays`.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::screens::ScreenDefs;
use game_net::UiChannel;
use game_protocol::{ItemId, RecipeStop, ScreenValue, UiToClient};
use game_voxel::BlockPos;
use lightyear::prelude::{ControlledBy, MessageSender};

use crate::streaming::ChunkStream;

mod displays;
mod inputs;
mod lists;
mod shown;

pub(crate) use displays::{Displays, send_displays};
pub(crate) use inputs::{OnScreen, Taken};
pub(crate) use lists::{Audience, ListOf, Lists, Looking, NewRow};
pub use shown::{
    DEFAULT_LIST_BYTES_PER_PLAYER, DEFAULT_LIST_BYTES_PER_TICK, LIST_BYTES_PER_PLAYER_RANGE,
    LIST_BYTES_PER_TICK_RANGE, ListLimits,
};

/// Messages one player is left to be told in a tick, past which values are refused: a screen
/// has 64 values at most.
const MAX_UNTOLD: usize = 128;

/// The content's screens: their definitions, which clients get in the registry snapshot, and
/// the one the game's players open as their inventory.
#[derive(Resource, Clone, PartialEq, Eq, Default, Debug)]
pub struct PackScreens {
    pub defs: ScreenDefs,
    /// The number of the inventory screen, if the game pack names one.
    pub inventory: Option<u16>,
}

impl PackScreens {
    /// The screen of that number, as a session that has it open goes by it.
    pub(crate) fn on<'a>(&'a self, screen: u16, lists: &'a Lists) -> Option<OnScreen<'a>> {
        let (_, definition) = self.defs.get(screen)?;
        Some(OnScreen { definition, lists })
    }
}

/// On a player: the screen it has open, the numbers its sessions took, and what its client is
/// still to be told.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
#[require(Displays)]
pub struct ScreenSession {
    /// The session and its screen's number.
    open: Option<(u16, u16)>,
    last: u16,
    untold: Vec<UiToClient>,
    /// The cell whose container the open screen shows.
    container: Option<BlockPos>,
    /// The cell whose container is to be opened once read.
    opening: Option<BlockPos>,
    /// The cell of the block that the open screen came with and shows nothing of: a place to work at.
    block: Option<BlockPos>,
    /// The slot and the stack of the player that the open screen shows the inside of.
    holder: Option<(u16, ItemId)>,
    /// Whether what lay in the grid of the screen before may still be there ([`Self::settle`]).
    just_opened: bool,
    given: inputs::Given,
    /// What the lists of the open screen show, by their place: those that show something.
    shown: BTreeMap<u8, shown::Shown>,
}

/// What a player did on the screen it has open, for whoever listens.
#[derive(Event, Clone, Debug)]
pub(crate) struct ScreenUsed {
    pub player: Entity,
    /// The screen's number.
    pub screen: u16,
    pub did: ScreenDid,
}

/// What an input holds, as scripts go by it: a row by its id, which it had as this was said and may have no more.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Held {
    /// The option of that place.
    Choice(u8),
    /// `None` while none is chosen.
    Row(Option<String>),
}

/// By the places of the screen's definition.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum ScreenDid {
    Closed,
    /// It asked for that action, while the inputs held these.
    Pressed {
        action: u8,
        inputs: Vec<Held>,
    },
    /// It gave that input another value, which the server took.
    Entered {
        input: u8,
        value: Held,
    },
}

impl ScreenSession {
    fn shows_nothing(&mut self) {
        (self.container, self.opening, self.block) = (None, None, None);
        self.holder = None;
    }

    /// Opens the screen of that number in place of the open one: the new session's number.
    pub(crate) fn open(&mut self, screen: u16) -> u16 {
        // Back to 1 after 65,535 openings: a request that old cannot still travel.
        self.last = self.last.checked_add(1).unwrap_or(1);
        self.open = Some((self.last, screen));
        self.shows_nothing();
        self.just_opened = true;
        self.given = inputs::Given::opened();
        self.shown.clear();
        // What was still to be said of the screen before is moot: this one replaces it.
        self.untold.clear();
        self.untold.push(UiToClient::OpenScreen {
            session: self.last,
            screen,
        });
        self.last
    }

    /// Opens `screen` on the container of `cell`, as [`Self::open`].
    pub(crate) fn open_container(&mut self, screen: u16, cell: BlockPos) -> u16 {
        let session = self.open(screen);
        self.container = Some(cell);
        session
    }

    /// Opens `screen` at the block of `cell`, of which it shows nothing, as [`Self::open`].
    pub(crate) fn open_at(&mut self, screen: u16, cell: BlockPos) -> u16 {
        let session = self.open(screen);
        self.block = Some(cell);
        session
    }

    /// Opens `screen` on what is inside the stack `item` of its player, in `slot`, as [`Self::open`].
    pub(crate) fn open_holder(&mut self, screen: u16, (slot, item): (u16, ItemId)) -> u16 {
        let session = self.open(screen);
        self.holder = Some((slot, item));
        session
    }

    /// The open session, with the slot and the stack of its player that it shows the inside of.
    pub(crate) fn holder(&self) -> Option<(u16, u16, ItemId)> {
        let (session, _) = self.open?;
        let (slot, item) = self.holder?;
        Some((session, slot, item))
    }

    /// The cell of the block that the open screen came with, when it shows nothing of it.
    pub(crate) fn block(&self) -> Option<BlockPos> {
        self.open.and(self.block)
    }

    /// Whether the open screen's grid may still hold what lay in the one before.
    pub(crate) fn just_opened(&self) -> bool {
        self.open.is_some() && self.just_opened
    }

    /// The grid of the open screen holds only what is laid there from now on.
    pub(crate) fn settle(&mut self) {
        self.just_opened = false;
    }

    /// The open session and the cell whose container it shows.
    pub(crate) fn container(&self) -> Option<(u16, BlockPos)> {
        let (session, _) = self.open?;
        Some((session, self.container?))
    }

    /// The cell whose container waits to be opened.
    pub(crate) fn opening(&self) -> Option<BlockPos> {
        self.opening
    }

    /// Asks for the container of `cell` to be opened once it is read, in place of any asked
    /// before; `None` asks for nothing.
    pub(crate) fn set_opening(&mut self, cell: Option<BlockPos>) {
        self.opening = cell;
    }

    /// The number of the open screen, whatever its session.
    pub(crate) fn current(&self) -> Option<u16> {
        self.open.map(|(_, screen)| screen)
    }

    /// Closes `session`, as its client did; `false` if it is not the open one.
    pub(crate) fn close(&mut self, session: u16) -> bool {
        let open = self.screen(session).is_some();
        if open {
            self.open = None;
            self.shows_nothing();
            self.given = inputs::Given::default();
            self.shown.clear();
            self.untold.clear();
        }
        open
    }

    /// Closes the open screen from here, telling its client; `false` if none is open.
    pub(crate) fn dismiss(&mut self) -> bool {
        let Some((session, _)) = self.open.take() else {
            return false;
        };
        self.shows_nothing();
        self.given = inputs::Given::default();
        self.shown.clear();
        // After its opening, when that is still to be told: the client may be showing the
        // screen it replaced, which only this closes.
        self.untold.push(UiToClient::CloseScreen { session });
        true
    }

    /// Tells the open screen that the value of that index is `now`; `false` if none is open,
    /// or too much is told in this tick.
    pub(crate) fn tell(&mut self, value: u8, now: ScreenValue) -> bool {
        let Some((session, _)) = self.open else {
            return false;
        };
        let room = self.untold.len() < MAX_UNTOLD;
        if room {
            self.given.told(value, &now);
            self.untold.push(UiToClient::ScreenValue {
                session,
                value,
                now,
            });
        }
        room
    }

    /// Tells the open screen what became of a recipe asked there ([`UiToClient::RecipeMade`]); nothing if none
    /// is open, or too much is told in this tick.
    pub(crate) fn tell_made(&mut self, recipe: u16, times: u16, stop: Option<RecipeStop>) {
        if let Some((session, _)) = self.open
            && self.untold.len() < MAX_UNTOLD
        {
            self.untold.push(UiToClient::RecipeMade {
                session,
                recipe,
                times,
                stop,
            });
        }
    }

    /// The number of the screen open as `session`.
    pub(crate) fn screen(&self, session: u16) -> Option<u16> {
        self.open
            .filter(|(open, _)| *open == session)
            .map(|(_, screen)| screen)
    }
}

impl ScreenSession {
    /// Takes all that its client is to be told, and about how many bytes of it are of lists: what was left for it, then
    /// the rows, then the offers, which stand for both.
    fn take_told(&mut self, screens: &PackScreens, lists: &Lists) -> (Vec<UiToClient>, usize) {
        let mut told = std::mem::take(&mut self.untold);
        let (mut rows, bytes) = self.take_lists();
        told.append(&mut rows);
        if self.is_unsettled()
            && let Some(on) = (self.current()).and_then(|open| screens.on(open, lists))
        {
            self.settle_offers(on);
        }
        told.append(&mut self.untold);
        (told, bytes)
    }
}

/// Sends each player what became of its screen, but to a link cut off. The rows of its lists are taken from what its
/// link may be sent, as the chunks are, without waiting for them ([`ChunkStream::rows_left`]).
pub(crate) fn send_screens(
    mut players: Query<'_, '_, (&mut ScreenSession, &ControlledBy)>,
    mut links: Query<'_, '_, (&mut MessageSender<UiToClient>, Option<&mut ChunkStream>)>,
    screens: Res<'_, PackScreens>,
    mut lists: ResMut<'_, Lists>,
    limits: Res<'_, ListLimits>,
) {
    let left = |link: Entity| match links.get(link) {
        Ok((_, Some(stream))) => usize::try_from(stream.rows_left()).unwrap_or(0),
        Ok((_, None)) => usize::MAX,
        Err(_) => 0,
    };
    let looking = (players.iter_mut())
        .filter(|(session, _)| session.shows_lists())
        .map(|(session, controlled)| {
            let most = left(controlled.owner).min(limits.bytes_per_player);
            (most, session.into_inner())
        });
    shown::tell_lists(looking, &mut lists, limits.bytes_per_tick);
    for (mut session, controlled) in &mut players {
        if session.untold.is_empty() && !session.is_unsettled() {
            continue;
        }
        let (told, bytes) = session.take_told(&screens, &lists);
        if told.is_empty() {
            continue;
        }
        let Ok((mut sender, stream)) = links.get_mut(controlled.owner) else {
            continue;
        };
        if let Some(mut stream) = stream {
            if stream.cut_off() {
                continue;
            }
            if bytes > 0 {
                stream.spend(bytes);
            }
        }
        for message in told {
            sender.send::<UiChannel>(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_replaces_the_screen_and_its_old_session_is_dead() {
        let mut session = ScreenSession::default();
        let first = session.open(3);
        let second = session.open(3);
        assert_ne!(first, second);
        assert_eq!(session.screen(first), None);
        assert!(!session.close(first));
        assert_eq!(session.screen(second), Some(3));
        assert!(session.close(second));
        assert!(!session.close(second));
        assert_eq!(session.screen(second), None);
    }

    #[test]
    fn a_screen_replaced_is_told_of_no_more_and_one_dismissed_is_closed() {
        let mut session = ScreenSession::default();
        assert!(!session.dismiss());
        assert!(!session.tell(0, ScreenValue::Flag(true)));
        session.open(3);
        assert!(session.tell(0, ScreenValue::Flag(true)));
        let second = session.open(4);
        let told = [UiToClient::OpenScreen {
            session: second,
            screen: 4,
        }];
        assert_eq!(session.untold, told);
        assert!(session.dismiss());
        assert_eq!(session.current(), None);
        assert_eq!(
            session.untold.last(),
            Some(&UiToClient::CloseScreen { session: second })
        );
        assert!(!session.dismiss());
    }

    #[test]
    fn values_past_a_ticks_share_are_refused() {
        let mut session = ScreenSession::default();
        session.open(3);
        for _ in 1..MAX_UNTOLD {
            assert!(session.tell(0, ScreenValue::Flag(true)));
        }
        assert!(!session.tell(0, ScreenValue::Flag(true)));
        assert_eq!(session.untold.len(), MAX_UNTOLD);
    }

    #[test]
    fn a_session_never_opened_is_nothing() {
        let mut session = ScreenSession::default();
        assert_eq!(session.screen(0), None);
        assert!(!session.close(0));
    }
}
