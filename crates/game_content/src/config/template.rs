//! Commented default file of a configuration type, generated from its field docs and code
//! defaults: written on first start when the file is missing, and committed as
//! `config/*.ron.example` (checked by `cargo xtask config-template --check`).

use serde::Serialize;

use super::{ConfigError, ConfigErrors, ConfigOrigin};

/// Builds a RON template, field by field:
///
/// ```
/// # use game_content::config::Template;
/// let text = Template::new("Toy server settings.")
///     .field("max_players", "Players allowed at once.\nRange: 1 to 1000.", &64_u16)
///     .finish()
///     .unwrap();
/// assert_eq!(
///     text,
///     "// Toy server settings.\n(\n    // Players allowed at once.\n    // Range: 1 to 1000.\n    max_players: 64,\n)\n"
/// );
/// ```
///
/// Values are written uncommented, so the file parses back to the defaults; each type has a
/// test that checks it.
#[derive(Debug)]
pub struct Template {
    text: String,
    errors: ConfigErrors,
}

impl Template {
    /// `header` is written as `//` comment lines above the struct.
    pub fn new(header: &str) -> Self {
        let mut text = String::new();
        push_comment(&mut text, "", header);
        text.push_str("(\n");
        Self {
            text,
            errors: ConfigErrors::default(),
        }
    }

    /// One field: its doc as comment lines, then `name: default,`, `default` written by `ron`.
    #[must_use]
    pub fn field<T: Serialize>(mut self, name: &str, doc: &str, default: &T) -> Self {
        match ron::to_string(default) {
            Ok(value) => {
                push_comment(&mut self.text, "    ", doc);
                self.text.push_str(&format!("    {name}: {value},\n"));
            }
            Err(e) => self.errors.push(ConfigError {
                field: name.to_owned(),
                origin: ConfigOrigin::Default,
                message: format!("cannot write the default value: {e}"),
            }),
        }
        self
    }

    /// The template text, or the defaults `ron` could not write.
    pub fn finish(mut self) -> Result<String, ConfigErrors> {
        self.text.push_str(")\n");
        self.errors.into_result(self.text)
    }
}

fn push_comment(text: &mut String, indent: &str, comment: &str) {
    for line in comment.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            text.push_str(&format!("{indent}//\n"));
        } else {
            text.push_str(&format!("{indent}// {line}\n"));
        }
    }
}
