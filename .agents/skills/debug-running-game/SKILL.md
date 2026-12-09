---
name: debug-running-game
description: Covers debugging the running voxel MMO client from a shell without seeing the screen, through the local debug channel (cargo feature debug_remote, Bevy Remote Protocol, JSON-RPC 2.0 over HTTP on 127.0.0.1:15742 with a per-session bearer token). Includes starting the game in the background, waiting for the listening log line, exact curl calls for game/status, game/screenshot (then waiting for the PNG and viewing it), game/camera, game/key (movement, F3 chords) and game/telemetry (JSONL time series), the read-only built-ins, errors, and trace recipes (trace_chrome; Tracy only with only-localhost). Use when asked to look at the running game, reproduce a visual or gameplay bug, check what the player sees, measure frame time or chunk streaming over time, or take a screenshot of the game.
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

The line gives the address and the list of methods. A `cannot listen on 127.0.0.1:15742` warning means another program (another game instance) holds the port. The world is ready once `game/status` says `"connection": "connected"` with a `player`.

The token is in `target/debug-remote/token` (read it with `cat`, never echo it into a report). Stop the game at the end: `taskkill //IM game.exe //F` (Git Bash needs `//`), or close the window.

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

Fields: `protocol_version`, `fps`, `frame_time_ms`, `tick`, `connection` (`connecting`/`connected`/`disconnected`), `rtt_ms`, `jitter_ms`, `player` (`position` in blocks, exact `position_units` in 1/4096 block, `block`, `chunk`, `velocity` in blocks/s, `on_ground`, `coyote_ticks`, `jump_buffer_ticks`, `flying` and `can_fly` (fly mode, ADR 0026)), `facing` (`cardinal`, `yaw_deg`, `yaw_units`), `free_camera` (`enabled`, `position`, `yaw_deg`, `pitch_deg`), `target` (`block`, `face`, `name`, `distance`), `chunks` (`loaded`, `meshed`), `mesh_queue` (`pending`, `in_flight`, `finished`). Absent parts are `null`. North is -Z, east +X.

### `game/screenshot`: a PNG of the window

```sh
rpc game/screenshot '{"name":"before-fix"}'
# -> {"result":{"path":"D:\\...\\target\\debug-captures\\before-fix.png"}}
f=target/debug-captures/before-fix.png
for i in $(seq 50); do [ -f "$f" ] && break; sleep 0.2; done; ls -l "$f"
```

Then open the PNG with the Read tool. The path is returned at once; the file appears a frame or more later, complete (written as `.png.tmp` then renamed), and a previous file of the same name is deleted first, so "the file exists" means "the new capture is done". `name`: 1 to 64 ASCII letters, digits, `-`, `_` (default `screenshot-<unix ms>`). The window must not be minimized (it probably stops rendering, not verified); being unfocused is fine.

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
rpc game/key '{"keys":["F3","Digit1"]}'           # frame-time graph
```

Bevy `KeyCode` names, physical keys (`KeyW` is the key labelled Z on AZERTY). Keys go down in order, one per frame, stay down `frames` (1 to 600) frames after the last, then are released. The result says how many frames it takes. Up to 4 keys per request, 8 requests playing at once. The chords are listed by F3+H (`crates/game_client/AGENTS.md`, Debug); F4 toggles the free camera.

### `game/telemetry`: time series

```sh
rpc game/telemetry '{"action":"start","interval_ms":250}'   # -> {"path": ".../telemetry-<ms>.jsonl", ...}
sleep 5
rpc game/telemetry '{"action":"stop"}'                      # -> samples, dropped
rpc game/telemetry '{"action":"status"}'
```

One JSON object per line, each flushed at once (readable while running):

```json
{"t_ms":250,"frame":1234,"frames":15,"frame_time_ms":{"mean":16.6,"min":15.9,"max":18.2},"dropped":0,
 "diagnostics":{"client/chunks/loaded":1200.0,"client/mesh/queue":0.0,"client/net/rtt":0.4,"fps":60.1,"frame_time":16.6,...},
 "status":{ ...same as game/status... }}
```

`diagnostics` holds every Bevy diagnostic's latest value, keys sorted. Read it with Python, for example the worst frame per interval:

```sh
python -c "import json,sys; [print(d['t_ms'], d['frame_time_ms']['max']) for d in map(json.loads, open(sys.argv[1]))]" target/debug-captures/telemetry-*.jsonl
```

p99 and other statistics are computed offline from the file. `interval_ms`: 10 to 60000 (default 250).

### Read-only built-ins

`rpc.discover` (the method list), `world.query`, `world.get_components`, `world.list_components`, `world.get_resources`, `world.list_resources`, `registry.schema`, `schedule.list`, `schedule.graph`. Game types do not derive `Reflect`, so `world.query` mostly shows Bevy and lightyear components; prefer `game/status`. Mutating built-ins are removed.

## 4. Traces (no code, dev builds only)

- **Chrome trace**: `TRACE_CHROME=target/trace.json cargo run -p game --features bevy/trace_chrome`. Close the window cleanly: the closing `]` is written only on exit (a killed process leaves an unterminated array: strip the trailing comma and append `]`). Per-system durations come from the `B`/`E` pairs per `tid`. Files grow fast: keep runs short.
- **Tracy**: not wired yet. Its client listens on port 8086 on **all interfaces** by default (INV-20): only with a dev dependency `tracing-tracy = { version = "0.12", default-features = false, features = ["only-localhost"] }` next to `bevy/trace_tracy`, then `tracy-capture -a 127.0.0.1 -o run.tracy -s 15` and `tracy-csvexport run.tracy > zones.csv` (capture tool version must match `cargo tree -i tracy-client-sys`). Details: `research_notes/Debug tooling/agent_debug_channel.md` §3.

## 5. From a bug to a test

The channel finds bugs; it does not prove fixes. Turn a reproduction into a headless test (skill `testing-strategy`) that fails before the fix, as the definition of done requires.

## Pitfalls

- Never give the channel another address than loopback or ship the feature (INV-20). Never weaken the transport checks (`Origin`, `Host`, token, `Content-Type`, body size, `src/debug/remote/http.rs`): they are what keeps web pages in the developer's browser out (CSRF, DNS rebinding).
- A new method goes through `debug::remote::add_method`; never re-add a mutating built-in.
- Tunables (port, folder, intervals, limits) are in `RemoteSettings` (client `settings.ron` at step C5), never a new constant or `std::env::var`.
