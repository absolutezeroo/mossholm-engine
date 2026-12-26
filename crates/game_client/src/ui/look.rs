//! What a pack's look says, as `bevy_ui` values: the layout, the textures and the colours. Mod
//! screens (`crate::screens`) and the menus (`crate::menu`) build from the same.

use bevy::image::{ImageLoaderSettings, ImageSampler};
use bevy::prelude::*;
use bevy::sprite::{BorderRect, TextureSlicer};
use bevy::ui::VisualBox;
use bevy::ui::widget::NodeImageMode;
use game_content::screens::{Corner, Direction, Flow, Frame, Layout, Length};

use super::theme::UiTheme;

/// `hex` as a colour, `or` without it.
pub(crate) fn colour(hex: Option<&str>, or: Color) -> Color {
    hex.and_then(|hex| Srgba::hex(hex).ok())
        .map_or(or, Color::from)
}

/// The colour of words: the theme's one of that name, else `color` as a code, else `or`.
pub(crate) fn text_colour(color: Option<&str>, theme: &UiTheme, or: Color) -> Color {
    match color {
        Some("text") => theme.text,
        Some("notice_text") => theme.notice_text,
        Some("faint_text") => theme.faint_text,
        Some("backdrop") => theme.backdrop,
        Some("button_hovered") => theme.button_hovered,
        Some("focus") => theme.focus,
        Some("button_border") => theme.button_border_color,
        Some("console_background") => theme.console_background,
        code => colour(code, or),
    }
}

/// Gives `node` the border of `frame`, one of its pixels `scale` of the window's, and answers
/// what paints it.
pub(crate) fn framed(
    frame: &Frame,
    theme: &UiTheme,
    node: &mut Node,
    scale: f32,
) -> (BackgroundColor, BorderColor) {
    if frame.border.is_some() {
        let width = frame.border_width.map_or(theme.button_border, f32::from);
        node.border = UiRect::all(Val::Px(width * scale));
    }
    let radius = frame.radius.map_or(theme.button_radius, f32::from);
    node.border_radius = BorderRadius::all(Val::Px(radius * scale));
    let colour = |own: &Option<String>| text_colour(own.as_deref(), theme, Color::NONE);
    (
        BackgroundColor(colour(&frame.background)),
        BorderColor::all(colour(&frame.border)),
    )
}

/// `length`, one of its pixels `scale` of the window's.
pub(crate) fn length(length: Option<Length>, scale: f32) -> Val {
    match length {
        Some(Length::Px(pixels)) => Val::Px(f32::from(pixels) * scale),
        Some(Length::Percent(percent)) => Val::Percent(f32::from(percent)),
        None => Val::Auto,
    }
}

/// The node `layout` asks for.
pub(crate) fn node(layout: &Layout, scale: f32) -> Node {
    let px = |pixels: u16| Val::Px(f32::from(pixels) * scale);
    let (justify_content, align_items) = if layout.center {
        (JustifyContent::Center, AlignItems::Center)
    } else {
        (JustifyContent::Default, AlignItems::Start)
    };
    let justify_content = if layout.end {
        JustifyContent::FlexEnd
    } else {
        justify_content
    };
    // Gives back the room it is short of.
    let shrinks = layout.grow || layout.clip;
    let (mut left, mut right, mut top, mut bottom) = (Val::Auto, Val::Auto, Val::Auto, Val::Auto);
    if let Some(at) = layout.at {
        let (x, y) = (
            Val::Px(f32::from(at.x) * scale),
            Val::Px(f32::from(at.y) * scale),
        );
        match layout.from {
            Corner::TopLeft => (left, top) = (x, y),
            Corner::TopRight => (right, top) = (x, y),
            Corner::BottomLeft => (left, bottom) = (x, y),
            Corner::BottomRight => (right, bottom) = (x, y),
        }
    }
    Node {
        position_type: if layout.at.is_some() {
            PositionType::Absolute
        } else {
            PositionType::Relative
        },
        left,
        right,
        top,
        bottom,
        width: length(layout.width, scale),
        height: length(layout.height, scale),
        max_width: length(layout.max_width, scale),
        margin: UiRect {
            top: px(layout.margin.top),
            right: px(layout.margin.right),
            bottom: px(layout.margin.bottom),
            left: px(layout.margin.left),
        },
        flex_direction: match layout.direction {
            Some(Flow::Column) => FlexDirection::Column,
            Some(Flow::Row) | None => FlexDirection::Row,
        },
        column_gap: px(layout.gap),
        row_gap: px(layout.gap),
        padding: UiRect::all(px(layout.padding)),
        justify_content,
        align_items,
        flex_grow: if layout.grow { 1.0 } else { 0.0 },
        flex_shrink: if shrinks { 1.0 } else { 0.0 },
        // A flex item is otherwise no smaller than its content: it could not give room back.
        min_width: if shrinks { px(0) } else { Val::Auto },
        min_height: if shrinks { px(0) } else { Val::Auto },
        overflow: if layout.clip {
            Overflow::clip()
        } else {
            Overflow::visible()
        },
        ..default()
    }
}

/// A texture of `width` by `height` revealed from one side: the window that opens over it
/// ([`opened`]), and the texture in it, which keeps its size and its place.
pub(crate) fn revealed(toward: Direction, width: Val, height: Val) -> (Node, Node) {
    let mut full = Node {
        position_type: PositionType::Absolute,
        width,
        height,
        ..default()
    };
    let mut window = Node {
        position_type: PositionType::Absolute,
        overflow: Overflow::clip(),
        ..default()
    };
    for node in [&mut full, &mut window] {
        match toward {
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
    (window, full)
}

/// The width and the height of a window opened as far as `fraction`, 0 to 1.
pub(crate) fn opened(toward: Direction, fraction: f32) -> (Val, Val) {
    let part = Val::Percent(fraction * 100.0);
    let whole = Val::Percent(100.0);
    match toward {
        Direction::Left | Direction::Right => (part, whole),
        Direction::Up | Direction::Down => (whole, part),
    }
}

/// The texture `name` (`stem` of `pack`, or `pack:stem`); an empty handle without a server, as
/// in headless apps. `source` comes before the path: empty for the program's content, a server's
/// folder for its screens (`screens::PictureSource`).
pub(crate) fn image(
    server: Option<&AssetServer>,
    source: &str,
    pack: &str,
    name: &str,
) -> Handle<Image> {
    let (pack, stem) = name.split_once(':').unwrap_or((pack, name));
    let path = format!("{source}{pack}/assets/textures/gui/{stem}.png");
    server.map_or_else(Handle::default, |server| {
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
pub(crate) fn picture(texture: Handle<Image>, slice: Option<u16>, scale: f32) -> ImageNode {
    let image_mode = slice.map_or(NodeImageMode::Stretch, |border| {
        NodeImageMode::Sliced(TextureSlicer {
            border: BorderRect::all(f32::from(border)),
            max_corner_scale: scale,
            ..default()
        })
    });
    ImageNode {
        image: texture,
        image_mode,
        // Over the whole element, its padding included: by default an image is drawn inside
        // the padding, under the content it is meant to frame.
        visual_box: VisualBox::BorderBox,
        ..default()
    }
}
