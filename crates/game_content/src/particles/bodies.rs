//! The particles of a character: along what it plays, and from what it wears.

use game_voxel::registry::is_valid_name;
use serde::Deserialize;

/// The most entries of a clip or a part.
pub const MAX_BODY_PARTICLES: usize = 8;

/// Particles that go with a movement or an emote.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipParticles {
    /// The effect, `pack:name` of `assets/particles/<name>.ron`.
    pub effect: String,
    /// The bone or attach point it starts from; the feet when left out.
    #[serde(default)]
    pub from: Option<String>,
    /// How far from it, in blocks along the bone's own sides: -8 to 8 each.
    #[serde(default)]
    pub offset: (f32, f32, f32),
    /// How long after the movement or the emote starts, 0 to 600 seconds.
    #[serde(default)]
    pub at_s: f32,
    /// Again and again as long as it goes on, 0.05 to 600 seconds apart; once when left out.
    #[serde(default)]
    pub every_s: Option<f32>,
}

/// Particles a worn part gives off.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartParticles {
    /// The effect, `pack:name` of `assets/particles/<name>.ron`.
    pub effect: String,
    /// How far from what the part hangs from, in blocks along its own sides: -8 to 8 each.
    #[serde(default)]
    pub offset: (f32, f32, f32),
    /// How often it starts a second: above 0, to 20.
    pub per_s: f32,
    /// Only while its wearer moves (`true`), or stands still (`false`); always when left out.
    #[serde(default)]
    pub moving: Option<bool>,
}

fn effect_problem(effect: &str) -> Option<String> {
    (!is_valid_name(effect))
        .then(|| format!("particles: `{effect}`, expected the name of an effect, `pack:name`"))
}

fn offset_problem((x, y, z): (f32, f32, f32)) -> Option<String> {
    let fits = [x, y, z].iter().all(|part| (-8.0..=8.0).contains(part));
    (!fits).then(|| "particles: `offset`: expected -8 to 8 each".to_owned())
}

fn count_problem(count: usize) -> Option<String> {
    (count > MAX_BODY_PARTICLES)
        .then(|| format!("particles: {count} entries, at most {MAX_BODY_PARTICLES}"))
}

/// What is wrong with the particles of a clip.
pub(crate) fn clip_problems(all: &[ClipParticles]) -> impl Iterator<Item = String> {
    let each = all.iter().flat_map(|one| {
        let at = (!(0.0..=600.0).contains(&one.at_s))
            .then(|| format!("particles: `at_s` is {}, expected 0 to 600", one.at_s));
        let every = one.every_s.filter(|every| !(0.05..=600.0).contains(every));
        let every =
            every.map(|every| format!("particles: `every_s` is {every}, expected 0.05 to 600"));
        [
            effect_problem(&one.effect),
            offset_problem(one.offset),
            at,
            every,
        ]
    });
    each.chain([count_problem(all.len())]).flatten()
}

/// What is wrong with the particles of a part.
pub(crate) fn part_problems(all: &[PartParticles]) -> impl Iterator<Item = String> {
    let each = all.iter().flat_map(|one| {
        // Not `<=`: no number is refused too.
        let rate = (!(one.per_s > 0.0 && one.per_s <= 20.0)).then(|| {
            format!(
                "particles: `per_s` is {}, expected above 0, to 20",
                one.per_s
            )
        });
        [
            effect_problem(&one.effect),
            offset_problem(one.offset),
            rate,
        ]
    });
    each.chain([count_problem(all.len())]).flatten()
}
