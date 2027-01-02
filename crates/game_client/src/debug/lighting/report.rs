//! What is told of the light of a cell ([`CellLight`]): written by the panel, and sent by `game/light`.

use game_sim::VoxelWorld;
use game_voxel::light::{Begins, Hidden, Light, LightCheck, LightWay, LitCells, SKY, WrongLight};
use game_voxel::{BlockId, BlockPos, BlockRegistry};
use serde::Serialize;

use crate::debug::inspector::{cell_text, pos_text};
use crate::debug::overlay::lines::face_name;

/// The channels of a [`Light`], in its order.
pub const CHANNELS: [&str; 4] = ["red", "green", "blue", "sky"];

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Levels {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub sky: u8,
}

impl From<Light> for Levels {
    fn from([red, green, blue, sky]: Light) -> Self {
        Self {
            red,
            green,
            blue,
            sky,
        }
    }
}

/// A cell that took some of the light going through it.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub at: [i32; 3],
    pub block: String,
    pub levels: u8,
    /// The field of the block's file that says so.
    pub by: &'static str,
}

/// Where the light of a channel comes from.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Way {
    pub of: &'static str,
    pub level: u8,
    pub begins: &'static str,
    /// Where it begins, or the last cell it could be followed to, what is there and its level there.
    pub from: [i32; 3],
    pub block: String,
    pub first_level: u8,
    /// Cells gone through from there.
    pub steps: usize,
    /// What took more than a step costs, from the cell asked about back to where it begins.
    pub taken: Vec<Taken>,
}

/// What comes in by a side.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct SideReport {
    pub toward: &'static str,
    /// The levels that enter; `None`: the cell there is not loaded.
    pub enters: Option<Levels>,
    /// The block that hides the side, past it or here.
    pub hidden_by: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct CellLight {
    pub at: [i32; 3],
    pub block: String,
    pub light: Levels,
    /// Of the strongest of the three colours, then of the sky; none for what is dark.
    pub ways: Vec<Way>,
    pub sides: Vec<SideReport>,
}

const fn axes(at: BlockPos) -> [i32; 3] {
    [at.x, at.y, at.z]
}

/// What the cell `at` holds: its blocks, and its fluid.
fn held((world, registry): (&VoxelWorld, &BlockRegistry), at: BlockPos) -> String {
    let Some(cell) = world.cell(at) else {
        return "not loaded".to_owned();
    };
    let blocks = cell_text(registry, cell);
    match world.fluid(at).filter(|&fluid| fluid != BlockId::AIR) {
        Some(fluid) => format!(
            "{blocks} in {}",
            registry.name(fluid).unwrap_or("a fluid unknown")
        ),
        None => blocks,
    }
}

impl Way {
    fn of(channel: usize, way: &LightWay, land: (&VoxelWorld, &BlockRegistry)) -> Option<Self> {
        let (first, last) = (way.steps.first()?, way.steps.last()?);
        let by = if channel == SKY { "sky_cap" } else { "dampens" };
        let taken = way.steps.iter().filter(|step| step.taken > 0);
        Some(Self {
            of: CHANNELS.get(channel).copied()?,
            level: first.level,
            begins: match way.begins {
                Begins::Given => "given by the block",
                Begins::Sky => "the open sky",
                Begins::Unknown => "unknown: on its way, or wrong",
            },
            from: axes(last.at),
            block: held(land, last.at),
            first_level: last.level,
            steps: way.steps.len() - 1,
            taken: taken
                .map(|step| Taken {
                    at: axes(step.at),
                    block: held(land, step.at),
                    levels: step.taken,
                    by,
                })
                .collect(),
        })
    }
}

impl CellLight {
    /// Of the cell `at`, whose light is `light`; `None`: not loaded.
    pub fn of(
        at: BlockPos,
        light: Light,
        cells: &mut LitCells<'_>,
        land: (&VoxelWorld, &BlockRegistry),
    ) -> Option<Self> {
        let sides = cells.sides(at)?.map(|side| {
            let [dx, dy, dz] = side.side.offset();
            let hider = side.hidden.map(|hidden| match hidden {
                Hidden::Here => at,
                Hidden::Beyond => BlockPos::new(at.x + dx, at.y + dy, at.z + dz),
            });
            SideReport {
                toward: face_name(side.side),
                enters: side.beyond.map(|_| side.enters.into()),
                hidden_by: hider.map(|hider| held(land, hider)),
            }
        });
        // The first of the strongest: `max_by_key` has the last.
        let strongest = (0..SKY).rev().max_by_key(|&channel| light[channel]);
        let ways = strongest.into_iter().chain([SKY]).filter_map(|channel| {
            let way = cells.way(at, channel)?;
            Way::of(channel, &way, land)
        });
        Some(Self {
            at: axes(at),
            block: held(land, at),
            light: light.into(),
            ways: ways.collect(),
            sides: sides.to_vec(),
        })
    }
}

fn place([x, y, z]: [i32; 3]) -> String {
    format!("{x} {y} {z}")
}

/// What the panel writes of a cell.
#[derive(Clone, Debug, Default)]
pub struct Told {
    /// `None`: not loaded.
    pub cell: Option<CellLight>,
    /// What the server says of the block aimed at, `None` where there is none to ask; it has not answered yet, or
    /// knows no light there, where it holds nothing.
    pub creatures: Option<Option<(BlockPos, u8)>>,
    pub check: Option<LightCheck>,
    /// Changes whose light is still worked out.
    pub awaited: u64,
}

pub fn report_lines(at: BlockPos, told: &Told) -> Vec<String> {
    let Some(cell) = &told.cell else {
        return vec![format!("Light at {}: not loaded", pos_text(at))];
    };
    let Levels {
        red,
        green,
        blue,
        sky,
    } = cell.light;
    let mut lines = vec![
        format!("Light at {}, {}", place(cell.at), cell.block),
        format!("  red {red}  green {green}  blue {blue}  sky {sky}"),
    ];
    if cell.ways.is_empty() {
        lines.push("Dark: nothing reaches it".to_owned());
    }
    for way in &cell.ways {
        lines.push(format!("{} {}, {}", way.of, way.level, way.begins));
        lines.push(format!(
            "  from {} at {}, {} there, {} steps",
            way.block,
            place(way.from),
            way.first_level,
            way.steps
        ));
        lines.extend(way.taken.iter().map(|taken| {
            format!(
                "  -{} at {}: {}, `{}`",
                taken.levels,
                place(taken.at),
                taken.block,
                taken.by
            )
        }));
    }
    lines.push("What comes in, blocks then sky:".to_owned());
    lines.extend(cell.sides.iter().map(|side| {
        let what = match (side.enters, &side.hidden_by) {
            (None, _) => "not loaded".to_owned(),
            (Some(enters), None) => entering(enters),
            // What gives light gives it through the side it hides.
            (Some(enters), Some(block)) if enters != Levels::from([0; 4]) => {
                format!("{}, given by {block}", entering(enters))
            }
            (Some(_), Some(block)) => format!("hidden by {block}"),
        };
        format!("  {:<12}{what}", side.toward)
    }));
    lines.push(match told.creatures {
        None => "For creatures: the server's to say (/why)".to_owned(),
        Some(None) => "For creatures: not known here, or not yet".to_owned(),
        Some(Some((at, level))) => format!("For creatures: {level} at {}, now", pos_text(at)),
    });
    lines.extend(told.check.as_ref().map(checked));
    if told.awaited > 0 {
        lines.push(format!("{} changes still to be lit", told.awaited));
    }
    lines
}

/// Whether the light of a few cells is the one that their blocks give.
fn checked(check: &LightCheck) -> String {
    let (cells, wrong) = (check.cells, check.wrong);
    match check.first.first() {
        None => format!("Checked {cells} cells around: right"),
        Some(&WrongLight {
            at,
            channel,
            has,
            should,
        }) => {
            let channel = CHANNELS.get(channel).copied().unwrap_or("?");
            format!(
                "Checked {cells} cells around: {wrong} WRONG, {channel} is {has} at {}, not {should}",
                pos_text(at)
            )
        }
    }
}

fn entering(levels: Levels) -> String {
    let blocks = levels.red.max(levels.green).max(levels.blue);
    format!("{blocks:>2} {:>2}", levels.sky)
}
