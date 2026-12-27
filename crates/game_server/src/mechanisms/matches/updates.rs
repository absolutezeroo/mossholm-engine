//! Which cores look again, and when: each core of the loaded chunks, found by the chunks its structure
//! reaches into, how far each was gone through, and those that have to look. In memory only: all of it is
//! found again when a chunk comes back, but whether the structure is there, which the core's state says.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;

use bevy::log::warn;
use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, ChunkPos, LocalPos};

use super::{CellBox, Core, Form, MatchRules, Plan, Want, away, between};
use crate::mechanisms::Mechanism;
use crate::mechanisms::around::chunks_of;

/// The most cores whose structure reaches into one chunk: a change there is looked for in each. One past
/// them shows what it did until it is written again or its chunk comes back.
pub(crate) const MAX_CORES_PER_CHUNK: usize = 256;

/// How far one form was gone through.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Progress {
    /// So many of its first cells are right, or in a chunk not loaded.
    right: u16,
    /// Some of these are in a chunk not loaded.
    unknown: bool,
}

/// What is known of a core.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Kept {
    block: BlockId,
    /// Form by form.
    forms: Vec<Progress>,
    /// The form that stands, as last looked at.
    stands: Option<usize>,
    /// The other core that has a block this one wants, both being `alone`.
    yields_to: Option<BlockPos>,
}

/// What a core found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Verdict {
    /// The tick's cells are spent: it goes on at the next.
    Later,
    /// Only a chunk not loaded would tell: it shows what it did.
    Unknown,
    /// Whether the structure is there.
    Known(bool),
}

/// Where a structure is at, for whoever asks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Told<'a> {
    pub plan: &'a Plan,
    /// The form that stands.
    pub stands: Option<&'a Form>,
    /// Of the form nearest to stand: the first cell that is wrong and what it wants.
    pub missing: Option<(BlockPos, &'a Want)>,
    /// How many of that form's cells are right, and how many it has.
    pub right: usize,
    pub of: usize,
    pub yields_to: Option<BlockPos>,
}

type Chunks = BTreeMap<ChunkPos, BTreeMap<LocalPos, Kept>>;

/// The cores of the loaded chunks, and counters since the start. Ticks count from the server's start.
#[derive(Default, Debug)]
pub struct MatchUpdates {
    pub rules: Arc<MatchRules>,
    /// Never an empty entry.
    chunks: Chunks,
    /// Those whose structure reaches into each chunk, and between which cells. Never an empty entry.
    over: BTreeMap<ChunkPos, BTreeMap<BlockPos, CellBox>>,
    /// Those that have to look, and the last that did: the next goes on after it.
    looks: BTreeSet<BlockPos>,
    cursor: Option<BlockPos>,
    /// Those that look again at a tick, their change having been put off.
    waits: BTreeSet<(u32, BlockPos)>,
    /// Cores changed as their structure came or went.
    pub made: u64,
    /// Changes put off: no room among the modified chunks, or a player in the way.
    pub put_off: u64,
    /// Cores past [`MAX_CORES_PER_CHUNK`].
    pub dropped: u64,
    /// Cells of structures looked at.
    pub looked: u64,
}

fn kept(chunks: &mut Chunks, pos: BlockPos) -> Option<&mut Kept> {
    let (chunk, local) = pos.split();
    chunks.get_mut(&chunk)?.get_mut(&local)
}

fn holds((low, high): CellBox, pos: BlockPos) -> bool {
    (low.x..=high.x).contains(&pos.x)
        && (low.y..=high.y).contains(&pos.y)
        && (low.z..=high.z).contains(&pos.z)
}

fn meet((low, high): CellBox, (other_low, other_high): CellBox) -> bool {
    (low.x <= other_high.x && other_low.x <= high.x)
        && (low.y <= other_high.y && other_low.y <= high.y)
        && (low.z <= other_high.z && other_low.z <= high.z)
}

impl MatchUpdates {
    fn kept(&self, pos: BlockPos) -> Option<&Kept> {
        let (chunk, local) = pos.split();
        self.chunks.get(&chunk)?.get(&local)
    }

    /// The state of the core at `pos`, if one is there.
    pub(crate) fn state(&self, pos: BlockPos) -> Option<BlockId> {
        self.kept(pos).map(|kept| kept.block)
    }

    /// How the structure of the core at `pos` stands, as last looked at: its quarter turns, and whether the
    /// other way round.
    pub(crate) fn stands(&self, pos: BlockPos) -> Option<(u8, bool)> {
        let kept = self.kept(pos)?;
        let form = (self.rules.core(kept.block)?.plan.forms).get(kept.stands?)?;
        Some((form.quarters, form.mirrored))
    }

    /// `block` is at `pos` from now on, whole in its cell; `None`: no such block.
    pub(crate) fn settled(&mut self, pos: BlockPos, block: Option<BlockId>) {
        let rules = Arc::clone(&self.rules);
        let old = self.state(pos);
        let core = |id: Option<BlockId>| id.and_then(|id| Some((id, rules.core(id)?)));
        match (core(old), core(block)) {
            (None, None) => {}
            (Some((old, _)), Some((new, _))) if old == new => {}
            // Another state of the same core: what was gone through stands.
            (Some((_, was)), Some((new, core))) if Arc::ptr_eq(&was.plan, &core.plan) => {
                if let Some(kept) = kept(&mut self.chunks, pos) {
                    kept.block = new;
                }
                self.looks.insert(pos);
                if was.shown && !core.shown {
                    self.release(pos, &core.plan);
                }
            }
            (was, now) => {
                if let Some((_, was)) = was {
                    self.remove(pos);
                    self.release(pos, &was.plan);
                }
                if let Some((new, core)) = now {
                    self.insert(pos, new, core);
                }
            }
        }
    }

    fn insert(&mut self, pos: BlockPos, block: BlockId, core: &Core) {
        let cells = core.plan.cells_at(pos);
        let full = |chunk: &ChunkPos| {
            let over = self.over.get(chunk);
            over.is_some_and(|over| over.len() >= MAX_CORES_PER_CHUNK)
        };
        if let Some(chunk) = chunks_of(cells).find(full) {
            if self.dropped == 0 {
                warn!(
                    ?pos,
                    ?chunk,
                    max = MAX_CORES_PER_CHUNK,
                    "operator alert: too many structures reach into this chunk; the cores past the bound \
                     do not look"
                );
            }
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        for chunk in chunks_of(cells) {
            self.over.entry(chunk).or_default().insert(pos, cells);
        }
        let (chunk, local) = pos.split();
        let kept = Kept {
            block,
            forms: vec![Progress::default(); core.plan.forms.len()],
            stands: None,
            yields_to: None,
        };
        self.chunks.entry(chunk).or_default().insert(local, kept);
        self.looks.insert(pos);
    }

    fn remove(&mut self, pos: BlockPos) {
        let (chunk, local) = pos.split();
        let Some(own) = self.chunks.get_mut(&chunk) else {
            return;
        };
        let Some(kept) = own.remove(&local) else {
            return;
        };
        if own.is_empty() {
            self.chunks.remove(&chunk);
        }
        let rules = Arc::clone(&self.rules);
        if let Some(core) = rules.core(kept.block) {
            for chunk in chunks_of(core.plan.cells_at(pos)) {
                if let Some(over) = self.over.get_mut(&chunk) {
                    over.remove(&pos);
                    if over.is_empty() {
                        self.over.remove(&chunk);
                    }
                }
            }
        }
        self.looks.remove(&pos);
    }

    /// What the core at `pos`, of the structure `plan`, keeps from others is no more what it was: those
    /// that yield to it look again.
    fn release(&mut self, pos: BlockPos, plan: &Plan) {
        if !plan.alone {
            return;
        }
        for chunk in chunks_of(plan.cells_at(pos)) {
            for &other in self.over.get(&chunk).into_iter().flat_map(BTreeMap::keys) {
                let kept = self.kept(other);
                if kept.is_some_and(|kept| kept.yields_to == Some(pos)) {
                    self.looks.insert(other);
                }
            }
        }
    }

    /// The cell `pos` holds what `world` says from now on.
    pub(crate) fn changed(&mut self, world: &VoxelWorld, pos: BlockPos) {
        for (&at, &cells) in self.over.get(&pos.chunk()).into_iter().flatten() {
            if !holds(cells, pos) {
                continue;
            }
            let Some(kept) = kept(&mut self.chunks, at) else {
                continue;
            };
            let (Some(core), Some(cell)) = (self.rules.core(kept.block), between(at, pos)) else {
                continue;
            };
            for (form, progress) in core.plan.forms.iter().zip(&mut kept.forms) {
                let place = form.place(cell);
                let Some(place) = place.filter(|&place| place <= progress.right) else {
                    // Nothing it asks for, or past the first wrong cell.
                    continue;
                };
                let Some(&(_, want)) = form.cells.get(usize::from(place)) else {
                    continue;
                };
                let is_wrong = core.plan.is_right(world, want, pos) == Some(false);
                if is_wrong && place < progress.right {
                    progress.right = place;
                    self.looks.insert(at);
                } else if !is_wrong && place == progress.right {
                    self.looks.insert(at);
                }
            }
        }
    }

    /// The next core that has to look, taken out.
    pub(crate) fn next(&mut self) -> Option<BlockPos> {
        let after = self.cursor.map_or(Bound::Unbounded, Bound::Excluded);
        let mut after = self.looks.range((after, Bound::Unbounded));
        let pos = *after.next().or_else(|| self.looks.first())?;
        self.looks.remove(&pos);
        self.cursor = Some(pos);
        Some(pos)
    }

    /// Those that waited for `now` have to look.
    pub(crate) fn wake(&mut self, now: u32) {
        while let Some(&(due, pos)) = self.waits.first()
            && due <= now
        {
            self.waits.pop_first();
            if self.state(pos).is_some() {
                self.looks.insert(pos);
            }
        }
    }

    /// The core at `pos` looks again at `due`.
    pub(crate) fn wait(&mut self, pos: BlockPos, due: u32) {
        self.waits.insert((due, pos));
    }

    /// The core at `pos` goes on through its forms, with `left` cells to look at. `None`: no core there.
    pub(crate) fn look(
        &mut self,
        world: &VoxelWorld,
        pos: BlockPos,
        left: &mut usize,
    ) -> Option<Verdict> {
        let rules = Arc::clone(&self.rules);
        let core = rules.core(self.state(pos)?)?;
        let plan = &core.plan;
        let (mut stands, mut yields_to, mut unknown) = (None, None, false);
        for (at, form) in plan.forms.iter().enumerate() {
            let kept = kept(&mut self.chunks, pos)?;
            let progress = kept.forms.get_mut(at)?;
            while let Some(&(cell, want)) = form.cells.get(usize::from(progress.right)) {
                if *left == 0 {
                    self.looks.insert(pos);
                    return Some(Verdict::Later);
                }
                *left -= 1;
                self.looked = self.looked.saturating_add(1);
                match plan.is_right(world, want, away(pos, cell)) {
                    Some(false) => break,
                    Some(true) => {}
                    None => progress.unknown = true,
                }
                progress.right += 1;
            }
            if usize::from(progress.right) < form.cells.len() {
                continue;
            }
            if progress.unknown {
                unknown = true;
                continue;
            }
            match self.holder(core, form, pos, left) {
                None => {
                    stands = Some(at);
                    break;
                }
                holder => yields_to = yields_to.or(holder),
            }
        }
        let kept = kept(&mut self.chunks, pos)?;
        kept.yields_to = yields_to.filter(|_| stands.is_none());
        let was = std::mem::replace(&mut kept.stands, stands);
        if was != stands {
            self.release(pos, plan);
        }
        Some(match stands {
            Some(_) => Verdict::Known(true),
            None if unknown => Verdict::Unknown,
            None => Verdict::Known(false),
        })
    }

    /// The other core that has a block `form`, around the one at `pos`, wants, both being `alone`: one
    /// that stands. One that says it does and was not gone through since it came is asked first, unless
    /// this one says so too.
    fn holder(
        &self,
        core: &Core,
        form: &Form,
        pos: BlockPos,
        left: &mut usize,
    ) -> Option<BlockPos> {
        if !core.plan.alone {
            return None;
        }
        let cells = form.cells_at(pos);
        for chunk in chunks_of(cells) {
            for (&at, &other_cells) in self.over.get(&chunk).into_iter().flatten() {
                if at == pos || !meet(cells, other_cells) {
                    continue;
                }
                let Some((kept, other)) = self
                    .kept(at)
                    .and_then(|kept| Some((kept, self.rules.core(kept.block)?)))
                else {
                    continue;
                };
                if !other.plan.alone {
                    continue;
                }
                let standing = kept.stands.and_then(|at| other.plan.forms.get(at));
                let has = match standing {
                    None => other.shown && !core.shown,
                    Some(standing) => {
                        *left = left.saturating_sub(form.cells.len());
                        let theirs = (&*other.plan, standing, at);
                        core.plan.shares((form, pos), theirs)
                    }
                };
                if has {
                    return Some(at);
                }
            }
        }
        None
    }

    /// Where the structure of the core at `pos` is at. For whoever asks, not for a tick: when it does not
    /// stand, every cell of every form is looked at.
    pub(crate) fn told(&self, world: &VoxelWorld, pos: BlockPos) -> Option<Told<'_>> {
        let kept = self.kept(pos)?;
        let plan = &*self.rules.core(kept.block)?.plan;
        let stands = kept.stands.and_then(|at| plan.forms.get(at));
        let is_right = |&&(cell, want): &&([i16; 3], u16)| {
            plan.is_right(world, want, away(pos, cell)) == Some(true)
        };
        let nearest = match stands {
            Some(form) => (form, form.cells.len()),
            None => {
                let forms = plan.forms.iter().rev();
                // The first of those that have the most right.
                forms
                    .map(|form| (form, form.cells.iter().filter(is_right).count()))
                    .max_by_key(|&(_, right)| right)?
            }
        };
        let (form, right) = nearest;
        let wrong = |&&(cell, want): &&([i16; 3], u16)| {
            plan.is_right(world, want, away(pos, cell)) == Some(false)
        };
        let missing = form.cells.iter().find(wrong);
        Some(Told {
            plan,
            stands,
            missing: missing
                .filter(|_| stands.is_none())
                .and_then(|&(cell, want)| Some((away(pos, cell), plan.want(want)?))),
            right,
            of: form.cells.len(),
            yields_to: kept.yields_to,
        })
    }

    /// `chunk` entered the world, its cells `cores` ([`MatchRules::scan`]) holding what `block` says. Every
    /// structure that reaches into it is gone through again: time may have changed what is there.
    pub(crate) fn integrated(
        &mut self,
        chunk: ChunkPos,
        cores: &[LocalPos],
        block: impl Fn(BlockPos) -> Option<BlockId>,
    ) {
        for &local in cores {
            let pos = chunk.block(local);
            self.settled(pos, block(pos));
        }
        for &pos in self.over.get(&chunk).into_iter().flat_map(BTreeMap::keys) {
            if let Some(kept) = kept(&mut self.chunks, pos) {
                kept.forms.fill(Progress::default());
                self.looks.insert(pos);
            }
        }
    }

    /// Cores that have to look, now or later.
    #[must_use]
    pub fn len(&self) -> usize {
        self.looks.len() + self.waits.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.looks.is_empty() && self.waits.is_empty()
    }
}

impl Mechanism for MatchUpdates {
    type Rules = MatchRules;

    fn follow(&mut self, rules: &Arc<MatchRules>) {
        self.rules = Arc::clone(rules);
    }

    /// `chunk` left the world: so do its cores, and those that yield to one of them go on doing so, as it
    /// comes back saying that its structure stands. Nothing changes in it meanwhile: the others keep what
    /// they know of it.
    fn unloaded(&mut self, chunk: ChunkPos) {
        let own = self.chunks.get(&chunk).into_iter().flatten();
        let own: Vec<BlockPos> = own.map(|(&local, _)| chunk.block(local)).collect();
        for pos in own {
            self.remove(pos);
        }
        self.waits.retain(|(_, pos)| pos.chunk() != chunk);
    }
}
