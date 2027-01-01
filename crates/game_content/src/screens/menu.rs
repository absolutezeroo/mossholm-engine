//! The game's own menus (ADR 0079): `assets/ui/menus/<menu>.ron` is a look like a screen's
//! ([`ScreenLook`]), filled by what the engine gives that menu ([`MenuSpec`]): its actions
//! (`Do`), the conditions its elements may be shown on, and the engine's elements. A menu has no
//! definition nor values, and what its condition hides is not built. What is drawn over the game,
//! the block bar first, is a look of the same kind: its slots are the engine's too.

use std::collections::BTreeSet;

use super::choice;
use super::component::Components;
use super::load::{LookCheck, error_at, parse};
use super::provenance;
use super::style::{Author, Styles};
use super::{
    Accepts, Click, Element, ElementKind, Errors, MAX_SCREEN_FILE_BYTES, ScreenDef, ScreenLook,
    SlotGroup, SlotHolder,
};
use crate::{LoadError, file_stem, pack::PackManifest};

/// What the engine gives one menu.
#[derive(Debug)]
pub struct MenuSpec {
    /// The stem of its look file.
    pub name: &'static str,
    /// What its buttons may do.
    pub actions: &'static [&'static str],
    /// What a look must offer whatever the conditions: a player is never stuck. An action, a
    /// list (`list:name`), a value (`value:name`) or a widget (`field:name`).
    pub required: &'static [&'static str],
    /// What a look must offer too while a condition holds, as `required` names it.
    pub answers: &'static [(&'static str, &'static str)],
    /// The texts the game gives the menu, which a `Text` shows by name.
    pub values: &'static [&'static str],
    /// The kit's widgets it reads, each shown once at most: `field:name`, `switch:name`,
    /// `cycler:name`, `tabs:name`, `setting:name`.
    pub widgets: &'static [&'static str],
    /// The conditions and values that may be used outside the `Scroll`: they never change while
    /// the menu is open, or the menu updates them where they are.
    pub anywhere: &'static [&'static str],
    /// What a `List` or a `Template` may show.
    pub lists: &'static [ListSpec],
    /// What changes is inside its one `Scroll`: the rest is built once, so that what is typed
    /// or picked there stays. A menu without is built whole each time.
    pub scrolls: bool,
    /// What `visible_if` may name.
    pub conditions: &'static [&'static str],
    /// The sets of conditions that may hold together.
    pub cases: &'static [&'static [&'static str]],
    /// The groups of slots the engine fills, each with how many places: a look shows them all.
    pub slots: &'static [(&'static str, u16)],
    /// The engine pack's look, built into the program.
    pub built_in: &'static str,
}

/// One source of a menu's `List`, or of its `Template`.
#[derive(Debug)]
pub struct ListSpec {
    pub name: &'static str,
    /// The look says how one is shown (`Template`) and the engine places them among those of the
    /// menu's other templates; else they are the items of a `List`.
    pub template: bool,
    /// Whether each item has a picture (`Icon`).
    pub icon: bool,
    /// Whether the game keeps a picture of its items (`Preview`).
    pub preview: bool,
    /// The texts each item has.
    pub values: &'static [&'static str],
    /// What the buttons of an item may do.
    pub actions: &'static [&'static str],
    /// The widgets an item has, as `MenuSpec::widgets` names them.
    pub widgets: &'static [&'static str],
    /// What the children of the list must offer, as `MenuSpec::required` names it.
    pub required: &'static [&'static str],
    /// What `visible_if` may name inside an item beside the menu's own: what holds of that item.
    /// Never the name of a condition of the menu.
    pub conditions: &'static [&'static str],
    /// What the children must offer too, whichever of `cases` holds, for the items a condition holds of.
    pub answers: &'static [(&'static str, &'static str)],
    /// The sets of conditions that may hold of one item. A condition in none of them may hold or not:
    /// nothing required may depend on it.
    pub cases: &'static [&'static [&'static str]],
}

/// A list whose items all have the same, without a picture.
pub(super) const PLAIN: ListSpec = ListSpec {
    name: "",
    template: false,
    icon: false,
    preview: false,
    values: &[],
    actions: &[],
    widgets: &[],
    required: &[],
    conditions: &[],
    answers: &[],
    cases: &[&[]],
};

/// The field of a menu whose list is searched, typed in while the list changes.
const SEARCH: &str = "field:search";
/// What a world's `rename` leads to: a question with a field.
const RENAME: &str = "rename";
const ASK_RENAME: &str = "ask-rename";
const NEW_NAME: &str = "field:new-name";
/// Nothing of such a list has what is typed.
const NO_MATCH: &str = "no-match";

/// The places of the block bar shown at once: what the keys of the places pick among.
pub const BLOCK_BAR_PLACES: u16 = 9;

/// The player's statuses, under one of the names they are listed by.
const fn statuses_listed(name: &'static str) -> ListSpec {
    ListSpec {
        name,
        template: false,
        icon: true,
        values: &["name", "time", "times"],
        actions: &[],
        widgets: &[],
        required: &[],
        ..PLAIN
    }
}

/// The look that draws what is said beside an element.
pub const TIPS: &str = "tips";

/// Every menu a pack may restyle, and what it draws over the game.
pub const MENUS: [MenuSpec; 23] = [
    MenuSpec {
        name: "title",
        actions: &["solo", "multiplayer", "options", "quit"],
        required: &["quit"],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &["solo"],
        cases: &[&[], &["solo"]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/title.ron"),
    },
    MenuSpec {
        name: "pause",
        actions: &["resume", "open-lan", "options", "arrange", "quit-to-title"],
        required: &["resume", "quit-to-title"],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &["local", "remote"],
        cases: &[&["local"], &["remote"]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/pause.ron"),
    },
    MenuSpec {
        name: "death",
        actions: &["come-back", "quit-to-title"],
        required: &["come-back", "quit-to-title"],
        answers: &[],
        values: &["words"],
        widgets: &[],
        anywhere: &[],
        // What led to it, the last first: a harm with what it took, or a protection that ended.
        lists: &[ListSpec {
            name: "harms",
            values: &["name", "took", "ago"],
            required: &["value:name"],
            conditions: &["ended"],
            ..PLAIN
        }],
        scrolls: false,
        conditions: &["local", "remote"],
        cases: &[&["local"], &["remote"]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/death.ron"),
    },
    MenuSpec {
        name: "loading",
        actions: &["cancel-loading"],
        required: &["cancel-loading"],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/loading.ron"),
    },
    MenuSpec {
        name: "saving",
        actions: &[],
        required: &[],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/saving.ron"),
    },
    MenuSpec {
        name: "keep_display",
        actions: &["keep-display", "revert-display"],
        required: &["keep-display", "revert-display"],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/keep_display.ron"),
    },
    MenuSpec {
        name: "block_bar",
        actions: &[],
        required: &[],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[("bar", BLOCK_BAR_PLACES)],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/block_bar.ron"),
    },
    MenuSpec {
        name: "solo",
        actions: &[
            "new-world",
            "back",
            "confirm-delete",
            "cancel-delete",
            "confirm-remove-missing",
            "cancel-remove-missing",
            "confirm-repair",
            "cancel-repair",
            "confirm-new-land",
            "cancel-new-land",
            "confirm-rename",
            "cancel-rename",
            "clear-search",
            "reverse-order",
        ],
        required: &["new-world", "back"],
        answers: &[
            ("error", "value:error"),
            ("list", "list:worlds"),
            ("ask-delete", "list:question"),
            ("ask-delete", "confirm-delete"),
            ("ask-delete", "cancel-delete"),
            ("ask-remove-missing", "list:question"),
            ("ask-remove-missing", "confirm-remove-missing"),
            ("ask-remove-missing", "cancel-remove-missing"),
            ("ask-repair", "list:question"),
            ("ask-repair", "confirm-repair"),
            ("ask-repair", "cancel-repair"),
            ("ask-new-land", "list:question"),
            ("ask-new-land", "confirm-new-land"),
            ("ask-new-land", "cancel-new-land"),
        ],
        values: &["error", "found", "direction"],
        widgets: &[SEARCH, "cycler:sort", NEW_NAME],
        anywhere: &["found", "direction"],
        lists: &[
            ListSpec {
                name: "worlds",
                template: false,
                icon: false,
                values: &[
                    "name",
                    // All of the next in one line.
                    "details",
                    "last-played",
                    "mode",
                    "packs",
                    "cheats-allowed",
                    "cheats-used",
                    "status",
                ],
                actions: &["play", "delete", RENAME, "copy", "show-folder"],
                widgets: &[],
                required: &["value:name"],
                conditions: &[
                    "ready",
                    "asks",
                    "blocked",
                    "can-play",
                    "can-delete",
                    "has-preview",
                    "cheats-allowed",
                    "cheats-used",
                ],
                preview: true,
                answers: &[("can-play", "play"), ("can-delete", "delete")],
                cases: &[
                    &["ready", "can-play", "can-delete"],
                    &["asks", "can-play", "can-delete"],
                    &["blocked", "can-delete"],
                    &["blocked"],
                ],
            },
            // The lines of a question before it is answered.
            ListSpec {
                name: "question",
                template: false,
                icon: false,
                values: &["line"],
                actions: &[],
                widgets: &[],
                required: &["value:line"],
                ..PLAIN
            },
        ],
        scrolls: true,
        conditions: &[
            "error",
            "loading",
            "empty",
            "list",
            "searching",
            NO_MATCH,
            "copying",
            ASK_RENAME,
            "ask-delete",
            "ask-remove-missing",
            "ask-repair",
            "ask-new-land",
        ],
        cases: &[
            &["error"],
            &["loading"],
            &["list"],
            &["list", "empty"],
            &["list", "searching"],
            &["list", "searching", NO_MATCH],
            &["ask-delete"],
            &["ask-remove-missing"],
            &["ask-repair"],
            &["ask-new-land"],
        ],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/solo.ron"),
    },
    MenuSpec {
        name: "create",
        actions: &["mode", "allow-cheats", "on-death", "create", "cancel"],
        // Without a name no world is made, and without the error nobody would know why.
        required: &["create", "cancel", "field:world-name", "value:error"],
        answers: &[("games", "cycler:game"), ("add-ons", "list:packs")],
        values: &["mode", "mode-note", "cheats", "on-death", "error"],
        widgets: &["field:world-name", "field:seed", "cycler:game"],
        anywhere: &["games", "mode", "mode-note", "cheats", "on-death", "error"],
        lists: &[ListSpec {
            name: "packs",
            template: false,
            icon: false,
            values: &["name"],
            actions: &[],
            widgets: &["switch:pack"],
            required: &["switch:pack"],
            ..PLAIN
        }],
        scrolls: true,
        conditions: &["games", "add-ons"],
        cases: &[&[], &["games"], &["add-ons"]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/create.ron"),
    },
    MenuSpec {
        name: "multiplayer",
        actions: &["join", "back"],
        required: &[
            "join",
            "back",
            "field:server-address",
            "field:access-code",
            "value:error",
        ],
        answers: &[("lan-error", "value:lan-error"), ("worlds", "list:worlds")],
        values: &["error", "lan-error"],
        widgets: &["field:server-address", "field:access-code"],
        anywhere: &["error"],
        lists: &[ListSpec {
            name: "worlds",
            template: false,
            icon: false,
            values: &["world", "other"],
            actions: &["lan-world"],
            widgets: &[],
            // A world to pick, and a host of another version told apart.
            required: &["lan-world", "value:other"],
            ..PLAIN
        }],
        scrolls: true,
        conditions: &["looking", "worlds", "lan-error"],
        cases: &[&["looking"], &["worlds"], &["lan-error"]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/multiplayer.ron"),
    },
    MenuSpec {
        name: "options",
        // The last two choose for every element of the Debug page at once.
        actions: &["done", "undo-changes", "debug-default", "debug-performance"],
        required: &["done", "tabs:page", "value:save-notice"],
        answers: &[("advanced", "cycler:level")],
        values: &["save-notice"],
        // "filter" searches the long pages: a look without it is as it was.
        widgets: &["tabs:page", "cycler:level", "field:filter"],
        anywhere: &["advanced", "debug", "searched", "save-notice"],
        lists: &[
            ListSpec {
                name: "setting",
                template: true,
                icon: false,
                values: &["label", "badge", "explanation", "value", "error"],
                actions: &["reset"],
                widgets: &["setting:value"],
                // A refusal unsaid would look like a setting that does not work.
                required: &[
                    "value:label",
                    "value:value",
                    "value:error",
                    "setting:value",
                    "reset",
                ],
                ..PLAIN
            },
            // A pack's name, or a section's, over its rows.
            ListSpec {
                name: "section",
                template: true,
                icon: false,
                values: &["section"],
                actions: &[],
                widgets: &[],
                required: &["value:section"],
                ..PLAIN
            },
            // An action of the Keys page and its first two keys.
            ListSpec {
                name: "key",
                template: true,
                icon: false,
                values: &["label", "shared", "taken", "key-1", "key-2"],
                actions: &["keep-here", "key-1", "key-2", "reset"],
                widgets: &[],
                required: &["value:label", "key-1", "key-2", "reset"],
                ..PLAIN
            },
            ListSpec {
                name: "keys-help",
                template: true,
                icon: false,
                values: &[],
                actions: &["reset-keys"],
                widgets: &[],
                required: &["reset-keys"],
                ..PLAIN
            },
        ],
        scrolls: true,
        conditions: &["advanced", "debug", "searched"],
        cases: &[&[], &["advanced", "searched"], &["debug", "searched"]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/options.ron"),
    },
    // Over the options while a new key is asked for: the next key answers.
    MenuSpec {
        name: "key_capture",
        actions: &[],
        required: &["value:asked", "value:refused"],
        answers: &[],
        values: &["asked", "refused"],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/key_capture.ron"),
    },
    // The dot the aim goes through, over the game.
    MenuSpec {
        name: "crosshair",
        actions: &[],
        required: &[],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/crosshair.ron"),
    },
    // What the player is told over the game while it is true.
    MenuSpec {
        name: "notices",
        actions: &[],
        required: &["list:notices"],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[ListSpec {
            name: "notices",
            template: false,
            icon: false,
            values: &["notice"],
            actions: &[],
            widgets: &[],
            required: &["value:notice"],
            ..PLAIN
        }],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/notices.ron"),
    },
    // What just happened, told for a few seconds over everything.
    MenuSpec {
        name: "messages",
        actions: &[],
        required: &["list:messages"],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[ListSpec {
            name: "messages",
            values: &["message"],
            required: &["value:message"],
            conditions: &["error", "done"],
            cases: &[&["error"], &["done"]],
            ..PLAIN
        }],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/messages.ron"),
    },
    // The player's statuses over the game, all of them, or those that harm it and the others apart.
    MenuSpec {
        name: "statuses",
        actions: &[],
        required: &[],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[
            statuses_listed("statuses"),
            statuses_listed("harmful"),
            statuses_listed("helpful"),
        ],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/statuses.ron"),
    },
    // What is heard, in words, for a player who asks for it.
    MenuSpec {
        name: "subtitles",
        actions: &[],
        required: &["list:subtitles"],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[ListSpec {
            name: "subtitles",
            template: false,
            icon: false,
            values: &["words", "way", "times"],
            actions: &[],
            widgets: &[],
            required: &["value:words"],
            ..PLAIN
        }],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/subtitles.ron"),
    },
    // Where the player arranges what is over the game, which goes on behind.
    MenuSpec {
        name: "arrange",
        actions: &[
            "arrange-done",
            "arrange-undo",
            "arrange-larger",
            "arrange-smaller",
            "arrange-hide",
            "arrange-reset",
            "arrange-reset-all",
        ],
        required: &["arrange-done", "arrange-reset-all"],
        answers: &[],
        values: &["name", "size"],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/arrange.ron"),
    },
    // How many displays have no room over the game (`super::place`).
    MenuSpec {
        name: "crowded",
        actions: &[],
        required: &[],
        answers: &[],
        values: &["words", "count"],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/crowded.ron"),
    },
    // The emotes around the centre: the engine places them, their templates say how.
    MenuSpec {
        name: "emote_wheel",
        actions: &[],
        required: &[],
        answers: &[],
        values: &[],
        widgets: &[],
        anywhere: &[],
        lists: &[
            ListSpec {
                name: "hint",
                template: true,
                icon: false,
                values: &["hint"],
                actions: &[],
                widgets: &[],
                required: &["value:hint"],
                ..PLAIN
            },
            ListSpec {
                name: "emote",
                template: true,
                icon: false,
                values: &["emote"],
                actions: &[],
                widgets: &[],
                required: &["value:emote"],
                ..PLAIN
            },
            ListSpec {
                name: "picked",
                template: true,
                icon: false,
                values: &["emote"],
                actions: &[],
                widgets: &[],
                required: &["value:emote"],
                ..PLAIN
            },
        ],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/emote_wheel.ron"),
    },
    // How the choices that say nothing of it are drawn, in every menu.
    MenuSpec {
        name: choice::CHOICES,
        actions: &[],
        required: &choice::DRAWN,
        answers: &[],
        values: &[],
        widgets: &choice::DRAWN,
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/choices.ron"),
    },
    // How the `tip` of an element is drawn, in every menu.
    MenuSpec {
        name: TIPS,
        actions: &[],
        required: &["value:tip"],
        answers: &[],
        values: &["tip"],
        widgets: &[],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/tips.ron"),
    },
    // The command console, over the game while it is open.
    MenuSpec {
        name: "console",
        actions: &[],
        required: &["value:log", "field:line"],
        answers: &[],
        values: &["log"],
        widgets: &["field:line"],
        anywhere: &[],
        lists: &[],
        scrolls: false,
        conditions: &[],
        cases: &[&[]],
        slots: &[],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/console.ron"),
    },
];

/// The `pack:stem` ids of a pack's screen textures, for [`check_menu`].
pub fn menu_texture_ids<S: AsRef<str>>(pack: &str, names: &[S]) -> Vec<String> {
    names
        .iter()
        .filter_map(|name| file_stem(name.as_ref(), "png"))
        .map(|stem| format!("{pack}:{stem}"))
        .collect()
}

/// A pack's look of the menu `spec`, from the text of `file`: whole, or refused whole. The
/// components it uses and its styles are already in it, as if each element had been written out by hand.
///
/// # Errors
///
/// Every problem of the file.
pub fn check_menu(
    spec: &MenuSpec,
    file: &str,
    src: &str,
    manifest: &PackManifest,
    textures: &BTreeSet<String>,
    components: &Components,
    styles: &Styles,
) -> Result<ScreenLook, LoadError> {
    let mut errors = Errors::new();
    if src.len() > MAX_SCREEN_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_SCREEN_FILE_BYTES}", src.len());
        return Err(LoadError::Invalid(vec![error_at(file, message)]));
    }
    let mut look: ScreenLook = parse(file, src).map_err(|error| LoadError::Invalid(vec![error]))?;
    let author = Author::new(manifest, textures);
    // Without all of its components, the rest would be told of a look that is not the file's.
    let filled = components.place(&author, &mut look).map_err(|problems| {
        let told = |problem: String| error_at(file, problem);
        LoadError::Invalid(problems.into_iter().map(told).collect())
    })?;
    let author = author.vouching(filled.vouched.clone());
    let (mut styled, problems, dressed) = styles.dress(&author, &filled.origins, &mut look);
    errors.extend(problems.into_iter().map(|problem| error_at(file, problem)));
    styled.extend(
        (filled.vouched.into_iter())
            .filter(|(what, _)| *what == "texture")
            .map(|(_, id)| id),
    );
    let definition = ScreenDef {
        slots: spec
            .slots
            .iter()
            .map(|&(name, count)| SlotGroup {
                name: name.to_owned(),
                count,
                from: SlotHolder::Player,
                columns: 0,
                makes: Vec::new(),
                accepts: Accepts::default(),
                slots: Vec::new(),
                worn: Vec::new(),
            })
            .collect(),
        ..ScreenDef::default()
    };
    LookCheck::run(
        file,
        manifest,
        (textures, &styled),
        (&definition, Some(spec)),
        (&look, &filled.origins),
        &mut errors,
    );
    for case in spec.cases {
        let answers = spec
            .answers
            .iter()
            .filter(|(condition, _)| case.contains(condition))
            .map(|(_, required)| required);
        for required in spec.required.iter().chain(answers) {
            if !offers(&look.root, case, required) {
                let message = format!("nothing offers `{required}` when {case:?} holds");
                errors.push(error_at(file, message));
            }
        }
    }
    for list in spec.lists {
        check_list(&look.root, list, file, &mut errors);
        if let Some(short) = &look.short {
            check_list(short, list, file, &mut errors);
        }
        let templates = count(
            &look.root,
            &|element| matches!(&element.kind, ElementKind::Template { of } if of == list.name),
        );
        if list.template && templates != 1 {
            let message = format!("expected one Template of `{}`", list.name);
            errors.push(error_at(file, message));
        }
    }
    // The menu reads a widget by its name: two would not agree.
    for widget in spec.widgets {
        if count(&look.root, &|element| {
            widget_name(element).as_deref() == Some(*widget)
        }) > 1
        {
            errors.push(error_at(file, format!("`{widget}` is shown twice")));
        }
    }
    check_search(&look.root, file, &mut errors);
    check_rename(&look.root, file, &mut errors);
    choice::check(&look.root, spec.name == choice::CHOICES, file, &mut errors);
    // What the game shows anew is what it fills again: the rest is built once.
    if spec.scrolls {
        if count(&look.root, &|element| element.kind == ElementKind::Scroll) != 1 {
            errors.push(error_at(file, "one Scroll holds what changes".to_owned()));
        }
        if changes_outside_scroll(&look.root, spec.anywhere) {
            let message = "`visible_if`, `List` and `value` go inside the Scroll".to_owned();
            errors.push(error_at(file, message));
        }
    }
    // A place left out could be the one picked, and the player would not see it.
    for &(group, count) in spec.slots {
        if placed(&look.root, group, count) < u32::from(count) {
            errors.push(error_at(
                file,
                format!("not all {count} places of `{group}` are shown"),
            ));
        }
    }
    if errors.is_empty() {
        provenance::mark(&mut look, file, &filled.origins, dressed);
        Ok(look)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// A look with a search keeps it out of what is filled again, where the letters typed would be lost, and says
/// when nothing is found: an empty list alone would look like one without anything.
fn check_search(root: &Element, file: &str, errors: &mut Errors) {
    let is_search = |element: &Element| widget_name(element).as_deref() == Some(SEARCH);
    if count(root, &is_search) == 0 {
        return;
    }
    let scrolled =
        |element: &Element| element.kind == ElementKind::Scroll && count(element, &is_search) > 0;
    if count(root, &scrolled) > 0 {
        let message = format!("`{SEARCH}` goes outside the Scroll, which is built again");
        errors.push(error_at(file, message));
    }
    let says = |element: &Element| element.visible_if.as_deref() == Some(NO_MATCH);
    if count(root, &says) == 0 {
        let message = format!("with `{SEARCH}`, something is shown when `{NO_MATCH}` holds");
        errors.push(error_at(file, message));
    }
}

/// How many of the `count` places of `group` the elements from `element` show (one shown twice
/// is refused already).
fn placed(element: &Element, group: &str, count: u16) -> u32 {
    let own = match &element.kind {
        ElementKind::Slot { group: its, .. } if its == group => 1,
        ElementKind::SlotGrid {
            group: its,
            first,
            count: shown,
            ..
        } if its == group => u32::from(shown.unwrap_or_else(|| count.saturating_sub(*first))),
        _ => 0,
    };
    element.children.iter().fold(own, |sum, child| {
        sum.saturating_add(placed(child, group, count))
    })
}

/// A look that renames asks for the name, and lets go of it. One without is as it was before there was any.
fn check_rename(root: &Element, file: &str, errors: &mut Errors) {
    let renames = |element: &Element| {
        matches!(&element.kind, ElementKind::Button { on_click, .. }
            if on_click.iter().any(|click| matches!(click, Click::Do(does) if does == RENAME)))
    };
    if count(root, &renames) == 0 {
        return;
    }
    for required in [NEW_NAME, "confirm-rename", "cancel-rename"] {
        if !offers(root, &[ASK_RENAME], required) {
            errors.push(error_at(
                file,
                format!("with `{RENAME}`, nothing offers `{required}` when `{ASK_RENAME}` holds"),
            ));
        }
    }
}

/// Whether what is shown in `case` offers `required`: a button's action, `list:name` or
/// `value:name`.
pub(super) fn offers(element: &Element, case: &[&str], required: &str) -> bool {
    if element
        .visible_if
        .as_deref()
        .is_some_and(|condition| !case.contains(&condition))
    {
        return false;
    }
    let own = match &element.kind {
        ElementKind::Button { on_click, .. } => on_click
            .iter()
            .any(|click| matches!(click, Click::Do(done) if done == required)),
        ElementKind::List { of } => required.strip_prefix("list:") == Some(of.as_str()),
        ElementKind::Text {
            value: Some(value), ..
        } => required.strip_prefix("value:") == Some(value.as_str()),
        _ => widget_name(element).as_deref() == Some(required),
    };
    own || element
        .children
        .iter()
        .any(|child| offers(child, case, required))
}

/// `field:name`, `switch:name` or `cycler:name` for a widget.
pub(super) fn widget_name(element: &Element) -> Option<String> {
    let (kind, of) = match &element.kind {
        ElementKind::TextField { of, .. } => ("field", of),
        ElementKind::Switch { of } => ("switch", of),
        ElementKind::Cycler { of } | ElementKind::Dropdown { of } | ElementKind::Radio { of } => {
            ("cycler", of)
        }
        ElementKind::Tabs { of } => ("tabs", of),
        ElementKind::Setting { of } => ("setting", of),
        _ => return None,
    };
    Some(format!("{kind}:{of}"))
}

/// Every `List` and `Template` of `list` offers what one of its items needs.
fn check_list(element: &Element, list: &ListSpec, file: &str, errors: &mut Errors) {
    let shows = match &element.kind {
        ElementKind::List { of } | ElementKind::Template { of } => of == list.name,
        _ => false,
    };
    if shows {
        if matches!(element.kind, ElementKind::Template { .. }) && element.children.len() != 1 {
            let message = format!("the template `{}` takes one child", list.name);
            errors.push(error_at(file, message));
        }
        for widget in list.widgets {
            let shown = count(element, &|element| {
                widget_name(element).as_deref() == Some(*widget)
            });
            if shown > 1 {
                errors.push(error_at(file, format!("`{widget}` is shown twice")));
            }
        }
        for case in list.cases {
            let answers = (list.answers.iter())
                .filter(|(condition, _)| case.contains(condition))
                .map(|(_, required)| required);
            for required in list.required.iter().chain(answers) {
                let offered = (element.children.iter()).any(|child| offers(child, case, required));
                if !offered {
                    let when = if case.is_empty() {
                        String::new()
                    } else {
                        format!(" when {case:?} holds of an item")
                    };
                    let message = format!("the list `{}` offers no `{required}`{when}", list.name);
                    errors.push(error_at(file, message));
                }
            }
        }
    }
    for child in &element.children {
        check_list(child, list, file, errors);
    }
}

/// How many elements from `element` are `such`.
fn count(element: &Element, such: &dyn Fn(&Element) -> bool) -> usize {
    element
        .children
        .iter()
        .fold(usize::from(such(element)), |sum, child| {
            sum.saturating_add(count(child, such))
        })
}

fn changes_outside_scroll(element: &Element, anywhere: &[&str]) -> bool {
    let stays = |name: &Option<String>| {
        (name.as_deref())
            .is_none_or(|name| anywhere.contains(&name) || choice::FOLLOWED.contains(&name))
    };
    if element.kind == ElementKind::Scroll {
        return !stays(&element.visible_if);
    }
    let changes = !stays(&element.visible_if)
        || match &element.kind {
            ElementKind::List { .. } | ElementKind::Template { .. } => true,
            ElementKind::Text { value, .. } => !stays(value),
            _ => false,
        };
    changes
        || element
            .children
            .iter()
            .any(|child| changes_outside_scroll(child, anywhere))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_manifest;

    fn check(spec: &MenuSpec, src: &str) -> Result<ScreenLook, String> {
        let manifest =
            parse_manifest(r#"(id: "mossholm", version: "0.1.0", api_version: 1, depends: [])"#)
                .expect("test manifest");
        // The textures of the engine pack its built-in looks draw.
        let textures = BTreeSet::from(["mossholm:crosshair".to_owned()]);
        check_menu(
            spec,
            "menu.ron",
            src,
            &manifest,
            &textures,
            &Components::default(),
            &Styles::default(),
        )
        .map_err(|error| error.to_string())
    }

    #[test]
    fn the_built_in_menus_hold() {
        for spec in &MENUS {
            let look =
                check(spec, spec.built_in).unwrap_or_else(|error| panic!("{}: {error}", spec.name));
            // The program reads them without any pack: they have no style to put in place.
            assert_eq!(
                look,
                parse::<ScreenLook>("menu.ron", spec.built_in).unwrap()
            );
        }
    }

    /// A menu's button has the theme's size without one of its own; its textures are checked as any.
    #[test]
    fn a_menus_button_takes_textures_without_a_size() {
        let [title, ..] = &MENUS;
        let from = r#"Button(on_click: [Do("quit")])"#;
        assert!(title.built_in.contains(from));
        let with = |hover: &str| {
            let to = format!(
                r#"Button(on_click: [Do("quit")], textures: (normal: "crosshair", hover: "{hover}"))"#
            );
            check(title, &title.built_in.replace(from, &to))
        };
        with("crosshair").expect("known textures");
        let error = with("lost").expect_err("refused");
        assert!(error.contains("unknown texture `lost`"), "{error}");
    }

    #[test]
    fn a_menu_keeps_its_way_out_and_takes_only_what_the_engine_gives() {
        let [title, pause, ..] = &MENUS;
        for (spec, from, to, expected) in [
            (
                title,
                r#"Do("quit")"#,
                r#"Do("options")"#,
                "nothing offers `quit`",
            ),
            (
                title,
                r#"Do("quit")"#,
                r#"Do("erase")"#,
                "unknown menu action",
            ),
            (
                title,
                r#"Do("quit")"#,
                r#"Action("quit")"#,
                "unknown action",
            ),
            (
                title,
                r#"Do("quit")"#,
                r#"Toggle("x")"#,
                "only does actions",
            ),
            (
                title,
                "kind: Button(on_click: [Do(\"quit\")])",
                "visible_if: \"solo\", kind: Button(on_click: [Do(\"quit\")])",
                "nothing offers `quit`",
            ),
            (
                title,
                r#"visible_if: "solo""#,
                r#"visible_if: "rich""#,
                "unknown condition",
            ),
            (
                pause,
                r#"visible_if: "remote""#,
                r#"visible_if: "local""#,
                "nothing offers `quit-to-title`",
            ),
        ] {
            assert!(spec.built_in.contains(from), "{}: no `{from}`", spec.name);
            let error = check(spec, &spec.built_in.replace(from, to)).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
        assert!(check(title, "(root: (kind: Text(text: \"ns.a\")))").is_err());
    }

    #[test]
    fn the_world_list_keeps_what_playing_and_deciding_need() {
        let solo = MENUS
            .iter()
            .find(|spec| spec.name == "solo")
            .expect("the world list");
        for (from, to, expected) in [
            (r#"Do("play")"#, r#"Do("delete")"#, "offers no `play`"),
            (
                r#"Do("confirm-delete")"#,
                r#"Do("cancel-delete")"#,
                "nothing offers `confirm-delete`",
            ),
            (
                r#"value: "line""#,
                r#"value: "name""#,
                "offers no `value:line`",
            ),
            (r#"of: "worlds""#, r#"of: "players""#, "unknown list"),
            ("kind: Scroll,", "kind: Panel,", "one Scroll"),
            // Words take a colour of the theme by its name, and no other word.
            (
                r#"color: "notice_text""#,
                r#"color: "warning""#,
                "expected `RRGGBB`",
            ),
        ] {
            assert!(solo.built_in.contains(from), "no `{from}`");
            let error = check(solo, &solo.built_in.replace(from, to)).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }

    /// What holds of one world is asked inside its row alone, and may hide a button only where it has
    /// nothing to do.
    #[test]
    fn a_row_of_the_world_list_asks_what_its_world_is() {
        let solo = MENUS
            .iter()
            .find(|spec| spec.name == "solo")
            .expect("the world list");
        let details = r#"(kind: Text(value: "details", size: 16))"#;
        let play = r#"kind: Button(on_click: [Do("play")])"#;
        let delete = r#"kind: Button(on_click: [Do("delete")])"#;
        let with = |from: &str, to: String| {
            assert!(solo.built_in.contains(from), "no `{from}`");
            check(solo, &solo.built_in.replacen(from, &to, 1))
        };
        for value in [
            "last-played",
            "mode",
            "packs",
            "cheats-allowed",
            "cheats-used",
            "status",
        ] {
            with(details, format!(r#"(kind: Text(value: "{value}"))"#)).expect(value);
        }
        for condition in [
            "ready",
            "asks",
            "blocked",
            "can-play",
            "can-delete",
            "has-preview",
            "cheats-allowed",
            "cheats-used",
        ] {
            let to = format!(r#"(visible_if: "{condition}", kind: Text(value: "details"))"#);
            with(details, to).expect(condition);
        }
        with(play, format!(r#"visible_if: "can-play", {play}"#)).expect("nothing to play");
        with(delete, format!(r#"visible_if: "can-delete", {delete}"#)).expect("not to delete");
        for (from, to, expected) in [
            (
                details,
                r#"(visible_if: "rich", kind: Text(value: "details"))"#.to_owned(),
                "unknown condition `rich`",
            ),
            (
                r#"visible_if: "empty""#,
                r#"visible_if: "ready""#.to_owned(),
                "unknown condition `ready`",
            ),
            (
                play,
                format!(r#"visible_if: "ready", {play}"#),
                "offers no `play` when [\"asks\"",
            ),
            (
                delete,
                format!(r#"visible_if: "can-play", {delete}"#),
                "offers no `delete` when [\"blocked\"",
            ),
            (
                play,
                format!(r#"visible_if: "cheats-used", {play}"#),
                "offers no `play`",
            ),
        ] {
            let error = with(from, to).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }

    /// A list's conditions are told from the menu's by their names alone.
    #[test]
    fn the_conditions_of_items_are_named_once() {
        for spec in &MENUS {
            for list in spec.lists {
                let own = |name: &&str| list.conditions.contains(name);
                for condition in list.conditions {
                    assert!(!spec.conditions.contains(condition), "{condition}");
                }
                assert!(list.cases.iter().copied().flatten().all(own));
                assert!(list.answers.iter().map(|(name, _)| name).all(own));
                assert!(!list.cases.is_empty(), "{}: nothing is checked", list.name);
            }
        }
    }

    #[test]
    fn the_world_creation_form_keeps_what_making_a_world_needs() {
        let create = MENUS
            .iter()
            .find(|spec| spec.name == "create")
            .expect("the creation form");
        for (from, to, expected) in [
            (
                r#"of: "world-name""#,
                r#"of: "seed""#,
                "nothing offers `field:world-name`",
            ),
            (r#"of: "world-name""#, r#"of: "title""#, "unknown field"),
            (r#"of: "pack""#, r#"of: "mod""#, "unknown switch"),
            (
                r#"value: "error""#,
                r#"value: "cheats""#,
                "nothing offers `value:error`",
            ),
            (
                r#"(kind: Cycler(of: "game")),"#,
                r#"(kind: Cycler(of: "game")), (kind: Cycler(of: "game")),"#,
                "shown twice",
            ),
        ] {
            assert!(create.built_in.contains(from), "no `{from}`");
            let error = check(create, &create.built_in.replace(from, to)).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }

    #[test]
    fn the_options_keep_their_pages_and_what_a_row_needs() {
        let options = MENUS
            .iter()
            .find(|spec| spec.name == "options")
            .expect("the options");
        for (from, to, expected) in [
            (
                r#"Tabs(of: "page")"#,
                r#"Tabs(of: "pages")"#,
                "unknown tabs",
            ),
            (
                r#"Do("done")"#,
                r#"Do("undo-changes")"#,
                "nothing offers `done`",
            ),
            (
                r#"Setting(of: "value")"#,
                r#"Setting(of: "other")"#,
                "unknown setting",
            ),
            (
                r#"value: "error""#,
                r#"value: "badge""#,
                "offers no `value:error`",
            ),
            (
                r#"Template(of: "section")"#,
                r#"List(of: "section")"#,
                "unknown list",
            ),
            (
                r#"Template(of: "keys-help")"#,
                r#"Template(of: "section")"#,
                "expected one Template",
            ),
        ] {
            assert!(options.built_in.contains(from), "no `{from}`");
            let error = check(options, &options.built_in.replace(from, to)).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }

    #[test]
    fn an_icon_is_that_of_an_item_that_has_one() {
        let of = |name: &str| {
            let found = MENUS.iter().find(|spec| spec.name == name);
            found.expect("a look over the game")
        };
        let list = |of: &str, icon: &str| {
            format!(
                "(root: (kind: Panel, children: [(kind: List(of: \"{of}\"), children: [{icon}])]))"
            )
        };
        let icon = "(kind: Icon(blinks_s: 10), layout: (width: Px(24), height: Px(24)))";
        check(of("statuses"), &list("harmful", icon)).expect("the picture of a status");
        for (spec, src, expected) in [
            (
                "statuses",
                list("helpful", "(kind: Icon())"),
                "a width and a height",
            ),
            (
                "notices",
                list("notices", icon),
                "whose items have a picture",
            ),
            (
                "statuses",
                format!("(root: (kind: Panel, children: [{icon}]))"),
                "whose items have a picture",
            ),
        ] {
            let error = check(of(spec), &src).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }

    /// The search is outside what is filled again, and a look with one says when nothing is found. One without is
    /// as it was.
    #[test]
    fn a_search_is_kept_apart_and_says_when_it_finds_nothing() {
        let solo = MENUS
            .iter()
            .find(|spec| spec.name == "solo")
            .expect("the world list");
        let look = |outside: &str, inside: &str| {
            let src = format!(
                r#"(root: (kind: Panel, children: [
                    {outside}
                    (kind: Scroll, children: [
                        {inside}
                        (kind: Text(value: "error"), visible_if: "error"),
                        (kind: List(of: "question"), children: [(kind: Text(value: "line"))]),
                        (kind: List(of: "worlds"), children: [
                            (kind: Text(value: "name")),
                            (kind: Button(on_click: [Do("play")])),
                            (kind: Button(on_click: [Do("delete")])),
                        ]),
                        {answers}
                    ]),
                    (kind: Button(on_click: [Do("new-world")])),
                    (kind: Button(on_click: [Do("back")])),
                ]))"#,
                answers = ["delete", "remove-missing", "repair", "new-land"]
                    .map(|of| {
                        format!(
                            r#"(kind: Button(on_click: [Do("confirm-{of}")])),
                            (kind: Button(on_click: [Do("cancel-{of}")])),"#
                        )
                    })
                    .concat(),
            );
            check(solo, &src)
        };
        let field = r#"(kind: TextField(of: "search", hint: "a.b")),"#;
        let nothing = r#"(kind: Text(text: "a.b"), visible_if: "no-match"),"#;
        let around = r#"(kind: Cycler(of: "sort")), (kind: Text(value: "found")),
            (kind: Text(value: "direction")), (kind: Button(on_click: [Do("clear-search")])),
            (kind: Button(on_click: [Do("reverse-order")])),"#;
        look("", "").expect("made before there was a search");
        look(field, nothing).expect("a search");
        look(&format!("{field}{around}"), nothing).expect("all of it");
        for (outside, inside, expected) in [
            (field, String::new(), "when `no-match` holds"),
            ("", format!("{field}{nothing}"), "outside the Scroll"),
            (
                r#"(kind: TextField(of: "search", hint: "Not a key")),"#,
                nothing.to_owned(),
                "expected a key",
            ),
            (
                r#"(kind: TextField(of: "seed")),"#,
                String::new(),
                "unknown field",
            ),
        ] {
            let error = look(outside, &inside).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }

    /// A picture of the item, in a list that has them, with textures of the pack to stand for it.
    #[test]
    fn a_preview_is_that_of_an_item_that_has_one() {
        let solo = MENUS
            .iter()
            .find(|spec| spec.name == "solo")
            .expect("the world list");
        let details = r#"(kind: Text(value: "details", size: 16))"#;
        assert!(solo.built_in.contains(details), "no `{details}`");
        // Beside what the row says.
        let with = |kind: &str| {
            let both =
                format!("{details}, (kind: {kind}, layout: (width: Px(128), height: Px(72)))");
            check(solo, &solo.built_in.replacen(details, &both, 1))
        };
        for kind in [
            r#"Preview(fallback: ["crosshair"])"#,
            r#"Preview(fallback: ["crosshair", "mossholm:crosshair"], fit: Stretch)"#,
            r#"Preview(fallback: ["crosshair"], focus: (x: 50, y: 20))"#,
        ] {
            with(kind).expect(kind);
        }
        let nine = format!("Preview(fallback: [{}])", r#""crosshair","#.repeat(9));
        for (kind, expected) in [
            ("Preview(fallback: [])", "expected 1 to 8 textures"),
            (nine.as_str(), "expected 1 to 8 textures"),
            (r#"Preview(fallback: ["lost"])"#, "unknown texture `lost`"),
            (r#"Preview(fallback: ["other:page"])"#, "does not depend on"),
            (
                r#"Preview(fallback: ["crosshair"], fit: Stretch, focus: (x: 1, y: 1))"#,
                "needs `fit: Cover`",
            ),
        ] {
            let error = with(kind).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
        let line = r#"(kind: Text(value: "line", color: "notice_text"))"#;
        for (from, to, expected) in [
            (
                line,
                format!(
                    r#"{line}, (kind: Preview(fallback: ["crosshair"]), layout: (width: Px(1), height: Px(1)))"#
                ),
                "whose items have one",
            ),
            (
                details,
                format!(r#"{details}, (kind: Preview(fallback: ["crosshair"]))"#),
                "a width and a height",
            ),
        ] {
            let error = check(solo, &solo.built_in.replacen(from, &to, 1)).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }

    #[test]
    fn the_block_bar_shows_all_its_places_once() {
        let bar = MENUS
            .iter()
            .find(|spec| spec.name == "block_bar")
            .expect("the block bar");
        let grid =
            |fields: &str| format!("(root: (kind: Panel, children: [(kind: SlotGrid({fields}))]))");
        check(bar, &grid("group: \"bar\", columns: 3")).expect("all nine, in three rows");
        for (fields, expected) in [
            ("group: \"bar\", columns: 9, count: 5", "not all 9 places"),
            ("group: \"bar\", columns: 9, first: 1", "not all 9 places"),
            ("group: \"chest\", columns: 9", "unknown slot group"),
        ] {
            let error = check(bar, &grid(fields)).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }
    /// A tip says a text or a value of the item it is in, on what a menu shows and can point at.
    #[test]
    fn a_tip_says_a_text_or_a_value_of_its_item() {
        let solo = MENUS.iter().find(|menu| menu.name == "solo").unwrap();
        let of_play = r#"tip: Value("status"),"#;
        // Play's, the first of the row.
        assert!(solo.built_in.contains(of_play));
        let with = |tip: &str| check(solo, &solo.built_in.replacen(of_play, tip, 1));
        with(r#"tip: Text("a.why"),"#).expect("a text");
        with("").expect("none");
        for (tip, expected) in [
            (r#"tip: Value("state"),"#, "no value of the item"),
            // The menu's, not the world's.
            (r#"tip: Value("found"),"#, "no value of the item"),
            (r#"tip: Text("Not a key"),"#, "a key of the language files"),
        ] {
            let error = with(tip).expect_err(expected);
            assert!(error.contains(expected), "{expected}: {error}");
        }
        let scroll = "kind: Scroll,";
        assert_eq!(solo.built_in.matches(scroll).count(), 1);
        let on_it = format!(r#"{scroll} tip: Text("a.why"),"#);
        let error = check(solo, &solo.built_in.replace(scroll, &on_it)).expect_err("a Scroll");
        assert!(error.contains("no `tip` on a Scroll"), "{error}");
    }
}
