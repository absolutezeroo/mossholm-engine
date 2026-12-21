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
/// Values written by [`field`](Self::field) are uncommented, so the file parses back to the
/// defaults; each type has a test that checks it. A file the game writes back (the client's
/// `client.ron`) uses [`optional_field`](Self::optional_field) instead: only the values set
/// are written, the others are shown as commented defaults, so a later change of a code
/// default still reaches the player. [`section`](Self::section) opens a nested struct:
///
/// ```
/// # use game_content::config::Template;
/// let text = Template::new("Toy client settings.")
///     .section("cards", "Billboard cards.")
///     .optional_field("radius", "Blocks.", Some(&64.0_f32), &48.0)
///     .optional_field("enabled", "", None, &true)
///     .end_section()
///     .finish()
///     .unwrap();
/// assert_eq!(
///     text,
///     "// Toy client settings.\n(\n    // Billboard cards.\n    cards: (\n        // Blocks.\n        radius: 64.0,\n        // enabled: true,\n    ),\n)\n"
/// );
/// ```
#[derive(Debug)]
pub struct Template {
    text: String,
    errors: ConfigErrors,
    /// Sections open (0: fields of the top-level struct).
    depth: usize,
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
            depth: 0,
        }
    }

    /// One field: its doc as comment lines, then `name: default,`, `default` written by `ron`.
    #[must_use]
    pub fn field<T: Serialize>(self, name: &str, doc: &str, default: &T) -> Self {
        self.entry(name, doc, default, false)
    }

    /// One field of a file the game rewrites: its doc as comment lines, then `name: value,`
    /// when `value` is set, else `// name: default,` (a commented default: reading the file
    /// back leaves the field unset).
    #[must_use]
    pub fn optional_field<T: Serialize>(
        self,
        name: &str,
        doc: &str,
        value: Option<&T>,
        default: &T,
    ) -> Self {
        match value {
            Some(value) => self.entry(name, doc, value, false),
            None => self.entry(name, doc, default, true),
        }
    }

    /// Opens the nested struct `name: (`, its doc as comment lines above; the next fields go
    /// inside it until [`end_section`](Self::end_section). A section whose fields are all
    /// commented reads back as `()`, every field unset.
    #[must_use]
    pub fn section(mut self, name: &str, doc: &str) -> Self {
        let indent = self.indent();
        push_comment(&mut self.text, &indent, doc);
        self.text.push_str(&format!("{indent}{name}: (\n"));
        self.depth += 1;
        self
    }

    /// Closes the innermost [`section`](Self::section).
    #[must_use]
    pub fn end_section(mut self) -> Self {
        if self.depth == 0 {
            self.errors.push(ConfigError {
                field: String::new(),
                origin: ConfigOrigin::Default,
                message: "end_section without an open section".to_owned(),
            });
            return self;
        }
        self.depth -= 1;
        let indent = self.indent();
        self.text.push_str(&format!("{indent}),\n"));
        self
    }

    /// The template text, or the defaults `ron` could not write.
    pub fn finish(mut self) -> Result<String, ConfigErrors> {
        if self.depth != 0 {
            self.errors.push(ConfigError {
                field: String::new(),
                origin: ConfigOrigin::Default,
                message: format!("{} section(s) left open", self.depth),
            });
        }
        self.text.push_str(")\n");
        self.errors.into_result(self.text)
    }

    /// Indentation of the fields at the current depth.
    fn indent(&self) -> String {
        "    ".repeat(self.depth + 1)
    }

    fn entry<T: Serialize>(mut self, name: &str, doc: &str, value: &T, commented: bool) -> Self {
        match ron::to_string(value) {
            Ok(value) => {
                let indent = self.indent();
                push_comment(&mut self.text, &indent, doc);
                let comment = if commented { "// " } else { "" };
                self.text
                    .push_str(&format!("{indent}{comment}{name}: {value},\n"));
            }
            Err(e) => self.errors.push(ConfigError {
                field: name.to_owned(),
                origin: ConfigOrigin::Default,
                message: format!("cannot write the value: {e}"),
            }),
        }
        self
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
