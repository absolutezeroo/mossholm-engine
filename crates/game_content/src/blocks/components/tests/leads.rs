//! `leads_to`: where the states of a block lead, and every way it is refused.

use super::*;
use crate::blocks::{Leads, LeadsFor, LeadsTo};

/// A permutation puts a block in use, or has it lead elsewhere; a type of which no state leads anywhere is no entry.
#[test]
fn a_block_leads_where_its_state_says() {
    let gate = (
        "gate.ron",
        r#"(color: (1, 1, 1), solid: false, opaque: false, properties: { "lit": bool },
            permutations: [(when: { "lit": true }, components: [leads_to(realm: "other:deep", for: player, after_ms: 1500)])])"#,
    );
    let out = (
        "out.ron",
        r#"(color: (1, 1, 1), components: [leads_to(realm: "main")])"#,
    );
    let plain = ("plain.ron", "(color: (1, 1, 1))");
    let loaded = crate::test_support::shipped_with(&[gate, out, plain]).unwrap();
    let leads = &loaded.rules.leads;
    assert_eq!(leads.len(), 2);
    let deep = Leads {
        to: LeadsTo::Realm("other:deep".to_owned()),
        whose: Some(LeadsFor::Player),
        after_ms: 1500,
    };
    let mut of_gate = leads["mossholm_survival:gate"].clone();
    of_gate.sort_by_key(Option::is_some);
    assert_eq!(of_gate, [None, Some(deep)]);
    let main = Leads {
        to: LeadsTo::Main,
        whose: None,
        after_ms: 0,
    };
    assert_eq!(leads["mossholm_survival:out"], [Some(main)]);
}

#[test]
fn a_block_that_cannot_lead_is_refused_at_its_line() {
    for (says, why) in [
        (r#"realm: "deep""#, "`deep` is no realm"),
        (r#"realm: "Other:deep""#, "is no realm"),
        (r#"realm: "main", for: player"#, "`main` is none"),
        (r#"realm: "back", for: everyone"#, "`back` is none"),
        (r#"realm: "m:deep", after_ms: 60001"#, "expected 0 to 60000"),
    ] {
        let text = format!("(color: (1, 1, 1),\n components: [leads_to({says})])");
        let found = errors(&[block("gate", &text)]);
        assert_eq!(found.len(), 1, "{says}: {found:?}");
        let said = &found[0];
        assert!(said.contains(why), "{says}: {said}");
        assert!(said.contains("gate.ron:2:"), "{says}: {said}");
    }
}
