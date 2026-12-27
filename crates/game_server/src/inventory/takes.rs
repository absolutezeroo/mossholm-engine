//! What the slots of an open container take (ADR 0092), by the screen that shows it: asked by everything
//! that puts a stack there, but what its own block does.

use game_content::items::ItemRegistry;

use crate::mechanisms::BlockWorks;

/// What each slot of one container takes: anything, by default.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Takes(Option<(BlockWorks, u16)>);

impl Takes {
    /// Of the container that the screen numbered `screen` shows.
    pub(crate) fn of(works: Option<&BlockWorks>, screen: Option<u16>) -> Self {
        let ruled = works.zip(screen);
        let ruled = ruled.filter(|(works, screen)| !works.0.slots.takes_all(*screen));
        Self(ruled.map(|(works, screen)| (works.clone(), screen)))
    }

    /// Whether every slot takes anything.
    pub(super) fn all(&self) -> bool {
        self.0.is_none()
    }

    /// Whether `slot` takes the items `name`; one the content lost goes nowhere there are rules.
    pub(super) fn takes(&self, slot: u16, name: &str, items: &ItemRegistry) -> bool {
        self.0.as_ref().is_none_or(|(works, screen)| {
            let item = items.id_of(name);
            item.is_some_and(|item| works.0.slots.accepts(*screen, slot, item))
        })
    }

    /// Whether both slots take the same, by one rule.
    pub(super) fn alike(&self, one: u16, other: u16) -> bool {
        let alike = |(works, screen): &(BlockWorks, u16)| works.0.slots.alike(*screen, one, other);
        self.0.as_ref().is_none_or(alike)
    }
}
