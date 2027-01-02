//! Where a player saved before comes (ADR 0109): in the realm it left, which opens for it; in the last place of its way back
//! whose realm opens, when that one does not; at the spawn point of the main realm when none does. It is no login to refuse:
//! a realm is gone when its pack is.

use bevy::prelude::*;
use game_persistence::{PlayerSave, PlayerSnapshot, RealmId, StoredPlayer, WayPlace};
use game_sim::Tick;
use game_voxel::SubBlockPos;

use super::JoinContext;
use crate::realm::Wanted;
use crate::session::{Place, SessionPlayer, Way, any_in_world};

/// A player that was found, while the realm it comes in opens.
#[derive(Debug)]
pub(super) struct Found {
    pub stored: StoredPlayer,
    /// Where it would come; `None` once nothing is left of where it was.
    at: Option<Place>,
    /// What is left of its way back then.
    way: Way,
    /// It does not come where it was saved.
    moved: bool,
}

/// Where a player comes, its realm being open.
#[derive(Debug)]
pub(super) struct Comes {
    pub realm: RealmId,
    pub feet: SubBlockPos,
    /// At the spawn point of its realm.
    pub at_spawn: bool,
    pub way: Way,
    moved: bool,
}

impl Found {
    pub(super) fn new(mut stored: StoredPlayer) -> Self {
        let PlayerSnapshot {
            realm, pos, yaw, ..
        } = stored.snapshot;
        let at = Place::stored(WayPlace { realm, pos, yaw }, &stored.realms);
        let way = Way::stored(std::mem::take(&mut stored.way), &stored.realms);
        let mut found = Self {
            stored,
            at,
            way,
            moved: false,
        };
        if found.at.is_none() {
            found.goes_back("the realm is no more");
        }
        found
    }

    /// It cannot come where it would: one place back on its way.
    fn goes_back(&mut self, why: &str) {
        let realm = self.at.take().map(|place| place.at.realm.get());
        self.at = self.way.take_last();
        self.moved = true;
        warn!(
            player_id = self.stored.player.get(),
            realm,
            to = ?self.at.as_ref().map(|place| place.at.realm.get()),
            "a returning player cannot come where it was, {why}: one place back"
        );
    }
}

impl JoinContext<'_, '_> {
    /// Where the player `found` by a join begun at `started` comes; `None` while a realm opens for it.
    pub(super) fn comes(&mut self, found: &mut Found, started: Tick) -> Option<Comes> {
        // Half of what a login may take: a realm that never opens is no reason to keep anybody out.
        let late = self.tick.0.wrapping_sub(started.0) >= self.limits.load_timeout_ticks / 2;
        while let Some(place) = &found.at {
            let at = place.at;
            if self.spawns.get(at.realm).is_none() {
                let wanted = (self.wanted.as_mut().zip(place.name.as_ref()))
                    .map_or(Wanted::Never, |(wanted, name)| wanted.ask(name));
                match wanted {
                    Wanted::Opens if !late => return None,
                    // Of that name and another number: the one it was in is no more.
                    Wanted::Opens | Wanted::Open(_) | Wanted::Never => {
                        found.goes_back("the realm does not open");
                        continue;
                    }
                }
            }
            if any_in_world(self.bodies.motion(None), at.pos) {
                return Some(Comes {
                    realm: at.realm,
                    feet: at.pos,
                    at_spawn: false,
                    way: std::mem::take(&mut found.way),
                    moved: found.moved,
                });
            }
            found.goes_back("outside the world");
        }
        Some(Comes {
            realm: RealmId::MAIN,
            feet: self.main_spawn(),
            at_spawn: true,
            way: Way::default(),
            moved: true,
        })
    }

    /// Writes down where the player `whose` is from now on, when it is not where it was `saved`, in the batch of its join.
    pub(super) fn save_where_it_comes(
        &mut self,
        comes: &Comes,
        whose: SessionPlayer,
        saved: PlayerSnapshot,
    ) -> PlayerSnapshot {
        if !comes.moved {
            return saved;
        }
        let snapshot = PlayerSnapshot {
            realm: comes.realm,
            pos: comes.feet,
            ..saved
        };
        let SessionPlayer { player, session } = whose;
        let recorded = self.saves.record_player_save(PlayerSave {
            player,
            session,
            snapshot,
        });
        comes.way.save(&mut self.saves, whose);
        // Refused only while halted: nothing more is saved then.
        if recorded { snapshot } else { saved }
    }
}
