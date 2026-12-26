---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-26
decision-makers: owner (the goal, and "cosmetic only", 2026-12-26; the rest awaits the owner)
consulted: Claude
---

# ADR-0082: A character is assembled from what the world's packs bring, and stays a look

## Context and problem statement

A pack can add hairstyles, clothes, clips and emotes to the game's character (ADR 0043, 0074). It cannot add a pair of wings, a tail, a category of clothes, a colour or another body: those are in the character's own file, which only its game writes, and geometry parts were parsed but never drawn. The owner's goal is an entirely modular character: "tomorrow a mod wants to add wings, it is possible; a new shape of character, it is possible". What may a pack add, how do several packs share one character, and what does the server know of it?

## Decision drivers

- An author writes data and models, no code, and never edits the game's files.
- Two packs that know nothing of each other must go together.
- A look is only seen (the owner, 2026-12-26): what flies, runs or grows comes from items and bodies (ADR 0055), never from what is worn.
- A look that cannot be drawn somewhere is drawn as near as possible, never refused (ADR 0043).
- The server's cost and a message's size are bounded, whatever is installed.

## Considered options

1. **The character stays one definition, which every pack of the world adds to** in its `wardrobes/`.
2. **Each pack brings whole characters**, and a look picks one.
3. **Parts are items**: wings are an item worn in a slot of the inventory.
4. **Change nothing**: the game's file has everything.

## Decision

Chosen option: **one definition that packs add to**, because wings of one pack, a tail of another and the game's hair must be worn together, which whole characters forbid.

> Summary: in the context of characters that packs extend, facing additions that know nothing of each other, we choose one definition assembled from every pack of the world to let anything seen of a character be added, accepting that a look means less where a pack is missing.

1. **Everything a pack adds is named `pack:name`**, in `wardrobes/`, and checked with the character it is about. What two packs add never collides; a pack never changes nor removes what another wrote.
2. **A geometry part is a model hung from a bone or an attach point.** It fills a **slot**, a free name: of two parts of one slot, one is worn. A look wears at most 6.
3. **A part moves by clips of its own model**, on its own bones, chosen by what the body does (the slots of ADR 0074: standing, running, falling, flying...). A movement without a clip plays its neighbour's, as the body does, and the part is as modelled when none is left. The character's bones are never written by a part, nor a part's by the character's clips.
4. **A look names its parts; the wire carries the names alone**, without their slots. A part a server or a client does not know is not worn, and nothing takes its place.
5. **Parts are drawn by the client alone.** The server knows their names, to replicate only what its packs hold. No box, no reach and no right follows from a look.
6. **Categories, channels and palettes** become open the same way. A category says which of the character's own it is drawn over. A palette a pack adds to a channel of the character keeps its own name (`pack:hair`) and its own numbers, so that a look's colour never means another where the packs differ. The codes of an image are named by its layer, never counted across packs.
7. **A body shape** is a model on the character's skeleton: its bones carry the same names, each under the same one, so that every clip plays on it: turned as the clip says, and moved as far from its own place. Several shapes are drawn at once.
8. **A skeleton says what its bones are for** (head, torso, arms, hand: `anatomy`) in the character's file, rather than by names the engine knows. One it does not have is done without. Clips of one skeleton do not play on another.

Points 1 to 5 come first, then 6, 7 and 8, each usable alone.

### Consequences

- Positive: wings, tails, hats and horns need a model and a few lines; several packs dress one character; nothing seen can be used to cheat.
- Negative: each part worn is one more model per player, with its own meshes and bones to pose; a part is made for the proportions of a shape, and may cut through another's; a player with no such pack sees no wings.
- What changes: `SkinsDef::parts` gains `slot` and is drawn; `Look` and `game_protocol::Appearance` carry parts (protocol 33, not merged yet); `game_client::character::parts`.

### Confirmation

- A pack made in a test adds a part; a look wears it, a server without the pack drops it, a client without it draws the rest (tests).
- The largest look fits 1,200 bytes with its parts (test).
- The frame time with 100 players wearing 3 animated parts each is measured (`fly-bench` with bots) **before the format is called stable**: past 1 ms on the owner's machine, parts far away stop moving.

## Pros and cons of the options

### 1. One definition every pack adds to
- Pro: additions add up; one look, one validation, one fallback.
- Con: caps are shared by every pack (layers, parts, colours).

### 2. Whole characters
- Pro: an author controls everything.
- Con: two packs never go together; each copies the game's file and falls behind it.

### 3. Parts are items
- Pro: found, traded and equipped with no new mechanism.
- Con: a hairstyle or a tail is not an object; a look would need the inventory. An item that shows a part when worn can come later, on top of this.

### 4. Change nothing
- Con: the goal is not met.

## Open points

- Whether the players choose parts freely or a server restricts them: free today, as layers are.
- The screen where a player dresses: with the interfaces (ADR 0079).
