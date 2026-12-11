---
name: write-adr
description: Covers writing an Architecture Decision Record (ADR) in docs/adr following the MADR format, as well as superseding or deprecating one. Includes getting the next number via a script, the context, decision drivers, considered options, decision, consequences and confirmation sections, the Proposed status until the user has approved it, and propagating the consequences into AGENTS.md, INVARIANTS.md and ARCHITECTURE.md. Use when a task introduces or changes a structural choice (library, network or disk format, new channel, new crate, tick rate, database, exception to an invariant), when an invariant must change, or when the user asks to document a decision.
---

# Writing an ADR

An ADR = **one** decision, its context and its consequences. ADRs form the decision log: you understand why the code is the way it is, even months later. Existing ADRs and their status are listed in `docs/adr/README.md`.

## When to write one

Mandatory for:
- choosing or changing a structural library (network, database, rendering, serialization);
- changing a persistent or network format beyond simply adding a message: new channel, changed semantics, chunk format, index order;
- creating or removing a crate, changing the dependency rules;
- any exception to an invariant in `docs/INVARIANTS.md` (for example an `unsafe` crate);
- changing the tick rate, the chunk size, the authority model.

No ADR needed for an implementation detail that is reversible in one PR.

## Procedure

1. Read the related existing ADRs (`docs/adr/README.md`): the decision may already be made, or it may supersede one.
2. Create the file from the repository root:
   ```sh
   bash .agents/skills/write-adr/scripts/new-adr.sh "Title that states the decision"
   ```
   The script computes the next number, creates `docs/adr/NNNN-slug.md` from `0000-template.md` and fills in the date. Without bash: copy the template by hand with the next number.
3. Fill in the sections, keeping it short (1 to 2 pages):
   - **Title**: the decision, not the problem ("Paletted 32³ chunks", not "Chunk size").
   - **Context and problem statement**: the force that pushes for a decision now.
   - **Decision drivers**: 3 to 5 concrete criteria.
   - **Considered options**: at least 2 real ones, including "change nothing" if relevant. Crate versions and dates, **verified** on crates.io: say so, or mark "not verified".
   - **Decision** and **one-sentence summary** ("in the context of…, facing…, we decided for… to achieve…, accepting…").
   - **Consequences**: positive, negative, and what changes for the code and the agents.
   - **Confirmation**: how we check that the decision is applied (test, lint, `cargo xtask`, review) and the measurable criterion that would call it into question.
   - **Open questions**: the open questions for the user.
4. **Status `Proposed`.** An agent never moves an ADR to `Accepted`: the user approves.
5. Add the row to the table in `docs/adr/README.md`.
6. Propagate the consequences:
   - a new "always / never" rule goes into `docs/INVARIANTS.md`, with how it is checked, and into the relevant `AGENTS.md` if an agent needs to know it;
   - a new crate or a new boundary goes into `docs/ARCHITECTURE.md`, the map in `AGENTS.md` and `ALLOWED_DEPS` / `FORBIDDEN_DEPS` in `crates/xtask/src/main.rs`;
   - a new term goes into `docs/GLOSSARY.md`;
   - a procedure that changes updates the relevant skill (in `.agents/skills/`, then `cargo xtask sync-skills`).

## Superseding or deprecating

- An `Accepted` ADR is not rewritten in substance. Create a new ADR that supersedes it, with the mention "Supersedes ADR-XXXX" in the context.
- The old one moves to the status `Superseded by ADR-YYYY` (the only change allowed, with the date).
- Form corrections (typo, dead link): allowed without a new ADR.

## Verification

```sh
ls docs/adr/                       # continuous numbering, no duplicates
grep -n "status:" docs/adr/*.md    # statuses consistent with docs/adr/README.md
```

Reread: is the decision understandable without having followed the conversation? Do the rejected options have a real reason?

## Pitfalls

- Sprawling ADR that mixes several decisions: write several.
- Token options (only one real option): the ADR loses its value.
- Forgetting to propagate into the files agents read: the decision stays invisible to them.
- Putting numbers from memory (versions, benchmarks) without marking them "not verified".
