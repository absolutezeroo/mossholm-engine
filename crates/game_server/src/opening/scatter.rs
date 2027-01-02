//! Scattered players: development players saved far from each other in a world
//! without players, before anyone joins, so that a load test measures players who share no chunk. Walking away
//! from the spawn never gets there: after two minutes a hundred bots still see each other's
//! land.
//!
//! The players then join as returning ones, by the path every player takes: the running server
//! has no other code for them. Called by a `load_test` build only (`--scatter-players`,
//! `cargo xtask load-test --scatter`).

use anyhow::{Context, bail, ensure};
use game_persistence::{IdentityKey, NewPlayer, PlayerSnapshot, RealmId, Request, TickBatch};
use game_protocol::PlayerId;
use game_voxel::{BlockPos, SubBlockPos};
use game_worldgen::WorldGenerator;

use crate::opening::LoadedWorld;
use crate::world::spawn::spawn_feet_near;

/// Places tried for each player asked for: one whose land is far from it (a sea) is left out.
const TRIES_PER_PLAYER: usize = 16;

/// The most players [`scatter_players`] takes, in one transaction.
pub const MAX_SCATTERED: usize = 1_024;

/// The dry places of `count` players, at least half of `spacing` blocks apart: a square grid
/// around the world origin, nearest squares first, each place moved to the land near it.
fn places(
    generator: &WorldGenerator,
    count: usize,
    spacing: i32,
) -> anyhow::Result<Vec<SubBlockPos>> {
    let mut found = Vec::with_capacity(count);
    let near = |a: i32, b: i32| i64::from(a.abs_diff(b)) <= i64::from(spacing / 4);
    for (column, row) in squares().take(count.saturating_mul(TRIES_PER_PLAYER)) {
        if found.len() == count {
            break;
        }
        let at = column.checked_mul(spacing).zip(row.checked_mul(spacing));
        let Some((x, z)) = at.filter(|&(x, z)| BlockPos::new(x, 0, z).is_in_world()) else {
            continue;
        };
        let feet = spawn_feet_near(generator, (x, z));
        let block = feet.block();
        // Moved at most a quarter of the way to its neighbour, which may come as near: they
        // stay half a spacing apart, and never share the same shore.
        if near(block.x, x) && near(block.z, z) {
            found.push(feet);
        }
    }
    ensure!(
        found.len() == count,
        "land for {} players out of {count}, {spacing} blocks apart",
        found.len()
    );
    Ok(found)
}

/// The cells of an endless grid, ring by ring from (0, 0).
fn squares() -> impl Iterator<Item = (i32, i32)> {
    (0_i32..).flat_map(|ring| {
        (-ring..=ring)
            .flat_map(move |row| (-ring..=ring).map(move |column| (column, row)))
            .filter(move |&(column, row)| column.abs().max(row.abs()) == ring)
    })
}

/// Saves `count` development players (`dev_client(first_client + i)`) in `world`, each standing
/// on dry land at least half of `spacing` blocks from the others. Start-up only: it blocks.
/// Refused in a world that already has a player: this is for a throwaway world.
pub fn scatter_players(
    world: &mut LoadedWorld,
    count: usize,
    spacing: i32,
    first_client: u64,
) -> anyhow::Result<()> {
    ensure!(
        (1..=MAX_SCATTERED).contains(&count),
        "1 to {MAX_SCATTERED} players"
    );
    ensure!(spacing >= 64, "at least 64 blocks between two players");
    if world.player_ids.next() != Some(PlayerId::FIRST) {
        bail!("this world already has players: only a world without any is scattered");
    }
    super::accept_new_land(world, None)?;
    let generator = world.generator().context("world generator")?;
    let places = places(&generator, count, spacing)?;
    let mut new_players = Vec::with_capacity(count);
    for (client, pos) in (first_client..).zip(places) {
        new_players.push(NewPlayer {
            player: world.player_ids.allocate().context("no player id left")?,
            identity: IdentityKey::dev_client(client),
            snapshot: PlayerSnapshot {
                realm: RealmId::MAIN,
                pos,
                yaw: 0,
                flying: false,
                noclip: false,
            },
        });
    }
    world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            new_players,
            ..Default::default()
        }))
        .context("saving the scattered players")?;
    Ok(())
}

#[cfg(test)]
mod tests;
