use super::*;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn one_match_completes_the_name_and_a_space() {
    let known = names(&["help", "whoami", "noclip"]);
    assert_eq!(
        complete("wh", &known),
        Completion::Line("whoami ".to_owned())
    );
    assert_eq!(
        complete("/no", &known),
        Completion::Line("/noclip ".to_owned())
    );
    // Already whole: a space after it.
    assert_eq!(
        complete("help", &known),
        Completion::Line("help ".to_owned())
    );
}

#[test]
fn several_matches_complete_their_common_prefix_and_list_them() {
    let known = names(&["role", "remember", "revoke", "help"]);
    // "role", "remember" and "revoke" share only "r": the line is unchanged, all three shown.
    assert_eq!(
        complete("/r", &known),
        Completion::Choices {
            line: "/r".to_owned(),
            names: names(&["remember", "revoke", "role"]),
        }
    );
    // "remember" and "revoke" share "re".
    assert_eq!(
        complete("rem", &names(&["remember", "remove"])),
        Completion::Choices {
            line: "rem".to_owned(),
            names: names(&["remember", "remove"]),
        }
    );
    assert_eq!(
        complete("r", &names(&["remember", "revoke"])),
        Completion::Choices {
            line: "re".to_owned(),
            names: names(&["remember", "revoke"]),
        }
    );
    // An empty line lists everything, sorted.
    assert_eq!(
        complete("", &names(&["b", "a"])),
        Completion::Choices {
            line: String::new(),
            names: names(&["a", "b"]),
        }
    );
}

#[test]
fn nothing_past_the_first_word_or_without_a_match() {
    let known = names(&["grant", "role"]);
    assert_eq!(complete("grant 2 ", &known), Completion::None);
    assert_eq!(complete("/role 2", &known), Completion::None);
    assert_eq!(complete("tp", &known), Completion::None);
    assert_eq!(complete("tp", &[]), Completion::None);
}

#[test]
fn the_common_prefix_stays_on_a_character_boundary() {
    assert_eq!(common_prefix("éa", "éb"), "é");
    assert_eq!(common_prefix("é", "è"), "");
    assert_eq!(common_prefix("abc", "ab"), "ab");
}
