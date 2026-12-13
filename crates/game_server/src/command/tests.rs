//! The command core: tokens and their spans, specs refused at registration, each parse
//! failure with its span, and, for any input, no panic and spans on character boundaries.

use proptest::prelude::*;

use super::*;

const MAX: usize = 256;

fn specs() -> CommandSpecs {
    let mut specs = CommandSpecs::default();
    for spec in [
        CommandSpec {
            name: "tp".to_owned(),
            description: "Teleport".to_owned(),
            capability: "mossholm.teleport".to_owned(),
            args: vec![
                ArgSpec::required(
                    "x",
                    ArgKind::Integer {
                        min: -100,
                        max: 100,
                    },
                ),
                ArgSpec::required(
                    "y",
                    ArgKind::Integer {
                        min: -100,
                        max: 100,
                    },
                ),
                ArgSpec::optional("mode", ArgKind::Choice(vec!["walk".into(), "fly".into()])),
            ],
        },
        CommandSpec {
            name: "say".to_owned(),
            description: "Say".to_owned(),
            capability: "mossholm.chat".to_owned(),
            args: vec![ArgSpec::required("message", ArgKind::Rest)],
        },
        CommandSpec {
            name: "admin:kick".to_owned(),
            description: "Kick".to_owned(),
            capability: "mossholm.kick".to_owned(),
            args: vec![ArgSpec::required("player", ArgKind::Word)],
        },
    ] {
        specs.register(spec).unwrap();
    }
    specs
}

fn anyone(_: &CommandSpec) -> bool {
    true
}

fn kind(line: &str) -> (CommandErrorKind, Span) {
    let error = parse(line, MAX, &specs(), anyone).unwrap_err();
    (error.kind, error.span)
}

#[test]
fn tokens_keep_their_spans_and_quotes_unescape() {
    let line = "  tp  \"a b\" \"q\\\"x\\\\\" é";
    let tokens = tokenize(line, MAX).unwrap();
    let texts: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, ["tp", "a b", "q\"x\\", "é"]);
    for token in &tokens {
        assert!(line.get(token.span.start..token.span.end).is_some());
    }
    assert_eq!(tokens[1].span, Span::new(6, 11));
    assert_eq!(&line[tokens[3].span.start..tokens[3].span.end], "é");
}

#[test]
fn a_line_too_long_or_with_too_many_tokens_is_refused_before_parsing() {
    let long = "x".repeat(MAX + 1);
    assert_eq!(
        tokenize(&long, MAX).unwrap_err().kind,
        CommandErrorKind::TooLong { max: MAX }
    );
    let many = "a ".repeat(MAX_TOKENS + 1);
    assert_eq!(
        tokenize(&many, 4 * MAX).unwrap_err().kind,
        CommandErrorKind::TooManyTokens
    );
    assert_eq!(
        tokenize("say \"open", MAX).unwrap_err(),
        CommandError {
            kind: CommandErrorKind::UnterminatedQuote,
            span: Span::new(4, 9)
        }
    );
}

#[test]
fn a_command_parses_its_arguments_by_kind() {
    let parsed = parse("tp -5 42 fly", MAX, &specs(), anyone).unwrap();
    assert_eq!(parsed.name, "tp");
    assert_eq!(
        parsed.args,
        [
            ArgValue::Integer(-5),
            ArgValue::Integer(42),
            ArgValue::Choice(1)
        ]
    );
    let parsed = parse("tp 1 2", MAX, &specs(), anyone).unwrap();
    assert_eq!(parsed.args[2], ArgValue::Absent);
    let parsed = parse("say  hello   \"world\"  ", MAX, &specs(), anyone).unwrap();
    assert_eq!(
        parsed.args,
        [ArgValue::Rest("hello   \"world\"".to_owned())]
    );
    let parsed = parse("admin:kick \"Some One\"", MAX, &specs(), anyone).unwrap();
    assert_eq!(parsed.args, [ArgValue::Word("Some One".to_owned())]);
}

#[test]
fn each_failure_names_its_span() {
    assert_eq!(kind(""), (CommandErrorKind::Empty, Span::new(0, 0)));
    assert_eq!(
        kind("fly"),
        (CommandErrorKind::UnknownCommand, Span::new(0, 3))
    );
    assert_eq!(
        kind("tp 1"),
        (
            CommandErrorKind::MissingArgument {
                name: "y".to_owned()
            },
            Span::new(4, 4)
        )
    );
    assert_eq!(
        kind("tp 1 two"),
        (CommandErrorKind::NotAnInteger, Span::new(5, 8))
    );
    assert_eq!(
        kind("tp 1 200"),
        (
            CommandErrorKind::OutOfRange {
                min: -100,
                max: 100
            },
            Span::new(5, 8)
        )
    );
    assert_eq!(
        kind("tp 1 2 run"),
        (CommandErrorKind::NotAChoice, Span::new(7, 10))
    );
    assert_eq!(
        kind("tp 1 2 walk extra"),
        (CommandErrorKind::UnexpectedArgument, Span::new(12, 17))
    );
    assert_eq!(
        kind("say"),
        (
            CommandErrorKind::MissingArgument {
                name: "message".to_owned()
            },
            Span::new(3, 3)
        )
    );
}

/// A command the issuer may not run fails exactly as one that does not exist: same kind,
/// same span, nothing tells them apart.
#[test]
fn a_forbidden_command_reads_as_unknown() {
    let only_chat = |spec: &CommandSpec| spec.capability == "mossholm.chat";
    // Whatever follows the name, valid or not, missing or extra: nothing after it is looked
    // at (review of D5-1: parsing the arguments first would have told them apart).
    for args in [" someone", "", " a b", " \"open"] {
        let forbidden = parse(&format!("admin:kick{args}"), MAX, &specs(), only_chat).unwrap_err();
        let unknown = parse(&format!("admin:kock{args}"), MAX, &specs(), only_chat).unwrap_err();
        assert_eq!(forbidden, unknown, "{args:?}");
        assert_eq!(forbidden.kind, CommandErrorKind::UnknownCommand);
    }
    assert!(parse("say hi", MAX, &specs(), only_chat).is_ok());
}

/// A `Rest` argument takes the line as typed: an odd quote or more words than a line may
/// have tokens are part of the text, never an error (review of D5-1).
#[test]
fn a_rest_argument_takes_the_line_as_typed() {
    let parsed = parse("say il mesure 1m80\"", MAX, &specs(), anyone).unwrap();
    assert_eq!(parsed.args, [ArgValue::Rest("il mesure 1m80\"".to_owned())]);
    let many = "mot ".repeat(MAX_TOKENS + 10);
    let parsed = parse(&format!("say {many}"), 4 * MAX, &specs(), anyone).unwrap();
    assert_eq!(parsed.args, [ArgValue::Rest(many.trim_end().to_owned())]);
}

/// A spec names a valid capability and distinct argument names of at most 32 bytes.
#[test]
fn a_spec_names_a_capability_and_valid_argument_names() {
    let spec = |capability: &str, args: Vec<ArgSpec>| CommandSpec {
        name: "x".to_owned(),
        description: String::new(),
        capability: capability.to_owned(),
        args,
    };
    let mut specs = CommandSpecs::default();
    assert!(matches!(
        specs.register(spec("build", vec![])),
        Err(SpecError::InvalidCapability(..))
    ));
    let word = |name: &str| ArgSpec::required(name, ArgKind::Word);
    for args in [
        vec![word("")],
        vec![word(&"n".repeat(MAX_ARG_NAME_LEN + 1))],
        vec![word("a"), word("a")],
    ] {
        assert!(matches!(
            specs.register(spec("mossholm.test", args)),
            Err(SpecError::InvalidArgName(_))
        ));
    }
    assert!(
        specs
            .register(spec("mossholm.test", vec![word("a")]))
            .is_ok()
    );
}

#[test]
fn malformed_specs_are_refused_at_registration() {
    let spec = |name: &str, args: Vec<ArgSpec>| CommandSpec {
        name: name.to_owned(),
        description: String::new(),
        capability: "mossholm.test".to_owned(),
        args,
    };
    let mut specs = specs();
    for name in [
        "",
        "Tp",
        "t p",
        "a:b:c",
        ":x",
        "x:",
        &"x".repeat(MAX_NAME_LEN + 1),
    ] {
        assert_eq!(
            specs.register(spec(name, vec![])),
            Err(SpecError::InvalidName(name.to_owned())),
            "{name:?}"
        );
    }
    assert_eq!(
        specs.register(spec("tp", vec![])),
        Err(SpecError::Duplicate("tp".to_owned()))
    );
    let word = || ArgSpec::required("w", ArgKind::Word);
    assert!(matches!(
        specs.register(spec("many", vec![word(); MAX_ARGS + 1])),
        Err(SpecError::TooManyArgs(_))
    ));
    assert!(matches!(
        specs.register(spec(
            "order",
            vec![ArgSpec::optional("a", ArgKind::Word), word()]
        )),
        Err(SpecError::RequiredAfterOptional(_))
    ));
    assert!(matches!(
        specs.register(spec(
            "rest",
            vec![ArgSpec::required("r", ArgKind::Rest), word()]
        )),
        Err(SpecError::RestNotLast(_))
    ));
    assert!(matches!(
        specs.register(spec(
            "range",
            vec![ArgSpec::required("n", ArgKind::Integer { min: 2, max: 1 })]
        )),
        Err(SpecError::EmptyKind(_))
    ));
    assert!(matches!(
        specs.register(spec(
            "choice",
            vec![ArgSpec::required("c", ArgKind::Choice(vec![]))]
        )),
        Err(SpecError::EmptyKind(_))
    ));
}

proptest! {
    /// Any line parses or fails with a span on character boundaries inside the line, never a
    /// panic; every token's span holds its text (quotes aside). The alphabet favours what the
    /// tokenizer treats specially (quotes, backslashes, spaces, multi-byte characters, the
    /// command names and digits), and lines run past the limit.
    #[test]
    fn any_line_is_a_command_or_an_error_with_a_valid_span(
        line in prop_oneof![
            "\\PC{0,80}",
            "(tp|say|admin:kick)?[ a\"\\\\é€0-9:-]{0,600}",
        ]
    ) {
        match parse(&line, MAX, &specs(), anyone) {
            Ok(parsed) => prop_assert!(specs().get(&parsed.name).is_some()),
            Err(error) => {
                prop_assert!(error.span.start <= error.span.end);
                prop_assert!(line.get(error.span.start..error.span.end).is_some());
            }
        }
        if let Ok(tokens) = tokenize(&line, MAX) {
            prop_assert!(tokens.len() <= MAX_TOKENS);
            for token in tokens {
                prop_assert!(line.get(token.span.start..token.span.end).is_some());
            }
        }
    }

    /// Words joined by spaces come back as they were.
    #[test]
    fn plain_words_round_trip(words in prop::collection::vec("[a-z0-9éß]{1,8}", 0..10)) {
        let line = words.join(" ");
        let tokens = tokenize(&line, MAX).unwrap();
        let texts: Vec<String> = tokens.into_iter().map(|t| t.text).collect();
        prop_assert_eq!(texts, words);
    }

    /// A line past the limit is refused, its span inside the line, whatever its characters.
    #[test]
    fn a_long_line_is_refused_on_a_character_boundary(line in "\\PC{20,60}", max in 1usize..20) {
        prop_assume!(line.len() > max);
        let error = tokenize(&line, max).unwrap_err();
        prop_assert_eq!(error.kind, CommandErrorKind::TooLong { max });
        prop_assert!(line.get(error.span.start..error.span.end).is_some());
    }
}
