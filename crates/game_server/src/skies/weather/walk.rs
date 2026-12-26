//! The weather that nobody chose: running time cut into epochs, each a walk from the sky's first
//! weather, drawn with the world's secret (ADR 0081). Any date is answered without having lived the
//! ones before.

use game_content::skies::{SkyRules, secret_draw};
use game_sim::TICK_HZ;

use super::{Secret, Stretch};

/// The seconds of an epoch.
const EPOCH_S: u64 = 7_200;
/// The ticks of an epoch.
pub(super) const EPOCH: u64 = EPOCH_S * TICK_HZ as u64;
/// The seconds under which no spell is left at the end of an epoch: the least a pack may write.
const SHORTEST_S: u64 = 60;
/// The most spells of an epoch.
const MOST_SPELLS: u64 = EPOCH_S / SHORTEST_S;

/// The spells of epoch number `epoch`, one after the other from its first tick to its last; none under
/// a sky without weather.
pub(super) fn spells(rules: &SkyRules, secret: &Secret, zone: u32, epoch: u64) -> Vec<Stretch> {
    let mut found = Vec::new();
    let start = epoch.saturating_mul(EPOCH);
    let at = |seconds: u64| start.saturating_add(seconds * u64::from(TICK_HZ));
    let (mut coming, mut from) = (rules.first_weather, 0);
    for step in 0..MOST_SPELLS {
        let Some(weather) = coming else {
            break;
        };
        let Some((_, kind)) = rules.weathers.get(usize::from(weather)) else {
            break;
        };
        let [lasts, picks, ..] = secret_draw(&secret.0, [zone.into(), epoch, step]);
        let (least, most) = (u64::from(kind.lasts_s.0), u64::from(kind.lasts_s.1));
        let drawn = least.max(SHORTEST_S) + lasts % (most.saturating_sub(least) + 1);
        let last = step + 1 == MOST_SPELLS || from + drawn + SHORTEST_S > EPOCH_S;
        // Cut, or stretched, to the end of the epoch.
        let until = if last { EPOCH_S } else { from + drawn };
        found.push(Stretch {
            weather,
            from: at(from),
            until: Some(at(until)),
        });
        if last {
            break;
        }
        from = until;
        coming = pick(&rules.successors(weather), picks);
    }
    found
}

/// One of `among`, each as often as its weight says.
fn pick(among: &[(u8, u16)], drawn: u64) -> Option<u8> {
    let whole: u64 = among.iter().map(|(_, weight)| u64::from(*weight)).sum();
    let mut left = drawn.checked_rem(whole)?;
    for (weather, weight) in among {
        match left.checked_sub(u64::from(*weight)) {
            Some(rest) => left = rest,
            None => return Some(*weather),
        }
    }
    None
}
