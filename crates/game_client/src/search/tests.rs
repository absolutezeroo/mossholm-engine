use super::*;

#[test]
fn accents_upper_case_and_spaces_count_for_nothing() {
    for (written, compared) in [
        ("Mon Monde Été", "mon monde ete"),
        ("  a \t b\u{a0} c\n", "a b c"),
        ("ŒUVRE Straße Łódź İstanbul", "oeuvre strasse lodz istanbul"),
        // The accent after its letter, as some systems write it.
        ("E\u{301}te\u{301}", "ete"),
        ("世界 Мир", "世界 мир"),
        ("!?", "!?"),
        ("a \u{301} b", "a b"),
        ("   ", ""),
    ] {
        assert_eq!(folded(written), compared, "{written:?}");
    }
}

#[test]
fn every_word_is_found_in_any_order_and_is_only_a_word() {
    let world = folded("Île de l'Été\nCréatif\nForêt Noire");
    for typed in [
        "",
        "  ",
        "ete",
        "ÉTÉ ile",
        "foret   creat",
        "l'e",
        "noire ÎLE",
    ] {
        assert!(Words::of(typed).are_in(&world), "{typed:?}");
    }
    for typed in ["hiver", "ete hiver", "ile*", ".*", "ete\\", "etecreatif"] {
        assert!(!Words::of(typed).are_in(&world), "{typed:?}");
    }
    assert!(Words::of(" \t ").is_empty());
    let long = "a".repeat(10_000);
    assert_eq!(Words::of(&long).0, ["a".repeat(MAX_SEARCH_CHARS)]);
}

#[test]
fn numbers_are_ordered_by_their_value() {
    let mut names = ["a10b", "a10", "b", "a2", "a", "10 b", "010", "2", ""];
    names.sort_by(|a, b| natural(a, b));
    let expected = ["", "2", "010", "10 b", "a", "a2", "a10", "a10b", "b"];
    assert_eq!(names, expected);
    assert_eq!(natural("a007", "a7"), Ordering::Equal);
    // Longer than any integer.
    let (nine, ten) = ("9".repeat(60), format!("1{}", "0".repeat(60)));
    assert_eq!(natural(&nine, &ten), Ordering::Less);
}

/// An order a sort may use: over every short text of a few letters, it never contradicts itself.
#[test]
fn the_order_never_contradicts_itself() {
    let mut texts = vec![String::new()];
    for from in 0.. {
        let Some(text) = texts.get(from).filter(|text| text.len() < 3).cloned() else {
            break;
        };
        texts.extend(["0", "1", "2", " ", "a"].map(|letter| format!("{text}{letter}")));
    }
    assert_eq!(texts.len(), 1 + 5 + 25 + 125);
    for a in &texts {
        for b in &texts {
            let order = natural(a, b);
            assert_eq!(order, natural(b, a).reverse(), "{a:?} {b:?}");
            if order.is_gt() {
                continue;
            }
            for c in &texts {
                if natural(b, c).is_le() {
                    assert!(natural(a, c).is_le(), "{a:?} {b:?} {c:?}");
                }
            }
        }
    }
}
