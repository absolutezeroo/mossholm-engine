//! The world as a script reads it: lent to the runtime for the length of a tick's calls, as it
//! asks to own what it is given.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::Entity;
use game_content::blocks::ScriptParam;
use game_content::gauges::GaugeTable;
use game_content::items::HeldItems;
use game_content::modes::{ModeRule, ModeRules, ModeTable};
use game_content::realms::MAIN_REALM;
use game_content::recipes::{Recipe, RecipeTable};
use game_protocol::{CreatureId, PlayerId};
use game_script::{
    BlockBox, Command, Creature, Given, GroundStack, Improvement, Ingredient, InnerStack, ItemKind,
    LootDrawn, LootEntry, Pos, ScriptWorld, Stack, WaitingStack, WornStack, box_of,
};
use game_sim::{Gauges, Items, Statuses, TICK_HZ, Tick, VoxelWorld};
use game_voxel::registry::PropertyId;
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, ItemTypeId};

use crate::creatures::{Creatures, Kinds, SeenCreature};
use crate::gauges::PlayerGauges;
use crate::inventory::{self, Containers, GroundView, Inventory, Lain, StackData};
use crate::mechanisms::BlockScripts;
use crate::mechanisms::MatchRules;
use crate::mechanisms::ReservoirRules;
use crate::mechanisms::around::first_part;
use crate::mechanisms::networks::Networks;
use crate::mechanisms::reservoirs::Reservoir;
use crate::screens::Lists;
use crate::waiting::Listed;
use crate::world::{BlockData, BlockFluids, ChunkGenerator, ChunkMessages};

use super::commands::About;
use super::containers::BlockSlots;
use super::known::{self, LootTables};
use super::run::{realm_told, script_pos_in};
use super::screens::Shown;
use super::sky::SkyView;
use game_persistence::RealmId;

/// A player as scripts see it.
pub(super) struct Seen {
    pub entity: Entity,
    /// The cell its feet are in, with its realm: the runtime tells it to the packs that know of that one.
    pub feet: Option<Pos>,
    /// Its selected slot.
    pub slot: Option<u16>,
    /// The heading and the pitch its client last sent.
    pub look: (u16, i8),
    /// The screen it has open.
    pub screen: Option<Shown>,
    /// What it holds, lent for the length of the calls: `None` for a player without one.
    pub inventory: Option<Inventory>,
    pub vitals: Vitals,
    /// The number of the mode it is in.
    pub mode: Option<u8>,
    /// What waits for it, from realms that ended: nothing while an action is decided.
    pub waiting: Waits,
}

/// What waits for a player at a time of the world's clock: told as it is asked for.
#[derive(Default)]
pub(super) struct Waits {
    pub listed: Arc<[Listed]>,
    pub now: u64,
}

/// `ticks` in seconds, past a century a little less than they are.
fn seconds_of(ticks: u64) -> f64 {
    f64::from(u32::try_from(ticks / u64::from(TICK_HZ)).unwrap_or(u32::MAX))
}

/// What a player has of the gauges and the statuses, copied for scripts to read.
#[derive(Default)]
pub(super) struct Vitals {
    /// Each gauge and the highest value it may have, in thousandths, by its number.
    gauges: Vec<(i32, i32)>,
    /// Each status by name, with the seconds it has left when it ends.
    statuses: Vec<(String, Option<f64>)>,
}

impl Vitals {
    /// Those a player has at `now` of the world's clock, `next` being the first tick it moves in.
    pub fn of(
        gauges: Option<&PlayerGauges>,
        statuses: Option<&Statuses>,
        rules: Option<&Gauges>,
        (now, next): (u64, Tick),
    ) -> Self {
        let gauges = gauges.zip(rules).map_or_else(Vec::new, |(gauges, rules)| {
            (0..)
                .map_while(|number| (gauges.value(rules, number, now)).zip(gauges.max(number)))
                .collect()
        });
        let statuses = statuses.map_or_else(Vec::new, |held| {
            held.iter()
                .filter(|status| status.holds(next))
                .map(|status| {
                    let left = status.left(next);
                    let seconds = left.map(|ticks| f64::from(ticks) / f64::from(TICK_HZ));
                    (status.name.as_str().to_owned(), seconds)
                })
                .collect()
        });
        Self { gauges, statuses }
    }

    fn status(&self, name: &str) -> Option<&(String, Option<f64>)> {
        self.statuses.iter().find(|(held, _)| held == name)
    }
}

/// A value of a gauge as content writes it, from its thousandths.
fn units(parts: i32) -> f64 {
    f64::from(parts) / 1000.0
}

/// What the server moves out of the state of a realm into the runtime, which owns what it reads, and takes back before
/// anything else looks at it: each time commands are made, and at the end ([`super::run`]). While an action is decided
/// only what it is about is lent ([`super::judge`]), the rest is empty.
#[derive(Default)]
pub(super) struct Lent {
    /// The blocks themselves: moved, no chunk is copied.
    pub world: VoxelWorld,
    /// Its chunks' messages: what numbers the changes of each.
    pub messages: ChunkMessages,
    pub containers: Containers,
    /// What the blocks that keep a fluid hold.
    pub fluids: BlockFluids,
    /// The stacks that lie.
    pub ground: GroundView,
    pub creatures: Creatures,
}

/// All that is read of a realm.
#[derive(Default)]
pub(super) struct Land {
    pub lent: Lent,
    /// What the blocks of the loaded chunks keep.
    pub data: BlockData,
    /// The networks of connected blocks: those the tick keeps.
    pub networks: Networks,
    /// What knows the biomes of a cell.
    pub generator: Option<ChunkGenerator>,
    pub sky: SkyView,
    /// The file of the packs that describes it: none for the main one.
    pub file: Option<Arc<str>>,
    /// The key of one made on demand.
    pub key: Option<Arc<str>>,
}

/// The realms that are read, and the one that questions about a cell are answered of.
pub(super) struct Lands {
    all: BTreeMap<RealmId, Land>,
    /// `None` once a script named one that is not there.
    here: Option<RealmId>,
}

impl Lands {
    pub fn new(all: BTreeMap<RealmId, Land>) -> Self {
        Self {
            all,
            here: Some(RealmId::MAIN),
        }
    }

    /// The one alone, answered of until another is named, for who decides something there.
    pub fn only(realm: RealmId, land: Land) -> Self {
        Self {
            all: BTreeMap::from([(realm, land)]),
            here: Some(realm),
        }
    }

    /// What [`Self::only`] was given.
    pub fn into_only(self) -> Option<Land> {
        let mut all = self.all.into_values();
        all.next()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (RealmId, &mut Land)> {
        self.all.iter_mut().map(|(&realm, land)| (realm, land))
    }

    pub fn get_mut(&mut self, realm: RealmId) -> Option<&mut Land> {
        self.all.get_mut(&realm)
    }

    fn here(&self) -> Option<&Land> {
        self.all.get(&self.here?)
    }

    /// What `find` finds in one of them, with its number: of a thing named without a place, whose number nothing else has in any.
    fn find<'l, T>(&'l self, find: impl Fn(&'l Land) -> Option<T>) -> Option<(RealmId, T)> {
        (self.all.iter()).find_map(|(&realm, land)| Some((realm, find(land)?)))
    }

    /// The land the creature `id` is in.
    fn of_creature(&self, id: u32) -> Option<&Creatures> {
        let (_, creatures) = self.find(|land| {
            let creatures = &land.lent.creatures;
            creatures.feet(CreatureId(id)).map(|_| creatures)
        })?;
        Some(creatures)
    }

    fn of_network(&self, network: u32) -> Option<(RealmId, &Networks)> {
        self.find(|land| {
            let networks = &land.networks;
            networks.has(network).then_some(networks)
        })
    }
}

/// All that a script may read, for the length of its calls.
pub(super) struct Looked {
    pub lands: Lands,
    /// The rows of the screens' lists, lent as the lands are: what the ids of those chosen are looked up in.
    pub lists: Lists,
    pub blocks: Arc<BlockRegistry>,
    /// The players in the world, by id.
    pub players: BTreeMap<u32, Seen>,
    /// Ticks the world has run for.
    pub now: u64,
    /// What blocks give scripts to read.
    pub scripted: BlockScripts,
    /// The gauges' names and bounds, which [`Vitals`] are numbered by.
    pub gauge_names: Arc<GaugeTable>,
    pub container_slots: BlockSlots,
    /// The item types, which say how many of one a slot holds.
    pub items: Arc<Items>,
    /// Where items are worn.
    pub worn: Arc<HeldItems>,
    /// The block asked about when it is there no more, in the only realm then lent: its cell, and what it kept.
    pub gone: Option<(BlockPos, Option<Arc<[u8]>>)>,
    /// Which blocks keep a fluid, and how: none while an edit is decided.
    pub reservoirs: Arc<ReservoirRules>,
    /// The structures blocks are the cores of: none while an action is decided.
    pub matches: Arc<MatchRules>,
    /// What the dead whose death is yet to be heard kept for their mods.
    pub remains: BTreeMap<CreatureId, (RealmId, StackData)>,
    pub creature_kinds: Arc<Kinds>,
    pub recipes: Arc<RecipeIndex>,
    pub loot: Arc<LootTables>,
    /// Every realm the packs describe.
    pub realms: Arc<[String]>,
    /// The modes there are, which [`Seen::mode`] is numbered by.
    pub modes: Arc<ModeTable>,
}

/// The names a page of recipes holds at most.
const RECIPE_PAGE: usize = 64;
/// The cells of a structure given at once.
const CELLS_AT_ONCE: usize = 256;

/// The recipes by what they give, take and where they are made: built once, so that a script asking does
/// not look at them all.
#[derive(Default)]
pub(super) struct RecipeIndex {
    table: RecipeTable,
    giving: BTreeMap<ItemTypeId, Vec<u16>>,
    taking: BTreeMap<ItemTypeId, Vec<u16>>,
    at: BTreeMap<u16, Vec<u16>>,
}

impl RecipeIndex {
    pub(super) fn of(table: &RecipeTable) -> Self {
        let mut index = Self {
            table: table.clone(),
            ..Self::default()
        };
        // In the order of their numbers, which is that of their names.
        for (number, recipe) in (0..=u16::MAX).zip(table.recipes()) {
            let taken = (recipe.ingredients.iter()).flat_map(|wanted| wanted.items.iter().copied());
            let given = recipe.gives.iter().map(|&(item, _)| item);
            let each = |map: &mut BTreeMap<ItemTypeId, Vec<u16>>, item| {
                let numbers = map.entry(item).or_default();
                if numbers.last() != Some(&number) {
                    numbers.push(number);
                }
            };
            taken.for_each(|item| each(&mut index.taking, item));
            given.for_each(|item| each(&mut index.giving, item));
            for &kind in &recipe.at {
                index.at.entry(kind).or_default().push(number);
            }
        }
        index
    }

    /// The names of `numbers` that come after `after`.
    fn page(&self, numbers: Option<&Vec<u16>>, after: Option<&str>) -> Vec<String> {
        let numbers = numbers.map_or(&[][..], Vec::as_slice);
        let named = |number: &u16| self.table.get(*number).map(|recipe| recipe.name.as_str());
        let from = after.map_or(0, |after| {
            numbers.partition_point(|number| named(number).is_some_and(|name| name <= after))
        });
        let page = numbers.iter().skip(from).take(RECIPE_PAGE);
        page.filter_map(named).map(str::to_owned).collect()
    }

    /// `recipe` as a script reads it.
    fn told(&self, recipe: &Recipe, items: &Items) -> game_script::Recipe {
        let name = |item: ItemTypeId| items.get(item).map(|kind| kind.name.clone());
        let kinds = self.table.kinds();
        game_script::Recipe {
            name: recipe.name.clone(),
            at: (recipe.at.iter())
                .filter_map(|&kind| Some(kinds.get(usize::from(kind))?.name.clone()))
                .collect(),
            takes: (recipe.ingredients.iter())
                .map(|wanted| Ingredient {
                    items: wanted.items.iter().copied().filter_map(name).collect(),
                    count: wanted.count.into(),
                    wears: wanted.wears.into(),
                    leaves: wanted.leaves.and_then(name),
                    keeps_data: wanted.keeps_data,
                    improves: (wanted.improves)
                        .and_then(|(number, _)| items.improvements().get(number))
                        .map(|one| one.name.clone()),
                    level: (wanted.improves)
                        .and_then(|(_, level)| level)
                        .map(u32::from),
                })
                .collect(),
            gives: (recipe.gives.iter().enumerate())
                .filter_map(|(number, &(item, count))| {
                    Some(Given {
                        item: name(item)?,
                        count: count.into(),
                        chance: recipe.chance(number).into(),
                    })
                })
                .collect(),
            group: recipe.group.clone(),
        }
    }
}

/// `lain`, in `realm`, as a script reads it.
fn lying(realm: RealmId, lain: &Lain<'_>) -> GroundStack {
    GroundStack {
        id: lain.id,
        at: script_pos_in(realm, lain.cell),
        item: lain.item.to_owned(),
        count: lain.count.into(),
        wear: lain.wear.into(),
        gathered: lain.gathered,
    }
}

impl Looked {
    /// What the cell `pos` holds, `None` past the world's edge or where it is not loaded.
    fn cell(&self, pos: BlockPos) -> Option<Cell> {
        let land = self.lands.here().filter(|_| pos.is_in_world())?;
        land.lent.world.cell(pos)
    }

    /// The sky of the realm turned to: the one that has nothing, where there is none.
    fn sky(&self) -> &SkyView {
        static NONE: SkyView = SkyView::NONE;
        self.lands.here().map_or(&NONE, |land| &land.sky)
    }

    /// The mode of a player, with its name.
    fn mode_of(&self, player: u32) -> Option<(&str, &ModeRules)> {
        self.modes.get(self.players.get(&player)?.mode?)
    }

    /// The stacks of the container of a cell, once read, with the slots it counts.
    fn container(&self, (x, y, z): (i32, i32, i32)) -> Option<(&Inventory, u16)> {
        let pos = BlockPos::new(x, y, z);
        let cell = self.cell(pos)?;
        let slots = *self.container_slots.get(&cell.first)?;
        Some((self.lands.here()?.lent.containers.get(pos)?, slots))
    }

    /// The block of a cell that keeps a fluid, and which it holds, by name, and how much.
    fn reservoir(&self, (x, y, z): (i32, i32, i32)) -> Option<(&Reservoir, Option<(&str, u32)>)> {
        let pos = BlockPos::new(x, y, z);
        let cell = self.cell(pos)?;
        let own = self.reservoirs.reservoir(cell.first)?;
        let held = self.lands.here()?.lent.fluids.get(pos);
        Some((
            own,
            held.map(|held| (held.fluid.as_str(), held.amount.get())),
        ))
    }
}

/// The first cell of the block whose part `id` is at `pos`, and which part that is.
pub(super) fn place_in_block(
    registry: &BlockRegistry,
    id: BlockId,
    pos: BlockPos,
) -> (BlockPos, u8) {
    let (first, _) = first_part(registry, id, pos);
    (first, registry.part_of(id).unwrap_or(0))
}

/// The properties of the state `id`, each a boolean when its values are, a number when they all are
/// one, a text else.
fn properties(registry: &BlockRegistry, id: BlockId) -> Option<ScriptParam> {
    let block = registry.block_type(id)?;
    let properties = (0..).map(PropertyId).zip(registry.properties(block));
    let values = properties.filter_map(|(at, property)| {
        let value = registry.value_name(id, at)?;
        let all = |is: fn(&str) -> bool| property.values.iter().all(|value| is(value));
        let read = if all(|value| matches!(value, "true" | "false")) {
            ScriptParam::Bool(value == "true")
        } else if all(|value| value.parse::<i64>().is_ok()) {
            ScriptParam::Int(value.parse().ok()?)
        } else {
            ScriptParam::Text(value.to_owned())
        };
        Some((property.name.clone(), read))
    });
    Some(ScriptParam::Map(values.collect()))
}

fn creature(realm: RealmId, seen: SeenCreature<'_>) -> Creature {
    Creature {
        id: seen.id.0,
        kind: seen.kind.to_owned(),
        at: script_pos_in(realm, seen.cell),
    }
}

impl ScriptWorld for Looked {
    fn cost(command: &Command) -> usize {
        About::of(command).cost
    }

    fn turn_to(&mut self, realm: Option<u32>) -> bool {
        let named = realm.map_or(Some(RealmId::MAIN), RealmId::new);
        self.lands.here = named.filter(|realm| self.lands.all.contains_key(realm));
        self.lands.here.is_some()
    }

    fn realm_name(&self) -> Option<String> {
        let land = self.lands.here()?;
        Some(land.file.as_deref().unwrap_or(MAIN_REALM).to_owned())
    }

    fn realm_key(&self) -> Option<String> {
        self.lands.here()?.key.as_deref().map(str::to_owned)
    }

    fn find_realm(&self, name: &str, key: Option<&str>) -> Option<u32> {
        let is_it = |land: &Land| land.file.as_deref() == Some(name) && land.key.as_deref() == key;
        let (realm, ()) = self.lands.find(|land| is_it(land).then_some(()))?;
        realm_told(realm)
    }

    fn waiting(&self, player: u32) -> Vec<WaitingStack> {
        let seen = self.players.get(&player);
        let waits = seen.map(|seen| &seen.waiting);
        (waits.into_iter())
            .flat_map(|waits| waits.listed.iter().map(|one| (waits.now, one)))
            .map(|(now, one)| WaitingStack {
                slot: u32::from(one.slot) + 1,
                item: one.item.clone(),
                count: one.count.into(),
                wear: one.wear.into(),
                realm: one.about.realm.to_string(),
                left: seconds_of(one.about.until.saturating_sub(now)),
                returns: one.about.returns(),
            })
            .collect()
    }

    fn realms(&self) -> Vec<String> {
        self.realms.to_vec()
    }

    fn open_realms(&self) -> Vec<u32> {
        (self.lands.all.keys())
            .copied()
            .filter_map(realm_told)
            .collect()
    }

    fn creature(&self, id: u32) -> Option<Creature> {
        let (id, kinds) = (CreatureId(id), &self.creature_kinds);
        let (realm, seen) = (self.lands).find(|land| land.lent.creatures.seen(id, kinds))?;
        Some(creature(realm, seen))
    }

    fn creature_realm(&self, id: u32) -> Option<u32> {
        let id = CreatureId(id);
        let there = self.lands.find(|land| land.lent.creatures.feet(id));
        let died = || Some(self.remains.get(&id)?.0);
        let realm = there.map(|(realm, _)| realm).or_else(died)?;
        Some(realm.get())
    }

    fn creatures_around(
        &self,
        (x, y, z): (i32, i32, i32),
        within: u32,
        kind: Option<&str>,
        after: Option<u32>,
    ) -> Vec<Creature> {
        let (Some(land), Some(realm)) = (self.lands.here(), self.lands.here) else {
            return Vec::new();
        };
        let within = i32::try_from(within).unwrap_or(i32::MAX);
        let asked = (kind, after.map(CreatureId));
        let at = BlockPos::new(x, y, z);
        let seen = (land.lent.creatures).seen_around(at, within, asked, &self.creature_kinds);
        seen.into_iter().map(|seen| creature(realm, seen)).collect()
    }

    fn creature_trust(&self, id: u32, player: u32) -> Option<f64> {
        let player = PlayerId::new(player)?;
        let creatures = self.lands.of_creature(id)?;
        creatures.trust_of(CreatureId(id), player).map(units)
    }

    fn creature_status(&self, id: u32, status: &str) -> Option<Option<f64>> {
        let creatures = self.lands.of_creature(id)?;
        creatures.status_of(CreatureId(id), status)
    }

    fn creature_kind_is(&self, kind: &str, tag: &str) -> bool {
        self.creature_kinds.is_in(kind, tag)
    }

    fn creature_deed(&self, id: u32) -> Option<String> {
        let creatures = self.lands.of_creature(id)?;
        let deed = creatures.deed_of(CreatureId(id), &self.creature_kinds);
        deed.map(str::to_owned)
    }

    fn creature_gauge(&self, id: u32, gauge: &str) -> Option<f64> {
        let creatures = self.lands.of_creature(id)?;
        let held = creatures.gauge_of(CreatureId(id), gauge, &self.creature_kinds);
        held.map(units)
    }

    fn structure(
        &self,
        (x, y, z): (i32, i32, i32),
        letter: Option<&str>,
        after: Option<(i32, i32, i32)>,
    ) -> Option<Vec<(i32, i32, i32)>> {
        let after = after.map(|(x, y, z)| BlockPos::new(x, y, z));
        let asked = (letter, after);
        let pos = BlockPos::new(x, y, z);
        let world = &self.lands.here()?.lent.world;
        let found = (self.matches).cells_standing(world, pos, asked, CELLS_AT_ONCE)?;
        Some(found.into_iter().map(|pos| (pos.x, pos.y, pos.z)).collect())
    }

    fn network_at(&self, (x, y, z): (i32, i32, i32), kind: &str) -> Option<u32> {
        let land = self.lands.here()?;
        land.networks.at(BlockPos::new(x, y, z), kind)
    }

    fn network_realm(&self, network: u32) -> Option<u32> {
        let (realm, _) = self.lands.of_network(network)?;
        realm_told(realm)
    }

    fn network_count(&self, network: u32, block: Option<&str>) -> u32 {
        let Some((_, networks)) = self.lands.of_network(network) else {
            return 0;
        };
        match block.map(|name| self.blocks.type_of(name)) {
            None => networks.count(network, None),
            // A name of no block is that of none of them.
            Some(found) => found.map_or(0, |block| networks.count(network, Some(block))),
        }
    }

    fn network_members(
        &self,
        network: u32,
        block: Option<&str>,
        after: Option<(i32, i32, i32)>,
    ) -> Vec<(i32, i32, i32)> {
        let Some((_, networks)) = self.lands.of_network(network) else {
            return Vec::new();
        };
        let after = after.map(|(x, y, z)| BlockPos::new(x, y, z));
        let found = match block.map(|name| self.blocks.type_of(name)) {
            None => networks.members(network, None, after),
            Some(Some(block)) => networks.members(network, Some(block), after),
            Some(None) => Vec::new(),
        };
        found.into_iter().map(|pos| (pos.x, pos.y, pos.z)).collect()
    }

    fn block(&self, (x, y, z): (i32, i32, i32)) -> Option<String> {
        let pos = BlockPos::new(x, y, z);
        let cell = self.cell(pos)?;
        self.blocks.name(cell.first).map(str::to_owned)
    }

    fn block_box(&self, lowest: (i32, i32, i32), highest: (i32, i32, i32)) -> BlockBox {
        // The chunk of the cell before: a box is in a few of them.
        let mut last = None;
        let block = |(x, y, z)| {
            let pos = BlockPos::new(x, y, z);
            let (chunk, local) = pos.is_in_world().then(|| pos.split())?;
            let stored = match last {
                Some((was, stored)) if was == chunk => stored,
                _ => {
                    let land = self.lands.here();
                    let stored = land.and_then(|land| land.lent.world.chunk(chunk));
                    last = Some((chunk, stored));
                    stored
                }
            };
            Some(stored?.get(local))
        };
        let name = |block: &BlockId| self.blocks.name(*block).map(str::to_owned);
        box_of(lowest, highest, block, name)
    }

    fn origin(&self, (x, y, z): (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        let pos = BlockPos::new(x, y, z);
        let cell = self.cell(pos)?;
        let (first, _) = place_in_block(&self.blocks, cell.first, pos);
        Some((first.x, first.y, first.z))
    }

    fn revision(&self, (x, y, z): (i32, i32, i32)) -> Option<u32> {
        let pos = BlockPos::new(x, y, z);
        let chunk = pos.is_in_world().then(|| pos.chunk())?;
        let revision = self.lands.here()?.lent.messages.revision(chunk);
        revision.map(|revision| revision.0)
    }

    fn properties(&self, block: &str) -> Option<ScriptParam> {
        properties(&self.blocks, self.blocks.id_of(block)?)
    }

    fn position(&self, player: u32) -> Option<Pos> {
        self.players.get(&player)?.feet
    }

    fn held(&self, player: u32) -> Option<String> {
        let seen = self.players.get(&player)?;
        let stack = seen.inventory.as_ref()?.get(seen.slot?)?;
        Some(stack.name.clone())
    }

    fn count(&self, player: u32, item: &str) -> u32 {
        let Some(inventory) = (self.players.get(&player)).and_then(|seen| seen.inventory.as_ref())
        else {
            return 0;
        };
        inventory::plain(inventory, u16::MAX, item)
    }

    fn gauge(&self, player: u32, gauge: &str) -> Option<f64> {
        let number = self.gauge_names.number(gauge)?;
        let values = &self.players.get(&player)?.vitals.gauges;
        values.get(number).map(|(value, _)| units(*value))
    }

    fn gauge_max(&self, player: u32, gauge: &str) -> Option<f64> {
        let number = self.gauge_names.number(gauge)?;
        let values = &self.players.get(&player)?.vitals.gauges;
        values.get(number).map(|(_, max)| units(*max))
    }

    fn has_status(&self, player: u32, status: &str) -> bool {
        (self.players.get(&player)).is_some_and(|seen| seen.vitals.status(status).is_some())
    }

    fn status_left(&self, player: u32, status: &str) -> Option<f64> {
        self.players.get(&player)?.vitals.status(status)?.1
    }

    fn container_count(&self, at: (i32, i32, i32), item: &str) -> Option<u32> {
        let (stacks, slots) = self.container(at)?;
        Some(inventory::plain(stacks, slots, item))
    }

    fn container_space(&self, at: (i32, i32, i32), item: &str) -> Option<u32> {
        let (stacks, slots) = self.container(at)?;
        let kind = self.items.get(self.items.id_of(item)?)?;
        Some(inventory::room(stacks, slots, item, None, kind.max_stack))
    }

    fn container_items(&self, at: (i32, i32, i32)) -> Vec<String> {
        let held = self.container(at);
        held.map_or_else(Vec::new, |(stacks, slots)| names(stacks, slots))
    }

    fn yaw(&self, player: u32) -> Option<f64> {
        let (yaw, _) = self.players.get(&player)?.look;
        Some(f64::from(yaw) * 360.0 / 65_536.0)
    }

    fn pitch(&self, player: u32) -> Option<f64> {
        let (_, pitch) = self.players.get(&player)?.look;
        // 127 is straight up, and -128 counts as -127.
        Some(f64::from(pitch.max(-127)) * 90.0 / 127.0)
    }

    fn slot(&self, player: u32) -> Option<u32> {
        Some(u32::from(self.players.get(&player)?.slot?) + 1)
    }

    fn items(&self, player: u32) -> Vec<String> {
        let seen = self.players.get(&player);
        let inventory = seen.and_then(|seen| seen.inventory.as_ref());
        inventory.map_or_else(Vec::new, |inventory| names(inventory, u16::MAX))
    }

    fn stack(&self, player: u32, slot: u32) -> Option<Stack> {
        let inventory = self.players.get(&player)?.inventory.as_ref()?;
        stack_of(inventory, u16::MAX, slot)
    }

    fn container_stack(&self, at: (i32, i32, i32), slot: u32) -> Option<Stack> {
        let (stacks, slots) = self.container(at)?;
        stack_of(stacks, slots, slot)
    }

    fn worn(&self, player: u32) -> Vec<WornStack> {
        let seen = self.players.get(&player);
        let Some(inventory) = seen.and_then(|seen| seen.inventory.as_ref()) else {
            return Vec::new();
        };
        inventory::in_their_places(inventory, &self.worn)
            .filter_map(|(slot, held)| {
                Some(WornStack {
                    place: self.worn.worn_in(&held.name)?.to_owned(),
                    slot: u32::from(slot) + 1,
                    item: held.name.clone(),
                    wear: held.wear.into(),
                })
            })
            .collect()
    }

    fn inside(&self, player: u32, slot: u32) -> Vec<InnerStack> {
        let inventory = (self.players.get(&player)).and_then(|seen| seen.inventory.as_ref());
        inventory.map_or_else(Vec::new, |inventory| {
            inside_of(&self.items, inventory, u16::MAX, slot)
        })
    }

    fn container_inside(&self, at: (i32, i32, i32), slot: u32) -> Vec<InnerStack> {
        self.container(at).map_or_else(Vec::new, |(stacks, slots)| {
            inside_of(&self.items, stacks, slots, slot)
        })
    }

    fn stack_data(&self, pack: &str, player: u32, slot: u32) -> Option<Vec<u8>> {
        let inventory = self.players.get(&player)?.inventory.as_ref()?;
        data_of(inventory, u16::MAX, pack, slot)
    }

    fn creature_data(&self, pack: &str, id: u32) -> Option<Vec<u8>> {
        let id = CreatureId(id);
        // One that died keeps what it had for the handlers that hear of it.
        let held = self.lands.of_creature(id.0);
        let kept = (held.and_then(|creatures| creatures.data_of(id)))
            .or_else(|| self.remains.get(&id).map(|(_, kept)| kept))?;
        kept.compartment(pack).map(<[u8]>::to_vec)
    }

    fn block_data(&self, pack: &str, (x, y, z): (i32, i32, i32)) -> Option<Vec<u8>> {
        let pos = BlockPos::new(x, y, z);
        let data = match &self.gone {
            Some((at, kept)) if *at == pos => kept.clone(),
            _ if pos.is_in_world() => {
                let land = self.lands.here()?;
                land.data.get(&land.lent.world, &self.blocks, pos)
            }
            _ => None,
        }?;
        StackData::new(data).compartment(pack).map(<[u8]>::to_vec)
    }

    fn container_data(&self, pack: &str, at: (i32, i32, i32), slot: u32) -> Option<Vec<u8>> {
        let (stacks, slots) = self.container(at)?;
        data_of(stacks, slots, pack, slot)
    }

    fn improvements(&self, player: u32, slot: u32) -> Vec<Improvement> {
        let inventory = (self.players.get(&player)).and_then(|seen| seen.inventory.as_ref());
        inventory.map_or_else(Vec::new, |inventory| {
            improvements(inventory, u16::MAX, slot)
        })
    }

    fn item_kind(&self, item: &str) -> Option<ItemKind> {
        known::item_kind(&self.items, item)
    }

    fn goes_on(&self, item: &str, block: &str) -> bool {
        known::goes_on(&self.items, item, block)
    }

    fn shoots(&self, item: &str, other: &str) -> bool {
        known::shoots(&self.items, item, other)
    }

    fn all_improvements(&self, after: Option<&str>) -> Vec<String> {
        known::all_improvements(&self.items, after)
    }

    fn improvements_fitting(&self, item: &str, after: Option<&str>) -> Vec<String> {
        known::improvements_fitting(&self.items, item, after)
    }

    fn improvement_levels(&self, name: &str) -> Option<u32> {
        known::improvement_levels(&self.items, name)
    }

    fn improvement_excludes(&self, one: &str, other: &str) -> bool {
        known::improvement_excludes(&self.items, one, other)
    }

    fn container_improvements(&self, at: (i32, i32, i32), slot: u32) -> Vec<Improvement> {
        self.container(at).map_or_else(Vec::new, |(stacks, slots)| {
            improvements(stacks, slots, slot)
        })
    }

    fn fluid_held(&self, at: (i32, i32, i32)) -> Option<String> {
        let (_, held) = self.reservoir(at)?;
        held.map(|(fluid, _)| fluid.to_owned())
    }

    fn fluid_amount(&self, at: (i32, i32, i32)) -> Option<u32> {
        let (_, held) = self.reservoir(at)?;
        Some(held.map_or(0, |(_, amount)| amount))
    }

    fn fluid_capacity(&self, at: (i32, i32, i32)) -> Option<u32> {
        self.reservoir(at).map(|(own, _)| own.holds)
    }

    fn fluid_space(&self, at: (i32, i32, i32), fluid: &str) -> Option<u32> {
        let (own, held) = self.reservoir(at)?;
        self.reservoirs.source(fluid)?;
        Some(own.room(held, fluid))
    }

    fn recipe(&self, name: &str) -> Option<game_script::Recipe> {
        let recipe = self.recipes.table.named(name)?;
        Some(self.recipes.told(recipe, &self.items))
    }

    fn recipes_giving(&self, item: &str, after: Option<&str>) -> Vec<String> {
        let item = self.items.id_of(item);
        let found = item.and_then(|item| self.recipes.giving.get(&item));
        self.recipes.page(found, after)
    }

    fn recipes_taking(&self, item: &str, after: Option<&str>) -> Vec<String> {
        let item = self.items.id_of(item);
        let found = item.and_then(|item| self.recipes.taking.get(&item));
        self.recipes.page(found, after)
    }

    fn recipes_at(&self, kind: &str, after: Option<&str>) -> Vec<String> {
        let kind = self.recipes.table.kind(kind);
        let found = kind.and_then(|kind| self.recipes.at.get(&kind));
        self.recipes.page(found, after)
    }

    fn all_tables(&self, after: Option<&str>) -> Vec<String> {
        self.loot.all(after)
    }

    fn tables_in_group(&self, group: &str, after: Option<&str>) -> Vec<String> {
        self.loot.in_group(group, after)
    }

    fn table_entries(&self, table: &str, after: u32) -> Option<Vec<LootEntry>> {
        self.loot.entries(table, after)
    }

    fn draw_table(
        &self,
        table: &str,
        at: Option<(i32, i32, i32)>,
        tool: Option<&str>,
    ) -> Option<(Vec<LootDrawn>, u32)> {
        let place = (
            at,
            self.lands.here().and_then(|land| land.generator.as_ref()),
        );
        (self.loot).draw(table, (&self.blocks, &self.items), place, tool)
    }

    fn ground_stack(&self, id: u32) -> Option<GroundStack> {
        let (realm, lain) = self.lands.find(|land| land.lent.ground.stack(id))?;
        Some(lying(realm, &lain))
    }

    fn ground_stacks(
        &self,
        from: (i32, i32, i32),
        to: (i32, i32, i32),
        after: Option<u32>,
    ) -> Vec<GroundStack> {
        let (Some(land), Some(realm)) = (self.lands.here(), self.lands.here) else {
            return Vec::new();
        };
        let cell = |(x, y, z)| BlockPos::new(x, y, z);
        let found = land.lent.ground.stacks(cell(from), cell(to), after);
        found.iter().map(|lain| lying(realm, lain)).collect()
    }

    fn ground_data(&self, pack: &str, id: u32) -> Option<Vec<u8>> {
        let (_, data) = self.lands.find(|land| land.lent.ground.data(pack, id))?;
        Some(data)
    }

    fn hour(&self) -> f64 {
        self.sky().hour
    }

    fn day(&self) -> u32 {
        self.sky().day
    }

    fn weather(&self) -> Option<String> {
        self.sky().weather.clone()
    }

    fn weather_left(&self) -> Option<f64> {
        self.sky().weather_left
    }

    fn mode(&self, player: u32) -> Option<String> {
        self.mode_of(player).map(|(name, _)| name.to_owned())
    }

    fn mode_rule(&self, player: u32, rule: &str) -> Option<bool> {
        let (_, rules) = self.mode_of(player)?;
        ModeRule::named(rule).map(|rule| rule.holds(rules))
    }

    fn modes(&self) -> Vec<String> {
        (self.modes.iter())
            .map(|(name, _)| name.to_owned())
            .collect()
    }

    fn players(&self) -> Vec<u32> {
        self.players.keys().copied().collect()
    }

    fn screen(&self, player: u32) -> Option<String> {
        let shown = self.players.get(&player)?.screen.as_ref()?;
        Some(shown.name.clone())
    }

    fn screen_input(&self, player: u32, screen: &str, input: &str) -> Option<ScriptParam> {
        let shown = self.players.get(&player)?.screen.as_ref()?;
        let open = shown.name == screen;
        open.then(|| shown.input(&self.lists, input))?
    }

    fn params(&self, script: &str, block: &str) -> Option<ScriptParam> {
        // Events name a state, `ns:block[lit=true]`: the params are the type's.
        let block = block.split_once('[').map_or(block, |(name, _)| name);
        let scripted = self.scripted.0.get(block)?;
        (scripted.script == script).then(|| scripted.params.clone())
    }

    fn ticks(&self) -> u64 {
        self.now
    }

    fn tick_rate(&self) -> u32 {
        game_sim::TICK_HZ
    }
}

/// The items of the first `slots` of `inventory`, each once.
fn names(inventory: &Inventory, slots: u16) -> Vec<String> {
    let names: BTreeSet<&str> = (inventory.iter())
        .filter(|(slot, _)| *slot < slots)
        .map(|(_, stack)| stack.name.as_str())
        .collect();
    names.into_iter().map(str::to_owned).collect()
}

/// What `pack` keeps on the stack of the slot `slot`, counted from 1, of the first `slots`.
fn data_of(inventory: &Inventory, slots: u16, pack: &str, slot: u32) -> Option<Vec<u8>> {
    let slot = u16::try_from(slot.checked_sub(1)?).ok()?;
    let data = inventory
        .get(slot)
        .filter(|_| slot < slots)?
        .data
        .as_ref()?;
    data.compartment(pack).map(<[u8]>::to_vec)
}

/// What the stack in the slot `slot`, counted from 1, is improved by.
fn improvements(inventory: &Inventory, slots: u16, slot: u32) -> Vec<Improvement> {
    let held = (slot.checked_sub(1))
        .and_then(|slot| u16::try_from(slot).ok())
        .filter(|slot| *slot < slots)
        .and_then(|slot| inventory.get(slot));
    inventory::kept(held.and_then(|held| held.data.as_ref()))
        .into_iter()
        .map(|(name, level)| Improvement {
            name: name.to_owned(),
            level: level.into(),
        })
        .collect()
}

/// The stacks inside the stack in the slot `slot`, counted from 1: none for an item whose type
/// holds none, those it kept included.
fn inside_of(items: &Items, inventory: &Inventory, slots: u16, slot: u32) -> Vec<InnerStack> {
    let held = (slot.checked_sub(1))
        .and_then(|slot| u16::try_from(slot).ok())
        .filter(|slot| *slot < slots)
        .and_then(|slot| inventory.get(slot));
    let Some(held) = held else {
        return Vec::new();
    };
    let holds = (items.id_of(&held.name))
        .and_then(|kind| items.get(kind))
        .is_some_and(|kind| kind.holds.is_some());
    let inside = held.inside.as_deref().filter(|_| holds);
    (inside.into_iter().flatten())
        .map(|(&slot, stack)| InnerStack {
            slot: u32::from(slot) + 1,
            item: stack.name.clone(),
            count: u32::from(stack.quantity.get()),
            wear: u32::from(stack.wear),
        })
        .collect()
}

/// What the slot `slot`, counted from 1, of the first `slots` of `inventory` holds.
fn stack_of(inventory: &Inventory, slots: u16, slot: u32) -> Option<Stack> {
    let slot = u16::try_from(slot.checked_sub(1)?).ok()?;
    let held = inventory.get(slot).filter(|_| slot < slots)?;
    Some(Stack {
        item: held.name.clone(),
        count: u32::from(held.quantity.get()),
        wear: u32::from(held.wear),
    })
}
