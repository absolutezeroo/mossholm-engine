//! Screen sessions (ADR 0071): only the server opens a screen, a player has at most one, and
//! what a client asks of it names its session, so that nothing asked of a closed screen is ever
//! done. The requests themselves are queued and applied with the inventory's
//! (`inventory::requests`), in the order asked.

use bevy::prelude::*;
use game_content::screens::ScreenDefs;

/// The content's screens: their definitions, which clients get in the registry snapshot, and
/// the one the game's players open as their inventory.
#[derive(Resource, Clone, PartialEq, Eq, Default, Debug)]
pub struct PackScreens {
    pub defs: ScreenDefs,
    /// The number of the inventory screen, if the game pack names one.
    pub inventory: Option<u16>,
}

/// On a player: the screen it has open, and the numbers its sessions took.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub struct ScreenSession {
    /// The session and its screen's number.
    open: Option<(u16, u16)>,
    last: u16,
}

impl ScreenSession {
    /// Opens the screen of that number in place of the open one: the new session's number.
    pub(crate) fn open(&mut self, screen: u16) -> u16 {
        // Back to 1 after 65,535 openings: a request that old cannot still travel.
        self.last = self.last.checked_add(1).unwrap_or(1);
        self.open = Some((self.last, screen));
        self.last
    }

    /// The number of the open screen, whatever its session.
    pub(crate) fn current(&self) -> Option<u16> {
        self.open.map(|(_, screen)| screen)
    }

    /// Closes `session`; `false` if it is not the open one.
    pub(crate) fn close(&mut self, session: u16) -> bool {
        let open = self.screen(session).is_some();
        if open {
            self.open = None;
        }
        open
    }

    /// The number of the screen open as `session`.
    pub(crate) fn screen(&self, session: u16) -> Option<u16> {
        self.open
            .filter(|(open, _)| *open == session)
            .map(|(_, screen)| screen)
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
    fn a_session_never_opened_is_nothing() {
        let mut session = ScreenSession::default();
        assert_eq!(session.screen(0), None);
        assert!(!session.close(0));
    }
}
