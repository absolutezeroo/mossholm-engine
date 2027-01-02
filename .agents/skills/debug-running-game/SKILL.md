---
name: debug-running-game
description: Use when asked to look at the running game, take a screenshot, reproduce a visual or gameplay bug, check what the player sees, measure frame time or chunk streaming, compare two builds' frame pacing, or drive the menus. Covers the debug_remote channel (curl calls, status, screenshot, camera, key, look, menu, telemetry), fly-bench, menu-check, traces.
---

# Debugging the running game (agent channel)

The client can serve a local JSON-RPC channel (ADR 0027, `crates/game_client/src/debug/remote.rs`). It is **dev only**: the cargo feature `debug_remote`, never a default, bound to `127.0.0.1` only. Everything below works from Git Bash on Windows with `curl`.

## 1. Start the game and wait until it listens

```sh
# From the repository root (the capture folder is relative to the working directory).
cargo run -p game --features debug_remote > target/game.log 2>&1 &
# Wait for the line (first build: several minutes). Then retry curl until it answers.
until grep -q "debug remote listening" target/game.log; do sleep 2; done
grep "debug remote listening" target/game.log
```

**Without a window** (ADR 0054), so that the computer stays free: put `(version: 1, remote: (offscreen: true))` in a `client.ron` of your own and name it in `VOXEL_CLIENT_CONFIG` (with a throwaway `VOXEL_WORLDS_DIR`). The game draws into an image, `game/screenshot` reads it, and keys and clicks work as in a window, whatever has the focus. Prefer it, except for what only a real window has: focus, resizing, full screen, vsync, frame pacing.

The line gives the address and the list of methods. A `cannot listen on 127.0.0.1:15742` warning means another program (another game instance) holds the port. The world is ready once `game/status` says `"connection": "connected"` with a `player`.

The token is in `target/debug-remote/token` (read it with `cat`, never echo it into a report). Stop the game at the end: `pkill -x game` (on Windows `taskkill //IM game.exe //F`, Git Bash needs `//`), or close the window.

## 2. Calling a method

Every call is an HTTP POST with a JSON-RPC 2.0 body, `Content-Type: application/json` and the session's bearer token, which the game writes to `target/debug-remote/token` at startup (a new one each run: re-read it after a restart). Define a helper:

```sh
rpc() { curl -s -X POST http://127.0.0.1:15742   -H "Content-Type: application/json"   -H "Authorization: Bearer $(cat target/debug-remote/token)"   -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"$1\",\"params\":${2:-null}}"; echo; }
```

The transport refuses, before the game sees it, any request that is not `POST` (405), carries an `Origin` header (403), has a `Host` other than `127.0.0.1:15742` or `localhost:15742` (403), lacks the right token (401), is not `application/json` (415), or has no `Content-Length` (411) or a body over 64 KiB (413). The answer body says which rule failed. Never print the token into logs or reports.

A success is `{"jsonrpc":"2.0","id":1,"result":...}`; a failure is `{"jsonrpc":"2.0","id":1,"error":{"code":...,"message":...}}`: `-32602` bad parameters (the message says which), `-32601` unknown or pruned method, `-32603` internal error. Unknown fields are rejected, so a typo is reported. Handlers run once per frame, after `Last`.

## 3. Methods

### `game/status`: what the F3 overlay shows

```sh
rpc game/status
```

Fields: `protocol_version`, `fps`, `frame_time_ms`, `renderer` (graphics API and card), `tick`, `connection` (`connecting`/`connected`/`disconnected`), `rtt_ms`, `jitter_ms`, `player` (`position` in blocks, exact `position_units` in 1/4096 block, `block`, `chunk`, `velocity` in blocks/s, `on_ground`, `coyote_ticks`, `jump_buffer_ticks`, `flying` and `can_fly` (fly mode, ADR 0026), `fly_speed_level`, `fly_speed_requested`, `max_fly_speed`, `fly_speed_scale` and `fly_top_speed` in blocks/s (fly speed level, mouse wheel while flying, ADR 0026 amendment)), `facing` (`cardinal`, `yaw_deg`, `yaw_units`), `free_camera` (`enabled`, `position`, `yaw_deg`, `pitch_deg`), `target` (`block`, `face`, `name`, `distance`), `holding` (the block a right click places: the block bar's selection, or `null`), `inventory` (`revision`, `null` before the server told anything, and `stacks`: `slot`, `name`, `count`, `wear`), `chunks` (`loaded`, `meshed`), `view_distance` (`requested`, `granted` by the server or `null` until it answers, `effective`: what the fog follows), `mesh_queue` (`pending`, `in_flight`, `finished`), and in single player only `server`, the integrated server's last sample (absent against a remote server): `tick`, `ticks` (server ticks folded into this sample), the slowest of them in ms (`tick_ms`, `period_ms`, `receive_ms`, `simulation_ms`, `update_ms`, `send_ms`), `fixed_steps`, `slow_ticks` (over `slow_tick_ms` since the start), `clients`, `chunks` (`loaded`, `generating`, `generated`, `read` (from the world database), `load_failures`, `quarantined` (both should stay 0), `in_flight`, `sent`, `sent_bytes`), `edits` (`accepted`, `rejected`), `acquire` (running totals per bucket: `lookup_waits` by database wait under 1 ms, 1 to 5, 5 to 33, 33 and over; `updates` by server updates from an acquire's start to its integration, 1, 2, 3 and more: the share in 1 is the "no update added" check). Telemetry lines carry the same `status`, so a server stall shows next to the client's frame times; the element `server_graph` of F3 draws `server/tick/ms`. Absent parts are `null`. North is -Z, east +X.

### `game/screenshot`: a PNG of the window

```sh
rpc game/screenshot '{"name":"before-fix"}'
# -> {"result":{"path":"/.../target/debug-captures/before-fix.png"}}
f=target/debug-captures/before-fix.png
for i in $(seq 50); do [ -f "$f" ] && break; sleep 0.2; done; ls -l "$f"
```

Then open the PNG with the Read tool. The path is returned at once; the file appears a frame or more later, complete (written as `.png.tmp` then renamed), and a previous file of the same name is deleted first, so "the file exists" means "the new capture is done". `name`: 1 to 64 ASCII letters, digits, `-`, `_` (default `screenshot-<unix ms>`). The window must not be minimized (it probably stops rendering, not verified); being unfocused is fine; without a window (section 1) it is the image the game draws into.

### `game/camera`: look somewhere

```sh
rpc game/camera '{"position":[10,90,-20],"look_at":[0,64,0]}'   # free camera, aimed at a point
rpc game/camera '{"position":[0,120,0],"yaw":0,"pitch":-90}'      # straight down; yaw 0 = north (-Z), 90 = west
rpc game/camera '{"free":false}'                                  # back to the player
```

Switches the F4 free camera on if needed. Positions in blocks; `yaw`/`pitch` in degrees (pitch within ±90, > 0 looks up); give either `yaw`/`pitch` or `look_at`. Omitted fields keep the current value. It only sees chunks the server streams around the player (INV-18): to look far away, move the player instead. A screenshot asked for right after shows the new view.

### `game/key`: press keys

```sh
rpc game/key '{"keys":["F3","KeyG"]}'             # chord F3+G (chunk borders)
rpc game/key '{"key":"KeyW","frames":60}'         # walk forward ~1 s at 60 FPS
rpc game/key '{"key":"Space"}'                    # jump
rpc game/key '{"keys":["F3","F6"]}'               # what F3 shows, opened then closed (below)
rpc game/key '{"keys":["ShiftLeft","KeyW"],"duration_ms":5000}'   # sprint forward 5 s of real time
```

Bevy `KeyCode` names, physical keys (`KeyW` is the key labelled Z on AZERTY). `MouseLeft`, `MouseRight`, `MouseMiddle`, `MouseBack` and `MouseForward` are the mouse buttons: a script breaks and places blocks with them (`{"key":"MouseLeft"}` first: it grabs the cursor, which an edit needs, with the window focused; then `MouseRight` places the held block on the targeted face). Keys go down in order, one per frame, stay down `frames` (1 to 600, default 1) frames after the last, or `duration_ms` (1 to 60000) of real time, then are released. Give one or the other. The result says how many frames it takes (`{"frames":4}`) or echoes the duration (`{"duration_ms":5000}`).

Movement advances per 30 Hz simulation tick, not per frame: 60 frames is 1 s at 60 FPS but 0.5 s at 120 FPS, so the player moves half as far. Use `duration_ms` whenever a distance matters (repro steps, benchmarks): the release comes at the first frame past the duration, so the hold is exact to a frame. Up to 4 keys per request, 8 requests playing at once. The chords are listed by F3+H (`crates/game_client/AGENTS.md`, Debug); F4 toggles the free camera.

### `game/look`: set the movement heading

```sh
rpc game/look '{"yaw":90}'                 # face west; W now moves the player west
rpc game/look '{"yaw":0,"pitch":-20}'      # north, looking slightly down
```

Turns the player's orbit camera, as the mouse does; its yaw is the direction the movement keys move the player. `yaw` in degrees (required, same convention as `game/camera`: 0 = north, -Z, 90 = west), `pitch` in degrees within -80 to 60 (optional, > 0 looks up). Returns `yaw_deg`, `pitch_deg` and `yaw_units` (`game/status`'s `facing.yaw_units`). Grabbing the cursor (a click in the window) gives the mouse back the camera.

### `game/fly`: noclip and fly speed

```sh
rpc game/fly '{"noclip":true,"speed":4}'   # -> {"noclip":true,"speed":4}
```

Sets the local player's noclip wish and requested fly speed level (-4 to 6, clamped) as `/noclip` and the mouse wheel would; both stay wishes: the simulation noclips only while flying with the server's grant (a world that allows cheats) and caps the level at `max_fly_speed`. Without parameters it reports.

### `game/sounds`: what is heard

```sh
rpc game/sounds   # -> {"card":false,"room":{"open":0.7,...},"now":[{"sound":...,"loud":...,"tones":...,"echo":[...]}],"recent":[...]}
```

For whoever cannot hear: each sound now, from where it is heard, how loud, the highest tones that walls leave (Hz), the
three echoes. It works without a window, where no card is opened. `/sound pack:name [x y z]` starts one.

### `game/sky`: set the sky

```sh
rpc game/sky                                              # -> {"level":1.0,"tint":"#ffffff","zenith":...}
rpc game/sky '{"level":0.12,"tint":"#a9bbff"}'            # a dark night
rpc game/sky '{"level":0.12,"darkness":0.03}'             # the same, with darker caves
rpc game/sky '{"level":0.6,"tint":"#ffd2a8","zenith":"#4c5cae","horizon":"#a58fc0","lit":"#ff9c6e","lit_yaw":90}'  # dusk
rpc game/sky '{"reset":true}'                             # full day again
```

`level` (0 to 1): what the light of an open sky is worth, in linear light; `tint`: its colour; `zenith`, `horizon`, `lit`: the sky's colours high up, at the horizon, and at the horizon on the lit side (`horizon` alone sets `lit` too), which the fog takes; `lit_yaw`: that side in degrees, 0 north, 90 west; `horizon_degrees` (5 to 90): how high the zenith's colour is reached; `darkness` (0 to 1): the light left where neither the sky nor a block lights. What is not given stays as it is. The title keeps its own sky. It holds until the next call: use it to look at an hour, and to keep the sky still while comparing two builds or two screenshots.

### `game/telemetry`: time series

```sh
rpc game/telemetry '{"action":"start","interval_ms":250}'   # -> {"path": ".../telemetry-<ms>.jsonl", ...}
sleep 5
rpc game/telemetry '{"action":"stop"}'                      # -> samples, dropped
rpc game/telemetry '{"action":"status"}'
```

One JSON object per line, each flushed at once (readable while running):

```json
{"t_ms":250,"frame":1234,"frames":15,"frame_time_ms":{"mean":16.6,"min":15.9,"max":18.2},"frame_times_ms":[16.4,16.9,...],"dropped":0,
 "diagnostics":{"client/chunks/loaded":1200.0,"client/mesh/queue":0.0,"client/net/rtt":0.4,"fps":60.1,"frame_time":16.6,...},
 "status":{ ...same as game/status... }}
```

`frame_times_ms` lists each frame time of the interval (to the µs), so percentiles are exact. `diagnostics` holds every Bevy diagnostic's latest value at the sample, keys sorted: `fps`, `frame_time`, `client/mesh/queue`, `client/mesh/uploads`, `client/mesh/upload_ms` (main-thread ms of this frame's mesh uploads), `client/mesh/vertices` and `client/mesh/triangles` (all chunk meshes), `client/mesh/light_vertices` (those of these vertices that take 8 bytes, the others taking 12: ADR 0090), `indices` and `wide_indices` (those that take 4 bytes), `client/chunks/loaded`, `client/chunks/meshed`, `client/chunks/visible` (chunk entities in the camera's frustum), `client/net/rtt`, `client/net/jitter`, lightyear's, and with `debug_remote` the GPU and CPU time of each render pass, `render/<pass>/elapsed_gpu` and `elapsed_cpu` in ms (Bevy's `RenderDiagnosticsPlugin`, `DebugSettings::gpu_timings`; a few frames late; GPU times need Vulkan or DX12). Read it with Python, for example the worst frame per interval:

```sh
python -c "import json,sys; [print(d['t_ms'], d['frame_time_ms']['max']) for d in map(json.loads, open(sys.argv[1]))]" target/debug-captures/telemetry-*.jsonl
```

p99 and other statistics are computed offline from the file (`cargo xtask fly-bench --compare <file.jsonl>` prints them for any telemetry file). `interval_ms`: 10 to 60000 (default 250).

### `game/menu`

The menus as a player sees them (steps M0-4b and M0-6): `{"state":"title","screen":"main","phase":null,"notice":null,"buttons":[{"name":"quit","disabled":false},{"name":"solo","disabled":false}]}` (`state`: `title`, `session`, `leaving`; `screen` on the title: `main`, `solo`, `create_world`, `multiplayer`, `options`, and in game `pause` while the pause menu is open, `options` once opened from it (`game/key {"key":"Escape"}` opens it); `phase` in a session: `offline`, `connecting`, `awaiting_announce`, `loading_content`, `in_game`). `{"fill":{"field":"world-name","text":"My World"}}` types into a form field (`world-name`, `seed`, `server-address`; `console`: the line of the open console, so a command is `game/key {"key":"KeyT"}`, this with `"/time set night"`, then `game/key {"key":"Enter"}`), `{"set":{"setting":"video.fov_degrees","value":"90"}}` gives a value to a row of the open options (the answers list them in `settings` with their `value` and `error`; pages are the buttons `tab:video`, `tab:controls`, `tab:keys`, `tab:advanced`), `{"activate":"solo"}` presses a button by its name (`solo`, `multiplayer`, `join`, `cancel-loading`, `resume`, `open-lan` (a world this game runs), `quit-to-title`, `quit`, `new-world`, `back`, `play:<world id>`, `delete:<world id>`, `confirm-delete`, `cancel-delete`, `create`, `cancel`, `options` and on that screen `tab:video`, `tab:controls`, `tab:advanced`, `level:next`, a switch by its setting (`orbit_camera.first_person`), `reset:<setting>`, `undo-changes`, `done`; the `Activate` a click triggers; a missing or disabled button is an error), `{"leave":true}` leaves the session (`LeaveSession`, as the pause menu's `quit-to-title`). `misplaced` in the answer names each button that is out of the window, cut or under another, with why; empty when all is well (a menu that is opening may have some for an instant). The answer shows the screen before the request acted: poll it to see the next state.

### `game/memory`: what fills the graphics card

```sh
rpc game/memory
```

`graphics` is wgpu's own account: `allocated_mib` (in use), `reserved_mib` (taken from the card, in blocks given back only once empty: far above `allocated_mib` means blocks half empty) and the largest users by label, numbers as `#` (null where the backend keeps no account); `nvidia-smi` shows the reserved figure plus the driver's. `terrain` is the chunk meshes by bucket and by height in chunks, with those cave culling hides. It walks everything: call it every few seconds at most.

### Triangles: which block makes the land heavy

The panel `triangles` of F3, and `triangle_heat`, which colours each chunk by what it draws (blue to red, red from `debug.triangle_heat`). From a shell, show the panel as [below](#what-f3-shows-from-a-shell), then read `triangles` in `game/status`: the chunks in view by bucket and by distance (`rings`), what the card counted of each pass (`passes`: `sent`, `on_screen`), and block by block what is drawn, what it would be unmerged, and what occlusion and light keep from merging (`by_occlusion`, `by_light`). Wait until `counted.chunks` reaches `in_view.chunks` before comparing blocks. Counting meshes chunks again in the background: never during a measure of frame times.

### `game/merging`: why the faces of a chunk do not merge

```sh
rpc game/merging '{"block":[12,64,-7]}'     # its chunk, and each merged face this block is in
rpc game/merging '{"chunk":[0,2,-1]}'       # in chunks
```

`chunk`: `faces` seen, `quads` they are drawn with, `others` (shapes and fluids, not explained), and `stopped`, the blocks of side each thing stops, a side between two faces counted once: `nothing past it` (the land ends), `edge of the chunk`, `another picture`, `another tint`, `corner shade`, `light`, `shade and light`, `alike, no rectangle` (the only one another way to merge could win back). `faces`, with `block`: where each begins (`from`), its `span` along x, y and z, and its `sides`, with what stops each part and the block `beyond`. It works for any loaded chunk whose neighbours are loaded too, with nothing shown on the screen. To compare two builds or two settings, ask the same chunks of both. On a picture, show `debug_screen.merged_faces` first (below).

### `game/light`: why a place is dark, or lit wrongly

```sh
rpc game/light '{"block":[12,64,-7]}'                # the cell, not the block whose face you look at
rpc game/light '{"block":[12,64,-7],"radius":16}'    # checked farther around
```

Ask it before you call a dark patch of a picture a bug. `cell.light`: red, green, blue, sky, 0 to 15, as the meshes read them, the sky at noon. `cell.ways`: where the strongest colour and the sky's light come from, and `taken`, the blocks that took some on the way, by `dampens` or `sky_cap` of their file. `cell.sides`: what enters by each side, or the block that hides it. `check`: whether the light around is the one its blocks give; `wrong` above 0 while `awaited` is 0 is a defect of the light, and `first` says where. A dark place with `wrong` at 0 is lit as its blocks say. `creatures` is another light, the server's: in single player, for the cell on the block aimed at, with `debug_screen.light` shown; elsewhere `/why x y z`. On a picture, show `debug_screen.light_levels` first (below).

### What F3 shows, from a shell

Lines, graphs, panels and views have no chord but F3+G (chunk borders) and F3+B (collision boxes): each is a row of the Debug page of the options, `debug_screen.<element>`, worth `never`, `with_f3` or `always` (the elements: `crates/game_client/src/debug_options/shown.rs`). In game:

```sh
rpc game/key '{"keys":["F3","F6"]}'                                              # the page opens
rpc game/menu '{"set":{"setting":"debug_screen.triangles","value":"always"}}'
rpc game/key '{"keys":["F3","F6"]}'                                              # back to the game
```

It is written to `client.ron`: set it back to `never` once done, or press `{"activate":"debug-default"}` on that page.

### `game/capture`: where the time goes (ADR 0077)

```sh
rpc game/capture '{"action":"start"}'
sleep 20
rpc game/capture '{"action":"stop"}'     # -> files: {trace, summary}
rpc game/capture '{"action":"status"}'   # -> "written": true once they are whole
cargo xtask profile                      # the last capture's summary
cargo xtask profile --query frames --query journeys
cargo xtask profile --compare before.txt after.txt   # what changed between two captures
```

At the keyboard, **F3+P** starts and stops the same capture and says on the screen where it was written.

In the ordinary `debug_remote` build. **Read the summary first**: the slowest frames and what ran in them, each scope's count and percentiles, how busy each pool of threads was and how long its tasks waited, each stage of a chunk's arrival and of its mesh, the meshes made for nothing, the cores each group of threads used (Linux), the systems (`client`, `render`, `server`) and the passes of the graphics card that took the most time. In single player it holds the server too: its ticks, and each chunk's way to the world (`server chunk`). `--query` takes a name of `perf/queries/` or your own SQL (Perfetto's `trace_processor_shell` in `target/tools/` or in the `PATH`). `.pftrace` opens in `ui.perfetto.dev`. A capture keeps the last `remote.capture_events` events of each thread and says how many it lost. To see one more piece of work, put a `Measure` where it is done.

### `game/profile`: what a system's own time does not show

A capture times every system already. This needs another build, for commands applied, run conditions, observers and render nodes.

```sh
rpc game/profile '{"action":"start"}'
sleep 20
rpc game/profile '{"action":"stop","top":40}'
```

Sums each `tracing` span's time in the game while recording (a layer installed by `build_app`, `debug_remote` only): no file, no port. Bevy makes a span per system only with its `trace` feature, so build `cargo build -p game --profile profiling --features debug_remote,bevy/trace` (its own `CARGO_TARGET_DIR`, e.g. `target/trace`, keeps the plain profiling build); without it `system_spans` is `false`. `stop` answers `frames`, `seconds`, and three groups sorted by time, each row `label`, `ms_per_frame`, `calls_per_frame`, `mean_us`, `max_us`: `systems` (the client's, `system: <path>`), `server` (the integrated server's, same process), `other` (schedules, the executor, render nodes: they contain systems, never add them up with them). `status` says whether it records. Spans cost a little even when not recording (a `trace` build is for attribution, never for frame pacing: compare frame times with a build without it). A Chrome trace (`bevy/trace_chrome`) cannot do this: at view distance 32 it wrote 1.8 GB for the first 12 s and lost the rest.

### Read-only built-ins

`rpc.discover` (the method list), `world.query`, `world.get_components`, `world.list_components`, `world.get_resources`, `world.list_resources`, `registry.schema`, `schedule.list`, `schedule.graph`. Almost no game type derives `Reflect`, so `world.query` mostly shows Bevy and lightyear components; prefer `game/status`. Mutating built-ins are removed.

## 4. Fly benchmark: two builds, same flight (`cargo xtask fly-bench`)

A scripted flight through freshly streamed terrain, to compare frame pacing before and after a change (`reports/Rendering performance.md`). Std only, it talks to the channel itself (the token is read from the file, never printed).

```sh
cargo build -p game --profile profiling --features debug_remote   # release + symbols, never --features dev
cargo xtask fly-bench target/profiling/game --label before
# ...apply the change, rebuild...
cargo xtask fly-bench target/profiling/game --label after
cargo xtask fly-bench --compare target/fly-bench/fly-before-*.jsonl target/fly-bench/fly-after-*.jsonl
```

For machines at work rather than land that streams in (signals, pistons, falling water, lamps, complex shapes), fly over a scene of `perf/scenes/`:

```sh
cargo xtask bench-world all                                # once, and again when a scene or a format changes
cargo xtask fly-bench target/profiling/game --suite --label before      # every scene, side by side (4 to 5 minutes)
cargo xtask fly-bench target/profiling/game --world water --still --capture --label before   # one of them, looked into
```

| Scene | What works there without end |
|---|---|
| `signals` | 1,568 lines of wire, about 18,000 cells, that change strength up to four times a second |
| `lamps` | 6,160 lamps that go on and off: light worked out again and again |
| `pistons` | 2,016 pistons that push and pull: blocks written, chunks meshed, moving parts drawn |
| `water` | 196 sources that a gate opens and closes: water falls, spreads over some hundred cells each, drains |
| `items` | 4,032 stacks that fans and belts take round for ever, 3,360 at rest |
| `machines` | some of each, with houses and shapes that do not merge |

The table's `server/work/...` rows say what the server did each second, and what waited. A server holds each mechanism to so much a tick (`fluid_updates_per_tick` 256, `lying_moved_per_tick` 512...): where what waits stays high, the limit is what was measured, and `--server "fluid_updates_per_tick: 2048"` lifts it for a run. `server/tick/slow in all` counts the ticks over `slow_tick_ms`; the telemetry reads the server once per line, so the slowest tick is in a `--capture`, not in `server/tick/ms`.

Machines have chunks meshed again for ever: the run begins once no chunk more is meshed for 5 s, not when the queue is empty. `--still` stays in the air at the scenes' place, `perf/place.json`: one position (of the feet), yaw and pitch for all of them, high over the south edge of what they lay, looking north and down, all of it in the picture (view distance 12 unless told otherwise). The player flies there by itself, through everything; `--rise-ms`, `--descend-ms`, `--yaw` or `--pitch` leave it over the spawn instead, as runs before 2026-12-27 were: compare none of those with a run from the place. To find another place, play a copy by hand (`VOXEL_WORLDS_DIR=target/fly-bench/worlds target/profiling/game`, F3 gives XYZ and Facing). Scene `items` changes the settings that would hide most of it (`bench_world::settings_of`: told of and drawn beyond 128 blocks, 4,096 moved a tick) unless `--server` or `--client` is given. `bench-world all` leaves `land` as it was made. What is measured is the server's tick, the light and the meshes that machines ask for again and again. Without it, the flight leaves the scene in a few seconds. Each run takes a fresh copy of the world made: compare two builds on the same one. For terrain that streams in, `bench-world land` keeps the generated land as it is that day, and `--world land --noclip --fly-speed 6 --view-distance 32` flies over it, generated again each time and never moved by a change of `worldgen.ron` (`--fresh` alone follows it). `bench-world --worlds DIR` puts one where you can walk in it by hand.

What it does: refuses to start if something already listens on the port; starts the executable from the workspace root (log in `target/fly-bench/game-<label>-<ms>.log`) on worlds of its own (`target/fly-bench/worlds`, never the player's) and a `server.ron` of defaults of its own (`target/fly-bench/server.ron`: the integrated server grants up to 32 chunks whatever the repository's file says) and a `client.ron` of its own (`target/fly-bench/client.ron`: no VSync, no frame rate limit, whatever yours says); waits for `debug remote listening`; opens the world `bench-<seed>` through the title's menus (`game/menu`: Solo, then Play, or New world with that name and seed and cheats allowed, the host's flight being a cheat); waits for a connected player allowed to fly with an empty mesh queue; starts telemetry (100 ms); `game/look` to the heading; double taps Space until `player.flying`; with `--noclip` or `--fly-speed N` sets them through `game/fly`; holds Space `--rise-ms` (default 4000, about 30 blocks), then left Ctrl `--descend-ms` (default 0); holds Shift+W for `--seconds` (1 to 60, default 60) with `duration_ms`; stops telemetry and kills the game. It keeps the flight's telemetry lines in `target/fly-bench/fly-<label>-<ms>.jsonl` and prints, for the flight only: mean, p50, p95, p99 and worst frame time, frames over 33 ms, horizontal distance and speed, climb, chunks loaded and meshed (first -> last), and the mean or last and max of `client/mesh/upload_ms`, `client/mesh/queue`, `client/chunks/visible`, vertices, triangles and every `render/*/elapsed_gpu`.

Options: `--yaw` (default 0, north), `--pitch` (default -20), `--interval-ms`, `--seed` (default 42: world `bench-N`; later runs fly over what earlier ones saved), `--fresh` (delete that world first: freshly generated terrain), `--noclip` (terrain never stops the flight; an unloaded chunk still does), `--fly-speed N` (-4 to 6; default 2, 44 blocks per second), `--rise-ms N` (default: 120 blocks up, over trees and hills), `--descend-ms N` (with `--noclip`, an underground flight through rock and caves), `--view-distance N` (2 to 32, `VOXEL_VIEW_DISTANCE`; at 32 the flight is judged against the `fly-bench` budgets of `perf/budgets.json` and fails when one is passed), `--client "meshing: (mesh_threads: 4)"` (sections added to the bench's `client.ron`: two settings compared with one build), `--offscreen` (no window, a 1280x720 image: compare such flights among themselves), `--capture` (records the flight with the profiler and prints its summary: where frames, threads and meshes spent their time), `--profile` (each system's time over the flight through `game/profile`, a `bevy/trace` build: the top systems printed and the table kept in `target/fly-bench/profile-<label>-<ms>.json`; `cargo xtask fly-bench --compare-profile a.json b.json` sorts the changes), `--port` (default 15742), `--ready-timeout-s` (default 300). `cargo xtask help` lists them. The extremes of 2026-12-21 (`reports/Performance baseline.md`): `--fresh --noclip --fly-speed 4 --view-distance 32 --rise-ms 6000 --seconds 40` over the surface, `--rise-ms 0 --descend-ms 4000` under it. Leave the mouse alone while the window is open: in flight its wheel sets the speed level (the bench refuses to start when it moved, and warns when the speed or the heading changed on the way; the table's `fly speed level` row tells old flights apart). Nothing else may work meanwhile, another session's `cargo check` included: on Linux the bench warns when other programs took more than two cores and names them, and the table's `others over 2 cores` row tells for how long. The first flight on a new machine state may stall on chunks not loaded yet: run three and compare the distance (equal distances, comparable runs).

Reading the results:
- Run the builds alternately (A B A B A B) on an idle machine and keep a change only if its gain exceeds the spread between runs of the same build (skill `performance-profiling`).
- Keep the game window focused and leave the mouse alone: an unfocused Bevy window updates at 60 Hz at most (`WinitSettings::game`). The row `held to a rate` says when the frames kept to a fixed one (that, or a driver that forces VSync): their mean and percentiles are then not the game's work, and only the frames over 33 ms still say something. Telemetry files of before 2026-12-25 were recorded with the player's own settings, or at 60 per second without a window.
- Compare the distance: the same `duration_ms` gives the same ticks, so the same distance, unless the player hit terrain or an unloaded chunk (flight stops there, collisions stay on). A shorter distance means the two runs did not cross the same terrain; the row `longest stop` says how long something held the player, and past a second the flight is not to be compared. Flights of before 2026-12-26, slower and at 30 blocks up, are not comparable with those after either.
- Dev builds (`opt-level = 1` for our crates but `game_voxel` and `game_worldgen`) multiply main-thread costs: use them to find hot spots, not to judge pacing.

## 4b. Menu check: the title screen loop on the real game (`cargo xtask menu-check`)

```sh
cargo build -p game --features debug_remote
cargo xtask menu-check target/debug/game              # a window for about a minute: ask first
cargo xtask menu-check target/debug/game --offscreen  # no window (remote.offscreen in client.ron, ADR 0054)
```

Starts the game on a throwaway worlds folder (`target/menu-check/worlds`, cleared first) with a throwaway `client.ron` (the player's own worlds and settings are untouched) and plays the loop a player would: title (Solo and Quit offered), Options (the field of view and a second jump key changed, both found in `client.ron`; then the largest words with contrast, there and on the title, and back; pictures `menu-*-largest-words`), Solo (an empty list), New world (name `Menu Check` and seed `12345` typed with `fill`), Create, the world listed, Play, wait for `in_game`, a player and the meshed terrain, in round 1 the inventory opened with its key and a button of it pressed (`menu-4-inventory*`), leave (round 1 through Escape and the pause menu's `quit-to-title`, screenshot of the pause; round 2 with `leave`), title without a notice, Solo and Play again on the same world (it was saved, closed and unlocked), leave, Delete and its confirmation, the list without it and its folder gone from the disk, Back, Quit; then the game must exit with success and log no `ERROR` line (the Vulkan loader's messages about the machine's graphics layers, `wgpu_hal::vulkan::instance`, are counted apart: other software's overlays, not the game). At each step, a button still out of the window, cut or under another after 3 seconds fails the run (`menu-misplaced.png` shows it). Screenshots `target/debug-captures/menu-*.png` (title, options, form, list, in game twice, the pause, the list after the deletion): look at them. It opens the game window for about a minute: ask the user first. Run it after a change to the menus, the session lifecycle or the integrated server.

## 5. Traces (no code, dev builds only)

- **Chrome trace**: `TRACE_CHROME=target/trace.json cargo run -p game --features bevy/trace_chrome`. Close the window cleanly: the closing `]` is written only on exit (a killed process leaves an unterminated array: strip the trailing comma and append `]`). Per-system durations come from the `B`/`E` pairs per `tid`. Files grow fast: keep runs short.
- **Tracy**: not wired yet. Its client listens on port 8086 on **all interfaces** by default (INV-20): only with a dev dependency `tracing-tracy = { version = "0.12", default-features = false, features = ["only-localhost"] }` next to `bevy/trace_tracy`, then `tracy-capture -a 127.0.0.1 -o run.tracy -s 15` and `tracy-csvexport run.tracy > zones.csv` (capture tool version must match `cargo tree -i tracy-client-sys`). Details: `research_notes/Debug tooling/agent_debug_channel.md` §3.

## 6. From a bug to a test

The channel finds bugs; it does not prove fixes. Turn a reproduction into a headless test (skill `testing-strategy`) that fails before the fix, as the definition of done requires.

## Pitfalls

- Never give the channel another address than loopback or ship the feature (INV-20). Never weaken the transport checks (`Origin`, `Host`, token, `Content-Type`, body size, `src/debug/remote/http.rs`): they are what keeps web pages in the developer's browser out (CSRF, DNS rebinding).
- A new method goes through `debug::remote::add_method`; never re-add a mutating built-in.
- `game/key {frames}` makes distances depend on the frame rate: compare builds with `duration_ms` (or `cargo xtask fly-bench`).
- Tunables (port, folder, intervals, limits) are in `RemoteSettings` (`remote` section of the client's `client.ron`), never a new constant or `std::env::var`.
