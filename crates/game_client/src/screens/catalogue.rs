//! The catalogue (ADR 0099): every item there is, in the packs' tabs, for the players of a mode that has it. In the
//! look's `Catalogue`, `CatalogueSearch`, `CatalogueTabs` and `Discard`. It only shows and asks: a click names an
//! item and a count (`SlotAction::Take`), and the server makes the stack, if the player's mode lets it.
//!
//! Words typed find the items of every tab; a click on a tab empties the field and shows that tab. The tab stays from
//! one opening to the next, what was typed does not.

use std::collections::BTreeSet;
use std::num::NonZeroU16;

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine};
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::text::EditableText;
use game_content::catalogue::ShownTab;
use game_content::items::ItemRegistry;
use game_content::screens::{Element, ElementKind};
use game_protocol::{Container, SlotAction, SlotRef};
use game_sim::Items;
use game_voxel::ItemTypeId;

use super::ScreenRoot;
use super::pick::Picked;
use super::shelf::{Shelf, TabPlace, draw_tab, follow_field, named, show_hint, wheel};
use super::slots::{ItemIcons, Shown, SlotContent, WantedIcons, draw_stack, inventory_slot, wipe};
use super::tip::item_name;
use super::view::{SlotNode, SlotStyle};
use crate::input::{Actions, action};
use crate::net::inventory::{InventoryMirror, ScreenRequest};
use crate::texts::Texts;
use crate::texts::in_words;
use crate::ui::text_field::show_text;
use crate::ui::theme::UiTheme;

pub(crate) mod files;

/// The node of a look's `Catalogue`.
#[derive(Component, Debug)]
pub(super) struct CatalogueNode;

/// One place of those the items are shown in, from the first.
#[derive(Component, Debug)]
pub(super) struct ItemNode(pub(super) u16);

/// The node of a look's `CatalogueTabs`.
#[derive(Component, Debug)]
pub(super) struct TabsNode;

/// One place of the tabs', from the first.
#[derive(Component, Debug)]
pub(super) struct CatalogueTab(pub(super) u16);

/// The bar that says which rows are shown.
#[derive(Component, Debug)]
pub(super) struct CatalogueBar;

/// Where the player types a part of a name.
#[derive(Component, Debug)]
pub(super) struct FindField;

/// The words shown there while nothing is typed.
#[derive(Component, Debug)]
pub(super) struct FindHint;

/// Where what is picked goes for good.
#[derive(Component, Debug)]
pub(super) struct DiscardNode;

/// What the catalogue of the open screen shows.
#[derive(Resource, Default, Debug)]
pub(super) struct Listing {
    /// `None` while no screen has one.
    screen: Option<Entity>,
    tabs: Vec<ShownTab>,
    /// The tab shown, or left when the screen closed.
    tab: usize,
    /// What the player reads of each item, in lower case, in the order of the tabs.
    names: Vec<(ItemTypeId, String)>,
    /// What is typed.
    typed: String,
    /// What is shown, of the tab or found by its name.
    listed: Vec<ItemTypeId>,
    /// To be listed again.
    stale: bool,
    items: Shelf,
    tab_rows: Shelf,
}

impl Listing {
    /// The tabs of a world, and the names of what is in them.
    fn fill(&mut self, tabs: Vec<ShownTab>, items: &ItemRegistry, texts: &Texts) {
        let mut there = BTreeSet::new();
        self.names.clear();
        for &item in tabs.iter().flat_map(|tab| &tab.items) {
            let Some(kind) = items.get(item).filter(|_| there.insert(item)) else {
                continue;
            };
            let name = item_name(texts, &kind.name).to_lowercase();
            self.names.push((item, name));
        }
        self.tabs = tabs;
        if self.tab >= self.tabs.len() {
            self.tab = 0;
        }
        self.stale = true;
    }

    /// Lists what has every word typed, the one named so first, then those whose name begins so; or the tab while
    /// nothing is typed.
    fn list(&mut self) {
        let typed = self.typed.to_lowercase();
        let typed = typed.trim();
        self.listed = if typed.is_empty() {
            let tab = self.tabs.get(self.tab);
            tab.map(|tab| tab.items.clone()).unwrap_or_default()
        } else {
            let found = self.names.iter().filter(|(_, name)| named(name, typed));
            let mut found: Vec<_> = found
                .map(|(item, name)| {
                    let after = name.strip_prefix(typed);
                    (after.map_or(usize::MAX, |after| after.len().min(1)), *item)
                })
                .collect();
            // Stable: the others stay in the order of the tabs.
            found.sort_by_key(|(rank, _)| *rank);
            found.into_iter().map(|(_, item)| item).collect()
        };
        self.items.restart();
        self.stale = false;
    }

    /// Shows the row of items, or of `tabs`, after those shown, or before: whether there is one.
    pub(super) fn turn(&mut self, tabs: bool, down: bool) -> bool {
        if tabs {
            self.tab_rows.turn(down, self.tabs.len())
        } else {
            self.items.turn(down, self.listed.len())
        }
    }

    fn at(&self, node: &ItemNode) -> Option<ItemTypeId> {
        self.listed.get(self.items.place(node.0)?).copied()
    }

    fn tab_at(&self, node: &CatalogueTab) -> Option<(usize, &ShownTab)> {
        let place = self.tab_rows.place(node.0)?;
        Some((place, self.tabs.get(place)?))
    }

    /// Shows the tab `tab`, whatever was typed.
    fn show(&mut self, tab: usize) {
        self.tab = tab;
        self.typed.clear();
        self.stale = true;
    }
}

/// What the player reads of a tab: the text `pack.catalogue.name`, else the words of its name.
fn tab_name(texts: &Texts, tab: &ShownTab) -> String {
    let Some(name) = &tab.name else {
        return texts.get("mossholm.catalogue.rest");
    };
    let (pack, path) = name.split_once(':').unwrap_or(("", name));
    texts
        .find(&format!("{pack}.catalogue.{path}"))
        .unwrap_or_else(|| in_words(path))
}

/// How many items, and how many tabs, the look of `screen` shows.
fn shown_by(screen: &ScreenRoot) -> Option<(Shelf, Shelf)> {
    fn find(element: &Element, of: &impl Fn(&ElementKind) -> Option<Shelf>) -> Option<Shelf> {
        of(&element.kind).or_else(|| element.children.iter().find_map(|child| find(child, of)))
    }
    let root = &screen.screen.look.as_ref()?.root;
    let items = find(root, &|kind| match kind {
        ElementKind::Catalogue { columns, rows, .. } => Some(Shelf::new(*columns, *rows)),
        _ => None,
    })?;
    let tabs = find(root, &|kind| match kind {
        ElementKind::CatalogueTabs { columns, rows, .. } => Some(Shelf::new(*columns, *rows)),
        _ => None,
    });
    Some((items, tabs.unwrap_or_default()))
}

/// Keeps the catalogue in step with the open screen, what is typed and the wheel.
pub(super) fn follow(
    screens: Query<'_, '_, (Entity, &ScreenRoot)>,
    lists: Query<'_, '_, &Hovered, With<CatalogueNode>>,
    strips: Query<'_, '_, &Hovered, With<TabsNode>>,
    fields: Query<'_, '_, (Entity, Ref<'_, FindField>, &EditableText)>,
    (scroll, pixels_per_line): (
        Option<Res<'_, AccumulatedMouseScroll>>,
        Option<Res<'_, MouseScrollPixelsPerLine>>,
    ),
    tabs: Res<'_, files::CatalogueTabs>,
    items: Option<Res<'_, Items>>,
    texts: Res<'_, Texts>,
    mut listing: ResMut<'_, Listing>,
    mut commands: Commands<'_, '_>,
) {
    let open = screens.single().ok();
    let open = open.and_then(|(root, screen)| Some((root, shown_by(screen)?)));
    let (Some((root, (places, tab_places))), Some(items)) = (open, items) else {
        if listing.screen.is_some() {
            *listing = Listing {
                tab: listing.tab,
                ..default()
            };
        }
        return;
    };
    let new = listing.screen != Some(root);
    if new {
        *listing = Listing {
            screen: Some(root),
            tab: listing.tab,
            items: places,
            tab_rows: tab_places,
            ..default()
        };
    }
    if new || tabs.is_changed() || items.is_changed() || texts.is_changed() {
        listing.fill(tabs.0.shown(&items.0), &items.0, &texts);
    }
    if let Ok((entity, field, text)) = fields.single() {
        // Read apart: writing to the listing, even the same, has it drawn again.
        let mut typed = listing.typed.clone();
        let field = (entity, field.is_added(), text);
        if follow_field(&mut commands, field, &mut typed) {
            listing.typed = typed;
            listing.stale = true;
        }
    }
    if listing.stale {
        listing.list();
    }
    let lines = wheel(scroll, pixels_per_line);
    if lines == 0.0 {
        return;
    }
    if lists.iter().any(Hovered::get) {
        let count = listing.listed.len();
        listing.items.scroll(lines, count);
    } else if strips.iter().any(Hovered::get) {
        let count = listing.tabs.len();
        listing.tab_rows.scroll(lines, count);
    }
}

/// What the nodes of the catalogue show besides the stacks.
type Marks<'w, 's> = (
    Query<'w, 's, &'static mut Node, (With<CatalogueBar>, Without<FindHint>)>,
    Query<'w, 's, &'static mut Node, (With<FindHint>, Without<CatalogueBar>)>,
);

/// Draws the items of the rows shown.
pub(super) fn draw(
    screens: Query<'_, '_, &ScreenRoot>,
    cells: Query<'_, '_, (Entity, Ref<'_, ItemNode>, &SlotStyle, Option<&Children>)>,
    drawn: Query<'_, '_, (), With<SlotContent>>,
    (mut bars, mut hints): Marks<'_, '_>,
    listing: Res<'_, Listing>,
    items: Option<Res<'_, Items>>,
    icons: Res<'_, ItemIcons>,
    theme: Res<'_, UiTheme>,
    mut wanted: ResMut<'_, WantedIcons>,
    mut commands: Commands<'_, '_>,
) {
    let (Ok(screen), Some(items)) = (screens.single(), items) else {
        return;
    };
    for mut bar in &mut bars {
        listing.items.size_bar(&mut bar, listing.listed.len());
    }
    for mut hint in &mut hints {
        show_hint(&mut hint, &listing.typed);
    }
    let changed = listing.is_changed() || icons.is_changed();
    for (entity, cell, SlotStyle(style), children) in &cells {
        if !changed && !cell.is_added() {
            continue;
        }
        wipe(children, &drawn, &mut commands);
        let Some((item, kind)) =
            (listing.at(&cell)).and_then(|item| Some((item, items.0.get(item)?)))
        else {
            continue;
        };
        wanted.add(item);
        let shown = Shown {
            name: &kind.name,
            count: 1,
            icon: icons.0.get(&item).and_then(Option::as_ref),
            left: None,
            cooldown: None,
        };
        commands.entity(entity).with_children(|cell| {
            draw_stack(cell, &shown, style, screen.scale, &theme);
        });
    }
}

/// A place of the tabs' as it is drawn again.
type TabParts<'a> = (
    Entity,
    Ref<'a, CatalogueTab>,
    &'a SlotStyle,
    &'a mut Node,
    Option<&'a Children>,
);

/// Draws the tabs, the one shown marked, none while words find the items; a place without one is not there.
pub(super) fn draw_tabs(
    screens: Query<'_, '_, &ScreenRoot>,
    mut nodes: Query<'_, '_, TabParts<'_>>,
    drawn: Query<'_, '_, (), With<SlotContent>>,
    listing: Res<'_, Listing>,
    texts: Res<'_, Texts>,
    icons: Res<'_, ItemIcons>,
    theme: Res<'_, UiTheme>,
    mut wanted: ResMut<'_, WantedIcons>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(screen) = screens.single() else {
        return;
    };
    let changed = listing.is_changed() || icons.is_changed();
    for (entity, node, SlotStyle(style), mut at, children) in &mut nodes {
        if !changed && !node.is_added() {
            continue;
        }
        wipe(children, &drawn, &mut commands);
        let tab = listing.tab_at(&node);
        at.display = if tab.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        let Some((place, tab)) = tab else {
            continue;
        };
        wanted.add(tab.icon);
        let at = TabPlace {
            node: entity,
            style,
            scale: screen.scale,
        };
        let shown = place == listing.tab && listing.typed.trim().is_empty();
        let name = tab_name(&texts, tab);
        let what = (name.as_str(), Some(tab.icon));
        draw_tab(&mut commands, &at, what, shown, &icons, &theme);
    }
}

/// The new stack of `item` that is asked for, one of it or a full one, of an inventory seen at `revision`.
fn take(
    items: &ItemRegistry,
    item: ItemTypeId,
    full: bool,
    to: Option<SlotRef>,
    revision: u32,
) -> Option<SlotAction> {
    let most = NonZeroU16::new(items.get(item)?.max_stack)?;
    let count = if full { most } else { NonZeroU16::MIN };
    Some(SlotAction::Take {
        item,
        count,
        to,
        revision,
    })
}

/// Whether Shift is held: the screen's own modifier, as for its slots.
fn shifted(keys: Option<&ButtonInput<KeyCode>>) -> bool {
    keys.is_some_and(|keys| keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]))
}

/// The parts of the catalogue that a click may be on.
type Parts<'w, 's> = (
    Query<'w, 's, &'static ItemNode>,
    Query<'w, 's, &'static CatalogueTab>,
    Query<'w, 's, (), With<DiscardNode>>,
);

/// A click on an item takes one, a full stack with Shift held or the middle button; one on a tab shows it. With a
/// stack picked, a click on an item or on the place for it makes the stack go for good, one at a time with the
/// secondary button; on that place with Shift held, all goes.
pub(super) fn click(
    mut click: On<'_, '_, PointerClick>,
    (cells, tabs, discards): Parts<'_, '_>,
    screens: Query<'_, '_, Entity, With<ScreenRoot>>,
    fields: Query<'_, '_, Entity, With<FindField>>,
    mirror: Option<Res<'_, InventoryMirror>>,
    items: Option<Res<'_, Items>>,
    keys: Option<Res<'_, ButtonInput<KeyCode>>>,
    mut listing: ResMut<'_, Listing>,
    mut picked: ResMut<'_, Picked>,
    mut requests: MessageWriter<'_, ScreenRequest>,
    mut commands: Commands<'_, '_>,
) {
    let (cell, tab) = (cells.get(click.entity).ok(), tabs.get(click.entity).ok());
    let discard = discards.contains(click.entity);
    if cell.is_none() && tab.is_none() && !discard {
        return;
    }
    click.propagate(false);
    if let Some(tab) = tab {
        let tab = listing.tab_at(tab).map(|(place, _)| place);
        if let Some(tab) = tab.filter(|_| click.button == PointerButton::Primary) {
            listing.show(tab);
            for field in &fields {
                show_text(&mut commands, field, String::new());
            }
        }
        return;
    }
    let shift = shifted(keys.as_deref());
    let revision = (mirror.as_deref()).and_then(|mirror| mirror.revision_of(Container::Player));
    if let (Some(mirror), Ok(screen), true) = (mirror, screens.single(), picked.is_some()) {
        let secondary = match click.button {
            PointerButton::Primary => false,
            PointerButton::Secondary => true,
            PointerButton::Middle => return,
        };
        let gone = picked.discarded(&mirror, screen, secondary);
        requests.write_batch(gone.map(ScreenRequest::Slot));
        return;
    }
    if discard {
        if let Some(revision) = revision
            && shift
            && click.button == PointerButton::Primary
        {
            requests.write(ScreenRequest::Slot(SlotAction::DiscardAll { revision }));
        }
        return;
    }
    let full = match click.button {
        PointerButton::Primary => shift,
        PointerButton::Secondary => return,
        PointerButton::Middle => true,
    };
    let item = cell.and_then(|cell| listing.at(cell));
    let wanted = item
        .zip(items)
        .zip(revision)
        .and_then(|((item, items), revision)| take(&items.0, item, full, None, revision));
    requests.write_batch(wanted.map(ScreenRequest::Slot));
}

/// The item the primary button was pressed on, while it is held.
#[derive(Resource, Default, Debug)]
pub(super) struct Carried(Option<ItemTypeId>);

/// Follows an item dragged with the primary button: let go over a slot, a full stack of it is put there. Over the
/// item itself, it is a click.
pub(super) fn drag(
    buttons: Option<Res<'_, ButtonInput<MouseButton>>>,
    screens: Query<'_, '_, &ScreenRoot>,
    cells: Query<'_, '_, (&ItemNode, &Hovered)>,
    slots: Query<'_, '_, (&SlotNode, &Hovered)>,
    mirror: Option<Res<'_, InventoryMirror>>,
    items: Option<Res<'_, Items>>,
    (listing, picked): (Res<'_, Listing>, Res<'_, Picked>),
    mut carried: ResMut<'_, Carried>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    let (Some(buttons), Some(mirror), Some(items), Ok(screen)) =
        (buttons, mirror, items, screens.single())
    else {
        carried.0 = None;
        return;
    };
    if buttons.just_pressed(MouseButton::Left) {
        // With a stack in hand, a press here only clicks.
        let mut over = cells.iter().filter(|(_, hovered)| hovered.get());
        carried.0 =
            (over.next().filter(|_| !picked.is_some())).and_then(|(cell, _)| listing.at(cell));
    }
    if buttons.pressed(MouseButton::Left) {
        return;
    }
    let Some(item) = carried.0.take() else {
        return;
    };
    let over = slots.iter().find(|(_, hovered)| hovered.get());
    let to = over.and_then(|(node, _)| inventory_slot(screen, node, &mirror));
    // The server gives new items to the player's own slots alone.
    let to = to.filter(|to| to.container == Container::Player);
    let wanted = to
        .zip(mirror.revision_of(Container::Player))
        .and_then(|(to, revision)| take(&items.0, item, true, Some(to), revision));
    requests.write_batch(wanted.map(ScreenRequest::Slot));
}

/// The keys of the block bar put a full stack of the item under the pointer in their place.
pub(super) fn take_with_key(
    actions: Actions<'_, '_>,
    cells: Query<'_, '_, (&ItemNode, &Hovered)>,
    mirror: Option<Res<'_, InventoryMirror>>,
    items: Option<Res<'_, Items>>,
    listing: Res<'_, Listing>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    let mut over = cells.iter().filter(|(_, hovered)| hovered.get());
    let over = over.next().and_then(|(cell, _)| listing.at(cell));
    let revision = mirror.and_then(|mirror| mirror.revision_of(Container::Player));
    let (Some(item), Some(items), Some(revision)) = (over, items, revision) else {
        return;
    };
    let pressed = (0..)
        .zip(action::SLOTS)
        .find(|(_, slot)| actions.just_pressed(slot));
    let wanted = pressed.and_then(|(slot, _)| {
        let container = Container::Player;
        let to = Some(SlotRef { container, slot });
        take(&items.0, item, true, to, revision)
    });
    requests.write_batch(wanted.map(ScreenRequest::Slot));
}

/// What the tooltip reads of the catalogue.
#[derive(SystemParam)]
pub(super) struct CatalogueNames<'w, 's> {
    listing: Res<'w, Listing>,
    cells: Query<'w, 's, &'static ItemNode>,
    tabs: Query<'w, 's, &'static CatalogueTab>,
    discards: Query<'w, 's, (), With<DiscardNode>>,
}

impl CatalogueNames<'_, '_> {
    /// Whether `node` is a place of the catalogue.
    pub(super) fn is_part(&self, node: Entity) -> bool {
        self.cells.contains(node) || self.tabs.contains(node) || self.discards.contains(node)
    }

    /// The item in the place `node`.
    pub(super) fn item_of(&self, node: Entity) -> Option<ItemTypeId> {
        self.listing.at(self.cells.get(node).ok()?)
    }

    /// What is read of a tab, or of the place where a stack goes for good.
    pub(super) fn name_of(&self, node: Entity, texts: &Texts) -> Option<String> {
        if self.discards.contains(node) {
            return Some(texts.get("mossholm.catalogue.discard"));
        }
        let (_, tab) = self.listing.tab_at(self.tabs.get(node).ok()?)?;
        Some(tab_name(texts, tab))
    }
}

#[cfg(test)]
mod tests;
