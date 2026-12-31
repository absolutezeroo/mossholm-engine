//! What a pack adds to the player's options (options menu stage O-13): `client_settings.ron`,
//! its settings, and `client_actions.ron`, its actions and their default keys. Data only
//! (INV-17): neither says what a setting or an action does, only what the menu shows and which
//! values hold. Their words are the pack's language files' (ADR 0073), under a key made from the
//! name ([`ClientSetting::text_key`], [`ClientAction::text_key`]).
//!
//! A pack is untrusted: counts and texts are capped, and [`SettingKind::check`] is the one rule
//! of what a value may be, for the default, the player's file and the menu alike. Key names are
//! checked by the client, which knows its keys.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::{ContentError, LoadError, pack::is_valid_pack_id, parse_ron_with};

/// Settings, and actions, one pack may declare.
pub const MAX_CLIENT_OPTIONS: usize = 64;
/// Names one choice may offer.
pub const MAX_OPTION_CHOICES: usize = 32;
/// Default keys of one action: as many as the menu shows.
pub const MAX_ACTION_KEYS: usize = 2;
/// Longest name of a setting, an action, a choice or a key, in characters.
pub const MAX_OPTION_NAME: usize = 48;
/// Longest text a text setting may hold, in characters.
pub const MAX_OPTION_TEXT: usize = 256;
/// Whole numbers stay where every one of them is exact on a slider.
const WHOLE: RangeInclusive<i64> = -1_000_000_000..=1_000_000_000;
const DECIMAL: RangeInclusive<f32> = -1.0e9..=1.0e9;

/// The value of a setting, whatever its type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue {
    Bool(bool),
    Int(i64),
    Float(f32),
    /// A name, a path, an address, or the RON text of a map.
    Text(String),
}

impl SettingValue {
    /// Its type in words, for an error.
    #[must_use]
    pub fn what(&self) -> &'static str {
        match self {
            Self::Bool(_) => "true or false",
            Self::Int(_) => "a whole number",
            Self::Float(_) => "a number",
            Self::Text(_) => "a text",
        }
    }
}

/// Contents of `client_settings.ron`:
///
/// ```ron
/// (
///     settings: [
///         (name: "glow", kind: Decimal(min: 0.0, max: 2.0, default: 1.0, step: 0.1)),
///         (name: "style", kind: Choice(options: ["plain", "round"], default: "plain")),
///     ],
/// )
/// ```
///
/// and their words in `assets/lang/en.ron`: `my_mod.setting.glow`, with `.doc` for the explanation
/// under it and `.unit` for what follows the value, both optional, and
/// `my_mod.setting.style.choice.plain`.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientSettingsDef {
    pub settings: Vec<ClientSetting>,
}

/// One setting of a pack.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientSetting {
    /// `[a-z0-9_]+`, unique in the pack: its name in the player's file, under the pack's id.
    pub name: String,
    /// What it holds: a switch, a number, a text or a choice, with its default.
    pub kind: SettingKind,
    /// The game's page that shows it too, besides the pack's own.
    #[serde(default)]
    pub page: OptionPage,
    /// Whom it is for.
    #[serde(default)]
    pub level: OptionLevel,
}

impl ClientSetting {
    /// The key of its label, for the pack `pack`.
    #[must_use]
    pub fn text_key(&self, pack: &str) -> String {
        format!("{pack}.setting.{}", self.name)
    }

    /// The keys a language file has to give: its label and those of its choices.
    #[must_use]
    pub fn text_keys(&self, pack: &str) -> Vec<String> {
        let label = self.text_key(pack);
        let choices: &[String] = match &self.kind {
            SettingKind::Choice { options, .. } => options,
            SettingKind::Switch { .. }
            | SettingKind::Integer { .. }
            | SettingKind::Decimal { .. }
            | SettingKind::Text { .. } => &[],
        };
        let mut keys: Vec<String> = choices
            .iter()
            .map(|choice| format!("{label}.choice.{choice}"))
            .collect();
        keys.push(label);
        keys
    }
}

/// The pages a pack's setting may be on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum OptionPage {
    /// The pack's own page only.
    #[default]
    Pack,
    Video,
    Controls,
}

/// The page Advanced hides the settings above the level chosen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum OptionLevel {
    #[default]
    Player,
    Advanced,
    Developer,
}

/// What a setting holds, and the row that edits it. Both ends of a range are allowed values.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SettingKind {
    /// On or off.
    Switch { default: bool },
    Integer {
        /// The lowest value.
        min: i64,
        /// The highest value.
        max: i64,
        /// Its value until the player changes it.
        default: i64,
        /// One step of the slider.
        #[serde(default = "one")]
        step: i64,
    },
    Decimal {
        /// The lowest value.
        min: f32,
        /// The highest value.
        max: f32,
        /// Its value until the player changes it.
        default: f32,
        /// One step of the slider; 0 lets the menu choose.
        #[serde(default)]
        step: f32,
        /// Shown as a percentage of the default.
        #[serde(default)]
        percent: bool,
        /// Equal travels of the slider multiply by equal factors; needs a `min` above 0.
        #[serde(default)]
        exponential: bool,
    },
    Text {
        /// Its value until the player changes it.
        #[serde(default)]
        default: String,
        /// In characters.
        #[serde(default = "longest_text")]
        max_length: usize,
    },
    /// One of a few names.
    Choice {
        options: Vec<String>,
        default: String,
    },
}

fn one() -> i64 {
    1
}

fn longest_text() -> usize {
    MAX_OPTION_TEXT
}

impl SettingKind {
    #[must_use]
    pub fn default_value(&self) -> SettingValue {
        match self {
            Self::Switch { default } => SettingValue::Bool(*default),
            Self::Integer { default, .. } => SettingValue::Int(*default),
            Self::Decimal { default, .. } => SettingValue::Float(*default),
            Self::Text { default, .. } | Self::Choice { default, .. } => {
                SettingValue::Text(default.clone())
            }
        }
    }

    /// `value` as this kind holds it (a whole number is a decimal one too), or why it does not
    /// hold.
    pub fn check(&self, value: SettingValue) -> Result<SettingValue, String> {
        let expected = match (self, value) {
            (Self::Switch { .. }, value @ SettingValue::Bool(_)) => return Ok(value),
            (Self::Integer { min, max, .. }, SettingValue::Int(number)) => {
                return in_range(&number, min, max).map(|()| SettingValue::Int(number));
            }
            (Self::Decimal { min, max, .. }, SettingValue::Float(number)) => {
                return in_range(&number, min, max).map(|()| SettingValue::Float(number));
            }
            (Self::Decimal { .. }, SettingValue::Int(number)) => {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a number typed without its decimals, checked against the range next"
                )]
                let number = SettingValue::Float(number as f32);
                return self.check(number);
            }
            (Self::Text { max_length, .. }, SettingValue::Text(text)) => {
                let length = text.chars().count();
                return if length > *max_length {
                    Err(format!("{length} characters, at most {max_length}"))
                } else if text.chars().any(char::is_control) {
                    Err("a text of one line only".to_owned())
                } else {
                    Ok(SettingValue::Text(text))
                };
            }
            (Self::Choice { options, .. }, SettingValue::Text(name)) => {
                return if options.contains(&name) {
                    Ok(SettingValue::Text(name))
                } else {
                    Err(format!("`{name}` is not one of {}", options.join(", ")))
                };
            }
            (Self::Switch { .. }, found) => ("true or false", found),
            (Self::Integer { .. }, found) => ("a whole number", found),
            (Self::Decimal { .. }, found) => ("a number", found),
            (Self::Text { .. } | Self::Choice { .. }, found) => ("a text", found),
        };
        Err(format!(
            "expected {}, found {}",
            expected.0,
            expected.1.what()
        ))
    }
}

/// A NaN is never in range.
fn in_range<T: PartialOrd + std::fmt::Display>(value: &T, min: &T, max: &T) -> Result<(), String> {
    if value >= min && value <= max {
        Ok(())
    } else {
        Err(format!("{value} is out of range: expected {min} to {max}"))
    }
}

/// Contents of `client_actions.ron`:
///
/// ```ron
/// (
///     actions: [
///         (name: "open_map", keys: ["KeyM"]),
///     ],
/// )
/// ```
///
/// with its label in the language files: `my_mod.action.open_map`.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientActionsDef {
    pub actions: Vec<ClientAction>,
}

/// One action of a pack, `<pack id>.<name>` in the player's file.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientAction {
    /// `[a-z0-9_]+`, unique in the pack.
    pub name: String,
    /// The default keys, by position (`KeyW`) or mouse button (`MouseBack`); none leaves the
    /// choice to the player.
    #[serde(default)]
    pub keys: Vec<String>,
    /// The default buttons of a controller, by their place: `PadNorth`, `PadLeftShoulder`, `PadUp`, `StickUp`... The player
    /// has the last word, as for the keys.
    #[serde(default)]
    pub pads: Vec<String>,
}

impl ClientAction {
    /// The key of its label, for the pack `pack`.
    #[must_use]
    pub fn text_key(&self, pack: &str) -> String {
        format!("{pack}.action.{}", self.name)
    }
}

/// Parses and checks a pack's `client_settings.ron`; `file` is its path as shown to the user.
pub fn load_client_settings(file: &str, src: &str) -> Result<Vec<ClientSetting>, LoadError> {
    let def: ClientSettingsDef = parse(file, src)?;
    let mut check = Check::new(file, "settings", def.settings.len());
    for setting in def.settings.iter().take(MAX_CLIENT_OPTIONS) {
        check.option(&setting.name);
        check.kind(&setting.kind);
    }
    check.finish(def.settings)
}

/// Parses and checks a pack's `client_actions.ron`; `file` is its path as shown to the user.
pub fn load_client_actions(file: &str, src: &str) -> Result<Vec<ClientAction>, LoadError> {
    let def: ClientActionsDef = parse(file, src)?;
    let mut check = Check::new(file, "actions", def.actions.len());
    for action in def.actions.iter().take(MAX_CLIENT_OPTIONS) {
        check.option(&action.name);
        if action.keys.len() > MAX_ACTION_KEYS {
            check.error("keys", format!("at most {MAX_ACTION_KEYS} keys"));
        }
        if action.pads.len() > MAX_ACTION_KEYS {
            check.error("pads", format!("at most {MAX_ACTION_KEYS} buttons"));
        }
        let pads = action.pads.iter().take(MAX_ACTION_KEYS);
        for key in action.keys.iter().take(MAX_ACTION_KEYS).chain(pads) {
            check.key(key);
        }
    }
    check.finish(def.actions)
}

fn parse<T: serde::de::DeserializeOwned>(file: &str, src: &str) -> Result<T, LoadError> {
    parse_ron_with(&ron::Options::default(), src).map_err(|error| {
        LoadError::Invalid(vec![ContentError::Parse {
            file: file.to_owned(),
            error,
        }])
    })
}

/// Collects every error of one file.
struct Check<'a> {
    file: &'a str,
    /// The entry being checked, by its name.
    entry: String,
    names: BTreeSet<String>,
    errors: Vec<ContentError>,
}

impl<'a> Check<'a> {
    fn new(file: &'a str, list: &str, count: usize) -> Self {
        let mut check = Self {
            file,
            entry: list.to_owned(),
            names: BTreeSet::new(),
            errors: Vec::new(),
        };
        if count > MAX_CLIENT_OPTIONS {
            check.error("", format!("{count} entries, at most {MAX_CLIENT_OPTIONS}"));
        }
        check
    }

    fn error(&mut self, field: &str, message: String) {
        let dot = if field.is_empty() { "" } else { "." };
        self.errors.push(ContentError::ClientOption {
            at: format!("{}: {}{dot}{field}", self.file, self.entry),
            message,
        });
    }

    /// What a setting and an action share; the next errors are about this entry.
    fn option(&mut self, name: &str) {
        self.entry = format!("`{name}`");
        if !is_valid_pack_id(name) || name.len() > MAX_OPTION_NAME {
            self.error(
                "name",
                format!("expected 1 to {MAX_OPTION_NAME} of `[a-z0-9_]`"),
            );
        }
        if !self.names.insert(name.to_owned()) {
            self.error("name", "is already used".to_owned());
        }
    }

    /// Its length only: the client knows which keys there are.
    fn key(&mut self, key: &str) {
        let count = key.chars().count();
        if !(1..=MAX_OPTION_NAME).contains(&count) {
            self.error(
                "keys",
                format!("{count} characters, expected 1 to {MAX_OPTION_NAME}"),
            );
        }
    }

    fn kind(&mut self, kind: &SettingKind) {
        match kind {
            SettingKind::Switch { .. } => {}
            SettingKind::Integer { min, max, step, .. } => {
                self.range(min, max, &WHOLE);
                if *step < 1 {
                    self.error("step", "expected 1 or more".to_owned());
                }
            }
            SettingKind::Decimal {
                min,
                max,
                default,
                step,
                percent,
                exponential,
            } => {
                self.range(min, max, &DECIMAL);
                if !(step.is_finite() && *step >= 0.0) {
                    self.error("step", "expected 0 or more".to_owned());
                }
                if *percent && *default == 0.0 {
                    self.error("percent", "needs a default that is not 0".to_owned());
                }
                if *exponential && *min <= 0.0 {
                    self.error("exponential", "needs a min above 0".to_owned());
                }
            }
            SettingKind::Text { max_length, .. } => {
                if !(1..=MAX_OPTION_TEXT).contains(max_length) {
                    self.error("max_length", format!("expected 1 to {MAX_OPTION_TEXT}"));
                }
            }
            SettingKind::Choice { options, .. } => {
                if !(2..=MAX_OPTION_CHOICES).contains(&options.len()) {
                    self.error("options", format!("expected 2 to {MAX_OPTION_CHOICES}"));
                }
                let mut names = BTreeSet::new();
                for name in options.iter().take(MAX_OPTION_CHOICES) {
                    if !is_valid_pack_id(name) || name.len() > MAX_OPTION_NAME {
                        self.error("options", format!("`{name}`: expected `[a-z0-9_]+`"));
                    }
                    if !names.insert(name) {
                        self.error("options", format!("`{name}` is already used"));
                    }
                }
            }
        }
        if let Err(message) = kind.check(kind.default_value()) {
            self.error("default", message);
        }
    }

    fn range<T: PartialOrd + std::fmt::Display>(
        &mut self,
        min: &T,
        max: &T,
        within: &RangeInclusive<T>,
    ) {
        if !(within.contains(min) && within.contains(max) && min < max) {
            self.error(
                "min",
                format!(
                    "expected a range within {} to {}, min below max",
                    within.start(),
                    within.end()
                ),
            );
        }
    }

    fn finish<T>(self, parsed: Vec<T>) -> Result<Vec<T>, LoadError> {
        if self.errors.is_empty() {
            Ok(parsed)
        } else {
            Err(LoadError::Invalid(self.errors))
        }
    }
}

#[cfg(test)]
mod tests;
