//! The game's own menus (ADR 0079): `assets/ui/menus/<menu>.ron` is a look like a screen's
//! ([`ScreenLook`]), filled by what the engine gives that menu ([`MenuSpec`]): its actions
//! (`Do`), the conditions its elements may be shown on, and the engine's elements. A menu has no
//! definition, values nor slots, and what its condition hides is not built.

use std::collections::BTreeSet;

use super::load::{LookCheck, error_at, parse};
use super::{Click, Element, ElementKind, Errors, MAX_SCREEN_FILE_BYTES, ScreenDef, ScreenLook};
use crate::{LoadError, file_stem, pack::PackManifest};

/// What the engine gives one menu.
#[derive(Debug)]
pub struct MenuSpec {
    /// The stem of its look file.
    pub name: &'static str,
    /// What its buttons may do.
    pub actions: &'static [&'static str],
    /// What a look must offer whatever the conditions: a player is never stuck.
    pub required: &'static [&'static str],
    /// What `visible_if` may name.
    pub conditions: &'static [&'static str],
    /// The sets of conditions that may hold together.
    pub cases: &'static [&'static [&'static str]],
    /// The engine pack's look, built into the program.
    pub built_in: &'static str,
}

/// Every menu a pack may restyle.
pub const MENUS: [MenuSpec; 5] = [
    MenuSpec {
        name: "title",
        actions: &["solo", "multiplayer", "options", "quit"],
        required: &["quit"],
        conditions: &["solo"],
        cases: &[&[], &["solo"]],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/title.ron"),
    },
    MenuSpec {
        name: "pause",
        actions: &["resume", "open-lan", "options", "quit-to-title"],
        required: &["resume", "quit-to-title"],
        conditions: &["local", "remote"],
        cases: &[&["local"], &["remote"]],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/pause.ron"),
    },
    MenuSpec {
        name: "loading",
        actions: &["cancel-loading"],
        required: &["cancel-loading"],
        conditions: &[],
        cases: &[&[]],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/loading.ron"),
    },
    MenuSpec {
        name: "saving",
        actions: &[],
        required: &[],
        conditions: &[],
        cases: &[&[]],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/saving.ron"),
    },
    MenuSpec {
        name: "keep_display",
        actions: &["keep-display", "revert-display"],
        required: &["keep-display", "revert-display"],
        conditions: &[],
        cases: &[&[]],
        built_in: include_str!("../../../../content/mossholm/assets/ui/menus/keep_display.ron"),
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

/// A pack's look of the menu `spec`, from the text of `file`: whole, or refused whole.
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
) -> Result<ScreenLook, LoadError> {
    let mut errors = Errors::new();
    if src.len() > MAX_SCREEN_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_SCREEN_FILE_BYTES}", src.len());
        return Err(LoadError::Invalid(vec![error_at(file, message)]));
    }
    let look: ScreenLook = parse(file, src).map_err(|error| LoadError::Invalid(vec![error]))?;
    let definition = ScreenDef::default();
    LookCheck::run(
        file,
        manifest,
        textures,
        (&definition, Some(spec)),
        &look,
        &mut errors,
    );
    for case in spec.cases {
        for required in spec.required {
            if !offers(&look.root, case, required) {
                let message = format!("no button does `{required}` when {case:?} holds");
                errors.push(error_at(file, message));
            }
        }
    }
    if errors.is_empty() {
        Ok(look)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// Whether a button shown in `case` does `action`.
fn offers(element: &Element, case: &[&str], action: &str) -> bool {
    if element
        .visible_if
        .as_deref()
        .is_some_and(|condition| !case.contains(&condition))
    {
        return false;
    }
    let does = matches!(&element.kind, ElementKind::Button { on_click, .. }
        if on_click.iter().any(|click| matches!(click, Click::Do(done) if done == action)));
    does || element
        .children
        .iter()
        .any(|child| offers(child, case, action))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_manifest;

    fn check(spec: &MenuSpec, src: &str) -> Result<ScreenLook, String> {
        let manifest =
            parse_manifest(r#"(id: "mossholm", version: "0.1.0", api_version: 1, depends: [])"#)
                .expect("test manifest");
        check_menu(spec, "menu.ron", src, &manifest, &BTreeSet::new())
            .map_err(|error| error.to_string())
    }

    #[test]
    fn the_built_in_menus_hold() {
        for spec in &MENUS {
            check(spec, spec.built_in).unwrap_or_else(|error| panic!("{}: {error}", spec.name));
        }
    }

    #[test]
    fn a_menu_keeps_its_way_out_and_takes_only_what_the_engine_gives() {
        let [title, pause, ..] = &MENUS;
        for (spec, from, to, expected) in [
            (
                title,
                r#"Do("quit")"#,
                r#"Do("options")"#,
                "no button does `quit`",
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
                "no button does `quit`",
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
                "no button does `quit-to-title`",
            ),
        ] {
            assert!(spec.built_in.contains(from), "{}: no `{from}`", spec.name);
            let error = check(spec, &spec.built_in.replace(from, to)).expect_err("refused");
            assert!(error.contains(expected), "{expected}: {error}");
        }
        assert!(check(title, "(root: (kind: Text(text: \"ns.a\")))").is_err());
    }
}
