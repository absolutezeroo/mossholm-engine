//! Language files: what is read, what is refused, and which text is found.

use std::collections::BTreeSet;

use super::*;

/// One file of the pack `pack`.
fn read(pack: &str, name: &str, src: &str) -> Result<PackLanguage, String> {
    let files = [(name, src)];
    let source = LanguageSource {
        dir: &format!("content/{pack}"),
        pack,
        files: &files,
    };
    let (mut read, errors) = parse_languages(&[source]);
    match errors.first() {
        None => Ok(read.remove(0)),
        Some(error) => {
            assert!(read.is_empty(), "a refused file gives nothing");
            Err(error.to_string())
        }
    }
}

fn texts(entries: &str) -> String {
    format!("(texts: {{{entries}}})")
}

/// `read` for a file that holds.
fn good(pack: &str, name: &str, src: &str) -> PackLanguage {
    read(pack, name, src).unwrap()
}

#[test]
fn a_text_is_found_in_its_language_then_in_english_then_by_its_key() {
    let languages = Languages::merge(&[
        good(
            "ns",
            "en.ron",
            &texts(r#""ns.a": "one {0}", "ns.b": "two {1} {0}""#),
        ),
        good("ns", "xx.ron", &texts(r#""ns.a": "un {0}""#)),
    ]);
    assert_eq!(languages.say("xx", "ns.a", &[&1]), "un 1");
    assert_eq!(languages.say("xx", "ns.b", &[&1, &"x"]), "two x 1");
    assert_eq!(languages.say("gone", "ns.a", &[&1]), "one 1");
    assert_eq!(languages.say("xx", "ns.c", &[]), "ns.c");
    assert_eq!(languages.say("xx", "ns.c", &[&1, &"x"]), "ns.c: 1, x");
    assert!(languages.has("xx", "ns.b") && !languages.has("xx", "ns.c"));
}

#[test]
fn an_argument_is_put_in_once_and_other_braces_stay() {
    let text = r#""ns.a": "{ {0} {9} {} {x: [1]} {8} é{1}{""#;
    let languages = Languages::merge(&[good("ns", "en.ron", &texts(text))]);
    assert_eq!(
        languages.say("en", "ns.a", &[&"{1}", &"b"]),
        "{ {1} {9} {} {x: [1]} {8} éb{"
    );
}

#[test]
fn a_counted_text_follows_the_rule_of_its_file() {
    let polish = r#"(plural: Polish, plurals: {
        "ns.n": (one: "{0} plik", few: "{0} pliki", many: "{0} plików", other: "{0} pliku"),
    })"#;
    let english = r#"(plurals: {"ns.n": (one: "{0} file", other: "{0} files")})"#;
    let languages =
        Languages::merge(&[good("ns", "pl.ron", polish), good("ns", "en.ron", english)]);
    let polish = |n: u32| languages.say("pl", "ns.n", &[&n]);
    assert_eq!(
        [1, 3, 5, 12, 22].map(polish),
        ["1 plik", "3 pliki", "5 plików", "12 plików", "22 pliki"]
    );
    let english = |n: u32| languages.say("en", "ns.n", &[&n]);
    assert_eq!([0, 1, 2].map(english), ["0 files", "1 file", "2 files"]);
    assert_eq!(languages.say("pl", "ns.n", &[&"1.5"]), "1.5 pliku");
    // English has no `few`: the general form.
    assert_eq!(languages.say("en", "ns.n", &[&3]), "3 files");
}

/// A translation that asks for more than the text is given, or a server that gives less.
#[test]
fn a_text_that_names_an_argument_it_is_not_given_is_passed_over() {
    let languages = Languages::merge(&[
        good("ns", "en.ron", &texts(r#""ns.a": "one {0}""#)),
        good("ns", "xx.ron", &texts(r#""ns.a": "un {0} {1}""#)),
    ]);
    assert_eq!(languages.say("xx", "ns.a", &[&1, &2]), "un 1 2");
    assert_eq!(languages.say("xx", "ns.a", &[&1]), "one 1");
    assert_eq!(languages.say("xx", "ns.a", &[]), "ns.a");
}

/// Each rule against numbers of the Unicode CLDR's table.
#[test]
fn the_plural_rules_are_those_of_the_cldr() {
    use super::plural::Form;
    for (rule, numbers) in [
        (
            PluralRule::Same,
            [(0, Form::Other), (1, Form::Other), (2, Form::Other)],
        ),
        (
            PluralRule::One,
            [(0, Form::Other), (1, Form::One), (21, Form::Other)],
        ),
        (
            PluralRule::ZeroOne,
            [(0, Form::One), (1, Form::One), (2, Form::Other)],
        ),
        (
            PluralRule::EastSlavic,
            [(21, Form::One), (11, Form::Many), (104, Form::Few)],
        ),
        (
            PluralRule::Polish,
            [(21, Form::Many), (12, Form::Many), (104, Form::Few)],
        ),
        (
            PluralRule::Czech,
            [(1, Form::One), (4, Form::Few), (22, Form::Other)],
        ),
        (
            PluralRule::Romanian,
            [(0, Form::Few), (119, Form::Few), (20, Form::Other)],
        ),
        (
            PluralRule::Lithuanian,
            [(21, Form::One), (11, Form::Other), (29, Form::Few)],
        ),
        (
            PluralRule::Slovenian,
            [(101, Form::One), (102, Form::Two), (4, Form::Few)],
        ),
        (
            PluralRule::Arabic,
            [(0, Form::Zero), (103, Form::Few), (100, Form::Other)],
        ),
    ] {
        for (number, form) in numbers {
            assert_eq!(rule.form(number), form, "{rule:?} {number}");
        }
    }
}

/// A pack may translate another, never change its words, whatever their order.
#[test]
fn only_a_keys_own_pack_words_it() {
    let own = good("ns", "en.ron", &texts(r#""ns.a": "own""#));
    let other = good(
        "aa",
        "en.ron",
        &texts(r#""ns.a": "stolen", "ns.b": "filled", "mossholm.action.sneak": "stolen""#),
    );
    let translation = good("aa", "xx.ron", &texts(r#""ns.a": "propre""#));
    let languages = Languages::merge(&[other, translation, own]);
    assert_eq!(languages.say("en", "ns.a", &[]), "own");
    assert_eq!(languages.say("en", "ns.b", &[]), "filled");
    assert_eq!(languages.say("xx", "ns.a", &[]), "propre");
    assert_eq!(languages.say("en", "mossholm.action.sneak", &[]), "Sneak");
}

#[test]
fn a_language_is_named_by_the_engines_file_first() {
    let named = |pack: &str, name: &str| good(pack, "xx.ron", &format!(r#"(name: "{name}")"#));
    let engine = good(ENGINE_PACK_ID, "yy.ron", r#"(name: "Engine's", texts: {})"#);
    let other = good("aa", "yy.ron", r#"(name: "Other's")"#);
    let unnamed = good("aa", "zz.ron", "()");
    let languages = Languages::merge(&[
        named("aa", "First"),
        named("bb", "Second"),
        other,
        engine,
        unnamed,
    ]);
    let names: Vec<(&str, &str)> = languages.names().collect();
    assert_eq!(
        names,
        [
            ("en", "English"),
            ("xx", "First"),
            ("yy", "Engine's"),
            ("zz", "zz")
        ]
    );
}

#[test]
fn a_file_that_breaks_a_rule_is_refused_with_its_place() {
    let long = "x".repeat(MAX_TEXT_CHARS + 1);
    let key = format!("ns.{}", "k".repeat(MAX_TEXT_KEY_BYTES));
    for (src, said) in [
        (texts("\n\"ns.a\": \"x\",\n\"ns.a\": \"y\""), "en.ron:3:"),
        (texts(r#""ns.a": "x", "ns.a": "y""#), "given twice"),
        (texts(r#""ns": "x""#), "`ns` is not a key"),
        (texts(r#""ns..a": "x""#), "is not a key"),
        (texts(r#""ns.A": "x""#), "is not a key"),
        (texts(&format!(r#""{key}": "x""#)), "is not a key"),
        (texts(r#""ns.a": """#), "0 characters"),
        (texts(&format!(r#""ns.a": "{long}""#)), "1001 characters"),
        (texts(r#""ns.a": "a\u{202e}b""#), "202e"),
        (texts(r#""ns.a": "a\tb""#), "\\u{9}"),
        (
            r#"(texts: {"ns.a": "x"}, plurals: {"ns.a": (other: "y")})"#.to_owned(),
            "both `texts` and `plurals`",
        ),
        (r#"(plurals: {"ns.a": (one: "y")})"#.to_owned(), "other"),
        ("(plural: Klingon)".to_owned(), "Klingon"),
        ("(text: {})".to_owned(), "text"),
        (format!(r#"(name: "{}")"#, "x".repeat(49)), "name"),
    ] {
        let error = read("ns", "en.ron", &src).unwrap_err();
        assert!(error.contains(said), "{src}: {error}");
        assert!(error.contains("content/ns/assets/lang/en.ron"), "{error}");
    }
    assert!(read("ns", "en.ron", &texts(r#""ns.a": "a\nb""#)).is_ok());
}

#[test]
fn sizes_counts_and_file_names_are_bounded() {
    let entries = |count: usize| -> String {
        let entries: String = (0..count).map(|i| format!(r#""ns.a{i}": "x","#)).collect();
        texts(&entries)
    };
    assert!(read("ns", "en.ron", &entries(MAX_LANGUAGE_TEXTS)).is_ok());
    let error = read("ns", "en.ron", &entries(MAX_LANGUAGE_TEXTS + 1)).unwrap_err();
    assert!(error.contains("more than"), "{error}");
    let huge = " ".repeat(MAX_LANGUAGE_FILE_BYTES + 1);
    assert!(read("ns", "en.ron", &huge).unwrap_err().contains("bytes"));
    for name in [
        "EN.ron",
        "e.ron",
        "en.json",
        "sub/",
        "a_very_long_code_.ron",
    ] {
        assert!(read("ns", name, "()").is_err(), "{name}");
    }

    // Past the cap the first files are kept, the others are said to be left out.
    let files: Vec<(String, String)> = (0..=MAX_LANGUAGE_FILES)
        .map(|i| (format!("x{i}.ron"), "()".to_owned()))
        .collect();
    let (read, errors) = parse_languages(&[LanguageSource {
        dir: "d",
        pack: "ns",
        files: &files,
    }]);
    assert_eq!((read.len(), errors.len()), (MAX_LANGUAGE_FILES, 1));
}

/// A bad file takes nothing away from the others.
#[test]
fn a_refused_file_is_left_out_alone() {
    let files = [("en.ron", "(texts: 3)"), ("xx.ron", "()")];
    let (read, errors) = parse_languages(&[LanguageSource {
        dir: "d",
        pack: "ns",
        files: &files,
    }]);
    assert_eq!((read.len(), errors.len()), (1, 1));
}

#[test]
fn the_built_in_english_parses() {
    let engine = good(ENGINE_PACK_ID, "en.ron", ENGINE_ENGLISH);
    assert!(
        engine
            .texts
            .keys()
            .all(|key| namespace(key) == ENGINE_PACK_ID)
    );
    assert_eq!(built_in().say("en", "mossholm.action.sneak", &[]), "Sneak");
}

/// A sentence is counted and turned as its language wants, its picture and its role with it.
#[test]
fn a_sentence_is_whole_in_each_language() {
    let english = r#"(plurals: {"ns.cost": (one: "Costs <item:{1}> {0} <name:{1}>", other: "Costs <item:{1}> {0} <name:{1}>s")})"#;
    let french = r#"(plural: ZeroOne, texts: {"ns.item.coin": "pièce"}, plurals: {
        "ns.cost": (one: "<strong>{0}</> <name:{1}> <item:{1}>", other: "<strong>{0}</> <name:{1}>s <item:{1}>"),
    })"#;
    let languages =
        Languages::merge(&[good("ns", "fr.ron", french), good("ns", "en.ron", english)]);
    let said = |language: &'static str| {
        let languages = &languages;
        move |count: u32| languages.say(language, "ns.cost", &[&count, &"ns:coin"])
    };
    assert_eq!(
        [0, 1, 2].map(said("fr")),
        ["0 pièce ", "1 pièce ", "2 pièces "]
    );
    assert_eq!(
        [0, 1, 2].map(said("en")),
        ["Costs  0 Coins", "Costs  1 Coin", "Costs  2 Coins"]
    );
    let args = ["2".to_owned(), "ns:coin".to_owned()];
    let spans = languages.rich("fr", "ns.cost", &args);
    let coin = Span::Item {
        item: "ns:coin".to_owned(),
        name: None,
    };
    assert_eq!(spans.last(), Some(&coin));
    assert_eq!(
        languages.rich("fr", "ns.gone", &[]),
        [Span::plain("ns.gone")]
    );
}

/// A name with a tag of its own is its words, whatever it says it is.
#[test]
fn a_name_never_names_itself_for_ever() {
    let text = r#""ns.item.a": "<strong>A</> <name:ns:a>", "ns.b": "<name:ns:a>""#;
    let languages = Languages::merge(&[good("ns", "en.ron", &texts(text))]);
    assert_eq!(languages.say("en", "ns.b", &[]), "A ns:a");
}

#[test]
fn an_author_is_told_of_roles_and_pictures_that_differ() {
    let english = r#""ns.a": "<warning>x</> <item:ns:a>", "ns.b": "x""#;
    let other = r#""ns.a": "<item:ns:a> <strong>x</>", "ns.b": "x""#;
    let files = [
        good("ns", "en.ron", &texts(english)),
        good("ns", "xx.ron", &texts(other)),
    ];
    let notes = language_notes(&files, &BTreeSet::new());
    let said = "`ns.a`: roles and pictures <item:ns:a> <strong>, the English text has <item:ns:a> <warning>";
    assert_eq!(notes.len(), 1, "{notes:#?}");
    assert!(notes[0].contains(said), "{notes:#?}");
}

#[test]
fn an_author_is_told_what_is_missing_unknown_or_different() {
    let files = [
        good(
            "ns",
            "en.ron",
            &texts(
                r#""ns.setting.a": "A", "ns.setting.a.doc": "Doc", "ns.setting.old": "Old",
                   "ns.said": "{0} of {1}", "ns.reply": "free""#,
            ),
        ),
        good(
            "ns",
            "xx.ron",
            &texts(r#""ns.setting.a": "A", "ns.said": "{0}", "ns.gone": "x""#),
        ),
    ];
    let needed = BTreeSet::from(["ns.setting.a".to_owned(), "ns.action.b".to_owned()]);
    let notes = language_notes(&files, &needed);
    let said = |part: &str| notes.iter().filter(|note| note.contains(part)).count();
    assert_eq!(said("en: missing `ns.action.b`"), 1);
    assert_eq!(said("`ns.setting.old`: no setting"), 1);
    assert_eq!(said("xx.ron: unknown `ns.gone`"), 1);
    assert_eq!(
        said("`ns.said`: arguments {0}, the English text has {0} {1}"),
        1
    );
    assert_eq!(said("xx: missing `ns.setting.a.doc`"), 1);
    assert_eq!(said("xx: missing `ns.setting.old`"), 1);
    assert_eq!(said("xx: missing `ns.reply`"), 1);
    assert_eq!(notes.len(), 7, "{notes:#?}");
}
