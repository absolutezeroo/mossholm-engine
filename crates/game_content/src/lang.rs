//! Language files (ADR 0073): the words of a pack, one file per language.
//!
//! `assets/lang/<code>.ron` gives, by key, what the player reads. Nothing else in a pack holds a
//! text to translate: a setting, an action or a screen names a key, or has one made from its own
//! name. The files are the client's alone, in neither the content hash nor the wire.
//!
//! A text is looked for in the language chosen, then in English, then the key itself is shown
//! ([`Languages::say`]). The English of the engine pack is also built in ([`built_in`]), so the
//! game always has its own words. A text may have parts in a role's colour, and pictures of items ([`Span`]).
//!
//! A pack is untrusted: sizes, counts and characters are checked while its file is read. A file
//! that breaks a rule is left out alone, with its error.

use std::collections::BTreeMap;
use std::fmt::{self, Display};
use std::marker::PhantomData;
use std::sync::LazyLock;

use serde::Deserialize;
use serde::de::{Deserializer, Error as _, MapAccess, Visitor};

use crate::{
    ContentError, file_stem,
    pack::{ENGINE_PACK_ID, is_valid_pack_id},
    parse_ron_with,
};

mod notes;
mod plural;
mod rich;
#[cfg(test)]
mod tests;

pub use notes::language_notes;
pub use plural::PluralRule;
pub use rich::{MAX_ROLE_BYTES, Span, is_role, plain};

/// The language every other one falls back to.
pub const FALLBACK_LANGUAGE: &str = "en";
/// The most bytes one language file may have, checked before it is parsed.
pub const MAX_LANGUAGE_FILE_BYTES: usize = 1024 * 1024;
/// The most language files one pack may have.
pub const MAX_LANGUAGE_FILES: usize = 128;
/// The most texts one file may have, and the most texts with plurals.
pub const MAX_LANGUAGE_TEXTS: usize = 8192;
/// The most arguments a text names, as many as a server's reply may carry.
pub const MAX_TEXT_ARGS: usize = 8;
/// The most characters of one text.
pub const MAX_TEXT_CHARS: usize = 1000;
/// The most bytes of a key.
pub const MAX_TEXT_KEY_BYTES: usize = 160;
/// Longest name of a language, in characters.
const MAX_LANGUAGE_NAME: usize = 48;

/// The engine pack's English file, for a client whose content folder has none and for the
/// server's own console.
pub const ENGINE_ENGLISH: &str = include_str!("../../../content/mossholm/assets/lang/en.ron");

/// Whether `key` names a text: `pack.path`, each part of `[a-z0-9_]`, with two parts or more.
#[must_use]
pub fn is_text_key(key: &str) -> bool {
    key.len() <= MAX_TEXT_KEY_BYTES && key.contains('.') && key.split('.').all(is_valid_pack_id)
}

/// Whether `code` names a language: 2 to 16 of `[a-z0-9_]` (`en`, `pt_br`).
#[must_use]
pub fn is_language_code(code: &str) -> bool {
    (2..=16).contains(&code.len()) && is_valid_pack_id(code)
}

/// The pack a key belongs to.
fn namespace(key: &str) -> &str {
    key.split_once('.').map_or(key, |(pack, _)| pack)
}

/// Contents of a language file:
///
/// ```ron
/// (
///     name: "English",
///     plural: One,
///     texts: {
///         "my_mod.setting.glow": "Glow",
///         "my_mod.greeting": "Welcome, {0}!",
///     },
///     plurals: {
///         "my_mod.found": (one: "{0} mark found", other: "{0} marks found"),
///     },
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LanguageFile {
    /// The language as its speakers call it; the engine pack's file has the last word.
    #[serde(default)]
    name: Option<Line>,
    /// How this language counts, for `plurals`.
    #[serde(default)]
    plural: PluralRule,
    /// Each text by its key; `{0}`, `{1}`... stand for what the game puts in it. `<warning>words</>` gives words the
    /// colour of a role of the theme, `<item:my_mod:thing>` is the picture of an item and `<name:my_mod:thing>` its name;
    /// `<item:{0}>` that of the item put there.
    #[serde(default)]
    texts: Table<Line>,
    /// The texts whose words follow a number, their argument `{0}`.
    #[serde(default)]
    plurals: Table<Forms>,
}

/// One text, its characters checked as it is read.
#[derive(Clone, PartialEq, Debug)]
struct Line(String);

impl<'de> Deserialize<'de> for Line {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let count = text.chars().count();
        if !(1..=MAX_TEXT_CHARS).contains(&count) {
            return Err(D::Error::custom(format!(
                "a text of {count} characters, expected 1 to {MAX_TEXT_CHARS}"
            )));
        }
        if let Some(refused) = text.chars().find(|&c| is_refused(c)) {
            return Err(D::Error::custom(format!(
                "a text cannot hold the character {}",
                refused.escape_unicode()
            )));
        }
        Ok(Self(text))
    }
}

/// Control characters but the line break, and those that turn the direction of the text around
/// them: a text could then show other words than it holds.
fn is_refused(c: char) -> bool {
    (c.is_control() && c != '\n') || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The forms of a counted text. A form the language's rule asks for and the file does not give is
/// `other`.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Forms {
    #[serde(default)]
    zero: Option<Line>,
    #[serde(default)]
    one: Option<Line>,
    #[serde(default)]
    two: Option<Line>,
    #[serde(default)]
    few: Option<Line>,
    #[serde(default)]
    many: Option<Line>,
    other: Line,
}

/// A map from key to text that refuses a key given twice (RON alone keeps the last one) and stops
/// at [`MAX_LANGUAGE_TEXTS`].
#[derive(Clone, PartialEq, Debug)]
struct Table<T>(BTreeMap<String, T>);

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Table<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Entries<T> {
            type Value = Table<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map from key to text")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut table = BTreeMap::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !is_text_key(&key) {
                        return Err(A::Error::custom(format!(
                            "`{key}` is not a key: expected `pack.path` with `[a-z0-9_]` parts, \
                             {MAX_TEXT_KEY_BYTES} bytes at most"
                        )));
                    }
                    if table.contains_key(&key) {
                        return Err(A::Error::custom(format!("`{key}` is given twice")));
                    }
                    if table.len() == MAX_LANGUAGE_TEXTS {
                        return Err(A::Error::custom(format!(
                            "more than {MAX_LANGUAGE_TEXTS} texts"
                        )));
                    }
                    let text = map.next_value()?;
                    table.insert(key, text);
                }
                Ok(Table(table))
            }
        }

        deserializer.deserialize_map(Entries(PhantomData))
    }
}

/// One text of a language, and how it follows a number.
#[derive(Clone, PartialEq, Debug)]
enum Phrase {
    Plain(Line),
    Counted(PluralRule, Box<Forms>),
}

impl Phrase {
    /// The words for `args`, the first of which counts.
    fn words(&self, args: &[String]) -> &str {
        match self {
            Self::Plain(line) => &line.0,
            Self::Counted(rule, forms) => {
                // What is no whole number takes the general form.
                let count = args.first().and_then(|count| count.parse::<u64>().ok());
                let form = count.and_then(|count| rule.form(count).of(forms));
                &form.unwrap_or(&forms.other).0
            }
        }
    }

    /// Every way it may be worded.
    fn forms(&self) -> Vec<&str> {
        match self {
            Self::Plain(line) => vec![line.0.as_str()],
            Self::Counted(_, forms) => {
                let some = [&forms.zero, &forms.one, &forms.two, &forms.few, &forms.many];
                some.into_iter()
                    .flatten()
                    .chain([&forms.other])
                    .map(|line| line.0.as_str())
                    .collect()
            }
        }
    }
}

/// The argument `text` starts with: `{0}` to `{7}`, as many as a server's reply may carry. Any
/// other brace is only a brace.
fn argument(text: &str) -> Option<usize> {
    match text.as_bytes() {
        [b'{', digit @ b'0'..=b'7', b'}', ..] => Some(usize::from(digit - b'0')),
        _ => None,
    }
}

/// The arguments `text` names, in their order there.
fn arguments(text: &str) -> impl Iterator<Item = usize> {
    text.match_indices('{')
        .filter_map(move |(at, _)| argument(text.get(at..)?))
}

/// `text` with its arguments, in one pass: an argument that holds `{0}` stays as it is.
#[must_use]
pub fn fill(text: &str, args: &[String]) -> String {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        let (before, from) = rest.split_at(at);
        filled.push_str(before);
        let (written, read) = match argument(from).and_then(|index| args.get(index)) {
            Some(arg) => (arg.as_str(), "{0}".len()),
            None => ("{", "{".len()),
        };
        filled.push_str(written);
        rest = from.get(read..).unwrap_or_default();
    }
    filled.push_str(rest);
    filled
}

/// One pack's language files as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct LanguageSource<'a, S> {
    /// Its folder as messages show it.
    pub dir: &'a str,
    pub pack: &'a str,
    /// `assets/lang/`: `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// A language file that holds.
#[derive(Clone, PartialEq, Debug)]
pub struct PackLanguage {
    /// The file as messages show it.
    file: String,
    pack: String,
    code: String,
    name: Option<String>,
    texts: BTreeMap<String, Phrase>,
}

impl PackLanguage {
    fn parse(file: String, pack: &str, code: &str, src: &str) -> Result<Self, ContentError> {
        // implicit_some: the file writes `one: "..."`, not `one: Some("...")`.
        let options = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
        let read: LanguageFile = match parse_ron_with(&options, src) {
            Ok(read) => read,
            Err(error) => return Err(ContentError::Parse { file, error }),
        };
        let error = |message: String| ContentError::Language {
            at: file.clone(),
            message,
        };
        let name = read.name.map(|name| name.0);
        if let Some(name) = &name
            && (name.chars().count() > MAX_LANGUAGE_NAME || name.contains('\n'))
        {
            return Err(error(format!(
                "name: expected one line of at most {MAX_LANGUAGE_NAME} characters"
            )));
        }
        let mut texts: BTreeMap<String, Phrase> = read
            .texts
            .0
            .into_iter()
            .map(|(key, line)| (key, Phrase::Plain(line)))
            .collect();
        for (key, forms) in read.plurals.0 {
            if texts.contains_key(&key) {
                return Err(error(format!("`{key}` is in both `texts` and `plurals`")));
            }
            texts.insert(key, Phrase::Counted(read.plural, Box::new(forms)));
        }
        Ok(Self {
            file,
            pack: pack.to_owned(),
            code: code.to_owned(),
            name,
            texts,
        })
    }
}

/// Reads the language files of `packs`: those that hold, and an error for each one left out.
#[must_use]
pub fn parse_languages<S: AsRef<str>>(
    packs: &[LanguageSource<'_, S>],
) -> (Vec<PackLanguage>, Vec<ContentError>) {
    let mut read = Vec::new();
    let mut errors = Vec::new();
    for pack in packs {
        let dir = format!("{}/assets/lang", pack.dir);
        if pack.files.len() > MAX_LANGUAGE_FILES {
            errors.push(ContentError::Language {
                at: dir.clone(),
                message: format!(
                    "{} files, only the first {MAX_LANGUAGE_FILES} are read",
                    pack.files.len()
                ),
            });
        }
        for (name, src) in pack.files.iter().take(MAX_LANGUAGE_FILES) {
            let (name, src) = (name.as_ref(), src.as_ref());
            let file = format!("{dir}/{name}");
            let Some(code) = file_stem(name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let refused = if !is_language_code(code) {
                Some(
                    "a file is named after its language, 2 to 16 characters (`pt_br.ron`)"
                        .to_owned(),
                )
            } else if src.len() > MAX_LANGUAGE_FILE_BYTES {
                Some(format!(
                    "{} bytes, at most {MAX_LANGUAGE_FILE_BYTES}",
                    src.len()
                ))
            } else {
                None
            };
            if let Some(message) = refused {
                errors.push(ContentError::Language { at: file, message });
                continue;
            }
            match PackLanguage::parse(file, pack.pack, code, src) {
                Ok(language) => read.push(language),
                Err(error) => errors.push(error),
            }
        }
    }
    (read, errors)
}

#[derive(Clone, PartialEq, Debug, Default)]
struct Language {
    name: Option<String>,
    texts: BTreeMap<String, Phrase>,
}

/// Every text of the packs together, by language.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Languages(BTreeMap<String, Language>);

/// The engine's English alone.
static BUILT_IN: LazyLock<Languages> = LazyLock::new(|| Languages::merge(&[]));

/// The engine's own words, in English: what is left when no file could be read, and the words of
/// the server's console.
#[must_use]
pub fn built_in() -> &'static Languages {
    &BUILT_IN
}

impl Languages {
    /// Puts `files` together. A key's own pack has the last word on it; another pack only gives
    /// the texts its own leaves out in that language, the first in the order of `files`. So a pack
    /// may translate another, never change its words.
    #[must_use]
    pub fn merge(files: &[PackLanguage]) -> Self {
        let file = format!("{ENGINE_PACK_ID}/assets/lang/{FALLBACK_LANGUAGE}.ron");
        // It parses: `the_built_in_english_parses` reads this very text.
        let engine =
            PackLanguage::parse(file, ENGINE_PACK_ID, FALLBACK_LANGUAGE, ENGINE_ENGLISH).ok();
        let mut languages = BTreeMap::<String, Language>::new();
        for own in [true, false] {
            for file in files.iter().chain(&engine) {
                let language = languages.entry(file.code.clone()).or_default();
                if language.name.is_none() || (own && file.pack == ENGINE_PACK_ID) {
                    language.name = file.name.clone().or(language.name.take());
                }
                for (key, phrase) in &file.texts {
                    if (namespace(key) == file.pack) == own && !language.texts.contains_key(key) {
                        language.texts.insert(key.clone(), phrase.clone());
                    }
                }
            }
        }
        Self(languages)
    }

    /// The languages found, by code, each with its name (its code when no file gives one).
    pub fn names(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(code, language)| {
            let name = language.name.as_deref().unwrap_or(code);
            (code.as_str(), name)
        })
    }

    /// Whether `key` has a text in `language` or in English.
    #[must_use]
    pub fn has(&self, language: &str, key: &str) -> bool {
        self.phrases(language, key).next().is_some()
    }

    /// The text `key` in `language`, then in English.
    fn phrases<'a>(&'a self, language: &'a str, key: &'a str) -> impl Iterator<Item = &'a Phrase> {
        [language, FALLBACK_LANGUAGE]
            .into_iter()
            .filter_map(move |code| self.0.get(code)?.texts.get(key))
    }

    /// The text `key` in `language` with its arguments, else in English, else the key and its
    /// arguments as they are. A text that names an argument it is not given (a mistake, or the
    /// reply of a server of another version) is passed over: it would show its `{1}`.
    #[must_use]
    pub fn say(&self, language: &str, key: &str, args: &[&dyn Display]) -> String {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        match self.words(language, key, &args) {
            // No tag is without one.
            Some(words) if !words.contains('<') => fill(words, &args),
            Some(_) => rich::plain(&self.rich(language, key, &args)),
            None => unknown(key, &args),
        }
    }

    /// As [`Self::say`], with the roles and the pictures of the text.
    #[must_use]
    pub fn rich(&self, language: &str, key: &str, args: &[String]) -> Vec<Span> {
        match self.words(language, key, args) {
            Some(words) => rich::spans(words, args, |item| self.name(language, "item", item)),
            None => vec![Span::plain(unknown(key, args))],
        }
    }

    /// The words of `key` for `args`, before anything is put in them.
    fn words<'a>(&'a self, language: &'a str, key: &'a str, args: &[String]) -> Option<&'a str> {
        self.phrases(language, key)
            .map(|phrase| phrase.words(args))
            .find(|words| arguments(words).all(|index| index < args.len()))
    }

    /// What a player reads of the `kind` of thing whose id is `id` (`pack:path`): the text `pack.kind.path`, without its
    /// tags, else the words of its path.
    #[must_use]
    pub fn name(&self, language: &str, kind: &str, id: &str) -> String {
        let (pack, path) = id.split_once(':').unwrap_or(("", id));
        match self.words(language, &format!("{pack}.{kind}.{path}"), &[]) {
            // A name in a name is its id: it cannot name itself for ever.
            Some(words) => rich::plain(&rich::spans(words, &[], str::to_owned)),
            None => in_words(path),
        }
    }
}

/// What is said of a text no file has.
fn unknown(key: &str, args: &[String]) -> String {
    if args.is_empty() {
        key.to_owned()
    } else {
        format!("{key}: {}", args.join(", "))
    }
}

/// `two_words` as `Two words`.
#[must_use]
pub fn in_words(path: &str) -> String {
    let words = path.replace(['_', '/'], " ");
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}
