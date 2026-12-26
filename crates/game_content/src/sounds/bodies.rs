//! The sounds of a character: along what it plays, and from what it wears.

use game_voxel::registry::is_valid_name;
use serde::Deserialize;

/// The most entries of a clip or a part.
pub const MAX_BODY_SOUNDS: usize = 8;

/// A sound that goes with a movement or an emote. The steps are not here: they come with the ground.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipSounds {
    /// The sound, `pack:name` of `assets/sounds/<name>.ron`.
    pub sound: String,
    /// The bone or attach point it comes from; the feet when left out.
    #[serde(default)]
    pub from: Option<String>,
    /// How long after the movement or the emote starts, 0 to 600 seconds.
    #[serde(default)]
    pub at_s: f32,
    /// Again and again as long as it goes on, 0.05 to 600 seconds apart; once when left out.
    #[serde(default)]
    pub every_s: Option<f32>,
}

/// A sound a worn part makes.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartSounds {
    /// The sound, `pack:name` of `assets/sounds/<name>.ron`.
    pub sound: String,
    /// How often a second: above 0, to 20.
    pub per_s: f32,
    /// Only while its wearer moves (`true`), or stands still (`false`); always when left out.
    #[serde(default)]
    pub moving: Option<bool>,
}

fn sound_problem(sound: &str) -> Option<String> {
    (!is_valid_name(sound))
        .then(|| format!("sounds: `{sound}`, expected the name of a sound, `pack:name`"))
}

fn count_problem(count: usize) -> Option<String> {
    (count > MAX_BODY_SOUNDS).then(|| format!("sounds: {count} entries, at most {MAX_BODY_SOUNDS}"))
}

/// What is wrong with the sounds of a clip.
pub(crate) fn clip_problems(all: &[ClipSounds]) -> impl Iterator<Item = String> {
    let each = all.iter().flat_map(|one| {
        let at = (!(0.0..=600.0).contains(&one.at_s))
            .then(|| format!("sounds: `at_s` is {}, expected 0 to 600", one.at_s));
        let every = one.every_s.filter(|every| !(0.05..=600.0).contains(every));
        let every =
            every.map(|every| format!("sounds: `every_s` is {every}, expected 0.05 to 600"));
        [sound_problem(&one.sound), at, every]
    });
    each.chain([count_problem(all.len())]).flatten()
}

/// What is wrong with the sounds of a part.
pub(crate) fn part_problems(all: &[PartSounds]) -> impl Iterator<Item = String> {
    let each = all.iter().flat_map(|one| {
        // Not `<=`: no number is refused too.
        let rate = (!(one.per_s > 0.0 && one.per_s <= 20.0))
            .then(|| format!("sounds: `per_s` is {}, expected above 0, to 20", one.per_s));
        [sound_problem(&one.sound), rate]
    });
    each.chain([count_problem(all.len())]).flatten()
}
