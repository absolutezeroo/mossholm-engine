//! The players of the world: as scripts read them, copied before they run, and as what a script asks of one finds it.

use std::collections::BTreeMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::screens::ValueKind;
use game_persistence::RealmId;
use game_protocol::{PlayerId, ScreenValue};
use game_script::{Pos, ScreensShowListCommand};
use game_sim::{
    Bodies, BodyState, GaugeNames, PlayModes, PlayerInput, PlayerMode, SimPos, Statuses, VoxelWorld,
};
use game_voxel::{Aabb, BlockPos, SUB_BLOCK_UNITS, SubBlockPos};

use super::super::screens::Shown;
use super::super::world::{Seen, Vitals, Waits};
use super::{feet_of, script_pos_in};
use crate::creatures::harmed::Attacker;
use crate::gauges::{BodyRules, Dead, GaugeRules, PlayerGauges, boxes_of_living};
use crate::inventory::{ItemSystem, SelectedSlot};
use crate::mode_switch::{ModeSwitch, NotChanged};
use crate::realm::InRealm;
use crate::screens::{Displays, Lists, OnScreen, PackScreens, ScreenSession};
use crate::session::{SessionPlayer, Sessions, any_in_world};

/// Why nothing is done to a player: it is no more in the game.
pub(super) const GONE: &str = "the player left";

/// Why nothing is done to a player where it is not.
pub(super) const ELSEWHERE: &str = "the player is in another realm";

/// The cell scripts are told that a player of `realm` is in.
pub(in crate::scripts) fn feet_told(realm: RealmId, at: SubBlockPos) -> Option<Pos> {
    Some(script_pos_in(realm, at.block()))
}

/// The players of the world, as scripts see them and as blocks would close on them.
#[derive(SystemParam)]
pub(in crate::scripts) struct Present<'w, 's> {
    pub(super) players: Query<
        'w,
        's,
        (
            Entity,
            (&'static SessionPlayer, &'static InRealm),
            &'static SimPos,
            Option<&'static BodyState>,
            Option<&'static SelectedSlot>,
            Option<&'static mut PlayerGauges>,
            Option<&'static mut Statuses>,
            Option<&'static mut ScreenSession>,
            Has<Dead>,
            Option<&'static PlayerInput>,
            Option<&'static PlayerMode>,
        ),
    >,
    pub(super) displays: Query<'w, 's, &'static mut Displays>,
    pub(super) screens: Res<'w, PackScreens>,
    pub(super) lists: ResMut<'w, Lists>,
    pub(super) bodies: Res<'w, Bodies>,
    sessions: Res<'w, Sessions>,
    pub(super) gauge_rules: Option<Res<'w, GaugeRules>>,
    pub(super) gauge_names: Option<Res<'w, GaugeNames>>,
    pub(super) body_rules: Option<Res<'w, BodyRules>>,
    modes: PlayModes<'w>,
}

impl Present<'_, '_> {
    /// Each player as scripts see it, with its inventory moved out: [`give_back`].
    pub(super) fn seen(
        &self,
        items: &mut ItemSystem<'_, '_>,
        at_tick: (u64, game_sim::Tick),
    ) -> BTreeMap<u32, Seen> {
        let rules = self.gauge_rules.as_deref().map(|rules| &rules.0);
        self.players
            .iter()
            .map(
                |(
                    entity,
                    (session, &InRealm(realm)),
                    at,
                    _,
                    slot,
                    gauges,
                    statuses,
                    screen,
                    _,
                    input,
                    mode,
                )| {
                    let seen = Seen {
                        screen: Shown::of(&self.screens.defs, screen),
                        entity,
                        feet: feet_told(realm, at.0),
                        slot: slot.map(|slot| slot.0),
                        look: input.map_or((0, 0), |input| (input.0.yaw, input.0.pitch)),
                        inventory: items.lend(entity),
                        vitals: Vitals::of(gauges, statuses, rules, at_tick),
                        mode: mode.map(|mode| mode.0),
                        waiting: Waits::default(),
                    };
                    (session.player.get(), seen)
                },
            )
            .collect()
    }

    /// The boxes of the players of `realm`, in which scripts put no block.
    pub(super) fn boxes(&self, realm: RealmId) -> Vec<Aabb> {
        let here = (self.players.iter()).filter(|(_, (_, of), ..)| of.0 == realm);
        let players = here.map(|(_, _, at, body, .., dead, _, _)| (at, body, dead));
        boxes_of_living(&self.bodies, players)
    }

    /// Whether the player `entity` is within the world with its feet in the middle of `cell`.
    pub(super) fn has_room(&self, entity: Entity, cell: BlockPos) -> bool {
        self.players
            .get(entity)
            .is_ok_and(|(_, _, _, body, ..)| any_in_world(self.bodies.motion(body), feet_of(cell)))
    }

    /// The realm of the player `entity`.
    pub(super) fn realm_of(&self, entity: Entity) -> Option<RealmId> {
        let (_, (_, realm), ..) = self.players.get(entity).ok()?;
        Some(realm.0)
    }

    /// Whether the player `entity` is in `realm`; why nothing is done to it there, if not.
    pub(in crate::scripts) fn stands_in(
        &self,
        entity: Entity,
        realm: RealmId,
    ) -> Result<(), &'static str> {
        let is_in = self.realm_of(entity).ok_or(GONE)?;
        (is_in == realm).then_some(()).ok_or(ELSEWHERE)
    }

    /// The middle of the body of the player `entity` of `realm`, about: where what is given it goes.
    pub(in crate::scripts) fn waist(
        &self,
        entity: Entity,
        realm: RealmId,
    ) -> Result<SubBlockPos, &'static str> {
        self.stands_in(entity, realm)?;
        let (_, _, at, ..) = self.players.get(entity).map_err(|_| GONE)?;
        let SubBlockPos { x, y, z } = at.0;
        Ok(SubBlockPos::new(x, y.saturating_add(SUB_BLOCK_UNITS), z))
    }

    /// The player `player`, of `realm`, as one whose blow a creature takes.
    pub(super) fn attacker(&self, player: u32, realm: RealmId) -> Result<Attacker, &'static str> {
        let entity = self.living(player)?;
        self.stands_in(entity, realm)?;
        let found = self.players.get(entity).map_err(|_| GONE)?;
        let (_, (session, _), at, body, .., mode) = found;
        Ok(Attacker {
            player: session.player,
            feet: at.0,
            eyes: self.bodies.of(body).eyes,
            sensed: self.modes.rules(mode).sensed,
            with: None,
            more: 0,
        })
    }

    pub(in crate::scripts) fn entity(&self, player: u32) -> Option<Entity> {
        self.sessions.entity_of(PlayerId::new(player)?)
    }

    /// Whether `player` is in the world and dead.
    pub(super) fn is_dead(&self, player: u32) -> bool {
        (self.entity(player)).is_some_and(|player| {
            let found = self.players.get(player);
            found.is_ok_and(|(.., dead, _, _)| dead)
        })
    }

    /// What `seen` reads of its player's gauges and statuses, copied again after a change.
    pub(super) fn read_again(&self, seen: &mut Seen, at_tick: (u64, game_sim::Tick)) {
        let Ok((.., gauges, statuses, _, _, _, _)) = self.players.get(seen.entity) else {
            return;
        };
        let rules = self.gauge_rules.as_deref().map(|rules| &rules.0);
        seen.vitals = Vitals::of(gauges, statuses, rules, at_tick);
    }

    /// The entity of a player in the world and alive.
    pub(in crate::scripts) fn living(&self, player: u32) -> Result<Entity, &'static str> {
        let entity = self.entity(player).ok_or(GONE)?;
        if self.is_dead(player) {
            return Err("the player is dead");
        }
        Ok(entity)
    }

    /// Does `ask` with the screen named `name` and the session of the player `player`.
    pub(super) fn with_screen(
        &mut self,
        player: u32,
        name: &str,
        ask: impl FnOnce(u16, OnScreen<'_>, &mut ScreenSession) -> Result<(), String>,
    ) -> Result<(), String> {
        let number = self.screens.defs.number_of(name);
        let Some((number, shown)) =
            number.and_then(|number| Some((number, self.screens.on(number, &self.lists)?)))
        else {
            return Err(format!("no screen {name:?}"));
        };
        let entity = self.entity(player).ok_or(GONE)?;
        let Ok((.., Some(mut session), _, _, _)) = self.players.get_mut(entity) else {
            return Err("the player has no screens".to_owned());
        };
        ask(number, shown, &mut session)
    }

    /// As [`Self::with_screen`], if the player has that screen open.
    pub(super) fn with_open(
        &mut self,
        player: u32,
        name: &str,
        ask: impl FnOnce(OnScreen<'_>, &mut ScreenSession) -> Result<(), String>,
    ) -> Result<(), String> {
        self.with_screen(player, name, |number, shown, session| {
            if session.current() != Some(number) {
                return Err("the player does not have that screen open".to_owned());
            }
            ask(shown, session)
        })
    }

    /// Shows a source of the pack `pack` in a list of the screen that a player has open.
    pub(super) fn show_list(
        &mut self,
        show: &ScreensShowListCommand,
        pack: &str,
    ) -> Result<(), String> {
        let player = PlayerId::new(show.player).ok_or(GONE)?;
        self.with_open(show.player, &show.screen, |shown, session| {
            let list = shown.definition.list(&show.list);
            let (place, _) = list.ok_or("the screen has no such list")?;
            let source = (pack, show.source.as_str());
            let done = session.show_list(shown.lists, player, source, place);
            done.map_err(|why| why.to_string())
        })
    }

    /// The screen that `seen` has open, copied again after a change.
    pub(super) fn read_screen(&self, seen: &mut Seen) {
        if let Ok((.., screen, _, _, _)) = self.players.get(seen.entity) {
            seen.screen = Shown::of(&self.screens.defs, screen);
        }
    }

    /// Puts `player`, in the land `world`, in the mode named `name`: its number, and whether a screen is still open: a change closes
    /// it. Nothing of it is told to the scripts.
    pub(super) fn set_mode(
        &mut self,
        switch: &mut ModeSwitch<'_, '_>,
        (player, name): (u32, &str),
        items: &mut ItemSystem<'_, '_>,
        world: Option<&VoxelWorld>,
    ) -> Result<(u8, bool), String> {
        let unknown = || format!("no mode {name:?}");
        let to = (switch.modes())
            .and_then(|modes| modes.number(name))
            .ok_or_else(unknown)?;
        let entity = self.entity(player).ok_or(GONE)?;
        let screen = match self.players.get_mut(entity) {
            Ok((.., screen, _, _, _)) => screen,
            Err(_) => None,
        };
        match switch.change(entity, to, screen, items, world) {
            Ok(_) => {
                let shows = (self.players.get(entity).ok())
                    .and_then(|(.., screen, _, _, _)| screen?.current())
                    .is_some();
                Ok((to, shows))
            }
            Err(NotChanged::NoMode) => Err(unknown()),
            Err(NotChanged::NoPlayer) => Err(GONE.to_owned()),
            Err(NotChanged::NotSaving) => Err("the world does not save now".to_owned()),
            Err(NotChanged::TooManySets) => {
                Err("the player has as many inventories aside as one may".to_owned())
            }
            Err(NotChanged::OfRealm) => {
                Err("the realm the player is in says which mode they are in".to_owned())
            }
        }
    }

    /// Sets the value `name` of the screen `screen`, which the player has open: `make` gives
    /// it from the value's kind, `None` for one of another kind or past its bounds.
    pub(super) fn set_value(
        &mut self,
        player: u32,
        screen: &str,
        name: &str,
        make: impl FnOnce(ValueKind) -> Option<ScreenValue>,
    ) -> Result<(), String> {
        self.with_open(player, screen, |shown, session| {
            let Some((at, kind)) = shown.definition.value(name) else {
                return Err(format!("the screen has no value {name:?}"));
            };
            let now = make(kind).ok_or("the value is not of its kind or past its bounds")?;
            if session.tell(at, now) {
                Ok(())
            } else {
                Err("too many values in this tick".to_owned())
            }
        })
    }
}
