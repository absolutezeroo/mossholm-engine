//! What `bots.ron` may set for one behaviour ([`Params`]), its checks and its lines in the
//! template, written once in the behaviour's own file.

use std::fmt::{Debug, Display};
use std::ops::RangeInclusive;

use game_content::config::{
    ConfigError, ConfigErrors, ConfigOrigin, Sourced, Template, check_range,
};
use game_protocol::CommandLine;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// A behaviour's parameters (or another section's); `()` for one that has none. The fields a file leaves out take
/// their defaults (`#[serde(default, deny_unknown_fields)]` on the type).
pub trait Params: Clone + Debug + Default + Eq + Serialize + DeserializeOwned {
    /// Whether there is anything to set.
    const ANY: bool = true;

    /// Refuses the values out of their range. Done for every behaviour, played or not: a file
    /// is valid or not whatever its mix.
    fn check(&self, check: &mut Check<'_>);

    /// Adds a line per field to the template, with its doc.
    fn describe(&self, template: Template) -> Template;

    /// Capabilities that its actions need and a player does not have. The bots that play it
    /// ask for them (`Behaviour::wants`).
    fn needs(&self) -> &[String] {
        &[]
    }

    /// Whether it places blocks: its bot then looks for one in the server's content
    /// ([`super::Seen::block`]).
    fn places(&self) -> bool {
        false
    }

    /// The blocks its actions name: its bot looks for them in the server's content
    /// ([`super::Seen::named`]).
    fn blocks(&self) -> Vec<String> {
        Vec::new()
    }
}

impl Params for () {
    const ANY: bool = false;

    fn check(&self, _: &mut Check<'_>) {}

    fn describe(&self, template: Template) -> Template {
        template
    }
}

/// The command's name in `line`.
pub(super) fn command_name(line: &str) -> &str {
    line.split_whitespace().next().unwrap_or_default()
}

/// Where the parameters checked come from, and the errors found.
pub struct Check<'a> {
    /// The section's name in the file.
    section: String,
    origin: &'a ConfigOrigin,
    errors: &'a mut ConfigErrors,
}

impl<'a> Check<'a> {
    pub(crate) fn new(
        section: String,
        origin: &'a ConfigOrigin,
        errors: &'a mut ConfigErrors,
    ) -> Self {
        Self {
            section,
            origin,
            errors,
        }
    }

    /// Refuses `field`: `expected` says what it should be.
    pub fn refuse(&mut self, field: &str, expected: &str) {
        self.errors.push(ConfigError {
            field: format!("{}.{field}", self.section),
            origin: self.origin.clone(),
            message: format!("expected {expected}"),
        });
    }

    /// Refuses `line` if it is no command a player may type, without its `/`.
    pub fn command(&mut self, field: &str, line: &str) {
        let name = command_name(line);
        if name.is_empty() || name.starts_with('/') || CommandLine::new(line).is_none() {
            self.refuse(field, "a command, without its `/`, that fits the protocol");
        }
    }

    /// Refuses `needs` if one is no capability: they are typed on the server's console, one word each.
    pub fn capabilities(&mut self, field: &str, needs: &[String]) {
        let word = |need: &String| {
            !need.is_empty()
                && (need.chars()).all(|c| c.is_ascii_alphanumeric() || "._:-".contains(c))
        };
        if !needs.iter().all(word) {
            self.refuse(field, "capabilities, each one word");
        }
    }

    pub fn range<T: PartialOrd + Display>(
        &mut self,
        field: &str,
        value: T,
        range: RangeInclusive<T>,
    ) {
        check_range(
            &format!("{}.{field}", self.section),
            &Sourced::new(value, self.origin.clone()),
            range,
            self.errors,
        );
    }
}
