# Block components: plan

A richer vocabulary of generic block components, for the roadmap's Block components row. The owner chose on 2026-12-22 to enrich the engine's components now, server scripts (ADR 0050) staying later: "on va rajouter des composants", "en rendant riches les components, ça fera une très bonne modularité". The reasoning, sources and numbers are in `reports/Generic block components and behaviours.md`, with its notes in `research_notes/Generic block components and behaviours/`.

Every engine studied keeps logic out of data; what lets data-only modders go far is a broad set of engine-owned components. ADR 0029 forbids random ticks, so the time-driven mechanics here (growth, reverts, falls) are catch-up and scheduled events, which makes them more declarative than in common survival games, where they are random-tick code.

## Decisions

The owner's, on 2026-12-22: every component below, the four core ones first (`surface` and `climbable`, `interact`, `falls`, `timed`), then push reaction, 16-way rotation, random visual offset, block-light dampening, multi-cell blocks, cave-in by support distance, per-block fluid reaction, event-driven spreading, and a thin declarative rule layer after the four core components.

Taken with the report's recommendations (approved with the plan; the owner may overturn them):

- **Slip** in per-mille slipperiness, 600 to 990: nothing grippier than the default 600, which would be a hidden speed boost through the `1/S³` acceleration term; slowing down belongs to `speed`.
- **Speed and jump authored as outcomes** (a top-speed fraction, a jump-height fraction), exact at our 30 Hz tick, rather than per-tick multipliers ported from a 20 Hz game.
- **Bounce**: a fixed restitution, suppressed while sneaking.
- **Interact**: a press during a timed toggle does nothing; a revert blocked by a player is rescheduled a bounded number of times, then skipped; `swing` stays beside `interact` for now.
- **Falls**: the final state at once, clients animate the fall; a block landing where it cannot stay breaks until items exist (then it drops); meeting the fluid layer is decided with water W7.
- **Growth**: caught up while unloaded, capped by a `server.ron` setting; open sky as its only light condition in v1 (the server has no block light, ADR 0042); a seeded uniform jitter per stage.
- **Rule layer**: after the four core components, before scripts' step S0.
- **Mining data** (block-side speeds or item-side rules): decided at I1.
- Engine names: `surface`, `climbable`, `interact`, `falls`, `timed`, `push`, `rotation`, `offset`, `dampening`. Game words stay in the pack's files and tests (`cargo xtask engine-names`).

Every new component: a variant of `Component` (`crates/game_content/src/blocks/components.rs`), its row in `RULES` (`components/rules.rs`), the registry, snapshot and hash (`CONTENT_HASH_VERSION` + 1) when clients read it, the content report, and the crate's `DESIGN.md` and `AGENTS.md`.

## Shared foundations

- **World clock**: a persisted game-tick counter in `world_meta`, advancing only while the server runs and, unless `world_clock_runs_when_empty` is on, someone plays, committed with every tick saved.
- **Scheduled block events**: one per-chunk scheduler (due tick to cell and expected state, ordered and de-duplicated), a `server.ron` budget dealt round-robin, firing only in observed chunks, rebuilt by a scan in the acquire task where the stored state says what is owed (ADR 0047's `scan_fluids`, ADR 0038's supports). Water W7 uses the same scheduler, agreed with the water session.
- **One transition core**: a change applied only if the cell still holds the expected state, shared by prediction and the server.
- **Cell record**: a block's own start tick, rate and seed, stored per chunk, for `timed`.

## Steps

| Step | Content | Gate |
|---|---|---|
| K0 | Documents: the report and notes, this plan, the ROADMAP row, glossary terms | Done 2026-12-22 |
| K1 | ADRs, Proposed for the owner: 0051 movement surfaces and climbing; 0052 world clock and scheduled block events (to host water W7's flow, agreed with the water work before code); the `interact` amendment of 0041; the `falls` amendment of 0045; 0053 `timed` and the cell record | Written 2026-12-22; 0052 and 0053 accepted on 2026-12-25, with a recommendation for each open point |
| K2 | `surface` content: parse, ranges, `RULES` row, Q16 tables derived at load with integer cube roots, registry, snapshot, hash | Done 2026-12-22 for the content side (parse, ranges at their line, `RULES` row, registry, snapshot, hash version 7, report format 10); the Q16 derivation moved to K3, beside the simulation's constants, so the client derives it from the snapshot with the same code |
| K3 | `surface_at` in `game_sim`: slip, speed and jump per surface instead of the baked ground constants (`physics/player.rs`); the server's speed bound from the loaded content | Written 2026-12-22 (`game_sim/src/physics/surface.rs`): constants computed on read rather than tabulated; ordinary ground unchanged bit for bit; an unknown cell freezes. There is no separate speed check on the server to bound (it simulates every input itself) |
| K4 | Bounce (restitution, sneak suppression, a minimum speed) | Written 2026-12-22: every rebound lower than the fall before it, sneaking lands, a jump pressed on landing never lowers it |
| K4b | Blocks drawn blended: `translucent` in the appearance file (ADR 0022's amendment of 2026-12-23), for the block or by state; the survival pack's `slime_block` is the first | Written: an opaque block of that name on a server, a state seen whole beside one seen through, blocks and fluids in one order, a moving copy; its look in game is still to be seen |
| K5 | `climbable`: a movement mode, the fall distance reset | Written 2026-12-22 with the survival pack's `ladder`: four speeds, `push` and `jump` per state (the owner, 2026-12-22: components come with all their parameters from the start); no new `MoveState` field |
| K5b | `drag`, `carries`, `lift`: blocks that slow, carry and blow bodies | Written 2026-12-22 with the survival pack's `cobweb`, `conveyor_belt` and `fan` |
| K5c | Animated block textures (the owner's request of 2026-12-22): a `.mossmeta` file beside the texture, and a block's `animation` by state (ADR 0022, amendment of 2026-12-22). Client side only. The belt, the fan, and the still textures of water and lava, which water W3 will draw with no more work | Written; the look on screen is the owner's review |
| K5d | Connected textures, as OptiFine's CTM (ADR 0022, amendment of 2026-12-22): `tiles` in the texture's `.mossmeta` (`full` 47, `compact` 5, `horizontal`, `vertical`, `top`, `repeat`, `random` weighted) and the block's `connect` (`with`, `inner_faces`, `under_covers`). Glass, a bookshelf and two sandstones ship with them | Written; the look on screen is the owner's review |
| K5e | Glows (ADR 0022, amendment of 2026-12-22): `<name>_glow.png` beside a texture, drawn whatever the shade; `strength`, `tinted` and its own `animation` in its `.mossmeta`, the block's `glow` by state. The amber lamp's heart is the first | Written; the look on screen is the owner's review |
| K5f | Moving parts (ADR 0059): `moving` in the appearance file, boxes that turn, slide and grow by state (`poses`, `ease`) and as time goes (`motions`: `turn`, `swing`, `slide`, `grow`, `keys`), carried by one another (`on`), beside the block's shape or in its place (`body: false`). They stay in the chunk's mesh; the vertex shader puts them in place from a table of poses. The survival pack's `oak_door` swings, its `slime_block` has a core, its `lever` is new. Client side only | Written: a door pressed twice on its way, a chunk unloaded, more parts on their way than there are slots, a mesh made before a change, a push or a fall carrying them; the look in game is still to be seen |
| K6 | Small components: `push(reaction)` as data, the 16-way rotation trait, the random visual offset (client side, seeded by position) | Offset written (ADR 0022, amendment of 2026-12-23): the outline follows the look, the collision does not. Rotation written (ADR 0034, amendment of 2026-12-23) with the survival pack's `oak_signpost`: placement at every boundary, the same turn in the mesher and the shader. `push` moved to K22: nothing pushes a block yet, and a component nothing reads would promise what the game does not do |
| K7 | The persisted world clock (`WorldClock`, ADR 0052, amendment of 2026-12-23): in the transaction of every tick saved, alone every `world_clock_save_interval_ticks`, and as it is when the server stops | Written: three runs of one world, each from the clock the one before ended with; killed at every point of a commit, the clock is that of the blocks found; a clock that would go back, or that nobody can read |
| K8 | The generic scheduler for block states (built with K10); the fluids keep their own (ADR 0052, amendment of 2026-12-22) | Kill test: an interrupted world owes the same events; idle worlds cost zero |
| K9 | `interact` (ADR 0041, amendment of 2026-12-22): `property`, `action` (`toggle`, `cycle(values, wraps)`, `set(value, from)`), `faces`, `sneaking`; compiled into one table (what a press writes from each value), `BlockRegistry::pressed` read by the shared resolver; a rate of its own on the server (`interact_burst`, `interact_refill_ticks`). The amber lamp is the first | Written |
| K10 | Timed revert: `interact`'s `revert: (after_ms, to)`, server data only (nothing sent, no hash change); the schedule of changes blocks owe (`mechanisms/scheduled.rs`, K8 for block states), its settings, a replayed `seq` dropped. The stone button is the first | Written: stale entries dropped; a player in the way; a load finds what is owed |
| K11 | `falls` content: checked, read into `ServerRules::falls`, server data only | Written: `RULES` row; hostile values |
| K12 | The fall on the server (`game_server/src/mechanisms/falls.rs`): the run, where it lands, one journaled set of changes, waiting at unknown chunks and players, `ColumnsFell` (protocol v17), its settings and metrics; ADR 0045, "As built" | Written: no block lost or doubled (proptest, replayed on a client); a stop, an unload, a full budget; the load test is asked first |
| K13 | The client's picture of a column (`game_client/src/terrain/fall/columns.rs`): the cells landed in drawn as they were until the copy gets there. The pack's sand and gravel come down | Written; to see on the real binary |
| K14 | Block-light dampening: `dampens(level, red, green, blue)` per state (ADR 0042, amendment of 2026-12-23). The survival pack's water turns a lamp's light blue with the distance | Written: the flood, its oracle and the engine share the rule; `perf gate` before the merge |
| K15 | `timed` content (`property`, `stages`, `jitter`, `needs`, `speeds`, `on_complete`, `while_unloaded`), read into `ServerRules::timed`; the pure stage function (`game_sim` `timed.rs`); two more tests for it and for `responds`, `near` and `sky_open`; ADR 0053, "as built at K15" | Written: the function's proptests; hostile values |
| K16 | `timed` runs on the server: a row for each cell, catch-up in the acquire task, changes in observed chunks within a budget, speeds judged again on what changed around; the survival pack's `crystal_bud`; ADR 0053, "as built at K16" | Written: watched and left alone give the same, a restart, a damaged row, a future time, a chunk full. To do, measured: a field of 10,000 cells; full chunks that load with time away past the bound (every row written again); the rows written while something toggles beside a dense field |
| K17 | `spreads`: a block takes those around it, judged on the cell to take when something changes near it (ADR 0060); the survival pack's grass comes back over dirt | Written: covers alone cost nothing, a proptest that a front takes all it can and ends under any budget, reloads, unknown chunks, hostile packs. To do, measured: a wide front in the load test |
| K18 | Cave-in by support distance: `span` and `chance` of `falls` (ADR 0045, amendment of 2026-12-23); no block of the pack uses it yet, the owner's choice | Written: a dome test, unknown chunks, loads; a proptest that no change forgets a block it held |
| K19 | Per-block fluid reaction | Done 2026-12-22 as water step W11 (`docs/specs/water.md`): the `reactions` of the `fluid` trait name blocks too |
| K20 | Multi-cell blocks: `multi_cell` (ADR 0056), one state per part, held together by the support rule, and a look by state (`states`, ADR 0022's amendment of 2026-12-23). The survival pack's `oak_door` is the first | Written: placed whole or not at all, pressed and broken as one, each part in turn taken by an edit, a wash, a lost floor or a changed pack, a chunk border with one side not loaded |
| K21 | Rules (ADR 0058): `responds`, what a block does when something happens to it: the engine's events, states, a test of what is around it, and a closed list of actions; run by the server alone, a tick after what caused it. The survival pack's `stone_pressure_plate` is the first; its door and pistons answer it, and the button. `content-report` lists the rules as written, with every other component (format 17) | Written: twice in a tick, a chain without end, a storm, a chunk not loaded, a player in the way, two blocks in one cell, a block of several cells, an unload, a world at rest; a proptest that every board comes to rest, with a client that applies what it is told; hostile files refused at load |
| K22 | Pushing (ADR 0057): `pushes`, a block that moves the ones before it one cell at a time when its state says so, and `push`, how a block takes it; the clients draw the blocks sliding. The survival pack's `piston` and `sticky_piston` are the first, pressed by hand or by a signal beside them (K21); its `slime_block` takes its neighbours along | Written: no block lost or doubled (proptest over closed worlds, with a client that applies what it is told), a chunk's edge, an unknown chunk, a player in the way, no room, two movers on one block, a stop between two steps |
| K23 | What a block leaves in its place: `becomes` (ADR 0033, amendment of 2026-12-23), for a player's break, a wash and a lost support; no block of the pack uses it yet | Written: twice in a row, what it leaves without a support, an unknown chunk, a player in the way, a cut structure, a wash that keeps the fluid out |
| K24 | Signals (ADR 0075): `signal`, a strength a block gives, carries, reads or compares, worked out a whole network at a time from the blocks that give, through whole blocks too, by wires that point where they are drawn, on walls and ceilings too; `connected` may `collides: false`; the game pack's door and pistons read one, its `copper_wire`, `signal_repeater`, `signal_torch`, `signal_comparator` and `signal_lamp` carry, delay, turn round, weigh and show it, and its logic blocks (`signal_and` to `signal_crossing`) work on it | Written: a proptest against an oracle written apart, over two chunks that come and go |
| K25 to K34 | What the mechanisms decide shown and explained, what scripts are told of a block, `field`, `senses`, `matches`, the load, a container's sides, `reservoir`, shafts, a lock as a mod | Planned 2026-12-27, K25 written, not built yet: [`block-mechanisms.md`](block-mechanisms.md) |

### As many components as useful, each with all its parameters

The owner's rule of 2026-12-22: a component comes with every parameter a pack could want from its first version (each optional, bounded, its default the ordinary behaviour), and the vocabulary grows as far as it is useful. What that means for the steps above and for components already there (proposed names, settled at each step):

| Component | Parameters aimed at | When |
|---|---|---|
| `climbable` | `up`, `down`, `sideways`, `sneak_down`, `push`, `jump` | Written (K5) |
| `surface` | `slip`, `speed`, `jump`, `bounce`, `sneak_bounce`, `bounce_max` (a cap on the rebound's height), `sprint` (may one sprint on it) | Written (K3, K4, the pass of 2026-12-22) |
| `holds_fluid` | `fluids` (which ones, by name or tag), `faces` (which sides let fluid through), `max_level` | Water W7, with `floodable` (the water work's) |
| `floodable` | what a fluid does on reaching it: `blocks`, `washes_away`, `destroys` or `holds`, per fluid | Water W7 |
| `push` | `reaction` (`moves`, `pushed`, `breaks`, `stays`), `weight`, `sticks` (`none`, `all`, `same`, `only`, `but`: blocks or tags moved together), per state | Written (K22) |
| `pushes` | `when`, `direction`, `reach`, `strength`, `pulls`, `head`, `shaft`, `delay_ms`, `step_ms` | Written (K22) |
| rotation (16 ways) | Two families of `orientable`, `eight_way` and `sixteen_way` (4 is `horizontal`); sneaking places it straight. `from` not built: a block hung on the face clicked is `horizontal` with `requires_support(side: behind)` | Written (K6) |
| `offset` | `sideways`, `down`, `up`, `step` (how far apart the places are), `rotate` (random quarter turns of the model), `column` (a column stands alike) | Written (K6) |
| `dampens` | `level`, or a channel's own `red`, `green`, `blue`, per state | Written (K14) |
| `interact` | `property`, `action`, `faces`, `sneaking` (K9), `revert` (`after_ms`, `to`, K10): written. `cooldown_ms` not built: a refusal only the server knows would flicker (ADR 0041) | K9, K10 |
| `multi_cell` | `cells`, `anchors` (the parts that may take the cell aimed at), `replaces`, `supported_parts` | Written (K20) |
| `falls` | `area`, `delay_ms`, `max_distance`, `bad_landing` (`breaks`, `rests`, `becomes`), `in_fluid` (`sinks`, `floats`, `becomes`), `becomes`, `span`, `chance` | Written (K11, K12, K13, K18) |
| `responds` | rules of `on` (`pressed`, `changed`, `fluid_changed`, `beside`, `told`, `after`, `loaded`, `stepped_on`, `stepped_off`, `entered`, `left`), `when`, `if` (`beside`, `near`, `sky_open`, `filled`, `occupied`, `chance`, `all`, `any`, `not`), `do` (`change`, `turn_into`, `tell`). Later, each with what it needs: sounds and particles, damage and loot, a change of the block beside | Written (K21) |
| `timed` | `property`, `stages`, `jitter`, `needs` and `speeds` (the tests of `responds` but `occupied` and `chance`: the sky, a fluid near, the block below), `on_complete` (`stops`, `restarts`, `becomes`), `while_unloaded` | Written (K15, K16) |
| `spreads` | `onto`, `within`, `up`, `down`, `at_least`, `after`, `jitter`, `needs` and `target_needs` (the tests of `timed`, on the cover and on the cell to take), `keeps` | Written (K17) |

New components, none of which another plan covers:

| Component | What it does | Parameters | Needs |
|---|---|---|---|
| `drag` | slows a body inside its cell, falls included (a web, tall growth) | `speed`, `fall`, `rise`, `jump`, `sprint`, `sneaking` | Written (K5b) |
| `carries` | moves a body standing on it (a belt) | `speed`, `direction` (local frame), `walking`, `sneaking` | Written (K5b) |
| `lift` | pushes a body inside its cell or before it (an updraft, a fan) | `speed`, `direction`, `time_ms`, `reach`, `fades`, `floats`, `sneaking` | Written (K5b) |
| `one_way` | solid from one side only (a platform jumped through, left by sneaking) | `from`, `sneak_drops` | Collision |
| `breaking` | how long it takes to break by hand | `time_ms`, `by_hand`, later tool classes | A break progress; tools with I1 |
| `becomes` | the block left in its place when it goes | `on_break`, `on_wash`, `on_unsupported`, `keeps` (the properties both have) | Written (K23) |
| `cave_in` | falls when too far from a support | `span`, `chance` of `falls` itself, with its delay, landing and `becomes` | Written (K18) |
| `sounds` | step, land, break, place, ambient | one entry per event, `volume`, `pitch` range | An audio system |
| `particles` | what it gives off | `texture`, `rate`, `speed`, `color`, `area` | A particle system |
| animated textures (appearance, not a component) | see K5c | see K5c | K5c |
| item looks by property (OptiFine's CIT; not a block component) | an item drawn with another texture or model by its name, wear or tags | rules by property, priority | Items (I1) |
| `seat` | a body sits on it | `height`, `turns` | Interact (K9) |
| `hurts` | harms a body touching it or inside it | `amount`, `every_ms`, `sneaking_safe` | Written (ADR 0086) |
| `cushions` | changes the damage of a fall | `percent` | Written (ADR 0086) |
| `burns` | catches and spreads fire | `catch`, `lasts_ms`, `becomes` | Fire, its own ADR |
| `signal` | `gives` (`when`, `level`, `sides`), `carries` (`shows`, `loss`, `sides`, `climbs`, `lies`, `points`), `reads` (`remembers`, `at_least`, `sides`, `after_ms`, `rises`, `falls`), `compares` | ADR 0075 (Proposed) | Written: worked out from what gives, a network at a time; the game pack's door and pistons read one, a wire and a repeater carry it |

Each step: failure modes as tests first (`docs/PITFALLS.md`), `cargo fmt`, clippy with `-D warnings`, the touched crates' tests (the workspace run for `game_sim`, protocol and persistence steps), `cargo xtask codemap`, `engine-names`, `protocol-check` when the wire changes (golden for the owner's review), `perf gate` after `game_voxel` or light steps.
