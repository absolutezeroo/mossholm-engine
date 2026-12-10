//! The layering pattern on a toy configuration, as `ServerConfig` and `ClientSettings` will
//! use it.

use serde::Deserialize;

use super::*;

/// Code ceiling the toy's `view` may lower but never raise.
const MAX_VIEW: u32 = 32;

#[derive(Default, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToyLayer {
    port: Option<u16>,
    name: Option<String>,
    view: Option<u32>,
}

#[derive(Debug)]
struct Toy {
    port: Sourced<u16>,
    name: Sourced<String>,
    view: Sourced<u32>,
}

impl Toy {
    const DEFAULT_PORT: u16 = 5000;
    const DEFAULT_NAME: &'static str = "toy";
    const DEFAULT_VIEW: u32 = 8;

    /// `file` is `(path, contents)`; `cli` stands for the parsed command line.
    fn load(
        file: Option<(&str, &str)>,
        env: EnvLookup<'_>,
        cli: ToyLayer,
    ) -> Result<Self, ConfigErrors> {
        let mut errors = ConfigErrors::default();
        let (from_file, file_origin) = match file {
            None => (ToyLayer::default(), ConfigOrigin::Default),
            Some((path, text)) => {
                let layer = parse_layer(text, path).unwrap_or_else(|e| {
                    errors.push(e);
                    ToyLayer::default()
                });
                (layer, ConfigOrigin::file(path))
            }
        };

        let port = Sourced::resolve(
            Self::DEFAULT_PORT,
            [
                file_origin.attach(from_file.port),
                env_override(env, "port", "VOXEL_TOY_PORT", &mut errors),
                ConfigOrigin::Cli { flag: "--port" }.attach(cli.port),
            ],
        );
        let name = Sourced::resolve(
            Self::DEFAULT_NAME.to_owned(),
            [
                file_origin.attach(from_file.name),
                env_override(env, "name", "VOXEL_TOY_NAME", &mut errors),
                ConfigOrigin::Cli { flag: "--name" }.attach(cli.name),
            ],
        );
        let view = Sourced::resolve(
            Self::DEFAULT_VIEW,
            [
                file_origin.attach(from_file.view),
                env_override(env, "view", "VOXEL_TOY_VIEW", &mut errors),
                ConfigOrigin::Cli { flag: "--view" }.attach(cli.view),
            ],
        );

        check_range("port", &port, 1024..=u16::MAX, &mut errors);
        check_range("view", &view, 1..=u32::MAX, &mut errors);
        check_ceiling("view", &view, MAX_VIEW, &mut errors);
        errors.into_result(Self { port, name, view })
    }

    fn template() -> Result<String, ConfigErrors> {
        Template::new("Toy settings.\nEvery value is the code default.")
            .field(
                "port",
                "UDP port.\n\nRange: 1024 to 65535.",
                &Self::DEFAULT_PORT,
            )
            .field("name", "Shown in the server list.", &Self::DEFAULT_NAME)
            .field("view", "Radius in chunks, at most 32.", &Self::DEFAULT_VIEW)
            .finish()
    }
}

fn env_of(vars: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
    move |name| {
        vars.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

fn no_env(_: &str) -> Option<String> {
    None
}

#[test]
fn defaults_without_any_source() {
    let toy = Toy::load(None, &no_env, ToyLayer::default()).unwrap();
    assert_eq!(toy.port, Sourced::new(5000, ConfigOrigin::Default));
    assert_eq!(toy.name.value, "toy");
    assert_eq!(toy.view.to_string(), "8 (default)");
}

#[test]
fn precedence_is_default_file_env_cli() {
    let file = Some(("toy.ron", "(port: 6000, name: \"file\", view: 4)"));
    let env = env_of(&[("VOXEL_TOY_PORT", "7000"), ("VOXEL_TOY_NAME", "env")]);
    let cli = ToyLayer {
        port: Some(8000),
        ..ToyLayer::default()
    };
    let toy = Toy::load(file, &env, cli).unwrap();

    // CLI beats env beats file.
    assert_eq!(
        toy.port,
        Sourced::new(8000, ConfigOrigin::Cli { flag: "--port" })
    );
    // Env beats file.
    assert_eq!(
        toy.name,
        Sourced::new(
            "env".to_owned(),
            ConfigOrigin::Env {
                name: "VOXEL_TOY_NAME"
            }
        )
    );
    // File beats default.
    assert_eq!(toy.view, Sourced::new(4, ConfigOrigin::file("toy.ron")));
}

#[test]
fn fields_missing_from_the_file_keep_their_default() {
    let toy = Toy::load(Some(("toy.ron", "(view: 2)")), &no_env, ToyLayer::default()).unwrap();
    assert_eq!(toy.port.origin, ConfigOrigin::Default);
    assert_eq!(toy.view.value, 2);
}

#[test]
fn explicit_some_is_still_accepted() {
    let layer: ToyLayer = parse_layer("(view: Some(3), name: None)", "toy.ron").unwrap();
    assert_eq!(layer.view, Some(3));
    assert_eq!(layer.name, None);
}

#[test]
fn unknown_key_is_refused_with_its_position() {
    let err =
        parse_layer::<ToyLayer>("(\n    port: 6000,\n    prot: 1,\n)", "server.ron").unwrap_err();
    assert!(err.message.contains("prot"), "{err}");
    let ConfigOrigin::File {
        path,
        position: Some(position),
    } = &err.origin
    else {
        panic!("expected a file position: {err}");
    };
    assert_eq!(path, "server.ron");
    assert_eq!(position.line, 3, "{err}");
    assert!(err.to_string().starts_with("server.ron:3:"), "{err}");
}

#[test]
fn env_parse_error_names_the_variable() {
    let env = env_of(&[("VOXEL_TOY_PORT", "abc")]);
    let errors = Toy::load(None, &env, ToyLayer::default()).unwrap_err();
    let [err] = errors.as_slice() else {
        panic!("expected one error: {errors}");
    };
    assert_eq!(err.field, "port");
    assert_eq!(
        err.origin,
        ConfigOrigin::Env {
            name: "VOXEL_TOY_PORT"
        }
    );
    assert!(
        err.to_string().contains("env VOXEL_TOY_PORT: port:"),
        "{err}"
    );
    assert!(
        !err.to_string().contains("abc"),
        "the value is not echoed: {err}"
    );
}

#[test]
fn every_error_is_reported_at_once() {
    let file = Some(("toy.ron", "(port: 80)"));
    let env = env_of(&[("VOXEL_TOY_VIEW", "far")]);
    let cli = ToyLayer {
        view: Some(0),
        ..ToyLayer::default()
    };
    let errors = Toy::load(file, &env, cli).unwrap_err();
    let fields: Vec<_> = errors
        .as_slice()
        .iter()
        .map(|e| (e.field.as_str(), e.origin.to_string()))
        .collect();
    assert_eq!(
        fields,
        [
            ("view", "env VOXEL_TOY_VIEW".to_owned()),
            ("port", "toy.ron".to_owned()),
            ("view", "cli --view".to_owned()),
        ]
    );
    let text = errors.to_string();
    assert!(text.starts_with("3 configuration error(s):"), "{text}");
    assert_eq!(text.lines().count(), 4, "{text}");
}

#[test]
fn a_syntax_error_does_not_hide_env_errors() {
    let env = env_of(&[("VOXEL_TOY_PORT", "-1")]);
    let errors = Toy::load(Some(("toy.ron", "(port: ")), &env, ToyLayer::default()).unwrap_err();
    assert_eq!(errors.as_slice().len(), 2, "{errors}");
}

#[test]
fn range_check() {
    let mut errors = ConfigErrors::default();
    check_range(
        "a",
        &Sourced::new(5, ConfigOrigin::Default),
        1..=5,
        &mut errors,
    );
    check_range(
        "b",
        &Sourced::new(1, ConfigOrigin::Default),
        1..=5,
        &mut errors,
    );
    assert!(errors.is_empty());
    check_range(
        "c",
        &Sourced::new(6, ConfigOrigin::Default),
        1..=5,
        &mut errors,
    );
    check_range(
        "d",
        &Sourced::new(f32::NAN, ConfigOrigin::Default),
        0.0..=1.0,
        &mut errors,
    );
    let fields: Vec<_> = errors.as_slice().iter().map(|e| e.field.as_str()).collect();
    assert_eq!(fields, ["c", "d"]);
    assert_eq!(
        errors.as_slice()[0].to_string(),
        "default: c: 6 is out of range: expected 1 to 5"
    );
}

#[test]
fn a_setting_may_lower_a_ceiling_never_raise_it() {
    let at = |view| Sourced::new(view, ConfigOrigin::Cli { flag: "--view" });
    let mut errors = ConfigErrors::default();
    check_ceiling("view", &at(4), MAX_VIEW, &mut errors);
    check_ceiling("view", &at(MAX_VIEW), MAX_VIEW, &mut errors);
    assert!(errors.is_empty());
    check_ceiling("view", &at(MAX_VIEW + 1), MAX_VIEW, &mut errors);
    let [err] = errors.as_slice() else {
        panic!("expected one error: {errors}");
    };
    assert!(err.message.contains("never raise it"), "{err}");

    let mut errors = ConfigErrors::default();
    check_ceiling(
        "x",
        &Sourced::new(f64::NAN, ConfigOrigin::Default),
        1.0,
        &mut errors,
    );
    assert!(!errors.is_empty(), "NaN must not pass a ceiling");
}

#[test]
fn template_parses_back_to_the_defaults() {
    let text = Toy::template().unwrap();
    let layer: ToyLayer = parse_layer(&text, "toy.ron.example").unwrap();
    // Every field is present (a missing one would also resolve to its default, unnoticed).
    assert_eq!(
        layer,
        ToyLayer {
            port: Some(Toy::DEFAULT_PORT),
            name: Some(Toy::DEFAULT_NAME.to_owned()),
            view: Some(Toy::DEFAULT_VIEW),
        }
    );
    assert!(
        text.contains("    // UDP port.\n    //\n    // Range: 1024 to 65535.\n    port: 5000,\n"),
        "{text}"
    );
}

#[test]
fn template_round_trips_strings_that_need_escaping() {
    let name = "quote \" backslash \\ é";
    let text = Template::new("t")
        .field("name", "", &name)
        .finish()
        .unwrap();
    let layer: ToyLayer = parse_layer(&text, "t.ron").unwrap();
    assert_eq!(layer.name.as_deref(), Some(name));
}

#[derive(Default, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct NestedLayer {
    port: Option<u16>,
    #[serde(default)]
    view: ViewSection,
}

#[derive(Default, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ViewSection {
    distance: Option<u32>,
    fog: Option<bool>,
}

/// A rewritten file keeps only the values set: commented defaults read back as unset, in a
/// section too, and a section with every field commented reads back as `()`.
#[test]
fn optional_fields_and_sections_parse_back_to_what_was_set() {
    let text = Template::new("t")
        .optional_field("port", "UDP port.", Some(&6000_u16), &5000)
        .section("view", "View settings.")
        .optional_field("distance", "Chunks.", None, &8_u32)
        .optional_field("fog", "", Some(&false), &true)
        .end_section()
        .finish()
        .unwrap();
    assert!(
        text.contains(
            "    view: (\n        // Chunks.\n        // distance: 8,\n        fog: false,\n    ),\n"
        ),
        "{text}"
    );
    let layer: NestedLayer = parse_layer(&text, "t.ron").unwrap();
    assert_eq!(
        layer,
        NestedLayer {
            port: Some(6000),
            view: ViewSection {
                distance: None,
                fog: Some(false),
            },
        }
    );

    let empty = Template::new("t")
        .section("view", "")
        .optional_field("distance", "", None, &8_u32)
        .end_section()
        .finish()
        .unwrap();
    let layer: NestedLayer = parse_layer(&empty, "t.ron").unwrap();
    assert_eq!(layer, NestedLayer::default());
}

#[test]
fn unbalanced_sections_are_errors() {
    assert!(Template::new("t").section("a", "").finish().is_err());
    assert!(Template::new("t").end_section().finish().is_err());
}
