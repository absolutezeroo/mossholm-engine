//! What the pack reference reads of one Rust file, by a text scan (xtask stays dependency-free, so no
//! `syn`): the types that are read from RON, their fields, what serde calls them, and their docs.
//!
//! Whatever serde is told that this scan does not know is an error, never a guess: the reference would
//! say something the game does not do.

use std::collections::BTreeSet;

use crate::Result;

/// A piece of Rust source. Ordinary comments are dropped, docs are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Doc(String),
    Word(String),
    Text(String),
    Sign(char),
}

/// A type read from RON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Type {
    pub name: String,
    pub doc: String,
    pub shape: Shape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    Struct(Vec<Field>),
    /// Written as the one value it holds.
    Wrapper(String),
    Enum {
        variants: Vec<Variant>,
        /// Written as what a variant holds, its name left out.
        untagged: bool,
    },
    /// It has a reader of its own: its docs say how it is written.
    ByHand,
}

impl Shape {
    /// A type that holds itself says `Self`: it is `name`.
    fn name_itself(&mut self, name: &str) {
        let rename = |value: &mut String| *value = value.replace("Self", name);
        match self {
            Self::Struct(fields) => fields.iter_mut().for_each(|field| rename(&mut field.value)),
            Self::Enum { variants, .. } => {
                for variant in variants {
                    let fields = variant.fields.iter_mut().map(|field| &mut field.value);
                    fields.chain(&mut variant.values).for_each(rename);
                }
            }
            Self::Wrapper(_) | Self::ByHand => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    pub name: String,
    /// Its other name, when it has one.
    pub alias: Option<String>,
    pub doc: String,
    pub fields: Vec<Field>,
    /// What it holds without a name, `name(value)`.
    pub values: Vec<String>,
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    /// Its other name, when it has one.
    pub alias: Option<String>,
    pub doc: String,
    /// The Rust type, without spaces.
    pub value: String,
    pub needed: Needed,
    /// The function that reads it, when the type alone does not say what is written.
    pub reader: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Needed {
    Yes,
    /// It may be left out; what it is then, when that is one short value.
    No(Option<String>),
}

/// What serde is told of a type, a variant or a field.
#[derive(Debug, Default)]
struct Attributes {
    doc: String,
    deserialize: bool,
    test_only: bool,
    is_default: bool,
    skip: bool,
    snake_case: bool,
    transparent: bool,
    untagged: bool,
    rename: Option<String>,
    alias: Option<String>,
    default: Option<Option<String>>,
    reader: Option<String>,
}

/// The types read from RON in `text`; `by_hand`: those with a reader of their own, wherever it is
/// ([`readers_by_hand`]).
pub fn parse(text: &str, by_hand: &BTreeSet<String>) -> Result<Vec<Type>> {
    let tokens = lex(text);
    let mut types = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let (attributes, next) = attributes(&tokens, at)?;
        at = skip_visibility(&tokens, next);
        if attributes.test_only {
            at = item_end(&tokens, at);
            continue;
        }
        let (Some(Token::Word(kind)), Some(Token::Word(name))) =
            (tokens.get(at), tokens.get(at + 1))
        else {
            at += 1;
            continue;
        };
        if !matches!(kind.as_str(), "struct" | "enum") {
            at += 1;
            continue;
        }
        let hand = by_hand.contains(name);
        if attributes.deserialize || hand {
            let mut shape = if hand {
                Shape::ByHand
            } else {
                shape(&tokens, at, kind == "enum", &attributes, text)
                    .map_err(|e| format!("{name}: {e}"))?
            };
            shape.name_itself(name);
            types.push(Type {
                name: name.clone(),
                doc: attributes.doc,
                shape,
            });
        }
        at = item_end(&tokens, at);
    }
    Ok(types)
}

fn shape(
    tokens: &[Token],
    at: usize,
    is_enum: bool,
    attributes: &Attributes,
    text: &str,
) -> Result<Shape> {
    let mut open = at + 2;
    if sign(tokens, open, '<') {
        open = closing(tokens, open) + 1;
    }
    let close = closing(tokens, open);
    if is_enum {
        return Ok(Shape::Enum {
            variants: variants(tokens, open + 1, close, attributes.snake_case, text)?,
            untagged: attributes.untagged,
        });
    }
    if sign(tokens, open, '(') {
        let values = values(tokens, open + 1, close)?;
        return match <[String; 1]>::try_from(values) {
            Ok([value]) => Ok(Shape::Wrapper(value)),
            Err(_) => Err("a tuple struct of several values is not handled".to_owned()),
        };
    }
    if attributes.transparent {
        return Err("a transparent struct with a named field is not handled".to_owned());
    }
    let mut fields = fields(tokens, open + 1, close, text)?;
    if attributes.default.is_some() {
        for field in &mut fields {
            if field.needed == Needed::Yes {
                field.needed = Needed::No(None);
            }
        }
    }
    Ok(Shape::Struct(fields))
}

fn variants(
    tokens: &[Token],
    mut at: usize,
    end: usize,
    snake: bool,
    text: &str,
) -> Result<Vec<Variant>> {
    let mut variants = Vec::new();
    while at < end {
        let (attributes, next) = attributes(tokens, at)?;
        let Some(Token::Word(name)) = tokens.get(next) else {
            return Err(format!("a variant was expected at token {next}"));
        };
        at = next + 1;
        let mut variant = Variant {
            name: attributes.rename.unwrap_or_else(|| {
                if snake {
                    snake_case(name)
                } else {
                    name.clone()
                }
            }),
            alias: attributes.alias,
            doc: attributes.doc,
            fields: Vec::new(),
            values: Vec::new(),
            default: attributes.is_default,
        };
        if sign(tokens, at, '{') {
            let close = closing(tokens, at);
            variant.fields = fields(tokens, at + 1, close, text)?;
            at = close + 1;
        } else if sign(tokens, at, '(') {
            let close = closing(tokens, at);
            variant.values = values(tokens, at + 1, close)?;
            at = close + 1;
        }
        while at < end && !sign(tokens, at, ',') {
            at += 1;
        }
        at += 1;
        if !attributes.skip {
            variants.push(variant);
        }
    }
    Ok(variants)
}

fn fields(tokens: &[Token], mut at: usize, end: usize, text: &str) -> Result<Vec<Field>> {
    let mut fields = Vec::new();
    while at < end {
        // `$(…)*`: what a macro repeats has its names elsewhere. The type's docs say what they are.
        if sign(tokens, at, '$') {
            at = closing(tokens, at + 1) + 2;
            continue;
        }
        let (attributes, next) = attributes(tokens, at)?;
        let next = skip_visibility(tokens, next);
        let Some(Token::Word(name)) = tokens.get(next) else {
            return Err(format!("a field was expected at token {next}"));
        };
        let from = next + 2;
        let to = value_end(tokens, from, end);
        at = to + 1;
        if attributes.skip {
            continue;
        }
        let value = written(&tokens[from..to]);
        let needed = match attributes.default {
            Some(Some(function)) => Needed::No(returned(text, &function)),
            Some(None) => Needed::No(None),
            // serde reads an optional field left out as none, unless a function reads it.
            None if value.starts_with("Option<") && attributes.reader.is_none() => Needed::No(None),
            None => Needed::Yes,
        };
        fields.push(Field {
            name: attributes.rename.unwrap_or_else(|| name.clone()),
            alias: attributes.alias,
            doc: attributes.doc,
            value,
            needed,
            reader: attributes.reader,
        });
    }
    Ok(fields)
}

/// The types between two parentheses.
fn values(tokens: &[Token], mut at: usize, end: usize) -> Result<Vec<String>> {
    let mut values = Vec::new();
    while at < end {
        let (_, next) = attributes(tokens, at)?;
        let from = skip_visibility(tokens, next);
        let to = value_end(tokens, from, end);
        values.push(written(&tokens[from..to]));
        at = to + 1;
    }
    Ok(values)
}

/// The docs and attributes at `at`, and where they end.
fn attributes(tokens: &[Token], mut at: usize) -> Result<(Attributes, usize)> {
    let mut found = Attributes::default();
    loop {
        match tokens.get(at) {
            Some(Token::Doc(line)) => {
                if !found.doc.is_empty() {
                    found.doc.push('\n');
                }
                found.doc.push_str(line);
                at += 1;
            }
            Some(Token::Sign('#')) if sign(tokens, at + 1, '[') => {
                let close = closing(tokens, at + 1);
                let inner = &tokens[at + 2..close];
                match inner.first() {
                    Some(Token::Word(word)) if word == "derive" => {
                        found.deserialize |= inner.contains(&Token::Word("Deserialize".to_owned()));
                    }
                    Some(Token::Word(word)) if word == "serde" => serde(inner, &mut found)?,
                    Some(Token::Word(word)) if word == "default" => found.is_default = true,
                    Some(Token::Word(word)) if word == "cfg" => {
                        found.test_only |= written(inner) == "cfg(test)";
                    }
                    _ => {}
                }
                at = close + 1;
            }
            _ => return Ok((found, at)),
        }
    }
}

/// `serde(a, b = "c")`.
fn serde(tokens: &[Token], found: &mut Attributes) -> Result<()> {
    let mut at = 2;
    while let Some(Token::Word(key)) = tokens.get(at) {
        let value = match (tokens.get(at + 1), tokens.get(at + 2)) {
            (Some(Token::Sign('=')), Some(Token::Text(value))) => {
                at += 2;
                Some(value.clone())
            }
            _ => None,
        };
        at += 2;
        match (key.as_str(), value) {
            ("deny_unknown_fields" | "borrow", None) => {}
            ("default", value) => found.default = Some(value),
            ("rename", Some(name)) => found.rename = Some(name),
            ("alias", Some(name)) if found.alias.is_none() => found.alias = Some(name),
            ("rename_all", Some(case)) if case == "snake_case" => found.snake_case = true,
            ("deserialize_with", Some(function)) => found.reader = Some(function),
            ("skip" | "skip_deserializing", None) => found.skip = true,
            ("transparent", None) => found.transparent = true,
            ("untagged", None) => found.untagged = true,
            // Only for what is written.
            ("skip_serializing", None) | ("skip_serializing_if" | "serialize_with", Some(_)) => {}
            (key, value) => return Err(format!("serde's `{key}` {value:?} is not handled")),
        }
    }
    Ok(())
}

/// What the function `name` of `text` returns, when its body is one short expression.
fn returned(text: &str, name: &str) -> Option<String> {
    let name = name.rsplit("::").next()?;
    let body = text.split_once(&format!("fn {name}() -> "))?.1;
    let body = body.split_once('{')?.1.split_once('}')?.0.trim();
    (body.len() <= 30 && !body.contains(['\n', ';', '('])).then(|| body.to_owned())
}

/// The types with an `impl Deserialize for` them in `text`.
pub fn readers_by_hand(text: &str) -> Vec<String> {
    let tokens = lex(text);
    let word = |at: usize| match tokens.get(at) {
        Some(Token::Word(word)) => Some(word.as_str()),
        _ => None,
    };
    let mut names = Vec::new();
    for at in 0..tokens.len() {
        if word(at) == Some("Deserialize") && sign(&tokens, at + 1, '<') {
            let after = closing(&tokens, at + 1) + 1;
            if let (Some("for"), Some(name)) = (word(after), word(after + 1)) {
                names.push(name.to_owned());
            }
        }
    }
    names
}

fn sign(tokens: &[Token], at: usize, sign: char) -> bool {
    tokens.get(at) == Some(&Token::Sign(sign))
}

/// Where what opens at `at` closes; the end of the file when it does not.
fn closing(tokens: &[Token], at: usize) -> usize {
    let (open, close) = match tokens.get(at) {
        Some(Token::Sign('(')) => ('(', ')'),
        Some(Token::Sign('[')) => ('[', ']'),
        Some(Token::Sign('<')) => ('<', '>'),
        Some(Token::Sign('{')) => ('{', '}'),
        _ => return at,
    };
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate().skip(at) {
        if *token == Token::Sign(open) {
            depth += 1;
        } else if *token == Token::Sign(close) {
            depth -= 1;
            if depth == 0 {
                return index;
            }
        }
    }
    tokens.len()
}

/// Where the type that starts at `at` ends: a comma outside every bracket, or `end`.
fn value_end(tokens: &[Token], mut at: usize, end: usize) -> usize {
    while at < end && !sign(tokens, at, ',') {
        at = closing(tokens, at) + 1;
    }
    at.min(end)
}

/// Past the item at `at`: its `;`, or the brace that closes it.
fn item_end(tokens: &[Token], mut at: usize) -> usize {
    while at < tokens.len() {
        if sign(tokens, at, ';') {
            return at + 1;
        }
        if sign(tokens, at, '{') {
            return closing(tokens, at) + 1;
        }
        // Not `<`: outside a type it compares.
        at = if sign(tokens, at, '(') || sign(tokens, at, '[') {
            closing(tokens, at) + 1
        } else {
            at + 1
        };
    }
    at
}

fn skip_visibility(tokens: &[Token], at: usize) -> usize {
    if tokens.get(at) != Some(&Token::Word("pub".to_owned())) {
        return at;
    }
    if sign(tokens, at + 1, '(') {
        closing(tokens, at + 1) + 1
    } else {
        at + 1
    }
}

/// The tokens side by side, without spaces.
fn written(tokens: &[Token]) -> String {
    tokens
        .iter()
        .map(|token| match token {
            Token::Doc(_) => String::new(),
            Token::Word(text) | Token::Text(text) => text.clone(),
            Token::Sign(sign) => sign.to_string(),
        })
        .collect()
}

/// `SomeName` as serde writes it: `some_name`.
fn snake_case(name: &str) -> String {
    let mut snake = String::new();
    for (index, letter) in name.char_indices() {
        if letter.is_uppercase() && index > 0 {
            snake.push('_');
        }
        snake.extend(letter.to_lowercase());
    }
    snake
}

fn lex(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        if let Some(comment) = rest.strip_prefix("//") {
            let (line, after) = comment.split_once('\n').unwrap_or((comment, ""));
            // `///`, not `////`.
            if let Some(doc) = line.strip_prefix('/').filter(|doc| !doc.starts_with('/')) {
                tokens.push(Token::Doc(doc.strip_prefix(' ').unwrap_or(doc).to_owned()));
            }
            rest = after;
        } else if let Some(comment) = rest.strip_prefix("/*") {
            rest = comment.split_once("*/").map_or("", |(_, after)| after);
        } else if let Some((string, after)) = raw_string(rest) {
            tokens.push(Token::Text(string.to_owned()));
            rest = after;
        } else if let Some(string) = rest.strip_prefix('"') {
            let end = string_end(string);
            tokens.push(Token::Text(string[..end].to_owned()));
            rest = string.get(end + 1..).unwrap_or("");
        } else if let Some(after) = rest.strip_prefix('\'') {
            rest = after_quote(after);
        } else if first.is_alphanumeric() || first == '_' {
            let end = rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(rest.len());
            tokens.push(Token::Word(rest[..end].to_owned()));
            rest = &rest[end..];
        } else {
            // An arrow closes no bracket.
            if let Some(after) = rest.strip_prefix("->").or_else(|| rest.strip_prefix("=>")) {
                rest = after;
                continue;
            }
            if !first.is_whitespace() {
                tokens.push(Token::Sign(first));
            }
            rest = &rest[first.len_utf8()..];
        }
    }
    tokens
}

/// `r"..."` or `r#"..."#` at the start of `text`: what it holds, and what follows.
fn raw_string(text: &str) -> Option<(&str, &str)> {
    let after = text.strip_prefix('r')?;
    let hashes = after.len() - after.trim_start_matches('#').len();
    let inner = after[hashes..].strip_prefix('"')?;
    inner.split_once(&format!("\"{}", "#".repeat(hashes)))
}

/// Where a string ends, its opening quote taken.
fn string_end(text: &str) -> usize {
    let mut escaped = false;
    for (index, letter) in text.char_indices() {
        match letter {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return index,
            _ => {}
        }
    }
    text.len()
}

/// What follows a character or a lifetime, its quote taken. A lifetime leaves nothing: no type read
/// here is told apart by one.
fn after_quote(text: &str) -> &str {
    if let Some(escape) = text.strip_prefix('\\') {
        // The escaped character may be a quote.
        let past = escape.chars().next().map_or(0, char::len_utf8);
        return escape[past..]
            .split_once('\'')
            .map_or("", |(_, after)| after);
    }
    let first = text.chars().next().map_or(0, char::len_utf8);
    if let Some(after) = text[first..].strip_prefix('\'') {
        return after;
    }
    text.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests;
