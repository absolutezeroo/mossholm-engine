//! The mode each player is in (ADR 0099): [`PlayerMode`] says which, [`GameModes`] what each does, and
//! [`PlayModes`] reads one by the other, the same way on both sides. Nothing here, nor anywhere else, asks for
//! a mode by its name: only for one of its rules.

use std::sync::LazyLock;

use bevy::ecs::system::SystemParam;
use bevy::prelude::{Component, Deref, Res, Resource};
use game_content::items::ItemType;
use game_content::modes::{Flight, ModeRules, ModeTable};
use serde::{Deserialize, Serialize};

use crate::physics::body::BodyMotion;
use crate::physics::player::MoveAbilities;

/// The modes of the packs, from the same source as [`Blocks`](crate::Blocks) and inserted with it: what both
/// sides number them by.
#[derive(Resource, Deref, Clone, PartialEq, Eq, Default, Debug)]
pub struct GameModes(pub ModeTable);

/// On a player: its mode, by its number in [`GameModes`]. Set by the server alone, replicated to everyone and
/// predicted by its owner, who replays by the rules it had at each tick. A player without one lives by the
/// rules of a mode that says nothing.
///
/// Wire format: postcard, one byte.
#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct PlayerMode(pub u8);

/// How a player lives without any mode. A `static` and not a `const`: [`GameModes::rules`] lends it.
static PLAIN: ModeRules = ModeRules::PLAIN;

impl GameModes {
    /// The rules of `mode`: those of a mode that says nothing for none, or for a number of no mode.
    #[must_use]
    pub fn rules(&self, mode: Option<&PlayerMode>) -> &ModeRules {
        mode.and_then(|mode| self.0.get(mode.0))
            .map_or(&PLAIN, |(_, rules)| rules)
    }
}

/// Reads the rules of players in a system.
#[derive(SystemParam)]
pub struct PlayModes<'w> {
    modes: Option<Res<'w, GameModes>>,
}

impl PlayModes<'_> {
    /// The modes there are, none in an app that has none.
    #[must_use]
    pub fn table(&self) -> &ModeTable {
        static NONE: LazyLock<ModeTable> = LazyLock::new(ModeTable::default);
        self.modes.as_ref().map_or(&*NONE, |modes| &modes.0)
    }

    /// [`GameModes::rules`], in an app that may have no modes.
    #[must_use]
    pub fn rules(&self, mode: Option<&PlayerMode>) -> &ModeRules {
        self.modes
            .as_ref()
            .map_or(&PLAIN, |modes| modes.rules(mode))
    }
}

/// Whether a player in a mode of these `rules` takes away at once any block it breaks, whatever that takes, with
/// `held` in its hand.
#[must_use]
pub fn breaks_at_once(rules: &ModeRules, held: Option<&ItemType>) -> bool {
    rules.breaks_at_once && !held.is_some_and(|item| item.spares_blocks)
}

/// `body` as a player in a mode of these `rules` has it: it may reach further.
#[must_use]
pub fn body_in(rules: &ModeRules, body: BodyMotion) -> BodyMotion {
    BodyMotion {
        reach: body.reach.saturating_add(rules.reach()),
        ..body
    }
}

/// What a mode of these `rules` adds to `given`, what a player's rights let it do: the most of the two.
#[must_use]
pub fn abilities_in(rules: &ModeRules, given: MoveAbilities) -> MoveAbilities {
    let flies = rules.fly != Flight::No;
    MoveAbilities {
        fly: given.fly || flies,
        max_fly_speed: match (given.fly, flies) {
            (true, true) => given.max_fly_speed.max(rules.max_fly_speed),
            (false, true) => rules.max_fly_speed,
            (_, false) => given.max_fly_speed,
        },
        noclip: given.noclip || rules.noclip,
        inert: given.inert,
        aloft: given.aloft || rules.fly == Flight::Always,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modes(rules: &[ModeRules]) -> GameModes {
        let named = (0..).zip(rules);
        let named = named.map(|(number, rules)| (format!("a:mode_{number}"), rules.clone()));
        GameModes(ModeTable::new(named.collect(), None).unwrap())
    }

    #[test]
    fn no_mode_and_an_unknown_one_are_plain() {
        let free = ModeRules {
            free_blocks: true,
            ..ModeRules::default()
        };
        let modes = modes(&[ModeRules::default(), free.clone()]);
        assert_eq!(modes.rules(Some(&PlayerMode(1))), &free);
        for mode in [None, Some(PlayerMode(2)), Some(PlayerMode(255))] {
            assert_eq!(modes.rules(mode.as_ref()), &ModeRules::default());
        }
    }

    #[test]
    fn flight_is_the_most_a_mode_and_rights_give() {
        let none = MoveAbilities::default();
        let by_right = MoveAbilities {
            fly: true,
            max_fly_speed: -2,
            ..none
        };
        let mode = |fly, max_fly_speed| ModeRules {
            fly,
            max_fly_speed,
            ..ModeRules::default()
        };
        assert_eq!(abilities_in(&mode(Flight::No, 0), by_right), by_right);
        assert_eq!(abilities_in(&mode(Flight::No, 0), none), none);
        let may = abilities_in(&mode(Flight::May, -4), none);
        // Its own speed, not the level 0 of who has no right.
        assert_eq!((may.fly, may.max_fly_speed, may.aloft), (true, -4, false));
        let both = abilities_in(&mode(Flight::Always, 3), by_right);
        assert_eq!((both.max_fly_speed, both.aloft), (3, true));
        let slower = abilities_in(&mode(Flight::May, -4), by_right);
        assert_eq!(slower.max_fly_speed, -2);
        // A dead player does nothing, whatever its mode.
        let dead = MoveAbilities {
            inert: true,
            ..none
        };
        assert!(abilities_in(&mode(Flight::May, 0), dead).inert);
    }

    #[test]
    fn a_mode_reaches_further() {
        let rules = ModeRules {
            more_reach: Some(2048),
            ..ModeRules::default()
        };
        let body = BodyMotion::DEFAULT;
        assert_eq!(body_in(&rules, body).reach, body.reach + 2048);
        assert_eq!(body_in(&ModeRules::default(), body), body);
    }
}
