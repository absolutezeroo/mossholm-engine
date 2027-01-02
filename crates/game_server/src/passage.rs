//! A player goes from one realm to another (ADR 0109), whoever asks: [`Going`] on the player is the one way to ask for it.
//!
//! - **Asked**: the realm is asked for at each tick until it is open. The player plays on meanwhile, and stays where it is if
//!   the realm does not open, which it is told, or if it dies.
//! - **Passed**, in one tick and in its transaction, or not at all: what it was at ends, what lay in a grid is given back in the
//!   realm it leaves, what that one lent it goes and what the other lends comes (`joining::Lent`), and it is put, and saved,
//!   where one comes in the other.
//! - **Shown**: its link has a new stream of chunks, and its client is told of the new land before anything of it
//!   (`realm::LandShown`). It is placed there as one who joins is (`session::Placing`): nothing harms it nor does it act
//!   before its land is loaded.
//!
//! It goes back the way it came (`session::Way`), to the last place whose realm opens, and so do the dead where the file of the
//! realm says it ([`comes_back`]).
//!
//! Nothing holds the realm for it in between: it is open while it is asked for, then because somebody is in it.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::realms::{ComesBack, MAIN_REALM};
use game_net::WorldChannel;
use game_persistence::{PlayerSnapshot, RealmId, WayPlace};
use game_protocol::{ContentName, EnterRealm, WorldToClient};
use game_sim::{DayAnchor, MoveState, PlayerInput, SimPos, Tick};
use game_voxel::SubBlockPos;
use lightyear::prelude::{ControlledBy, MessageSender};

use crate::gauges::Dead;
use crate::inventory::ItemSystem;
use crate::joining::{LastSaved, Lent, advance_joins, save_if_changed};
use crate::mode_switch::{ModeSwitch, NotChanged};
use crate::realm::{InRealm, LandLeft, LandShown, RealmBlocks, RealmFile, Realms};
use crate::realms::{ComesBackTo, RealmLimits, RealmName, RealmRefused, RealmState, WorldRealms};
use crate::schedule::{ServerSet, running};
use crate::screens::ScreenSession;
use crate::session::{JoinLimits, Place, Placing, SessionPlayer, Way, place_players, put_at};
use crate::skies::{RealmSky, WorldDay};
use crate::streaming::ChunkStream;
use crate::world::{SpawnPoint, ticks_since};

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(comes_back).add_systems(
        Update,
        // Those who join are spawned, and none is placed yet: who passes is placed in the same tick if its land is there.
        (show_joined, pass_players)
            .chain()
            .in_set(ServerSet::Join)
            .after(advance_joins)
            .before(place_players)
            .run_if(running),
    );
}

/// The word for where one was before. A realm of that name is named with its pack's.
pub(crate) const BACK: &str = "back";

/// Where a player goes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Destination {
    /// Where one comes in the main realm.
    Main,
    Realm(RealmName),
    /// Where it was before the realm it is in, and where one comes in the main realm if nothing is left of its way.
    Back,
    /// That place of a realm that was open when it was asked, and its name but for the main one.
    Place {
        realm: RealmId,
        name: Option<RealmName>,
        feet: SubBlockPos,
    },
}

impl Destination {
    /// As who asked for it named it.
    fn named(&self) -> &str {
        match self {
            Self::Main => MAIN_REALM,
            Self::Back => BACK,
            Self::Realm(realm) => &realm.name,
            Self::Place { name, .. } => name.as_ref().map_or(MAIN_REALM, |realm| &realm.name),
        }
    }

    /// Whether `other` leads to the same realm, be it to another place of it.
    fn leads_as(&self, other: &Self) -> bool {
        let realm = |to: &Self| match to {
            Self::Main => Some(None),
            Self::Realm(name) => Some(Some(name.clone())),
            Self::Place { name, .. } => Some(name.clone()),
            Self::Back => None,
        };
        realm(self) == realm(other)
    }
}

/// `player` is in another realm than before, since this tick.
#[derive(Event, Clone, Copy, Debug)]
pub(crate) struct RealmChanged {
    pub player: Entity,
    pub from: RealmId,
    pub to: RealmId,
}

/// `player` does not go where it was going.
#[derive(Event, Clone, Debug)]
pub(crate) struct RealmRefusedTo {
    pub player: Entity,
    /// As who asked for it named it: a realm's name, [`MAIN_REALM`] or [`BACK`].
    pub to: String,
    pub why: Stays,
}

/// On a player: it goes to another realm as soon as that is open. Put there by [`goes`] alone.
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub(crate) struct Going {
    pub to: Destination,
    /// When it was asked first.
    pub since: Tick,
}

/// Has `player`, which was `going` somewhere or not, go to `to` from the tick `now` on. To the realm it was going to, it waits
/// no longer than if it had been asked once; to another, it no more goes to the first, which is told.
pub(crate) fn goes(
    commands: &mut Commands<'_, '_>,
    (player, going): (Entity, Option<&Going>),
    to: Destination,
    now: Tick,
) {
    let mut since = now;
    if let Some(before) = going {
        if before.to.leads_as(&to) {
            since = before.since;
        } else {
            commands.trigger(RealmRefusedTo {
                player,
                to: before.to.named().to_owned(),
                why: Stays::Replaced,
            });
        }
    }
    // One that leaves is no more when this is done.
    if let Ok(mut player) = commands.get_entity(player) {
        player.try_insert(Going { to, since });
    }
}

/// What a passage reads of a player, and the save it writes.
type Passing = (
    &'static SessionPlayer,
    &'static InRealm,
    (&'static SimPos, &'static PlayerInput, &'static MoveState),
    &'static mut LastSaved,
    &'static mut Way,
    Option<&'static ControlledBy>,
);

/// Where one comes in a realm, what it lends, and what the client of a player is told of its land.
type Land = (
    Option<&'static SpawnPoint>,
    Option<&'static RealmBlocks>,
    Option<&'static RealmFile>,
    Option<&'static RealmSky>,
    Option<&'static WorldDay>,
    Option<&'static Lent>,
);

/// A link that is shown a land.
type Showing = (
    &'static ChunkStream,
    &'static LandShown,
    &'static mut MessageSender<WorldToClient>,
);

/// Puts players in other realms, which are open.
#[derive(SystemParam)]
struct Passage<'w, 's> {
    players: Query<'w, 's, Passing>,
    links: Query<'w, 's, Showing>,
    lands: Realms<'w, 's, Land>,
    switch: ModeSwitch<'w, 's>,
    screens: Query<'w, 's, &'static mut ScreenSession>,
    items: ItemSystem<'w, 's>,
    commands: Commands<'w, 's>,
}

/// Why a player is not in the other realm.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stays {
    /// It is in it already.
    There,
    /// It died: it comes back where the dead do.
    Dead,
    /// That realm does not open, or nothing says where one comes in there.
    Closed,
    /// It takes too long to open.
    Slow,
    /// The world is not saved: while its database is behind it may pass at a later tick.
    Unsaved,
    /// The realm has a set of slots of its own, and the player has as many aside as one may.
    Slots,
    /// It goes to another one instead.
    Replaced,
}

impl Stays {
    /// The word scripts are told, which never changes.
    pub(crate) const fn word(self) -> &'static str {
        match self {
            Self::There => "there",
            Self::Dead => "dead",
            Self::Closed => "closed",
            Self::Slow => "slow",
            Self::Unsaved => "unsaved",
            Self::Slots => "slots",
            Self::Replaced => "replaced",
        }
    }
}

impl Passage<'_, '_> {
    /// `player` is in the realm `to` from the tick `now` on, at the place `at` or where one comes in, `left` being the
    /// name of the realm it leaves, and the way back it has until then; or nothing changes, but for a grid given back.
    fn pass(
        &mut self,
        player: Entity,
        (to, at): (RealmId, Option<SubBlockPos>),
        (left, left_of_way): (Option<RealmName>, Way),
        now: Tick,
    ) -> Result<(), Stays> {
        let (
            Ok((&whose, &InRealm(from), (stood, input, state), .., owner)),
            Some((arrival, .., lent)),
        ) = (self.players.get(player), self.lands.get(to))
        else {
            return Err(Stays::Closed);
        };
        let feet = at.or(arrival.map(|arrival| arrival.0));
        let feet = feet.ok_or(Stays::Closed)?;
        let mark = if at.is_some() {
            Placing::at_place(now)
        } else {
            Placing::at_spawn(now)
        };
        let left = Place {
            at: WayPlace {
                realm: from,
                pos: stood.0,
                yaw: input.0.yaw,
            },
            name: left,
        };
        let link = owner.map(|owner| owner.owner);
        let there = PlayerSnapshot {
            realm: to,
            pos: feet,
            yaw: input.0.yaw,
            flying: state.flying(),
            noclip: false,
        };
        if !self.items.saves().accepts_edits() {
            return Err(Stays::Unsaved);
        }
        let lent = lent.cloned().unwrap_or_default();
        // Still in the realm it leaves, and in the mode it has there until the next commands: what has no room lies there.
        let world = (self.lands.get(from)).and_then(|(_, blocks, ..)| blocks);
        let world = world.map(|blocks| &blocks.0);
        let changed = (self.switch.lend(player, lent, None, &mut self.items, world)).map_err(
            |why| match why {
                NotChanged::NotSaving => Stays::Unsaved,
                NotChanged::TooManySets => Stays::Slots,
                NotChanged::NoPlayer | NotChanged::NoMode | NotChanged::OfRealm => Stays::Closed,
            },
        )?;
        let screen = self.screens.get_mut(player).ok();
        (self.switch).leaves_off(player, screen, &mut self.items, world);
        if let Ok((.., mut last, mut way, _)) = self.players.get_mut(player) {
            save_if_changed(self.items.saves(), whose, &mut last, there);
            *way = left_of_way;
            way.goes(left, to);
            way.save(self.items.saves(), whose);
        }
        (self.commands.entity(player))
            .insert((put_at(feet, mark), InRealm(to)))
            .remove::<Going>();
        if let Some(link) = link {
            self.show(link, from, (to, feet));
        }
        self.commands.trigger(RealmChanged { player, from, to });
        if let Some(changed) = changed {
            self.commands.trigger(changed);
        }
        info!(
            player_id = whose.player.get(),
            from = from.get(),
            to = to.get(),
            "a player passes to another realm"
        );
        Ok(())
    }

    /// Tells `player` that it goes nowhere. Why is for who runs the server: it may be an error of the world's database.
    fn tell_stays(&mut self, player: Entity) {
        let owner = (self.players.get(player).ok()).and_then(|(.., owner)| owner);
        let link = owner.and_then(|owner| self.links.get_mut(owner.owner).ok());
        if let Some((stream, _, mut sender)) = link
            && !stream.cut_off()
        {
            sender.send::<WorldChannel>(WorldToClient::StaysInRealm);
        }
    }

    /// The client of `link` is shown the land of `to` around `feet`, of which it is told first.
    fn show(&mut self, link: Entity, from: RealmId, (to, feet): (RealmId, SubBlockPos)) {
        let Ok((stream, &land, mut sender)) = self.links.get_mut(link) else {
            return;
        };
        let Some((_, blocks, file, sky, day, _)) = self.lands.get(to) else {
            return;
        };
        let (land, stream) = (land.next(), stream.of_next_land());
        if !stream.cut_off() {
            let file = file.and_then(|file| file.0.as_deref());
            sender.send::<WorldChannel>(WorldToClient::EnterRealm(EnterRealm {
                epoch: land.epoch(),
                realm: file.and_then(ContentName::new),
                sky: sky.and_then(|sky| sky.0),
                own_day: day.is_some_and(|day| day.anchor().parts == DayAnchor::still(0).parts),
                edge: blocks.and_then(|blocks| blocks.0.edge().chunks()),
                arrival: feet.block().chunk(),
            }));
        }
        // Together: what the stream held is given back to the realm it leaves.
        self.commands
            .entity(link)
            .insert((stream, InRealm(to), land));
        self.commands.trigger(LandLeft { link, from });
    }
}

/// Who joins in a realm beside the main one is shown it as who passes there is: its client takes the land it is sent for that of
/// the world until it is told otherwise.
fn show_joined(
    joined: Query<'_, '_, (&InRealm, &SimPos, &ControlledBy), Added<SessionPlayer>>,
    mut passage: Passage<'_, '_>,
) {
    for (&InRealm(realm), feet, owner) in joined.iter().filter(|(of, ..)| !of.0.is_main()) {
        passage.show(owner.owner, realm, (realm, feet.0));
    }
}

/// Who died in a realm is alive again in it, where one comes: from there it goes where the file of the realm says.
fn comes_back(
    alive: On<'_, '_, Remove<Dead>>,
    players: Query<'_, '_, (&InRealm, Option<&Going>)>,
    realms: Realms<'_, '_, Option<&'static ComesBackTo>>,
    tick: Res<'_, Tick>,
    mut commands: Commands<'_, '_>,
) {
    let player = alive.entity;
    let Ok((&InRealm(realm), going)) = players.get(player) else {
        return;
    };
    if realm.is_main() {
        return;
    }
    let to = match realms.get(realm).flatten().copied().unwrap_or_default().0 {
        ComesBack::Main => Destination::Main,
        ComesBack::WayBack => Destination::Back,
        ComesBack::Arrival => return,
    };
    goes(&mut commands, (player, going), to, *tick);
}

/// Where a player goes at this tick.
enum Goes {
    /// To that place of that realm, which is open, or where one comes in it.
    To(RealmId, Option<SubBlockPos>),
    /// Once it is open.
    Waits,
    /// Nowhere, and why, with what the log says of it.
    Not(Stays, String),
}

/// The realms that open for players who go there.
struct Ways<'a> {
    realms: Option<&'a mut WorldRealms>,
    limits: &'a RealmLimits,
    now: Tick,
}

impl Ways<'_> {
    fn ask(&mut self, name: &RealmName) -> Result<RealmState, RealmRefused> {
        let unknown = || RealmRefused::Unknown(name.name.clone());
        let realms = self.realms.as_mut().ok_or_else(unknown)?;
        realms.ask(name, self.limits, self.now)
    }

    /// The next step to `to`, `way` being the way back of who goes there; `late` once it has waited enough.
    fn step(&mut self, to: &Destination, way: &mut Way, late: bool) -> Goes {
        match to {
            Destination::Main => Goes::To(RealmId::MAIN, None),
            Destination::Realm(name) => match self.ask(name) {
                Ok(RealmState::Open(realm)) => Goes::To(realm, None),
                Ok(RealmState::Opening) if late => {
                    Goes::Not(Stays::Slow, "it takes too long to open".to_owned())
                }
                Ok(RealmState::Opening) => Goes::Waits,
                Err(why) => Goes::Not(Stays::Closed, why.to_string()),
            },
            Destination::Place { realm, name, feet } => {
                let Some(name) = name else {
                    return if realm.is_main() {
                        Goes::To(*realm, Some(*feet))
                    } else {
                        Goes::Not(Stays::Closed, "that realm has no name".to_owned())
                    };
                };
                match self.ask(name) {
                    Ok(RealmState::Open(open)) if open == *realm => Goes::To(open, Some(*feet)),
                    Ok(RealmState::Opening) if !late => Goes::Waits,
                    Ok(RealmState::Opening) => {
                        Goes::Not(Stays::Slow, "it takes too long to open".to_owned())
                    }
                    Ok(RealmState::Open(_)) => {
                        Goes::Not(Stays::Closed, "it is another realm by now".to_owned())
                    }
                    Err(why) => Goes::Not(Stays::Closed, why.to_string()),
                }
            }
            Destination::Back => {
                while let Some(Place { at, name }) = way.last() {
                    let Some(name) = name else {
                        return Goes::To(at.realm, Some(at.pos));
                    };
                    match self.ask(name) {
                        Ok(RealmState::Open(realm)) if realm == at.realm => {
                            return Goes::To(realm, Some(at.pos));
                        }
                        Ok(RealmState::Opening) if !late => return Goes::Waits,
                        Err(why) if why.passes() && !late => return Goes::Waits,
                        // It is there still, and takes them once its guards run again.
                        Err(why @ RealmRefused::Unguarded(_)) => {
                            return Goes::Not(Stays::Closed, why.to_string());
                        }
                        // That realm is no more, or does not open: one place further back.
                        Ok(_) | Err(_) => drop(way.take_last()),
                    }
                }
                Goes::To(RealmId::MAIN, None)
            }
        }
    }
}

/// Moves each player that goes to another realm one step on, by number: what they lay down takes the ids of its tick.
fn pass_players(
    mut realms: Option<ResMut<'_, WorldRealms>>,
    (limits, joins): (Option<Res<'_, RealmLimits>>, Res<'_, JoinLimits>),
    tick: Res<'_, Tick>,
    goers: Query<'_, '_, (Entity, &SessionPlayer, &Going, &InRealm, Has<Dead>)>,
    mut passage: Passage<'_, '_>,
) {
    if goers.is_empty() {
        return;
    }
    let mut all: Vec<_> = goers.iter().collect();
    all.sort_unstable_by_key(|(_, whose, ..)| whose.player);
    let limits = limits.as_deref().copied().unwrap_or_default();
    for (player, whose, going, &InRealm(from), dead) in all {
        let late = ticks_since(*tick, going.since) >= joins.load_timeout_ticks;
        let mut ways = Ways {
            realms: realms.as_deref_mut(),
            limits: &limits,
            now: *tick,
        };
        // Its own stays whole until it goes.
        let kept = (passage.players.get(player)).map(|(.., way, _)| way.clone());
        let mut way = kept.as_ref().cloned().unwrap_or_default();
        let goes = match kept {
            // It comes back where the dead do.
            _ if dead => Goes::Not(Stays::Dead, "it died".to_owned()),
            Ok(_) => ways.step(&going.to, &mut way, late),
            Err(_) => Goes::Not(Stays::Closed, "it cannot be moved".to_owned()),
        };
        let (why, said) = match goes {
            Goes::Waits => continue,
            Goes::To(to, _) if to == from => (Stays::There, "it is there already".to_owned()),
            Goes::To(to, at) => {
                let left = realms.as_ref().and_then(|realms| realms.name_of(from));
                match passage.pass(player, (to, at), (left.cloned(), way), *tick) {
                    Ok(()) => continue,
                    Err(Stays::Unsaved) if !late => continue,
                    Err(why) => {
                        let said = match why {
                            Stays::Unsaved => "the world cannot be saved now",
                            Stays::Slots => "it has as many sets of slots aside as one may",
                            _ => "nothing says where one comes in",
                        };
                        (why, said.to_owned())
                    }
                }
            }
            Goes::Not(why, said) => (why, said),
        };
        let player_id = whose.player.get();
        info!(player_id, going = ?going.to, why = said, "a player stays in its realm");
        passage.commands.entity(player).remove::<Going>();
        let to = going.to.named().to_owned();
        (passage.commands).trigger(RealmRefusedTo { player, to, why });
        // The dead have a screen of their own.
        if !dead {
            passage.tell_stays(player);
        }
    }
}

#[cfg(test)]
mod tests;
