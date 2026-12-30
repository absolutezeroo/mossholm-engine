//! What scripts ask of the rows they give the lists of screens (`docs/specs/screen-lists.md`): a source by its name in
//! their pack, and rows as Lua tables, by the names of the screen's file. Here they are held to that file and written as
//! they are sent; how many there may be, who may see them and what is told of them is [`crate::screens::Lists`]'s.

use game_content::blocks::ScriptParam;
use game_content::screens::{ListDef, ScreenDefs, ValueDef, ValueKind};
use game_protocol::{BoundedList, BoundedText, PlayerId, RowSays, ScreenValue};
use game_script::{Command, RowFields, read_rows};
use game_voxel::ItemTypeId;

use super::screens::{place_of, shown_item};
use crate::screens::{Audience, ListOf, Lists, NewRow};

/// The most bytes of a row's id.
const MAX_ID_BYTES: usize = 64;
/// The most characters of a script's own words that a refusal says again.
const MAX_SAID: usize = 64;

/// Does what `command`, one of `lists`, asks for the pack `pack`; the error is why nothing of it was done. `id_of` finds
/// an item by its name.
pub(super) fn ask(
    command: &Command,
    pack: &str,
    (defs, lists): (&ScreenDefs, &mut Lists),
    id_of: impl Fn(&str) -> Option<ItemTypeId>,
) -> Result<(), String> {
    let done = match command {
        Command::ListsCreate(create) => {
            let of = list_of(defs, &create.screen, &create.list)?;
            let audience = audience(create.players.as_deref())?;
            lists.create((pack, &create.source), of, audience)
        }
        Command::ListsAllow(allow) => {
            lists.allow((pack, &allow.source), player(allow.player)?, true)
        }
        Command::ListsForbid(forbid) => {
            lists.allow((pack, &forbid.source), player(forbid.player)?, false)
        }
        Command::ListsSet(set) => {
            let source = (pack, set.source.as_str());
            let (screen, place) = lists.of(source).map_err(|why| why.to_string())?;
            let list = (defs.get(screen))
                .and_then(|(_, definition)| definition.lists.get(usize::from(place)))
                .ok_or("the list is in no screen any more")?;
            let rows = read_rows(&set.rows).map_err(|why| why.to_string())?;
            // Before the work of each: a pack past its share of a tick costs no more of it.
            (lists.may_change(pack, rows.len())).map_err(|why| why.to_string())?;
            let rows: Vec<NewRow> = (rows.iter())
                .map(|row| new_row(list, row, &id_of))
                .collect::<Result<_, _>>()?;
            lists.set(source, rows)
        }
        Command::ListsRemove(remove) => {
            let ids = remove.ids.iter().map(String::as_str);
            lists.remove((pack, &remove.source), ids)
        }
        Command::ListsDrop(drop) => {
            let there = lists.drop_source(pack, &drop.source);
            return there
                .then_some(())
                .ok_or_else(|| "no such source".to_owned());
        }
        _ => return Err("nothing that is asked of a list".to_owned()),
    };
    done.map_err(|why| why.to_string())
}

/// A script's own words, as a refusal says them: quoted, escaped and short.
fn said(words: &str) -> String {
    format!("{:?}", words.chars().take(MAX_SAID).collect::<String>())
}

/// The list named `list` of the screen named `screen`.
fn list_of(defs: &ScreenDefs, screen: &str, list: &str) -> Result<ListOf, String> {
    let found = (defs.number_of(screen))
        .and_then(|number| Some((number, defs.get(number)?.1)))
        .ok_or_else(|| format!("no screen {}", said(screen)))?;
    let (number, definition) = found;
    let (place, _) =
        (definition.list(list)).ok_or_else(|| format!("the screen has no list {}", said(list)))?;
    Ok((number, place))
}

fn player(number: u32) -> Result<PlayerId, String> {
    PlayerId::new(number).ok_or_else(|| "no such player".to_owned())
}

/// Everyone without `players`, else those alone, though there be none.
fn audience(players: Option<&[u32]>) -> Result<Audience, String> {
    let Some(players) = players else {
        return Ok(Audience::Everyone);
    };
    let players = players.iter().map(|&number| player(number));
    players.collect::<Result<_, _>>().map(Audience::Only)
}

/// The row that `fields` says, of the list `list`.
fn new_row(
    list: &ListDef,
    fields: &RowFields,
    id_of: impl Fn(&str) -> Option<ItemTypeId>,
) -> Result<NewRow, String> {
    let id = match fields.get("id") {
        Some(ScriptParam::Text(id)) if (1..=MAX_ID_BYTES).contains(&id.len()) => id,
        _ => return Err(format!("each row has an `id` of 1 to {MAX_ID_BYTES} bytes")),
    };
    let wrong = |what: String| format!("the row {}: {what}", said(id));
    let refused = match fields.get("refused") {
        // What `left == 0 and "reason"` gives.
        None | Some(ScriptParam::Bool(false)) => None,
        Some(ScriptParam::Text(reason)) => {
            let place = place_of(&list.reasons, reason);
            Some(place.ok_or_else(|| wrong(format!("no reason {} in the list", said(reason))))?)
        }
        Some(_) => return Err(wrong("`refused` is one of the reasons".to_owned())),
    };
    let known = |name: &str| {
        name == "id" || name == "refused" || list.columns.iter().any(|column| column.name == name)
    };
    if let Some(name) = fields.keys().find(|name| !known(name)) {
        return Err(wrong(format!("the list has no column {}", said(name))));
    }
    let columns = (list.columns.iter())
        .map(|column| holds(column, fields.get(&column.name), &id_of).map_err(&wrong))
        .collect::<Result<Vec<_>, _>>()?;
    let body = BoundedList::new(columns)
        .and_then(|columns| RowSays { refused, columns }.encode())
        .ok_or_else(|| wrong("it cannot be sent".to_owned()))?;
    Ok(NewRow {
        id: id.clone(),
        refused: refused.is_some(),
        body: body.into(),
    })
}

/// What a row holds in `column`, `given` being what the script says of it.
fn holds(
    column: &ValueDef,
    given: Option<&ScriptParam>,
    id_of: impl Fn(&str) -> Option<ItemTypeId>,
) -> Result<ScreenValue, String> {
    let name = &column.name;
    let value = match (column.kind, given) {
        (ValueKind::Number { min, max }, Some(ScriptParam::Int(number))) => {
            let number = i32::try_from(*number).ok();
            (number.filter(|number| (min..=max).contains(number))).map(ScreenValue::Number)
        }
        (ValueKind::Flag, Some(ScriptParam::Bool(yes))) => Some(ScreenValue::Flag(*yes)),
        (ValueKind::Text { max_length }, Some(ScriptParam::Text(words))) => {
            let fits = words.chars().count() <= usize::from(max_length);
            (fits.then(|| BoundedText::new(words)).flatten()).map(ScreenValue::Text)
        }
        // Nothing to show, which Lua cannot tell from a name forgotten.
        (ValueKind::Item, None) => Some(ScreenValue::Item(None)),
        (ValueKind::Item, Some(ScriptParam::Text(item))) => {
            let shown = shown_item(Some(item), 1, id_of);
            let shown = shown.map_err(|_| format!("`{name}` is no item: {}", said(item)))?;
            Some(ScreenValue::Item(shown))
        }
        (_, None) => return Err(format!("no `{name}`")),
        _ => None,
    };
    value.ok_or_else(|| format!("`{name}` is not of its kind or past its bounds"))
}

#[cfg(test)]
mod tests;
