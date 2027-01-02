//! The mods' scripts of a server (ADR 0050, `docs/specs/scripting.md`): loaded at start-up from
//! the packs, told what happens between the players' edits and what follows from them, their
//! commands judged and made ([`run`]). What a pack keeps is read with the world and saved with
//! the tick that changed it.
//!
//! Nothing here exists when no pack has a script.

mod block_data;
mod commands;
mod containers;
mod creatures;
mod flights;
mod hear;
mod items;
mod judge;
pub mod known;
mod lists;
mod loading;
mod log;
mod reload;
mod run;
mod screens;
mod sky;
mod tell;
#[cfg(test)]
mod tests;
mod typed;
mod world;

pub use game_content::scripts::PackScript;
pub(crate) use game_script::CommandsTypedEvent;
pub use reload::watch_scripts;
pub(crate) use reload::{Modding, Unable};

use crate::realm::{Main, MainMut, MainState as _, RealmBlocks};
use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex};

use bevy::log::{error, info, warn};
use bevy::prelude::*;
use game_content::blocks::ScriptParam;
use game_content::script_api;
use game_persistence::{ModEntry, ModSpace};
use game_protocol::PlayerId;
use game_script::{
    ContainersPutEvent, ContainersTakenEvent, EmotesAskedEvent, Event, GaugesReachedEvent,
    GroundPickedUpEvent, GroundThrownEvent, Guest, HarmsDealtEvent, HarmsDiedEvent,
    HarmsRespawnedEvent, ItemsConsumedEvent, ItemsCraftedEvent, ItemsTakenOffEvent, ItemsUsedEvent,
    ItemsWornEvent, Limits, ModesChangedEvent, PlayersJoinedEvent, PlayersLeftEvent, Pos,
    ScreensClosedEvent, ScreensEnteredEvent, ScreensPressedEvent, ScriptHost, StatusesEndedEvent,
    StatusesStartedEvent, stored_value,
};
use game_sim::{Blocks, GaugeNames, Items, PlayModes};

use crate::consuming::ItemConsumed;
use crate::creatures::{CreatureJudge, Kinds, LeftJudge};
use crate::drawing::DrawJudge;
use crate::edit::{
    Deed, EditJudge, FrameEdits, apply_edit_requests, send_edit_results, settle_edits,
};
use crate::emotes::EmoteAsked;
use crate::flights::FlightJudge;
use crate::gauges::{Became, BodyRules, News, Source};
use crate::inventory::{
    ContainerUsed, GivesJudge, GroundUsed, ItemsBettered, ItemsCrafted, RestedStacks, StackJudge,
    WornChanged, WornHeard, WornJudge,
};
use crate::item_use::{ItemUsed, PaysUses};
use crate::mechanisms::networks::Networks;
use crate::mechanisms::{BlockScripts, BlockUpdates};
use crate::mode_switch::ModeChanged;
use crate::protected::Areas;
use crate::schedule::{ServerSet, Step};
use crate::screens::{PackScreens, ScreenDid, ScreenUsed};
use crate::session::SessionPlayer;

use judge::{Judged, ScriptJudge};
use world::Looked;

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<ScriptSettings>();
    typed::register(app);
}

impl Default for ScriptSettings {
    fn default() -> Self {
        Self {
            limits: Limits::DEFAULT,
            log_lines_per_tick: DEFAULT_LOG_LINES_PER_TICK as usize,
            warn_interval_ticks: DEFAULT_WARN_INTERVAL_TICKS,
            areas: DEFAULT_AREAS as usize,
            experimental: false,
        }
    }
}

/// Defaults and ranges of the `script_*` settings of `server.ron`.
pub(crate) const MEMORY_MIB_RANGE: RangeInclusive<u32> = 1..=256;
pub(crate) const LOAD_STEPS_RANGE: RangeInclusive<u64> = 1_000_000..=10_000_000_000;
pub(crate) const STEPS_RANGE: RangeInclusive<u64> = 10_000..=1_000_000_000;
pub(crate) const CALL_MS_RANGE: RangeInclusive<u64> = 50..=10_000;
pub(crate) const READS_RANGE: RangeInclusive<u32> = 0..=100_000;
/// Never less than the largest value a script keeps, which it hands over in one call.
pub(crate) const ANSWER_KIB_RANGE: RangeInclusive<u32> = 32..=1024;
pub(crate) const WAITING_RANGE: RangeInclusive<u32> = 1..=65_536;
pub(crate) const STORAGE_KIB_RANGE: RangeInclusive<u32> = 16..=16_384;
pub(crate) const STORAGE_KEYS_RANGE: RangeInclusive<u32> = 16..=65_536;
/// Never less than one key with its largest value.
pub(crate) const STORAGE_TICK_KIB_RANGE: RangeInclusive<u32> = 32..=4096;
pub(crate) const TIMERS_RANGE: RangeInclusive<u32> = 16..=16_384;
pub(crate) const FAILURES_RANGE: RangeInclusive<u32> = 1..=100;
pub(crate) const FAILURE_SECONDS_RANGE: RangeInclusive<u32> = 1..=3600;
pub(crate) const DEFAULT_AREAS: u32 = 256;
pub(crate) const AREAS_RANGE: RangeInclusive<u32> = 1..=4096;
pub(crate) const COMMANDS_PER_TICK_RANGE: RangeInclusive<u32> = 1..=100_000;
pub(crate) const DEFAULT_WARN_INTERVAL_TICKS: u32 = 300;
pub(crate) const WARN_INTERVAL_TICKS_RANGE: RangeInclusive<u32> = 1..=108_000;
pub(crate) const DEFAULT_LOG_LINES_PER_TICK: u32 = 64;
pub(crate) const LOG_LINES_PER_TICK_RANGE: RangeInclusive<u32> = 0..=10_000;

/// What scripts may use and ask (`ServerConfig::script_settings`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct ScriptSettings {
    pub limits: Limits,
    /// Lines the scripts put in the server's log in one tick, past which they are counted.
    pub log_lines_per_tick: usize,
    /// Ticks between two warnings about what the scripts could not do.
    pub warn_interval_ticks: u32,
    /// Areas one pack protects at once: every edit is looked up in all of them.
    pub areas: usize,
    /// Whether scripts may use the experimental modules of the API.
    pub experimental: bool,
}

/// The experimental modules a script may use.
fn allowed_experimental(allowed: bool) -> Vec<&'static str> {
    script_api::experimental().filter(|_| allowed).collect()
}

/// The loaded scripts. A `Store` of wasmtime may be sent to another thread but not shared, as a
/// resource must be, hence the `Mutex`. It is shared with the judge of the edits, which is asked
/// from within another system: the schedule keeps the two apart, so it is never waited on.
#[derive(Resource)]
pub(crate) struct Scripts(Arc<Mutex<ScriptHost<Looked>>>);

/// The pack of the script `name`, which begins with it.
fn pack_of(name: &str) -> &str {
    name.split_once(':').map_or(name, |(pack, _)| pack)
}

/// The `/name` commands the scripts added, each with its script.
#[derive(Resource, Default)]
pub(crate) struct ModCommands(pub(crate) Vec<(String, String)>);

/// What happened since the scripts last ran and is not in the frame's deeds any more.
#[derive(Resource, Default)]
pub(crate) struct Heard(Vec<Happened>);

/// Something scripts may hear, in the order it happened.
#[derive(Clone, Debug)]
enum Happened {
    Did(Deed),
    Came(Event),
    /// For the script named alone.
    Told(String, Event),
}

impl Heard {
    /// Takes what players did so far: what is queued next came after it.
    fn take_deeds(&mut self, frame: &mut FrameEdits) {
        self.0
            .extend(frame.take_deeds().into_iter().map(Happened::Did));
    }
}

/// Says which scripts blocks name (`script(id: ..)`) that no pack has: their `params` are read
/// by nothing.
fn warn_of_scripts_missing(app: &App, scripts: &[PackScript]) {
    let Some(blocks) = app.world().get_resource::<BlockScripts>() else {
        return;
    };
    let named: BTreeSet<&str> = (blocks.0.values())
        .map(|block| block.script.as_str())
        .collect();
    for script in named {
        if !scripts.iter().any(|known| known.name == script) {
            warn!(script, "blocks name a script that no pack has");
        }
    }
}

/// Loads `scripts`, gives each pack what was `kept` of it and has them run. One that does not
/// load is left out, with why in the log: a mod's fault never keeps the server from starting.
/// Call it after [`add_server_plugins`](crate::add_server_plugins).
pub fn insert_scripts(app: &mut App, scripts: &[PackScript], kept: &[ModEntry]) {
    warn_of_scripts_missing(app, scripts);
    if scripts.is_empty() {
        return;
    }
    let settings = *app.world().resource::<ScriptSettings>();
    // Kept out even if no script runs: a failing mod opens nothing. Those of a pack that is not
    // there any more protect nothing.
    let mut areas = Areas::default();
    for entry in kept.iter().filter(|entry| entry.space == ModSpace::Areas) {
        let here = scripts
            .iter()
            .any(|script| pack_of(&script.name) == entry.pack);
        if here {
            areas.restore(&entry.pack, &entry.key, &entry.value);
        }
    }
    app.insert_resource(areas);
    // The same networks as the tick keeps, for scripts to read and be told of.
    let updates = app.take_main::<BlockUpdates>();
    let networks = updates.networks.clone();
    app.insert_main(updates).insert_main(networks);
    // Compiled here, before the first tick: it takes a second or two (INV-09).
    let allowed = allowed_experimental(settings.experimental);
    let host =
        Guest::compile().and_then(|guest| ScriptHost::new(&guest, settings.limits, &allowed));
    let mut host = match host {
        Ok(host) => host,
        Err(error) => {
            error!(%error, "the script runtime does not start: no script runs");
            return;
        }
    };
    for entry in kept {
        match entry.space {
            ModSpace::Storage => host.restore(&entry.pack, &entry.key, entry.value.clone()),
            ModSpace::Timers => host.restore_timer(&entry.key, &entry.value),
            // Taken above, whether the runtime starts or not.
            ModSpace::Areas => {}
        }
    }
    for script in scripts {
        host.expect_data(&script.name, script.data_version);
        match host.load(&script.name, &script.source) {
            Ok(lines) => {
                for line in lines.iter().take(settings.log_lines_per_tick) {
                    info!(script = %script.name, "{line}");
                }
                info!(script = %script.name, "script loaded");
            }
            Err(error) => warn!(%error, "script left out"),
        }
    }
    for failure in host.check_data() {
        warn!(script = %failure.script, "script stopped: {}", failure.why);
    }
    let commands = host.commands();
    use_on_creatures(app, &host.creature_uses());
    let host = Arc::new(Mutex::new(host));
    let judged = Judged::default();
    let judge = ScriptJudge {
        host: Arc::clone(&host),
        view: judged.clone(),
    };
    app.insert_resource(EditJudge(Some(Box::new(judge.clone()))))
        .insert_resource(WornJudge(Some(Box::new(judge.clone()))))
        .insert_resource(GivesJudge(Some(Box::new(judge.clone()))))
        .insert_resource(StackJudge(Some(Box::new(judge.clone()))))
        .insert_resource(CreatureJudge(Some(Box::new(judge.clone()))))
        .insert_resource(DrawJudge(Some(Box::new(judge.clone()))))
        .insert_resource(FlightJudge(Some(Box::new(judge.clone()))))
        .insert_resource(LeftJudge(Some(Box::new(judge))))
        .insert_resource(judged)
        .add_systems(
            Update,
            judge::look
                // Every request of the frame read and queued first.
                .after(Step::ReadIntents)
                .before(apply_edit_requests)
                .in_set(ServerSet::Intents)
                .run_if(crate::schedule::running),
        )
        .add_systems(
            FixedLast,
            judge::look
                .before(apply_edit_requests)
                .run_if(crate::schedule::running),
        );
    // Only where scripts run is it noted which stacks come to rest.
    app.init_resource::<RestedStacks>();
    // And which are improved or mended.
    app.init_resource::<ItemsBettered>();
    // As what is worn otherwise than before.
    app.init_resource::<WornHeard>();
    app.insert_resource(ModCommands(commands))
        .init_resource::<tell::Lines>()
        .add_systems(
            Update,
            (tell::send, crate::emotes::tell_offers)
                .chain()
                .after(run::run_scripts)
                .before(settle_edits)
                .in_set(ServerSet::Intents),
        )
        .add_systems(
            Update,
            hear_blocks
                .after(settle_edits)
                .after(crate::inventory::wear_tools)
                .before(send_edit_results)
                .in_set(ServerSet::Intents)
                .run_if(crate::schedule::running),
        )
        .insert_resource(Scripts(host))
        .init_resource::<loading::Loading>()
        .add_systems(
            Update,
            loading::load_again
                // As a reload, which it gives way to: between two ticks' worth of work.
                .after(reload::finish)
                .before(judge::look)
                .before(apply_edit_requests)
                .before(run::run_scripts)
                .in_set(ServerSet::Intents)
                .run_if(crate::schedule::running),
        )
        .init_resource::<Heard>()
        .init_resource::<crate::creatures::Remains>()
        .add_observer(came)
        .add_observer(went)
        .add_observer(used_screen)
        .add_observer(asked_emote)
        .add_observer(changed_mode)
        .add_observer(became)
        .add_observer(used_container)
        .add_observer(used_ground)
        .add_observer(crafted)
        .add_observer(creatures::creature_died)
        .add_observer(creatures::creature_used)
        .add_observer(creatures::creature_came)
        .add_observer(creatures::creature_harmed)
        .add_observer(creatures::creature_deed)
        .add_observer(consumed)
        .add_observer(flights::released)
        .add_observer(flights::met)
        .add_observer(used_item)
        .add_observer(worn_otherwise)
        .add_systems(
            Update,
            run::run_scripts
                .after(apply_edit_requests)
                // The items the frame's placements spent leave the inventories first.
                .after(crate::inventory::take_placed)
                // They read what was used as it was.
                .before(PaysUses)
                .before(settle_edits)
                .in_set(ServerSet::Intents)
                // A world being saved stops changing.
                .run_if(crate::schedule::running),
        );
}

/// Has the creatures' kinds take what `uses` name, before any client is told of one.
fn use_on_creatures(app: &mut App, uses: &[(Option<String>, Option<String>)]) {
    let items = app.world().get_resource::<Items>().cloned();
    if let Some(mut kinds) = app.world_mut().get_resource_mut::<Kinds>() {
        kinds.set_uses(uses, items.as_ref().map(|items| &items.0));
    }
}

/// The scripts that blocks name hear what changed their blocks this frame, the signals that did,
/// that their structure came or went and that their networks changed, before the frame is sent
/// and emptied. The networks are brought up to date here, with every change of the tick. The cost is that
/// of the changes made: nothing looks at a loaded block that did not change, nor beside one that
/// did not.
fn hear_blocks(
    mut frame: MainMut<'_, '_, FrameEdits>,
    blocks: Res<'_, Blocks>,
    world: Main<'_, '_, RealmBlocks>,
    scripted: Option<Res<'_, BlockScripts>>,
    networks: Main<'_, '_, Networks>,
    mut heard: ResMut<'_, Heard>,
) {
    let changed = frame.take_changed();
    let (reached, built) = (frame.take_reached(), frame.take_built());
    // Those told first: a cell changed both ways is told.
    for unnetworked in [false, true] {
        let cells = (changed.iter())
            .filter(|change| change.unnetworked == unnetworked)
            .map(|change| (change.pos, world.block(change.pos)));
        if unnetworked {
            networks.set_quietly(cells);
        } else {
            networks.set(cells);
        }
    }
    let joined = networks.take_changed();
    let is_told =
        !(changed.is_empty() && reached.is_empty() && built.is_empty() && joined.is_empty());
    let Some(scripted) = scripted.filter(|_| is_told) else {
        return;
    };
    // What players did comes before what it changed.
    heard.take_deeds(&mut frame);
    hear::changes(&mut heard, &blocks, &world, &scripted, &changed);
    hear::structures(&mut heard, &blocks, &scripted, built);
    hear::signals(&mut heard, &blocks, &scripted, reached);
    hear::networks(&mut heard, &blocks, &world, &scripted, joined);
}

fn came(
    trigger: On<'_, '_, Add<SessionPlayer>>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    if let Ok(session) = players.get(trigger.entity) {
        let player = session.player.get();
        let joined = Event::PlayersJoined(PlayersJoinedEvent { player });
        if let Some(mut frame) = frame {
            heard.take_deeds(&mut frame);
        }
        heard.0.push(Happened::Came(joined));
    }
}

/// A player asked for an emote a script decides, told after what it did before.
fn asked_emote(
    asked: On<'_, '_, EmoteAsked>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    let Ok(session) = players.get(asked.player) else {
        return;
    };
    let event = Event::EmotesAsked(EmotesAskedEvent {
        player: session.player.get(),
        emote: asked.emote.as_str().to_owned(),
    });
    if let Some(mut frame) = frame {
        heard.take_deeds(&mut frame);
    }
    heard.0.push(Happened::Came(event));
}

/// A player is in another mode, told after what it did in the one before.
fn changed_mode(
    changed: On<'_, '_, ModeChanged>,
    players: Query<'_, '_, &SessionPlayer>,
    modes: PlayModes<'_>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    let Ok(session) = players.get(changed.player) else {
        return;
    };
    let named = |number| modes.table().get(number).map(|(name, _)| name.to_owned());
    let Some(mode) = named(changed.to) else {
        return;
    };
    let event = Event::ModesChanged(ModesChangedEvent {
        player: session.player.get(),
        was: changed.from.and_then(named),
        mode,
    });
    if let Some(mut frame) = frame {
        heard.take_deeds(&mut frame);
    }
    heard.0.push(Happened::Came(event));
}

/// A player consumed an item, told after what it did before.
fn consumed(
    consumed: On<'_, '_, ItemConsumed>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    let Ok(session) = players.get(consumed.player) else {
        return;
    };
    let player = session.player.get();
    let item = consumed.item.clone();
    if let Some(mut frame) = frame {
        heard.take_deeds(&mut frame);
    }
    let event = Event::ItemsConsumed(ItemsConsumedEvent { player, item });
    heard.0.push(Happened::Came(event));
}

/// A player used what it holds, told after what it did before.
fn used_item(
    used: On<'_, '_, ItemUsed>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    let Ok(session) = players.get(used.player) else {
        return;
    };
    let player = session.player.get();
    let item = used.item.clone();
    let at = used.at.map(|cell| Pos {
        x: cell.x,
        y: cell.y,
        z: cell.z,
    });
    if let Some(mut frame) = frame {
        heard.take_deeds(&mut frame);
    }
    let event = Event::ItemsUsed(ItemsUsedEvent { player, item, at });
    heard.0.push(Happened::Came(event));
}

/// A player wears something it did not, or no longer does, told after what it did before.
fn worn_otherwise(
    changed: On<'_, '_, WornChanged>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    let Ok(session) = players.get(changed.player) else {
        return;
    };
    let player = session.player.get();
    let (item, place) = (changed.item.clone(), changed.place.clone());
    // Scripts count slots from 1.
    let slot = u32::from(changed.slot) + 1;
    if let Some(mut frame) = frame {
        heard.take_deeds(&mut frame);
    }
    let event = if changed.on {
        Event::ItemsWorn(ItemsWornEvent {
            player,
            item,
            place,
            slot,
        })
    } else {
        Event::ItemsTakenOff(ItemsTakenOffEvent {
            player,
            item,
            place,
            slot,
        })
    };
    heard.0.push(Happened::Came(event));
}

/// A player put items in a container or took some out, told after what it did before.
fn used_container(
    used: On<'_, '_, ContainerUsed>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    let Ok(session) = players.get(used.player) else {
        return;
    };
    let player = session.player.get();
    let at = Pos {
        x: used.cell.x,
        y: used.cell.y,
        z: used.cell.z,
    };
    let (item, count) = (used.item.clone(), used.count);
    let event = if used.put {
        Event::ContainersPut(ContainersPutEvent {
            player,
            at,
            item,
            count,
        })
    } else {
        Event::ContainersTaken(ContainersTakenEvent {
            player,
            at,
            item,
            count,
        })
    };
    if let Some(mut frame) = frame {
        heard.take_deeds(&mut frame);
    }
    heard.0.push(Happened::Came(event));
}

/// A player threw a stack or picked one up, told after what it did before.
fn used_ground(
    used: On<'_, '_, GroundUsed>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    let Ok(session) = players.get(used.player) else {
        return;
    };
    let player = session.player.get();
    let what = &used.what;
    let (id, at) = (what.id.0, run::script_pos(what.cell));
    let (item, count) = (what.item.clone(), what.count);
    let event = if used.thrown {
        Event::GroundThrown(GroundThrownEvent {
            player,
            id,
            at,
            item,
            count,
        })
    } else {
        Event::GroundPickedUp(GroundPickedUpEvent {
            player,
            id,
            at,
            item,
            count,
            source: what.source.map(|source| source.name().to_owned()),
        })
    };
    if let Some(mut frame) = frame {
        heard.take_deeds(&mut frame);
    }
    heard.0.push(Happened::Came(event));
}

/// A player made a recipe, told after what it did before.
fn crafted(
    made: On<'_, '_, ItemsCrafted>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    let Ok(session) = players.get(made.player) else {
        return;
    };
    let event = Event::ItemsCrafted(ItemsCraftedEvent {
        player: session.player.get(),
        recipe: made.recipe.clone(),
        times: made.times.into(),
    });
    if let Some(mut frame) = frame {
        heard.take_deeds(&mut frame);
    }
    heard.0.push(Happened::Came(event));
}

/// What became of a player's gauges, statuses and life, told after what it did before.
fn became(
    became: On<'_, '_, Became>,
    players: Query<'_, '_, &SessionPlayer>,
    names: Option<Res<'_, GaugeNames>>,
    (bodies, items): (Option<Res<'_, BodyRules>>, Option<Res<'_, Items>>),
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    let Ok(session) = players.get(became.player) else {
        return;
    };
    let player = session.player.get();
    let (Some(names), Some(bodies)) = (names, bodies) else {
        return;
    };
    let content = (&*names, &*bodies, items.as_deref());
    let Some(event) = news_event(player, became.what, content) else {
        return;
    };
    if let Some(mut frame) = frame {
        heard.take_deeds(&mut frame);
    }
    heard.0.push(Happened::Came(event));
}

/// `news` of `player` as scripts hear it; `None` for what the packs have no name for.
fn news_event(
    player: u32,
    news: News,
    (names, bodies, items): (&GaugeNames, &BodyRules, Option<&Items>),
) -> Option<Event> {
    let status = |kind| Some(bodies.statuses.get(kind)?.name.as_str().to_owned());
    let harm = |kind| Some(bodies.kind(kind)?.name.clone());
    // Values are held in thousandths.
    let units = |parts: i32| f64::from(parts) / 1000.0;
    Some(match news {
        News::Reached { gauge, value } => Event::GaugesReached(GaugesReachedEvent {
            player,
            gauge: names.get(gauge)?.0.to_owned(),
            value: units(value),
        }),
        News::Started { status: kind } => Event::StatusesStarted(StatusesStartedEvent {
            player,
            status: status(kind)?,
        }),
        News::Ended { status: kind, why } => Event::StatusesEnded(StatusesEndedEvent {
            player,
            status: status(kind)?,
            why: why.as_str().to_owned(),
        }),
        News::Dealt {
            harm: kind,
            amount,
            source,
        } => {
            let (by, with) = match source {
                Source::Player { by, with } => (Some(by.get()), with),
                _ => (None, None),
            };
            let item = with.and_then(|with| items?.get(with));
            Event::HarmsDealt(HarmsDealtEvent {
                player,
                harm: harm(kind)?,
                amount: units(amount),
                source: source.as_str().to_owned(),
                by,
                item: item.map(|item| item.name.clone()),
            })
        }
        News::Died { harm: kind, by } => Event::HarmsDied(HarmsDiedEvent {
            player,
            harm: kind.and_then(harm),
            by: by.map(PlayerId::get),
        }),
        News::Respawned => Event::HarmsRespawned(HarmsRespawnedEvent { player }),
    })
}

/// What a player did on a screen, told after what it did before.
fn used_screen(
    used: On<'_, '_, ScreenUsed>,
    players: Query<'_, '_, &SessionPlayer>,
    pack: Res<'_, PackScreens>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    let Ok(session) = players.get(used.player) else {
        return;
    };
    let player = session.player.get();
    let Some((name, definition)) = pack.defs.get(used.screen) else {
        return;
    };
    let screen = name.to_owned();
    let event = match &used.did {
        ScreenDid::Closed => Event::ScreensClosed(ScreensClosedEvent { player, screen }),
        ScreenDid::Entered { input, value } => {
            let Some(input) = definition.inputs.get(usize::from(*input)) else {
                return;
            };
            Event::ScreensEntered(ScreensEnteredEvent {
                player,
                screen,
                name: input.name.clone(),
                value: screens::param(input, value).as_ref().map(stored_value),
            })
        }
        ScreenDid::Pressed { action, inputs } => {
            let Some(action) = definition.actions.get(usize::from(*action)) else {
                return;
            };
            let held = (!definition.inputs.is_empty())
                .then(|| stored_value(&ScriptParam::Map(screens::named(definition, inputs))));
            Event::ScreensPressed(ScreensPressedEvent {
                player,
                screen,
                action: action.clone(),
                inputs: held,
            })
        }
    };
    if let Some(mut frame) = frame {
        heard.take_deeds(&mut frame);
    }
    heard.0.push(Happened::Came(event));
}

fn went(
    trigger: On<'_, '_, Remove<SessionPlayer>>,
    players: Query<'_, '_, &SessionPlayer>,
    frame: Option<MainMut<'_, '_, FrameEdits>>,
    mut heard: ResMut<'_, Heard>,
) {
    if let Ok(session) = players.get(trigger.entity) {
        let player = session.player.get();
        let left = Event::PlayersLeft(PlayersLeftEvent { player });
        if let Some(mut frame) = frame {
            heard.take_deeds(&mut frame);
        }
        heard.0.push(Happened::Came(left));
    }
}
