# Gauges, harm and statuses: plan

What measures a body (life, breath, hunger, stamina, warmth...), what harms it, and what lasts on
it for a time. Decision: ADR 0086 (Proposed). Nothing is written yet; field names may change
until step G1 lands. Scripts: `docs/specs/scripting.md`.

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

- `takes_from`, `kind_of` (a parent: a resistance to it covers this one), `ignores_resistance`.
- `look`: tint, particles, sound, shake; `words`: a text key for the line of a death.

### A status

- `lasts_s` or without end; `again`: `extend`, `replace`, `stack` (with a most) or `ignore`.
- `gauges`: by name, `each_s`, `once`, `max` (moves the upper bound).
- `body`: percent of the walk, sprint, jump, gravity, climb, swim, flight, reach, mining; `cannot`:
  sprint, jump, fly, break, place.
- `resists`: a percent by harm; 100 is immune.
- `ended_by`: names, a harm, a fluid, a death (yes by default); `on_end`: a status that follows.
- `look`: tint, particles, sounds, icon, name, `harmful`, `hidden`, an animation's layer.

## With the scripts

The files run the rules; a script hears of them and asks. None is needed for a gauge to work.

| Module | Reads | Commands | Events |
|---|---|---|---|
| `gauges` | `get(player, gauge)`, `max(player, gauge)` | `add`, `set` | `reached` (an end or a mark its file names) |
| `statuses` | `has(player, status)`, `left(player, status)` | `give(player, status, seconds?)`, `take` | `started`, `ended` (with why) |
| `harms` | | `deal(player, harm, amount)` | `dealt` (with the source), `died`, `respawned` |
| `items` (exists) | | | `consumed` |

- **No event as a gauge moves**: only at an end or a mark. Several of one tick for one gauge are
  told once, with the last value.
- **No leave asked before harm**: a shield is a status, a safe place an area. `areas.protect`
  gains `harmless`, kept by the server as the rest of the area is, so a script that fails opens
  nothing.
- **A script never sets a speed**: it gives a status, which the client predicts.
- **Not twice**: what a script asks for in `died` or `reached` is made before the next event of the
  tick, as S3c does; a harm dealt from `dealt` is heard at the next tick, and a chain of them is
  cut after a set length.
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

The API's description (`game_content::script_api`), the runtime and the saves are being changed by
the scripts' steps S3b to S6, not merged yet. Steps G1 to G3 touch none of the script files; G4
starts from the trunk once they are merged, and takes the protocol number and the migration that
follow theirs.

## Steps

| Step | Content | Status |
|---|---|---|
| G1 | Gauges: files, bounds, computed from the clock, saved, sent, HUD files, `/gauge` | written, not compiled |
| G2 | Harm and death: fall, breath, fluids, `hurts`, `cushions`; the death screen, coming back | |
| G3 | Statuses: length, adding up, predicted changes of the body, look; `/status` | |
| G4 | Consumed items, the script modules, `responds` and `areas`, animations, particles and sounds by gauge | |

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
  stay in the save, unused); a loop of statuses that give each other; a file past its bounds.
- **Seen by others**: only what `shown_to` says is sent; tint and particles of a status are seen
  by those near.
- **Rights**: a player who builds freely takes no harm; `/gauge` and `/status` are cheats.

## Bounds

At most so many gauges, statuses held at once and marks a gauge: set in G1 with the size of the
messages, before any pack relies on them.

## Left for later

Attacks, armour, creatures, dropped items, spreading fire, a bed as a place to come back to.
