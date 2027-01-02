//! The answers of a frame: the events due are judged after the frame's edits and the
//! changes owed, before its flow ([`FrameEdits::respond`]), each on the world as it then is, and
//! what the whole frame changed is told to the blocks that answer it once the frame is over
//! ([`FrameEdits::notice`]), for the next tick. So nothing answers in the tick of what it answers,
//! but for a player's steps, which no answer makes.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use game_protocol::{ParticlesStarted, PlayerId, SoundName, SoundStarted, StartsAt};
use game_sim::VoxelWorld;
use game_voxel::{Aabb, BlockPos, BlockRegistry, ChunkPos, Face};

use super::noted::outcome;
use super::scheduled::Changing;
use crate::edit::{FlowContext, FrameEdits, Gives, Reached};
use crate::mechanisms::around::Around;
use crate::mechanisms::responses::{
    Event, Judged, ResponseLimits, ResponseRules, ResponseUpdates, whole,
};
use crate::mechanisms::trace::{Note, Outcome};
use crate::mechanisms::updates::Judges;
use crate::mechanisms::{BlockUpdates, SignalRules};
use crate::world::ServerSky;

/// The most effects of particles the rules of a frame start, the most sounds, and the most things they do
/// to players: past them, the next ones do not.
const MAX_STARTED: usize = 256;

/// What the frame knows of its records that they do not say.
#[derive(Default, Debug)]
pub(crate) struct Answered {
    /// Those a rule made, in order, and how many rules each comes from.
    made: Vec<(Range<usize>, u16)>,
    /// The cells where a press was taken.
    pressed: Vec<BlockPos>,
    /// Those that changed the fluid of their cell alone.
    fluid_alone: BTreeSet<usize>,
    /// Those after which wires go where they did.
    linked_alike: BTreeSet<usize>,
}

impl Answered {
    /// A press at `pos` was taken.
    pub(in crate::edit) fn pressed(&mut self, pos: BlockPos) {
        self.pressed.push(pos);
    }

    /// The record `index` left the block of its cell as it was.
    pub(in crate::edit) fn fluid_alone(&mut self, index: usize) {
        self.fluid_alone.insert(index);
    }

    /// Whether the record `index` left the block of its cell as it was.
    pub(in crate::edit) fn is_fluid_alone(&self, index: usize) -> bool {
        self.fluid_alone.contains(&index)
    }

    /// Wires go where they did after the record `index`.
    pub(in crate::edit) fn linked_alike(&mut self, index: usize) {
        self.linked_alike.insert(index);
    }

    /// Whether wires are known to go where they did after the record `index`.
    pub(in crate::edit) fn is_linked_alike(&self, index: usize) -> bool {
        self.linked_alike.contains(&index)
    }

    /// The records `made`, the last there are, come from `generation` rules.
    pub(in crate::edit) fn made(&mut self, made: Range<usize>, generation: u16) {
        self.made.push((made, generation));
    }

    /// How many rules the record `index` comes from.
    pub(in crate::edit) fn generation(&self, index: usize) -> u16 {
        let after = self.made.partition_point(|(range, _)| range.end <= index);
        self.made
            .get(after)
            .filter(|(range, _)| range.contains(&index))
            .map_or(0, |&(_, generation)| generation)
    }
}

impl FrameEdits {
    /// Judges the events due, within the tick's bounds: those of the chunks some client holds
    /// (`observed`), in turn. `sky`: the open sky as the last tick left it. `players`: where those
    /// blocks feel are, the ones who may interact; `bodies`: every box no block may close on, theirs
    /// among them.
    pub(crate) fn respond(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        limits: &mut ResponseLimits,
        sky: &ServerSky,
        observed: impl Fn(ChunkPos) -> bool,
        players: &[(PlayerId, Aabb)],
        bodies: &[Aabb],
    ) {
        let signals = Arc::clone(&updates.signals.rules);
        if self.not_saving || (updates.responses.rules.is_empty() && signals.is_empty()) {
            return;
        }
        let rules = Arc::clone(&updates.responses.rules);
        let responses = &mut updates.responses;
        let told = Told {
            rules: &rules,
            world: ctx.world,
            registry: ctx.registry,
            max_chain: limits.max_chain,
            due: ctx.now,
        };
        // What waited its time in its state, and is to wait it again.
        for (pos, state) in updates.scheduled.take_waited() {
            told.tell(responses, pos, Event::After(state), 0);
        }
        if rules.answers_steps() {
            let steps = responses
                .steps
                .follow(&rules, ctx.world, ctx.registry, players);
            for (pos, event) in steps {
                told.tell(responses, pos, event, 0);
            }
        }
        let felt: Vec<Aabb> = players.iter().map(|&(_, body)| body).collect();
        let mut stands = Vec::new();
        let each = *limits;
        let left = &mut limits.per_tick;
        for chunk in responses.chunks() {
            if *left == 0 {
                break;
            }
            responses.served(chunk);
            if !responses.is_due(chunk, ctx.now) || !observed(chunk) {
                continue;
            }
            let mut share = (*left).min(each.per_chunk);
            while share > 0 {
                let Some(due) = responses.next(chunk, ctx.now) else {
                    break;
                };
                let before = self.records.len();
                let (pos, event, _) = due;
                let looks = ctx.world.block(pos).map_or(1, |id| match event {
                    Event::Signal(way) => signals.cost(id, way),
                    _ => rules.cost(id, event),
                });
                stands.extend(self.answer(
                    ctx,
                    (responses, &signals),
                    each,
                    sky,
                    (players, [&felt, bodies]),
                    due,
                ));
                // Each cell it writes counts: a block of several is as many changes.
                let cost = self.records.len().saturating_sub(before).max(looks);
                share = share.saturating_sub(cost);
                *left = left.saturating_sub(cost);
            }
        }
        // Nothing says that what holds a block holds the one that took its place.
        for pos in stands {
            updates.owe(pos, Judges::Queue);
        }
    }

    /// Judges an event of the block at a cell, which comes from so many rules, and runs the rule that
    /// answers it: its change, all or none, then what it tells. The cell of what it leaves, when that
    /// needs something to stand on. `players`: those blocks feel; their boxes, then those no block may
    /// close on.
    fn answer(
        &mut self,
        ctx: &mut FlowContext<'_>,
        (responses, signals): (&mut ResponseUpdates, &SignalRules),
        limits: ResponseLimits,
        sky: &ServerSky,
        (players, [felt, bodies]): (&[(PlayerId, Aabb)], [&[Aabb]; 2]),
        (pos, event, generation): (BlockPos, Event, u16),
    ) -> Option<BlockPos> {
        let around = Around {
            world: ctx.world,
            registry: ctx.registry,
            sky,
            bodies: felt,
            now: ctx.now,
        };
        let rules = Arc::clone(&responses.rules);
        // Read before anything comes of it; a block nobody watches is not looked at again.
        let note = if self.notes.watches(pos) {
            Note::of(around, (&rules, signals), pos, event)
        } else {
            None
        };
        let judged = match event {
            Event::Signal(way) => signals.judge(around, pos, way),
            Event::Pulse(way) => signals.judge_pulse(around, pos, way),
            _ => rules.judge(around, pos, event),
        };
        let run = match judged {
            Judged::Nothing => {
                self.notes_of(note);
                return None;
            }
            Judged::Waits(chunk) => {
                self.notes_of(note.map(|note| note.with(Outcome::Waits(chunk))));
                responses.park(pos, event, generation, chunk);
                return None;
            }
            Judged::Runs(run) => run,
        };
        let next = generation.saturating_add(1);
        let start = self.records.len();
        if let Some(to) = run.to {
            // Read while what the block answers is still there.
            let signal = match event {
                Event::Signal(way) => signals.heard(around, pos, (way, true)),
                Event::Pulse(way) => signals.heard(around, pos, (way, false)),
                _ => None,
            };
            let changing = self.change(ctx, bodies, run.at, run.from, to);
            self.notes.say(start..self.records.len());
            self.notes_of(note.map(|note| {
                let states = [run.from, to];
                note.with(outcome(ctx, bodies, run.at, states, &changing))
            }));
            match changing {
                Changing::Made(_) => {
                    let revision = ctx.messages.revision(run.at.chunk());
                    if let (Some(signal), Some(revision)) = (signal, revision) {
                        self.reached.push(Reached {
                            pos: run.at,
                            was: run.from,
                            block: to,
                            revision,
                            signal,
                        });
                    }
                    self.answered.made(start..self.records.len(), next);
                }
                Changing::Later => {
                    responses.put_off = responses.put_off.saturating_add(1);
                    let due = ctx.now.saturating_add(limits.retry_ticks.max(1));
                    responses.add(pos, event, generation, due);
                    return None;
                }
                Changing::Gone | Changing::NotCached => return None,
            }
        } else {
            self.notes_of(note.map(|note| note.with(Outcome::Stayed)));
        }
        responses.made = responses.made.saturating_add(1);
        for table in run.drops {
            let gives = table.map_or(Gives::Own, Gives::Table);
            self.turned(run.at, run.from, gives);
        }
        let told = Told {
            rules: &rules,
            world: ctx.world,
            registry: ctx.registry,
            max_chain: limits.max_chain,
            due: ctx.now.saturating_add(1),
        };
        for (at, word) in run.tells {
            // A word that no one there listens to is told to no one.
            let heard = told.tell(responses, at, word, next);
            responses.told = responses.told.saturating_add(heard.into());
        }
        let room = MAX_STARTED.saturating_sub(self.particles.len());
        let started = run.particles.into_iter().take(room);
        self.particles
            .extend(started.map(|effect| ParticlesStarted {
                effect,
                at: StartsAt::Block(run.at),
            }));
        let room = MAX_STARTED.saturating_sub(self.sounds.len());
        let started = run.sounds.into_iter().take(room);
        self.sounds.extend(started.map(|sound| SoundStarted {
            sound,
            at: StartsAt::Block(run.at),
        }));
        let room = MAX_STARTED.saturating_sub(self.struck.len());
        let struck = run.struck.into_iter().take(room);
        self.struck
            .extend(struck.filter_map(|(number, does)| Some((players.get(number)?.0, does))));
        run.to
            .filter(|&to| ctx.registry.held_faces(to) != 0)
            .map(|_| run.at)
    }

    /// `sound` is heard at `at`.
    pub(in crate::edit) fn heard_at(&mut self, sound: SoundName, at: BlockPos) {
        if self.sounds.len() < MAX_STARTED {
            let at = StartsAt::Block(at);
            self.sounds.push(SoundStarted { sound, at });
        }
    }

    /// Keeps `note`, if there is one.
    fn notes_of(&mut self, note: Option<Note>) {
        if let Some(note) = note {
            self.notes.add(note);
        }
    }

    /// After every change of the frame: the blocks that answer a press, a change of theirs or one
    /// beside them have it to judge at the next tick.
    pub(crate) fn notice(
        &self,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        responses: &mut ResponseUpdates,
        limits: ResponseLimits,
        now: u32,
    ) {
        if responses.rules.is_empty() {
            return;
        }
        let rules = Arc::clone(&responses.rules);
        let told = Told {
            rules: &rules,
            world,
            registry,
            max_chain: limits.max_chain,
            due: now.saturating_add(1),
        };
        for &pos in &self.answered.pressed {
            told.tell(responses, pos, Event::Pressed, 0);
        }
        // Most changes are far from any block that answers: a chunk whose palette holds none costs
        // no cell read. One without a palette is taken for one that may.
        let mut answering: BTreeMap<ChunkPos, bool> = BTreeMap::new();
        let mut may_answer = |at: BlockPos| {
            *answering.entry(at.chunk()).or_insert_with_key(|&chunk| {
                let blocks = world.chunk(chunk);
                blocks.is_some_and(|blocks| {
                    let palette = blocks.palette();
                    palette.is_none_or(|palette| palette.iter().any(|&id| rules.has(id)))
                })
            })
        };
        // How strong a signal is where it goes is told to those that read it alone.
        let signalled = &self.signalled.records;
        let records = self.records.iter().enumerate();
        let records = records.filter(|(index, _)| !signalled.contains(index));
        let records = records.map(|(index, record)| {
            let own = if self.answered.is_fluid_alone(index) {
                Event::FluidChanged
            } else {
                Event::Changed
            };
            (record.pos, own, self.answered.generation(index))
        });
        // Those time changed before their chunk came: no record says them.
        let arrived = self.aged.arrived().iter();
        let arrived = arrived.map(|&pos| (pos, Event::Changed, 0));
        let changes = records.chain(arrived);
        // Told apart, to the blocks that ask for it alone: a wire changes far more often than a block.
        let asked = if rules.answers_strengths() {
            signalled.clone()
        } else {
            0..0
        };
        for (index, record) in asked
            .clone()
            .zip(self.records.get(asked).unwrap_or_default())
        {
            let generation = self.answered.generation(index);
            for face in Face::ALL {
                let at = face.neighbor(record.pos);
                if may_answer(at) {
                    let event = Event::SignalBeside(face.opposite());
                    told.tell(responses, at, event, generation);
                }
            }
        }
        for (changed, own, generation) in changes {
            let beside = Face::ALL
                .into_iter()
                .map(|face| (face.neighbor(changed), Event::Beside(face.opposite())));
            for (at, event) in std::iter::once((changed, own)).chain(beside) {
                // What one part of a block becomes is not beside its others.
                let within = || {
                    world.cell(at).is_some_and(|cell| {
                        let mut parts = registry.other_parts(cell.first, at);
                        parts.any(|(part, _)| part == changed)
                    })
                };
                if may_answer(at) && !within() {
                    told.tell(responses, at, event, generation);
                }
            }
        }
    }
}

/// What tells blocks of what happens to them, for a tick.
struct Told<'a> {
    rules: &'a ResponseRules,
    world: &'a VoxelWorld,
    registry: &'a BlockRegistry,
    max_chain: u16,
    due: u32,
}

impl Told<'_> {
    /// `event`, which comes from `generation` rules, of the block at `pos` is to be judged when that
    /// block answers it and the chain is not over; whether it is.
    fn tell(
        &self,
        responses: &mut ResponseUpdates,
        pos: BlockPos,
        event: Event,
        generation: u16,
    ) -> bool {
        let cell = self.world.cell(pos);
        let Some(cell) = cell.filter(|&cell| self.rules.hears(cell, event)) else {
            return false;
        };
        let goes_on = responses.goes_on(pos, generation, self.max_chain);
        if goes_on {
            let (at, event) = whole(self.world, self.registry, cell.first, pos, event);
            responses.add(at, event, generation, self.due);
        }
        goes_on
    }
}
