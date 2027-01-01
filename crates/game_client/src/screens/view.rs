//! A look as `bevy_ui` nodes, and what keeps them in step with the screen's state.

use std::ops::Range;
use std::sync::Arc;

use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, Button};
use bevy::window::PrimaryWindow;
use game_content::screens::{
    Click, Direction, Element, ElementKind, Flow, Layout, SCREEN_SLOT_SIDE, SCREEN_TEXT_SIZE,
    Screen, SlotLook, input_text_key,
};
use game_sim::Items;

use super::asked::Said;
use super::book::{BookBar, RecipeNode, RecipesNode, SearchField, SearchHint, TabNode};
use super::catalogue::{
    CatalogueBar, CatalogueNode, CatalogueTab, DiscardNode, FindField, FindHint, ItemNode, TabsNode,
};
use super::figure::Figure;
use super::inputs::{Gives, ScreenChoice, ScreenInput, choice_of};
use super::keys::OneStop;
use super::lists::{self, RowIcon};
use super::made::MadeNode;
use super::room::{self, Adapts, Aside, CANVAS};
use super::rows::{InRow, RowAt};
use super::shelf::{FieldLook, search_field};
use super::state::{ScreenOp, ScreenState};
use super::tip::item_name;
use super::{PictureSource, ScreenAction, ScreenRoot};
use crate::texts::Texts;
use crate::ui::button::{ButtonPictures, UiButton};
use crate::ui::cycler::cycler;
use crate::ui::escape::EscapePresses;
use crate::ui::fit::Covering;
use crate::ui::look::{
    behind_words, colour, framed, image, length, node, of_words, opened, picture, revealed,
    text_colour, word_shadow,
};
use crate::ui::origin;
use crate::ui::rich::{self, Worded};
use crate::ui::scale::text_size;
use crate::ui::scroll;
use crate::ui::search;
use crate::ui::text_field::FieldHint;
use crate::ui::theme::UiTheme;
use crate::{ClientPhase, player::camera::release_cursor};

/// Every node of a look: what decides whether it is shown and usable.
#[derive(Component, Debug)]
pub(super) struct ViewElement {
    root: Entity,
    /// The row of a list it is in.
    row: Option<RowAt>,
    pub(super) name: Option<String>,
    initially: bool,
    visible_if: Option<String>,
    enabled_if: Option<String>,
    /// The action it asks for that commits the player: usable while there is an offer.
    commits: Option<String>,
    /// It chooses its row: usable while that may be chosen.
    chooses: bool,
    /// It empties the search of that list: usable while something is typed.
    clears: Option<u8>,
    /// What the room makes of it.
    aside: Aside,
}

impl ViewElement {
    /// Whether it is of the screen of that root.
    pub(super) fn is_of(&self, root: Entity) -> bool {
        self.root == root
    }

    /// Takes what a new room makes of it.
    pub(super) fn put_aside(&mut self, aside: Aside) {
        self.aside = aside;
    }

    fn is_shown(&self, state: &ScreenState) -> bool {
        let named = self.name.as_deref().and_then(|name| state.shown(name));
        named.unwrap_or(self.initially)
            && (self.visible_if.as_deref()).is_none_or(|flag| state.flag_in(self.row, flag))
            && !self.aside.holds(state)
    }

    fn is_usable(&self, state: &ScreenState) -> bool {
        (self.enabled_if.as_deref()).is_none_or(|flag| state.flag_in(self.row, flag))
            && (self.commits.as_deref()).is_none_or(|action| state.asked.is_ready(action))
            && (self.row.filter(|_| self.chooses)).is_none_or(|row| state.lists.allows(row))
            && (self.clears).is_none_or(|list| !state.lists.typed(list).is_empty())
    }
}

/// A text that follows a value.
#[derive(Component, Debug)]
pub(super) struct ViewText {
    root: Entity,
    row: Option<RowAt>,
    value: String,
}

/// On a text of the language files: the values that stand in it.
#[derive(Component, Debug)]
pub(super) struct ViewWords {
    root: Entity,
    row: Option<RowAt>,
    with: Vec<String>,
}

/// The window over a texture that reveals as much of it as a number says.
#[derive(Component, Debug)]
pub(super) struct FillWindow {
    root: Entity,
    row: Option<RowAt>,
    value: String,
    toward: Direction,
}

/// A button of a look.
#[derive(Component, Debug)]
pub(super) struct ScreenButton {
    root: Entity,
    row: Option<RowAt>,
    on_click: Vec<Click>,
}

/// One slot of a group.
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub struct SlotNode {
    pub group: String,
    pub index: u16,
}

/// How a slot looks: its element's look over the screen's.
#[derive(Component, Debug)]
pub(crate) struct SlotStyle(pub SlotLook);

/// A slot's node and colours as `style` says, at `node`'s place, one look pixel `scale` of the
/// window's: a screen's slot and one drawn over the game are built the same.
pub(crate) fn slot_node(
    theme: &UiTheme,
    scale: f32,
    mut node: Node,
    style: &SlotLook,
) -> (Node, BackgroundColor, BorderColor) {
    let px = |pixels: u16| Val::Px(f32::from(pixels) * scale);
    let side = px(style.side.unwrap_or(SCREEN_SLOT_SIDE));
    if node.width == Val::Auto {
        node.width = side;
    }
    if node.height == Val::Auto {
        node.height = side;
    }
    node.border = UiRect::all(px(style.border_width.unwrap_or(1)));
    let background = colour(style.background.as_deref(), theme.field);
    let border = colour(style.border.as_deref(), theme.button_border_color);
    (node, BackgroundColor(background), BorderColor::all(border))
}

/// Lays `node` out as a grid of slots `columns` wide, `gap` apart: as wide as that many, unless
/// the look said how wide.
pub(crate) fn slot_grid(node: &mut Node, columns: u16, gap: u16, scale: f32, style: &SlotLook) {
    node.flex_wrap = FlexWrap::Wrap;
    if node.width == Val::Auto {
        let side = style.side.unwrap_or(SCREEN_SLOT_SIDE);
        let gaps = gap.saturating_mul(columns.saturating_sub(1));
        let width = side.saturating_mul(columns).saturating_add(gaps);
        node.width = Val::Px(f32::from(width) * scale);
    }
}

/// How wide a search is that says nothing of it, in look pixels.
const SEARCH_WIDTH: f32 = 96.0;

/// Between the border of a search and its letters, on each side and over them, in look pixels.
const SEARCH_INSIDE: (f32, f32) = (2.0, 1.0);

/// What a look needs to become nodes.
#[derive(Clone, Copy)]
pub(super) struct Skin<'a> {
    theme: &'a UiTheme,
    texts: &'a Texts,
    /// Absent in headless apps: the textures are then empty handles.
    server: Option<&'a AssetServer>,
    screen: &'a Screen,
    /// The pack the screen is of, whose textures a bare name means.
    pack: &'a str,
    /// Where its textures are read from ([`PictureSource`]).
    source: &'a str,
    scale: f32,
    root: Entity,
    /// What its inputs show.
    state: &'a ScreenState,
    open: &'a ScreenRoot,
    /// The row of a list whose elements are built.
    row: Option<RowAt>,
}

impl<'a> Skin<'a> {
    /// That of the screen `open`, whose root and state are given.
    pub(super) fn new(
        (root, open, state): (Entity, &'a ScreenRoot, &'a ScreenState),
        theme: &'a UiTheme,
        texts: &'a Texts,
        server: Option<&'a AssetServer>,
    ) -> Self {
        Self {
            theme,
            texts,
            server,
            screen: &open.screen,
            pack: open.id.split_once(':').map_or("", |(pack, _)| pack),
            source: &open.source,
            scale: open.scale,
            root,
            state,
            open,
            row: None,
        }
    }

    /// The same, for what is in `row`.
    pub(super) fn of_row(self, row: RowAt) -> Self {
        Self {
            row: Some(row),
            ..self
        }
    }
}

impl Skin<'_> {
    fn image(&self, texture: &str) -> Handle<Image> {
        image(self.server, self.source, self.pack, texture)
    }

    /// `texture` over a node, stretched, or nine-sliced with a border of `slice` texture pixels.
    fn picture(&self, texture: &str, slice: Option<u16>) -> ImageNode {
        picture(self.image(texture), slice, self.scale)
    }

    /// A slot's node and look, at `node`'s place: what it is, `is` says.
    fn slot<B: Bundle>(&self, node: Node, is: B, style: SlotLook) -> impl Bundle + use<B> {
        let (node, background, border) = slot_node(self.theme, self.scale, node, &style);
        (
            node,
            is,
            SlotStyle(style),
            Hovered::default(),
            TabIndex(0),
            background,
            border,
        )
    }

    /// One slot for each of `places`, `is` saying what it is.
    fn slots<B: Bundle>(
        &self,
        parent: &mut ChildSpawnerCommands<'_>,
        own: Option<&SlotLook>,
        places: Range<u16>,
        is: impl Fn(u16) -> B,
    ) {
        let style = self.slot_look(own);
        let first = places.start;
        for place in places {
            let mut entity = parent.spawn(self.slot(Node::default(), is(place), style.clone()));
            if let Some(texture) = &style.image {
                entity.insert(self.picture(texture, None));
            }
            if place == first {
                let slot = entity.id();
                let rows = parent.target_entity();
                parent.commands_mut().entity(rows).insert(OneStop(slot));
            } else {
                entity.insert(TabIndex(-1));
            }
        }
    }

    /// The bar beside rows of places, `is` saying of which, that says which rows show.
    fn bar(&self, parent: &mut ChildSpawnerCommands<'_>, is: impl Component, color: Option<&str>) {
        parent.spawn((
            is,
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(100.0),
                width: Val::Px(self.scale),
                margin: UiRect::left(Val::Px(self.scale)),
                ..default()
            },
            BackgroundColor(colour(color, self.theme.button_border_color)),
        ));
    }

    /// The look of a slot whose element says `own`.
    fn slot_look(&self, own: Option<&SlotLook>) -> SlotLook {
        let screen = self.screen.look.as_ref().map(|look| &look.slot);
        let screen = screen.cloned().unwrap_or_default();
        own.map_or_else(|| screen.clone(), |own| own.over(&screen))
    }

    /// The node of an element of this `kind` in the room there is now, as far as rules may change it.
    pub(super) fn laid(&self, kind: &ElementKind, layout: &Layout) -> Node {
        let room = self.open.room;
        let ruled = (!layout.responsive.is_empty()).then(|| layout.in_room(room.x, room.y).0);
        let layout = ruled.as_ref().unwrap_or(layout);
        let mut node = node(layout, self.scale);
        match kind {
            ElementKind::Text { .. } => of_words(&mut node),
            ElementKind::List { .. } if layout.direction == Some(Flow::Row) => {
                node.flex_wrap = FlexWrap::Wrap;
            }
            ElementKind::List { .. } => node.flex_direction = FlexDirection::Column,
            _ => {}
        }
        node
    }

    /// `element` and those inside it, under `parent`: its node.
    pub(super) fn spawn(&self, parent: &mut ChildSpawnerCommands<'_>, element: &Element) -> Entity {
        let mut node = self.laid(&element.kind, &element.layout);
        match &element.kind {
            ElementKind::Scroll => node = self.scrolling(node, element),
            // The field is over all of it, and so gives it no size.
            ElementKind::TextField { size, .. } => {
                let line = f32::from(size.unwrap_or(SCREEN_TEXT_SIZE)) * 1.25;
                let over = search_inside(element).1;
                if node.width == Val::Auto {
                    node.width = px(SEARCH_WIDTH * self.scale);
                }
                if node.height == Val::Auto {
                    node.height = px((line + 2.0 * (over + 1.0)) * self.scale);
                }
            }
            _ => {}
        }
        if let ElementKind::SlotGrid { columns, slot, .. }
        | ElementKind::Recipes { columns, slot, .. }
        | ElementKind::RecipeTabs { columns, slot, .. }
        | ElementKind::Catalogue { columns, slot, .. }
        | ElementKind::CatalogueTabs { columns, slot, .. } = &element.kind
        {
            let columns = *columns;
            let style = self.slot_look(slot.as_ref());
            slot_grid(&mut node, columns, element.layout.gap, self.scale, &style);
        }
        let frame = framed((element, false), self.theme, &mut node, self.scale);
        let view = ViewElement {
            root: self.root,
            row: self.row,
            name: element.name.clone(),
            initially: element.visible,
            visible_if: element.visible_if.clone(),
            enabled_if: element.enabled_if.clone(),
            commits: self.commits(element),
            chooses: self.row.is_some() && chooses(element),
            clears: self.clears(element),
            aside: Aside::of(&element.layout, self.open.room),
        };
        // A row is built while the screen is used: what it shows and what takes the keyboard in it is right at once.
        let usable = view.is_shown(self.state) && view.is_usable(self.state);
        if self.row.is_some() && !view.is_shown(self.state) {
            node.display = Display::None;
        }
        let mut entity = match &element.kind {
            ElementKind::Slot { group, index, slot } => {
                let style = self.slot_look(slot.as_ref());
                let picture = style.image.clone();
                let is = SlotNode {
                    group: group.clone(),
                    index: *index,
                };
                let mut entity = parent.spawn((self.slot(node, is, style), view));
                own_stop(&mut entity);
                if let Some(texture) = picture {
                    entity.insert(self.picture(&texture, None));
                }
                entity
            }
            ElementKind::Made { slot } => {
                let style = self.slot_look(slot.as_ref());
                let picture = style.image.clone();
                let mut entity = parent.spawn((self.slot(node, MadeNode, style), view));
                own_stop(&mut entity);
                if let Some(texture) = picture {
                    entity.insert(self.picture(&texture, None));
                }
                entity
            }
            ElementKind::Discard { slot } => {
                let style = self.slot_look(slot.as_ref());
                let picture = style.image.clone();
                let mut entity = parent.spawn((self.slot(node, DiscardNode, style), view));
                own_stop(&mut entity);
                if let Some(texture) = picture {
                    entity.insert(self.picture(&texture, None));
                }
                entity
            }
            _ => parent.spawn((node, view)),
        };
        origin::note(&mut entity, element);
        if let Some(adapts) = Adapts::of(element) {
            entity.insert(adapts);
        }
        if let Some(frame) = frame {
            frame.paint(&mut entity);
        }
        if let Some(texture) = &element.image {
            entity.insert(self.picture(texture, element.slice));
        }
        match &element.kind {
            ElementKind::Text {
                text,
                value,
                with,
                size,
                color,
                shadow,
            } => {
                if let Some(shadow) = shadow {
                    entity.insert(word_shadow(shadow, self.theme, self.scale));
                }
                let color = text_colour(color.as_deref(), self.theme, self.theme.text);
                let size = f32::from(size.unwrap_or(SCREEN_TEXT_SIZE));
                let font = TextFont {
                    font_size: text_size(size * self.scale),
                    ..default()
                };
                let words = match text {
                    Some(key) if with.is_empty() => self.texts.rich(key, &[]),
                    Some(key) => {
                        // What stands in it comes as the screen's state is written, in this frame.
                        let args = Vec::new();
                        let key = key.clone();
                        entity.insert((
                            Worded { key, args },
                            ViewWords {
                                root: self.root,
                                row: self.row,
                                with: with.clone(),
                            },
                        ));
                        Vec::new()
                    }
                    None => Vec::new(),
                };
                rich::write(&mut entity, words, (&font, color), self.theme);
                entity.insert((font, TextColor(color)));
                if let Some(value) = value {
                    entity.insert(ViewText {
                        root: self.root,
                        row: self.row,
                        value: value.clone(),
                    });
                }
            }
            ElementKind::Button {
                on_click, textures, ..
            } => {
                let name = element.name.clone().or_else(|| {
                    on_click.iter().find_map(|click| match click {
                        Click::Action(action) => Some(action.clone()),
                        Click::Do(does) => Some(does.clone()),
                        Click::Show(_) | Click::Hide(_) | Click::Toggle(_) => None,
                    })
                });
                let name = match self.row {
                    Some(row) => lists::button_name(self.screen, row),
                    None => format!("screen:{}", name.unwrap_or_default()),
                };
                entity.insert((
                    Button,
                    Hovered::default(),
                    UiButton { name },
                    ScreenButton {
                        root: self.root,
                        row: self.row,
                        on_click: on_click.clone(),
                    },
                ));
                if let Some(textures) = textures {
                    entity.insert((
                        self.picture(&textures.normal, element.slice),
                        ButtonPictures::new(textures, |name| self.image(name)),
                    ));
                } else {
                    // Coloured by the kit's buttons (`ui::button`).
                    entity.insert(BackgroundColor(self.theme.button));
                }
                let waits = self.row.is_some() && !usable;
                if waits {
                    entity.insert(InteractionDisabled);
                }
                entity.insert(TabIndex(if waits { -1 } else { 0 }));
                if let Some(list) = self.clears(element) {
                    search::clears(&mut entity, list, self.state.lists.typed(list));
                }
            }
            ElementKind::Dropdown { of } | ElementKind::Radio { of } => {
                self.input(&mut entity, element, of);
                return entity.id();
            }
            ElementKind::Scroll => {
                self.scroll(&mut entity, element);
                return entity.id();
            }
            ElementKind::List { of } => {
                lists::show(&mut entity, (self.root, self.open, self.state), of, element);
                return entity.id();
            }
            ElementKind::Icon { of, .. } => {
                if let (Some(row), Some(column)) = (self.row, of) {
                    entity.insert(RowIcon {
                        root: self.root,
                        row,
                        column: column.clone(),
                        slice: element.slice,
                    });
                }
            }
            ElementKind::Recipes { veil, .. } => {
                entity.insert((
                    RecipesNode {
                        veil: colour(veil.as_deref(), self.theme.backdrop),
                    },
                    Hovered::default(),
                ));
            }
            ElementKind::Catalogue { .. } => {
                entity.insert((CatalogueNode, Hovered::default()));
            }
            ElementKind::CatalogueTabs { .. } => {
                entity.insert((TabsNode, Hovered::default()));
            }
            ElementKind::Panel
            | ElementKind::Image { .. }
            | ElementKind::Slot { .. }
            | ElementKind::Made { .. }
            | ElementKind::SlotGrid { .. }
            | ElementKind::RecipeSearch { .. }
            | ElementKind::RecipeTabs { .. }
            | ElementKind::CatalogueSearch { .. }
            | ElementKind::Discard { .. }
            | ElementKind::Figure { .. }
            | ElementKind::TextField { .. }
            | ElementKind::Cycler { .. }
            // A menu's (refused in a screen's look).
            | ElementKind::Preview { .. }
            | ElementKind::GameName { .. }
            | ElementKind::Notice { .. }
            | ElementKind::Version { .. }
            | ElementKind::Status { .. }
            | ElementKind::Progress { .. }
            | ElementKind::Switch { .. }
            | ElementKind::Popup
            | ElementKind::Actions
            | ElementKind::Tabs { .. }
            | ElementKind::Setting { .. }
            | ElementKind::Template { .. }
            // A menu's, and no element of its own once the packs are read.
            | ElementKind::Component { .. }
            | ElementKind::Part { .. } => {}
        }
        entity.with_children(|inner| {
            self.inside(inner, element);
            for child in &element.children {
                self.spawn(inner, child);
            }
        });
        entity.id()
    }

    /// The node of a `Scroll`, which its column and its bar share.
    fn scrolling(&self, node: Node, element: &Element) -> Node {
        let node = Node {
            justify_content: JustifyContent::Default,
            align_items: AlignItems::Default,
            flex_direction: FlexDirection::Row,
            // Never as high as all that is in it.
            flex_basis: if element.layout.grow {
                px(0)
            } else {
                Val::Auto
            },
            ..node
        };
        scroll::framing(node, self.theme)
    }

    /// The column that scrolls in `entity`, with the children of `element`, and its bar.
    fn scroll(&self, entity: &mut EntityCommands<'_>, element: &Element) {
        let rows = Node {
            row_gap: Val::Px(f32::from(element.layout.gap) * self.scale),
            min_width: px(0),
            // As wide as it is, unless the look centres them.
            align_items: if element.layout.center {
                AlignItems::Center
            } else {
                AlignItems::Default
            },
            ..default()
        };
        entity.with_children(|frame| {
            let column = scroll::spawn_inside(frame, rows, (), self.theme);
            frame.commands().entity(column).with_children(|inner| {
                for child in &element.children {
                    self.spawn(inner, child);
                }
            });
        });
    }

    /// The action of `element` that commits the player, if it has one.
    fn commits(&self, element: &Element) -> Option<String> {
        let ElementKind::Button { on_click, .. } = &element.kind else {
            return None;
        };
        on_click.iter().find_map(|click| match click {
            Click::Action(action) if self.state.asked.commits(action) => Some(action.clone()),
            _ => None,
        })
    }

    /// The list whose search the button `element` empties, if it does.
    fn clears(&self, element: &Element) -> Option<u8> {
        let ElementKind::Button { on_click, .. } = &element.kind else {
            return None;
        };
        on_click.iter().find_map(|click| match click {
            Click::Do(does) => {
                let (list, _) = self.screen.definition.list(does.strip_suffix(".clear")?)?;
                Some(list)
            }
            _ => None,
        })
    }

    fn gives(&self, gives: Gives) -> ScreenInput {
        ScreenInput {
            root: self.root,
            gives,
        }
    }

    /// A search of letters `size` high, with so much room `inside`, as the theme has it, nothing typed in it.
    fn field_look(&self, size: Option<u16>, inside: (f32, f32)) -> FieldLook<'static> {
        FieldLook {
            typed: "",
            size: f32::from(size.unwrap_or(SCREEN_TEXT_SIZE)) * self.scale,
            pixel: self.scale,
            color: self.theme.text,
            background: self.theme.field,
            border: self.theme.button_border_color,
            inside: (inside.0 * self.scale, inside.1 * self.scale),
        }
    }

    /// Makes `entity` the widget of the input `of`, or of the order of a list, drawn by the looks.
    fn input(&self, entity: &mut EntityCommands<'_>, element: &Element, of: &str) {
        let definition = &self.screen.definition;
        let gives = match (definition.ordered(of), definition.input(of)) {
            (Some((list, _)), _) => Gives::Order(list),
            (None, Some((input, _))) => Gives::Input(input),
            (None, None) => return,
        };
        let radio = matches!(element.kind, ElementKind::Radio { .. });
        let Some(choice) = choice_of((gives, radio), self.open, self.state, self.texts) else {
            return;
        };
        entity.insert((
            self.gives(gives),
            ScreenChoice {
                element: Arc::new(element.clone()),
                pack: self.pack.to_owned(),
                source: self.source.to_owned(),
                scale: self.scale,
                choice,
            },
        ));
    }

    /// The nodes an element is made of, beside the look's own children.
    fn inside(&self, parent: &mut ChildSpawnerCommands<'_>, element: &Element) {
        match &element.kind {
            ElementKind::Image {
                texture,
                fill,
                fit,
                focus,
                tint,
            } => {
                let mut picture = self.picture(texture, element.slice);
                picture.color = text_colour(tint.as_deref(), self.theme, picture.color);
                let Some(fill) = fill else {
                    let mut drawn = parent.spawn((covering(), picture));
                    if let Some(cut) = Covering::of(*fit, *focus) {
                        drawn.insert(cut);
                    }
                    return;
                };
                let (window, full) = revealed(
                    fill.toward,
                    length(element.layout.width, self.scale),
                    length(element.layout.height, self.scale),
                );
                parent.spawn((
                    window,
                    FillWindow {
                        root: self.root,
                        row: self.row,
                        value: fill.value.clone(),
                        toward: fill.toward,
                    },
                    children![(full, picture)],
                ));
            }
            ElementKind::Figure { turn } => {
                parent.spawn((covering(), Figure::turned(*turn)));
            }
            ElementKind::SlotGrid {
                group,
                first,
                count,
                slot,
                ..
            } => {
                let size = self
                    .screen
                    .definition
                    .slots
                    .iter()
                    .find(|found| found.name == *group)
                    .map_or(0, |found| found.count);
                let end = count.map_or(size, |count| first.saturating_add(count));
                self.slots(parent, slot.as_ref(), *first..end.min(size), |index| {
                    let group = group.clone();
                    SlotNode { group, index }
                });
            }
            ElementKind::Recipes {
                columns,
                rows,
                slot,
                bar,
                ..
            } => {
                let places = 0..columns.saturating_mul(*rows);
                self.slots(parent, slot.as_ref(), places, RecipeNode);
                self.bar(parent, BookBar, bar.as_deref());
            }
            ElementKind::Catalogue {
                columns,
                rows,
                slot,
                bar,
            } => {
                let places = 0..columns.saturating_mul(*rows);
                self.slots(parent, slot.as_ref(), places, ItemNode);
                self.bar(parent, CatalogueBar, bar.as_deref());
            }
            ElementKind::CatalogueTabs {
                columns,
                rows,
                slot,
            } => {
                let places = 0..columns.saturating_mul(*rows);
                self.slots(parent, slot.as_ref(), places, CatalogueTab);
            }
            ElementKind::RecipeTabs {
                columns,
                rows,
                slot,
            } => {
                let places = 0..columns.saturating_mul(*rows);
                self.slots(parent, slot.as_ref(), places, TabNode);
            }
            ElementKind::RecipeSearch {
                size,
                hint,
                color,
                background,
            }
            | ElementKind::CatalogueSearch {
                size,
                hint,
                color,
                background,
            } => {
                let look = FieldLook {
                    color: text_colour(color.as_deref(), self.theme, self.theme.text),
                    background: text_colour(background.as_deref(), self.theme, self.theme.field),
                    ..self.field_look(*size, SEARCH_INSIDE)
                };
                let hint = hint.as_ref().map(|key| self.texts.get(key));
                if matches!(element.kind, ElementKind::RecipeSearch { .. }) {
                    let is = (SearchField, |_| SearchHint);
                    search_field(parent, &look, hint, self.theme, is);
                } else {
                    search_field(parent, &look, hint, self.theme, (FindField, |_| FindHint));
                }
            }
            ElementKind::TextField { of, size, hint } => {
                let Some((list, _)) = self.screen.definition.searched(of) else {
                    return;
                };
                let typed = self.state.lists.typed(list);
                let mut look = FieldLook {
                    typed,
                    ..self.field_look(*size, search_inside(element))
                };
                // The look's own box is under it.
                if element.frame.is_some() || element.image.is_some() {
                    (look.background, look.border) = (Color::NONE, Color::NONE);
                }
                let hint = hint.as_ref().map(|key| self.texts.get(key));
                let is = self.gives(Gives::Search(list));
                let field = search_field(parent, &look, hint, self.theme, (is, FieldHint));
                search::searches(&mut parent.commands().entity(field), list, typed);
            }
            ElementKind::Cycler { of } => {
                let Some((list, _)) = self.screen.definition.ordered(of) else {
                    return;
                };
                let order = Gives::Order(list);
                if let Some(is) = choice_of((order, false), self.open, self.state, self.texts) {
                    let drawn = cycler(&is.name, is.choices, is.selected, self.theme);
                    parent.spawn((drawn, self.gives(order)));
                }
            }
            ElementKind::Panel
            | ElementKind::Text { .. }
            | ElementKind::Button { .. }
            | ElementKind::Slot { .. }
            | ElementKind::Made { .. }
            | ElementKind::Discard { .. }
            | ElementKind::Icon { .. }
            // Built with their nodes.
            | ElementKind::Scroll
            | ElementKind::List { .. }
            // A menu's (refused in a screen's look).
            | ElementKind::Preview { .. }
            | ElementKind::GameName { .. }
            | ElementKind::Notice { .. }
            | ElementKind::Version { .. }
            | ElementKind::Status { .. }
            | ElementKind::Progress { .. }
            | ElementKind::Switch { .. }
            | ElementKind::Dropdown { .. }
            | ElementKind::Radio { .. }
            | ElementKind::Popup
            | ElementKind::Actions
            | ElementKind::Tabs { .. }
            | ElementKind::Setting { .. }
            | ElementKind::Template { .. }
            // A menu's, and no element of its own once the packs are read.
            | ElementKind::Component { .. }
            | ElementKind::Part { .. } => {}
        }
    }
}

/// Whether a click on `element` chooses the row it is in.
fn chooses(element: &Element) -> bool {
    matches!(&element.kind, ElementKind::Button { on_click, .. }
        if on_click.iter().any(|click| matches!(click, Click::Do(_))))
}

/// Between the border of the search `element` and its letters, as [`SEARCH_INSIDE`].
fn search_inside(element: &Element) -> (f32, f32) {
    match element.layout.padding {
        0 => SEARCH_INSIDE,
        padding => (f32::from(padding), f32::from(padding)),
    }
}

/// A slot that is in no rows is a stop of Tab by itself.
fn own_stop(slot: &mut EntityCommands<'_>) {
    let own = slot.id();
    slot.insert(OneStop(own));
}

/// A node over the whole of its parent.
pub(super) fn covering() -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::ZERO,
        top: Val::ZERO,
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..default()
    }
}

/// Opens `screen` (`id` is `pack:name`) in place of the one that may be open, its state changed
/// by `ops`.
pub(super) fn open(
    commands: &mut Commands<'_, '_>,
    id: String,
    screen: Arc<Screen>,
    ops: Vec<ScreenOp>,
) {
    // One command each: a second open of the same frame sees the first one's screen.
    commands.run_system_cached_with(spawn_screen, (id, screen, ops));
}

fn spawn_screen(
    In((id, screen, ops)): In<(String, Arc<Screen>, Vec<ScreenOp>)>,
    mut commands: Commands<'_, '_>,
    open: Query<'_, '_, Entity, With<ScreenRoot>>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    source: Option<Res<'_, PictureSource>>,
    interface: Option<Res<'_, UiScale>>,
) {
    for root in &open {
        commands.entity(root).despawn();
    }
    if screen.look.is_none() {
        warn!("screen {id} has no look");
        return;
    }
    let mut state = ScreenState::new(&screen);
    for op in ops {
        if let Err(error) = state.apply(op) {
            warn!("screen {id}: {error}");
        }
    }
    let interface = interface.map_or(1.0, |scale| scale.0);
    let (scale, room) = windows
        .single()
        .map_or((1.0, CANVAS), |window| room::now(window, interface));
    let root = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(behind_words(
                colour(
                    screen
                        .look
                        .as_ref()
                        .and_then(|look| look.backdrop.as_deref()),
                    theme.backdrop,
                ),
                &theme,
            )),
            EscapePresses::Screen,
            TabGroup::default(),
            DespawnOnExit(ClientPhase::InGame),
            state.clone(),
        ))
        .id();
    let source = source.map_or_else(String::new, |source| source.0.clone());
    let open = ScreenRoot {
        id,
        screen,
        scale,
        room,
        source,
    };
    build(
        &mut commands,
        (root, &state),
        &open,
        &theme,
        &texts,
        server.as_deref(),
    );
    commands.entity(root).insert(open);
    commands.run_system_cached(release_cursor);
}

/// The look's nodes under `root`.
fn build(
    commands: &mut Commands<'_, '_>,
    (root, state): (Entity, &ScreenState),
    open: &ScreenRoot,
    theme: &UiTheme,
    texts: &Texts,
    server: Option<&AssetServer>,
) {
    let Some(look) = &open.screen.look else {
        return;
    };
    let skin = Skin::new((root, open, state), theme, texts, server);
    commands.entity(root).with_children(|parent| {
        skin.spawn(parent, &look.root);
    });
}

/// Builds the nodes again when the window's size, or the interface's, changes the scale, or the language changes; the
/// state stays, and what is in sight of its lists.
pub(super) fn rescale(
    mut commands: Commands<'_, '_>,
    mut roots: Query<'_, '_, (Entity, &mut ScreenRoot, &ScreenState)>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
    interface: Option<Res<'_, UiScale>>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let (scale, room) = room::now(window, interface.map_or(1.0, |scale| scale.0));
    for (root, mut open, state) in &mut roots {
        if open.scale == scale && !texts.is_changed() {
            continue;
        }
        open.scale = scale;
        open.room = room;
        commands.queue(move |world: &mut World| lists::leave(world, root));
        commands.entity(root).despawn_related::<Children>();
        build(
            &mut commands,
            (root, state),
            &open,
            &theme,
            &texts,
            server.as_deref(),
        );
        commands.queue(move |world: &mut World| lists::come_back(world, root));
    }
}

/// Writes each open screen's state into its nodes: what is shown and usable, the texts and the
/// fills. Every frame, writing only what differs: a screen has a few hundred nodes at most, and the rows of its lists, which
/// are more, are looked at when they are new or the state changed.
pub(super) fn sync(
    screens: Query<'_, '_, (&ScreenRoot, Ref<'_, ScreenState>)>,
    words: Res<'_, Texts>,
    items: Option<Res<'_, Items>>,
    mut elements: Query<
        '_,
        '_,
        (
            Entity,
            Ref<'_, ViewElement>,
            &mut Node,
            Has<InteractionDisabled>,
        ),
        Without<FillWindow>,
    >,
    mut texts: Query<'_, '_, (Ref<'_, ViewText>, &mut Text)>,
    mut sentences: Query<'_, '_, (Ref<'_, ViewWords>, &mut Worded)>,
    mut fills: Query<'_, '_, (Ref<'_, FillWindow>, &mut Node), Without<ViewElement>>,
    mut commands: Commands<'_, '_>,
) {
    let rests = |row: Option<RowAt>, state: &Ref<'_, ScreenState>, is_new: bool| {
        row.is_some() && !is_new && !state.is_changed()
    };
    for (entity, element, mut node, disabled) in &mut elements {
        let Ok((_, state)) = screens.get(element.root) else {
            continue;
        };
        // New, or in another room.
        if rests(element.row, &state, element.is_changed()) {
            continue;
        }
        let shown = element.is_shown(&state);
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
        let usable = element.is_usable(&state);
        if usable && disabled {
            commands.entity(entity).remove::<InteractionDisabled>();
        } else if !usable && !disabled {
            commands.entity(entity).insert(InteractionDisabled);
        }
    }
    for (follows, mut text) in &mut texts {
        let Ok((root, state)) = screens.get(follows.root) else {
            continue;
        };
        if rests(follows.row, &state, follows.is_added()) {
            continue;
        }
        let said = |said: Said<'_>| match said {
            Said::Of(input, word) => words.get(&input_text_key(&root.id, input, &word)),
            Said::Engine(key) => words.get(key),
            Said::Nothing => String::new(),
        };
        let of_row = (follows.row).and_then(|row| state.lists.says(row, &follows.value));
        text.set_if_neq(Text::new(match of_row {
            Some(InRow::Words(words)) => words,
            Some(InRow::Why(why)) => said(why),
            Some(InRow::Item(item)) => (items.as_ref())
                .and_then(|items| items.get(item))
                .map_or_else(String::new, |item| item_name(&words, &item.name)),
            None => match state.lists.found(&follows.value) {
                Some((found, all)) => words.say("mossholm.screen.found", &[&found, &all]),
                None => (state.asked.said(&follows.value))
                    .map_or_else(|| state.text(&follows.value), said),
            },
        }));
    }
    for (follows, mut sentence) in &mut sentences {
        let Ok((_, state)) = screens.get(follows.root) else {
            continue;
        };
        if rests(follows.row, &state, follows.is_added()) {
            continue;
        }
        let word = |name: &String| {
            let Some(row) = follows.row else {
                return state.text(name);
            };
            if let Some(item) = state.lists.item(row, name) {
                // By its id: the text says whether its name or its picture goes there.
                let item = items.as_ref().and_then(|items| items.get(item));
                return item.map_or_else(String::new, |item| item.name.clone());
            }
            match state.lists.says(row, name) {
                Some(InRow::Words(words)) => words,
                _ => state.text(name),
            }
        };
        let args: Vec<String> = follows.with.iter().map(word).collect();
        if sentence.args != args {
            sentence.args = args;
        }
    }
    for (window, mut node) in &mut fills {
        let Ok((_, state)) = screens.get(window.root) else {
            continue;
        };
        if rests(window.row, &state, window.is_added()) {
            continue;
        }
        let of_row = (window.row).and_then(|row| state.lists.fraction(row, &window.value));
        let part = of_row.unwrap_or_else(|| state.fraction(&window.value));
        let (width, height) = opened(window.toward, part);
        if node.width != width || node.height != height {
            node.width = width;
            node.height = height;
        }
    }
}

/// A click on a button of a look: what changes the screen is applied at once, what asks the
/// server is a [`ScreenAction`].
pub(super) fn click(
    activate: On<'_, '_, Activate>,
    buttons: Query<'_, '_, (&ScreenButton, Has<InteractionDisabled>)>,
    mut screens: Query<'_, '_, &mut ScreenState>,
    mut actions: MessageWriter<'_, ScreenAction>,
) {
    // A disabled button never acts, whoever triggered its `Activate`.
    let Ok((button, false)) = buttons.get(activate.entity) else {
        return;
    };
    let Ok(mut state) = screens.get_mut(button.root) else {
        return;
    };
    for click in &button.on_click {
        let op = match click {
            Click::Action(action) => {
                let offer = state.asked.press(action);
                // One that commits the player, with nothing to commit it to now.
                if offer.is_none() && state.asked.commits(action) {
                    continue;
                }
                actions.write(ScreenAction {
                    screen: button.root,
                    action: action.clone(),
                    offer,
                });
                continue;
            }
            Click::Show(name) => ScreenOp::Show(name.clone()),
            Click::Hide(name) => ScreenOp::Hide(name.clone()),
            Click::Toggle(name) => ScreenOp::Toggle(name.clone()),
            // In a row, it chooses it. Elsewhere, how a list is seen: `ui::search` empties what is typed.
            Click::Do(does) => {
                if let Some(row) = button.row {
                    state.choose_row(row);
                } else {
                    state.lists.turn(does);
                }
                continue;
            }
        };
        if let Err(error) = state.apply(op) {
            warn!("{error}");
        }
    }
}

/// Escape presses the screen's root (`ui::escape`): it closes.
pub(super) fn close(
    activate: On<'_, '_, Activate>,
    screens: Query<'_, '_, (), With<ScreenRoot>>,
    mut commands: Commands<'_, '_>,
) {
    if screens.contains(activate.entity) {
        commands.entity(activate.entity).despawn();
    }
}
