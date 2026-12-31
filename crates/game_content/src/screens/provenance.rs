//! Where each element of a look comes from, for who writes looks: its file, the components it is of, and for each
//! property of its style who said it last (the client's inspector, F3+I).
//!
//! It is noted once, when the packs are read, and never judged: a look is the same whatever it came from, and no
//! file says any of it.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::Arc;

use super::component::Origins;
use super::look::{Element, ElementKind, ScreenLook};
use super::style::{Said, Style, StyleState, StyleText};

/// What is known of where an element comes from.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ElementOrigin {
    /// The look's file, as messages show it.
    pub file: Arc<str>,
    /// The components it is of, the outermost first: `pack:question > pack:buttons`.
    pub component: Option<String>,
    /// Its kind, as a look writes it.
    pub kind: String,
    pub name: Option<String>,
    /// From the root of the look, by its kinds and names: `Panel > Scroll > Button play`.
    pub path: String,
    /// The style it names, whole.
    pub style: Option<String>,
    /// What it is drawn with, in the order of the names.
    pub drawn: Vec<Drawn>,
    /// What it shows or edits: a value, a gauge, a widget.
    pub follows: Option<String>,
    pub visible_if: Option<String>,
    pub enabled_if: Option<String>,
}

/// A property of an element, and who said it last.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Drawn {
    /// As a style writes it: `textures.hover`.
    pub property: &'static str,
    /// As a look writes it; empty for what the theme says.
    pub value: String,
    /// "the theme", "the element", "its `set`" or a style, with the file that changed it if another pack did.
    pub by: String,
}

/// The [`ElementOrigin`] of an element. Any is equal to any: two looks that say the same are the same.
#[derive(Clone, Default, Debug)]
pub struct Provenance(Option<Arc<ElementOrigin>>);

impl Provenance {
    /// `None` for an element no file was read for: those built in the program.
    #[must_use]
    pub const fn get(&self) -> Option<&Arc<ElementOrigin>> {
        self.0.as_ref()
    }
}

impl PartialEq for Provenance {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Provenance {}

/// Who said each property last, and what.
#[derive(Clone, Default, Debug)]
pub(super) struct Trace(BTreeMap<&'static str, (String, String)>);

impl Trace {
    /// `style`, said by `by`, comes over what was said.
    pub(super) fn wear(&mut self, style: &Style, by: &str) {
        // Every field, or this stops compiling.
        let Style {
            base: _,
            image,
            slice,
            textures,
            text,
            states,
            motion,
        } = style;
        self.say("image", image, by);
        self.say("slice", slice, by);
        if let Some(textures) = self.open("textures", textures, by) {
            self.say("textures.normal", &textures.normal, by);
            self.say("textures.hover", &textures.hover, by);
            self.say("textures.pressed", &textures.pressed, by);
            self.say("textures.disabled", &textures.disabled, by);
        }
        if let Some(text) = self.open("text", text, by) {
            self.words(text, by);
        }
        if let Some(states) = self.open("states", states, by) {
            let names = ["states.hover", "states.hover.text", "states.hover.shift"];
            self.state(names, &states.hover, by);
            let names = [
                "states.pressed",
                "states.pressed.text",
                "states.pressed.shift",
            ];
            self.state(names, &states.pressed, by);
            let names = [
                "states.disabled",
                "states.disabled.text",
                "states.disabled.shift",
            ];
            self.state(names, &states.disabled, by);
        }
        if let Some(motion) = self.open("motion", motion, by) {
            self.say("motion.normal", &motion.normal, by);
            self.say("motion.hover", &motion.hover, by);
            self.say("motion.pressed", &motion.pressed, by);
            self.say("motion.disabled", &motion.disabled, by);
            self.say("motion.curve", &motion.curve, by);
        }
    }

    fn words(&mut self, text: &StyleText, by: &str) {
        self.say("text.color", &text.color, by);
        self.say("text.size", &text.size, by);
        self.say("text.shadow", &text.shadow, by);
    }

    fn state(&mut self, names: [&'static str; 3], state: &Said<StyleState>, by: &str) {
        let [whole, text, shift] = names;
        if let Some(state) = self.open(whole, state, by) {
            self.say(text, &state.text, by);
            self.say(shift, &state.shift, by);
        }
    }

    fn say<T: Debug>(&mut self, property: &'static str, said: &Said<T>, by: &str) {
        match said {
            Said::Unsaid => {}
            Said::Off => self.set(property, "None".to_owned(), by),
            Said::Is(value) => self.set(property, format!("{value:?}"), by),
        }
    }

    /// The parts of the property `whole`, each said alone. Turned off, none of them is left.
    fn open<'a, T>(&mut self, whole: &'static str, said: &'a Said<T>, by: &str) -> Option<&'a T> {
        match said {
            Said::Unsaid => None,
            Said::Off => {
                self.set(whole, "None".to_owned(), by);
                None
            }
            Said::Is(parts) => {
                self.0.remove(whole);
                Some(parts)
            }
        }
    }

    /// `property` is `value`, whatever was said of it, of its parts and of what it is a part of.
    fn set(&mut self, property: &'static str, value: String, by: &str) {
        self.0
            .retain(|name, _| !is_within(name, property) && !is_within(property, name));
        self.0.insert(property, (value, by.to_owned()));
    }

    /// What the element says itself of `property`, over every style.
    pub(super) fn own<T: Debug>(&mut self, property: &'static str, said: Option<&T>) {
        if let Some(value) = said {
            self.set(property, format!("{value:?}"), "the element");
        }
    }

    /// `property` is the theme's where nobody said it.
    pub(super) fn or_theme(&mut self, property: &'static str) {
        if !self.0.keys().any(|name| is_within(name, property)) {
            self.set(property, String::new(), "the theme");
        }
    }

    /// What is said of the words alone, for those inside a button.
    pub(super) fn of_words(&self) -> Self {
        let words = self.0.iter().filter(|(name, _)| is_within(name, "text"));
        Self(words.map(|(name, said)| (*name, said.clone())).collect())
    }

    /// What is said in `above` comes over it.
    pub(super) fn cover(&mut self, above: &Self) {
        for (&name, (value, by)) in &above.0 {
            self.set(name, value.clone(), by);
        }
    }

    fn drawn(self) -> Vec<Drawn> {
        (self.0.into_iter())
            .map(|(property, (value, by))| Drawn {
                property,
                value,
                by,
            })
            .collect()
    }
}

/// Whether `property` is `whole`, or a part of it.
fn is_within(property: &str, whole: &str) -> bool {
    property
        .strip_prefix(whole)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// What the styles made of an element.
#[derive(Default, Debug)]
pub(super) struct Dressed {
    pub style: Option<String>,
    pub trace: Trace,
}

/// Notes on each element of `look`, read from `file`, where it comes from. `dressed`: one for each, in the order they
/// are met, or none.
pub(super) fn mark(look: &mut ScreenLook, file: &str, origins: &Origins, dressed: Vec<Dressed>) {
    let mut marking = Marking {
        file: file.into(),
        origins,
        dressed: dressed.into_iter(),
        elements: 0,
    };
    marking.element(&mut look.root, "");
    if let Some(short) = &mut look.short {
        marking.element(short, "");
    }
}

struct Marking<'a> {
    file: Arc<str>,
    origins: &'a Origins,
    dressed: std::vec::IntoIter<Dressed>,
    elements: usize,
}

impl Marking<'_> {
    fn element(&mut self, element: &mut Element, above: &str) {
        let index = self.elements;
        self.elements += 1;
        let Dressed { style, trace } = self.dressed.next().unwrap_or_default();
        let kind = kind_of(&element.kind);
        let mut path = if above.is_empty() {
            kind.clone()
        } else {
            format!("{above} > {kind}")
        };
        if let Some(name) = &element.name {
            path.push(' ');
            path.push_str(name);
        }
        let origin = ElementOrigin {
            file: Arc::clone(&self.file),
            component: self.origins.of(index).map(str::to_owned),
            kind,
            name: element.name.clone(),
            path: path.clone(),
            style,
            drawn: trace.drawn(),
            follows: follows(&element.kind),
            visible_if: element.visible_if.clone(),
            enabled_if: element.enabled_if.clone(),
        };
        element.from = Provenance(Some(Arc::new(origin)));
        for child in &mut element.children {
            self.element(child, &path);
        }
    }
}

/// `Button`, whatever it says.
fn kind_of(kind: &ElementKind) -> String {
    let said = format!("{kind:?}");
    let end = said.find(|letter: char| !letter.is_ascii_alphanumeric());
    said[..end.unwrap_or(said.len())].to_owned()
}

fn follows(kind: &ElementKind) -> Option<String> {
    match kind {
        ElementKind::Text { with, .. } if !with.is_empty() => Some(with.join(", ")),
        ElementKind::Text { value, .. } | ElementKind::Progress { value, .. } => value.clone(),
        ElementKind::Image { fill, .. } => fill.as_ref().map(|fill| fill.value.clone()),
        ElementKind::TextField { of, .. }
        | ElementKind::Switch { of }
        | ElementKind::Cycler { of }
        | ElementKind::Dropdown { of }
        | ElementKind::Radio { of }
        | ElementKind::Tabs { of }
        | ElementKind::Setting { of }
        | ElementKind::List { of }
        | ElementKind::Template { of } => Some(of.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
