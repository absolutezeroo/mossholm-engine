//! A tick of the scripts: what happened is queued for them, they run within their budget, then
//! each command they asked is judged as a player's action would be, and made or refused.

use std::sync::{Arc, PoisonError};

use bevy::ecs::system::SystemParam;
use bevy::log::{debug, info, warn};
use bevy::prelude::*;
use game_protocol::{EffectName, ParticlesStarted, PlayerId, StartsAt};
use game_script::{
    BlocksBrokenEvent, BlocksPlacedEvent, BlocksUsedEvent, Command, Event, Pos, Tick,
};
use game_sim::{Blocks, Bodies, BodyState, Items, SimPos};
use game_voxel::{Aabb, BlockPos};

use super::log::{Missed, Trouble};
use super::world::{Looked, Seen};
use super::{Happened, Heard, ScriptSettings, Scripts};
use crate::edit::{Deed, Did, FlowContext, FrameEdits};
use crate::effects::ParticlesAsked;
use crate::inventory::{ItemSystem, SelectedSlot};
use crate::session::{SessionPlayer, Sessions};
use crate::world::{LoadedChunks, WorldLimits};

/// The players of the world, as scripts see them and as blocks would close on them.
#[derive(SystemParam)]
pub(super) struct Present<'w, 's> {
    players: Query<
        'w,
        's,
        (
            Entity,
            &'static SessionPlayer,
            &'static SimPos,
            Option<&'static BodyState>,
            Option<&'static SelectedSlot>,
        ),
    >,
    bodies: Res<'w, Bodies>,
    sessions: Res<'w, Sessions>,
}

impl Present<'_, '_> {
    fn seen(&self, items: &ItemSystem<'_, '_>) -> std::collections::BTreeMap<u32, Seen> {
        self.players
            .iter()
            .map(|(entity, session, at, _, slot)| {
                let feet = at.0.block();
                let held = slot.and_then(|slot| items.name_in(entity, slot.0));
                let seen = Seen {
                    feet: (feet.x, feet.y, feet.z),
                    held: held.map(str::to_owned),
                };
                (session.player.get(), seen)
            })
            .collect()
    }

    fn boxes(&self) -> Vec<Aabb> {
        self.players
            .iter()
            .map(|(_, _, at, body, _)| self.bodies.of(body).aabb(at.0))
            .collect()
    }

    fn entity(&self, player: u32) -> Option<Entity> {
        self.sessions.entity_of(PlayerId::new(player)?)
    }
}

pub(super) fn run_scripts(
    mut scripts: ResMut<'_, Scripts>,
    mut heard: ResMut<'_, Heard>,
    mut frame: ResMut<'_, FrameEdits>,
    chunks: LoadedChunks<'_>,
    blocks: Res<'_, Blocks>,
    items: Option<Res<'_, Items>>,
    present: Present<'_, '_>,
    mut inventories: ItemSystem<'_, '_>,
    mut particles: ResMut<'_, ParticlesAsked>,
    world_limits: Res<'_, WorldLimits>,
    settings: Res<'_, ScriptSettings>,
    tick: Res<'_, game_sim::Tick>,
    mut registry: Local<'_, Option<Arc<game_voxel::BlockRegistry>>>,
    mut trouble: Local<'_, Trouble>,
) {
    if let Some(missed) = trouble.due(tick.0, settings.warn_interval_ticks) {
        warn_of(&missed);
    }
    let host = scripts.0.get_mut().unwrap_or_else(PoisonError::into_inner);
    // The names scripts read blocks by: copied once, the world's blocks never change.
    let registry = registry.get_or_insert_with(|| Arc::new(blocks.0.clone()));
    heard.take_deeds(&mut frame);
    for happened in heard.0.drain(..) {
        let event = match happened {
            Happened::Did(deed) => event(registry, deed),
            Happened::Came(event) => Some(event),
        };
        if let Some(event) = event {
            host.push(event);
        }
    }
    if host.waiting() == 0 {
        return;
    }

    let LoadedChunks {
        mut world,
        mut messages,
        mut residency,
    } = chunks;
    // Read first: nothing runs between the world's leaving and its coming back.
    let players = present.seen(&inventories);
    let looked = Looked {
        // Lent without copying a chunk: a change would be seen by nothing else.
        world: std::mem::take(world.bypass_change_detection()),
        blocks: Arc::clone(registry),
        players,
    };
    let (back, ran) = host.run(looked);
    let Some(looked) = back else {
        // Only a fault of the engine: what is left in memory is not the world.
        inventories.halt_saves("the script runtime lost the world lent to it");
        return;
    };
    *world.bypass_change_detection() = looked.world;

    report(&ran, settings.log_lines_per_tick, &mut trouble);

    let boxes = present.boxes();
    let mut ctx = FlowContext {
        world: &mut world,
        registry: &blocks,
        residency: &mut residency,
        caps: world_limits.modified_caps(),
        messages: &mut messages,
        now: tick.0,
    };
    for (index, (script, command)) in ran.commands.into_iter().enumerate() {
        let refused: Option<String> = if index >= settings.commands_per_tick {
            Some("too many commands in this tick".to_owned())
        } else {
            match command {
                Command::BlocksSet(set) => match ctx.registry.id_of(&set.block) {
                    Some(to) => frame
                        .set_block(&mut ctx, &boxes, block_pos(set.at), to)
                        .err()
                        .map(|why| why.to_string()),
                    // Quoted and escaped: a script's text starts no line of the log.
                    None => Some(format!("no block {:?}", set.block)),
                },
                Command::ItemsGive(give) => {
                    let kind = items.as_deref().and_then(|items| items.id_of(&give.item));
                    match (kind, present.entity(give.player)) {
                        (None, _) => Some(format!("no item {:?}", give.item)),
                        (_, None) => Some("the player left".to_owned()),
                        (Some(kind), Some(entity)) => inventories
                            .give(entity, kind, give.count)
                            .err()
                            .map(|why| format!("the items are not given: {why:?}")),
                    }
                }
                Command::ParticlesEmit(emit) => {
                    let at = block_pos(emit.at);
                    match EffectName::new(&emit.effect) {
                        None => Some("no effect name".to_owned()),
                        Some(_) if !at.is_in_world() => {
                            Some("the cell is past the world's edge".to_owned())
                        }
                        Some(effect) => {
                            let at = StartsAt::Block(at);
                            (!particles.ask(ParticlesStarted { effect, at }))
                                .then(|| "too many particles in this tick".to_owned())
                        }
                    }
                }
                Command::EmotesPlay(_) | Command::EmotesOffer(_) => {
                    Some("emotes are not there yet".to_owned())
                }
            }
        };
        if let Some(why) = refused {
            debug!(script = %script, "command refused: {why}");
            trouble.refuse(script, why);
        }
    }
}

/// Puts what the tick's scripts said in the server's log, `lines` of them at most.
fn report(ran: &Tick, lines: usize, trouble: &mut Trouble) {
    for failure in &ran.failures {
        // Once a script: it is stopped.
        warn!(script = %failure.script, "script stopped: {}", failure.why);
    }
    for (script, line) in ran.lines.iter().take(lines) {
        info!(script = %script, "{line}");
    }
    let left = ran.lines.len().saturating_sub(lines);
    trouble.leave_lines(u64::try_from(left).unwrap_or(u64::MAX));
    trouble.drop_events(ran.dropped);
}

fn warn_of(missed: &Missed) {
    let (script, why) =
        (missed.last.as_ref()).map_or(("", ""), |(script, why)| (script.as_str(), why.as_str()));
    warn!(
        refused = missed.refused,
        events_dropped = missed.dropped,
        lines_left_out = missed.lines,
        script,
        "the scripts could not do all they asked; last refused: {why}"
    );
}

fn block_pos(at: Pos) -> BlockPos {
    BlockPos::new(at.x, at.y, at.z)
}

/// The event of `deed`, `None` for a block without a name.
fn event(registry: &game_voxel::BlockRegistry, deed: Deed) -> Option<Event> {
    let player = deed.player.get();
    let at = Pos {
        x: deed.pos.x,
        y: deed.pos.y,
        z: deed.pos.z,
    };
    let block = registry.name(deed.block)?.to_owned();
    Some(match deed.did {
        Did::Broke => Event::BlocksBroken(BlocksBrokenEvent { player, at, block }),
        Did::Placed => Event::BlocksPlaced(BlocksPlacedEvent { player, at, block }),
        Did::Used => Event::BlocksUsed(BlocksUsedEvent { player, at, block }),
    })
}
