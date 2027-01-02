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

To see what a change does to the land, hold it against another one:

    python tools/atlas/atlas.py --against old-worldgen.ron
    python tools/atlas/atlas.py --against ../another-checkout
    python tools/atlas/atlas.py --against-binary old-atlas

The first runs the same generator with that file in the place of the game pack's. The
second builds the other checkout and reads its own content: its code and its packs. It
needs an Atlas of the same format. The third takes a worker kept from before, on this
checkout's content. With both options, the binary runs in that folder and nothing is
built there. Every start builds the worker anew, a few seconds: checkouts may share
Cargo's target folder, and would take each other's.

Use the same pack IDs as the world. `--binary` skips Cargo for an existing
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
- Rock provinces shows which country of rock lies under each place, darker under the
  sea. The finder and the shares are then those of the provinces.
- Watersheds colours the land by the place in the sea it drains to, and draws the
  watercourses; the small ones show as one comes near. It is where the generator's own
  pass sends each of its nodes, one every `grid` blocks: a border is right within that.
  The whole world is found at once, a few seconds the first time. Areas are of land, and not weighed by the rain.
- Compare, when there is another land, shows this one, the other, or what changed: what
  is not the same has this land's colour, or blue where it is lower here and red where
  it is higher. The list says which became which. Measures are then of both, and say how much
  more this land has. Cuts, scans, pins, rare places and creatures are of the land shown, this one under What changed.
- Choose a biome, or a province, to dim other cells. The list shows the share of visible samples,
  not the whole world. Nearest visible sample searches from the crosshair. Zoom to
  one block per sample for a fine search. Narrow regions can be missed when zoomed out.
- Scan inspects 25 chunks centred on the crosshair chunk. Each orange marker is one
  opening: the open block columns that touch by a side, whatever chunks they are in,
  marked at the open column nearest their middle. The list, nearest first, says how many
  columns are open, with a + when the opening goes on past the 25 chunks. They are the
  openings `worldmap --entrances` counts. A scan replaces the last.
- Search the whole world lists what it has few of: the highest land, the deepest sea, the
  steepest side, where most biomes or provinces meet, the rarest biomes and those seen
  nowhere, the loneliest lands, the longest, widest and steepest watercourses, the mouths
  with most arms, the largest lakes, and the pools that stand alone. Click a place to go
  there. It reads one place every 64 blocks, a few seconds, and the courses' own pass: a
  biome narrower than that may be said to be nowhere, and areas are right within it.
- Creatures dims the land that is not theirs and marks where the land gives some, by the
  files of `world/spawns/` of the packs loaded. First those meant to be alone in their
  region, such as a boss, then the others. The squares are the regions their number is
  counted in. A place is drawn from the seed as the server draws it, and its biome and
  its estimated height are checked: overhangs may move the real one. Its blocks, its light and the room it has are not: nobody comes
  where these do not suit, or comes at the next of the four places tried. A server that
  limits `creature_groups_per_100_pieces` leaves some out. The land gives without counting
  those of the region: the text says how many regions have places for more than they are
  meant for. What comes in a fluid, in caves or over time has no places here.
- Cut W – E and Cut N – S, in the card of a place, open a cut through the land there:
  the real blocks, fluids and caves of the generated chunks. Drag it, scroll to zoom,
  turn it, move it by 8 blocks, or click in it to bring the map there. The line on the
  map is what it shows. Hover says the block.
- Regions measured shows, of the same regions, what they cost or how much of an ore they
  hold: blocks a chunk column, every look of the ore in every rock, with the heights it
  lies at under the map's scale. It counts what is there, in a cave's wall or not.
- Measure around makes 81 regions of 4 x 4 chunk columns, from the lowest chunk to the
  highest, each by a generator that made nothing before. A region so also pays for the
  columns beside it, which the game often has already: compare regions, and do not read
  the time as the game's. The time changes with what else the machine does. The counts
  do not. Zoomed out, each square is one region in its middle, and the squares are wider.
- Saved pins stay in this browser by origin, generator version, pack list and seed.
  Copy link stores the view and filter in a local URL. Open it with the same host
  and packs running. Pins are private to the browser. PNG exports the map canvas,
  including its marks. The sidebar is excluded.
- Navigation centres are limited to ±15 million blocks per axis. This viewer does
  not map structures or saved modifications.

## Engineering notes

The launcher's loopback-only server accepts fixed asset paths and validated numeric
requests. The Rust worker loads worldmap's content once and keeps one active seed.
One locked pipe serializes generation. The browser requests at most three tiles at
once, nearest first. Both caches are bounded and memory-only. Restart to invalidate.
The draws of the creatures are `game_worldgen::Draws`, which the server uses too.

The worker first says one line, tab-separated: the format (`atlas4`), the generator
version, the sea level, the lowest and the highest Y, then the biome, the province and
the ore IDs, and the files of creatures as `name|most|region|least`: how many a region
is meant for and its blocks a side, 0 and 0 when nobody counts them, and how many come to one place at least, each comma-separated. The host refuses another format: a change of what follows
takes a new one, in atlas.rs and atlas.py. Each stdin line is a request, its seed and
its numbers. Replies have a little-endian u32 byte length.

| Request | Reply |
|---|---|
| `tile seed x z step` | 64 by 64 cells `step` blocks apart (a power of two) plus a one-cell halo, 13 bytes each: biome u8, course u8, surface i32, three i16 climate fields scaled by 10000, province u8 (255 for none) |
| `spot seed x z` | biome u8, course u8, height i32, level i32, breach u8, province u8 |
| `mouths seed x z` | 13 bytes an opening: x i32, z i32, open columns u32, and a u8 that is 1 when the scan's edge cuts it |
| `cut seed x y z plane` | the 32 by 32 cells of the chunk of that block, on the plane of one z (0) or of one x (1): a u16 count of things, each its colour (3 bytes) and its name (u16 length, UTF-8), then a u16 a cell, from the top row down |
| `region seed x z` | of the 4 by 4 chunk columns around, in u32: microseconds, chunks filled, chunk columns sampled, columns read for features, cave fields, draws of veins; then for each ore its blocks in each layer of chunks, from the lowest |
| `sheds seed` | the blocks between two nodes of the courses' grid (u32, 0 without courses) and how many there are (u32); of each, row by row from the north-west, the node it drains to (u32, all ones in the sea); then 20 bytes a piece of watercourse: its two ends, four i32, and its width f32 |
| `finds seed` | UTF-8 lines of four, tab-separated: what was sought, what it is there, x and z, both empty for what is nowhere |
| `lives seed which` | of the creatures at that place of the first line's list: what is known of their places (u8: 0 given here, 1 in a fluid, 2 under something, 3 only over time, 4 no biome of this land is theirs), how many biomes are theirs (u16), these, a u8 each, then the places, x i32 and z i32 |

The host asks the first land or the second by the first number of its `/map/` URLs. The
openings, the ores and the look of a cut come from `examples/support/`, shared with worldmap.
The renderer shades neighbouring heights across tile boundaries. The halo never
contributes to the shares.

## Verification

    python -m unittest discover -s tools/atlas -v

To include live Rust checks after building, set ATLAS_BINARY to the absolute path
of the atlas example and repeat that command. For example in PowerShell

    $env:ATLAS_BINARY = (Resolve-Path target/release/examples/atlas.exe).Path
    py -3 -m unittest discover -s tools/atlas -v

The integration tests compare neighbouring tile halos across x = 0, a negative
coordinate with the exact column, the returned cave markers, the two planes of a cut
where they meet, a region measured twice, the watercourses with their watersheds, the
heights of the rare places and the biomes of the creatures' places. Also compare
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
