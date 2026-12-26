//! `assets/screens/<name>.ron`: how a screen looks: [`Element`]s nested in one another.

use serde::Deserialize;

/// Contents of a look file.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenLook {
    pub root: Element,
}

/// One element and those inside it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    /// Needed only by what refers to it.
    #[serde(default)]
    pub name: Option<String>,
    /// What it is, with what that kind needs.
    pub kind: ElementKind,
    /// Its place, its size and how it lays out its children.
    #[serde(default)]
    pub layout: Layout,
    /// A texture behind the element: `stem` of this pack, or `pack:stem`.
    #[serde(default)]
    pub image: Option<String>,
    /// Nine-slices the element's textures: the border kept unstretched, in texture pixels.
    #[serde(default)]
    pub slice: Option<u16>,
    /// Shown only while this flag is true.
    #[serde(default)]
    pub visible_if: Option<String>,
    /// Usable only while this flag is true.
    #[serde(default)]
    pub enabled_if: Option<String>,
    /// Shown when the screen opens (a click may change it).
    #[serde(default = "shown")]
    pub visible: bool,
    /// The elements inside it, drawn over it in this order.
    #[serde(default)]
    pub children: Vec<Element>,
}

const fn shown() -> bool {
    true
}

/// The closed catalogue: a new element is added when a real screen needs it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ElementKind {
    /// Holds its children, nothing else.
    Panel,
    /// Exactly one of a fixed text and a value (a text or a number).
    Text {
        /// A key of the language files (ADR 0073).
        #[serde(default)]
        text: Option<String>,
        /// The name of one of the screen's values, a number or a text, shown as it changes.
        #[serde(default)]
        value: Option<String>,
        /// Its height in look pixels.
        #[serde(default)]
        size: Option<u16>,
        /// `RRGGBB` or `RRGGBBAA`.
        #[serde(default)]
        color: Option<String>,
    },
    /// A texture, the whole of it or the part a number reveals.
    Image {
        /// `stem` of this pack, or `pack:stem`.
        texture: String,
        /// Shows only a part of it, as far as a number goes; the image then needs a width and a
        /// height in pixels.
        #[serde(default)]
        fill: Option<Fill>,
    },
    /// What a player clicks; `on_click` says what it does.
    Button {
        on_click: Vec<Click>,
        #[serde(default)]
        textures: Option<ButtonTextures>,
    },
    /// One slot of a group, placed alone.
    Slot { group: String, index: u16 },
    /// `count` slots of a group from `first` (all the rest without it), in `columns`.
    SlotGrid {
        group: String,
        columns: u16,
        #[serde(default)]
        first: u16,
        #[serde(default)]
        count: Option<u16>,
    },
}

/// Reveals an image from one side, as far as a number is between its bounds.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    /// The name of one of the screen's values, a number: at its `min` nothing shows, at its `max`
    /// all of it.
    pub value: String,
    /// The way the image is revealed as the number grows.
    pub toward: Direction,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// What a click does: tell the server, or change the screen without it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub enum Click {
    Action(String),
    Show(String),
    Hide(String),
    Toggle(String),
}

/// A button's texture in each of its states; the others fall back to `normal`.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ButtonTextures {
    pub normal: String,
    #[serde(default)]
    pub hover: Option<String>,
    #[serde(default)]
    pub pressed: Option<String>,
    #[serde(default)]
    pub disabled: Option<String>,
}

/// Where an element is and how it lays out its children. Lengths are in the look's pixels.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    /// Placed here from its parent's top left corner; without it, in its parent's flow.
    pub at: Option<Offset>,
    /// How wide it is, `Px(90)` or `Percent(50)` of its parent; without it, as wide as what it
    /// holds.
    pub width: Option<Length>,
    /// How high it is, written as `width`; without it, as high as what it holds.
    pub height: Option<Length>,
    /// The direction its children flow in (a row without it).
    pub direction: Option<Flow>,
    /// The space between two children.
    pub gap: u16,
    /// The space kept free inside its four sides.
    pub padding: u16,
    /// Its children are in its middle, both ways; without it, they start from its top left corner.
    pub center: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
pub enum Flow {
    Row,
    Column,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offset {
    /// To the right.
    pub x: i16,
    /// Downwards.
    pub y: i16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
pub enum Length {
    Px(u16),
    Percent(u8),
}
