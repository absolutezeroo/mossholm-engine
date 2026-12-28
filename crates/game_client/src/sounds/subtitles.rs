//! What is heard, in words, for who does not hear it: a sound whose file `says` something is written over the
//! game for a moment, with an arrow toward where it comes from. The look is the packs' (`assets/ui/menus/
//! subtitles.ron`), which sounds are told is the player's ([`SubtitleSettings`]).
//!
//! What is told comes from the voices ([`Spoken`]), of those that start: one that goes on is told as it begins.
//! One that the player shut off is told all the same, if it would have been heard: who turns the sound off is
//! who needs the words. The same words again are the same line.

use std::f32::consts::TAU;

use bevy::prelude::*;
use game_content::sounds::Category;

use super::voices::{Spoken, Voices};
use crate::ClientPhase;
use crate::looks::{self, Facts, Item, MenuValue, Menus, OfItem, Parts};
use crate::texts::Texts;
use crate::ui::theme::UiTheme;

/// The most told that are not heard yet: a strike far away, a structure that comes down.
const MOST_WAITING: usize = 256;
/// The same words again this soon are of the same event, which starts several sounds, in seconds.
const SAME_S: f64 = 0.1;
/// Closer than this, along the ground, it comes from here: no arrow, in blocks.
const HERE: f32 = 1.5;
/// Toward where it comes from, clockwise from straight ahead.
const WAYS: [&str; 8] = [
    "\u{2191}", "\u{2197}", "\u{2192}", "\u{2198}", "\u{2193}", "\u{2199}", "\u{2190}", "\u{2196}",
];

/// The `subtitles` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct SubtitleSettings {
    pub shown: bool,
    /// Which are told, by what they are part of; the menus' never are.
    pub blocks: bool,
    pub players: bool,
    pub creatures: bool,
    pub places: bool,
    pub weather: bool,
    pub music: bool,
    /// What the player does itself: its steps, its strikes.
    pub own: bool,
    /// How long one stays, in milliseconds.
    pub stays_ms: u64,
    /// The most at once: the oldest goes.
    pub most: usize,
}

impl Default for SubtitleSettings {
    fn default() -> Self {
        Self {
            shown: false,
            blocks: true,
            players: true,
            creatures: true,
            places: true,
            weather: true,
            music: true,
            own: false,
            stays_ms: 3000,
            most: 8,
        }
    }
}

impl SubtitleSettings {
    fn tells(&self, one: &Spoken) -> bool {
        let of = match one.sound.category {
            Category::Blocks => self.blocks,
            Category::Players => self.players,
            Category::Creatures => self.creatures,
            Category::Places => self.places,
            Category::Weather => self.weather,
            Category::Music => self.music,
            Category::Interface => false,
        };
        of && (self.own || !one.own)
    }
}

/// A line: the same words from wherever they come.
#[derive(Clone, PartialEq, Debug)]
struct Row {
    /// The text it says, by its key.
    says: String,
    /// Where the last one came from; `None` for what is all around.
    at: Option<Vec3>,
    last_s: f64,
    times: u32,
}

/// The lines shown, the latest that came last, and those told of that are not heard yet.
#[derive(Resource, Default)]
pub struct Subtitles {
    rows: Vec<Row>,
    waiting: Vec<Spoken>,
}

impl Subtitles {
    /// Takes in what is `said` in this frame, and lets go what was there long enough.
    fn step(&mut self, said: &[Spoken], settings: &SubtitleSettings, now: f64) {
        let room = MOST_WAITING.saturating_sub(self.waiting.len());
        let told = said.iter().filter(|one| settings.tells(one));
        self.waiting.extend(told.take(room).cloned());
        for one in std::mem::take(&mut self.waiting) {
            if one.when_s > now {
                self.waiting.push(one);
            } else {
                self.tell(&one, settings.most.max(1));
            }
        }
        let stays = settings.stays_ms as f64 / 1000.0;
        self.rows.retain(|row| now - row.last_s < stays);
    }

    fn tell(&mut self, one: &Spoken, most: usize) {
        let Some(says) = &one.sound.says else {
            return;
        };
        if let Some(row) = self.rows.iter_mut().find(|row| row.says == *says) {
            if one.when_s - row.last_s > SAME_S {
                row.times = row.times.saturating_add(1);
            }
            row.last_s = row.last_s.max(one.when_s);
            row.at = one.at;
            return;
        }
        while self.rows.len() >= most {
            let oldest = (self.rows.iter().enumerate())
                .min_by(|(_, a), (_, b)| a.last_s.total_cmp(&b.last_s))
                .map_or(0, |(place, _)| place);
            self.rows.remove(oldest);
        }
        self.rows.push(Row {
            says: says.clone(),
            at: one.at,
            last_s: one.when_s,
            times: 1,
        });
    }
}

/// The arrow from `ear`, that looks as `looks`, toward `at`; none for what is here or all around.
fn way(ear: Vec3, looks: Quat, at: Option<Vec3>) -> &'static str {
    let Some(away) = at
        .map(|at| (at - ear).xz())
        .filter(|away| away.length() > HERE)
    else {
        return "";
    };
    // Its right is level whatever it looks at, up and down included.
    let right = (looks * Vec3::X).xz().normalize_or(Vec2::X);
    let ahead = Vec2::new(right.y, -right.x);
    let turned = away.dot(right).atan2(away.dot(ahead)) / TAU * WAYS.len() as f32;
    // From -4 to 4.
    let step = (turned.round() as i32).rem_euclid(WAYS.len() as i32);
    WAYS.get(step as usize).copied().unwrap_or_default()
}

fn times(row: &Row) -> String {
    if row.times > 1 {
        format!("x{}", row.times)
    } else {
        String::new()
    }
}

/// On the list: the lines it was built for.
#[derive(Component)]
pub(crate) struct Listed(Vec<String>);

/// Follows what is heard, and writes it: the list is built again when a line comes or goes, its arrows and its
/// counts are kept up in place.
pub(crate) fn follow(
    voices: Res<'_, Voices>,
    settings: Res<'_, SubtitleSettings>,
    mut subtitles: ResMut<'_, Subtitles>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    (menus, theme, texts): (Res<'_, Menus>, Res<'_, UiTheme>, Res<'_, Texts>),
    server: Option<Res<'_, AssetServer>>,
    shown: Query<'_, '_, (Entity, &Listed)>,
    mut lines: Query<'_, '_, (&MenuValue, &OfItem, &mut Text)>,
    mut commands: Commands<'_, '_>,
) {
    if settings.shown {
        subtitles.step(voices.said(), &settings, voices.now_s());
    } else if !subtitles.rows.is_empty() || !subtitles.waiting.is_empty() {
        *subtitles = Subtitles::default();
    }
    let rows = &subtitles.rows;
    if rows.is_empty() && shown.is_empty() {
        return;
    }
    let (_, looks, ear) = cameras.iter().next().map_or_else(
        || (Vec3::ONE, Quat::IDENTITY, Vec3::ZERO),
        GlobalTransform::to_scale_rotation_translation,
    );
    let same = |listed: &Listed| {
        let listed = listed.0.iter();
        listed.eq(rows.iter().map(|row| &row.says))
    };
    let stays = !rows.is_empty()
        && shown.iter().any(|(_, listed)| same(listed))
        && !menus.is_changed()
        && !theme.is_changed()
        && !texts.is_changed();
    if stays {
        for (value, of, mut text) in &mut lines {
            let Some(row) = rows.iter().find(|row| row.says == of.0) else {
                continue;
            };
            let words = match value.0.as_str() {
                "way" => way(ear, looks, row.at).to_owned(),
                "times" => times(row),
                _ => continue,
            };
            if text.0 != words {
                text.0 = words;
            }
        }
        return;
    }
    for (list, _) in &shown {
        commands.entity(list).despawn();
    }
    if rows.is_empty() {
        return;
    }
    let items = |_: &str| -> Vec<Item> {
        let item = |row: &Row| Item {
            id: row.says.clone(),
            values: vec![
                ("words", texts.get(&row.says)),
                ("way", way(ear, looks, row.at).to_owned()),
                ("times", times(row)),
            ],
            ..Item::default()
        };
        rows.iter().map(item).collect()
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
    let root = looks::spawn_over_game(&mut commands, "subtitles", despawn, parts, facts);
    if let Some(root) = root {
        let listed = rows.iter().map(|row| row.says.clone()).collect();
        commands.entity(root).insert(Listed(listed));
    }
}

#[cfg(test)]
mod tests;
