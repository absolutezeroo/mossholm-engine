---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2027-01-01)
date: 2026-12-30
decision-makers: the owner
consulted: none
---

# ADR-0103: Small life that only makes a place alive is each client's own

## Context and problem statement

A meadow wants butterflies, a night its fireflies. As creatures (ADR 0096) each would be a body the server moves, thinks for and tells every client
of, for something nobody strikes, feeds or keeps. As particles (ADR 0083) they cost the server nothing, but a picture that drifts does not land on
a petal, open its wings and make off when one comes near. The owner said that they are not to be caught nor fed. Where do they live, and how does a pack say
what they are?

## Decision drivers

- The server's cost follows what players do (INV-30): tens of insects around each of a hundred players must cost it nothing.
- A pack adds one by a `.ron` file and a model; what it knows of creatures and particles already serves.
- Nothing in the client may matter to the game: what each one sees may differ.

## Considered options

1. **A kind of file of their own, `assets/critters/`, that the client alone reads and plays**: the places of particles, the looks of creatures, and a few ways of going about.
2. Creatures with a cheaper mind, sent to nobody but who is near.
3. Particles with a model in place of a picture.
4. A field `ambient: true` in `creatures/`.

## Decision

Chosen: **1**.

> Summary: in the context of small life that nobody touches, facing a server that has to hold hundreds of players, we choose files that the client alone
> plays to make places alive at no cost to the server, accepting that no two players see the same butterfly and that none can ever be caught.

1. `assets/critters/<name>.ron` says where a kind appears (`appears`, the very entries of particles, whose blocks may be tags), how many at `most`, how it `flies`,
   `crawls`, `rests` or `hangs`, and how `shy` it is. `replaces` takes the place of another pack's, `most: 0` for none.
2. Its look is a file of `assets/creatures/`: model, clips, coats, sizes, sounds, particles, `based_on`. A look then may have no creature.
3. It moves by chance and floats: it is no part of the simulation, reads the world and never writes it.
4. The player says how many there are at once (`creatures.critters`); 0 shows none.

### Consequences

- Positive: nothing in the protocol, the content hash, the saves or the server changes.
- Positive: a mod reuses a real creature's look for a crowd in the distance, or the other way round.
- Negative: what is worth catching one day has to become a creature: another file, and a body.
- Negative: a client may show none, or all of them: they must never tell anything a player needs.

### Confirmation

Tests: `game_content::critters` (what a file may say), `game_client::critters` (how one goes about, when they go), the shipped files against their looks and models.
In question if one is ever wanted to matter to the game, or if they cost a client more than half a millisecond a frame.

## Rejected options

- **2**: even asleep, each is a body, a row of messages for each player near, and a place among those the server may have.
- **3**: a pool of particles holds thousands that all do the same; going about needs a state for each, and bones.
- **4**: a file that means two things, half of whose fields would be refused.

## Open questions

- Should a net or a jar catch one some day? The owner said no on 2026-12-28.
