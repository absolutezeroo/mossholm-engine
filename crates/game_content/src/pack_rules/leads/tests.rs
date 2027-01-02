use super::*;
use crate::pack::parse_manifest;
use crate::realms::{RealmNames, RealmScripts, RealmSource, load_realms};
use crate::test_support::shipped_with;

/// The realms `<id>:deep`, which is kept, and `<id>:trial`, made on demand.
fn realms_of(id: &str) -> PackRealms {
    let manifest = format!(
        r#"(id: "{id}", version: "1.0.0", api_version: 1, depends: [(id: "mossholm", version: "*")])"#
    );
    let manifest = parse_manifest(&manifest).unwrap();
    let loaded = shipped_with::<&str>(&[]).unwrap();
    let names = RealmNames {
        registry: &loaded.registry,
        skies: &loaded.skies,
        dangers: &loaded.rules.dangers,
        modes: &loaded.modes,
        statuses: &loaded.rules.statuses,
        scripts: &RealmScripts::default(),
    };
    let source = RealmSource {
        dir: "content/m",
        manifest: &manifest,
        files: &[
            ("deep.ron", "(generation: empty, arrival: (0, 0, 0))"),
            (
                "trial.ron",
                "(generation: empty, arrival: (0, 0, 0), kept: false, on_end: destroy)",
            ),
        ],
        lands: &[],
        plans: &[],
        changes: &[],
    };
    load_realms(&[source], names).unwrap()
}

/// What is wrong with the block `mossholm_survival:gate` that `says` where it leads.
fn wrong(says: &str, realms: &PackRealms) -> Vec<String> {
    let text = format!("(color: (1, 1, 1), components: [leads_to({says})])");
    let loaded = shipped_with(&[("gate.ron", text.as_str())]).unwrap();
    let found = unknown_leads(&loaded, realms);
    found.iter().map(ToString::to_string).collect()
}

#[test]
fn a_block_leads_to_a_realm_that_is_there_and_may_be_made() {
    let own = realms_of("mossholm_survival");
    for says in [
        r#"realm: "main""#,
        r#"realm: "back""#,
        r#"realm: "mossholm_survival:deep""#,
        r#"realm: "mossholm_survival:trial", for: player"#,
        r#"realm: "mossholm_survival:trial", for: everyone"#,
    ] {
        assert_eq!(wrong(says, &own), [""; 0], "{says}");
    }
    for (says, why) in [
        (r#"realm: "mossholm_survival:none""#, "no pack has"),
        (r#"realm: "mossholm_survival:deep", for: player"#, "is kept"),
        (r#"realm: "mossholm_survival:trial""#, "say `for: player`"),
    ] {
        let found = wrong(says, &own);
        assert_eq!(found.len(), 1, "{says}: {found:?}");
        assert!(found[0].contains(why), "{says}: {found:?}");
        assert!(
            found[0].contains("block `mossholm_survival:gate`"),
            "{found:?}"
        );
    }
}

/// A land of another pack may be led to; one made on demand is made by its own pack alone.
#[test]
fn no_block_has_a_realm_of_another_pack_made() {
    let others = realms_of("other");
    assert_eq!(wrong(r#"realm: "other:deep""#, &others), [""; 0]);
    let found = wrong(r#"realm: "other:trial", for: player"#, &others);
    assert!(found[0].contains("its own pack alone"), "{found:?}");
}
