# Containers: blocks that hold stacks

The first part of roadmap B5: a block of a pack holds stacks of items, and using it opens a
screen of the pack with real slots. The engine names no block: a chest of the game pack is one
block with one screen.

## What a pack writes

```ron
// blocks/<name>.ron
(
    components: [
        interact(action: use),
        container(screen: "ns:name"),
        push(reaction: stays),
    ],
)

// screens/<name>.ron
(
    slots: [
        (name: "inside", count: 27, from: Block),
        (name: "hotbar", count: 9),
        (name: "storage", count: 27),
    ],
)
```

A group says where its slots are (`from`): `Player` (the default) or `Block`. Each holder's
groups follow one another from its slot 0, in the definition's order. The block holds as many
slots as the screen's `Block` groups count. The look is `assets/screens/<name>.ron`, as any
screen's.

Refused at load, with every error listed: `container` without `interact(action: use)` and
`push(reaction: stays)` on the same block; a screen that does not exist or has no `Block` group;
`container` with `falls`, `fluid`, `multi_cell`, `half`, `half_cell`, `branching`, `collapse`,
`replaceable`, `requires_support`, `floodable` or any other `push` reaction, in any state: a
block that moves, a cell that holds two things, or one something can take away without breaking
it, holds no stacks.

## Who owns the stacks

The cell (ADR 0088). `item.owner_kind` 1, `owner_id` the cell's chunk and place in it. The
block says only whether the cell can be opened, and with how many slots.

So no change of the block, whatever made it, destroys or duplicates a stack: what a piston, a
collapse or a script's `blocks.set` takes away keeps its stacks in the database until they are
moved to the ground of the cell (ADR 0088, amended: `inventory/lying/gives.rs`), and where that
could not be, the next container placed in that cell shows them again. A slot past what the
screen counts is kept and not shown, and comes out with the others.

## Reading a container

A cell's stacks are read when they are first needed: a player uses the block, starts mining it,
places it or tries to break it. One read per cell, through the readers that load chunks and
players, never in the tick. Once read, the server's copy is the truth; it is dropped when its
chunk leaves memory, which happens only after every write of it is confirmed.

- A read that fails for a passing reason is asked again at the next need.
- Rows this build cannot read: the cell stays closed and unbreakable for the run, with a log.
  It is never taken for empty.

## Opening and closing

Using a container block opens its screen on the cell, once the stacks are read and the player
still reaches the block. The use goes through everything a use goes through already: reach,
rate, protected areas, a script's `blocks.on_using`.

- A player has one screen: opening a container replaces the one it had.
- A use while the read is on its way is remembered, the last one only. Closing a screen or
  opening the inventory forgets it.
- Several players may have one container open. Each is told its changes.

The server closes the screen when the player no longer reaches the block, when the cell is no
longer a container of that screen, or when its chunk leaves memory. Death closes it too, and drops
one still being read. The player closes it as any
screen.

## Moving stacks

The slot actions of ADR 0025, with `Screen { session }` naming the container's slots. A
revision goes with each holder: an action that saw an older one is refused and both are sent
again. Every operation of an action, on either side, is in one tick's transaction.

| Action | With a container open |
|---|---|
| move, swap | between any two slots of either side |
| split (drag) | over slots of both sides |
| merge (double click) | gathers from both sides |
| quick move | from the player into the container's groups, and back |
| sort | the groups of the side asked; never the player's first group |
| drop, quick stack, craft | not answered yet, as without a container |

Refused: a session that is not the open one, a slot past the container's count, a cell that is
no longer that container (broken earlier in the same tick).

## Breaking

A container breaks as any block once its stacks are read, and what it holds then lies where it was
(ADR 0088, amended; `docs/specs/items-in-the-world.md`), a stack that is not shown (a type the
content lost, a slot past a screen that was shrunk) included. One whose stacks are not read yet
refuses (`Forbidden`), and the refusal starts the read: breaking a moment later works.

So a script that keeps hands out of a container (`containers.refuse`) must refuse its breaking
too (`blocks.refuse`): broken, it gives what it held to whoever is there.

## Cost and bounds (INV-30)

Nothing walks the world. The server keeps the containers somebody needed since their chunk
loaded, and looks each tick at the players who have one open. Uses are bounded by the press
rate, slot actions by the action rate, a cell's read by 256 stacks.

## Tests

Content: each refusal at load. Persistence: stacks of a cell committed, read back, moved to a
player and back. Planner: every action across two holders against conservation; a stale
revision on either side; a slot past the count. Server: open, two players on one container,
out of reach, block gone, break refused until read, and what is spilled. Client: container slots drawn
from their copy, clicks that name the right side.

Two players on one container, over real links and across a restart: `tests/connection/chest.rs`. Both ask for the
same stack, in each order and at once, and the winner's or the loser's link is cut at the worst moment. Where the
stack is in the end is counted in the rows of the closed file (`tests/connection/support/stored.rs`), wherever it lies.

## Not in this step

Furnaces and any processing (recipes and timed work first), hoppers and signals that read a
container, two blocks making one container, scripts reading or changing contents, a sound or a
moving lid when opened.
