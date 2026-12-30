//! Which elements a look may have, by where it is shown: one table, which the loader goes by and the tests go through.
//! A component is in its place before a look is judged, so that it brings nothing its menu could not have.

use super::ElementKind;

/// Where a look is shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Context {
    /// A menu of the game, or the inside of a choice.
    Menu,
    /// A screen that the server opens.
    Screen,
    /// A row of a list of such a screen.
    Row,
    /// A display over the game.
    Display,
}

impl Context {
    const ALL: [Self; 4] = [Self::Menu, Self::Screen, Self::Row, Self::Display];

    fn words(self) -> &'static str {
        match self {
            Self::Menu => "a menu",
            Self::Screen => "a mod's screen",
            Self::Row => "a row of a mod's list",
            Self::Display => "a display",
        }
    }

    /// Whether a look shown here may have an element of that kind.
    pub(super) fn takes(self, kind: &ElementKind) -> bool {
        let (menu, screen, row, display) = match kind {
            ElementKind::Panel | ElementKind::Text { .. } | ElementKind::Image { .. } => {
                (true, true, true, true)
            }
            ElementKind::Button { .. } => (true, true, true, false),
            ElementKind::Slot { .. }
            | ElementKind::SlotGrid { .. }
            | ElementKind::Dropdown { .. }
            | ElementKind::Radio { .. }
            | ElementKind::TextField { .. }
            | ElementKind::Cycler { .. }
            | ElementKind::Scroll
            | ElementKind::List { .. } => (true, true, false, false),
            ElementKind::Icon { .. } => (true, false, true, false),
            ElementKind::Progress { .. } => (true, false, false, true),
            ElementKind::Switch { .. }
            // Inside a Dropdown, which is judged as a menu's.
            | ElementKind::Popup
            | ElementKind::Actions
            | ElementKind::Tabs { .. }
            | ElementKind::Setting { .. }
            | ElementKind::Template { .. }
            | ElementKind::Preview { .. }
            | ElementKind::GameName { .. }
            | ElementKind::Notice { .. }
            | ElementKind::Version { .. }
            | ElementKind::Status { .. } => (true, false, false, false),
            ElementKind::Figure { .. }
            | ElementKind::Made { .. }
            | ElementKind::Recipes { .. }
            | ElementKind::RecipeSearch { .. }
            | ElementKind::RecipeTabs { .. }
            | ElementKind::Catalogue { .. }
            | ElementKind::CatalogueSearch { .. }
            | ElementKind::CatalogueTabs { .. }
            | ElementKind::Discard { .. } => (false, true, false, false),
            // Of the files: in a look being judged, others are in their place.
            ElementKind::Component { .. } | ElementKind::Part { .. } => {
                (false, false, false, false)
            }
        };
        match self {
            Self::Menu => menu,
            Self::Screen => screen,
            Self::Row => row,
            Self::Display => display,
        }
    }

    /// Why an element of that kind is refused here, and where it goes; `None` where it is taken.
    pub(super) fn refuses(self, kind: &ElementKind) -> Option<String> {
        if self.takes(kind) {
            return None;
        }
        let written = format!("{kind:?}");
        let name = written
            .split(|letter: char| !letter.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default();
        let places: Vec<&str> = (Self::ALL.into_iter())
            .filter(|place| place.takes(kind))
            .map(Self::words)
            .collect();
        let goes = if places.is_empty() {
            "the files of a menu or of a component".to_owned()
        } else {
            places.join(" or ")
        };
        Some(format!(
            "no {name} in {}: it goes in {goes} only",
            self.words()
        ))
    }
}

#[cfg(test)]
mod tests;
