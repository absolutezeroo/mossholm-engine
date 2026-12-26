//! What is seen and heard of the statuses and of the harms (ADR 0086): `assets/statuses/<name>.ron`
//! ([`StatusLookFile`]) is the look of the pack's status of that name, `assets/harms/<name>.ron`
//! ([`HarmLookFile`]) that of its harm.
//!
//! Read by the client alone, checked by [`load_status_looks`]: neither in the content hash nor sent. A
//! player's statuses come with their names, and so does the harm that struck it. One without a look is
//! told by its name; nothing else is shown of it.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;

use crate::particles::Rgb;

mod load;

#[cfg(test)]
mod tests;

pub use load::{StatusLookPack, load_status_looks};

/// The most bytes one look may have, checked before it is parsed.
pub const MAX_STATUS_LOOK_BYTES: usize = 16 * 1024;
/// The most looks of statuses a set of packs has, and as many of harms.
pub const MAX_STATUS_LOOKS: usize = 1024;
/// The most particles, and the most sounds, of one moment.
pub const MAX_GIVEN: usize = 8;

/// Contents of an `assets/statuses/<name>.ron` file: the look of the status `<name>` of this pack.
///
/// ```ron
/// // content/mymod/assets/statuses/poison.ron
/// (
///     name: "mymod.status.poison",
///     icon: "poison",
///     harmful: true,
///     tint: (color: "#5f9e3a", strength: 0.45, every_s: 2),
///     lasts: (particles: [(effect: "drops", from: "head", per_s: 3)]),
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StatusLookFile {
    /// The status of another pack this is the look of, in place of its own: `pack:name`. Without it, that
    /// of this pack with the file's name.
    pub replaces: Option<String>,
    /// What it is called: the key of a text of the pack's `assets/lang/`. Its bare name without it.
    pub name: Option<String>,
    /// Its picture in the list on the screen, a file of `assets/textures/gui/`: `name`, or `pack:name`.
    /// The engine's own without it.
    pub icon: Option<String>,
    /// Whether it does its player harm: a screen may show those apart.
    pub harmful: bool,
    /// Leaves it out of the list on the screen; its tint, particles and sounds stay.
    pub hidden: bool,
    /// The colour the whole body takes, seen by everybody.
    pub tint: Option<TintFile>,
    /// The colour laid over its own player's view.
    pub veil: Option<TintFile>,
    /// What starts once as it is given, or as it is given again to be stronger.
    pub starts: BurstFile,
    /// What goes on as long as it lasts.
    pub lasts: LastingFile,
    /// What starts once as it ends.
    pub ends: BurstFile,
}

/// Contents of an `assets/harms/<name>.ron` file: what is seen and heard of a player that the harm
/// `<name>` of this pack has just struck.
///
/// ```ron
/// // content/mymod/assets/harms/fall.ron
/// (
///     flash: (color: "#c0392b", strength: 0.5, for_s: 0.35),
///     shake: (degrees: 3, for_s: 0.3),
///     sounds: [(sound: "thud")],
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct HarmLookFile {
    /// The harm of another pack this is the look of, in place of its own: `pack:name`. Without it, that
    /// of this pack with the file's name.
    pub replaces: Option<String>,
    /// The colour the whole body takes for a moment, seen by everybody.
    pub flash: Option<FlashFile>,
    /// The colour laid for a moment over its own player's view.
    pub veil: Option<FlashFile>,
    /// How its own player's view shakes; the aim does not move with it.
    pub shake: Option<Shake>,
    /// The particles it gives off, 8 at most.
    pub particles: Vec<BurstParticles>,
    /// The sounds it makes, 8 at most.
    pub sounds: Vec<BurstSound>,
}

/// A colour laid over others as long as a status lasts.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TintFile {
    /// `#rrggbb`, lowercase.
    pub color: String,
    /// How much of it, 0 (none) to 1 (nothing else is seen).
    pub strength: f32,
    /// It comes and goes, this many seconds from one time to the next, 0.2 to 60; steady when left out.
    #[serde(default)]
    pub every_s: Option<f32>,
}

/// A colour laid over others for a moment, less and less.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlashFile {
    /// `#rrggbb`, lowercase.
    pub color: String,
    /// How much of it at first, 0 (none) to 1 (nothing else is seen).
    pub strength: f32,
    /// How long until nothing is left of it, 0.05 to 5 seconds.
    pub for_s: f32,
}

/// How a view shakes, less and less.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shake {
    /// How far it leans at first, 0 to 15 degrees.
    pub degrees: f32,
    /// How long until it is still, 0.05 to 5 seconds.
    pub for_s: f32,
}

/// What starts once at a moment.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BurstFile {
    /// The particles its player gives off, 8 at most.
    pub particles: Vec<BurstParticles>,
    /// The sounds its player makes, 8 at most.
    pub sounds: Vec<BurstSound>,
}

/// What goes on for a time.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LastingFile {
    /// The particles its player gives off, 8 at most.
    pub particles: Vec<LastingParticles>,
    /// The sounds its player makes, 8 at most.
    pub sounds: Vec<LastingSound>,
}

/// Particles a body gives off once.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BurstParticles {
    /// The effect, a file of `assets/particles/`: `name`, or `pack:name`.
    pub effect: String,
    /// The bone or attach point it starts from; the feet when left out.
    #[serde(default)]
    pub from: Option<String>,
    /// How far from it, in blocks along the bone's own sides: -8 to 8 each.
    #[serde(default)]
    pub offset: (f32, f32, f32),
    /// Whether its own player sees it in first person too; `false` keeps it out of its eyes.
    #[serde(default = "yes")]
    pub in_own_view: bool,
}

/// Particles a body gives off again and again.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastingParticles {
    /// The effect, a file of `assets/particles/`: `name`, or `pack:name`.
    pub effect: String,
    /// The bone or attach point it starts from; the feet when left out.
    #[serde(default)]
    pub from: Option<String>,
    /// How far from it, in blocks along the bone's own sides: -8 to 8 each.
    #[serde(default)]
    pub offset: (f32, f32, f32),
    /// How often it starts a second: above 0, to 20.
    pub per_s: f32,
    /// Only while the body moves (`true`), or stands still (`false`); always when left out.
    #[serde(default)]
    pub moving: Option<bool>,
    /// Whether its own player sees it in first person too; `false` keeps it out of its eyes.
    #[serde(default = "yes")]
    pub in_own_view: bool,
}

/// A sound a body makes once.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BurstSound {
    /// The sound, a file of `assets/sounds/`: `name`, or `pack:name`.
    pub sound: String,
    /// The bone or attach point it comes from; the feet when left out.
    #[serde(default)]
    pub from: Option<String>,
}

/// A sound a body makes again and again.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LastingSound {
    /// The sound, a file of `assets/sounds/`: `name`, or `pack:name`.
    pub sound: String,
    /// The bone or attach point it comes from; the feet when left out.
    #[serde(default)]
    pub from: Option<String>,
    /// How often a second: above 0, to 20.
    pub per_s: f32,
    /// Only while the body moves (`true`), or stands still (`false`); always when left out.
    #[serde(default)]
    pub moving: Option<bool>,
}

const fn yes() -> bool {
    true
}

/// A colour laid over others as long as a status lasts, checked.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tint {
    pub color: Rgb,
    pub strength: f32,
    pub every_s: Option<f32>,
}

/// A colour laid over others for a moment, checked.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Flash {
    pub color: Rgb,
    pub strength: f32,
    pub for_s: f32,
}

/// The look of a status, checked: its names are whole (`pack:name`).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct StatusLook {
    pub name: Option<String>,
    pub icon: Option<String>,
    pub harmful: bool,
    pub hidden: bool,
    pub tint: Option<Tint>,
    pub veil: Option<Tint>,
    pub starts: BurstFile,
    pub lasts: LastingFile,
    pub ends: BurstFile,
}

/// The look of a harm, checked: its names are whole (`pack:name`).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct HarmLook {
    pub flash: Option<Flash>,
    pub veil: Option<Flash>,
    pub shake: Option<Shake>,
    pub given: BurstFile,
}

/// The looks of a set of packs, by the name of the status or of the harm they show.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct StatusLooks {
    pub statuses: BTreeMap<String, Arc<StatusLook>>,
    pub harms: BTreeMap<String, Arc<HarmLook>>,
}
