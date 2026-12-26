# Gauges, harm and statuses: plan

What measures a body (life, breath, hunger, stamina, warmth...), what harms it, and what lasts on
it for a time. Decision: ADR 0086 (Proposed). What the files of G1 to G3
hold is in `docs/pack-reference/`; the rest of this page is a plan. Scripts: `docs/specs/scripting.md`.

## The files of a pack

| File | Says |
|---|---|
| `gauges/<name>.ron` | bounds, start, what makes it go up or down, what happens at its ends and marks |
| `harms/<name>.ron` | a kind of harm: the gauge it takes from, its parent kind, its look, its words |
| `statuses/<name>.ron` | what lasts on a body: how long, what it changes, how it is seen |
| `assets/ui/hud/<name>.ron` | how it shows on the screen, added to what the other packs show |

### A gauge

- `min`, `max`, `start`; `shown_to`: `owner` or `nobody` (the others' come with what would show them).
- `changes`: a list of `each_s` with a `when`: sprinting, walking, swimming, flying, still, eyes in
  something not breathable, in a fluid, weather, sky open, the hour, the biome, another gauge above
  or below a mark, a status held, so long since a harm. `all`, `any` and `not` combine them.
- `at_min`, `at_max`, `marks`: what is done once as it is reached (give or end a status, harm, die,
  particles, a sound), and what is told to scripts.
- `spent_by`: `sprint` or `jump`, and whether that needs some left. Predicted.
- `after_death`: `start`, `keep` or a value. `saved`: yes unless said otherwise.
- `harmless_when_unpaid`: does not go down for a player who builds freely.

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
- `gauges`: by name, `each_s`, `once`, and the `harm` it is.
- `body`: percent of the walk, sprint, jump (its height), gravity, climb, swim, flight (only down);
  `cannot`: sprint, sneak, jump, climb, swim, fly.
- `resists`: a percent by harm; 100 is immune. It covers the kinds of that harm.
- `survives_death` (no by default); `then`: the status that follows once its time is over.
- Given by a harm (`gives`), a fluid's `contact` (`gives`, `ends`), another status and `/status`.
- Its look is `assets/statuses/<name>.ron`: `name`, `icon`, `harmful`, `hidden`, `tint`, `veil`, and
  the particles and sounds of `starts`, `lasts` and `ends`.
- Later: an animation's layer; moving a gauge's upper bound; reach, mining, breaking and placing, which the edits read.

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
| G1 | Gauges: files, bounds, computed from the clock, saved, sent, HUD files, `/gauge` | written, not compiled |
| G2 | Harm and death: fall, breath, fluids, `hurts`, `cushions`; the death screen, coming back | written, not compiled |
| G3 | Statuses: length, adding up, predicted changes of the body; `/status` | written, not compiled |
| G3b | The look of statuses and harms: list on the screen, tint, veil, lean, particles, sound | written, not compiled |
| G4a | The script modules `gauges`, `statuses`, `harms` | written, not compiled; guest not rebuilt |
| G4b | Consumed items, `responds` and `areas`, animations, particles and sounds by gauge | |

Compiled once, at the end. The game pack turns on life, breath and falls; hunger is there but off
until something can be eaten.

## Cases, each a test before the code

- **Numbers**: a rate that never ends; both ends reached in one tick; a bound lowered below the
  value; many statuses pushing a speed past the body's limits; integers only.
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
- **Rights**: a player who builds freely takes no harm but what `/harm` asks for; `/gauge`, `/harm`
  and `/status` are cheats.

## What G2 decides

- One kind harms a player again only after its time (`every_ms` of a block, half a second for a
  fluid), whatever number of blocks do it; two kinds at once both take. A fall counts whole blocks.
- A fall ends without harm in a fluid that `resets_fall`, on what is climbed, in flight, and where
  the player is put elsewhere. A `bounce` sends the body back up before it lands.
- Dead: gauges stop, the body falls and stands alone, edits, items and emotes are refused, blocks
  do not feel it, the others no longer see it. The commands still answer. The inventory is kept.
- Coming back: at the spawn point, placed as a new player is, each gauge at its start but those
  that say `after_death: keep`. One who leaves dead dies again as it enters, without the words.
- The client asks; the screen waits half a second before its buttons act, and gives way to the
  pause and the console.

## What G3 decides

- A status is a name with a tick it ends at: the client stops feeling it at that very tick, without
  a word from the server. The time left is what is saved, so none passes while the player is away.
- Two statuses of one name are never held: `again` says what a second does. 32 names at most; one
  more is not given.
- Percentages of a same value add up, over statuses and times, from nothing at all to five times;
  a body that would then outrun its own collisions is only slowed. A flight is never made faster:
  that is a right (`MoveAbilities`).
- A fluid has its status start again once a second while a body is in it, whatever `again` says, so
  that being in it costs no message a tick, and gives one of a second at least. One that lasts longer already is left alone.
- While its player is being placed as it enters, a status waits. One that is over while its player is
  dead is over: what follows it is given when the player is back, and lost if it leaves first.
- One that forbids a flight waits for its player to be out of the blocks it goes through. Gravity
  never goes so low that a body does not come down.
- `then` may lead back to a status before it: each lasts a tick at least, so a loop only turns.
- A harm that took nothing (resisted, or a free builder's) gives no status.
- One who builds freely has statuses as others do, body included; its gauges are spared.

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

## Bounds

At most so many gauges, statuses held at once and marks a gauge: set in G1 with the size of the
messages, before any pack relies on them.

## Left for later

Attacks, armour, creatures, dropped items, spreading fire, a bed as a place to come back to.
