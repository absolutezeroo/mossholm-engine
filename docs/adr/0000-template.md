---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: YYYY-MM-DD
decision-makers: <you>
consulted: <people/agents consulted, optional>
---

<!-- Template inspired by MADR 4.0 (translated). Create an ADR: `bash .agents/skills/write-adr/scripts/new-adr.sh "Title"`.
Keep it to 1 or 2 pages. An accepted ADR is not rewritten: it is superseded by a new one. -->

# ADR-NNNN: <Short title that states the decision>

## Context and problem statement

Two to five sentences: what force pushes us to decide now, what exact question is being asked?

## Decision drivers

- <driver 1, e.g.: simplicity for a solo dev>
- <driver 2, e.g.: bandwidth per player>

## Considered options

1. <option A>
2. <option B>
3. <option C>

## Decision

Chosen option: **<option>**, because <short justification tied to the drivers>.

> Summary: in the context of <case>, facing <problem>, we choose <option> to achieve <quality>, accepting <downside>.

### Consequences

- Positive: …
- Negative: …
- What changes for agents or the code: (rules to add to AGENTS.md / INVARIANTS.md, lints, tests…)

### What packs and scripts can do with it

For anything a player meets, the answers to `docs/MODDING_SURFACE.md`: what is in the `.ron` files, what a second pack can add, replace or take away, what Luau reads, hears, refuses and asks for. "No" with its reason is an answer. Leave the heading out for a decision that touches none of it.

### Confirmation

How we check that the decision is applied (test, lint, `cargo xtask …`, review) and which measurable criterion would call it into question.

## Pros and cons of the options

### <option A>
- Pro: …
- Con: …

### <option B>
- Pro: …
- Con: …

## Open points and references

- <open questions, measurements to make>
- <links to docs, benchmarks, discussions>
