//! The lists of the open screen as the server told them (`docs/specs/screen-lists.md`): a copy of their rows, which goes
//! with the screen. What is in a row by its name, for the look, is said here; which one is chosen is [`super::asked`]'s,
//! which of them are shown and in what order [`arranged`]'s.

use std::collections::BTreeMap;
use std::sync::Arc;

use game_content::screens::{ListDef, ScreenDef, ValueDef, ValueKind};
use game_protocol::{ListRow, RowNumber, RowSays, ScreenValue};
use game_voxel::ItemTypeId;

use super::asked::{NOT_ALLOWED, Said};
use crate::ui::long::RowKey;

mod arranged;

use arranged::Arrangement;

/// A row: the place of its list in the screen's definition, and its number.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct RowAt {
    pub(super) list: u8,
    pub(super) number: RowNumber,
}

/// What a `Text` shows of a row.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum InRow<'a> {
    Words(String),
    /// The name of an item.
    Item(ItemTypeId),
    /// Why it is refused.
    Why(Said<'a>),
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Stage {
    /// Nothing is shown in it yet.
    #[default]
    Untold,
    /// Its rows come.
    Loading,
    Loaded,
}

#[derive(Clone, Debug)]
struct Row {
    /// Its number, as a list on the screen knows its items.
    id: Arc<str>,
    says: RowSays,
    /// What a search reads of it, column by column, once one did.
    read: Option<Vec<String>>,
}

#[derive(Clone, Debug)]
struct List {
    name: String,
    columns: Vec<ValueDef>,
    reasons: Vec<String>,
    stage: Stage,
    rows: BTreeMap<RowNumber, Row>,
    /// How often other rows were to be shown, or in another order.
    changes: u32,
    arranged: Arrangement,
}

impl List {
    fn new(list: &ListDef) -> Self {
        Self {
            name: list.name.clone(),
            columns: list.columns.clone(),
            reasons: list.reasons.clone(),
            stage: Stage::Untold,
            rows: BTreeMap::new(),
            changes: 0,
            arranged: Arrangement::new(list),
        }
    }

    /// Whether `says` has a value of its kind for each column.
    fn fits(&self, says: &RowSays) -> bool {
        let values = says.columns.as_slice();
        values.len() == self.columns.len()
            && (self.columns.iter().zip(values)).all(|(column, value)| {
                matches!(
                    (column.kind, value),
                    (ValueKind::Number { .. }, ScreenValue::Number(_))
                        | (ValueKind::Flag, ScreenValue::Flag(_))
                        | (ValueKind::Text { .. }, ScreenValue::Text(_))
                        | (ValueKind::Item, ScreenValue::Item(_))
                )
            })
    }

    /// The column `name` of the row `number`, with its kind.
    fn column(&self, number: RowNumber, name: &str) -> Option<(ValueKind, &ScreenValue)> {
        let place = self.columns.iter().position(|column| column.name == name)?;
        let value = self.rows.get(&number)?.says.columns.as_slice().get(place)?;
        Some((self.columns.get(place)?.kind, value))
    }
}

/// The lists of the open screen, by their places in its definition.
#[derive(Clone, Debug, Default)]
pub(super) struct Rows(Vec<List>);

impl Rows {
    /// Those of `definition`, nothing shown in any.
    pub(super) fn new(definition: &ScreenDef) -> Self {
        Self(definition.lists.iter().map(List::new).collect())
    }

    fn list(&self, list: u8) -> Option<&List> {
        self.0.get(usize::from(list))
    }

    fn list_mut(&mut self, list: u8) -> Option<&mut List> {
        self.0.get_mut(usize::from(list))
    }

    /// The server shows something in a list: it is empty, and its rows come. `false` for a list the screen has not.
    pub(super) fn shown(&mut self, list: u8) -> bool {
        let Some(list) = self.list_mut(list) else {
            return false;
        };
        list.stage = Stage::Loading;
        list.rows.clear();
        list.arranged.touched();
        list.changes = list.changes.wrapping_add(1);
        true
    }

    /// Rows are new, or changed. One that is not of the list's columns is left out: `false` then.
    pub(super) fn told(&mut self, list: u8, loaded: bool, rows: Vec<ListRow>) -> bool {
        let Some(list) = self.list_mut(list) else {
            return false;
        };
        let mut all = true;
        for ListRow { number, says } in rows {
            if !list.fits(&says) {
                all = false;
            } else if let Some(row) = list.rows.get_mut(&number) {
                (row.says, row.read) = (says, None);
                list.arranged.touched();
            } else {
                let id = Arc::from(number.0.to_string());
                let read = None;
                list.rows.insert(number, Row { id, says, read });
                list.arranged.touched();
                list.changes = list.changes.wrapping_add(1);
            }
        }
        if loaded {
            list.stage = Stage::Loaded;
        }
        all
    }

    /// Rows are there no more.
    pub(super) fn gone(&mut self, list: u8, rows: &[RowNumber]) -> bool {
        let Some(list) = self.list_mut(list) else {
            return false;
        };
        for number in rows {
            if list.rows.remove(number).is_some() {
                list.arranged.touched();
                list.changes = list.changes.wrapping_add(1);
            }
        }
        true
    }

    /// How often the list was to show other rows, or in another order: the same, and its keys are.
    pub(super) fn changes(&self, list: u8) -> u32 {
        self.list(list).map_or(0, |list| list.changes)
    }

    /// The rows of the list that are shown, in the order they are.
    pub(super) fn keys(&self, list: u8) -> Arc<[RowKey]> {
        self.list(list).map_or_else(|| Arc::from([]), List::keys)
    }

    /// Whether `condition` is a state of a list that holds: `<list>.loading`, `<list>.empty`, and those of what the player
    /// makes of it.
    pub(super) fn holds(&self, condition: &str) -> bool {
        let Some((of, state)) = condition.split_once('.') else {
            return false;
        };
        let list = self.0.iter().find(|list| list.name == of);
        list.is_some_and(|list| match state {
            "loading" => list.stage == Stage::Loading,
            "empty" => list.stage == Stage::Loaded && list.rows.is_empty(),
            state => list.is_arranged(state),
        })
    }

    /// The place of the reason nobody may choose the row, if there is one.
    pub(super) fn refused(&self, at: RowAt) -> Option<u8> {
        self.list(at.list)?.rows.get(&at.number)?.says.refused
    }

    /// Whether the row is there and may be chosen.
    pub(super) fn allows(&self, at: RowAt) -> bool {
        let row = self
            .list(at.list)
            .and_then(|list| list.rows.get(&at.number));
        row.is_some_and(|row| row.says.refused.is_none())
    }

    /// Whether `condition` holds of the row, `chosen` being the one chosen in its list; `None` for a name that is of no
    /// row.
    pub(super) fn holds_of(
        &self,
        at: RowAt,
        condition: &str,
        chosen: Option<RowNumber>,
    ) -> Option<bool> {
        let is_chosen = chosen == Some(at.number);
        match condition {
            "chosen" => Some(is_chosen),
            "other" => Some(!is_chosen),
            "allowed" => Some(self.refused(at).is_none()),
            "refused" => Some(self.refused(at).is_some()),
            column => match self.list(at.list)?.column(at.number, column)?.1 {
                ScreenValue::Flag(flag) => Some(*flag),
                _ => None,
            },
        }
    }

    /// What `value` says of the row; `None` for a name that is of no row.
    pub(super) fn says(&self, at: RowAt, value: &str) -> Option<InRow<'_>> {
        let list = self.list(at.list)?;
        if value == "why" {
            return Some(InRow::Why(match self.refused(at) {
                None => Said::Nothing,
                Some(reason) => match list.reasons.get(usize::from(reason)) {
                    Some(word) => Said::Of(&list.name, word.clone()),
                    None => Said::Engine(NOT_ALLOWED),
                },
            }));
        }
        if let Some(column) = value.strip_suffix(".name") {
            list.column(at.number, column)?;
            let item = self.item(at, column);
            return Some(item.map_or(InRow::Words(String::new()), InRow::Item));
        }
        match list.column(at.number, value)?.1 {
            ScreenValue::Number(number) => Some(InRow::Words(number.to_string())),
            ScreenValue::Text(text) => Some(InRow::Words(text.as_str().to_owned())),
            ScreenValue::Flag(_) | ScreenValue::Item(_) => None,
        }
    }

    /// The item in the column `column` of the row.
    pub(super) fn item(&self, at: RowAt, column: &str) -> Option<ItemTypeId> {
        match self.list(at.list)?.column(at.number, column)?.1 {
            ScreenValue::Item(item) => item.map(|(kind, _)| kind),
            _ => None,
        }
    }

    /// How far the number in the column `column` of the row is from its minimum to its maximum, 0 to 1.
    pub(super) fn fraction(&self, at: RowAt, column: &str) -> Option<f32> {
        let (ValueKind::Number { min, max }, ScreenValue::Number(number)) =
            self.list(at.list)?.column(at.number, column)?
        else {
            return None;
        };
        let (number, min, max) = (f64::from(*number), f64::from(min), f64::from(max));
        #[expect(clippy::cast_possible_truncation, reason = "a part of 1")]
        let part = ((number - min) / (max - min)).clamp(0.0, 1.0) as f32;
        Some(part)
    }
}

#[cfg(test)]
mod tests;
