//! Puts components in the look of a menu: each is written there element by element, with what it is given.
//!
//! The elements are counted as they are written, so components in one another stop at the limit of a menu
//! instead of filling the memory first.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::super::look::{Click, Element, ElementKind, ScreenLook, Tip};
use super::super::provenance::Provenance;
use super::super::style::{Author, Vouched};
use super::super::{MAX_SCREEN_DEPTH, MAX_SCREEN_ELEMENTS};
use super::{Component, Components, Origin, Origins, Use, Visual, misused, slot_look, told};

/// What the checks of a menu have to know of the components that were put in it.
#[derive(Debug, Default)]
pub(in crate::screens) struct Placed {
    /// What the components name, that their authors may.
    pub vouched: Vouched,
    pub origins: Origins,
}

impl Components {
    /// Puts the components a menu of `author` uses in the place of the elements that name them; or every
    /// problem.
    ///
    /// An element of a component is named after its place among the components of what it stands in: the
    /// `icon` of the second one of a menu is `2/icon`, that of the first one inside it `2/1/icon`. So two
    /// uses of a component never share a name, and the same files always give the same names.
    pub(in crate::screens) fn place(
        &self,
        author: &Author<'_>,
        look: &mut ScreenLook,
    ) -> Result<Placed, Vec<String>> {
        let mut uses = Vec::new();
        Use::within(&look.root, &mut uses);
        if uses.is_empty() {
            return Ok(Placed::default());
        }
        let mut placing = Placing {
            components: self,
            author,
            elements: 0,
            stopped: false,
            vouched: Vouched::new(),
            problems: Vec::new(),
        };
        let root = placing.element(&look.root, 1, &mut Scope::default());
        match root {
            Some(root) if placing.problems.is_empty() => {
                look.root = root.element;
                Ok(Placed {
                    vouched: placing.vouched,
                    origins: Origins(root.origins),
                })
            }
            _ => Err(placing.problems),
        }
    }
}

/// An element with those inside it, and where each came from, in the order of [`Origins`].
struct Grown {
    element: Element,
    origins: Vec<Origin>,
}

/// What the names mean in a menu, or in one use of a component.
#[derive(Default)]
struct Scope<'a> {
    origin: Origin,
    /// What its elements' names start with.
    path: String,
    /// How many components it used so far.
    uses: usize,
    texts: BTreeMap<&'a str, String>,
    actions: BTreeMap<&'a str, String>,
    /// `None` for one turned off, as for the styles.
    images: BTreeMap<&'a str, Option<String>>,
    styles: BTreeMap<&'a str, Option<String>>,
    parts: BTreeMap<&'a str, Vec<Grown>>,
}

/// What `said` is given as, or itself where it names nothing given.
fn filled(given: &BTreeMap<&str, String>, said: &str) -> String {
    said.strip_prefix('$')
        .and_then(|name| given.get(name))
        .map_or_else(|| said.to_owned(), Clone::clone)
}

/// As [`filled`]; `None` for what is turned off.
fn drawn(given: &BTreeMap<&str, Option<String>>, said: &str) -> Option<String> {
    said.strip_prefix('$')
        .and_then(|name| given.get(name))
        .map_or_else(|| Some(said.to_owned()), Clone::clone)
}

/// What each of `names` is, from what is `said`, in the words of `outer`.
fn words<'a>(
    names: &'a BTreeSet<String>,
    said: &BTreeMap<String, String>,
    outer: &BTreeMap<&str, String>,
) -> BTreeMap<&'a str, String> {
    names
        .iter()
        .filter_map(|name| Some((name.as_str(), filled(outer, said.get(name)?))))
        .collect()
}

/// What each texture, or each style, of a component is: what `given` says, in the words of `outer`, or its
/// default.
fn visuals<'a>(
    declared: &'a BTreeMap<String, Visual>,
    given: &BTreeMap<String, Option<String>>,
    outer: &BTreeMap<&str, Option<String>>,
) -> BTreeMap<&'a str, Option<String>> {
    let value = |name: &String, visual: &Visual| match (given.get(name), visual) {
        (Some(said), _) => said.as_deref().and_then(|said| drawn(outer, said)),
        (None, Visual::Optional(default)) => default.clone(),
        (None, Visual::Required) => None,
    };
    declared
        .iter()
        .map(|(name, visual)| (name.as_str(), value(name, visual)))
        .collect()
}

/// Whether `element` has a texture a `slice` is of.
fn is_textured(element: &Element) -> bool {
    element.image.is_some()
        || matches!(
            element.kind,
            ElementKind::Image { .. }
                | ElementKind::Icon { .. }
                | ElementKind::Button {
                    textures: Some(_),
                    ..
                }
        )
}

impl Scope<'_> {
    fn name(&self, written: &str) -> String {
        format!("{}{written}", self.path)
    }

    /// Puts what is given in `element`. Whether it is there: an Image turned off is not.
    fn fill(&self, element: &mut Element) -> bool {
        let was_textured = is_textured(element);
        if let Some(name) = &mut element.name {
            *name = self.name(name);
        }
        if let Some(Tip::Text(text)) = &mut element.tip {
            *text = filled(&self.texts, text);
        }
        match &mut element.kind {
            ElementKind::Text {
                text: Some(text), ..
            }
            | ElementKind::TextField {
                hint: Some(text), ..
            } => *text = filled(&self.texts, text),
            ElementKind::Image { texture, .. } => match drawn(&self.images, texture) {
                Some(given) => *texture = given,
                None => return false,
            },
            // One turned off is one fewer; the menu's checks want one at least.
            ElementKind::Preview { fallback, .. } => {
                *fallback = (fallback.iter())
                    .filter_map(|said| drawn(&self.images, said))
                    .collect();
            }
            ElementKind::Button {
                on_click, textures, ..
            } => {
                for click in on_click {
                    match click {
                        Click::Do(action) => *action = filled(&self.actions, action),
                        Click::Show(name) | Click::Hide(name) | Click::Toggle(name) => {
                            *name = self.name(name);
                        }
                        Click::Action(_) => {}
                    }
                }
                *textures = textures.take().and_then(|mut states| {
                    states.normal = drawn(&self.images, &states.normal)?;
                    for state in [&mut states.hover, &mut states.pressed, &mut states.disabled] {
                        *state = state.take().and_then(|said| drawn(&self.images, &said));
                    }
                    Some(states)
                });
            }
            _ => {}
        }
        if let Some(slot) = slot_look(&mut element.kind) {
            slot.image = slot
                .image
                .take()
                .and_then(|said| drawn(&self.images, &said));
        }
        element.image = element
            .image
            .take()
            .and_then(|said| drawn(&self.images, &said));
        element.style = element
            .style
            .take()
            .and_then(|said| drawn(&self.styles, &said));
        // Nothing is left to slice.
        if was_textured && !is_textured(element) {
            element.slice = None;
        }
        true
    }
}

struct Placing<'a> {
    components: &'a Components,
    /// Of the menu.
    author: &'a Author<'a>,
    elements: usize,
    /// Set once there are too many: what is written after that would be thrown away.
    stopped: bool,
    vouched: Vouched,
    problems: Vec<String>,
}

impl<'a> Placing<'a> {
    fn tell(&mut self, origin: &Origin, problem: String) {
        self.problems.push(told(origin.as_deref(), problem));
    }

    /// Counts one element more, `depth` deep. Whether it may be written.
    fn count(&mut self, depth: usize, origin: &Origin) -> bool {
        self.elements += 1;
        let problem = if self.elements > MAX_SCREEN_ELEMENTS {
            format!("more than {MAX_SCREEN_ELEMENTS} elements with those of the components")
        } else if depth > MAX_SCREEN_DEPTH {
            format!("more than {MAX_SCREEN_DEPTH} elements deep")
        } else {
            return true;
        };
        self.stopped = true;
        self.tell(origin, problem);
        false
    }

    /// `written` as `scope` means it. `None` for an Image turned off, or after a problem.
    fn element(&mut self, written: &Element, depth: usize, scope: &mut Scope<'a>) -> Option<Grown> {
        if self.stopped {
            return None;
        }
        if let Some(used) = Use::of(written) {
            return self.component(written, used, depth, scope);
        }
        let mut element = Element {
            name: written.name.clone(),
            kind: written.kind.clone(),
            style: written.style.clone(),
            set: written.set.clone(),
            layout: written.layout.clone(),
            image: written.image.clone(),
            slice: written.slice,
            frame: written.frame.clone(),
            visible_if: written.visible_if.clone(),
            enabled_if: written.enabled_if.clone(),
            tip: written.tip.clone(),
            breathes: written.breathes,
            visible: written.visible,
            children: Vec::new(),
            from: Provenance::default(),
        };
        if !scope.fill(&mut element) || !self.count(depth, &scope.origin) {
            return None;
        }
        let mut origins = vec![scope.origin.clone()];
        for child in self.elements(&written.children, depth + 1, scope) {
            element.children.push(child.element);
            origins.extend(child.origins);
        }
        Some(Grown { element, origins })
    }

    /// Each of `written`, with what a component is given in the place of its parts.
    fn elements(&mut self, written: &[Element], depth: usize, scope: &mut Scope<'a>) -> Vec<Grown> {
        let mut grown = Vec::new();
        for element in written {
            let ElementKind::Part { of } = &element.kind else {
                grown.extend(self.element(element, depth, scope));
                continue;
            };
            match scope.parts.remove(of.as_str()) {
                Some(given) => grown.extend(given),
                None => self.tell(
                    &scope.origin,
                    format!("Part `{of}`: only a component's file has parts, those it lists"),
                ),
            }
        }
        grown
    }

    /// What `written` stands for.
    fn component(
        &mut self,
        written: &Element,
        used: Use<'_>,
        depth: usize,
        scope: &mut Scope<'a>,
    ) -> Option<Grown> {
        let (id, component) = match self.find(written, used, scope) {
            Ok(found) => found,
            Err(problems) => {
                for problem in problems {
                    let problem = format!("component `{}`: {problem}", used.of);
                    self.tell(&scope.origin, problem);
                }
                return None;
            }
        };
        scope.uses += 1;
        let origin: Rc<str> = match &scope.origin {
            Some(outer) => format!("{outer} > {id}").into(),
            None => id.into(),
        };
        let given = &component.given;
        let mut inner = Scope {
            origin: Some(origin),
            path: format!("{}{}/", scope.path, scope.uses),
            uses: 0,
            texts: words(&given.texts, used.texts, &scope.texts),
            actions: words(&given.actions, used.actions, &scope.actions),
            images: visuals(&given.images, used.images, &scope.images),
            styles: visuals(&given.styles, used.styles, &scope.styles),
            parts: BTreeMap::new(),
        };
        for name in &given.parts {
            // Written by whoever gives them: their names are those of `scope`.
            let elements = used.parts.get(name).map_or(&[][..], Vec::as_slice);
            let elements = self.elements(elements, depth + 1, scope);
            inner.parts.insert(name, elements);
        }
        self.vouched.extend(component.vouched.iter().cloned());
        let mut grown = self.element(&component.root, depth, &mut inner)?;
        used.place.over(&mut grown.element.layout);
        if written.visible_if.is_some() {
            grown.element.visible_if.clone_from(&written.visible_if);
        }
        Some(grown)
    }

    /// The component `used` names and its whole name, or why it is not used so.
    fn find(
        &self,
        written: &Element,
        used: Use<'_>,
        scope: &Scope<'_>,
    ) -> Result<(String, &'a Component), Vec<String>> {
        if let Some(problem) = misused(written) {
            return Err(vec![problem.to_owned()]);
        }
        let id = if scope.origin.is_some() {
            // Made whole, and judged, where the component was read.
            used.of.to_owned()
        } else {
            self.author
                .id("component", used.of)
                .map_err(|problem| vec![problem])?
        };
        let component = self.components.find(&id).map_err(|problem| vec![problem])?;
        let problems = component.given.refuses(used, None);
        if problems.is_empty() {
            Ok((id, component))
        } else {
            Err(problems)
        }
    }
}

impl Components {
    /// The component `id`, or why there is none.
    fn find(&self, id: &str) -> Result<&Component, String> {
        match self.0.get(id) {
            Some(Some(component)) => Ok(component),
            Some(None) => Err("it is left out, for what is told of it".to_owned()),
            None => Err("there is none of this name".to_owned()),
        }
    }
}
