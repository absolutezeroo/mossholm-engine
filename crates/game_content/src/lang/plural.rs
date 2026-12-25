//! How a language counts: the form a text takes after a whole number. The rules are those of the
//! Unicode CLDR for whole numbers; a new one is added when a language needs it.

use serde::Deserialize;

use super::{Forms, Line};

/// The rule of a language, named by the file (`plural: One`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum PluralRule {
    /// One form for every number (Japanese, Chinese, Korean).
    Same,
    /// 1 is alone: English, German, Spanish, Italian, Dutch, Swedish.
    #[default]
    One,
    /// 0 and 1 go together: French, Brazilian Portuguese.
    ZeroOne,
    /// Russian, Ukrainian, Serbian: `one` for 1, 21, 31, `few` for 2 to 4, 22 to 24, else `many`.
    EastSlavic,
    /// Polish: `one` for 1 alone, `few` for 2 to 4, 22 to 24, else `many`.
    Polish,
    /// Czech, Slovak: `one`, `few` for 2 to 4.
    Czech,
    /// Romanian: `one`, `few` for 0 and what ends by 01 to 19.
    Romanian,
    /// Lithuanian: `one` for 1, 21, 31, `few` for 2 to 9, 22 to 29.
    Lithuanian,
    /// Slovenian: `one`, `two`, `few` by the last two digits.
    Slovenian,
    /// Arabic: all six forms.
    Arabic,
}

/// Which of the [`Forms`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Form {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl Form {
    /// Its text, if the file gives it.
    pub(super) fn of(self, forms: &Forms) -> Option<&Line> {
        match self {
            Self::Zero => forms.zero.as_ref(),
            Self::One => forms.one.as_ref(),
            Self::Two => forms.two.as_ref(),
            Self::Few => forms.few.as_ref(),
            Self::Many => forms.many.as_ref(),
            Self::Other => Some(&forms.other),
        }
    }
}

impl PluralRule {
    pub(super) fn form(self, count: u64) -> Form {
        let (tens, hundreds) = (count % 10, count % 100);
        let few = matches!(tens, 2..=4) && !matches!(hundreds, 12..=14);
        match self {
            Self::Same => Form::Other,
            Self::One => match count {
                1 => Form::One,
                _ => Form::Other,
            },
            Self::ZeroOne => match count {
                0 | 1 => Form::One,
                _ => Form::Other,
            },
            Self::EastSlavic if tens == 1 && hundreds != 11 => Form::One,
            Self::Polish if count == 1 => Form::One,
            Self::EastSlavic | Self::Polish if few => Form::Few,
            Self::EastSlavic | Self::Polish => Form::Many,
            Self::Czech => match count {
                1 => Form::One,
                2..=4 => Form::Few,
                _ => Form::Other,
            },
            Self::Romanian => match (count, hundreds) {
                (1, _) => Form::One,
                (0, _) | (_, 1..=19) => Form::Few,
                _ => Form::Other,
            },
            Self::Lithuanian => match (tens, hundreds) {
                (_, 11..=19) | (0, _) => Form::Other,
                (1, _) => Form::One,
                _ => Form::Few,
            },
            Self::Slovenian => match hundreds {
                1 => Form::One,
                2 => Form::Two,
                3 | 4 => Form::Few,
                _ => Form::Other,
            },
            Self::Arabic => match (count, hundreds) {
                (0, _) => Form::Zero,
                (1, _) => Form::One,
                (2, _) => Form::Two,
                (_, 3..=10) => Form::Few,
                (_, 11..=99) => Form::Many,
                _ => Form::Other,
            },
        }
    }
}
