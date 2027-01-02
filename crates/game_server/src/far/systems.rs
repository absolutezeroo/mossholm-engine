//! The far view's systems (ADR 0046), in `Update` after `spawn_generation`
//! (so after `stream_chunks`: tiles get what the full chunks left of each link's budget) and
//! before `unload_idle_chunks`, off while stopping: [`update_surface`] (builds collected,
//! stored rows read and written, dirty tiles bumped), [`stream_tiles`] (each link's tiles
//! sent), then [`spawn_tile_builds`] (the tiles the streams wait for, nearest first).

use crate::realm::{InRealm, LandLeft, LandShown, Marked, Realms, Turns};
use std::collections::BTreeMap;

use bevy::prelude::*;
use game_net::FarChannel;
use game_persistence::RealmId;
use game_protocol::FarToClient;
use game_sim::{SimPos, Tick};
use game_voxel::far::TileKey;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageSender};

use super::{FarLimits, FarWorks, ServerSurface, TileGenerator, TileStream};
use crate::streaming::{ChunkStream, StreamingLimits};
use crate::world::{ChunkSaves, WorkPlaces, WorldDatabase, WorldLimits, WorldLoads};

/// On `Connected`: the link gets its far view, off until its client asks (so a `SetFarView`
/// sent before its player spawns is kept, as a view distance is).
pub(crate) fn give_tile_stream(
    trigger: On<'_, '_, Add<Connected>>,
    links: Query<'_, '_, (), With<ClientOf>>,
    limits: Option<Res<'_, FarLimits>>,
    streaming: Option<Res<'_, StreamingLimits>>,
    stopping: Option<Res<'_, crate::schedule::Stopping>>,
    mut commands: Commands<'_, '_>,
) {
    // An observer has no `run_if`: the systems' condition, called by hand.
    if !crate::schedule::running(stopping) {
        return;
    }
    let link = trigger.entity;
    if links.get(link).is_err() {
        return;
    }
    let limits = limits.as_deref().copied().unwrap_or_default();
    let streaming = streaming.as_deref().copied().unwrap_or_default();
    commands.entity(link).insert(TileStream::new(
        &limits,
        streaming.view_cooldown_ticks,
        streaming.ack_abuse_threshold,
    ));
}

/// The tiles a client has are of the land it leaves.
pub(super) fn leave_land(left: On<'_, '_, LandLeft>, mut links: Query<'_, '_, &mut TileStream>) {
    if let Ok(mut tiles) = links.get_mut(left.link) {
        tiles.leave_land();
    }
}

/// One tick of the surface of each realm: finished builds cached (or thrown away when their tile
/// changed meanwhile), the stored rows of edited chunk columns read on the far view's pool and
/// their merged rows put in the tick's batch (`ChunkSaves::record_surface`), then the dirty
/// tiles past `far_edit_delay_ms` bumped and the streams told. Bounded by the builds in flight,
/// the chunk columns waiting and the tiles bumped.
pub(crate) fn update_surface(
    mut realms: Realms<'_, '_, &'static mut ServerSurface>,
    mut works: ResMut<'_, FarWorks>,
    mut saves: ResMut<'_, ChunkSaves>,
    limits: Res<'_, FarLimits>,
    world_limits: Res<'_, WorldLimits>,
    loads: Option<Res<'_, WorldLoads>>,
    database: Option<Res<'_, WorldDatabase>>,
    tick: Res<'_, Tick>,
    mut streams: Query<'_, '_, (&mut TileStream, &InRealm)>,
    mut turns: Local<'_, Turns>,
) {
    let turns = turns.of(&realms);
    let loading = turns.iter().filter_map(|&realm| realms.get(realm));
    let loading: usize = loading.map(ServerSurface::rows_loading).sum();
    let mut room = limits.max_build_tasks().saturating_sub(loading);
    let loads = loads.as_deref().map(|loads| &loads.0);
    let database = database.is_some();
    for realm in turns {
        let Some(mut surface) = realms.get_mut(realm) else {
            continue;
        };
        let works = &mut works.of(realm);
        surface.collect_builds(limits.cache_tiles(), *tick, works);
        surface.expire_back_offs(*tick, world_limits.load_retry_ticks());
        surface.advance_rows(
            database,
            loads,
            limits.build_threads(),
            *tick,
            world_limits.load_retry_ticks(),
            &mut room,
            works,
        );
        saves.record_surface(surface.take_writes(realm));
        // Only with a world database: without one nothing is ever written, and this run's entries
        // are all the far view has.
        if database {
            surface.release_written(realm, |column| saves.is_surface_unconfirmed(column));
        }
        surface.age_dirty(*tick, limits.edit_delay_ticks, works);
        let bumped = surface.take_bumped();
        if !bumped.is_empty() {
            debug!(tiles = bumped.len(), "far view tiles changed by edits");
            for (mut stream, shown) in &mut streams {
                if shown.0 == realm {
                    stream.revisions_bumped(&bumped);
                }
            }
        }
    }
}

/// For every connected link whose player exists: its far view follows the player's chunk
/// column (the desired tiles computed again only when it changes), its pending `SetFarView`
/// is applied under the cooldown (`TileUnload`s, then `FarView`), then tiles are sent nearest
/// first from what the full chunks left of the link's byte budget this tick, while its far
/// window has room, and the tiles they replace unloaded. A link that never asked sends
/// nothing.
pub(crate) fn stream_tiles(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut TileStream,
            &mut ChunkStream,
            &mut MessageSender<FarToClient>,
            (&InRealm, &LandShown),
        ),
        (With<ClientOf>, With<Connected>),
    >,
    players: Query<'_, '_, (&SimPos, &ControlledBy, Option<&InRealm>)>,
    surfaces: Realms<'_, '_, &'static ServerSurface>,
    mut works: ResMut<'_, FarWorks>,
) {
    for (pos, owner, realm) in &players {
        let Ok((link, mut tiles, mut chunks, mut sender, (shown, land))) =
            links.get_mut(owner.owner)
        else {
            continue;
        };
        // Its place is one of the realm it is in: of no use to who is shown another.
        if realm.copied().unwrap_or_default() != *shown {
            continue;
        }
        let Some(surface) = surfaces.get(shown.0) else {
            continue;
        };
        let works = &mut works.of(shown.0);
        // Nothing of the world is sent to it any more, the far view neither.
        if chunks.cut_off() {
            continue;
        }
        match tiles.mark.of(*land) {
            Marked::NotYet => continue,
            Marked::First(epoch) => {
                sender.send::<FarChannel>(FarToClient::EnterRealm { epoch });
            }
            Marked::Already => {}
        }
        let centre = pos.0.block().chunk();
        let mut unload = tiles.follow((centre.x, centre.z), chunks.drawn_radius());
        let change = tiles.apply_request();
        if let Some(change) = &change {
            unload.extend(change.unload.iter().copied());
        }
        for &key in &unload {
            sender.send::<FarChannel>(FarToClient::TileUnload { key: key.into() });
        }
        if let Some(change) = change {
            sender.send::<FarChannel>(FarToClient::FarView {
                chunks: change.chunks,
            });
            debug!(
                ?link,
                far_view = change.chunks,
                tiles = tiles.desired().len(),
                unloaded = unload.len(),
                superseded = tiles.superseded_requests,
                "far view applied"
            );
        }
        if tiles.desired().is_empty() {
            continue;
        }
        let before = chunks.budget_left();
        let mut budget = before;
        let messages = tiles.next_tiles(&mut budget, |key, held| surface.lookup(key, held, works));
        chunks.spend(usize::try_from(before.saturating_sub(budget)).unwrap_or(0));
        if messages.is_empty() {
            continue;
        }
        let sent = messages.len();
        for message in messages {
            sender.send::<FarChannel>(message);
        }
        debug!(
            ?link,
            sent,
            total_sent = tiles.sent,
            in_flight = tiles.in_flight(),
            budget = chunks.budget_left(),
            "far view tiles streamed"
        );
    }
}

/// Starts building the tiles the streams wait for: each stream's first ones not built from
/// where its sending stopped, merged nearest first (the smallest distance when several
/// streams want one; ties by realm, then by key: deterministic), within `far_builds_per_tick` and
/// `far_max_build_tasks`, on the far view's own pool (`far_build_threads`). A world without far views builds
/// nothing; without a [`TileGenerator`] nothing is built.
pub(crate) fn spawn_tile_builds(
    streams: Query<'_, '_, (&TileStream, &InRealm)>,
    mut realms: Realms<'_, '_, (&'static mut ServerSurface, Option<&'static TileGenerator>)>,
    mut works: ResMut<'_, FarWorks>,
    limits: Res<'_, FarLimits>,
    places: Res<'_, WorkPlaces>,
    loads: Option<Res<'_, WorldLoads>>,
    database: Option<Res<'_, WorldDatabase>>,
    mut warned: Local<'_, bool>,
) {
    // Built without the stored rows, an edited far view would show the generated land.
    if database.is_some() && loads.is_none() {
        if !*warned {
            error!("the world database has no loads: no far view tile is built");
            *warned = true;
        }
        return;
    }
    let numbers = realms.numbers();
    let surfaces = numbers.iter().filter_map(|&realm| realms.get(realm));
    let building: usize = surfaces.map(|(surface, _)| surface.builds_len()).sum();
    let free = (limits.builds_per_tick()).min(limits.max_build_tasks().saturating_sub(building));
    if free == 0 {
        return;
    }
    let mut wanted: BTreeMap<(RealmId, TileKey), i64> = BTreeMap::new();
    for (stream, shown) in &streams {
        let realm = shown.0;
        let Some((surface, Some(_))) = realms.get(realm) else {
            continue;
        };
        let works = &works.of(realm);
        for (distance, key) in
            stream.to_build(free, |key, held| surface.needs_build(key, held, works))
        {
            wanted
                .entry((realm, key))
                .and_modify(|nearest| *nearest = (*nearest).min(distance))
                .or_insert(distance);
        }
    }
    if wanted.is_empty() {
        return;
    }
    let mut wanted: Vec<(i64, RealmId, TileKey)> = wanted
        .into_iter()
        .map(|((realm, key), distance)| (distance, realm, key))
        .collect();
    wanted.sort_unstable();
    for (_, realm, key) in wanted.into_iter().take(free) {
        if let Some((mut surface, Some(generator))) = realms.get_mut(realm) {
            surface.start_build(
                key,
                limits.build_threads(),
                &places,
                generator,
                loads.as_deref().map(|loads| loads.0.clone()),
                &mut works.of(realm),
            );
        }
    }
}
