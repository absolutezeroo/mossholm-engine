//! Roles, pictures and names of items in a text (`docs/specs/rich-text.md`): `<warning>Worn out</>`,
//! `<item:ns:thing>`, `<name:{0}>`. They are the text's alone: an argument is shown as it is, whatever it holds. What
//! is not one of them stays as it is written.

use std::collections::BTreeSet;

use game_voxel::registry::is_valid_name;

use super::{Phrase, argument, fill};
use crate::pack::is_valid_pack_id;

/// The most bytes of a role's name.
pub const MAX_ROLE_BYTES: usize = 32;

const CLOSES: &str = "</>";

/// A part of a text, as it is shown.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Span {
    /// Words, in the colour the theme gives to their role if they have one.
    Words { words: String, role: Option<String> },
    /// The picture of the item of this name. `name` is what to say while it has none; nothing when the text names it.
    Item { item: String, name: Option<String> },
}

impl Span {
    /// Words in the colour of what is around them.
    #[must_use]
    pub fn plain(words: impl Into<String>) -> Self {
        Self::Words {
            words: words.into(),
            role: None,
        }
    }
}

/// Whether `name` is one a role may have.
#[must_use]
pub fn is_role(name: &str) -> bool {
    name.len() <= MAX_ROLE_BYTES && is_valid_pack_id(name)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Piece<'a> {
    Words(&'a str),
    /// The item's name, or the argument that gives it.
    Picture(&'a str),
    Name(&'a str),
}

/// What a tag at the start of a text is, with how many bytes it takes.
enum Tag<'a> {
    Piece(Piece<'a>, usize),
    Opens(&'a str, usize),
}

/// The tag `text` starts with; `within`: a role is open, and no other opens in it.
fn tag(text: &str, within: bool) -> Option<Tag<'_>> {
    let end = text.find('>')?;
    let inside = text.get(1..end)?;
    let taken = end + 1;
    let of_item =
        |item: &str| is_valid_name(item) || (argument(item).is_some() && item.len() == "{0}".len());
    if let Some(item) = inside.strip_prefix("item:").filter(|item| of_item(item)) {
        return Some(Tag::Piece(Piece::Picture(item), taken));
    }
    if let Some(item) = inside.strip_prefix("name:").filter(|item| of_item(item)) {
        return Some(Tag::Piece(Piece::Name(item), taken));
    }
    let opens = !within && is_role(inside) && text.get(taken..)?.contains(CLOSES);
    opens.then_some(Tag::Opens(inside, taken))
}

/// The pieces of `text`, each with its role.
fn pieces(text: &str) -> Vec<(Option<&str>, Piece<'_>)> {
    let mut found = Vec::new();
    let mut role = None;
    // The words not told yet: `rest` begins with them, and they are `read` bytes long.
    let (mut rest, mut read) = (text, 0);
    while let Some(at) = rest.get(read..).and_then(|left| left.find('<')) {
        let at = read + at;
        let (words, from) = rest.split_at(at);
        let (next, taken) = if role.is_some() && from.starts_with(CLOSES) {
            (None, CLOSES.len())
        } else {
            match tag(from, role.is_some()) {
                Some(Tag::Piece(piece, taken)) => (Some(piece), taken),
                Some(Tag::Opens(name, taken)) => {
                    if !words.is_empty() {
                        found.push((role, Piece::Words(words)));
                    }
                    role = Some(name);
                    (rest, read) = (from.get(taken..).unwrap_or_default(), 0);
                    continue;
                }
                // Only a bracket: it is of the words.
                None => {
                    read = at + 1;
                    continue;
                }
            }
        };
        if !words.is_empty() {
            found.push((role, Piece::Words(words)));
        }
        match next {
            Some(piece) => found.push((role, piece)),
            None => role = None,
        }
        (rest, read) = (from.get(taken..).unwrap_or_default(), 0);
    }
    if !rest.is_empty() {
        found.push((role, Piece::Words(rest)));
    }
    found
}

/// `text` with its arguments, as it is shown; `name` gives the name of an item in the reader's language.
pub(super) fn spans(text: &str, args: &[String], name: impl Fn(&str) -> String) -> Vec<Span> {
    let pieces = pieces(text);
    // The item a tag is of; what an argument holds where that is no item's name.
    let item = |said: &str| match argument(said) {
        Some(index) => {
            let arg = args.get(index).map_or(said, String::as_str);
            if is_valid_name(arg) {
                Ok(arg.to_owned())
            } else {
                Err(arg.to_owned())
            }
        }
        None => Ok(said.to_owned()),
    };
    let named: BTreeSet<String> = (pieces.iter())
        .filter_map(|(_, piece)| match piece {
            Piece::Name(said) => item(said).ok(),
            _ => None,
        })
        .collect();
    (pieces.into_iter())
        .map(|(role, piece)| {
            let words = |words: String| Span::Words {
                words,
                role: role.map(str::to_owned),
            };
            match piece {
                Piece::Words(text) => words(fill(text, args)),
                Piece::Name(said) => words(item(said).map_or_else(|arg| arg, |item| name(&item))),
                Piece::Picture(said) => match item(said) {
                    Ok(item) => Span::Item {
                        name: (!named.contains(&item)).then(|| name(&item)),
                        item,
                    },
                    Err(arg) => words(arg),
                },
            }
        })
        .collect()
}

/// What `spans` say where nothing but words is shown.
#[must_use]
pub fn plain(spans: &[Span]) -> String {
    (spans.iter())
        .map(|span| match span {
            Span::Words { words, .. } => words.as_str(),
            Span::Item { name, .. } => name.as_deref().unwrap_or_default(),
        })
        .collect()
}

/// The roles, the pictures and the names a text has, whatever its form, as they are written.
pub(super) fn tags(phrase: &Phrase) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for form in phrase.forms() {
        for (role, piece) in pieces(form) {
            found.extend(role.map(|role| format!("<{role}>")));
            match piece {
                Piece::Words(_) => {}
                Piece::Picture(item) => {
                    found.insert(format!("<item:{item}>"));
                }
                Piece::Name(item) => {
                    found.insert(format!("<name:{item}>"));
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str, args: &[&str]) -> Vec<Span> {
        let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
        spans(text, &args, |item| format!("[{item}]"))
    }

    fn role(role: &str, words: &str) -> Span {
        Span::Words {
            words: words.to_owned(),
            role: Some(role.to_owned()),
        }
    }

    fn item(item: &str, name: Option<&str>) -> Span {
        Span::Item {
            item: item.to_owned(),
            name: name.map(str::to_owned),
        }
    }

    #[test]
    fn a_text_has_roles_pictures_and_names() {
        assert_eq!(
            shown(
                "Needs <warning>{0} <name:{1}></> <item:{1}>!",
                &["3", "ns:coin"]
            ),
            [
                Span::plain("Needs "),
                role("warning", "3 "),
                role("warning", "[ns:coin]"),
                Span::plain(" "),
                item("ns:coin", None),
                Span::plain("!"),
            ]
        );
        assert_eq!(
            shown("<item:ns:a>", &[]),
            [item("ns:a", Some("[ns:a]"))],
            "nothing else says what it is"
        );
        assert_eq!(shown("", &[]), []);
        assert_eq!(
            plain(&shown("<bonus>+{0}</> <item:ns:a>", &["5"])),
            "+5 [ns:a]"
        );
    }

    /// What is put in a text is no tag, and gives no other item than the one it names.
    #[test]
    fn an_argument_is_shown_as_it_is() {
        assert_eq!(
            shown("{0}: <strong>{1}</>", &["<warning>me</>", "{0}<item:ns:a>"]),
            [
                Span::plain("<warning>me</>: "),
                role("strong", "{0}<item:ns:a>")
            ]
        );
        for wrong in ["no item", "", "<item:ns:a>"] {
            assert_eq!(shown("<item:{0}>", &[wrong]), [Span::plain(wrong)]);
            assert_eq!(shown("<name:{0}>", &[wrong]), [Span::plain(wrong)]);
        }
    }

    #[test]
    fn what_is_no_tag_stays_as_it_is_written() {
        for text in [
            "a < b",
            "<b>never closed",
            "</>",
            "<",
            "<item:",
            "<item:?>",
            "<item:{12}>",
            "<Big>x</>",
            "press <shift>",
            "é<è>",
        ] {
            let said: String = plain(&shown(text, &[]));
            assert_eq!(said, text);
        }
        assert_eq!(
            shown("<a>1<b>2</>3</>", &[]),
            [role("a", "1<b>2"), Span::plain("3</>")]
        );
        assert_eq!(shown("<a>1 < 2</>", &[]), [role("a", "1 < 2")]);
    }

    /// Whatever is written, nothing of it is lost nor cut in a character.
    #[test]
    fn any_text_is_read_to_its_end() {
        let parts = [
            "<",
            ">",
            "</>",
            "a",
            "é",
            "<a>",
            "<item:ns:a>",
            "{0}",
            "<name:",
            ":",
        ];
        for first in parts {
            for second in parts {
                for third in parts {
                    for last in parts {
                        let text = [first, second, third, last].concat();
                        let words: usize = pieces(&text)
                            .iter()
                            .map(|(_, piece)| match piece {
                                Piece::Words(words) => words.len(),
                                Piece::Picture(item) | Piece::Name(item) => item.len(),
                            })
                            .sum();
                        assert!(words <= text.len(), "{text}");
                    }
                }
            }
        }
    }
}
