# game_bots: local rules

Load-test bots (ADR 0030, plan in `reports/Server load testing with bots.md`, row LT of
`docs/ROADMAP.md`): headless lightyear clients that play the protocol against the dedicated
server, so that a load test measures a real player's cost (replication, chunk streaming,
generation, saves). Library (`bot.rs`) and a binary (`main.rs`).

- **One bot = one minimal `App`** (`bot_app`, or `add_bot_plugins` then `finish`): lightyear
  0.31.0 marks two connected `Client` entities in one app as `NetworkTopology::Invalid` (time
  sync, input sending and prediction stop; replication of both lands in one replicon
  resource). Never spawn a second `Client` in a bot's app. No runner plugin: the caller steps
  each app with `update`, one per tick.
- **No world, and of the content only the blocks it places.** A bot whose behaviour places blocks
  (`Params::places`) looks in the registry snapshot for one it may place (`Placeable`,
  `Seen::block`), as the real client reads it; no other bot reads the content. Placing asks for the item in every
  mode (ADR 0099): it takes a stack of each block it places from the catalogue, once (`Behaviour::stock_up`), so its
  scenario names a `mode` whose blocks are free and which has one, else its placements are refused. A bot never decodes a chunk: it acknowledges `ChunkData` by count
  in the frame it arrives (`acks`, one `ChunkAck` per `u16::MAX`), which is all the
  server's window needs. Without `Blocks` the client simulation never moves the bot's player
  (`game_sim`'s movement runs only with `Blocks`); the server simulates every input. Inputs go
  through `MoveActionState` in `WriteMoveInput` from the `BotInput` resource, on the player
  marked `LocalInputMarker` (lightyear sends inputs only from the predicted, controlled
  player).
- **Pre-game**, as the real client plays it, so that a join costs the server what a
  player's does: on `Announce`, `RequestSnapshot`; on the snapshot (a bot has nothing to
  check it against), `Ready` with the announced hash. On `Refused` the bot records
  it (`BotStats::refused`) and disconnects itself, as the real client does (the server cannot
  disconnect one client, lightyear #1812; a refused link left connected would hold a netcode
  slot). Test `a_refused_bot_disconnects_itself`.
- **Acknowledgements on receipt**: the real client acknowledges a chunk when it applies it,
  within a time budget; a bot acknowledges in the frame it arrives. A bot is therefore the
  most demanding client (its window never stays full, so the byte budget is its only bound):
  its streaming cost is an upper bound of a real client's.
- **To add a behaviour** (step B3 of `docs/specs/ai-control-and-bots.md`): one file in
  `src/behaviour/` with a type that implements `Decide`, its `mod` line, and one line **at the
  end** of the `behaviours!` list of `behaviour.rs`, default weight 0. The list makes the
  profile, its weight in the mix and its line in the template (then regenerate
  `config/bots.ron.example`). `Start` holds the draws every bot makes before its behaviour
  exists: never add one there, never reorder the list (the golden test fails). A profile a
  `bots.ron` does not name is not played.
- **Behaviours** (`behaviour.rs`, one file each in `behaviour/`, step LT-5): a `Profile` (`idle`, `crowd`: short random legs
  that keep it near the spawn, the replication worst case; `spread`: outwards, sprinting,
  around what stops it, the streaming and generation worst case; `builder`: breaks the block under
  its feet every `interval_ticks`, never faster than `game_sim::EDIT_COOLDOWN_TICKS`; `commander`: runs a configured command, walking as `spread` does; `settler`: walks as
  `spread` does, breaks what holds it and places blocks where it stood, so its edits fall in
  chunks never changed before; scenario `config/load-test/play.ron`; `script`: below) and
  a `BotRng` (SplitMix64, `BotRng::for_bot(seed, index)`): the same seed decides the same way.
  `Behaviour::decide(feet, answers, commands)` is pure; `drive` applies it once per frame in `Update`
  (never in the fixed loop, so a rollback never draws again), only while in game, from the
  bot's own player's `SimPos` (the server's position, through prediction corrections) into
  `BotInput` and the intents. Without a `Behaviour` resource a bot stands still.
- **A behaviour that must go away walks with `Walk`** (`behaviour/walk.rs`): a bot sees no
  world, only its position, so every 60 ticks it looks at how far it came; held, it takes
  another way around its heading, wider each time, and presses JUMP again and again (out of a
  fluid too). A bot that only holds FORWARD stops at the first two-block step.
- **A behaviour acts only through `Act`** (`behaviour/act.rs`, step B4): `input`, `edit`,
  `command`, `send` for any other `ClientIntent`. `Act` numbers edits and commands, holds back
  what comes faster than `IntentKind::interval_ticks` (the server's default limits, compared by
  `tests/pace.rs`) and counts sent, accepted, rejected and held back per kind. The answers come
  back in `Seen::answers`. A behaviour never numbers, paces or counts anything itself, never
  sends an acknowledgement, and is never held back (`no_behaviour_is_ever_held_back` plays every
  one of the list): a run must measure the server's work, not its refusals.
- **Configuration** (`config.rs`, ADR 0020 layering, INV-22): `bots.ron` named by `--config`
  (`game_content::config::parse_layer`, unknown keys refused) < flags (`--server`, `--bots`,
  `--threads`, `--seed`, `--seconds`, `--stats-file`; `--describe` only prints the scenario);
  no environment variable. Every check on
  the merged value, every error at once: the server on this machine or a private network,
  ids from `first_id` (default 1,000,000) fitting a `u64`, `bots` 1 to 2,048, `threads` 1 to
  64, the `mix` of profiles (relative weights 0 to 1,000, one above 0; `BotsConfig::bot(i)`
  draws bot `i`'s profile from the run's seed), `behaviours` (each profile's parameters),
  `joins_per_second`,
  `duration_secs`, `stats_file`. `config/bots.ron.example` is `BotsConfig::template()`
  (`game_bots --print-config-template`; the test `the_example_file_is_the_template...` fails
  when it is stale: regenerate it with that command).
- **A behaviour's parameters** (step B5) are a type of its own file implementing `Params`
  (`behaviour/params.rs`: its checks and its template lines; `()` for none), under
  `behaviours: (<profile>: (...))`. Checked even when nobody plays the profile. The file's old
  `edit_interval_ticks` is still read as `behaviours.builder.interval_ticks`.
- **The scenario's key** (`scenario.rs`): a hash of the resolved mix, the played profiles'
  parameters and the join rate, which `--describe` prints and `cargo xtask load-test --record`
  puts in the history's plan. Anything new that changes what the bots do goes in its text;
  `the_shipped_scenarios_keep_their_keys` fails when a recorded scenario changes: say so in the
  commit.
- **A bot that runs a command** (`commander.rs`, step B7): `line` every `interval_ticks`, only once
  the server lists the command among those the bot may run (`WorldToClient::CommandNames`), so a
  missing right is never a stream of refusals. With `needs`, the harness of the behaviours asks
  `/whoami`, the bots' rows tell which player wants what (`wants`), and `cargo xtask load-test`
  types `grant <player> <capability>` on the server's console (`load_test/grants.rs`), in a world
  that allows cheats. A new mechanism that a command starts needs a scenario file, not a new
  behaviour: `config/load-test/flow.ron` and its control `flow-control.ron`. Test `tests/rights.rs`.
- **A bot that follows a script** (`script.rs`): stands where it settles and does the steps of its
  `bots.ron` in cells counted from its feet (`first` once, `then` in a loop: `place`, `break`,
  `wait`). It names its blocks (`Params::blocks`, found in the snapshot by `Behaviour::learn`). A
  mechanism that an edit starts needs a scenario file, not a new behaviour:
  `config/load-test/mechanics.ron` (falls, pushes, answers, spreads; its settlers fell trees).
- **A bot that travels** (`traveller.rs`, ADR 0109): the command `goes`, then `comes_back`, every `stays_ticks`, digging `digs` blocks in between. Its core answers
  `EnterRealm` (`RealmEntered`, its owed acknowledgements dropped), whatever its behaviour. Scenario `config/load-test/realms.ron` (a land made for each and ended, again and again) and its control.
- **The mode of the run's world** (`mode` of `bots.ron`): in the scenario's description, for `cargo xtask load-test` to
  write in the server's settings, and in the key when it is said. No code here names a mode.
- **The packs and the settings of the run's server** (`packs`, `settings`: numbers by name): as the mode. Names are checked, for they end in a file; the server judges the values.
- **What a scenario must exercise** (`requires` in `bots.ron`, step B6): a scenario made to
  measure something names a counter that proves it happened. `requires.rs` checks the names it
  can (a behaviour of the mix, an action, `sent`/`accepted`/`rejected`); a `server.` counter is
  looked up by `cargo xtask load-test` in the server's first row, before the bots start. Counters
  only, never a level (`fluid_waiting`). Not in the key.
- **Runner** (`runner.rs`, step LT-6): bot `i` on thread `i % threads`, started
  `i / joins_per_second` seconds into the run. Every app is built **and updated once** before
  the clock starts (a `Barrier`): building an app and Bevy's first update (schedule
  initialization) cost far more than a tick and would show as lateness. Each thread steps its
  bots on absolute deadlines (`start + n × TICK_DURATION`) and records how late each iteration
  starts (`lateness_us`); a p99 past one tick marks the run **saturated** (its numbers measure
  the bots' machine; the binary warns). Join latency: from a bot's connection to its player in
  game. The calling thread merges the threads' snapshots once a second (a mutex held only to
  copy) and appends JSON Lines rows to `stats_file` (`header`, `interval`, `end` with the
  `[value, count]` pairs of both distributions; append mode, flushed per row). `behaviours` in
  a row holds each profile's bots and `IntentTable`; `edits_*` are its sums. In a debug
  build one bot's update costs a large share of a tick (measured: ten bots on two threads
  saturate): run load tests in release, a few bots per thread.
- **Identity**: each bot connects as the development client of its own id
  (`dev_authentication`, `Authentication::Manual` with `game_net::DEV_PRIVATE_KEY`): its
  player is `dev_client(id)`. A second link of one id gets no player, and every new id is a
  permanent player row: a load test reuses a fixed id range on a fresh copy of its world.
- Bots connect only on loopback or a private network (INV-20): the binary refuses any other
  address (`is_local_address`: loopback, private IPv4, link-local, IPv6 unique-local and
  link-local). The server's address is logged at `debug` only.
- Dependencies (`cargo xtask deps-check`): `game_voxel`, `game_protocol`, `game_content`,
  `game_sim`, `game_net`; never rendering, `game_client` (it meshes every chunk),
  `game_server`, `game_persistence` or `game_worldgen`. Dev-dependency exception
  `game_bots` -> `game_server` for the end-to-end tests (`DEV_DEP_EXCEPTIONS`).
- **The golden test** `tests/decisions.rs` (`tests/golden/decisions.txt`): what a seed's bots
  are and decide, through `BotsConfig::bot(i)`. It fails when a refactor changes a random draw
  or its order: recorded load tests would no longer compare. Update it only for an intended
  change of behaviour, in the same commit.
- **The session** (`session.rs`, step B9): what a client asks for because it joins, whatever its
  behaviour: view distance and far view once connected, a look once its player exists (`looks[i %
  n]`, by names that only the server resolves: a bot still holds no content). Off by default, so a
  run without it is cheaper than as many players. In the key when it asks for something. Far-view
  tiles are acknowledged on receipt like chunks (`read_far` in `bot.rs`), whoever asked. Test
  `tests/session.rs`, scenario `config/load-test/session.ron`.
- **Coverage** (`tests/coverage.rs`, step B8): every action a client can send is sent by some
  behaviour, by the session, or excused there with its reason; a new `ClientIntent` or `Edit` does not compile
  until it has its line, and an excuse that is no longer true fails.
- Tests: `src/behaviour/tests.rs` (same seed same decisions, each profile's promise, the
  builder's interval floor, what `Act` numbers, holds back and counts), `tests/decisions.rs`
  (what a seed's bots decide, against `tests/golden/decisions.txt`), `tests/pace.rs`,
  `src/config/tests.rs` (defaults, layering, every check, the
  profiles' draw, the example file), `src/bot/tests.rs` (acknowledgement counts, the app, the local addresses),
  `tests/one_bot.rs` (the real server in the same process on a flat world, one bot over
  loopback UDP: it plays and acknowledges exactly what it received; its input moves its
  player on the server; refused by a one-tick pre-game timeout, it disconnects itself; a
  builder digs and the server accepts its edits), `tests/many_bots.rs` (ten bots on two threads
  against the real server on its own thread in real time: all join and play, one join latency
  each, the rows in order), `src/runner/tests.rs` (merging, the saturation rule). Shared test
  server: `tests/support/server.rs` (included with `#[path]`, small interest cylinder).
- Run: `cargo run -p game_bots --release -- --config bots.ron` (or flags only) against a
  `game_server` started with the development key; `cargo xtask load-test` (step LT-7, `crates/xtask/src/load_test.rs`) runs
  both, pinned to separate cores, and gives the verdict.
