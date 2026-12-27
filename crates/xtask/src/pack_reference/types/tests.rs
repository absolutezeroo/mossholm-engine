//! What is read of a type is what serde reads, and what is not known is refused.

use super::*;

fn read(text: &str) -> Result<Vec<Type>> {
    parse(text, &readers_by_hand(text).into_iter().collect())
}

fn one(text: &str) -> Type {
    let types = read(text).unwrap();
    assert_eq!(types.len(), 1, "{types:?}");
    types.into_iter().next().unwrap()
}

#[test]
fn a_struct_gives_its_fields_and_which_may_be_left_out() {
    let read = one(r##"
        /// A file.
        /// Of a pack.
        #[derive(Clone, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub(crate) struct File<'a> {
            /// How many.
            pub count: u16, // not a doc
            #[serde(default = "yes")]
            solid: bool,
            #[serde(default, borrow)]
            names: BTreeMap<String, Vec<&'a str>>,
            most: Option<[u8; 3]>,
            #[serde(rename = "width", deserialize_with = "units::half")]
            half: Option<i32>,
            #[serde(default, alias = "front")]
            north: bool,
            #[serde(default, skip_serializing)]
            quiet: bool,
            #[serde(skip)]
            cached: u8,
        }
        fn yes() -> bool { true }
    "##);
    assert_eq!(read.doc, "A file.\nOf a pack.");
    let Shape::Struct(fields) = read.shape else {
        panic!("{read:?}");
    };
    let told: Vec<_> = fields
        .iter()
        .map(|field| (field.name.as_str(), field.value.as_str(), &field.needed))
        .collect();
    assert_eq!(
        told,
        [
            ("count", "u16", &Needed::Yes),
            ("solid", "bool", &Needed::No(Some("true".to_owned()))),
            ("names", "BTreeMap<String,Vec<&str>>", &Needed::No(None)),
            ("most", "Option<[u8;3]>", &Needed::No(None)),
            // A function that reads it is not asked when the field is missing: serde refuses.
            ("width", "Option<i32>", &Needed::Yes),
            ("north", "bool", &Needed::No(None)),
            // Not written, but read.
            ("quiet", "bool", &Needed::No(None)),
        ]
    );
    assert_eq!(fields[0].doc, "How many.");
    assert_eq!(fields[5].alias.as_deref(), Some("front"));
    assert_eq!(fields[4].reader.as_deref(), Some("units::half"));
}

#[test]
fn an_enum_gives_its_variants_as_they_are_written() {
    let read = one(r#"
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "snake_case")]
        enum Kind {
            #[default]
            Nothing,
            /// Some.
            HalfOf { side: Side },
            Both(u8, Side),
            Not(Box<Self>),
        }
    "#);
    let Shape::Enum { variants, untagged } = read.shape else {
        panic!("{read:?}");
    };
    assert!(!untagged);
    let names: Vec<_> = variants.iter().map(|variant| &variant.name).collect();
    assert_eq!(names, ["nothing", "half_of", "both", "not"]);
    assert!(variants[0].default);
    assert_eq!(variants[1].fields[0].value, "Side");
    assert_eq!(variants[2].values, ["u8", "Side"]);
    assert_eq!(variants[3].values, ["Box<Kind>"]);
}

#[test]
fn a_struct_that_has_defaults_needs_no_field() {
    let read = one("#[derive(Deserialize)] #[serde(default)] struct A { b: u8 }");
    let Shape::Struct(fields) = read.shape else {
        panic!("{read:?}");
    };
    assert_eq!(fields[0].needed, Needed::No(None));
}

#[test]
fn a_type_with_a_reader_of_its_own_is_known_by_its_docs() {
    let read = one(r#"
        /// Written `a & b`.
        pub struct Test { parts: Vec<u8> }
        impl<'de> Deserialize<'de> for Test {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> { todo!() }
        }
    "#);
    assert_eq!(
        (read.shape, read.doc.as_str()),
        (Shape::ByHand, "Written `a & b`.")
    );
}

#[test]
fn what_no_file_holds_is_left_out() {
    let types = read(
        r##"
        struct Built { a: u8 }
        const QUOTE: char = '\''; const TEXT: &str = r#"struct "No" { "#;
        #[cfg(test)]
        mod tests { #[derive(Deserialize)] struct InATest { a: u8 } }
        #[derive(Deserialize)] struct Last(pub f64);
        "##,
    )
    .unwrap();
    let names: Vec<_> = types.iter().map(|found| found.name.as_str()).collect();
    assert_eq!(names, ["Last"]);
    assert_eq!(types[0].shape, Shape::Wrapper("f64".to_owned()));
}

#[test]
fn what_serde_is_told_and_this_does_not_know_is_refused() {
    let refused = read("#[derive(Deserialize)] struct A { #[serde(flatten)] b: B }");
    assert!(refused.unwrap_err().contains("flatten"));
    let refused = read(r#"#[derive(Deserialize)] #[serde(rename_all = "camelCase")] enum A { B }"#);
    assert!(refused.unwrap_err().contains("camelCase"));
}

#[test]
fn what_a_macro_repeats_is_passed_over() {
    let read = one(
        "#[derive(Deserialize)] struct A { $(pub $field: Option<$type>,)* pub last: Vec<u8>, }",
    );
    let Shape::Struct(fields) = read.shape else {
        panic!("{read:?}");
    };
    let names: Vec<_> = fields.iter().map(|field| field.name.as_str()).collect();
    assert_eq!(names, ["last"]);
}
