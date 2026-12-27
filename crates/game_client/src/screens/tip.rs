//! The name of the item under the pointer, shown by its slot as the slot's look says; under what a grid makes,
//! or a recipe, what became of it when it was asked for.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use game_sim::Items;

use super::ScreenRoot;
use super::book::{BookNames, RecipeNode, TabNode};
use super::made::{Answer, MadeNode, MadeNow};
use super::slots::inventory_slot;
use super::view::{SlotNode, SlotStyle};
use crate::net::inventory::InventoryMirror;
use crate::texts::Texts;
use crate::ui::look::colour;
use crate::ui::theme::UiTheme;

/// The height of a name in look pixels, where the look says none (`SlotLook::tip_size`).
const TIP_SIZE: u16 = 4;

/// The name shown by a slot.
#[derive(Component)]
pub(super) struct SlotTip(String);

/// What a player reads of the item `id` (`pack:path`): the text `pack.item.path` of the language
/// files, else the words of its path.
pub(super) fn item_name(texts: &Texts, id: &str) -> String {
    let (pack, path) = id.split_once(':').unwrap_or(("", id));
    texts
        .find(&format!("{pack}.item.{path}"))
        .unwrap_or_else(|| in_words(path))
}

/// `two_words` as `Two words`.
pub(super) fn in_words(path: &str) -> String {
    let words = path.replace(['_', '/'], " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// What the pointer may be over: a slot, what a grid makes, or a part of the recipe book.
type Named<'a> = (Entity, Option<&'a SlotNode>, &'a SlotStyle, &'a Hovered);
type HasName = Or<(
    With<SlotNode>,
    With<MadeNode>,
    With<RecipeNode>,
    With<TabNode>,
)>;

/// Keeps one name shown: that of the stack in the slot under the pointer, of what the grid makes, or of what
/// the recipe book has there.
pub(super) fn name_hovered(
    screens: Query<'_, '_, &ScreenRoot>,
    slots: Query<'_, '_, Named<'_>, HasName>,
    tips: Query<'_, '_, (Entity, &ChildOf, &SlotTip)>,
    (mirror, made): (Option<Res<'_, InventoryMirror>>, Res<'_, MadeNow>),
    mut answer: ResMut<'_, Answer>,
    book: BookNames<'_, '_>,
    items: Option<Res<'_, Items>>,
    texts: Res<'_, Texts>,
    theme: Res<'_, UiTheme>,
    mut commands: Commands<'_, '_>,
) {
    let over = slots.iter().find(|(.., hovered)| hovered.get());
    // What the grid makes, or the recipe in the book.
    let over_made = |(entity, node, ..): Named<'_>| node.is_none() && !book.is_part(entity);
    let answered = answer.0.filter(|answer| {
        over.is_some_and(|over| over_made(over) || book.recipe_of(over.0) == Some(answer.recipe))
    });
    // It goes with the pointer.
    answer.set_if_neq(Answer(answered));
    let wanted = screens.single().ok().and_then(|screen| {
        let (entity, node, style, _) = over?;
        let items = &items.as_ref()?.0;
        let given = answered.and_then(|answer| Some((answer, book.given(answer.recipe)?)));
        let mut name = if book.is_part(entity) {
            book.name_of(entity, items, &texts, mirror.as_deref())?
        } else {
            let kind = if let Some(node) = node {
                let mirror = mirror.as_ref()?;
                mirror.at(inventory_slot(screen, node, mirror)?)?.kind
            } else if let Some((_, (item, _))) = given {
                // The grid may be empty since, or make another thing.
                item
            } else {
                made.0?.item
            };
            item_name(&texts, &items.get(kind)?.name)
        };
        if let Some((answer, (_, count))) = given {
            name.push('\n');
            name.push_str(&Answer::words(answer, count, &texts));
        }
        Some((entity, name, &style.0, screen.scale))
    });
    let mut shown = false;
    for (tip, parent, SlotTip(name)) in &tips {
        if wanted
            .as_ref()
            .is_some_and(|(slot, wanted, ..)| parent.parent() == *slot && wanted == name)
        {
            shown = true;
        } else {
            commands.entity(tip).try_despawn();
        }
    }
    let Some((slot, name, style, scale)) = wanted.filter(|_| !shown) else {
        return;
    };
    let px = |pixels: i16| Val::Px(f32::from(pixels) * scale);
    let mut node = Node {
        position_type: PositionType::Absolute,
        padding: UiRect::horizontal(px(1)),
        ..default()
    };
    if let Some(at) = style.tip_at {
        node.left = px(at.x);
        node.top = px(at.y);
    } else {
        node.left = Val::ZERO;
        node.bottom = Val::Percent(100.0);
    }
    let size = f32::from(style.tip_size.unwrap_or(TIP_SIZE));
    commands.entity(slot).with_children(|slot| {
        slot.spawn((
            SlotTip(name.clone()),
            Pickable::IGNORE,
            node,
            // Over the slots and panels drawn after its own.
            GlobalZIndex(1),
            BackgroundColor(colour(style.tip_background.as_deref(), theme.backdrop)),
            Text::new(name),
            TextFont {
                font_size: FontSize::Px(size * scale),
                ..default()
            },
            TextColor(colour(style.tip_color.as_deref(), theme.text)),
            TextLayout::no_wrap(),
        ));
    });
}

#[cfg(test)]
mod tests {
    use super::in_words;

    #[test]
    fn a_path_reads_as_words() {
        assert_eq!(in_words("two_words"), "Two words");
        assert_eq!(in_words(""), "");
    }
}
