//! A long list given other keys while it is shown: which of its rows stay, and where the player is among them.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::input_focus::{InputFocus, InputFocusVisible};
use bevy::prelude::*;

use super::{Going, KnownHeights, LongList, RowKey, column_of, focused_in};
use crate::ui::button::UiButton;
use crate::ui::window::Pitches;

/// Where each of the items `old` is among `new`, if it still is.
fn moves(old: &[RowKey], new: &[RowKey]) -> Vec<Option<usize>> {
    // Most often, some come after those there were.
    let same = (old.iter().zip(new))
        .take_while(|(old, new)| old.id == new.id)
        .count();
    let others: HashMap<&str, usize> = if same < old.len() {
        let others = new.iter().enumerate().skip(same);
        others.map(|(row, key)| (&*key.id, row)).collect()
    } else {
        HashMap::new()
    };
    let to = |(row, key): (usize, &RowKey)| {
        if row < same {
            Some(row)
        } else {
            others.get(&*key.id).copied()
        }
    };
    old.iter().enumerate().map(to).collect()
}

/// Where the item that was at `row` is, or the nearest after it that is still there, or before it.
fn nearest(moves: &[Option<usize>], row: usize) -> Option<usize> {
    let after = moves.iter().skip(row).flatten().next();
    let before = || moves.iter().take(row).rev().flatten().next();
    after.or_else(before).copied()
}

/// Gives `list`, whose rows are built as it asks for them, other keys. The rows built of the items still there stay as they
/// are, wherever those are now, and the others go. What is in sight does not move, but at its top a list stays at its
/// top. Where the keyboard was on a row that goes, it is on the one that takes its place.
pub(crate) fn keep(world: &mut World, list: Entity, keys: Arc<[RowKey]>) {
    let Some(long) = world.get::<LongList>(list) else {
        return;
    };
    let focused = focused_in(world, list, long);
    let does = (world.get_resource::<InputFocus>().and_then(InputFocus::get))
        .and_then(|focused| world.get::<UiButton>(focused))
        .and_then(|button| button.name.split_once(':'))
        .map_or_else(String::new, |(does, _)| does.to_owned());
    let by_keys = (world.get_resource::<InputFocusVisible>()).is_some_and(|visible| visible.0);
    let scrolled = (column_of(world, list))
        .and_then(|column| world.get::<ScrollPosition>(column))
        .map_or(0.0, |at| f64::from(at.0.y));
    let Some(mut long) =
        (world.get_mut::<LongList>(list)).map(|mut long| std::mem::take(&mut *long))
    else {
        return;
    };
    let moves = moves(&long.keys, &keys);
    let mut pitches = Pitches::new(keys.len(), Some(long.pitches.guess()));
    for (row, to) in moves.iter().enumerate() {
        if let Some(to) = to {
            pitches.set(*to, long.pitches.known(row));
        }
    }
    if let Some(known) =
        (world.get_resource::<KnownHeights>()).and_then(|known| known.0.get(&long.name))
    {
        for (row, key) in keys.iter().enumerate() {
            if pitches.known(row).is_none()
                && let Some((stamp, pitch)) = known.rows.get(&key.id)
                && *stamp == key.stamp
            {
                pitches.set(row, Some(*pitch));
            }
        }
    }
    // Where it is seen from now, and once the heights above are others.
    let from = scrolled - long.top + long.slip;
    let held = long.pitches.at(from);
    let under = from - long.pitches.top(held);
    if let Some(to) = nearest(&moves, held) {
        if from > 0.0 {
            let stays = moves.get(held).copied().flatten().is_some();
            let seen = pitches.top(to) + if stays { under } else { 0.0 };
            long.slip += seen - from;
        }
        long.held = to;
    }
    let mut gone = Vec::new();
    for (row, built) in std::mem::take(&mut long.rows) {
        match moves.get(row).copied().flatten() {
            Some(to) => {
                long.rows.insert(to, built);
            }
            None => gone.extend(built.nodes),
        }
    }
    let place = |row: usize| moves.get(row).copied().flatten();
    long.settled = (long.settled.iter())
        .filter_map(|(row, pitch)| Some((place(*row)?, *pitch)))
        .collect();
    long.reveal = long.reveal.and_then(place);
    long.going = (long.going.take()).and_then(|going| {
        let to = nearest(&moves, going.to)?;
        Some(Going { to, ..going })
    });
    let left = focused.filter(|row| place(*row).is_none());
    if let Some(row) = left
        && by_keys
        && long.going.is_none()
        && let Some(to) = nearest(&moves, row)
    {
        long.going = Some(Going {
            to,
            focus: Some(does),
            down: true,
        });
    }
    long.asked.clear();
    (long.pitches, long.keys) = (pitches, keys);
    // There is something to plan.
    long.measured = true;
    if let Some(mut own) = world.get_mut::<LongList>(list) {
        *own = long;
    }
    for node in gone {
        world.despawn(node);
    }
    if left.is_some()
        && let Some(mut focus) = world.get_resource_mut::<InputFocus>()
    {
        // Until its row is there, or for good where the mouse alone put it there.
        focus.clear();
    }
}
