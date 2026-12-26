//! `cargo xtask engine-names`: the engine names only its own built-ins (INV-16, ADR 0039). A
//! mechanic is generic in Rust and reads which blocks it applies to from the packs; the engine
//! pack `mossholm` provides `mossholm:air` and the `mossholm.` capability and reply keys, and
//! nothing the game defines may be named by engine code.
//!
//! A token scan of every `.rs` file and every shader (`.wesl`, `.wgsl`, whose comments and
//! identifiers read the same) under `crates/` (xtask stays dependency-free, so no `syn`):
//! comments are skipped and string literals are read, raw ones included. It reports a string
//! naming a game pack, a `mossholm:` id other than a built-in, or a path into the `content/`
//! folder (but the engine pack's files built into the game, its English and its menus), and a
//! `BlockId(n)` literal (only `BlockId::AIR` is a constant). Test code is not
//! scanned: `tests/`, `examples/` and `benches/` folders, `tests.rs` and `*_tests.rs` files, an
//! item under a `cfg` that names `test` without `not` (`#[cfg(test)]`, `#[cfg(any(test, feature =
//! "test-support"))]`), a file declared by such an item and the folder of its submodules, and
//! `crates/xtask/` (tooling, not the engine).
//!
//! It also reports a game word ([`words`]) in an identifier, a string or a comment of the same
//! code, unless `allowed_words.txt` lists that word for that file with its reason.

mod words;

use std::collections::BTreeSet;
use std::fs;

use crate::codemap::source::{block_comment_end, quote_end, raw_string_end, string_end};
use crate::env_check::{files_with, relative_path};
use crate::{Result, workspace_root};
use words::{Place, WordHit, words_in};

/// The engine pack's namespace (`game_content::pack::ENGINE_PACK_ID`).
const ENGINE_NAMESPACE: &str = "mossholm";

/// The blocks the engine pack defines, which engine code may name (`game_voxel::AIR_NAME`).
const BUILT_IN_BLOCKS: &[&str] = &["air"];

/// The engine pack's folders whose files are built into the game: its English (ADR 0073) and the
/// looks of the game's own menus (ADR 0079).
const BUILT_IN_FOLDERS: &[&str] = &[
    "content/mossholm/assets/lang/",
    "content/mossholm/assets/ui/menus/",
];

/// The extensions of the files scanned: Rust and the shaders.
const SCANNED: &[&str] = &["rs", "wesl", "wgsl"];

/// The game packs, which engine code never names.
const GAME_PACKS: &[&str] = &["mossholm_survival"];

pub fn run() -> Result<()> {
    let root = workspace_root();
    let mut files = Vec::new();
    files_with(&root.join("crates"), SCANNED, &mut files)?;
    files.sort();
    let mut sources = Vec::with_capacity(files.len());
    for file in &files {
        let text =
            fs::read_to_string(file).map_err(|e| format!("reading {}: {e}", file.display()))?;
        sources.push((relative_path(&root, file), text));
    }
    let test_modules: BTreeSet<String> = sources
        .iter()
        .flat_map(|(relative, text)| test_module_files(relative, text))
        .collect();
    let game_words = words::game_words()?;
    let allowed = words::allowed_words(&game_words)?;
    let mut used = BTreeSet::new();
    let mut scanned = 0usize;
    let mut violations = Vec::new();
    let mut word_violations = Vec::new();
    for (relative, text) in &sources {
        if exempt(relative, &test_modules) {
            continue;
        }
        scanned += 1;
        let scan = scan(text, &game_words);
        for (line, what) in scan.violations {
            violations.push(format!("{relative}:{line}: {what}"));
        }
        for hit in scan.words {
            let key = (relative.clone(), hit.word.clone());
            if allowed.contains_key(&key) {
                used.insert(key);
            } else {
                word_violations.push(format!("{relative}:{}: {}", hit.line, hit.describe()));
            }
        }
    }
    let stale: Vec<String> = allowed
        .keys()
        .filter(|key| !used.contains(*key))
        .map(|(path, word)| format!("{path} `{word}`"))
        .collect();
    if violations.is_empty() && word_violations.is_empty() && stale.is_empty() {
        let debt = allowed
            .values()
            .filter(|allowance| **allowance == words::Allowance::Debt)
            .count();
        println!(
            "xtask: engine code names only the engine pack's built-ins and no game word \
             ({scanned} files scanned, {debt} word debts left in allowed_words.txt)"
        );
        return Ok(());
    }
    let mut report = Vec::new();
    if !violations.is_empty() {
        report.push(format!(
            "engine code names game content (INV-16, ADR 0039):\n{}\n\
             Read the block from the pack instead (a component, a group, a setting); test code \
             may name anything. Built-ins: {}",
            violations.join("\n"),
            BUILT_IN_BLOCKS
                .iter()
                .map(|name| format!("`{ENGINE_NAMESPACE}:{name}`"))
                .chain([format!("`{ENGINE_NAMESPACE}.` keys")])
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !word_violations.is_empty() {
        report.push(format!(
            "engine code says a game word (AGENTS.md invariant 10, INV-16):\n{}\n\
             Name the mechanism instead (`half_cell`, `connected`, `branching`, \"a block that \
             needs a support\"), and use neutral examples (`ns:block`); test code may name \
             anything. A word meaning something else there goes in \
             crates/xtask/src/engine_names/allowed_words.txt with its reason.",
            word_violations.join("\n")
        ));
    }
    if !stale.is_empty() {
        report.push(format!(
            "entries of crates/xtask/src/engine_names/allowed_words.txt no longer needed (remove \
             them):\n{}",
            stale.join("\n")
        ));
    }
    Err(report.join("\n\n"))
}

/// Whether `relative` is test code or tooling, never scanned.
fn exempt(relative: &str, test_modules: &BTreeSet<String>) -> bool {
    let file_name = relative.rsplit('/').next().unwrap_or(relative);
    relative.starts_with("crates/xtask/")
        || ["/tests/", "/examples/", "/benches/"]
            .iter()
            .any(|folder| relative.contains(folder))
        || file_name == "tests.rs"
        || file_name.ends_with("_tests.rs")
        || test_modules.iter().any(|module| {
            relative == module
                || module
                    .strip_suffix(".rs")
                    .is_some_and(|folder| relative.starts_with(&format!("{folder}/")))
        })
}

/// The files that `relative` declares under a test-only `cfg` (`#[cfg(test)] mod tests;` in
/// `a/b.rs` is `a/b/tests.rs`; in `lib.rs`, `main.rs` or `mod.rs` it is `a/tests.rs`).
fn test_module_files(relative: &str, text: &str) -> Vec<String> {
    let (dir, file_name) = relative.rsplit_once('/').unwrap_or(("", relative));
    let parent = if matches!(file_name, "lib.rs" | "main.rs" | "mod.rs") {
        dir.to_owned()
    } else {
        format!("{dir}/{}", file_name.trim_end_matches(".rs"))
    };
    let toks = lex(text).toks;
    let mut files = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let Some(attribute) = attribute_at(&toks, i) else {
            i += 1;
            continue;
        };
        i = attribute.close + 1;
        if !attribute.test_only {
            continue;
        }
        // Past the item's other attributes and its visibility, to `mod name;`.
        let mut k = i;
        while let Some(next) = attribute_at(&toks, k) {
            k = next.close + 1;
        }
        if toks.get(k).is_some_and(|t| t.is_ident("pub")) {
            k += 1;
            if toks.get(k).is_some_and(|t| t.is_punct('(')) {
                k = matching(&toks, k) + 1;
            }
        }
        if toks.get(k).is_some_and(|t| t.is_ident("mod"))
            && let (Some(name), Some(semicolon)) = (toks.get(k + 1), toks.get(k + 2))
            && name.kind == Kind::Ident
            && semicolon.is_punct(';')
        {
            files.push(format!("{parent}/{}.rs", name.text));
        }
    }
    files
}

/// What the shipped code of a file says that engine code may not.
struct Scan {
    /// `(line, what)` for every name of game content.
    violations: Vec<(usize, String)>,
    /// Every game word, in identifiers, strings and comments.
    words: Vec<WordHit>,
}

/// `(line, what)` for every name of game content in the shipped code of `text`.
#[cfg(test)]
fn violations_in(text: &str) -> Vec<(usize, String)> {
    scan(text, &BTreeSet::new()).violations
}

/// The names of game content and the game words of `game_words` in the shipped code of `text`.
fn scan(text: &str, game_words: &BTreeSet<String>) -> Scan {
    let Lexed { toks, comments } = lex(text);
    let mut found = Vec::new();
    let mut words = Vec::new();
    // Lines of test items, whose comments are test code too.
    let mut test_lines: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while let Some(tok) = toks.get(i) {
        if let Some(attribute) = attribute_at(&toks, i)
            && attribute.test_only
        {
            if attribute.inner {
                // `#![cfg(test)]`: the rest of the file is test code.
                test_lines.push((tok.line, usize::MAX));
                break;
            }
            let end = item_end(&toks, attribute.close + 1);
            let last_line = toks
                .get(end.saturating_sub(1))
                .map_or(usize::MAX, |last| last.line);
            test_lines.push((tok.line, last_line));
            i = end;
            continue;
        }
        match tok.kind {
            Kind::Ident => {
                words.extend(words_in(&tok.text, tok.line, Place::Identifier, game_words));
            }
            Kind::Str => {
                words.extend(words_in(&tok.text, tok.line, Place::String, game_words));
                found.extend(
                    string_names(&tok.text)
                        .into_iter()
                        .map(|what| (tok.line, what)),
                );
            }
            _ => {}
        }
        match tok.kind {
            Kind::Ident
                if tok.text == "BlockId"
                    && toks.get(i + 1).is_some_and(|t| t.is_punct('('))
                    && toks.get(i + 2).is_some_and(|t| t.kind == Kind::Num) =>
            {
                found.push((
                    tok.line,
                    "a `BlockId` literal (only `BlockId::AIR` is a constant; ids come from the \
                     registry)"
                        .to_owned(),
                ));
            }
            _ => {}
        }
        i += 1;
    }
    for comment in comments {
        let in_test = test_lines
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&comment.line));
        if !in_test {
            words.extend(words::comment_words(
                &comment.text,
                comment.line,
                game_words,
            ));
        }
    }
    Scan {
        violations: found,
        words,
    }
}

/// What a string literal names that engine code may not.
fn string_names(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for pack in GAME_PACKS {
        if text.contains(pack) {
            found.push(format!("names the game pack `{pack}`"));
        }
    }
    let prefix = format!("{ENGINE_NAMESPACE}:");
    for (start, _) in text.match_indices(&prefix) {
        let rest = &text[start + prefix.len()..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_')
            .collect();
        if !name.is_empty() && !BUILT_IN_BLOCKS.contains(&name.as_str()) {
            found.push(format!("names `{prefix}{name}`, which is not a built-in"));
        }
    }
    if names_a_pack_folder(text) {
        found.push("a path into the `content/` folder (packs are found by the loader)".to_owned());
    }
    found
}

/// Whether `text` holds a path to a pack's folder, `content/<name>`: `content/` not ending a
/// longer word (`game_content/src` is a crate path) and followed by a folder name (prose such
/// as "the content/ folder" names no pack). What is built into the game is no pack's content.
fn names_a_pack_folder(text: &str) -> bool {
    text.match_indices("content/").any(|(start, matched)| {
        let word_before = text[..start]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let folder_after = text[start + matched.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        let built_in = BUILT_IN_FOLDERS
            .iter()
            .any(|folder| text[start..].starts_with(folder));
        !word_before && folder_after && !built_in
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ident,
    Punct,
    /// A string literal's contents, escapes left as written.
    Str,
    Num,
}

#[derive(Debug)]
struct Tok {
    kind: Kind,
    text: String,
    line: usize,
}

impl Tok {
    fn is_ident(&self, name: &str) -> bool {
        self.kind == Kind::Ident && self.text == name
    }

    fn is_punct(&self, c: char) -> bool {
        self.kind == Kind::Punct && self.text.starts_with(c)
    }
}

struct Attribute {
    /// The index of its closing `]`.
    close: usize,
    /// A `cfg` naming `test` without `not`: the item is compiled for tests (or a test-support
    /// feature) only.
    test_only: bool,
    /// `#![...]`, which applies to the rest of the enclosing module.
    inner: bool,
}

/// The attribute starting at `toks[i]`, if one does.
fn attribute_at(toks: &[Tok], i: usize) -> Option<Attribute> {
    if !toks.get(i)?.is_punct('#') {
        return None;
    }
    let inner = toks.get(i + 1).is_some_and(|t| t.is_punct('!'));
    let open = if inner { i + 2 } else { i + 1 };
    if !toks.get(open)?.is_punct('[') {
        return None;
    }
    let close = matching(toks, open);
    let body = toks.get(open + 1..close).unwrap_or_default();
    let test_only = body.first().is_some_and(|t| t.is_ident("cfg"))
        && body.iter().any(|t| t.is_ident("test"))
        && !body.iter().any(|t| t.is_ident("not"));
    Some(Attribute {
        close,
        test_only,
        inner,
    })
}

/// The index of the bracket closing the one at `open`.
fn matching(toks: &[Tok], open: usize) -> usize {
    let mut depth = 0usize;
    for (k, tok) in toks.iter().enumerate().skip(open) {
        if tok.kind != Kind::Punct {
            continue;
        }
        match tok.text.as_str() {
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
    toks.len().saturating_sub(1)
}

/// The index just after the item starting at `start` (its attributes included): its `;`
/// outside brackets, or the `}` closing its first `{` block.
fn item_end(toks: &[Tok], start: usize) -> usize {
    let mut depth = 0usize;
    for (k, tok) in toks.iter().enumerate().skip(start) {
        if tok.kind != Kind::Punct {
            continue;
        }
        match tok.text.as_str() {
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
    toks.len()
}

/// A file's tokens, and its comments apart (an item's doc comment must not stand between its
/// attributes and its `mod`).
struct Lexed {
    toks: Vec<Tok>,
    comments: Vec<Comment>,
}

/// One line of a comment.
struct Comment {
    line: usize,
    text: String,
}

/// Identifiers, numbers, string literals (with their contents) and single punctuation
/// characters, each with its 1-based line, and each line of each comment; character literals and
/// lifetimes dropped.
fn lex(text: &str) -> Lexed {
    let chars: Vec<char> = text.chars().collect();
    let mut lines = Vec::with_capacity(chars.len() + 1);
    let mut line = 1;
    for &c in &chars {
        lines.push(line);
        if c == '\n' {
            line += 1;
        }
    }
    lines.push(line);
    let line_at = |i: usize| lines.get(i).copied().unwrap_or(line);
    let slice = |from: usize, to: usize| -> String {
        chars
            .get(from..to.max(from))
            .unwrap_or_default()
            .iter()
            .collect()
    };
    let mut comments = Vec::new();
    let mut comment = |from: usize, to: usize| {
        for (offset, text) in slice(from, to).split('\n').enumerate() {
            comments.push(Comment {
                line: line_at(from) + offset,
                text: text.to_owned(),
            });
        }
    };
    let mut toks = Vec::new();
    let mut push = |kind, text, at| {
        toks.push(Tok {
            kind,
            text,
            line: line_at(at),
        });
    };
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        if c.is_whitespace() {
            i += 1;
        } else if c == '/' && next == Some('/') {
            let start = i;
            while chars.get(i).is_some_and(|&c| c != '\n') {
                i += 1;
            }
            comment(start, i);
        } else if c == '/' && next == Some('*') {
            let start = i;
            i = block_comment_end(&chars, i);
            comment(start, i);
        } else if c == '"' {
            let end = string_end(&chars, i + 1);
            push(Kind::Str, slice(i + 1, end - 1), i);
            i = end;
        } else if c == '\'' {
            i = quote_end(&chars, i);
        } else if c.is_ascii_digit() {
            let start = i;
            while chars
                .get(i)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
            {
                i += 1;
            }
            push(Kind::Num, slice(start, i), start);
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while chars
                .get(i)
                .is_some_and(|c| c.is_alphanumeric() || *c == '_')
            {
                i += 1;
            }
            let ident = slice(start, i);
            let after = chars.get(i).copied();
            if matches!(ident.as_str(), "r" | "br" | "cr")
                && matches!(after, Some('"' | '#'))
                && let Some(end) = raw_string_end(&chars, i)
            {
                let hashes = chars[i..].iter().take_while(|&&c| c == '#').count();
                push(Kind::Str, slice(i + hashes + 1, end - 1 - hashes), start);
                i = end;
            } else if matches!(ident.as_str(), "b" | "c") && after == Some('"') {
                let end = string_end(&chars, i + 1);
                push(Kind::Str, slice(i + 1, end - 1), start);
                i = end;
            } else if ident == "b" && after == Some('\'') {
                i = quote_end(&chars, i);
            } else {
                push(Kind::Ident, ident, start);
            }
        } else {
            push(Kind::Punct, c.to_string(), i);
            i += 1;
        }
    }
    Lexed { toks, comments }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<usize> {
        violations_in(text)
            .into_iter()
            .map(|(line, _)| line)
            .collect()
    }

    #[test]
    fn finds_each_kind_of_game_name_in_shipped_code() {
        let text = "fn a() {\n\
                    let p = \"mossholm_survival\";\n\
                    let s = registry.id_of(\"mossholm:stone\");\n\
                    let t = include_str!(\"../../../content/mossholm/pack.ron\");\n\
                    let id = BlockId(3);\n\
                    let r = r#\"mossholm:oak_log[axis=y]\"#;\n\
                    let b = b\"mossholm:dirt\";\n\
                    }\n";
        assert_eq!(lines(text), [2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn built_ins_generic_ids_comments_and_test_code_pass() {
        let text = "//! The look of `mossholm:grass`, from content/mossholm/assets.\n\
                    /// `mossholm:stone` in a doc comment\n\
                    const AIR_NAME: &str = \"mossholm:air\";\n\
                    const FLY: &str = \"mossholm.fly\";\n\
                    let key = ReplyText::new(\"mossholm.noclip.on\", &[]);\n\
                    let name = format!(\"{ENGINE_PACK_ID}:{stem}\");\n\
                    let all = format!(\"mossholm:{stem}\");\n\
                    let dir = default_content_dir().join(\"content\");\n\
                    let id = BlockId(raw);\n\
                    let c = '\"';\n\
                    /* \"mossholm:stone\" in a block comment */\n\
                    #[cfg(test)]\n\
                    #[expect(clippy::unwrap_used, reason = \"tests\")]\n\
                    mod tests {\n\
                        fn f() { let s = \"mossholm:stone\"; let id = BlockId(1); }\n\
                    }\n\
                    #[cfg(any(test, feature = \"test-support\"))]\n\
                    pub const ENGINE_DIR: &str = \"content/mossholm\";\n";
        assert!(violations_in(text).is_empty(), "{:?}", violations_in(text));
    }

    #[test]
    fn code_after_a_test_item_and_under_not_test_is_scanned() {
        let text = "#[cfg(test)]\n\
                    fn helper() { let s = \"mossholm:stone\"; }\n\
                    fn shipped() { let s = \"mossholm:dirt\"; }\n\
                    #[cfg(not(test))]\n\
                    const X: &str = \"mossholm:sand\";\n";
        assert_eq!(lines(text), [3, 5]);
    }

    #[test]
    fn an_inner_test_cfg_ends_the_scan() {
        let text = "#![cfg(test)]\nconst X: &str = \"mossholm:stone\";\n";
        assert!(violations_in(text).is_empty());
    }

    #[test]
    fn test_module_files_follow_rust_2018_paths() {
        let text = "mod shipped;\n\
                    #[cfg(test)]\n\
                    mod tests;\n\
                    #[cfg(test)]\n\
                    pub(crate) mod test_support;\n\
                    #[cfg(any(test, feature = \"test-support\"))]\n\
                    #[doc(hidden)]\n\
                    pub mod fixtures;\n\
                    #[cfg(not(test))]\n\
                    mod real;\n";
        assert_eq!(
            test_module_files("crates/a/src/lib.rs", text),
            [
                "crates/a/src/tests.rs",
                "crates/a/src/test_support.rs",
                "crates/a/src/fixtures.rs"
            ]
        );
        assert_eq!(
            test_module_files("crates/a/src/world/spawn.rs", "#[cfg(test)]\nmod checks;\n"),
            ["crates/a/src/world/spawn/checks.rs"]
        );
    }

    #[test]
    fn tests_tooling_and_test_module_folders_are_exempt() {
        let modules = BTreeSet::from(["crates/a/src/world/checks.rs".to_owned()]);
        for path in [
            "crates/xtask/src/main.rs",
            "crates/a/tests/connection.rs",
            "crates/a/src/net/tests/edits.rs",
            "crates/a/examples/report.rs",
            "crates/a/benches/mesher.rs",
            "crates/a/src/world/tests.rs",
            "crates/a/src/ids/resolution_tests.rs",
            "crates/a/src/world/checks.rs",
            "crates/a/src/world/checks/more.rs",
        ] {
            assert!(exempt(path, &modules), "{path}");
        }
        for path in [
            "crates/a/src/world.rs",
            "crates/a/src/world/checks_more.rs",
            "crates/a/src/testsuite.rs",
        ] {
            assert!(!exempt(path, &modules), "{path}");
        }
    }

    #[test]
    fn only_paths_to_a_pack_folder_count() {
        assert!(names_a_pack_folder("../../../content/mossholm/pack.ron"));
        assert!(names_a_pack_folder("content/mossholm_survival"));
        assert!(!names_a_pack_folder(
            "../../../content/mossholm/assets/lang/en.ron"
        ));
        assert!(names_a_pack_folder(
            "../../../content/mossholm_survival/assets/lang/en.ron"
        ));
        assert!(!names_a_pack_folder(
            "../../../../content/mossholm/assets/ui/menus/title.ron"
        ));
        assert!(names_a_pack_folder(
            "content/mossholm_survival/assets/ui/menus/title.ron"
        ));
        assert!(names_a_pack_folder("content/mossholm/assets/ui/theme.ron"));
        assert!(!names_a_pack_folder("crates/game_content/src/blocks.rs"));
        assert!(!names_a_pack_folder(
            "the content/ folder of the repository"
        ));
        assert!(!names_a_pack_folder("path/to/content"));
    }

    #[test]
    fn game_words_are_found_in_shipped_code_only() {
        let words = BTreeSet::from(["stone".to_owned(), "tree".to_owned()]);
        let text = "//! Places trees.\n\
                    /// A stone.\n\
                    fn tree_hash() { let s = \"a stone\"; }\n\
                    /* one\n   stone */\n\
                    #[cfg(test)]\n\
                    /// Stones in tests.\n\
                    mod tests {\n\
                        // a tree\n\
                        fn stone() {}\n\
                    }\n\
                    fn block() {}\n";
        let mut found: Vec<(usize, String, Place)> = scan(text, &words)
            .words
            .into_iter()
            .map(|hit| (hit.line, hit.word, hit.place))
            .collect();
        found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        let expected = [
            (1, "tree", Place::Comment),
            (2, "stone", Place::Comment),
            (3, "stone", Place::String),
            (3, "tree", Place::Identifier),
            (5, "stone", Place::Comment),
        ]
        .map(|(line, word, place)| (line, word.to_owned(), place));
        assert_eq!(found, expected);
    }

    #[test]
    fn a_doc_comment_between_a_test_cfg_and_its_mod_keeps_the_file_a_test_module() {
        let text = "#[cfg(test)]\n/// The tests.\nmod tests;\n";
        assert_eq!(
            test_module_files("crates/a/src/b.rs", text),
            ["crates/a/src/b/tests.rs"]
        );
    }

    /// Failed before: only `.rs` files were read, and two shaders said a game word.
    #[test]
    fn a_shaders_comments_and_identifiers_are_read() {
        assert!(SCANNED.contains(&"wesl") && SCANNED.contains(&"wgsl"));
        let words = BTreeSet::from(["torch".to_owned(), "slab".to_owned()]);
        let text = "import package::lighting::Look;\n\
                    // Daylight hides a torch.\n\
                    @fragment\n\
                    fn slab_top(uv: vec2<f32>) -> @location(0) vec4<f32> { return look(uv); }\n";
        let found: Vec<(usize, String)> = scan(text, &words)
            .words
            .into_iter()
            .map(|hit| (hit.line, hit.word))
            .collect();
        assert_eq!(found, [(4, "slab".to_owned()), (2, "torch".to_owned())]);
    }

    #[test]
    fn lines_count_across_multi_line_strings() {
        let text = "let a = \"one\n two\";\nlet b = \"mossholm:stone\";\n";
        assert_eq!(lines(text), [3]);
    }
}
