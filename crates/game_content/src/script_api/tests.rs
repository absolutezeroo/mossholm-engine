use std::collections::BTreeSet;

use super::*;

/// Names become Luau names, WIT names and type names: lowercase words and `_`, never twice.
#[test]
fn every_name_is_a_name_and_is_given_once() {
    let fine = |name: &str| {
        name.starts_with(|first: char| first.is_ascii_lowercase())
            && name.chars().all(|c| c.is_ascii_lowercase() || c == '_')
    };
    let mut modules = BTreeSet::new();
    for module in API {
        assert!(fine(module.name) && modules.insert(module.name));
        // A script's table holds them all side by side.
        let mut members = BTreeSet::new();
        let events = module
            .events
            .iter()
            .map(|event| format!("on_{}", event.name));
        let reads = module.reads.iter().map(|read| read.name.to_owned());
        let commands = module
            .commands
            .iter()
            .map(|command| command.name.to_owned());
        for member in events.chain(reads).chain(commands) {
            assert!(fine(&member) && members.insert(member.clone()), "{member}");
        }
        let lists = (module.events.iter().map(|event| event.fields))
            .chain(module.reads.iter().map(|read| read.takes))
            .chain(module.commands.iter().map(|command| command.takes));
        for fields in lists {
            let mut names = BTreeSet::new();
            for field in fields {
                assert!(
                    fine(field.name) && names.insert(field.name),
                    "{}",
                    field.name
                );
                assert!(!field.doc.is_empty(), "{}", field.name);
            }
        }
    }
}

#[test]
fn the_three_files_hold_every_entry() {
    let [(_, wit), (_, luau), (_, reference)] = files();
    for module in API {
        for event in module.events {
            let name = format!("{}-{}", module.name, event.name.replace('_', "-"));
            assert!(wit.contains(&format!("export {name}:")), "{name}");
        }
        for read in module.reads {
            assert!(
                wit.contains(&format!("{}: func(", read.name)),
                "{}",
                read.name
            );
        }
        for command in module.commands {
            let case = format!("{}-{}", module.name, command.name.replace('_', "-"));
            // One that takes nothing is a case alone.
            let written = if command.takes.is_empty() {
                format!("        {case},\n")
            } else {
                format!("{case}({case}-command)")
            };
            assert!(wit.contains(&written), "{case}");
        }
        let members = (module.events.iter())
            .map(|event| format!("on_{}", event.name))
            .chain(module.reads.iter().map(|read| read.name.to_owned()))
            .chain(
                module
                    .commands
                    .iter()
                    .map(|command| command.name.to_owned()),
            );
        for member in members {
            assert!(luau.contains(&format!("\t{member}: (")), "{member}");
            let full = format!("`{}.{member}(", module.name);
            assert!(reference.contains(&full), "{full}");
        }
    }
    assert!(wit.contains(&format!("package mossholm-script:api@{VERSION};")));
    // No brace of a Rust format string is left: Luau reads `{{` as a table in a table.
    assert!(!luau.contains("{{") && !luau.contains("}}"));
}

/// A field named as a word of WIT is written `%word`: as it is, the whole contract would not be read.
#[test]
fn no_name_is_taken_for_a_word_of_the_contract() {
    let [(_, wit), ..] = files();
    assert!(wit.contains("        %option: string,\n"));
    for word in super::wit::WORDS {
        for line in wit.lines().map(str::trim_start) {
            assert!(!line.starts_with(&format!("{word}:")), "{line}");
        }
        assert!(!wit.contains(&format!("({word}: ")), "{word}");
        assert!(!wit.contains(&format!(", {word}: ")), "{word}");
    }
}

#[test]
fn an_experimental_module_needs_the_owners_word_and_an_unknown_one_is_refused() {
    assert_eq!(refusals(["blocks", "players"], &[]), []);
    assert_eq!(
        refusals(["emotes", "nothing"], &[]),
        [
            Refusal::Experimental("emotes"),
            Refusal::Unknown("nothing".to_owned())
        ]
    );
    assert_eq!(refusals(["emotes"], &["emotes"]), []);
}
