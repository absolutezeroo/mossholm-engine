//! Structures that fall at once (ADR 0045, forests stage X1): the content's `collapse`
//! component resolved against the world's registry ([`CollapseRules`]), and the pure
//! [`CollapseRules::plan`] of what falls when a member breaks. The edit path applies a plan
//! as one event of the frame (`FrameEdits::collapse_from`).
//!
//! Members of one structure are linked when face neighbours (two branching members: when
//! their arms join, so of one type). A part of the structure is held when one of its members
//! reaches the ground: an unknown cell (unloaded, outside the world: ADR 0038's "unknown never
//! breaks") or a full face of a block that is neither a member nor a block the structure owns
//! (a branching member: only below, where its arm goes down into a full top face, the rule
//! `BlockRegistry::branch_arms` draws). Breaking a member floods from its linked neighbours, at
//! most the cap of cells; every part not held falls, with the owned cells a fallen member
//! stamps and no member left stamps. Over the cap only the broken cell breaks.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use bevy::prelude::Resource;
use game_content::CollapseRule;
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, Face, FaceSupport};

/// The most owned cells a collapse removes, per member cell of its cap: what bounds the
/// stamps' work (a fallen member stamps at most a disc of 9 × 9 × 7 cells, most shared).
const OWNED_PER_CAP_CELL: usize = 4;

/// The content's `collapse` components on the world's ids (a resource of the server; none
/// when no type collapses).
#[derive(Resource, Clone, Debug, Default)]
pub struct CollapseRules {
    /// Each id's rule, by index into `rules`.
    member: Vec<Option<u16>>,
    rules: Vec<Rule>,
    /// Per id owned by some rule, the widest disc of those rules (radius, height): where a
    /// member keeping that cell can stand.
    keeper_reach: Vec<Option<(i32, i32)>>,
    /// Collapses made, cells they removed, and those refused (over the cap, or the
    /// modified chunks' bounds): counters for the logs and tests.
    pub made: u64,
    pub cells: u64,
    pub over_cap: u64,
    pub not_admitted: u64,
}

#[derive(Clone, Debug)]
struct Rule {
    /// The structure's name, interned: members of one structure link together.
    structure: u16,
    cap: usize,
    owns: Option<Owns>,
}

#[derive(Clone, Debug)]
struct Owns {
    /// Whether each id is an owned block.
    blocks: Vec<bool>,
    around: u8,
    radius: i32,
    height: i32,
}

impl Owns {
    /// Whether `offset` lies in the disc (a feature cover's: `dx² + dz² <= r² + r`).
    fn reaches(&self, offset: [i32; 3]) -> bool {
        in_disc(self.radius, self.height, offset)
    }

    /// Every offset of the disc.
    fn offsets(&self) -> impl Iterator<Item = [i32; 3]> {
        disc(self.radius, self.height)
    }
}

/// Whether `offset` lies in the disc of `radius` and `height` (a feature cover's).
fn in_disc(radius: i32, height: i32, offset: [i32; 3]) -> bool {
    offset[0] * offset[0] + offset[2] * offset[2] <= radius * radius + radius
        && offset[1].abs() <= height
}

/// Every offset of the disc of `radius` and `height`: a disc holds every thinner, lower one.
fn disc(radius: i32, height: i32) -> impl Iterator<Item = [i32; 3]> {
    (-height..=height)
        .flat_map(move |dy| {
            (-radius..=radius).flat_map(move |dz| (-radius..=radius).map(move |dx| [dx, dy, dz]))
        })
        .filter(move |&offset| in_disc(radius, height, offset))
}

/// What breaking a member brings down.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Plan {
    /// Not a member, or every part around it still holds.
    Nothing,
    /// The flood or the owned cells went past the cap: only the broken cell breaks.
    OverCap,
    /// These members fall, in flood order, then these owned cells, sorted.
    Falls {
        members: Vec<BlockPos>,
        owned: Vec<BlockPos>,
    },
}

impl CollapseRules {
    /// The rules of `content` (each type's `collapse`, by type name) on `registry`'s ids: a
    /// type is found by its name (a typed registry's type names, else the block names of an
    /// untyped one); a rule naming a type the registry lacks does nothing.
    #[must_use]
    pub fn new(content: &BTreeMap<String, CollapseRule>, registry: &BlockRegistry) -> Self {
        let names: Vec<Option<&str>> = (0..registry.len())
            .map(|index| {
                let id = BlockId(u16::try_from(index).unwrap_or(u16::MAX));
                registry
                    .block_type(id)
                    .and_then(|block| registry.type_name(block))
                    .or_else(|| registry.name(id))
            })
            .collect();
        // States a player placed (the `placed` trait, the owner's choice of 2026-12-21): never
        // owned, so a collapse never takes a player's build of owned blocks.
        let placed: Vec<bool> = (0..registry.len())
            .map(|index| {
                let id = BlockId(u16::try_from(index).unwrap_or(u16::MAX));
                registry
                    .block_type(id)
                    .and_then(|block| registry.property_id(block, "placed"))
                    .and_then(|property| registry.value_name(id, property))
                    == Some("true")
            })
            .collect();
        let mut structures: BTreeMap<&str, u16> = BTreeMap::new();
        let mut by_type: BTreeMap<&str, u16> = BTreeMap::new();
        let mut rules = Vec::new();
        for (name, rule) in content {
            let next = u16::try_from(structures.len()).unwrap_or(u16::MAX);
            let structure = *structures.entry(rule.structure.as_str()).or_insert(next);
            let owns = rule.owns.as_ref().map(|owns| Owns {
                blocks: names
                    .iter()
                    .zip(&placed)
                    .map(|(name, &placed)| {
                        !placed && name.is_some_and(|name| owns.blocks.iter().any(|b| b == name))
                    })
                    .collect(),
                around: owns.around,
                radius: i32::from(owns.radius),
                height: i32::from(owns.height),
            });
            by_type.insert(
                name.as_str(),
                u16::try_from(rules.len()).unwrap_or(u16::MAX),
            );
            rules.push(Rule {
                structure,
                cap: usize::from(rule.cap),
                owns,
            });
        }
        let keeper_reach = (0..names.len())
            .map(|index| {
                rules
                    .iter()
                    .filter_map(|rule| rule.owns.as_ref())
                    .filter(|owns| owns.blocks.get(index) == Some(&true))
                    .map(|owns| (owns.radius, owns.height))
                    .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))
            })
            .collect();
        Self {
            member: names
                .iter()
                .map(|name| name.and_then(|name| by_type.get(name).copied()))
                .collect(),
            rules,
            keeper_reach,
            ..Self::default()
        }
    }

    /// Whether no type collapses (nothing to do on a break).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    fn rule_of(&self, block: BlockId) -> Option<&Rule> {
        let index = self.member.get(usize::from(block.0)).copied().flatten()?;
        self.rules.get(usize::from(index))
    }

    /// What falls once the member `broken` at `cut` broke (the world `read` gives already
    /// holds there what the break left, air as a rule; `None`: a cell not known, unloaded or
    /// outside the world). At most `max_cells` member cells are flooded (and the rule's own cap);
    /// the owned cells at most four times that.
    pub fn plan(
        &self,
        registry: &BlockRegistry,
        cut: BlockPos,
        broken: BlockId,
        max_cells: usize,
        read: impl Fn(BlockPos) -> Option<Cell>,
    ) -> Plan {
        let Some(rule) = self.rule_of(broken) else {
            return Plan::Nothing;
        };
        let cap = rule.cap.min(max_cells);
        let mut cells: HashMap<BlockPos, Option<Cell>> = HashMap::new();
        let mut read = |pos: BlockPos| *cells.entry(pos).or_insert_with(|| read(pos));
        // A member of the broken block's structure, by its id.
        let member = |cell: Option<Cell>| -> Option<BlockId> {
            let cell = cell?;
            (cell.second == BlockId::AIR)
                .then_some(cell.first)
                .filter(|&id| {
                    self.rule_of(id)
                        .is_some_and(|r| r.structure == rule.structure)
                })
        };
        // Two members joined: branching ones only to their own type, as their arms are.
        let linked = |a: BlockId, b: BlockId| {
            if registry.branch(a).is_some() || registry.branch(b).is_some() {
                registry.branch(a).is_some()
                    && registry.branch(b).is_some()
                    && registry.block_type(a) == registry.block_type(b)
            } else {
                true
            }
        };
        // Owned by the rule of the member `by`.
        let owned_by = |by: BlockId, cell: Cell| {
            cell.second == BlockId::AIR
                && self
                    .rule_of(by)
                    .and_then(|r| r.owns.as_ref())
                    .is_some_and(|owns| owns.blocks.get(usize::from(cell.first.0)) == Some(&true))
        };
        // The flood: each component from a linked neighbour of the cut, until it is held (it
        // stays) or closed (it falls). A component reaching a cell an earlier one visited is
        // that one, which stopped because it was held.
        let mut visited: HashMap<BlockPos, usize> = HashMap::new();
        let mut held: Vec<bool> = Vec::new();
        let mut falling: Vec<BlockPos> = Vec::new();
        for face in Face::ALL {
            let seed = face.neighbor(cut);
            let Some(seed_id) = member(read(seed)) else {
                continue;
            };
            if !linked(broken, seed_id) || visited.contains_key(&seed) {
                continue;
            }
            let component = held.len();
            held.push(false);
            let mut found = vec![seed];
            visited.insert(seed, component);
            let mut queue = VecDeque::from([(seed, seed_id)]);
            'flood: while let Some((pos, id)) = queue.pop_front() {
                for face in Face::ALL {
                    let next = face.neighbor(pos);
                    let Some(cell) = read(next) else {
                        held[component] = true;
                        break 'flood;
                    };
                    if let Some(next_id) = member(Some(cell))
                        && linked(id, next_id)
                    {
                        match visited.get(&next).copied() {
                            Some(other) if other != component => {
                                held[component] = true;
                                break 'flood;
                            }
                            Some(_) => {}
                            None => {
                                if visited.len() >= cap {
                                    return Plan::OverCap;
                                }
                                visited.insert(next, component);
                                found.push(next);
                                queue.push_back((next, next_id));
                            }
                        }
                        continue;
                    }
                    if member(Some(cell)).is_some() || owned_by(id, cell) {
                        continue;
                    }
                    let grounds = if registry.branch(id).is_some() {
                        face == Face::NegY
                            && registry.cell_support_offered(cell, Face::PosY) == FaceSupport::Full
                    } else {
                        registry.cell_support_offered(cell, face.opposite()) == FaceSupport::Full
                    };
                    if grounds {
                        held[component] = true;
                        break 'flood;
                    }
                }
            }
            if !held[component] {
                falling.extend(found);
            }
        }
        let fallen: HashSet<BlockPos> = falling.iter().copied().collect();
        // The owned cells: stamped by a removed member (a fallen one, or the cut itself) and by
        // no member left (of any rule owning that block, within its own disc). A cell where a
        // keeper may stand that is not known keeps it (ADR 0038: unknown never breaks).
        let mut owned: Vec<BlockPos> = Vec::new();
        let mut seen: HashSet<BlockPos> = HashSet::new();
        let mut sources: Vec<(BlockPos, BlockId)> = Vec::with_capacity(falling.len() + 1);
        sources.push((cut, broken));
        for &pos in &falling {
            if let Some(id) = member(read(pos)) {
                sources.push((pos, id));
            }
        }
        for (pos, id) in sources {
            let Some(owns) = self.rule_of(id).and_then(|r| r.owns.as_ref()) else {
                continue;
            };
            if registry
                .branch(id)
                .is_some_and(|(radius, _)| radius > owns.around)
            {
                continue;
            }
            for offset in owns.offsets() {
                let at = BlockPos::new(pos.x + offset[0], pos.y + offset[1], pos.z + offset[2]);
                if seen.contains(&at) {
                    continue;
                }
                let Some(cell) = read(at) else {
                    continue;
                };
                if !owned_by(id, cell) {
                    continue;
                }
                seen.insert(at);
                let (radius, height) = self
                    .keeper_reach
                    .get(usize::from(cell.first.0))
                    .copied()
                    .flatten()
                    .unwrap_or((owns.radius, owns.height));
                let kept = disc(radius, height).any(|o| {
                    let by = BlockPos::new(at.x + o[0], at.y + o[1], at.z + o[2]);
                    // The cut holds what the break left there: nothing, or a member that keeps
                    // its own.
                    if fallen.contains(&by) {
                        return false;
                    }
                    match read(by) {
                        None => true,
                        held => self.stamps(registry, by, held, at, cell),
                    }
                });
                if !kept {
                    if owned.len() >= cap.saturating_mul(OWNED_PER_CAP_CELL) {
                        return Plan::OverCap;
                    }
                    owned.push(at);
                }
            }
        }
        if falling.is_empty() && owned.is_empty() {
            return Plan::Nothing;
        }
        owned.sort_unstable();
        Plan::Falls {
            members: falling,
            owned,
        }
    }

    /// Whether the cell `at` (holding `cell`) is stamped by the member held at `by`: a member
    /// of a rule owning that block, thin enough, with `at` in its disc.
    fn stamps(
        &self,
        registry: &BlockRegistry,
        by: BlockPos,
        member: Option<Cell>,
        at: BlockPos,
        cell: Cell,
    ) -> bool {
        let Some(member) = member.filter(|m| m.second == BlockId::AIR).map(|m| m.first) else {
            return false;
        };
        let Some(owns) = self.rule_of(member).and_then(|r| r.owns.as_ref()) else {
            return false;
        };
        owns.blocks.get(usize::from(cell.first.0)) == Some(&true)
            && registry
                .branch(member)
                .is_none_or(|(radius, _)| radius <= owns.around)
            && owns.reaches([at.x - by.x, at.y - by.y, at.z - by.z])
    }
}

#[cfg(test)]
mod tests;
