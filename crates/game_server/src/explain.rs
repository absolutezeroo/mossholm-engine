//! Why a block did what it did, in words: what it hears and waits for now, and its last decisions
//! ([`MechanismTrace`]). One text for `/why` and for the block inspector of the `game` binary's host,
//! which gets it in the same process ([`publish_block_reports`]).
//!
//! It is a tool for who makes a pack or runs a server: like the F3 overlay's, its words are English
//! and written here. Rules are counted from 1, as one counts them in the file.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::describe::FACE_NAMES;
use game_persistence::RealmId;
use game_sim::{Blocks, Bodies, FULL_SPEED, TICK_HZ, Tick, VoxelWorld};
use game_voxel::{BlockId, BlockPos, ChunkPos, Face};

use crate::creatures::{Above, Land};
use crate::mechanisms::BlockUpdates;
use crate::mechanisms::around::{Standing, standing};
use crate::mechanisms::matches::Holds;
use crate::mechanisms::pushes::{StoppedBy, Stopping};
use crate::mechanisms::responses::Event;
use crate::mechanisms::signals::{Asks, COMPARES, Comes, WAYS};
use crate::mechanisms::trace::{Cause, Entry, Hindrance, MechanismTrace, Outcome, Watcher};
use crate::protected::Areas;
use crate::realm::{RealmBlocks, Realms};
use crate::schedule::{ServerSet, Step};
use crate::world::{BlockFluids, WorldClock};

mod fluids;

/// Ticks between two reports to the host: a text is made five times a second at most.
const REPORT_TICKS: u32 = TICK_HZ / 5;
/// The last decisions of the block told, and how far back one is followed.
const TOLD: usize = 4;
const FOLLOWED: usize = 6;

/// What the server says of a block to its host.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BlockReport {
    /// The cell asked about.
    pub pos: BlockPos,
    pub lines: Vec<String>,
    /// The light that creatures go by on it, and the cell where they would stand ([`Above::light_on`]).
    pub light: Option<(BlockPos, u8)>,
}

type Wanted = Box<dyn FnMut() -> Option<BlockPos> + Send + Sync>;
type Sink = Box<dyn FnMut(BlockReport) + Send + Sync>;

/// Whom the reports go to.
#[derive(Resource)]
struct BlockReports {
    wanted: Wanted,
    sink: Sink,
    /// The tick of the last one.
    told: Option<u32>,
}

/// Reports to the server's host on the block `wanted` names, for as long as it names one: what is
/// around it is watched meanwhile, and what was kept goes once it names none. Call it once, after
/// `add_server_plugins`. Both run in the tick: they must never block (INV-09).
pub fn publish_block_reports(
    app: &mut App,
    wanted: impl FnMut() -> Option<BlockPos> + Send + Sync + 'static,
    sink: impl FnMut(BlockReport) + Send + Sync + 'static,
) -> &mut App {
    app.insert_resource(BlockReports {
        wanted: Box::new(wanted),
        sink: Box::new(sink),
        told: None,
    })
}

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        // After the edits and the commands: it says what this tick left. After the sky's changes too, which are
        // sent before the chunks.
        report_blocks
            .in_set(ServerSet::Send)
            .after(Step::SendChunks)
            .run_if(resource_exists::<BlockReports>),
    );
}

fn report_blocks(
    mut reports: ResMut<'_, BlockReports>,
    mut traces: Realms<'_, '_, &'static mut MechanismTrace>,
    explains: Explains<'_, '_>,
    (mut above, bodies): (Above<'_, '_>, Option<Res<'_, Bodies>>),
) {
    // The host names no realm: the block is taken to be in the main one.
    let realm = RealmId::MAIN;
    let (Some(explains), Some(mut trace)) = (explains.of(realm), traces.get_mut(realm)) else {
        return;
    };
    let now = explains.tick.0;
    let reports = &mut *reports;
    let Some(pos) = (reports.wanted)() else {
        if reports.told.take().is_some() {
            trace.leave(Watcher::Host);
        }
        return;
    };
    let is_early = |told: u32| now.saturating_sub(told) < REPORT_TICKS;
    if reports.told.is_some_and(is_early) {
        return;
    }
    reports.told = Some(now);
    let lines = if trace.watch(Watcher::Host, pos, now) {
        explains.lines(&trace, Watcher::Host, pos)
    } else {
        vec!["too many watch the blocks at once".to_owned()]
    };
    let land = bodies.as_deref().map(|bodies| explains.land(bodies));
    let light = land.and_then(|land| above.light_on(realm, land, pos));
    (reports.sink)(BlockReport { pos, lines, light });
}

/// What a text about a block is made from.
#[derive(SystemParam)]
pub(crate) struct Explains<'w, 's> {
    realms: Realms<'w, 's, ExplainedLand>,
    pub blocks: Res<'w, Blocks>,
    clock: Res<'w, WorldClock>,
    pub tick: Res<'w, Tick>,
}

/// What of a realm explains its blocks.
type ExplainedLand = (
    &'static RealmBlocks,
    &'static BlockUpdates,
    Option<&'static BlockFluids>,
    Option<&'static Areas>,
);

impl Explains<'_, '_> {
    /// Those of `realm`; `None` if it is not open.
    pub(crate) fn of(&self, realm: RealmId) -> Option<ExplainsIn<'_>> {
        let (world, updates, held, areas) = self.realms.get(realm)?;
        Some(ExplainsIn {
            world,
            blocks: &self.blocks,
            updates,
            clock: *self.clock,
            held,
            areas,
            tick: *self.tick,
        })
    }
}

/// What a text about a block of a realm is made from.
#[derive(Clone, Copy)]
pub(crate) struct ExplainsIn<'a> {
    pub world: &'a VoxelWorld,
    pub blocks: &'a Blocks,
    updates: &'a BlockUpdates,
    clock: WorldClock,
    held: Option<&'a BlockFluids>,
    areas: Option<&'a Areas>,
    pub tick: Tick,
}

fn place(BlockPos { x, y, z }: BlockPos) -> String {
    format!("{x} {y} {z}")
}

fn chunk(ChunkPos { x, y, z }: ChunkPos) -> String {
    format!("chunk {x} {y} {z}")
}

fn side(face: Face) -> &'static str {
    FACE_NAMES.get(face as usize).copied().unwrap_or("?")
}

/// So many ticks, in seconds.
fn seconds(ticks: u64) -> String {
    let tenths = ticks.saturating_mul(10) / u64::from(TICK_HZ);
    format!("{}.{} s", tenths / 10, tenths % 10)
}

/// What stops a push, and where.
fn stopping(Stopping { at, why }: Stopping) -> String {
    let at = place(at);
    match why {
        StoppedBy::Mover => format!("it would push itself, at {at}"),
        StoppedBy::Edge => format!("the world ends at {at}"),
        StoppedBy::HeldOut => format!("something stands where it holds out its arm, at {at}"),
        StoppedBy::Stays => format!("the block at {at} does not move"),
        StoppedBy::Weight => format!("too heavy, from {at} on"),
        StoppedBy::Body => format!("a player is in the way of the block at {at}"),
    }
}

fn signal(comes: Comes) -> String {
    let from = comes
        .from
        .map(|from| format!(" given at {}", place(from)))
        .unwrap_or_default();
    match comes.asks {
        Asks::AtLeast(least) => format!("signal {}{from}, {least} asked", comes.level),
        Asks::MoreThan(against) => format!("signal {}{from}, against {against}", comes.level),
    }
}

impl ExplainsIn<'_> {
    /// The blocks as what creatures live in.
    pub(crate) fn land<'a>(&'a self, bodies: &'a Bodies) -> Land<'a> {
        Land {
            world: self.world,
            blocks: self.blocks,
            bodies,
        }
    }

    /// The state `id` as its file names it.
    pub(crate) fn name(&self, id: BlockId) -> String {
        self.blocks
            .state_key(id)
            .unwrap_or_else(|| format!("unknown #{}", id.0))
    }

    /// What is told of the block at `pos` to `who`, who watches it: what it hears and waits for now,
    /// then its last decisions, the newest first, and what the newest follows from.
    pub(crate) fn lines(&self, trace: &MechanismTrace, who: Watcher, pos: BlockPos) -> Vec<String> {
        let mut lines = Vec::new();
        let here = self.world.cell(pos);
        let mut at = pos;
        match here.map(|here| standing(self.world, self.blocks, here.first, pos)) {
            None => lines.push("not loaded now".to_owned()),
            Some(Err(at)) => lines.push(format!("a part of it is not loaded ({})", chunk(at))),
            // On its way out.
            Some(Ok(None)) => {}
            Some(Ok(Some(block))) => {
                at = block.at;
                self.now(&block, &mut lines);
            }
        }
        self.decided(trace, who, at, &mut lines);
        lines
    }

    /// What `block` hears of signals, what it holds of a fluid, and what it waits for.
    fn now(&self, block: &Standing, lines: &mut Vec<String>) {
        let &Standing { at, state, .. } = block;
        let signals = &self.updates.signals.rules;
        for way in WAYS.chain([COMPARES]) {
            let comes = signals.comes(self.world, self.blocks, at, way);
            lines.extend(comes.map(signal));
        }
        if let Some(owed) = self.updates.scheduled.owed(at) {
            let left = owed.due.saturating_sub(self.tick.0);
            lines.push(format!("{} left in this state", seconds(left.into())));
        }
        self.fluids(at, state, lines);
        self.structure(at, lines);
        let timed = &self.updates.timed;
        let progress = timed
            .held(at)
            .filter(|held| held.id == state)
            .and_then(|held| timed.rules.progress(self.blocks, held));
        if let Some(progress) = progress {
            let speed = match progress.speed {
                None => "its speed not judged yet".to_owned(),
                Some(0) => "stopped, what it needs is not around it".to_owned(),
                Some(speed) => {
                    let percent = u32::from(speed) * 100 / u32::from(FULL_SPEED);
                    format!("at {percent}% of its speed")
                }
            };
            let next = match progress.turn {
                Some(turn) => {
                    let left = turn.saturating_sub(self.clock.ticks());
                    format!("changes in {}", seconds(left))
                }
                None => "no change to come".to_owned(),
            };
            let away = if progress.while_unloaded {
                "goes on while unloaded"
            } else {
                "waits while unloaded"
            };
            let (stage, stages) = (progress.stage + 1, progress.stages);
            lines.push(format!(
                "time: {stage} of {stages}, {next}, {speed}, {away}"
            ));
        }
    }

    /// Where the structure around the core at `at` is at, if it is one: how it stands, or what the form
    /// nearest to stand misses first.
    fn structure(&self, at: BlockPos, lines: &mut Vec<String>) {
        let Some(told) = self.updates.matches.told(self.world, at) else {
            return;
        };
        let name = &told.plan.name;
        lines.push(if let Some(form) = told.stands {
            let degrees = u16::from(form.quarters) * 90;
            let mirrored = if form.mirrored { ", mirrored" } else { "" };
            format!("structure {name}: there, turned {degrees} degrees{mirrored}")
        } else if let Some(other) = told.yields_to {
            let other = place(other);
            format!("structure {name}: shares blocks with the one of {other}, which has them")
        } else if let Some((cell, want)) = told.missing {
            let wants = match &want.holds {
                Holds::Nothing => "nothing".to_owned(),
                Holds::Fluid(None) => "a fluid".to_owned(),
                Holds::Blocks(_) | Holds::Fluid(Some(_)) => want.named.join(" or "),
            };
            let (cell, right, of) = (place(cell), told.right, told.of);
            let letter = want.letter;
            format!(
                "structure {name}: {right} of {of} cells right, and {cell} is to hold {wants} (`{letter}`)"
            )
        } else {
            format!("structure {name}: a part of it is not loaded")
        });
    }

    /// The last decisions of the block at `at`, and what the newest follows from.
    fn decided(&self, trace: &MechanismTrace, who: Watcher, at: BlockPos, lines: &mut Vec<String>) {
        let own = trace.entries(who).rev().filter(|entry| entry.note.at == at);
        let own: Vec<&Entry> = own.take(TOLD).collect();
        if own.is_empty() {
            lines.push("nothing happened here since it is watched".to_owned());
        }
        for (rank, entry) in own.iter().enumerate() {
            lines.push(self.entry(entry));
            if rank > 0 {
                continue;
            }
            // Each follows from an older one: it ends.
            let mut follows = entry.follows;
            for _ in 0..FOLLOWED {
                let mut all = trace.entries(who);
                let Some(before) = follows.and_then(|one| all.find(|entry| entry.number == one))
                else {
                    break;
                };
                let BlockPos { x, y, z } = before.note.at;
                lines.push(format!("  after {x} {y} {z}: {}", self.entry(before)));
                follows = before.follows;
            }
        }
        let lost = trace.lost(who);
        if lost > 0 {
            lines.push(format!("{lost} older decisions around here are forgotten"));
        }
    }

    /// One decision: when, why, by which rule, and what came of it.
    fn entry(&self, entry: &Entry) -> String {
        let note = &entry.note;
        let ago = seconds(self.tick.0.saturating_sub(entry.tick).into());
        let rule = note
            .rule
            .map(|rule| format!(" -> rule {}", u32::from(rule) + 1))
            .unwrap_or_default();
        let times = match entry.times {
            1 => String::new(),
            times => format!(" ({times} times)"),
        };
        format!(
            "{ago} ago, {}{rule}: {}{times}",
            self.cause(note.cause),
            self.outcome(&note.outcome)
        )
    }

    fn cause(&self, cause: Cause) -> String {
        let event = match cause {
            Cause::Placed => return "placed by a player".to_owned(),
            Cause::Broken => return "broken by a player".to_owned(),
            Cause::Pressed => return "pressed by a player".to_owned(),
            Cause::Signal(comes) => return signal(comes),
            Cause::Waited => return "its time in this state is over".to_owned(),
            Cause::Time => return "its time has come".to_owned(),
            Cause::Counted => return "it counted what is around it".to_owned(),
            Cause::Filled => return "it holds more or less of a fluid".to_owned(),
            Cause::Matched => return "its structure came, or is there no more".to_owned(),
            Cause::Push => return "it pushes or pulls".to_owned(),
            Cause::Moved => return "moved by another block".to_owned(),
            Cause::Chain => return "blocks answer each other without end".to_owned(),
            Cause::Other => {
                return "a fall, a fluid, a lost support, a cover or a script".to_owned();
            }
            Cause::Event(event) => event,
        };
        match event {
            Event::Pressed => "pressed".to_owned(),
            Event::Changed => "it changed".to_owned(),
            Event::FluidChanged => "the fluid in it changed".to_owned(),
            Event::Beside(face) => format!("what is {} of it changed", side(face)),
            Event::SignalBeside(face) => format!("the signal {} of it changed", side(face)),
            Event::Told { word, from } => {
                let word = self.updates.responses.rules.word(word).unwrap_or("?");
                format!("told \"{word}\" from {}", side(from))
            }
            Event::After(_) => "it waited its time".to_owned(),
            Event::Loaded => "its chunk was loaded".to_owned(),
            Event::SteppedOn => "stepped on".to_owned(),
            Event::SteppedOff => "stepped off".to_owned(),
            Event::Entered => "a player came in".to_owned(),
            Event::Left => "a player went out".to_owned(),
            Event::Signal(_) | Event::Pulse(_) => "a signal came or went".to_owned(),
        }
    }

    fn outcome(&self, outcome: &Outcome) -> String {
        match outcome {
            Outcome::Became(BlockId::AIR) => "it is gone".to_owned(),
            Outcome::Became(id) => format!("became {}", self.name(*id)),
            Outcome::Stayed => "answered, as it is".to_owned(),
            Outcome::Right => "nothing to change".to_owned(),
            Outcome::NoRule => "no rule for it in this state".to_owned(),
            Outcome::Unmet(rules) => {
                let rules: Vec<String> = rules
                    .iter()
                    .map(|&rule| (u32::from(rule) + 1).to_string())
                    .collect();
                format!("the test of rule {} is not met", rules.join(", "))
            }
            Outcome::PutOff(Hindrance::Body) => "put off, a player is in the way".to_owned(),
            Outcome::PutOff(Hindrance::Room) => {
                "put off, too many chunks wait to be saved".to_owned()
            }
            Outcome::PutOff(Hindrance::Chunk(at)) => {
                format!("put off, a part of it is not loaded ({})", chunk(*at))
            }
            Outcome::Waits(at) => format!("waits for a chunk not loaded ({})", chunk(*at)),
            Outcome::Ended => "stopped there (max_response_chain)".to_owned(),
            Outcome::Gone => "dropped, a part of it is missing".to_owned(),
            Outcome::Pushed {
                moved,
                broken,
                without,
            } => {
                let without = without
                    .map(|by| format!(", came back alone: {}", stopping(by)))
                    .unwrap_or_default();
                format!("moved {moved} blocks, broke {broken}{without}")
            }
            Outcome::Stopped(by) => format!("stopped: {}", stopping(*by)),
        }
    }
}

#[cfg(test)]
mod tests;
