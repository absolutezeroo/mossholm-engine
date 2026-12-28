//! Reads the `assets/ui/components/` of a set of packs, every error collected. What is wrong is left out
//! alone: a file that would take the place of a component leaves the one that was there.

use std::collections::{BTreeMap, BTreeSet};

use super::super::load::{error_at, is_name, parse};
use super::super::look::{Click, Element, ElementKind, Tip};
use super::super::motion::ButtonStates;
use super::super::style::{Author, Styles, Vouched};
use super::super::{
    Errors, MAX_SCREEN_DEPTH, MAX_SCREEN_ELEMENTS, MAX_SCREEN_FILE_BYTES, MAX_SCREEN_NAME_BYTES,
    MAX_SCREEN_NAMES,
};
use super::{Component, ComponentFile, Components, Given, Use, Visual, misused, slot_look};
use crate::{ContentError, file_stem, pack::PackManifest, pack::is_valid_pack_id};

/// The most component files of one pack.
pub const MAX_COMPONENTS: usize = 256;
/// The most components one in another, the last one included.
pub const MAX_COMPONENT_DEPTH: usize = 8;

/// A file of a pack's `assets/ui/components/` as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct ComponentSource<'a> {
    /// Its path as messages show it.
    pub file: &'a str,
    /// Its path in that folder: `name.ron`, or `pack/name.ron` for one that takes the place of another
    /// pack's.
    pub name: &'a str,
    pub manifest: &'a PackManifest,
    pub src: &'a str,
}

/// A component and the file it is from.
struct Layer<'a> {
    file: &'a str,
    component: Component,
}

/// What was read of each component, by its whole name: its own pack's first, then those that take its
/// place, in their order. Never empty.
type Layers<'a> = BTreeMap<String, Vec<Layer<'a>>>;

impl Components {
    /// The components of the files `sources`, in the order they are to be read, whose screen textures are
    /// `textures` ([`crate::screens::menu_texture_ids`]) and styles `styles`. With them, everything that was left out:
    /// a menu that uses such a component is refused.
    #[must_use]
    pub fn read(
        sources: &[ComponentSource<'_>],
        textures: &BTreeSet<String>,
        styles: &Styles,
    ) -> (Self, Vec<ContentError>) {
        let mut errors = Errors::new();
        let mut layers = Layers::new();
        let mut left_out = BTreeSet::new();
        let mut changes = Vec::new();
        for source in sources {
            let author = Author::new(source.manifest, textures);
            let (id, own) = match name_of(source, &author) {
                Ok(name) => name,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            match read_file(source, &author, styles) {
                Ok(component) => {
                    let file = source.file;
                    let layer = Layer { file, component };
                    if own {
                        layers.insert(id, vec![layer]);
                    } else {
                        // Every pack's own first: packs are not read in the order they depend on one
                        // another.
                        changes.push((id, layer));
                    }
                }
                Err(problems) => {
                    errors.extend(problems);
                    if own {
                        left_out.insert(id);
                    }
                }
            }
        }
        for (id, layer) in changes {
            let Some(own) = layers.get_mut(&id) else {
                let problem = if left_out.contains(&id) {
                    format!("component `{id}`, whose place it takes, is left out")
                } else {
                    format!("no component `{id}` to take the place of")
                };
                errors.push(error_at(layer.file, problem));
                continue;
            };
            let problems = own
                .first()
                .map(|first| layer.component.given.breaks(&first.component.given))
                .unwrap_or_default();
            if problems.is_empty() {
                own.push(layer);
            } else {
                errors.extend(problems.into_iter().map(|problem| {
                    error_at(layer.file, format!("in the place of `{id}`: {problem}"))
                }));
            }
        }
        (settled(layers, left_out, &mut errors), errors)
    }
}

/// The whole name of the component of a file, and whether it is its pack's own.
fn name_of(
    source: &ComponentSource<'_>,
    author: &Author<'_>,
) -> Result<(String, bool), ContentError> {
    let (pack, name) = match source.name.split_once('/') {
        Some((pack, name)) => (Some(pack), name),
        None => (None, source.name),
    };
    let stem = file_stem(name, "ron").filter(|_| pack.is_none_or(is_valid_pack_id));
    let Some(stem) = stem else {
        return Err(ContentError::InvalidFileName {
            file: source.file.to_owned(),
            extension: "ron",
        });
    };
    if pack == Some(source.manifest.id.as_str()) {
        let problem = "a pack's own components are not in a folder".to_owned();
        return Err(error_at(source.file, problem));
    }
    let name = pack.map_or_else(|| stem.to_owned(), |pack| format!("{pack}:{stem}"));
    let id = author
        .id("component", &name)
        .map_err(|problem| error_at(source.file, problem))?;
    Ok((id, pack.is_none()))
}

fn read_file(
    source: &ComponentSource<'_>,
    author: &Author<'_>,
    styles: &Styles,
) -> Result<Component, Errors> {
    let len = source.src.len();
    if len > MAX_SCREEN_FILE_BYTES {
        let message = format!("{len} bytes, at most {MAX_SCREEN_FILE_BYTES}");
        return Err(vec![error_at(source.file, message)]);
    }
    let file: ComponentFile = parse(source.file, source.src).map_err(|error| vec![error])?;
    let mut reading = Reading {
        author,
        styles,
        given: Given::default(),
        names: BTreeSet::new(),
        placed: BTreeSet::new(),
        elements: 0,
        vouched: Vouched::new(),
        problems: Vec::new(),
    };
    let mut root = file.root;
    reading.given = Given {
        texts: reading.names("texts", file.texts),
        actions: reading.names("actions", file.actions),
        parts: reading.names("parts", file.parts),
        images: reading.visuals("images", file.images),
        styles: reading.visuals("styles", file.styles),
    };
    reading.root(&mut root);
    let Reading {
        given,
        vouched,
        problems,
        ..
    } = reading;
    if problems.is_empty() {
        Ok(Component {
            given,
            root,
            vouched,
        })
    } else {
        let told = |problem: String| error_at(source.file, problem);
        Err(problems.into_iter().map(told).collect())
    }
}

/// A file being read: its names are made whole, and what it names is judged by what its author may.
struct Reading<'a> {
    author: &'a Author<'a>,
    styles: &'a Styles,
    given: Given,
    /// Of its elements.
    names: BTreeSet<String>,
    /// What it was found to use of what it is given, with the table each is of.
    placed: BTreeSet<(&'static str, String)>,
    elements: usize,
    vouched: Vouched,
    problems: Vec<String>,
}

impl Reading<'_> {
    /// Tells what is wrong with the name `name` of the table `what`.
    fn name(&mut self, what: &str, name: &str) {
        if !is_name(name) {
            self.problems.push(format!(
                "`{name}` of `{what}`: expected 1 to {MAX_SCREEN_NAME_BYTES} of `[a-z0-9_]`"
            ));
        }
    }

    fn table(&mut self, what: &str, count: usize) {
        if count > MAX_SCREEN_NAMES {
            let problem = format!("{count} {what}, at most {MAX_SCREEN_NAMES}");
            self.problems.push(problem);
        }
    }

    fn names(&mut self, what: &str, names: Vec<String>) -> BTreeSet<String> {
        self.table(what, names.len());
        let mut found = BTreeSet::new();
        for name in names {
            self.name(what, &name);
            if found.contains(&name) {
                let problem = format!("`{name}` is twice in `{what}`");
                self.problems.push(problem);
            }
            found.insert(name);
        }
        found
    }

    /// The table `what`, each default by its whole name.
    fn visuals(
        &mut self,
        what: &'static str,
        mut visuals: BTreeMap<String, Visual>,
    ) -> BTreeMap<String, Visual> {
        self.table(what, visuals.len());
        for (name, visual) in &mut visuals {
            self.name(what, name);
            if let Visual::Optional(Some(default)) = visual {
                self.whole(what, default);
            }
        }
        visuals
    }

    /// `said`, one of the table `what`, by its whole name.
    fn whole(&mut self, what: &'static str, said: &mut String) {
        let (kind, found) = if what == "images" {
            ("texture", self.author.texture(said))
        } else {
            ("style", self.styles.whole_name(self.author, said))
        };
        match found {
            Ok(id) => {
                self.vouched.insert((kind, id.clone()));
                *said = id;
            }
            Err(problem) => self.problems.push(problem),
        }
    }

    /// Whether `said` is `$name`, which is then one of the table `what`.
    fn is_given(&mut self, what: &'static str, said: &str) -> bool {
        let Some(name) = said.strip_prefix('$') else {
            return false;
        };
        let listed = match what {
            "texts" => self.given.texts.contains(name),
            "actions" => self.given.actions.contains(name),
            "images" => self.given.images.contains_key(name),
            _ => self.given.styles.contains_key(name),
        };
        if listed {
            self.placed.insert((what, name.to_owned()));
        } else {
            self.problems
                .push(format!("`{said}` is not listed in `{what}`"));
        }
        true
    }

    /// `said` is `$name` of the table `what`, or made a whole name.
    fn visual(&mut self, what: &'static str, said: &mut String) {
        if !self.is_given(what, said) {
            self.whole(what, said);
        }
    }

    /// `$name` is made the colour it is.
    fn color(&mut self, said: &mut String) {
        if said.starts_with('$') {
            match self.styles.color(self.author, said) {
                Ok(code) => *said = code,
                Err(problem) => self.problems.push(problem),
            }
        }
    }

    fn root(&mut self, root: &mut Element) {
        if root.visible_if.is_some() {
            let problem = "the `root` has no `visible_if`: what uses the component says it";
            self.problems.push(problem.to_owned());
        }
        let may_go = match &root.kind {
            ElementKind::Part { .. } => true,
            ElementKind::Image { texture, .. } => texture.starts_with('$'),
            _ => false,
        };
        if may_go {
            let problem = "the `root` is one element, always there: no Part, no Image it is given";
            self.problems.push(problem.to_owned());
        }
        self.element(root, 1);
        for (what, names) in [
            ("texts", &self.given.texts),
            ("actions", &self.given.actions),
            ("parts", &self.given.parts),
        ] {
            for name in names {
                if !self.placed.contains(&(what, name.clone())) {
                    self.problems
                        .push(format!("`{name}` of `{what}` goes nowhere"));
                }
            }
        }
    }

    fn element(&mut self, element: &mut Element, depth: usize) {
        self.elements += 1;
        if self.elements > MAX_SCREEN_ELEMENTS {
            if self.elements == MAX_SCREEN_ELEMENTS + 1 {
                self.problems
                    .push(format!("more than {MAX_SCREEN_ELEMENTS} elements"));
            }
            return;
        }
        if depth > MAX_SCREEN_DEPTH {
            self.problems
                .push(format!("more than {MAX_SCREEN_DEPTH} elements deep"));
            return;
        }
        if let Some(problem) = misused(element) {
            self.problems.push(problem.to_owned());
        }
        if let Some(name) = &element.name {
            self.name("name", name);
            if !self.names.insert(name.clone()) {
                self.problems.push(format!("`{name}` is already used"));
            }
        }
        if let ElementKind::Image { texture, .. } = &element.kind
            && texture.starts_with('$')
            && !element.children.is_empty()
        {
            let problem = format!("the Image `{texture}` holds nothing: it may be turned off");
            self.problems.push(problem);
        }
        if let Some(Tip::Text(text)) = &element.tip {
            self.is_given("texts", text);
        }
        self.kind(&mut element.kind, depth);
        if let Some(image) = &mut element.image {
            self.visual("images", image);
        }
        if let Some(style) = &mut element.style {
            self.visual("styles", style);
        }
        if let Some(mut set) = element.set.take() {
            if set.base.take().is_some() {
                self.problems.push("a `set` has no `base`".to_owned());
            }
            let set = self.styles.settled(self.author, set, &mut self.problems);
            let pictures = set.pictures().map(|id| ("texture", id.clone()));
            self.vouched.extend(pictures);
            element.set = Some(set);
        }
        for child in &mut element.children {
            self.element(child, depth + 1);
        }
    }

    fn kind(&mut self, kind: &mut ElementKind, depth: usize) {
        match kind {
            ElementKind::Component {
                of,
                texts,
                actions,
                images,
                styles,
                parts,
                place: _,
            } => {
                match self.author.id("component", of) {
                    Ok(id) => *of = id,
                    Err(problem) => self.problems.push(problem),
                }
                for text in texts.values() {
                    self.is_given("texts", text);
                }
                for action in actions.values() {
                    self.is_given("actions", action);
                }
                for image in images.values_mut().flatten() {
                    self.visual("images", image);
                }
                for style in styles.values_mut().flatten() {
                    self.visual("styles", style);
                }
                for element in parts.values_mut().flatten() {
                    self.element(element, depth + 1);
                }
            }
            ElementKind::Part { of } => {
                if !self.given.parts.contains(of) {
                    self.problems
                        .push(format!("Part `{of}` is not listed in `parts`"));
                } else if !self.placed.insert(("parts", of.clone())) {
                    self.problems.push(format!("Part `{of}` is placed twice"));
                }
            }
            ElementKind::Text {
                text,
                color,
                shadow,
                ..
            } => {
                if let Some(text) = text {
                    self.is_given("texts", text);
                }
                if let Some(color) = color {
                    self.color(color);
                }
                if let Some(shadow) = shadow {
                    self.color(&mut shadow.color);
                }
            }
            ElementKind::TextField {
                hint: Some(hint), ..
            } => {
                self.is_given("texts", hint);
            }
            ElementKind::Image { texture, .. } => self.visual("images", texture),
            ElementKind::Preview { fallback, .. } => {
                for texture in fallback {
                    self.visual("images", texture);
                }
            }
            ElementKind::Button {
                on_click,
                textures,
                states,
                motion: _,
            } => {
                for state in states.iter_mut().flat_map(ButtonStates::all_mut) {
                    if let Some(color) = &mut state.text {
                        self.color(color);
                    }
                }
                for click in on_click {
                    if let Click::Do(action) = click {
                        self.is_given("actions", action);
                    }
                }
                if let Some(states) = textures {
                    self.visual("images", &mut states.normal);
                    for state in [&mut states.hover, &mut states.pressed, &mut states.disabled]
                        .into_iter()
                        .flatten()
                    {
                        self.visual("images", state);
                    }
                }
            }
            _ => {}
        }
        if let Some(image) = slot_look(kind).and_then(|slot| slot.image.as_mut()) {
            self.visual("images", image);
        }
    }
}

/// The last of the layers of each component once those that cannot be used are taken off.
fn settled(
    mut layers: Layers<'_>,
    mut left_out: BTreeSet<String>,
    errors: &mut Errors,
) -> Components {
    // Each turn takes one off at least.
    loop {
        let faults = faults(&layers, &left_out);
        if faults.is_empty() {
            break;
        }
        for (id, problems) in faults {
            let Some(own) = layers.get_mut(&id) else {
                continue;
            };
            if let Some(layer) = own.pop() {
                errors.extend(
                    problems
                        .into_iter()
                        .map(|problem| error_at(layer.file, problem)),
                );
            }
            if own.is_empty() {
                layers.remove(&id);
                left_out.insert(id);
            }
        }
    }
    let mut components: BTreeMap<String, Option<Component>> =
        left_out.into_iter().map(|id| (id, None)).collect();
    components.extend(
        layers
            .into_iter()
            .map(|(id, mut own)| (id, own.pop().map(|layer| layer.component))),
    );
    Components(components)
}

fn last<'a>(layers: &'a Layers<'_>, id: &str) -> Option<&'a Component> {
    let layer = layers.get(id)?.last()?;
    Some(&layer.component)
}

/// The components whose last layer cannot be used, and why: what it uses is not used so, or comes back to
/// itself.
fn faults(layers: &Layers<'_>, left_out: &BTreeSet<String>) -> BTreeMap<String, Vec<String>> {
    let mut faults = BTreeMap::new();
    for id in layers.keys() {
        let Some(component) = last(layers, id) else {
            continue;
        };
        let mut uses = Vec::new();
        Use::within(&component.root, &mut uses);
        let mut problems = Vec::new();
        for used in uses {
            let refused = match last(layers, used.of) {
                Some(inner) => inner.given.refuses(used, Some(&component.given)),
                None if left_out.contains(used.of) => {
                    vec!["it is left out, for what is told of it".to_owned()]
                }
                None => vec!["there is none of this name".to_owned()],
            };
            let told = |problem: String| format!("in {id}: component `{}`: {problem}", used.of);
            problems.extend(refused.into_iter().map(told));
        }
        if !problems.is_empty() {
            faults.insert(id.clone(), problems);
        }
    }
    if !faults.is_empty() {
        return faults;
    }
    let mut known = BTreeMap::new();
    for id in layers.keys() {
        let Err(chain) = depth(layers, id, &mut Vec::new(), &mut known) else {
            continue;
        };
        let path = chain.join(" > ");
        let first = chain.first().copied().unwrap_or_default();
        let round = chain.len() > 1 && chain.last() == Some(&first);
        let problem = if round {
            format!("a component comes back to itself: {path}")
        } else {
            format!("more than {MAX_COMPONENT_DEPTH} components one in another: {path}")
        };
        // What took the place of another is at fault before what was there.
        let changed: BTreeSet<&str> = chain
            .iter()
            .copied()
            .filter(|id| layers.get(*id).is_some_and(|own| own.len() > 1))
            .collect();
        let at_fault = if !changed.is_empty() {
            changed
        } else if round {
            chain.iter().copied().collect()
        } else {
            BTreeSet::from([first])
        };
        for id in at_fault {
            faults.insert(id.to_owned(), vec![problem.clone()]);
        }
        break;
    }
    faults
}

/// How many components deep `id` is, itself included, and the one inside it that makes it so.
type Known<'a> = BTreeMap<&'a str, (usize, Option<&'a str>)>;

/// How many components deep `id` is, used in those of `path`. Those one in another that are too many, or
/// come back to the first, when they do.
fn depth<'a>(
    layers: &'a Layers<'_>,
    id: &'a str,
    path: &mut Vec<&'a str>,
    known: &mut Known<'a>,
) -> Result<usize, Vec<&'a str>> {
    if let Some(from) = path.iter().position(|outer| *outer == id) {
        let round = path.iter().skip(from).copied();
        return Err(round.chain([id]).collect());
    }
    let found = known.get(id).map_or(1, |(depth, _)| *depth);
    if path.len() + found > MAX_COMPONENT_DEPTH {
        let mut chain = path.clone();
        let mut next = Some(id);
        while let Some(id) = next {
            chain.push(id);
            next = known.get(id).and_then(|(_, deepest)| *deepest);
        }
        return Err(chain);
    }
    if known.contains_key(id) {
        return Ok(found);
    }
    path.push(id);
    let mut uses = Vec::new();
    if let Some(component) = last(layers, id) {
        Use::within(&component.root, &mut uses);
    }
    let mut deepest = (0, None);
    for used in uses {
        let inner = depth(layers, used.of, path, known)?;
        if inner > deepest.0 {
            deepest = (inner, Some(used.of));
        }
    }
    path.pop();
    let own = deepest.0 + 1;
    known.insert(id, (own, deepest.1));
    Ok(own)
}
