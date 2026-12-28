//! On a node drawn from a look: the element it is, for the inspector of the interface (`debug::interface`). One pointer
//! a node, to what was noted as the look was read.

use std::sync::Arc;

use bevy::prelude::*;
use game_content::screens::{Element, ElementOrigin};

/// Where the element of this node comes from.
#[derive(Component, Clone, Debug)]
pub(crate) struct DrawnFrom(pub Arc<ElementOrigin>);

/// `entity` is what `element` is drawn as. Nothing for a look built in the program.
pub(crate) fn note(entity: &mut EntityCommands<'_>, element: &Element) {
    if let Some(origin) = element.from.get() {
        entity.insert(DrawnFrom(Arc::clone(origin)));
    }
}
