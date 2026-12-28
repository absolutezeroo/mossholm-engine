//! Named styles of a menu's elements (ADR 0079): `assets/ui/styles.ron` says once how the elements that
//! name it are drawn. A style never says where an element is nor what it does.
//!
//! What an element is drawn with, the last one kept, property by property: the theme, the styles its
//! style is based on from the first, the style, what other packs change of each, the element's `set`,
//! then what the element says in its own fields. A property is left as it was by being left out, and
//! turned off by `None` ([`Said`]).
//!
//! All of it is done when the packs are read: [`Styles::read`] makes each style whole, and
//! `Styles::dress` writes them into the elements of a menu, which is then checked and built as one that
//! had every property written by hand. Nothing looks for a style after that.
//!
//! A new property is a field of [`Style`]: its `wear` stops compiling until it says how it is inherited.
//! A new kind of element is an arm of `Dressing::element`. Another table of named values, beside the
//! colours, goes through `read::gather` as they do.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer};

use super::component::Origins;
use super::effects::WordShadow;
use super::look::{ButtonTextures, Element, ElementKind, Offset, ScreenLook};
use super::motion::{ButtonMotion, ButtonStates, Curve, StateLook};
use super::provenance::{Dressed, Trace};
use crate::named::unique_names;

mod read;

pub(super) use read::{Author, Vouched};
pub use read::{MAX_STYLE_DEPTH, MAX_STYLE_ENTRIES, StylePack};

/// Contents of `assets/ui/styles.ron`.
///
/// Both tables name what they hold with `[a-z0-9_]`. An entry of a pack this one depends on, by its
/// whole name (`"pack:name"`), is changed for every menu that uses it: a colour is replaced, a style
/// changed in the properties written here.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct StyleFile {
    /// Colours by name, `RRGGBB`, `RRGGBBAA` or one of the theme's. A style's `text` and a menu's Text
    /// use one with `$name`, or `$pack:name`.
    #[serde(deserialize_with = "unique_names")]
    colors: BTreeMap<String, String>,
    /// Styles by name, which a menu's element takes with `style: "name"`, or `"pack:name"`.
    #[serde(deserialize_with = "unique_names")]
    styles: BTreeMap<String, Style>,
}

/// How an element is drawn. A property left out is that of the `base`; `None` turns it off.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    /// The style this one starts from, `name` or `pack:name`. Only for a style of the pack's own.
    pub base: Option<String>,
    /// A texture behind the element: `stem` of this pack, or `pack:stem`.
    pub image: Said<String>,
    /// Nine-slices the element's textures: the border kept unstretched, in texture pixels. It does
    /// nothing on an element without a texture.
    pub slice: Said<u16>,
    /// A Button's texture in each of its states. `None` turns all of them off.
    pub textures: Said<StyleTextures>,
    /// The words of a Text, or of every Text inside a Button that says nothing else itself.
    pub text: Said<StyleText>,
    /// What each state of a Button changes of what is inside it.
    pub states: Said<StyleStates>,
    /// How long a Button takes to pass to each of its states; at once where nothing is said.
    pub motion: Said<StyleMotion>,
}

/// What the states of a button change, each inherited alone. One turned off or never said is as at rest.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StyleStates {
    /// Under the mouse.
    pub hover: Said<StyleState>,
    /// Held down.
    pub pressed: Said<StyleState>,
    /// While it cannot be used.
    pub disabled: Said<StyleState>,
}

/// One state of a button.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StyleState {
    /// The colour of all the words in the button, written as that of `text`.
    pub text: Said<String>,
    /// How far what is inside the button goes, 8 pixels at most each way. The button stays where it is.
    pub shift: Said<Offset>,
}

/// How long a button takes to pass to each of its states, in milliseconds, 1000 at most; at once for one
/// turned off or never said.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StyleMotion {
    /// Back at rest.
    pub normal: Said<u16>,
    /// Under the mouse.
    pub hover: Said<u16>,
    /// Held down.
    pub pressed: Said<u16>,
    /// While it cannot be used.
    pub disabled: Said<u16>,
    /// How each of these passages goes; `Out` where nothing is said.
    pub curve: Said<Curve>,
}

/// A button's texture in each of its states, each inherited alone. Together they need a `normal`, which
/// the states turned off or never said fall back to.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StyleTextures {
    /// At rest: `stem` of this pack, or `pack:stem`.
    pub normal: Said<String>,
    /// Under the mouse.
    pub hover: Said<String>,
    /// Held down.
    pub pressed: Said<String>,
    /// While it cannot be used.
    pub disabled: Said<String>,
}

/// How words are drawn; the theme's where nothing is said.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StyleText {
    /// `RRGGBB` or `RRGGBBAA`, one of the theme's by its name, or `$name` of `colors`.
    pub color: Said<String>,
    /// How high the letters are, in look pixels.
    pub size: Said<u16>,
    /// The shadow under them, whole: its colour written as `color`, 8 pixels away at most each way.
    pub shadow: Said<WordShadow>,
}

/// A property that may be left out, which keeps what was said before, or `None`, which turns it off.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Said<T> {
    #[default]
    Unsaid,
    Off,
    Is(T),
}

/// A field left out never gets here: `serde(default)` leaves it [`Said::Unsaid`]. So what `Option` reads
/// as nothing was written `None`.
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Said<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<T>::deserialize(deserializer).map(|said| said.map_or(Self::Off, Self::Is))
    }
}

impl<T> Said<T> {
    /// What it is in the end: turned off and never said are the same once nothing comes over it.
    pub const fn get(&self) -> Option<&T> {
        match self {
            Self::Is(value) => Some(value),
            Self::Unsaid | Self::Off => None,
        }
    }
}

impl<T: Clone> Said<T> {
    /// Puts `above` over it.
    fn wear(&mut self, above: &Self) {
        if !matches!(above, Self::Unsaid) {
            *self = above.clone();
        }
    }

    /// Puts `above` over it part by part, with `parts` where both say some.
    fn wear_parts(&mut self, above: &Self, parts: impl FnOnce(&mut T, &T)) {
        if let (Self::Is(own), Self::Is(over)) = (&mut *self, above) {
            parts(own, over);
        } else {
            self.wear(above);
        }
    }
}

impl Style {
    /// Puts what `above` says over it. Its `base` is not one of the properties.
    fn wear(&mut self, above: &Self) {
        let Self {
            base: _,
            image,
            slice,
            textures,
            text,
            states,
            motion,
        } = above;
        self.image.wear(image);
        self.slice.wear(slice);
        self.textures.wear_parts(textures, StyleTextures::wear);
        self.text.wear_parts(text, StyleText::wear);
        self.states.wear_parts(states, StyleStates::wear);
        self.motion.wear_parts(motion, StyleMotion::wear);
    }

    /// Every texture it draws.
    pub(super) fn pictures(&self) -> impl Iterator<Item = &String> {
        let states = self.textures.get().map(|textures| {
            [
                &textures.normal,
                &textures.hover,
                &textures.pressed,
                &textures.disabled,
            ]
        });
        std::iter::once(&self.image)
            .chain(states.into_iter().flatten())
            .filter_map(Said::get)
    }
}

impl StyleTextures {
    fn wear(&mut self, above: &Self) {
        let Self {
            normal,
            hover,
            pressed,
            disabled,
        } = above;
        self.normal.wear(normal);
        self.hover.wear(hover);
        self.pressed.wear(pressed);
        self.disabled.wear(disabled);
    }

    /// What a Button takes; `None` when no state has a texture, an error when only others than
    /// `normal` have one.
    fn whole(&self) -> Result<Option<ButtonTextures>, String> {
        let [hover, pressed, disabled] =
            [&self.hover, &self.pressed, &self.disabled].map(|state| state.get().cloned());
        match self.normal.get() {
            Some(normal) => Ok(Some(ButtonTextures {
                normal: normal.clone(),
                hover,
                pressed,
                disabled,
            })),
            None if hover.is_some() || pressed.is_some() || disabled.is_some() => {
                Err("the `textures` of a Button need a `normal`".to_owned())
            }
            None => Ok(None),
        }
    }
}

impl StyleStates {
    fn wear(&mut self, above: &Self) {
        let Self {
            hover,
            pressed,
            disabled,
        } = above;
        self.hover.wear_parts(hover, StyleState::wear);
        self.pressed.wear_parts(pressed, StyleState::wear);
        self.disabled.wear_parts(disabled, StyleState::wear);
    }

    fn whole(&self) -> ButtonStates {
        let [hover, pressed, disabled] =
            [&self.hover, &self.pressed, &self.disabled].map(|state| {
                state.get().map(|state| StateLook {
                    text: state.text.get().cloned(),
                    shift: state.shift.get().copied(),
                })
            });
        ButtonStates {
            hover,
            pressed,
            disabled,
        }
    }
}

impl StyleState {
    fn wear(&mut self, above: &Self) {
        let Self { text, shift } = above;
        self.text.wear(text);
        self.shift.wear(shift);
    }
}

impl StyleMotion {
    fn wear(&mut self, above: &Self) {
        let Self {
            normal,
            hover,
            pressed,
            disabled,
            curve,
        } = above;
        self.normal.wear(normal);
        self.hover.wear(hover);
        self.pressed.wear(pressed);
        self.disabled.wear(disabled);
        self.curve.wear(curve);
    }

    fn whole(&self) -> ButtonMotion {
        let [normal, hover, pressed, disabled] =
            [&self.normal, &self.hover, &self.pressed, &self.disabled]
                .map(|ms| ms.get().copied().unwrap_or_default());
        ButtonMotion {
            normal,
            hover,
            pressed,
            disabled,
            curve: self.curve.get().copied().unwrap_or_default(),
        }
    }
}

impl StyleText {
    fn wear(&mut self, above: &Self) {
        let Self {
            color,
            size,
            shadow,
        } = above;
        self.color.wear(color);
        self.size.wear(size);
        self.shadow.wear(shadow);
    }
}

/// The styles and the colours of a set of packs, by `pack:name`, each whole: what a style is based on
/// and what other packs change of it are in it.
#[derive(Clone, Debug, Default)]
pub struct Styles {
    /// `None` for one left out, whose error was told by [`Styles::read`].
    styles: BTreeMap<String, Option<Style>>,
    /// Who said each property of those last.
    traces: BTreeMap<String, Trace>,
    /// Each a code, or the name of a colour of the theme.
    colors: BTreeMap<String, String>,
}

impl Styles {
    /// The whole name of the style `author` calls `name`, when there is one.
    pub(super) fn whole_name(&self, author: &Author<'_>, name: &str) -> Result<String, String> {
        self.named(author, name)?;
        author.id("style", name)
    }

    /// The colour `author` writes `said`.
    pub(super) fn color(&self, author: &Author<'_>, said: &str) -> Result<String, String> {
        author.color(said, &self.colors)
    }

    /// `set` as [`Author::settled`] leaves it.
    pub(super) fn settled(
        &self,
        author: &Author<'_>,
        set: Style,
        problems: &mut Vec<String>,
    ) -> Style {
        author.settled(set, &self.colors, problems)
    }

    /// Puts the styles of a menu of `author` into its elements, which say none after that. The textures
    /// they brought, every problem, with where the element came from (`origins`), and what each was
    /// dressed with, in the order they are met.
    pub(super) fn dress(
        &self,
        author: &Author<'_>,
        origins: &Origins,
        look: &mut ScreenLook,
    ) -> (BTreeSet<String>, Vec<String>, Vec<Dressed>) {
        let mut dressing = Dressing {
            styles: self,
            author,
            origins,
            elements: 0,
            brought: BTreeSet::new(),
            problems: Vec::new(),
            dressed: Vec::new(),
        };
        if let Some(veil) = look
            .appears
            .as_mut()
            .and_then(|appears| appears.veil.as_mut())
        {
            dressing.color(veil);
        }
        dressing.element(&mut look.root, (&Said::Unsaid, &Trace::default()));
        (dressing.brought, dressing.problems, dressing.dressed)
    }

    /// The style `author` calls `name`.
    fn named(&self, author: &Author<'_>, name: &str) -> Result<&Style, String> {
        let id = author.id("style", name)?;
        match self.styles.get(&id) {
            Some(Some(style)) => Ok(style),
            Some(None) => Err(format!(
                "style `{name}` is left out, for what is told of it"
            )),
            None => Err(format!("unknown style `{name}`")),
        }
    }
}

/// A menu whose styles are being put into its elements.
struct Dressing<'a> {
    styles: &'a Styles,
    author: &'a Author<'a>,
    origins: &'a Origins,
    /// Those met so far.
    elements: usize,
    brought: BTreeSet<String>,
    problems: Vec<String>,
    /// One for each element met.
    dressed: Vec<Dressed>,
}

impl Dressing<'_> {
    /// Dresses `element` and those inside it. `words`: what the nearest Button with a style around it
    /// says of its texts, and who said it.
    fn element(&mut self, element: &mut Element, (words, said): (&Said<StyleText>, &Trace)) {
        let (index, told) = (self.elements, self.problems.len());
        self.elements += 1;
        let (name, set) = (element.style.take(), element.set.take());
        let styled = name.is_some() || set.is_some();
        let (style, mut trace) = self.style(name.as_deref(), set);
        let (mut words, mut said) = (words.clone(), said.clone());
        if matches!(element.kind, ElementKind::Text { .. }) {
            said.cover(&trace);
            trace = said;
            said = trace.of_words();
        }
        trace.own("image", element.image.as_ref());
        trace.own("slice", element.slice.as_ref());
        match &mut element.kind {
            ElementKind::Button {
                textures,
                states,
                motion,
                ..
            } => {
                trace.own("textures", textures.as_ref());
                trace.own("states", states.as_ref());
                trace.own("motion", motion.as_ref());
                trace.or_theme("textures");
                for state in states.iter_mut().flat_map(ButtonStates::all_mut) {
                    if let Some(color) = &mut state.text {
                        self.color(color);
                    }
                }
                if states.is_none() {
                    *states = style.states.get().map(StyleStates::whole);
                }
                if motion.is_none() {
                    *motion = style.motion.get().map(StyleMotion::whole);
                }
                if styled {
                    words = style.text.clone();
                    said = trace.of_words();
                }
                if textures.is_none()
                    && let Some(own) = style.textures.get()
                {
                    match own.whole() {
                        Ok(whole) => *textures = whole,
                        Err(problem) => self.problem(name.as_deref(), &problem),
                    }
                }
            }
            ElementKind::Text {
                size,
                color,
                shadow,
                ..
            } => {
                trace.own("text.color", color.as_ref());
                trace.own("text.size", size.as_ref());
                trace.own("text.shadow", shadow.as_ref());
                trace.or_theme("text.color");
                trace.or_theme("text.size");
                if style.textures.get().is_some() {
                    self.problem(name.as_deref(), "`textures` are of a Button, not of a Text");
                }
                if style.states.get().is_some() || style.motion.get().is_some() {
                    let problem = "`states` and `motion` are of a Button, not of a Text";
                    self.problem(name.as_deref(), problem);
                }
                words.wear_parts(&style.text, StyleText::wear);
                if let Some(said) = color.as_deref().filter(|color| color.starts_with('$')) {
                    match self.author.color(said, &self.styles.colors) {
                        Ok(code) => *color = Some(code),
                        Err(problem) => {
                            *color = None;
                            self.problems.push(problem);
                        }
                    }
                }
                if let Some(shadow) = shadow {
                    self.color(&mut shadow.color);
                }
                if let Some(words) = words.get() {
                    if shadow.is_none() {
                        *shadow = words.shadow.get().cloned();
                    }
                    if size.is_none() {
                        *size = words.size.get().copied();
                    }
                    if color.is_none() {
                        *color = words.color.get().cloned();
                    }
                }
            }
            _ if styled => {
                let problem = "`style` and `set` are of a Button or a Text, so far";
                self.problem(name.as_deref(), problem);
            }
            _ => {}
        }
        if element.image.is_none() {
            element.image = style.image.get().cloned();
        }
        let textured = element.image.is_some()
            || matches!(
                &element.kind,
                ElementKind::Button {
                    textures: Some(_),
                    ..
                }
            );
        if element.slice.is_none() && textured {
            element.slice = style.slice.get().copied();
        }
        self.dressed.push(Dressed {
            style: name.and_then(|name| self.author.id("style", &name).ok()),
            trace,
        });
        for problem in self.problems.iter_mut().skip(told) {
            *problem = self.origins.tell(index, std::mem::take(problem));
        }
        for child in &mut element.children {
            self.element(child, (&words, &said));
        }
    }

    /// `$name` is made the colour it is; one there is not stays as written, and is told.
    fn color(&mut self, said: &mut String) {
        if said.starts_with('$') {
            match self.author.color(said, &self.styles.colors) {
                Ok(code) => *said = code,
                Err(problem) => {
                    // A colour, so that it is not told twice.
                    "text".clone_into(said);
                    self.problems.push(problem);
                }
            }
        }
    }

    /// The style `name` with what an element's `set` changes of it, and who said what.
    fn style(&mut self, name: Option<&str>, set: Option<Style>) -> (Style, Trace) {
        let styles = self.styles;
        let (mut style, mut trace) = (Style::default(), Trace::default());
        if let Some(name) = name {
            match styles.named(self.author, name) {
                Ok(found) => {
                    self.brought.extend(found.pictures().cloned());
                    style = found.clone();
                    let id = self.author.id("style", name).unwrap_or_default();
                    trace = styles.traces.get(&id).cloned().unwrap_or_default();
                }
                Err(problem) => self.problems.push(problem),
            }
        }
        if let Some(mut set) = set {
            if set.base.take().is_some() {
                self.problem(name, "a `set` has no `base`");
            }
            let set = self.author.settled(set, &styles.colors, &mut self.problems);
            style.wear(&set);
            trace.wear(&set, "its `set`");
        }
        (style, trace)
    }

    fn problem(&mut self, style: Option<&str>, problem: &str) {
        self.problems.push(match style {
            Some(name) => format!("an element of style `{name}`: {problem}"),
            None => format!("a `set`: {problem}"),
        });
    }
}

#[cfg(test)]
mod tests;
