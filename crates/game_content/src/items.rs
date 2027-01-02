//! Item types (ADR 0023), as data. A file `items/<name>.ron` is the item `pack:name`, with
//! optional sections. Every placeable block also makes an item of its own name that places it,
//! unless its file says `item: none`; an item file of that name changes that item.
//!
//! [`ItemRegistry`] holds the types in name order. A type's [`ItemTypeId`] is its place in that
//! order, the same for a server and its clients (it travels in the registry snapshot) and never
//! stored: a save writes the name.

mod changes;
mod consumed;
mod cooldown;
mod fuel;
mod held;
mod holders;
mod load;
mod lying;
mod places;
mod pours;
mod sections;
mod strikes;
mod tags;
#[cfg(test)]
mod tests;
mod throws;
mod wear;
mod worn;

use game_voxel::{
    AIR_NAME, BlockRegistry, ItemTypeId,
    mining::{MAX_TOOL_CLASSES, Tool},
    motion::LyingMotion,
    registry::{MAX_BLOCK_NAME_LEN, is_valid_name},
};

use crate::improvements::ImprovementTable;
use crate::projectiles::FlightTable;

pub use changes::ItemChanges;
pub(crate) use changes::item_at;
pub use consumed::{
    CONSUMED_MS, Consumed, ConsumedGauge, ConsumedItems, ConsumedRules, ConsumedStatus,
    ConsumedUnder, MAX_CONSUMED_ENTRIES,
};
pub use cooldown::{COOLDOWN_MS, Cooldown, CooldownRules};
pub use fuel::{FuelItems, FuelRules};
pub use held::{HeldItems, HeldRules, MAX_GIVEN};
pub(crate) use holders::Taken;
pub use holders::{HolderItems, MAX_HOLDER_NAMES};
pub(crate) use load::{ItemBlock, ItemPack, ItemRules, LoadedItems, load_hand, load_items};
pub use lying::{
    JOINS_WITHIN, LIES_S, LiesFor, LyingItems, LyingRules, MAX_JOINS_WITHIN, MAX_SURVIVED,
    MAX_TAKEN_WITHIN, MotionRules, TAKEN_AFTER_MS, TAKEN_WITHIN, THROWER_WAITS_MS,
};
pub use places::{MAX_PLACED_ON, PLACES_WITHIN, PlacesRules, Placing};
pub use pours::{PouringItems, PoursRules};
pub use sections::ItemSections;
pub use strikes::{
    BLOW_MS, BlowRules, MAX_ARC, MAX_BLOWS, MAX_CHAIN_MS, MAX_PUSH, MAX_STRUCK, STRIKE_REACH,
    StrikeBlow, Strikes, StrikesRules, StrikingItems,
};
pub(crate) use tags::named;
pub use tags::{ItemJoins, ItemTags};
pub use throws::{
    Drawn, DrawnRules, MAX_DRAWN_MS, MAX_SPREAD, THROW_SPEED, ThrownItems, Throws, ThrowsRules,
};
pub use wear::{AtEnd, Durability, MAX_MENDS, MAX_USE_COST, Mend, UseCosts, mended};
pub use worn::WornRules;

/// The most item types one registry holds: every [`ItemTypeId`].
pub const MAX_ITEM_TYPES: usize = u16::MAX as usize + 1;
/// The most one stack holds.
pub const MAX_STACK: u16 = 999;
/// What a stack holds when its item's file does not say.
pub const DEFAULT_STACK: u16 = 99;
/// The most bytes one item file may have, checked before it is parsed.
pub const MAX_ITEM_FILE_BYTES: usize = 16 * 1024;

/// What one item type is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ItemType {
    /// `pack:name`, what files and saves say.
    pub name: String,
    /// The most one stack holds: 1 to [`MAX_STACK`], 1 for an item that wears.
    pub max_stack: u16,
    /// How it wears; `None` for an item that does not. Read back from a snapshot, it has its uses
    /// alone: what they cost and their end are the server's.
    pub durability: Option<Durability>,
    /// The block it places, by name: placing picks the state (ADR 0035).
    pub places: Option<String>,
    /// What it asks for that, plain for an item that places nothing.
    pub placing: Placing,
    /// What it gives to mining (ADR 0023), each of its own class, the one the hand shows first; none: it mines as a
    /// hand does.
    pub tools: Vec<Tool>,
    /// How it is consumed; `None` for an item that is not (ADR 0086).
    pub consumed: Option<Consumed>,
    /// What its player waits for after a use; `None` for an item used again at once.
    pub cooldown: Option<Cooldown>,
    /// How its player strikes with it; `None`: as with a bare hand (ADR 0101).
    pub strikes: Option<Strikes>,
    /// How its use is held to gather power; `None` for an item that is not drawn (ADR 0106).
    pub drawn: Option<Drawn>,
    /// What leaves the hand by its use; `None` for an item that throws nothing.
    pub throws: Option<Throws>,
    /// What it flies as, by its number among the projectiles; `None` for an item that does not fly.
    pub projectile: Option<u16>,
    /// The stacks one of it holds; `None` for an item that holds none. The server's alone: a
    /// client is never told what is inside, so neither the snapshot nor the hash carries it.
    pub holds: Option<Holds>,
    /// Whether blocks that would go at once are left alone by whoever holds it (`ModeRules::breaks_at_once`).
    pub spares_blocks: bool,
    /// How a stack of it moves while it lies in the world (ADR 0091).
    pub lies: LyingMotion,
}

impl ItemType {
    /// The item `name` that does nothing, in stacks of [`DEFAULT_STACK`].
    #[must_use]
    pub fn plain(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            max_stack: DEFAULT_STACK,
            durability: None,
            places: None,
            placing: Placing::PLAIN,
            tools: Vec::new(),
            consumed: None,
            cooldown: None,
            strikes: None,
            drawn: None,
            throws: None,
            projectile: None,
            holds: None,
            spares_blocks: false,
            lies: LyingMotion::DEFAULT,
        }
    }

    /// Whether it is a tool of `class`, of `tier` at least.
    #[must_use]
    pub fn is_tool(&self, class: &str, tier: u8) -> bool {
        Tool::of_class(&self.tools, class).is_some_and(|tool| tool.tier >= tier)
    }

    /// How many uses it takes; `None` for an item that does not wear.
    pub fn uses(&self) -> Option<u16> {
        self.durability.as_ref().map(|durability| durability.max)
    }

    /// The wear of one made of another that had `wear`: however worn that was, it has a use left. None for an
    /// item that does not wear.
    pub fn made_with(&self, wear: u16) -> u16 {
        self.uses()
            .map_or(0, |uses| wear.min(uses.saturating_sub(1)))
    }

    /// Whether one that has taken `wear` uses has none left: it mines as a hand does.
    pub fn is_worn_out(&self, wear: u16) -> bool {
        self.uses().is_some_and(|uses| wear >= uses)
    }
}

/// The stacks an item holds, as a container does (`docs/specs/mod-data.md`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Holds {
    /// The stacks inside it, at most: 1 to [`MAX_HOLD_SLOTS`].
    pub slots: u16,
    /// The most one of them holds, past its item's usual stack: 1 or more.
    pub per_slot: u16,
}

/// The most stacks one item may hold.
pub const MAX_HOLD_SLOTS: u16 = 1024;

/// Every item type of the loaded content, in name order.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct ItemRegistry {
    types: Vec<ItemType>,
    /// How a bare hand strikes, and whatever does not strike by itself.
    hand: Option<Strikes>,
    /// What flies, and how (ADR 0106).
    flights: FlightTable,
    /// What its stacks may carry besides their type (ADR 0107).
    improvements: ImprovementTable,
}

/// What a player holds, for what it strikes with.
#[derive(Clone, Copy, Debug)]
pub struct Holding<'a> {
    pub item: &'a ItemType,
    /// It has no use left.
    pub worn_out: bool,
    /// How many there are; `None` where they are not counted.
    pub count: Option<u16>,
}

/// Why item types were refused.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ItemError {
    #[error(
        "item `{0}`: expected `namespace:name` with `[a-z0-9_]` parts, at most {MAX_BLOCK_NAME_LEN} bytes"
    )]
    InvalidName(String),
    #[error("item `{0}`: out of name order, or given twice")]
    Unordered(String),
    #[error("more than {MAX_ITEM_TYPES} item types")]
    TooMany,
    #[error("item `{name}`: a stack of {stack}, expected 1 to {MAX_STACK}")]
    StackRange { name: String, stack: u16 },
    #[error("item `{0}`: an item with `durability` stacks to 1")]
    WearsAndStacks(String),
    #[error("item `{0}`: a `durability` of 0, expected 1 or more")]
    NoDurability(String),
    #[error(
        "item `{0}`: `holds` takes 1 to {MAX_HOLD_SLOTS} `slots` and a `per_slot` of 1 or more"
    )]
    BadHolds(String),
    #[error("item `{name}`: `holds`: {problem}")]
    BadHolder { name: String, problem: String },
    #[error("item `{name}`: `durability`: {problem}")]
    BadWear { name: String, problem: String },
    #[error("item `{0}`: an item that `holds` stacks stacks to 1")]
    HoldsAndStacks(String),
    #[error("item `{name}`: places `{block}`, which is no block")]
    NotABlock { name: String, block: String },
    #[error(
        "item `{0}`: a `tool` takes a `class` named `namespace:name` and a `speed` of 100 to \
         10000 percent, and is of 1 to {MAX_TOOL_CLASSES} classes, each once"
    )]
    BadTool(String),
    #[error("item `{name}`: `places`: {problem}")]
    BadPlaces { name: String, problem: String },
    #[error("item `{name}`: `consumed`: {problem}")]
    BadConsumed { name: String, problem: String },
    #[error("item `{name}`: `held`: {problem}")]
    BadHeld { name: String, problem: String },
    #[error("item `{name}`: `worn`: {problem}")]
    BadWorn { name: String, problem: String },
    #[error("item `{name}`: `cooldown`: {problem}")]
    BadCooldown { name: String, problem: String },
    #[error("item `{name}`: `strikes`: {problem}")]
    BadStrikes { name: String, problem: String },
    #[error("the bare hand: {0}")]
    BadHand(String),
    #[error("item `{name}`: `{section}`: {problem}")]
    BadThrown {
        name: String,
        /// The section of its file that is wrong.
        section: &'static str,
        problem: String,
    },
    #[error("{0}")]
    BadFlights(String),
    #[error("{0}")]
    BadImprovements(String),
    #[error("item `{name}`: `{section}` leaves `{leaves}`, which is no item")]
    LeavesNothing {
        name: String,
        /// The section of its file that says so.
        section: &'static str,
        leaves: String,
    },
    #[error("item `{name}`: `lies`: {problem}")]
    BadLies { name: String, problem: String },
    #[error("an item file of more than {MAX_ITEM_FILE_BYTES} bytes")]
    FileTooLarge,
    /// A file of `item_changes/` is wrong.
    #[error("{0}")]
    BadChange(String),
}

/// The rules one item type obeys, whoever made it: a pack's files or a server's snapshot.
/// `is_block` says whether a name is a block it may place.
fn check(item: &ItemType, is_block: impl Fn(&str) -> bool) -> Result<(), ItemError> {
    let name = || item.name.clone();
    if item.name.len() > MAX_BLOCK_NAME_LEN || !is_valid_name(&item.name) {
        return Err(ItemError::InvalidName(name()));
    }
    if !(1..=MAX_STACK).contains(&item.max_stack) {
        return Err(ItemError::StackRange {
            name: name(),
            stack: item.max_stack,
        });
    }
    match item.uses() {
        Some(0) => return Err(ItemError::NoDurability(name())),
        Some(_) if item.max_stack != 1 => return Err(ItemError::WearsAndStacks(name())),
        _ => {}
    }
    if let Some(holds) = item.holds {
        if !(1..=MAX_HOLD_SLOTS).contains(&holds.slots) || holds.per_slot == 0 {
            return Err(ItemError::BadHolds(name()));
        }
        if item.max_stack != 1 {
            return Err(ItemError::HoldsAndStacks(name()));
        }
    }
    let placing = item.placing.problem().or_else(|| {
        let idle = item.places.is_none() && !item.placing.is_plain();
        idle.then(|| "it places nothing".to_owned())
    });
    if let Some(problem) = placing {
        return Err(ItemError::BadPlaces {
            name: name(),
            problem,
        });
    }
    if !Tool::are_valid(&item.tools) {
        return Err(ItemError::BadTool(name()));
    }
    if let Some(problem) = item.consumed.as_ref().and_then(Consumed::problem) {
        return Err(ItemError::BadConsumed {
            name: name(),
            problem,
        });
    }
    if let Some(problem) = item.cooldown.as_ref().and_then(Cooldown::problem) {
        return Err(ItemError::BadCooldown {
            name: name(),
            problem,
        });
    }
    if let Some(problem) = item.strikes.as_ref().and_then(Strikes::problem) {
        return Err(ItemError::BadStrikes {
            name: name(),
            problem,
        });
    }
    let drawn = item.drawn.and_then(Drawn::problem);
    let throws = item.throws.as_ref().and_then(Throws::problem);
    if let Some((section, problem)) =
        (drawn.map(|problem| ("drawn", problem))).or_else(|| Some(("throws", throws?)))
    {
        return Err(ItemError::BadThrown {
            name: name(),
            section,
            problem,
        });
    }
    if !item.lies.is_valid() {
        return Err(ItemError::BadLies {
            name: name(),
            problem: "a `motion` out of its bounds".to_owned(),
        });
    }
    match &item.places {
        Some(block) if block == AIR_NAME || !is_valid_name(block) || !is_block(block) => {
            Err(ItemError::NotABlock {
                name: name(),
                block: block.clone(),
            })
        }
        _ => Ok(()),
    }
}

impl ItemRegistry {
    /// `types`, checked: in name order with no name twice, each one's rules held, what it places
    /// a block of `blocks`.
    pub fn new(types: Vec<ItemType>, blocks: &BlockRegistry) -> Result<Self, ItemError> {
        if types.len() > MAX_ITEM_TYPES {
            return Err(ItemError::TooMany);
        }
        let is_block = |name: &str| blocks.type_of(name).is_some() || blocks.id_of(name).is_some();
        let mut previous: Option<&str> = None;
        for item in &types {
            check(item, is_block)?;
            if previous.is_some_and(|previous| previous >= item.name.as_str()) {
                return Err(ItemError::Unordered(item.name.clone()));
            }
            previous = Some(&item.name);
        }
        Ok(Self {
            types,
            ..Self::default()
        })
    }

    /// These, and how a bare hand strikes; without it, it strikes nobody.
    pub fn with_hand(self, hand: Option<Strikes>) -> Result<Self, ItemError> {
        match hand.as_ref().and_then(Strikes::problem) {
            Some(problem) => Err(ItemError::BadHand(problem)),
            None => Ok(Self { hand, ..self }),
        }
    }

    /// These, and what flies: what each item flies as is one of them, and so is what each takes to throw, or itself.
    pub fn with_flights(self, flights: FlightTable) -> Result<Self, ItemError> {
        let flies = |item: &ItemType| {
            let number = item.projectile?;
            flights.get(number).map(|_| ())
        };
        for item in &self.types {
            let bad = |section, problem: &str| ItemError::BadThrown {
                name: item.name.clone(),
                section,
                problem: problem.to_owned(),
            };
            if item.projectile.is_some() && flies(item).is_none() {
                return Err(bad("projectile", "it is no projectile there is"));
            }
            let taken = item
                .throws
                .as_ref()
                .map_or(&[][..], |throws| throws.takes.as_slice());
            if !taken
                .iter()
                .all(|&id| self.get(id).and_then(flies).is_some())
            {
                return Err(bad("throws", "it takes an item that has no `projectile`"));
            }
        }
        Ok(Self { flights, ..self })
    }

    /// What flies, and how.
    #[must_use]
    pub fn flights(&self) -> &FlightTable {
        &self.flights
    }

    /// What their stacks may carry (ADR 0107): none until the packs' tags of items are read.
    #[must_use]
    pub fn improvements(&self) -> &ImprovementTable {
        &self.improvements
    }

    /// These, and what their stacks may carry: a table made for as many items.
    pub(crate) fn set_improvements(&mut self, improvements: ImprovementTable) {
        self.improvements = improvements;
    }

    /// The items that `item` takes one of to throw, once the packs' tags are read. The problem when it cannot.
    pub(crate) fn set_ammunition(
        &mut self,
        item: ItemTypeId,
        takes: Vec<ItemTypeId>,
    ) -> Result<(), String> {
        for &id in &takes {
            let one = self.get(id).filter(|one| one.projectile.is_none());
            if let Some(one) = one {
                return Err(format!("`{}` has no `projectile` to fly as", one.name));
            }
        }
        let item = self.types.get_mut(usize::from(item.0));
        if let Some(throws) = item.and_then(|item| item.throws.as_mut()) {
            throws.takes = takes;
        }
        Ok(())
    }

    /// How a bare hand strikes.
    pub fn hand(&self) -> Option<&Strikes> {
        self.hand.as_ref()
    }

    /// How a player who holds `held` strikes, and whether that is what the item itself says: worn out, or in a pile
    /// though it wears, it strikes as a bare hand does. The server and the clients ask the same.
    pub fn strikes(&self, held: Option<Holding<'_>>) -> Option<(&Strikes, bool)> {
        let own = held.and_then(|held| {
            let piled = held.item.durability.is_some() && held.count.is_some_and(|count| count > 1);
            // Of the registry, which outlives what is held.
            let item = self.get(self.id_of(&held.item.name)?)?;
            item.strikes.as_ref().filter(|_| !held.worn_out && !piled)
        });
        (own.map(|own| (own, true))).or_else(|| Some((self.hand.as_ref()?, false)))
    }

    pub fn len(&self) -> usize {
        self.types.len()
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    pub fn get(&self, id: ItemTypeId) -> Option<&ItemType> {
        self.types.get(usize::from(id.0))
    }

    /// The type named `name` (`pack:name`).
    pub fn id_of(&self, name: &str) -> Option<ItemTypeId> {
        let index = self
            .types
            .binary_search_by(|item| item.name.as_str().cmp(name))
            .ok()?;
        u16::try_from(index).ok().map(ItemTypeId)
    }

    /// The item of the block `block`, by type name: the one of its own name, else the first by name that
    /// places it. What a block gives when it goes, unless its file says otherwise.
    pub fn of_block(&self, block: &str) -> Option<ItemTypeId> {
        self.id_of(block).or_else(|| {
            let mut items = self.iter();
            items.find_map(|(id, item)| (item.places.as_deref() == Some(block)).then_some(id))
        })
    }

    /// Every type, in id (and name) order.
    pub fn iter(&self) -> impl Iterator<Item = (ItemTypeId, &ItemType)> {
        (0..=u16::MAX).map(ItemTypeId).zip(&self.types)
    }
}
