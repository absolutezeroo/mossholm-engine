---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-08
decision-makers: project owner
consulted: research agents (reports/Item system.md, research_notes/Item system/)
---

# ADR-0025: Inventory protocol: closed slot intents with expectations, server-computed results, slot deltas on a new `Ui` channel

## Context and problem statement

Players will move, split, merge, drop, equip and craft items, and later open chests (container sessions, `reports/Block system.md`). The server is authoritative (INV-01, INV-02) and item changes go through the ordered journal (ADR 0024). Minecraft's Click Container packet lets the client send its predicted slots, which forces the server to re-derive and trust-check them (Valence applies them after a conservation check). Minestom instead turns raw clicks into a closed set of actions computed on the server. We need the message set, the channel and the client policy before building any inventory UI.

## Decision drivers

- The client sends intents, never resulting state (INV-01).
- Every message bounded and validated; stale actions rejected, not reinterpreted.
- Inventory traffic must not be delayed behind chunk streaming, and vice versa.
- Simple first version; prediction only if latency proves it necessary.

## Considered options

1. **Closed slot intents with expectations**, results computed by the server, deltas sent back.
2. **Client-predicted slots with a state id** (Minecraft Click Container): the client sends what it thinks the slots became.
3. **Full inventory resend** after each change: simple, wasteful.

## Decision

Chosen option: **1**.

> Summary: in the context of an authoritative server with journaled items, facing the risk of trusting client-computed inventory state, we decided for closed slot intents that carry what the client expects, results computed by the server and slot deltas on a new ordered `Ui` channel, to keep every item change server-derived and every stale action rejected, accepting a round trip before the UI settles.

**Messages.** A new `ClientIntent` variant family (appended at the end, INV-06) carries `SlotAction`, a closed enum designed with all its comfort actions from the start because variants can only be appended: `Move { from, to, count, expect }`, `Split`, `Merge`, `QuickMove` (shift-click), `Drop`, `Swap`, `Sort`, `QuickStack` (to nearby containers), `SelectHotbar { slot }`, `Craft { recipe, times }`. `expect` is the `ItemId` (and quantity) the client believes is in the source slot; with the container's revision, a mismatch means **reject and resync**, never "do something close". A whole drag is one message. There is **no carried item on the server**: the cursor stack is a client UI state only.

**Channel.** A new ordered reliable **`Ui` channel** (server ↔ client) carries slot deltas, container open/close and resyncs, separate from `World` (ADR 0014) and `IntentChannel`. Its priority against chunk streaming is measured before release.

**Client policy.** Phase 1: no prediction; the UI shows the dragged stack under the cursor and snaps back if the server rejects. A pending-action overlay may come later if measured latency requires it. Every drag action has a click equivalent (controller, accessibility).

**Validation.** Slot bounds, counts within stack limits, `expect` match, reach and permission for containers (sessions, `reports/Block system.md`), rate limits per link; rejected actions are counted and logged at `debug`, as for edits (ADR 0014).

### Consequences

- Positive: the server derives every result; stale clicks never corrupt state; the enum covers expected comfort features from day one.
- Negative: a round trip before the UI settles; a new channel and an ADR-level protocol change.
- For code and agents: `PROTOCOL_VERSION` + 1, changelog, goldens, proptests and bounds for the new messages (INV-06); `server-authority-review` checklist applies; GLOSSARY gains *slot action*, *expectation*, *Ui channel*.

### Confirmation

- Tests: every `SlotAction` against a model inventory (conservation), stale `expect` rejected, two clients acting on the same container in the same tick, oversized or out-of-range values rejected without panic.
- Reconsider prediction if measured round trips make the inventory feel sluggish.

## Pros and cons of the options

### 1. Closed intents with expectations (chosen)
- Pro: server-derived results; explicit staleness; small messages.
- Con: no immediate local result without a later prediction layer.

### 2. Client-predicted slots
- Con: the server must re-derive and police client state (conservation checks, NBT gaps noted in Valence).

### 3. Full resend
- Con: bandwidth and no change semantics.

## Open points and references

- `Ui` channel priority versus `World` streaming: measure.
- Sources: `reports/Item system.md`; Minecraft protocol (Click Container, state id), Minestom `Click`, Valence, Mojira MC-267145.
