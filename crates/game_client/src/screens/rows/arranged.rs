//! How the player sees a list: the rows that have the words they look for, in the order they choose. All of it is the
//! client's: the server is told nothing, and a row filtered out is still the one chosen.
//!
//! What is typed or chosen, and what changes in the rows, only says that the list is to be arranged again;
//! [`Rows::arrange`] does it once for the frame, with the names that items have in the player's language.

use std::cmp::Ordering;
use std::sync::Arc;

use game_content::screens::ListDef;
use game_protocol::ScreenValue;
use game_voxel::ItemTypeId;

use super::{List, Row, Rows, Stage};
use crate::search::{Words, folded, natural};
use crate::ui::long::RowKey;

/// How a list is arranged. As it starts, it shows all its rows in the order they were given.
#[derive(Clone, Debug, Default)]
pub(super) struct Arrangement {
    /// The places of the columns searched, and of those that give an order.
    search: Vec<usize>,
    orders: Vec<usize>,
    typed: String,
    words: Words,
    /// Which of `orders`; none for the one they were given in.
    by: Option<usize>,
    reversed: bool,
    /// The rows it comes to; none for all of them, as they were given.
    keys: Option<Arc<[RowKey]>>,
    /// The rows, or what is asked of them, are not those of `keys`.
    stale: bool,
}

impl Arrangement {
    pub(super) fn new(list: &ListDef) -> Self {
        let places = |names: &[String]| {
            let place = |name: &String| list.columns.iter().position(|column| column.name == *name);
            names.iter().filter_map(place).collect()
        };
        Self {
            search: places(&list.search),
            orders: places(&list.orders),
            ..Self::default()
        }
    }

    fn is_plain(&self) -> bool {
        self.words.is_empty() && self.by.is_none() && !self.reversed
    }

    /// Rows came, went or changed.
    pub(super) fn touched(&mut self) {
        self.stale |= !self.is_plain();
    }
}

/// What the player reads of the row, as searches compare it, column by column; nothing of a number nor of a flag.
fn read(row: &Row, name: &dyn Fn(ItemTypeId) -> String) -> Vec<String> {
    let columns = row.says.columns.as_slice().iter();
    let words = columns.map(|value| match value {
        ScreenValue::Text(text) => folded(text.as_str()),
        ScreenValue::Item(Some((item, _))) => folded(&name(*item)),
        ScreenValue::Number(_) | ScreenValue::Flag(_) | ScreenValue::Item(None) => String::new(),
    });
    words.collect()
}

/// The words of the column `column` of `row`.
fn words_of(row: &Row, column: usize) -> &str {
    let read = row.read.as_ref().and_then(|read| read.get(column));
    read.map_or("", String::as_str)
}

fn value(row: &Row, column: usize) -> Option<&ScreenValue> {
    row.says.columns.as_slice().get(column)
}

fn compare(a: &Row, b: &Row, column: usize) -> Ordering {
    match (value(a, column), value(b, column)) {
        (Some(ScreenValue::Number(a)), Some(ScreenValue::Number(b))) => a.cmp(b),
        // Those that are so come first.
        (Some(ScreenValue::Flag(a)), Some(ScreenValue::Flag(b))) => b.cmp(a),
        _ => natural(words_of(a, column), words_of(b, column)),
    }
}

impl List {
    /// The rows shown, in their order.
    pub(super) fn keys(&self) -> Arc<[RowKey]> {
        match &self.arranged.keys {
            Some(keys) => keys.clone(),
            None => self.rows.values().map(Row::key).collect(),
        }
    }

    fn arrange(&mut self, name: &dyn Fn(ItemTypeId) -> String) {
        self.arranged.stale = false;
        let keys = (!self.arranged.is_plain()).then(|| self.found(name));
        if keys != self.arranged.keys {
            self.arranged.keys = keys;
            self.changes = self.changes.wrapping_add(1);
        }
    }

    fn found(&mut self, name: &dyn Fn(ItemTypeId) -> String) -> Arc<[RowKey]> {
        for row in self.rows.values_mut() {
            if row.read.is_none() {
                row.read = Some(read(row, name));
            }
        }
        let Arrangement {
            search,
            orders,
            words,
            by,
            reversed,
            ..
        } = &self.arranged;
        let is_found = |row: &&Row| {
            words.are_among(|word| {
                let mut columns = search.iter();
                columns.any(|column| words_of(row, *column).contains(word))
            })
        };
        let mut found: Vec<&Row> = self.rows.values().filter(is_found).collect();
        match by.and_then(|by| orders.get(by).copied()) {
            // Those that are equal stay as they were given, whichever way it goes.
            Some(column) => found.sort_by(|a, b| {
                let order = compare(a, b, column);
                if *reversed { order.reverse() } else { order }
            }),
            None if *reversed => found.reverse(),
            None => {}
        }
        found.into_iter().map(Row::key).collect()
    }

    /// How many rows are shown, and how many there are.
    fn counts(&self) -> (usize, usize) {
        let shown = self.arranged.keys.as_ref().map(|keys| keys.len());
        (shown.unwrap_or(self.rows.len()), self.rows.len())
    }

    /// Whether the state `state` of its search or of its order holds.
    pub(super) fn is_arranged(&self, state: &str) -> bool {
        match state {
            "searching" => !self.arranged.typed.is_empty(),
            "no_match" => {
                let (shown, all) = self.counts();
                self.stage == Stage::Loaded && all > 0 && shown == 0
            }
            "reversed" => self.arranged.reversed,
            _ => false,
        }
    }
}

impl Row {
    fn key(&self) -> RowKey {
        RowKey {
            id: self.id.clone(),
            stamp: 0,
        }
    }
}

impl Rows {
    /// What is typed in the search of the list.
    pub(in crate::screens) fn typed(&self, list: u8) -> &str {
        self.list(list).map_or("", |list| &list.arranged.typed)
    }

    /// The player types `typed` in the search of the list.
    pub(in crate::screens) fn search(&mut self, list: u8, typed: String) {
        if let Some(list) = self.list_mut(list) {
            list.arranged.words = Words::of(&typed);
            list.arranged.typed = typed;
            list.arranged.stale = true;
        }
    }

    /// Which order the list is in: 0 for the one its rows were given in, then those of its definition.
    pub(in crate::screens) fn order(&self, list: u8) -> usize {
        let by = self.list(list).and_then(|list| list.arranged.by);
        by.map_or(0, |by| by + 1)
    }

    /// The player puts the list in that order.
    pub(in crate::screens) fn put_in_order(&mut self, list: u8, order: usize) {
        if let Some(list) = self.list_mut(list) {
            let by = order.checked_sub(1);
            list.arranged.by = by.filter(|by| *by < list.arranged.orders.len());
            list.arranged.stale = true;
        }
    }

    /// A button does `action`: `<list>.reverse` turns the order of that list round. `false` for anything else.
    pub(in crate::screens) fn turn(&mut self, action: &str) -> bool {
        let Some(of) = action.strip_suffix(".reverse") else {
            return false;
        };
        let Some(list) = self.0.iter_mut().find(|list| list.name == of) else {
            return false;
        };
        list.arranged.reversed = !list.arranged.reversed;
        list.arranged.stale = true;
        true
    }

    /// For the value `<list>.found`, how many rows of the list are shown and how many there are; `None` for another.
    pub(in crate::screens) fn found(&self, value: &str) -> Option<(usize, usize)> {
        let of = value.strip_suffix(".found")?;
        let list = self.0.iter().find(|list| list.name == of)?;
        Some(list.counts())
    }

    /// Whether a list is to be arranged again.
    pub(in crate::screens) fn is_stale(&self) -> bool {
        self.0.iter().any(|list| list.arranged.stale)
    }

    /// Items have other names from now on.
    pub(in crate::screens) fn renamed(&mut self) {
        for list in &mut self.0 {
            for row in list.rows.values_mut() {
                row.read = None;
            }
            list.arranged.touched();
        }
    }

    /// Arranges again the lists that are to be, `name` being that of an item.
    pub(in crate::screens) fn arrange(&mut self, name: &dyn Fn(ItemTypeId) -> String) {
        for list in &mut self.0 {
            if list.arranged.stale {
                list.arrange(name);
            }
        }
    }
}

#[cfg(test)]
mod tests;
