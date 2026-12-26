//! A look as `bevy_ui` nodes, and what keeps them in step with the screen's state.

use std::sync::Arc;

use bevy::image::{ImageLoaderSettings, ImageSampler};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::sprite::{BorderRect, TextureSlicer};
use bevy::ui::widget::NodeImageMode;
use bevy::ui::{InteractionDisabled, Pressed, VisualBox};
use bevy::ui_widgets::{Activate, Button};
use bevy::window::PrimaryWindow;
use game_content::screens::{
    Click, Direction, Element, ElementKind, Flow, Length, SCREEN_CANVAS, SCREEN_SLOT_SIDE,
    SCREEN_TEXT_SIZE, Screen, SlotLook,
};

use super::state::{ScreenOp, ScreenState};
use super::{ScreenAction, ScreenRoot};
use crate::menu::EscapePresses;
use crate::texts::Texts;
use crate::ui::button::UiButton;
use crate::ui::theme::UiTheme;
use crate::{ClientPhase, player::camera::release_cursor};

/// Every node of a look: what decides whether it is shown and usable.
#[derive(Component, Debug)]
pub(super) struct ViewElement {
    root: Entity,
    pub(super) name: Option<String>,
    initially: bool,
    visible_if: Option<String>,
    enabled_if: Option<String>,
}

/// A text that follows a value.
#[derive(Component, Debug)]
pub(super) struct ViewText {
    root: Entity,
    value: String,
}

/// The window over a texture that reveals as much of it as a number says.
#[derive(Component, Debug)]
pub(super) struct FillWindow {
    root: Entity,
    value: String,
    toward: Direction,
}

/// A button of a look.
#[derive(Component, Debug)]
pub(super) struct ScreenButton {
    root: Entity,
    on_click: Vec<Click>,
}

/// The textures of a button's states.
#[derive(Component, Debug)]
pub(super) struct ButtonPictures {
    normal: Handle<Image>,
    hover: Handle<Image>,
    pressed: Handle<Image>,
    disabled: Handle<Image>,
}

/// One slot of a group; its content comes with the items (roadmap I3).
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub struct SlotNode {
    pub group: String,
    pub index: u16,
}

/// How a slot looks: its element's look over the screen's.
#[derive(Component, Debug)]
pub(super) struct SlotStyle(pub SlotLook);

/// `hex` as a colour, `or` without it.
pub(super) fn colour(hex: Option<&str>, or: Color) -> Color {
    hex.and_then(|hex| Srgba::hex(hex).ok())
        .map_or(or, Color::from)
}

/// The largest whole number of window pixels a look pixel may take with the whole canvas in
/// the window, at least 1.
pub(super) fn scale_for(window: Vec2) -> f32 {
    let (width, height) = SCREEN_CANVAS;
    (window.x / f32::from(width))
        .min(window.y / f32::from(height))
        .floor()
        .max(1.0)
}

/// What a look needs to become nodes.
struct Skin<'a> {
    theme: &'a UiTheme,
    texts: &'a Texts,
    /// Absent in headless apps: the textures are then empty handles.
    server: Option<&'a AssetServer>,
    screen: &'a Screen,
    /// The pack the screen is of, whose textures a bare name means.
    pack: &'a str,
    scale: f32,
    root: Entity,
}

impl Skin<'_> {
    fn px(&self, pixels: u16) -> Val {
        Val::Px(f32::from(pixels) * self.scale)
    }

    fn length(&self, length: Option<Length>) -> Val {
        match length {
            Some(Length::Px(pixels)) => self.px(pixels),
            Some(Length::Percent(percent)) => Val::Percent(f32::from(percent)),
            None => Val::Auto,
        }
    }

    fn image(&self, texture: &str) -> Handle<Image> {
        let (pack, stem) = texture.split_once(':').unwrap_or((self.pack, texture));
        let path = format!("{pack}/assets/textures/gui/{stem}.png");
        self.server.map_or_else(Handle::default, |server| {
            // Pixel art: scaled without smoothing.
            server
                .load_builder()
                .with_settings(|settings: &mut ImageLoaderSettings| {
                    settings.sampler = ImageSampler::nearest();
                })
                .load(path)
        })
    }

    /// `texture` over a node, stretched, or nine-sliced with a border of `slice` texture pixels.
    fn picture(&self, texture: &str, slice: Option<u16>) -> ImageNode {
        let image_mode = slice.map_or(NodeImageMode::Stretch, |border| {
            NodeImageMode::Sliced(TextureSlicer {
                border: BorderRect::all(f32::from(border)),
                max_corner_scale: self.scale,
                ..default()
            })
        });
        ImageNode {
            image: self.image(texture),
            image_mode,
            // Over the whole element, its padding included: by default an image is drawn
            // inside the padding, under the content it is meant to frame.
            visual_box: VisualBox::BorderBox,
            ..default()
        }
    }

    fn node(&self, element: &Element) -> Node {
        let layout = &element.layout;
        let offset = |pixels: i16| Val::Px(f32::from(pixels) * self.scale);
        let (justify_content, align_items) = if layout.center {
            (JustifyContent::Center, AlignItems::Center)
        } else {
            (JustifyContent::Default, AlignItems::Start)
        };
        Node {
            position_type: if layout.at.is_some() {
                PositionType::Absolute
            } else {
                PositionType::Relative
            },
            left: layout.at.map_or(Val::Auto, |at| offset(at.x)),
            top: layout.at.map_or(Val::Auto, |at| offset(at.y)),
            width: self.length(layout.width),
            height: self.length(layout.height),
            flex_direction: match layout.direction {
                Some(Flow::Column) => FlexDirection::Column,
                Some(Flow::Row) | None => FlexDirection::Row,
            },
            column_gap: self.px(layout.gap),
            row_gap: self.px(layout.gap),
            padding: UiRect::all(self.px(layout.padding)),
            justify_content,
            align_items,
            flex_shrink: 0.0,
            ..default()
        }
    }

    /// A slot's node and look, at `node`'s place.
    fn slot(&self, mut node: Node, group: &str, index: u16, style: SlotLook) -> impl Bundle {
        let side = self.px(style.side.unwrap_or(SCREEN_SLOT_SIDE));
        if node.width == Val::Auto {
            node.width = side;
        }
        if node.height == Val::Auto {
            node.height = side;
        }
        node.border = UiRect::all(self.px(style.border_width.unwrap_or(1)));
        let background = colour(style.background.as_deref(), self.theme.field);
        let border = colour(style.border.as_deref(), self.theme.button_border_color);
        (
            node,
            SlotNode {
                group: group.to_owned(),
                index,
            },
            SlotStyle(style),
            BackgroundColor(background),
            BorderColor::all(border),
        )
    }

    /// The look of a slot whose element says `own`.
    fn slot_look(&self, own: Option<&SlotLook>) -> SlotLook {
        let screen = self.screen.look.as_ref().map(|look| &look.slot);
        let screen = screen.cloned().unwrap_or_default();
        own.map_or_else(|| screen.clone(), |own| own.over(&screen))
    }

    /// `element` and those inside it, under `parent`.
    fn spawn(&self, parent: &mut ChildSpawnerCommands<'_>, element: &Element) {
        let mut node = self.node(element);
        if let ElementKind::SlotGrid {
            columns, ref slot, ..
        } = element.kind
        {
            node.flex_wrap = FlexWrap::Wrap;
            if node.width == Val::Auto {
                let side = self.slot_look(slot.as_ref()).side;
                let side = side.unwrap_or(SCREEN_SLOT_SIDE);
                let gaps = element.layout.gap.saturating_mul(columns.saturating_sub(1));
                node.width = self.px(side.saturating_mul(columns).saturating_add(gaps));
            }
        }
        let view = ViewElement {
            root: self.root,
            name: element.name.clone(),
            initially: element.visible,
            visible_if: element.visible_if.clone(),
            enabled_if: element.enabled_if.clone(),
        };
        let mut entity = match &element.kind {
            ElementKind::Slot { group, index, slot } => {
                let style = self.slot_look(slot.as_ref());
                let picture = style.image.clone();
                let mut entity = parent.spawn((self.slot(node, group, *index, style), view));
                if let Some(texture) = picture {
                    entity.insert(self.picture(&texture, None));
                }
                entity
            }
            _ => parent.spawn((node, view)),
        };
        if let Some(texture) = &element.image {
            entity.insert(self.picture(texture, element.slice));
        }
        match &element.kind {
            ElementKind::Text {
                text,
                value,
                size,
                color,
            } => {
                let color = colour(color.as_deref(), self.theme.text);
                let size = f32::from(size.unwrap_or(SCREEN_TEXT_SIZE));
                let words = text.as_ref().map(|key| self.texts.get(key));
                entity.insert((
                    Text::new(words.unwrap_or_default()),
                    TextFont {
                        font_size: FontSize::Px(size * self.scale),
                        ..default()
                    },
                    TextColor(color),
                ));
                if let Some(value) = value {
                    entity.insert(ViewText {
                        root: self.root,
                        value: value.clone(),
                    });
                }
            }
            ElementKind::Button { on_click, textures } => {
                let name = element.name.clone().or_else(|| {
                    on_click.iter().find_map(|click| match click {
                        Click::Action(action) => Some(action.clone()),
                        Click::Show(_) | Click::Hide(_) | Click::Toggle(_) => None,
                    })
                });
                entity.insert((
                    Button,
                    Hovered::default(),
                    UiButton {
                        name: format!("screen:{}", name.unwrap_or_default()),
                    },
                    ScreenButton {
                        root: self.root,
                        on_click: on_click.clone(),
                    },
                ));
                if let Some(textures) = textures {
                    let of = |texture: &Option<String>| {
                        self.image(texture.as_deref().unwrap_or(&textures.normal))
                    };
                    entity.insert((
                        self.picture(&textures.normal, element.slice),
                        ButtonPictures {
                            normal: self.image(&textures.normal),
                            hover: of(&textures.hover),
                            pressed: of(&textures.pressed),
                            disabled: of(&textures.disabled),
                        },
                    ));
                } else {
                    // Coloured by the kit's buttons (`ui::button`).
                    entity.insert(BackgroundColor(self.theme.button));
                }
            }
            ElementKind::Panel
            | ElementKind::Image { .. }
            | ElementKind::Slot { .. }
            | ElementKind::SlotGrid { .. } => {}
        }
        entity.with_children(|inner| {
            self.inside(inner, element);
            for child in &element.children {
                self.spawn(inner, child);
            }
        });
    }

    /// The nodes an element is made of, beside the look's own children.
    fn inside(&self, parent: &mut ChildSpawnerCommands<'_>, element: &Element) {
        match &element.kind {
            ElementKind::Image { texture, fill } => {
                let picture = self.picture(texture, element.slice);
                let Some(fill) = fill else {
                    parent.spawn((covering(), picture));
                    return;
                };
                // The texture keeps the element's size and place while the window over it
                // opens from one side.
                let mut full = Node {
                    position_type: PositionType::Absolute,
                    width: self.length(element.layout.width),
                    height: self.length(element.layout.height),
                    ..default()
                };
                let mut window = Node {
                    position_type: PositionType::Absolute,
                    overflow: Overflow::clip(),
                    ..default()
                };
                for node in [&mut full, &mut window] {
                    match fill.toward {
                        Direction::Right | Direction::Down => {
                            node.left = Val::ZERO;
                            node.top = Val::ZERO;
                        }
                        Direction::Left => {
                            node.right = Val::ZERO;
                            node.top = Val::ZERO;
                        }
                        Direction::Up => {
                            node.left = Val::ZERO;
                            node.bottom = Val::ZERO;
                        }
                    }
                }
                parent.spawn((
                    window,
                    FillWindow {
                        root: self.root,
                        value: fill.value.clone(),
                        toward: fill.toward,
                    },
                    children![(full, picture)],
                ));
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
                let style = self.slot_look(slot.as_ref());
                for index in *first..end.min(size) {
                    let mut entity =
                        parent.spawn(self.slot(Node::default(), group, index, style.clone()));
                    if let Some(texture) = &style.image {
                        entity.insert(self.picture(texture, None));
                    }
                }
            }
            ElementKind::Panel
            | ElementKind::Text { .. }
            | ElementKind::Button { .. }
            | ElementKind::Slot { .. } => {}
        }
    }
}

/// A node over the whole of its parent.
fn covering() -> Node {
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
    let scale = windows
        .single()
        .map_or(1.0, |window| scale_for(window.size()));
    let root = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(colour(
                screen
                    .look
                    .as_ref()
                    .and_then(|look| look.backdrop.as_deref()),
                theme.backdrop,
            )),
            EscapePresses::Screen,
            DespawnOnExit(ClientPhase::InGame),
            state,
        ))
        .id();
    let open = ScreenRoot { id, screen, scale };
    build(
        &mut commands,
        root,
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
    root: Entity,
    open: &ScreenRoot,
    theme: &UiTheme,
    texts: &Texts,
    server: Option<&AssetServer>,
) {
    let Some(look) = &open.screen.look else {
        return;
    };
    let skin = Skin {
        theme,
        texts,
        server,
        screen: &open.screen,
        pack: open.id.split_once(':').map_or("", |(pack, _)| pack),
        scale: open.scale,
        root,
    };
    commands
        .entity(root)
        .with_children(|parent| skin.spawn(parent, &look.root));
}

/// Builds the nodes again when the window's size changes the scale, or the language changes; the
/// state stays.
pub(super) fn rescale(
    mut commands: Commands<'_, '_>,
    mut roots: Query<'_, '_, (Entity, &mut ScreenRoot)>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let scale = scale_for(window.size());
    for (root, mut open) in &mut roots {
        if open.scale == scale && !texts.is_changed() {
            continue;
        }
        open.scale = scale;
        commands.entity(root).despawn_related::<Children>();
        build(
            &mut commands,
            root,
            &open,
            &theme,
            &texts,
            server.as_deref(),
        );
    }
}

/// Writes each open screen's state into its nodes: what is shown and usable, the texts and the
/// fills. Every frame, writing only what differs: a screen has a few hundred nodes at most.
pub(super) fn sync(
    screens: Query<'_, '_, &ScreenState>,
    mut elements: Query<
        '_,
        '_,
        (Entity, &ViewElement, &mut Node, Has<InteractionDisabled>),
        Without<FillWindow>,
    >,
    mut texts: Query<'_, '_, (&ViewText, &mut Text)>,
    mut fills: Query<'_, '_, (&FillWindow, &mut Node), Without<ViewElement>>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, element, mut node, disabled) in &mut elements {
        let Ok(state) = screens.get(element.root) else {
            continue;
        };
        let shown = element
            .name
            .as_deref()
            .and_then(|name| state.shown(name))
            .unwrap_or(element.initially)
            && element
                .visible_if
                .as_deref()
                .is_none_or(|flag| state.flag(flag));
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
        let usable = element
            .enabled_if
            .as_deref()
            .is_none_or(|flag| state.flag(flag));
        if usable && disabled {
            commands.entity(entity).remove::<InteractionDisabled>();
        } else if !usable && !disabled {
            commands.entity(entity).insert(InteractionDisabled);
        }
    }
    for (follows, mut text) in &mut texts {
        if let Ok(state) = screens.get(follows.root) {
            text.set_if_neq(Text::new(state.text(&follows.value)));
        }
    }
    for (window, mut node) in &mut fills {
        let Ok(state) = screens.get(window.root) else {
            continue;
        };
        let part = Val::Percent(state.fraction(&window.value) * 100.0);
        let whole = Val::Percent(100.0);
        let (width, height) = match window.toward {
            Direction::Left | Direction::Right => (part, whole),
            Direction::Up | Direction::Down => (whole, part),
        };
        if node.width != width || node.height != height {
            node.width = width;
            node.height = height;
        }
    }
}

/// The texture of each textured button's state.
pub(super) fn picture_buttons(
    mut buttons: Query<
        '_,
        '_,
        (
            &ButtonPictures,
            &Hovered,
            Has<Pressed>,
            Has<InteractionDisabled>,
            &mut ImageNode,
        ),
    >,
) {
    for (pictures, hovered, pressed, disabled, mut image) in &mut buttons {
        let wanted = if disabled {
            &pictures.disabled
        } else if pressed {
            &pictures.pressed
        } else if hovered.get() {
            &pictures.hover
        } else {
            &pictures.normal
        };
        if image.image != *wanted {
            image.image = wanted.clone();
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
                actions.write(ScreenAction {
                    screen: button.root,
                    action: action.clone(),
                });
                continue;
            }
            Click::Show(name) => ScreenOp::Show(name.clone()),
            Click::Hide(name) => ScreenOp::Hide(name.clone()),
            Click::Toggle(name) => ScreenOp::Toggle(name.clone()),
        };
        if let Err(error) = state.apply(op) {
            warn!("{error}");
        }
    }
}

/// Escape presses the screen's root (`menu::escape`): it closes.
pub(super) fn close(
    activate: On<'_, '_, Activate>,
    screens: Query<'_, '_, (), With<ScreenRoot>>,
    mut commands: Commands<'_, '_>,
) {
    if screens.contains(activate.entity) {
        commands.entity(activate.entity).despawn();
    }
}
