//! What the code map reads from one Rust file, by a text scan (xtask stays dependency-free, so
//! no `syn`): the first sentence of its `//!` doc, the child modules it declares, its `use`
//! statements and the module paths it names inline (`crate::a::b`, `super::x`, `other::y`).
//!
//! Comments and string literals are dropped first, so a path in a doc comment or a message is
//! not a dependency. Anything after `#[cfg(test)]` up to the end of its item (usually the
//! `tests` module) is skipped: the map shows what the shipped code depends on.

/// One `use` leaf: `use a::{b::C, d as e, f::*};` gives `a::b::C`, `a::d` (alias `e`) and
/// `a::f` (glob).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseLeaf {
    pub path: Vec<String>,
    /// `pub use` (any visibility): a re-export, which names an item rather than using it.
    pub public: bool,
    pub alias: Option<String>,
    pub glob: bool,
}

impl UseLeaf {
    /// The name this leaf brings into scope, `None` for a glob.
    pub fn name(&self) -> Option<&str> {
        if self.glob {
            return None;
        }
        self.alias
            .as_deref()
            .or(self.path.last().map(String::as_str))
    }
}

/// Everything the code map needs from one file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// The first sentence of the file's `//!` doc, intra-doc link brackets removed.
    pub summary: String,
    /// Child modules declared with `mod name;` (test-only ones left out).
    pub children: Vec<String>,
    pub uses: Vec<UseLeaf>,
    /// Paths named outside `use` statements whose first segment is lowercase (`crate`,
    /// `super`, a module or crate name), at least two segments long.
    pub paths: Vec<Vec<String>>,
}

pub fn parse(text: &str) -> SourceFile {
    let tokens = lex(text);
    let mut file = SourceFile {
        summary: summary(text),
        ..SourceFile::default()
    };
    let mut i = 0;
    let mut test_only = false;
    while i < tokens.len() {
        let tok = tokens[i].as_str();
        // Attribute: `#[...]` or `#![...]`.
        if tok == "#" {
            let open = if tokens.get(i + 1).is_some_and(|t| t == "!") {
                i + 2
            } else {
                i + 1
            };
            if tokens.get(open).is_some_and(|t| t == "[") {
                let close = matching(&tokens, open);
                let inner: String = tokens[open + 1..close].concat();
                if inner == "cfg(test)" {
                    test_only = true;
                }
                i = close + 1;
                continue;
            }
        }
        if test_only {
            i = item_end(&tokens, i);
            test_only = false;
            continue;
        }
        let (public, keyword) = if tok == "pub" {
            let after = if tokens.get(i + 1).is_some_and(|t| t == "(") {
                matching(&tokens, i + 1) + 1
            } else {
                i + 1
            };
            (true, after)
        } else {
            (false, i)
        };
        match tokens.get(keyword).map(String::as_str) {
            // `-> impl Iterator + use<'_>` captures a lifetime: it imports nothing.
            Some("use") if tokens.get(keyword + 1).is_none_or(|t| t != "<") => {
                let end = statement_end(&tokens, keyword);
                let mut pos = keyword + 1;
                let body = &tokens[..end];
                if body.get(pos).is_some_and(|t| t == "::") {
                    pos += 1;
                }
                let mut leaves = Vec::new();
                use_tree(body, &mut pos, Vec::new(), &mut leaves, 0);
                file.uses.extend(leaves.into_iter().map(|mut leaf| {
                    leaf.public = public;
                    leaf
                }));
                i = end + 1;
                continue;
            }
            Some("mod") => {
                if let (Some(name), Some(";")) = (
                    tokens.get(keyword + 1),
                    tokens.get(keyword + 2).map(String::as_str),
                ) {
                    file.children.push(name.clone());
                    i = keyword + 3;
                    continue;
                }
            }
            _ => {}
        }
        if is_path_start(&tokens, i) {
            let mut path = vec![tok.to_owned()];
            let mut k = i + 1;
            while tokens.get(k).is_some_and(|t| t == "::") {
                match tokens.get(k + 1) {
                    Some(next) if is_ident(next) => {
                        path.push(next.clone());
                        k += 2;
                    }
                    _ => break,
                }
            }
            if path.len() >= 2 {
                file.paths.push(path);
            }
            i = k;
            continue;
        }
        i += 1;
    }
    file
}

/// Whether `tokens[i]` starts a path worth resolving: a lowercase identifier followed by
/// `::`, not itself after `::` (the middle of a path) nor after `$` (`$crate` in a macro).
fn is_path_start(tokens: &[String], i: usize) -> bool {
    let tok = &tokens[i];
    let lowercase = tok.starts_with(|c: char| c.is_ascii_lowercase() || c == '_');
    let followed = tokens.get(i + 1).is_some_and(|t| t == "::");
    let previous = i.checked_sub(1).and_then(|p| tokens.get(p));
    let mid_path = previous.is_some_and(|p| p == "::" || p == "$");
    lowercase && is_ident(tok) && followed && !mid_path
}

fn is_ident(tok: &str) -> bool {
    tok.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}

/// One `use` tree from `tokens[*pos]`, its leaves appended to `out` under `prefix`.
fn use_tree(
    tokens: &[String],
    pos: &mut usize,
    prefix: Vec<String>,
    out: &mut Vec<UseLeaf>,
    depth: usize,
) {
    // A use tree deeper than this is not real code: stop rather than recurse without bound.
    const MAX_DEPTH: usize = 16;
    if depth > MAX_DEPTH {
        return;
    }
    let mut path = prefix;
    loop {
        match tokens.get(*pos).map(String::as_str) {
            Some("{") => {
                *pos += 1;
                while let Some(tok) = tokens.get(*pos) {
                    if tok == "}" {
                        *pos += 1;
                        break;
                    }
                    let before = *pos;
                    use_tree(tokens, pos, path.clone(), out, depth + 1);
                    if tokens.get(*pos).is_some_and(|t| t == ",") {
                        *pos += 1;
                    } else if *pos == before {
                        // Unexpected token: skip it so the loop always moves on.
                        *pos += 1;
                    }
                }
                return;
            }
            Some("*") => {
                *pos += 1;
                out.push(UseLeaf {
                    path,
                    public: false,
                    alias: None,
                    glob: true,
                });
                return;
            }
            Some(ident) if is_ident(ident) => {
                *pos += 1;
                // `a::{self, b}`: `self` is the prefix itself.
                if ident != "self" || path.is_empty() {
                    path.push(ident.to_owned());
                }
                if tokens.get(*pos).is_some_and(|t| t == "::") {
                    *pos += 1;
                    continue;
                }
                let mut alias = None;
                if tokens.get(*pos).is_some_and(|t| t == "as") {
                    alias = tokens.get(*pos + 1).cloned();
                    *pos += 2;
                }
                out.push(UseLeaf {
                    path,
                    public: false,
                    alias,
                    glob: false,
                });
                return;
            }
            _ => return,
        }
    }
}

/// The index of the bracket closing the one at `open`, or the last token if it never closes.
fn matching(tokens: &[String], open: usize) -> usize {
    let mut depth = 0usize;
    for (k, tok) in tokens.iter().enumerate().skip(open) {
        match tok.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    tokens.len().saturating_sub(1)
}

/// The index of the `;` ending the statement that starts at `start` (outside brackets).
fn statement_end(tokens: &[String], start: usize) -> usize {
    let mut depth = 0usize;
    for (k, tok) in tokens.iter().enumerate().skip(start) {
        match tok.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            ";" if depth == 0 => return k,
            _ => {}
        }
    }
    tokens.len()
}

/// The index just after the item that starts at `start`: its `;` outside brackets, or the
/// `}` closing its first `{` block.
fn item_end(tokens: &[String], start: usize) -> usize {
    let mut depth = 0usize;
    for (k, tok) in tokens.iter().enumerate().skip(start) {
        match tok.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            "}" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return k + 1;
                }
            }
            ";" if depth == 0 => return k + 1,
            _ => {}
        }
    }
    tokens.len()
}

/// Identifiers, `::` and single punctuation characters; comments, string and character
/// literals, lifetimes and numbers dropped (a literal leaves a `""` token so that it still
/// separates what is around it).
fn lex(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        if c.is_whitespace() {
            i += 1;
        } else if c == '/' && next == Some('/') {
            while chars.get(i).is_some_and(|&c| c != '\n') {
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            i = block_comment_end(&chars, i);
        } else if c == '"' {
            i = string_end(&chars, i + 1);
            tokens.push(String::from("\"\""));
        } else if c == '\'' {
            i = quote_end(&chars, i);
        } else if c.is_ascii_digit() {
            while chars
                .get(i)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
            {
                i += 1;
            }
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while chars
                .get(i)
                .is_some_and(|c| c.is_alphanumeric() || *c == '_')
            {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            let after = chars.get(i).copied();
            if matches!(ident.as_str(), "r" | "br" | "cr")
                && matches!(after, Some('"' | '#'))
                && let Some(end) = raw_string_end(&chars, i)
            {
                i = end;
                tokens.push(String::from("\"\""));
                continue;
            }
            if matches!(ident.as_str(), "b" | "c") && after == Some('"') {
                i = string_end(&chars, i + 1);
                tokens.push(String::from("\"\""));
                continue;
            }
            if ident == "b" && after == Some('\'') {
                i = quote_end(&chars, i);
                continue;
            }
            tokens.push(ident);
        } else if c == ':' && next == Some(':') {
            tokens.push(String::from("::"));
            i += 2;
        } else {
            tokens.push(c.to_string());
            i += 1;
        }
    }
    tokens
}

/// Just after the (possibly nested) block comment opening at `start`.
pub(crate) fn block_comment_end(chars: &[char], start: usize) -> usize {
    let mut depth = 0usize;
    let mut i = start;
    while let Some(&c) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('*') {
            depth += 1;
            i += 2;
        } else if c == '*' && next == Some('/') {
            depth = depth.saturating_sub(1);
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    chars.len()
}

/// Just after the `"` closing a string whose content starts at `start`.
pub(crate) fn string_end(chars: &[char], start: usize) -> usize {
    let mut i = start;
    while let Some(&c) = chars.get(i) {
        match c {
            '\\' => i += 2,
            '"' => return i + 1,
            _ => i += 1,
        }
    }
    chars.len()
}

/// `start` is just after `r`/`br`/`cr`: `#`* `"` ... `"` `#`*. `None` if it is not a raw
/// string after all (`r#ident`, a raw identifier).
pub(crate) fn raw_string_end(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start;
    let mut hashes = 0;
    while chars.get(i) == Some(&'#') {
        hashes += 1;
        i += 1;
    }
    if chars.get(i) != Some(&'"') {
        return None;
    }
    i += 1;
    while i < chars.len() {
        if chars[i] == '"' && (1..=hashes).all(|h| chars.get(i + h) == Some(&'#')) {
            return Some(i + 1 + hashes);
        }
        i += 1;
    }
    Some(chars.len())
}

/// At a `'`: skips a character literal (`'a'`, `'\n'`, `'\u{1F600}'`) or a lifetime / label
/// (`'a`, `'static`, `'outer:`).
pub(crate) fn quote_end(chars: &[char], start: usize) -> usize {
    match (chars.get(start + 1), chars.get(start + 2)) {
        (Some('\\'), _) => {
            // Past the backslash and the escaped character, then up to the closing quote.
            let mut i = start + 3;
            while chars.get(i).is_some_and(|&c| c != '\'') {
                i += 1;
            }
            i + 1
        }
        (Some(_), Some('\'')) => start + 3,
        _ => {
            let mut i = start + 1;
            while chars
                .get(i)
                .is_some_and(|c| c.is_alphanumeric() || *c == '_')
            {
                i += 1;
            }
            i
        }
    }
}

/// The first sentence of the leading `//!` doc of `text`, on one line.
fn summary(text: &str) -> String {
    let mut paragraph = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(doc) = line.strip_prefix("//!") else {
            if paragraph.is_empty() && (line.is_empty() || line.starts_with("#![")) {
                continue;
            }
            break;
        };
        let doc = doc.trim();
        if doc.is_empty() {
            if paragraph.is_empty() {
                continue;
            }
            break;
        }
        paragraph.push(doc);
    }
    let joined = strip_links(&paragraph.join(" "));
    first_sentence(&joined)
}

/// `[`Name`]` and `[text](target)` become `` `Name` `` and `text`.
fn strip_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find(']') else {
            out.push_str(&rest[open..]);
            return out;
        };
        out.push_str(&after[..close]);
        rest = &after[close + 1..];
        if rest.starts_with('(') {
            if let Some(end) = rest.find(')') {
                rest = &rest[end + 1..];
            }
        } else if rest.starts_with('[')
            && let Some(end) = rest.find(']')
        {
            rest = &rest[end + 1..];
        }
    }
    out.push_str(rest);
    out
}

/// Up to the first `.` followed by a space and an uppercase letter or backtick, or the end;
/// a sentence inside backticks (`a.b`) does not end it.
fn first_sentence(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut in_code = false;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '`' => in_code = !in_code,
            '.' if !in_code => {
                let space = chars.get(i + 1) == Some(&' ');
                let next = chars.get(i + 2);
                if space && next.is_some_and(|c| c.is_uppercase() || *c == '`') {
                    return chars[..=i].iter().collect();
                }
            }
            _ => {}
        }
    }
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(path: &[&str], alias: Option<&str>, glob: bool) -> UseLeaf {
        UseLeaf {
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            public: false,
            alias: alias.map(str::to_owned),
            glob,
        }
    }

    #[test]
    fn use_trees_expand_to_leaves() {
        let file = parse(
            "use crate::{a::B, c::{self, d as e}, f::*};\nuse ::std::fmt;\npub(crate) use g::H;\n",
        );
        let mut public = leaf(&["g", "H"], None, false);
        public.public = true;
        assert_eq!(
            file.uses,
            [
                leaf(&["crate", "a", "B"], None, false),
                leaf(&["crate", "c"], None, false),
                leaf(&["crate", "c", "d"], Some("e"), false),
                leaf(&["crate", "f"], None, true),
                leaf(&["std", "fmt"], None, false),
                public,
            ]
        );
        assert_eq!(file.uses[2].name(), Some("e"));
        assert_eq!(file.uses[3].name(), None);
    }

    #[test]
    fn what_a_return_type_captures_is_no_import() {
        let file = parse(
            "impl A { fn ids(&self) -> impl Iterator<Item = u8> + use<> { a::f() } }\n\
             fn g() { crate::b::h() }\nuse crate::c::D;\n",
        );
        assert_eq!(file.uses, [leaf(&["crate", "c", "D"], None, false)]);
        assert_eq!(file.paths, [vec!["a", "f"], vec!["crate", "b", "h"]]);
    }

    #[test]
    fn modules_and_inline_paths_are_found_outside_tests_comments_and_strings() {
        let text = "//! Doc.\n\
                    mod a;\n\
                    pub mod b;\n\
                    #[cfg(test)]\n\
                    mod tests_only;\n\
                    fn f() {\n\
                        crate::x::y(); // crate::comment::z\n\
                        let s = \"crate::string::w\";\n\
                        let r = r#\"super::raw\"#;\n\
                        let c = '\\'';\n\
                        let l: &'static str = super::q::R;\n\
                        Vec::<u8>::new();\n\
                        $crate::m::n!();\n\
                    }\n\
                    #[cfg(test)]\n\
                    mod tests {\n\
                        use crate::hidden::T;\n\
                        fn g() { crate::hidden::u(); }\n\
                    }\n\
                    fn after() { game_voxel::chunk::f(); }\n";
        let file = parse(text);
        assert_eq!(file.children, ["a", "b"]);
        assert!(file.uses.is_empty(), "{:?}", file.uses);
        let paths: Vec<String> = file.paths.iter().map(|p| p.join("::")).collect();
        assert_eq!(
            paths,
            ["crate::x::y", "super::q::R", "game_voxel::chunk::f"]
        );
    }

    #[test]
    fn the_summary_is_the_first_sentence_without_link_brackets() {
        let text = "#![expect(x)]\n\n//! Pure voxel data: [`BlockId`] and\n//! [chunks](crate::chunk), \
                    see `a.b`. Second sentence.\n//!\n//! Next paragraph.\nmod a;\n";
        assert_eq!(
            summary(text),
            "Pure voxel data: `BlockId` and chunks, see `a.b`."
        );
        assert_eq!(summary("mod a;\n"), "");
        assert_eq!(summary("//! No full stop at all\n"), "No full stop at all");
    }
}
