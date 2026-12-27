# game: local rules

The player's executable (ADR 0018): the client and the integrated server on its own thread. The
only crate that depends on both `game_client` and `game_server`; being binary-only, nothing can
depend on it. This file holds the crate's **rules**. How each part works, and the tests that pin
it, is in its `//!` doc and in [`DESIGN.md`](DESIGN.md): read the section you change first (it is
not loaded automatically), and update it in the same commit when the behaviour changes.

Run: `cargo run -p game` (single player). Menu loop on the real game: `cargo xtask menu-check`.
Tests: `src/integrated/tests.rs`, a headless client against the integrated server thread, real
time, bounded by a deadline; they use a temporary `VOXEL_WORLDS_DIR`.

## Assembly only (ADR 0018)

- No gameplay, network or world logic here. The client is `game_client::build_app`, the server is
  the dedicated server's code (`game_server::add_server_plugins`, `generate_world`,
  `start_netcode`). If the integrated server needs something the dedicated one does not have, add
  it to `game_server` behind a function both can call.
- The client app is built with **no registry**: it receives the world's from the server with the
  pre-game handshake over the in-memory link, as a network client does (no shortcut for the
  host). Never give the client a registry of its own.
- The seed and the worldgen settings stay in the server app (INV-21).

## Threads and lifetime (INV-04, ADR 0028)

- The server app is built **inside** its thread (`App` is not `Send`; no `unsafe impl Send`):
  only `Send` data crosses.
- The server's systems never run on Bevy's `ComputeTaskPool`, which the client's frame waits on
  (`stay_on_this_thread`): a schedule added to the server's app is added before it is called.
- No blocking work on the client's thread: the world and its database are opened in the server
  thread; the Solo menu's requests run as tasks on `IoTaskPool`, **one at a time**, and a Play
  only when none runs.
- The client connects only once the server thread reports `Progress::Started`. The server never
  waits for the client on that channel (`ProgressSender`: one message, `try_send`).
- A session's error never exits the game: it brings the client back to the title with a
  `game_client::MenuNotice` holding the reason.
- `collect_servers` joins only a thread that `is_finished`, never waiting on the main thread.
  Never join from the server thread. The thread owns its world from open to close and closes it
  whatever the outcome, so a joined thread means a saved, closed and unlocked world.
- `main` keeps every started thread's `ServerSlot` and finishes them after `App::run`.
- Server metrics and edit decisions cross through mailboxes: neither side ever waits for the
  other. A new server metric is added in both crates and in `metrics_sample`.
- `main` starts `game_server::signals::listen` first, then the log file (`log_file`): what can fail
  goes in `run`, whose error is written there. Never call `FreeConsole` or `AllocConsole`
  (catching `WM_ENDSESSION` needs `unsafe`), and never make the release build a
  windows-subsystem program without revisiting this.

## Network, host and LAN (ADR 0018)

- netcode: a random key per session, passed in memory to both apps; never `DEV_PRIVATE_KEY`.
  `max_clients` never exceeds `max_players`. Until the world is opened to LAN, `lan::LanGate`
  refuses every netcode id but `LOCAL_CLIENT_ID`.
- The host's link is spawned with `game_server::HostLink`; no UDP link can carry the marker. The
  integrated server inserts `game_server::LanIdentities` (never on a dedicated server).
- Opening to LAN keeps its order (`lan::open`): nothing may fail after the UDP opening but the
  token service's start, and `LanGate` opens last. An announcement failure never closes LAN.
- The LAN address and code go to the host's screen only, never to `info` logs; a failure is
  logged at `warn` by its kind.
- `serve_lan_commands` never runs while stopping; `close_lan_on_stop` never waits and closes the
  gate.
- The `dev` feature (the public dev key) is never a default, never shipped.

## Worlds, content and settings

- Each world plays with its own packs (ADR 0072): a set of packs is loaded once per run through
  `contents::Contents`, but for the bodies, which each Play reads again (`to_play`, ADR 0055),
  never on the client's thread once the window is open. Never keep one with
  a pack missing, and never remove blocks by a kept one (`read_now`). A world whose packs
  do not load is listed unreadable and refused at open, its content never scanned.
- A chosen world opens with `WorldSettings::existing_only`: a world deleted since the list was
  shown is refused, never made again. A world missing content, whose spawn chunks cannot be read,
  or whose land an older generator made, plays only with the panel's token.
- The integrated server's configuration file is never created; the player's settings are the
  standalone client's `client.ron`.
- The integrated server inserts nothing for flight: the host is the owner, and `mossholm.fly` is a
  cheat (`game_server::insert_world_rules`, called after `add_server_plugins`).
- Only an explicitly set `streaming_radius` caps the single player's view distance.

## Where to look

| Area | Code | `DESIGN.md` section |
|---|---|---|
| Server thread, start, stop, slots, metrics, edit decisions | `src/integrated.rs`, `src/integrated/` (`thread.rs`, `slot.rs`, `metrics.rs`) | Threads and lifetime; Server features in single player |
| Stop requests, configuration, content | `src/main.rs` | Threads and lifetime; Configuration, content and worlds |
| Log file | `src/log_file.rs` | Threads and lifetime |
| Title, Solo menu adapter, world list | `src/solo.rs` | Configuration, content and worlds |
| Open to LAN, gate, invitations, announcer | `src/lan.rs` | Network and the host |
| Netcode key, host link, fly, view distance | `src/integrated.rs`, `src/integrated/thread.rs` | Network and the host; Server features in single player |
| Tests | `src/integrated/tests.rs`, `src/integrated/tests/` | Tests |
