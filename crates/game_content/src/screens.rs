//! Mod screens (ADR 0071): what a screen exchanges and how it looks, read from a pack.
//!
//! A screen is two files of the same name. `screens/<name>.ron` is its **definition**
//! ([`ScreenDef`]): the slot groups, values and actions it may exchange, which the server
//! checks. `assets/screens/<name>.ron` is its **look** ([`ScreenLook`]): elements nested
//! and placed freely, which name them. A definition may have no look; a look without its definition is
//! an error. Textures are `assets/textures/gui/<stem>.png`.
//!
//! Neither file is in the content hash yet, nor sent to clients (`docs/specs/screens.md`).

use std::collections::BTreeMap;

use crate::{ContentError, PackManifest};

mod definition;
mod load;
mod look;
#[cfg(test)]
mod tests;

pub use definition::{ScreenDef, SlotGroup, ValueDef, ValueKind};
pub use load::load_screens;
pub use look::{
    ButtonTextures, Click, Direction, Element, ElementKind, Fill, Flow, Layout, Length, Offset,
    ScreenLook,
};

/// The most bytes one screen file may have, checked before it is parsed.
pub const MAX_SCREEN_FILE_BYTES: usize = 256 * 1024;
/// The most elements one look may have.
pub const MAX_SCREEN_ELEMENTS: usize = 512;
/// The most elements nested one in another, the root included.
pub const MAX_SCREEN_DEPTH: usize = 16;
/// The most values, actions and slot groups a definition may list, each.
pub const MAX_SCREEN_NAMES: usize = 64;
/// The most slots of one definition, all groups together.
pub const MAX_SCREEN_SLOTS: u16 = 256;
/// The most characters of a text, in a look or as a value.
pub const MAX_SCREEN_TEXT: u16 = 256;
/// The most bytes of a screen's names (values, actions, groups, elements).
pub const MAX_SCREEN_NAME_BYTES: usize = 32;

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

/// Every error of a set of screens.
type Errors = Vec<ContentError>;
/// The screens of a set of packs, by id.
type Screens = BTreeMap<String, Screen>;
