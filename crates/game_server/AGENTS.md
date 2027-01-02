# game_server: local rules

Headless, authoritative server (Bevy without rendering, a fixed-step loop), meant to face the
Internet one day: it owns the whole world state. This file holds the crate's **rules**. How each
module works, and the tests that pin it, is in its `//!` doc and in [`DESIGN.md`](DESIGN.md):
read the section of the module you change first (it is not loaded automatically), and update it
in the same commit when the behaviour changes.

Run: `cargo run -p game_server` (listens on `127.0.0.1:5000`; writes `server.ron` and creates
`worlds/default/` in the working directory). Every setting with its range: the
repository's `config/server.ron.example` (generated: `cargo xtask config-template`).
In-process client and server tests: `tests/connection/`, one test binary with one module per
topic and the shared harness in `support.rs` and `support/` (a new file under `tests/` is one more binary
linking the whole server: add a module instead); schedule order: `tests/schedule.rs`.
The library's modules are private: what a binary, an example or a test outside `src/` needs gets a
targeted `pub use` in `lib.rs`.
The top-level modules have an order, `crates/xtask/src/deps_check/domain_order.txt`: one uses only those
before it (`cargo xtask deps-check`). A new one gets its line there. Before listing a link that goes up, pass
the value as an argument, or move what is needed to the lower one.

## Client input (INV-01, INV-02, INV-18, INV-28)

- Every client message is validated before it touches state: the session bound to the link
  (never an id the client supplies), ownership, range, cooldowns measured on the server, state,
  and a rate (token bucket per link and per message type). Checklist: skill
  `server-authority-review`.
- `intents::read_intents` is the only reader of `ClientIntent` (edit requests wait on their link,
  `HeldEdits`, for the edit systems, `edit::systems`), and its `match` has no `_`
  arm. A tick a client names only delays its request, within a bound (ADR 0070): it never
  buys a faster rate or an older state. A link without a player is read by `read_intents_without_player`: never leave a link's
  messages unread (lightyear then logs a `warn` per frame).
- An invalid message gets a typed rejection, a counter and a `debug` log; never a `warn` per
  packet (a DoS vector), never a panic.
- Nothing a client sends may cause unbounded work: per-link queues bounded, per-frame read caps
  (`MAX_*_PER_FRAME`), and quotas keyed on the `PlayerId`, never the connection (reconnecting
  frees nothing). Past a limit no honest client reaches, add to the link's `PreGameViolations`:
  `run_pre_game` refuses it at the limit. Never make our own system fail on what a client sent.
- The client never names a chunk: the server pushes what the interest cylinder around the
  **validated** position holds. `ChunkAck` and `SetViewDistance` are only recorded by the intent
  reader, bounded and rate-limited; the per-link byte budget and the bytes the client's packets
  have not confirmed (`game_net::UnconfirmedBytes`), not the client's window, are the real
  bounds: whatever new bulk data goes to a link asks `ChunkStream::budget_left` and spends from
  it (the rows of a screen ask `rows_left`: they never wait for the last chunk). Whatever is sent
  on the `World` or `Far` channel, however small, asks `ChunkStream::cut_off` first (`holds`
  does); a link cut off is refused at the next tick (`run_pre_game`), like every other refusal.
- Identity comes from the link alone (`HostLink`, the netcode id, the LAN token's user data its
  host signed), never from a message. Never insert `LanIdentities` on a dedicated server.
- Rights (`Rights`, `MoveAbilities`) come from roles and stored grants, never from a message. An
  unknown right, a missing `ServerRights` or an unregistered capability allows nothing (fail
  closed). An identity anybody can claim (the development key on a LAN,
  `ServerRights::proves_identity`) gives nothing above the default role, whatever is configured
  or stored for it. A forbidden command answers exactly as an unknown one.
- An edit is refused **before** anything is applied when it could not be broadcast or journaled,
  and a refusal never describes a cell beyond the editor's reach.
- Until the X1 gate (INV-20, lightyear 0.31.0): no bind beyond the machine or the local network
  (`check_exposure` on the merged address), and no server-side disconnect (#1812): refuse,
  quarantine or throttle instead. Never `Unlink` or `Stop` the netcode server to close LAN (it
  drops the host's link too).

## The tick (INV-09, INV-30, ADR 0029)

- What belongs to a land is a component of its realm's entity (`realm`, ADR 0109), read with `Realms`, by the number a
  player says (`InRealm`) or through `numbers`, never in the order of a query, nor by `MainRealm` with Bevy's `Single`: it
  skips the system without a word. A new state is begun for every realm that opens (`init_main`, `begins_as`).
  One that would be lost if its realm closed says so (`realm::keeps_open`); what is kept of a realm elsewhere than on its
  entity goes at `RealmCloses`, or with `Realms::forget_closed`.
- A bound of a tick is the server's, never a realm's: a loop over the realms hands on what is left (`mechanisms::TickBudget`)
  and begins one realm further each tick (`realm::Turns`).
- Never `app.run()`: both binaries call `game_server::run` (one update per tick, then the
  stopping frames and the `FinalSave` schedule).
- Nothing blocks in a system. The world database only through `WorldDatabase` (`try_send` on a
  bounded queue, replies drained once per tick); world generation on the server's own
  `TaskPool`, never Bevy's shared `AsyncComputeTaskPool`; tasks polled with `check_ready`.
  Blocking calls only at start-up, before the app runs.
- Cost follows player activity, never the loaded world: no sweep over loaded blocks, chunks or
  block entities to make the world evolve; block updates come from events through a bounded,
  budgeted queue; bookkeeping sweeps (unload, checkpoint scheduling) stay bounded per tick.
- `MAX_PLAYERS` stays 16 until a load test measures more (ADR 0030); the `load_test` feature is
  never turned on by a shipped build (`cargo xtask deps-check`).
- Whether some client holds a chunk is `streaming::ChunkHolders`, and a link's player
  `session::LinkControls` or `Sessions::player_of_link`: never a walk over the players. A command that acts on
  whoever typed it asks `commands::OwnPlayer`, and has its line in `commands/own/tests.rs`.
- A chunk is encoded once per revision at most and its bytes shared by every client. A change
  never encodes: it marks the chunk stale (`world::StaleChunks`), and who needs the bytes (a
  stream, a checkpoint) reads them through `world::CurrentBytes`, never from `ChunkMessages`
  itself, whose bytes may be old. Never sort a send
  order on the tick outside `streaming::order::ViewTables` (capped), and never materialise a
  per-client queue.
- A system that changes the world or lets players in runs with `run_if(schedule::running)`; an
  owner of unsaved state adds a system to the `FinalSave` schedule.
- Every `Update` system goes in a stage of the tick, `schedule::ServerSet` (`Stop`, `Arrive`,
  `Join`, `Intents`, `Commands`, `Send`, `Generate`, `Unload`, chained once in
  `src/schedule.rs`): what runs in another stage is ordered by the stage alone, never by naming
  its systems. Inside a stage, two of our systems touching the same data are ordered (naming
  another module's system of that stage when needed, or its `schedule::Step` when that module is above), or `ambiguous_with` with the reason. `tests/schedule.rs` fails on an unstaged system or an unordered pair. A new heavy
  system goes in a phase the slow-tick log names (`metrics`).
- `mechanisms` never names `world` nor `edit` outside its tests: what it needs of them is given to it
  (ADR 0078). The order of the mechanisms in a tick is `edit::systems::settle_edits`, by hand.
- Never a second Ctrl+C handler: stop requests go through `signals::listen`.
- Never use lightyear rooms or a `VisibilityFilter` for distance: player interest is
  `player_interest` (ADR 0032).

## Persistence (INV-12, INV-16, INV-28, INV-29, ADR 0006, ADR 0024)

- `world.ron` is written once, at creation: never add a field that changes on open (mutable
  state goes to the world database); `packs`, its add-on packs, is the one line a person may edit
  (ADR 0072). A world that does not match the settings or content (seed,
  game pack, add-on packs, generator version, fragments, cheats) is refused with every mismatch listed:
  never a silent new world, never a regeneration with other settings. A world started before
  (`world.started`) whose database is gone is refused too, never given an empty one.
- Open a world with `open_world` then `open_world_store` (it handles missing content, ADR 0037);
  `open_world_database` directly only in tests and tools. The `WorldCloser` stays outside the
  app and is closed after `run` returns.
- Rename or remove a file of a world's folder through `game_persistence::retry_refused` (Windows
  refuses one an antivirus holds for a moment), never in a system: it waits.
- The server plays with the world's registry (its `block_names`), never the content's order;
  ids are never reused. Insert `Blocks` only through `insert_world_registry`.
- Every accepted edit is journaled before anything is sent. A failed commit (after the writer's
  retries, `db_commit_retry_ms`) halts the saves: edits and logins are refused for the rest of the
  run, and each player in game is told (`world/save/told.rs`).
- `ChunkSaves` is one for all realms: a position is given to `saves.of(realm)` or `of_mut(realm)`. A bound of a tick
  (`Encodings`) is one for all of them too, handed from realm to realm. What one resource does for every realm
  (`ChunkGeneration`) is keyed by `RealmChunk`, never by a position alone.
- A chunk is never unloaded nor loaded back while a save of it is unconfirmed. A failed load is
  retried, **never generated over**; a corrupt chunk is quarantined, and in the spawn area stops
  the start until a person consents to its repair (`opening/spawn_repair.rs`).
- Player rows ride the tick's `CommitTick` with the chunk rows (one transaction). A player's
  row is never loaded while unconfirmed, and a refused, corrupt or timed-out load never becomes
  a new player (its next save would overwrite the real row).
- A time that is stored counts in `WorldClock` (ADR 0052), read in the tick that stores it, never in
  `Tick` (it starts again with the server) nor from the machine's clock. Only its own system moves
  it; a world's app is given the clock it was opened with. The hour is computed from it
  (`WorldDay`, ADR 0080), never counted; what a tick keeps beside the clock is recorded with
  `ChunkSaves::record_meta`, and not applied when that refuses.
- A task that makes chunks or tiles is given to its pool through `WorkPlaces` (ADR 0089): in single
  player the client's frame shares the machine; on a dedicated server there is no limit.
- `ChunkGeneration` declares `tasks` before `pool`: keep that field order (the drop order
  cancels the tasks, then joins the threads).

## Items (ADR 0024, INV-23 to INV-27)

- A stack is changed by `inventory::ItemSystem` alone: what changes it records the `ItemOp` in
  the tick's batch first, and does nothing when that is refused. Never write `Inventory` from
  anywhere else, never create an item without an id from `ItemIds`.
- Items are kept by type name: a type the content lost is kept, never turned into another.

## Configuration (ADR 0020, INV-22)

- Code default < `server.ron` < allowlisted `VOXEL_*` variable < command line, validated once
  with every error listed. Never `std::env::var` outside `src/config/` (`cargo xtask
  env-check`).
- A new file-only setting is one row of the `server_settings!` table (`src/config/settings.rs`);
  its range lives next to its default, and the table-driven bound test covers it (the macro is in
  `settings/table.rs`). A ceiling setting may lower a code constant, never raise it.
- `ServerConfig` is not a resource (it holds the netcode key): systems read the narrow limits
  resources `add_server_plugins` inserts. No secret in `server.ron` or a log.
- An action is a command-line flag (`--remove-missing-content=<token>`,
  `--regenerate-spawn-chunks=<token>`, `--accept-new-land=<token>`), never a setting or a variable.

## Shared with the `game` binary (ADR 0018, INV-11)

- Both binaries start through the same functions of `startup.rs` (`add_server_plugins`,
  `load_content`, `open_world`, `open_world_store`, `generate_world`, `insert_world`,
  `start_netcode`...), so the integrated server runs the dedicated server's code. What an opened world
  keeps goes in the app through `insert_world` alone, never from a binary.
- Only `main.rs` starts the operator console, the metrics file and `insert_initial_admins`.
- Never depend on `game_client`; no rendering dependency, Bevy without default features
  (`cargo xtask deps-check`).
- Keep the server's own Bevy error handler (`failures::install`, in `add_server_plugins`): an error
  or a panic in a system does not kill the server, it is counted and logged once per interval; one
  of our own systems failing at every tick saves the world and stops the server
  (`failed_system_stop_ticks`), never a library's, which a client may make fail at will. A command handler runs inside `catch_unwind`.
- A caught panic skips the rest of its system, not the systems after it: one that needs the earlier
  to have finished checks it (`FrameEdits::is_unjournaled`: a tick's changes that are in no journal are not told).

## Logs and privacy (INV-13)

- `tracing` with structured fields (`player_id`, `tick`); never `println!` on the shutdown path
  (a closing console refuses writes).
- Never a password, token, access code, netcode key or plain IP at `info`; addresses at `debug`
  only; the seed at `debug` only and never in an error message. Name an identity's provider,
  never its subject (lightyear_netcode logs it at `info`: `game_net::LIGHTYEAR_LOG_FILTER`
  silences that in every binary).
- The dedicated server's log is written by its own thread (`src/log_writer.rs`, INV-09): never a
  write to stdout or stderr in the tick, and `log_writer::flush()` before a
  `std::process::exit`.
- Operator warnings are rate-limited (once per run, per player or per interval), never one per
  packet or per chunk.

## Where to look

| Area | Code | `DESIGN.md` section |
|---|---|---|
| Settings, variables, file-only fields | `src/config/` | Configuration |
| World folder, store, handles of the database | `src/world/folder.rs`, `store.rs`, `database.rs`, `started.rs` | Worlds on disk |
| The reader of client intents, interest cylinder, send order, acks, view distance | `src/intents.rs`, `src/streaming/`, `src/sending.rs` | Client input bounds and chunk streaming |
| Generation, load, unload, sky, chunk saves, the world's clock | `src/world/` | The world in memory |
| The realms beside the main one: opened, closed (ADR 0109) | `src/realms.rs`, `src/realms/` | The world in memory, "Realms that open and close" |
| Realms made on demand, and ended; what was left there waits for each, `/held` (ADR 0109): what ends is taken out by the writer alone, and nothing that waits is given into lent slots | `src/realms/ending.rs`, `src/waiting.rs`, `src/commands/held.rs` | The world in memory, "Realms that open and close"; Sessions and players, "Inventories" |
| A player goes to another realm, `/realm`, blocks that lead there, its way back (ADR 0109): only `passage::goes` sends one, and what links are told of a land waits for `LandShown` | `src/passage.rs`, `src/passage/leads.rs`, `src/realm/shown.rs`, `src/session/way.rs`, `src/commands/realm.rs` | The world in memory, "From one realm to another" |
| Opening a world: its database, missing content, new land, spawn repair, `world-check` | `src/opening.rs`, `src/opening/` | Worlds on disk |
| Edit rules, a frame of edits, the changes blocks make in it | `src/edit.rs`, `src/edit/`, `src/edit/frame/` | Edits |
| What blocks do on their own: rules, state, bounds; how to add a mechanism | `src/mechanisms.rs`, `src/mechanisms/` | Edits, "Adding a block mechanism" |
| Why a block did what it did: the trace, its text, `/why` | `src/mechanisms/trace.rs`, `src/edit/frame/noted.rs`, `src/explain.rs`, `src/commands/why.rs` | Edits, "Why a block did what it did" |
| Identity, the players of this run, their placement | `src/session/` | Sessions and players |
| Pre-game, joins, player rows and saves, fly, noclip | `src/joining/`, `src/world/save/players.rs` | Sessions and players |
| Inventories, the item system, item ids, `/give`, `/repair` | `src/inventory.rs`, `src/inventory/`, `src/commands/give.rs`, `repair.rs` | Inventories |
| Why two stacks stay apart, `/apart` | `HeldStack::apart_from` in `src/inventory.rs`, `src/commands/apart.rs` | Inventories, "Whether two stacks become one" |
| What improves a stack, `/improve` (ADR 0107) | `src/inventory/improved.rs`, `src/commands/improve.rs` | Inventories, "What stacks carry" |
| Stacks that lie in the world: where, how they move, who is told, what is thrown, picked up, burnt, left by the dead (ADR 0091) | `src/lying.rs`, `src/lying/`, `src/inventory/lying.rs`, `src/inventory/lying/` | Sessions and players, "Stacks lying in the world" |
| Creatures: their kinds, minds, way, who is told, what players do to them, `/creature` (ADR 0096, 0097, 0102) | `src/creatures.rs`, `src/creatures/`, `src/commands/creature.rs` | Sessions and players, "Creatures" |
| What blocks give when they go, containers that spill (ADR 0092): a new way of taking a block away notes it with `FrameEdits::went` or `turned` | `src/edit/gone.rs`, `src/loot.rs`, `src/inventory/lying/gives.rs` | Sessions and players, "What blocks give" |
| The pack lab, `cargo xtask qa content`: a promise of an item played is a case in `items/` | `src/pack_lab.rs`, `src/pack_lab/`, `examples/pack_lab.rs` | The pack lab |
| What is made in a grid, grids given back, blocks that open a screen (ADR 0092) | `src/inventory/actions/crafting.rs`, `src/inventory/requests.rs`, `src/inventory/containers.rs` | Sessions and players, "What is made in a grid" |
| Blocks that make recipes alone, what slots take, chances (ADR 0092) | `src/inventory/works.rs`, `takes.rs`, `chances.rs`, `src/world/block_work.rs` | Sessions and players, "Blocks that work" |
| Blocks that move stacks, sides of containers (ADR 0095): whatever changes a container goes through `Containers`, which wakes them | `src/mechanisms/movers.rs`, `src/mechanisms/movers/`, `src/inventory/movers.rs`, `src/inventory/lying/moved.rs` | Edits, "Moving stacks" |
| Blocks that keep a fluid, pump it, pour it (ADR 0098): what one holds is changed through `BlockFluids::set`, then told to `ReservoirUpdates::changed` | `src/world/block_fluid.rs`, `src/mechanisms/reservoirs.rs`, `src/mechanisms/reservoirs/`, `src/edit/frame/reservoirs.rs` | Edits, "Fluids kept in blocks" |
| Replication of players by distance | `src/player_interest/` | Sessions and players |
| The mods' scripts (ADR 0050): events, commands | `src/scripts.rs`, `src/scripts/`, `src/edit/frame/scripted.rs` | Mods' scripts |
| Areas only some players may edit, places where nothing harms (ADR 0050, 0086) | `src/protected.rs` | Mods' scripts |
| Particles and sounds rules and commands ask for (ADR 0083, ADR 0084) | `src/effects.rs`, `src/commands/particle.rs`, `src/commands/sound.rs` | Edits, "Particles and sounds" |
| What players have of the gauges, `/gauge`; why they go as they do, `/vitals` (ADR 0086) | `src/gauges.rs`, `src/gauges/explain.rs`, `src/commands/gauge.rs`, `vitals.rs` | Sessions and players, "Gauges" |
| What lasts on a player, `/status` (ADR 0086) | `src/gauges/status.rs`, `src/commands/status.rs` | Sessions and players, "Statuses" |
| Items that are consumed (ADR 0086) | `src/consuming.rs`, `src/gauges/consumed.rs` | Sessions and players, "What is consumed" |
| Players that strike, how far back a body is put, whether players harm one another (ADR 0101) | `src/striking.rs`, `src/striking/`, `src/trail.rs`, `src/between_players.rs`, `src/commands/pvp.rs` | Sessions and players, "Striking" |
| How dangerous the world is, `/danger` (ADR 0108) | `src/danger.rs`, `src/commands/danger.rs` | Creatures, "How dangerous the world is" |
| Items drawn and let go, what is thrown and flies (ADR 0106); a script's launch and what creatures throw go through `Flights::launch` too | `src/drawing.rs`, `src/drawing/`, `src/flights.rs`, `src/flights/`, `src/inventory/lying/shot.rs`, `src/scripts/flights.rs` | Sessions and players, "What is drawn, thrown and flies" |
| What a player waits for before it uses items again (ADR 0023) | `src/session/cooldowns.rs` | Sessions and players, "Cooldowns" |
| The mode of each player, the sets of stacks exchanged with it, `/mode` (ADR 0099): only `ModeSwitch` changes one (`change`, and `lend` for what a realm lends), and no code reads a mode's name, only its rules | `src/joining/modes.rs`, `src/mode_switch.rs`, `src/commands/mode.rs` | Sessions and players, "Modes" |
| What a player wears: put on, put back in its slot, worn by harms (ADR 0100). `Inventory::iter` is what is carried, `all` everything | `src/inventory/worn.rs` | "What is worn" |
| Items taken from the catalogue, stacks discarded (ADR 0099) | `src/inventory/actions/catalogue.rs` | Sessions and players, "Modes" |
| What harms a player, death and coming back, `/harm` (ADR 0086) | `src/gauges/`, `src/mechanisms/touch.rs`, `src/commands/harm.rs` | Sessions and players, "Harm and death" |
| The hour, `/time` | `src/skies.rs`, `src/skies/`, `src/commands/time.rs` | The world in memory, "The hour" |
| Roles, commands, operator console, cheat mark | `src/roles.rs`, `src/rights.rs`, `src/command.rs`, `src/commands/`, `src/cheats.rs` | Commands and rights |
| LAN opening, guards, tokens, discovery | `src/lan/` | LAN |
| Far view: rings, tile streams, surface, builds, edited tops | `src/far.rs`, `src/far/` | Far view |
| Start-up, tick loop, final save, signals, schedule, metrics, log writer | `src/startup.rs`, `src/pack_files.rs` (the packs' folders read), `src/schedule.rs`, `src/shutdown.rs`, `src/signals.rs`, `src/metrics/`, `src/log_writer.rs` | Tick, shutdown and metrics |
