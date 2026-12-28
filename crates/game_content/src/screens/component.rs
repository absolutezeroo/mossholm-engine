//! Reusable components of the menus (ADR 0079): `assets/ui/components/<name>.ron` says once how a few
//! elements are put together, and a menu puts them in its look with
//! [`ElementKind::Component`](super::ElementKind::Component), each time with other texts, actions, pictures
//! and elements inside.
//!
//! A component lists what it is given, each kind of thing in a table of its own, and marks where one goes
//! with `$name`. Texts, actions and parts are always needed: a component never shows a button that does
//! nothing. A picture or a style may be optional, and is then in one of three states: left out, which
//! gives its default; a value; `None`, which turns it off. An Image turned off is no element at all.
//!
//! All of it is done when the packs are read: [`Components::read`] judges each file by what its author
//! may name, and `Components::place` writes the elements in a menu, which then gets its styles and is
//! checked and built as one written by hand. Nothing looks for a component after that.
//!
//! What a menu checks is then said of an element it did not write: [`Origins`] tells which components put
//! each one there.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde::Deserialize;

use super::look::{Corner, Element, ElementKind, Layout, Length, Margin, Offset, SlotLook};
use super::responsive::ResponsiveRule;
use super::style::{Said, Vouched};
use crate::named::unique_names;

mod place;
mod read;

pub use read::{ComponentSource, MAX_COMPONENT_DEPTH, MAX_COMPONENTS};

/// Contents of `assets/ui/components/<name>.ron`: elements put together once, for the menus.
///
/// A pack takes the place of a component of one it depends on with
/// `assets/ui/components/<pack>/<name>.ron`, whole. It is then given what the first was: the same texts,
/// actions and parts, and at least the same images and styles, those that were optional still so.
///
/// Its textures, styles, colours and components are named as its own pack names them.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ComponentFile {
    /// The names of the texts it is given, keys of the language files: `text: "$name"` in a Text. All are
    /// needed.
    #[serde(default)]
    texts: Vec<String>,
    /// The names of the actions it is given: `Do("$name")` in a Button. All are needed.
    #[serde(default)]
    actions: Vec<String>,
    /// The names of the elements it is given, each put once where its `Part(of: "name")` is. All are
    /// needed.
    #[serde(default)]
    parts: Vec<String>,
    /// The textures it is given, by name: `"$name"` where a texture goes. An Image whose texture is turned
    /// off is not there at all, and leaves no room.
    #[serde(default, deserialize_with = "unique_names")]
    images: BTreeMap<String, Visual>,
    /// The styles it is given, by name: `style: "$name"`. An element whose style is turned off has none.
    #[serde(default, deserialize_with = "unique_names")]
    styles: BTreeMap<String, Visual>,
    /// Its outermost element. What uses the component says when it is shown: it has no `visible_if`.
    root: Element,
}

/// Whether a component must be given a texture or a style.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
enum Visual {
    /// It must, and `None` is not one.
    Required,
    /// It may not be, which then gives this one: `Optional("name")`, or `Optional(None)` for nothing.
    Optional(Option<String>),
}

/// Where a component stands in the menu that uses it. What is said here comes over what its outermost
/// element says, its `responsive` rules included; `None` takes it off. What is left out stays the component's.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Place {
    /// As in a `layout`, as all those below.
    pub at: Said<Offset>,
    /// The corner `at` is measured from.
    pub from: Said<Corner>,
    /// How wide it is.
    pub width: Said<Length>,
    /// How high it is.
    pub height: Said<Length>,
    /// The widest it may be.
    pub max_width: Said<Length>,
    /// Room kept around it.
    pub margin: Said<Margin>,
    /// It takes the room its siblings leave.
    pub grow: Said<bool>,
}

impl Place {
    fn over(&self, layout: &mut Layout) {
        /// Whether `own` was said.
        fn put<T: Copy>(said: &Said<T>, own: &mut Option<T>) -> bool {
            if matches!(said, Said::Unsaid) {
                return false;
            }
            *own = said.get().copied();
            true
        }
        fn put_plain<T: Copy + Default>(said: &Said<T>, own: &mut T) -> bool {
            let mut value = Some(*own);
            let said = put(said, &mut value);
            *own = value.unwrap_or_default();
            said
        }

        let Self {
            at,
            from,
            width,
            height,
            max_width,
            margin,
            grow,
        } = self;
        put(at, &mut layout.at);
        put_plain(from, &mut layout.from);
        put_plain(margin, &mut layout.margin);
        let width = put(width, &mut layout.width);
        let height = put(height, &mut layout.height);
        let max_width = put(max_width, &mut layout.max_width);
        let grow = put_plain(grow, &mut layout.grow);
        layout.responsive.retain_mut(|rule| {
            let mut left = rule.clone();
            if width {
                left.width = None;
            }
            if height {
                left.height = None;
            }
            if max_width {
                left.max_width = None;
            }
            if grow {
                left.grow = None;
            }
            // A rule that says nothing more goes; one that never said anything stays, to be refused.
            let nothing = ResponsiveRule {
                when: rule.when,
                ..ResponsiveRule::default()
            };
            let emptied = left == nothing && *rule != nothing;
            *rule = left;
            !emptied
        });
    }
}

/// What a component is given: the names in its file.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Given {
    texts: BTreeSet<String>,
    actions: BTreeSet<String>,
    parts: BTreeSet<String>,
    images: BTreeMap<String, Visual>,
    styles: BTreeMap<String, Visual>,
}

impl Given {
    /// Why `used` may not use a component given this. `giver`: what the component it stands in is given
    /// itself.
    fn refuses(&self, used: Use<'_>, giver: Option<&Self>) -> Vec<String> {
        let mut problems = Vec::new();
        for (what, needed, given) in [
            ("texts", &self.texts, used.texts.keys().collect()),
            ("actions", &self.actions, used.actions.keys().collect()),
            ("parts", &self.parts, used.parts.keys().collect()),
        ] {
            let given: BTreeSet<&String> = given;
            for name in needed.iter().filter(|name| !given.contains(name)) {
                problems.push(format!("its `{what}` need `{name}`"));
            }
            for name in given.into_iter().filter(|name| !needed.contains(*name)) {
                problems.push(format!("it has no `{name}` among its `{what}`"));
            }
        }
        for (what, declared, given, passed) in [
            (
                "images",
                &self.images,
                used.images,
                giver.map(|giver| &giver.images),
            ),
            (
                "styles",
                &self.styles,
                used.styles,
                giver.map(|giver| &giver.styles),
            ),
        ] {
            for name in given.keys().filter(|name| !declared.contains_key(*name)) {
                problems.push(format!("it has no `{name}` among its `{what}`"));
            }
            for (name, visual) in declared {
                if *visual != Visual::Required {
                    continue;
                }
                let may_be_off = |said: &str| {
                    said.strip_prefix('$')
                        .and_then(|name| passed?.get(name))
                        .is_some_and(|visual| *visual != Visual::Required)
                };
                match given.get(name) {
                    None => problems.push(format!("its `{what}` need `{name}`")),
                    Some(None) => {
                        problems.push(format!("its `{what}` need `{name}`, which is not `None`"));
                    }
                    Some(Some(said)) if may_be_off(said) => problems.push(format!(
                        "its `{what}` need `{name}`, and `{said}` is optional"
                    )),
                    Some(Some(_)) => {}
                }
            }
        }
        problems
    }

    /// Why a component given this may not take the place of one given `first`: something that used the
    /// first would be refused.
    fn breaks(&self, first: &Self) -> Vec<String> {
        let mut problems = Vec::new();
        for (what, own, first) in [
            ("texts", &self.texts, &first.texts),
            ("actions", &self.actions, &first.actions),
            ("parts", &self.parts, &first.parts),
        ] {
            for name in first.difference(own) {
                problems.push(format!("it lacks `{name}` among its `{what}`"));
            }
            for name in own.difference(first) {
                problems.push(format!("nothing gives it `{name}` of its `{what}`"));
            }
        }
        for (what, own, first) in [
            ("images", &self.images, &first.images),
            ("styles", &self.styles, &first.styles),
        ] {
            for name in first.keys().filter(|name| !own.contains_key(*name)) {
                problems.push(format!("it lacks `{name}` among its `{what}`"));
            }
            for (name, visual) in own {
                if *visual == Visual::Required && first.get(name) != Some(&Visual::Required) {
                    problems.push(format!("`{name}` of its `{what}` has to be optional"));
                }
            }
        }
        problems
    }
}

/// What an element says of the component it stands for.
#[derive(Clone, Copy, Debug)]
struct Use<'a> {
    of: &'a str,
    texts: &'a BTreeMap<String, String>,
    actions: &'a BTreeMap<String, String>,
    images: &'a BTreeMap<String, Option<String>>,
    styles: &'a BTreeMap<String, Option<String>>,
    parts: &'a BTreeMap<String, Vec<Element>>,
    place: &'a Place,
}

impl<'a> Use<'a> {
    fn of(element: &'a Element) -> Option<Self> {
        match &element.kind {
            ElementKind::Component {
                of,
                texts,
                actions,
                images,
                styles,
                parts,
                place,
            } => Some(Self {
                of,
                texts,
                actions,
                images,
                styles,
                parts,
                place,
            }),
            _ => None,
        }
    }

    /// Every one from `element`, those in what a component is given included.
    fn within(element: &'a Element, found: &mut Vec<Self>) {
        if let Some(used) = Self::of(element) {
            found.push(used);
            for given in used.parts.values().flatten() {
                Self::within(given, found);
            }
        }
        for child in &element.children {
            Self::within(child, found);
        }
    }
}

/// What `element` may not say, when others take its place.
fn misused(element: &Element) -> Option<&'static str> {
    let Element {
        name,
        kind,
        style,
        set,
        layout,
        image,
        slice,
        frame,
        visible_if,
        enabled_if,
        tip,
        breathes,
        visible,
        children,
        from: _,
    } = element;
    let bare = name.is_none()
        && style.is_none()
        && set.is_none()
        && *layout == Layout::default()
        && image.is_none()
        && slice.is_none()
        && frame.is_none()
        && enabled_if.is_none()
        && tip.is_none()
        && breathes.is_none()
        && *visible
        && children.is_empty();
    match kind {
        ElementKind::Component { .. } if !bare => Some(
            "an element that is a Component says nothing else but its `visible_if`: where it stands \
             goes in its `place`, what is in it in its `parts`",
        ),
        ElementKind::Part { .. } if !bare || visible_if.is_some() => {
            Some("an element that is a Part says nothing else")
        }
        _ => None,
    }
}

/// How the slots of an element look, for the kinds that have some.
fn slot_look(kind: &mut ElementKind) -> Option<&mut SlotLook> {
    match kind {
        ElementKind::Slot { slot, .. }
        | ElementKind::SlotGrid { slot, .. }
        | ElementKind::Made { slot }
        | ElementKind::Recipes { slot, .. }
        | ElementKind::RecipeTabs { slot, .. }
        | ElementKind::Catalogue { slot, .. }
        | ElementKind::CatalogueTabs { slot, .. }
        | ElementKind::Discard { slot } => slot.as_mut(),
        _ => None,
    }
}

/// A component as its file has it, its names whole: they mean the same in the menu of any pack.
#[derive(Clone, Debug)]
struct Component {
    given: Given,
    root: Element,
    /// What it names, that its author may.
    vouched: Vouched,
}

/// The components of a set of packs, by `pack:name`, each the one that took its place last.
#[derive(Clone, Debug, Default)]
pub struct Components(
    /// `None` for one left out, whose error was told by [`Components::read`]. No component is in itself,
    /// through others or not, and none is more than [`MAX_COMPONENT_DEPTH`] deep.
    BTreeMap<String, Option<Component>>,
);

/// The components an element came from, the outermost first: `pack:question > pack:buttons`. `None` for one
/// written in the menu itself.
type Origin = Option<Rc<str>>;

/// Where each element of a look came from, in the order they are met: an element, then those inside it.
/// Empty for a look without components.
#[derive(Debug, Default)]
pub(super) struct Origins(Vec<Origin>);

impl Origins {
    /// Where the element `index` came from.
    pub(super) fn of(&self, index: usize) -> Option<&str> {
        self.0.get(index)?.as_deref()
    }

    /// `problem` of the element `index`, with where it came from.
    pub(super) fn tell(&self, index: usize, problem: String) -> String {
        told(self.of(index), problem)
    }
}

fn told(origin: Option<&str>, problem: String) -> String {
    match origin {
        Some(origin) => format!("in {origin}: {problem}"),
        None => problem,
    }
}

/// The name an element was written with, from the one `Components::place` gave it.
pub(super) fn written_name(name: &str) -> &str {
    name.rsplit_once('/').map_or(name, |(_, own)| own)
}

#[cfg(test)]
mod tests;
