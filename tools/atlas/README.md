# Mossholm Atlas

An offline world-generation inspector for the Mossholm workspace. Designed against
`mossholm/foundation` at `7afd1c9970a8208cdf0b11979d97c22b7ee8ee32`.
It reads the installed content packs and runs the generator in a separate example.
It does not read player saves, contact a game server or link worldgen into the client.

## Run

Use Python 3.10+ and the repository's Rust toolchain from the repository root. The
worker, `crates/game_worldgen/examples/atlas.rs`, shares `worldmap/content.rs` and
`support/mouths.rs` beside it with the worldmap tool.

    python tools/atlas/atlas.py

On Windows, `py -3 tools/atlas/atlas.py` works too. The launcher asks Cargo to build
only the atlas example and its dependencies in release mode using Cargo.lock.
The first build may need the usual Cargo dependency downloads. Atlas has no additional
Python packages, CDN, API key or external map service. It opens the local URL
http://127.0.0.1:8765/ in the default browser. Stop it with Ctrl+C.

    python tools/atlas/atlas.py --no-browser --port 8890
    python tools/atlas/atlas.py --with my_pack --with my_other_pack
    python tools/atlas/atlas.py --binary target/release/examples/atlas

Use the same pack IDs as the world. The last command skips Cargo for an existing
binary (add .exe on Windows). Restart after content changes. Rebuild after a change
of the engine or of Atlas itself.

## Read the map

- Load a decimal u64 seed. The dice only fill the input. Press Load to switch worlds.
- Drag, wheel around the cursor, or focus the map and use arrows and Enter.
  The crosshair is the centre. The target button returns to (0, 0), not player spawn.
- The surface uses WorldGenerator::estimate. Biome and climate are sampled at the
  top-left block of each cell. The badge shows the sample spacing. Hover Y is an
  estimate. Click uses WorldGenerator::column at that block for actual terrain Y.
  This is the generator surface, not a feature top or a saved edit.
- The height ramp is relative to sea level. Climate ramps show low to high values.
  Blue on the biome/height layers also marks watercourses, including dry courses.
  The 32-block chunk grid appears at 2 blocks per screen pixel or closer.
- Choose a biome to dim other cells. The list shows the share of visible samples,
  not the whole world. Nearest visible sample searches from the crosshair. Zoom to
  one block per sample for a fine search. Narrow regions can be missed when zoomed out.
- Scan inspects 25 chunks centred on the crosshair chunk. Each orange marker is one
  opening: the open block columns that touch by a side, whatever chunks they are in,
  marked at the open column nearest their middle. The list, nearest first, says how many
  columns are open, with a + when the opening goes on past the 25 chunks. They are the
  openings `worldmap --entrances` counts. A scan replaces the last.
- Saved pins stay in this browser by origin, generator version, pack list and seed.
  Copy link stores the view and filter in a local URL. Open it with the same host
  and packs running. Pins are private to the browser. PNG exports the map canvas,
  including its marks. The sidebar is excluded.
- Navigation centres are limited to ±15 million blocks per axis. This viewer does
  not predict structures, ore deposits, creature spawns or saved modifications.

## Engineering notes

The launcher's loopback-only server accepts fixed asset paths and validated numeric
requests. The Rust worker loads worldmap's content once and keeps one active seed.
One locked pipe serializes generation. The browser requests at most three tiles at
once, nearest first. Both caches are bounded and memory-only. Restart to invalidate.
No simulation or voxel crate source is changed.

The worker starts with a tab-separated generator version, sea level and biome IDs.
Each stdin line holds seed, x, z, step. Replies have a little-endian u32 byte length.
A power-of-two step requests a 64 by 64 tile plus a one-cell halo. Each sample
is biome u8, course u8, surface i32 and three i16 climate fields scaled by 10000.
Step zero returns biome u8, course u8, height i32, level i32 and breach u8.
Step minus one returns 13 bytes an opening: x i32, z i32, open columns u32 and a u8
that is 1 when the scan's edge cuts it (`examples/support/mouths.rs`, shared with
worldmap). The renderer shades neighbouring
heights across tile boundaries. The halo never contributes to biome percentages.

## Verification

    python -m unittest discover -s tools/atlas -v

To include live Rust checks after building, set ATLAS_BINARY to the absolute path
of the atlas example and repeat that command. For example in PowerShell

    $env:ATLAS_BINARY = (Resolve-Path target/release/examples/atlas.exe).Path
    py -3 -m unittest discover -s tools/atlas -v

The integration test compares neighbouring tile halos across x = 0, checks a negative
coordinate against the exact column and verifies returned cave markers. Also compare
a seed in the game with the same packs, and check the map after switching seeds.

## Clairière skin

The web host reads the original GUI textures from the survival pack and Fira Mono
from the game client. The allowlist in atlas.py maps fixed URLs to local files.
It exposes neither the content directory nor arbitrary filenames. The options menu
supplies the lake and shell. The pause menu supplies the inspection frame. Button
states use the action and soft assets from styles.ron. Nine-slice widths and colour
roles live in atlas.css. If the RON layout changes, check these constants too.
The original images and font remain in the game repository.

Run the host again after updating the Atlas files. Reload the page to refresh the
stylesheet. Browser-cached pack images expire after five minutes. A missing required
asset is reported before the Cargo build.
