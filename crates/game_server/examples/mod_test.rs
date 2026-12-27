//! `cargo run -p game_server --example mod_test -- <pack id> [--content DIR]` (what
//! `cargo xtask mod-test` runs, ADR 0050): a mod's content and scripts loaded as the server
//! loads them, without a world; what each script adds; then the scenarios of `<pack>/tests/`.
//!
//! A scenario is a RON list of what happens (`Joined`, `Left`, `Broken`, `Placed`, `Used`,
//! `Typed`, `Pressed`, `Closed`, `Emoted`, `Reached`, `Started`, `Ended`, `Dealt`, `Died`,
//! `Respawned`, `Wait` in seconds), of what a player tries (`Breaking`, `Placing`, `Using`, each
//! with whether it is `refused`) and of `Asks`: what the scripts asked since the last one, by
//! name, in order. The world it plays in is empty: no block is read, a player holds nothing and
//! has no gauge; a block an event names has one cell, and the step's number is its chunk's; a
//! status is held from when a script gives it until one takes it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow, bail};
use game_content::blocks::{PackChoice, ScriptParam, ScriptedBlock};
use game_content::script_api;
use game_content::scripts::PackScript;
use game_script::{
    BlocksBreakingEvent, BlocksBrokenEvent, BlocksPlacedEvent, BlocksPlacingEvent, BlocksUsedEvent,
    BlocksUsingEvent, Command, CommandsTypedEvent, EmotesAskedEvent, Event, GaugesReachedEvent,
    Guest, HarmsDealtEvent, HarmsDiedEvent, HarmsRespawnedEvent, InnerStack, Limits,
    PlayersJoinedEvent, PlayersLeftEvent, Pos, ScreensClosedEvent, ScreensPressedEvent, ScriptHost,
    ScriptWorld, Stack, StatusesEndedEvent, StatusesStartedEvent,
};
use serde::Deserialize;

/// The most ticks one step may take to be heard.
const MAX_TICKS: usize = 100;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum Step {
    Joined(u32),
    Left(u32),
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
    Typed {
        player: u32,
        name: String,
        #[serde(default)]
        args: String,
        #[serde(default)]
        admin: bool,
    },
    Pressed {
        player: u32,
        screen: String,
        action: String,
    },
    Closed {
        player: u32,
        screen: String,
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
    },
    Died {
        player: u32,
        #[serde(default)]
        harm: Option<String>,
    },
    Respawned(u32),
    Wait(u32),
    Asks(Vec<String>),
}

/// The world a scenario plays in.
#[derive(Default)]
struct Played {
    players: BTreeSet<u32>,
    screens: BTreeMap<u32, String>,
    statuses: BTreeSet<(u32, String)>,
    ticks: u64,
    scripted: BTreeMap<String, ScriptedBlock>,
}

impl ScriptWorld for Played {
    fn block(&self, _: (i32, i32, i32)) -> Option<String> {
        None
    }

    fn origin(&self, _: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        None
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

    fn position(&self, player: u32) -> Option<(i32, i32, i32)> {
        self.players.contains(&player).then_some((0, 0, 0))
    }

    fn held(&self, _: u32) -> Option<String> {
        None
    }

    fn count(&self, _: u32, _: &str) -> u32 {
        0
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

    fn yaw(&self, _: u32) -> Option<f64> {
        None
    }

    fn pitch(&self, _: u32) -> Option<f64> {
        None
    }

    fn slot(&self, _: u32) -> Option<u32> {
        None
    }

    fn items(&self, _: u32) -> Vec<String> {
        Vec::new()
    }

    fn stack(&self, _: u32, _: u32) -> Option<Stack> {
        None
    }

    fn stack_data(&self, _: &str, _: u32, _: u32) -> Option<Vec<u8>> {
        None
    }

    fn block_data(&self, _: &str, _: (i32, i32, i32)) -> Option<Vec<u8>> {
        None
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

    fn players(&self) -> Vec<u32> {
        self.players.iter().copied().collect()
    }

    fn screen(&self, player: u32) -> Option<String> {
        self.screens.get(&player).cloned()
    }

    fn params(&self, script: &str, block: &str) -> Option<ScriptParam> {
        let block = block.split_once('[').map_or(block, |(name, _)| name);
        let scripted = self.scripted.get(block)?;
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
        Command::BlocksSet(_) => "blocks.set",
        Command::PlayersTeleport(_) => "players.teleport",
        Command::PlayersTell(_) => "players.tell",
        Command::ModsSend(_) => "mods.send",
        Command::TransactionsOpen(_) => "transactions.open",
        Command::ScreensOpen(_) => "screens.open",
        Command::ScreensClose(_) => "screens.close",
        Command::ScreensSetNumber(_) => "screens.set_number",
        Command::ScreensSetFlag(_) => "screens.set_flag",
        Command::ScreensSetText(_) => "screens.set_text",
        Command::ScreensSetItem(_) => "screens.set_item",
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
        Command::GroundEjectContainer(_) => "ground.eject_container",
        Command::GroundEjectPlayer(_) => "ground.eject_player",
        Command::ItemsSetData(_) => "items.set_data",
        Command::ContainersTakeSlot(_) => "containers.take_slot",
        Command::ContainersSetData(_) => "containers.set_data",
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
        Command::WeatherFree => "weather.free",
        Command::GaugesAdd(_) => "gauges.add",
        Command::GaugesSet(_) => "gauges.set",
        Command::StatusesGive(_) => "statuses.give",
        Command::StatusesTake(_) => "statuses.take",
        Command::HarmsDeal(_) => "harms.deal",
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

/// Runs the scripts until they heard everything, and adds what they asked to `asked`.
#[expect(clippy::print_stdout, reason = "the report is this tool's output")]
fn settle(
    host: &mut ScriptHost<Played>,
    mut world: Played,
    asked: &mut Vec<String>,
) -> anyhow::Result<Played> {
    for _ in 0..MAX_TICKS {
        let (back, tick) = host.run(world);
        world = back.context("the runtime failed")?;
        for (script, line) in &tick.lines {
            println!("    {script}: {line}");
        }
        if let Some(failure) = tick.failures.first() {
            bail!("{}: {}", failure.script, failure.why);
        }
        for one in &tick.commands {
            match &one.command {
                Command::ScreensOpen(open) => {
                    world.screens.insert(open.player, open.screen.clone());
                }
                Command::ScreensClose(close) => {
                    world.screens.remove(&close.player);
                }
                Command::StatusesGive(give) => {
                    world.statuses.insert((give.player, give.status.clone()));
                }
                Command::StatusesTake(take) => {
                    world.statuses.remove(&(take.player, take.status.clone()));
                }
                _ => {}
            }
            asked.push(name(&one.command).to_owned());
        }
        if tick.waiting == 0 {
            return Ok(world);
        }
    }
    bail!("the scripts had not heard everything after {MAX_TICKS} ticks")
}

fn play(
    guest: &Guest,
    scripts: &[PackScript],
    scripted: &BTreeMap<String, ScriptedBlock>,
    steps: Vec<Step>,
) -> anyhow::Result<()> {
    let mut host = load(guest, scripts)?;
    let mut world = Played {
        scripted: scripted.clone(),
        ..Played::default()
    };
    let mut asked = Vec::new();
    // A new world's data is upgraded from nothing before anything happens in it.
    world = settle(&mut host, world, &mut asked)?;
    for (number, step) in (1..).zip(steps) {
        let at = |(x, y, z): (i32, i32, i32)| Pos { x, y, z };
        match step {
            Step::Joined(player) => {
                world.players.insert(player);
                host.push(Event::PlayersJoined(PlayersJoinedEvent { player }));
            }
            Step::Left(player) => {
                world.players.remove(&player);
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
                    block,
                    revision: number,
                }));
            }
            Step::Placed {
                player,
                at: cell,
                block,
                was,
            } => {
                world.players.insert(player);
                let at = at(cell);
                host.push(Event::BlocksPlaced(BlocksPlacedEvent {
                    player,
                    at,
                    origin: at,
                    part: 0,
                    was: was.unwrap_or_else(|| "mossholm:air".to_owned()),
                    block,
                    revision: number,
                }));
            }
            Step::Used {
                player,
                at: cell,
                block,
                was,
            } => {
                world.players.insert(player);
                let at = at(cell);
                host.push(Event::BlocksUsed(BlocksUsedEvent {
                    player,
                    at,
                    origin: at,
                    part: 0,
                    was: was.unwrap_or_else(|| block.clone()),
                    block,
                    revision: number,
                }));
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
                host.push(Event::ScreensPressed(ScreensPressedEvent {
                    player,
                    screen,
                    action,
                }));
            }
            Step::Closed { player, screen } => {
                world.screens.remove(&player);
                host.push(Event::ScreensClosed(ScreensClosedEvent { player, screen }));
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
            } => {
                world.players.insert(player);
                host.push(Event::HarmsDealt(HarmsDealtEvent {
                    player,
                    harm,
                    amount,
                    source,
                }));
            }
            Step::Died { player, harm } => {
                world.players.insert(player);
                host.push(Event::HarmsDied(HarmsDiedEvent { player, harm }));
            }
            Step::Respawned(player) => {
                world.players.insert(player);
                host.push(Event::HarmsRespawned(HarmsRespawnedEvent { player }));
            }
            Step::Wait(seconds) => {
                world.ticks += u64::from(seconds) * u64::from(game_sim::TICK_HZ);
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
    let (_, pack) = game_server::load_content(&content_dir, &choice)
        .with_context(|| format!("loading the content in {}", content_dir.display()))?;
    if !pack.packs.ids.contains(&id) {
        bail!("no pack `{id}` in {}", content_dir.display());
    }
    let guest = Guest::compile().map_err(|error| anyhow!("the guest: {error}"))?;
    let host = load(&guest, &pack.scripts)?;
    for script in &pack.scripts {
        println!("{}: loaded", script.name);
    }
    for (script, command) in host.commands() {
        println!("{script}: adds /{command}");
    }
    for (block, scripted) in &pack.rules.scripted {
        if !(pack.scripts.iter()).any(|script| script.name == scripted.script) {
            bail!("{block} names {}, which no pack has", scripted.script);
        }
    }

    let mut failed = 0_usize;
    let found = scenarios(&content_dir.join(&id).join("tests"))?;
    for path in &found {
        let text = std::fs::read_to_string(path).with_context(|| path.display().to_string())?;
        let played = ron::from_str::<Vec<Step>>(&text)
            .map_err(anyhow::Error::from)
            .and_then(|steps| play(&guest, &pack.scripts, &pack.rules.scripted, steps));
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
