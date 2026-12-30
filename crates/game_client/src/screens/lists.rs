//! The lists of a mod's screen on the screen: a `List` of its look is a long list ([`crate::ui::long`]), whose keys follow
//! the rows the server told ([`super::rows`]), and whose rows are built from the look as it asks for them.
//!
//! A row is built once, however often it changes: [`super::view::sync`] writes in it what it says now, so that neither what
//! is in sight nor the keyboard moves. It goes with its item, and is never another's. A search or another order gives the
//! list other keys, as rows that come and go do.

use std::sync::Arc;

use bevy::prelude::*;
use game_content::screens::{Element, Flow, Screen};
use game_protocol::RowNumber;
use game_sim::Items;
use game_voxel::ItemTypeId;

use super::ScreenRoot;
use super::rows::RowAt;
use super::slots::{ItemIcons, WantedIcons};
use super::state::ScreenState;
use super::tip::item_name;
use super::view::Skin;
use crate::menu::search::Searched;
use crate::texts::Texts;
use crate::ui::focus::UiRow;
use crate::ui::long::{self, KnownHeights, LongList};
use crate::ui::look::picture;
use crate::ui::scroll::{Anchor, RowOf, place_of};
use crate::ui::theme::UiTheme;

/// On the node of a list.
#[derive(Component)]
pub(super) struct ListView {
    root: Entity,
    /// Its place in the definition.
    list: u8,
    /// As its rows were known when they were last given to it ([`super::rows::Rows::changes`]).
    changes: u32,
    /// What each row is made of.
    look: Arc<Element>,
}

/// On the picture of an item in a row.
#[derive(Component)]
pub(super) struct RowIcon {
    pub(super) root: Entity,
    pub(super) row: RowAt,
    pub(super) column: String,
    pub(super) slice: Option<u16>,
}

/// On the root of a screen built again: where the player was in its lists.
#[derive(Component)]
pub(super) struct Places(Vec<(u8, Anchor)>);

/// Under which name the heights of the rows of `list` are remembered.
fn heights_of(open: &ScreenRoot, list: u8) -> String {
    let lists = &open.screen.definition.lists;
    let name = lists.get(usize::from(list)).map(|list| list.name.as_str());
    format!("{}/{}", open.id, name.unwrap_or_default())
}

/// The name of a button of `row`: that of its list, then the row's.
pub(super) fn button_name(screen: &Screen, row: RowAt) -> String {
    let list = screen.definition.lists.get(usize::from(row.list));
    let list = list.map_or("", |list| list.name.as_str());
    format!("{list}:{}", row.number.0)
}

/// Whether rows may be left out of `list`: a plain column, as high as they are.
fn is_column(list: &Element) -> bool {
    let layout = &list.layout;
    layout.direction != Some(Flow::Row)
        && layout.at.is_none()
        && layout.height.is_none()
        && !layout.grow
        && !layout.clip
}

/// Makes `node` the list `of` of the open screen, drawn as `element` says.
pub(super) fn show(
    node: &mut EntityCommands<'_>,
    (root, open, state): (Entity, &ScreenRoot, &ScreenState),
    of: &str,
    element: &Element,
) {
    let Some((list, _)) = open.screen.definition.list(of) else {
        return;
    };
    let (name, keys) = (heights_of(open, list), state.lists.keys(list));
    node.insert((
        Searched(list),
        ListView {
            root,
            list,
            changes: state.lists.changes(list),
            look: Arc::new(element.clone()),
        },
        if is_column(element) {
            LongList::new(name, keys, true)
        } else {
            LongList::all(name, keys)
        },
    ));
}

/// Arranges again the lists whose rows changed, or what the player asks of them, and all of them once items have other names.
pub(super) fn arrange(
    mut screens: Query<'_, '_, &mut ScreenState>,
    texts: Res<'_, Texts>,
    items: Option<Res<'_, Items>>,
) {
    let renamed = texts.is_changed() || items.as_ref().is_some_and(DetectChanges::is_changed);
    let name = |item: ItemTypeId| {
        let item = items.as_ref().and_then(|items| items.get(item));
        item.map_or_else(String::new, |item| item_name(&texts, &item.name))
    };
    for mut state in &mut screens {
        if renamed {
            state.lists.renamed();
        }
        if state.lists.is_stale() {
            state.lists.arrange(&name);
        }
    }
}

/// Gives each list the rows there are now.
pub(super) fn follow(
    screens: Query<'_, '_, &ScreenState>,
    mut lists: Query<'_, '_, (Entity, &mut ListView)>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, mut view) in &mut lists {
        let Ok(state) = screens.get(view.root) else {
            continue;
        };
        let changes = state.lists.changes(view.list);
        if changes == view.changes {
            continue;
        }
        view.changes = changes;
        let keys = state.lists.keys(view.list);
        commands.queue(move |world: &mut World| long::keep(world, entity, keys));
    }
}

/// Builds the rows that the lists ask for.
pub(super) fn build(
    screens: Query<'_, '_, (&ScreenRoot, &ScreenState)>,
    lists: Query<'_, '_, (Entity, &ListView, &LongList)>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, view, long) in &lists {
        if !long.asks() {
            continue;
        }
        let Ok((open, state)) = screens.get(view.root) else {
            continue;
        };
        let skin = Skin::new((view.root, open, state), &theme, &texts, server.as_deref());
        let mut built = Vec::new();
        for place in long.asked() {
            // Its nodes go from this one to the list, whatever the look makes of them.
            let mut holder = commands.spawn(Node::default());
            let id = long.id(place).unwrap_or_default();
            if let Ok(number) = id.parse() {
                let number = RowNumber(number);
                let skin = skin.of_row(RowAt {
                    list: view.list,
                    number,
                });
                holder.with_children(|nodes| {
                    for child in &view.look.children {
                        let node = skin.spawn(nodes, child);
                        let is = (UiRow, RowOf(id.to_owned()));
                        nodes.commands().entity(node).insert(is);
                    }
                });
            }
            built.push((place, holder.id()));
        }
        commands.queue(move |world: &mut World| long::take(world, entity, built));
    }
}

/// Draws in each row the pictures of its items, as they change or come.
pub(super) fn draw_icons(
    screens: Query<'_, '_, (&ScreenRoot, Ref<'_, ScreenState>)>,
    pictures: Query<'_, '_, (Entity, Ref<'_, RowIcon>, Option<&ImageNode>)>,
    icons: Res<'_, ItemIcons>,
    mut wanted: ResMut<'_, WantedIcons>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, shows, now) in &pictures {
        let Ok((open, state)) = screens.get(shows.root) else {
            continue;
        };
        if !(shows.is_added() || state.is_changed() || icons.is_changed()) {
            continue;
        }
        let item = state.lists.item(shows.row, &shows.column);
        if let Some(item) = item
            && !wanted.iter().any(|there| there == item)
        {
            wanted.add(item);
        }
        let drawn = item.and_then(|item| icons.0.get(&item)?.as_ref());
        match drawn {
            Some(drawn) if now.is_none_or(|now| now.image != *drawn) => {
                let picture = picture(drawn.clone(), shows.slice, open.scale);
                commands.entity(entity).insert(picture);
            }
            None if now.is_some() => {
                commands.entity(entity).remove::<ImageNode>();
            }
            _ => {}
        }
    }
}

/// The lists of the screen `root` that are drawn, by their places, with their nodes.
fn lists_of(world: &mut World, root: Entity) -> Vec<(u8, Entity)> {
    let mut lists = world.query::<(Entity, &ListView)>();
    (lists.iter(world))
        .filter(|(_, view)| view.root == root)
        .map(|(entity, view)| (view.list, entity))
        .collect()
}

/// The nodes of the screen `root` are about to go, for others: where the player is in its lists is kept, and the heights
/// of their rows are of no use any more.
pub(super) fn leave(world: &mut World, root: Entity) {
    let lists = lists_of(world, root);
    let mut places = Vec::new();
    for &(list, node) in &lists {
        let column = long::column_of(world, node);
        if let Some(place) = column.and_then(|column| place_of(world, column)) {
            places.push((list, place));
        }
        let name = world
            .get::<ScreenRoot>(root)
            .map(|open| heights_of(open, list));
        if let Some(name) = name
            && let Some(mut known) = world.get_resource_mut::<KnownHeights>()
        {
            known.forget(&name);
        }
    }
    if let Ok(mut root) = world.get_entity_mut(root) {
        root.insert(Places(places));
    }
}

/// They are there again: each list is seen from where it was.
pub(super) fn come_back(world: &mut World, root: Entity) {
    let places = world.get_entity_mut(root).ok();
    let places = places.and_then(|mut root| root.take::<Places>());
    let Some(Places(places)) = places else {
        return;
    };
    let lists = lists_of(world, root);
    for (list, place) in places {
        let node = lists.iter().find(|(there, _)| *there == list);
        if let Some(column) = node.and_then(|(_, node)| long::column_of(world, *node)) {
            world.entity_mut(column).insert(place);
        }
    }
}

#[cfg(test)]
mod tests;
