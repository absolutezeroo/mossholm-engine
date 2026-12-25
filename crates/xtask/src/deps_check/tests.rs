//! The layering rules on small tables, on the workspace's own, and on `cargo metadata` output.

use super::*;

/// A small layering: `c` on `b` on `a`.
const LAYERS: &Allowlist = &[("a", &[]), ("b", &["a"]), ("c", &["b"])];

fn dep(from: &str, to: &str, kind: DepKind) -> WorkspaceDep {
    WorkspaceDep {
        from: from.to_owned(),
        to: to.to_owned(),
        kind,
    }
}

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

#[test]
fn reachable_follows_the_rows() {
    let from_c: Vec<&str> = reachable("c", LAYERS).into_iter().collect();
    assert_eq!(from_c, ["a", "b"]);
    assert!(reachable("a", LAYERS).is_empty());
    assert!(reachable("unknown", LAYERS).is_empty());
}

#[test]
fn allowed_dependencies_pass() {
    let deps = [
        dep("b", "a", DepKind::Normal),
        dep("c", "b", DepKind::Build),
        // Reachable through `b`.
        dep("c", "a", DepKind::Dev),
        // Itself, for its own test-only features.
        dep("b", "b", DepKind::Dev),
        // A documented exception.
        dep("a", "c", DepKind::Dev),
    ];
    let violations = layering_violations(
        &names(&["a", "b", "c"]),
        &deps,
        LAYERS,
        &[("a", "c", "a test")],
    );
    assert_eq!(violations, Vec::<String>::new());
}

#[test]
fn a_dependency_outside_the_rules_is_a_violation() {
    let deps = [
        // Reachable, but a normal dependency must be in the row itself.
        dep("c", "a", DepKind::Normal),
        // Upwards.
        dep("a", "b", DepKind::Normal),
        dep("b", "c", DepKind::Build),
        // Upwards, no exception.
        dep("a", "c", DepKind::Dev),
    ];
    let violations = layering_violations(&names(&["a", "b", "c"]), &deps, LAYERS, &[]);
    assert_eq!(violations.len(), 4, "{violations:?}");
    assert!(violations[0].starts_with("c has a dependency on a"));
    assert!(violations[1].starts_with("a has a dependency on b"));
    assert!(violations[2].starts_with("b has a build-dependency on c"));
    assert!(violations[3].starts_with("a has a dev-dependency on c"));
}

#[test]
fn a_member_without_a_row_is_a_violation() {
    let violations = layering_violations(&names(&["a", "d"]), &[], LAYERS, &[]);
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].starts_with("d has no row"));
}

#[test]
fn the_workspace_table_keeps_the_agents_md_rules() {
    for &(krate, deps) in ALLOWED_DEPS {
        for &dependency in deps {
            assert!(
                ALLOWED_DEPS.iter().any(|&(name, _)| name == dependency),
                "{krate} lists {dependency}, which has no row"
            );
        }
        // Dependencies go one way: no crate reaches itself.
        assert!(
            !reachable(krate, ALLOWED_DEPS).contains(krate),
            "a cycle through {krate}"
        );
        // The binaries are never dependencies.
        assert!(
            !deps.contains(&"game") && !deps.contains(&"xtask"),
            "{krate}"
        );
    }
    // INV-21 and ADR 0018: the client reaches neither persistence, world generation nor
    // the server, and the server does not reach the client.
    let client = reachable("game_client", ALLOWED_DEPS);
    for forbidden in ["game_persistence", "game_worldgen", "game_server"] {
        assert!(
            !client.contains(forbidden),
            "game_client reaches {forbidden}"
        );
    }
    assert!(!reachable("game_server", ALLOWED_DEPS).contains("game_client"));
}

#[test]
fn reads_workspace_dependencies_from_cargo_metadata() {
    let metadata = Json::parse(
        r#"{"packages": [
                {"name": "a", "dependencies": [
                    {"name": "serde", "kind": null},
                    {"name": "b", "kind": null, "rename": "bee"},
                    {"name": "b", "kind": "dev"},
                    {"name": "a", "kind": "dev"}
                ]},
                {"name": "b", "dependencies": [
                    {"name": "a", "kind": "build", "target": "cfg(unix)"}
                ]}
            ]}"#,
    )
    .unwrap();
    let (members, deps) = workspace_dependencies(&metadata).unwrap();
    assert_eq!(members, ["a", "b"]);
    assert_eq!(
        deps,
        [
            dep("a", "b", DepKind::Normal),
            dep("a", "b", DepKind::Dev),
            dep("a", "a", DepKind::Dev),
            dep("b", "a", DepKind::Build),
        ]
    );
    let unknown_kind = Json::parse(
        r#"{"packages": [{"name": "a", "dependencies": [{"name": "a", "kind": "weird"}]}]}"#,
    )
    .unwrap();
    assert!(workspace_dependencies(&unknown_kind).is_err());
    assert!(workspace_dependencies(&Json::parse("{}").unwrap()).is_err());
}

#[test]
fn a_test_only_feature_may_be_turned_on_by_tests_only() {
    const ONLY: &[(&str, &str, &str)] = &[("s", "lt", "is for tests")];
    let check =
        |text: &str| test_only_feature_violations(&Json::parse(text).unwrap(), ONLY).unwrap();
    // Declared, and used by a dev-dependency: fine.
    assert!(
        check(
            r#"{"packages": [
                    {"name": "s", "features": {"lt": []}, "dependencies": []},
                    {"name": "bots", "features": {}, "dependencies": [
                        {"name": "s", "kind": "dev", "features": ["lt"]}
                    ]}
                ]}"#
        )
        .is_empty()
    );
    // A normal dependency, a build dependency, a member's feature (plain or weak), the
    // crate's own default: each one is refused.
    let found = check(
        r#"{"packages": [
                {"name": "s", "features": {"default": ["lt"], "lt": []}, "dependencies": []},
                {"name": "game", "features": {"x": ["s/lt"], "y": ["s?/lt"]}, "dependencies": [
                    {"name": "s", "kind": null, "features": ["lt"]},
                    {"name": "s", "kind": "build", "features": ["lt"]}
                ]}
            ]}"#,
    );
    assert_eq!(found.len(), 5, "{found:?}");
}

/// INV-14: a version of its own is found in every table, and nothing else is.
#[test]
fn a_dependency_with_its_own_version_is_refused() {
    let manifest = "[package]\nversion = \"1.0.0\"\n[dependencies]\n# serde = \"1\"\n\
                    a.workspace = true\nb = { workspace = true, features = [\n    \"x\",\n] }\n\
                    c = \"1.2\"\n[target.'cfg(windows)'.dependencies]\nd = { version = \"2\" }\n\
                    [dev-dependencies]\nitself = { path = \".\", features = [\"t\"] }\n\
                    [features]\nfast = []\n[dependencies.e]\nversion = \"3\"\n";
    let found = own_version_violations("m/Cargo.toml", manifest);
    assert_eq!(found.len(), 3, "{found:?}");
    for (violation, named) in found.iter().zip(["`c = ", "`d = ", "`[dependencies.e]`"]) {
        assert!(violation.contains(named), "{violation}");
    }
}
