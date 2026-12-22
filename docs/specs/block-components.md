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

- **World clock**: a persisted game-tick counter in `world_meta`, advancing only while the server runs, committed with the checkpoint.
- **Scheduled block events**: one per-chunk scheduler (due tick to cell and expected state, ordered and de-duplicated), a `server.ron` budget dealt round-robin, firing only in observed chunks, rebuilt by a scan in the acquire task where the stored state says what is owed (ADR 0047's `scan_fluids`, ADR 0038's supports). Water W7 uses the same scheduler, agreed with the water session.
- **One transition core**: a change applied only if the cell still holds the expected state, shared by prediction and the server.
- **Cell record**: a block's own start tick, rate and seed, stored per chunk, for `timed`.

## Steps

| Step | Content | Gate |
|---|---|---|
| K0 | Documents: the report and notes, this plan, the ROADMAP row, glossary terms | Done 2026-12-22 |
| K1 | ADRs, Proposed for the owner: 0051 movement surfaces and climbing; 0052 world clock and scheduled block events (to host water W7's flow, agreed with the water work before code); the `interact` amendment of 0041; the `falls` amendment of 0045; 0053 `timed` and the cell record | Written 2026-12-22; the owner's reading of each ADR's open points |
| K2 | `surface` content: parse, ranges, `RULES` row, Q16 tables derived at load with integer cube roots, registry, snapshot, hash | Done 2026-12-22 for the content side (parse, ranges at their line, `RULES` row, registry, snapshot, hash version 7, report format 10); the Q16 derivation moved to K3, beside the simulation's constants, so the client derives it from the snapshot with the same code |
| K3 | `surface_at` in `game_sim`: slip, speed and jump per surface instead of the baked ground constants (`physics/player.rs`); the server's speed bound from the loaded content | Written 2026-12-22 (`game_sim/src/physics/surface.rs`): constants computed on read rather than tabulated; ordinary ground unchanged bit for bit; an unknown cell freezes. There is no separate speed check on the server to bound (it simulates every input itself) |
| K4 | Bounce (restitution, sneak suppression, a minimum speed) | Written 2026-12-22: every rebound lower than the fall before it, sneaking lands, a jump pressed on landing never lowers it |
| K4b | `slime_block` drawn translucent (the owner, 2026-12-22: bounce and feel approved in game, only the translucency is missing): solid blocks in the translucent bucket of water W3, its texture already keeps its alpha | After water W3 |
| K5 | `climbable`: a movement mode, the fall distance reset | Written 2026-12-22 with the survival pack's `ladder`: 321 up, 410 down and sideways (units per tick); no new `MoveState` field |
| K6 | Small components: `push(reaction)` as data, the 16-way rotation trait, the random visual offset (client side, seeded by position) | Per component |
| K7 | The persisted world clock | Survives a restart; never goes back |
| K8 | The generic scheduler, shared with water W7 | Kill test: an interrupted world owes the same events; idle worlds cost zero |
| K9 | `interact` (toggle, cycle, set), the shared `interact_result` beside `game_sim/src/edit/resolve.rs`, rate limit | Concurrent presses, stale intents, `server-authority-review`, `reviewer` |
| K10 | Timed revert on the scheduler | Stale entries dropped; a player in the way |
| K11 | `falls` content | `RULES` row; hostile values |
| K12 | The column job in `BlockUpdates` (`game_server/src/edit/updates.rs`): gather, scan down, one journaled edit set, parking at unknown chunks, continuation | Kill test; no duplication or loss; load test (asked first) |
| K13 | Client animation of a column on the X2 animator (`game_client/src/terrain/fall.rs`) | On the real binary |
| K14 | Block-light dampening (ADR 0042 amendment) | Light oracle equal; `perf gate` |
| K15 | `timed` content: owned property, stage durations, jitter, `needs: sky_open` | Pure stage function tests |
| K16 | `timed` catch-up in the acquire task, firing in observed chunks | A 10,000-cell field benched; a future timestamp handled |
| K17 | Event-driven spreading | Idle worlds cost zero |
| K18 | Cave-in by support distance | On `falls`' column job |
| K19 | Per-block fluid reaction | With water W7 |
| K20 | Multi-cell blocks (own ADR) | Placement, breaking and support of the whole |
| K21 | Rule layer v1 (own ADR): engine events, pure local conditions, a closed action list, a generation cap, one tick before any follow-up, predictable or server-only actions, listed by `content-report` | Hostile packs bounded at load |

Each step: failure modes as tests first (`docs/PITFALLS.md`), `cargo fmt`, clippy with `-D warnings`, the touched crates' tests (the workspace run for `game_sim`, protocol and persistence steps), `cargo xtask codemap`, `engine-names`, `protocol-check` when the wire changes (golden for the owner's review), `perf gate` after `game_voxel` or light steps.
