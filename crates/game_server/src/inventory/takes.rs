//! What the slots of an open container take (ADR 0092), by the screen that shows it: asked by everything
//! that puts a stack there, but what its own block does; and what an open stack that holds stacks does.

use game_content::items::ItemRegistry;

use super::Holders;
use crate::mechanisms::BlockWorks;

/// What each slot of one container takes: anything, by default.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Takes(Rule);

#[derive(Clone, PartialEq, Eq, Default, Debug)]
enum Rule {
    #[default]
    Anything,
    /// What the slots of the block that the screen of that number shows take.
    Slots(BlockWorks, u16),
    /// What goes into a holder of that name.
    Holder(Holders, String),
}

impl Takes {
    /// Of the container that the screen numbered `screen` shows.
    pub(crate) fn of(works: Option<&BlockWorks>, screen: Option<u16>) -> Self {
        let ruled = works.zip(screen);
        let ruled = ruled.filter(|(works, screen)| !works.0.slots.takes_all(*screen));
        Self(ruled.map_or(Rule::Anything, |(works, screen)| {
            Rule::Slots(works.clone(), screen)
        }))
    }

    /// Of what is inside a stack `holder`.
    pub(super) fn of_holder(holders: &Holders, holder: &str) -> Self {
        Self(Rule::Holder(holders.clone(), holder.to_owned()))
    }

    /// Whether every slot takes anything.
    pub(super) fn all(&self) -> bool {
        self.0 == Rule::Anything
    }

    /// Whether `slot` takes the items `name`; one the content lost goes nowhere there are rules.
    pub(super) fn takes(&self, slot: u16, name: &str, items: &ItemRegistry) -> bool {
        match &self.0 {
            Rule::Anything => true,
            Rule::Slots(works, screen) => {
                let item = items.id_of(name);
                item.is_some_and(|item| works.0.slots.accepts(*screen, slot, item))
            }
            Rule::Holder(holders, holder) => {
                items.id_of(name).is_some() && holders.0.accepts(holder, name)
            }
        }
    }

    /// Whether both slots take the same, by one rule.
    pub(super) fn alike(&self, one: u16, other: u16) -> bool {
        match &self.0 {
            Rule::Anything | Rule::Holder(..) => true,
            Rule::Slots(works, screen) => works.0.slots.alike(*screen, one, other),
        }
    }
}
