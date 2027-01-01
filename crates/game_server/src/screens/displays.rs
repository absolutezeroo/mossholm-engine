//! What scripts show over the game of each player (`docs/specs/displays.md`): screens of values alone, with no session, as
//! nothing is asked of them. What changed since the last tick is told once, with the last value, however often a script
//! set it; what a tick has no room for waits its turn. Nothing of it is saved: it goes with the player's session.

use std::collections::{BTreeMap, VecDeque};

use bevy::prelude::*;
use game_net::UiChannel;
use game_protocol::{ScreenValue, UiToClient};
use lightyear::prelude::{ControlledBy, MessageSender};

use crate::streaming::ChunkStream;

/// Displays shown to one player at once, past which another is refused: a window has room for few more.
const MAX_SHOWN: usize = 16;
/// Messages one player is told in a tick, of 270 bytes at most.
const MAX_TOLD: usize = 64;

/// A value of a display.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
struct Held {
    /// `None` until a script gives it.
    now: Option<ScreenValue>,
    /// Whether it is among what is to be told.
    waits: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Untold {
    Shown(u16),
    Hidden(u16),
    Value(u16, u8),
}

impl Untold {
    fn screen(self) -> u16 {
        match self {
            Self::Shown(screen) | Self::Hidden(screen) | Self::Value(screen, _) => screen,
        }
    }
}

/// On a player: the displays scripts show them, by the number of their screen, and what their client does not know yet.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Displays {
    shown: BTreeMap<u16, Vec<Held>>,
    /// Each thing once, in the order it changed.
    untold: VecDeque<Untold>,
}

impl Displays {
    /// Shows the screen of that number, of so many `values`, none of which is given yet. One that is shown stays as it is.
    /// `false` when as many as may be are.
    pub(crate) fn show(&mut self, screen: u16, values: usize) -> bool {
        if self.shown.contains_key(&screen) {
            return true;
        }
        if self.shown.len() >= MAX_SHOWN {
            return false;
        }
        self.shown.insert(screen, vec![Held::default(); values]);
        self.untold.retain(|untold| untold.screen() != screen);
        self.untold.push_back(Untold::Shown(screen));
        true
    }

    /// Hides that screen with what it says; nothing when it is not shown.
    pub(crate) fn hide(&mut self, screen: u16) {
        if self.shown.remove(&screen).is_some() {
            self.untold.retain(|untold| untold.screen() != screen);
            self.untold.push_back(Untold::Hidden(screen));
        }
    }

    pub(crate) fn hide_all(&mut self) {
        let shown: Vec<u16> = self.shown.keys().copied().collect();
        for screen in shown {
            self.hide(screen);
        }
    }

    /// Gives the value of that index of a screen that is shown; `false` when it is not.
    pub(crate) fn set(&mut self, screen: u16, value: u8, now: ScreenValue) -> bool {
        let values = self.shown.get_mut(&screen);
        let Some(held) = values.and_then(|values| values.get_mut(usize::from(value))) else {
            return false;
        };
        if held.now.as_ref() == Some(&now) {
            return true;
        }
        held.now = Some(now);
        if !held.waits {
            held.waits = true;
            self.untold.push_back(Untold::Value(screen, value));
        }
        true
    }

    /// Takes what is told in this tick.
    fn take_told(&mut self) -> Vec<UiToClient> {
        let now = self.untold.len().min(MAX_TOLD);
        let told: Vec<Untold> = self.untold.drain(..now).collect();
        told.into_iter()
            .filter_map(|untold| match untold {
                Untold::Shown(screen) => Some(UiToClient::DisplayShown {
                    screen,
                    shown: true,
                }),
                Untold::Hidden(screen) => Some(UiToClient::DisplayShown {
                    screen,
                    shown: false,
                }),
                Untold::Value(screen, value) => {
                    let held = (self.shown.get_mut(&screen)?).get_mut(usize::from(value))?;
                    held.waits = false;
                    let now = held.now.clone()?;
                    Some(UiToClient::DisplayValue { screen, value, now })
                }
            })
            .collect()
    }
}

/// Tells each player what changed in the displays they are shown, but on a link cut off.
pub(crate) fn send_displays(
    mut players: Query<'_, '_, (&mut Displays, &ControlledBy)>,
    mut links: Query<'_, '_, (&mut MessageSender<UiToClient>, Option<&ChunkStream>)>,
) {
    for (mut displays, controlled) in &mut players {
        if displays.untold.is_empty() {
            continue;
        }
        let told = displays.take_told();
        let Ok((mut sender, stream)) = links.get_mut(controlled.owner) else {
            continue;
        };
        if stream.is_some_and(ChunkStream::cut_off) {
            continue;
        }
        for message in told {
            sender.send::<UiChannel>(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUEST: u16 = 3;
    const BOSS: u16 = 5;

    fn number(value: i32) -> ScreenValue {
        ScreenValue::Number(value)
    }

    fn shown(screen: u16, shown: bool) -> UiToClient {
        UiToClient::DisplayShown { screen, shown }
    }

    fn value(screen: u16, value: u8, now: i32) -> UiToClient {
        let now = number(now);
        UiToClient::DisplayValue { screen, value, now }
    }

    #[test]
    fn a_value_is_told_once_a_tick_and_only_when_it_differs() {
        let mut displays = Displays::default();
        assert!(!displays.set(QUEST, 0, number(1)), "not shown");
        assert!(displays.show(QUEST, 2));
        assert!(!displays.set(QUEST, 2, number(1)), "no such value");
        for now in 0..1_000 {
            assert!(displays.set(QUEST, 1, number(now)));
        }
        assert_eq!(
            displays.take_told(),
            [shown(QUEST, true), value(QUEST, 1, 999)]
        );
        assert!(displays.set(QUEST, 1, number(999)));
        assert!(displays.show(QUEST, 2), "it stays as it is");
        assert_eq!(displays.take_told(), []);
        assert!(displays.set(QUEST, 1, number(7)));
        assert_eq!(displays.take_told(), [value(QUEST, 1, 7)]);
    }

    /// Shown again it starts with nothing given, as its client has it: the values of before are not kept from it.
    #[test]
    fn one_hidden_and_shown_again_starts_anew() {
        let mut displays = Displays::default();
        displays.hide(QUEST);
        assert_eq!(displays.take_told(), []);
        displays.show(QUEST, 1);
        displays.set(QUEST, 0, number(1));
        displays.take_told();
        displays.hide(QUEST);
        displays.show(QUEST, 1);
        displays.set(QUEST, 0, number(1));
        assert_eq!(
            displays.take_told(),
            [shown(QUEST, true), value(QUEST, 0, 1)]
        );
        for _ in 0..1_000 {
            displays.hide(QUEST);
            displays.show(QUEST, 1);
        }
        displays.hide(QUEST);
        assert_eq!(displays.take_told(), [shown(QUEST, false)]);
    }

    /// A script that changes more than a tick tells keeps nobody else waiting for ever.
    #[test]
    fn what_a_tick_has_no_room_for_waits_its_turn() {
        let mut displays = Displays::default();
        let many = MAX_TOLD + 10;
        displays.show(QUEST, many);
        displays.show(BOSS, 1);
        displays.take_told();
        let change_all = |displays: &mut Displays, now| {
            for at in 0..many {
                displays.set(QUEST, u8::try_from(at).unwrap(), number(now));
            }
        };
        change_all(&mut displays, 1);
        displays.set(BOSS, 0, number(1));
        assert_eq!(displays.take_told().len(), MAX_TOLD);
        change_all(&mut displays, 2);
        let told = displays.take_told();
        assert_eq!(told.len(), MAX_TOLD);
        assert!(told.contains(&value(BOSS, 0, 1)));
        assert!(displays.untold.len() <= many);
    }

    #[test]
    fn no_more_are_shown_than_a_window_has_room_for() {
        let mut displays = Displays::default();
        for screen in 0..16 {
            assert!(displays.show(screen, 1));
        }
        assert!(!displays.show(16, 1));
        assert!(displays.show(0, 1), "shown already");
        displays.take_told();
        displays.hide_all();
        assert_eq!(displays.take_told().len(), MAX_SHOWN);
        assert!(displays.show(16, 1));
    }
}
