# MOSSHOLM — AUTOMATED PLAYTESTING

[All guides](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/docs/design/gameplay/README.md) · [6e5b870](https://github.com/absolutezeroo/mossholm-engine/commit/6e5b870550a9e22d10f7051433b4eb71df066d9f) · 29 December 2026 · Static review. No build or gameplay run.

## Start with one chest

Two players see the same stack of 64 ingots. Both try to take it. One disconnects. After a clean save and restart, where are the 64 ingots? A useful report names every location and the first tick at which a rule failed. Start here before adding more bot profiles.

## Current behavior

| Existing tool | Evidence it provides | Limit |
|---|---|---|
| [game_bots](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/crates/game_bots/src/lib.rs) | Each bot runs a lightweight client and acknowledges streamed chunks. | It does not decode their contents. An acknowledgement cannot prove a door opened. |
| [Decide, Seen, Act](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/crates/game_bots/src/behaviour.rs) | Seeded decisions, observed replies, paced actions and counts. | Two bots can make the same decisions while server scheduling differs. |
| [Script](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/crates/game_bots/src/behaviour/script.rs) · [mechanics.ron](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/config/load-test/mechanics.ron) | Place, break and wait around the starting position. | A refused edit can be followed by the next step. Functional tests need explicit expected outcomes. |
| [requires](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/crates/xtask/src/load_test/requires.rs) | A counter increased during the measured interval. | Activity alone cannot establish that the final state is correct. |

[IntentKind](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/crates/game_bots/src/behaviour/intents.rs) tracks eight action families. The behavior layer currently excludes Hold, Emote, ComeBack, Consume, UseItem, UseOn, Strike, OpenInventory, ScreenAction, ScreenInput, ScreenConfirm and CloseScreen. ChunkAck and TileAck belong to the transport. Keep them there. These limits concern the load bots only.

## Existing work and plans

Keep B1–B10 and the [client control plan](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/docs/specs/ai-control-and-bots.md). Use its A3 event identifiers and loss detection, A6 observations, A7 interactions, A8 navigation and A9 scenario format as they become available. An early test may drive two clients directly in the existing integration harness. Promote it into A9 instead of maintaining two formats.

| Runner | Job | Boundary |
|---|---|---|
| Load | Keep the current lightweight bots and comparable performance histories. | No full world per bot. Measure any extra instrumentation separately. |
| Gameplay | A few players observe nearby cells, relevant entities, slots and screens. | A test observer reads authoritative state separately. The player acts only on information it can see. |
| Visual | Drive the real client through menu-check and offscreen input. | Keep window focus, physical resizing, audio output and subjective quality for a real session. |

Keep server-only inspection inside test builds or the integration harness. Never publish a privileged inspection API to players. Use disposable worlds, test accounts and local servers. Preserve the existing crate dependency rules.

## Design proposals

### QA-01 · Observe only what the case needs

Give each observation a source, tick, stable logical identity and freshness. Distinguish unknown, unloaded, absent and present. Subscribe to bounded regions and named containers. Discard old observations on reconnect. Keep server state out of Seen.

**Acceptance test.** Unload the chest chunk mid-read. The case waits or becomes inconclusive. It never reports an empty chest based on missing data.

### QA-02 · Exercise actions through the player path

Start with slots and opening or closing containers. Add holding and using items, combat, consumption, then mod screens. For each action record prerequisites, expected refusal or success, observable effect and deadline. Correlate by the protocol identifier when present. Otherwise serialize ambiguous requests per actor and verify a state change.

**Acceptance test.** Repeat an accepted transfer with a stale source slot. The second attempt transfers nothing. An action held back by Act counts separately from a server refusal.

### QA-03 · Verify effects with independent rules

For a closed inventory case, expected final total = starting total + authorized creations − authorized removals. Count each stack once, including cursor, dropped items and offline storage. Never add client replicas to the authoritative total. For crafting, use the expected recipe and its remainders. Declare exceptions before the run.

**Acceptance test.** Inject a duplicate, a loss and a legal transfer into three test snapshots. Require two distinct failures and one pass. Check ownership too, since a correct total may hide delivery to the wrong player.

### QA-04 · Turn a failed rule into a case

Write a local report before retrying. Group by rule, operation, logical resource type and failure shape. Exclude timestamps, positions and transient IDs from the grouping key. Retain the first trace, latest occurrence, affected revisions and occurrence count. Split groups manually when causes differ.

**Acceptance test.** Twenty identical duplication reports from different worlds form one issue with twenty occurrences. A loss at the same location opens a different issue.

### QA-05 · Record a replay that survives a restart

Capture the starting fixture, world and bot seeds, pack hashes, build, protocol, input order, server processing ticks, replies, barriers and relevant network settings. Map runtime IDs to stable aliases. Replay from a fresh copy. Report the first divergent observation and reproduction ratio. Preserve an intermittent failure even when a retry passes.

**Acceptance test.** Reproduce the same rule violation on three clean copies of a deliberately faulty fixture. Changing its pack hash must mark the replay incompatible unless explicitly migrated.

### QA-06 · Generate cases from resolved packs

After overrides and inheritance, enumerate definitions and their capabilities. Map each applicable capability to prerequisites, an action and an independent check. Let a mod supply expected outcomes through its server-side test fixtures. Report missing checks explicitly. Use mod-test for isolated Luau logic.

**Acceptance test.** Add a hammer with durability and no recipe. Generate wear and breakage cases. Crafting is inapplicable. An unknown custom action appears as uncovered.

### QA-07 · Coordinate players at meaningful boundaries

Wait until both players observe the same initial state. Release both, record actual server ordering, then test each forced ordering in an integration run. Vary disconnects before and after the authoritative change. Record which schedules actually occurred.

**Acceptance test.** Two buyers confirm the last ticket. Exactly one receives it and pays once. The other keeps their coins. Reopening the screen shows the authoritative stock.

### QA-08 · Explore unusual sequences

Start from passing scenarios. Vary one timing, actor or action at a time. Keep traces reaching a new transition, interacting system pair or failure. Bound steps, wall time and saved traces. Exclude impossible setup from coverage. Prefer ordinary player actions after setup.

**Acceptance test.** From a valid chest transfer, discover the close-before-reply and reconnect-after-commit transitions. Repeating an identical state adds no coverage.

### QA-09 · Reduce the reproducer

Remove blocks of actions, then individual steps and unnecessary delays. Preserve setup, causal dependencies and the original failure signature. For intermittent cases compare multiple attempts. Keep the original trace and the shortest confirmed example within budget.

**Acceptance test.** Add 100 irrelevant movements to a known failure. Remove them without substituting a timeout. The reduced case fails on the faulty build and passes with the fix.

### QA-10 · Check what the player sees and hears

Extend menu-check. Test keyboard and pointer paths, both languages, narrow and wide layouts, UI scale and reduced motion. For inventory hover compare the hit slot to the highlighted slot. Freeze or mask animated previews. For audio compare event, emitter and subtitle, then capture the mix where available. Require human review for realism.

**Acceptance test.** Hover an occupied slot, an empty slot and the gap in a chest at 960 × 540 and 3840 × 2160. Require exactly one highlighted slot, then one, then none. Breaking wood must emit the configured event once per expected impact.

### QA-11 · Publish a coverage ledger

Use resolved content × applicable capability × required context as the denominator. Count a check as exercised only when its preconditions held and the assertion ran, whether it passed or failed. Show failures, missing checks, blocked cases and exclusions separately. Keep code coverage, state transitions and performance budgets on separate scales.

**Acceptance test.** Of ten applicable checks, six pass, one fails, two are blocked and one is missing. Display 7/10 exercised and 6/10 passed. With no applicable case display N/A.

### QA-12 · Schedule repeatable campaigns

Run short regressions first. Rotate seeds across longer campaigns, preserving a fixed comparison set. Separate load tests from graphical runs on the same host. Stop on disk or time limits and publish partial results. Treat a saturated bot runner as an invalid performance measurement.

**Acceptance test.** Interrupt a campaign halfway through. Completed evidence survives. Remaining cases are listed as unrun. Rerunning from the manifest reproduces the selected cases.

### QA-13 · Assist triage after evidence exists

An optional agent summarizes local redacted reports, links related traces and suggests a regression test. Label hypotheses. Only an observed check can change a verdict. Keep publication, baseline replacement and closure under maintainer control.

**Acceptance test.** Given a missing client trace, the summary identifies the missing evidence, keeps the verdict and invents no cause.

## First playable regression · CHEST-01

Use two ordinary accounts A and B in a disposable world. Select a stackable item whose resolved limit allows 64. Disable unrelated sources and sinks. Start with empty hands, cursor and inventory, no loose items, one isolated chest and one full stack. Keep the area loaded through an observer during the check.

| Stage | Required evidence | If missing |
|---|---|---|
| 1 · Prepare | The server and both screens identify the same chest, slot, item and count. | Block the run. |
| 2 · Compete | Both request the whole stack via the normal interface. Log the order of application. | Mark a missed race as uncovered. |
| 3 · Disconnect | Disconnect the winner after commit and before receipt, then run the same case with the loser. Control the boundary in the test harness. | Mark the schedule unverified if timing is unknown. |
| 4 · Persist | Resolve pending transfers, await save completion, stop cleanly and reload the same world. | Record the last confirmed save. A forced kill is a separate recovery case. |
| 5 · Reconcile | Count 64 exactly once across authoritative locations. Check one successful transfer, the disconnect policy and both clients after convergence. | Distinguish loss, duplication, wrong owner and stale display. |

Control runs first use one player and then two without disconnect. Repeat A first and B first. For a transfer with a cursor, derive the expected return or drop from the existing policy. A legal drop is counted once. A crash test must state which commits the save system guarantees durable.

## Cross-system trials

| Case | Trigger | Evidence to retain |
|---|---|---|
| BUILD-01 | Push a block across a chunk edge, unload and return. | Expected source, destination, state and container contents. |
| POWER-01 | Toggle a lamp bank during a piston sequence. | Input edges, expected delay, settled lamp states and pending work. |
| FLOW-01 | Seal a channel beside a chunk boundary and reload. | Sample cells behind the wall and apply the declared source rules. |
| CRAFT-01 | Craft into a nearly full inventory while a hopper transfers items. | Inputs, outputs, remainders, tool wear and overflow locations. |
| LIFE-01 | Feed a young animal, unload its region, return after growth. | Stable saved identity, trust and shared gauges. Permit a changed runtime ID. |
| COMBAT-01 | Two final blows land on the same tick. | One death and one loot resolution even when the roll gives nothing. |
| SHOP-01 | Change a selected offer while a second player confirms. | No stale charge, correct selection identity and refreshed price. |
| MOD-01 | A test script raises an error during an interaction. | Attributed error, documented outcome and a successful unrelated action. |
| WORLDS-01 | Filter 1,000 worlds, scroll, open a question and cancel. | Same world ID, focus and scroll anchor. Never delete a real save. |
| UPGRADE-01 | Open a copy with a changed stack limit or missing pack. | Inventory diff, migration decision and untouched original. |

Gate each trial on its required features and fixtures. Mark unfinished mechanics as pending. Run creature-lab for behavior frequencies, then verify authoritative interactions with a server. Use the existing performance scenes for scale after the small cases pass.

## Proposed local report

Store a run under `target/qa/runs/<run-id>/`. Keep the searchable index in `issues.jsonl`, one occurrence per line. Use a unique occurrence ID separate from the stable issue ID. Copy confirmed regressions into source control after review. Keep credentials, chat and personal saves out of the bundle.

Illustrative record only. This is a proposed output contract, not an observed Mossholm bug.

```json
{
  "issue": "QA-000142", "occurrence": "run-17-03", "case": "CHEST-01",
  "rule": "inventory.closed_total", "verdict": "failed", "severity": "P0",
  "expected": 64, "observed": 128, "first_bad_tick": 48721,
  "locations": {"chest": 0, "A": 64, "B": 64, "cursor": 0, "drops": 0},
  "reproduced": 3, "attempts": 3, "manifest": "manifest.json", "trace": "replay.jsonl"
}
```

**Verdict.** Passed, failed, blocked, inconclusive or unrun. Record infrastructure failures separately. A deadline proves a bug only when the deadline belongs to the tested contract and observation is reliable.

**Priority.** P0 for corruption, loss, duplication or crashes. P1 for blocked progress or lasting divergence. P2 for incorrect behavior with a workaround. P3 for cosmetic defects. Tag performance separately. A missing trace changes confidence, not severity.

**Closure.** Keep first and last affected revisions, owner, linked fix and replay result. Require the same case to fail before and pass after the fix under matching conditions. Reopen on recurrence. Keep intermittent cases under observation.

## Delivery order

| Priority | Work | Exit condition |
|---|---|---|
| P0 | QA-01–05 | CHEST-01 from setup to replay. Detect deliberately broken fixtures. Keep existing load histories comparable. |
| P1 | QA-07, QA-06, QA-11 | Two-player races and pack-generated cases appear in a coverage ledger with explicit gaps. |
| P1 | QA-08–10, QA-12 | Reduce a failing trace, attach visual evidence and recover a partial nightly campaign. |
| P2 | QA-13 | Summarize evidence without modifying verdicts. |

**Current entry points.** These commands are documented in the repository. The first is a dry run. The second requires a client built with debug_remote. Neither was run for this review.

```sh
cargo xtask load-test --bots 100 --threads 8 --seconds 180 --label crowd --dry-run
cargo xtask menu-check target/debug/game --offscreen
```

**Proposed interface only.** Extend xtask after the first regression works. Route smoke and regression to fixed cases, content and gameplay to resolved packs, multiplayer to coordinated actors, visual to the real client, chaos to guided exploration and soak to a long stable load. A nightly plan selects these within a time budget. Replay takes an occurrence ID. Never mark skipped work green.

## Sources

- [Bot and client milestones](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/docs/specs/ai-control-and-bots.md) · [Behavior inputs](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/crates/game_bots/src/behaviour.rs) · [Actions and answers](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/crates/game_bots/src/behaviour/intents.rs)
- [Load checks](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/crates/xtask/src/load_test/requires.rs) · [Mechanical scene](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/config/load-test/mechanics.ron) · [Repository commands](https://github.com/absolutezeroo/mossholm-engine/blob/6e5b870550a9e22d10f7051433b4eb71df066d9f/AGENTS.md)
