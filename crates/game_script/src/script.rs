//! One script: its instance, what it holds and what it asked while a call ran.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use game_content::blocks::ScriptParam;
use wasmtime::component::Linker;
use wasmtime::{Store, StoreLimits, StoreLimitsBuilder};

use crate::bindings::mossholm_script::api::{
    blocks, commands, containers, creatures, fluids, gauges, ground, held, improvements, items,
    loot, modes, mods, networks, players, realms, recipes, screens, statuses, storage, time,
    timers, types, weather,
};
use crate::bindings::{
    BlockBox, Command, Creature, GroundStack, Hook, Improvement, InnerStack, ItemKind, LabelLine,
    LootDrawn, LootEntry, Mod, ModImports, ModPre, Pos, Recipe, Stack, WaitingStack, WornStack,
};
use crate::block_box::{self, box_of};
use crate::event::Event;
use crate::kept;
use crate::limits::{CLOCK_MS, Limits};
use crate::mods::{Others, PUBLIC, pack_of};
use crate::storage::{MAX_KEY, MAX_VALUE, Pack, RESERVED};
use crate::timers::{MAX_SECONDS, Timers};

/// What a script reads of the world, answered by the server.
pub trait ScriptWorld: 'static {
    /// What `command` counts for against the commands a pack may ask in a tick.
    fn cost(_command: &Command) -> usize {
        1
    }

    /// What is asked of a cell from now on is answered of the realm of that number, the main one without. `false`, and nothing
    /// is to be asked, for one that is not open.
    fn turn_to(&mut self, realm: Option<u32>) -> bool {
        realm.is_none()
    }

    /// Which file of the packs describes the realm turned to, `pack:name`; `main` for the main one.
    fn realm_name(&self) -> Option<String> {
        Some("main".to_owned())
    }

    /// Every realm the packs describe, open or not.
    fn realms(&self) -> Vec<String> {
        Vec::new()
    }

    /// The key of the realm turned to, if it is one of those made on demand.
    fn realm_key(&self) -> Option<String> {
        None
    }

    /// The number of the realm of that file and key, if it is open.
    fn find_realm(&self, _name: &str, _key: Option<&str>) -> Option<u32> {
        None
    }

    /// The stacks that wait for a player, in the order they were left.
    fn waiting(&self, _player: u32) -> Vec<WaitingStack> {
        Vec::new()
    }

    /// The numbers of those that are open beside the main one.
    fn open_realms(&self) -> Vec<u32> {
        Vec::new()
    }

    /// The block of a cell, `None` where nothing is loaded.
    fn block(&self, at: (i32, i32, i32)) -> Option<String>;

    /// The blocks of the cells from `lowest` to `highest`, a few thousand at most, as [`box_of`] puts them.
    fn block_box(&self, lowest: (i32, i32, i32), highest: (i32, i32, i32)) -> BlockBox {
        box_of(
            lowest,
            highest,
            |at| self.block(at),
            |name| Some(name.clone()),
        )
    }

    /// The first cell of the block of a cell, `None` as [`Self::block`].
    fn origin(&self, at: (i32, i32, i32)) -> Option<(i32, i32, i32)>;
    /// The cells of the structure that stands around the core at `at`, those of `letter` or all, after `after`:
    /// 256 at most. `None` where none stands.
    fn structure(
        &self,
        _at: (i32, i32, i32),
        _letter: Option<&str>,
        _after: Option<(i32, i32, i32)>,
    ) -> Option<Vec<(i32, i32, i32)>> {
        None
    }
    /// The number of a cell's chunk, one more at each of its changes.
    fn revision(&self, at: (i32, i32, i32)) -> Option<u32>;
    /// The properties of the state named `block`, a map of them; `None` for no block's name.
    fn properties(&self, block: &str) -> Option<ScriptParam>;
    /// The cell a player's feet are in, `None` for one who left.
    fn position(&self, player: u32) -> Option<Pos>;
    /// What a player holds.
    fn held(&self, player: u32) -> Option<String>;
    /// Where it looks, in degrees: around from -z, then up.
    fn yaw(&self, player: u32) -> Option<f64>;
    fn pitch(&self, player: u32) -> Option<f64>;
    /// The slot it holds, from 1.
    fn slot(&self, player: u32) -> Option<u32>;
    /// The items it holds, each once.
    fn items(&self, player: u32) -> Vec<String>;
    /// What its slot `slot`, from 1, holds.
    fn stack(&self, player: u32, slot: u32) -> Option<Stack>;
    /// What the slot `slot`, from 1, of the container of a cell holds.
    fn container_stack(&self, at: (i32, i32, i32), slot: u32) -> Option<Stack>;
    /// What it wears, in the order of its slots.
    fn worn(&self, player: u32) -> Vec<WornStack>;
    /// The stacks inside the stack of slot `slot`, from 1, of a player's inventory.
    fn inside(&self, player: u32, slot: u32) -> Vec<InnerStack>;
    /// The same of the container of a cell.
    fn container_inside(&self, at: (i32, i32, i32), slot: u32) -> Vec<InnerStack>;
    /// What the pack `pack` keeps on the stack of slot `slot`, from 1, of a player's inventory,
    /// as the guest wrote it.
    fn stack_data(&self, pack: &str, player: u32, slot: u32) -> Option<Vec<u8>>;
    /// The same of the container of a cell.
    fn container_data(&self, pack: &str, at: (i32, i32, i32), slot: u32) -> Option<Vec<u8>>;
    /// What the stack of slot `slot`, from 1, of a player's inventory is improved by.
    fn improvements(&self, _player: u32, _slot: u32) -> Vec<Improvement> {
        Vec::new()
    }
    /// The same of the container of a cell.
    fn container_improvements(&self, _at: (i32, i32, i32), _slot: u32) -> Vec<Improvement> {
        Vec::new()
    }
    /// What the file of the item `item` says of it.
    fn item_kind(&self, _item: &str) -> Option<ItemKind> {
        None
    }
    /// Whether `item` may be placed against `block`, a name with or without its state.
    fn goes_on(&self, _item: &str, _block: &str) -> bool {
        false
    }
    /// Whether the use of `item` throws one of `other`.
    fn shoots(&self, _item: &str, _other: &str) -> bool {
        false
    }
    /// The improvements there are, by name: 64 at most, those after `after`.
    fn all_improvements(&self, _after: Option<&str>) -> Vec<String> {
        Vec::new()
    }
    /// The same of those that may be on `item`.
    fn improvements_fitting(&self, _item: &str, _after: Option<&str>) -> Vec<String> {
        Vec::new()
    }
    /// The highest level of the improvement `name`.
    fn improvement_levels(&self, _name: &str) -> Option<u32> {
        None
    }
    /// Whether the improvements `one` and `other` are never on one stack.
    fn improvement_excludes(&self, _one: &str, _other: &str) -> bool {
        false
    }
    /// What the pack `pack` keeps on the block of a cell, as the guest wrote it.
    fn block_data(&self, pack: &str, at: (i32, i32, i32)) -> Option<Vec<u8>>;
    /// What a player has of the gauge `pack:name`, in the units its file writes; `None` for one
    /// who left or a gauge of no pack.
    fn gauge(&self, player: u32, gauge: &str) -> Option<f64>;
    /// The highest value of that gauge, `None` as [`Self::gauge`].
    fn gauge_max(&self, player: u32, gauge: &str) -> Option<f64>;
    /// Whether a player has the status `pack:name`.
    fn has_status(&self, player: u32, status: &str) -> bool;
    /// Seconds before it ends, `None` for one they do not have or one that does not end.
    fn status_left(&self, player: u32, status: &str) -> Option<f64>;
    /// How many of `item` the container of a cell holds; `None` for a cell with none, or
    /// whose stacks are not read.
    fn container_count(&self, at: (i32, i32, i32), item: &str) -> Option<u32>;
    /// How many more of `item` it takes, `None` as [`Self::container_count`].
    fn container_space(&self, at: (i32, i32, i32), item: &str) -> Option<u32>;
    /// The items it holds, each once.
    fn container_items(&self, at: (i32, i32, i32)) -> Vec<String>;
    /// Which fluid the block of a cell keeps, `None` for an empty one or one that keeps none.
    fn fluid_held(&self, _at: (i32, i32, i32)) -> Option<String> {
        None
    }
    /// How much of it, in thousandths of a source; `None` for a cell with no such block.
    fn fluid_amount(&self, _at: (i32, i32, i32)) -> Option<u32> {
        None
    }
    /// The most it keeps, `None` as [`Self::fluid_amount`].
    fn fluid_capacity(&self, _at: (i32, i32, i32)) -> Option<u32> {
        None
    }
    /// How much more of `fluid` it takes, `None` as [`Self::fluid_amount`] or for no fluid.
    fn fluid_space(&self, _at: (i32, i32, i32), _fluid: &str) -> Option<u32> {
        None
    }
    /// The hour of the sky of the realm turned to ([`Self::turn_to`]), from 0 to under 24.
    fn hour(&self) -> f64;
    /// The day of that world, from 1.
    fn day(&self) -> u32;
    /// The weather there is, `pack:name`; `None` under a sky without one.
    fn weather(&self) -> Option<String>;
    /// Seconds before it ends, `None` for one that holds until asked otherwise.
    fn weather_left(&self) -> Option<f64>;
    /// The mode a player is in, `pack:name`; `None` for one who left, or where there is none.
    fn mode(&self, _player: u32) -> Option<String> {
        None
    }
    /// Whether the rule `rule` of that mode holds, `None` as [`Self::mode`] or for a rule that is
    /// not yes or no.
    fn mode_rule(&self, _player: u32, _rule: &str) -> Option<bool> {
        None
    }
    /// Every mode there is, by name.
    fn modes(&self) -> Vec<String> {
        Vec::new()
    }
    /// How many of `item` a player holds: none for one who left, or an item of no name.
    fn count(&self, player: u32, item: &str) -> u32;
    /// Who is in the world, by number.
    fn players(&self) -> Vec<u32>;
    /// The screen a player has open, `pack:name`.
    fn screen(&self, player: u32) -> Option<String>;
    /// What the input `input` of the screen `screen` holds; `None` if the player does not have it open.
    fn screen_input(&self, _player: u32, _screen: &str, _input: &str) -> Option<ScriptParam> {
        None
    }
    /// What the `script` component of `block` gives `script`, `None` for a block without one or
    /// with another script's.
    fn params(&self, script: &str, block: &str) -> Option<ScriptParam>;
    /// Ticks the world has run for: it stands still while the server is down.
    fn ticks(&self) -> u64;
    /// Ticks in a second, 1 or more.
    fn tick_rate(&self) -> u32;
    /// The realm a network is in: its number is no other network's, wherever they are.
    fn network_realm(&self, _network: u32) -> Option<u32> {
        None
    }
    /// The network of `kind` the block of a cell is in; `None` in a world that keeps none.
    fn network_at(&self, _at: (i32, i32, i32), _kind: &str) -> Option<u32> {
        None
    }
    /// How many blocks a network holds, or of `block` alone.
    fn network_count(&self, _network: u32, _block: Option<&str>) -> u32 {
        0
    }
    /// Where the blocks of a network are, or those of `block` alone, in an order of their own,
    /// those after `after`: 256 at most.
    fn network_members(
        &self,
        _network: u32,
        _block: Option<&str>,
        _after: Option<(i32, i32, i32)>,
    ) -> Vec<(i32, i32, i32)> {
        Vec::new()
    }
    /// The recipe named `pack:name`.
    fn recipe(&self, _name: &str) -> Option<Recipe> {
        None
    }
    /// The recipes that give `item`, by name: 64 at most, those after `after`.
    fn recipes_giving(&self, _item: &str, _after: Option<&str>) -> Vec<String> {
        Vec::new()
    }
    /// The same of those that take it.
    fn recipes_taking(&self, _item: &str, _after: Option<&str>) -> Vec<String> {
        Vec::new()
    }
    /// The same of those made at the kind of place `kind`.
    fn recipes_at(&self, _kind: &str, _after: Option<&str>) -> Vec<String> {
        Vec::new()
    }
    /// The loot tables, by name: 64 at most, those after `after`.
    fn all_tables(&self, _after: Option<&str>) -> Vec<String> {
        Vec::new()
    }
    /// The same of those of the group `group`.
    fn tables_in_group(&self, _group: &str, _after: Option<&str>) -> Vec<String> {
        Vec::new()
    }
    /// The entries of the table `table` past the first `after`, 64 at most and fewer when they have many choices.
    fn table_entries(&self, _table: &str, _after: u32) -> Option<Vec<LootEntry>> {
        None
    }
    /// What comes out of the table `table` this time, in the biomes of `at` and with `tool` in hand, and how many entries
    /// were looked at for it.
    fn draw_table(
        &self,
        _table: &str,
        _at: Option<(i32, i32, i32)>,
        _tool: Option<&str>,
    ) -> Option<(Vec<LootDrawn>, u32)> {
        None
    }
    /// The stack that lies in the world under `id`.
    fn ground_stack(&self, _id: u32) -> Option<GroundStack> {
        None
    }
    /// Those in the cells from one corner to the other, by id: 64 at most, those after `after`;
    /// none for a box of more than 16 cells a side.
    fn ground_stacks(
        &self,
        _from: (i32, i32, i32),
        _to: (i32, i32, i32),
        _after: Option<u32>,
    ) -> Vec<GroundStack> {
        Vec::new()
    }
    /// What the pack `pack` keeps on the stack `id` names, as the guest wrote it.
    fn ground_data(&self, _pack: &str, _id: u32) -> Option<Vec<u8>> {
        None
    }
    /// The creature `id`.
    fn creature(&self, _id: u32) -> Option<Creature> {
        None
    }
    /// The number of the realm the creature `id` is in, 0 for the main one: there still for one that died and of which something
    /// is kept to be read.
    fn creature_realm(&self, id: u32) -> Option<u32> {
        Some(self.creature(id)?.at.realm.unwrap_or(0))
    }
    /// Those within `within` blocks of a cell, of the kind `kind` or of any, by id: 64 at most,
    /// those after `after`.
    fn creatures_around(
        &self,
        _at: (i32, i32, i32),
        _within: u32,
        _kind: Option<&str>,
        _after: Option<u32>,
    ) -> Vec<Creature> {
        Vec::new()
    }
    /// What the pack `pack` keeps on the creature `id`, as the guest wrote it.
    fn creature_data(&self, _pack: &str, _id: u32) -> Option<Vec<u8>> {
        None
    }
    /// How much the creature `id` trusts a player, from 0 to 100.
    fn creature_trust(&self, _id: u32, _player: u32) -> Option<f64> {
        None
    }
    /// Whether the creature `id` has the status `status`, and if it does the seconds left of it, if it ends by
    /// itself.
    fn creature_status(&self, _id: u32, _status: &str) -> Option<Option<f64>> {
        None
    }
    /// Whether the kind of creatures `kind` is in the group `tag`.
    fn creature_kind_is(&self, _kind: &str, _tag: &str) -> bool {
        false
    }
    /// The name of the deed the creature `id` is at.
    fn creature_deed(&self, _id: u32) -> Option<String> {
        None
    }
    /// What the creature `id` has of the gauge `gauge` of its kind.
    fn creature_gauge(&self, _id: u32, _gauge: &str) -> Option<f64> {
        None
    }
}

/// What the guest holds to itself and the host holds it to: it trusts nothing of it.
/// The most lines a call may write to the log, and the bytes of a line.
const MAX_LINES: usize = 16;
const MAX_LINE: usize = 1024;
/// The most commands one event may ask, the bytes of a name and the emotes of one offer.
const MAX_COMMANDS: usize = 64;
const MAX_NAME: usize = 256;
const MAX_OFFERED: usize = 64;
/// The players a source of rows is made for, and the rows one command removes.
const MAX_LISTED: (usize, usize) = (1024, 1000);
/// The bytes of a text a screen shows: what one message of it may carry.
const MAX_SCREEN_TEXT: usize = 256;
/// A tooltip's lines and their values, and the bytes of each: what one message of it may carry.
const MAX_LABEL: (usize, usize) = (4, 64);
const MAX_LABEL_ARG: (usize, usize) = (4, 32);
/// The bytes of a line a player is told.
const MAX_TOLD: usize = 256;
/// The `/name` commands one script may add, and the bytes of each name.
const MAX_OWN_COMMANDS: usize = 16;
const MAX_COMMAND_NAME: usize = 32;
/// The uses on creatures one script may add.
const MAX_OWN_USES: usize = 32;

/// `text` as a line of the server's log: short, and nothing of it starts a line of its own or
/// drives a terminal.
fn line(text: &str) -> String {
    let mut out = String::new();
    for found in text.chars() {
        let found = if found.is_control() && found != '\t' {
            ' '
        } else {
            found
        };
        if out.len() + found.len_utf8() > MAX_LINE {
            break;
        }
        out.push(found);
    }
    out
}

/// Whether what `command` holds is within the contract's bounds.
fn bounded(command: &Command) -> bool {
    let name = |name: &String| name.len() <= MAX_NAME;
    let value =
        |value: &Option<Vec<u8>>| (value.as_ref()).is_none_or(|value| value.len() <= MAX_VALUE);
    let label = |lines: &Vec<LabelLine>| {
        lines.len() <= MAX_LABEL.0
            && (lines.iter()).all(|line| {
                line.text.len() <= MAX_LABEL.1
                    && line.args.len() <= MAX_LABEL_ARG.0
                    && line.args.iter().all(|arg| arg.len() <= MAX_LABEL_ARG.1)
            })
    };
    match command {
        Command::BlocksSet(set) => name(&set.block) && set.was.as_ref().is_none_or(name),
        Command::ModsSend(send) => name(&send.to) && name(&send.topic) && value(&send.value),
        Command::TransactionsOpen(open) => !open.tag.is_empty() && name(&open.tag),
        Command::BlocksRefuse(refuse) => refuse.why.len() <= MAX_TOLD,
        Command::ContainersRefuse(refuse) => refuse.why.len() <= MAX_TOLD,
        Command::ItemsRefuse(refuse) => refuse.why.len() <= MAX_TOLD,
        Command::ItemsGiveMore(more) => name(&more.item) && value(&more.data) && label(&more.lines),
        Command::ItemsGiveLess(less) => name(&less.item),
        Command::CreaturesRefuse(refuse) => refuse.why.len() <= MAX_TOLD,
        Command::GroundRefuse(refuse) => refuse.why.len() <= MAX_TOLD,
        Command::ProjectilesRefuse(refuse) => refuse.why.len() <= MAX_TOLD,
        Command::PlayersTeleport(_) => true,
        Command::PlayersRefuse(refuse) => refuse.why.len() <= MAX_TOLD,
        Command::PlayersSend(send) => name(&send.realm) && send.key.as_ref().is_none_or(name),
        Command::RealmsOpen(open) => {
            let players = open.players.as_ref().map_or(0, Vec::len);
            name(&open.realm) && open.key.as_ref().is_none_or(name) && players <= MAX_OFFERED
        }
        Command::RealmsClose(close) => name(&close.realm) && close.key.as_ref().is_none_or(name),
        // Which slot is the server's to judge.
        Command::HeldGive(_) => true,
        Command::PlayersTell(tell) => tell.text.len() <= MAX_TOLD,
        Command::AreasProtect(area) => {
            !area.name.is_empty() && name(&area.name) && area.allowed.len() <= MAX_OFFERED
        }
        Command::AreasRelease(area) => name(&area.name),
        Command::ScreensOpen(open) => name(&open.screen),
        Command::ScreensClose(close) => name(&close.screen),
        Command::ScreensSetNumber(set) => name(&set.screen) && name(&set.name),
        Command::ScreensSetFlag(set) => name(&set.screen) && name(&set.name),
        Command::ScreensSetText(set) => {
            name(&set.screen) && name(&set.name) && set.text.len() <= MAX_SCREEN_TEXT
        }
        Command::ScreensSetItem(set) => {
            name(&set.screen) && name(&set.name) && set.item.as_ref().is_none_or(name)
        }
        Command::ScreensSetInput(set) => name(&set.screen) && name(&set.name) && value(&set.value),
        Command::ScreensRefuseOption(set) => [&set.screen, &set.name, &set.option, &set.reason]
            .into_iter()
            .all(name),
        Command::ScreensAllowOption(set) => {
            [&set.screen, &set.name, &set.option].into_iter().all(name)
        }
        Command::ScreensShowList(show) => [&show.screen, &show.list, &show.source]
            .into_iter()
            .all(name),
        Command::DisplaysShow(show) => name(&show.screen),
        Command::DisplaysHide(hide) => name(&hide.screen),
        Command::DisplaysSetNumber(set) => name(&set.screen) && name(&set.name),
        Command::DisplaysSetFlag(set) => name(&set.screen) && name(&set.name),
        Command::DisplaysSetText(set) => {
            name(&set.screen) && name(&set.name) && set.text.len() <= MAX_SCREEN_TEXT
        }
        Command::ListsCreate(create) => {
            let players = create.players.as_ref().map_or(0, Vec::len);
            [&create.source, &create.screen, &create.list]
                .into_iter()
                .all(name)
                && players <= MAX_LISTED.0
        }
        Command::ListsAllow(allow) => name(&allow.source),
        Command::ListsForbid(forbid) => name(&forbid.source),
        // What the rows hold is the server's to judge.
        Command::ListsSet(set) => name(&set.source) && set.rows.len() <= MAX_VALUE,
        Command::ListsRemove(remove) => {
            name(&remove.source) && remove.ids.len() <= MAX_LISTED.1 && remove.ids.iter().all(name)
        }
        Command::ListsDrop(drop) => name(&drop.source),
        Command::ItemsGive(give) => name(&give.item) && value(&give.data) && label(&give.lines),
        Command::ItemsSetLabel(set) => label(&set.lines),
        Command::ContainersSetLabel(set) => label(&set.lines),
        Command::BlocksSetLabel(set) => label(&set.lines),
        Command::ItemsTake(take) => name(&take.item),
        Command::ParticlesEmit(emit) => name(&emit.effect),
        Command::SoundsPlay(play) => name(&play.sound),
        Command::ModesSet(set) => name(&set.mode),
        Command::EmotesPlay(play) => name(&play.emote),
        Command::EmotesOffer(offer) => {
            offer.emotes.len() <= MAX_OFFERED && offer.emotes.iter().all(name)
        }
        // The numbers are the server's to judge: one it cannot take is refused, not a fault.
        Command::GaugesAdd(add) => name(&add.gauge),
        Command::GaugesSet(set) => name(&set.gauge),
        Command::StatusesGive(give) => name(&give.status),
        Command::StatusesTake(take) => name(&take.status),
        Command::HarmsDeal(deal) => name(&deal.harm),
        Command::TimeSet(_) | Command::TimeSetRate(_) | Command::WeatherFree(_) => true,
        Command::WeatherSet(set) => name(&set.weather),
        Command::ContainersLoad(_) => true,
        Command::ContainersGive(give) => {
            name(&give.item) && value(&give.data) && label(&give.lines)
        }
        Command::ItemsTakeSlot(_) | Command::ContainersTakeSlot(_) => true,
        Command::ItemsCraft(craft) => name(&craft.recipe),
        Command::ContainersCraft(craft) => name(&craft.recipe),
        Command::GroundDrop(drop) => name(&drop.item) && value(&drop.data) && label(&drop.lines),
        Command::CreaturesSpawn(spawn) => name(&spawn.kind) && spawn.tag.as_ref().is_none_or(name),
        Command::CreaturesHarm(harm) => name(&harm.harm),
        // How fast and which way is the server's to judge.
        Command::ProjectilesLaunch(launch) => {
            name(&launch.projectile) && launch.item.as_ref().is_none_or(name)
        }
        Command::CreaturesAdd(add) => name(&add.gauge),
        Command::CreaturesRemove(_) | Command::CreaturesSetTrust(_) => true,
        Command::CreaturesRequestDeed(request) => name(&request.deed),
        Command::CreaturesGiveStatus(give) => name(&give.status),
        Command::CreaturesTakeStatus(take) => name(&take.status),
        Command::CreaturesSetData(set) => value(&set.value),
        // Ids, slots and counts are the server's to judge.
        Command::GroundTake(_)
        | Command::GroundStore(_)
        | Command::GroundGive(_)
        | Command::GroundSetGathered(_)
        | Command::GroundEjectContainer(_)
        | Command::GroundEjectPlayer(_) => true,
        Command::FluidsPut(put) => name(&put.fluid),
        Command::FluidsTake(take) => name(&take.fluid),
        Command::FluidsMove(_) => true,
        // Slots and counts are the server's to judge.
        Command::ItemsMend(_) | Command::ContainersMend(_) => true,
        Command::ItemsPutInside(_)
        | Command::ItemsTakeInside(_)
        | Command::ContainersPutInside(_)
        | Command::ContainersTakeInside(_) => true,
        Command::ItemsSetData(set) => value(&set.value),
        Command::ContainersSetData(set) => value(&set.value),
        Command::BlocksSetData(set) => value(&set.value),
        Command::ItemsImprove(improve) => name(&improve.name),
        Command::ContainersImprove(improve) => name(&improve.name),
        Command::ContainersTake(take) => name(&take.item),
        Command::ContainersDeposit(moved) => name(&moved.item),
        Command::ContainersWithdraw(moved) => name(&moved.item),
    }
}

/// What a script's instance can reach: nothing but this.
pub(crate) struct State<W> {
    /// Lent for the length of one call.
    world: Option<W>,
    /// Its pack says it knows of other realms than the main one.
    realms: bool,
    memory: StoreLimits,
    reads: u32,
    /// The steps of what the host did for it beside its questions.
    worked: u64,
    /// The limits the host holds it to.
    limits: Limits,
    /// What the other scripts show, lent for the length of one call.
    others: Option<Arc<Others>>,
    /// What its pack keeps, lent for the length of one call.
    pack: Pack,
    /// Its own timers, lent for the length of one call.
    timers: Timers,
    pub(crate) lines: Vec<String>,
    /// Which script this is, `pack:name`.
    name: String,
    /// The `/name` commands added as it loaded.
    commands: Vec<String>,
    /// The uses on creatures added as it loaded.
    uses: Vec<(Option<String>, Option<String>)>,
}

impl<W> State<W> {
    /// Counts a question. The guest makes an error of the one too many before it asks it, which a script may go on
    /// from: one that comes here all the same is not the guest's any more.
    fn read(&mut self) -> wasmtime::Result<&W> {
        self.reads += 1;
        if self.reads > self.limits.reads {
            return Err(wasmtime::Error::msg("too many questions in one event"));
        }
        self.world
            .as_ref()
            .ok_or_else(|| wasmtime::Error::msg("the world is read from a handler"))
    }

    /// As [`Self::read`], with the pack of the script that asks.
    fn read_as_pack(&mut self) -> wasmtime::Result<(&W, &str)> {
        self.read()?;
        let world = (self.world.as_ref())
            .ok_or_else(|| wasmtime::Error::msg("the world is read from a handler"))?;
        let name = self.name.as_str();
        let pack = name.split_once(':').map_or(name, |(pack, _)| pack);
        Ok((world, pack))
    }
}

impl<W: ScriptWorld> State<W> {
    /// As [`Self::read_as_pack`], for a question about a cell of `realm`, which is then the one the world answers of. `None` where
    /// that one is not open, or for a pack that does not say it knows of others than the main one.
    fn read_in(&mut self, realm: Option<u32>) -> wasmtime::Result<Option<(&W, &str)>> {
        self.read()?;
        if realm.is_some() && !self.realms {
            return Ok(None);
        }
        let there = (self.world.as_mut()).is_some_and(|world| world.turn_to(realm));
        let world = self.world.as_ref().filter(|_| there);
        Ok(world.map(|world| (world, pack_of(&self.name))))
    }

    /// The same for a question about the creature `id`, wherever it is.
    fn read_of_creature(&mut self, id: u32) -> wasmtime::Result<Option<(&W, &str)>> {
        let found = self.read()?.creature_realm(id);
        self.seen(found)
    }

    /// And about the stack `id`.
    fn read_of_stack(&mut self, id: u32) -> wasmtime::Result<Option<(&W, &str)>> {
        let found = self.read()?.ground_stack(id);
        self.seen(found.map(|stack| stack.at.realm.unwrap_or(0)))
    }

    /// The world for a thing that is there, in the realm of that number, which the question was counted for.
    fn seen(&self, realm: Option<u32>) -> wasmtime::Result<Option<(&W, &str)>> {
        let seen = realm.is_some_and(|realm| realm == 0 || self.realms);
        let world = self.world.as_ref().filter(|_| seen);
        Ok(world.map(|world| (world, pack_of(&self.name))))
    }

    /// Whether the pack may be told of a thing that is `at` there.
    fn shows(&self, at: Pos) -> bool {
        at.realm.is_none() || self.realms
    }
}

const fn cell(at: Pos) -> (i32, i32, i32) {
    (at.x, at.y, at.z)
}

/// The questions reading a structure counts as. The guest counts the same (`MORE_FOR_A_STRUCTURE`).
const STRUCTURE_QUESTIONS: u32 = 8;
/// Those that reading or drawing a loot table counts as. The guest counts the same (`MORE_FOR_A_TABLE`).
const TABLE_QUESTIONS: u32 = 8;
/// The steps that each entry looked at in a draw counts as: one table may ask for tens of thousands of them.
const ENTRY_STEPS: u64 = 20;

/// Whether `command` opens a transaction.
pub(crate) fn opens(command: &Command) -> bool {
    matches!(command, Command::TransactionsOpen(_))
}

/// Whether `command` makes the server take its call's commands together: it opens a transaction,
/// or writes what mods keep on stacks or blocks, or mends one. None is made of an action being decided.
#[must_use]
pub fn made_together(command: &Command) -> bool {
    match command {
        Command::TransactionsOpen(_) => true,
        Command::ItemsSetData(_) | Command::ContainersSetData(_) | Command::BlocksSetData(_) => {
            true
        }
        // What improves a stack is kept with the data: what is taken for it goes with it.
        Command::ItemsImprove(_) | Command::ContainersImprove(_) => true,
        // What is taken to mend goes with it too.
        Command::ItemsMend(_) | Command::ContainersMend(_) => true,
        // A tooltip is kept with the data.
        Command::ItemsSetLabel(_) | Command::ContainersSetLabel(_) | Command::BlocksSetLabel(_) => {
            true
        }
        Command::ItemsGive(give) => {
            give.data.is_some() || !give.lines.is_empty() || give.bar.is_some()
        }
        Command::ContainersGive(give) => {
            give.data.is_some() || !give.lines.is_empty() || give.bar.is_some()
        }
        Command::GroundDrop(drop) => {
            drop.data.is_some() || !drop.lines.is_empty() || drop.bar.is_some()
        }
        _ => false,
    }
}

/// Whether `command` writes over what was read, on a stack, a block or a creature: none is made of an
/// action being decided, where what it was read from may have changed, or was not there to read.
pub(crate) fn writes_data(command: &Command) -> bool {
    made_together(command)
        || matches!(
            command,
            Command::CreaturesSetData(_) | Command::CreaturesSetTrust(_)
        )
}

impl<W> types::Host for State<W> {}

impl<W> commands::Host for State<W> {
    fn add(&mut self, name: String) -> wasmtime::Result<bool> {
        // The world is lent to handlers alone: none is there as the script loads.
        if self.world.is_some() {
            return Err(wasmtime::Error::msg(
                "commands are added as the script loads",
            ));
        }
        let fits = (1..=MAX_COMMAND_NAME).contains(&name.len())
            && (name.bytes())
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        if !fits || self.commands.len() >= MAX_OWN_COMMANDS {
            return Err(wasmtime::Error::msg(
                "a command is 1 to 32 of a-z, 0-9, _ and -, and a script adds 16 at most",
            ));
        }
        if !self.commands.contains(&name) {
            self.commands.push(name);
        }
        Ok(true)
    }
}

impl<W: ScriptWorld> screens::Host for State<W> {
    fn shown(&mut self, player: u32) -> wasmtime::Result<Option<String>> {
        Ok(self.read()?.screen(player))
    }

    fn input(
        &mut self,
        player: u32,
        screen: String,
        name: String,
    ) -> wasmtime::Result<Option<Vec<u8>>> {
        let found = self.read()?.screen_input(player, &screen, &name);
        Ok(found.as_ref().map(kept::value))
    }
}

impl<W: ScriptWorld> blocks::Host for State<W> {
    fn params(&mut self, block: String) -> wasmtime::Result<Option<Vec<u8>>> {
        // Lent apart from the name, which `read` borrows the whole state beside.
        let name = self.name.clone();
        let found = self.read()?.params(&name, &block);
        Ok(found.as_ref().map(kept::value))
    }

    fn origin(&mut self, at: Pos) -> wasmtime::Result<Option<Pos>> {
        let found = self.read_in(at.realm)?;
        let found = found.and_then(|(world, _)| world.origin(cell(at)));
        Ok(found.map(|(x, y, z)| Pos { x, y, z, ..at }))
    }

    fn revision(&mut self, at: Pos) -> wasmtime::Result<Option<u32>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, _)| world.revision(cell(at))))
    }

    fn structure(
        &mut self,
        at: Pos,
        letter: Option<String>,
        after: Option<Pos>,
    ) -> wasmtime::Result<Option<Vec<Pos>>> {
        // It looks at every cell of the structure: more than one question.
        self.reads = self.reads.saturating_add(STRUCTURE_QUESTIONS - 1);
        let after = after.map(cell);
        let found = (self.read_in(at.realm)?)
            .and_then(|(world, _)| world.structure(cell(at), letter.as_deref(), after));
        let cell = |(x, y, z)| Pos { x, y, z, ..at };
        Ok(found.map(|cells| cells.into_iter().map(cell).collect()))
    }

    fn properties(&mut self, block: String) -> wasmtime::Result<Option<Vec<u8>>> {
        let found = self.read()?.properties(&block);
        Ok(found.as_ref().map(kept::value))
    }

    fn get(&mut self, at: Pos) -> wasmtime::Result<Option<String>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, _)| world.block(cell(at))))
    }

    fn get_box(&mut self, first: Pos, second: Pos) -> wasmtime::Result<BlockBox> {
        let questions = block_box::questions(&first, &second)
            .ok_or_else(|| wasmtime::Error::msg("a box of more cells than one may have"))?;
        // The last one is counted as any is.
        self.reads = self.reads.saturating_add(questions.saturating_sub(1));
        let (lowest, highest) = block_box::corners(&first, &second);
        // The guest refuses a box in two realms: none of its cells is known.
        let realm = (first.realm == second.realm).then_some(first.realm);
        let world = match realm {
            Some(realm) => self.read_in(realm)?,
            None => None,
        };
        let found = match world {
            Some((world, _)) => world.block_box(lowest, highest),
            None => box_of(
                lowest,
                highest,
                |_| None::<String>,
                |name| Some(name.clone()),
            ),
        };
        Ok(block_box::bounded(found, self.limits.answer_bytes))
    }

    fn data(&mut self, at: Pos) -> wasmtime::Result<Option<Vec<u8>>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, pack)| world.block_data(pack, cell(at))))
    }
}

impl<W: ScriptWorld> players::Host for State<W> {
    fn position(&mut self, player: u32) -> wasmtime::Result<Option<Pos>> {
        let found = self.read()?.position(player);
        Ok(found.filter(|&at| self.shows(at)))
    }

    fn all(&mut self) -> wasmtime::Result<Vec<u32>> {
        Ok(self.read()?.players())
    }

    fn held(&mut self, player: u32) -> wasmtime::Result<Option<String>> {
        Ok(self.read()?.held(player))
    }

    fn yaw(&mut self, player: u32) -> wasmtime::Result<Option<f64>> {
        Ok(self.read()?.yaw(player))
    }

    fn pitch(&mut self, player: u32) -> wasmtime::Result<Option<f64>> {
        Ok(self.read()?.pitch(player))
    }

    fn slot(&mut self, player: u32) -> wasmtime::Result<Option<u32>> {
        Ok(self.read()?.slot(player))
    }
}

impl<W: ScriptWorld> items::Host for State<W> {
    fn data(&mut self, player: u32, slot: u32) -> wasmtime::Result<Option<Vec<u8>>> {
        let (world, pack) = self.read_as_pack()?;
        Ok(world.stack_data(pack, player, slot))
    }

    fn improvements(&mut self, player: u32, slot: u32) -> wasmtime::Result<Vec<Improvement>> {
        Ok(self.read()?.improvements(player, slot))
    }

    fn kind(&mut self, item: String) -> wasmtime::Result<Option<ItemKind>> {
        Ok(self.read()?.item_kind(&item))
    }

    fn goes_on(&mut self, item: String, block: String) -> wasmtime::Result<bool> {
        Ok(self.read()?.goes_on(&item, &block))
    }

    fn shoots(&mut self, item: String, other: String) -> wasmtime::Result<bool> {
        Ok(self.read()?.shoots(&item, &other))
    }

    fn all(&mut self, player: u32) -> wasmtime::Result<Vec<String>> {
        Ok(self.read()?.items(player))
    }

    fn slot(&mut self, player: u32, slot: u32) -> wasmtime::Result<Option<Stack>> {
        Ok(self.read()?.stack(player, slot))
    }

    fn worn(&mut self, player: u32) -> wasmtime::Result<Vec<WornStack>> {
        Ok(self.read()?.worn(player))
    }

    fn inside(&mut self, player: u32, slot: u32) -> wasmtime::Result<Vec<InnerStack>> {
        Ok(self.read()?.inside(player, slot))
    }

    fn count(&mut self, player: u32, item: String) -> wasmtime::Result<u32> {
        Ok(self.read()?.count(player, &item))
    }
}

impl<W: ScriptWorld> gauges::Host for State<W> {
    fn get(&mut self, player: u32, gauge: String) -> wasmtime::Result<Option<f64>> {
        Ok(self.read()?.gauge(player, &gauge))
    }

    fn max(&mut self, player: u32, gauge: String) -> wasmtime::Result<Option<f64>> {
        Ok(self.read()?.gauge_max(player, &gauge))
    }
}

impl<W: ScriptWorld> statuses::Host for State<W> {
    fn has(&mut self, player: u32, status: String) -> wasmtime::Result<bool> {
        Ok(self.read()?.has_status(player, &status))
    }

    fn left(&mut self, player: u32, status: String) -> wasmtime::Result<Option<f64>> {
        Ok(self.read()?.status_left(player, &status))
    }
}

impl<W: ScriptWorld> time::Host for State<W> {
    fn now(&mut self) -> wasmtime::Result<u32> {
        let world = self.read()?;
        let seconds = world.ticks() / u64::from(world.tick_rate().max(1));
        Ok(u32::try_from(seconds).unwrap_or(u32::MAX))
    }

    fn hour(&mut self, realm: Option<u32>) -> wasmtime::Result<f64> {
        let found = self.read_in(realm)?;
        Ok(found.map_or(NO_HOUR, |(world, _)| world.hour()))
    }

    fn day(&mut self, realm: Option<u32>) -> wasmtime::Result<u32> {
        let found = self.read_in(realm)?;
        Ok(found.map_or(1, |(world, _)| world.day()))
    }
}

/// The hour where there is none: that of a sky without a day.
const NO_HOUR: f64 = 12.0;

impl<W: ScriptWorld> realms::Host for State<W> {
    fn all(&mut self) -> wasmtime::Result<Vec<String>> {
        Ok(self.read()?.realms())
    }

    fn numbers(&mut self) -> wasmtime::Result<Vec<u32>> {
        let found = self.read()?.open_realms();
        Ok(if self.realms { found } else { Vec::new() })
    }

    fn name(&mut self, realm: Option<u32>) -> wasmtime::Result<Option<String>> {
        let found = self.read_in(realm)?;
        Ok(found.and_then(|(world, _)| world.realm_name()))
    }

    fn is_open(&mut self, realm: Option<u32>) -> wasmtime::Result<bool> {
        Ok(self.read_in(realm)?.is_some())
    }

    fn key(&mut self, realm: Option<u32>) -> wasmtime::Result<Option<String>> {
        let found = self.read_in(realm)?;
        Ok(found.and_then(|(world, _)| world.realm_key()))
    }

    fn find(&mut self, realm: String, key: Option<String>) -> wasmtime::Result<Option<u32>> {
        let found = self.read()?.find_realm(&realm, key.as_deref());
        Ok(found.filter(|_| self.realms))
    }

    fn players(&mut self, realm: Option<u32>) -> wasmtime::Result<Vec<u32>> {
        let found = self.read_in(realm)?;
        let found = found.map(|(world, _)| {
            let here = |player: &u32| {
                let at = world.position(*player);
                at.is_some_and(|at| at.realm == realm)
            };
            world.players().into_iter().filter(here).collect()
        });
        Ok(found.unwrap_or_default())
    }
}

impl<W: ScriptWorld> held::Host for State<W> {
    fn list(&mut self, player: u32) -> wasmtime::Result<Vec<WaitingStack>> {
        Ok(self.read()?.waiting(player))
    }
}

impl<W: ScriptWorld> containers::Host for State<W> {
    fn data(&mut self, at: Pos, slot: u32) -> wasmtime::Result<Option<Vec<u8>>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, pack)| world.container_data(pack, cell(at), slot)))
    }

    fn improvements(&mut self, at: Pos, slot: u32) -> wasmtime::Result<Vec<Improvement>> {
        let found = self.read_in(at.realm)?;
        let found = found.map(|(world, _)| world.container_improvements(cell(at), slot));
        Ok(found.unwrap_or_default())
    }

    fn slot(&mut self, at: Pos, slot: u32) -> wasmtime::Result<Option<Stack>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, _)| world.container_stack(cell(at), slot)))
    }

    fn inside(&mut self, at: Pos, slot: u32) -> wasmtime::Result<Vec<InnerStack>> {
        let found = self.read_in(at.realm)?;
        Ok(found
            .map(|(world, _)| world.container_inside(cell(at), slot))
            .unwrap_or_default())
    }

    fn count(&mut self, at: Pos, item: String) -> wasmtime::Result<Option<u32>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, _)| world.container_count(cell(at), &item)))
    }

    fn space(&mut self, at: Pos, item: String) -> wasmtime::Result<Option<u32>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, _)| world.container_space(cell(at), &item)))
    }

    fn items(&mut self, at: Pos) -> wasmtime::Result<Vec<String>> {
        let found = self.read_in(at.realm)?;
        Ok(found
            .map(|(world, _)| world.container_items(cell(at)))
            .unwrap_or_default())
    }
}

impl<W: ScriptWorld> fluids::Host for State<W> {
    fn held(&mut self, at: Pos) -> wasmtime::Result<Option<String>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, _)| world.fluid_held(cell(at))))
    }

    fn amount(&mut self, at: Pos) -> wasmtime::Result<Option<u32>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, _)| world.fluid_amount(cell(at))))
    }

    fn capacity(&mut self, at: Pos) -> wasmtime::Result<Option<u32>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, _)| world.fluid_capacity(cell(at))))
    }

    fn space(&mut self, at: Pos, fluid: String) -> wasmtime::Result<Option<u32>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, _)| world.fluid_space(cell(at), &fluid)))
    }
}

impl<W: ScriptWorld> recipes::Host for State<W> {
    fn get(&mut self, recipe: String) -> wasmtime::Result<Option<Recipe>> {
        Ok(self.read()?.recipe(&recipe))
    }

    fn giving(&mut self, item: String, after: Option<String>) -> wasmtime::Result<Vec<String>> {
        Ok(self.read()?.recipes_giving(&item, after.as_deref()))
    }

    fn taking(&mut self, item: String, after: Option<String>) -> wasmtime::Result<Vec<String>> {
        Ok(self.read()?.recipes_taking(&item, after.as_deref()))
    }

    fn at(&mut self, kind: String, after: Option<String>) -> wasmtime::Result<Vec<String>> {
        Ok(self.read()?.recipes_at(&kind, after.as_deref()))
    }
}

impl<W: ScriptWorld> loot::Host for State<W> {
    fn all(&mut self, after: Option<String>) -> wasmtime::Result<Vec<String>> {
        Ok(self.read()?.all_tables(after.as_deref()))
    }

    fn in_group(&mut self, group: String, after: Option<String>) -> wasmtime::Result<Vec<String>> {
        Ok(self.read()?.tables_in_group(&group, after.as_deref()))
    }

    fn entries(
        &mut self,
        table: String,
        after: Option<u32>,
    ) -> wasmtime::Result<Option<Vec<LootEntry>>> {
        // Each may hold as many choices as a page has entries: more than one question.
        self.reads = self.reads.saturating_add(TABLE_QUESTIONS - 1);
        Ok(self.read()?.table_entries(&table, after.unwrap_or(0)))
    }

    fn draw(
        &mut self,
        table: String,
        at: Option<Pos>,
        tool: Option<String>,
    ) -> wasmtime::Result<Option<Vec<LootDrawn>>> {
        self.reads = self.reads.saturating_add(TABLE_QUESTIONS - 1);
        let realm = at.and_then(|at| at.realm);
        let found = (self.read_in(realm)?)
            .and_then(|(world, _)| world.draw_table(&table, at.map(cell), tool.as_deref()));
        let Some((drawn, looked)) = found else {
            return Ok(None);
        };
        // It reads the tables that one names too, as often as the packs say.
        self.worked = (self.worked).saturating_add(u64::from(looked) * ENTRY_STEPS);
        if self.worked > self.limits.event_steps {
            return Err(wasmtime::Error::msg(
                "more entries of loot tables than one event may look at",
            ));
        }
        Ok(Some(drawn))
    }
}

impl<W: ScriptWorld> improvements::Host for State<W> {
    fn all(&mut self, after: Option<String>) -> wasmtime::Result<Vec<String>> {
        Ok(self.read()?.all_improvements(after.as_deref()))
    }

    fn fitting(&mut self, item: String, after: Option<String>) -> wasmtime::Result<Vec<String>> {
        Ok(self.read()?.improvements_fitting(&item, after.as_deref()))
    }

    fn levels(&mut self, name: String) -> wasmtime::Result<Option<u32>> {
        Ok(self.read()?.improvement_levels(&name))
    }

    fn excludes(&mut self, name: String, other: String) -> wasmtime::Result<bool> {
        Ok(self.read()?.improvement_excludes(&name, &other))
    }
}

impl<W: ScriptWorld> ground::Host for State<W> {
    fn stack(&mut self, id: u32) -> wasmtime::Result<Option<GroundStack>> {
        let found = self.read()?.ground_stack(id);
        Ok(found.filter(|stack| self.shows(stack.at)))
    }

    fn stacks(
        &mut self,
        from_corner: Pos,
        to_corner: Pos,
        after: Option<u32>,
    ) -> wasmtime::Result<Vec<GroundStack>> {
        if from_corner.realm != to_corner.realm {
            self.read()?;
            return Ok(Vec::new());
        }
        let found = (self.read_in(from_corner.realm)?)
            .map(|(world, _)| world.ground_stacks(cell(from_corner), cell(to_corner), after));
        Ok(found.unwrap_or_default())
    }

    fn data(&mut self, id: u32) -> wasmtime::Result<Option<Vec<u8>>> {
        let found = self.read_of_stack(id)?;
        Ok(found.and_then(|(world, pack)| world.ground_data(pack, id)))
    }
}

impl<W: ScriptWorld> creatures::Host for State<W> {
    fn data(&mut self, id: u32) -> wasmtime::Result<Option<Vec<u8>>> {
        let found = self.read_of_creature(id)?;
        Ok(found.and_then(|(world, pack)| world.creature_data(pack, id)))
    }

    fn get(&mut self, id: u32) -> wasmtime::Result<Option<Creature>> {
        let found = self.read()?.creature(id);
        Ok(found.filter(|creature| self.shows(creature.at)))
    }

    fn around(
        &mut self,
        at: Pos,
        within: u32,
        kind: Option<String>,
        after: Option<u32>,
    ) -> wasmtime::Result<Vec<Creature>> {
        let found = (self.read_in(at.realm)?)
            .map(|(world, _)| world.creatures_around(cell(at), within, kind.as_deref(), after));
        Ok(found.unwrap_or_default())
    }

    fn gauge(&mut self, id: u32, gauge: String) -> wasmtime::Result<Option<f64>> {
        let found = self.read_of_creature(id)?;
        Ok(found.and_then(|(world, _)| world.creature_gauge(id, &gauge)))
    }

    fn trust(&mut self, id: u32, player: u32) -> wasmtime::Result<Option<f64>> {
        let found = self.read_of_creature(id)?;
        Ok(found.and_then(|(world, _)| world.creature_trust(id, player)))
    }

    fn kind_is(&mut self, kind: String, tag: String) -> wasmtime::Result<bool> {
        Ok(self.read()?.creature_kind_is(&kind, &tag))
    }

    fn deed(&mut self, id: u32) -> wasmtime::Result<Option<String>> {
        let found = self.read_of_creature(id)?;
        Ok(found.and_then(|(world, _)| world.creature_deed(id)))
    }

    fn has_status(&mut self, id: u32, status: String) -> wasmtime::Result<bool> {
        let found = self.read_of_creature(id)?;
        let held = found.and_then(|(world, _)| world.creature_status(id, &status));
        Ok(held.is_some())
    }

    fn status_left(&mut self, id: u32, status: String) -> wasmtime::Result<Option<f64>> {
        let found = self.read_of_creature(id)?;
        let held = found.and_then(|(world, _)| world.creature_status(id, &status));
        Ok(held.flatten())
    }

    fn add_use(&mut self, kind: Option<String>, item: Option<String>) -> wasmtime::Result<bool> {
        // As `commands.add`: the world is lent to handlers alone.
        if self.world.is_some() {
            return Err(wasmtime::Error::msg(
                "uses on creatures are added as the script loads",
            ));
        }
        let fits = |name: &Option<String>| name.as_ref().is_none_or(|name| name.len() <= MAX_NAME);
        if !fits(&kind) || !fits(&item) || self.uses.len() >= MAX_OWN_USES {
            return Err(wasmtime::Error::msg(
                "a script adds 32 uses on creatures at most, of names of 256 bytes",
            ));
        }
        let added = (kind, item);
        if !self.uses.contains(&added) {
            self.uses.push(added);
        }
        Ok(true)
    }
}

impl<W: ScriptWorld> weather::Host for State<W> {
    fn current(&mut self, realm: Option<u32>) -> wasmtime::Result<Option<String>> {
        let found = self.read_in(realm)?;
        Ok(found.and_then(|(world, _)| world.weather()))
    }

    fn left(&mut self, realm: Option<u32>) -> wasmtime::Result<Option<f64>> {
        let found = self.read_in(realm)?;
        Ok(found.and_then(|(world, _)| world.weather_left()))
    }
}

impl<W: ScriptWorld> modes::Host for State<W> {
    fn of(&mut self, player: u32) -> wasmtime::Result<Option<String>> {
        Ok(self.read()?.mode(player))
    }

    fn rule(&mut self, player: u32, rule: String) -> wasmtime::Result<Option<bool>> {
        Ok(self.read()?.mode_rule(player, &rule))
    }

    fn all(&mut self) -> wasmtime::Result<Vec<String>> {
        Ok(self.read()?.modes())
    }
}

impl<W: ScriptWorld> timers::Host for State<W> {
    fn start(
        &mut self,
        name: String,
        seconds: f64,
        value: Option<Vec<u8>>,
    ) -> wasmtime::Result<bool> {
        let world = self.read()?;
        let (now, rate) = (world.ticks(), world.tick_rate());
        // The guest refuses these itself: one that asks them is not the guest any more.
        let named = !name.is_empty() && name.len() <= MAX_KEY;
        let long = value.as_ref().is_some_and(|value| value.len() > MAX_VALUE);
        if !named || long || !(0.0..=MAX_SECONDS).contains(&seconds) {
            return Err(wasmtime::Error::msg("a timer past its bounds"));
        }
        // Never within the tick that starts it.
        let wait = ((seconds * f64::from(rate)).ceil() as u64).max(1);
        let due = now.saturating_add(wait);
        Ok(self.timers.start(&self.limits, name, due, value))
    }

    fn stop(&mut self, name: String) -> wasmtime::Result<bool> {
        self.read()?;
        Ok(self.timers.stop(&name))
    }

    fn left(&mut self, name: String) -> wasmtime::Result<Option<f64>> {
        let world = self.read()?;
        let (now, rate) = (world.ticks(), world.tick_rate().max(1));
        let due = self.timers.due(&name);
        Ok(due.map(|due| due.saturating_sub(now) as f64 / f64::from(rate)))
    }
}

impl<W: ScriptWorld> networks::Host for State<W> {
    fn at(&mut self, at: Pos, kind: String) -> wasmtime::Result<Option<u32>> {
        let found = self.read_in(at.realm)?;
        Ok(found.and_then(|(world, _)| world.network_at(cell(at), &kind)))
    }

    fn count(&mut self, network: u32, block: Option<String>) -> wasmtime::Result<u32> {
        let realm = self.read()?.network_realm(network);
        if realm.is_some() && !self.realms {
            return Ok(0);
        }
        let world = self.world.as_ref();
        Ok(world.map_or(0, |world| world.network_count(network, block.as_deref())))
    }

    fn members(
        &mut self,
        network: u32,
        block: Option<String>,
        after: Option<Pos>,
    ) -> wasmtime::Result<Vec<Pos>> {
        let realm = self.read()?.network_realm(network);
        if realm.is_some() && !self.realms {
            return Ok(Vec::new());
        }
        let found = (self.world.as_ref()).map_or_else(Vec::new, |world| {
            world.network_members(network, block.as_deref(), after.map(cell))
        });
        let cell = |(x, y, z)| Pos { x, y, z, realm };
        Ok(found.into_iter().map(cell).collect())
    }
}

impl<W> mods::Host for State<W> {
    fn has(&mut self, script: String) -> wasmtime::Result<bool> {
        self.read()?;
        let running = |others: &Arc<Others>| others.running.contains(&script);
        Ok(self.others.as_ref().is_some_and(running))
    }

    fn read(&mut self, pack: String, key: String) -> wasmtime::Result<Option<Vec<u8>>> {
        // The inherent `read`, which counts the question: it comes before the trait's.
        self.read()?;
        if !key.starts_with(PUBLIC) {
            return Ok(None);
        }
        // Its own, as it is at this moment; another's, as last published.
        if pack == pack_of(&self.name) {
            return Ok(self.pack.get(&key).cloned());
        }
        let others = self.others.as_ref();
        Ok(others.and_then(|others| others.published(&pack, &key).cloned()))
    }
}

impl<W> storage::Host for State<W> {
    fn get(&mut self, key: String) -> wasmtime::Result<Option<Vec<u8>>> {
        // A question like the others, asked from a handler alone.
        self.read()?;
        let kept = (!key.starts_with(RESERVED)).then(|| self.pack.get(&key));
        Ok(kept.flatten().cloned())
    }

    fn keys(&mut self, prefix: String, after: Option<String>) -> wasmtime::Result<Vec<String>> {
        self.read()?;
        let long = after.as_ref().is_some_and(|after| after.len() > MAX_KEY);
        if prefix.len() > MAX_KEY || long {
            return Err(wasmtime::Error::msg("a key past its bounds"));
        }
        Ok(self.pack.keys(&prefix, after.as_deref()))
    }

    fn set(&mut self, key: String, value: Option<Vec<u8>>) -> wasmtime::Result<bool> {
        self.read()?;
        // The guest refuses these itself: one that asks them is not the guest any more.
        let long = value.as_ref().is_some_and(|value| value.len() > MAX_VALUE);
        if key.is_empty() || key.len() > MAX_KEY || long {
            return Err(wasmtime::Error::msg("a key or a value past its bounds"));
        }
        if key.starts_with(RESERVED) {
            return Ok(false);
        }
        Ok(self.pack.set(&self.limits, key, value))
    }
}

impl<W> ModImports for State<W> {
    fn questions(&mut self) -> wasmtime::Result<u32> {
        Ok(self.limits.reads)
    }

    fn log(&mut self, message: String) -> wasmtime::Result<()> {
        // The guest stops at the last line: one more means it is not the guest any more.
        if self.lines.len() >= MAX_LINES {
            return Err(wasmtime::Error::msg("more lines than one event may write"));
        }
        self.lines.push(line(&message));
        Ok(())
    }
}

/// What a script's instance imports, for the linker.
pub(crate) fn link<W: ScriptWorld>(linker: &mut Linker<State<W>>) -> wasmtime::Result<()> {
    Mod::add_to_linker::<State<W>, wasmtime::component::HasSelf<State<W>>>(linker, |state| state)
}

/// Why a call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fault {
    pub why: String,
    /// Nothing runs in its instance any more: its local variables are gone.
    pub lost: bool,
}

/// One loaded script.
pub(crate) struct Script<W: 'static> {
    pub(crate) name: String,
    pub(crate) hears: Vec<Hook>,
    /// The `/name` commands it added.
    pub(crate) commands: Vec<String>,
    /// The uses on creatures it added: a kind, or any, and an item, or an empty hand.
    pub(crate) uses: Vec<(Option<String>, Option<String>)>,
    /// Stopped by what it did, until the next reload.
    pub(crate) stopped: bool,
    /// Its pack says it knows of other realms than the main one.
    realms: bool,
    store: Store<State<W>>,
    exports: Mod,
}

/// Why a call stopped, in words for the log.
fn trapped(error: &wasmtime::Error) -> String {
    match error.downcast_ref::<wasmtime::Trap>() {
        Some(wasmtime::Trap::OutOfFuel | wasmtime::Trap::Interrupt) => "it ran too long".to_owned(),
        _ => line(&error.root_cause().to_string()),
    }
}

/// How many ticks of the engine's clock make `call_ms`, one more so that it is never shorter.
fn deadline(limits: &Limits) -> u64 {
    limits.call_ms / CLOCK_MS + 1
}

impl<W> Script<W> {
    /// Whether it hears `event`, or is asked about it, where it happens: what happens in another realm than the main one is for
    /// the packs that say they know of them, alone.
    pub(crate) fn is_for(&self, event: &Event) -> bool {
        self.hears.contains(&event.hook()) && (self.realms || !event.is_of_realms())
    }
}

impl<W: ScriptWorld> Script<W> {
    /// Runs `source`, which registers its handlers: what it hears. `allowed` are the modules it
    /// may use; `realms`: its pack knows of other realms than the main one.
    pub(crate) fn load(
        pre: &ModPre<State<W>>,
        limits: &Limits,
        name: &str,
        source: &str,
        (allowed, realms): (&[String], bool),
    ) -> Result<(Self, Vec<String>), String> {
        let state = State {
            realms,
            world: None,
            memory: StoreLimitsBuilder::new()
                .memory_size(limits.memory_bytes)
                .memories(1)
                .build(),
            reads: 0,
            worked: 0,
            limits: *limits,
            others: None,
            pack: Pack::default(),
            timers: Timers::default(),
            lines: Vec::new(),
            name: name.to_owned(),
            commands: Vec::new(),
            uses: Vec::new(),
        };
        let mut store = Store::new(pre.engine(), state);
        store.limiter(|state| &mut state.memory);
        store.set_hostcall_fuel(limits.answer_bytes);
        store
            .set_fuel(limits.load_steps)
            .map_err(|error| error.to_string())?;
        // Loading is off the tick: ten times a call's time.
        store.set_epoch_deadline(deadline(limits) * 10);
        let exports = pre
            .instantiate(&mut store)
            .map_err(|error| trapped(&error))?;
        let heard = exports
            .call_load(&mut store, name, source, allowed)
            .map_err(|error| trapped(&error))?
            .map_err(|error| line(&error))?;
        let mut hears = Vec::new();
        for hook in heard {
            if !hears.contains(&hook) {
                hears.push(hook);
            }
        }
        let lines = std::mem::take(&mut store.data_mut().lines);
        let commands = std::mem::take(&mut store.data_mut().commands);
        let uses = std::mem::take(&mut store.data_mut().uses);
        let script = Self {
            name: name.to_owned(),
            hears,
            commands,
            uses,
            stopped: false,
            realms,
            store,
            exports,
        };
        Ok((script, lines))
    }

    /// Runs the handlers of `event` with `world` to read and `pack` to keep things in: the
    /// commands they asked, what was written to the log, the steps spent, and the world back.
    /// What `pack` was given stays only if they ended well.
    pub(crate) fn call(
        &mut self,
        limits: &Limits,
        event: &Event,
        world: W,
        pack: &mut Pack,
        timers: &mut Timers,
        others: &Arc<Others>,
    ) -> (Result<Vec<Command>, Fault>, Vec<String>, u64, Option<W>) {
        let state = self.store.data_mut();
        // Those of this call: an upgrade is held to others.
        state.limits = *limits;
        state.world = Some(world);
        state.others = Some(Arc::clone(others));
        std::mem::swap(&mut state.pack, pack);
        std::mem::swap(&mut state.timers, timers);
        state.reads = 0;
        state.worked = 0;
        state.lines.clear();
        // The world is inside the store during the call: a panic that unwound past here would
        // lose it with the script.
        let answer = catch_unwind(AssertUnwindSafe(|| {
            self.arm(limits).and_then(|()| self.run(event))
        }))
        .unwrap_or_else(|_| Err(wasmtime::Error::msg("the runtime failed")));
        let left = self.store.get_fuel().unwrap_or(0);
        let state = self.store.data_mut();
        let spent = limits.event_steps.saturating_sub(left)
            + state.worked
            + u64::from(state.reads) * crate::limits::READ_STEPS;
        let world = state.world.take();
        // Given back, so that the host changes it without copying it.
        state.others = None;
        std::mem::swap(&mut state.pack, pack);
        std::mem::swap(&mut state.timers, timers);
        let lines = std::mem::take(&mut state.lines);
        let fault = |why, lost| Err(Fault { why, lost });
        let answer = match answer {
            Ok(Ok(commands)) if commands.len() > MAX_COMMANDS => {
                fault("more commands than one event may ask".to_owned(), false)
            }
            Ok(Ok(commands)) if !commands.iter().all(bounded) => {
                fault("a command past its bounds".to_owned(), false)
            }
            Ok(Ok(commands)) => Ok(commands),
            // An error the script itself made: its instance is as sound as before.
            Ok(Err(error)) => fault(line(&error), false),
            // wasmtime enters no component of a store that trapped.
            Err(error) => fault(trapped(&error), true),
        };
        match answer {
            // What a call that opens a transaction wrote follows it: its caller says.
            Ok(ref commands) if commands.iter().any(opens) => {}
            Ok(_) => {
                pack.keep();
                timers.keep();
            }
            Err(_) => {
                pack.undo();
                timers.undo();
            }
        }
        (answer, lines, spent, world)
    }

    fn arm(&mut self, limits: &Limits) -> wasmtime::Result<()> {
        self.store.set_fuel(limits.event_steps)?;
        self.store.set_epoch_deadline(deadline(limits));
        self.store.set_hostcall_fuel(limits.answer_bytes);
        Ok(())
    }

    fn run(&mut self, event: &Event) -> wasmtime::Result<Result<Vec<Command>, String>> {
        let store = &mut self.store;
        let exports = &self.exports;
        match event {
            Event::BlocksBreaking(event) => exports.call_blocks_breaking(store, event),
            Event::BlocksPlacing(event) => exports.call_blocks_placing(store, event),
            Event::BlocksUsing(event) => exports.call_blocks_using(store, event),
            Event::BlocksBroken(event) => exports.call_blocks_broken(store, event),
            Event::BlocksPlaced(event) => exports.call_blocks_placed(store, event),
            Event::BlocksUsed(event) => exports.call_blocks_used(store, event),
            Event::BlocksChanged(event) => exports.call_blocks_changed(store, event),
            Event::BlocksNeighborChanged(event) => {
                exports.call_blocks_neighbor_changed(store, event)
            }
            Event::BlocksSignalled(event) => exports.call_blocks_signalled(store, event),
            Event::BlocksItemRested(event) => exports.call_blocks_item_rested(store, event),
            Event::BlocksMatched(event) => exports.call_blocks_matched(store, event),
            Event::ItemsConsumed(event) => exports.call_items_consumed(store, event),
            Event::ItemsReleased(event) => exports.call_items_released(store, event),
            Event::ItemsCrafted(event) => exports.call_items_crafted(store, event),
            Event::ItemsImproved(event) => exports.call_items_improved(store, event),
            Event::ItemsMended(event) => exports.call_items_mended(store, event),
            Event::ItemsBlockGives(event) => exports.call_items_block_gives(store, event),
            Event::ItemsCreatureGives(event) => exports.call_items_creature_gives(store, event),
            Event::ItemsUsed(event) => exports.call_items_used(store, event),
            Event::ItemsCrafting(event) => exports.call_items_crafting(store, event),
            Event::ItemsDrawing(event) => exports.call_items_drawing(store, event),
            Event::ItemsReleasing(event) => exports.call_items_releasing(store, event),
            Event::ItemsWearing(event) => exports.call_items_wearing(store, event),
            Event::ItemsTakingOff(event) => exports.call_items_taking_off(store, event),
            Event::ItemsWorn(event) => exports.call_items_worn(store, event),
            Event::ItemsTakenOff(event) => exports.call_items_taken_off(store, event),
            Event::GroundPickingUp(event) => exports.call_ground_picking_up(store, event),
            Event::GroundThrowing(event) => exports.call_ground_throwing(store, event),
            Event::GroundPickedUp(event) => exports.call_ground_picked_up(store, event),
            Event::GroundThrown(event) => exports.call_ground_thrown(store, event),
            Event::PlayersGoing(event) => exports.call_players_going(store, event),
            Event::PlayersJoined(event) => exports.call_players_joined(store, *event),
            Event::StorageUpgrade(event) => exports.call_storage_upgrade(store, *event),
            Event::PlayersLeft(event) => exports.call_players_left(store, *event),
            Event::PlayersRealmChanged(event) => exports.call_players_realm_changed(store, *event),
            Event::PlayersRealmRefused(event) => exports.call_players_realm_refused(store, event),
            Event::RealmsOpened(event) => exports.call_realms_opened(store, event),
            Event::RealmsRefused(event) => exports.call_realms_refused(store, event),
            Event::RealmsEmptied(event) => exports.call_realms_emptied(store, event),
            Event::RealmsEnded(event) => exports.call_realms_ended(store, event),
            Event::HeldAdded(event) => exports.call_held_added(store, event),
            Event::HeldTaken(event) => exports.call_held_taken(store, event),
            Event::HeldExpired(event) => exports.call_held_expired(store, event),
            Event::ScreensPressed(event) => exports.call_screens_pressed(store, event),
            Event::ModsMessage(event) => exports.call_mods_message(store, event),
            Event::TransactionsEnded(event) => exports.call_transactions_ended(store, event),
            Event::NetworksChanged(event) => exports.call_networks_changed(store, event),
            Event::ScreensClosed(event) => exports.call_screens_closed(store, event),
            Event::ScreensEntered(event) => exports.call_screens_entered(store, event),
            Event::CommandsTyped(event) => exports.call_commands_typed(store, event),
            Event::ServerRefused(event) => exports.call_server_refused(store, event),
            Event::TimersFired(event) => exports.call_timers_fired(store, event),
            Event::ModesChanged(event) => exports.call_modes_changed(store, event),
            Event::EmotesAsked(event) => exports.call_emotes_asked(store, event),
            Event::GaugesReached(event) => exports.call_gauges_reached(store, event),
            Event::StatusesStarted(event) => exports.call_statuses_started(store, event),
            Event::StatusesEnded(event) => exports.call_statuses_ended(store, event),
            Event::HarmsDealt(event) => exports.call_harms_dealt(store, event),
            Event::HarmsDied(event) => exports.call_harms_died(store, event),
            Event::HarmsRespawned(event) => exports.call_harms_respawned(store, *event),
            Event::TimePart(event) => exports.call_time_part(store, event),
            Event::WeatherChanged(event) => exports.call_weather_changed(store, event),
            Event::ContainersLoaded(event) => exports.call_containers_loaded(store, *event),
            Event::ContainersPutting(event) => exports.call_containers_putting(store, event),
            Event::ContainersTaking(event) => exports.call_containers_taking(store, event),
            Event::ContainersPut(event) => exports.call_containers_put(store, event),
            Event::ContainersTaken(event) => exports.call_containers_taken(store, event),
            Event::CreaturesUsing(event) => exports.call_creatures_using(store, event),
            Event::CreaturesHarming(event) => exports.call_creatures_harming(store, event),
            Event::CreaturesUsed(event) => exports.call_creatures_used(store, event),
            Event::CreaturesDied(event) => exports.call_creatures_died(store, event),
            Event::CreaturesMade(event) => exports.call_creatures_made(store, event),
            Event::CreaturesCame(event) => exports.call_creatures_came(store, event),
            Event::ProjectilesMet(event) => exports.call_projectiles_met(store, event),
            Event::ProjectilesStriking(event) => exports.call_projectiles_striking(store, event),
            Event::CreaturesHarmed(event) => exports.call_creatures_harmed(store, event),
            Event::CreaturesDeed(event) => exports.call_creatures_deed(store, event),
        }
    }
}
