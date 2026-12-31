//! Where what is drawn over the game would like to be (`docs/specs/displays.md`): a region of the window and a line of
//! it ([`DisplayPlace`]). The client gives each its place, so that none covers another.

use serde::Deserialize;

use super::look::{Layout, Length, ScreenLook};

/// What the engine draws over the game that may have a `place`, by the name of its look.
pub const ARRANGED: [&str; 6] = [
    "block_bar",
    "notices",
    "messages",
    "statuses",
    "subtitles",
    "crowded",
];

/// Those of [`ARRANGED`] that never give way to another: they have no shorter form, and are always shown.
pub const NEVER_LEFT_OUT: [&str; 3] = ["block_bar", "notices", "messages"];

/// Those of [`ARRANGED`] that the player cannot hide: what they say has to be read.
pub const NEVER_HIDDEN: [&str; 3] = ["notices", "messages", "crowded"];

/// Where a display would like to be. The game places it so that nothing is covered, and the player may move it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayPlace {
    /// The region of the window it is in.
    pub at: Region,
    /// How far from the edge, 0 the nearest. Without it, after all those that say one.
    #[serde(default)]
    pub line: Option<u8>,
    /// From left to right among those of the same line of `Top` or `Bottom`, which stand side by side; elsewhere,
    /// which is the nearest to the edge among those of the same line.
    #[serde(default)]
    pub order: u8,
    /// Who gives way first when there is no room for all.
    #[serde(default)]
    pub priority: Priority,
    /// The region it goes to when its own has no room.
    #[serde(default)]
    pub or: Option<Region>,
}

/// A part of the window where displays stand, never its middle: it is where the player aims.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Deserialize)]
pub enum Region {
    /// One under the other from the corner.
    TopLeft,
    /// In the middle of the upper edge: those of one line stand side by side.
    Top,
    /// One under the other from the corner.
    TopRight,
    /// One under the other, halfway up the left edge.
    Left,
    /// One under the other, halfway up the right edge.
    Right,
    /// One over the other from the corner.
    BottomLeft,
    /// In the middle of the lower edge: those of one line stand side by side.
    Bottom,
    /// One over the other from the corner.
    BottomRight,
}

/// How long a display keeps its place when there is no room for all.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Deserialize)]
pub enum Priority {
    /// The first to give way.
    Extra,
    #[default]
    Normal,
    /// The last to give way.
    Essential,
}

/// Tells `problem` what is wrong with the place of a look and its shorter form. `may`: it is a display, or a look of
/// [`ARRANGED`]; `shortens`: it may have a shorter form.
pub(super) fn check(
    look: &ScreenLook,
    (may, shortens): (bool, bool),
    problem: &mut dyn FnMut(String),
) {
    if look.place.is_none() {
        if look.short.is_some() {
            problem("`short` is of a look with a `place`".to_owned());
        }
        return;
    }
    if !may {
        problem("only what is drawn over the game has a `place`".to_owned());
        return;
    }
    if look.short.is_some() && !shortens {
        problem("this one is always shown whole: it has no `short`".to_owned());
    }
    if look.backdrop.is_some() {
        problem(
            "with a `place`, there is no `backdrop`: it is no larger than what it holds".to_owned(),
        );
    }
    for (what, form) in [("root", Some(&look.root)), ("short", look.short.as_ref())] {
        let Some(form) = form else { continue };
        if form.layout.at.is_some() {
            problem(format!("the `{what}` has a `place`, or an `at`: not both"));
        }
        for child in &form.children {
            if share_of_nothing(&form.layout, &child.layout) {
                problem(format!(
                    "in the `{what}`, a size in percent needs one of the `{what}` itself"
                ));
                break;
            }
        }
    }
}

/// Whether `child` is a share of a side of its parent that is only as large as what it holds.
fn share_of_nothing(parent: &Layout, child: &Layout) -> bool {
    let share = |length: Option<Length>| matches!(length, Some(Length::Percent(_)));
    (parent.width.is_none() && (share(child.width) || share(child.max_width)))
        || (parent.height.is_none() && share(child.height))
}

#[cfg(test)]
mod tests;
