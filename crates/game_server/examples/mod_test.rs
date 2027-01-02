//! `cargo run -p game_server --example mod_test -- <pack id> [--content DIR]` (what
//! `cargo xtask mod-test` runs, ADR 0050): a mod's content and scripts loaded as the server
//! loads them, without a world; what each script adds; then the scenarios of `<pack>/tests/`.
//!
//! A scenario is a RON list of what happens (`Joined`, `Left`, `Broken`, `Placed`, `Used`,
//! `Typed`, `Pressed`, `Closed`, `Emoted`, `Reached`, `Started`, `Ended`, `Dealt`, `Died`,
//! `Respawned`, `Crafted`, `Improved`, `Mended`, `Threw`, `PickedUp`, `Mode` for a player who changes mode, `Wait` in seconds), of what a player tries (`Breaking`, `Placing`, `Using`,
//! `Putting`, `Taking`, `Wearing`, `TakingOff`, `Crafting`, `Throwing`, `PickingUp`, `Drawing`, `Releasing`, and `Striking` for what flies, each with whether it is `refused`), of what a player has in hand
//! (`Holds`, and `Hands` to another), of what it gives an input of the screen it has open (`Entered`, `refused` or not: an option, or a row by its `id`), of what it wears (`Worn`, `TakenOff`), of what a block gives (`Gives`, with what the scripts make of it, `wanted`) or a creature leaves as it dies (`Dies`, the same), of the creatures that are there (`Creature`, each with what it has of its gauges, and `Harmed`) and of `Asks`: what the scripts asked since the last one, by name, in
//! order, `Fails` for why the next transaction is not made, and `Lag` for how many seconds apart
//! the scripts run from there on (0 again for all at once).
//!
//! The world it plays in holds what the steps said and no more: a cell no step named is not
//! loaded, a block has one cell, and the step's number is its chunk's. What the scripts then ask
//! is not made, but for the blocks they set, what they keep on blocks and on the stacks of players, the rows they give the lists of
//! screens (their columns are not looked at), and a status, held from when a script gives it until one takes it: what they give, take or move is
//! where it was. A transaction is made and its end heard, unless a step said that it fails: then
//! nothing of its call is made. A script whose block comes, goes or changes in a step hears `blocks.on_changed`.
//! A loot table gives the same each time a scenario is played, as if in no biome.
//! A player has no gauge, and is in the packs' first mode until a step or a script says otherwise.
//!
//! All of it is in the main realm until `In` says in which one the next steps happen, by its number (0 is the main one): one that
//! `Opens` opened under a name, of a file of the packs or of any other, with a key for one made on demand; it `Empties` and `Finishes`,
//! both by its number. `Going` has a player about to go to one, `refused` or not, and `Goes` has a player go to another. `players.send` and a teleport to another
//! realm are only asked, as the rest. `Waits` has a stack wait for a player, as a realm that ended leaves it, `Takes` has the first go to
//! the player's slots, and `Expires` has it go for good.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow, bail};
use game_content::blocks::{PackChoice, ScriptParam, ScriptedBlock, Way};
use game_content::items::ItemRegistry;
use game_content::modes::{ModeRule, ModeTable};
use game_content::screens::{InputDef, InputKind, ScreenDefs};
use game_content::script_api;
use game_content::scripts::PackScript;
use game_protocol::FIRST_WORN_SLOT;
use game_script::{
    Asked, BlocksBreakingEvent, BlocksBrokenEvent, BlocksChangedEvent, BlocksPlacedEvent,
    BlocksPlacingEvent, BlocksUsedEvent, BlocksUsingEvent, Command, CommandsTypedEvent,
    ContainersPuttingEvent, ContainersTakingEvent, Creature, CreaturesCameEvent,
    CreaturesDiedEvent, CreaturesHarmedEvent, EmotesAskedEvent, Event, GaugesReachedEvent,
    GroundPickedUpEvent, GroundPickingUpEvent, GroundStack, GroundThrowingEvent, GroundThrownEvent,
    Guest, HarmsDealtEvent, HarmsDiedEvent, HarmsRespawnedEvent, HeldAddedEvent, HeldExpiredEvent,
    HeldTakenEvent, Improvement, InnerStack, ItemKind, ItemsBlockGivesEvent, ItemsCraftedEvent,
    ItemsCraftingEvent, ItemsCreatureGivesEvent, ItemsDrawingEvent, ItemsImprovedEvent,
    ItemsMendedEvent, ItemsReleasedEvent, ItemsReleasingEvent, ItemsTakenOffEvent,
    ItemsTakingOffEvent, ItemsWearingEvent, ItemsWornEvent, Limits, LootDrawn, LootEntry,
    ModesChangedEvent, PlayersGoingEvent, PlayersJoinedEvent, PlayersLeftEvent,
    PlayersRealmChangedEvent, Pos, ProjectilesMetEvent, ProjectilesStrikingEvent,
    RealmsEmptiedEvent, RealmsEndedEvent, RealmsOpenedEvent, ScreensClosedEvent,
    ScreensEnteredEvent, ScreensPressedEvent, ScriptHost, ScriptWorld, Stack, StatusesEndedEvent,
    StatusesStartedEvent, TransactionsEndedEvent, WaitingStack, WornStack, read_rows, read_scalar,
    stored_value,
};
use game_server::known::{self, LootTables};
use game_voxel::BlockRegistry;
use serde::Deserialize;

/// The most ticks one step may take to be heard.
const MAX_TICKS: usize = 100;
/// What an emptied cell holds.
const EMPTY: &str = "mossholm:air";

type Cell = (i32, i32, i32);

/// A cell of a realm of the world a scenario plays in, the main one not said.
type Place = (Option<u32>, Cell);

const fn place(at: Pos) -> Place {
    (at.realm, (at.x, at.y, at.z))
}

/// How a scenario numbers a realm, 0 for the main one, as scripts are told of it.
const fn told(realm: u32) -> Option<u32> {
    if realm == 0 { None } else { Some(realm) }
}

/// Where a stack that is picked up came from: `block`, `creature`, `player`, `container` or `script`.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CameFrom {
    Block,
    Creature,
    Player,
    Container,
    Script,
}

impl CameFrom {
    fn name(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Creature => "creature",
            Self::Player => "player",
            Self::Container => "container",
            Self::Script => "script",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum Step {
    Joined(u32),
    Left(u32),
    /// A realm, `pack:name`, is open from here on, under this number, from 1: that of a key for one made on demand, and there for
    /// the first time unless said.
    Opens {
        realm: u32,
        name: String,
        #[serde(default)]
        key: Option<String>,
        #[serde(default = "yes")]
        made: bool,
    },
    /// The last player left that realm, which is open.
    Empties(u32),
    /// That realm, made on demand, is no more.
    Finishes(u32),
    /// A player is about to go to a realm, `pack:name`, which the scripts may refuse.
    Going {
        player: u32,
        to: String,
        #[serde(default)]
        key: Option<String>,
        refused: bool,
    },
    /// A stack waits for a player, from a realm that ended: in the slot after the last one.
    Waits {
        player: u32,
        realm: String,
        item: String,
        #[serde(default = "one")]
        count: u32,
    },
    /// The first stack that waits for a player waited too long.
    Takes(u32),
    Expires(u32),
    /// The next steps happen in this realm.
    In(u32),
    /// A player goes to this realm.
    Goes {
        player: u32,
        to: u32,
    },
    Broken {
        player: u32,
        at: (i32, i32, i32),
        block: String,
    },
    Placed {
        player: u32,
        at: (i32, i32, i32),
        block: String,
        /// What the cell held before: nothing unless said.
        #[serde(default)]
        was: Option<String>,
    },
    Used {
        player: u32,
        at: (i32, i32, i32),
        block: String,
        /// What the block was before: the same unless said.
        #[serde(default)]
        was: Option<String>,
    },
    /// A player tries to break a block: asked before, and checked.
    Breaking {
        player: u32,
        at: (i32, i32, i32),
        block: String,
        refused: bool,
    },
    Placing {
        player: u32,
        at: (i32, i32, i32),
        block: String,
        refused: bool,
    },
    Using {
        player: u32,
        at: (i32, i32, i32),
        block: String,
        refused: bool,
    },
    /// A player tries to put items in a slot of a block that holds stacks.
    Putting {
        player: u32,
        at: (i32, i32, i32),
        item: String,
        #[serde(default = "one")]
        count: u32,
        #[serde(default = "one")]
        slot: u32,
        refused: bool,
    },
    Taking {
        player: u32,
        at: (i32, i32, i32),
        item: String,
        #[serde(default = "one")]
        count: u32,
        #[serde(default = "one")]
        slot: u32,
        refused: bool,
    },
    /// A player tries to put an item on, from the slot it lies in unless it comes from a container.
    Wearing {
        player: u32,
        item: String,
        place: String,
        #[serde(default = "first_worn")]
        slot: u32,
        #[serde(default)]
        from_slot: Option<u32>,
        refused: bool,
    },
    TakingOff {
        player: u32,
        item: String,
        place: String,
        #[serde(default = "first_worn")]
        slot: u32,
        refused: bool,
    },
    /// A player tries to make a recipe, `pack:name`.
    Crafting {
        player: u32,
        recipe: String,
        #[serde(default = "one")]
        times: u32,
        refused: bool,
    },
    /// A player tries to throw items, from the slot they lie in unless they come from a container.
    Throwing {
        player: u32,
        item: String,
        #[serde(default = "one")]
        count: u32,
        #[serde(default)]
        from_slot: Option<u32>,
        refused: bool,
    },
    /// A player begins to draw an item.
    Drawing {
        player: u32,
        item: String,
        refused: bool,
    },
    /// A player lets go of an item, or throws one: what would leave, and the slot that leaves.
    Releasing {
        player: u32,
        item: String,
        #[serde(default = "whole")]
        power: u32,
        #[serde(default)]
        throws: Option<String>,
        #[serde(default)]
        from_slot: Option<u32>,
        refused: bool,
    },
    /// Something that flies comes to a player or a creature.
    Striking {
        projectile: String,
        at: (i32, i32, i32),
        #[serde(default)]
        item: Option<String>,
        #[serde(default)]
        by: Option<u32>,
        #[serde(default)]
        player: Option<u32>,
        #[serde(default)]
        creature: Option<u32>,
        refused: bool,
    },
    /// A player walks over a stack: `id` as `Threw` names it.
    PickingUp {
        player: u32,
        at: (i32, i32, i32),
        item: String,
        #[serde(default = "one")]
        count: u32,
        #[serde(default = "one")]
        id: u32,
        refused: bool,
    },
    /// A player now wears an item: the one of its slot `from_slot`, with what is kept on it, or a new one.
    Worn {
        player: u32,
        item: String,
        place: String,
        #[serde(default = "first_worn")]
        slot: u32,
        #[serde(default)]
        from_slot: Option<u32>,
    },
    /// A player no longer wears what is in this slot: it is gone, or in its slot `to_slot`.
    TakenOff {
        player: u32,
        #[serde(default = "first_worn")]
        slot: u32,
        #[serde(default)]
        to_slot: Option<u32>,
    },
    /// A player now holds this slot, with new items in it: none without `item`.
    Holds {
        player: u32,
        slot: u32,
        #[serde(default)]
        item: String,
        #[serde(default = "one")]
        count: u32,
        /// What they are improved by, and at which level.
        #[serde(default)]
        improved: Vec<(String, u32)>,
    },
    /// A player gives what it holds to another, who holds it in the same slot.
    Hands {
        player: u32,
        to: u32,
    },
    Typed {
        player: u32,
        name: String,
        #[serde(default)]
        args: String,
        #[serde(default)]
        admin: bool,
    },
    /// A player pressed a button of the screen it has open, whose inputs hold what they do then.
    Pressed {
        player: u32,
        screen: String,
        action: String,
    },
    /// A player gives an input of the screen it has open another value: refused, nobody hears of it.
    Entered {
        player: u32,
        name: String,
        /// The key of an option, or the id of a row of the list the screen shows; left out, for no row.
        #[serde(default)]
        value: String,
        #[serde(default)]
        refused: bool,
    },
    Closed {
        player: u32,
        screen: String,
    },
    /// A player made a recipe, `pack:name`, in the grid of a screen.
    Crafted {
        player: u32,
        recipe: String,
        #[serde(default = "one")]
        times: u32,
    },
    /// Another mod or a command improved a stack of a player: `level` from `was`, 0 being none.
    Improved {
        player: u32,
        #[serde(default = "one")]
        slot: u32,
        item: String,
        improvement: String,
        #[serde(default = "one")]
        level: u32,
        #[serde(default)]
        was: u32,
    },
    /// The same gave uses back to an item of a player.
    Mended {
        player: u32,
        #[serde(default = "one")]
        slot: u32,
        item: String,
        uses: u32,
    },
    /// A creature stands in a cell from now on, and has so much of its gauges: one that was not there comes, as `wild`.
    Creature {
        id: u32,
        kind: String,
        at: (i32, i32, i32),
        #[serde(default)]
        gauges: BTreeMap<String, f64>,
    },
    /// A harm took from a creature that is there, and it lives: what it has left is for a `Creature` before to say.
    Harmed {
        id: u32,
        harm: String,
        /// Whose it was, a player or a creature.
        #[serde(default)]
        by: Option<u32>,
        #[serde(default)]
        by_creature: Option<u32>,
    },
    /// A creature dies and is no more, and leaves `gives`: what the scripts make of it is `wanted` and `carried`, as `Gives` says it.
    Dies {
        id: u32,
        kind: String,
        at: (i32, i32, i32),
        /// Who killed it, a player with what it struck with, or a creature.
        #[serde(default)]
        by: Option<u32>,
        #[serde(default)]
        item: Option<String>,
        #[serde(default)]
        by_creature: Option<u32>,
        #[serde(default)]
        gives: Vec<(String, u32)>,
        wanted: Vec<(String, u32)>,
        #[serde(default)]
        carried: Vec<(String, u32)>,
    },
    /// A block goes `way` and gives `gives`, each an item and how many: what the scripts make of it is `wanted`, and
    /// what they add with data or a tooltip `carried`, in any order. `player` broke it, if one did.
    Gives {
        #[serde(default)]
        player: Option<u32>,
        at: (i32, i32, i32),
        block: String,
        #[serde(default = "broken")]
        way: String,
        #[serde(default)]
        tool: Option<String>,
        #[serde(default)]
        gives: Vec<(String, u32)>,
        wanted: Vec<(String, u32)>,
        #[serde(default)]
        carried: Vec<(String, u32)>,
    },
    /// A player threw items: `id` is the stack that lies there now. All that is in its slot `from_slot` when that is said,
    /// with what is kept on it, else new ones.
    Threw {
        player: u32,
        at: (i32, i32, i32),
        item: String,
        #[serde(default = "one")]
        count: u32,
        #[serde(default = "one")]
        id: u32,
        #[serde(default)]
        from_slot: Option<u32>,
    },
    /// A player picked up a stack that lay there, or so many of it, `source` being where it came from when that is
    /// sure.
    PickedUp {
        player: u32,
        at: (i32, i32, i32),
        item: String,
        #[serde(default = "one")]
        count: u32,
        #[serde(default = "one")]
        id: u32,
        #[serde(default)]
        source: Option<CameFrom>,
    },
    /// A player let go of an item it drew, with so much of its power, in percent.
    Released {
        player: u32,
        item: String,
        power: u32,
    },
    /// Something that flew met a block, a player or a creature, or nothing.
    Met {
        projectile: String,
        at: (i32, i32, i32),
        #[serde(default)]
        item: Option<String>,
        #[serde(default)]
        by: Option<u32>,
        #[serde(default)]
        block: Option<(i32, i32, i32)>,
        #[serde(default)]
        player: Option<u32>,
        #[serde(default)]
        creature: Option<u32>,
        #[serde(default = "yes")]
        ends: bool,
        /// What lies there from then on.
        #[serde(default)]
        stack: Option<u32>,
    },
    /// A player asked for an emote, as a script that decides them hears it.
    Emoted {
        player: u32,
        emote: String,
    },
    Reached {
        player: u32,
        gauge: String,
        value: f64,
    },
    Started {
        player: u32,
        status: String,
    },
    Ended {
        player: u32,
        status: String,
        why: String,
    },
    Dealt {
        player: u32,
        harm: String,
        amount: f64,
        source: String,
        /// Whose blow it was, and what it was struck with.
        #[serde(default)]
        by: Option<u32>,
        #[serde(default)]
        item: Option<String>,
    },
    Died {
        player: u32,
        #[serde(default)]
        harm: Option<String>,
        #[serde(default)]
        by: Option<u32>,
    },
    Respawned(u32),
    /// A player is now in this mode, by a command for instance.
    Mode {
        player: u32,
        mode: String,
    },
    Wait(u32),
    /// The next transaction is not made, for this reason.
    Fails(String),
    /// From here each run of the scripts comes so many seconds after the last: what they send one
    /// another is heard late, and their timers come due in between.
    Lag(u32),
    Asks(Vec<String>),
}

fn broken() -> String {
    Way::Broken.name().to_owned()
}

const fn yes() -> bool {
    true
}

const fn one() -> u32 {
    1
}

/// The power of what is not drawn, in percent.
const fn whole() -> u32 {
    100
}

/// The first slot of an inventory where something is worn, as scripts count them.
const fn first_worn() -> u32 {
    FIRST_WORN_SLOT as u32 + 1
}

/// A stack of a player, with what each pack keeps on it.
#[derive(Default)]
struct Carried {
    item: String,
    count: u32,
    data: BTreeMap<String, Vec<u8>>,
    improved: Vec<(String, u32)>,
}

/// The screen a player has open.
struct Shown {
    name: String,
    /// What its inputs hold.
    inputs: BTreeMap<String, ScriptParam>,
    /// The options refused, by input.
    refused: BTreeSet<(String, String)>,
    /// The source each of its lists shows, by the list's name.
    lists: BTreeMap<String, SourceName>,
}

/// The pack of a source of rows, and its name there.
type SourceName = (String, String);

/// Rows that scripts show in the lists of screens.
struct Source {
    /// Nobody else sees it; `None` for everyone.
    players: Option<BTreeSet<u32>>,
    /// Whether each is refused, by id.
    rows: BTreeMap<String, bool>,
}

/// The world a scenario plays in.
#[derive(Default)]
struct Played {
    /// Why the next transaction is not made.
    fails: Option<String>,
    /// The ticks between two runs of the scripts.
    lag: u64,
    /// The realms that are open beside the main one, each with its name, and all there are.
    open: BTreeMap<u32, (String, Option<String>)>,
    realms: Vec<String>,
    /// Where the steps happen, which questions are answered of, and where each player is.
    step_in: Option<u32>,
    here: Option<u32>,
    gone_to: BTreeMap<u32, u32>,
    /// The blocks whose script hears of the main realm alone: none is placed in another.
    lone: BTreeSet<String>,
    /// What the cells the steps named hold.
    blocks: BTreeMap<Place, String>,
    /// What each pack keeps on the block of a cell.
    kept: BTreeMap<(Place, String), Vec<u8>>,
    /// The slot each player holds.
    hands: BTreeMap<u32, u32>,
    /// What the slots of the players have, by player then slot.
    stacks: BTreeMap<(u32, u32), Carried>,
    /// The names of those where something is worn.
    places: BTreeMap<(u32, u32), String>,
    /// The stacks that lie, by id, each with its cell.
    lying: BTreeMap<u32, (Pos, Carried)>,
    players: BTreeSet<u32>,
    /// The screens of the packs, and what each player has open.
    screen_defs: ScreenDefs,
    screens: BTreeMap<u32, Shown>,
    sources: BTreeMap<SourceName, Source>,
    statuses: BTreeSet<(u32, String)>,
    /// What waits for each player.
    waiting: BTreeMap<u32, Vec<WaitingStack>>,
    /// The creatures that are there, by id, each with what it has of its gauges.
    creatures: BTreeMap<u32, (Creature, BTreeMap<String, f64>)>,
    /// The modes there are, and the number of the one each player was put in.
    modes: ModeTable,
    mode_of: BTreeMap<u32, u8>,
    ticks: u64,
    scripted: BTreeMap<String, ScriptedBlock>,
    /// The items of the packs, with what may improve them.
    items: ItemRegistry,
    /// The blocks there are, which a table is drawn on.
    types: Option<BlockRegistry>,
    loot: LootTables,
}

/// The type of the block `name`, without its state.
fn type_of(name: &str) -> &str {
    name.split_once('[').map_or(name, |(name, _)| name)
}

/// The pack of the script `name`.
fn pack_of(name: &str) -> &str {
    name.split_once(':').map_or(name, |(pack, _)| pack)
}

impl Played {
    /// Puts `block` in a cell; what was kept there stays with a block of the same type alone.
    fn set(&mut self, at: Place, block: &str) {
        let was = self.blocks.insert(at, block.to_owned());
        if was.is_none_or(|was| type_of(&was) != type_of(block)) {
            self.kept.retain(|(cell, _), _| *cell != at);
        }
    }

    /// Whether a block may be put in that realm: it is open, and its script hears of it.
    fn lets(&self, realm: Option<u32>, block: &str) -> bool {
        realm.is_none_or(|realm| {
            self.open.contains_key(&realm) && !self.lone.contains(type_of(block))
        })
    }

    /// The stacks of a player who is there, but for what it wears.
    fn stacks_of(&self, player: u32) -> impl Iterator<Item = &Carried> {
        let here = self.players.contains(&player);
        let own = self.stacks.range((player, 0)..(player, first_worn()));
        own.map(|(_, stack)| stack).filter(move |_| here)
    }

    fn carried(&self, player: u32, slot: u32) -> Option<&Carried> {
        let here = self.players.contains(&player);
        self.stacks.get(&(player, slot)).filter(|_| here)
    }

    /// The number of the mode of a player who is there.
    fn mode_number(&self, player: u32) -> Option<u8> {
        let here = self.players.contains(&player);
        let own = self.mode_of.get(&player).copied();
        own.or_else(|| self.modes.first()).filter(|_| here)
    }

    /// The input `name` of the screen named `screen`.
    fn input(&self, screen: &str, name: &str) -> Option<&InputDef> {
        let number = self.screen_defs.number_of(screen)?;
        let (_, definition) = self.screen_defs.get(number)?;
        definition.input(name).map(|(_, input)| input)
    }

    /// Opens a screen, each of its inputs as its file has it start; refused by the server when no pack has it.
    fn open(&mut self, player: u32, screen: &str) {
        let number = self.screen_defs.number_of(screen);
        let Some((name, definition)) = number.and_then(|number| self.screen_defs.get(number))
        else {
            return;
        };
        let inputs = definition.inputs.iter().filter_map(|input| {
            let option = input.options().get(usize::from(input.start()))?;
            Some((input.name.clone(), ScriptParam::Text(option.clone())))
        });
        let shown = Shown {
            name: name.to_owned(),
            inputs: inputs.collect(),
            refused: BTreeSet::new(),
            lists: BTreeMap::new(),
        };
        self.screens.insert(player, shown);
    }

    /// The screen `screen` of `player`, if that is the one open.
    fn shown(&mut self, player: u32, screen: &str) -> Option<&mut Shown> {
        let shown = self.screens.get_mut(&player)?;
        (shown.name == screen).then_some(shown)
    }

    /// Whether the row `id` of the list `list` of a player's open screen is refused; `None` for one it does not see.
    fn row(&self, player: u32, list: &str, id: &str) -> Option<bool> {
        let source = self
            .sources
            .get(self.screens.get(&player)?.lists.get(list)?)?;
        let sees = (source.players.as_ref()).is_none_or(|players| players.contains(&player));
        source.rows.get(id).copied().filter(|_| sees)
    }

    /// Whether the input `name` of a player's open screen takes `value`: one of its options, a row the player sees, or
    /// none.
    fn takes(&self, (player, screen): (u32, &str), name: &str, value: Option<&str>) -> bool {
        self.input(screen, name)
            .is_some_and(|input| match (&input.kind, value) {
                (InputKind::Choice { options, .. }, Some(option)) => {
                    options.iter().any(|known| known == option)
                }
                (InputKind::Row { of }, Some(id)) => self.row(player, of, id).is_some(),
                (InputKind::Row { .. }, None) => true,
                (InputKind::Choice { .. }, None) => false,
            })
    }

    /// Gives an input `value`, if it takes it.
    fn set_input(&mut self, on: (u32, &str), name: &str, value: Option<&str>) -> bool {
        let known = self.takes(on, name, value);
        let Some(shown) = self.shown(on.0, on.1).filter(|_| known) else {
            return false;
        };
        match value {
            Some(value) => {
                let value = ScriptParam::Text(value.to_owned());
                shown.inputs.insert(name.to_owned(), value);
            }
            None => {
                shown.inputs.remove(name);
            }
        }
        true
    }

    /// What the server answers a player who gives an input `value`: the event the scripts hear, `None` when it is
    /// not taken.
    fn enter(&mut self, player: u32, name: &str, value: Option<&str>) -> Option<Event> {
        let shown = self.screens.get(&player)?;
        let screen = shown.name.clone();
        if let Some(value) = value {
            let option = (name.to_owned(), value.to_owned());
            let row = match self.input(&screen, name).map(|input| &input.kind) {
                Some(InputKind::Row { of }) => self.row(player, of, value),
                _ => None,
            };
            if shown.refused.contains(&option) || row == Some(true) {
                return None;
            }
        }
        let taken = self.set_input((player, &screen), name, value);
        taken.then(|| {
            Event::ScreensEntered(ScreensEnteredEvent {
                player,
                screen,
                name: name.to_owned(),
                value: value.map(|value| stored_value(&ScriptParam::Text(value.to_owned()))),
            })
        })
    }

    /// The rows chosen that are gone, or not to be seen any more, are chosen no more.
    fn see_rows(&mut self) {
        let mut gone = Vec::new();
        for (&player, shown) in &self.screens {
            for (name, value) in &shown.inputs {
                let kind = self.input(&shown.name, name).map(|input| &input.kind);
                if let (Some(InputKind::Row { of }), ScriptParam::Text(id)) = (kind, value)
                    && self.row(player, of, id).is_none()
                {
                    gone.push((player, name.clone()));
                }
            }
        }
        for (player, name) in gone {
            if let Some(shown) = self.screens.get_mut(&player) {
                shown.inputs.remove(&name);
            }
        }
    }

    /// Ends a source: what shows it is an empty list.
    fn drop_source(&mut self, source: &SourceName) {
        self.sources.remove(source);
        for shown in self.screens.values_mut() {
            shown.lists.retain(|_, shows| shows != source);
        }
        self.see_rows();
    }

    /// Makes what `command`, one of `lists`, asks for `pack`.
    fn make_rows(&mut self, pack: String, command: &Command) {
        match command {
            Command::ListsCreate(create) => {
                let source = (pack, create.source.clone());
                self.drop_source(&source);
                let players = create.players.as_ref();
                let made = Source {
                    players: players.map(|players| players.iter().copied().collect()),
                    rows: BTreeMap::new(),
                };
                self.sources.insert(source, made);
            }
            Command::ListsAllow(allow) => {
                let source = self.sources.get_mut(&(pack, allow.source.clone()));
                if let Some(players) = source.and_then(|source| source.players.as_mut()) {
                    players.insert(allow.player);
                }
            }
            Command::ListsForbid(forbid) => {
                let source = self.sources.get_mut(&(pack, forbid.source.clone()));
                if let Some(players) = source.and_then(|source| source.players.as_mut()) {
                    players.remove(&forbid.player);
                }
            }
            Command::ListsSet(set) => {
                let source = self.sources.get_mut(&(pack, set.source.clone()));
                if let (Some(source), Ok(rows)) = (source, read_rows(&set.rows)) {
                    for row in rows {
                        if let Some(ScriptParam::Text(id)) = row.get("id") {
                            let refused = matches!(row.get("refused"), Some(ScriptParam::Text(_)));
                            source.rows.insert(id.clone(), refused);
                        }
                    }
                }
            }
            Command::ListsRemove(remove) => {
                if let Some(source) = self.sources.get_mut(&(pack, remove.source.clone())) {
                    source.rows.retain(|id, _| !remove.ids.contains(id));
                }
            }
            Command::ListsDrop(drop) => self.drop_source(&(pack, drop.source.clone())),
            _ => {}
        }
        self.see_rows();
    }

    /// What the inputs of the screen `screen` hold for `player`, as an event has them.
    fn held_inputs(&self, player: u32, screen: &str) -> Option<Vec<u8>> {
        let shown = self.screens.get(&player)?;
        let some = shown.name == screen && !shown.inputs.is_empty();
        some.then(|| stored_value(&ScriptParam::Map(shown.inputs.clone())))
    }

    /// Makes what `command` asks of what this world holds.
    fn make(&mut self, script: &str, command: &Command) {
        let pack = pack_of(script).to_owned();
        match command {
            Command::ScreensOpen(open) => {
                self.open(open.player, &open.screen);
            }
            Command::ScreensClose(close) => {
                if self.shown(close.player, &close.screen).is_some() {
                    self.screens.remove(&close.player);
                }
            }
            Command::ScreensSetInput(set) => {
                let on = (set.player, set.screen.as_str());
                match set.value.as_deref().map(read_scalar) {
                    None => {
                        self.set_input(on, &set.name, None);
                    }
                    Some(Some(ScriptParam::Text(value))) => {
                        self.set_input(on, &set.name, Some(&value));
                    }
                    Some(_) => {}
                }
            }
            Command::ScreensShowList(show) => {
                let source = (pack, show.source.clone());
                let players = self.sources.get(&source).map(|source| &source.players);
                let sees = players.is_some_and(|players| {
                    (players.as_ref()).is_none_or(|players| players.contains(&show.player))
                });
                if let Some(shown) = self.shown(show.player, &show.screen).filter(|_| sees) {
                    shown.lists.insert(show.list.clone(), source);
                }
                self.see_rows();
            }
            Command::ListsCreate(_)
            | Command::ListsAllow(_)
            | Command::ListsForbid(_)
            | Command::ListsSet(_)
            | Command::ListsRemove(_)
            | Command::ListsDrop(_) => self.make_rows(pack, command),
            Command::ScreensRefuseOption(set) => {
                if let Some(shown) = self.shown(set.player, &set.screen) {
                    (shown.refused).insert((set.name.clone(), set.option.clone()));
                }
            }
            Command::ScreensAllowOption(set) => {
                if let Some(shown) = self.shown(set.player, &set.screen) {
                    (shown.refused).remove(&(set.name.clone(), set.option.clone()));
                }
            }
            Command::ModesSet(set) => {
                // Refused by the server when no pack has it.
                if let Some(mode) = self.modes.number(&set.mode) {
                    self.mode_of.insert(set.player, mode);
                }
            }
            Command::StatusesGive(give) => {
                self.statuses.insert((give.player, give.status.clone()));
            }
            Command::StatusesTake(take) => {
                self.statuses.remove(&(take.player, take.status.clone()));
            }
            Command::BlocksSet(set) => {
                let at = place(set.at);
                let there = self.blocks.get(&at);
                // Refused by the server when the cell holds something else than said.
                if self.lets(at.0, &set.block) && (set.was.is_none() || set.was.as_ref() == there) {
                    self.set(at, &set.block);
                }
            }
            Command::BlocksSetData(set) => {
                let key = (place(set.at), pack);
                match &set.value {
                    Some(value) => self.kept.insert(key, value.clone()),
                    None => self.kept.remove(&key),
                };
            }
            Command::ItemsSetData(set) => {
                if let Some(stack) = self.stacks.get_mut(&(set.player, set.slot)) {
                    match &set.value {
                        Some(value) => stack.data.insert(pack, value.clone()),
                        None => stack.data.remove(&pack),
                    };
                }
            }
            _ => {}
        }
    }
}

impl Played {
    /// Makes of what one call asked what changes this world, and says how its transaction ended:
    /// when it is not made, nothing of the call is.
    fn answer(&mut self, batch: &[Asked]) -> Vec<(String, Event)> {
        let opened = batch.iter().find_map(|one| match &one.command {
            Command::TransactionsOpen(open) => Some((&one.script, open)),
            _ => None,
        });
        let why = opened.and_then(|_| self.fails.take());
        if why.is_none() {
            for one in batch {
                self.make(&one.script, &one.command);
            }
        }
        let told = opened.map(|(script, open)| {
            let ended = TransactionsEndedEvent {
                tag: open.tag.clone(),
                done: why.is_none(),
                why,
                player: open.player,
            };
            (script.clone(), Event::TransactionsEnded(ended))
        });
        told.into_iter().collect()
    }
}

/// Puts `block` in the cell `at` and tells the scripts that what was there or is there names, as
/// the server does after the player's own deed.
fn change(
    host: &mut ScriptHost<Played>,
    world: &mut Played,
    (cell, revision): (Cell, u32),
    was: &str,
    block: &str,
) {
    let realm = world.step_in;
    world.set((realm, cell), block);
    if was == block {
        return;
    }
    let named = [was, block].map(|block| world.scripted.get(type_of(block)));
    let scripts: BTreeSet<&str> = (named.into_iter().flatten())
        .map(|scripted| scripted.script.as_str())
        .collect();
    let (x, y, z) = cell;
    let at = Pos { x, y, z, realm };
    for script in scripts {
        let event = BlocksChangedEvent {
            at,
            origin: at,
            part: 0,
            was: was.to_owned(),
            block: block.to_owned(),
            revision,
        };
        host.tell(script, Event::BlocksChanged(event));
    }
}

impl ScriptWorld for Played {
    fn turn_to(&mut self, realm: Option<u32>) -> bool {
        self.here = realm;
        realm.is_none_or(|realm| self.open.contains_key(&realm))
    }

    fn realm_name(&self) -> Option<String> {
        match self.here {
            None => Some("main".to_owned()),
            Some(realm) => self.open.get(&realm).map(|(name, _)| name.clone()),
        }
    }

    fn realm_key(&self) -> Option<String> {
        self.open.get(&self.here?)?.1.clone()
    }

    fn find_realm(&self, name: &str, key: Option<&str>) -> Option<u32> {
        let mut open = self.open.iter();
        let is_it = |(of, by): &(String, Option<String>)| of == name && by.as_deref() == key;
        open.find_map(|(&number, realm)| is_it(realm).then_some(number))
    }

    fn waiting(&self, player: u32) -> Vec<WaitingStack> {
        let here = self.players.contains(&player);
        let waiting = self.waiting.get(&player).filter(|_| here);
        waiting.cloned().unwrap_or_default()
    }

    fn realms(&self) -> Vec<String> {
        self.realms.clone()
    }

    fn open_realms(&self) -> Vec<u32> {
        self.open.keys().copied().collect()
    }

    fn creature(&self, id: u32) -> Option<Creature> {
        self.creatures
            .get(&id)
            .map(|(creature, _)| creature.clone())
    }

    fn creature_gauge(&self, id: u32, gauge: &str) -> Option<f64> {
        self.creatures.get(&id)?.1.get(gauge).copied()
    }

    fn creatures_around(
        &self,
        (x, y, z): (i32, i32, i32),
        within: u32,
        kind: Option<&str>,
        after: Option<u32>,
    ) -> Vec<Creature> {
        let is_near = |at: &Pos| {
            at.realm == self.here
                && [(at.x, x), (at.y, y), (at.z, z)]
                    .into_iter()
                    .all(|(one, other)| one.abs_diff(other) <= within)
        };
        (self.creatures.values().map(|(creature, _)| creature))
            .filter(|one| after.is_none_or(|after| one.id > after))
            .filter(|one| kind.is_none_or(|kind| one.kind == kind) && is_near(&one.at))
            .take(64)
            .cloned()
            .collect()
    }

    fn block(&self, at: (i32, i32, i32)) -> Option<String> {
        self.blocks.get(&(self.here, at)).cloned()
    }

    fn origin(&self, at: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        (self.blocks.contains_key(&(self.here, at))).then_some(at)
    }

    fn revision(&self, _: (i32, i32, i32)) -> Option<u32> {
        None
    }

    /// Those the name writes, each read for what it looks like: no registry says what it may be.
    fn properties(&self, block: &str) -> Option<ScriptParam> {
        let written = block.split_once('[').map_or("", |(_, written)| written);
        let pairs = written.trim_end_matches(']').split_terminator(',');
        let properties = pairs.map(|pair| {
            let (name, value) = pair.split_once('=')?;
            let read = match (value, value.parse()) {
                ("true" | "false", _) => ScriptParam::Bool(value == "true"),
                (_, Ok(number)) => ScriptParam::Int(number),
                _ => ScriptParam::Text(value.to_owned()),
            };
            Some((name.to_owned(), read))
        });
        Some(ScriptParam::Map(properties.collect::<Option<_>>()?))
    }

    fn position(&self, player: u32) -> Option<Pos> {
        self.players.contains(&player).then_some(Pos {
            x: 0,
            y: 0,
            z: 0,
            realm: self.gone_to.get(&player).copied(),
        })
    }

    fn held(&self, player: u32) -> Option<String> {
        let stack = self.carried(player, *self.hands.get(&player)?)?;
        Some(stack.item.clone())
    }

    fn count(&self, player: u32, item: &str) -> u32 {
        (self.stacks_of(player))
            .filter(|stack| stack.item == item && stack.data.is_empty())
            .fold(0, |sum, stack| sum.saturating_add(stack.count))
    }

    fn gauge(&self, _: u32, _: &str) -> Option<f64> {
        None
    }

    fn gauge_max(&self, _: u32, _: &str) -> Option<f64> {
        None
    }

    fn has_status(&self, player: u32, status: &str) -> bool {
        self.statuses.contains(&(player, status.to_owned()))
    }

    fn status_left(&self, _: u32, _: &str) -> Option<f64> {
        None
    }

    /// Every player looks straight at -Z.
    fn yaw(&self, player: u32) -> Option<f64> {
        self.players.contains(&player).then_some(0.0)
    }

    fn pitch(&self, player: u32) -> Option<f64> {
        self.players.contains(&player).then_some(0.0)
    }

    fn slot(&self, player: u32) -> Option<u32> {
        let here = self.players.contains(&player);
        self.hands.get(&player).copied().filter(|_| here)
    }

    fn items(&self, player: u32) -> Vec<String> {
        let named: BTreeSet<&String> = self.stacks_of(player).map(|stack| &stack.item).collect();
        named.into_iter().cloned().collect()
    }

    fn stack(&self, player: u32, slot: u32) -> Option<Stack> {
        self.carried(player, slot).map(|stack| Stack {
            item: stack.item.clone(),
            count: stack.count,
            wear: 0,
        })
    }

    fn worn(&self, player: u32) -> Vec<WornStack> {
        (self.places.range((player, 0)..=(player, u32::MAX)))
            .filter_map(|(&(_, slot), place)| {
                Some(WornStack {
                    place: place.clone(),
                    slot,
                    item: self.carried(player, slot)?.item.clone(),
                    wear: 0,
                })
            })
            .collect()
    }

    fn stack_data(&self, pack: &str, player: u32, slot: u32) -> Option<Vec<u8>> {
        self.carried(player, slot)?.data.get(pack).cloned()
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

    fn all_tables(&self, after: Option<&str>) -> Vec<String> {
        self.loot.all(after)
    }

    fn tables_in_group(&self, group: &str, after: Option<&str>) -> Vec<String> {
        self.loot.in_group(group, after)
    }

    fn table_entries(&self, table: &str, after: u32) -> Option<Vec<LootEntry>> {
        self.loot.entries(table, after)
    }

    /// In no biome: there is no land.
    fn draw_table(
        &self,
        table: &str,
        _: Option<(i32, i32, i32)>,
        tool: Option<&str>,
    ) -> Option<(Vec<LootDrawn>, u32)> {
        let content = (self.types.as_ref()?, &self.items);
        self.loot.draw(table, content, (None, None), tool)
    }

    fn improvements(&self, player: u32, slot: u32) -> Vec<Improvement> {
        let improved = self.carried(player, slot).map(|stack| &stack.improved);
        (improved.into_iter().flatten())
            .map(|(name, level)| Improvement {
                name: name.clone(),
                level: *level,
            })
            .collect()
    }

    fn ground_stack(&self, id: u32) -> Option<GroundStack> {
        let &(at, ref stack) = self.lying.get(&id)?;
        Some(GroundStack {
            id,
            at,
            item: stack.item.clone(),
            count: stack.count,
            wear: 0,
            gathered: true,
        })
    }

    fn ground_data(&self, pack: &str, id: u32) -> Option<Vec<u8>> {
        let (_, stack) = self.lying.get(&id)?;
        stack.data.get(pack).cloned()
    }

    fn block_data(&self, pack: &str, at: (i32, i32, i32)) -> Option<Vec<u8>> {
        (self.kept.get(&((self.here, at), pack.to_owned()))).cloned()
    }

    fn container_data(&self, _: &str, _: (i32, i32, i32), _: u32) -> Option<Vec<u8>> {
        None
    }

    fn container_stack(&self, _: (i32, i32, i32), _: u32) -> Option<Stack> {
        None
    }

    fn inside(&self, _: u32, _: u32) -> Vec<InnerStack> {
        Vec::new()
    }

    fn container_inside(&self, _: (i32, i32, i32), _: u32) -> Vec<InnerStack> {
        Vec::new()
    }

    fn container_count(&self, _: (i32, i32, i32), _: &str) -> Option<u32> {
        None
    }

    fn container_space(&self, _: (i32, i32, i32), _: &str) -> Option<u32> {
        None
    }

    fn container_items(&self, _: (i32, i32, i32)) -> Vec<String> {
        Vec::new()
    }

    fn hour(&self) -> f64 {
        12.0
    }

    fn day(&self) -> u32 {
        1
    }

    fn weather(&self) -> Option<String> {
        None
    }

    fn weather_left(&self) -> Option<f64> {
        None
    }

    fn mode(&self, player: u32) -> Option<String> {
        let (name, _) = self.modes.get(self.mode_number(player)?)?;
        Some(name.to_owned())
    }

    fn mode_rule(&self, player: u32, rule: &str) -> Option<bool> {
        let (_, rules) = self.modes.get(self.mode_number(player)?)?;
        ModeRule::named(rule).map(|rule| rule.holds(rules))
    }

    fn modes(&self) -> Vec<String> {
        (self.modes.iter())
            .map(|(name, _)| name.to_owned())
            .collect()
    }

    fn players(&self) -> Vec<u32> {
        self.players.iter().copied().collect()
    }

    fn screen(&self, player: u32) -> Option<String> {
        self.screens.get(&player).map(|shown| shown.name.clone())
    }

    fn screen_input(&self, player: u32, screen: &str, input: &str) -> Option<ScriptParam> {
        let shown = self.screens.get(&player)?;
        let open = shown.name == screen;
        open.then(|| shown.inputs.get(input).cloned())?
    }

    fn params(&self, script: &str, block: &str) -> Option<ScriptParam> {
        let scripted = self.scripted.get(type_of(block))?;
        (scripted.script == script).then(|| scripted.params.clone())
    }

    fn ticks(&self) -> u64 {
        self.ticks
    }

    fn tick_rate(&self) -> u32 {
        game_sim::TICK_HZ
    }
}

/// The name a script asks a command by.
fn name(command: &Command) -> &'static str {
    match command {
        Command::BlocksRefuse(_) => "blocks.refuse",
        Command::ContainersRefuse(_) => "containers.refuse",
        Command::ItemsRefuse(_) => "items.refuse",
        Command::GroundRefuse(_) => "ground.refuse",
        Command::ItemsGiveMore(_) => "items.give_more",
        Command::ItemsGiveLess(_) => "items.give_less",
        Command::CreaturesRefuse(_) => "creatures.refuse",
        Command::BlocksSet(_) => "blocks.set",
        Command::PlayersTeleport(_) => "players.teleport",
        Command::PlayersRefuse(_) => "players.refuse",
        Command::RealmsOpen(_) => "realms.open",
        Command::RealmsClose(_) => "realms.close",
        Command::HeldGive(_) => "held.give",
        Command::PlayersSend(_) => "players.send",
        Command::PlayersTell(_) => "players.tell",
        Command::ModsSend(_) => "mods.send",
        Command::TransactionsOpen(_) => "transactions.open",
        Command::ScreensOpen(_) => "screens.open",
        Command::ScreensClose(_) => "screens.close",
        Command::ScreensSetNumber(_) => "screens.set_number",
        Command::ScreensSetFlag(_) => "screens.set_flag",
        Command::ScreensSetText(_) => "screens.set_text",
        Command::ScreensSetItem(_) => "screens.set_item",
        Command::ScreensSetInput(_) => "screens.set_input",
        Command::ScreensRefuseOption(_) => "screens.refuse_option",
        Command::ScreensAllowOption(_) => "screens.allow_option",
        Command::ScreensShowList(_) => "screens.show_list",
        Command::DisplaysShow(_) => "displays.show",
        Command::DisplaysHide(_) => "displays.hide",
        Command::DisplaysSetNumber(_) => "displays.set_number",
        Command::DisplaysSetFlag(_) => "displays.set_flag",
        Command::DisplaysSetText(_) => "displays.set_text",
        Command::ListsCreate(_) => "lists.create",
        Command::ListsAllow(_) => "lists.allow",
        Command::ListsForbid(_) => "lists.forbid",
        Command::ListsSet(_) => "lists.set",
        Command::ListsRemove(_) => "lists.remove",
        Command::ListsDrop(_) => "lists.drop",
        Command::AreasProtect(_) => "areas.protect",
        Command::AreasRelease(_) => "areas.release",
        Command::ItemsGive(_) => "items.give",
        Command::ItemsTake(_) => "items.take",
        Command::ItemsTakeSlot(_) => "items.take_slot",
        Command::ItemsCraft(_) => "items.craft",
        Command::ContainersCraft(_) => "containers.craft",
        Command::GroundDrop(_) => "ground.drop",
        Command::GroundTake(_) => "ground.take",
        Command::GroundStore(_) => "ground.store",
        Command::GroundGive(_) => "ground.give",
        Command::GroundSetGathered(_) => "ground.set_gathered",
        Command::GroundEjectContainer(_) => "ground.eject_container",
        Command::GroundEjectPlayer(_) => "ground.eject_player",
        Command::ItemsSetData(_) => "items.set_data",
        Command::ContainersTakeSlot(_) => "containers.take_slot",
        Command::ContainersSetData(_) => "containers.set_data",
        Command::ItemsImprove(_) => "items.improve",
        Command::ContainersImprove(_) => "containers.improve",
        Command::ItemsMend(_) => "items.mend",
        Command::ContainersMend(_) => "containers.mend",
        Command::BlocksSetData(_) => "blocks.set_data",
        Command::BlocksSetLabel(_) => "blocks.set_label",
        Command::ItemsSetLabel(_) => "items.set_label",
        Command::ContainersSetLabel(_) => "containers.set_label",
        Command::ItemsPutInside(_) => "items.put_inside",
        Command::ItemsTakeInside(_) => "items.take_inside",
        Command::ContainersPutInside(_) => "containers.put_inside",
        Command::ContainersTakeInside(_) => "containers.take_inside",
        Command::FluidsPut(_) => "fluids.put",
        Command::FluidsTake(_) => "fluids.take",
        Command::FluidsMove(_) => "fluids.move",
        Command::ParticlesEmit(_) => "particles.emit",
        Command::SoundsPlay(_) => "sounds.play",
        Command::ModesSet(_) => "modes.set",
        Command::EmotesPlay(_) => "emotes.play",
        Command::EmotesOffer(_) => "emotes.offer",
        Command::ContainersLoad(_) => "containers.load",
        Command::ContainersGive(_) => "containers.give",
        Command::ContainersTake(_) => "containers.take",
        Command::ContainersDeposit(_) => "containers.deposit",
        Command::ContainersWithdraw(_) => "containers.withdraw",
        Command::TimeSet(_) => "time.set",
        Command::TimeSetRate(_) => "time.set_rate",
        Command::WeatherSet(_) => "weather.set",
        Command::WeatherFree(_) => "weather.free",
        Command::GaugesAdd(_) => "gauges.add",
        Command::GaugesSet(_) => "gauges.set",
        Command::StatusesGive(_) => "statuses.give",
        Command::StatusesTake(_) => "statuses.take",
        Command::HarmsDeal(_) => "harms.deal",
        Command::CreaturesSpawn(_) => "creatures.spawn",
        Command::CreaturesRemove(_) => "creatures.remove",
        Command::CreaturesHarm(_) => "creatures.harm",
        Command::CreaturesAdd(_) => "creatures.add",
        Command::CreaturesRequestDeed(_) => "creatures.request_deed",
        Command::CreaturesSetTrust(_) => "creatures.set_trust",
        Command::CreaturesGiveStatus(_) => "creatures.give_status",
        Command::CreaturesTakeStatus(_) => "creatures.take_status",
        Command::CreaturesSetData(_) => "creatures.set_data",
        Command::ProjectilesLaunch(_) => "projectiles.launch",
        Command::ProjectilesRefuse(_) => "projectiles.refuse",
    }
}

/// The scripts loaded in a runtime of their own, so that a scenario starts from nothing kept.
fn load(guest: &Guest, scripts: &[PackScript]) -> anyhow::Result<ScriptHost<Played>> {
    // Experimental modules too: a mod that uses one is still to be tested.
    let allowed: Vec<_> = script_api::experimental().collect();
    let mut host = ScriptHost::new(guest, Limits::default(), &allowed)
        .map_err(|error| anyhow!("the runtime does not start: {error}"))?;
    for script in scripts {
        host.expect_data(&script.name, script.data_version);
        if script.realms {
            host.expect_realms(&script.name);
        }
        host.load(&script.name, &script.source)
            .map_err(|error| anyhow!("{}: {error}", script.name))?;
    }
    if let Some(failure) = host.check_data().first() {
        bail!("{}: {}", failure.script, failure.why);
    }
    Ok(host)
}

/// Asks the scripts about what a player tries: the world back, or why the step failed.
fn decide(
    host: &mut ScriptHost<Played>,
    world: Played,
    event: &Event,
    refused: bool,
) -> anyhow::Result<Played> {
    let (world, answer) = host.decide(world, event);
    let world = world.context("the runtime failed")?;
    if answer.is_some() != refused {
        match answer {
            Some(by) => bail!("refused by {} ({:?}), wanted allowed", by.script, by.why),
            None => bail!("allowed, wanted refused"),
        }
    }
    Ok(world)
}

/// Items and how many of each.
type Counts = Vec<(String, u32)>;

fn stacks(counts: Counts) -> Vec<Stack> {
    let stacks = counts.into_iter().map(|(item, count)| Stack {
        item,
        count,
        wear: 0,
    });
    stacks.collect()
}

/// Has the scripts change what `event` gives, and compares: what it gives then, and what they add that carries
/// something, whatever that is.
fn given(
    host: &mut ScriptHost<Played>,
    world: Played,
    items: &ItemRegistry,
    event: Event,
    (wanted, carried): (Counts, Counts),
) -> anyhow::Result<Played> {
    let size = |item: &str| Some(u32::from(items.get(items.id_of(item)?)?.max_stack));
    let mut added: BTreeMap<String, u32> = BTreeMap::new();
    let (world, given) = host.change_gives(world, event, size, |_, more, _| {
        *added.entry(more.item.clone()).or_default() += more.count;
        true
    });
    let world = world.context("the runtime failed")?;
    let given: BTreeMap<_, _> = given.into_iter().map(|of| (of.item, of.count)).collect();
    let wanted: BTreeMap<_, _> = wanted.into_iter().collect();
    if given != wanted {
        bail!("gives {given:?}, wanted {wanted:?}");
    }
    let carried: BTreeMap<_, _> = carried.into_iter().collect();
    if added != carried {
        bail!("gives {added:?} with data or a tooltip, wanted {carried:?}");
    }
    Ok(world)
}

/// Runs the scripts until they heard everything, and adds what they asked to `asked`.
#[expect(clippy::print_stdout, reason = "the report is this tool's output")]
fn settle(
    host: &mut ScriptHost<Played>,
    mut world: Played,
    asked: &mut Vec<String>,
) -> anyhow::Result<Played> {
    for _ in 0..MAX_TICKS {
        world.ticks += world.lag;
        let (back, tick) = host.run_each(world, |mut world, batch| {
            let told = world.answer(&batch);
            asked.extend(batch.iter().map(|one| name(&one.command).to_owned()));
            (world, told)
        });
        world = back.context("the runtime failed")?;
        for (script, line) in &tick.lines {
            println!("    {script}: {line}");
        }
        if let Some(failure) = tick.failures.first() {
            bail!("{}: {}", failure.script, failure.why);
        }
        if tick.waiting == 0 {
            return Ok(world);
        }
    }
    bail!("the scripts had not heard everything after {MAX_TICKS} ticks")
}

fn play(
    guest: &Guest,
    (registry, pack): (&BlockRegistry, &game_server::PackWorldgen),
    steps: Vec<Step>,
) -> anyhow::Result<()> {
    let mut host = load(guest, &pack.content.scripts)?;
    let mut world = Played {
        scripted: pack.rules.scripted.clone(),
        items: pack.content.items.clone(),
        loot: LootTables::of_packs(registry, pack),
        types: Some(registry.clone()),
        modes: pack.content.modes.clone(),
        screen_defs: pack.content.screens.defs.clone(),
        realms: (pack.content.realms.iter())
            .map(|(name, _)| name.to_owned())
            .collect(),
        lone: (pack.rules.scripted.iter())
            .filter(|(_, block)| !host.knows_realms(&block.script))
            .map(|(name, _)| name.clone())
            .collect(),
        ..Played::default()
    };
    let mut asked = Vec::new();
    // A new world's data is upgraded from nothing before anything happens in it.
    world = settle(&mut host, world, &mut asked)?;
    for (number, step) in (1..).zip(steps) {
        let realm = world.step_in;
        let at = |(x, y, z): (i32, i32, i32)| Pos { x, y, z, realm };
        match step {
            Step::Joined(player) => {
                world.players.insert(player);
                host.push(Event::PlayersJoined(PlayersJoinedEvent { player }));
            }
            Step::Opens {
                realm,
                name,
                key,
                made,
            } => {
                if realm == 0 {
                    bail!("step {number}: 0 is the main realm, which is open");
                }
                world.open.insert(realm, (name.clone(), key.clone()));
                host.push(Event::RealmsOpened(RealmsOpenedEvent {
                    realm: name,
                    key,
                    number: realm,
                    made,
                }));
            }
            Step::Empties(realm) => {
                let (name, key) = (world.open.get(&realm).cloned())
                    .with_context(|| format!("step {number}: the realm {realm} is not open"))?;
                host.push(Event::RealmsEmptied(RealmsEmptiedEvent {
                    realm: name,
                    key,
                    number: realm,
                }));
            }
            Step::Finishes(realm) => {
                let (name, key) = (world.open.remove(&realm))
                    .with_context(|| format!("step {number}: the realm {realm} is not open"))?;
                host.push(Event::RealmsEnded(RealmsEndedEvent {
                    realm: name,
                    key,
                    number: realm,
                }));
            }
            Step::Going {
                player,
                to,
                key,
                refused,
            } => {
                world.players.insert(player);
                let event = Event::PlayersGoing(PlayersGoingEvent { player, to, key });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Waits {
                player,
                realm,
                item,
                count,
            } => {
                world.players.insert(player);
                let waiting = world.waiting.entry(player).or_default();
                waiting.push(WaitingStack {
                    slot: waiting.last().map_or(1, |last| last.slot + 1),
                    item,
                    count,
                    wear: 0,
                    realm: realm.clone(),
                    left: 3600.0,
                    returns: false,
                });
                host.push(Event::HeldAdded(HeldAddedEvent { player, realm }));
            }
            Step::Takes(player) | Step::Expires(player) => {
                let waiting = world.waiting.get_mut(&player);
                let first = waiting.filter(|waiting| !waiting.is_empty());
                let gone = first.map(|waiting| waiting.remove(0));
                let gone = gone.with_context(|| {
                    format!("step {number}: nothing waits for the player {player}")
                })?;
                let WaitingStack {
                    realm, item, count, ..
                } = gone;
                host.push(if matches!(step, Step::Takes(_)) {
                    Event::HeldTaken(HeldTakenEvent {
                        player,
                        realm,
                        item,
                        count,
                    })
                } else {
                    Event::HeldExpired(HeldExpiredEvent {
                        player,
                        realm,
                        item,
                        count,
                    })
                });
            }
            Step::In(realm) => {
                if realm != 0 && !world.open.contains_key(&realm) {
                    bail!("step {number}: the realm {realm} is not open");
                }
                world.step_in = told(realm);
                continue;
            }
            Step::Goes { player, to } => {
                if to != 0 && !world.open.contains_key(&to) {
                    bail!("step {number}: the realm {to} is not open");
                }
                world.players.insert(player);
                let from = world.gone_to.remove(&player);
                world.gone_to.extend(told(to).map(|to| (player, to)));
                host.push(Event::PlayersRealmChanged(PlayersRealmChangedEvent {
                    player,
                    from,
                    to: told(to),
                }));
            }
            Step::Left(player) => {
                world.players.remove(&player);
                world.gone_to.remove(&player);
                world.screens.remove(&player);
                world.statuses.retain(|(held_by, _)| *held_by != player);
                host.push(Event::PlayersLeft(PlayersLeftEvent { player }));
            }
            Step::Broken {
                player,
                at: cell,
                block,
            } => {
                world.players.insert(player);
                let at = at(cell);
                host.push(Event::BlocksBroken(BlocksBrokenEvent {
                    player,
                    at,
                    origin: at,
                    part: 0,
                    was: block.clone(),
                    block: block.clone(),
                    revision: number,
                }));
                change(&mut host, &mut world, (cell, number), &block, EMPTY);
            }
            Step::Placed {
                player,
                at: cell,
                block,
                was,
            } => {
                world.players.insert(player);
                let at = at(cell);
                let was = was.unwrap_or_else(|| EMPTY.to_owned());
                host.push(Event::BlocksPlaced(BlocksPlacedEvent {
                    player,
                    at,
                    origin: at,
                    part: 0,
                    was: was.clone(),
                    block: block.clone(),
                    revision: number,
                }));
                change(&mut host, &mut world, (cell, number), &was, &block);
            }
            Step::Used {
                player,
                at: cell,
                block,
                was,
            } => {
                world.players.insert(player);
                let at = at(cell);
                let was = was.unwrap_or_else(|| block.clone());
                host.push(Event::BlocksUsed(BlocksUsedEvent {
                    player,
                    at,
                    origin: at,
                    part: 0,
                    was: was.clone(),
                    block: block.clone(),
                    revision: number,
                }));
                change(&mut host, &mut world, (cell, number), &was, &block);
            }
            Step::Breaking {
                player,
                at: cell,
                block,
                refused,
            } => {
                world.players.insert(player);
                let at = at(cell);
                let event = Event::BlocksBreaking(BlocksBreakingEvent { player, at, block });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Placing {
                player,
                at: cell,
                block,
                refused,
            } => {
                world.players.insert(player);
                let at = at(cell);
                // Of which the scripts are not asked.
                if !world.lets(realm, &block) {
                    if !refused {
                        bail!(
                            "step {number}: refused, the script of {block} knows the main realm alone"
                        );
                    }
                    continue;
                }
                let event = Event::BlocksPlacing(BlocksPlacingEvent { player, at, block });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Using {
                player,
                at: cell,
                block,
                refused,
            } => {
                world.players.insert(player);
                let at = at(cell);
                let event = Event::BlocksUsing(BlocksUsingEvent { player, at, block });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Putting {
                player,
                at: cell,
                item,
                count,
                slot,
                refused,
            } => {
                world.players.insert(player);
                let event = Event::ContainersPutting(ContainersPuttingEvent {
                    player,
                    at: at(cell),
                    item,
                    count,
                    slot,
                });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Taking {
                player,
                at: cell,
                item,
                count,
                slot,
                refused,
            } => {
                world.players.insert(player);
                let event = Event::ContainersTaking(ContainersTakingEvent {
                    player,
                    at: at(cell),
                    item,
                    count,
                    slot,
                });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Wearing {
                player,
                item,
                place,
                slot,
                from_slot,
                refused,
            } => {
                world.players.insert(player);
                let event = Event::ItemsWearing(ItemsWearingEvent {
                    player,
                    item,
                    place,
                    slot,
                    from_slot,
                });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::TakingOff {
                player,
                item,
                place,
                slot,
                refused,
            } => {
                world.players.insert(player);
                let event = Event::ItemsTakingOff(ItemsTakingOffEvent {
                    player,
                    item,
                    place,
                    slot,
                });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Crafting {
                player,
                recipe,
                times,
                refused,
            } => {
                world.players.insert(player);
                let event = Event::ItemsCrafting(ItemsCraftingEvent {
                    player,
                    recipe,
                    times,
                });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Throwing {
                player,
                item,
                count,
                from_slot,
                refused,
            } => {
                world.players.insert(player);
                let event = Event::GroundThrowing(GroundThrowingEvent {
                    player,
                    from_slot,
                    item,
                    count,
                });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Drawing {
                player,
                item,
                refused,
            } => {
                world.players.insert(player);
                let event = Event::ItemsDrawing(ItemsDrawingEvent { player, item });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Releasing {
                player,
                item,
                power,
                throws,
                from_slot,
                refused,
            } => {
                world.players.insert(player);
                let event = Event::ItemsReleasing(ItemsReleasingEvent {
                    player,
                    item,
                    power,
                    throws,
                    from_slot,
                });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Striking {
                projectile,
                at: cell,
                item,
                by,
                player,
                creature,
                refused,
            } => {
                world.players.extend(by.into_iter().chain(player));
                let event = Event::ProjectilesStriking(ProjectilesStrikingEvent {
                    projectile,
                    item,
                    by,
                    at: at(cell),
                    player,
                    creature,
                });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::PickingUp {
                player,
                at: cell,
                item,
                count,
                id,
                refused,
            } => {
                world.players.insert(player);
                let event = Event::GroundPickingUp(GroundPickingUpEvent {
                    player,
                    id,
                    at: at(cell),
                    item,
                    count,
                });
                world = decide(&mut host, world, &event, refused)
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Worn {
                player,
                item,
                place,
                slot,
                from_slot,
            } => {
                world.players.insert(player);
                let lain = from_slot.and_then(|from| world.stacks.remove(&(player, from)));
                let Carried { data, improved, .. } = lain.unwrap_or_default();
                let stack = Carried {
                    item: item.clone(),
                    count: 1,
                    data,
                    improved,
                };
                world.stacks.insert((player, slot), stack);
                world.places.insert((player, slot), place.clone());
                host.push(Event::ItemsWorn(ItemsWornEvent {
                    player,
                    item,
                    place,
                    slot,
                }));
            }
            Step::TakenOff {
                player,
                slot,
                to_slot,
            } => {
                let stack = world.stacks.remove(&(player, slot));
                let place = world.places.remove(&(player, slot));
                let Some((stack, place)) = stack.zip(place) else {
                    bail!("step {number}: player {player} wears nothing in the slot {slot}");
                };
                let item = stack.item.clone();
                if let Some(to) = to_slot {
                    world.stacks.insert((player, to), stack);
                }
                host.push(Event::ItemsTakenOff(ItemsTakenOffEvent {
                    player,
                    item,
                    place,
                    slot,
                }));
            }
            Step::Holds {
                player,
                slot,
                item,
                count,
                mut improved,
            } => {
                world.players.insert(player);
                world.hands.insert(player, slot);
                world.stacks.remove(&(player, slot));
                if !item.is_empty() {
                    improved.sort();
                    let stack = Carried {
                        item,
                        count,
                        data: BTreeMap::new(),
                        improved,
                    };
                    world.stacks.insert((player, slot), stack);
                }
            }
            Step::Hands { player, to } => {
                world.players.extend([player, to]);
                let slot = world.hands.get(&player).copied();
                let given = slot.and_then(|slot| world.stacks.remove(&(player, slot)));
                let (Some(slot), Some(given)) = (slot, given) else {
                    bail!("step {number}: player {player} holds nothing");
                };
                world.hands.insert(to, slot);
                world.stacks.insert((to, slot), given);
            }
            Step::Typed {
                player,
                name,
                args,
                admin,
            } => {
                world.players.insert(player);
                let commands = host.commands();
                let (script, _) = (commands.iter())
                    .find(|(_, added)| *added == name)
                    .with_context(|| format!("step {number}: no script adds /{name}"))?;
                let typed = CommandsTypedEvent {
                    player,
                    name,
                    args,
                    admin,
                };
                host.tell(script, Event::CommandsTyped(typed));
            }
            Step::Pressed {
                player,
                screen,
                action,
            } => {
                world.players.insert(player);
                let inputs = world.held_inputs(player, &screen);
                host.push(Event::ScreensPressed(ScreensPressedEvent {
                    player,
                    screen,
                    action,
                    inputs,
                }));
            }
            Step::Entered {
                player,
                name,
                value,
                refused,
            } => {
                let given = Some(value.as_str()).filter(|value| !value.is_empty());
                let heard = world.enter(player, &name, given);
                if heard.is_none() != refused {
                    let was = if refused { "taken" } else { "refused" };
                    bail!("step {number}: {value:?} is {was} by the input {name}");
                }
                if let Some(event) = heard {
                    host.push(event);
                }
            }
            Step::Closed { player, screen } => {
                world.screens.remove(&player);
                host.push(Event::ScreensClosed(ScreensClosedEvent { player, screen }));
            }
            Step::Released {
                player,
                item,
                power,
            } => {
                world.players.insert(player);
                host.push(Event::ItemsReleased(ItemsReleasedEvent {
                    player,
                    item,
                    power,
                }));
            }
            Step::Met {
                projectile,
                at: cell,
                item,
                by,
                block,
                player,
                creature,
                ends,
                stack,
            } => {
                world.players.extend(by.into_iter().chain(player));
                host.push(Event::ProjectilesMet(ProjectilesMetEvent {
                    projectile,
                    item,
                    by,
                    at: at(cell),
                    block: block.map(at),
                    player,
                    creature,
                    ends,
                    stack,
                }));
            }
            Step::Emoted { player, emote } => {
                world.players.insert(player);
                host.push(Event::EmotesAsked(EmotesAskedEvent { player, emote }));
            }
            Step::Reached {
                player,
                gauge,
                value,
            } => {
                world.players.insert(player);
                host.push(Event::GaugesReached(GaugesReachedEvent {
                    player,
                    gauge,
                    value,
                }));
            }
            Step::Started { player, status } => {
                world.players.insert(player);
                world.statuses.insert((player, status.clone()));
                host.push(Event::StatusesStarted(StatusesStartedEvent {
                    player,
                    status,
                }));
            }
            Step::Ended {
                player,
                status,
                why,
            } => {
                world.players.insert(player);
                world.statuses.remove(&(player, status.clone()));
                host.push(Event::StatusesEnded(StatusesEndedEvent {
                    player,
                    status,
                    why,
                }));
            }
            Step::Dealt {
                player,
                harm,
                amount,
                source,
                by,
                item,
            } => {
                world.players.insert(player);
                host.push(Event::HarmsDealt(HarmsDealtEvent {
                    player,
                    harm,
                    amount,
                    source,
                    by,
                    item,
                }));
            }
            Step::Died { player, harm, by } => {
                world.players.insert(player);
                host.push(Event::HarmsDied(HarmsDiedEvent { player, harm, by }));
            }
            Step::Respawned(player) => {
                world.players.insert(player);
                host.push(Event::HarmsRespawned(HarmsRespawnedEvent { player }));
            }
            Step::Crafted {
                player,
                recipe,
                times,
            } => {
                world.players.insert(player);
                host.push(Event::ItemsCrafted(ItemsCraftedEvent {
                    player,
                    recipe,
                    times,
                }));
            }
            Step::Improved {
                player,
                slot,
                item,
                improvement,
                level,
                was,
            } => {
                world.players.insert(player);
                host.push(Event::ItemsImproved(ItemsImprovedEvent {
                    player: Some(player),
                    at: None,
                    slot,
                    item,
                    improvement,
                    level,
                    was,
                }));
            }
            Step::Mended {
                player,
                slot,
                item,
                uses,
            } => {
                world.players.insert(player);
                host.push(Event::ItemsMended(ItemsMendedEvent {
                    player: Some(player),
                    at: None,
                    slot,
                    item,
                    uses,
                }));
            }
            Step::Gives {
                player,
                at: cell,
                block,
                way,
                tool,
                gives,
                wanted,
                carried,
            } => {
                let known = Way::ALL.into_iter().filter(|&known| known != Way::Hunted);
                if !known.map(Way::name).any(|known| known == way) {
                    bail!("step {number}: no block goes `{way}`");
                }
                world.players.extend(player);
                let event = Event::ItemsBlockGives(ItemsBlockGivesEvent {
                    player,
                    at: at(cell),
                    block,
                    way,
                    tool,
                    gives: stacks(gives),
                });
                let items = &pack.content.items;
                world = given(&mut host, world, items, event, (wanted, carried))
                    .with_context(|| format!("step {number}"))?;
            }
            Step::Creature {
                id,
                kind,
                at: cell,
                gauges,
            } => {
                let at = at(cell);
                let one = Creature {
                    id,
                    kind: kind.clone(),
                    at,
                };
                if world.creatures.insert(id, (one, gauges)).is_none() {
                    host.push(Event::CreaturesCame(CreaturesCameEvent {
                        id,
                        kind,
                        at,
                        how: "wild".to_owned(),
                        was: None,
                    }));
                }
            }
            Step::Harmed {
                id,
                harm,
                by,
                by_creature,
            } => {
                world.players.extend(by);
                let Some((one, _)) = world.creatures.get(&id) else {
                    bail!("step {number}: no creature {id} is there");
                };
                host.push(Event::CreaturesHarmed(CreaturesHarmedEvent {
                    id,
                    kind: one.kind.clone(),
                    at: one.at,
                    harm,
                    by,
                    by_creature,
                }));
            }
            Step::Dies {
                id,
                kind,
                at: cell,
                by,
                item,
                by_creature,
                gives,
                wanted,
                carried,
            } => {
                world.players.extend(by);
                let event = Event::ItemsCreatureGives(ItemsCreatureGivesEvent {
                    id,
                    kind: kind.clone(),
                    at: at(cell),
                    by,
                    item: item.clone(),
                    by_creature,
                    gives: stacks(gives),
                });
                let items = &pack.content.items;
                world = given(&mut host, world, items, event, (wanted, carried))
                    .with_context(|| format!("step {number}"))?;
                world.creatures.remove(&id);
                host.push(Event::CreaturesDied(CreaturesDiedEvent {
                    id,
                    kind,
                    at: at(cell),
                    by,
                    item,
                    by_creature,
                }));
            }
            Step::Threw {
                player,
                at: cell,
                item,
                count,
                id,
                from_slot,
            } => {
                world.players.insert(player);
                let left = from_slot.and_then(|from| world.stacks.remove(&(player, from)));
                let Carried { data, improved, .. } = left.unwrap_or_default();
                let stack = Carried {
                    item: item.clone(),
                    count,
                    data,
                    improved,
                };
                world.lying.insert(id, (at(cell), stack));
                host.push(Event::GroundThrown(GroundThrownEvent {
                    player,
                    id,
                    at: at(cell),
                    item,
                    count,
                }));
            }
            Step::PickedUp {
                player,
                at: cell,
                item,
                count,
                id,
                source,
            } => {
                world.players.insert(player);
                world.lying.remove(&id);
                host.push(Event::GroundPickedUp(GroundPickedUpEvent {
                    player,
                    id,
                    at: at(cell),
                    item,
                    count,
                    source: source.map(|source| source.name().to_owned()),
                }));
            }
            Step::Mode { player, mode } => {
                world.players.insert(player);
                let to = (world.modes.number(&mode))
                    .with_context(|| format!("step {number}: no pack has the mode {mode}"))?;
                let was = world.mode(player);
                world.mode_of.insert(player, to);
                host.push(Event::ModesChanged(ModesChangedEvent { player, was, mode }));
            }
            Step::Wait(seconds) => {
                world.ticks += u64::from(seconds) * u64::from(game_sim::TICK_HZ);
            }
            Step::Fails(why) => {
                world.fails = Some(why);
                continue;
            }
            Step::Lag(seconds) => {
                world.lag = u64::from(seconds) * u64::from(game_sim::TICK_HZ);
                continue;
            }
            Step::Asks(wanted) => {
                if asked != wanted {
                    bail!("step {number}: asked {asked:?}, wanted {wanted:?}");
                }
                asked.clear();
                continue;
            }
        }
        world = settle(&mut host, world, &mut asked).with_context(|| format!("step {number}"))?;
    }
    Ok(())
}

/// The scenarios of `dir`, by name.
fn scenarios(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| dir.display().to_string())? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "ron") {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

#[expect(clippy::print_stdout, reason = "the report is this tool's output")]
fn main() -> anyhow::Result<()> {
    let mut id = None;
    let mut content_dir = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--content" {
            content_dir = Some(PathBuf::from(
                args.next().context("--content needs a folder")?,
            ));
        } else if id.is_none() {
            id = Some(arg);
        } else {
            bail!("one mod only (usage: <id> [--content DIR])");
        }
    }
    let id = id.context("which mod? (usage: <id> [--content DIR])")?;
    let content_dir = content_dir
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content"));

    let choice = PackChoice {
        game: None,
        add_ons: BTreeSet::from([id.clone()]),
    };
    let (registry, pack) = game_server::load_content(&content_dir, &choice)
        .with_context(|| format!("loading the content in {}", content_dir.display()))?;
    if !pack.packs.ids.contains(&id) {
        bail!("no pack `{id}` in {}", content_dir.display());
    }
    let guest = Guest::compile().map_err(|error| anyhow!("the guest: {error}"))?;
    let host = load(&guest, &pack.content.scripts)?;
    for script in &pack.content.scripts {
        println!("{}: loaded", script.name);
    }
    for (script, command) in host.commands() {
        println!("{script}: adds /{command}");
    }
    for (block, scripted) in &pack.rules.scripted {
        if !(pack.content.scripts.iter()).any(|script| script.name == scripted.script) {
            bail!("{block} names {}, which no pack has", scripted.script);
        }
    }

    let mut failed = 0_usize;
    let found = scenarios(&content_dir.join(&id).join("tests"))?;
    for path in &found {
        let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
        let played = ron::from_str::<Vec<Step>>(&text)
            .map_err(anyhow::Error::from)
            .and_then(|steps| play(&guest, (&registry, &pack), steps));
        match played {
            Ok(()) => println!("{}: passed", path.display()),
            Err(error) => {
                failed += 1;
                println!("{}: {error:#}", path.display());
            }
        }
    }
    if failed > 0 {
        bail!("{failed} of {} scenarios failed", found.len());
    }
    println!("{id}: {} scenarios passed", found.len());
    Ok(())
}
