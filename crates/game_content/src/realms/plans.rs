//! Lands laid out room by room (ADR 0109): a file of `world/realm_plans/` ([`PlanFile`]) draws rooms, block by block, and says
//! where each is laid. What no room fills is air. It is judged with the realm that names it, and again each time a world opens
//! the realm, from the text it kept.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_voxel::{BlockId, BlockPos, BlockRegistry, LandEdge};
use serde::Deserialize;

use super::{MAX_REALM_LAND_BYTES, block_named};
use crate::parse_ron_with;

/// The most letters a plan explains, and the most rooms it draws.
pub const MAX_PLAN_LETTERS: usize = 200;
pub const MAX_PLAN_ROOMS: usize = 64;
/// The most cells of a room, each way.
pub const MAX_ROOM_SIDE: usize = 64;
/// The most times that rooms are laid.
pub const MAX_PLAN_LAYS: usize = 256;

/// The letter of a cell that stays as the rooms laid before have it.
const LEFT: char = '.';
/// The letter of a cell with nothing in it.
const NOTHING: char = ' ';

/// Contents of a `world/realm_plans/<name>.ron` file: the rooms of a realm, drawn block by block, and where each is laid. What no
/// room fills is air, and a room laid later goes over the others.
///
/// ```ron
/// // content/mymod/world/realm_plans/crypt.ron: two cells side by side, with a way from one to the other
/// (
///     keys: {
///         "B": "mymod:bricks",
///         "T": "mymod:idol[facing=south]",
///     },
///     rooms: {
///         "cell": [
///             ["BBBBB", "BBBBB", "BBBBB", "BBBBB", "BBBBB"],
///             ["BBBBB", "BT TB", "B   B", "B   B", "BBBBB"],
///             ["BBBBB", "B   B", "B   B", "B   B", "BBBBB"],
///             ["BBBBB", "BBBBB", "BBBBB", "BBBBB", "BBBBB"],
///         ],
///         "way": [[" "], [" "]],
///     },
///     lays: [
///         (room: "cell", at: (0, 64, 0)),
///         (room: "cell", at: (4, 64, 0)),
///         (room: "way", at: (4, 65, 2)),
///     ],
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanFile {
    /// The block of each letter of the drawings, one character each, up to 200: `pack:name`, with what differs between brackets from
    /// the state it is placed in (`[facing=south]`). A space is air and a dot leaves what the rooms laid before have there: neither
    /// is written here. Blocks are laid as they are drawn: one that needs a support is drawn on it, and one of several cells with
    /// each of them. No fluid, which would flow.
    #[serde(deserialize_with = "crate::named::unique_names")]
    pub keys: BTreeMap<String, String>,
    /// The rooms by name, up to 64, each drawn from its lowest layer up. A layer is its rows, from north to south, and a row its letters,
    /// from west to east: up to 64 each way, and as many in every layer and every row of a room.
    #[serde(deserialize_with = "crate::named::unique_names")]
    pub rooms: BTreeMap<String, Vec<Vec<String>>>,
    /// Where they are laid, 1 to 256 times in all, one after the other. One that is laid over a part of a block of several cells is
    /// laid over all of it.
    pub lays: Vec<LayFile>,
}

/// A room laid somewhere.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayFile {
    /// One of the `rooms`. The same may be laid many times.
    pub room: String,
    /// Where its lowest cell in the north-west corner goes, `(x, y, z)`.
    pub at: (i32, i32, i32),
}

/// A plan, read and judged, with the blocks it is made of.
#[derive(Clone, PartialEq, Debug)]
pub struct RealmPlan {
    /// The file as it is written: what a world keeps.
    pub text: Arc<str>,
    /// What is in a cell, by the numbers of [`PlanRoom::get`]; `None` leaves what was there.
    pub palette: Arc<[Option<BlockId>]>,
    pub rooms: Arc<[PlanRoom]>,
    /// Which of the rooms, and where its lowest north-west cell is, in the order they are laid.
    pub lays: Arc<[(usize, BlockPos)]>,
    /// The blocks it names, as it writes them.
    pub(super) names: Arc<[String]>,
}

/// A room of a plan.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PlanRoom {
    /// How many cells it has along x, y and z, 1 to [`MAX_ROOM_SIDE`] each.
    pub size: [i32; 3],
    /// By x, then z, then y.
    cells: Box<[u8]>,
}

impl PlanRoom {
    /// The place in the palette of what the cell `[x, y, z]` from its lowest north-west corner has; `None` past the room.
    #[must_use]
    pub fn get(&self, cell: [i32; 3]) -> Option<u8> {
        let inside = cell
            .iter()
            .zip(self.size)
            .all(|(&at, side)| (0..side).contains(&at));
        let ([x, y, z], [wide, _, deep]) = (cell, self.size);
        let index = inside.then(|| x + wide * (z + deep * y))?;
        self.cells.get(usize::try_from(index).ok()?).copied()
    }
}

impl RealmPlan {
    /// The plan of `text`, by the blocks of `registry`, or all that is wrong with it.
    pub(super) fn read(text: &str, registry: &BlockRegistry) -> Result<Self, Vec<String>> {
        if text.len() > MAX_REALM_LAND_BYTES {
            let message = format!("a file of more than {MAX_REALM_LAND_BYTES} bytes");
            return Err(vec![message]);
        }
        let file: PlanFile = parse_ron_with(&ron::Options::default(), text)
            .map_err(|error| vec![error.to_string()])?;
        let mut wrong = Vec::new();
        let letters = Letters::of(&file.keys, registry, &mut wrong);
        if !(1..=MAX_PLAN_ROOMS).contains(&file.rooms.len()) {
            wrong.push(format!("`rooms`: expected 1 to {MAX_PLAN_ROOMS}"));
            return Err(wrong);
        }
        if !(1..=MAX_PLAN_LAYS).contains(&file.lays.len()) {
            wrong.push(format!("`lays`: expected 1 to {MAX_PLAN_LAYS}"));
            return Err(wrong);
        }
        let mut used = BTreeSet::new();
        let mut rooms = Vec::with_capacity(file.rooms.len());
        for (name, layers) in &file.rooms {
            let drawn = drawn(layers, &letters, &mut used)
                .and_then(|room| letters.holds(&room, registry).map(|()| room));
            match drawn {
                Ok(room) => rooms.push(room),
                Err(why) => wrong.extend(why.into_iter().map(|why| format!("`{name}`: {why}"))),
            }
        }
        for letter in letters
            .numbers
            .keys()
            .filter(|letter| !used.contains(*letter))
        {
            if ![LEFT, NOTHING].contains(letter) {
                wrong.push(format!("`keys`: no room has a `{letter}`"));
            }
        }
        let numbers: BTreeMap<&str, usize> = (file.rooms.keys().enumerate())
            .map(|(number, name)| (name.as_str(), number))
            .collect();
        let mut lays = Vec::with_capacity(file.lays.len());
        for LayFile { room, at } in &file.lays {
            match numbers.get(room.as_str()) {
                Some(&number) => lays.push((number, BlockPos::new(at.0, at.1, at.2))),
                None => wrong.push(format!("`lays`: no room `{room}`")),
            }
        }
        for (name, number) in &numbers {
            if !lays.iter().any(|(laid, _)| laid == number) {
                wrong.push(format!("`{name}` is laid nowhere"));
            }
        }
        if !wrong.is_empty() {
            return Err(wrong);
        }
        let plan = Self {
            text: text.into(),
            palette: letters.palette.into(),
            rooms: rooms.into(),
            lays: lays.into(),
            names: file.keys.into_values().collect(),
        };
        plan.within(LandEdge::WORLD)?;
        plan.cuts_nothing(registry)?;
        Ok(plan)
    }

    /// What the cell `cell` of `room`, one of its own, has; `None` when it leaves what was there, and past it.
    #[must_use]
    pub fn block(&self, room: &PlanRoom, cell: [i32; 3]) -> Option<BlockId> {
        let number = room.get(cell)?;
        self.palette.get(usize::from(number)).copied().flatten()
    }

    /// Whether each block of several cells is still whole once every room is laid, or which are not, once a room laid. Each is whole in
    /// its own room ([`Letters::holds`]).
    fn cuts_nothing(&self, registry: &BlockRegistry) -> Result<(), Vec<String>> {
        // The cells of each room that are parts of such a block: in most, none.
        let parts: Vec<Vec<([i32; 3], BlockId)>> = (self.rooms.iter())
            .map(|room| {
                let [wide, tall, deep] = room.size;
                let cells = (0..tall)
                    .flat_map(|y| (0..deep).flat_map(move |z| (0..wide).map(move |x| [x, y, z])));
                let block = |cell| Some((cell, self.block(room, cell)?));
                (cells.filter_map(block))
                    .filter(|&(_, id)| registry.is_part(id))
                    .collect()
            })
            .collect();
        let mut wrong = Vec::new();
        for (number, &(room, from)) in self.lays.iter().enumerate() {
            let over = self.lays.get(number + 1..).unwrap_or_default();
            // What those laid after it have at a place.
            let covers = |pos: BlockPos| {
                over.iter().rev().find_map(|&(room, from)| {
                    let cell = [pos.x - from.x, pos.y - from.y, pos.z - from.z];
                    self.block(self.rooms.get(room)?, cell)
                })
            };
            let cut = parts.get(room).into_iter().flatten().find(|(cell, id)| {
                let [x, y, z] = *cell;
                let pos = BlockPos::new(from.x + x, from.y + y, from.z + z);
                covers(pos).is_none_or(|over| over == *id)
                    && (registry.other_parts(*id, pos))
                        .any(|(pos, part)| covers(pos).is_some_and(|over| over != part))
            });
            if let Some((_, id)) = cut {
                let BlockPos { x, y, z } = from;
                wrong.push(format!(
                    "`lays`: a room laid after the one at ({x}, {y}, {z}) covers a part of its `{}`, and not all",
                    registry.state_key(*id).unwrap_or_default()
                ));
            }
        }
        if wrong.is_empty() { Ok(()) } else { Err(wrong) }
    }

    /// Whether all of it is inside `edge`, or which rooms are not.
    pub(super) fn within(&self, edge: LandEdge) -> Result<(), Vec<String>> {
        let past = self.lays.iter().filter(|&&(room, from)| {
            let Some(PlanRoom {
                size: [wide, tall, deep],
                ..
            }) = self.rooms.get(room)
            else {
                return true;
            };
            // No land goes as far as the greatest numbers.
            let to = BlockPos::new(
                from.x.saturating_add(wide - 1),
                from.y.saturating_add(tall - 1),
                from.z.saturating_add(deep - 1),
            );
            !(edge.holds(from) && edge.holds(to))
        });
        let of = if edge == LandEdge::WORLD {
            "world"
        } else {
            "realm"
        };
        let wrong: Vec<String> = past
            .map(|(_, BlockPos { x, y, z })| {
                format!("`lays`: the room at ({x}, {y}, {z}) goes past the edge of the {of}")
            })
            .collect();
        if wrong.is_empty() { Ok(()) } else { Err(wrong) }
    }
}

/// What the letters of a plan stand for.
struct Letters {
    /// By letter, its place in the palette; 0 for one that is refused already.
    numbers: BTreeMap<char, u8>,
    palette: Vec<Option<BlockId>>,
}

impl Letters {
    fn of(
        keys: &BTreeMap<String, String>,
        registry: &BlockRegistry,
        wrong: &mut Vec<String>,
    ) -> Self {
        let mut numbers = BTreeMap::from([(LEFT, 0), (NOTHING, 1)]);
        let mut palette = vec![None, Some(BlockId::AIR)];
        if keys.len() > MAX_PLAN_LETTERS {
            wrong.push(format!("`keys`: at most {MAX_PLAN_LETTERS}"));
        }
        for (letter, name) in keys.iter().take(MAX_PLAN_LETTERS) {
            let mut characters = letter.chars();
            let (Some(one), None) = (characters.next(), characters.next()) else {
                wrong.push(format!("`keys`: `{letter}` is not one character"));
                continue;
            };
            if [LEFT, NOTHING].contains(&one) {
                wrong.push(format!("`keys`: `{letter}` has its meaning already"));
                continue;
            }
            let block = match block_named(registry, name) {
                Ok(id) if id != BlockId::AIR && registry.fluid(id).is_some() => {
                    Err(format!("`{name}` is a fluid"))
                }
                named => named,
            };
            let number = match block {
                // 202 at most.
                Ok(id) => u8::try_from(palette.len())
                    .ok()
                    .inspect(|_| palette.push(Some(id))),
                Err(why) => {
                    wrong.push(format!("`keys`, `{letter}`: {why}"));
                    None
                }
            };
            numbers.insert(one, number.unwrap_or(0));
        }
        Self { numbers, palette }
    }

    /// Whether each block of several cells in `room` is drawn whole: one of its cells alone goes as soon as something beside it
    /// changes. Or what is missing, once a block.
    fn holds(&self, room: &PlanRoom, registry: &BlockRegistry) -> Result<(), Vec<String>> {
        let block_at = |cell| *self.palette.get(usize::from(room.get(cell)?))?;
        let mut told = BTreeSet::new();
        let mut wrong = Vec::new();
        let [wide, tall, deep] = room.size;
        for y in 0..tall {
            for z in 0..deep {
                for x in 0..wide {
                    let Some(id) = block_at([x, y, z]).filter(|&id| registry.is_part(id)) else {
                        continue;
                    };
                    let missing = (registry.other_parts(id, BlockPos::new(x, y, z)))
                        .find(|&(BlockPos { x, y, z }, part)| block_at([x, y, z]) != Some(part));
                    if let Some((BlockPos { x, y, z }, part)) = missing
                        && told.insert(id)
                    {
                        let name = |id| registry.state_key(id).unwrap_or_default();
                        wrong.push(format!(
                            "`{}` is a part of a block, and ({x}, {y}, {z}) has no `{}`, another of its parts",
                            name(id),
                            name(part),
                        ));
                    }
                }
            }
        }
        if wrong.is_empty() { Ok(()) } else { Err(wrong) }
    }
}

/// The room that `layers` draw, each letter of it noted in `used`, or all that is wrong with it.
fn drawn(
    layers: &[Vec<String>],
    letters: &Letters,
    used: &mut BTreeSet<char>,
) -> Result<PlanRoom, Vec<String>> {
    let rows = layers.first().map_or(0, Vec::len);
    let wide =
        (layers.first().and_then(|layer| layer.first())).map_or(0, |row| row.chars().count());
    let mut wrong = Vec::new();
    for (count, what) in [
        (layers.len(), "layers"),
        (rows, "rows in a layer"),
        (wide, "letters in a row"),
    ] {
        if !(1..=MAX_ROOM_SIDE).contains(&count) {
            wrong.push(format!("{count} {what}, from 1 to {MAX_ROOM_SIDE}"));
        }
    }
    if !wrong.is_empty() {
        return Err(wrong);
    }
    let mut cells = Vec::with_capacity(layers.len() * rows * wide);
    let mut unknown = BTreeSet::new();
    for (y, layer) in (1..).zip(layers) {
        if layer.len() != rows {
            let found = layer.len();
            wrong.push(format!(
                "layer {y} has {found} rows, and the first one {rows}"
            ));
            continue;
        }
        for (z, row) in (1..).zip(layer) {
            let found = row.chars().count();
            if found != wide {
                wrong.push(format!(
                    "layer {y}, row {z}: {found} letters, and the first row has {wide}"
                ));
                continue;
            }
            cells.extend(row.chars().map(|letter| {
                used.insert(letter);
                letters.numbers.get(&letter).copied().unwrap_or_else(|| {
                    unknown.insert(letter);
                    0
                })
            }));
        }
    }
    let unknown = unknown.into_iter();
    wrong.extend(
        unknown.map(|letter| format!("it has a `{letter}`, which `keys` does not explain")),
    );
    // At most 64 each: checked above.
    let side = |count: usize| i32::try_from(count).unwrap_or(0);
    if wrong.is_empty() {
        Ok(PlanRoom {
            size: [side(wide), side(layers.len()), side(rows)],
            cells: cells.into(),
        })
    } else {
        Err(wrong)
    }
}

#[cfg(test)]
mod tests;
