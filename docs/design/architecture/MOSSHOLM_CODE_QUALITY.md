# MOSSHOLM — CODE QUALITY AND ARCHITECTURE

[Gameplay guides](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/docs/design/gameplay/README.md) · [2aa1ab0](https://github.com/absolutezeroo/mossholm-engine/commit/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a) · 29 December 2026 · Static review of selected production paths. Proposed changes, pending validation.

## Start with one change

Ask one agent to isolate the checks for the item shown in a Luau screen. Keep the existing event loop, storage rules and public API. A future change to the allowed item count should touch the screen rules and their tests alone. Use that result to decide whether to extract the next command family.

**First delivery.** CQ-01 and the screen slice of CQ-02. Keep unrelated gameplay work moving. Neither the metrics tool nor a repository-wide cleanup is a prerequisite.

## Current behavior

A Rust module becomes a maintenance risk when unrelated rules keep changing together, when an operation depends on more state than it owns, or when changing one rule requires updating several copies. File length helps choose where to read. The decision to split needs a concrete example of one of these problems.

| Function at the reviewed revision | Lines, before → now | What deserves review |
|---|---:|---|
| [run_scripts](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/scripts/run.rs#L330-L1045) | 688 → 716 | Event order, borrowing, command validation and effects |
| [element](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_client/src/looks.rs#L935-L1383) | 311 → 449 | Several passes over the same widget kind |
| [load_packs](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_content/src/blocks/packs.rs#L284-L751) | 432 → 468 | Content resolution, diagnostics and assembly |
| [read_intents](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/intents.rs#L80-L376) | 234 → 297 | Repeated mapping from a connection to its player |
| [apply_edit_requests](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/edit/systems.rs#L191-L484) | 284 → 294 | Payment, world changes and deferred effects |

The earlier column comes from the previous review of [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc). Counts span the signature through the closing brace, including comments and blank lines. They measure neither execution time nor cognitive complexity. The 1,199-line [creatures module](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/creatures.rs) illustrates why totals mislead. Its think function spans 70 lines. Leave it alone until a specific responsibility leaks.

## Carried out on 30 December 2026

Fifteen responsibilities were taken out, each in its own commit with the problem it answers, after a test of what it did where none said it. No gameplay, byte or limit was meant to change. They were compiled and tested by the owner once written.

`cargo xtask quality diff` finds no new cycle and no new dependency between crates. Its two signals are wide structs, both meant: `ServerRules` has the fields it had, in a file of its own, and `PackRules` has one for each folder of a pack that is read.

| Proposal | What has an owner now | Where |
|---|---|---|
| CQ-02 | What is known of each script command, what is asked of a body, calls made whole or not at all, the world lent to a handler | `game_server/src/scripts/commands.rs`, `scripts/run/vitals.rs`, `scripts/run/together.rs`, `scripts/world.rs` (`Lent`) |
| CQ-04 | The rules packs make together, a pack's texts, what the server follows of the packs | `game_content/src/pack_rules.rs`, `blocks/packs.rs` (`PackTexts`), `blocks/packs/rules.rs` |
| CQ-06 | Whose boxes keep a block back (settling and paying are as they were) | `game_server/src/gauges/death.rs` |
| CQ-07 | What an opened world puts in the app, whether it has its first content, the rows of a tick | `game_server/src/startup.rs` (`insert_world`), `opening/database/origin.rs`, `world/save/rows.rs` |
| Not foreseen | Block types of a hostile snapshot with their shared bounds, news of the server for the client, one player's action on slots, each counter written once | `game_content/src/snapshot/decode/types.rs`, `game_client/src/net/world_sync/news.rs`, `game_server/src/inventory/requests/slot.rs`, `metrics.rs` |

| Function | Lines, before → after |
|---|---:|
| `run_scripts` | 760 → 618 |
| `decode_preimage` | 577 → 63 |
| `apply_world_messages` | 413 → 355 |
| `load_packs` | 353 → 238 |
| `load_content` | 276 → 163 |
| `apply_ui_requests` | 259 → 170 |
| `open_world_database` | 248 → 173 |

One defect came out of it: the content report judged the packs without the rules the server refuses at its start. Left as they are, for want of a rule written twice or of a caller that needs one part alone: `settle_edits`, `step_player`, the `Creatures` module. `run_scripts` stays long because it owns the order of events and effects, which CQ-02 asks to keep in one place.

## Existing work and plans

- [Workspace lints](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/Cargo.toml) already warn on several panic paths. Bevy signatures explain the allowances for type_complexity and too_many_arguments. First inspect ordinary helpers that inherit those allowances.
- [deps-check](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/xtask/src/deps_check/domains.rs) checks direct mutual dependencies and already rejects stale entries. The [list](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/xtask/src/deps_check/mutual_domains.txt) had 68 allowed domain pairs at that commit, including 30 in game_client and 20 in game_server; 4 are left on 2027-01-01. These are internal module relationships. A pair alone is no proof of a defect.
- [codemap](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/xtask/src/codemap/source.rs) scans source text, skips test items and keeps xtask dependency-free. Reuse its resolved edges. Mark macros and ambiguous measurements as unknown. Do not edit the generated [map](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/docs/CODEMAP.md) manually.

## Design proposals

### CQ-01 · P0 · Capture the behavior before moving code

Start from [repository instructions](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/AGENTS.md) and the affected crate’s own guidance. Record the base commit, working tree changes, feature set, pack hashes and named tests. Run the existing case first. If it fails, isolate that failure in a separate change. Add missing observations at the public boundary before extracting helpers.

**Acceptance test.** A deliberately wrong expected result fails for the intended reason. Restore it. Run the same case before and after the extraction with the same inputs. Compare effects and error order. A skipped case remains unverified.

### CQ-02 · P1 · Separate Luau command rules from event ordering

Keep one owner for run_each, world and inventory handoff, budgets, transaction boundaries and publication before the next event. The separate [refusal function](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/scripts/run.rs#L1059-L1317) spans another 259 lines. Check its coverage alongside every command moved. Reuse [screens.rs](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/scripts/screens.rs), [items.rs](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/scripts/items.rs) and [containers.rs](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/scripts/containers.rs) where the rule belongs.

1. Extract the conversion in [ScreensSetItem](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/scripts/run.rs#L749-L764). Supply a name lookup and the requested count. Return a cleared value, a valid stack or the same rejection. Leave the actual write in its existing position.
2. Keep the exhaustive Command match. Move the next family only if it can own its checks without receiving the entire Bevy world. Avoid a new shared context containing every service.
3. Preserve the order of effects inside each batch. Do not replace immediate effects with deferred systems during this refactor.

**Acceptance test.** Exercise a missing item name, an unknown name, zero, one and a count beyond u16 when representable. Check clearing versus refusal, wrong value kind, previous display retained on failure and unchanged diagnostics. A second event must see the first accepted write. A refused batch must preserve its existing atomicity guarantees.

### CQ-03 · P1 · Give each widget one owner

Trace what element reads before creating a node, what it attaches and what it schedules after children exist. Keep traversal, visibility and inherited layout in the common path. Begin with the shared dropdown and radio behavior in [choices.rs](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_client/src/looks/choices.rs). Keep [actions](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_client/src/looks/actions.rs) and [tips](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_client/src/looks/tips.rs) shared. Keep exhaustive matching and the special timing of virtualized rows.

**Acceptance test.** Switch the same choice between radio and dropdown. Keyboard and mouse each commit once. Escape commits nothing. Remove an open row, then scroll through 1,000 worlds. Confirm the selected world by ID. Compare the inventory slot hover, disabled focus outline and character preview before and after at 960 × 540 and 3840 × 2160. Record unsupported window checks separately.

### CQ-04 · P1 · Separate pack resolution from publication

Map each phase of load_packs by inputs, outputs and diagnostics. Start with one registry family. Keep the existing dependency order, name ownership, fallback policy and error collection. Pass the exact intermediate results needed by the next step. Keep [load_content](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/startup.rs#L289-L559) responsible for integration. Never publish a partial registry after a rejected load.

**Acceptance test.** Compare a valid base pack, an override and two independent invalid references. For valid inputs compare resolved identifiers, content hash and registry snapshot. For invalid inputs compare source paths, messages and ordering. Never refresh a golden file just to make a refactor pass.

### CQ-05 · P1 · Resolve a connection consistently

Keep the single ClientIntent reader required by INV-02. Factor the repeated owner lookup in [Hold through Strike](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/intents.rs#L276-L349). Keep lookup lazy. Do not retain an entity across a reconnect. Leave acknowledgements, sequence checks, queue limits and the no-player path explicit. Preserve the different rules for replacing and queuing requests.

**Acceptance test.** Mix a view update, two uses, an acknowledgement and a strike in one frame. Compare the chosen requests, counters and order. Disconnect, reconnect, then send another action. No stale recipient receives it. An acknowledgement-only frame must not add player lookups.

### CQ-06 · P1 · Keep block edits and payment consistent

Read apply_edit_requests together with [settle_edits](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/edit/systems.rs#L577-L786). Separate eligibility checks from mutations first. Document the point after which a change cannot be undone. Keep the ordering of payment, drops, shared cells, sounds and collapse scheduling. Do not add a second pass over every loaded chunk.

**Acceptance test.** Two players try to break the same block with a nearly worn tool. Compare accepted edits, wear, loot, sounds and saved cells after restart. Also test a refused placement and a structure crossing a chunk boundary. Reuse the evidence format of [automated playtesting](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/docs/specs/playtesting.md). Extend the existing cases only where their observations apply.

### CQ-07 · P2 · Review startup and persistence boundaries

The [database opener](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/game_server/src/world/database.rs#L325-L572) spans 248 lines. Before splitting it, list ownership of opened files, locks, loaded settings and shutdown work. Extract a pure conversion first if two independent changes need the same branch. Leave resource acquisition and cleanup visibly paired.

**Acceptance test.** On disposable copies test a new world, a world with PvP enabled and an incompatible world. Check the persisted PvP setting, original refusal reason and ability to reopen after failure. Production saves are out of scope.

### CQ-08 · P1 · Detect indirect cycles without duplicating deps-check

Reuse the existing directed graph of top-level domains inside each library. Compute strongly connected components. Compare their members and internal edges with the base revision. Show a short witness path for a new cycle. Warn separately if a new edge joins two previously distinct cyclic groups. An unchanged group stays visible without failing every branch.

**Acceptance test.** A → B → C passes. Adding C → A reports the entire cycle although no pair is reciprocal. Removing that edge clears it. A direct A ↔ B remains governed by deps-check. A renamed module needs review if identity is ambiguous.

### CQ-09 · P1 · Compare the change with its base

Propose a read-only xtask report. Use the merge base of the target branch and the proposed revision. Identify functions by crate, module, enclosing implementation and name. Include the scanner version and exclusions. Mark a missing base, ambiguous macro expansion or unrecognized signature as unknown. Do not assign zero. Keep production, tests and generated files in separate views.

| Initial review signal | Decision |
|---|---|
| A function crosses 200 physical lines or grows by at least 30 while already above 200 | Inspect responsibilities and regression tests. No automatic rejection. |
| A file exceeds 1,200 lines | Inspect its largest functions, inline tests and declarative data separately. |
| Repeated business rule across two paths | Check if a single source can preserve ordering, error text and ownership. |
| A new cross-domain dependency and new gameplay logic appear in a central router | Ask which domain owns the rule. Show a specific alternative. |

**Acceptance test.** A comment-only change may alter physical length but must not be reported as added branching. A pure rename must not erase debt. Moving all logic into one oversized context must remain visible through its fields and domain usage. Do not claim a cognitive complexity score from line counts.

### CQ-10 · P2 · Introduce checks gradually

Start with a report on ten representative changes including UI, simulation, a migration, generated content and tests. Log false positives and missed design problems. Only deterministic rule violations should fail CI. Require a reviewed reason, owner, scope and revisit condition for an exception. Never update the reference automatically in the same change that breaks a rule.

**Acceptance test.** A new forbidden dependency still fails. A large untouched file passes. A new indirect cycle shows the closing edge. A missing comparison base is visible as an incomplete analysis. Review alerts separately from mandatory checks.

## Validation and delivery

| Order | Scope | Deliverable |
|---|---|---|
| 1 | CQ-01 + CQ-02 | One isolated item conversion, its tests and a before/after record. Stop for review. |
| 2 | CQ-03 and CQ-05 | Separate changes for UI and server. One agent per shared file. |
| 3 | CQ-04, CQ-06 and CQ-07 | One registry, one edit path or one opening phase per change. Keep rollback independent. |
| 4 | CQ-08–10 | Advisory report in parallel, enforcement after calibration. |

### Existing commands

Run the affected crate first. Examples for the first slice follow. Use the full CI command on the integrated branch. Regenerate the map with cargo xtask codemap when module links change, then review the diff. Follow the repository’s build and performance instructions.

```sh
cargo nextest run -p game_server --locked
cargo xtask deps-check
cargo xtask codemap --check
cargo xtask ci
```

**Proposed only.** Start with a single future interface, `cargo xtask quality diff --base <revision>`. Print changed symbols, added dependencies, affected tests and uncertain measurements. Save a machine-readable comparison under `target/quality/`. Add a blocking mode only after CQ-10. No quality subcommand exists in the reviewed [xtask dispatcher](https://github.com/absolutezeroo/mossholm-engine/blob/2aa1ab0c962ce46cd444daa8a2bd578c8ae6791a/crates/xtask/src/main.rs).

### Before merging

- Record base and candidate revisions, changed behavior if any, commands run and unchecked cases. A pure extraction should preserve save formats, protocol bytes, pack schemas and Luau signatures.
- On a hot path, repeat the same workload on the same host and profile. Alternate builds after warm-up, at least three runs each. Compare frame or tick p95 and p99 with equal work counts. Use existing performance budgets. Investigate extra allocations, additional ECS passes or lost parallelism before merging.
- Revert the isolated extraction if results diverge unexpectedly. Retain the characterization tests and evidence. Do not mix a functional fix with a structural change.

### First assignment for an agent

> Read CQ-01 and CQ-02. Inspect the current screen helpers. Capture item display, clearing and refusal in tests. Extract only the conversion used by ScreensSetItem. Preserve event order, exact errors, wire format, WIT and the current dependency direction. Run targeted tests and dependency checks. Return the changed files, measured before/after scope, commands, results, unknowns and rollback. Leave other command families and quality tooling for separate changes.
