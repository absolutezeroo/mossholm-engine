# AI control and modular bots: stages

The owner's request of 2026-12-22: load-test bots that are easy to extend with each new feature, and an AI agent able to control the whole game, for development only (never in a player build). Research: `reports/AI game control and bots.md` and `research_notes/AI game control and bots/`. Decision: ADR 0054; ADR 0030 is amended with B3 and ADR 0027 with A3. The two tracks are independent. One commit per stage, its failure modes written as tests first. No stage changes the protocol.

Load tests and anything that opens a window need the owner's agreement first.

## Bots

A behaviour becomes a small trait with a pure `decide(seen, rng, act)`, one file each with its parameters and tests. One ordered, append-only list generates the profiles, the mix and the `bots.ron` section. The harness owns sequence numbers, pacing, the server's answers and the counters per behaviour. No behaviour tree, no plugin per behaviour, no automatic registration: a load test needs a fixed rate and a stable order.

| Stage | Content | Done when | Needs |
|---|---|---|---|
| B1 (done 2026-12-23) | Golden test of today's decisions, on unmodified code, through `BotsConfig::bot(i)` then the constructor | It fails when a random draw is removed or two mix entries are swapped | |
| B2 (done 2026-12-23) | `--bots-config` made absolute before the bots start in the run folder | A test on the arguments; `--dry-run` shows the absolute path | |
| B3 (code done 2026-12-23, golden unchanged; the load comparison is left) | The trait, four behaviour files, the list | B1's golden unchanged; old and new bots alternated three times each at 100 bots, p50 and p99 within the spread | B1 |
| B4 (done 2026-12-23) | The harness: any `ClientIntent`, pacing, answers, counters | Each behaviour runs thousands of ticks with nothing held back; B1 unchanged | B3 |
| B5 (done 2026-12-23) | Parameters per behaviour in `bots.ron`; `game_bots --describe` (JSON); a fingerprint of the scenario in the history key instead of the file's name | Existing files give the same bots; a changed weight changes the key, a comment does not | B4 |
| B6 (done 2026-12-23) | `requires`: what a scenario must have exercised, checked as an increase over the plateau | No increase fails the run; a flow ended during warm-up fails; an unknown counter is its own error | B4, a minimal `--describe` |
| B7 (done 2026-12-23) | A behaviour that sends a configured command, the right granted to that bot only, and a scenario of large flows (the fluids session's need) | In process: only the granted bot can pour. Then 100 bots with and without the flow, `fluid_steps` rising | B6 |
| B8 (done 2026-12-23) | Coverage: every `ClientIntent` is sent by a behaviour or excused in writing | A new variant does not compile until it is listed; a stale excuse fails | B4 |
| B9 (done 2026-12-23) | View distance, looks and far-view tile acknowledgements, off by default | A scenario with its own `requires` | B6 |
| B10 (code done 2026-12-25) | A behaviour that does the steps its scenario writes down, and `config/load-test/mechanics.ron`: falls, pushes, answers and spreads kept busy by scripts, collapses by settlers who cut what stops them (second audit, PERFORMANCE-06) | Its steps in order, once then in a loop; the blocks it names exist in the pack. Then the run itself, not made yet: its `requires` say whether each mechanism really worked | B6 |

Facts for B7: `admins` in `server.ron` is ignored on a fresh world (unknown players), so the grant goes through the operator console (`/grant <player> mossholm.fluid <minutes>`) on the server's stdin, which the runner closes today. The throwaway world needs `allow_cheats: true`, written only for scenarios that ask for it. Flows are capped at 256 cells a tick in all and 32 per chunk by default: at least eight chunks must flow at once.

Baseline reported by the fluids session (not reproduced here), the main branch at 667dce58, `cargo xtask load-test --bots 100 --threads 8 --seconds 180`: tick p50 8.60 ms, p99 15.77 ms, max 52.2 ms, `fluid_steps` 0. Compare p50 and p99 only: one slow tick decides the maximum.

Result of B7 (2026-12-23, 100 bots, 8 threads, 180 s, `flow.ron` and `flow-control.ron` three times each in the order F C C F F C; every bot joined and kept up, bots' lateness p99 0.8 to 1.0 ms; medians of the three runs):

| | with the flow | control |
|---|---|---|
| tick p50 / p95 | 6.86 / 9.17 ms | 6.55 / 8.54 ms |
| `update` p50 / p95 | 0.58 / 1.20 ms | 0.49 / 0.63 ms |
| tick p99 of each run | 21.7, 37.1, 9.8 ms | 10.1, 9.8, 9.4 ms |

- **The high p99 of two runs is not the flow.** 45 and 52 `update` phases took 12 to 62 ms, also in seconds without a fluid turn. In the 14 slow ticks looked at in `server.log`, each stall comes right after a log line is written, once a "player joined" and not a command. The server writes its log on the tick's thread, and a command that needs a right logs one line each time (about 4,000 a run, none in the control). Why a write takes up to 62 ms on this machine is not known; the third run had no stall. Fixed on 2026-12-23: the server's log has its own thread (`game_server` `log_writer.rs`); the load tests are to be run again to see the stalls gone.
- **The flow measured is light**: 56 to 111 turns a second, for a budget of 256 a tick. Most of the bots that walk straight ahead stop against the relief within 150 blocks (their saved positions) and pour again where they already poured. `spread` walks the same way, so its runs stream less than meant. Fixed on 2026-12-23 (`behaviour/walk.rs`: a held bot takes another way): 15 `spread` bots on the shipped terrain for 120 s, the old and the new ones once each, end at a median of 61 then 308 blocks from the spawn, and in the last 40 s the server generates 279 then 1,773 chunks. The flow itself is still to be measured again.
- **The machine was not idle**: programs were being removed from it during the first two controls and the second run with water. The first run with water, whose stalls are the same, came before.
- **The control is not the same walk**: with water the bots of some runs go further, and their server holds up to 5,900 chunks instead of 3,300.

## AI control

| Stage | Content | Done when | Needs |
|---|---|---|---|
| A1 (done 2026-12-23: go) | Prototype: the full client without winit, drawing into an image | Ten minutes without a panic; terrain, character, HUD and menus in the image; injected clicks grab, break and place; no window, focus or pointer taken. Go or no-go | |
| A2 (done 2026-12-23) | The offscreen mode as a validated setting; screenshots of the camera's image; its own `client.ron` | `menu-check` passes offscreen while another program has the focus | A1 |
| A3 | `stop`, action ids, numbered events with a `lost` count, a total deadline per connection | Tests: stop during a chord and a 60 s hold, two starts in one frame, session ended mid-action, event ring overflow, an event before its wait | |
| A4 | Crate `game_remote`: the method table, then `game_mcp` over today's methods; `.mcp.json` | The table equals the registered methods; an agent opens a world, walks, takes a screenshot and stops | A2, A3, the owner's answers on `rmcp` and `.mcp.json` |
| A5 | The full pitch range, the view mode in `status`, text typed into fields and the console, command replies | A typed `/whoami` returns its reply | A3 |
| A6 | Reading the world: `observe`, `cells`, `find`, `block`, the placeable blocks | Not loaded is never air; every read bounded; frame cost measured | A3 |
| A7 | `look_at`, `select`, `break`, `place`, `interact` | Against the real server: accepted, refused by each side, never answered; then an offscreen run | A2, A6 |
| A8 | `goto`: jump reach and `step_player` cost measured first, then flat ground, steps, jumps and drops | Property test: the real simulation walks every path returned; every task ends | A7 |
| A9 | Scenario files, on the real client and headless | A past bug replayed as a test that fails without its fix | A7 |
| F1 (done 2026-12-23) | Freeze test, headless, one clock for client and integrated server | 60 s still then resumed: no disconnection, no timeline shift, no long rollback; exactly N server ticks stepped | |
| F2 | `pace`: freeze, step, resume; single player only | Leave and quit while frozen save; refused with a LAN guest; `stop` works while frozen | F1 passed, A3, the owner's answer |

Result of F1 (`crates/game_client/src/net/tests/freeze.rs`): with one clock for both sides, nothing to correct after a freeze (no timeline jump, no rollback, the same lead), at 2 s and at 65 s; a step is exactly one server tick. The server's tick frozen alone for 3 s made the client's timeline jump 7 times: the clock must be shared. An edit made while frozen shows on its client at once; the server applies it when time moves on, once it has simulated the tick the client was at (ADR 0070: a few steps).

Result of A1 and A2 (`crates/game_client/src/debug/remote/offscreen.rs`, the real `game.exe`, Windows, Vulkan): 300 s of play in a ten-minute session, exit code 0, about 60 frames a second, memory level at 825 MiB; 21 edits accepted, none refused; terrain, character in third person, crosshair, target and menus in the images. Sampled 12,006 times: no window, visible or hidden, and never the focus. `cargo xtask menu-check <game.exe> --offscreen` passes in 29 s. Not covered: what only a real window has (focus lost, resize, vsync).

First: B1, B2, A1 and F1. They need no new dependency.
