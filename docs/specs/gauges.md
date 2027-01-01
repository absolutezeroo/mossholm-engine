# Gauges, harm and statuses: plan

What measures a body (life, breath, hunger, stamina, warmth...), what harms it, and what lasts on
it for a time. Decision: ADR 0086 (Proposed). What the files of G1 to G3
hold is in `docs/pack-reference/`; the rest of this page is a plan. Scripts: `docs/specs/scripting.md`.

## The files of a pack

| File | Says |
|---|---|
| `rules/gauges/<name>.ron` | bounds, start, what makes it go up or down, what happens at its ends and marks |
| `rules/harms/<name>.ron` | a kind of harm: the gauge it takes from, its parent kind, its look, its words |
| `rules/statuses/<name>.ron` | what lasts on a body: how long, what it changes, how it is seen |
| `assets/ui/hud/<name>.ron` | how it shows on the screen, added to what the other packs show |

### A gauge

- `min`, `max`, `start`; `shown_to`: `owner` or `nobody` (the others' come with what would show them).
- `changes`: a list of `each_s` with a `when`: sprinting, walking, swimming, flying, still, eyes in
  something not breathable, in a fluid, weather, sky open, the hour, the biome, another gauge above
  or below a mark, a status held, so long since a harm. `all`, `any` and `not` combine them.
- `gives`: statuses had as long as a test holds, with the same tests as `changes` ("What a gauge shows" below).
- `at_min`, `at_max`, `marks`: what is done once as it is reached (give or end a status, harm, die,
  particles, a sound), and what is told to scripts.
- `spent_by`: `sprint` or `jump`, and whether that needs some left. Predicted.
- `when_max_moves`: `stay` or `share`, what becomes of the value as a status moves the highest one.
- `after_death`: `start`, `keep` or a value. `saved`: yes unless said otherwise.
- `in_every_mode`: it goes on whatever its player's mode (ADR 0099): a mode without `harmed` or `drained` spares
  the others.

### A harm

- `takes_from`; `fall`: the blocks that cost nothing, and what each one more takes; `words`: a text
  key for the line of a death. The server's alone, neither hashed nor sent.
- `kind_of`: a parent: what is resisted of it is resisted of this one; `gives`: a status, to who it
  took from. Later: `ignores_resistance`.
- Its look is `assets/harms/<name>.ron`: `flash`, `veil`, `shake`, `particles`, `sounds`.

### A status

The server's alone, neither hashed nor sent: what a client predicts of a status comes with the player
that has it (`Statuses`), and its look is found by name in the client's packs, as an effect's is.

- `lasts_s` or without end; `again`: `replace`, `extend`, `stack(most)` or `ignore`.
- `gauges`: by name, `each_s`, `once`, the `harm` it is, and `max`, by how much it moves the highest value.
- `body`: percent of the walk, sprint, jump (its height), gravity, climb, swim, flight (only down), glide (`glide` across,
  `glide_fall` down);
  `cannot`: sprint, sneak, jump, climb, swim, fly, glide.
- `allows`: `fly`, `glide`: what the body may then do. What another keeps it from (`cannot`) wins.
- `resists`: a percent by harm; 100 is immune. It covers the kinds of that harm.
- `survives_death` (no by default); `then`: the status that follows once its time is over.
- Given by a harm (`gives`), a fluid's `contact` (`gives`, `ends`), another status and `/status`.
- Its look is `assets/statuses/<name>.ron`: `name`, `icon`, `harmful`, `hidden`, `tint`, `veil`, and
  the particles and sounds of `starts`, `lasts` and `ends`.
- Later: an animation's layer; reach, mining, breaking and placing, which the edits read.

## Seeing why

`/vitals` (right `mossholm.trace`) tells who asks, of its own player: each gauge with how much it goes up or down in a
second, what the player does that a `when` may ask about, its statuses and the time left, what it resists, and what last
struck it: what was asked, how much was resisted or why it was spared, and what was taken. `/vitals life` tells each thing that moves that
gauge: its own changes by their place in the file, those that wait for their `when`, and each status by name.

## With the scripts

The files run the rules; a script hears of them and asks. None is needed for a gauge to work.

| Module | Reads | Commands | Events |
|---|---|---|---|
| `gauges` | `get(player, gauge)`, `max(player, gauge)` | `add`, `set` | `reached` (an end; marks are not built yet) |
| `statuses` | `has(player, status)`, `left(player, status)` | `give(player, status, seconds?)`, `take` | `started`, `ended` (with why) |
| `harms` | | `deal(player, harm, amount)` | `dealt` (with the source), `died`, `respawned` |
| `items` (exists) | | | `consumed` |

- **No event as a gauge moves**: only at an end or a mark. Several of one tick for one gauge are
  told once, with the last value.
- **No leave asked before harm**: a shield is a status, a safe place an area. `areas.protect`
  gains `harmless`, kept by the server as the rest of the area is, so a script that fails opens
  nothing.
- **A script never sets a speed**: it gives a status, which the client predicts.
- **No loop**: what a script's command changes raises no event, as everywhere else in the API (a
  status it gives, a harm it deals and the statuses that harm gives, a gauge it brings to an end).
  What the engine does because of it, a death or a status that follows another once its time is
  over, is told. So no chain of harms needs cutting.
- **Once a tick**: what became of a player is noted as it happens and told after the tick's
  movement (`gauges/news.rs`); several arrivals of one gauge in a tick are one, with the last
  value. A script hears it at the next frame.
- **Kept by the engine**: gauges and statuses are saved with their player. `storage` is for what
  the script itself adds. `/scripts reload` leaves them alone; a change of the `.ron` files needs
  the server to start again.
- **Screens**: a display over the game reads a gauge by its name (`assets/ui/hud/<name>.ron`,
  `HudLook`); a mod's screen will too. `screens.set_number` stays for what
  only the script knows.
- **A block with a `script`** (S4) gives a status or harms through these commands; the common
  cases stay data (`hurts`, `cushions`, `responds`).
- **Refused commands** raise `server.on_refused`: an unknown name, a player who left or is dead, a
  number that is not finite or past the bounds.

The scripts' own work is merged. Steps G1 to G3b touch none of its files; G4a does.

## Steps

| Step | Content | Status |
|---|---|---|
| G1 | Gauges: files, bounds, computed from the clock, saved, sent, HUD files, `/gauge` | compiled, tests not run |
| G2 | Harm and death: fall, breath, fluids, `hurts`, `cushions`; the death screen, coming back | compiled, tests not run |
| G3 | Statuses: length, adding up, predicted changes of the body; `/status` | compiled, tests not run |
| G3b | The look of statuses and harms: list on the screen, tint, veil, lean, particles, sound | compiled, tests not run |
| G4a | The script modules `gauges`, `statuses`, `harms` | compiled, guest rebuilt, tests not run |
| G4b | Consumed items | written, not compiled |
| G4b | `responds` and `areas` | written, not compiled; `harmless` not in the script API yet |
| G4b | Animations, particles and sounds by gauge | written, not compiled |

Compiled once, at the end. The game pack turns on life, breath, falls and hunger. Its food and potions
come by `/give` alone until drops and recipes exist (step I5).

## Cases, each a test before the code

- **Numbers**: a rate that never ends; both ends reached in one tick; a bound lowered below the
  value, or below the lowest; many statuses pushing a speed past the body's limits; integers only.
- **Time**: leaving with a poison on (paused, not lost, not run on return); a pause in single
  player; a stamp ahead of the clock.
- **Death**: harmed twice in one tick (dies once); dying as one leaves, as one teleports, in a
  menu, flying; coming back with no room at the spawn point; inputs, edits and items while dead
  (refused); the inventory is kept.
- **Falls**: into a fluid, onto a climbable, a bounce, a lift, a teleport, a chunk not loaded, the
  end of flight or noclip, a change of body.
- **Breath**: eyes at the surface, a low posture, a fluid that comes to the player.
- **Network**: a status that ends as it is given again; a correction across its end; a client that
  claims stamina it has not; `respawn` asked while alive or a thousand times.
- **Consuming**: the item moved, dropped or the slot changed before the end; the item and its
  effect saved in one transaction (INV-24's rule).
- **Packs**: a name that does not exist; two packs with one gauge name; a pack removed (its values
  stay in the save, unused); a loop of statuses that follow each other; a file past its bounds.
- **Seen by others**: only what `shown_to` says is sent; tint and particles of a status are seen
  by those near.
- **Rights**: a player whose mode is not `harmed` takes no harm but what `/harm` asks for; `/gauge`, `/harm`
  and `/status` are cheats.

## What G2 decides

- One kind harms a player again only after its time (`every_ms` of a block or of a fluid's
  `contact`), whatever number of blocks do it: the one that takes the most as time passes. What takes more than what struck does not wait for it, and each keeps its own pace; two
  kinds at once both take. A fall counts whole blocks.
- A fall ends without harm in a fluid that `resets_fall`, on what is climbed, in flight, in a glide once it is held up,
  and where the player is put elsewhere. A `bounce` sends the body back up before it lands.
- Dead: gauges stop, the body falls and stands alone, edits, items and emotes are refused, blocks
  do not feel it, the others no longer see it. The commands still answer. The inventory is kept.
- Coming back: at the spawn point, placed as a new player is, each gauge at its start but those
  that say `after_death: keep`. One who leaves dead dies again as it enters, without the words.
- What led to it is told too, 5 lines at most, the last first: each kind of harm with all it took, and the protections that
  had ended. From the gauge that killed alone, and nothing of one its player may not see. As far back as `death_lines_s` of
  `server.ron` says (30 seconds; 0 for the words alone). A pack names its harms by `pack.harm.name` in its language files.
- The client asks; the screen waits half a second before its buttons act, and gives way to the
  pause and the console.

## What G3 decides

- A status is a name with a tick it ends at: the client stops feeling it at that very tick, without
  a word from the server. The time left is what is saved, so none passes while the player is away.
- Two statuses of one name are never held: `again` says what a second does. 32 names at most; one
  more is not given.
- Percentages of a same value add up, over statuses and times, from nothing at all to five times;
  a body that would then outrun its own collisions is only slowed. A flight is never made faster:
  that is a right (`MoveAbilities`). One may be lent (`allows: [fly]`), at the base speed at most.
- A fluid has its status start again once a second while a body is in it, whatever `again` says, so
  that being in it costs no message a tick, and gives one of a second at least. One that lasts longer already is left alone.
- While its player is being placed as it enters, a status waits. One that is over while its player is
  dead is over: what follows it is given when the player is back, and lost if it leaves first.
- One that forbids a flight waits for its player to be out of the blocks it goes through. Gravity
  never goes so low that a body does not come down.
- `then` may lead back to a status before it: each lasts a tick at least, so a loop only turns.
- A harm that took nothing (resisted, or a free builder's) gives no status.
- Whatever its mode, a player has statuses, body included; a mode may spare its gauges.

## What G3b decides

- A look is the client's packs' alone, found by the name of the status or harm: neither hashed nor sent,
  so changing one asks nothing of a server. A pack's look takes the place of another's (`replaces`).
  Without a look, a status is still listed, by its bare name under the engine's icon; nothing else shows.
- The list is a look of the engine (`assets/ui/menus/statuses.ron`), that a pack replaces: which lists,
  where, how each line looks and when an icon blinks. The time left runs on the client's own clock.
- A colour over a body (`tint`, `flash`) is seen by all who see the player, on all it wears and holds,
  before the light: dark in the dark. 31 colours at once, equal ones shared, so that a crowd that burns
  counts for one; past that a body keeps its own colours.
- Who sees a player is told which harm struck it last and how many did (`PlayerHurt`), never how much:
  its gauges stay its own. A hit is told at once, one a tick at most; what takes as time passes, by a
  change that names its `harm`, once a second.
- A status starts again (`starts`) when it counts more times, not when it is only renewed: standing in
  lava does not say so each second. What a player already has when it comes in sight did not start then.
- Dead, a player gives and lists nothing of its statuses, and they end without a word (`ends` is silent);
  the harm that killed it is seen and heard.
- The view leans about where it looks, so that the aim never moves. The player sets how much of the
  colours over the view and of the lean there is, down to none.
- `in_own_view: false` keeps particles out of their own player's eyes in first person.

| Case | What happens |
|---|---|
| Two statuses with a tint, and a harm | The last given over the others, the harm over all |
| A status over before the server says so | Gone from its own player's list and view at that very tick |
| More statuses than the screen holds | The list goes on past its bottom: a pack may show it otherwise |
| A look, an effect or a sound that is not there | Said once in the log; the rest shows |
| A pack's looks edited while the game runs | F3+A reads them again; one that does not hold changes nothing |
| A look file that does not hold as the game starts | No look at all, and the log says why |

## What G4b decides: what is consumed

- An item's file says all of it (`consumed: (...)`): how long its use is held, while which gauges are under
  a value it may begin, what it adds to gauges or takes, the statuses it gives (always or by chance) and
  ends, the item it leaves. An item of any kind may be, a block or a tool too.
- The client holds the use button and says when it starts and stops; the time is the server's. A block to
  use or a cell to place in comes first: eating is what is left to that button.
- One item goes and its effects come in the same commit, or neither. Without room for what it `leaves`,
  nothing is consumed.
- It ends for nothing when its player stops, mines, places or uses a block, dies, or no longer has that
  stack in that slot. The client stops when another slot is chosen. Held on, it starts again after a rest.
- `while_under` stops a start, never an end: a gauge filled meanwhile wastes nothing already begun.
- What takes from a gauge may be a `harm`: resisted, seen and told as any other.
- One whose mode has `free_items` consumes what it holds, loses none, waits for nothing, and gets its statuses.
- The others see the hand go to the mouth from the start they are told of (`Act::Consuming`), and what is
  given off at the end (`PlayerAction::consumed`). The clip, its particles and its sounds are the look of
  the character (`consume` of `assets/animations/`), by item, by class, or for anything.
- An empty stomach takes life down to its last half heart and no further, by the pack's own `when`: until
  the game gives food by itself, a player must never be starved to death by what it cannot find.

| Case | What happens |
|---|---|
| The start is answered late, the stop comes on time | It counts, within the tolerance mining has |
| Two starts in a row | The second waits a fifth of a second: each is told to all who see |
| The commit is refused | Nothing goes, nothing is given |
| The stack moved, dropped or swapped meanwhile | It ends for nothing |
| The last use of an item that wears | Then only, it leaves its other item |
| A look with no `consume` entry | Nothing is drawn; the rules are the same |
| An item gives a status and ends all of them | It ends first, then gives |

## A highest value that moves

Three things are kept apart: what a player has, the most it may have, and what moves that most. The file of the
gauge says the most (`max`); statuses alone move it (`max` of their `gauges`), so what is worn or held will too,
by the status it gives. The gauge says what becomes of what its player has (`when_max_moves`).

- `stay`, without it: nothing moves but what is over a bound that came down, which is lost. 20 of 20 is 20 of 24,
  then 20 of 20 again. A status that should fill what it adds gives it at once too (`max: 4, once: 4`).
- `share`: as full as it was. 10 of 20 is 12 of 24, then 10 of 20 again. What gives a set amount is then worth
  more while the bound is low: 2 given at 10 of 20 are worth 2.4 once it is back at 24. A pack that lets its
  players move a bound at will should prefer `stay`.
- The client is told each gauge's highest value with its value. A display goes by it: a bar, a mark in percent
  and `max`; `Text(value: "life max")` writes it. A script reads it by `gauges.max`.

| Case | What happens |
|---|---|
| Two statuses, or one held several times | They add up |
| Lowered below the lowest value | One stays between the two, or all the file leaves if that is less: no bound kills |
| Raised past a million | A million |
| The bound comes down to what is left | The gauge is full, but no script is told it `reached` its highest value |
| Consumed `while_under` a mark over the bound | Refused to one who is full |
| `share`, and the status is gone as its player comes back | Cut, not shared: only the value is saved |
| Going up while its bound rises | What it could not hold before is not caught up |
| Its player leaves, and comes back with the status | It has what it had, over the file's bound too |
| The status's pack is gone meanwhile | Cut at the file's bound |
| Dead | What does not survive goes; back, the gauge is at its start, or at its bound if that is lower |
| A status that follows another (`then`) and raises as much | The first goes, then the second comes: what was over is lost |
| A status that a gauge gives | Refused as the packs load: it is not saved, and could undo its own reason for ever |
| `/vitals life` | Says which status moves it, and by how much |

```ron
// rules/statuses/hearty.ron: two more hearts, full, for a minute
(lasts_s: 60, gauges: [(gauge: "mymod:life", max: 4, once: 4)])
```

## What G4b decides: blocks and places

- A block's rule (`responds`) may `harm`, `give` a status or `end` one: to the players on the block or in its
  outline, or `within` so many blocks of it (16 at most). With `after`, a block does it again and again while
  someone holds its chunk; with `stepped_on` or `entered`, to who comes.
- `hurts` stays what a block does by being touched; a rule is for what depends on its state, on an event or
  on a distance.
- Who is struck is decided as the rule runs, on the world as it then is; it is done to their gauges at the
  next tick. A rule put off (someone in the way) strikes nobody until it runs.
- A place is harmless in two ways: an area a mod protects, once it says `harmless`, and `safe_spawn_blocks`
  of `server.ron`, so many blocks around the spawn point (0: nowhere), which protects no block.
- Where nothing harms, no kind of harm takes anything, as time passes or at once, scripts' included, so no
  harm gives its status either. What goes down with no `harm` goes on: breath, hunger. `/harm` alone acts.

| Case | What happens |
|---|---|
| A player on a block of several cells | Struck once: the block answers as one |
| Two blocks strike in one tick | Both do; a harm of a rule waits for no `every_ms` |
| One whose mode is not `harmed` | Takes no harm, gets the statuses |
| Dead, being placed, or gone in between | Nothing, and nothing is kept for later |
| Thousands of blocks at once | 256 deeds a frame, the rest are left out |
| Poisoned, then into a harmless place | The status stays and takes nothing there |
| An area saved by an older version | Read as before: not harmless |

```ron
// In `components` of a block with `properties: { "on": bool }`: while on, it heals who is near.
responds(rules: [
    (on: [after(ms: 2000)], when: { "on": true },
     do: [give(status: "mymod:regeneration", lasts_s: 3, within: 4)]),
])
```

## What G4b decides: what a gauge shows

- One way for all of it: a gauge **gives a status** as long as something is so (`gives`), and the status is
  what is seen and heard. Nothing else is needed of a gauge: everybody already gets the statuses of who they
  see, and a status already has its colour, its veil, its particles, its sounds and what it does to the body.
- The gauge alone decides of that status. Given by something else, it goes at the next tick; taken off, it
  comes back. So it has no `lasts_s`, and one gauge alone gives it. It is not saved: the gauge says it again.
- A character's file says how a status is **borne** (`status` of `assets/animations/`): a clip in a loop,
  added to what the body does. Several add up. What must fall on its beat, a gulp of air or the beats of a
  heart, goes there too (`every_s`); what comes at no set moment stays in the status's look.
- The values stay their player's: the others see that one is out of breath, never how much is left.
- The game: `winded` and `choking` by the breath, `wounded` by the life, `famished` by the hunger. They
  change how a player looks and sounds, not what it can do: one line in the status's file would (`cannot:
  [sprint]`), once food can be found.

| Case | What happens |
|---|---|
| A value stays about the mark | It comes and goes, a tick each at the least; the clip fades, so the body does not jump. With `until`, it stays until that holds. |
| The status itself pushes the gauge back over the mark | The same, all the time it lasts: the content report says so, and `until` ends it |
| Left, or died, between the mark and `until` | The player comes back without it: `when` alone gives it |
| Two gauges give one status | Refused as the packs load, both files named |
| The status is of no pack, or ends by itself | Refused as the packs load |
| Dead | It goes with the others; nothing is given until the player is back |
| It builds without paying | None, unless the gauge goes down for it too |
| `/status` gives or ends one | Undone at the next tick |
| The mod no longer gives it | A player who had it comes back without it |
| Swimming, or crawling | The clip goes out; its sounds go on |
| Several borne at once | Each turn is added: keep them small |
| 32 statuses held already | It waits for room |

```ron
// rules/gauges/food.ron
gives: [(status: "mymod:weak", when: gauge(name: "mymod:food", under: 6))],
// The same of a status that feeds: it ends at 9, not at 6 where it would start again at once.
gives: [(status: "mymod:spared",
    when: gauge(name: "mymod:food", under: 6), until: gauge(name: "mymod:food", at_least: 9))],
// assets/animations/player.ron
status: {"mymod:weak": (clip: "weak", sounds: [(sound: "mymod:sigh", from: "head", every_s: 4)])},
```

## Bounds

At most so many gauges, statuses held at once and marks a gauge: set in G1 with the size of the
messages, before any pack relies on them.

## Left for later

Attacks, armour, creatures, dropped items, spreading fire, a bed as a place to come back to.
