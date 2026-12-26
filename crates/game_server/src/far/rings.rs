//! Which tiles a player's far view holds (ADR 0046 "Rings"), pure: the disc of chunk columns
//! within its radius, cut into tiles by quadtree refinement. Every level 4 tile reaching the
//! disc is split into its four children while its nearest chunk column is nearer the centre
//! than its level's split distance ([`SPLIT_DISTANCES`]: level 4 under 96 chunks, level 3
//! under 48, level 2 under 24; level 1 never splits), and only the tiles reaching the disc
//! are kept. Children partition their parent, so the tiles cover every chunk column of the
//! disc exactly once, near columns by fine tiles and far ones by coarse tiles, and the
//! nearest level also covers the full chunks' disc (holes in the streaming show land).
//!
//! A level that would only ever lie under the full chunks the player sees is left out: the next one
//! covers its place ([`level_shows`]). With the largest view distances level 1 is, whose tiles cost
//! the server seven times the others. All of a level goes or none of it: tiles made coarser as the
//! chunks reach them would be built and sent once more.
//!
//! Distances are in chunk columns, from the centre's column to the nearest column of a tile
//! (squared, exact integers); the order is nearest first, then the level, then the key.

use game_voxel::far::{MAX_TILE_LEVEL, MIN_TILE_LEVEL, TileKey};

/// The split distance of each level, in chunks, indexed by the level: a tile of level `L`
/// whose nearest chunk column is nearer than `SPLIT_DISTANCES[L]` is replaced by its four
/// children (the owner's rings, ADR 0046: level 1 to 24 chunks, 2 to 48, 3 to 96, 4 beyond).
pub const SPLIT_DISTANCES: [i64; MAX_TILE_LEVEL as usize + 1] = [0, 0, 24, 48, 96];

/// Whether some of the tiles that splitting level `level` gives can be seen past the full chunks,
/// drawn out to `drawn` chunks around the player. The farthest chunk column of a split tile lies
/// under its split distance plus the tile's diagonal, here 3/2 of its side for √2.
fn level_shows(level: u8, drawn: i32) -> bool {
    let split = SPLIT_DISTANCES
        .get(usize::from(level))
        .copied()
        .unwrap_or(0);
    let across = (1_i64 << level) - 1;
    i64::from(drawn) < split + (across * 3 + 1) / 2
}

/// The most tiles [`desired_tiles`] gives: about 1,300 at the protocol's largest radius (128
/// chunks), so a bound well above it (tested).
pub const MAX_DESIRED_TILES: usize = 4_096;

/// The chunk columns of `key`, inclusive: `((min x, min z), (max x, max z))`. A level `L` tile
/// spans `2^L` chunk columns along each axis.
#[must_use]
pub fn tile_columns(key: TileKey) -> ((i32, i32), (i32, i32)) {
    let side = 1_i32 << key.level();
    let (x, z) = (key.x() * side, key.z() * side);
    ((x, z), (x + side - 1, z + side - 1))
}

/// The squared distance, in chunk columns, from `centre` to the nearest chunk column of `key`
/// (0 when the tile holds it).
#[must_use]
pub fn nearest_distance_squared(key: TileKey, centre: (i32, i32)) -> i64 {
    let ((x0, z0), (x1, z1)) = tile_columns(key);
    let axis = |c: i32, low: i32, high: i32| -> i64 {
        let (c, low, high) = (i64::from(c), i64::from(low), i64::from(high));
        (low - c).max(c - high).max(0)
    };
    let (dx, dz) = (axis(centre.0, x0, x1), axis(centre.1, z0, z1));
    dx * dx + dz * dz
}

/// The four children of `key` (one level finer, covering it exactly), those inside the world;
/// none for a level 1 tile.
pub fn children(key: TileKey) -> impl Iterator<Item = TileKey> {
    let level = key.level();
    [(0, 0), (1, 0), (0, 1), (1, 1)]
        .into_iter()
        .filter(move |_| level > MIN_TILE_LEVEL)
        .filter_map(move |(i, j)| {
            TileKey::new(
                level.saturating_sub(1),
                key.x().saturating_mul(2).saturating_add(i),
                key.z().saturating_mul(2).saturating_add(j),
            )
        })
}

/// The tile of the next level up holding `key`; `None` for a level 4 tile.
#[must_use]
pub fn parent(key: TileKey) -> Option<TileKey> {
    if key.level() >= MAX_TILE_LEVEL {
        return None;
    }
    TileKey::new(
        key.level() + 1,
        key.x().div_euclid(2),
        key.z().div_euclid(2),
    )
}

/// The tiles of a far view of `radius` chunks around chunk column `centre`, where the full chunks
/// are drawn out to `drawn` chunks: every chunk column
/// within the radius (`dx² + dz² <= radius²`) covered by exactly one tile, no tile without
/// such a column, nearest first (squared distance of the nearest column, then level, then
/// key). Empty for radius 0. At most [`MAX_DESIRED_TILES`].
#[must_use]
pub fn desired_tiles(centre: (i32, i32), radius: u8, drawn: i32) -> Vec<TileKey> {
    if radius == 0 {
        return Vec::new();
    }
    let reach = i64::from(radius);
    let within = reach * reach;
    let top = MAX_TILE_LEVEL;
    let side = 1_i32 << top;
    let range = |c: i32| {
        let r = i32::from(radius);
        (
            c.saturating_sub(r).div_euclid(side),
            c.saturating_add(r).div_euclid(side),
        )
    };
    let ((x0, x1), (z0, z1)) = (range(centre.0), range(centre.1));
    let mut stack: Vec<TileKey> = (x0..=x1)
        .flat_map(|x| (z0..=z1).map(move |z| (x, z)))
        .filter_map(|(x, z)| TileKey::new(top, x, z))
        .filter(|&key| nearest_distance_squared(key, centre) <= within)
        .collect();
    let mut tiles = Vec::new();
    while let Some(key) = stack.pop() {
        let distance = nearest_distance_squared(key, centre);
        let split = SPLIT_DISTANCES
            .get(usize::from(key.level()))
            .copied()
            .unwrap_or(0);
        if key.level() > MIN_TILE_LEVEL
            && distance < split * split
            && level_shows(key.level(), drawn)
        {
            stack.extend(
                children(key).filter(|&child| nearest_distance_squared(child, centre) <= within),
            );
        } else {
            tiles.push(key);
        }
    }
    tiles.sort_unstable_by_key(|&key| (nearest_distance_squared(key, centre), key.level(), key));
    debug_assert!(tiles.len() <= MAX_DESIRED_TILES, "{} tiles", tiles.len());
    tiles.truncate(MAX_DESIRED_TILES);
    tiles
}

#[cfg(test)]
mod tests;
