//! What blocks do to bodies, and the kinds of harm (ADR 0086), on a world's ids: which states hurt
//! who touches them, which make a fall harm less, which destroy the stacks that lie against them (ADR
//! 0091), and what each harm takes and says. Who is harmed,
//! and when, is `gauges`' to work out.

use std::collections::{BTreeMap, BTreeSet};

use game_content::blocks::StateTouch;
use game_content::harms::{FallHarm, PackHarms};
use game_sim::TICK_HZ;
use game_voxel::{BlockId, BlockRegistry};

/// A kind of harm.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HarmKind {
    /// `pack:name`.
    pub name: String,
    /// The gauge it takes from, `pack:name`.
    pub takes_from: String,
    /// The harm a fall does.
    pub fall: Option<FallHarm>,
    /// The harm it is a kind of, `pack:name`.
    pub kind_of: Option<String>,
    /// The status it gives, `pack:name`.
    pub gives: Option<String>,
    /// The key of what is said of a death by it.
    pub words: Option<String>,
}

/// The harm a state does to who touches it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hurt {
    /// The place of its kind in [`TouchRules::kinds`].
    pub kind: u16,
    /// In thousandths.
    pub amount: i32,
    /// Ticks before the same body may take it again.
    pub every: u32,
    pub sneaking_safe: bool,
}

/// What blocks do to bodies, and the kinds of harm.
#[derive(Clone, Default, Debug)]
pub struct TouchRules {
    /// Sorted by name.
    kinds: Vec<HarmKind>,
    /// By block id; empty when nothing hurts.
    hurts: Vec<Option<Hurt>>,
    /// In hundredths, by block id; empty when nothing cushions a fall.
    cushions: Vec<u8>,
    /// The kind of harm by which each destroys stacks, by block id; empty when nothing does.
    destroys: Vec<Option<u16>>,
}

impl TouchRules {
    /// The rules of `touch`, by block type, and of `harms`, on `registry`'s ids. A type the registry lacks does
    /// nothing, and so does a state that names no harm (the content's loader checked them).
    #[must_use]
    pub fn new(
        touch: &BTreeMap<String, Vec<StateTouch>>,
        harms: &PackHarms,
        registry: &BlockRegistry,
    ) -> Self {
        let kinds: Vec<HarmKind> = harms
            .iter()
            .map(|(name, rules)| HarmKind {
                name: name.to_owned(),
                takes_from: rules.takes_from.clone(),
                fall: rules.fall,
                kind_of: rules.kind_of.clone(),
                gives: rules.gives.clone(),
                words: rules.words.clone(),
            })
            .collect();
        let mut rules = Self {
            kinds,
            ..Self::default()
        };
        if touch.is_empty() {
            return rules;
        }
        let types: BTreeMap<_, _> = touch
            .iter()
            .filter_map(|(name, states)| Some((registry.type_of(name)?, states)))
            .collect();
        let of = |id: BlockId| {
            let states = types.get(&registry.block_type(id)?)?;
            states.get(usize::from(registry.state_index(id)?))
        };
        let hurts: Vec<Option<Hurt>> = registry
            .ids()
            .map(|id| {
                let hurts = of(id)?.hurts.as_ref()?;
                Some(Hurt {
                    kind: rules.kind(&hurts.harm)?,
                    amount: hurts.amount,
                    every: ticks(hurts.every_ms),
                    sneaking_safe: hurts.sneaking_safe,
                })
            })
            .collect();
        if hurts.iter().any(Option::is_some) {
            rules.hurts = hurts;
        }
        let cushions: Vec<u8> = registry
            .ids()
            .map(|id| of(id).map_or(0, |state| state.cushions))
            .collect();
        if cushions.iter().any(|percent| *percent > 0) {
            rules.cushions = cushions;
        }
        let destroys: Vec<Option<u16>> = registry
            .ids()
            .map(|id| rules.kind(of(id)?.destroys_items.as_ref()?))
            .collect();
        if destroys.iter().any(Option::is_some) {
            rules.destroys = destroys;
        }
        rules
    }

    /// Every kind of harm; the place of one here is its number.
    #[must_use]
    pub fn kinds(&self) -> &[HarmKind] {
        &self.kinds
    }

    /// The number of the harm of that full name.
    #[must_use]
    pub fn kind(&self, name: &str) -> Option<u16> {
        let at = (self.kinds)
            .binary_search_by(|kind| kind.name.as_str().cmp(name))
            .ok()?;
        u16::try_from(at).ok()
    }

    /// The number of the harm `name` names: its full name, or the part after the pack when one harm
    /// alone has it.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<u16> {
        if let Some(kind) = self.kind(name) {
            return Some(kind);
        }
        let mut found = (0..)
            .zip(&self.kinds)
            .filter(|(_, kind)| (kind.name.split_once(':')).is_some_and(|(_, path)| path == name));
        let (kind, _) = found.next()?;
        found.next().is_none().then_some(kind)
    }

    /// Whether some block hurts who touches it.
    #[must_use]
    pub fn any_hurts(&self) -> bool {
        !self.hurts.is_empty()
    }

    /// The harm the block `id` does to who touches it.
    #[must_use]
    pub fn hurt(&self, id: BlockId) -> Option<Hurt> {
        *self.hurts.get(usize::from(id.0))?
    }

    /// The part of a fall onto the block `id` that harms nothing, in hundredths.
    #[must_use]
    pub fn cushion(&self, id: BlockId) -> u8 {
        self.cushions.get(usize::from(id.0)).copied().unwrap_or(0)
    }

    /// Whether some block destroys the stacks that lie against it.
    #[must_use]
    pub fn any_destroys(&self) -> bool {
        !self.destroys.is_empty()
    }

    /// The kind of harm by which the block `id` destroys the stacks that lie against it.
    #[must_use]
    pub fn destroys(&self, id: BlockId) -> Option<u16> {
        *self.destroys.get(usize::from(id.0))?
    }

    /// Whether the kind `kind` is one of `of`, full names, or a kind of one of them.
    #[must_use]
    pub fn is_of(&self, kind: u16, of: &BTreeSet<String>) -> bool {
        (self.nearest(kind, |name| of.contains(name).then_some(()))).is_some()
    }

    /// What `find` finds of the name of the kind `kind`, else of the one it is a kind of, and so on.
    pub fn nearest<T>(&self, kind: u16, find: impl Fn(&str) -> Option<T>) -> Option<T> {
        self.family(kind).find_map(|kind| find(&kind.name))
    }

    /// The kind `kind` and those it is one of, from the nearest.
    pub fn family(&self, kind: u16) -> impl Iterator<Item = &HarmKind> {
        let get = |kind: u16| self.kinds.get(usize::from(kind));
        let parents = std::iter::successors(get(kind), move |kind| {
            get(self.kind(kind.kind_of.as_ref()?)?)
        });
        // The loader refuses a loop; never one without end.
        parents.take(self.kinds.len())
    }
}

/// At least one.
fn ticks(ms: u32) -> u32 {
    (ms.saturating_mul(TICK_HZ) / 1000).max(1)
}
