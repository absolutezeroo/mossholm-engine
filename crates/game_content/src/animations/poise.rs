//! How a character holds itself whatever clip plays (ADR 0074): how far its hips, its torso and its
//! head turn to where it looks, how it leans and lands, where its own player sees it from. One
//! number each, in [`AnimationsFile::poise`](super::AnimationsFile::poise).

use std::ops::RangeInclusive;

use serde::Deserialize;

use super::CharacterAnimations;

/// A number of how a character holds itself. Angles are in degrees.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Poise {
    /// The most the hips turn away from the look, towards a movement to its side: 0 to 90 degrees,
    /// 50 without it.
    HipsMost,
    /// Standing, how far to the side it looks before its feet step round: 0 to 180 degrees, 55
    /// without it.
    FeetPlanted,
    /// The torso's share of the way from the hips to the look, the head doing the rest: 0 to 1, 0.4
    /// without it.
    TorsoShare,
    /// The most the torso turns from the hips: 0 to 90 degrees, 35 without it.
    TorsoMost,
    /// The most the head turns from the torso: 0 to 90 degrees, 60 without it.
    HeadMost,
    /// The most the head looks up, and down: 0 to 90 degrees, 75 without it.
    HeadUpMost,
    /// How many times faster than the hips the torso and the head follow the look: 0.1 to 20, 2.5
    /// without it.
    HeadRate,
    /// How far it leans into a start, a stop or a turn, for each block per second its speed changes
    /// by: 0 to 20 degrees, 2.5 without it. At 0 it never leans.
    Lean,
    /// The most it leans: 0 to 45 degrees, 9 without it.
    LeanMost,
    /// How fast a lean comes, each second: 0.5 to 60, 18 without it.
    LeanInRate,
    /// How fast it gets used to a new speed and stands up again, each second: 0.5 to 60, 7 without it.
    LeanOutRate,
    /// Up to this speed of a fall, a landing does not fold it: 0 to 200 blocks per second, 9.5 without
    /// it, a little more than a jump ends at. Below `land_hard`.
    LandCalm,
    /// From this speed of a fall on, a landing folds it wholly: 0 to 200 blocks per second, 25 without
    /// it.
    LandHard,
    /// How far the torso folds at such a landing: 0 to 90 degrees, 24 without it.
    LandFold,
    /// How fast it folds, each second: 0.5 to 60, 30 without it.
    LandFoldRate,
    /// How fast it stands up again, each second: 0.5 to 60, 7 without it.
    LandRiseRate,
    /// How much of the way the head stays up when the torso leans or folds: 0 (it goes with the torso)
    /// to 1 (it stays straight), 0.6 without it.
    HeadKeeps,
    /// The most a clip that strikes is hurried to touch in time, as a multiple of its own speed: 1 to
    /// 10, 2.5 without it. Past it, the arm is late.
    HurryMost,
    /// In first person, how far ahead of the neck the eyes are: 0 to 1 block, 0.45 without it. Less,
    /// and the torso hides the feet.
    EyesAhead,
}

impl Poise {
    pub const ALL: [Self; 19] = [
        Self::HipsMost,
        Self::FeetPlanted,
        Self::TorsoShare,
        Self::TorsoMost,
        Self::HeadMost,
        Self::HeadUpMost,
        Self::HeadRate,
        Self::Lean,
        Self::LeanMost,
        Self::LeanInRate,
        Self::LeanOutRate,
        Self::LandCalm,
        Self::LandHard,
        Self::LandFold,
        Self::LandFoldRate,
        Self::LandRiseRate,
        Self::HeadKeeps,
        Self::HurryMost,
        Self::EyesAhead,
    ];

    /// Its name in the files, what it is without an entry, and what an entry may be.
    fn about(self) -> (&'static str, f32, RangeInclusive<f32>) {
        match self {
            Self::HipsMost => ("hips_most", 50.0, 0.0..=90.0),
            Self::FeetPlanted => ("feet_planted", 55.0, 0.0..=180.0),
            Self::TorsoShare => ("torso_share", 0.4, 0.0..=1.0),
            Self::TorsoMost => ("torso_most", 35.0, 0.0..=90.0),
            Self::HeadMost => ("head_most", 60.0, 0.0..=90.0),
            Self::HeadUpMost => ("head_up_most", 75.0, 0.0..=90.0),
            Self::HeadRate => ("head_rate", 2.5, 0.1..=20.0),
            Self::Lean => ("lean", 2.5, 0.0..=20.0),
            Self::LeanMost => ("lean_most", 9.0, 0.0..=45.0),
            Self::LeanInRate => ("lean_in_rate", 18.0, 0.5..=60.0),
            Self::LeanOutRate => ("lean_out_rate", 7.0, 0.5..=60.0),
            Self::LandCalm => ("land_calm", 9.5, 0.0..=200.0),
            Self::LandHard => ("land_hard", 25.0, 0.0..=200.0),
            Self::LandFold => ("land_fold", 24.0, 0.0..=90.0),
            Self::LandFoldRate => ("land_fold_rate", 30.0, 0.5..=60.0),
            Self::LandRiseRate => ("land_rise_rate", 7.0, 0.5..=60.0),
            Self::HeadKeeps => ("head_keeps", 0.6, 0.0..=1.0),
            Self::HurryMost => ("hurry_most", 2.5, 1.0..=10.0),
            Self::EyesAhead => ("eyes_ahead", 0.45, 0.0..=1.0),
        }
    }

    /// Its name in the files.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.about().0
    }

    /// What it is when no pack says.
    #[must_use]
    pub fn usual(self) -> f32 {
        self.about().1
    }

    /// What a pack may say.
    #[must_use]
    pub fn range(self) -> RangeInclusive<f32> {
        self.about().2
    }
}

impl CharacterAnimations {
    /// What `poise` is for this character: as its packs say, else the usual.
    #[must_use]
    pub fn holds(&self, poise: Poise) -> f32 {
        self.poise
            .get(&poise)
            .map_or_else(|| poise.usual(), |said| said.clip)
    }
}
