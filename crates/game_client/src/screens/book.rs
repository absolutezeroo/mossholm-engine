//! The recipe book (ADR 0092): the recipes that the open screen's grid makes, in the look's `Recipes`,
//! `RecipeSearch` and `RecipeTabs`. It only shows and asks: a click asks the server to lay a recipe in the
//! grid (`SlotAction::FillGrid`), which pays for it with what it knows the player holds.
//!
//! What the player has the ingredients of comes first, as things stood when the list was made: it is made
//! again when the tab or the words change, never while things are being made, or a recipe would move
//! from under the pointer. What is lacking is veiled at once.
//!
//! Under the pointer a recipe says why it is not to be had: what the player lacks, a tool that is worn out,
//! or another recipe that the grid makes of the same things. Words typed find the recipes of the other
//! places too, last, each with where it is made.

use std::collections::BTreeMap;

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollPixelsPerLine};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui_widgets::TextInput;
use game_content::items::ItemRegistry;
use game_content::recipes::{Grid, Laid, Recipe, RecipeTable};
use game_content::screens::SlotGroup;
use game_protocol::SlotAction;
use game_sim::{Items, Recipes};
use game_voxel::ItemTypeId;

use super::ScreenRoot;
use super::made::{Answer, MadeNow, laid};
use super::slots::{ItemIcons, Shown, SlotContent, WantedIcons, draw_stack, wipe};
use super::tip::{in_words, item_name};
use super::view::{SlotNode, SlotStyle, covering};
use crate::net::inventory::{InventoryMirror, ScreenRequest};
use crate::texts::Texts;
use crate::ui::look::colour;
use crate::ui::text_field::show_text;
use crate::ui::theme::UiTheme;

/// The most characters typed in the search.
const MAX_SEARCH: usize = 64;
/// The most rows one turn of the wheel goes through.
const MAX_ROWS_A_TURN: f32 = 16.0;
/// The most lines of what a recipe takes, under its name.
const MAX_LINES: usize = 9;

/// The node of a look's `Recipes`.
#[derive(Component, Debug)]
pub(super) struct RecipesNode {
    /// Laid over what the player lacks something for, and over what is not in the grid yet.
    pub(super) veil: Color,
}

/// One place of those the recipes are shown in, from the first.
#[derive(Component, Debug)]
pub(super) struct RecipeNode(pub(super) u16);

/// One place of the groups', from the first.
#[derive(Component, Debug)]
pub(super) struct TabNode(pub(super) u16);

/// The bar that says which rows are shown.
#[derive(Component, Debug)]
pub(super) struct BookBar;

/// Where the player types a part of a name.
#[derive(Component, Debug)]
pub(super) struct SearchField;

/// The words shown there while nothing is typed.
#[derive(Component, Debug)]
pub(super) struct SearchHint;

/// What the recipe under the pointer would have in an empty slot of the grid.
#[derive(Component, Debug)]
pub(super) struct Ghost;

/// What the book of the open screen shows; as made anew while no screen has one.
#[derive(Resource, Default, Debug)]
pub(super) struct Book {
    screen: Option<Entity>,
    /// How many columns and rows of recipes are shown.
    shown: (usize, usize),
    /// Every recipe, in the order of their names.
    entries: Vec<Entry>,
    /// All of them, then each group; empty when no recipe is in one.
    tabs: Vec<Tab>,
    tab: usize,
    /// What is typed in the search.
    typed: String,
    /// Those of the tab and of the search, by their places in `entries`.
    listed: Vec<usize>,
    /// To be listed again.
    stale: bool,
    /// The first row shown.
    first: usize,
    /// The part of a row the wheel turned, not shown yet.
    turned: f32,
}

#[derive(Debug)]
struct Entry {
    recipe: u16,
    item: ItemTypeId,
    /// What the player reads of that item, in lower case.
    name: String,
    group: Option<String>,
    /// The name of the place that makes it, when the grid does not.
    elsewhere: Option<String>,
}

#[derive(Debug)]
struct Tab {
    /// `None` for all the recipes.
    group: Option<String>,
    name: String,
    item: Option<ItemTypeId>,
}

/// What the player holds, in the grid too.
#[derive(Default)]
struct Held {
    /// How many of each item.
    counts: HashMap<ItemTypeId, u32>,
    /// Of those, the tools with no use left.
    worn: HashMap<ItemTypeId, u32>,
    /// And the ones that lost some, those included.
    used: HashMap<ItemTypeId, u32>,
}

/// One thing laid for a recipe.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Pick {
    place: usize,
    item: ItemTypeId,
    count: u16,
    /// Whether it is laid to be mended: one that lost some of its uses.
    mended: bool,
    lacks: Option<Lack>,
}

/// Why the player cannot lay a thing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Lack {
    /// There are not enough of it.
    Some,
    /// It is a tool with no use left.
    Worn,
    /// It has all its uses: there is nothing to mend.
    Whole,
}

fn in_list(list: &HashMap<ItemTypeId, u32>, item: &ItemTypeId) -> u32 {
    list.get(item).copied().unwrap_or(0)
}

impl Held {
    fn of(mirror: Option<&InventoryMirror>, items: &ItemRegistry) -> Self {
        let mut held = Self::default();
        for (_, stack) in mirror.into_iter().flat_map(InventoryMirror::iter) {
            let worn = (items.get(stack.kind)).is_some_and(|item| item.is_worn_out(stack.wear));
            let lists = [
                Some(&mut held.counts),
                worn.then_some(&mut held.worn),
                (stack.wear > 0).then_some(&mut held.used),
            ];
            for list in lists.into_iter().flatten() {
                let count: &mut u32 = list.entry(stack.kind).or_default();
                *count = count.saturating_add(u32::from(stack.count.get()));
            }
        }
        held
    }

    /// What goes in each place of a grid of `count` places in `columns` for `recipe`: of the items a place
    /// accepts, the one the player has the most of, else the first. The places that accept the fewest are
    /// served first. An idea of what the server will do, which knows more of the stacks.
    fn picks(&self, recipe: &Recipe, (columns, count): (usize, usize)) -> Vec<Pick> {
        let places = recipe.places_in(columns, count).unwrap_or_default();
        let mut wanted: Vec<_> = places
            .into_iter()
            .filter_map(|(place, wanted)| Some((place, recipe.ingredients.get(wanted)?)))
            .collect();
        wanted.sort_by_key(|(_, wanted)| wanted.items.len());
        let mut used: HashMap<ItemTypeId, u32> = HashMap::default();
        let picks = wanted.into_iter().filter_map(|(place, wanted)| {
            let left = |item: &ItemTypeId| {
                let held = in_list(&self.counts, item).saturating_sub(in_list(&used, item));
                // One that is worn out serves only where the thing itself is taken.
                if wanted.wears > 0 {
                    held.saturating_sub(in_list(&self.worn, item))
                } else if wanted.mends > 0 {
                    held.min(in_list(&self.used, item))
                } else {
                    held
                }
            };
            let enough = |item: &&ItemTypeId| left(item) >= u32::from(wanted.count);
            let most = wanted
                .items
                .iter()
                .filter(enough)
                .max_by_key(|&item| left(item));
            let worn = (wanted.items.iter())
                .find(|item| wanted.wears > 0 && in_list(&self.worn, item) > 0);
            let whole = (wanted.items.iter())
                .find(|item| wanted.mends > 0 && in_list(&self.counts, item) > 0);
            let lacks = match (most, worn, whole) {
                (Some(_), ..) => None,
                (None, Some(_), _) => Some(Lack::Worn),
                (None, None, Some(_)) => Some(Lack::Whole),
                (None, None, None) => Some(Lack::Some),
            };
            let item = *most.or(worn).or(whole).or(wanted.items.first())?;
            *used.entry(item).or_default() += u32::from(wanted.count);
            Some(Pick {
                place,
                item,
                count: wanted.count,
                mended: wanted.mends > 0,
                lacks,
            })
        });
        picks.collect()
    }

    fn pays(&self, recipe: &Recipe, grid: (usize, usize)) -> bool {
        let picks = self.picks(recipe, grid);
        !picks.is_empty() && picks.iter().all(|pick| pick.lacks.is_none())
    }
}

/// The recipe that `grid` makes of `picks` in the place of `recipe`, if it is another: one grid may fit two.
fn made_instead(
    recipe: u16,
    picks: &[Pick],
    grid: &SlotGroup,
    recipes: &RecipeTable,
    items: &ItemRegistry,
) -> Option<u16> {
    let (columns, count) = size(grid);
    let mut places = vec![None; count];
    for pick in picks {
        *places.get_mut(pick.place)? = Some(Laid {
            item: pick.item,
            count: pick.count,
            uses: items.get(pick.item)?.uses(),
            worn: pick.mended,
        });
    }
    let places = &places;
    let (made, _) = recipes.made_in(&recipes.kinds_of(grid), Grid { columns, places })?;
    (made != recipe).then_some(made)
}

/// The columns and the places of the grid `grid`.
fn size(grid: &SlotGroup) -> (usize, usize) {
    (usize::from(grid.columns), usize::from(grid.count))
}

impl Book {
    /// The recipes, from the first, and whether `grid` makes each; the tab and what is typed stay.
    fn fill(
        &mut self,
        grid: &SlotGroup,
        recipes: &RecipeTable,
        items: &ItemRegistry,
        texts: &Texts,
    ) {
        let kinds = recipes.kinds_of(grid);
        let mut groups: BTreeMap<&str, Tab> = BTreeMap::new();
        self.entries.clear();
        for (number, recipe) in (0..=u16::MAX).zip(recipes.recipes()) {
            let here = recipe.at.iter().any(|kind| kinds.contains(kind));
            let here = here && recipe.has_room_in(grid);
            let Some((item, given)) =
                (recipe.gives.first()).and_then(|&(item, _)| Some((item, items.get(item)?)))
            else {
                continue;
            };
            let elsewhere = (!here).then(|| place_name(texts, recipe, recipes, items));
            if let Some(group) = recipe.group.as_deref().filter(|_| here) {
                groups.entry(group).or_insert_with(|| Tab {
                    group: Some(group.to_owned()),
                    name: group_name(texts, &recipe.name, group),
                    item: Some(item),
                });
            }
            self.entries.push(Entry {
                recipe: number,
                item,
                name: item_name(texts, &given.name).to_lowercase(),
                group: recipe.group.clone(),
                elsewhere,
            });
        }
        self.tabs.clear();
        if !groups.is_empty() {
            let mut icons = kinds
                .iter()
                .filter_map(|&kind| recipes.kinds().get(usize::from(kind))?.icon);
            self.tabs.push(Tab {
                group: None,
                name: texts.get("mossholm.recipes.all"),
                item: icons.next(),
            });
            self.tabs.extend(groups.into_values());
        }
        if self.tab >= self.tabs.len() {
            self.tab = 0;
        }
        self.stale = true;
    }

    /// Lists the recipes of the tab whose name has every word typed, what the player can pay for first; those
    /// made elsewhere last, and only when something is typed.
    fn list(&mut self, recipes: &RecipeTable, held: &Held, grid: (usize, usize)) {
        let group = self.tabs.get(self.tab).and_then(|tab| tab.group.as_ref());
        let typed = self.typed.to_lowercase();
        let entries = self.entries.iter().enumerate().filter(|(_, entry)| {
            (entry.elsewhere.is_none() || !typed.trim().is_empty())
                && (group.is_none() || entry.group.as_ref() == group)
                && typed
                    .split_whitespace()
                    .all(|word| entry.name.contains(word))
        });
        let mut listed: Vec<(bool, bool, usize)> = entries
            .map(|(place, entry)| {
                let recipe = recipes.get(entry.recipe);
                let elsewhere = entry.elsewhere.is_some();
                let pays = || recipe.is_some_and(|recipe| held.pays(recipe, grid));
                (elsewhere, elsewhere || !pays(), place)
            })
            .collect();
        listed.sort_unstable();
        self.listed = listed.into_iter().map(|(.., place)| place).collect();
        self.first = 0;
        self.turned = 0.0;
        self.stale = false;
    }

    /// The rows there are, and the last that may be the first shown.
    fn rows(&self) -> (usize, usize) {
        let rows = self.listed.len().div_ceil(self.shown.0.max(1));
        (rows, rows.saturating_sub(self.shown.1))
    }

    /// Goes `lines` rows down, up when negative.
    fn scroll(&mut self, lines: f32) {
        self.turned = (self.turned + lines).clamp(-MAX_ROWS_A_TURN, MAX_ROWS_A_TURN);
        let (_, last) = self.rows();
        while self.turned >= 1.0 {
            self.turned -= 1.0;
            self.first = self.first.saturating_add(1).min(last);
        }
        while self.turned <= -1.0 {
            self.turned += 1.0;
            self.first = self.first.saturating_sub(1);
        }
    }

    /// What is shown in the place `node`.
    fn at(&self, node: &RecipeNode) -> Option<&Entry> {
        let place = (self.first * self.shown.0).checked_add(usize::from(node.0))?;
        self.entries.get(*self.listed.get(place)?)
    }

    fn tab_at(&self, node: &TabNode) -> Option<(usize, &Tab)> {
        let place = usize::from(node.0);
        Some((place, self.tabs.get(place)?))
    }
}

/// What the player reads of `group`, whose first recipe is `recipe` (`pack:path`).
fn group_name(texts: &Texts, recipe: &str, group: &str) -> String {
    let pack = recipe.split_once(':').map_or("", |(pack, _)| pack);
    texts
        .find(&format!("{pack}.recipe_group.{group}"))
        .unwrap_or_else(|| in_words(group))
}

/// What the player reads of the place that makes `recipe`: the text `pack.recipe_kind.path` of its first kind,
/// else the name of the thing that stands for it, else the words of its path.
fn place_name(
    texts: &Texts,
    recipe: &Recipe,
    recipes: &RecipeTable,
    items: &ItemRegistry,
) -> String {
    let kind = recipe
        .at
        .first()
        .and_then(|&kind| recipes.kinds().get(usize::from(kind)));
    let Some(kind) = kind else {
        return String::new();
    };
    let (pack, path) = kind.name.split_once(':').unwrap_or(("", &kind.name));
    let icon = kind.icon.and_then(|icon| items.get(icon));
    (texts.find(&format!("{pack}.recipe_kind.{path}")))
        .or_else(|| Some(item_name(texts, &icon?.name)))
        .unwrap_or_else(|| in_words(path))
}

/// The field of a look's `RecipeSearch`, over the whole of its element. Its letters are `size` high, one look
/// pixel is `pixel`.
pub(super) fn search_field(
    parent: &mut ChildSpawnerCommands<'_>,
    (size, pixel): (f32, f32),
    (color, background): (Color, Color),
    hint: Option<String>,
    theme: &UiTheme,
) {
    let font = TextFont {
        font_size: FontSize::Px(size),
        ..default()
    };
    parent.spawn((
        SearchField,
        TextInput,
        // Without it a click would not give it the focus (`looks`, the menus' fields).
        TabIndex(0),
        EditableText {
            max_characters: Some(MAX_SEARCH),
            ..EditableText::new("")
        },
        TextCursorStyle::default(),
        Node {
            border: UiRect::all(Val::Px(pixel)),
            padding: UiRect::axes(Val::Px(2.0 * pixel), Val::Px(pixel)),
            ..covering()
        },
        font.clone(),
        TextColor(color),
        BackgroundColor(background),
        BorderColor::all(theme.button_border_color),
    ));
    if let Some(hint) = hint {
        parent.spawn((
            SearchHint,
            Pickable::IGNORE,
            Text::new(hint),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(3.0 * pixel),
                top: Val::Px(2.0 * pixel),
                ..default()
            },
            font,
            TextColor(theme.faint_text),
        ));
    }
}

/// Keeps the book in step with the open screen, what is typed and the wheel.
pub(super) fn follow(
    screens: Query<'_, '_, (Entity, &ScreenRoot)>,
    lists: Query<'_, '_, &Hovered, With<RecipesNode>>,
    fields: Query<'_, '_, (Entity, Ref<'_, SearchField>, &EditableText)>,
    (scroll, pixels_per_line): (
        Option<Res<'_, AccumulatedMouseScroll>>,
        Option<Res<'_, MouseScrollPixelsPerLine>>,
    ),
    mirror: Option<Res<'_, InventoryMirror>>,
    (recipes, items): (Option<Res<'_, Recipes>>, Option<Res<'_, Items>>),
    texts: Res<'_, Texts>,
    mut book: ResMut<'_, Book>,
    mut commands: Commands<'_, '_>,
) {
    let open = screens.single().ok().zip(lists.single().ok());
    let open = open.and_then(|((root, screen), over)| {
        let shown = shown_by(screen)?;
        Some((root, screen.screen.definition.grid()?, shown, over.get()))
    });
    let (Some((root, grid, shown, over)), Some(recipes), Some(items)) = (open, recipes, items)
    else {
        if book.screen.is_some() {
            *book = Book::default();
        }
        return;
    };
    let new = book.screen != Some(root);
    if new {
        *book = Book {
            screen: Some(root),
            shown,
            ..default()
        };
    }
    if new || recipes.is_changed() || items.is_changed() || texts.is_changed() {
        book.fill(grid, &recipes.0, &items.0, &texts);
    }
    if let Ok((entity, field, text)) = fields.single() {
        if field.is_added() && !book.typed.is_empty() {
            // The nodes were built again, for another size of the window.
            show_text(&mut commands, entity, book.typed.clone());
        } else {
            let typed = text.value().to_string();
            if typed != book.typed {
                book.typed = typed;
                book.stale = true;
            }
        }
    }
    if book.stale {
        book.list(
            &recipes.0,
            &Held::of(mirror.as_deref(), &items.0),
            size(grid),
        );
    }
    let lines = scroll
        .zip(pixels_per_line)
        .map_or(0.0, |(scroll, pixels)| scroll.to_lines(&pixels).delta.y);
    if over && lines != 0.0 {
        // The wheel turned towards the player goes down.
        book.scroll(-lines);
    }
}

/// How many columns and rows of recipes the look of `screen` shows.
fn shown_by(screen: &ScreenRoot) -> Option<(usize, usize)> {
    use game_content::screens::{Element, ElementKind};
    fn find(element: &Element) -> Option<(usize, usize)> {
        if let ElementKind::Recipes { columns, rows, .. } = element.kind {
            return Some((usize::from(columns), usize::from(rows)));
        }
        element.children.iter().find_map(find)
    }
    find(&screen.screen.look.as_ref()?.root)
}

/// What the nodes of the book show besides the stacks.
type Marks<'w, 's> = (
    Query<'w, 's, &'static mut Node, (With<BookBar>, Without<SearchHint>)>,
    Query<'w, 's, &'static mut Node, (With<SearchHint>, Without<BookBar>)>,
);

/// Draws the recipes of the rows shown, veiled where the player lacks something.
pub(super) fn draw(
    screens: Query<'_, '_, &ScreenRoot>,
    lists: Query<'_, '_, &RecipesNode>,
    cells: Query<'_, '_, (Entity, Ref<'_, RecipeNode>, &SlotStyle, Option<&Children>)>,
    drawn: Query<'_, '_, (), With<SlotContent>>,
    (mut bars, mut hints): Marks<'_, '_>,
    (book, mirror): (Res<'_, Book>, Option<Res<'_, InventoryMirror>>),
    (recipes, items): (Option<Res<'_, Recipes>>, Option<Res<'_, Items>>),
    icons: Res<'_, ItemIcons>,
    theme: Res<'_, UiTheme>,
    mut wanted: ResMut<'_, WantedIcons>,
    mut commands: Commands<'_, '_>,
) {
    let (Ok(screen), Ok(list)) = (screens.single(), lists.single()) else {
        return;
    };
    let (rows, last) = book.rows();
    for mut bar in &mut bars {
        let (top, height) = (part(book.first, rows), part(book.shown.1, rows));
        let display = if last > 0 {
            Display::Flex
        } else {
            Display::None
        };
        if (bar.top, bar.height, bar.display) != (top, height, display) {
            (bar.top, bar.height, bar.display) = (top, height, display);
        }
    }
    for mut hint in &mut hints {
        let display = if book.typed.is_empty() {
            Display::Flex
        } else {
            Display::None
        };
        if hint.display != display {
            hint.display = display;
        }
    }
    let changed = book.is_changed()
        || icons.is_changed()
        || mirror.as_ref().is_some_and(DetectChanges::is_changed);
    if !changed && !cells.iter().any(|(_, cell, ..)| cell.is_added()) {
        return;
    }
    let (Some(recipes), Some(items), Some(grid)) =
        (recipes, items, screen.screen.definition.grid())
    else {
        return;
    };
    let held = Held::of(mirror.as_deref(), &items.0);
    for (entity, cell, SlotStyle(style), children) in &cells {
        wipe(children, &drawn, &mut commands);
        let Some(entry) = book.at(&cell) else {
            continue;
        };
        let (Some(recipe), Some(item)) = (recipes.0.get(entry.recipe), items.0.get(entry.item))
        else {
            continue;
        };
        wanted.add(entry.item);
        let shown = Shown {
            name: &item.name,
            count: recipe.gives.first().map_or(1, |&(_, count)| count),
            icon: icons.0.get(&entry.item).and_then(Option::as_ref),
            left: None,
            cooldown: None,
        };
        let lacking = entry.elsewhere.is_some() || !held.pays(recipe, size(grid));
        commands.entity(entity).with_children(|cell| {
            draw_stack(cell, &shown, style, screen.scale, &theme);
            if lacking {
                cell.spawn((SlotContent, veil(list.veil)));
            }
        });
    }
}

/// `of` out of `whole`, of the height of what it is in.
fn part(of: usize, whole: usize) -> Val {
    let number = |of: usize| f32::from(u16::try_from(of).unwrap_or(u16::MAX));
    Val::Percent((100.0 * number(of) / number(whole).max(1.0)).min(100.0))
}

fn veil(color: Color) -> impl Bundle {
    (Pickable::IGNORE, covering(), BackgroundColor(color))
}

/// A place of the groups' as it is drawn again.
type TabParts<'a> = (
    Entity,
    Ref<'a, TabNode>,
    &'a SlotStyle,
    &'a mut Node,
    Option<&'a Children>,
);

/// Draws the groups, the one shown marked; a place without one is not there.
pub(super) fn draw_tabs(
    screens: Query<'_, '_, &ScreenRoot>,
    mut nodes: Query<'_, '_, TabParts<'_>>,
    drawn: Query<'_, '_, (), With<SlotContent>>,
    book: Res<'_, Book>,
    icons: Res<'_, ItemIcons>,
    theme: Res<'_, UiTheme>,
    mut wanted: ResMut<'_, WantedIcons>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(screen) = screens.single() else {
        return;
    };
    let changed = book.is_changed() || icons.is_changed();
    for (entity, node, SlotStyle(style), mut at, children) in &mut nodes {
        if !changed && !node.is_added() {
            continue;
        }
        wipe(children, &drawn, &mut commands);
        let tab = book.tab_at(&node);
        at.display = if tab.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        let Some((place, tab)) = tab else {
            continue;
        };
        let border = if place == book.tab {
            colour(style.picked.as_deref(), theme.text)
        } else {
            colour(style.border.as_deref(), theme.button_border_color)
        };
        commands.entity(entity).insert(BorderColor::all(border));
        if let Some(item) = tab.item {
            wanted.add(item);
        }
        let icon = tab.item.and_then(|item| icons.0.get(&item));
        let shown = Shown {
            name: &tab.name,
            count: 1,
            icon: icon.and_then(Option::as_ref),
            left: None,
            cooldown: None,
        };
        commands.entity(entity).with_children(|node| {
            draw_stack(node, &shown, style, screen.scale, &theme);
        });
    }
}

/// Shows in the empty slots of the grid how the recipe under the pointer is laid.
pub(super) fn ghosts(
    screens: Query<'_, '_, &ScreenRoot>,
    lists: Query<'_, '_, &RecipesNode>,
    cells: Query<'_, '_, (&RecipeNode, &Hovered)>,
    slots: Query<'_, '_, (Entity, &SlotNode, &SlotStyle)>,
    ghosts: Query<'_, '_, Entity, With<Ghost>>,
    (book, mirror): (Res<'_, Book>, Option<Res<'_, InventoryMirror>>),
    (recipes, items): (Option<Res<'_, Recipes>>, Option<Res<'_, Items>>),
    icons: Res<'_, ItemIcons>,
    theme: Res<'_, UiTheme>,
    mut wanted: ResMut<'_, WantedIcons>,
    mut last: Local<'_, Option<u16>>,
    mut commands: Commands<'_, '_>,
) {
    let mut over = cells.iter().filter(|(_, hovered)| hovered.get());
    let over = over.next().and_then(|(cell, _)| book.at(cell));
    let over = over.map(|entry| entry.recipe);
    let changed = icons.is_changed() || mirror.as_ref().is_some_and(DetectChanges::is_changed);
    if *last == over && (over.is_none() || !changed) {
        return;
    }
    *last = over;
    for ghost in &ghosts {
        commands.entity(ghost).try_despawn();
    }
    let (Some(recipe), Some(mirror), Some(recipes), Some(items)) = (over, mirror, recipes, items)
    else {
        return;
    };
    let (Ok(screen), Ok(list), Some(recipe)) =
        (screens.single(), lists.single(), recipes.0.get(recipe))
    else {
        return;
    };
    let Some(grid) = screen.screen.definition.grid() else {
        return;
    };
    for pick in Held::of(Some(&mirror), &items.0).picks(recipe, size(grid)) {
        let mut at = slots.iter().filter(|(_, slot, _)| {
            slot.group == grid.name && usize::from(slot.index) == pick.place
        });
        let (Some((slot, _, SlotStyle(style))), None) = (at.next(), laid(&mirror, pick.place))
        else {
            continue;
        };
        wanted.add(pick.item);
        let shown = Shown {
            name: items
                .0
                .get(pick.item)
                .map_or("?", |item| item.name.as_str()),
            count: pick.count,
            icon: icons.0.get(&pick.item).and_then(Option::as_ref),
            left: None,
            cooldown: None,
        };
        commands.entity(slot).with_children(|slot| {
            // Apart from what the slot holds, which is drawn again on its own.
            let ghost = (Ghost, Pickable::IGNORE, covering());
            slot.spawn(ghost).with_children(|ghost| {
                draw_stack(ghost, &shown, style, screen.scale, &theme);
                ghost.spawn(veil(list.veil));
            });
        });
    }
}

/// A click on a recipe lays it in the grid, once more when it lies there, as many times as can be with Shift
/// held; one on a group shows its recipes.
pub(super) fn click(
    mut click: On<'_, '_, PointerClick>,
    cells: Query<'_, '_, &RecipeNode>,
    tabs: Query<'_, '_, &TabNode>,
    now: Res<'_, MadeNow>,
    keys: Option<Res<'_, ButtonInput<KeyCode>>>,
    mut book: ResMut<'_, Book>,
    mut answer: ResMut<'_, Answer>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    let (cell, tab) = (cells.get(click.entity).ok(), tabs.get(click.entity).ok());
    if cell.is_none() && tab.is_none() {
        return;
    }
    click.propagate(false);
    if click.button != PointerButton::Primary {
        return;
    }
    let tab = tab.and_then(|tab| Some(book.tab_at(tab)?.0));
    if let Some(tab) = tab.filter(|tab| *tab != book.tab) {
        book.tab = tab;
        book.stale = true;
    }
    let entry = cell.and_then(|cell| book.at(cell));
    let Some(recipe) = entry.filter(|entry| entry.elsewhere.is_none()) else {
        return;
    };
    let recipe = recipe.recipe;
    // The screen's own modifier, as for its slots.
    let all = keys.is_some_and(|keys| keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    let there = now.0.filter(|made| made.recipe == recipe);
    let times = if all {
        u16::MAX
    } else {
        there.map_or(1, |made| made.times.saturating_add(1))
    };
    // A grid that is filled is not answered: what was said of the click before no longer holds.
    answer.0 = None;
    requests.write(ScreenRequest::Slot(SlotAction::FillGrid { recipe, times }));
}

/// What `picks` are in all, one line for each item, and what the player lacks of it.
fn lines(picks: &[Pick]) -> Vec<(ItemTypeId, u32, Option<Lack>)> {
    let mut lines: Vec<(ItemTypeId, u32, Option<Lack>)> = Vec::new();
    for pick in picks {
        let count = u32::from(pick.count);
        match lines.iter_mut().find(|(item, ..)| *item == pick.item) {
            Some((_, so_far, lacks)) => {
                *so_far += count;
                *lacks = lacks.or(pick.lacks);
            }
            None => lines.push((pick.item, count, pick.lacks)),
        }
    }
    lines
}

/// What the name shown under the pointer reads of the book.
#[derive(SystemParam)]
pub(super) struct BookNames<'w, 's> {
    book: Res<'w, Book>,
    recipes: Option<Res<'w, Recipes>>,
    screens: Query<'w, 's, &'static ScreenRoot>,
    cells: Query<'w, 's, &'static RecipeNode>,
    tabs: Query<'w, 's, &'static TabNode>,
}

impl BookNames<'_, '_> {
    /// Whether `node` is a place of the book.
    pub(super) fn is_part(&self, node: Entity) -> bool {
        self.cells.contains(node) || self.tabs.contains(node)
    }

    /// The recipe in the place `node`.
    pub(super) fn recipe_of(&self, node: Entity) -> Option<u16> {
        Some(self.book.at(self.cells.get(node).ok()?)?.recipe)
    }

    /// What the recipe `recipe` gives first, and how many of it.
    pub(super) fn given(&self, recipe: u16) -> Option<(ItemTypeId, u16)> {
        let recipe = self.recipes.as_ref()?.0.get(recipe)?;
        recipe.gives.first().copied()
    }

    /// The name of what is in the place `node`; under a recipe's, what it takes and why it is not to be had.
    pub(super) fn name_of(
        &self,
        node: Entity,
        items: &ItemRegistry,
        texts: &Texts,
        mirror: Option<&InventoryMirror>,
    ) -> Option<String> {
        if let Ok(tab) = self.tabs.get(node) {
            return Some(self.book.tab_at(tab)?.1.name.clone());
        }
        let entry = self.book.at(self.cells.get(node).ok()?)?;
        let recipes = &self.recipes.as_ref()?.0;
        let recipe = recipes.get(entry.recipe)?;
        let grid = self.screens.single().ok()?.screen.definition.grid()?;
        let mut told = item_name(texts, &items.get(entry.item)?.name);
        if let Some(place) = &entry.elsewhere {
            told.push('\n');
            told.push_str(&texts.say("mossholm.recipes.elsewhere", &[place]));
            return Some(told);
        }
        let picks = Held::of(mirror, items).picks(recipe, size(grid));
        for (item, count, lacks) in lines(&picks).into_iter().take(MAX_LINES) {
            let name = item_name(texts, &items.get(item)?.name);
            let line = match lacks {
                None => format!("{count} {name}"),
                Some(Lack::Some) => texts.say("mossholm.recipes.lacking", &[&count, &name]),
                Some(Lack::Worn) => texts.say("mossholm.recipes.worn_out", &[&name]),
                Some(Lack::Whole) => texts.say("mossholm.recipes.not_worn", &[&name]),
            };
            told.push('\n');
            told.push_str(&line);
        }
        if let Some(made) = made_instead(entry.recipe, &picks, grid, recipes, items) {
            let &(item, _) = recipes.get(made)?.gives.first()?;
            let name = item_name(texts, &items.get(item)?.name);
            told.push('\n');
            told.push_str(&texts.say("mossholm.recipes.instead", &[&name]));
        }
        Some(told)
    }
}

#[cfg(test)]
mod tests;
