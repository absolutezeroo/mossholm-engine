//! Reads and checks the screens of a set of packs, every error collected.

use std::collections::{BTreeMap, BTreeSet};

use serde::de::DeserializeOwned;

use game_voxel::registry::is_valid_name;

use super::choice;
use super::component::{Origins, written_name};
use super::contexts::Context;
use super::definition::AS_GIVEN;
use super::effects::{BoxGradient, FrameShadow, MAX_BREATHING, WordShadow};
use super::hud::{HUD, HudCondition, full_name, said_of};
use super::menu::{ListSpec, MenuSpec};
use super::motion::{
    ButtonMotion, ButtonStates, MAX_APPEARS_SHIFT, MAX_MOTION_MS, MAX_STATE_SHIFT, Opening,
    shift_problem,
};
use super::place;
use super::provenance;
use super::responsive;
use super::{
    Accepts, Click, ConfirmDef, Element, ElementKind, Errors, Focus, ImageFit, InputDef, InputKind,
    Length, ListDef, MAX_ACCEPTED, MAX_COLUMN_TEXT, MAX_GRID_KINDS, MAX_GRID_SIDE,
    MAX_INPUT_OPTIONS, MAX_INPUT_REASONS, MAX_LIST_COLUMNS, MAX_PREVIEW_FALLBACKS,
    MAX_SCREEN_DEPTH, MAX_SCREEN_ELEMENTS, MAX_SCREEN_FILE_BYTES, MAX_SCREEN_INPUTS,
    MAX_SCREEN_LISTS, MAX_SCREEN_NAME_BYTES, MAX_SCREEN_NAMES, MAX_SCREEN_SLOTS, MAX_SCREEN_TEXT,
    MAX_SCREEN_TEXT_SIZE, MAX_WORN_SLOTS, SCREEN_CANVAS, Screen, ScreenDef, ScreenLook, ScreenPack,
    Screens, SlotGroup, SlotHolder, SlotLook, Tip, ValueKind, is_color,
};
use crate::{
    ContentError, LoadError, file_stem,
    lang::{MAX_TEXT_ARGS, is_text_key},
    pack::{PackManifest, is_valid_pack_id},
    parse_ron_with,
};

/// Every screen of `packs` by `pack:name`.
pub fn load_screens<S: AsRef<str>>(packs: &[ScreenPack<'_, S>]) -> Result<Screens, LoadError> {
    let mut errors = Errors::new();
    let textures: BTreeSet<String> = packs
        .iter()
        .flat_map(|pack| texture_ids(pack, &mut errors))
        .collect();
    let mut screens = Screens::new();
    for pack in packs {
        // Names whose definition is there but too large to read or does not parse: their looks
        // are not "without one".
        let mut broken: BTreeSet<&str> = pack
            .definitions
            .iter()
            .filter(|(_, src)| src.as_ref().len() > MAX_SCREEN_FILE_BYTES)
            .filter_map(|(name, _)| file_stem(name.as_ref(), "ron"))
            .collect();
        let dir = format!("{}/screens", pack.dir);
        for (name, file, src) in files(&dir, pack.definitions, &mut errors) {
            match parse::<ScreenDef>(&file, src) {
                Ok(definition) => {
                    check_definition(&file, &definition, &mut errors);
                    let screen = Screen {
                        definition,
                        look: None,
                    };
                    screens.insert(format!("{}:{name}", pack.manifest.id), screen);
                }
                Err(error) => {
                    errors.push(error);
                    broken.insert(name);
                }
            }
        }
        let dir = format!("{}/assets/screens", pack.dir);
        for (name, file, src) in files(&dir, pack.looks, &mut errors) {
            let mut look = match parse::<ScreenLook>(&file, src) {
                Ok(look) => look,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            match screens.get_mut(&format!("{}:{name}", pack.manifest.id)) {
                Some(screen) => {
                    LookCheck::run(
                        &file,
                        pack.manifest,
                        (&textures, &BTreeSet::new()),
                        (&screen.definition, None),
                        (&look, &Origins::default()),
                        &mut errors,
                    );
                    provenance::mark(&mut look, &file, &Origins::default(), Vec::new());
                    screen.look = Some(look);
                }
                None if broken.contains(name) => {}
                None => errors.push(error_at(
                    &file,
                    format!("no definition `screens/{name}.ron` for this look"),
                )),
            }
        }
    }
    if errors.is_empty() {
        Ok(screens)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// The definitions of one pack's `screens/` files by stem, checked as [`load_screens`] checks
/// them, every problem added to `errors`: what a world's content holds of its screens.
pub(crate) fn load_definitions<S: AsRef<str>>(
    dir: &str,
    definitions: &[(S, S)],
    errors: &mut Errors,
) -> Vec<(String, ScreenDef)> {
    let dir = format!("{dir}/screens");
    let mut loaded = Vec::with_capacity(definitions.len());
    for (name, file, src) in files(&dir, definitions, errors) {
        match parse::<ScreenDef>(&file, src) {
            Ok(definition) => {
                check_definition(&file, &definition, errors);
                loaded.push((name.to_owned(), definition));
            }
            Err(error) => errors.push(error),
        }
    }
    loaded
}

pub(super) fn error_at(at: &str, message: String) -> ContentError {
    ContentError::Screen {
        at: at.to_owned(),
        message,
    }
}

/// `(stem, shown path, contents)` of the files of `dir` that may be parsed.
fn files<'a, S: AsRef<str>>(
    dir: &str,
    files: &'a [(S, S)],
    errors: &mut Errors,
) -> Vec<(&'a str, String, &'a str)> {
    let mut kept = Vec::new();
    for (name, src) in files {
        let (name, src) = (name.as_ref(), src.as_ref());
        let file = format!("{dir}/{name}");
        let Some(stem) = file_stem(name, "ron") else {
            errors.push(ContentError::InvalidFileName {
                file,
                extension: "ron",
            });
            continue;
        };
        if src.len() > MAX_SCREEN_FILE_BYTES {
            let message = format!("{} bytes, at most {MAX_SCREEN_FILE_BYTES}", src.len());
            errors.push(error_at(&file, message));
            continue;
        }
        kept.push((stem, file, src));
    }
    kept
}

fn texture_ids<S: AsRef<str>>(pack: &ScreenPack<'_, S>, errors: &mut Errors) -> Vec<String> {
    let mut ids = Vec::new();
    for name in pack.textures {
        match file_stem(name.as_ref(), "png") {
            Some(stem) => ids.push(format!("{}:{stem}", pack.manifest.id)),
            None => errors.push(ContentError::InvalidFileName {
                file: format!("{}/assets/textures/gui/{}", pack.dir, name.as_ref()),
                extension: "png",
            }),
        }
    }
    ids
}

pub(super) fn parse<T: DeserializeOwned>(file: &str, src: &str) -> Result<T, ContentError> {
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, src).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

/// Whether a screen may call something `name`.
pub(super) fn is_name(name: &str) -> bool {
    is_valid_pack_id(name) && name.len() <= MAX_SCREEN_NAME_BYTES
}

fn check_name(file: &str, name: &str, seen: &mut BTreeSet<String>, errors: &mut Errors) {
    if !is_name(name) {
        let message = format!("`{name}`: expected 1 to {MAX_SCREEN_NAME_BYTES} of `[a-z0-9_]`");
        errors.push(error_at(file, message));
    } else if !seen.insert(name.to_owned()) {
        errors.push(error_at(file, format!("`{name}` is already used")));
    }
}

/// Why what `group` says of a grid cannot be.
fn grid_problem(group: &SlotGroup) -> Option<String> {
    let (columns, side) = (group.width(), u16::from(MAX_GRID_SIDE));
    let says = group.columns != 0 || !group.makes.is_empty();
    match group.from {
        SlotHolder::Player | SlotHolder::Held if says => {
            return Some(
                "`columns` and `makes` are of a group `from: Grid` or `from: Block`".to_owned(),
            );
        }
        SlotHolder::Worn if says => {
            return Some("`columns` and `makes` are not of a group `from: Worn`".to_owned());
        }
        SlotHolder::Player | SlotHolder::Worn | SlotHolder::Held => return None,
        SlotHolder::Block if !says => return None,
        SlotHolder::Grid if group.columns == 0 => {
            return Some(format!("a grid has 1 to {side} `columns`, that fill rows"));
        }
        SlotHolder::Block | SlotHolder::Grid => {}
    }
    let whole = (1..=side).contains(&columns)
        && group.count.checked_rem(columns) == Some(0)
        && group.count <= columns * side;
    if !whole {
        return Some(format!(
            "a grid has 1 to {side} `columns`, and a `count` that fills 1 to {side} rows of them"
        ));
    }
    let kinds: BTreeSet<&str> = group.makes.iter().map(String::as_str).collect();
    let named = (1..=MAX_GRID_KINDS).contains(&group.makes.len())
        && kinds.len() == group.makes.len()
        && kinds.into_iter().all(is_valid_name);
    (!named).then(|| {
        format!("`makes` has 1 to {MAX_GRID_KINDS} kinds of place, `pack:name`, each once")
    })
}

/// Why what `group` says it accepts cannot be; its names are looked for once the items are read
/// (`slot_rules`).
fn accepts_problem(group: &SlotGroup) -> Option<String> {
    if group.accepts != Accepts::Anything && group.from != SlotHolder::Block {
        return Some("`accepts` is of a group `from: Block`".to_owned());
    }
    let Accepts::Items(names) = &group.accepts else {
        return None;
    };
    let each: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    let named = (1..=MAX_ACCEPTED).contains(&names.len())
        && each.len() == names.len()
        && (each.into_iter()).all(|name| is_valid_name(name.strip_prefix('#').unwrap_or(name)));
    (!named).then(|| {
        format!(
            "`accepts` has 1 to {MAX_ACCEPTED} items `pack:name` or tags `#pack:name`, each once"
        )
    })
}

/// Why the slots that `group` shows of those where things are worn cannot be. A file names them, and a snapshot
/// numbers them: `crate::worn` goes from one to the other.
fn worn_problem(group: &SlotGroup) -> Option<String> {
    if group.from != SlotHolder::Worn {
        let says = !group.slots.is_empty() || !group.worn.is_empty();
        return says.then(|| "`slots` is of a group `from: Worn`".to_owned());
    }
    if usize::from(group.count) != group.worn.len() {
        return Some("a group `from: Worn` has as many slots as it shows: no `count`".to_owned());
    }
    let numbers: BTreeSet<u16> = group.worn.iter().map(|place| place.number).collect();
    if numbers.len() != group.worn.len() || numbers.iter().any(|slot| *slot >= MAX_WORN_SLOTS) {
        return Some(format!("shows a slot twice, or one past {MAX_WORN_SLOTS}"));
    }
    if !(group.worn.iter()).all(|place| is_valid_name(&place.slot)) {
        return Some("shows a slot whose name is none".to_owned());
    }
    let names: BTreeSet<&str> = group.slots.iter().map(String::as_str).collect();
    let named = names.len() == group.slots.len()
        && names.len() <= usize::from(MAX_WORN_SLOTS)
        && names.into_iter().all(is_valid_name);
    (!named).then(|| format!("`slots` has {MAX_WORN_SLOTS} slots `pack:name` at most, each once"))
}

/// The rules a definition is held to, from a file or from a snapshot.
pub(crate) fn check_definition(file: &str, definition: &ScreenDef, errors: &mut Errors) {
    for (list, len, most) in [
        ("slots", definition.slots.len(), MAX_SCREEN_NAMES),
        ("values", definition.values.len(), MAX_SCREEN_NAMES),
        ("actions", definition.actions.len(), MAX_SCREEN_NAMES),
        ("inputs", definition.inputs.len(), MAX_SCREEN_INPUTS),
        ("lists", definition.lists.len(), MAX_SCREEN_LISTS),
    ] {
        if len > most {
            let message = format!("{len} {list}, at most {most}");
            errors.push(error_at(file, message));
        }
    }
    let grids = definition.slots.iter();
    let grids = grids.filter(|group| group.from == SlotHolder::Grid).count();
    if grids > 1 {
        errors.push(error_at(
            file,
            format!("{grids} groups `from: Grid`, at most 1"),
        ));
    }
    if definition.slots_of(SlotHolder::Block) > 0 && definition.slots_of(SlotHolder::Held) > 0 {
        let message =
            "a screen opens on a block or on an item: not both `from: Block` and `from: Held`";
        errors.push(error_at(file, message.to_owned()));
    }
    let mut groups = BTreeSet::new();
    let mut total = 0_u32;
    for group in &definition.slots {
        check_name(file, &group.name, &mut groups, errors);
        total = total.saturating_add(u32::from(group.count));
        if group.count == 0 && group.from != SlotHolder::Worn {
            let message = format!("`{}`: 1 to {MAX_SCREEN_SLOTS} slots", group.name);
            errors.push(error_at(file, message));
        }
        for problem in grid_problem(group)
            .into_iter()
            .chain(accepts_problem(group))
            .chain(worn_problem(group))
        {
            errors.push(error_at(file, format!("`{}`: {problem}", group.name)));
        }
    }
    if total > u32::from(MAX_SCREEN_SLOTS) {
        let message = format!("{total} slots, 1 to {MAX_SCREEN_SLOTS}");
        errors.push(error_at(file, message));
    }
    let mut values = BTreeSet::new();
    for value in &definition.values {
        check_name(file, &value.name, &mut values, errors);
        if let Some(problem) = value_problem(value.kind, MAX_SCREEN_TEXT) {
            errors.push(error_at(
                file,
                format!("`{}`: expected {problem}", value.name),
            ));
        }
    }
    let mut actions = BTreeSet::new();
    for action in &definition.actions {
        check_name(file, action, &mut actions, errors);
    }
    for input in &definition.inputs {
        // A `Text`, a condition and a confirmation go by either's name.
        check_name(file, &input.name, &mut values, errors);
        check_input(file, definition, input, errors);
    }
    for list in &definition.lists {
        check_name(file, &list.name, &mut values, errors);
        check_list(file, list, errors);
        let of_it =
            |input: &&InputDef| matches!(&input.kind, InputKind::Row { of } if *of == list.name);
        let times = definition.inputs.iter().filter(of_it).count();
        if times > 1 {
            // A row shows whether it is the one chosen: there is one answer.
            let message = format!("{times} inputs are a row of `{}`, at most 1", list.name);
            errors.push(error_at(file, message));
        }
    }
    check_confirms(file, definition, errors);
}

/// What a value of that kind should have been; a text has `most_text` characters at most.
fn value_problem(kind: ValueKind, most_text: u16) -> Option<String> {
    match kind {
        ValueKind::Number { min, max } if min >= max => Some("min below max".to_owned()),
        ValueKind::Text { max_length } if !(1..=most_text).contains(&max_length) => {
            Some(format!("max_length of 1 to {most_text}"))
        }
        _ => None,
    }
}

/// The rules one list is held to, but for its name.
fn check_list(file: &str, list: &ListDef, errors: &mut Errors) {
    let mut wrong = |message: String| {
        errors.push(error_at(file, format!("`{}`: {message}", list.name)));
    };
    if !(1..=MAX_LIST_COLUMNS).contains(&list.columns.len()) {
        let columns = list.columns.len();
        wrong(format!(
            "{columns} columns, expected 1 to {MAX_LIST_COLUMNS}"
        ));
    }
    if list.reasons.len() > MAX_INPUT_REASONS {
        let reasons = list.reasons.len();
        wrong(format!("{reasons} reasons, at most {MAX_INPUT_REASONS}"));
    }
    for column in &list.columns {
        // By its `id` a script tells a row from the others.
        if column.name == "id" || choice::FOLLOWED.contains(&column.name.as_str()) {
            wrong(format!("a row has its own `{}`: no column", column.name));
        }
        if let Some(problem) = value_problem(column.kind, MAX_COLUMN_TEXT) {
            wrong(format!("`{}`: expected {problem}", column.name));
        }
    }
    let (mut columns, mut words) = (BTreeSet::new(), BTreeSet::new());
    for column in &list.columns {
        check_name(file, &column.name, &mut columns, errors);
    }
    for word in &list.reasons {
        check_name(file, word, &mut words, errors);
    }
    check_arranged(file, list, errors);
}

/// What the player looks through and puts in order are columns, each once.
fn check_arranged(file: &str, list: &ListDef, errors: &mut Errors) {
    let mut wrong = |message: String| {
        errors.push(error_at(file, format!("`{}`: {message}", list.name)));
    };
    let kind = |name: &str| {
        let mut columns = list.columns.iter();
        columns.find(|column| column.name == name).map(|it| it.kind)
    };
    for (what, names) in [("search", &list.search), ("orders", &list.orders)] {
        let mut seen = BTreeSet::new();
        for name in names {
            if !seen.insert(name.as_str()) {
                wrong(format!("{what}: `{name}` is there twice"));
            }
            match kind(name) {
                None => wrong(format!("{what}: unknown column `{name}`")),
                Some(ValueKind::Number { .. } | ValueKind::Flag) if what == "search" => {
                    wrong(format!("search: `{name}` is neither a text nor an item"));
                }
                // The word of its order would be that of the rows as they were given.
                Some(_) if what == "orders" && name == AS_GIVEN => {
                    wrong(format!("orders: a column called `{name}`"));
                }
                Some(_) => {}
            }
        }
    }
}

/// The rules one input is held to, but for its name.
fn check_input(file: &str, definition: &ScreenDef, input: &InputDef, errors: &mut Errors) {
    let mut words = BTreeSet::new();
    let mut wrong = |message: String| {
        errors.push(error_at(file, format!("`{}`: {message}", input.name)));
    };
    let (options, start) = match &input.kind {
        InputKind::Choice { options, start } => (options, start),
        InputKind::Row { of } => {
            if !definition.lists.iter().any(|list| list.name == *of) {
                wrong(format!("unknown list `{of}`"));
            }
            if !input.reasons.is_empty() {
                wrong(format!("`reasons` go in the list `{of}`"));
            }
            return;
        }
    };
    if !(2..=MAX_INPUT_OPTIONS).contains(&options.len()) {
        wrong(format!(
            "{} options, expected 2 to {MAX_INPUT_OPTIONS}",
            options.len()
        ));
    }
    if let Some(start) = start
        && !options.contains(start)
    {
        wrong(format!("starts on `{start}`, which is none of its options"));
    }
    if input.reasons.len() > MAX_INPUT_REASONS {
        wrong(format!(
            "{} reasons, at most {MAX_INPUT_REASONS}",
            input.reasons.len()
        ));
    }
    // Both are worded beside each other in the language files.
    for word in options.iter().chain(&input.reasons) {
        check_name(file, word, &mut words, errors);
    }
}

/// The rules `confirms` is held to.
fn check_confirms(file: &str, definition: &ScreenDef, errors: &mut Errors) {
    let mut wrong = |message: String| errors.push(error_at(file, message));
    let mut committed = BTreeSet::new();
    for ConfirmDef { action, of } in &definition.confirms {
        if !definition.actions.contains(action) {
            wrong(format!("confirms: unknown action `{action}`"));
        } else if !committed.insert(action.as_str()) {
            wrong(format!("confirms: `{action}` is there twice"));
        }
        let names: BTreeSet<&str> = of.iter().map(String::as_str).collect();
        if names.is_empty() || names.len() != of.len() {
            wrong(format!(
                "confirms `{action}`: `of` names at least one input or value, each once"
            ));
        }
        for name in names {
            let known = (definition.inputs.iter().map(|input| &input.name))
                .chain(definition.values.iter().map(|value| &value.name))
                .any(|held| held == name);
            if !known {
                wrong(format!(
                    "confirms `{action}`: unknown input or value `{name}`"
                ));
            }
        }
    }
}

/// The theme's colours words may be drawn in, by the names of its fields.
const THEME_COLORS: [&str; 8] = [
    "text",
    "notice_text",
    "faint_text",
    "backdrop",
    "button_hovered",
    "focus",
    "button_border",
    "console_background",
];

/// Whether words may be drawn in `color`: a code, or the name of one of the theme's.
pub(super) fn is_text_color(color: &str) -> bool {
    THEME_COLORS.contains(&color) || is_color(color)
}

/// What a look may ask of an input, after its name and a dot.
const INPUT_STATES: [&str; 2] = ["waiting", "refused"];
/// What a look may ask of an action of `confirms`, likewise: one of them holds at any time.
const ACTION_STATES: [&str; 4] = ["due", "ready", "changed", "sent"];
/// The words of an input that a `Text` shows, likewise. A row of a list has no word of its own.
const INPUT_WORDS: [&str; 2] = ["choice", "why"];
/// What a look may ask of a list, likewise: one of them or none holds.
const LIST_STATES: [&str; 2] = ["loading", "empty"];
/// Of a list with a `search`: `no_match` is one of those above.
const SEARCH_STATES: [&str; 2] = ["searching", "no_match"];
/// What a look may ask of a row inside it, by its name alone.
const ROW_STATES: [&str; 4] = ["chosen", "other", "allowed", "refused"];

/// One look checked against its definition, or a menu's against what the engine gives it.
pub(super) struct LookCheck<'a> {
    file: &'a str,
    pack: &'a str,
    /// The packs this one may take textures from: itself and what it depends on.
    reach: BTreeSet<&'a str>,
    textures: &'a BTreeSet<String>,
    /// The textures its styles brought, judged where the styles are written.
    styled: &'a BTreeSet<String>,
    definition: &'a ScreenDef,
    /// Set while a menu's look is checked.
    menu: Option<&'a MenuSpec>,
    /// The list whose item the elements checked are of.
    item: Option<&'a ListSpec>,
    /// Inside a `Scroll`, whose elements are built again and again.
    scrolled: bool,
    /// The elements that breathe.
    breathing: usize,
    /// Inside an `Actions`, beside its Popup: a button may open it.
    opens: bool,
    names: BTreeSet<String>,
    /// The elements clicks refer to, checked once every name is known.
    referred: Vec<&'a str>,
    /// The slots already placed, by group.
    placed: BTreeMap<&'a str, BTreeSet<u16>>,
    elements: usize,
    origins: &'a Origins,
    /// The components the element checked came from.
    origin: Option<&'a str>,
    book: Shelf,
    catalogue: Shelf,
    discards: usize,
    /// How often each input of the definition is drawn, in its order.
    drawn: Vec<usize>,
    /// How often each of its lists is, and its search and its order.
    listed: Vec<usize>,
    searched: Vec<usize>,
    ordered: Vec<usize>,
    /// The list of the screen whose row the elements checked are in.
    row: Option<&'a ListDef>,
    errors: &'a mut Errors,
}

/// How many of each part of the recipe book, or of the catalogue, a look has.
#[derive(Clone, Copy, Default)]
struct Shelf {
    lists: usize,
    searches: usize,
    tabs: usize,
}

impl<'a> LookCheck<'a> {
    pub(super) fn run(
        file: &'a str,
        manifest: &'a PackManifest,
        (textures, styled): (&'a BTreeSet<String>, &'a BTreeSet<String>),
        (definition, menu): (&'a ScreenDef, Option<&'a MenuSpec>),
        (look, origins): (&'a ScreenLook, &'a Origins),
        errors: &'a mut Errors,
    ) {
        let own = manifest.id.as_str();
        let mut check = LookCheck {
            file,
            pack: own,
            reach: std::iter::once(own)
                .chain(manifest.depends.iter().map(|dep| dep.id.as_str()))
                .collect(),
            textures,
            styled,
            definition,
            menu,
            item: None,
            scrolled: false,
            breathing: 0,
            opens: false,
            names: BTreeSet::new(),
            referred: Vec::new(),
            placed: BTreeMap::new(),
            elements: 0,
            origins,
            origin: None,
            book: Shelf::default(),
            catalogue: Shelf::default(),
            discards: 0,
            drawn: vec![0; definition.inputs.len()],
            listed: vec![0; definition.lists.len()],
            searched: vec![0; definition.lists.len()],
            ordered: vec![0; definition.lists.len()],
            row: None,
            errors,
        };
        check.color(look.backdrop.as_deref());
        check.slot_look(&look.slot);
        if let Some(appears) = &look.appears {
            check.appears(appears);
        }
        check.element(&look.root, 1);
        check.origin = None;
        if let Some(short) = &look.short {
            check.element(short, 1);
            check.origin = None;
        }
        let of = menu.map_or("", |menu| menu.name);
        let shown_over = check.is_hud() || place::ARRANGED.contains(&of);
        let shortens = !place::NEVER_LEFT_OUT.contains(&of);
        place::check(look, (shown_over, shortens), &mut |message| {
            check.error(message);
        });
        // One that is placed is as large as what it holds: no rule could measure the room it leaves.
        let takes_rules = menu.is_some() && !check.is_hud() && look.place.is_none();
        if let Some(room) = look.least_room {
            responsive::check_least(room, takes_rules, &mut |message| check.error(message));
        }
        let mut tell = |index, message| check.error(origins.tell(index, message));
        if menu.is_none() {
            responsive::check_screen(&look.root, &mut tell);
        } else {
            responsive::check(&look.root, takes_rules, &mut tell);
        }
        if let Some(short) = &look.short {
            responsive::check(short, false, &mut |_, message| check.error(message));
        }
        if menu.is_some() && look.root.kind != ElementKind::Panel {
            check.error("a menu's root is a Panel".to_owned());
        }
        if check.elements > MAX_SCREEN_ELEMENTS {
            let message = format!("{} elements, at most {MAX_SCREEN_ELEMENTS}", check.elements);
            check.error(message);
        }
        check.whole_shelf(check.book, ["Recipes", "RecipeSearch", "RecipeTabs"]);
        check.whole_shelf(
            check.catalogue,
            ["Catalogue", "CatalogueSearch", "CatalogueTabs"],
        );
        if check.breathing > MAX_BREATHING {
            let message = format!(
                "{} elements breathe, at most {MAX_BREATHING}",
                check.breathing
            );
            check.error(message);
        }
        if check.discards > 1 {
            check.error("one Discard at most".to_owned());
        }
        for (input, times) in (definition.inputs.iter()).zip(std::mem::take(&mut check.drawn)) {
            if times != 1 && matches!(input.kind, InputKind::Choice { .. }) {
                check.error(format!(
                    "the input `{}` is drawn {times} times, expected once",
                    input.name
                ));
            }
        }
        for (list, times) in (definition.lists.iter()).zip(std::mem::take(&mut check.listed)) {
            if times != 1 {
                check.error(format!(
                    "the list `{}` is drawn {times} times, expected once",
                    list.name
                ));
            }
        }
        let searched = std::mem::take(&mut check.searched);
        let ordered = std::mem::take(&mut check.ordered);
        for (what, each) in [("search", searched), ("order", ordered)] {
            for (list, times) in definition.lists.iter().zip(each) {
                if times > 1 {
                    check.error(format!(
                        "the {what} of `{}` is drawn {times} times, at most once",
                        list.name
                    ));
                }
            }
        }
        let orders = definition.lists.iter().any(|list| !list.orders.is_empty());
        if menu.is_none() && (orders || !definition.inputs.is_empty()) {
            choice::check(&look.root, false, file, check.errors);
        }
        for name in std::mem::take(&mut check.referred) {
            if !check.names.contains(name) {
                check.error(format!("unknown element `{name}`"));
            }
        }
    }

    fn error(&mut self, message: String) {
        let message = match self.origin {
            Some(origin) => format!("in {origin}: {message}"),
            None => message,
        };
        self.errors.push(error_at(self.file, message));
    }

    fn element(&mut self, element: &'a Element, depth: usize) {
        self.origin = self.origins.of(self.elements);
        self.elements += 1;
        if let Some(name) = &element.name {
            // That of a component's element has more before it.
            let written = if self.origin.is_some() {
                written_name(name)
            } else {
                name
            };
            if !is_name(written) {
                self.error(format!(
                    "`{written}`: expected 1 to {MAX_SCREEN_NAME_BYTES} of `[a-z0-9_]`"
                ));
            } else if !self.names.insert(name.clone()) {
                self.error(format!("`{written}` is already used"));
            }
        }
        for length in [element.layout.width, element.layout.height] {
            if let Some(Length::Percent(percent @ 101..)) = length {
                self.error(format!("{percent} percent: expected 0 to 100"));
            }
        }
        if let Some(texture) = &element.image {
            self.texture(texture);
        }
        // A menu's are put in place before it is checked.
        if element.style.is_some() || element.set.is_some() {
            self.error("`style` and `set` are of a menu, so far".to_owned());
        }
        if let Some(menu) = self.menu {
            // What a menu does not show is not built: nothing of it can be shown later.
            if element.enabled_if.is_some() || !element.visible {
                self.error("a menu takes neither `enabled_if` nor `visible: false`".to_owned());
            }
            if let Some(condition) = &element.visible_if
                && !self.is_condition(menu, condition)
            {
                self.error(format!("unknown condition `{condition}`"));
            }
        } else {
            for flag in [&element.visible_if, &element.enabled_if]
                .into_iter()
                .flatten()
            {
                let of_row = self.row.is_some() && ROW_STATES.contains(&flag.as_str());
                if of_row || self.is_state(flag) {
                    continue;
                }
                if self.held(flag).is_some_and(|kind| kind != ValueKind::Flag) {
                    self.error(format!("value `{flag}` is not a flag"));
                }
            }
        }
        self.kind(&element.kind);
        if self.menu.is_none() {
            self.listing(element);
            if element.enabled_if.is_some()
                && matches!(
                    element.kind,
                    ElementKind::TextField { .. } | ElementKind::Cycler { .. }
                )
            {
                self.error("a search and an order can always be used: no `enabled_if`".to_owned());
            }
        }
        self.tip(element);
        self.breathes(element);
        self.drawing(element);
        self.frame(element);
        if element.children.is_empty() {
            return;
        }
        if depth >= MAX_SCREEN_DEPTH {
            self.error(format!("more than {MAX_SCREEN_DEPTH} elements deep"));
            return;
        }
        let (outer, menu, opens) = (self.item, self.menu, self.opens);
        let (scrolled, row) = (self.scrolled, self.row);
        self.scrolled |= element.kind == ElementKind::Scroll;
        match element.kind {
            ElementKind::Actions => self.opens = true,
            ElementKind::Popup => self.opens = false,
            _ => {}
        }
        if matches!(
            element.kind,
            ElementKind::Dropdown { .. } | ElementKind::Radio { .. }
        ) {
            // Of a menu or of a screen, what is in a choice is the same.
            (self.item, self.menu) = (Some(&choice::CHOICE), Some(&choice::INSIDE));
        } else if let ElementKind::List { of } = &element.kind
            && self.menu.is_none()
        {
            self.row = self.definition.list(of).map(|(_, list)| list);
        } else if let ElementKind::List { of } | ElementKind::Template { of } = &element.kind {
            let found = self
                .menu
                .and_then(|menu| menu.lists.iter().find(|list| list.name == of));
            self.item = found.or(outer);
        }
        for child in &element.children {
            self.element(child, depth + 1);
        }
        (self.item, self.menu, self.opens) = (outer, menu, opens);
        (self.scrolled, self.row) = (scrolled, row);
    }

    /// What a `Scroll`, a `List` and what is in a row are held to in a mod's screen.
    fn listing(&mut self, element: &'a Element) {
        if self.row.is_some() && (element.name.is_some() || !element.visible) {
            self.error(
                "an element of a row takes neither `name` nor `visible: false`: there are as many as rows"
                    .to_owned(),
            );
        }
        match &element.kind {
            ElementKind::Scroll => {
                if self.scrolled {
                    self.error("a Scroll in a Scroll".to_owned());
                }
                if element.layout.height.is_none() && !element.layout.grow {
                    self.error("a Scroll needs a `height`, or `grow: true`".to_owned());
                }
            }
            // One in a row is refused already.
            ElementKind::List { of } if self.row.is_none() => {
                let Some((at, _)) = self.definition.list(of) else {
                    self.error(format!("unknown list `{of}`"));
                    return;
                };
                if let Some(times) = self.listed.get_mut(usize::from(at)) {
                    *times += 1;
                }
                if !self.scrolled {
                    self.error(format!("the list `{of}` goes in a Scroll"));
                }
                let asked = self.definition.row_input(of).is_some();
                if asked && !choice::chooses(&element.children) {
                    self.error(format!(
                        "a row of `{of}` has a Button that does `choose`, `chosen` or `other`"
                    ));
                }
            }
            _ => {}
        }
    }

    /// What stands for `{0}`, `{1}`... in a text of the language files.
    fn with(&mut self, names: &[String], has_text: bool) {
        if names.is_empty() {
            return;
        }
        if !has_text {
            self.error("`with` is of a `text`: what stands for its `{0}`, `{1}`...".to_owned());
        }
        if names.len() > MAX_TEXT_ARGS {
            self.error(format!(
                "with: {} names, at most {MAX_TEXT_ARGS}",
                names.len()
            ));
        }
        if self.is_hud() {
            for name in names {
                self.gauge(said_of(name).0);
            }
        } else if self.menu.is_some() {
            self.error("`with` is of a mod's screen and of a display, so far".to_owned());
        } else {
            for name in names {
                let fits = match self.column(name) {
                    Some(kind) => kind != ValueKind::Flag,
                    None => match self.value(name) {
                        Some(kind) => !matches!(kind, ValueKind::Flag | ValueKind::Item),
                        // Told already.
                        None => true,
                    },
                };
                if !fits {
                    self.error(format!(
                        "with: `{name}` is not a text, a number nor an item of the row"
                    ));
                }
            }
        }
    }

    /// The kind of the column `name` of the row the elements are in, or else of the value of the screen.
    fn held(&mut self, name: &str) -> Option<ValueKind> {
        self.column(name).or_else(|| self.value(name))
    }

    fn column(&self, name: &str) -> Option<ValueKind> {
        let mut columns = self.row?.columns.iter();
        columns
            .find(|column| column.name == name)
            .map(|column| column.kind)
    }

    /// Whether `value` is a word that a row has beside its columns: why it is refused, or the name of an item in it.
    fn is_of_row(&self, value: &str) -> bool {
        let named = |column: &str| self.column(column) == Some(ValueKind::Item);
        self.row.is_some() && (value == "why" || value.strip_suffix(".name").is_some_and(named))
    }

    fn breathes(&mut self, element: &Element) {
        let Some(breathes) = element.breathes else {
            return;
        };
        self.breathing += 1;
        // Those without actions are drawn over the game, whose player looks elsewhere.
        if !self.menu.is_some_and(|menu| !menu.actions.is_empty()) {
            self.error("only an element of a menu with buttons `breathes`".to_owned());
        } else if self.scrolled || self.item.is_some() {
            self.error("nothing `breathes` in a Scroll nor in a List".to_owned());
        }
        for problem in breathes.problems(element) {
            self.error(problem);
        }
    }

    fn tip(&mut self, element: &Element) {
        let Some(tip) = &element.tip else {
            return;
        };
        if self.menu.is_none() || self.is_hud() {
            self.error("a `tip` is of a menu's element".to_owned());
            return;
        }
        if matches!(
            element.kind,
            ElementKind::Scroll
                | ElementKind::Popup
                | ElementKind::Template { .. }
                | ElementKind::Slot { .. }
        ) {
            self.error("no `tip` on a Scroll, a Popup, a Template nor a Slot".to_owned());
        }
        match tip {
            Tip::Text(text) => self.text_key(text),
            Tip::Value(value) => {
                let of_item = (self.item).is_some_and(|list| list.values.contains(&value.as_str()));
                if !of_item {
                    self.error(format!(
                        "tip: `{value}` is no value of the item the element is in"
                    ));
                }
            }
        }
    }

    /// Whether what is checked is a display over the game, which reads gauges.
    fn is_hud(&self) -> bool {
        self.menu.is_some_and(|menu| menu.name == HUD.name)
    }

    fn is_condition(&self, menu: &MenuSpec, condition: &str) -> bool {
        if !self.is_hud() {
            let of_item = (self.item).is_some_and(|list| list.conditions.contains(&condition));
            return of_item || menu.conditions.contains(&condition);
        }
        match HudCondition::parse(self.pack, condition) {
            Some(HudCondition::Compares(gauge, ..)) => self.is_gauge(&gauge),
            // Whether the display shows anything that has flags is judged with its file.
            Some(HudCondition::Mode(_) | HudCondition::Flag(_)) => true,
            None => false,
        }
    }

    /// Whether `gauge` may name one: in a form a gauge's name has, of a pack this one may use.
    /// Whether that pack has it is known in a world alone.
    fn is_gauge(&self, gauge: &str) -> bool {
        let name = full_name(self.pack, gauge);
        is_valid_name(&name)
            && name
                .split_once(':')
                .is_some_and(|(pack, _)| self.reach.contains(pack))
    }

    fn gauge(&mut self, gauge: &str) {
        if !self.is_gauge(gauge) {
            self.error(format!(
                "`{gauge}`: expected the name of a gauge of this pack, or `pack:name` of one it \
                 depends on"
            ));
        }
    }

    fn kind(&mut self, kind: &'a ElementKind) {
        let context = match self.menu {
            Some(_) if self.is_hud() => Context::Display,
            Some(_) => Context::Menu,
            None if self.row.is_some() => Context::Row,
            None => Context::Screen,
        };
        if let Some(problem) = context.refuses(kind) {
            self.error(problem);
            return;
        }
        match kind {
            // Those of the files are refused above: others are in their place before a look is judged.
            ElementKind::Panel
            | ElementKind::Scroll
            | ElementKind::Popup
            | ElementKind::Component { .. }
            | ElementKind::Part { .. } => {}
            ElementKind::TextField { of, size, hint } => {
                if self.menu.is_none() {
                    self.search(of);
                } else {
                    self.widget("field", of);
                }
                self.text_size(*size);
                if let Some(hint) = hint {
                    self.text_key(hint);
                }
            }
            ElementKind::Switch { of } => self.widget("switch", of),
            ElementKind::Dropdown { of } | ElementKind::Radio { of } if self.menu.is_none() => {
                self.input(of);
            }
            ElementKind::Cycler { of } if self.menu.is_none() => {
                if !self.order(of) {
                    self.error(format!(
                        "unknown order `{of}`: a Cycler is `<list>.order`, of a list with `orders`"
                    ));
                }
            }
            ElementKind::Cycler { of }
            | ElementKind::Dropdown { of }
            | ElementKind::Radio { of } => self.widget("cycler", of),
            ElementKind::Actions => {
                let may = |list: &ListSpec| choice::WITH_ACTIONS.contains(&list.name);
                if !self.item.is_some_and(may) {
                    self.error("Actions goes in an item of the list `worlds`".to_owned());
                }
            }
            ElementKind::Tabs { of } => self.widget("tabs", of),
            ElementKind::Setting { of } => self.widget("setting", of),
            // A screen's is judged with its element.
            ElementKind::List { .. } if self.menu.is_none() => {}
            ElementKind::List { of } => self.list(of, false),
            ElementKind::Template { of } => self.list(of, true),
            ElementKind::Progress { value, color, back } => {
                match value {
                    Some(value) if self.is_hud() => self.gauge(value),
                    None if self.is_hud() => {
                        self.error("a Progress of a display needs a `value`".to_owned());
                    }
                    Some(_) => self.error("only a display's Progress has a `value`".to_owned()),
                    None => {}
                }
                self.text_color(color.as_deref());
                self.text_color(back.as_deref());
            }
            ElementKind::GameName { size, color }
            | ElementKind::Notice { size, color }
            | ElementKind::Version { size, color }
            | ElementKind::Status { size, color } => {
                self.text_size(*size);
                self.text_color(color.as_deref());
            }
            ElementKind::Text {
                text,
                value,
                with,
                size,
                color,
                shadow,
            } => {
                self.text_size(*size);
                self.text_color(color.as_deref());
                if let Some(shadow) = shadow {
                    self.text_color(Some(shadow.color.as_str()));
                    if let Some(problem) = WordShadow::problem(shadow) {
                        self.error(problem);
                    }
                }
                self.with(with, text.is_some());
                match (text, value) {
                    (Some(text), None) => {
                        self.text_key(text);
                    }
                    (None, Some(value)) if self.is_hud() => self.gauge(said_of(value).0),
                    (None, Some(value)) if self.menu.is_some() => {
                        let of_item = self
                            .item
                            .is_some_and(|list| list.values.contains(&value.as_str()));
                        let of_menu = self
                            .menu
                            .is_some_and(|menu| menu.values.contains(&value.as_str()));
                        if !of_item && !of_menu {
                            self.error(format!("unknown menu value `{value}`"));
                        }
                    }
                    (None, Some(value)) if self.is_said(value) || self.is_of_row(value) => {}
                    (None, Some(value)) => {
                        let shown = |kind| {
                            matches!(kind, ValueKind::Text { .. } | ValueKind::Number { .. })
                        };
                        if self.held(value).is_some_and(|kind| !shown(kind)) {
                            self.error(format!("value `{value}` is not a text or a number"));
                        }
                    }
                    _ => self.error("a Text takes exactly one of `text` and `value`".to_owned()),
                }
            }
            ElementKind::Image {
                texture,
                fill,
                fit,
                focus,
                tint,
            } => {
                self.texture(texture);
                self.text_color(tint.as_deref());
                self.fit(*fit, *focus, fill.is_some());
                if let Some(fill) = fill
                    && self.is_hud()
                {
                    self.gauge(&fill.value);
                } else if let Some(fill) = fill {
                    let number = |kind| matches!(kind, ValueKind::Number { .. });
                    if self.held(&fill.value).is_some_and(|kind| !number(kind)) {
                        self.error(format!("value `{}` is not a number", fill.value));
                    }
                }
            }
            ElementKind::Icon { of, blinks_s } if self.menu.is_none() => {
                let column = of.as_deref().and_then(|of| self.column(of));
                if column != Some(ValueKind::Item) {
                    self.error(
                        "an Icon of a row is `of` one of its columns that are items".to_owned(),
                    );
                }
                if blinks_s.is_some() {
                    self.error("`blinks_s` is of a menu".to_owned());
                }
            }
            ElementKind::Icon { of, .. } => {
                if of.is_some() {
                    self.error("an Icon is `of` a column in a mod's list alone".to_owned());
                }
                if !self.item.is_some_and(|list| list.icon) {
                    self.error("an Icon goes in a List whose items have a picture".to_owned());
                }
            }
            ElementKind::Preview {
                fallback,
                fit,
                focus,
            } => {
                if !self.item.is_some_and(|list| list.preview) {
                    let message = "a Preview goes in a List whose items have one".to_owned();
                    self.error(message);
                }
                if !(1..=MAX_PREVIEW_FALLBACKS).contains(&fallback.len()) {
                    self.error(format!(
                        "fallback: expected 1 to {MAX_PREVIEW_FALLBACKS} textures"
                    ));
                }
                for texture in fallback {
                    self.texture(texture);
                }
                self.fit(*fit, *focus, false);
            }
            ElementKind::Button {
                on_click,
                textures,
                states,
                motion,
            } => {
                if self.menu.is_none() && (states.is_some() || motion.is_some()) {
                    self.error("`states` and `motion` are of a menu, so far".to_owned());
                }
                for problem in motion.iter().flat_map(ButtonMotion::problems) {
                    self.error(problem);
                }
                if let Some(states) = states {
                    self.states(states);
                }
                if let Some(textures) = textures {
                    let others = [&textures.hover, &textures.pressed, &textures.disabled];
                    for texture in
                        std::iter::once(&textures.normal).chain(others.into_iter().flatten())
                    {
                        self.texture(texture);
                    }
                }
                for click in on_click {
                    match click {
                        Click::Action(_) if self.row.is_some() => {
                            self.error(
                                "a button of a row chooses it: what is done with it is beside the list"
                                    .to_owned(),
                            );
                        }
                        Click::Action(action) => {
                            if !self.definition.actions.contains(action) {
                                self.error(format!("unknown action `{action}`"));
                            }
                        }
                        Click::Do(action) if self.row.is_some() && action == choice::CHOOSE => {
                            let list = self.row.map(|list| list.name.as_str());
                            if list.is_none_or(|list| self.definition.row_input(list).is_none()) {
                                self.error("`choose`: no input is a `Row` of this list".to_owned());
                            }
                        }
                        Click::Do(action)
                            if self.menu.is_none()
                                && self.row.is_none()
                                && self.arranges(action) => {}
                        Click::Do(action) => {
                            let of_item = self
                                .item
                                .is_some_and(|list| list.actions.contains(&action.as_str()));
                            let of_menu = self
                                .menu
                                .is_some_and(|menu| menu.actions.contains(&action.as_str()));
                            let opens = self.opens && action == choice::OPEN;
                            if !of_item && !of_menu && !opens {
                                self.error(format!("unknown menu action `{action}`"));
                            }
                        }
                        Click::Show(name) | Click::Hide(name) | Click::Toggle(name) => {
                            if self.menu.is_some() {
                                self.error("a menu's button only does actions".to_owned());
                            }
                            self.referred.push(name);
                        }
                    }
                }
            }
            ElementKind::Slot { group, index, slot } => {
                if let Some(slot) = slot {
                    self.slot_look(slot);
                }
                self.slots(group, *index, Some(1));
            }
            ElementKind::SlotGrid {
                group,
                columns,
                first,
                count,
                slot,
            } => {
                if let Some(slot) = slot {
                    self.slot_look(slot);
                }
                if !(1..=MAX_SCREEN_SLOTS).contains(columns) {
                    self.error(format!("columns: expected 1 to {MAX_SCREEN_SLOTS}"));
                }
                self.slots(group, *first, *count);
            }
            ElementKind::Figure { turn } => {
                if !(-180..=180).contains(turn) {
                    self.error(format!("turn {turn}: expected -180 to 180 degrees"));
                }
            }
            ElementKind::Made { slot } => {
                if let Some(slot) = slot {
                    self.slot_look(slot);
                }
                if self.definition.grid().is_none() {
                    self.error("a Made shows what a group `from: Grid` makes".to_owned());
                }
            }
            ElementKind::Recipes {
                columns,
                rows,
                slot,
                veil,
                bar,
            } => {
                if let Some(slot) = slot {
                    self.slot_look(slot);
                }
                self.places((*columns, *rows), "a Recipes");
                self.color(veil.as_deref());
                self.color(bar.as_deref());
                if self.definition.grid().is_none() {
                    self.error("a Recipes shows what a group `from: Grid` makes".to_owned());
                }
                self.book.lists += 1;
            }
            ElementKind::Catalogue {
                columns,
                rows,
                slot,
                bar,
            } => {
                if let Some(slot) = slot {
                    self.slot_look(slot);
                }
                self.places((*columns, *rows), "a Catalogue");
                self.color(bar.as_deref());
                self.catalogue.lists += 1;
            }
            ElementKind::RecipeSearch {
                size,
                hint,
                color,
                background,
            }
            | ElementKind::CatalogueSearch {
                size,
                hint,
                color,
                background,
            } => {
                self.text_size(*size);
                if let Some(hint) = hint {
                    self.text_key(hint);
                }
                self.text_color(color.as_deref());
                self.text_color(background.as_deref());
                if matches!(kind, ElementKind::RecipeSearch { .. }) {
                    self.book.searches += 1;
                } else {
                    self.catalogue.searches += 1;
                }
            }
            ElementKind::RecipeTabs {
                columns,
                rows,
                slot,
            } => {
                if let Some(slot) = slot {
                    self.slot_look(slot);
                }
                self.places((*columns, *rows), "a RecipeTabs");
                self.book.tabs += 1;
            }
            ElementKind::CatalogueTabs {
                columns,
                rows,
                slot,
            } => {
                if let Some(slot) = slot {
                    self.slot_look(slot);
                }
                self.places((*columns, *rows), "a CatalogueTabs");
                self.catalogue.tabs += 1;
            }
            ElementKind::Discard { slot } => {
                if let Some(slot) = slot {
                    self.slot_look(slot);
                }
                self.discards += 1;
            }
        }
    }

    /// The search of a list of the screen.
    fn search(&mut self, of: &str) {
        let Some((at, _)) = self.definition.searched(of) else {
            self.error(format!(
                "unknown search `{of}`: a TextField is `<list>.search`, of a list with a `search`"
            ));
            return;
        };
        if let Some(times) = self.searched.get_mut(usize::from(at)) {
            *times += 1;
        }
    }

    /// The order of a list of the screen: `false` for a name that is none.
    fn order(&mut self, of: &str) -> bool {
        let Some((at, _)) = self.definition.ordered(of) else {
            return false;
        };
        if let Some(times) = self.ordered.get_mut(usize::from(at)) {
            *times += 1;
        }
        true
    }

    /// Whether `action` is what a button does to how a list of the screen is seen.
    fn arranges(&self, action: &str) -> bool {
        let list = |of: &str| self.definition.list(of).map(|(_, list)| list);
        match action.split_once('.') {
            Some((of, "clear")) => list(of).is_some_and(|list| !list.search.is_empty()),
            Some((of, "reverse")) => list(of).is_some_and(|list| !list.orders.is_empty()),
            _ => false,
        }
    }

    /// A `Dropdown` or a `Radio` of a screen, which asks for its input `of`, or chooses the order of a list.
    fn input(&mut self, of: &str) {
        if self.order(of) {
            return;
        }
        let Some((at, _)) = self.definition.input(of) else {
            self.error(format!("unknown input `{of}`"));
            return;
        };
        if let Some(times) = self.drawn.get_mut(usize::from(at)) {
            *times += 1;
        }
    }

    /// Whether `condition` is a state of an input, of a list or of an action that commits the player. No name of a
    /// definition has a dot: one that is no state is reported as an unknown value.
    fn is_state(&self, condition: &str) -> bool {
        let Some((of, state)) = condition.split_once('.') else {
            return false;
        };
        let list = self.definition.list(of).map(|(_, list)| list);
        if LIST_STATES.contains(&state) {
            return list.is_some();
        }
        if SEARCH_STATES.contains(&state) {
            return list.is_some_and(|list| !list.search.is_empty());
        }
        if state == "reversed" {
            return list.is_some_and(|list| !list.orders.is_empty());
        }
        if INPUT_STATES.contains(&state) {
            return self.definition.input(of).is_some();
        }
        ACTION_STATES.contains(&state)
            && (self.definition.action(of)).is_some_and(|action| self.definition.confirms(action))
    }

    /// Whether `value` is one of the words an input has beside its options, or how much a search found.
    fn is_said(&self, value: &str) -> bool {
        value.split_once('.').is_some_and(|(of, said)| {
            if said == "found" {
                let list = self.definition.list(of);
                return list.is_some_and(|(_, list)| !list.search.is_empty());
            }
            let input = self.definition.input(of).map(|(_, input)| &input.kind);
            match input {
                Some(InputKind::Choice { .. }) => INPUT_WORDS.contains(&said),
                Some(InputKind::Row { .. }) => said == "why",
                None => false,
            }
        })
    }

    /// The slots of a part of the recipe book or of the catalogue, which are built whatever is in them.
    fn places(&mut self, (columns, rows): (u16, u16), kind: &str) {
        let most = u32::from(MAX_SCREEN_SLOTS);
        if !(1..=most).contains(&(u32::from(columns) * u32::from(rows))) {
            self.error(format!("{kind} has 1 to {MAX_SCREEN_SLOTS} places"));
        }
    }

    /// At most one of each part of `shelf`, and none without what it goes through.
    fn whole_shelf(&mut self, shelf: Shelf, [list, search, tab]: [&str; 3]) {
        let Shelf {
            lists,
            searches,
            tabs,
        } = shelf;
        if lists > 1 || searches > 1 || tabs > 1 {
            self.error(format!("one {list}, one {search} and one {tab} at most"));
        }
        if lists == 0 && searches + tabs > 0 {
            self.error(format!("a {search} or a {tab} goes with a {list}"));
        }
    }

    /// A `List` or a `Template`, of one of the menu's sources of that sort.
    fn list(&mut self, of: &str, template: bool) {
        let known = self.menu.is_some_and(|menu| {
            menu.lists
                .iter()
                .any(|list| list.name == of && list.template == template)
        });
        let kind = if template { "Template" } else { "List" };
        if !known {
            self.error(format!("unknown {} `{of}`", kind.to_lowercase()));
        } else if self.item.is_some() {
            self.error(format!("a {kind} in a list"));
        }
    }

    /// A widget of the kit: a menu's, which says which it has.
    fn widget(&mut self, kind: &str, of: &str) {
        let name = format!("{kind}:{of}");
        let of_item = self
            .item
            .is_some_and(|list| list.widgets.contains(&name.as_str()));
        let of_menu = self
            .menu
            .is_some_and(|menu| menu.widgets.contains(&name.as_str()));
        if !of_item && !of_menu {
            self.error(format!("unknown {kind} `{of}`"));
        }
    }

    fn frame(&mut self, element: &Element) {
        let Some(frame) = &element.frame else {
            return;
        };
        if matches!(
            element.kind,
            ElementKind::Button { .. }
                | ElementKind::Slot { .. }
                | ElementKind::Made { .. }
                | ElementKind::Recipes { .. }
                | ElementKind::RecipeSearch { .. }
                | ElementKind::RecipeTabs { .. }
                | ElementKind::Catalogue { .. }
                | ElementKind::CatalogueSearch { .. }
                | ElementKind::CatalogueTabs { .. }
                | ElementKind::Discard { .. }
                | ElementKind::Scroll
                | ElementKind::Switch { .. }
                | ElementKind::Cycler { .. }
                | ElementKind::Tabs { .. }
                | ElementKind::Setting { .. }
                | ElementKind::Template { .. }
        ) {
            self.error("a frame goes on a box, not on what draws its own".to_owned());
        }
        for color in [&frame.background, &frame.border] {
            self.text_color(color.as_deref());
        }
        if let Some(gradient) = &frame.gradient {
            for color in &gradient.colors {
                self.text_color(Some(color.as_str()));
            }
            for problem in BoxGradient::problems(gradient) {
                self.error(problem);
            }
        }
        if let Some(shadow) = &frame.shadow {
            self.text_color(Some(shadow.color.as_str()));
            for problem in FrameShadow::problems(shadow) {
                self.error(problem);
            }
        }
        if frame.border_width.is_some_and(|width| width > 16) {
            self.error("border_width: expected at most 16".to_owned());
        }
    }

    /// A texture has no size of its own in a look, and a nine-slice needs a texture.
    /// What a texture's `fit` and `focus` ask, beside a `fill` or not.
    fn fit(&mut self, fit: ImageFit, focus: Option<Focus>, fills: bool) {
        if fit == ImageFit::Cover && fills {
            self.error("an Image has a `fill` or `fit: Cover`, not both".to_owned());
        }
        match focus {
            Some(_) if fit != ImageFit::Cover => {
                self.error("`focus` needs `fit: Cover`".to_owned());
            }
            Some(Focus { x, y }) if x > 100 || y > 100 => {
                self.error(format!("focus ({x}, {y}): expected 0 to 100"));
            }
            _ => {}
        }
    }

    fn drawing(&mut self, element: &Element) {
        let sizes = (element.layout.width, element.layout.height);
        match &element.kind {
            // A menu's button is at least as large as the theme says.
            ElementKind::Button { .. } if self.menu.is_some() => {}
            ElementKind::Image { fill: Some(_), .. }
                if !matches!(sizes, (Some(Length::Px(_)), Some(Length::Px(_)))) =>
            {
                self.error("an Image with a fill needs a width and a height in Px".to_owned());
            }
            ElementKind::Image { fill: None, .. }
            | ElementKind::Icon { .. }
            | ElementKind::Preview { .. }
            | ElementKind::Figure { .. }
            | ElementKind::RecipeSearch { .. }
            | ElementKind::CatalogueSearch { .. }
            | ElementKind::Button {
                textures: Some(_), ..
            } if sizes.0.is_none() || sizes.1.is_none() => {
                self.error(
                    "what draws a texture or the character, or a search, needs a width and a height".to_owned(),
                );
            }
            _ => {}
        }
        let covers = matches!(
            element.kind,
            ElementKind::Image {
                fit: ImageFit::Cover,
                ..
            }
        );
        if covers && element.slice.is_some() {
            self.error("an Image has a `slice` or `fit: Cover`, not both".to_owned());
        }
        if let Some(slice) = element.slice {
            let textured = element.image.is_some()
                || matches!(
                    element.kind,
                    ElementKind::Image { .. }
                        | ElementKind::Icon { .. }
                        | ElementKind::Button {
                            textures: Some(_),
                            ..
                        }
                );
            if !textured {
                self.error("`slice` needs a texture to slice".to_owned());
            } else if slice == 0 {
                self.error("`slice`: expected at least 1".to_owned());
            }
        }
    }

    fn text_size(&mut self, size: Option<u16>) {
        if size.is_some_and(|size| !(1..=MAX_SCREEN_TEXT_SIZE).contains(&size)) {
            self.error(format!("size: expected 1 to {MAX_SCREEN_TEXT_SIZE}"));
        }
    }

    fn color(&mut self, color: Option<&str>) {
        if let Some(color) = color
            && !is_color(color)
        {
            self.error(format!("color `{color}`: expected `RRGGBB` or `RRGGBBAA`"));
        }
    }

    /// The colour of words: one of its own, or one of the theme's.
    fn text_key(&mut self, text: &str) {
        if !is_text_key(text) {
            self.error(format!(
                "text `{text}`: expected a key of the language files, as `{}.screen.name`",
                self.pack
            ));
        }
    }

    fn text_color(&mut self, color: Option<&str>) {
        if !color.is_some_and(is_text_color) {
            self.color(color);
        }
    }

    fn states(&mut self, states: &ButtonStates) {
        for state in states.all() {
            self.text_color(state.text.as_deref());
            if let Some(problem) = (state.shift).and_then(|at| shift_problem(at, MAX_STATE_SHIFT)) {
                self.error(problem);
            }
        }
    }

    fn appears(&mut self, appears: &Opening) {
        if self.menu.is_none() || self.is_hud() {
            self.error("only a menu `appears`".to_owned());
        }
        if !(1..=MAX_MOTION_MS).contains(&appears.ms) {
            self.error(format!("appears: expected 1 to {MAX_MOTION_MS} `ms`"));
        }
        if appears.veil.is_none() && appears.from.is_none() {
            self.error("appears: it changes nothing without a `veil` nor a `from`".to_owned());
        }
        self.text_color(appears.veil.as_deref());
        let far = appears
            .from
            .and_then(|at| shift_problem(at, MAX_APPEARS_SHIFT));
        if let Some(problem) = far {
            self.error(problem);
        }
    }

    fn slot_look(&mut self, slot: &SlotLook) {
        for color in [
            &slot.background,
            &slot.border,
            &slot.picked,
            &slot.hover,
            &slot.count_color,
            &slot.wear_color,
            &slot.cooldown_color,
            &slot.refused_color,
            &slot.tip_color,
            &slot.tip_background,
            &slot.tip_line_color,
            &slot.tip_bar_color,
            &slot.tip_bar_back,
        ] {
            self.color(color.as_deref());
        }
        if let Some(texture) = &slot.image {
            self.texture(texture);
        }
        let facts = slot.tip_facts.as_deref().unwrap_or_default();
        if (facts.iter().enumerate()).any(|(at, fact)| facts[..at].contains(fact)) {
            self.error("tip_facts: each at most once".to_owned());
        }
        for (field, value, least, most) in [
            ("side", slot.side, 1, SCREEN_CANVAS.1),
            ("border_width", slot.border_width, 0, 16),
            ("item_inset", slot.item_inset, 0, 64),
            ("count_size", slot.count_size, 1, MAX_SCREEN_TEXT_SIZE),
            ("name_chars", slot.name_chars, 0, MAX_SCREEN_TEXT),
            ("wear_height", slot.wear_height, 1, 64),
            ("tip_size", slot.tip_size, 1, MAX_SCREEN_TEXT_SIZE),
            ("tip_delay", slot.tip_delay, 0, 5_000),
            ("tip_padding", slot.tip_padding, 0, 32),
            ("tip_width", slot.tip_width, 16, SCREEN_CANVAS.0),
            ("tip_bar_width", slot.tip_bar_width, 1, SCREEN_CANVAS.0),
            ("tip_bar_height", slot.tip_bar_height, 1, 64),
        ] {
            if value.is_some_and(|value| !(least..=most).contains(&value)) {
                self.error(format!("{field}: expected {least} to {most}"));
            }
        }
    }

    /// Places `count` slots of `group` from `first` (all the rest without a count).
    fn slots(&mut self, group: &'a str, first: u16, count: Option<u16>) {
        let Some(found) = self.definition.slots.iter().find(|g| g.name == group) else {
            self.error(format!("unknown slot group `{group}`"));
            return;
        };
        // How many there are is known once every pack is read: past them, a look shows nothing.
        let size = if found.from == SlotHolder::Worn {
            MAX_WORN_SLOTS
        } else {
            found.count.min(MAX_SCREEN_SLOTS)
        };
        let end = match count {
            Some(count) => first.checked_add(count),
            None => Some(size),
        };
        let Some(end) = end.filter(|end| first < *end && *end <= size) else {
            self.error(format!("group `{group}` has {size} slots"));
            return;
        };
        let placed = self.placed.entry(group).or_default();
        // Every index is inserted, even after one was already there.
        let mut twice = false;
        for index in first..end {
            twice |= !placed.insert(index);
        }
        if twice {
            self.error(format!("a slot of group `{group}` is placed twice"));
        }
    }

    /// The kind of value `name`, reported when there is none.
    fn value(&mut self, name: &str) -> Option<ValueKind> {
        let found = self
            .definition
            .values
            .iter()
            .find(|value| value.name == name);
        if found.is_none() {
            self.error(format!("unknown value `{name}`"));
        }
        found.map(|value| value.kind)
    }

    fn texture(&mut self, texture: &str) {
        if self.styled.contains(texture) {
            return;
        }
        let (pack, id) = match texture.split_once(':') {
            Some((pack, _)) => (pack, texture.to_owned()),
            None => (self.pack, format!("{}:{texture}", self.pack)),
        };
        if !self.reach.contains(pack) {
            self.error(format!(
                "texture `{texture}` is of a pack this one does not depend on"
            ));
        } else if !self.textures.contains(&id) {
            self.error(format!("unknown texture `{texture}`"));
        }
    }
}
