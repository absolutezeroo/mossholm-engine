//! The language chosen, the files read again, and the engine's English against what the engine
//! names.

use std::collections::BTreeSet;
use std::path::Path;

use game_content::lang::{ENGINE_ENGLISH, is_text_key};

use super::*;
use crate::input::action::{ACTIONS, ActionMeta};
use crate::input::label::pad_key;
use crate::input::trigger::Trigger;
use crate::settings::setting_fields;

fn code(code: &str) -> LanguageCode {
    LanguageCode::try_from(code.to_owned()).unwrap()
}

/// Two languages, `xx` naming one text of its own.
fn two(words: &str) -> Texts {
    let src = format!(r#"(texts: {{"mossholm.options.done": "{words}"}})"#);
    texts_of("en", &[("mossholm", "xx.ron", &src)])
}

fn app(language: &str) -> App {
    let mut app = App::new();
    app.add_message::<DebugAction>()
        .insert_resource(InterfaceSettings {
            language: code(language),
            ..InterfaceSettings::default()
        })
        .insert_resource(two("Rin"));
    plugin(&mut app);
    app
}

fn done(app: &App) -> String {
    Texts::of(app.world()).get("mossholm.options.done")
}

#[test]
fn the_first_screen_is_already_in_the_players_language() {
    assert_eq!(done(&app("xx")), "Rin");
    // A language that was removed: English, and the setting stays as it is.
    let gone = app("gone");
    assert_eq!(done(&gone), "Done");
    assert_eq!(
        gone.world().resource::<InterfaceSettings>().language,
        code("gone")
    );
}

#[test]
fn the_language_follows_the_setting() {
    let mut app = app("en");
    app.update();
    assert_eq!(done(&app), "Done");
    app.world_mut().resource_mut::<InterfaceSettings>().language = code("xx");
    app.update();
    assert_eq!(done(&app), "Rin");
}

#[test]
fn a_language_code_is_checked() {
    for refused in ["", "e", "EN", "../en", "en.ron", "a_name_much_too_long"] {
        assert!(
            LanguageCode::try_from(refused.to_owned()).is_err(),
            "{refused}"
        );
    }
    assert_eq!(String::from(code("pt_br")), "pt_br");
}

/// While a translator writes, a file is broken now and then: the screen keeps its words.
#[test]
fn a_read_that_fails_keeps_the_last_words() {
    let mut texts = two("Rin");
    texts.language = code("xx");
    let read = |words| two(words).languages.as_ref().clone();
    keep(
        &mut texts,
        (read("Lost"), vec!["en.ron:3: broken".to_owned()]),
    );
    assert_eq!(texts.get("mossholm.options.done"), "Rin");
    keep(&mut texts, (read("Rinta"), Vec::new()));
    assert_eq!(texts.get("mossholm.options.done"), "Rinta");
}

#[test]
fn what_is_said_is_worded_when_shown() {
    let said = Said::with("mossholm.options.granted", &[&64]);
    assert_eq!(said.word(&Texts::default()), "The server grants 64 chunks");
    assert_eq!(
        Said::from("as it is".to_owned()).word(&two("x")),
        "as it is"
    );
}

/// The text keys written whole in the sources under `folder`, tests left out.
fn written_keys(folder: &Path, keys: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let stem = path.file_stem().unwrap().to_str().unwrap();
        if stem == "tests" || stem.ends_with("_tests") || stem == "test_app" {
            continue;
        }
        if path.is_dir() {
            written_keys(&path, keys);
            continue;
        }
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        let code = source
            .split("#[cfg(test)]\nmod tests {")
            .next()
            .unwrap_or_default();
        let words = code.split('"');
        // `mossholm.forward` alone is an action's name.
        let named = words.filter(|word| {
            word.starts_with("mossholm.") && word.matches('.').count() > 1 && is_text_key(word)
        });
        keys.extend(named.map(str::to_owned));
    }
}

/// ADR 0073: a key without words would be shown as it is, and words without a key are dead work
/// for every translator.
#[test]
fn every_key_the_engine_names_has_its_words_and_no_words_are_left_unused() {
    let mut named = BTreeSet::new();
    let mut optional = BTreeSet::new();
    // The game's binary has its part of the menus, the server its replies.
    for sources in [
        "src",
        "../game/src",
        "../game_protocol/src",
        "../game_server/src",
    ] {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(sources);
        written_keys(&folder, &mut named);
    }
    // A capability's name is written the same way.
    let mut capabilities = BTreeSet::new();
    let roles = Path::new(env!("CARGO_MANIFEST_DIR")).join("../game_server/src/roles");
    written_keys(&roles, &mut capabilities);
    assert!(!capabilities.is_empty(), "the capabilities are elsewhere");
    named.retain(|name| !capabilities.contains(name));
    // The menus' looks name theirs (ADR 0079).
    for spec in &game_content::screens::MENUS {
        named.extend(
            spec.built_in
                .split('"')
                .filter(|word| word.starts_with("mossholm.") && is_text_key(word))
                .map(str::to_owned),
        );
    }
    // What each display of the engine is called where they are arranged.
    named.extend(game_content::screens::ARRANGED.map(|name| format!("mossholm.hud.{name}")));
    // The engine pack's sounds say what they are.
    let sounds = crate::content::default_content_dir().join("mossholm/assets/sounds");
    for entry in std::fs::read_dir(sounds).unwrap() {
        let file = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let words = file.split('"');
        let said = words.filter(|word| word.starts_with("mossholm.") && is_text_key(word));
        named.extend(said.map(str::to_owned));
    }
    named.extend(ACTIONS.iter().map(ActionMeta::text_key));
    named.extend(Trigger::of_pads().map(pad_key));
    named.insert("mossholm.section.general".to_owned());
    let worded: BTreeSet<String> = ENGINE_ENGLISH
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix('"')?.split_once("\": "))
        .map(|(key, _)| key.to_owned())
        .collect();
    for meta in setting_fields() {
        let key = meta.key.text_key();
        if !meta.key.section.is_empty() {
            named.insert(format!("mossholm.section.{}", meta.key.section));
        }
        if let FieldKind::Choice { options } = meta.kind {
            for name in options {
                let [own, shared] = meta.key.choice_keys(name);
                let is_shared = worded.contains(&shared);
                named.insert(if is_shared { shared } else { own });
            }
        }
        optional.insert(format!("{key}.unit"));
        named.insert(format!("{key}.doc"));
        named.insert(key);
    }
    let without_words: Vec<&String> = named.difference(&worded).collect();
    assert!(without_words.is_empty(), "no words for {without_words:#?}");
    let unused: Vec<&String> = worded
        .iter()
        .filter(|key| !named.contains(*key) && !optional.contains(*key))
        .collect();
    assert!(unused.is_empty(), "nothing says {unused:#?}");
}

/// What `client.ron` says of a setting and what the options say of it are one explanation, written
/// twice: in the file it stays in English, whatever the language.
#[test]
fn a_setting_is_explained_alike_in_its_file_and_in_the_options() {
    let texts = Texts::default();
    for meta in setting_fields() {
        let lines: Vec<&str> = meta.doc.iter().map(|line| line.trim()).collect();
        assert_eq!(
            texts.get(&format!("{}.doc", meta.key.text_key())),
            lines.join(" "),
            "{}",
            meta.key
        );
    }
}
