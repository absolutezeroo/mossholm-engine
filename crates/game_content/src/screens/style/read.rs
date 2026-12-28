//! Reads the `assets/ui/styles.ron` of a set of packs and makes each style whole, every error collected.
//! What is wrong is left out alone: the styles beside it, and the packs beside its own, are kept.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::registry::is_valid_name;

use super::super::effects::WordShadow;
use super::super::load::{error_at, is_text_color, parse};
use super::super::look::Offset;
use super::super::motion::{MAX_STATE_SHIFT, ms_problem, shift_problem};
use super::super::provenance::Trace;
use super::super::{Errors, MAX_SCREEN_FILE_BYTES, MAX_SCREEN_TEXT_SIZE};
use super::{Said, Style, StyleFile, Styles};
use crate::{ContentError, pack::PackManifest};

/// The most styles, and the most colours, of one file.
pub const MAX_STYLE_ENTRIES: usize = 256;
/// The most styles based one on another, the last one included.
pub const MAX_STYLE_DEPTH: usize = 8;

/// A pack's `assets/ui/styles.ron` as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct StylePack<'a> {
    /// Its path as messages show it.
    pub file: &'a str,
    pub manifest: &'a PackManifest,
    pub src: &'a str,
}

/// Whole names that were judged where they were written, with what each is of (`texture`, `style`).
pub(in crate::screens) type Vouched = BTreeSet<(&'static str, String)>;

/// Who wrote a file: what its bare names mean, and what it may name.
pub(in crate::screens) struct Author<'a> {
    pack: &'a str,
    /// Its own pack and those it depends on.
    reach: BTreeSet<&'a str>,
    /// The screen textures of every pack, by `pack:stem`.
    textures: &'a BTreeSet<String>,
    /// What it may name beside those.
    vouched: Vouched,
}

impl<'a> Author<'a> {
    pub(in crate::screens) fn new(
        manifest: &'a PackManifest,
        textures: &'a BTreeSet<String>,
    ) -> Self {
        let own = manifest.id.as_str();
        let needed = manifest.depends.iter().map(|dep| dep.id.as_str());
        Self {
            pack: own,
            reach: std::iter::once(own).chain(needed).collect(),
            textures,
            vouched: Vouched::new(),
        }
    }

    /// The same, who may name `vouched` too, of whatever pack.
    pub(in crate::screens) fn vouching(self, vouched: Vouched) -> Self {
        Self { vouched, ..self }
    }

    /// Whether the entry it calls `name` is of its own pack.
    fn owns(&self, name: &str) -> bool {
        name.split_once(':')
            .is_none_or(|(pack, _)| pack == self.pack)
    }

    /// The whole name of what it calls `name`; `what` it is, for the error.
    pub(in crate::screens) fn id(&self, what: &'static str, name: &str) -> Result<String, String> {
        let id = if name.contains(':') {
            name.to_owned()
        } else {
            format!("{}:{name}", self.pack)
        };
        if !is_valid_name(&id) {
            return Err(format!(
                "{what} `{name}`: expected `[a-z0-9_]+`, alone or after `pack:`"
            ));
        }
        let pack = id.split_once(':').map_or("", |(pack, _)| pack);
        if self.reach.contains(pack) || self.vouched.contains(&(what, id.clone())) {
            Ok(id)
        } else {
            Err(format!(
                "{what} `{name}` is of a pack this one does not depend on"
            ))
        }
    }

    pub(in crate::screens) fn texture(&self, name: &str) -> Result<String, String> {
        let id = self.id("texture", name)?;
        if self.textures.contains(&id) {
            Ok(id)
        } else {
            Err(format!("unknown texture `{name}`"))
        }
    }

    /// The colour it writes `said`: `$name` of `colors`, or one said there and then.
    pub(super) fn color(
        &self,
        said: &str,
        colors: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        if let Some(name) = said.strip_prefix('$') {
            let found = colors.get(&self.id("color", name)?);
            return found
                .cloned()
                .ok_or_else(|| format!("unknown color `{said}`"));
        }
        if is_text_color(said) {
            Ok(said.to_owned())
        } else {
            Err(format!(
                "color `{said}`: expected `RRGGBB`, `RRGGBBAA`, a color of the theme or `$name`"
            ))
        }
    }

    /// `style` with whole names and colours that are colours, so that it means the same in the menu of
    /// any pack. What cannot be is left unsaid, and told in `problems`.
    pub(super) fn settled(
        &self,
        mut style: Style,
        colors: &BTreeMap<String, String>,
        problems: &mut Vec<String>,
    ) -> Style {
        if let Some(base) = style.base.take() {
            match self.id("style", &base) {
                Ok(id) => style.base = Some(id),
                Err(problem) => problems.push(problem),
            }
        }
        settle(&mut style.image, |name| self.texture(name), problems);
        settle(&mut style.slice, |&slice| at_least_one(slice), problems);
        if let Said::Is(textures) = &mut style.textures {
            for state in [
                &mut textures.normal,
                &mut textures.hover,
                &mut textures.pressed,
                &mut textures.disabled,
            ] {
                settle(state, |name| self.texture(name), problems);
            }
        }
        if let Said::Is(text) = &mut style.text {
            settle(&mut text.color, |said| self.color(said, colors), problems);
            settle(&mut text.size, |&size| text_size(size), problems);
            let shadow = |said: &WordShadow| {
                let color = self.color(&said.color, colors)?;
                let shadow = WordShadow { color, at: said.at };
                let problem = shadow.problem();
                fine(shadow, problem)
            };
            settle(&mut text.shadow, shadow, problems);
        }
        if let Said::Is(states) = &mut style.states {
            for state in [&mut states.hover, &mut states.pressed, &mut states.disabled] {
                if let Said::Is(state) = state {
                    settle(&mut state.text, |said| self.color(said, colors), problems);
                    let near = |&at: &Offset| fine(at, shift_problem(at, MAX_STATE_SHIFT));
                    settle(&mut state.shift, near, problems);
                }
            }
        }
        if let Said::Is(motion) = &mut style.motion {
            for ms in [
                &mut motion.normal,
                &mut motion.hover,
                &mut motion.pressed,
                &mut motion.disabled,
            ] {
                settle(ms, |&ms| fine(ms, ms_problem(ms)), problems);
            }
        }
        style
    }
}

/// Puts what `judge` makes of `said` in its place, or nothing and its problem.
fn settle<T>(
    said: &mut Said<T>,
    judge: impl FnOnce(&T) -> Result<T, String>,
    problems: &mut Vec<String>,
) {
    let judged = said.get().map(judge);
    match judged {
        Some(Ok(value)) => *said = Said::Is(value),
        Some(Err(problem)) => {
            problems.push(problem);
            *said = Said::Unsaid;
        }
        None => {}
    }
}

/// `value`, unless it has a problem.
fn fine<T>(value: T, problem: Option<String>) -> Result<T, String> {
    problem.map_or(Ok(value), Err)
}

fn at_least_one(slice: u16) -> Result<u16, String> {
    if slice == 0 {
        Err("`slice`: expected at least 1".to_owned())
    } else {
        Ok(slice)
    }
}

fn text_size(size: u16) -> Result<u16, String> {
    if (1..=MAX_SCREEN_TEXT_SIZE).contains(&size) {
        Ok(size)
    } else {
        Err(format!("size: expected 1 to {MAX_SCREEN_TEXT_SIZE}"))
    }
}

/// An entry of a file, as its author names it.
struct Written<'a, T> {
    file: &'a str,
    author: &'a Author<'a>,
    name: &'a str,
    value: T,
}

/// What one file says of an entry.
struct Layer<'a, T> {
    file: &'a str,
    value: T,
}

/// Everything said of each entry by its whole name: what its own pack says, then what the others change,
/// in their order. `what` they are, for the errors.
fn gather<'a, T>(
    what: &'static str,
    written: Vec<Written<'a, T>>,
    errors: &mut Errors,
) -> BTreeMap<String, Vec<Layer<'a, T>>> {
    let mut found: BTreeMap<String, Vec<Layer<'a, T>>> = BTreeMap::new();
    let mut changes = Vec::new();
    for Written {
        file,
        author,
        name,
        value,
    } in written
    {
        let layer = Layer { file, value };
        match author.id(what, name) {
            Err(problem) => errors.push(error_at(file, problem)),
            // Every pack's own first: packs are not read in the order they depend on one another.
            Ok(id) if !author.owns(name) => changes.push((id, layer)),
            Ok(id) if found.contains_key(&id) => {
                errors.push(error_at(file, format!("{what} `{id}` is written twice")));
            }
            Ok(id) => {
                found.insert(id, vec![layer]);
            }
        }
    }
    for (id, layer) in changes {
        if let Some(layers) = found.get_mut(&id) {
            layers.push(layer);
        } else {
            errors.push(error_at(layer.file, format!("no {what} `{id}` to change")));
        }
    }
    found
}

fn read_file(pack: &StylePack<'_>) -> Result<StyleFile, ContentError> {
    if pack.src.len() > MAX_SCREEN_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_SCREEN_FILE_BYTES}", pack.src.len());
        return Err(error_at(pack.file, message));
    }
    let file: StyleFile = parse(pack.file, pack.src)?;
    for (what, count) in [("styles", file.styles.len()), ("colors", file.colors.len())] {
        if count > MAX_STYLE_ENTRIES {
            let message = format!("{count} {what}, at most {MAX_STYLE_ENTRIES}");
            return Err(error_at(pack.file, message));
        }
    }
    Ok(file)
}

impl Styles {
    /// The styles of `packs`, in the order their files are to be read, whose screen textures are
    /// `textures` ([`crate::screens::menu_texture_ids`]). With them, everything that was left out: a menu that uses
    /// such a style is refused.
    #[must_use]
    pub fn read(packs: &[StylePack<'_>], textures: &BTreeSet<String>) -> (Self, Vec<ContentError>) {
        let mut errors = Errors::new();
        let mut files = Vec::with_capacity(packs.len());
        for pack in packs {
            match read_file(pack) {
                Ok(found) => files.push((pack.file, Author::new(pack.manifest, textures), found)),
                Err(error) => errors.push(error),
            }
        }

        let mut written = Vec::new();
        for (file, author, found) in &files {
            for (name, color) in &found.colors {
                if is_text_color(color) {
                    written.push(Written {
                        file,
                        author,
                        name,
                        value: color.clone(),
                    });
                } else {
                    let problem = format!(
                        "color `{name}`: `{color}` is not `RRGGBB`, `RRGGBBAA` or a color of the \
                         theme"
                    );
                    errors.push(error_at(file, problem));
                }
            }
        }
        let colors: BTreeMap<String, String> = gather("color", written, &mut errors)
            .into_iter()
            .filter_map(|(id, mut layers)| Some((id, layers.pop()?.value)))
            .collect();

        let mut written = Vec::new();
        for (file, author, found) in &files {
            for (name, style) in &found.styles {
                let mut problems = Vec::new();
                if style.base.is_some() && !author.owns(name) {
                    problems.push("only the pack of a style says its `base`".to_owned());
                }
                let style = author.settled(style.clone(), &colors, &mut problems);
                let value = problems.is_empty().then_some(style);
                errors.extend(
                    (problems.iter())
                        .map(|problem| error_at(file, format!("style `{name}`: {problem}"))),
                );
                written.push(Written {
                    file,
                    author,
                    name,
                    value,
                });
            }
        }
        let layers = gather("style", written, &mut errors);
        let (mut styles, mut traces) = (BTreeMap::new(), BTreeMap::new());
        for name in layers.keys() {
            let style = whole(name, &layers, &mut errors).map(|(style, trace)| {
                traces.insert(name.clone(), trace);
                style
            });
            styles.insert(name.clone(), style);
        }
        let styles = Self {
            styles,
            traces,
            colors,
        };
        (styles, errors)
    }
}

/// The style `name` over all it is based on, and who said each property last. `None` where one of them is
/// left out: told here, once, or where it was read.
fn whole(
    name: &str,
    styles: &BTreeMap<String, Vec<Layer<'_, Option<Style>>>>,
    errors: &mut Errors,
) -> Option<(Style, Trace)> {
    let file = styles.get(name)?.first()?.file;
    let mut tell = |problem: String| {
        errors.push(error_at(file, format!("style `{name}`: {problem}")));
    };
    let mut chain = vec![name];
    let mut last = name;
    while let Some(base) = &styles.get(last)?.first()?.value.as_ref()?.base {
        let base = base.as_str();
        let path = || format!("{} > {base}", chain.join(" > "));
        if chain.contains(&base) {
            // By the first of those that go round alone.
            if base == name && chain.iter().min() == Some(&name) {
                tell(format!("its `base` comes back to itself: {}", path()));
            }
            return None;
        }
        if !styles.contains_key(base) {
            if last == name {
                tell(format!("unknown style `{base}`"));
            }
            return None;
        }
        if chain.len() == MAX_STYLE_DEPTH {
            tell(format!(
                "more than {MAX_STYLE_DEPTH} styles one on another: {}",
                path()
            ));
            return None;
        }
        chain.push(base);
        last = base;
    }
    let (mut style, mut trace) = (Style::default(), Trace::default());
    for name in chain.iter().rev() {
        let layers = styles.get(*name).into_iter().flatten();
        for (index, layer) in layers.enumerate() {
            let Some(value) = &layer.value else {
                continue;
            };
            style.wear(value);
            // The first is its own pack's.
            let by = if index == 0 {
                format!("style {name}")
            } else {
                format!("style {name}, changed by {}", layer.file)
            };
            trace.wear(value, &by);
        }
    }
    Some((style, trace))
}
