//! The looks drawn again once their files were read again (`menu::again`): each goes, then what drew it draws
//! it from the new files, and the player is where they were: what is typed, the focus, how far the list is
//! scrolled.
//!
//! What draws a look of its own accord as [`Menus`](super::Menus) or the theme change (the options, the statuses)
//! is not concerned. The others mark its root [`DrawnAgain`] and add what draws it to [`DrawAgain`]. The rest is
//! drawn from the new files the next time it opens.

use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;
use bevy::text::EditableText;

use crate::ui::popup;
use crate::ui::recall::{self, Leaving};
use crate::ui::text_field::replace;

/// Draws the looks whose roots, marked [`DrawnAgain`], have just gone, each under the state it is shown in.
#[derive(ScheduleLabel, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct DrawAgain;

/// On the root of a look that a system of [`DrawAgain`] draws again.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct DrawnAgain;

/// On a text field of a look: its name there (`TextField(of: ..)`).
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub(crate) struct FieldOf(pub String);

/// Draws every look that is shown again. Not while a system of a schedule draws one: through `Commands`.
pub(crate) fn draw_again(world: &mut World) {
    // What is open over a menu names what goes.
    popup::close_all(world);
    let mut roots = world.query_filtered::<Entity, With<DrawnAgain>>();
    let roots: Vec<Entity> = roots.iter(world).collect();
    let left: Vec<Leaving> = (roots.iter())
        .filter_map(|&root| recall::leave(world, root))
        .collect();
    let typed = typed(world);
    let writes_in = recall::focused(world)
        .and_then(|field| world.get::<FieldOf>(field))
        .cloned();
    for root in roots {
        world.despawn(root);
    }
    if world.try_run_schedule(DrawAgain).is_err() {
        // No plugin that draws one.
        return;
    }
    world.flush();
    for menu in &left {
        recall::come_back(world, menu);
    }
    let mut fields = world.query::<(Entity, &FieldOf, &mut EditableText)>();
    let mut writes = None;
    for (field, of, mut editable) in fields.iter_mut(world) {
        if let Some((_, text)) = typed.iter().find(|(was, _)| was == of) {
            replace(&mut editable, text);
        }
        if writes_in.as_ref() == Some(of) {
            writes = Some(field);
        }
    }
    if let Some(field) = writes {
        recall::focus(world, field);
    }
}

/// What is typed in each field of the looks.
fn typed(world: &mut World) -> Vec<(FieldOf, String)> {
    let mut fields = world.query::<(&FieldOf, &EditableText)>();
    (fields.iter(world))
        .map(|(of, text)| (of.clone(), text.value().to_string()))
        .collect()
}
