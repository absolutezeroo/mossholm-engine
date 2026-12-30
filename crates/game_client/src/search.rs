//! Finding things by words a player types, and putting them in the order a reader expects. Nothing of what is
//! searched is known here: any list may use it.
//!
//! What is searched is made ready once by [`folded`], and what is typed goes through the same: upper case,
//! accents and the number of spaces count for nothing. [`Words`] are then found by plain comparison, letter for
//! letter: nothing typed has a meaning of its own.

use std::cmp::Ordering;

/// The most characters worth typing in a search.
pub(crate) const MAX_SEARCH_CHARS: usize = 64;

/// `text` as searches compare it: lower case, without accents, one space between words and none around.
pub(crate) fn folded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        let before = out.len();
        if before > 0 {
            out.push(' ');
        }
        let start = out.len();
        for letter in word.chars().flat_map(char::to_lowercase) {
            match plain(letter) {
                Some(plain) => out.push_str(plain),
                None => out.push(letter),
            }
        }
        // An accent alone is no word.
        if out.len() == start {
            out.truncate(before);
        }
    }
    out
}

/// A lower case letter without its accent, for the Latin alphabets; `None` for one that is as it is.
fn plain(letter: char) -> Option<&'static str> {
    Some(match letter {
        // An accent written after its letter.
        '\u{300}'..='\u{36f}' => "",
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ŧ' | 'ț' => "t",
        'þ' => "th",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

/// What a player looks for: each of the words typed, in any order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Words(Vec<String>);

impl Words {
    pub(crate) fn of(typed: &str) -> Self {
        let typed: String = typed.chars().take(MAX_SEARCH_CHARS).collect();
        let words = folded(&typed);
        Self(
            words
                .split(' ')
                .filter(|word| !word.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    }

    /// Nothing is looked for: everything is found.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether each word is somewhere in `folded`, which went through [`folded`].
    pub(crate) fn are_in(&self, folded: &str) -> bool {
        self.are_among(|word| folded.contains(word))
    }

    /// Whether `has` each word: for what is searched in several texts at once.
    pub(crate) fn are_among(&self, has: impl Fn(&str) -> bool) -> bool {
        self.0.iter().all(|word| has(word))
    }
}

/// `a` and `b`, both [`folded`], as a reader orders them: numbers by their value, the rest letter by letter. Equal
/// only for texts that say the same, `7` and `007` being so: the caller has its own last word.
pub(crate) fn natural(mut a: &str, mut b: &str) -> Ordering {
    loop {
        let ((number_a, rest_a), (number_b, rest_b)) = (number(a), number(b));
        let order = if number_a.is_empty() || number_b.is_empty() {
            let (mut letters_a, mut letters_b) = (a.chars(), b.chars());
            let order = match (letters_a.next(), letters_b.next()) {
                (None, None) => return Ordering::Equal,
                (letter_a, letter_b) => letter_a.cmp(&letter_b),
            };
            (a, b) = (letters_a.as_str(), letters_b.as_str());
            order
        } else {
            (a, b) = (rest_a, rest_b);
            let value = |number: &'_ str| number.trim_start_matches('0').len();
            (value(number_a).cmp(&value(number_b))).then_with(|| {
                number_a
                    .trim_start_matches('0')
                    .cmp(number_b.trim_start_matches('0'))
            })
        };
        if order.is_ne() {
            return order;
        }
    }
}

/// The digits `text` starts with, and what follows.
fn number(text: &str) -> (&str, &str) {
    let end = text
        .find(|letter: char| !letter.is_ascii_digit())
        .unwrap_or(text.len());
    text.split_at(end)
}

#[cfg(test)]
mod tests;
