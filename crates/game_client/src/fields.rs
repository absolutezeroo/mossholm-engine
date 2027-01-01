//! What the options menu knows of each setting (ADR 0048, stage O-2): its key, its kind and
//! range, and how a change applies ([`FieldMeta`]); and its value whatever its type
//! ([`FieldValue`]). Its words are a language file's, under [`SettingKey::text_key`] (ADR 0073).
//!
//! The metadata is written beside the field, in its `section!` (`sections.rs`), and the kind
//! and range come from the file reader's own rule, so the menu cannot offer what the file
//! would refuse. A field without metadata is a developer setting applied live.

mod locate;
pub(crate) mod read;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;

use game_content::pack::ENGINE_PACK_ID;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::fields::read::Rule;

/// The map's name in `client.ron`; `mods.<pack id>` is the section of a pack's [`SettingKey`]s.
/// No section of the game has a dot in its name.
pub(crate) const MODS: &str = "mods";

/// Names one setting of `client.ron`: its section (empty for a top-level value) and its field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SettingKey {
    pub section: &'static str,
    pub field: &'static str,
}

impl SettingKey {
    pub const fn new(section: &'static str, field: &'static str) -> Self {
        Self { section, field }
    }

    /// The key of its label in the language files. With `.doc` it is the explanation, with `.unit`
    /// what follows the value.
    pub fn text_key(&self) -> String {
        let field = self.field;
        let pack = self.section.strip_prefix(MODS);
        match (self.section, pack.and_then(|pack| pack.strip_prefix('.'))) {
            (_, Some(pack)) => format!("{pack}.setting.{field}"),
            ("", None) => format!("{ENGINE_PACK_ID}.setting.{field}"),
            (section, None) => format!("{ENGINE_PACK_ID}.setting.{section}.{field}"),
        }
    }

    /// The keys under which its choice `name` may have its words: its own, then the one that all the settings of
    /// its section share.
    pub fn choice_keys(&self, name: &str) -> [String; 2] {
        let section = self.section;
        [
            format!("{}.choice.{name}", self.text_key()),
            format!("{ENGINE_PACK_ID}.section.{section}.choice.{name}"),
        ]
    }
}

/// As the start-up log and the warnings name it: `fog.min_end`, `view_distance`.
impl fmt::Display for SettingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.section.is_empty() {
            f.write_str(self.field)
        } else {
            write!(f, "{}.{}", self.section, self.field)
        }
    }
}

/// The value of a setting, whatever its Rust type; a pack's settings use the same.
pub use game_content::client_options::SettingValue as FieldValue;

/// What kind of row edits a setting. Both ends of a range are allowed values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FieldKind {
    Switch,
    Integer {
        min: i64,
        max: i64,
    },
    Decimal {
        min: f32,
        max: f32,
    },
    Text,
    /// One of a few names.
    Choice {
        options: &'static [&'static str],
    },
    /// One of the languages found, known only once the packs' files are read (`texts`).
    Language,
    /// A size of the game's screen, known only once it is (`video::screens`).
    ScreenSize,
    /// A map, edited as its RON text.
    Ron,
}

/// How a slider's travel maps to the value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Linear,
    /// Equal travel multiplies by an equal factor: ranges over several powers of ten.
    Exponential,
}

/// The page a setting is shown on, besides Advanced, which shows them all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Advanced,
    Video,
    Audio,
    Controls,
    /// The actions' keys: rows of its own, not settings.
    Keys,
    /// The settings of a controller, then the actions' buttons.
    Pad,
    /// What F3 shows, element by element.
    Debug,
    /// The page of the pack that declares it.
    Pack,
}

/// Whom a setting is for: Advanced can hide the developers' ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Player,
    Advanced,
    #[default]
    Developer,
}

/// When a changed setting takes effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Apply {
    #[default]
    Live,
    /// At the next world joined.
    NextSession,
    /// Read once at start-up: the running game keeps the old value, its resource too.
    Restart,
}

/// One setting, as the options menu shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldMeta {
    pub key: SettingKey,
    /// The field's doc in the file, one line per element; empty for a pack's setting. The options
    /// show the language file's.
    pub doc: &'static [&'static str],
    pub kind: FieldKind,
    /// One step of the row; 0 lets the row choose from the range.
    pub step: f32,
    pub scale: Scale,
    pub page: Page,
    pub level: Level,
    pub apply: Apply,
    /// A dragged slider applies only once released: the server is asked for each change.
    pub on_release: bool,
    /// A change is applied, but goes to the file only once [`SettingsStore::confirm`] is called:
    /// a value that may leave the player unable to use the game never outlives it unseen.
    ///
    /// [`SettingsStore::confirm`]: crate::settings::SettingsStore::confirm
    pub confirm: bool,
    /// Shown as a percentage of its default.
    pub percent: bool,
    /// The name of the pack that declares it; empty for the game's own.
    pub pack: &'static str,
}

impl FieldMeta {
    /// A field without metadata: a developer setting, applied live.
    pub(crate) fn new(key: SettingKey, doc: &'static [&'static str], kind: FieldKind) -> Self {
        Self {
            key,
            doc,
            kind,
            step: 0.0,
            scale: Scale::default(),
            page: Page::default(),
            level: Level::default(),
            apply: Apply::default(),
            on_release: false,
            confirm: false,
            percent: false,
            pack: "",
        }
    }
}

/// A Rust type a setting may have, to and from [`FieldValue`].
pub(crate) trait FieldType: Sized {
    fn to_value(&self) -> FieldValue;
    /// `Err` says why the value does not fit the type.
    fn from_value(value: FieldValue) -> Result<Self, String>;
    /// The row for this type, within `bounds` when the rule is a range.
    fn kind(bounds: Option<(Self, Self)>) -> FieldKind;
}

/// The kind of a field of type `T` under `rule`.
pub(crate) fn kind_of<T: FieldType, R: Rule<T>>(rule: &R) -> FieldKind {
    T::kind(rule.bounds())
}

/// `value` as a `T` that passes `rule`; `None` (back to the default) stays `None`.
pub(crate) fn checked<T: FieldType, R: Rule<T>>(
    value: Option<FieldValue>,
    rule: &R,
) -> Result<Option<T>, String> {
    value
        .map(|value| {
            let value = T::from_value(value)?;
            rule.check(&value)?;
            Ok(value)
        })
        .transpose()
}

fn mismatch<T>(expected: &str, found: &FieldValue) -> Result<T, String> {
    Err(format!("expected {expected}, found {}", found.what()))
}

impl FieldType for bool {
    fn to_value(&self) -> FieldValue {
        FieldValue::Bool(*self)
    }

    fn from_value(value: FieldValue) -> Result<Self, String> {
        match value {
            FieldValue::Bool(on) => Ok(on),
            other => mismatch("true or false", &other),
        }
    }

    fn kind(_: Option<(Self, Self)>) -> FieldKind {
        FieldKind::Switch
    }
}

impl FieldType for f32 {
    fn to_value(&self) -> FieldValue {
        FieldValue::Float(*self)
    }

    fn from_value(value: FieldValue) -> Result<Self, String> {
        match value {
            FieldValue::Float(number) => Ok(number),
            other => mismatch("a number", &other),
        }
    }

    fn kind(bounds: Option<(Self, Self)>) -> FieldKind {
        let (min, max) = bounds.unwrap_or((Self::MIN, Self::MAX));
        FieldKind::Decimal { min, max }
    }
}

/// The integer types; `$widen` turns one into an `i64` (saturating for the 64-bit ones, whose
/// ranges all end far below).
macro_rules! integer_fields {
    ($($ty:ty => $widen:expr;)*) => {
        $(
            impl FieldType for $ty {
                fn to_value(&self) -> FieldValue {
                    let widen: fn($ty) -> i64 = $widen;
                    FieldValue::Int(widen(*self))
                }

                fn from_value(value: FieldValue) -> Result<Self, String> {
                    match value {
                        FieldValue::Int(number) => <$ty>::try_from(number)
                            .map_err(|_| format!("{number} is out of range")),
                        other => mismatch("a whole number", &other),
                    }
                }

                fn kind(bounds: Option<(Self, Self)>) -> FieldKind {
                    let widen: fn($ty) -> i64 = $widen;
                    let (min, max) = bounds.unwrap_or((<$ty>::MIN, <$ty>::MAX));
                    FieldKind::Integer { min: widen(min), max: widen(max) }
                }
            }
        )*
    };
}

integer_fields! {
    u8 => i64::from;
    u16 => i64::from;
    u32 => i64::from;
    i32 => i64::from;
    u64 => |number| i64::try_from(number).unwrap_or(i64::MAX);
    usize => |number| i64::try_from(number).unwrap_or(i64::MAX);
}

/// The types written as plain text; `$parse` says why a text is not one.
macro_rules! text_fields {
    ($($ty:ty => $show:expr, $parse:expr;)*) => {
        $(
            impl FieldType for $ty {
                fn to_value(&self) -> FieldValue {
                    let show: fn(&$ty) -> String = $show;
                    FieldValue::Text(show(self))
                }

                fn from_value(value: FieldValue) -> Result<Self, String> {
                    let parse: fn(String) -> Result<$ty, String> = $parse;
                    match value {
                        FieldValue::Text(text) => parse(text),
                        other => mismatch("a text", &other),
                    }
                }

                fn kind(_: Option<(Self, Self)>) -> FieldKind {
                    FieldKind::Text
                }
            }
        )*
    };
}

text_fields! {
    String => String::clone, Ok;
    PathBuf => |path| path.display().to_string(), |text| {
        if text.is_empty() {
            Err("expected a path, found an empty text".to_owned())
        } else {
            Ok(PathBuf::from(text))
        }
    };
    SocketAddr => SocketAddr::to_string, |text| {
        text.trim()
            .parse()
            .map_err(|_| format!("`{text}` is not an address (ip:port)"))
    };
}

impl<V: Serialize + DeserializeOwned> FieldType for BTreeMap<String, V> {
    fn to_value(&self) -> FieldValue {
        // Writing a map of plain values cannot fail; an empty map would only be shown.
        FieldValue::Text(ron::to_string(self).unwrap_or_else(|_| "{}".to_owned()))
    }

    fn from_value(value: FieldValue) -> Result<Self, String> {
        match value {
            FieldValue::Text(text) => ron::from_str(&text).map_err(|error| error.to_string()),
            other => mismatch("a map as text", &other),
        }
    }

    fn kind(_: Option<(Self, Self)>) -> FieldKind {
        FieldKind::Ron
    }
}

impl FieldType for BTreeSet<String> {
    fn to_value(&self) -> FieldValue {
        // As for a map.
        FieldValue::Text(ron::to_string(self).unwrap_or_else(|_| "[]".to_owned()))
    }

    fn from_value(value: FieldValue) -> Result<Self, String> {
        match value {
            FieldValue::Text(text) => ron::from_str(&text).map_err(|error| error.to_string()),
            other => mismatch("a list as text", &other),
        }
    }

    fn kind(_: Option<(Self, Self)>) -> FieldKind {
        FieldKind::Ron
    }
}

/// Declares an enum that is one setting's choice: written in the file as its name (a RON
/// string: the file is first read as a `ron::Value`, which loses a bare identifier).
macro_rules! choices {
    (
        $(#[doc = $doc:literal])*
        pub enum $choice:ident {
            $($(#[$attr:meta])* $variant:ident = $name:literal;)*
        }
    ) => {
        $(#[doc = $doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $choice {
            $($(#[$attr])* $variant,)*
        }

        impl $choice {
            const OPTIONS: &'static [&'static str] = &[$($name),*];

            /// As the file writes it.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            fn named(name: &str) -> Result<Self, String> {
                match name {
                    $($name => Ok(Self::$variant),)*
                    _ => Err(format!(
                        "`{name}` is not one of {}",
                        [$($name),*].join(", ")
                    )),
                }
            }
        }

        impl serde::Serialize for $choice {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.name())
            }
        }

        impl<'de> serde::Deserialize<'de> for $choice {
            fn deserialize<D: serde::Deserializer<'de>>(
                deserializer: D,
            ) -> Result<Self, D::Error> {
                let name = <String as serde::Deserialize>::deserialize(deserializer)?;
                Self::named(&name).map_err(serde::de::Error::custom)
            }
        }

        impl $crate::fields::FieldType for $choice {
            fn to_value(&self) -> $crate::fields::FieldValue {
                $crate::fields::FieldValue::Text(self.name().to_owned())
            }

            fn from_value(
                value: $crate::fields::FieldValue,
            ) -> Result<Self, String> {
                match value {
                    $crate::fields::FieldValue::Text(name) => Self::named(&name),
                    _ => Err("expected a name".to_owned()),
                }
            }

            fn kind(_: Option<(Self, Self)>) -> $crate::fields::FieldKind {
                $crate::fields::FieldKind::Choice {
                    options: Self::OPTIONS,
                }
            }
        }
    };
}

pub(crate) use choices;
