//! What the report reads from one Rust file, by a text scan as the code map does (no `syn`: xtask has no
//! dependency): its functions, each with its length and the points where it may go one way or another,
//! the fields of its structs, and its constants that are a number.
//!
//! What a scan cannot read is said, never counted as nothing: a function written inside a macro, whose text is
//! not the code that runs, and a signature whose end is not found.

use std::hash::{DefaultHasher, Hash, Hasher};

use crate::codemap::source::{block_comment_end, quote_end, raw_string_end, string_end};

/// Changes when the same text would be read otherwise: two reports are compared only at the same one.
pub const VERSION: u32 = 5;

/// Words that are no operand and no macro's name: `return !(a)` calls nothing.
const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "dyn", "else", "enum", "extern", "for",
    "if", "impl", "in", "let", "loop", "match", "move", "mut", "ref", "return", "static", "unsafe",
    "where", "while", "yield",
];

/// Macros whose text is plain items, with no name made up: read as the rest of the file.
const PLAIN_MACROS: &[&str] = &["proptest"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    /// What it is written in, from the file down: inline modules, `impl` and `trait` headers, functions.
    pub inside: Vec<String>,
    pub name: String,
    /// From its signature to its closing brace, comments and blank lines included.
    pub first: usize,
    pub last: usize,
    /// One number per line that holds code: the same lines have the same numbers.
    pub code: Vec<u64>,
    /// The words of its body, marks included.
    pub words: Vec<Word>,
    /// The same for two functions that differ by their name, their comments and their layout alone.
    pub body: u64,
    /// `if`, `while`, `for`, match arms, `&&`, `||` and `?`, but for those in a macro's arguments. A count of
    /// words: it says nothing of how hard the code is to follow.
    pub branches: usize,
    /// How many `if`, `else`, `while`, `for`, `loop` and `match` its deepest line is in.
    pub depth: usize,
    /// Under `#[cfg(test)]`, or a test.
    pub for_tests: bool,
    /// A test itself.
    pub test: bool,
}

/// A word or a mark of the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    /// The same for the same text.
    pub code: u64,
    pub line: usize,
    /// A `;`, which ends a statement.
    pub ends: bool,
}

impl Function {
    pub fn lines(&self) -> usize {
        self.last - self.first + 1
    }

    /// Its name with what it is written in, in its file.
    pub fn within(&self) -> String {
        let steps = self.inside.iter().chain([&self.name]);
        steps.map(String::as_str).collect::<Vec<_>>().join("::")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Struct {
    pub inside: Vec<String>,
    pub name: String,
    pub first: usize,
    /// Its named fields.
    pub fields: usize,
    pub for_tests: bool,
}

/// A `const` whose value is written with a number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Constant {
    pub inside: Vec<String>,
    pub name: String,
    pub first: usize,
    /// Its value as it is written.
    pub value: String,
    pub for_tests: bool,
}

/// What could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown {
    pub line: usize,
    pub what: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Scan {
    pub functions: Vec<Function>,
    pub structs: Vec<Struct>,
    pub constants: Vec<Constant>,
    pub unknown: Vec<Unknown>,
}

pub fn scan(text: &str) -> Scan {
    let mut tokens = lex(text);
    close(&mut tokens);
    let mut reader = Reader {
        tokens: &tokens,
        found: Scan::default(),
    };
    reader.items(0..tokens.len(), &[], false);
    reader.found
}

#[derive(Debug)]
struct Token {
    text: String,
    first: usize,
    /// Another line than `first` for a literal of several.
    last: usize,
}

struct Reader<'a> {
    tokens: &'a [Token],
    found: Scan,
}

/// What follows the name of a function or of a struct.
enum Header {
    /// The place of the `{` that opens it.
    Opens(usize),
    /// The place of the `;` that ends it: a declaration.
    Ends(usize),
    Unread,
}

impl<'a> Reader<'a> {
    fn text(&self, at: usize) -> &'a str {
        self.tokens.get(at).map_or("", |token| token.text.as_str())
    }

    fn unread(&mut self, at: usize, what: String) {
        let line = self.tokens[at].first;
        self.found.unknown.push(Unknown { line, what });
    }

    /// The items of `range`, and those written inside them. In a body too: what is no item is passed over.
    fn items(&mut self, range: std::ops::Range<usize>, inside: &[String], for_tests: bool) {
        let mut at = range.start;
        // The item under way: where it starts, its attributes left out, and what they say of tests.
        let mut start = at;
        let (mut marked, mut test) = (false, false);
        while at < range.end {
            let word = self.text(at);
            let mut next = at + 1;
            let mut ends = matches!(word, ";" | "{" | "}");
            match word {
                "#" => {
                    let open = if self.text(at + 1) == "!" {
                        at + 2
                    } else {
                        at + 1
                    };
                    if self.text(open) == "[" {
                        let close = self.closing(open);
                        let said: String = (self.tokens[open + 1..close].iter())
                            .map(|token| token.text.as_str())
                            .collect();
                        test |= said == "test" || said.ends_with("::test");
                        marked |= test || said == "cfg(test)" || said.starts_with("cfg(all(test,");
                        next = close + 1;
                        start = next;
                    }
                }
                "mod" | "trait" | "impl" => match self.header(at + 1) {
                    Header::Opens(open) => {
                        let close = self.closing(open);
                        let mut deeper = inside.to_vec();
                        // An inline module is a step of a path, the others are named by their header.
                        let from = if word == "mod" { at + 1 } else { at };
                        deeper.push(self.joined(from..open));
                        self.items(open + 1..close, &deeper, for_tests || marked);
                        (next, ends) = (close + 1, true);
                    }
                    Header::Ends(_) => {}
                    // What it holds is read all the same, without its name.
                    Header::Unread => self.unread(at, format!("the header of `{word}`")),
                },
                "struct" if is_word(self.text(at + 1)) => {
                    if let Header::Opens(open) = self.header(at + 2) {
                        let close = self.closing(open);
                        let found = Struct {
                            inside: inside.to_vec(),
                            name: self.text(at + 1).to_owned(),
                            first: self.tokens[start].first,
                            fields: self.fields(open, close),
                            for_tests: for_tests || marked,
                        };
                        self.found.structs.push(found);
                        (next, ends) = (close + 1, true);
                    }
                }
                // Not `const _: () = assert!(..)`, which has no name to be known by.
                "const" if is_word(self.text(at + 1)) && self.text(at + 2) == ":" => {
                    let name = self.text(at + 1);
                    let value = self.number(at + 3..range.end).filter(|_| name != "_");
                    if let Some(value) = value {
                        let found = Constant {
                            inside: inside.to_vec(),
                            name: name.to_owned(),
                            first: self.tokens[start].first,
                            value,
                            for_tests: for_tests || marked,
                        };
                        // Its end is met further on, as that of any other item.
                        self.found.constants.push(found);
                    }
                }
                "fn" if is_word(self.text(at + 1)) => match self.header(at + 2) {
                    Header::Opens(open) => {
                        let close = self.closing(open);
                        let name = self.text(at + 1).to_owned();
                        let mut deeper = inside.to_vec();
                        deeper.push(name.clone());
                        let found = Function {
                            inside: inside.to_vec(),
                            name,
                            first: self.tokens[start].first,
                            last: self.tokens[close].last,
                            code: self.code(start..close + 1),
                            words: self.words(open..close + 1),
                            body: self.hash(at + 2..close + 1),
                            branches: self.branches(open + 1..close),
                            depth: self.depth(open + 1..close),
                            for_tests: for_tests || marked,
                            test,
                        };
                        self.found.functions.push(found);
                        self.items(open + 1..close, &deeper, for_tests || marked);
                        (next, ends) = (close + 1, true);
                    }
                    Header::Ends(end) => (next, ends) = (end + 1, true),
                    Header::Unread => {
                        self.unread(at, format!("the signature of `{}`", self.text(at + 1)));
                    }
                },
                _ => {
                    if let Some(open) = self.macro_call(at) {
                        let close = self.closing(open);
                        let written = (open..close)
                            .filter(|&k| {
                                self.text(k) == "fn" && !matches!(self.text(k + 1), "(" | "")
                            })
                            .count();
                        if PLAIN_MACROS.contains(&word) {
                            self.items(open + 1..close, inside, for_tests || marked);
                        } else if written > 0 {
                            self.unread(
                                at,
                                format!("functions inside the macro `{word}!`: {written}"),
                            );
                        }
                        next = close + 1;
                        ends = self.text(open) == "{";
                    }
                }
            }
            if ends {
                (start, marked, test) = (next, false, false);
            }
            at = next;
        }
    }

    /// The value of the constant whose type starts `range`, if a number is written in it.
    fn number(&self, range: std::ops::Range<usize>) -> Option<String> {
        let (mut at, mut value) = (range.start, None);
        while at < range.end {
            match self.text(at) {
                ";" => break,
                "=" if value.is_none() => value = Some(at + 1),
                // The `;` of `[u8; 4]` does not end it.
                "(" | "[" | "{" => at = self.closing(at),
                _ => {}
            }
            at += 1;
        }
        let value = value?..at;
        let is_number = |at: usize| self.text(at).starts_with(|c: char| c.is_ascii_digit());
        value.clone().any(is_number).then(|| self.joined(value))
    }

    /// The bracket that opens the arguments of the macro whose name is at `at`, if there is one.
    fn macro_call(&self, at: usize) -> Option<usize> {
        let name = self.text(at);
        if !is_word(name) || KEYWORDS.contains(&name) || self.text(at + 1) != "!" {
            return None;
        }
        // `macro_rules! name { ... }`
        let open = if is_word(self.text(at + 2)) {
            at + 3
        } else {
            at + 2
        };
        matches!(self.text(open), "(" | "[" | "{").then_some(open)
    }

    /// The bracket closing the one at `open`: there is one ([`close`]).
    fn closing(&self, open: usize) -> usize {
        let mut depth = 0_usize;
        for (at, token) in self.tokens.iter().enumerate().skip(open) {
            match token.text.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return at;
                    }
                }
                _ => {}
            }
        }
        self.tokens.len().saturating_sub(1)
    }

    /// Where the header that goes on at `from` ends.
    fn header(&self, from: usize) -> Header {
        // Brackets, with the braces inside them, then the `<` that types open: `->` is a token of its own.
        let (mut depth, mut angles) = (0_usize, 0_usize);
        for (at, token) in self.tokens.iter().enumerate().skip(from) {
            match token.text.as_str() {
                "(" | "[" => depth += 1,
                ")" | "]" if depth == 0 => return Header::Unread,
                ")" | "]" => depth -= 1,
                "{" if depth > 0 => depth += 1,
                "}" if depth > 0 => depth -= 1,
                _ if depth > 0 => {}
                "<" => angles += 1,
                ">" => angles = angles.saturating_sub(1),
                // A value given to a type, `Name<{ N }>`: not the body.
                "{" if angles > 0 && matches!(self.text(at - 1), "<" | ",") => depth += 1,
                "{" if angles > 0 => return Header::Unread,
                "{" => return Header::Opens(at),
                "}" => return Header::Unread,
                ";" if angles == 0 => return Header::Ends(at),
                _ => {}
            }
        }
        Header::Unread
    }

    /// The named fields of the struct written between these braces: one `:` each, outside its type.
    fn fields(&self, open: usize, close: usize) -> usize {
        let (mut depth, mut angles, mut fields) = (0_usize, 0_usize, 0);
        for token in &self.tokens[open + 1..close] {
            match token.text.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth = depth.saturating_sub(1),
                _ if depth > 0 => {}
                "<" => angles += 1,
                ">" => angles = angles.saturating_sub(1),
                ":" if angles == 0 => fields += 1,
                _ => {}
            }
        }
        fields
    }

    fn branches(&self, range: std::ops::Range<usize>) -> usize {
        let mut count = 0;
        let mut at = range.start;
        while at < range.end {
            // What a macro makes of its arguments is not known.
            if let Some(open) = self.macro_call(at) {
                at = self.closing(open) + 1;
                continue;
            }
            count += usize::from(match self.text(at) {
                "if" | "while" | "=>" => true,
                // Not `for<'a> Fn(&'a T)`.
                "for" => self.text(at + 1) != "<",
                // Not `?Sized`.
                "?" => self.text(at + 1) != "Sized",
                // Not `&&value` nor the closure `|| value`.
                "&&" | "||" => self.is_operand(at.wrapping_sub(1)),
                _ => false,
            });
            at += 1;
        }
        count
    }

    /// How deep the blocks of `range` that run or not, or many times, are in one another. An `else if` is no deeper
    /// than its `if`; closures, plain blocks and the values of a struct do not count.
    fn depth(&self, range: std::ops::Range<usize>) -> usize {
        /// What a bracket holds.
        #[derive(Default)]
        struct Inside {
            counted: bool,
            /// A word was read whose block is still to open.
            waits: bool,
            /// Between that word and its block, in a pattern: the braces are those of a value.
            pattern: bool,
        }
        let mut open = vec![Inside::default()];
        let (mut depth, mut deepest) = (0_usize, 0);
        let mut at = range.start;
        while at < range.end {
            if let Some(open) = self.macro_call(at) {
                at = self.closing(open) + 1;
                continue;
            }
            let Some(here) = open.last_mut() else {
                break;
            };
            match self.text(at) {
                "if" | "while" | "loop" | "match" => (here.waits, here.pattern) = (true, false),
                "for" if self.text(at + 1) != "<" => (here.waits, here.pattern) = (true, true),
                // Not that of a `let`.
                "else" if self.text(at.wrapping_sub(1)) == "}" => here.waits = true,
                "let" if here.waits => here.pattern = true,
                "=" | "in" => here.pattern = false,
                // The `if` of an arm opens nothing.
                "=>" | ";" => (here.waits, here.pattern) = (false, false),
                "(" | "[" => open.push(Inside::default()),
                "{" => {
                    let counted = here.waits && !here.pattern;
                    if counted {
                        here.waits = false;
                        depth += 1;
                        deepest = deepest.max(depth);
                    }
                    open.push(Inside {
                        counted,
                        ..Inside::default()
                    });
                }
                ")" | "]" | "}" => {
                    depth -= usize::from(open.pop().is_some_and(|closed| closed.counted));
                }
                _ => {}
            }
            at += 1;
        }
        deepest
    }

    /// Whether what ends at `at` is a value, which an operator may follow.
    fn is_operand(&self, at: usize) -> bool {
        let text = self.text(at);
        matches!(text, ")" | "]" | "}" | "?")
            || text.starts_with(|c: char| c == '"' || c == '\'' || c.is_ascii_digit())
            || (is_word(text) && !KEYWORDS.contains(&text))
    }

    fn joined(&self, range: std::ops::Range<usize>) -> String {
        let mut joined = String::new();
        let mut before = "";
        for word in range.map(|at| self.text(at)) {
            // As rustfmt has it, near enough to be read.
            let apart = is_named(word) && (is_named(before) || before == ">")
                || matches!(before, "," | ":" | "+" | "=" | "->")
                || matches!(word, "+" | "=" | "->");
            if apart {
                joined.push(' ');
            }
            joined.push_str(word);
            before = word;
        }
        joined
    }

    fn hash(&self, range: std::ops::Range<usize>) -> u64 {
        let mut hasher = DefaultHasher::new();
        for token in &self.tokens[range] {
            token.text.hash(&mut hasher);
        }
        hasher.finish()
    }

    fn words(&self, range: std::ops::Range<usize>) -> Vec<Word> {
        (self.tokens[range.clone()].iter().zip(range))
            .map(|(token, at)| Word {
                code: self.hash(at..at + 1),
                line: token.first,
                ends: token.text == ";",
            })
            .collect()
    }

    fn code(&self, range: std::ops::Range<usize>) -> Vec<u64> {
        let line = |line: &[Token]| {
            let mut hasher = DefaultHasher::new();
            for token in line {
                token.text.hash(&mut hasher);
            }
            hasher.finish()
        };
        (self.tokens[range].chunk_by(|a, b| a.first == b.first))
            .map(line)
            .collect()
    }
}

/// Closes at the end the brackets that a text cut short leaves open.
fn close(tokens: &mut Vec<Token>) {
    let open = tokens
        .iter()
        .fold(0_usize, |open, token| match token.text.as_str() {
            "(" | "[" | "{" => open + 1,
            ")" | "]" | "}" => open.saturating_sub(1),
            _ => open,
        });
    let line = tokens.last().map_or(1, |token| token.last);
    tokens.extend((0..open).map(|_| Token {
        text: "}".to_owned(),
        first: line,
        last: line,
    }));
}

/// A word or a lifetime.
fn is_named(text: &str) -> bool {
    is_word(text) || text.starts_with('\'')
}

fn is_word(text: &str) -> bool {
    text.starts_with(|c: char| c.is_alphabetic() || c == '_')
}

/// The tokens of `text`, comments left out: words, literals whole, and marks, those of two characters that mean
/// something else than their two halves kept together.
fn lex(text: &str) -> Vec<Token> {
    const PAIRS: &[&str] = &["::", "=>", "->", "&&", "||", "!=", "=="];
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let (mut at, mut line) = (0, 1);
    while let Some(&c) = chars.get(at) {
        let next = chars.get(at + 1).copied();
        let from = at;
        let word_end = |mut end: usize| {
            while (chars.get(end)).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
                end += 1;
            }
            end
        };
        let mut kept = true;
        if c.is_whitespace() {
            (at, kept) = (at + 1, false);
        } else if c == '/' && next == Some('/') {
            while chars.get(at).is_some_and(|&c| c != '\n') {
                at += 1;
            }
            kept = false;
        } else if c == '/' && next == Some('*') {
            (at, kept) = (block_comment_end(&chars, at), false);
        } else if c == '"' {
            at = string_end(&chars, at + 1);
        } else if c == '\'' {
            at = quote_end(&chars, at);
        } else if c.is_alphanumeric() || c == '_' {
            at = word_end(at);
            let word: String = chars[from..at].iter().collect();
            let after = chars.get(at).copied();
            match (word.as_str(), after) {
                // A raw string, or a raw name: `r#type`.
                ("r" | "br" | "cr", Some('"' | '#')) => {
                    at = raw_string_end(&chars, at).unwrap_or_else(|| word_end(at + 1));
                }
                ("b" | "c", Some('"')) => at = string_end(&chars, at + 1),
                ("b", Some('\'')) => at = quote_end(&chars, at),
                _ => {}
            }
        } else {
            let pair = next
                .is_some_and(|next| PAIRS.contains(&[c, next].iter().collect::<String>().as_str()));
            at += if pair { 2 } else { 1 };
        }
        // A literal that never closes may end past the text.
        at = at.min(chars.len());
        let read = &chars[from..at];
        let last = line + read.iter().filter(|&&c| c == '\n').count();
        if kept {
            tokens.push(Token {
                text: read.iter().collect(),
                first: line,
                last,
            });
        }
        line = last;
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each function: its whole name, its lines, its branches, and whether it is for tests.
    fn read(text: &str) -> Vec<(String, usize, usize, bool)> {
        let named = |function: &Function| {
            let mut path = function.inside.clone();
            path.push(function.name.clone());
            path.join(" > ")
        };
        (scan(text).functions.iter())
            .map(|found| (named(found), found.lines(), found.branches, found.for_tests))
            .collect()
    }

    fn one(
        name: &str,
        lines: usize,
        branches: usize,
        for_tests: bool,
    ) -> (String, usize, usize, bool) {
        (name.to_owned(), lines, branches, for_tests)
    }

    #[test]
    fn functions_are_named_by_what_they_are_written_in() {
        let text = "\
            fn a() {}\n\
            mod inner {\n\
                pub(crate) const fn b() -> u8 { 1 }\n\
            }\n\
            impl<T: Copy> Trait<T> for Thing<T> where T: Eq {\n\
                fn c(&self) {\n\
                    fn d() {}\n\
                }\n\
            }\n\
            trait Trait<T> {\n\
                fn declared(&self) -> [u8; 4];\n\
                fn e(&self) {}\n\
            }\n";
        let header = "impl<T: Copy> Trait<T> for Thing<T> where T: Eq";
        assert_eq!(
            read(text),
            [
                one("a", 1, 0, false),
                one("inner > b", 1, 0, false),
                one(&format!("{header} > c"), 3, 0, false),
                one(&format!("{header} > c > d"), 1, 0, false),
                one("trait Trait<T> > e", 1, 0, false),
            ]
        );
        assert!(scan(text).unknown.is_empty());
    }

    #[test]
    fn what_is_for_tests_is_told_from_the_rest() {
        let text = "\
            #[cfg(test)]\n\
            use a::b;\n\
            fn shipped() {}\n\
            #[cfg(test)]\n\
            fn helper() {}\n\
            #[cfg(test)]\n\
            mod tests {\n\
                fn other() {}\n\
                #[test]\n\
                #[expect(lint)]\n\
                fn case() {}\n\
            }\n";
        let found = scan(text).functions;
        let told: Vec<_> = (found.iter())
            .map(|found| (found.name.as_str(), found.for_tests, found.test))
            .collect();
        assert_eq!(
            told,
            [
                ("shipped", false, false),
                ("helper", true, false),
                ("other", true, false),
                ("case", true, true),
            ]
        );
        assert_eq!(found[3].first, 11, "the attributes are not counted");
    }

    #[test]
    fn a_branch_is_counted_where_the_code_may_go_two_ways() {
        let text = "\
            fn f<F>(g: F) -> Result<u8, E> where F: for<'a> Fn(&'a u8) -> bool {\n\
                let or = || true;\n\
                let double = &&1;\n\
                if a && (b || !c) { return Err(x)?; }\n\
                for x in y { while z {} }\n\
                assert!(p && q, \"if {} || {}\", 1, 2); // if so\n\
                match m { A if n => 1, _ => 2 }\n\
            }\n";
        // `if`, `&&`, `||`, `?`, `for`, `while`, the guard and the two arms.
        assert_eq!(read(text), [one("f", 8, 9, false)]);
    }

    #[test]
    fn blocks_are_counted_as_deep_as_they_are() {
        let deep = |body: &str| scan(&format!("fn f() {{ {body} }}")).functions[0].depth;
        for (body, depth) in [
            ("a(); { b(); }", 0),
            ("if a { b(); }", 1),
            ("if a { b(); } else if c { d(); } else { e(); }", 1),
            ("if a { b(); } else { if c { d(); } }", 2),
            ("for x in y { while z { loop { match m { A => {} } } } }", 4),
            ("match m { A if n => { b(); } B => { if c {} } }", 2),
            // What is in a condition is over before its block opens.
            ("if x.any(|y| { y.z }) { a(); }", 1),
            ("if x.any(|y| { if y {} true }) { a(); }", 1),
            // Braces that are values.
            ("if let P { x, .. } = p && let Q { y } = q { if x {} }", 2),
            ("for P { x } in all { a(P { x }); }", 1),
            ("let Some(x) = y else { if z {} return; };", 1),
            ("let x = if a { P { y } } else { b };", 1),
            // After what is no loop.
            ("impl A for B {} if c { d(); }", 1),
            ("let f: Box<dyn for<'a> Fn(&'a u8)> = g; { h(); }", 0),
            ("vec![if a { if b {} }]; c();", 0),
        ] {
            assert_eq!(deep(body), depth, "{body}");
        }
    }

    /// Comments and layout change how long a function is, and nothing else that is read of it.
    #[test]
    fn a_comment_adds_lines_and_no_code() {
        let [short, long] = [
            "fn f() { if a { b(); } }",
            "fn f() {\n // why\n\n if a { b(); }\n /* if */ }",
        ]
        .map(|text| scan(text).functions.remove(0));
        assert_eq!((short.lines(), long.lines()), (1, 5));
        assert_eq!((short.branches, long.branches), (1, 1));
        assert_eq!(short.body, long.body);
        let renamed = scan("fn g() { if a { b(); } }").functions.remove(0);
        assert_eq!(short.body, renamed.body);
        let other = scan("fn f() { if a { c(); } }").functions.remove(0);
        assert_ne!(short.body, other.body);
    }

    #[test]
    fn the_named_fields_of_a_struct_are_counted() {
        let text = "\
            struct Unit;\n\
            struct Pair(u8, u8);\n\
            pub struct Wide<'a, T: Copy = u8> {\n\
                #[serde(with = \"a::b\")]\n\
                pub a: BTreeMap<String, Vec<T>>,\n\
                b: &'a dyn Fn(u8) -> Option<u8>,\n\
                c: [u8; { 1 + 1 }],\n\
            }\n";
        let found = scan(text).structs;
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].name.as_str(), found[0].fields), ("Wide", 3));
    }

    #[test]
    fn the_constants_that_are_a_number_are_read() {
        let text = "\
            const FAR: f32 = 8.0;\n\
            /// Ten seconds.\n\
            pub(super) const LONG: u64 = 10 * TICK_HZ as u64;\n\
            const NAMES: [&str; 2] = [\"a\", \"b\"];\n\
            const OTHER: f32 = FAR;\n\
            const fn of(a: u8) -> u8 { 1 }\n\
            const _: () = assert!(FAR < 9.0);\n\
            impl<const N: usize> Of<N> { const NEAR: [u8; 2] = [1, 2]; }\n\
            #[cfg(test)]\n\
            const TESTED: u8 = 3;\n";
        let found: Vec<_> = (scan(text).constants.iter())
            .map(|found| (found.name.clone(), found.value.clone(), found.for_tests))
            .collect();
        let one =
            |name: &str, value: &str, for_tests| (name.to_owned(), value.to_owned(), for_tests);
        assert_eq!(
            found,
            [
                one("FAR", "8.0", false),
                one("LONG", "10*TICK_HZ as u64", false),
                one("NEAR", "[1, 2]", false),
                one("TESTED", "3", true),
            ]
        );
    }

    /// They are said, and the rest of the file is read all the same.
    #[test]
    fn what_cannot_be_read_is_unknown() {
        let text = "\
            macro_rules! make { ($name:ident) => { fn $name() {} }; }\n\
            table! { fn a() {} fn b() {} }\n\
            fn odd() -> Of<N = { 1 }> { 1 }\n\
            fn after() { let r#type = r#\"fn no() {\"#; let c = '{'; let l: &'static str = \"}\"; }\n";
        let found = scan(text);
        let unknown: Vec<_> = (found.unknown.iter())
            .map(|unknown| (unknown.line, unknown.what.as_str()))
            .collect();
        assert_eq!(
            unknown,
            [
                (1, "functions inside the macro `macro_rules!`: 1"),
                (2, "functions inside the macro `table!`: 2"),
                (3, "the signature of `odd`"),
            ]
        );
        assert_eq!(read(text), [one("after", 1, 0, false)]);
    }

    /// A value given to a type is no body, and a test written inside `proptest!` is one like another.
    #[test]
    fn what_only_looks_hard_is_read() {
        let text = "\
            fn f(a: [u8; { N }]) -> List<u8, { a::N }> {\n\
                if x {}\n\
            }\n\
            proptest! {\n\
                #![proptest_config(few())]\n\
                #[test]\n\
                fn g(a in 0..5) { if a {} }\n\
            }\n";
        assert_eq!(read(text), [one("f", 3, 1, false), one("g", 1, 1, true)]);
        assert!(scan(text).unknown.is_empty());
    }

    #[test]
    fn a_literal_of_several_lines_counts_in_the_length() {
        assert_eq!(
            read("fn f() -> &str {\n\"a\nb\nc\"\n}\n"),
            [one("f", 5, 0, false)]
        );
        // Cut in the middle: read to its end, without a panic.
        for text in [
            "fn f() { \"",
            "fn f(",
            "fn",
            "impl X {",
            "#[",
            "'\\",
            "r#\"a",
            "struct S {",
        ] {
            scan(text);
        }
    }
}
