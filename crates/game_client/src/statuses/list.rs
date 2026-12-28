//! The list of the player's statuses over the game: the packs' look `statuses`
//! (`game_content::screens::menu`), built again when one comes, goes or changes ([`show`]); the time left
//! and an icon that blinks are kept in step in between ([`follow`]).

use bevy::prelude::*;
use game_content::pack::ENGINE_PACK_ID;
use game_content::status_looks::StatusLooks;
use game_sim::{MoveAbilities, Status, Statuses, TICK_HZ, Tick};

use super::looks::Looks;
use crate::ClientPhase;
use crate::looks::{self, Blinks, Facts, Item, MenuValue, Menus, OfItem, Parts};
use crate::player::control::LocalPlayer;
use crate::texts::Texts;
use crate::ui::theme::UiTheme;

/// The engine pack's picture of a status whose look says none.
const ICON: &str = "status";
/// How long an icon that blinks takes to go and come back, in seconds.
const BLINK_S: f32 = 1.0;
/// How much of it is left at the least.
const BLINK_LEAST: f32 = 0.25;

/// A status as it is listed: what the list is built again for, but not the time that passes.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Row {
    id: String,
    name: String,
    icon: String,
    harmful: bool,
    times: u8,
    ends: bool,
}

impl Row {
    /// `None` for one that is left out of the list.
    fn of(status: &Status, looks: &StatusLooks, texts: &Texts) -> Option<Self> {
        let id = status.name.as_str();
        let look = looks.statuses.get(id);
        if look.is_some_and(|look| look.hidden) {
            return None;
        }
        let bare = || id.split_once(':').map_or(id, |(_, name)| name).to_owned();
        let name = look.and_then(|look| look.name.as_deref());
        Some(Self {
            id: id.to_owned(),
            name: name.map_or_else(bare, |key| texts.get(key)),
            icon: look
                .and_then(|look| look.icon.clone())
                .unwrap_or_else(|| format!("{ENGINE_PACK_ID}:{ICON}")),
            harmful: look.is_some_and(|look| look.harmful),
            times: status.times,
            ends: status.until.is_some(),
        })
    }

    fn item(&self) -> Item {
        let mut values = vec![("name", self.name.clone())];
        if self.ends {
            // Written by [`follow`] in the frame it is shown.
            values.push(("time", String::new()));
        }
        if self.times > 1 {
            values.push(("times", format!("x{}", self.times)));
        }
        Item {
            id: self.id.clone(),
            values,
            icon: Some(self.icon.clone()),
            ..Item::default()
        }
    }
}

/// On the list: what it shows.
#[derive(Component)]
pub(super) struct Listed(Vec<Row>);

type Own<'w, 's> =
    Query<'w, 's, (&'static Statuses, Option<&'static MoveAbilities>), With<LocalPlayer>>;

/// Those of this client's player that hold at `tick`; none of a dead one.
fn held<'a>(players: &'a Own<'_, '_>, tick: Tick) -> impl Iterator<Item = &'a Status> {
    (players.iter())
        .filter(|(_, abilities)| !abilities.is_some_and(|abilities| abilities.inert))
        .flat_map(|(statuses, _)| statuses.iter())
        .filter(move |status| status.holds(tick))
}

pub(super) fn show(
    players: Own<'_, '_>,
    tick: Res<'_, Tick>,
    looks: Res<'_, Looks>,
    menus: Res<'_, Menus>,
    (theme, texts): (Res<'_, UiTheme>, Res<'_, Texts>),
    server: Option<Res<'_, AssetServer>>,
    shown: Query<'_, '_, (Entity, &Listed)>,
    mut commands: Commands<'_, '_>,
) {
    let rows: Vec<Row> = held(&players, *tick)
        .filter_map(|status| Row::of(status, &looks.0, &texts))
        .collect();
    let same = shown.iter().all(|(_, listed)| listed.0 == rows);
    if same && shown.is_empty() == rows.is_empty() && !(menus.is_changed() || theme.is_changed()) {
        return;
    }
    for (list, _) in &shown {
        commands.entity(list).despawn();
    }
    if rows.is_empty() {
        return;
    }
    let items = |name: &str| -> Vec<Item> {
        let wanted = |row: &&Row| match name {
            "statuses" => true,
            "harmful" => row.harmful,
            "helpful" => !row.harmful,
            _ => false,
        };
        rows.iter().filter(wanted).map(Row::item).collect()
    };
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let facts = Facts {
        items: &items,
        long: None,
        ..Facts::quiet(Color::NONE)
    };
    let despawn = DespawnOnExit(ClientPhase::InGame);
    let root = looks::spawn_over_game(&mut commands, "statuses", despawn, parts, facts);
    if let Some(root) = root {
        commands.entity(root).insert(Listed(rows));
    }
}

/// Writes the time left of each and makes the icons blink. Nothing is written that did not change.
pub(super) fn follow(
    players: Own<'_, '_>,
    tick: Res<'_, Tick>,
    time: Res<'_, Time>,
    mut texts: Query<'_, '_, (&MenuValue, &OfItem, &mut Text)>,
    mut icons: Query<'_, '_, (&Blinks, &OfItem, &mut ImageNode)>,
) {
    let left = |of: &OfItem| {
        let status = held(&players, *tick).find(|status| status.name.as_str() == of.0)?;
        status.left(*tick)
    };
    for (value, of, mut text) in &mut texts {
        if value.0 != "time" {
            continue;
        }
        let words = left(of).map_or_else(String::new, written);
        if text.0 != words {
            text.0 = words;
        }
    }
    for (Blinks(over_s), of, mut picture) in &mut icons {
        let ends = left(of).is_some_and(|ticks| ticks as f32 <= over_s * TICK_HZ as f32);
        let alpha = if ends {
            blink(time.elapsed_secs_wrapped())
        } else {
            1.0
        };
        if picture.color.alpha() != alpha {
            picture.color.set_alpha(alpha);
        }
    }
}

/// How much of an icon that blinks is seen at a moment.
fn blink(seconds: f32) -> f32 {
    let wave = 0.5 + 0.5 * (seconds / BLINK_S * std::f32::consts::TAU).cos();
    BLINK_LEAST + (1.0 - BLINK_LEAST) * wave
}

/// `ticks` as a player reads them, `0:05`, `12:30` or `1:02:05`: the last second still counts.
fn written(ticks: u32) -> String {
    let seconds = ticks.div_ceil(TICK_HZ);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests;
