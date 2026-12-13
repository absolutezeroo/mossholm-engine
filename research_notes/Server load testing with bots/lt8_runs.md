# LT-8: load test runs

Each run: `cargo xtask load-test` (ADR 0030), profiling build, server and bots pinned to the two
halves of the logical cores of the owner's development machine (Windows 11), fresh world of
seed 7, bots seed 1, default mix (idle 10, crowd 50, spread 30, builder 10). Run folders under
`target/load-test/runs/` (not committed).

## 2026-12-13, `validation`: 10 bots, 2 threads, 60 s, warm-up 15 s

`cargo xtask load-test --bots 10 --threads 2 --seconds 60 --warmup 15 --label validation`
(run folder `1797120563338-validation`). Verdict **FAIL** on one check: one tick of the
plateau took 36.9 ms, over one tick (33.3 ms). Every other check passed.

| Phase (plateau, 46 s, 1,380 ticks) | p50 | p99 | p99.9 | max |
|---|---|---|---|---|
| tick total | 1.51 ms | 2.18 ms | 17.44 ms | 36.93 ms |
| lateness | 0.33 ms | 0.79 ms | 5.36 ms | 9.44 ms |
| replication | 0.17 ms | 0.31 ms | 11.39 ms | 34.75 ms |
| update | 0.26 ms | 0.48 ms | 0.64 ms | 2.13 ms |
| send (replication included) | 0.45 ms | 0.72 ms | 11.78 ms | 35.58 ms |

- Chunk bytes per link and second: p50 up to 0 (most seconds a crowd bot gets nothing new),
  p99 up to 27,402 bytes. Database queue: at most 1 pending, none refused. Memory: at most
  52 MiB private, 69 MiB working set.
- Bots: 10 joined, none refused or failed, join p50 403 ms, p99 439 ms; 23,522 chunks
  received; the bots' threads kept up (lateness p99 0.8 ms). No edits: the mix drew no builder
  among 10 bots (10 % weight).
- **The plateau's spike**: one tick at t = 26.5 s, almost all in replication (34.75 ms), while
  spread bots made the server generate new chunks (chunks generated 2,839 at that row). One
  in 1,380 ticks; cause not established. Candidates: a Replicon rescan or reallocation, or the
  machine (another session was building in the same checkout during the day; not checked for
  this run's minute). A repeat of the same run tells noise from a real spike.
- **Before the plateau** (excluded by the warm-up): one 202.8 ms tick at tick 66, all in the
  receive phase, with no client connected yet, the moment the bots' first connection
  requests arrived. A one-off at the first connections; to look at with more bots (a join
  spike scenario).
- This run also proves on the real binary what LT-2a could not: the dedicated server writes
  its metrics file (`server-metrics.jsonl`: header and interval rows; the `end` row is lost
  since the runner kills the throwaway server).

## 2026-12-13, `validation-2` and `validation-nopin`: the same run again

Same binaries (`--no-build`), no build running on the machine (the other session confirmed
idle). `validation-2` (pinned): verdict **PASS**, tick p50 1.53 ms, p99 2.04 ms, p99.9
2.35 ms, **max 2.65 ms**; replication max 0.47 ms; lateness max 0.95 ms; join p99 441 ms;
51 MiB private. `validation-nopin` (`--no-pin`): **PASS**, tick max under 5 ms (send max
4.57 ms).

- **The 36.9 ms replication tick of the first run did not recur**: noise of the machine, not
  a property of the server at 10 players (it happened while the machine was shared).
- **The 202 ms receive tick recurs in every run** (202.8, 202.3, 202.4 ms), pinned or not:
  once per server process, at the very first connection (one slow tick although ten bots
  connect within half a second), all in the receive phase (`First` and `PreUpdate`:
  lightyear's receive), before any player exists. A one-time cost on the first connection,
  not yet explained; it never shows in the plateau. To profile (a `trace_chrome` capture of
  the first connection) before the join spike scenario, since a stall of 200 ms freezes
  every connected player.

### Profiling the 202 ms first-connection tick (2026-12-13)

- **Where**: in the receive phase, inside the command application of lightyear's
  `NetcodeServerPlugin::receive` (`system_commands` span: 200.8 ms), the commands that put
  `Connected`, `LocalId`, `RemoteId`, `ClientOf` and `TokenUserData` on the new link
  (`lightyear_netcode` 0.31.0 `server_plugin.rs`, after "Adding Connected/ClientOf"). Trace
  logs: 200.2 ms between that line and the next observer's line
  (`lightyear_transport::server::add_sender_channel`), nothing logged in between.
- **Not** in any system or observer of its own: a tracing layer printing every span over 20 ms
  (a temporary copy of `main.rs` built with `bevy/trace`) names only `system_commands`,
  `PreUpdate`, `Main`. So the time is in un-spanned work of that command application
  (component hooks, required components of `ClientOf`: a `MessageSender` and an
  `EventSender` per registered message, archetype creation) or in several small observers
  that add up.
- **Only in the full dedicated server**: the same server plugin and bot in one process
  (`ServerPlugin`, flat world, real UDP) never shows it, in debug or in release, with the
  small or the default streaming radius. Something the binary adds (the world database
  resources, `add_server_plugins`' limits, the metrics file, `LogPlugin`, the world's rules)
  makes the first connection cost 200 ms, once per process (later connections are free).
- **Bisected (same day)**: the full start-up of `main.rs` in one process with an in-process
  bot never shows it; with the bot in **another process** it does (202 ms), and the process
  CPU time over that update is 204 ms: a busy computation, not a wait. Only the first client
  process triggers it, and an in-process client created earlier (even one that is never
  answered, even a lone `Client` entity) removes it: a process-wide one-time cost. Timing
  each component spawn alone: the **first `MessageSender` of the process** costs 200 ms, the
  next ones microseconds. Its required `Transport` builds lightyear_transport's
  `BandwidthLimiter`, a `governor` rate limiter (built whether bandwidth limiting is on or
  off) whose default clock is `quanta`'s, which calibrates the time stamp counter on first use
  in a busy loop bounded by `MAXIMUM_CAL_TIME_NS` = 200 ms (`quanta` 0.12.6 `lib.rs:182`); on
  this machine it never reaches its error bound first, so it takes the whole 200 ms.
- **Fix**: `game_net::calibrate_transport_clock()` builds and drops a `Transport` at start-up;
  `game_server::start_netcode` and the bots' runner call it before anything ticks. Verified on
  the real binaries (`calibrated` run, 10 bots, 60 s): **0 slow ticks** (was one of 202 ms),
  bots' lateness max 28 ms (was 200.7 ms), join p99 271 ms (was 439 ms: the bots no longer
  pay it at their connection), tick p99 2.04 ms, max 3.36 ms, verdict PASS.
- The game client paid it too, in its first connection's frame: `ClientCorePlugin::build` now
  calibrates while the app is built (test `game_client` `tests/transport_clock.rs`). Upstream: lightyear could build the limiter only
  when bandwidth limiting is on, or use a clock without calibration.

At 10 players the server uses about 2 ms of its 33.3 ms tick at p99: the next runs climb.

Next: force builders in the mix (`--bots-config` with a builder weight), then the ramp
(50, 100, 250, 500 bots, crowd and spread), each run repeated once.

## 2026-12-13, the ramp: 50 and 100 bots

`cargo xtask load-test --bots N --threads 8 --seconds 120 --warmup 30 --no-build`, default mix,
the calibrated server binary of the `calibrated` run.

| Bots | Verdict | Tick p50 | Tick p99 | p99.9 / max | Replication p50 / p99 | Send p50 | Memory (private) |
|---|---|---|---|---|---|---|---|
| 10 | PASS | 1.47 ms | 2.04 ms | 2.98 / 3.36 ms | 0.16 / 0.28 ms | 0.43 ms | 51 MiB |
| 50 | PASS | 2.81 ms | 4.14 ms | 6.97 / 8.04 ms | 0.69 / 1.30 ms | 1.40 ms | 104 MiB |
| 100 | PASS | 7.67 ms | 13.33 ms | 18.18 / 20.16 ms | 3.33 / 6.22 ms | 5.58 ms | 156 MiB |

- 50 bots: 118 edits accepted, join p99 375 ms. 100 bots: every bot joined, join p99 367 ms,
  351 edits accepted and 114 refused (builders digging: refusals not broken down yet), no
  slow tick, the bots kept up, the database queue never above 1.
- **Replication grows quadratically, as the research predicted**: doubling the players from 50
  to 100 multiplies replication by about 4.8 and the whole tick by about 2.7 (send, which
  includes replication, by 4). Replicon's change collection visits every changed entity for
  every client (`lightyear#1350`), and every player is replicated to every client today (no
  visibility filter). At 100 players the tick's p99 (13.3 ms) is already near the 16 ms
  budget; extrapolated, 200 players would pass it and 1000 are out of reach without interest
  management (replicating only the players near each client).
- **A bug of the runner, found by the first 100-bot run** (61 of 100 joined): a bot's app was
  not updated between its preparation and its connection, so its netcode client's first
  update carried the whole wait as one delta and timed its own connection request out at
  once: every bot started more than about 3 s into the ramp failed. Fixed by one update just
  before connecting; test `bots_that_start_seconds_into_the_ramp_join_too` (failed before).

Next: interest management (replicate players to the clients near them, an ADR first), then
the ramp again (100, 200, 500); a crowd-only and a spread-only plateau at 100 to tell the two
costs apart.

## 2026-12-13, crowd-only and spread-only mixes, bevy_replicon 0.45.9 vs 0.45.11 (ADR 0032, IM-1 and IM-2)

Mixes committed in `config/load-test/crowd.ron` (every bot a crowd bot near the spawn) and
`config/load-test/spread.ron` (every bot sprinting away on its own heading); `--bots 100
--threads 8 --seconds 120 --warmup 30`. The A/B swapped the two builds' binaries between runs
(same build options as `cargo xtask load-test`), alternating; the other session compiled at
times (`rustc` counted before each run), so the noise is about ±20 %.

| Run | Build | Machine | Tick p50 / p99 | Replication p50 / p99 | Send p50 |
|---|---|---|---|---|---|
| spread | 0.45.9 | 4 rustc, bots saturated | 10.08 / 21.20 ms | 4.63 / 10.50 ms | 7.53 ms |
| spread | 0.45.11 | quiet | 10.72 / 17.12 ms | 4.85 / 8.27 ms | 7.99 ms |
| crowd | 0.45.9 | quiet | 6.59 / 9.65 ms | 3.08 / 5.03 ms | 4.60 ms |
| crowd | 0.45.11 | 1 rustc, bots saturated | 5.74 / 10.70 ms | 2.48 / 4.97 ms | 3.88 ms |
| spread | 0.45.9 | quiet | 8.64 / 15.59 ms | 3.80 / 7.28 ms | 6.37 ms |
| spread | 0.45.11 | quiet | 10.21 / 15.94 ms | 4.58 / 7.54 ms | 7.59 ms |

- **0.45.11 changes nothing measurable today**, as the interest management report predicted:
  its gain (each client's visibility cached once per entity) needs hidden pairs, and every
  player is visible to every client. Kept (ADR 0032, decision 8; patch release, only
  `Cargo.lock`, the workspace's 1,317 tests pass); measured again after IM-6.
- **Spread costs more than crowd** at 100 players (replication p50 about 4 to 5 ms against
  2.5 to 3): spread bots sprint and jump without pause, so every player changes every tick;
  crowd bots stop between legs.
- **Spread-only fails at 100 bots** on its worst ticks: every spread run had 2 to 9 ticks
  over 50 ms (max 65 to 105 ms), mostly in `send` (up to 102 ms) or `receive` (up to 47 ms),
  while replication's own max stayed near 30 ms and `update` small. Not explained yet; one
  lead: the world generation pool (`generation_threads`, a quarter of the logical cores)
  runs on the server's pinned cores and spread bots generate new terrain all the time, so
  the tick thread may be preempted. To investigate before the 200-bot ramp (a tick trace of
  one slow tick, or generation threads at a lower priority or on other cores).

## 2026-12-13, with player interest management (ADR 0032, IM-4 to IM-6)

Radius 4 columns, hysteresis 1, budget 256; bevy_replicon 0.45.11; same commands as above.

| Run | Verdict | Tick p50 / p99 / max | Replication p50 / p99 | Send p50 | Players seen per client | Memory |
|---|---|---|---|---|---|---|
| spread-only 100 | FAIL (one 50.8 ms tick) | 6.79 / 10.36 / 50.85 ms | 2.44 / 4.66 ms | 4.31 ms | 26 (was 99) | 149 MiB |
| default 200 | FAIL (bots saturated) | p99 74.9 ms, max 136 ms | 24.4 / 39.9 ms | 35.0 ms | 187 of 199 | 261 MiB |

- **Spread-only 100: interest management works.** Each client receives 26 players on average
  instead of 99 (2 × `visible_pairs` / players from the metrics file; 4,950 pairs shown and
  3,646 hidden since start, nothing queued). Against the quiet spread runs before it
  (replication p50 3.8 to 4.6 ms, tick p50 8.6 to 10.2 ms, p99 15.6 to 17.1 ms): replication
  -40 %, tick p50 -25 %, tick p99 -35 %. The verdict still fails on one 50.8 ms tick, the
  spread-only spikes found before interest management (send and receive), not explained yet.
- **Default mix 200: the crowd, as expected.** 70 % of the default mix stays near the spawn,
  so every client still receives 187 of the 199 other players: about 18,700 visible pairs,
  four times the 100-player crowd. Replication's median is 24 ms, the tick p99 75 ms; the bots
  saturated too (the machine runs 200 bot apps and the server). Interest management cannot
  help a crowd: this is ADR 0032's distance bands (IM-9) and visible cap (IM-10).

## 2026-12-13, with the visible cap (ADR 0032, IM-10: 64 players, margin 8 blocks)

| Run | Verdict | Tick p50 / p99 / max | Replication p50 / p99 | Send p50 | Candidates / received per client | Memory |
|---|---|---|---|---|---|---|
| default 200 | FAIL (bots saturated) | 16.56 / 32.75 / 53.66 ms | 8.42 / 15.35 ms | 12.84 ms | 189 / 62 | 189 MiB |
| crowd-only 200 | FAIL (bots saturated) | 12.50 / 21.92 / 140.03 ms | 6.63 / 11.89 ms | 9.41 ms | 199 / 64 | 96 MiB |

- **The cap works**: each client receives 62 to 64 players instead of 187 to 199. Against the
  default 200 run without it: replication p50 24.4 -> 8.4 ms (-65 %), tick p99 75 -> 33 ms
  (-56 %), max 136 -> 54 ms. Nothing queued.
- **200 still fails the 16 ms p99**, and the bots saturated in both runs (200 bot apps and
  the server share this machine): the server's numbers include that pressure, so they are an
  upper bound. Replication is now about 0.5 µs per received player per tick (64 × 200
  pairs); the next levers are a lower cap (32 halves it), the distance bands (IM-9, which
  need client smoothing first), and a second machine for the bots to measure the server
  alone.

