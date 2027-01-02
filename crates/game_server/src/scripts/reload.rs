//! `/scripts`: the packs' scripts read again and loaded without a restart, and what each one
//! has cost. The new ones are read and compiled off the tick, then take over from the old ones:
//! what the packs keep, their timers and the areas stay.

use crate::realm::Realms;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use bevy::ecs::system::SystemParam;
use bevy::log::{info, warn};
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_content::scripts::{PackScript, ScriptSource};
use game_persistence::RealmId;
use game_script::{
    CommandsTypedEvent, Event, Guest, Hook, Limits, ScriptHost, ScriptStats, Stored,
};
use game_sim::{Blocks, Items};

use super::log::say_stopped;
use super::lone::MainAlone;
use super::tell::Lines;
use super::world::Looked;
use super::{Happened, Heard, ModCommands, ScriptSettings, Scripts};
use crate::creatures::{Kinds, KnownCreatures};
use crate::edit::FrameEdits;
use crate::mechanisms::BlockScripts;
use crate::screens::{Displays, Lists};

/// Where the scripts are read from: the content folder and the packs loaded, in load order.
#[derive(Clone)]
struct Folders {
    content: PathBuf,
    packs: Vec<String>,
}

/// New scripts, and what loading them said: a script's name, its lines or why it is left out.
struct Built {
    host: ScriptHost<Looked>,
    scripts: Vec<PackScript>,
    said: Vec<(String, Result<Vec<String>, String>)>,
}

#[derive(Resource)]
pub(crate) struct Reload {
    folders: Folders,
    /// Behind a `Mutex` only so that the resource may be shared, as one must be: a runtime may
    /// be sent to another thread, not shared.
    building: Option<Task<anyhow::Result<Mutex<Built>>>>,
}

/// Lets `/scripts reload` read the scripts of `packs` again under `content`. Call it after
/// [`insert_scripts`](super::insert_scripts): where no script runs, it does nothing.
pub fn watch_scripts(app: &mut App, content: &Path, packs: &[String]) {
    if !app.world().contains_resource::<Scripts>() {
        return;
    }
    let folders = Folders {
        content: content.to_owned(),
        packs: packs.to_vec(),
    };
    app.insert_resource(Reload {
        folders,
        building: None,
    })
    .add_systems(
        Update,
        finish
            // Between two ticks' worth of work, the edits it judges included.
            .before(super::judge::look)
            .before(crate::edit::apply_edit_requests)
            .before(super::run::run_scripts)
            .in_set(crate::schedule::ServerSet::Intents),
    );
}

/// Why `/scripts` cannot do what was asked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Unable {
    /// No script runs here.
    NoScripts,
    /// A reload is under way.
    Busy,
    /// The script the command is of does not run, or does not listen.
    Stopped,
}

/// What the packs' scripts cost since this was last asked.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Profile {
    pub scripts: usize,
    pub events: u64,
    pub steps: u64,
    pub waiting: usize,
    pub dropped: u64,
    pub refused: u64,
    pub stopped: usize,
    /// The script asked about, when one was and it is there.
    pub one: Option<ScriptStats>,
}

/// What `/scripts` asks of the scripts.
#[derive(SystemParam)]
pub(crate) struct Modding<'w, 's> {
    scripts: Option<ResMut<'w, Scripts>>,
    reload: Option<ResMut<'w, Reload>>,
    settings: Option<Res<'w, ScriptSettings>>,
    heard: Option<ResMut<'w, Heard>>,
    frames: Realms<'w, 's, Option<&'static mut FrameEdits>>,
}

impl Modding<'_, '_> {
    /// Begins reading the scripts again: they take over once ready.
    pub(crate) fn reload(&mut self) -> Result<(), Unable> {
        let (Some(reload), Some(settings)) = (&mut self.reload, &self.settings) else {
            return Err(Unable::NoScripts);
        };
        if reload.building.is_some() {
            return Err(Unable::Busy);
        }
        let folders = reload.folders.clone();
        let (limits, experimental) = (settings.limits, settings.experimental);
        let building = async move { build(&folders, limits, experimental) };
        reload.building = Some(IoTaskPool::get().spawn(building));
        Ok(())
    }

    /// Has the script `script` hear, after what happened before, that a player, in `realm`, typed one of its
    /// commands.
    pub(crate) fn typed(
        &mut self,
        script: &str,
        realm: RealmId,
        event: CommandsTypedEvent,
    ) -> Result<(), Unable> {
        let (Some(scripts), Some(heard)) = (&mut self.scripts, &mut self.heard) else {
            return Err(Unable::NoScripts);
        };
        let host = (scripts.0.lock()).unwrap_or_else(PoisonError::into_inner);
        if !host.listens(script, Hook::CommandsTyped) {
            return Err(Unable::Stopped);
        }
        if let Some(mut frame) = self.frames.get_mut(realm).flatten() {
            heard.take_deeds(realm, &mut frame);
        }
        let event = Event::CommandsTyped(event);
        heard.0.push(Happened::Told(script.to_owned(), event));
        Ok(())
    }

    /// What the packs keep for `storage`, or `only` that one; each is said in the server's log, with its
    /// first keys when it is the one asked about.
    pub(crate) fn stored(&self, only: Option<&str>) -> Result<Vec<Stored>, Unable> {
        let Some(scripts) = &self.scripts else {
            return Err(Unable::NoScripts);
        };
        let host = (scripts.0.lock()).unwrap_or_else(PoisonError::into_inner);
        let all = host.stored(only);
        for stored in &all {
            let (pack, keys, bytes) = (&stored.pack, stored.keys, stored.bytes);
            // Quoted and escaped: a script's text starts no line of the log.
            let first = only.map(|_| &stored.first);
            info!(pack = %pack, keys, bytes, first = ?first, "mod storage");
        }
        Ok(all)
    }

    /// Forgets all the scripts of `pack` kept in `storage`: how many keys, `None` if it kept none.
    pub(crate) fn clear_storage(&mut self, pack: &str) -> Result<Option<usize>, Unable> {
        let Some(scripts) = &self.scripts else {
            return Err(Unable::NoScripts);
        };
        let mut host = (scripts.0.lock()).unwrap_or_else(PoisonError::into_inner);
        let cleared = host.clear_storage(pack);
        if let Some(keys) = cleared {
            info!(pack = %pack, keys, "mod storage cleared");
        }
        Ok(cleared)
    }

    /// The totals since the last call, or those of the script `only`, which alone is then
    /// counted from nothing again; each one given goes to the server's log.
    pub(crate) fn profile(&mut self, only: Option<&str>) -> Result<Profile, Unable> {
        let Some(scripts) = &mut self.scripts else {
            return Err(Unable::NoScripts);
        };
        let mut host = (scripts.0.lock()).unwrap_or_else(PoisonError::into_inner);
        let mut total = Profile::default();
        for stats in host.take_stats(only) {
            let refused: u64 = stats.refused.iter().map(|(_, count)| count).sum();
            info!(
                script = %stats.script,
                received = stats.received,
                events = stats.events,
                steps = stats.steps,
                waiting = stats.waiting,
                oldest_ms = stats.oldest_ms,
                dropped = stats.dropped,
                failed = stats.failed,
                refused = ?stats.refused,
                // Quoted and escaped: a script's text starts no line of the log.
                stopped = ?stats.stopped,
                "script cost"
            );
            total.scripts += 1;
            total.events = total.events.saturating_add(stats.events);
            total.steps = total.steps.saturating_add(stats.steps);
            total.waiting = total.waiting.saturating_add(stats.waiting);
            total.dropped = total.dropped.saturating_add(stats.dropped);
            total.refused = total.refused.saturating_add(refused);
            total.stopped += usize::from(stats.stopped.is_some());
            total.one = only.map(|_| stats);
        }
        Ok(total)
    }
}

/// Reads the scripts of `folders` and loads them in a new runtime: seconds, never in a tick.
fn build(folders: &Folders, limits: Limits, experimental: bool) -> anyhow::Result<Mutex<Built>> {
    let scripts = read(folders)?;
    let guest = Guest::compile()?;
    let allowed = super::allowed_experimental(experimental);
    let mut host = ScriptHost::new(&guest, limits, &allowed)?;
    let said = (scripts.iter())
        .map(|script| {
            host.expect_data(&script.name, script.data_version);
            if script.realms {
                host.expect_realms(&script.name);
            }
            let loaded = host.load(&script.name, &script.source);
            (
                script.name.clone(),
                loaded.map_err(|error| error.to_string()),
            )
        })
        .collect();
    Ok(Mutex::new(Built {
        host,
        scripts,
        said,
    }))
}

/// The scripts of `folders` as they are on disk now.
fn read(folders: &Folders) -> anyhow::Result<Vec<PackScript>> {
    let mut packs = Vec::new();
    for id in &folders.packs {
        let dir = folders.content.join(id);
        let path = dir.join("pack.ron");
        let failed = |why: String| anyhow::anyhow!("loading {}: {why}", path.display());
        let text = std::fs::read_to_string(&path).map_err(|error| failed(error.to_string()))?;
        let manifest =
            game_content::pack::parse_manifest(&text).map_err(|error| failed(error.to_string()))?;
        let scripts = dir.join("scripts");
        let files = if scripts.is_dir() {
            crate::pack_files::read_block_files(&scripts)?
        } else {
            Vec::new()
        };
        packs.push((dir.display().to_string(), manifest, files));
    }
    let sources: Vec<_> = packs
        .iter()
        .map(|(dir, manifest, files)| ScriptSource {
            dir,
            manifest,
            files,
        })
        .collect();
    game_content::scripts::load_scripts(&sources)
        .map_err(|error| anyhow::anyhow!("loading the packs' scripts: {error}"))
}

/// The new scripts take over once they are ready, between two runs.
pub(super) fn finish(
    mut reload: ResMut<'_, Reload>,
    scripts: ResMut<'_, Scripts>,
    mut mods: ResMut<'_, ModCommands>,
    settings: Res<'_, ScriptSettings>,
    (kinds, items): (Option<ResMut<'_, Kinds>>, Option<Res<'_, Items>>),
    (blocks, scripted, alone): (
        Res<'_, Blocks>,
        Option<Res<'_, BlockScripts>>,
        Res<'_, MainAlone>,
    ),
    (mut lists, mut lines): (ResMut<'_, Lists>, ResMut<'_, Lines>),
    mut told: Query<'_, '_, &mut KnownCreatures>,
    mut displays: Query<'_, '_, &mut Displays>,
) {
    // Polled without marking the resource changed, and waited for by nobody.
    let Some(task) = &mut reload.bypass_change_detection().building else {
        return;
    };
    let Some(built) = check_ready(task) else {
        return;
    };
    reload.building = None;
    let Built {
        mut host,
        scripts: read,
        said,
    } = match built {
        Ok(built) => built.into_inner().unwrap_or_else(PoisonError::into_inner),
        Err(error) => {
            warn!("the scripts are not loaded again, the old ones run on: {error:#}");
            return;
        }
    };
    for (script, said) in said {
        match said {
            Ok(lines) => {
                for line in lines.iter().take(settings.log_lines_per_tick) {
                    info!(script = %script, "{line}");
                }
                info!(script = %script, "script loaded");
            }
            Err(why) => warn!(script = %script, "script left out: {why}"),
        }
    }
    let mut old = (scripts.0.lock()).unwrap_or_else(PoisonError::into_inner);
    for failure in host.take_over(&mut old) {
        say_stopped(&failure, &mut lines);
    }
    mods.0 = host.commands();
    if let Some(scripted) = scripted {
        alone.set(&blocks, &scripted, &read);
    }
    // Who filled them knows of them no more: a source that stayed would show what nothing keeps true.
    for pack in &reload.folders.packs {
        lists.drop_pack(pack);
    }
    for mut displays in &mut displays {
        displays.hide_all();
    }
    // Known again to who was told before: a use taken away is kept by a client until it joins again.
    if let Some(mut kinds) = kinds {
        kinds.set_uses(&host.creature_uses(), items.as_ref().map(|items| &items.0));
        for mut told in &mut told {
            told.retell();
        }
    }
    *old = host;
    info!("the scripts are loaded again");
}
