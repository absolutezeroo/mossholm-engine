//! Mod screens (ADR 0071): what a screen exchanges and how it looks, read from a pack.
//!
//! A screen is two files of the same name. `screens/<name>.ron` is its **definition**
//! ([`ScreenDef`]): the slot groups, values and actions it may exchange, which the server
//! checks. `assets/screens/<name>.ron` is its **look** ([`ScreenLook`]): elements nested
//! and placed freely, which name them. A definition may have no look; a look without its definition is
//! an error. Textures are `assets/textures/gui/<stem>.png`.
//!
//! The definitions are in the content hash and the registry snapshot ([`ScreenDefs`]); the looks
//! are not yet sent to clients, which read their own (`docs/specs/screens.md`).

use std::collections::BTreeMap;

use crate::{ContentError, pack::PackManifest};

mod accepted;
mod choice;
mod component;
mod contexts;
mod definition;
mod effects;
mod hud;
mod load;
mod look;
mod menu;
mod motion;
mod place;
mod provenance;
mod responsive;
mod style;
#[cfg(test)]
mod tests;

pub use accepted::SlotRules;
pub use choice::CHOICES;
pub use component::{ComponentSource, Components, MAX_COMPONENT_DEPTH, MAX_COMPONENTS, Place};
pub use definition::{
    Accepts, ConfirmDef, InputDef, InputKind, ListDef, ScreenDef, ScreenDefs, SlotGroup,
    SlotHolder, ValueDef, ValueKind, WornPlace,
};
pub use effects::{
    BREATH_MS, BoxGradient, Breathing, FrameShadow, MAX_BOX_SHADOW, MAX_BREATHING,
    MAX_GRADIENT_COLORS, MAX_WORD_SHADOW, WordShadow,
};
pub use hud::{
    Compare, Hud, HudCondition, HudLook, MAX_HUDS, Mark, check_hud, gauge_name, hud_name,
    said_of_gauge,
};
pub use load::load_screens;
pub(crate) use load::{check_definition, load_definitions};
pub(crate) use look::is_color;
pub use look::{
    ButtonTextures, Click, Corner, Direction, Element, ElementKind, Fill, Flow, Focus, Frame,
    ImageFit, Layout, Length, MAX_PREVIEW_FALLBACKS, Margin, Offset, ScreenLook, SlotLook, Tip,
    TipFact,
};
pub use menu::{BLOCK_BAR_PLACES, ListSpec, MENUS, MenuSpec, TIPS, check_menu, menu_texture_ids};
pub use motion::{
    ButtonMotion, ButtonStates, Curve, MAX_APPEARS_SHIFT, MAX_MOTION_MS, MAX_STATE_SHIFT, Opening,
    StateLook,
};
pub use place::{ARRANGED, DisplayPlace, NEVER_HIDDEN, NEVER_LEFT_OUT, Priority, Region};
pub use provenance::{Drawn, ElementOrigin, Provenance};
pub use responsive::{
    LEAST_ROOM, MAX_RESPONSIVE_RULES, ResponsiveRule, Room, RoomSize, USUAL_ROOM,
};
pub use style::{
    MAX_STYLE_DEPTH, MAX_STYLE_ENTRIES, Said, Style, StyleMotion, StylePack, StyleState,
    StyleStates, StyleText, StyleTextures, Styles,
};

/// The most screens of a set of packs.
pub const MAX_SCREENS: usize = 256;
/// The most bytes one screen file may have, checked before it is parsed.
pub const MAX_SCREEN_FILE_BYTES: usize = 256 * 1024;
/// The most elements one look may have.
pub const MAX_SCREEN_ELEMENTS: usize = 512;
/// The most elements nested one in another, the root included.
pub const MAX_SCREEN_DEPTH: usize = 16;
/// The most values, actions and slot groups a definition may list, each.
pub const MAX_SCREEN_NAMES: usize = 64;
/// The most inputs of a definition.
pub const MAX_SCREEN_INPUTS: usize = 16;
/// The most options of a choice; the least is 2.
pub const MAX_INPUT_OPTIONS: usize = 32;
/// The most reasons one input gives.
pub const MAX_INPUT_REASONS: usize = 16;
/// The most lists of a definition.
pub const MAX_SCREEN_LISTS: usize = 4;
/// The most columns of a list.
pub const MAX_LIST_COLUMNS: usize = 8;
/// The most characters of a text in a row.
pub const MAX_COLUMN_TEXT: u16 = 64;
/// The most slots of one definition, all groups together.
pub const MAX_SCREEN_SLOTS: u16 = 256;
/// The most slots where things are worn, all packs' together ([`crate::worn`]).
pub const MAX_WORN_SLOTS: u16 = 32;
/// The most columns, and the most rows, of a grid.
pub const MAX_GRID_SIDE: u8 = 9;
/// The most kinds of places one grid of a screen may be.
pub const MAX_GRID_KINDS: usize = 8;
/// The most items and tags one group of slots may accept by name.
pub const MAX_ACCEPTED: usize = 64;
/// The most characters of a text value.
pub const MAX_SCREEN_TEXT: u16 = 256;
/// The most bytes of a screen's names (values, actions, groups, elements).
pub const MAX_SCREEN_NAME_BYTES: usize = 32;
/// The longest side of a screen texture, in pixels, checked where it is read.
pub const MAX_SCREEN_TEXTURE_SIDE: u32 = 1024;
/// The largest height a text may ask, in look pixels.
pub const MAX_SCREEN_TEXT_SIZE: u16 = 64;

/// The smallest window a look may assume, in look pixels: a client scales a screen by the
/// largest whole number that keeps this much in the window.
pub const SCREEN_CANVAS: (u16, u16) = (320, 240);
/// The side of a slot that sets no size, in look pixels.
pub const SCREEN_SLOT_SIDE: u16 = 18;
/// The height of a text that sets no size, in look pixels.
pub const SCREEN_TEXT_SIZE: u16 = 8;

/// One pack's screen files as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct ScreenPack<'a, S> {
    /// Its folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `screens/`: `(file name, contents)`.
    pub definitions: &'a [(S, S)],
    /// `assets/screens/`, listed the same way.
    pub looks: &'a [(S, S)],
    /// The file names of `assets/textures/gui/`.
    pub textures: &'a [S],
}

/// One screen, by `pack:name`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Screen {
    pub definition: ScreenDef,
    pub look: Option<ScreenLook>,
}

impl Screen {
    /// The keys of the language files its look names.
    #[must_use]
    pub fn text_keys(&self) -> Vec<&str> {
        let mut keys = Vec::new();
        let mut left: Vec<&Element> = self.look.iter().map(|look| &look.root).collect();
        while let Some(element) = left.pop() {
            if let ElementKind::Text {
                text: Some(key), ..
            } = &element.kind
            {
                keys.push(key.as_str());
            }
            left.extend(&element.children);
        }
        keys
    }

    /// The keys that word its inputs, `id` being its `pack:name`: their options, then their reasons; then the reasons of
    /// its lists, and their orders.
    #[must_use]
    pub fn input_keys(&self, id: &str) -> Vec<String> {
        let words = self.definition.inputs.iter().flat_map(|input| {
            (input.options().iter().chain(&input.reasons)).map(move |word| (&input.name, word))
        });
        let refused = (self.definition.lists.iter())
            .flat_map(|list| list.reasons.iter().map(move |word| (&list.name, word)));
        let orders = self.definition.lists.iter().flat_map(|list| {
            let words = list.order_words().into_iter();
            words.map(move |word| input_text_key(id, &list.name, &word))
        });
        words
            .chain(refused)
            .map(|(input, word)| input_text_key(id, input, word))
            .chain(orders)
            .collect()
    }
}

/// The key of the language files for `word`, an option or a reason of `input`, which may be a list, in the screen `id` (`pack:name`).
#[must_use]
pub fn input_text_key(id: &str, input: &str, word: &str) -> String {
    let (pack, screen) = id.split_once(':').unwrap_or(("", id));
    format!("{pack}.screen.{screen}.{input}.{word}")
}

/// Every error of a set of screens.
type Errors = Vec<ContentError>;
/// The screens of a set of packs, by id.
type Screens = BTreeMap<String, Screen>;
