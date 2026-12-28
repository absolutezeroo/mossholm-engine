//! What the player waits for before they use some items again, as the server told it
//! (`UiToClient::Cooldown`). A use this client sends counts at once, before the answer comes: nothing more of the
//! group is sent meanwhile, and the slots show it. One the server never answers is forgotten after a while.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_content::items::Cooldown;
use game_sim::{Items, TICK_HZ, Tick, status_ticks};
use game_voxel::ItemTypeId;
use lightyear::prelude::LocalTimelineShift;

/// How long a use sent counts without a word of the server.
const UNANSWERED: u32 = 2 * TICK_HZ;

/// The cooldowns by the name of their group, in ticks of the server, which this client's own follow.
#[derive(Resource, Default, Debug)]
pub(crate) struct Cooldowns(HashMap<String, Known>);

#[derive(Clone, Copy, Default, Debug)]
struct Known {
    told: Option<Wait>,
    /// Of a use sent and not answered yet.
    sent: Option<Wait>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Wait {
    since: u32,
    until: u32,
}

/// The ticks from `from` to `to`, 0 when `to` comes first. Their numbers go round.
fn ticks(from: u32, to: u32) -> u32 {
    let ticks = to.wrapping_sub(from);
    if ticks > u32::MAX / 2 { 0 } else { ticks }
}

impl Cooldowns {
    /// The server told where the cooldown of `item`'s group starts and ends.
    pub(crate) fn tell(&mut self, items: &Items, item: ItemTypeId, (since, until): (u32, u32)) {
        let Some(cooldown) = items.get(item).and_then(|item| item.cooldown.as_ref()) else {
            return;
        };
        let known = self.0.entry(cooldown.group.clone()).or_default();
        known.told = Some(Wait { since, until });
        // The answer to an earlier use says nothing of the last one sent.
        known.sent = known.sent.filter(|sent| ticks(since, sent.since) > 0);
    }

    /// A use of an item whose cooldown is `cooldown` was sent at `now`.
    pub(crate) fn sent(&mut self, cooldown: &Cooldown, now: Tick) {
        let known = self.0.entry(cooldown.group.clone()).or_default();
        known.sent = Some(Wait {
            since: now.0,
            until: now.0.wrapping_add(status_ticks(cooldown.lasts_ms)),
        });
    }

    /// The client's clock jumped by `delta`: what it counted itself moves with it, never what the server told.
    fn shift(&mut self, delta: i32) {
        for sent in self.0.values_mut().filter_map(|known| known.sent.as_mut()) {
            sent.since = sent.since.wrapping_add_signed(delta);
            sent.until = sent.until.wrapping_add_signed(delta);
        }
    }

    fn wait(&self, group: &str, now: Tick) -> Option<Wait> {
        let known = self.0.get(group)?;
        let sent = known
            .sent
            .filter(|sent| ticks(sent.since, now.0) < UNANSWERED);
        (sent.or(known.told)).filter(|wait| ticks(now.0, wait.until) > 0)
    }

    /// Whether nothing of `cooldown`'s group may be used at `now`.
    pub(crate) fn waits(&self, cooldown: Option<&Cooldown>, now: Tick) -> bool {
        cooldown.is_some_and(|cooldown| self.wait(&cooldown.group, now).is_some())
    }

    /// The part that is left of the wait of `group` at `now`, from 0 to 1.
    pub(crate) fn left(&self, group: &str, now: Tick) -> f32 {
        self.wait(group, now).map_or(0.0, |wait| {
            let whole = ticks(wait.since, wait.until).max(1);
            // Seen from a client whose clock is behind: whole.
            let left = ticks(now.0, wait.until).min(whole);
            left as f32 / whole as f32
        })
    }
}

/// Once, by who hears the server.
pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<Cooldowns>().add_observer(
        |shift: On<'_, '_, LocalTimelineShift>, mut cooldowns: ResMut<'_, Cooldowns>| {
            cooldowns.shift(shift.delta);
        },
    );
    crate::session::reset_on_leave::<Cooldowns>(app);
}

#[cfg(test)]
mod tests {
    use game_content::items::{ItemRegistry, ItemType};
    use game_content::test_support::shipped;

    use super::*;

    const HORNS: &str = "a:horns";

    /// A second, 30 ticks.
    fn cooldown() -> Cooldown {
        Cooldown {
            lasts_ms: 1000,
            group: HORNS.to_owned(),
        }
    }

    fn items() -> Items {
        let horn = ItemType {
            name: "a:horn".to_owned(),
            max_stack: 1,
            durability: None,
            places: None,
            tool: None,
            consumed: None,
            cooldown: Some(cooldown()),
            holds: None,
            spares_blocks: false,
            strikes: None,
        };
        Items(ItemRegistry::new(vec![horn], &shipped().registry).unwrap())
    }

    fn waits(cooldowns: &Cooldowns, now: u32) -> bool {
        cooldowns.waits(Some(&cooldown()), Tick(now))
    }

    #[test]
    fn what_is_told_goes_away_with_time() {
        let mut cooldowns = Cooldowns::default();
        assert!(!waits(&cooldowns, 0) && !cooldowns.waits(None, Tick(0)));
        let since = u32::MAX - 9;
        cooldowns.tell(&items(), ItemTypeId(0), (since, 10));
        assert!((cooldowns.left(HORNS, Tick(since)) - 1.0).abs() < 1e-6);
        assert!((cooldowns.left(HORNS, Tick(0)) - 0.5).abs() < 1e-6);
        // A clock behind the server's.
        assert!((cooldowns.left(HORNS, Tick(since - 5)) - 1.0).abs() < 1e-6);
        assert!(waits(&cooldowns, 9) && !waits(&cooldowns, 10));
        assert!(cooldowns.left(HORNS, Tick(11)).abs() < 1e-6);
        // None is left: said by the server too.
        cooldowns.tell(&items(), ItemTypeId(0), (5, 100));
        cooldowns.tell(&items(), ItemTypeId(0), (6, 6));
        assert!(!waits(&cooldowns, 6));
    }

    #[test]
    fn a_use_sent_counts_until_the_server_says_or_is_silent_for_long() {
        let mut cooldowns = Cooldowns::default();
        let long = Cooldown {
            lasts_ms: 60_000,
            ..cooldown()
        };
        cooldowns.sent(&long, Tick(100));
        assert!(waits(&cooldowns, 100 + UNANSWERED - 1));
        assert!(!waits(&cooldowns, 100 + UNANSWERED), "refused, or lost");

        cooldowns.sent(&cooldown(), Tick(200));
        cooldowns.tell(&items(), ItemTypeId(0), (203, 233));
        assert!(waits(&cooldowns, 232) && !waits(&cooldowns, 233));

        // The answer to an earlier use comes after the next was sent.
        cooldowns.sent(&cooldown(), Tick(240));
        cooldowns.tell(&items(), ItemTypeId(0), (205, 235));
        assert!(waits(&cooldowns, 269));
    }

    #[test]
    fn a_clock_that_jumps_takes_what_was_sent_along() {
        let mut cooldowns = Cooldowns::default();
        cooldowns.sent(&cooldown(), Tick(500));
        cooldowns.shift(-100);
        assert!(waits(&cooldowns, 429) && !waits(&cooldowns, 430));
        // The server's answer, at its own ticks, counts and stays.
        cooldowns.tell(&items(), ItemTypeId(0), (402, 432));
        cooldowns.shift(-100);
        assert!(waits(&cooldowns, 431) && !waits(&cooldowns, 432));
    }
}
