//! The game words engine code never says (the owner's rule of 2026-12-21, AGENTS.md invariant
//! 10): the game pack is a mod like any other, so outside tests an engine identifier, string or
//! comment names a mechanism (`half_cell`, `connected`, `branching`), never a thing of the game
//! (stone, oak, leaves). The words are `game_words.txt`; the places allowed to say one, each with
//! its reason, are `allowed_words.txt`: `allow` for a word that means something else there (a
//! memory slab), `debt` for one still to rename. An entry no longer needed is an error, so the
//! debt only shrinks.

use std::collections::{BTreeMap, BTreeSet};

/// One word per line; `#` starts a comment.
const GAME_WORDS: &str = include_str!("game_words.txt");

/// `allow|debt <path> <word> -- <reason>` per line; `#` starts a comment.
const ALLOWED_WORDS: &str = include_str!("allowed_words.txt");

/// Where a word was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Identifier,
    String,
    Comment,
}

impl Place {
    fn name(self) -> &'static str {
        match self {
            Place::Identifier => "an identifier",
            Place::String => "a string",
            Place::Comment => "a comment",
        }
    }
}

/// A game word in shipped code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordHit {
    pub line: usize,
    /// The word of the list it matched (`stone` for `Stones`).
    pub word: String,
    pub place: Place,
}

impl WordHit {
    pub fn describe(&self) -> String {
        format!("the game word `{}` in {}", self.word, self.place.name())
    }
}

/// The word list, lower case.
pub fn game_words() -> Result<BTreeSet<String>, String> {
    let mut words = BTreeSet::new();
    for (index, line) in GAME_WORDS.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if !line.chars().all(|c| c.is_ascii_lowercase()) {
            return Err(format!(
                "game_words.txt:{}: `{line}` is not one lower-case word",
                index + 1
            ));
        }
        words.insert(line.to_owned());
    }
    Ok(words)
}

/// Whether an entry allows a word for good or until it is renamed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allowance {
    Allow,
    Debt,
}

/// `(path, word)` to its allowance.
pub type Allowed = BTreeMap<(String, String), Allowance>;

/// The allowed places, each with a reason.
pub fn allowed_words(words: &BTreeSet<String>) -> Result<Allowed, String> {
    parse_allowed(ALLOWED_WORDS, words)
}

fn parse_allowed(text: &str, words: &BTreeSet<String>) -> Result<Allowed, String> {
    let mut allowed = Allowed::new();
    let mut errors = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let at = index + 1;
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let Some((head, reason)) = line.split_once(" -- ") else {
            errors.push(format!("allowed_words.txt:{at}: no ` -- <reason>`"));
            continue;
        };
        let fields: Vec<&str> = head.split_whitespace().collect();
        let (kind, path, word) = match fields.as_slice() {
            [kind, path, word] => (*kind, *path, *word),
            _ => {
                errors.push(format!(
                    "allowed_words.txt:{at}: expected `allow|debt <path> <word> -- <reason>`"
                ));
                continue;
            }
        };
        let allowance = match kind {
            "allow" => Allowance::Allow,
            "debt" => Allowance::Debt,
            other => {
                errors.push(format!(
                    "allowed_words.txt:{at}: `{other}` is neither `allow` nor `debt`"
                ));
                continue;
            }
        };
        if reason.trim().is_empty() {
            errors.push(format!("allowed_words.txt:{at}: an empty reason"));
        }
        if !words.contains(word) {
            errors.push(format!(
                "allowed_words.txt:{at}: `{word}` is not in game_words.txt"
            ));
        }
        if allowed
            .insert((path.to_owned(), word.to_owned()), allowance)
            .is_some()
        {
            errors.push(format!(
                "allowed_words.txt:{at}: `{path}` `{word}` listed twice"
            ));
        }
    }
    if errors.is_empty() {
        Ok(allowed)
    } else {
        Err(errors.join("\n"))
    }
}

/// The game words `text` holds, as `place` at `line`: each run of letters, digits and `_` split
/// at `_` and at a lower-to-upper case change (`TreeSpecies` is `tree` and `species`), escapes
/// such as `\n` dropped, a word matched as written or with a plural `s` or `es`.
pub fn words_in(text: &str, line: usize, place: Place, words: &BTreeSet<String>) -> Vec<WordHit> {
    let mut hits = Vec::new();
    let mut run = String::new();
    let mut chars = text.chars().peekable();
    let flush = |run: &mut String, hits: &mut Vec<WordHit>| {
        for part in parts(run) {
            if let Some(word) = matching_word(&part, words) {
                hits.push(WordHit {
                    line,
                    word: word.to_owned(),
                    place,
                });
            }
        }
        run.clear();
    };
    while let Some(c) = chars.next() {
        if c == '\\' {
            flush(&mut run, &mut hits);
            chars.next();
        } else if c.is_ascii_alphanumeric() || c == '_' {
            run.push(c);
        } else {
            flush(&mut run, &mut hits);
        }
    }
    flush(&mut run, &mut hits);
    hits
}

/// The game words of a comment: as [`words_in`], except a backticked code path (`` `a::b_c` ``,
/// `` `f()` ``), which refers to an item checked where it is defined (a test may name anything,
/// engine code is checked at its definition), never to the game itself.
pub fn comment_words(text: &str, line: usize, words: &BTreeSet<String>) -> Vec<WordHit> {
    let pieces: Vec<&str> = text.split('`').collect();
    // An odd piece is inside backticks, unless it is the last one and the span is not closed.
    let closed = pieces.len() % 2 == 1;
    let mut prose = String::with_capacity(text.len());
    for (index, piece) in pieces.iter().enumerate() {
        let in_span = index % 2 == 1 && (closed || index + 1 < pieces.len());
        if !(in_span && is_code_path(piece)) {
            prose.push(' ');
            prose.push_str(piece);
        }
    }
    words_in(&prose, line, Place::Comment, words)
}

/// `a`, `a_b::c_d`, `a::b()`: identifiers joined by `::`, an optional `()` at the end.
fn is_code_path(text: &str) -> bool {
    let path = text.strip_suffix("()").unwrap_or(text);
    !path.is_empty()
        && path.split("::").all(|part| {
            part.chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// A run's words, lower case.
fn parts(run: &str) -> Vec<String> {
    let mut parts = Vec::new();
    for piece in run.split('_') {
        let mut part = String::new();
        let mut previous_lower = false;
        for c in piece.chars() {
            if c.is_ascii_uppercase() && previous_lower {
                parts.push(std::mem::take(&mut part));
            }
            previous_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
            part.push(c.to_ascii_lowercase());
        }
        if !part.is_empty() {
            parts.push(part);
        }
    }
    parts
}

fn matching_word<'a>(part: &str, words: &'a BTreeSet<String>) -> Option<&'a str> {
    [Some(part), part.strip_suffix("es"), part.strip_suffix('s')]
        .into_iter()
        .flatten()
        .find_map(|candidate| words.get(candidate).map(String::as_str))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(words: &[&str]) -> BTreeSet<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    fn found(text: &str) -> Vec<String> {
        words_in(
            text,
            1,
            Place::Comment,
            &list(&["stone", "ore", "tree", "leaf"]),
        )
        .into_iter()
        .map(|hit| hit.word)
        .collect()
    }

    #[test]
    fn words_are_found_in_every_spelling() {
        assert_eq!(found("TreeSpecies"), ["tree"]);
        assert_eq!(found("MAX_STONE_LAYERS"), ["stone"]);
        assert_eq!(found("stones, ores and trees"), ["stone", "ore", "tree"]);
        assert_eq!(found("`ns:stone`"), ["stone"]);
        assert_eq!(found("leaf_key"), ["leaf"]);
    }

    #[test]
    fn longer_words_and_escapes_are_not_game_words() {
        assert!(found("BTreeMap, stoneware, more, oreo, store").is_empty());
        assert!(found("line one\\nstone").contains(&"stone".to_owned()));
        assert!(
            found("a\\tree").is_empty(),
            "`\\t` is an escape, `ree` no word"
        );
    }

    #[test]
    fn a_backticked_code_path_in_a_comment_is_a_reference_not_a_word() {
        let words = list(&["stone"]);
        let found = |text: &str| -> Vec<String> {
            comment_words(text, 1, &words)
                .into_iter()
                .map(|hit| hit.word)
                .collect()
        };
        assert!(found("test `stone_stops_sight`, `tests::stone_walls`, `stone()`").is_empty());
        assert_eq!(found("a stone (test `stone_stops`)"), ["stone"]);
        assert_eq!(found("`ns:stone` and `a stone`"), ["stone", "stone"]);
        assert_eq!(found("an unclosed `stone"), ["stone"]);
    }

    #[test]
    fn allowed_entries_need_a_kind_a_listed_word_and_a_reason() {
        let words = list(&["slab", "stone"]);
        let text = "# memory slabs\n\
                    allow crates/a/src/b.rs slab -- Bevy's mesh allocator slabs\n\
                    debt crates/a/src/c.rs stone -- renamed at stage 2\n";
        let allowed = parse_allowed(text, &words).unwrap_or_default();
        assert_eq!(allowed.len(), 2);
        assert_eq!(
            allowed.get(&("crates/a/src/c.rs".to_owned(), "stone".to_owned())),
            Some(&Allowance::Debt)
        );
        for bad in [
            "allow crates/a/src/b.rs slab\n",
            "maybe crates/a/src/b.rs slab -- why\n",
            "allow crates/a/src/b.rs wood -- not a listed word\n",
            "allow crates/a/src/b.rs slab --  \n",
            "allow a slab -- x\nallow a slab -- y\n",
        ] {
            assert!(parse_allowed(bad, &words).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_shipped_lists_parse() {
        let words = game_words().unwrap_or_default();
        assert!(words.contains("stone"), "{words:?}");
        assert!(allowed_words(&words).is_ok(), "{:?}", allowed_words(&words));
    }
}
