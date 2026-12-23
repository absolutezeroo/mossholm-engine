# Modular load-test bots: one file and one configuration entry per new behaviour

Read at branch `tools/ai-control`, commit `92808d2a`, protocol v14, on 2026-12-22. Nothing was compiled or run. Repository facts were read in the source. Web facts were read through a page-to-text tool that summarises, so they are paraphrases unless quoted. "Inferences" hold reasoning and recommendations, not verified facts; code blocks are uncompiled sketches.

## 1. What concrete design is recommended, and what in today's code asks for it?

### Takeaway
Use a small object-safe trait, one file per behaviour, one ordered list that generates the enum, the `mix` and the `behaviours` section, and one shared harness that owns sequence numbers, pacing, answers and metrics. No behaviour tree, no Bevy plugin per behaviour, no auto-registration. Lock today's decisions with a golden test **before** touching anything.

### Cited Findings
**What a new behaviour costs today**
- It edits five places: the `Profile` enum and `Profile::ALL`, the fields shared by all profiles (`leg`, `leg_left`, `edit_interval`, `next_edit`, `seq`), the `match` in `Behaviour::next`, the return type `(MoveInput, Option<(u32, Edit)>)`, and `drive`, which only knows how to send an `EditRequest` — [behaviour.rs](../../crates/game_bots/src/behaviour.rs)
- It also edits `Mix` (four named fields, `weights()` returning `[(Profile, u32); 4]`), a top-level key per parameter (`edit_interval_ticks`), its check and its template entry — [config.rs](../../crates/game_bots/src/config.rs)
- A new counter is written by hand in `BotStats`, `Snapshot` (struct, `Debug`, `new`, `merge`), `publish` and `Interval` — [bot.rs](../../crates/game_bots/src/bot.rs), [runner.rs](../../crates/game_bots/src/runner.rs)
- Bots exercise 2 of the 7 `ClientIntent` variants (`EditRequest`, `ChunkAck`) and 1 of the 4 `Edit` variants (`Break`). Never sent: `SetViewDistance`, `Command`, `SetAppearance`, `SetFarView`, `TileAck`, `Edit::Place`, `Edit::BreakPart`, `Edit::Interact` — [edit.rs](../../crates/game_protocol/src/edit.rs), [behaviour.rs](../../crates/game_bots/src/behaviour.rs), [bot.rs](../../crates/game_bots/src/bot.rs)

**What the roadmap will ask for**
- Far view step L8 needs "a load test with tile-acking bots" — [far-view.md](../../docs/specs/far-view.md)
- Inventory step I3 adds a `ClientIntent` family carrying `SlotAction` (move, split, merge, drop, swap, craft...) — [ADR 0025](../../docs/adr/0025-inventory-protocol.md), [ROADMAP](../../docs/ROADMAP.md)
- LT-8's plan includes a 0 to 200 spike and a 1 to 2 h soak; F08 waits for a load-test campaign on a stable reference — [report](../../reports/Server%20load%20testing%20with%20bots.md), [ROADMAP](../../docs/ROADMAP.md)

### Inferences
**Files**
```
crates/game_bots/src/
  behaviour.rs            trait, Seen, Act, the behaviours! list, drive (harness)
  behaviour/idle.rs crowd.rs spread.rs builder.rs     one file each: Params + logic + tests
  behaviour/pace.rs       intent budget
  behaviour/intents.rs    IntentKind (exhaustive) and the coverage list
  session.rs              protocol duties: chunk acks, later tile acks, view, look
  stats.rs                per-behaviour counters
```

**Types**
```rust
/// Pure: no clock, no I/O, no World. All randomness comes from the BotRng given at build.
pub trait Behaviour: Send + Sync + 'static {
    fn decide(&mut self, seen: &Seen<'_>, act: &mut Act<'_>);
}

pub trait BehaviourParams: DeserializeOwned + Serialize + Default + Clone {
    const DOC: &'static str;                       // template text
    fn check(&self, path: &str, origin: &ConfigOrigin, errors: &mut ConfigErrors);
    fn build(&self, rng: BotRng) -> Box<dyn Behaviour>;
}

pub struct Seen<'a> {
    pub tick: u64,                                 // decisions since in game, as today
    pub feet: Option<BlockPos>,
    pub answers: &'a [Answer],                     // this frame's answers to this bot's requests
}

pub enum Answer {
    Edit { seq: u32, result: EditResult },
    Command { request_id: u32, outcome: CommandOutcome },
    View { chunks: u8 },
}

impl Act<'_> {
    pub fn set_input(&mut self, input: MoveInput);          // default each tick: stand still
    pub fn edit(&mut self, edit: Edit) -> Option<u32>;      // harness numbers it; None = held back
    pub fn command(&mut self, line: CommandLine) -> Option<u32>;
    pub fn send(&mut self, intent: ClientIntent) -> bool;   // the rest; acks refused
}
```

**The list, the only shared line a new behaviour adds**
```rust
behaviours! {            // ORDER IS PART OF THE FORMAT: append only (see section 6)
    Idle    idle:    idle::Params,
    Crowd   crowd:   crowd::Params,
    Spread  spread:  spread::Params,
    Builder builder: builder::Params,
}
```
It generates `enum Profile` with `ALL` and `name()`, `struct Mix` (a `u32` per behaviour), `struct BehavioursParams` (one `Params` per behaviour) and `build(profile, params, rng)`. The repository already uses this idiom: `server_settings!` in [settings.rs](../../crates/game_server/src/config/settings.rs) and `sections!` in [layer.rs](../../crates/game_client/src/settings/layer.rs).

**Adding a feature then means:** one file, one list line, weights in a load-test mix, `config/bots.ron.example` regenerated, `cargo xtask codemap`. The coverage test (section 8) says when it was forgotten.

**Each abstraction and the need behind it**

| Piece | Need found | If absent |
|---|---|---|
| Trait + one file | central `match` and shared fields | every feature edits the same function |
| `Act` with numbering | `seq` and `request_id` must be unique per bot | each behaviour re-implements it |
| `answers` | commands and slot actions are request and answer | behaviours cannot chain steps |
| Pace guard | ADR 0030: bots play "within the server's rules" | rejections silently replace the measured path |
| Per-behaviour metrics | 114 of 465 edits refused at 100 bots, not broken down | a mixed run cannot be read |
| `fixed` counts | the first 10-bot run drew no builder | coverage depends on luck |

**Migration order (small pull requests)**
1. **Golden test only**, on unmodified code (section 6). Separately, fix the `--bots-config` path (section 6).
2. **Extraction**: trait, four files, list. No config, metric or protocol change. The golden file must not appear in the diff.
3. **Harness**: `Act`, `Seen::answers`, pace guard, per-behaviour counters and rows.
4. **Configuration**: open `mix`, `behaviours`, `fixed`, alias for `edit_interval_ticks`, scenario fingerprint in the header row and the plan.
5. **Coverage test** with its excuse list; one step in the `add-network-message` skill.
6. **First real users**: session requests (view distance, look, far view with `TileAck`), off by default, then a command behaviour, then `config/load-test/all.ron`.
7. **Only when needed**: join phases (with the LT-8 spike), content-aware and world-aware bots.

Steps 1 and 2 deliver the modularity. An amendment to ADR 0030 (status Proposed, names the four profiles) should go with step 2 or 3.

### Gaps
- Sizes and compile behaviour of the sketches are unverified.
- The testing skill still describes a `--headless-bot` client mode that ADR 0030 rejected ([SKILL.md](../../.agents/skills/testing-strategy/SKILL.md)): to correct in the same work.

## 2. Trait objects, enum dispatch, or Bevy systems per behaviour?

### Takeaway
Trait objects. At 1,000 bots the dispatch cost is negligible next to one `App::update` per bot, and the pure `decide` call keeps today's best property: behaviours are tested without an `App`.

### Cited Findings
- Each bot is its own `App` because lightyear 0.31.0 marks two connected clients in one app as an invalid topology — [game_bots AGENTS.md](../../crates/game_bots/AGENTS.md)
- Decisions run once per frame in `Update`, never in the fixed loop, so that a rollback never draws random numbers again — [behaviour.rs](../../crates/game_bots/src/behaviour.rs)
- Building an app and Bevy's first update cost far more than a tick, so every app is built and updated once before the clock starts — [runner.rs](../../crates/game_bots/src/runner.rs)
- In Bevy 0.20 every run condition of a system is evaluated, even when an earlier one is false — [PITFALLS](../../docs/PITFALLS.md)
- Published dispatch figures are weak and disagree: about 2.1 ns for `enum_dispatch` against 8.4 ns for `dyn` on [one course page](https://www.stanza.dev/courses/rust-performance/zero-cost/rust-perf-enum-dispatch) (no method given); a forum user reported 40 ns for one `dyn` call ([users.rust-lang.org](https://users.rust-lang.org/t/how-much-slower-is-a-dynamic-dispatch-really/98181); thread attribution from a search summary, not opened)
- `inventory` 0.3.25 (in `Cargo.lock` as a transitive dependency) states there is "no guarantee about the order" of registered items — [docs.rs](https://docs.rs/inventory/0.3.25/inventory/)
- Metaplay's bot client uses the same shape: one overridden `OnUpdate()` called each tick — [Metaplay](https://docs.metaplay.io/feature-cookbooks/automated-testing/botclient-testing.html)

### Inferences

| | Trait object | Enum dispatch | Bevy plugin per behaviour |
|---|---|---|---|
| Adding one | file + list line | file + list line + `match` arms (or a new dependency) | file + list line |
| Dozens of behaviours | each bot stores only its own state | each bot has the size of the largest variant | each bot's schedule grows with its plugin |
| Purity, tests | call `decide` in a loop | same | needs an `App` per test |
| Same seed, same decisions | plain call order | plain call order | depends on system ordering |
| Pacing | the harness is the only door | same | any system can take the `MessageSender` |

- Cost: 1,000 bots × 30 decisions per second = 30,000 calls per second. Even at 40 ns that is 1.2 ms of CPU per second over all threads.
- `inventory`-style registration is rejected for one concrete reason: `Mix::pick` walks the weights **in order**, so an unspecified order changes which bot plays what (section 6).
- `Box<dyn Behaviour>` must be `Send + Sync` to live in a Bevy resource. The current resource derives `Clone`; no use of it was seen in the crate.

### Gaps
- No measurement of a bot's `App::update` was found beyond "ten bots on two threads saturate in debug", so the ratio is argued, not measured.

## 3. What should a bot observe and output, and how are its rates bounded?

### Takeaway
In: tick, feet, and the answers to its own requests. Out: one input per tick and any number of intents through a paced door. Protocol duties (acknowledgements) stay in the session layer, outside behaviours.

### Cited Findings
**Observation**
- `read_world` runs before `drive`, must read every message in the frame it arrives (lightyear drops unread ones in `Last`), counts `ChunkData` without decoding, and ignores everything but unloads and edit answers — [bot.rs](../../crates/game_bots/src/bot.rs)
- `EditResult::Rejected` carries the cell and its contents, **not the reason**; `CommandOutcome::Failed` does carry one, `RateLimited` included — [edit.rs](../../crates/game_protocol/src/edit.rs), [command.rs](../../crates/game_protocol/src/command.rs)
- Edit answers come in request order; an edit dropped by the per-frame cap is never answered — [world.rs](../../crates/game_protocol/src/world.rs), [edit.rs (server)](../../crates/game_server/src/edit.rs)

**Server limits (defaults, most of them settings)**

| Intent | Limit | Source |
|---|---|---|
| `EditRequest` | 1 per 6 ticks, burst 10, 8 per frame | [edit.rs](../../crates/game_server/src/edit.rs) |
| `Command` | 1 per 10 ticks, burst 5, 4 per frame, 256 bytes; silenced after 20 refusals in a row | [limiter.rs](../../crates/game_server/src/commands/limiter.rs), [commands.rs](../../crates/game_server/src/commands.rs) |
| `SetViewDistance`, `SetFarView` | 1 change per 15 ticks, latest wins | [stream.rs](../../crates/game_server/src/streaming/stream.rs), [far/stream.rs](../../crates/game_server/src/far/stream.rs) |
| `SetAppearance` | 1 change per 30 ticks | [appearance.rs](../../crates/game_server/src/appearance.rs) |
| `ChunkAck`, `TileAck` | bounded; excess throttles the link | [intents.rs](../../crates/game_server/src/intents.rs) |

- `game_bots` may not depend on `game_server`, except as a dev-dependency for tests — [AGENTS.md](../../AGENTS.md)
- The real client sends its look, view distance and far view when it connects or appears; bots send none of them — [appearance.rs](../../crates/game_client/src/net/appearance.rs), [view_distance.rs](../../crates/game_client/src/net/view_distance.rs), [far_view.rs](../../crates/game_client/src/net/far_view.rs)

### Inferences
- **Pass answers only.** World news (`BlockChanged`, `BlocksChanged`...) stays out of `Seen` until a behaviour needs it: in a crowd of builders it would copy messages into every bot for nothing. Cap the answers kept per frame (for example 256) and count the overflow.
- **Pace guard**: one token bucket per intent kind, in decision ticks. A request over budget is not sent, returns `None` and increments `held_back`. A burst of 1 is enough for honest bots.
  - The builder is unaffected: its interval is already at least 6 ticks.
  - One generic test runs every registered behaviour for thousands of ticks and requires `held_back == 0`. An honest behaviour therefore fails in a unit test, not in a load test.
  - A dev-dependency test compares the bots' budgets with the server's default limits, so the two cannot drift apart. (Whether every constant is reachable from outside `game_server` was not checked.)
- **Abuse behaviours**: none exists, so add only the hook when the first one comes: a `pacing()` method defaulting to `Paced`, overridden with `Unpaced { max_per_tick }`. Always keep a hard per-tick maximum, weight 0 by default, and never put one in a mix whose verdict judges capacity.
- **Acks are not behaviours.** `Act::send` refuses `ChunkAck` and `TileAck`: a missed or doubled ack would change the load of every scenario.
- **Session requests** belong to a `session` configuration section (`view_distance`, `far_view`, `appearance`), all unset by default. Turning them on makes joins more faithful but changes the load, so it must be a named scenario, not a new default.

### Gaps
- The reason for an edit refusal is only visible on the server. Breaking refusals down needs a server counter by `EditRejection`, not a bot change.

## 4. How should mixes, sequences, phases and parameters be modelled?

### Takeaway
Keep weighted mixes, add per-behaviour parameters and fixed counts. Write sequences as ordinary Rust inside one behaviour. Add join phases only when the spike test is actually run.

### Cited Findings
- **Locust**: user classes have a `weight`, or a `fixed_count` that ignores weights and is spawned first — [writing a locustfile](https://docs.locust.io/en/stable/writing-a-locustfile.html)
- **Locust** calls TaskSets "an advanced feature and only rarely useful": loops and control statements usually do the same job, and one task running the whole flow is often easier than a sequential set — [tasksets](https://docs.locust.io/en/stable/tasksets.html)
- **Locust** shapes over time: `tick()` returns `(users, spawn_rate)` about once a second, optionally the user classes allowed, or `None` to stop; the example is a list of stages — [custom load shapes 2.43.1](https://docs.locust.io/en/2.43.1/custom-load-shape.html)
- **k6**: named scenarios, each with an executor, `startTime`, its function, environment and tags; they run in parallel or are offset in time — [scenarios](https://grafana.com/docs/k6/latest/using-k6/scenarios/)
- **k6** warns that in a closed model a slow target lowers the load exactly when it is most stressed (coordinated omission) — [open vs closed](https://grafana.com/docs/k6/latest/using-k6/scenarios/concepts/open-vs-closed/)
- **Gatling** separates open injection (arrival rate) from closed (concurrent users), chains steps, and forbids mixing both models in one chain — [injection](https://docs.gatling.io/concepts/injection/)
- **Goose** (Rust, 0.19.3): weighted scenarios made of weighted, optionally sequenced transactions that are function pointers — [docs.rs](https://docs.rs/goose/latest/goose/goose/index.html)
- **Riot, VALORANT**: a mock client, not the real one; discrete helper actions composed into ordered scenarios (matchmaking, store purchase, loadout edit), started at rates estimated from real data; background polling runs for every simulated player — [Riot](https://www.riotgames.com/en/news/scalability-and-load-testing-valorant)
- **Metaplay** recommends covering as many features as practical at realistic frequencies, plus some "try everything once" behaviour — [Metaplay](https://docs.metaplay.io/feature-cookbooks/automated-testing/botclient-testing.html)
- **EVE Online**: thin clients are the normal client without graphics, driven by a command line, hundreds at once — [Engadget, 2011](https://www.engadget.com/2011/10/02/eve-evolved-time-dilation-and-the-war-on-lag/)
- ADR 0020 asks for all-optional layers, unknown keys refused, one validation pass collecting every error, and a generated example file — [ADR 0020](../../docs/adr/0020-layered-configuration.md)
- `parse_layer` stops at the first syntax or unknown-key error, with its position; only the validation pass lists several — [source.rs](../../crates/game_content/src/config/source.rs)
- `Template` supports nested sections — [template.rs](../../crates/game_content/src/config/template.rs)
- The first 10-bot run drew no builder at a 10 % weight — [lt8_runs.md](../Server%20load%20testing%20with%20bots/lt8_runs.md)

### Inferences
**Target file (still version 1)**
```ron
(
    version: 1,
    mix: (crowd: 60, builder: 10, asker: 5),  // a behaviour left out weighs 0
    fixed: (asker: 1),                        // exact counts, first bot indices, before weights
    behaviours: (
        builder: (interval_ticks: 30),
        asker: (interval_ticks: 60, line: "whoami"),
    ),
)
```
- `asker` is a neutral mechanism name; `help` and `whoami` are engine commands any player may run ([builtin.rs](../../crates/game_server/src/commands/builtin.rs)).
- **Typed structs from the list, not a map of names.** `serde` then gives position, unknown-key refusal and the list of valid names for free. A type-erased map through `ron::Value` would report several bad types at once but lose positions.
- **Trap**: put `#[serde(default)]` on each `Mix` field, never on the struct. On the struct, `mix: (crowd: 1)` would take 10 idle, 30 spread and 10 builder from `Mix::default()`.
- **Checks**: every weight, `fixed` total at most `bots`, and each behaviour's `check` under its path (`behaviours.builder.interval_ticks`). Parameters are checked even at weight 0, so a file is valid or not whatever its mix.
- **Phases**, when needed: a list of `(at_secs, bots, joins_per_second)`, empty meaning today's ramp, resolved by a pure `start_time(index)`. The verdict's plateau counts only rows with every bot connected ([analysis.rs](../../crates/xtask/src/load_test/analysis.rs)), so the last phase must reach `--bots`. Bots that leave and return need a disconnect path and are a separate step.
- **Open or closed**: joins and edit timers are open (a slow server does not slow them), which is right for capacity. A behaviour that waits for an answer is closed: it needs a timeout in ticks, and its metrics must show requests left unanswered.

### Gaps
- No published bot mix with percentages for a voxel or survival game was found; the weights remain assumptions.
- Veloren's own bot tool could not be found (the guessed path returned 404).

## 5. Is a state machine, behaviour tree or utility AI justified?

### Takeaway
No. A plain trait is enough, and a behaviour that needs phases keeps a private `enum` in its own file. Revisit only if several behaviours must share and recombine the same multi-step parts.

### Cited Findings
- The most complex behaviour today is `crowd`: one timer and one random leg — [behaviour.rs](../../crates/game_bots/src/behaviour.rs)
- Adobe's Bot Army does use behaviour trees for load tests, for composition: they "declaratively express complex and variable sequences of actions", and the same trees serve integration tests — [Bot Army](https://bot-army.hexdocs.pm/readme.html)
- The repository forbids crates that target another Bevy version — [AGENTS.md](../../AGENTS.md)

| Crate | Kind | Latest | Bevy | Usable on 0.20 |
|---|---|---|---|---|
| [bevior_tree](https://lib.rs/crates/bevior_tree) | behaviour tree | 0.12.0, 2026-10-15 | 0.20 | yes |
| [bevy_behave](https://lib.rs/crates/bevy_behave) | behaviour tree | 0.5.0, 2026-02-06 | 0.18 | no |
| [seldom_state](https://lib.rs/crates/seldom_state) | state machine | 0.16.0, 2026-04-02 | 0.18 | no |
| [big-brain](https://lib.rs/crates/big-brain) | utility AI | 0.22.0, 2024-11-30 | 0.15 in its dependencies | no |

### Inferences
- These crates run as ECS systems inside the app, which gives up the pure `decide` and adds systems to every bot's schedule.
- Utility AI chooses the best action from a rich view of the world. A blind bot has no such view, and a load test wants a **fixed** action rate, not a clever one.
- Reuse between behaviours starts as plain functions (`walk_leg(&mut rng)`), as Riot's helper actions do.

### Gaps
- `bevior_tree`'s determinism and per-app cost were not examined.

## 6. How do today's load tests stay comparable?

### Takeaway
A decision is reproducible only if the number and order of random draws, the order of the behaviour list and the tick counter all stay the same. A golden file written from today's code locks the three. The recorded history has no load-test line yet, so this is the cheapest moment to fix the plan's key.

### Cited Findings
**What decides a bot's actions today** (all in [behaviour.rs](../../crates/game_bots/src/behaviour.rs) and [config.rs](../../crates/game_bots/src/config.rs))
- `BotRng::for_bot(seed, index)`, then draw 1: `Mix::pick`, `below(total)` walked in the order idle, crowd, spread, builder.
- Draws 2 and 3 happen in `Behaviour::new` **for every profile**: a heading, then `below(edit_interval)`.
- `crowd` uses neither, then draws three times per leg (length, walk or stand, heading). `spread` uses draw 2. `builder` uses draw 3.
- The tick counter advances only while in game; `builder` numbers its edits from 1.

**Files and history**
- Both committed mixes list all four fields and nothing else — [crowd.ron](../../config/load-test/crowd.ron), [spread.ron](../../config/load-test/spread.ron)
- `perf/history/` holds 3 `run` and 2 `accept` lines and no `load` line; earlier load tests are prose in `lt8_runs.md` — [history](../../perf/history/4606c13732bfe3ef.jsonl), [lt8_runs.md](../Server%20load%20testing%20with%20bots/lt8_runs.md)
- A plan is keyed by bots, threads, seconds, warm-up, seeds, pinning and the bots configuration's **file name only**; with no file, nothing names the default mix — [load_test.rs](../../crates/xtask/src/load_test.rs)
- Observed run-to-run noise was about ±20 % while another session was compiling — [lt8_runs.md](../Server%20load%20testing%20with%20bots/lt8_runs.md)
- `xtask load-test` passes `--bots-config` through unchanged but starts the bots with the run folder as working directory, and `game_bots` opens the path as given — [load_test.rs](../../crates/xtask/src/load_test.rs), [main.rs](../../crates/game_bots/src/main.rs)

### Inferences
**Rules for the refactor**
1. The four existing `build` functions make the same two draws in the same order, unused ones included, with a comment saying why. Dropping `crowd`'s two "useless" draws would change every crowd bot.
2. The list is append-only and never sorted. Sorting by name would reassign most bots.
3. New behaviours weigh 0 in the default mix: `total` and every assignment stay identical.
4. `fixed` is empty by default and draws nothing.
5. The pace guard and the metrics never draw from the bot's random source.

**Golden test (step 1, before any refactor)**
- Go through `BotsConfig::bot(i)` then the constructor, as `prepare_bot` does. The existing unit tests skip the `pick` draw, so they would miss a shift between the two.
- Content: the profile of bots 0 to 127 for the default mix, the two committed mixes and a 1:1:1:1 mix, with seed 1 (the `xtask` default) and the code default seed. Then, for several bots of each profile, 3,000 ticks with no position for the first 40, at intervals 6 and 30.
- Format: a committed text file with the first 64 decisions in clear and a hash of the full sequence. Clear lines show *what* changed; the hash covers the rest.
- Only a small adapter (decision to text line) may change during the refactor.
- Mutation check, as PITFALLS asks: remove one unused draw, swap two list entries, start `seq` at 0; each must fail.
- Same decisions do not mean the same load: positions and answers still depend on timing. Confirm with a few runs of one plan before and after on a quiet machine (ask the owner first).

**Compatibility of `bots.ron`**
- Existing files keep working: `mix` accepts a superset. `edit_interval_ticks` stays readable as an alias of `behaviours.builder.interval_ticks`; setting both is an error. The template writes only the new form. No version bump is needed because no old file changes meaning.

**Plan key**
- Editing `crowd.ron`, or changing the default mix in code, would silently compare different loads. Have the bots write a fingerprint of the **resolved** scenario (mix, fixed, parameters, session, phases) in their header row, and append it to the plan. Hashing the file instead would split plans on a comment edit and still miss the code defaults.

**Probable defect, read in the code and not run**
- The command written in both mix files (`--bots-config config/load-test/crowd.ron`) would look for that path inside the run folder and fail. Fix: make the path absolute in `xtask` before spawning. The 2026-12-13 runs may have used an absolute path or another launcher.

### Gaps
- Only this worktree's history was read; another machine or branch may hold `load` lines.

## 7. Which per-behaviour metrics, and in what rows?

### Takeaway
Keep every existing field and add one `behaviours` object per row, filled by the harness, so that a behaviour gets its metrics without writing any code.

### Cited Findings
- Rows are `header`, `interval` (cumulative counters, one a second) and `end`; only `end` has distributions — [runner.rs](../../crates/game_bots/src/runner.rs)
- The header names neither the mix nor how many bots play each profile — [runner.rs](../../crates/game_bots/src/runner.rs)
- `xtask` reads the fields it knows by name, treats a missing number as 0, ignores unknown keys and does not read `format` — [analysis.rs](../../crates/xtask/src/load_test/analysis.rs)
- History metrics are free name and value pairs; only four are compared, none from the bots — [load_test.rs](../../crates/xtask/src/load_test.rs)
- k6 tags every metric with its scenario and lets thresholds target one scenario; it also has a stage tag — [scenarios](https://grafana.com/docs/k6/latest/using-k6/scenarios/), [tags](https://grafana.com/docs/k6/latest/using-k6/tags-and-groups/)
- Riot's services report successes, failures and run times per operation; a test passes only if every metric stays in bounds for its full duration — [Riot](https://www.riotgames.com/en/news/scalability-and-load-testing-valorant)

### Inferences
```json
{"kind":"interval","t_ms":60000,"edits_sent":351,"...":"unchanged",
 "behaviours":{"builder":{"bots":10,"in_game":10,"held_back":0,
   "intents":{"edit_request":{"sent":351,"accepted":300,"rejected":51,"unanswered":0,
                              "answer_ticks_p50":2,"answer_ticks_p99":4}}}}}
```
(numbers invented to show the shape)
- **Header**: add `mix`, `assigned` (bots per behaviour) and `scenario` (the fingerprint).
- **Answer delay** in ticks, from numbering in `Act` to the answer: the player-side view of server delay that is missing today. It is measured in bot updates, so it is meaningless in a saturated run.
- **Storage**: a fixed array indexed by behaviour and intent kind in `Snapshot`, merged in one loop. This replaces the hand-written fields for new counters.
- **Totals stay** as they are, so `analysis.rs` and old files keep working. Adding fields does not need a new `STATS_FORMAT_VERSION`; changing a meaning would.
- **History**: record `bots.<behaviour>.<metric>` pairs, not compared at first. A useful later check: a behaviour with bots in game but nothing accepted fails the run, since the feature was not really exercised.

### Gaps
- No custom counter per behaviour is proposed: no current need. Add one when a behaviour has an outcome that is not an intent's answer.

## 8. Can a missing bot coverage of a new message be detected?

### Takeaway
Yes, with a unit test in `game_bots` and no `xtask` check. An exhaustive `match` makes a new `ClientIntent` variant a compile error there, and a test then demands a behaviour that sends it or a written reason.

### Cited Findings
- Protocol enums are never `#[non_exhaustive]`, precisely so that a new variant is not hidden by a `_` arm — [AGENTS.md](../../AGENTS.md)
- The server already matches `ClientIntent` exhaustively, twice — [intents.rs](../../crates/game_server/src/intents.rs)
- The repository already keeps exceptions with their reasons (`allowed_words.txt`) — [AGENTS.md](../../AGENTS.md)

### Inferences
```rust
intent_kinds! { EditBreak, EditPlace, EditBreakPart, EditInteract, ChunkAck, SetViewDistance,
                Command, SetAppearance, SetFarView, TileAck }   // enum, ALL, exhaustive match

const NOT_EXERCISED: &[(IntentKind, &str)] = &[
    (IntentKind::EditPlace, "needs a content id: content-aware bots"),
    (IntentKind::EditInteract, "needs the aimed cell's state: world-aware bots"),
    // ...
];
```
- **Observed, not declared**: the test runs every registered behaviour for a few thousand ticks with scripted answers and collects the kinds really sent. A declared `SENDS` list could lie.
- It fails three ways: a kind neither sent nor excused, a kind both excused and sent (stale excuse), an empty reason.
- `ChunkAck` and later `TileAck` come from the session layer and are collected from its own test.
- Nest one level for enums that carry actions (`Edit` now, `SlotAction` with I3), or a whole inventory would count as covered by one `Move`.
- Second test: `config/load-test/all.ron` gives every registered behaviour a weight or fixed count above 0. Without it, a behaviour can exist and never run in a load test.
- Not worth enforcing now: `MoveInput` bits (bots never send back, left, right, sneak or fly) and server messages a bot ignores.
- Generating the enum and the `match` from one list also guarantees that `ALL` is complete, which stable Rust cannot otherwise check without a dependency. (`strum` and `enum_dispatch` are absent from `Cargo.lock`.)

### Gaps
- The compile error lands on whoever changes the protocol, in a crate they may not expect: the `add-network-message` skill must name this step.

## 9. What boundary would keep blind bots cheap once a world-aware bot exists?

### Takeaway
Three tiers, chosen per behaviour, with blind as the default. Only a behaviour that asks for the world pays for decoding, and its world lives in a separate resource, never in `Blocks`.

### Cited Findings
- "No content, no world": without `Blocks` the client simulation never moves the bot's player; the test `a_bot_app_has_the_protocol_and_no_content` checks its absence — [AGENTS.md](../../crates/game_bots/AGENTS.md), [bot/tests.rs](../../crates/game_bots/src/bot/tests.rs)
- Bots receive the registry snapshot at join and do not decode it — [bot.rs](../../crates/game_bots/src/bot.rs)
- `game_content::verify_snapshot(announced, decompressed_len, payload)` checks and decodes it, and `game_bots` may depend on `game_content` and `game_voxel` — [snapshot.rs](../../crates/game_content/src/snapshot.rs), [AGENTS.md](../../AGENTS.md)
- Ten bots of the default mix received 23,522 chunks in 60 s — [lt8_runs.md](../Server%20load%20testing%20with%20bots/lt8_runs.md)
- 200 bots already saturate the bots' half of the development machine — [lt8_runs.md](../Server%20load%20testing%20with%20bots/lt8_runs.md)

### Inferences

| Tier | Knows | Makes possible | Extra cost |
|---|---|---|---|
| Blind (default) | position, own answers | break below, commands, view changes | none |
| Content-aware | names to ids, from the snapshot | place against the block below | one decode per process, shared in an `Arc` by content hash |
| World-aware | chunks near the bot | interact, break parts, path finding | decompression and memory per bot |

- About 39 chunks per second per bot on average (23,522 / 10 / 60): decoding them for 1,000 bots would be about 39,000 a second, on the side that already saturates first.
- Mechanism when the need comes: `Params` returns a `Senses` value (`Blind`, `Content`, `World { radius }`) read once in `prepare_bot`; only then is the matching resource inserted. `read_world` keeps counting and acknowledging the same way in every tier, so the server sees the same client.
- Not `Blocks`: inserting it turns on client-side movement prediction, a different bot with a different cost.
- Bound the store by radius, and use `fixed` counts to keep such bots few. Their numbers never compare with blind runs.
- An AI that plays the whole game needs the world-aware tier or the real client; it should share the protocol layer, not the load-test behaviours.

### Gaps
- Decode time and memory per world-aware bot are unmeasured.
- Whether a placement under a blind bot's feet passes the server's rules (reach, overlap with the player) was not checked.
