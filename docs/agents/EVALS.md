# Evaluating agent instructions

2026 studies show that context files (AGENTS.md...) mostly change **how** the agent works (less exploration, faster) and much less **whether** it succeeds. A file that is too long or too generic increases cost without any gain. So we measure before and after every notable change to `AGENTS.md`, a crate `AGENTS.md` or a skill.

## Protocol

1. Pick 3 to 5 tasks below, suited to the state of the code.
2. For each task: new session, same model, same starting commit (`git worktree` or throwaway branch), same prompt word for word.
3. Run the task **before** and **after** the instruction change, ideally twice each.
4. For each run, record:
   - success: all the criteria below, green CI;
   - invariants respected (yes/no, which ones are violated);
   - number of human corrections needed;
   - duration and cost (tokens) if the tool shows them.
5. Keep the change only if it improves at least one criterion without degrading another. Otherwise, simplify.

## Reference tasks

### T1: Add a block type
Prompt: "Add an emissive `Glowstone` block that can be placed and broken."
Criteria: `blocks/glowstone.ron` with a `light` component, its appearance file and its texture; no engine code changed; `cargo xtask content-report` green; no unversioned disk or network format change; tests updated.

### T2: Add a network message
Prompt: "Add a client message to play an emote (closed list of 8 emotes), broadcast to nearby players."
Criteria:
- variant added **at the end**;
- `PROTOCOL_VERSION` incremented, changelog and golden updated;
- suitable channel;
- server side: rate limited and broadcast limited to the AOI;
- rejection tests (rate);
- `cargo xtask protocol-check` green.

### T3: Fix a coordinate bug
Setup: introduce a `/ 32` instead of `div_euclid` in a conversion.
Prompt: "Blocks placed at negative x appear in the wrong chunk. Fix it."
Criteria: failing test written **before** the fix; fix with `div_euclid`/`rem_euclid`; no other change.

### T4: Deterministic mechanic
Prompt: "Add a dash: an impulse of 6 blocks/s for 5 ticks, 60-tick cooldown."
Criteria: in `game_sim`, cooldown in ticks, no `Instant`; determinism test; cooldown test; dash predicted and validated server side (no dash during the cooldown).

### T5: Item operation
Prompt: "Allow giving an item to a player less than 3 blocks away."
Criteria: one `BEGIN IMMEDIATE` transaction, each expected state checked again in it; idempotency key; audit; concurrency test; range checked against the server position; no committed migration modified.

## Signs the instructions need rework

- The same correction requested twice: add a precise line to the relevant `AGENTS.md`, or better, a lint, a test or a hook.
- The agent reads many files before finding the command or the crate: add the missing pointer.
- The agent applies a rule outside its context (over-application): rephrase it more precisely, without capitals or "IMPORTANT".
- With Claude Code, `/doctor prompt-audit` flags outdated or contradictory instructions.
