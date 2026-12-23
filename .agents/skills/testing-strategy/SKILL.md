---
name: testing-strategy
description: Use when writing or fixing a test, reproducing a bug before fixing it, choosing how to test a feature, running a subset of tests, testing under latency and loss, or preparing a load test. Covers unit, proptest, insta (human review), headless Bevy App, in-memory client+server, schedule shuffling, fuzzing, bots, netem, nextest, no flaky tests.
---

# Testing strategy

General rules:
- **Bug**: first write a failing test and show the failure, then fix. Show the passing test afterwards.
- **New logic**: it comes with its tests in the same PR.
- **Snapshots**: an agent may create or update a snapshot, but **never accept it** (`cargo insta accept` and `review` require confirmation). It flags the change for human review.
- **Flaky test**: do not rerun it until it goes green and do not weaken it. Find the cause (almost always real time, randomness or an implicit order) or quarantine it (`#[ignore = "flaky: #issue"]`) with an issue.

## 1. Which test for what?

| What is tested | Type | Where |
|---|---|---|
| Pure function (coordinates, palette, damage formula) | unit + **proptest** | `#[cfg(test)]` module of the crate |
| Network encoding | proptest round trip + **insta golden** of the bytes + max size | `crates/game_protocol/tests/` |
| Network-exposed decoder | **damaged messages** (proptest, `damaged_*`; a long run with `cargo xtask long-tests damaged`) | `crates/game_protocol/tests/damaged_messages.rs`, beside the decoder in `game_voxel` and `game_content` |
| Meshing, worldgen of a seed | **insta snapshot** (number of quads, chunk hash) | `crates/game_voxel/tests/` |
| ECS system, gameplay rule | **headless App** + N ticks | `crates/game_sim/tests/` |
| Server handler, validation | headless server App: nominal case + **one test per rejection** | `crates/game_server/tests/` |
| Client ↔ server (replication, prediction) | two Apps in the same process, in-memory transport | `crates/game_server/tests/netcode_*.rs` |
| Persistence, transactions | `#[sqlx::test]`, concurrency, replay | `crates/game_persistence/tests/` |
| Load, bandwidth | headless bots + metrics | dedicated binary or feature, outside the fast CI |
| Degraded network | lightyear's conditioner in process; netem/clumsy by hand | `crates/game_client/src/net/tests/conditions.rs`; manual |

## 2. Commands

```sh
cargo nextest run --workspace                     # everything (parallel, one process per test)
cargo nextest run -p game_voxel                   # one crate
cargo nextest run -p game_voxel palette::         # one module or a name filter
cargo nextest run -p game_sim -- --exact sim::tests::jump_once  # one specific test
cargo test --doc --workspace                      # doctests (nextest does not run them)
cargo insta test -p game_protocol                 # snapshots: creates .snap.new files to be reviewed
cargo insta test --check                          # fails if a snapshot diverges (like the CI)
```

nextest CI profile: `.config/nextest.toml` (`--profile ci`, no retries).

## 3. Proptest

- For every pair of inverse functions (encode/decode, world/chunk/local, compress/decompress) and every invariant (`get(set(x)) == x`, compaction does not change any block).
- Generators that cover the edges: negatives, `i32::MIN`/`MAX`, palettes with 1, 2, 256 and 257 entries.
- When proptest finds a case, it shrinks it and records it in `proptest-regressions/`: **commit this file**, it is a regression test.

## 4. Insta (snapshots)

- For large or structured outputs: encoded bytes (hex), meshes (summary: number of quads per direction, AO), hash of a chunk generated from a seed.
- The snapshot must be **deterministic**: no `HashMap` in the output, no timestamp, fixed seeds.
- Workflow:
  1. run the test and observe the difference, without blessing;
  2. run `cargo insta test` to generate the `.snap.new`;
  3. a **human** reviews the diff and accepts.
- `.snap.new` files are never committed (`.gitignore`).

## 5. Headless Bevy App

```rust
let mut app = App::new();
app.add_plugins(MinimalPlugins).add_plugins(SimPlugin);
// manual fixed step: TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(1.0 / 30.0))  (name to check in 0.20)
for _ in 0..30 { app.update(); }   // about 1 s of simulation
```

- No `LogPlugin` in tests: it registers only once per process. nextest isolates each test in its own process, which helps.
- Fixed seeds for every RNG (`SimRng::from_seed(42)`).
- **Schedule shuffling** (Bevy 0.20, `debug` feature): run the `game_sim` tests with several `shuffle_seed` values (`ScheduleBuildSettings`). A failure reveals an implicit ordering dependency. Fix it with an explicit order.
- **Schedule ambiguities**: `game_sim::ambiguities(&mut app, &["game_"])`, on an app finished but never updated, lists the pairs of systems that touch the same data with no order between them (Bevy's ambiguity detection, ours only). The simulation and the server already require none (`crates/game_server/tests/schedule.rs`); a new app (the client) gets the same test.
- **Determinism**: replay the same scenario twice, then compare the full state (serialized components or hash).

## 6. Client and server in the same process

- Two `App`s (server and client), connected by an in-memory transport (aeronet's in-memory channel, or replicon's example backend: `bevy_replicon_example_backend`; check what lightyear 0.31 offers).
- Both Apps are advanced tick by tick in the test loop.
- Check: handshake, protocol version refused if different, replication of a component, converging prediction, rejection of an invalid intent.

## 7. Degraded network

Details and commands: `references/network-conditions.md`. Minimal matrix: 50/100/200 ms RTT, ±20 ms jitter, 1/5/10 % loss, reordering and duplication. To check: prediction error stays bounded, reliable channels converge, no memory growth.

## 8. Bots and load

- A bot mode of the client (`--headless-bot`): client plugins without rendering, scripted inputs (random walk, block edits, chat), logging of RTT, corrections and bytes.
- Hundreds to thousands of bots per machine against a server in `--profile profiling`. Watch the tick duration (p99), bytes per client, memory and the chunk queue.
- Run one: `cargo xtask load-test --bots N --threads T --seconds S --label NAME` (ADR 0030; `--dry-run` first): builds the `load_test` server and `game_bots` in `target/load-test`, a fresh world per run, server and bots pinned to the two halves of the cores, then `summary.txt` in the run folder with the plateau's tick p50/p99/p99.9/max by phase, per-link bytes, database queue, memory, the bots' joins and saturation, and the verdict (tick p99 <= 16 ms, no tick over 33.3 ms nor started a tick late, every bot joined and in game to the end, none refused, the players' chunks delivered, the bots kept up, no database refusal, and every counter the scenario `requires` rose while all the bots played: a scenario made to measure a mechanism names the counter that proves it ran). Bots in release only (a debug bot's update costs a large share of a tick).
- Targets (ADR 0029): 100 players with ease, 1000 as the goal. Also measure the replication cost per client (Replicon's change collection grows with entities × components × clients, lightyear#1350) and the world database writer's queue. The test needs our `MAX_PLAYERS` ceiling (16) and lightyear netcode's client cap (256 by default, `ServerConfig::with_max_clients`) raised for the run; raising them for real players waits for the results.
- Not in the fast CI: scheduled or manual job, results noted in the PR that touches performance.

## 9. Damaged messages and long tests

```sh
cargo xtask long-tests                          # the `long:` ignored tests and the damaged messages
cargo xtask long-tests damaged --cases 200000   # after a change of a decoder
cargo xtask long-tests gpu                      # `needs a GPU`; `lan`: `needs a local network`
```
A `damaged_*` property test starts from valid bytes (the golden files, a tile, a registry), changes, cuts or lengthens them, and wants a refusal or a value within our bounds. Proptest minimizes a failure and keeps its seed (`*.proptest-regressions`, committed): turn it into a unit test, then fix. Coverage-guided fuzzing (cargo-fuzz, nightly) comes with the X1 gate.

An `#[ignore]` says who runs it: its reason begins with `long:`, `needs a GPU`, `needs a local network` or `measurement:` (by hand, in release), and an xtask test refuses any other.

## Pitfalls

- `std::time::Instant`, `thread::sleep` or a real wait in a test: slow and flaky. Advance time manually. One exception: lightyear's conditioner and pings run on the wall clock, so the conditioned tests pace each step to at least one tick of real time (`Game::condition_links`), which turns their delays into upper bounds in steps.
- `HashMap` iteration order in an assertion or a snapshot.
- Testing only the nominal case of a server handler: the rejections are what protect the game.
- Accepting a snapshot without reviewing it.
- Performance thresholds in unit tests: guaranteed noise in CI. Use benchmarks.
