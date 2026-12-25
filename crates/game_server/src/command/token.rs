//! Cutting a command line into tokens with their byte spans: words separated by whitespace,
//! or `"quoted text"` in which `\"` and `\\` stand for `"` and `\`. Lazy ([`Tokens`]): the
//! parser takes only the tokens its command needs, so a `Rest` argument (the rest of the line
//! as typed) is never cut into tokens, whatever quotes or number of words it holds.

use super::{CommandError, CommandErrorKind, Span, error};

/// The most tokens a line may have: bounds the parser's work whatever the line.
pub const MAX_TOKENS: usize = 64;

/// One word or quoted text, unescaped, with its span in the line (quotes included).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub text: String,
    pub span: Span,
}

/// The tokens of a line, one at a time.
pub struct Tokens<'a> {
    line: &'a str,
    position: usize,
    taken: usize,
}

impl<'a> Tokens<'a> {
    /// The tokens of `line`, refused past `max_bytes` before anything else.
    pub fn new(line: &'a str, max_bytes: usize) -> Result<Self, CommandError> {
        if line.len() > max_bytes {
            let start = line.floor_char_boundary(max_bytes);
            return Err(error(
                CommandErrorKind::TooLong { max: max_bytes },
                Span::new(start, line.len()),
            ));
        }
        Ok(Self {
            line,
            position: 0,
            taken: 0,
        })
    }

    /// Where the next token starts, past whitespace; `None` at the end of the line.
    pub fn next_start(&mut self) -> Option<usize> {
        let rest = self.line.get(self.position..)?;
        let skipped = rest.len() - rest.trim_start().len();
        self.position += skipped;
        (self.position < self.line.len()).then_some(self.position)
    }

    /// The rest of the line from the next token on, as typed (trailing whitespace dropped),
    /// and the end of the line reached; `None` when nothing is left.
    pub fn rest(&mut self) -> Option<(&'a str, Span)> {
        let start = self.next_start()?;
        let text = self.line.get(start..)?.trim_end();
        self.position = self.line.len();
        Some((text, Span::new(start, start + text.len())))
    }

    /// The next token, `None` at the end of the line, or why it is not one.
    pub fn next_token(&mut self) -> Option<Result<Token, CommandError>> {
        let start = self.next_start()?;
        if self.taken == MAX_TOKENS {
            return Some(Err(error(
                CommandErrorKind::TooManyTokens,
                Span::new(start, self.line.len()),
            )));
        }
        self.taken += 1;
        let rest = self.line.get(start..)?;
        let mut text = String::new();
        let mut chars = rest.char_indices().peekable();
        let end = if rest.starts_with('"') {
            chars.next();
            loop {
                match chars.next() {
                    None => {
                        self.position = self.line.len();
                        return Some(Err(error(
                            CommandErrorKind::UnterminatedQuote,
                            Span::new(start, self.line.len()),
                        )));
                    }
                    Some((at, '"')) => break start + at + 1,
                    Some((_, '\\')) => match chars.peek() {
                        Some(&(_, escaped @ ('"' | '\\'))) => {
                            text.push(escaped);
                            chars.next();
                        }
                        _ => text.push('\\'),
                    },
                    Some((_, other)) => text.push(other),
                }
            }
        } else {
            let mut end = start;
            for (at, c) in chars {
                if c.is_whitespace() {
                    break;
                }
                text.push(c);
                end = start + at + c.len_utf8();
            }
            end
        };
        self.position = end;
        Some(Ok(Token {
            text,
            span: Span::new(start, end),
        }))
    }
}

/// Every token of `line` (bounded as [`Tokens`]).
#[cfg(test)]
pub fn tokenize(line: &str, max_bytes: usize) -> Result<Vec<Token>, CommandError> {
    let mut tokens = Tokens::new(line, max_bytes)?;
    let mut all = Vec::new();
    while let Some(token) = tokens.next_token() {
        all.push(token?);
    }
    Ok(all)
}
