//! What a player waits for before they use some items again (ADR 0023): an item's `cooldown` starts when a use of
//! it is answered (`item_use`) or when one is consumed (`consuming`), and holds back every item of its group. It
//! is the player's, not the stack's: thrown away and picked up again, or put in another slot, an item waits as
//! long. It counts in ticks spent in the world, goes on after death, and is saved with the player.
//!
//! The client is told where it starts and ends, and holds itself back; the server refuses whoever does not.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::items::Cooldown;
use game_net::UiChannel;
use game_persistence::{CooldownSave, MAX_SAVED_COOLDOWNS, StoredCooldown};
use game_protocol::UiToClient;
use game_sim::{Items, Tick, status_ticks};
use game_voxel::ItemTypeId;
use lightyear::prelude::{ControlledBy, MessageSender};

use super::sessions::SessionPlayer;
use crate::streaming::ChunkStream;
use crate::world::ChunkSaves;

/// On a player: the cooldowns under way, by the name of their group.
#[derive(Component, Default, Debug)]
pub(crate) struct Cooldowns {
    /// Some may be over: they go when another starts, or at a save. At most [`MAX_SAVED_COOLDOWNS`].
    under_way: BTreeMap<String, Wait>,
    /// Those the client is to be told of, by an item of their group.
    untold: Vec<ItemTypeId>,
    /// Its client was told of none yet.
    entering: bool,
    /// The database may hold some of it.
    stored: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Wait {
    since: Tick,
    until: Tick,
}

impl Wait {
    /// The ticks left at `now`, 0 once it is over. The numbers of ticks go round.
    fn left(self, now: Tick) -> u32 {
        let left = self.until.0.wrapping_sub(now.0);
        if left > u32::MAX / 2 { 0 } else { left }
    }
}

impl Cooldowns {
    /// Those of a player that enters at `now` with the rows `stored`: no time went by for it meanwhile. One of
    /// a group no item has any more is kept as the others are.
    pub(crate) fn entering(stored: Vec<StoredCooldown>, now: Tick) -> Self {
        let waits = !stored.is_empty();
        let under_way = (stored.into_iter())
            .map(|StoredCooldown { name, left, lasts }| {
                let spent = lasts.saturating_sub(left);
                let wait = Wait {
                    since: Tick(now.0.wrapping_sub(spent)),
                    until: Tick(now.0.wrapping_add(left)),
                };
                (name, wait)
            })
            .collect();
        Self {
            under_way,
            untold: Vec::new(),
            entering: waits,
            stored: waits,
        }
    }

    /// The ticks left at `now` before anything of `group` is used again.
    pub(crate) fn left(&self, group: &str, now: Tick) -> u32 {
        (self.under_way.get(group)).map_or(0, |wait| wait.left(now))
    }

    /// `item`, whose cooldown is `cooldown`, was used at `now`. What was left of the group's is added: a use
    /// let through a little early gains nothing.
    pub(crate) fn start(&mut self, item: ItemTypeId, cooldown: &Cooldown, now: Tick) {
        self.start_after(item, cooldown, now, 0);
    }

    /// As [`Self::start`], for a use that took time and began `early` ticks before the last wait was over: they
    /// are added, though that wait is over by now.
    pub(crate) fn start_after(
        &mut self,
        item: ItemTypeId,
        cooldown: &Cooldown,
        now: Tick,
        early: u32,
    ) {
        let left = self.left(&cooldown.group, now).max(early);
        let lasts = left.saturating_add(status_ticks(cooldown.lasts_ms));
        self.under_way.retain(|_, wait| wait.left(now) > 0);
        if !self.under_way.contains_key(&cooldown.group)
            && self.under_way.len() >= MAX_SAVED_COOLDOWNS
        {
            // The one that is over first makes room.
            let soonest = (self.under_way.iter())
                .min_by_key(|(_, wait)| wait.left(now))
                .map(|(group, _)| group.clone());
            if let Some(soonest) = soonest {
                self.under_way.remove(&soonest);
            }
        }
        let wait = Wait {
            since: now,
            until: Tick(now.0.wrapping_add(lasts)),
        };
        self.under_way.insert(cooldown.group.clone(), wait);
        if !self.untold.contains(&item) {
            self.untold.push(item);
        }
    }

    /// Records what is left at `now` in the tick's batch, when something is or the database may hold some.
    pub(crate) fn save(
        this: &mut Mut<'_, Self>,
        saves: &mut ChunkSaves,
        SessionPlayer { player, session }: SessionPlayer,
        now: Tick,
    ) {
        // Read first: a mutable access marks it changed, and most players wait for nothing.
        if this.under_way.is_empty() && !this.stored {
            return;
        }
        this.under_way.retain(|_, wait| wait.left(now) > 0);
        let cooldowns: Vec<_> = (this.under_way.iter())
            .map(|(group, wait)| StoredCooldown {
                name: group.clone(),
                left: wait.left(now),
                lasts: wait.until.0.wrapping_sub(wait.since.0),
            })
            .collect();
        let holds = !cooldowns.is_empty();
        let recorded = saves.record_cooldowns(CooldownSave {
            player,
            session,
            cooldowns,
        });
        // Refused only while halted: what the database holds stays.
        if recorded {
            this.stored = holds;
        }
    }

    /// What its client is to be told, by the first item of each group: nothing the second time.
    fn news(&mut self, items: &Items) -> Vec<UiToClient> {
        let mut told = std::mem::take(&mut self.untold);
        if std::mem::take(&mut self.entering) {
            let mut groups: Vec<&str> = self.under_way.keys().map(String::as_str).collect();
            for (id, item) in items.iter() {
                let group = item.cooldown.as_ref().map(|cooldown| &cooldown.group);
                if let Some(at) = groups
                    .iter()
                    .position(|&of| group.is_some_and(|it| it == of))
                {
                    groups.swap_remove(at);
                    told.push(id);
                }
            }
        }
        (told.into_iter())
            .filter_map(|item| {
                let cooldown = items.get(item)?.cooldown.as_ref()?;
                let wait = self.under_way.get(&cooldown.group)?;
                Some(UiToClient::Cooldown {
                    item,
                    since: wait.since.0,
                    until: wait.until.0,
                })
            })
            .collect()
    }
}

/// Tells each player's link the cooldowns that started, and as it enters, those it had left with. Nothing to a
/// link cut off ([`ChunkStream::cut_off`]).
pub(crate) fn tell_cooldowns(
    items: Option<Res<'_, Items>>,
    mut players: Query<'_, '_, (&mut Cooldowns, &ControlledBy), Changed<Cooldowns>>,
    mut links: Query<'_, '_, (&mut MessageSender<UiToClient>, Option<&ChunkStream>)>,
) {
    let Some(items) = items else {
        return;
    };
    for (mut cooldowns, controlled) in &mut players {
        // Read first: a mutable access marks it changed.
        if cooldowns.untold.is_empty() && !cooldowns.entering {
            continue;
        }
        let Ok((mut sender, stream)) = links.get_mut(controlled.owner) else {
            continue;
        };
        if stream.is_some_and(ChunkStream::cut_off) {
            continue;
        }
        for message in cooldowns.news(&items) {
            sender.send::<UiChannel>(message);
        }
    }
}

#[cfg(test)]
mod tests;
