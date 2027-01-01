//! What the packs' projectiles do where they end, and how the items throw, on the world's numbers: the server's part,
//! beside what both sides know (`ItemRegistry::flights`).

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::items::ThrownItems;
use game_content::projectiles::{
    GivenAtEnd, ImpactRules, OnBlock, OnBody, PackProjectiles, StruckRules,
};
use game_protocol::{EffectName, SoundName};
use game_sim::status_ticks;

use crate::gauges::BodyRules;

/// What each projectile does, by its number, and how the items throw, by name.
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct FlightRules {
    does: Vec<Does>,
    /// How far each goes astray, in thousandths of a degree.
    spreads: BTreeMap<String, u32>,
}

/// What one projectile does.
#[derive(Clone, Debug)]
pub(super) struct Does {
    /// Whether the stack that it is may lie somewhere once it has flown.
    pub leaves_it: bool,
    pub strikes: Option<Harms>,
    pub on_block: OnBlock,
    pub on_body: OnBody,
    pub at_block: Impact,
    pub at_body: Impact,
}

/// What it takes from who it strikes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Harms {
    /// The kind of harm, by its number.
    pub harm: u16,
    /// In thousandths, at full power.
    pub amount: i32,
    /// In thousandths of a block a second.
    pub push: u16,
}

/// Statuses, by number, and for how many ticks if not as long as their files say.
pub(super) type Gives = Vec<(u16, Option<u32>)>;

/// What it does besides, where it meets something.
#[derive(Clone, Debug, Default)]
pub(super) struct Impact {
    pub particles: Option<EffectName>,
    pub sound: Option<SoundName>,
    pub gives: Gives,
    pub around: Option<Around>,
}

#[derive(Clone, Debug)]
pub(super) struct Around {
    /// In units.
    pub within: i32,
    pub strikes: Option<Harms>,
    pub gives: Gives,
}

impl FlightRules {
    /// Those of `packs` and `items`. A harm or a status that is not there does nothing: the content was checked, so none.
    pub(crate) fn new(packs: &PackProjectiles, items: &ThrownItems, bodies: &BodyRules) -> Self {
        let harms = |rules: &StruckRules| {
            Some(Harms {
                harm: bodies.touch.kind(&rules.harm)?,
                amount: rules.amount,
                push: u16::try_from(rules.push).unwrap_or(0),
            })
        };
        let gives = |given: &[GivenAtEnd]| -> Gives {
            (given.iter())
                .filter_map(|given| {
                    let lasts = given.lasts_s.and_then(|ms| u32::try_from(ms).ok());
                    let status = bodies.statuses.number(&given.status)?;
                    Some((status, lasts.map(status_ticks)))
                })
                .collect()
        };
        let impact = |rules: &ImpactRules| Impact {
            particles: rules.particles.as_deref().and_then(EffectName::new),
            sound: rules.sound.as_deref().and_then(SoundName::new),
            gives: gives(&rules.gives),
            around: rules.around.as_ref().map(|around| Around {
                within: around.within.unwrap_or(0),
                strikes: around.strikes.as_ref().and_then(harms),
                gives: gives(&around.gives),
            }),
        };
        // In name order, as they are numbered.
        let does = packs.iter().map(|(_, rules)| Does {
            leaves_it: rules.leaves_it(),
            strikes: rules.strikes.as_ref().and_then(harms),
            on_block: rules.on_block,
            on_body: rules.on_body,
            at_block: impact(&rules.at_block),
            at_body: impact(&rules.at_body),
        });
        let spread = |(name, rules): (&str, &game_content::items::ThrowsRules)| {
            (name.to_owned(), u32::try_from(rules.spread).unwrap_or(0))
        };
        Self {
            does: does.collect(),
            spreads: items.throws().map(spread).collect(),
        }
    }

    pub(super) fn does(&self, projectile: u16) -> Option<&Does> {
        self.does.get(usize::from(projectile))
    }

    /// How far what the item `name` throws goes astray.
    pub(super) fn spread(&self, name: &str) -> u32 {
        self.spreads.get(name).copied().unwrap_or(0)
    }
}
