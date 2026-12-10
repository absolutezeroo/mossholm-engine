//! Where a key is written in a RON file, for the warnings of a recovered setting: serde does
//! not report the position of a value it read successfully, and `ron::Value` keeps none.

use game_content::config::TextPosition;

/// The position of the key `path` (`["grass", "radius"]`: the field `radius` of the struct
/// written as the value of the top-level field `grass`) in `text`, a RON struct: the first
/// character of the key. Comments, strings and characters are skipped; a key is an
/// identifier followed by a single `:` at the nesting depth of its place in `path`. `None`
/// when it is not found (a lookup for a warning only, never an error).
pub fn key_position(text: &str, path: &[&str]) -> Option<TextPosition> {
    let mut cursor = Cursor::new(text);
    // Brackets open: 1 inside the top-level struct.
    let mut depth = 0_usize;
    // Elements of `path` found so far, each inside the value of the previous one.
    let mut matched = 0_usize;
    // Whether the brackets of the last matched key's value were entered.
    let mut entered = false;
    while let Some(c) = cursor.at(0) {
        match c {
            '/' if cursor.at(1) == Some('/') => {
                while cursor.at(0).is_some_and(|c| c != '\n') {
                    cursor.bump();
                }
            }
            '/' if cursor.at(1) == Some('*') => cursor.skip_block_comment(),
            '"' | '\'' => cursor.skip_quoted(c),
            '(' | '[' | '{' => {
                cursor.bump();
                depth += 1;
                if matched > 0 && depth == matched + 1 {
                    entered = true;
                }
            }
            ')' | ']' | '}' => {
                cursor.bump();
                depth = depth.saturating_sub(1);
                // The value of the last matched key closed without the next key.
                if matched > 0 && entered && depth <= matched {
                    return None;
                }
            }
            ',' => {
                cursor.bump();
                // The last matched key's value was not a struct.
                if matched > 0 && !entered && depth == matched {
                    return None;
                }
            }
            c if c.is_alphabetic() || c == '_' => {
                let start = cursor.position();
                let word = cursor.word();
                cursor.skip_whitespace();
                let is_key = cursor.at(0) == Some(':') && cursor.at(1) != Some(':');
                if is_key && depth == matched + 1 && path.get(matched) == Some(&word.as_str()) {
                    matched += 1;
                    entered = false;
                    if matched == path.len() {
                        return Some(start);
                    }
                }
            }
            c if c.is_alphanumeric() => {
                // A number (`1e5`, `0x1F`): never a key.
                cursor.word();
            }
            _ => cursor.bump(),
        }
    }
    None
}

/// Characters of the text with the 1-based line and column of the next one.
struct Cursor {
    chars: Vec<char>,
    next: usize,
    line: usize,
    column: usize,
}

impl Cursor {
    fn new(text: &str) -> Self {
        Self {
            chars: text.chars().collect(),
            next: 0,
            line: 1,
            column: 1,
        }
    }

    /// The character `ahead` places after the next one.
    fn at(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.next + ahead).copied()
    }

    fn position(&self) -> TextPosition {
        TextPosition {
            line: self.line,
            column: self.column,
        }
    }

    fn bump(&mut self) {
        if let Some(c) = self.at(0) {
            self.next += 1;
            if c == '\n' {
                self.line += 1;
                self.column = 1;
            } else {
                self.column += 1;
            }
        }
    }

    /// An identifier or a number: letters, digits and `_`.
    fn word(&mut self) -> String {
        let mut word = String::new();
        while let Some(c) = self.at(0).filter(|&c| c.is_alphanumeric() || c == '_') {
            word.push(c);
            self.bump();
        }
        word
    }

    fn skip_whitespace(&mut self) {
        while self.at(0).is_some_and(char::is_whitespace) {
            self.bump();
        }
    }

    /// `/* ... */`, nested ones included (RON allows them).
    fn skip_block_comment(&mut self) {
        let mut level = 0_usize;
        while let Some(c) = self.at(0) {
            if c == '/' && self.at(1) == Some('*') {
                level += 1;
                self.bump();
            } else if c == '*' && self.at(1) == Some('/') {
                level = level.saturating_sub(1);
                self.bump();
                if level == 0 {
                    self.bump();
                    return;
                }
            }
            self.bump();
        }
    }

    /// A string or a character from its opening `quote`, backslash escapes included.
    fn skip_quoted(&mut self, quote: char) {
        self.bump();
        while let Some(c) = self.at(0) {
            self.bump();
            if c == '\\' {
                self.bump();
            } else if c == quote {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: usize, column: usize) -> Option<TextPosition> {
        Some(TextPosition { line, column })
    }

    const TEXT: &str = "// radius: in a comment\n(\n    version: 1,\n    name: \"radius: in a string\",\n    /* grass: ( radius: 1 ) */\n    debug: (\n        radius: 2,\n    ),\n    grass: (\n        enabled: true,\n        radius: 64.0,\n    ),\n    radius: 3,\n)\n";

    #[test]
    fn keys_are_found_in_their_section_only() {
        assert_eq!(key_position(TEXT, &["version"]), at(3, 5));
        assert_eq!(key_position(TEXT, &["grass"]), at(9, 5));
        assert_eq!(key_position(TEXT, &["grass", "radius"]), at(11, 9));
        assert_eq!(key_position(TEXT, &["debug", "radius"]), at(7, 9));
        // Not the nested ones, not the comment, not the string.
        assert_eq!(key_position(TEXT, &["radius"]), at(13, 5));
    }

    #[test]
    fn a_missing_key_is_none() {
        assert_eq!(key_position(TEXT, &["grass", "hysteresis"]), None);
        assert_eq!(key_position(TEXT, &["meshing"]), None);
        assert_eq!(key_position(TEXT, &["version", "major"]), None);
        assert_eq!(key_position("", &["version"]), None);
        assert_eq!(key_position("(oops", &["oops"]), None);
    }
}
