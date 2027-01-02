//! Where blocks lead (ADR 0109), on a world's ids: which states have who is in them go to another realm, and after how long. Who goes,
//! and when, is `passage`'s to work out.

use std::collections::BTreeMap;

use bevy::prelude::Resource;
use game_content::blocks::{Leads, LeadsFor, LeadsTo};
use game_voxel::{BlockId, BlockRegistry};

use crate::ticks::ticks_of_ms;

/// Where some states lead.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Lead {
    pub to: LeadsTo,
    /// Whose the realm is, when it is made on demand.
    pub whose: Option<LeadsFor>,
    /// The ticks one is there before one goes.
    pub after: u32,
}

/// The blocks that lead to other realms.
#[derive(Resource, Clone, Default, Debug)]
pub struct LeadRules {
    /// Each once: who goes from one block to another that leads alike has not left.
    leads: Vec<Lead>,
    /// The place in `leads` of where each block leads, by its id; empty when none does.
    of: Vec<Option<u16>>,
}

impl LeadRules {
    /// The rules of `leads`, by block type, on `registry`'s ids. A type the registry lacks leads nowhere.
    #[must_use]
    pub fn new(leads: &BTreeMap<String, Vec<Option<Leads>>>, registry: &BlockRegistry) -> Self {
        let mut rules = Self::default();
        if leads.is_empty() {
            return rules;
        }
        let types: BTreeMap<_, _> = (leads.iter())
            .filter_map(|(name, states)| Some((registry.type_of(name)?, states)))
            .collect();
        let of = (registry.ids())
            .map(|id| {
                let states = types.get(&registry.block_type(id)?)?;
                let leads = states.get(usize::from(registry.state_index(id)?))?;
                rules.place(leads.as_ref()?)
            })
            .collect();
        rules.of = of;
        rules
    }

    /// The place of `leads`, given one if it has none.
    fn place(&mut self, leads: &Leads) -> Option<u16> {
        let lead = Lead {
            to: leads.to.clone(),
            whose: leads.whose,
            after: match leads.after_ms {
                0 => 0,
                after_ms => ticks_of_ms(after_ms),
            },
        };
        let at = (self.leads.iter().position(|one| *one == lead)).unwrap_or_else(|| {
            self.leads.push(lead);
            self.leads.len() - 1
        });
        u16::try_from(at).ok()
    }

    /// Whether some block leads somewhere.
    pub(crate) fn any(&self) -> bool {
        !self.leads.is_empty()
    }

    /// The number of where the block `id` leads, if it does.
    pub(crate) fn of(&self, id: BlockId) -> Option<u16> {
        *self.of.get(usize::from(id.0))?
    }

    pub(crate) fn get(&self, lead: u16) -> Option<&Lead> {
        self.leads.get(usize::from(lead))
    }
}
