//! The block bar on screen: the `block_bar` look of the packs ([`crate::looks`]), each of its
//! places filled with what the bar holds there ([`Hotbar`]). The bar is shown a page at a time,
//! the page of the place picked.

use bevy::prelude::*;
use game_content::items::ItemType;
use game_content::screens::BLOCK_BAR_PLACES;
use game_sim::{Blocks, Items};

use crate::ClientPhase;
use crate::looks::{self, DrawAgain, DrawnAgain, Facts, MenuSlot, Menus, Parts};
use crate::net::inventory::InventoryMirror;
use crate::player::control::{Hotbar, SelectedBlock};
use crate::schedule::ClientSet;
use crate::screens::{ItemIcons, Shown, SlotContent, SlotNode, SlotStyle, draw_stack, left};
use crate::texts::Texts;
use crate::ui::look::colour;
use crate::ui::theme::UiTheme;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ItemIcons>()
        .add_systems(OnEnter(ClientPhase::InGame), spawn)
        .add_systems(DrawAgain, spawn.run_if(in_state(ClientPhase::InGame)))
        .add_systems(
            Update,
            fill
                // Not in an app without the player's controls.
                .run_if(resource_exists::<Hotbar>)
                .run_if(resource_exists::<SelectedBlock>)
                .run_if(in_state(ClientPhase::InGame))
                .in_set(ClientSet::Ui),
        );
}

fn spawn(
    mut commands: Commands<'_, '_>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let despawn = (DespawnOnExit(ClientPhase::InGame), DrawnAgain);
    let facts = Facts::quiet(Color::NONE);
    looks::spawn_over_game(&mut commands, "block_bar", despawn, parts, facts);
}

/// The place of the bar that the slot `index` shows while `selected` is picked: the page of the
/// place picked.
fn place(selected: usize, index: u16) -> usize {
    let page = usize::from(BLOCK_BAR_PLACES);
    (selected / page) * page + usize::from(index)
}

/// Draws each place in its slot and marks the one picked, when the bar, the place picked or the
/// pictures change.
fn fill(
    hotbar: Res<'_, Hotbar>,
    selected: Res<'_, SelectedBlock>,
    (blocks, items): (Option<Res<'_, Blocks>>, Option<Res<'_, Items>>),
    mirror: Option<Res<'_, InventoryMirror>>,
    icons: Res<'_, ItemIcons>,
    (theme, menus): (Res<'_, UiTheme>, Res<'_, Menus>),
    // Never a screen's slot: `screens::mark_picked` colours those.
    mut slots: Query<
        '_,
        '_,
        (
            Entity,
            Ref<'_, MenuSlot>,
            &SlotStyle,
            &mut BorderColor,
            Option<&Children>,
        ),
        Without<SlotNode>,
    >,
    drawn: Query<'_, '_, (), With<SlotContent>>,
    mut commands: Commands<'_, '_>,
) {
    let changed = hotbar.is_changed()
        || selected.is_changed()
        || icons.is_changed()
        || mirror.as_ref().is_some_and(DetectChanges::is_changed)
        || slots.iter().any(|(_, slot, ..)| slot.is_added());
    if !changed {
        return;
    }
    let scale = menus.0.get("block_bar").map_or(1.0, |look| look.scale);
    for (entity, slot, SlotStyle(style), mut border, children) in &mut slots {
        if slot.group != "bar" {
            continue;
        }
        let at = place(selected.0, slot.index);
        let lit = at == selected.0;
        let color = if lit {
            colour(style.picked.as_deref(), theme.text)
        } else {
            colour(style.border.as_deref(), theme.button_border_color)
        };
        border.set_if_neq(BorderColor::all(color));
        for &child in children.into_iter().flatten() {
            if drawn.contains(child) {
                commands.entity(child).try_despawn();
            }
        }
        let held = hotbar.get(at);
        let item = held
            .item
            .zip(items.as_ref())
            .and_then(|(id, items)| items.get(id));
        let name = item.map(|item| item.name.as_str()).or_else(|| {
            let (block, blocks) = held.block.zip(blocks.as_ref())?;
            blocks.name(block)
        });
        let Some(name) = name else {
            continue;
        };
        // The bar is the first places of the inventory: how many, and the wear, are theirs.
        let stack = u16::try_from(at)
            .ok()
            .and_then(|at| mirror.as_ref()?.get(at));
        let improved = (mirror.as_ref().zip(stack))
            .is_some_and(|(mirror, stack)| mirror.is_improved(stack.mark));
        let shown = Shown {
            name,
            count: stack.map_or(1, |stack| stack.count.get()),
            icon: held.item.and_then(|item| icons.of(item, improved)),
            left: left(
                item.and_then(ItemType::uses),
                stack.map_or(0, |stack| stack.wear),
            ),
            cooldown: item.and_then(|item| item.cooldown.as_ref()),
        };
        commands.entity(entity).with_children(|slot| {
            draw_stack(slot, &shown, style, scale, &theme);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::action;

    #[test]
    fn the_bar_shows_the_page_of_the_place_picked() {
        assert_eq!(usize::from(BLOCK_BAR_PLACES), action::SLOTS.len());
        for (selected, index, expected) in [(0, 0, 0), (8, 0, 0), (9, 0, 9), (20, 2, 20)] {
            assert_eq!(place(selected, index), expected, "{selected}, {index}");
        }
    }
}
