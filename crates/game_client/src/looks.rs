//! What the engine draws as looks of packs (ADR 0079), the menus and what is over the game:
//! [`Menus`] holds each one's look, the engine pack's built into the program until [`install`]
//! reads the content folder; [`spawn`] builds one under a root, what its conditions hide never
//! built.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::input_focus::AutoFocus;
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle};
use bevy::ui::Checked;
use bevy::ui_widgets::{Button, TextInput};
use game_content::{
    pack::PackManifest,
    screens::{
        ButtonTextures, Click, ComponentSource, Components, Direction, Element, ElementKind, Fill,
        Flow, MAX_COMPONENTS, MAX_HUDS, MENUS, SCREEN_TEXT_SIZE, ScreenLook, SlotLook, StylePack,
        Styles, check_hud, check_menu, gauge_name, hud_name, menu_texture_ids, said_of_gauge,
    },
};

use game_sim::GaugeNames;

use crate::content;
use crate::previews::{PreviewKey, Previewed, stands_for};
use crate::screens::{SlotStyle, slot_grid, slot_node};
use crate::texts::Texts;
use crate::ui::appear;
use crate::ui::breathing::Breathes;
use crate::ui::button::{ButtonPictures, UiButton, passage};
use crate::ui::cycler::cycler;
use crate::ui::fit::Covering;
use crate::ui::focus::UiRow;
use crate::ui::long::{self, Filling, LongList, RowKey, WHOLE};
use crate::ui::look::{
    colour, framed, image, length, node, of_words, picture, revealed, text_colour, word_shadow,
};
use crate::ui::origin;
use crate::ui::recall::{self, Before};
use crate::ui::responsive::Responsive;
use crate::ui::scale::LeastRoom;
use crate::ui::scroll::{RowOf, spawn_list, spawn_scroll};
use crate::ui::slider::{UiSlider, slider};
use crate::ui::switch::switch;
use crate::ui::tabs::spawn_tabs;
use crate::ui::text_field::{FieldHint, text_field};
use crate::ui::theme::UiTheme;

pub(crate) mod actions;
pub(crate) mod again;
pub(crate) mod choices;
mod gauges;
pub(crate) mod tips;

pub(crate) use again::{DrawAgain, DrawnAgain};
pub(crate) use gauges::{HudFill, HudShown, HudText};

/// One menu's look and the pack it is of, whose textures a bare name means.
#[derive(Clone, Debug)]
pub(crate) struct MenuLook {
    pub pack: String,
    pub look: Arc<ScreenLook>,
}

/// A slot of an engine's look (`MenuSpec::slots`): the place `index` of `group`. A screen's
/// slots are not these (`crate::screens::SlotNode`).
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub(super) struct MenuSlot {
    pub group: String,
    pub index: u16,
}

/// The look of every menu by its name ([`MENUS`]).
#[derive(Resource, Clone, Debug)]
pub(crate) struct Menus(pub BTreeMap<&'static str, MenuLook>);

impl Default for Menus {
    fn default() -> Self {
        let looks = MENUS.iter().filter_map(|spec| {
            // Held by a test of `game_content`.
            let look = ron::Options::default()
                .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
                .from_str(spec.built_in)
                .ok()?;
            let look = MenuLook {
                pack: game_content::pack::ENGINE_PACK_ID.to_owned(),
                look: Arc::new(look),
            };
            Some((spec.name, look))
        });
        Self(looks.collect())
    }
}

/// What the packs show over the game of the player's gauges (ADR 0086), shown together
/// ([`crate::hud`]).
#[derive(Resource, Clone, Default, Debug)]
pub(crate) struct Huds(pub Vec<MenuLook>);

/// The menus of the packs of `content_dir`: the engine pack's looks first, a later pack's file
/// replacing a menu whole. With them, the displays of all of them, and what was refused.
pub(crate) fn load(content_dir: &Path) -> (Menus, Huds, Vec<String>) {
    let mut menus = Menus::default();
    let mut errors = Vec::new();
    let mut packs = content::pack_folders(content_dir).unwrap_or_else(|error| {
        errors.push(format!("{error:#}"));
        Vec::new()
    });
    packs.sort_by_key(|id| id != game_content::pack::ENGINE_PACK_ID);
    let mut read = Vec::with_capacity(packs.len());
    let mut textures = BTreeSet::new();
    for id in packs {
        match pack(content_dir, &id) {
            Ok((manifest, gui)) => {
                textures.extend(menu_texture_ids(&manifest.id, &gui));
                read.push((content_dir.join(&id), manifest));
            }
            Err(error) => errors.push(format!("{error:#}")),
        }
    }
    let styles = read_styles(&read, &textures, &mut errors);
    let components = read_components(&read, &textures, &styles, &mut errors);
    let mut huds = Vec::new();
    let mut replaced = BTreeSet::new();
    for (dir, manifest) in &read {
        huds.extend(read_huds(
            dir,
            manifest,
            &textures,
            &mut replaced,
            &mut errors,
        ));
        for spec in &MENUS {
            let path = dir.join(format!("assets/ui/menus/{}.ron", spec.name));
            if !path.is_file() {
                continue;
            }
            let file = path.display().to_string();
            // Bounded as a language file is.
            let checked = content::read_language_file(&path).and_then(|src| {
                check_menu(spec, &file, &src, manifest, &textures, &components, &styles)
                    .map_err(anyhow::Error::from)
            });
            match checked {
                Ok(look) => {
                    let look = MenuLook {
                        pack: manifest.id.clone(),
                        look: Arc::new(look),
                    };
                    menus.0.insert(spec.name, look);
                }
                Err(error) => errors.push(format!("{error:#}")),
            }
        }
    }
    huds.retain(|(name, _)| !replaced.contains(name));
    let huds = huds.into_iter().map(|(_, look)| look).collect();
    (menus, Huds(huds), errors)
}

/// The styles of every pack (`assets/ui/styles.ron`), all read before the first menu: a pack may change
/// those of one before it. They are looked for here alone, never while a menu is shown.
fn read_styles(
    packs: &[(PathBuf, PackManifest)],
    textures: &BTreeSet<String>,
    errors: &mut Vec<String>,
) -> Styles {
    let mut files = Vec::new();
    for (dir, manifest) in packs {
        let path = dir.join("assets/ui/styles.ron");
        if !path.is_file() {
            continue;
        }
        // Bounded as a language file is.
        match content::read_language_file(&path) {
            Ok(src) => files.push((path.display().to_string(), manifest, src)),
            Err(error) => errors.push(format!("{error:#}")),
        }
    }
    let files: Vec<StylePack<'_>> = files
        .iter()
        .map(|(file, manifest, src)| StylePack {
            file,
            manifest,
            src,
        })
        .collect();
    let (styles, refused) = Styles::read(&files, textures);
    errors.extend(refused.iter().map(ToString::to_string));
    styles
}

/// The components of every pack (`assets/ui/components/`), read before the first menu as the styles are, and
/// after them: what a component names is judged once, here.
fn read_components(
    packs: &[(PathBuf, PackManifest)],
    textures: &BTreeSet<String>,
    styles: &Styles,
    errors: &mut Vec<String>,
) -> Components {
    let mut files = Vec::new();
    for (dir, manifest) in packs {
        let folder = dir.join("assets/ui/components");
        let names = component_names(&folder).unwrap_or_else(|error| {
            errors.push(format!("{error:#}"));
            Vec::new()
        });
        if names.len() > MAX_COMPONENTS {
            let count = names.len();
            errors.push(format!(
                "{}: {count} files, at most {MAX_COMPONENTS}",
                folder.display()
            ));
        }
        for name in names.into_iter().take(MAX_COMPONENTS) {
            let path = folder.join(&name);
            // Bounded as a language file is.
            match content::read_language_file(&path) {
                Ok(src) => files.push((path.display().to_string(), name, manifest, src)),
                Err(error) => errors.push(format!("{error:#}")),
            }
        }
    }
    let files: Vec<ComponentSource<'_>> = files
        .iter()
        .map(|(file, name, manifest, src)| ComponentSource {
            file,
            name,
            manifest,
            src,
        })
        .collect();
    let (components, refused) = Components::read(&files, textures, styles);
    errors.extend(refused.iter().map(ToString::to_string));
    components
}

/// The files of a pack's `folder` of components: its own, and in a folder named after another pack those
/// that take the place of that pack's.
fn component_names(folder: &Path) -> anyhow::Result<Vec<String>> {
    let mut names = Vec::new();
    for name in content::read_optional_folder(folder, content::list_files)? {
        if name.ends_with('/') {
            let inside = content::list_files(&folder.join(&name))?;
            names.extend(inside.into_iter().map(|file| format!("{name}{file}")));
        } else {
            names.push(name);
        }
    }
    Ok(names)
}

/// A pack's manifest and the screen textures that may be drawn.
fn pack(content_dir: &Path, id: &str) -> anyhow::Result<(PackManifest, Vec<String>)> {
    let dir = content_dir.join(id);
    let path = dir.join("pack.ron");
    let manifest = game_content::pack::parse_manifest(&content::read_file(&path)?)
        .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
    let gui = dir.join("assets/textures/gui");
    let mut textures = content::read_optional_folder(&gui, content::list_files)?;
    textures.retain(|name| {
        name.ends_with(".png") && content::check_screen_texture(&gui.join(name)).is_ok()
    });
    Ok((manifest, textures))
}

/// Gives the app the menus and the displays of the packs, before its first frame.
pub(crate) fn install(app: &mut App, content: &Path) {
    let (menus, huds, errors) = load(content);
    for error in &errors {
        warn!(
            "a menu is left as the engine has it, or a style, a component or a display is left out: {error}"
        );
    }
    app.insert_resource(menus).insert_resource(huds);
}

/// The displays of the pack in `dir` ([`Huds`]), and those of other packs they take the place of.
fn read_huds(
    dir: &Path,
    manifest: &PackManifest,
    textures: &BTreeSet<String>,
    replaced: &mut BTreeSet<String>,
    errors: &mut Vec<String>,
) -> Vec<(String, MenuLook)> {
    let folder = dir.join("assets/ui/hud");
    let names = match content::read_optional_folder(&folder, content::list_files) {
        Ok(names) => names,
        Err(error) => {
            errors.push(format!("{error:#}"));
            return Vec::new();
        }
    };
    if names.len() > MAX_HUDS {
        let count = names.len();
        errors.push(format!(
            "{}: {count} files, at most {MAX_HUDS}",
            folder.display()
        ));
    }
    let mut huds = Vec::new();
    for name in names.iter().take(MAX_HUDS) {
        let path = folder.join(name);
        let file = path.display().to_string();
        let Some(stem) = hud_name(name) else {
            errors.push(format!("{file}: expected `[a-z0-9_]+.ron`"));
            continue;
        };
        // Bounded as a language file is.
        let checked = content::read_language_file(&path).and_then(|src| {
            check_hud(&file, &src, manifest, textures).map_err(anyhow::Error::from)
        });
        match checked {
            Ok(hud) => {
                replaced.extend(hud.replaces);
                let look = MenuLook {
                    pack: manifest.id.clone(),
                    look: Arc::new(hud.look),
                };
                huds.push((format!("{}:{stem}", manifest.id), look));
            }
            Err(error) => errors.push(format!("{error:#}")),
        }
    }
    huds
}

/// What a menu is built from.
#[derive(Clone, Copy)]
pub(crate) struct Parts<'a> {
    pub menus: &'a Menus,
    pub theme: &'a UiTheme,
    pub texts: &'a Texts,
    /// Absent in headless apps: the textures are then empty handles.
    pub server: Option<&'a AssetServer>,
}

/// What this menu has now.
pub(crate) struct Facts<'a> {
    /// Whether the condition of a `visible_if` holds.
    pub holds: &'a dyn Fn(&str) -> bool,
    /// Whether this action is offered now, and if so what its button carries (disabled where it
    /// waits). The item is that of the list the button is in.
    pub act: &'a dyn Fn(&mut EntityCommands<'_>, &str, Option<&Item>) -> bool,
    /// A text of the menu that a `Text` shows by name.
    pub value: &'a dyn Fn(&str) -> Option<String>,
    /// What the list of this name shows.
    pub items: &'a dyn Fn(&str) -> Vec<Item>,
    /// The list that may be long, whose items are made one by one, as their rows are built; not in `items`.
    pub long: Option<LongItems<'a>>,
    /// The widget of this name, and what marks it for the menu to read; `None` where it has none
    /// now. The item is that of the list it is in.
    pub widget: &'a dyn Fn(&mut EntityCommands<'_>, &str, Option<&Item>) -> Option<Widget>,
    /// Why the last session ended.
    pub notice: Option<&'a str>,
    /// The line the menu keeps up to date; `None` where it has none now.
    pub status: Option<Status<'a>>,
    /// Whether its first button takes the focus: not where Enter pressed twice would act on it.
    pub focus: bool,
    /// What is behind it, where the look says nothing.
    pub backdrop: Color,
}

/// The items of a list that may be long ([`crate::ui::long`]).
#[derive(Clone, Copy)]
pub(crate) struct LongItems<'a> {
    /// The list of the menu.
    pub of: &'static str,
    pub keys: &'a Arc<[RowKey]>,
    pub item: &'a dyn Fn(usize) -> Option<Item>,
}

/// On a long list: the element of the look its rows are made from.
#[derive(Component)]
pub(crate) struct RowLook(Arc<Element>);

/// How a widget of a menu starts.
pub(crate) enum Widget {
    TextField {
        initial: String,
        /// The most characters typed.
        max: usize,
    },
    Switch {
        on: bool,
        /// What it says.
        word: String,
    },
    Cycler {
        choices: Vec<String>,
        selected: usize,
    },
    Slider {
        range: UiSlider,
        at: f64,
        /// Where the default is, marked on the track.
        mark: Option<f64>,
    },
    /// The text field of a row of settings.
    RowField { value: String, disabled: bool },
    Tabs {
        /// Each with its button's name and its label.
        tabs: Vec<(String, String)>,
        selected: usize,
    },
}

impl Facts<'static> {
    /// Nothing but `backdrop`: what a menu without actions, values or widgets has.
    pub(crate) fn quiet(backdrop: Color) -> Self {
        Self {
            holds: &|_| false,
            act: &|_, _, _| false,
            value: &|_| None,
            items: &|_| Vec::new(),
            long: None,
            widget: &|_, _, _| None,
            notice: None,
            status: None,
            focus: false,
            backdrop,
        }
    }
}

/// A `Progress` bar, hidden until the menu has something to measure.
#[derive(Component)]
pub(super) struct MenuProgress;

/// Its filled part: the menu sets its width.
#[derive(Component)]
pub(super) struct MenuProgressFill;

/// A `Text` showing the menu's value of this name, for the menu to update where it is.
#[derive(Component)]
pub(super) struct MenuValue(pub String);

/// Updates the texts showing the menu's value `name`.
pub(super) fn show_value(
    values: &mut Query<'_, '_, (&MenuValue, &mut Text)>,
    name: &str,
    words: &str,
) {
    for (value, mut text) in values {
        // Written only when it changes, so that change detection stays quiet.
        if value.0 == name && text.0 != words {
            words.clone_into(&mut text.0);
        }
    }
}

/// Over the game, on a `Text` or an `Icon` of an item that is told apart: the item's `id`.
#[derive(Component, PartialEq, Eq, Debug)]
pub(crate) struct OfItem(pub String);

/// On an `Icon` that comes and goes over the last of its item's time, this many seconds.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub(crate) struct Blinks(pub f32);

/// One item of a list.
#[derive(Default)]
pub(crate) struct Item {
    /// What its buttons' names end with and tell it apart by; empty where it has no button.
    pub id: String,
    /// Its texts, by the names the menu declares.
    pub values: Vec<(&'static str, String)>,
    /// The buttons named otherwise than their action and the id: the action, then the name.
    pub names: Vec<(&'static str, String)>,
    /// Its picture, `pack:name` of `assets/textures/gui/`.
    pub icon: Option<String>,
    /// Its picture kept on the disk (`Preview`), if it has one.
    pub preview: Option<PreviewKey>,
    /// The conditions its list declares that hold of it.
    pub holds: Vec<&'static str>,
    /// Its place in what the menu lists, for the menu to find it again.
    pub at: usize,
}

/// The scrolled column of a menu: what changes is in it, and is built again ([`refill`]).
#[derive(Component)]
pub(super) struct MenuScroll;

/// A menu's `Status` element: its first words, and what marks it for the menu to follow.
pub(crate) struct Status<'a> {
    pub words: String,
    pub mark: &'a dyn Fn(&mut EntityCommands<'_>),
}

struct Builder<'a> {
    parts: Parts<'a>,
    facts: Facts<'a>,
    /// Its slots are as this look says.
    look: &'a ScreenLook,
    pack: &'a str,
    /// The first button takes the focus.
    focused: bool,
    /// Drawn over the game: nothing of it is picked.
    over_game: bool,
    /// The world's gauges, for a display that reads them ([`crate::hud`]).
    gauges: Option<&'a GaugeNames>,
    pixels: Pixels<'a>,
}

/// The pixels of what is drawn: a menu's are the interface's, a mod's screen has its own.
#[derive(Clone, Copy, Debug)]
struct Pixels<'a> {
    /// How many of the interface's one takes.
    scale: f32,
    /// Where the pack's textures are read from; the menus' are the program's.
    source: &'a str,
    /// Its buttons and its words are as large as its look says, not as the theme's.
    of_a_screen: bool,
}

const OF_MENUS: Pixels<'static> = Pixels {
    scale: 1.0,
    source: "",
    of_a_screen: false,
};

/// Spawns the menu `name` over the whole window, despawned as `despawn` says; its root, `None`
/// for a name that is no menu's.
pub(super) fn spawn(
    commands: &mut Commands<'_, '_>,
    name: &str,
    despawn: impl Bundle,
    parts: Parts<'_>,
    facts: Facts<'_>,
) -> Option<Entity> {
    let Some(menu) = parts.menus.0.get(name) else {
        error!("no menu `{name}`");
        return None;
    };
    let shown = menu.clone();
    let layout = &menu.look.root.layout;
    let backdrop = colour(menu.look.backdrop.as_deref(), facts.backdrop);
    let mut builder = Builder {
        parts,
        facts,
        look: &menu.look,
        pack: &menu.pack,
        focused: false,
        over_game: false,
        gauges: None,
        pixels: OF_MENUS,
    };
    let root = Node {
        width: percent(100),
        // Not `percent(100)`: Bevy lays a root out in a grid row that grows with it, so a
        // list in it would never have to scroll.
        height: vh(100),
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Center,
        // In a window too small for the screen, its top stays in sight.
        justify_content: JustifyContent::CenterSafe,
        row_gap: px(layout.gap),
        padding: UiRect::all(px(layout.padding)),
        ..default()
    };
    let mut spawned = commands.spawn((
        root,
        LeastRoom::of(menu.look.least_room),
        BackgroundColor(backdrop),
        TabGroup::default(),
        despawn,
    ));
    origin::note(&mut spawned, &menu.look.root);
    spawned.with_children(|screen| {
        for child in &menu.look.root.children {
            builder.element(screen, child, Within::default());
        }
    });
    let root = spawned.id();
    commands.queue(move |world: &mut World| {
        let before = recall::arrived(world, root);
        let Some(appears) = &shown.look.appears else {
            return;
        };
        let veiled = match before {
            Before::Itself => return,
            Before::Nothing => true,
            Before::Menu(before) => {
                let before = world.resource::<Menus>().0.get(before);
                !before.is_some_and(|before| same_background(before, &shown))
            }
        };
        // The background is built first, all of it: nothing hides a part of one.
        let behind = shown.look.background().count();
        let children = world.get::<Children>(root);
        let children: Vec<Entity> = children.map_or_else(Vec::new, |children| children.to_vec());
        let inside = children.into_iter().skip(behind).collect();
        appear::start(world, root, inside, appears, veiled);
    });
    Some(root)
}

/// Whether what is seen behind stays when `after` takes the place of `before`: the furthest thing is the same,
/// whatever each lays over it.
fn same_background(before: &MenuLook, after: &MenuLook) -> bool {
    before.pack == after.pack
        && before.look.backdrop == after.look.backdrop
        && before.look.background().next() == after.look.background().next()
}

/// Spawns the look `name` over the game, despawned as `despawn` says: the whole window, under
/// every screen and menu, a click through it everywhere. Its root; `None` for a name that is no
/// look's.
pub(super) fn spawn_over_game(
    commands: &mut Commands<'_, '_>,
    name: &str,
    despawn: impl Bundle,
    parts: Parts<'_>,
    facts: Facts<'_>,
) -> Option<Entity> {
    let Some(menu) = parts.menus.0.get(name) else {
        error!("no menu `{name}`");
        return None;
    };
    Some(over_game(commands, menu, despawn, parts, facts, None))
}

/// Spawns the display `hud` over the game, as [`spawn_over_game`]: what it shows of the `gauges` is
/// marked for [`crate::hud`] to follow, and what it says of one that is not among them is left out.
pub(super) fn spawn_hud(
    commands: &mut Commands<'_, '_>,
    hud: &MenuLook,
    marks: impl Bundle,
    parts: Parts<'_>,
    gauges: &GaugeNames,
) -> Entity {
    let facts = Facts::quiet(Color::NONE);
    over_game(commands, hud, marks, parts, facts, Some(gauges))
}

fn over_game(
    commands: &mut Commands<'_, '_>,
    menu: &MenuLook,
    despawn: impl Bundle,
    parts: Parts<'_>,
    facts: Facts<'_>,
    gauges: Option<&GaugeNames>,
) -> Entity {
    let mut root = node(&menu.look.root.layout, 1.0);
    root.position_type = PositionType::Absolute;
    if root.width == Val::Auto {
        root.width = percent(100);
    }
    if root.height == Val::Auto {
        root.height = percent(100);
    }
    let backdrop = colour(menu.look.backdrop.as_deref(), facts.backdrop);
    let mut builder = Builder {
        parts,
        facts,
        look: &menu.look,
        pack: &menu.pack,
        focused: false,
        over_game: true,
        gauges,
        pixels: OF_MENUS,
    };
    let mut spawned = commands.spawn((
        root,
        BackgroundColor(backdrop),
        GlobalZIndex(-1),
        Pickable::IGNORE,
        despawn,
    ));
    origin::note(&mut spawned, &menu.look.root);
    spawned.with_children(|screen| {
        for child in &menu.look.root.children {
            builder.element(screen, child, Within::default());
        }
    });
    spawned.id()
}

/// Builds what changes of the menu `name` again, in its scrolled column `scroll`; the focus stays on what
/// it was on, or goes to the question asked instead ([`recall`]).
pub(super) fn refill(
    commands: &mut Commands<'_, '_>,
    scroll: Entity,
    name: &str,
    parts: Parts<'_>,
    facts: Facts<'_>,
) {
    let Some(menu) = parts.menus.0.get(name) else {
        error!("no menu `{name}`");
        return;
    };
    let Some(column) = scroll_of(&menu.look.root) else {
        return;
    };
    let mut builder = Builder {
        parts,
        facts,
        look: &menu.look,
        pack: &menu.pack,
        focused: false,
        over_game: false,
        gauges: None,
        pixels: OF_MENUS,
    };
    commands.queue(move |world: &mut World| recall::before_filling(world, scroll));
    commands.entity(scroll).despawn_children();
    commands.entity(scroll).with_children(|rows| {
        for child in &column.children {
            builder.element(rows, child, IN_SCROLL);
        }
    });
    commands.queue(move |world: &mut World| {
        let unfilled = long::is_unfilled(world, scroll);
        let Ok(mut column) = world.get_entity_mut(scroll) else {
            return;
        };
        if unfilled {
            // Once its rows are there.
            column.insert(Filling);
        } else {
            column.remove::<Filling>();
            recall::after_filling(world, scroll);
        }
    });
}

/// Builds the rows that `list`, a long list of the menu `name`, asks for.
pub(super) fn long_rows(
    commands: &mut Commands<'_, '_>,
    (list, long, look): (Entity, &LongList, &RowLook),
    name: &str,
    parts: Parts<'_>,
    facts: Facts<'_>,
) {
    let Some(menu) = parts.menus.0.get(name) else {
        error!("no menu `{name}`");
        return;
    };
    let Some(items) = facts.long else {
        return;
    };
    let mut builder = Builder {
        parts,
        facts,
        look: &menu.look,
        pack: &menu.pack,
        focused: false,
        over_game: false,
        gauges: None,
        pixels: OF_MENUS,
    };
    let mut built = Vec::new();
    for row in long.asked() {
        // Its nodes go from this one to the list, whatever the look makes of them.
        let mut holder = commands.spawn(Node::default());
        if let Some(item) = (items.item)(row) {
            let within = Within {
                item: Some(&item),
                row: true,
                ..IN_SCROLL
            };
            holder.with_children(|nodes| {
                for child in &look.0.children {
                    builder.element(nodes, child, within);
                }
            });
        }
        built.push((row, holder.id()));
    }
    commands.queue(move |world: &mut World| long::take(world, list, built));
}

/// Whether rows may be left out of `list` with nothing else changing: a plain column, as high as they are.
fn may_be_windowed(list: &Element) -> bool {
    let layout = &list.layout;
    layout.direction == Some(Flow::Column)
        && layout.at.is_none()
        && layout.height.is_none()
        && !layout.grow
        && !layout.clip
        && layout.responsive.is_empty()
}

/// Builds one row of the menu `name` under `list`, from its `Template` of `of`: the row's node.
/// A click goes through a row of a menu without actions.
pub(crate) fn row(
    commands: &mut Commands<'_, '_>,
    list: Entity,
    (name, of): (&str, &str),
    item: &Item,
    parts: Parts<'_>,
    facts: Facts<'_>,
) -> Option<Entity> {
    let Some(menu) = parts.menus.0.get(name) else {
        error!("no menu `{name}`");
        return None;
    };
    let child = template_of(&menu.look.root, of)?.children.first()?;
    let mut builder = Builder {
        parts,
        facts,
        look: &menu.look,
        pack: &menu.pack,
        focused: false,
        over_game: MENUS
            .iter()
            .any(|spec| spec.name == name && spec.actions.is_empty()),
        gauges: None,
        pixels: OF_MENUS,
    };
    let within = Within {
        item: Some(item),
        row: true,
        left: true,
        ..Within::default()
    };
    let mut row = None;
    commands.entity(list).with_children(|list| {
        row = builder.element(list, child, within);
    });
    row
}

/// The `Template` of `of`, at `element` or inside it.
fn template_of<'a>(element: &'a Element, of: &str) -> Option<&'a Element> {
    if matches!(&element.kind, ElementKind::Template { of: its } if its == of) {
        return Some(element);
    }
    element
        .children
        .iter()
        .find_map(|child| template_of(child, of))
}

/// Whether `element` is one that takes the keyboard.
fn takes_focus(element: &Element) -> bool {
    matches!(
        element.kind,
        ElementKind::Button { .. }
            | ElementKind::TextField { .. }
            | ElementKind::Switch { .. }
            | ElementKind::Cycler { .. }
            | ElementKind::Dropdown { .. }
            | ElementKind::Radio { .. }
            | ElementKind::Actions
            | ElementKind::Setting { .. }
    )
}

/// The `Scroll` of `element` or inside it.
fn scroll_of(element: &Element) -> Option<&Element> {
    if element.kind == ElementKind::Scroll {
        return Some(element);
    }
    element.children.iter().find_map(scroll_of)
}

/// Where an element being built is.
#[derive(Clone, Copy, Default)]
struct Within<'a> {
    button: bool,
    /// The item of the list it is in.
    item: Option<&'a Item>,
    /// It is a row of that list: the keyboard on one of its buttons shows it whole.
    row: bool,
    /// It is inside such a row, which the keyboard goes through as one.
    in_row: bool,
    /// Its words start at the left, as in a template's row.
    left: bool,
    /// It is in the menu's scrolled column.
    scrolled: bool,
    /// The `Actions` it is in, beside its popup: a button may open them.
    opens: Option<Entity>,
}

const IN_SCROLL: Within<'static> = Within {
    button: false,
    item: None,
    row: false,
    in_row: false,
    left: false,
    scrolled: true,
    opens: None,
};

impl Builder<'_> {
    /// The place `index` of `group`, at `node`'s place, as `own` says over the look's slots.
    fn slot(
        &self,
        parent: &mut ChildSpawnerCommands<'_>,
        node: Node,
        (group, index): (&str, u16),
        own: Option<&SlotLook>,
    ) {
        let style = self.style(own);
        let (node, background, border) =
            slot_node(self.parts.theme, self.pixels.scale, node, &style);
        let texture = style.image.clone();
        let mut entity = parent.spawn((
            node,
            MenuSlot {
                group: group.to_owned(),
                index,
            },
            SlotStyle(style),
            background,
            border,
        ));
        if let Some(texture) = texture {
            entity.insert(picture(self.image(&texture), None, self.pixels.scale));
        }
        if self.over_game {
            entity.insert(Pickable::IGNORE);
        }
    }

    /// The number of the gauge a display calls `name`, if the world has it.
    fn gauge(&self, name: &str) -> Option<usize> {
        self.gauges?.number(&gauge_name(self.pack, name))
    }

    /// Whether `condition` holds, of the item it is in or of the menu.
    fn holds(&self, condition: &str, item: Option<&Item>) -> bool {
        item.is_some_and(|item| item.holds.contains(&condition)) || (self.facts.holds)(condition)
    }

    /// The look of a slot whose element says `own`.
    fn style(&self, own: Option<&SlotLook>) -> SlotLook {
        own.map_or_else(|| self.look.slot.clone(), |own| own.over(&self.look.slot))
    }

    fn element(
        &mut self,
        parent: &mut ChildSpawnerCommands<'_>,
        element: &Element,
        within: Within<'_>,
    ) -> Option<Entity> {
        let in_button = within.button;
        // What a display follows of the gauges; one the world has not is not built.
        let (mut shown, mut fills) = (None, None);
        if let Some(gauges) = self.gauges {
            if let Some(condition) = &element.visible_if {
                shown = Some(HudShown::of(gauges, self.pack, condition)?);
            }
            if let ElementKind::Image {
                fill: Some(Fill { value, .. }),
                ..
            }
            | ElementKind::Progress {
                value: Some(value), ..
            } = &element.kind
            {
                fills = Some(self.gauge(value)?);
            }
        } else if element
            .visible_if
            .as_deref()
            .is_some_and(|condition| !self.holds(condition, within.item))
        {
            return None;
        }
        let theme = self.parts.theme;
        let mut node = node(&element.layout, self.pixels.scale);
        match &element.kind {
            ElementKind::Slot { group, index, slot } => {
                self.slot(parent, node, (group.as_str(), *index), slot.as_ref());
                return None;
            }
            ElementKind::SlotGrid { columns, slot, .. } => {
                let style = self.style(slot.as_ref());
                slot_grid(
                    &mut node,
                    *columns,
                    element.layout.gap,
                    self.pixels.scale,
                    &style,
                );
            }
            ElementKind::Scroll => {
                self.scroll(parent, element, node);
                return None;
            }
            ElementKind::TextField { of, size, hint } => {
                let field = (of.as_str(), *size);
                let Some(hint) = hint else {
                    if let Some(field) = self.text_field(parent, node, element, field, within) {
                        self.tip(&mut parent.commands().entity(field), element, within.item);
                    }
                    return None;
                };
                // Over the field, which holds nothing but what is typed.
                if node.width == Val::Auto {
                    node.width = px(theme.button_width * 1.6);
                }
                let inside = Node {
                    width: percent(100),
                    padding: node.padding,
                    ..default()
                };
                node.padding = UiRect::ZERO;
                let mut holder = parent.spawn(node);
                self.tip(&mut holder, element, within.item);
                holder.with_children(|holder| {
                    if let Some(field) = self.text_field(holder, inside, element, field, within) {
                        self.hint(holder, (field, *size), element.layout.padding, hint);
                    }
                });
                return None;
            }
            ElementKind::Switch { of } | ElementKind::Cycler { of } | ElementKind::Tabs { of } => {
                self.widget(parent, node, (element, of), within);
                return None;
            }
            ElementKind::Dropdown { of } | ElementKind::Radio { of } => {
                self.choice(parent, element, of, within);
                return None;
            }
            ElementKind::Actions => {
                self.actions(parent, element, node, within);
                return None;
            }
            // Built as it opens.
            ElementKind::Popup => return None,
            // Named by its row alone: tools and tests find a setting by its name.
            ElementKind::Setting { of } => {
                self.widget(parent, node, (element, of), within);
                return None;
            }
            // The engine builds these, one for each of its things ([`row`]).
            ElementKind::Template { .. } => return None,
            _ => {}
        }
        // The menu's value it shows, if it shows one.
        let mut shows = None;
        let mut says = None;
        // The words of the element, with the size and colour of what says nothing.
        let words = match &element.kind {
            ElementKind::Text {
                text,
                value,
                size,
                color,
                ..
            } => {
                let words = match value {
                    Some(value) if self.gauges.is_some() => {
                        let (gauge, max) = said_of_gauge(value);
                        let gauge = self.gauge(gauge)?;
                        says = Some(HudText { gauge, max });
                        Some(String::new())
                    }
                    // An item's text, else the menu's; nothing to show is not built.
                    Some(name) => {
                        let of_item = within.item.and_then(|item| {
                            let found = item.values.iter().find(|(own, _)| own == name);
                            found.map(|(_, value)| value.clone())
                        });
                        shows = Some(name.clone());
                        Some(of_item.or_else(|| (self.facts.value)(name))?)
                    }
                    None => text.as_ref().map(|key| self.parts.texts.get(key)),
                };
                let own = if self.pixels.of_a_screen {
                    f32::from(SCREEN_TEXT_SIZE)
                } else if in_button {
                    theme.button_font_size
                } else {
                    theme.notice_font_size
                };
                Some((words.unwrap_or_default(), *size, own, color, theme.text))
            }
            ElementKind::GameName { size, color } => Some((
                crate::GAME_TITLE.to_owned(),
                *size,
                theme.title_font_size,
                color,
                theme.text,
            )),
            ElementKind::Notice { size, color } => {
                let notice = self.facts.notice?;
                Some((
                    notice.to_owned(),
                    *size,
                    theme.notice_font_size,
                    color,
                    theme.notice_text,
                ))
            }
            ElementKind::Version { size, color } => Some((
                version(self.parts.texts),
                *size,
                theme.small_font_size,
                color,
                theme.faint_text,
            )),
            ElementKind::Status { size, color } => {
                let status = self.facts.status.as_ref()?;
                Some((
                    status.words.clone(),
                    *size,
                    theme.notice_font_size,
                    color,
                    theme.text,
                ))
            }
            _ => None,
        };
        if words.is_some() {
            of_words(&mut node);
        }
        let frame = element
            .frame
            .as_ref()
            .map(|frame| framed(frame, theme, &mut node, self.pixels.scale));
        let mut entity = parent.spawn(node.clone());
        origin::note(&mut entity, element);
        if let Some(frame) = frame {
            frame.paint(&mut entity);
        }
        if let Some(responsive) = Responsive::of(&element.layout) {
            entity.insert(responsive);
        }
        if let Some(name) = shows {
            entity.insert(MenuValue(name));
        }
        if let Some(says) = says {
            entity.insert(says);
        }
        if self.over_game
            && matches!(
                element.kind,
                ElementKind::Text { .. } | ElementKind::Icon { .. }
            )
            && let Some(item) = within.item.filter(|item| !item.id.is_empty())
        {
            entity.insert(OfItem(item.id.clone()));
        }
        if let Some(shown) = shown {
            entity.insert(shown);
        }
        // A row of the settings' list, or widgets side by side: Up and Down stop on it once.
        let side_by_side = !within.in_row
            && element.kind == ElementKind::Panel
            && element.layout.direction != Some(Flow::Column)
            && element.children.iter().any(takes_focus);
        if within.row || side_by_side {
            entity.insert(UiRow);
        }
        if let Some(item) = within.item.filter(|item| within.row && !item.id.is_empty()) {
            entity.insert(RowOf(item.id.clone()));
        }
        if let ElementKind::Button {
            on_click, textures, ..
        } = &element.kind
        {
            let action = on_click.iter().find_map(|click| match click {
                Click::Do(action) => Some(action.as_str()),
                _ => None,
            });
            let offered = match (action, within.opens) {
                (Some("open"), Some(of)) => {
                    entity.insert(actions::Opens(of));
                    true
                }
                (Some(action), _) => (self.facts.act)(&mut entity, action, within.item),
                (None, _) => false,
            };
            if !offered {
                entity.despawn();
                return None;
            }
            let own = within.item.and_then(|item| {
                let found = item.names.iter().find(|(of, _)| Some(*of) == action);
                found.map(|(_, name)| name.clone())
            });
            let name = element.name.as_deref().or(action).unwrap_or_default();
            let name = own.unwrap_or_else(|| match within.item.map(|item| item.id.as_str()) {
                Some(id) if !id.is_empty() => format!("{name}:{id}"),
                _ => name.to_owned(),
            });
            self.button(&mut entity, (element, textures.as_ref()), node, &name);
        } else if let Some(texture) = &element.image {
            entity.insert(picture(
                self.image(texture),
                element.slice,
                self.pixels.scale,
            ));
        }
        if let Some((words, size, own, color, its)) = words {
            let size = size.map_or(own, f32::from);
            entity.insert((
                Text::new(words),
                TextFont {
                    font_size: FontSize::Px(size * self.pixels.scale),
                    ..default()
                },
                TextColor(text_colour(color.as_deref(), theme, its)),
                TextLayout::justify(if within.left && !in_button {
                    Justify::Left
                } else {
                    Justify::Center
                }),
            ));
        }
        if let ElementKind::Text {
            shadow: Some(shadow),
            ..
        } = &element.kind
        {
            entity.insert(word_shadow(shadow, theme, self.pixels.scale));
        }
        match &element.kind {
            ElementKind::Status { .. } => {
                if let Some(status) = &self.facts.status {
                    (status.mark)(&mut entity);
                }
            }
            ElementKind::Progress { color, back, .. } => {
                let back = text_colour(back.as_deref(), theme, theme.faint_text);
                let filled = text_colour(color.as_deref(), theme, theme.text);
                if let Some(gauge) = fills {
                    let toward = Direction::Right;
                    let (window, _) = revealed(toward, Val::ZERO, Val::ZERO);
                    entity.insert(BackgroundColor(back)).with_child((
                        window,
                        HudFill { gauge, toward },
                        BackgroundColor(filled),
                        Pickable::IGNORE,
                    ));
                } else {
                    entity.insert((MenuProgress, BackgroundColor(back), Visibility::Hidden));
                    entity.with_child((
                        MenuProgressFill,
                        Node {
                            width: Val::ZERO,
                            height: Val::Percent(100.0),
                            ..default()
                        },
                        BackgroundColor(filled),
                    ));
                }
            }
            ElementKind::Icon { blinks_s } => {
                if let Some(icon) = within.item.and_then(|item| item.icon.as_deref()) {
                    entity.insert(picture(self.image(icon), element.slice, self.pixels.scale));
                }
                if let Some(seconds) = blinks_s {
                    entity.insert(Blinks(f32::from(*seconds)));
                }
            }
            ElementKind::Preview {
                fallback,
                fit,
                focus,
            } => {
                let id = within.item.map_or("", |item| item.id.as_str());
                let fallback = stands_for(fallback, id)
                    .map(|name| self.image(name))
                    .unwrap_or_default();
                entity.insert(picture(fallback.clone(), None, self.pixels.scale));
                if let Some(covering) = Covering::of(*fit, *focus) {
                    entity.insert(covering);
                }
                if let Some(key) = within.item.and_then(|item| item.preview.clone()) {
                    entity.insert(Previewed { key, fallback });
                }
            }
            ElementKind::Image {
                texture,
                fill,
                fit,
                focus,
                tint,
            } => {
                let mut picture = picture(self.image(texture), element.slice, self.pixels.scale);
                picture.color = text_colour(tint.as_deref(), theme, picture.color);
                if let (Some(fill), Some(gauge)) = (fill, fills) {
                    let toward = fill.toward;
                    let layout = &element.layout;
                    let size = |side| length(side, self.pixels.scale);
                    let (window, full) = revealed(toward, size(layout.width), size(layout.height));
                    entity.with_child((
                        window,
                        HudFill { gauge, toward },
                        Pickable::IGNORE,
                        children![(full, picture, Pickable::IGNORE)],
                    ));
                } else {
                    entity.insert(picture);
                    if let Some(covering) = Covering::of(*fit, *focus) {
                        // A scene behind the menu: a click on it is a click on nothing.
                        entity.insert((covering, Pickable::IGNORE));
                    }
                }
            }
            _ => {}
        }
        if self.over_game {
            entity.insert(Pickable::IGNORE);
        }
        self.tip(&mut entity, element, within.item);
        // Once all it is painted with is there.
        if let Some(breathes) = element.breathes {
            entity.insert(Breathes::new(breathes));
        }
        let inside = Within {
            button: in_button || matches!(element.kind, ElementKind::Button { .. }),
            item: within.item,
            row: false,
            in_row: within.row || within.in_row,
            left: within.left,
            scrolled: within.scrolled,
            opens: within.opens,
        };
        let long = match &element.kind {
            ElementKind::List { of } => self.facts.long.filter(|long| long.of == of),
            _ => None,
        };
        let windowed = long.is_some_and(|long| long.keys.len() > WHOLE)
            && within.scrolled
            && may_be_windowed(element);
        if let Some(long) = long {
            entity.insert(LongList::new(long.of, long.keys.clone(), windowed));
            if windowed {
                entity.insert(RowLook(Arc::new(element.clone())));
            }
        }
        entity.with_children(|children| {
            if let ElementKind::List { of } = &element.kind {
                let items = match long {
                    // Its rows are asked for later ([`long_rows`]).
                    Some(_) if windowed => Vec::new(),
                    Some(long) => (0..long.keys.len()).filter_map(long.item).collect(),
                    None => (self.facts.items)(of),
                };
                for item in items {
                    let row = Within {
                        item: Some(&item),
                        row: true,
                        ..inside
                    };
                    for child in &element.children {
                        self.element(children, child, row);
                    }
                }
                return;
            }
            if let ElementKind::SlotGrid {
                group,
                first,
                count,
                slot,
                ..
            } = &element.kind
            {
                for index in places(group, *first, *count) {
                    self.slot(
                        children,
                        Node::default(),
                        (group.as_str(), index),
                        slot.as_ref(),
                    );
                }
            }
            for child in &element.children {
                self.element(children, child, inside);
            }
        });
        let built = entity.id();
        if let ElementKind::Button { states, motion, .. } = &element.kind
            && (states.is_some() || motion.is_some())
        {
            let (states, motion) = (states.clone(), *motion);
            // Once all that is inside it is there.
            entity.commands().queue(move |world: &mut World| {
                passage::give(world, built, states.as_ref(), motion);
            });
        }
        Some(built)
    }

    /// The kit's scrolled column, with the children of `element` in it. One that grows fills
    /// what its parent leaves, its rows the theme's distance apart.
    fn scroll(&mut self, parent: &mut ChildSpawnerCommands<'_>, element: &Element, node: Node) {
        if element.layout.grow {
            let column = spawn_scroll(parent, MenuScroll, self.parts.theme);
            self.fill(parent, column, element);
            return;
        }
        let rows = Node {
            // The column is at least as wide as the look says, and as its rows.
            min_width: node.width,
            width: Val::Auto,
            // Its rows are as wide as it, unless the look centres them.
            align_items: if element.layout.center {
                node.align_items
            } else {
                AlignItems::Default
            },
            ..node
        };
        let column = spawn_list(parent, MenuScroll, rows, self.parts.theme);
        self.fill(parent, column, element);
    }

    fn fill(&mut self, parent: &mut ChildSpawnerCommands<'_>, column: Entity, element: &Element) {
        origin::note(&mut parent.commands().entity(column), element);
        parent.commands().entity(column).with_children(|rows| {
            for child in &element.children {
                self.element(rows, child, IN_SCROLL);
            }
        });
    }

    /// The text field of a form, at `node`'s place.
    fn text_field(
        &self,
        parent: &mut ChildSpawnerCommands<'_>,
        mut node: Node,
        element: &Element,
        (of, size): (&str, Option<u16>),
        within: Within<'_>,
    ) -> Option<Entity> {
        let theme = self.parts.theme;
        let mut entity = parent.spawn_empty();
        let widget = (self.facts.widget)(&mut entity, of, within.item);
        let Some(Widget::TextField { initial, max }) = widget else {
            entity.despawn();
            return None;
        };
        if node.width == Val::Auto {
            node.width = px(theme.button_width * 1.6);
        }
        node.border = UiRect::all(px(theme.button_border));
        if element.layout.padding == 0 {
            node.padding = UiRect::all(px(theme.gap * 0.6));
        }
        node.border_radius = BorderRadius::all(px(theme.button_radius * 0.5));
        let frame = element
            .frame
            .as_ref()
            .map(|frame| framed(frame, theme, &mut node, self.pixels.scale));
        entity.insert((
            node,
            again::FieldOf(of.to_owned()),
            TextInput,
            // Clickable into: `PointerFocusPlugin` gives a click's focus only to a `TabIndex`
            // entity, else the click clears the focus (Bevy 0.20.1).
            TabIndex(0),
            EditableText {
                max_characters: Some(max),
                ..EditableText::new(&initial)
            },
            TextCursorStyle::default(),
            TextFont {
                font_size: FontSize::Px(size.map_or(theme.button_font_size, f32::from)),
                ..default()
            },
            TextColor(theme.text),
            BackgroundColor(theme.field),
            BorderColor::all(theme.button_border_color),
        ));
        if let Some(frame) = frame {
            frame.paint(&mut entity);
        }
        origin::note(&mut entity, element);
        Some(entity.id())
    }

    /// The words of the key `hint` over the empty `field`, where its own would begin.
    fn hint(
        &self,
        holder: &mut ChildSpawnerCommands<'_>,
        (field, size): (Entity, Option<u16>),
        padding: u16,
        hint: &str,
    ) {
        let theme = self.parts.theme;
        let inside = if padding == 0 {
            theme.gap * 0.6
        } else {
            f32::from(padding)
        };
        holder.spawn((
            FieldHint(field),
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                left: px(inside + theme.button_border),
                top: px(inside + theme.button_border),
                ..default()
            },
            Text::new(self.parts.texts.get(hint)),
            TextFont {
                font_size: FontSize::Px(size.map_or(theme.button_font_size, f32::from)),
                ..default()
            },
            TextColor(theme.faint_text),
        ));
    }

    /// The switch, cycler, slider, field or tab strip `of` of the kit, inside `node`, which places it. A setting
    /// with many choices is a list that opens ([`choices`]).
    fn widget(
        &self,
        parent: &mut ChildSpawnerCommands<'_>,
        node: Node,
        (element, of): (&Element, &str),
        within: Within<'_>,
    ) {
        let theme = self.parts.theme;
        let setting = matches!(element.kind, ElementKind::Setting { .. });
        // Named as a button of an item is; a setting by its own name, the item's.
        let name = choices::named(of, within.item);
        let mut holder = parent.spawn(node);
        origin::note(&mut holder, element);
        self.tip(&mut holder, element, within.item);
        if within.row {
            holder.insert(UiRow);
        }
        let facts = &self.facts;
        holder.with_children(|holder| {
            let mut entity = holder.spawn_empty();
            match (facts.widget)(&mut entity, of, within.item) {
                Some(Widget::Switch { on, word }) => {
                    entity.insert(switch(name, word, theme));
                    if on {
                        entity.insert(Checked);
                    }
                }
                Some(Widget::Cycler { choices, selected }) => {
                    // A setting may have as many choices as the screen has sizes.
                    if !setting || !self.many(&mut entity, &name, (&choices, selected)) {
                        entity.insert(cycler(&name, choices, selected, theme));
                    }
                }
                Some(Widget::Slider { range, at, mark }) => {
                    entity.insert(slider(range, at, mark, theme));
                }
                Some(Widget::RowField { value, disabled }) => {
                    entity.insert(text_field(value, disabled, theme));
                }
                // The strip is its own node, the kit's.
                Some(Widget::Tabs { tabs, selected }) => {
                    entity.despawn();
                    let strip: Vec<(&str, &str)> = tabs
                        .iter()
                        .map(|(name, label)| (name.as_str(), label.as_str()))
                        .collect();
                    spawn_tabs(holder, &strip, selected, theme);
                }
                Some(Widget::TextField { .. }) | None => entity.despawn(),
            }
        });
    }

    /// The kit's button over `node`: at least the theme's size unless the look says one. It wears its
    /// `textures`, else the element's image.
    fn button(
        &mut self,
        entity: &mut EntityCommands<'_>,
        (element, textures): (&Element, Option<&ButtonTextures>),
        mut node: Node,
        name: &str,
    ) {
        let theme = self.parts.theme;
        let least = |length: Val, own: f32| match length {
            Val::Auto => Val::Px(own),
            said => said,
        };
        // A screen's is laid out as any other of its elements.
        if !self.pixels.of_a_screen {
            node.min_width = least(node.width, theme.button_width);
            node.min_height = least(node.height, theme.button_height);
            (node.width, node.height) = (Val::Auto, Val::Auto);
            if node.max_width == Val::Auto {
                node.max_width = percent(100);
            }
            node.padding = UiRect::axes(px(theme.button_padding), px(0));
            node.border = UiRect::all(px(theme.button_border));
            let radius = match node.min_height {
                Val::Px(height) => theme.button_radius.min(height / 2.0),
                _ => theme.button_radius,
            };
            node.border_radius = BorderRadius::all(px(radius));
        }
        node.justify_content = JustifyContent::Center;
        node.align_items = AlignItems::Center;
        entity.insert((
            node,
            Button,
            TabIndex(0),
            UiButton {
                name: name.to_owned(),
            },
            Hovered::default(),
            BorderColor::all(theme.button_border_color),
            BackgroundColor(theme.button),
        ));
        if let Some(textures) = textures {
            entity.insert((
                picture(
                    self.image(&textures.normal),
                    element.slice,
                    self.pixels.scale,
                ),
                ButtonPictures::new(textures, |name| self.image(name)),
            ));
        } else if let Some(texture) = &element.image {
            entity.insert(picture(
                self.image(texture),
                element.slice,
                self.pixels.scale,
            ));
        }
        if self.facts.focus && !self.focused {
            self.focused = true;
            entity.insert(AutoFocus);
        }
    }

    fn image(&self, name: &str) -> Handle<Image> {
        image(self.parts.server, self.pixels.source, self.pack, name)
    }
}

/// The places of `group` a grid from `first` shows: `count` of them, all the rest without.
fn places(group: &str, first: u16, count: Option<u16>) -> std::ops::Range<u16> {
    let size = MENUS
        .iter()
        .flat_map(|spec| spec.slots)
        .find(|(name, _)| *name == group)
        .map_or(0, |(_, size)| *size);
    let end = count.map_or(size, |count| first.saturating_add(count));
    first..end.min(size)
}

/// The version of the program, a development build's said so.
fn version(texts: &Texts) -> String {
    match game_content::program_commit() {
        Some(_) => game_content::program_version(),
        None => texts.say(
            "mossholm.menu.development_build",
            &[&env!("CARGO_PKG_VERSION")],
        ),
    }
}

#[cfg(test)]
mod tests;
