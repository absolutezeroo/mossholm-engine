//! Lenient reading of `client.ron`: the file is first parsed as a generic `ron::Value` (only a
//! syntax error loses the whole file), then each known field is converted and checked on its
//! own. A field that fails is reset to its default with a warning naming it and its position;
//! an unknown field is dropped with a warning. Either way the file is rewritten (ADR 0020:
//! only the client file recovers).
//!
//! The [`section!`] macro declares one section (a struct of `client.ron` mirroring some fields
//! of a settings resource) from a single list of fields, so the layer struct, its reading,
//! its application to the resource and its template lines cannot drift apart.

use std::fmt::Display;
use std::ops::RangeInclusive;

use game_content::config::{ConfigError, ConfigOrigin, Template};
use ron::Value;
use serde::de::DeserializeOwned;

use super::fields::{FieldMeta, FieldValue};
use super::locate::key_position;

/// What a value read from the file must satisfy, besides its type.
pub trait Rule<T> {
    /// `Err` says why the value is refused.
    fn check(&self, value: &T) -> Result<(), String>;
    /// The rule as a line of the template's field doc (`Range: 2 to 32.`), if it says
    /// anything.
    fn describe(&self) -> Option<String>;
    /// Both ends of a range (each an allowed value); `None` for any other rule.
    fn bounds(&self) -> Option<(T, T)> {
        None
    }
}

/// `start..=end`. A NaN is never in range.
impl<T: PartialOrd + Display + Clone> Rule<T> for RangeInclusive<T> {
    fn check(&self, value: &T) -> Result<(), String> {
        if self.contains(value) {
            Ok(())
        } else {
            Err(format!(
                "{value} is out of range: expected {} to {}",
                self.start(),
                self.end()
            ))
        }
    }

    fn describe(&self) -> Option<String> {
        Some(format!("Range: {} to {}.", self.start(), self.end()))
    }

    fn bounds(&self) -> Option<(T, T)> {
        Some((self.start().clone(), self.end().clone()))
    }
}

/// Any value of the type (a flag, a path).
pub struct Any;

impl<T> Rule<T> for Any {
    fn check(&self, _: &T) -> Result<(), String> {
        Ok(())
    }

    fn describe(&self) -> Option<String> {
        None
    }
}

/// The doc of a template field: the `///` lines of the field (the leading space of each
/// removed), then the rule's description.
pub fn doc<T, R: Rule<T>>(lines: &[&str], rule: &R) -> String {
    let mut doc: Vec<&str> = lines
        .iter()
        .map(|&line| line.strip_prefix(' ').unwrap_or(line))
        .collect();
    let described = rule.describe();
    if let Some(described) = &described {
        doc.push(described);
    }
    doc.join("\n")
}

/// An explicit `Some(value)` as `value`, `None` as unset (`None` here), anything else as is:
/// the files accept both `radius: 8` and `radius: Some(8)`, like the server's
/// (`implicit_some`), for values and sections alike.
pub fn unwrap_option(value: Value) -> Option<Value> {
    match value {
        Value::Option(Some(inner)) => Some(*inner),
        Value::Option(None) => None,
        value => Some(value),
    }
}

/// Reads the values of one file, collecting the warnings and whether anything was dropped.
pub struct Reader<'a> {
    text: &'a str,
    path: &'a str,
    warnings: Vec<String>,
    repaired: bool,
    /// The settings back to their default ([`reset`](Self::reset)).
    reset: Vec<String>,
    /// Whether the file will be rewritten without what is dropped (not for a file written by
    /// a newer game: its unknown settings are only ignored).
    rewrites: bool,
}

impl<'a> Reader<'a> {
    /// `text` is the file's contents (for the positions of the warnings), `path` names it.
    pub fn new(text: &'a str, path: &'a str, rewrites: bool) -> Self {
        Self {
            text,
            path,
            warnings: Vec::new(),
            repaired: false,
            reset: Vec::new(),
            rewrites,
        }
    }

    /// The value of the field `key` (its path from the top-level struct), if it has the type
    /// `T` and passes `rule`; else `None` (the default) and a warning. An explicit
    /// `Some(value)` is read as `value`, and `None` as unset, like the server's files
    /// (`implicit_some`).
    pub fn value<T: DeserializeOwned, R: Rule<T>>(
        &mut self,
        key: &[&str],
        value: Value,
        rule: &R,
    ) -> Option<T> {
        let value = unwrap_option(value)?;
        let checked = value
            .into_rust::<T>()
            .map_err(|e| e.to_string())
            .and_then(|value| rule.check(&value).map(|()| value));
        match checked {
            Ok(value) => Some(value),
            Err(message) => {
                self.reset(key, &message);
                None
            }
        }
    }

    /// The field `key` is dropped: reset to its default.
    pub fn reset(&mut self, key: &[&str], message: &str) {
        // Without a name it was no setting: nothing to tell the player by.
        if !key.is_empty() {
            self.reset.push(key.join("."));
        }
        self.warn(key, &format!("{message}; reset to its default"));
    }

    /// The field `key` is written again by the game: the player set nothing there.
    pub fn restored(&mut self, key: &[&str], message: &str) {
        self.warn(key, message);
    }

    /// The field `key` is not a setting of this version: dropped.
    pub fn unknown(&mut self, key: &[&str]) {
        if self.rewrites {
            self.warn(key, "unknown setting, removed");
        } else {
            self.warn(key, "unknown setting, ignored");
        }
    }

    /// A warning that changes nothing in the file.
    pub fn note(&mut self, message: String) {
        self.warnings.push(message);
    }

    /// The warnings, whether the file must be rewritten, and the settings back to their default.
    pub fn finish(self) -> (Vec<String>, bool, Vec<String>) {
        (self.warnings, self.repaired, self.reset)
    }

    fn warn(&mut self, key: &[&str], message: &str) {
        self.repaired = true;
        let error = ConfigError {
            field: key.join("."),
            origin: ConfigOrigin::File {
                path: self.path.to_owned(),
                position: key_position(self.text, key),
            },
            message: message.to_owned(),
        };
        self.warnings.push(error.to_string());
    }
}

/// One section of `client.ron`: a struct whose fields override some fields of the settings
/// resource [`Section::Resource`]. Every field is optional: unset keeps the code default.
pub trait Section: Default {
    type Resource;
    /// The section's key in the top-level struct.
    const NAME: &'static str;

    /// The section's doc in the template, one line per element.
    fn doc_lines() -> &'static [&'static str];

    /// Reads the field `key`; `false` if the section has no such field.
    fn read_field(&mut self, key: &str, value: Value, reader: &mut Reader<'_>) -> bool;

    /// Overrides the fields of `resource` set in this layer.
    fn apply(self, resource: &mut Self::Resource);

    /// The section's fields as template lines: set values, else `defaults` commented.
    fn write(&self, defaults: &Self::Resource, template: Template) -> Template;

    /// `section.field = value` for each field this layer sets (the start-up log).
    fn set_values(&self) -> Vec<String>;

    /// The section's fields as the options menu shows them, in file order.
    fn fields() -> Vec<FieldMeta>;

    /// The value `resource` holds for `field`; `None` if the section has no such field.
    fn value_of(resource: &Self::Resource, field: &str) -> Option<FieldValue>;

    /// Sets `field` (`None`: back to the default) under the rule the file is read with; `None`
    /// if the section has no such field. A refused value changes nothing.
    fn set_field(&mut self, field: &str, value: Option<FieldValue>) -> Option<Result<(), String>>;

    /// Copies the one field `field` between two resources.
    fn copy_field(from: &Self::Resource, to: &mut Self::Resource, field: &str);
}

/// Reads section `S` from its value: a struct `(field: value, ...)` (also as `Some(...)`), or
/// `()` / `None` for "every field at its default". Anything else is reset with a warning.
pub fn read_section<S: Section>(value: Value, reader: &mut Reader<'_>) -> S {
    let mut layer = S::default();
    let Some(value) = unwrap_option(value) else {
        return layer;
    };
    let map = match value {
        Value::Map(map) => map,
        // `()`, and `( // comments only )`, which `ron` reads as an empty tuple.
        Value::Unit => return layer,
        Value::Seq(items) if items.is_empty() => return layer,
        _ => {
            reader.reset(&[S::NAME], "expected a section: (field: value, ...)");
            return layer;
        }
    };
    for (key, value) in map {
        match key {
            Value::String(key) => {
                if !layer.read_field(&key, value, reader) {
                    reader.unknown(&[S::NAME, key.as_str()]);
                }
            }
            _ => reader.reset(&[S::NAME], "a field name must be an identifier"),
        }
    }
    layer
}

/// Section `S` in the template, between its `name: (` and `),` lines.
pub fn write_section<S: Section>(
    layer: &S,
    defaults: &S::Resource,
    template: Template,
) -> Template {
    let doc = doc::<(), _>(S::doc_lines(), &Any);
    layer
        .write(defaults, template.section(S::NAME, &doc))
        .end_section()
}

/// Declares a [`Section`] whose fields have the same name and type as fields of the resource:
///
/// ```ignore
/// section! {
///     /// Doc of the section (template comment).
///     "meshing": MeshingLayer => MeshingSettings {
///         /// Doc of the field (template comment, then the rule's range).
///         upload_budget_ms: f32 = 0.0..=100.0,
///         /// With what the options menu needs (`FieldMeta`'s fields); without: a developer
///         /// setting applied live.
///         graph_font_size: f32 = 4.0..=64.0 => { unit: "px", apply: Apply::Restart },
///     }
/// }
/// ```
macro_rules! section {
    (
        $(#[doc = $section_doc:literal])*
        $name:literal: $layer:ident => $resource:ty {
            $(
                $(#[doc = $doc:literal])*
                $field:ident: $ty:ty = $rule:expr
                    $(=> { $($meta:ident: $meta_value:expr),* $(,)? })?,
            )*
        }
    ) => {
        $(#[doc = $section_doc])*
        #[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $layer {
            $(
                $(#[doc = $doc])*
                pub $field: Option<$ty>,
            )*
        }

        impl $crate::settings::read::Section for $layer {
            type Resource = $resource;
            const NAME: &'static str = $name;

            fn doc_lines() -> &'static [&'static str] {
                &[$($section_doc),*]
            }

            fn read_field(
                &mut self,
                key: &str,
                value: ron::Value,
                reader: &mut $crate::settings::read::Reader<'_>,
            ) -> bool {
                $(
                    if key == stringify!($field) {
                        self.$field = reader.value::<$ty, _>(&[$name, key], value, &$rule);
                        return true;
                    }
                )*
                false
            }

            fn apply(self, resource: &mut $resource) {
                $(
                    if let Some(value) = self.$field {
                        resource.$field = value;
                    }
                )*
            }

            fn write(
                &self,
                defaults: &$resource,
                template: game_content::config::Template,
            ) -> game_content::config::Template {
                template
                $(
                    .optional_field(
                        stringify!($field),
                        &$crate::settings::read::doc::<$ty, _>(&[$($doc),*], &$rule),
                        self.$field.as_ref(),
                        &defaults.$field,
                    )
                )*
            }

            fn set_values(&self) -> Vec<String> {
                let mut values = Vec::new();
                $(
                    if let Some(value) = &self.$field {
                        values.push(format!("{}.{} = {:?}", $name, stringify!($field), value));
                    }
                )*
                values
            }

            fn fields() -> Vec<$crate::settings::fields::FieldMeta> {
                vec![
                    $(
                        $crate::settings::fields::FieldMeta {
                            $($($meta: $meta_value,)*)?
                            ..$crate::settings::fields::FieldMeta::new(
                                $crate::settings::fields::SettingKey::new(
                                    $name,
                                    stringify!($field),
                                ),
                                &[$($doc),*],
                                $crate::settings::fields::kind_of::<$ty, _>(&$rule),
                            )
                        },
                    )*
                ]
            }

            fn value_of(
                resource: &$resource,
                field: &str,
            ) -> Option<$crate::settings::fields::FieldValue> {
                $(
                    if field == stringify!($field) {
                        return Some($crate::settings::fields::FieldType::to_value(
                            &resource.$field,
                        ));
                    }
                )*
                None
            }

            fn set_field(
                &mut self,
                field: &str,
                value: Option<$crate::settings::fields::FieldValue>,
            ) -> Option<Result<(), String>> {
                $(
                    if field == stringify!($field) {
                        return Some(
                            $crate::settings::fields::checked::<$ty, _>(value, &$rule)
                                .map(|value| self.$field = value),
                        );
                    }
                )*
                None
            }

            fn copy_field(from: &$resource, to: &mut $resource, field: &str) {
                $(
                    if field == stringify!($field) {
                        to.$field = from.$field.clone();
                    }
                )*
            }
        }
    };
}

pub(crate) use section;
