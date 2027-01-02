# What waits for the owner's eyes

One session, in order, about 50 minutes, then a reading of ten. Every line is built and its tests pass: only a look can say
whether it is right. Say "ok" or what is wrong, by number; the line then leaves this file, and what is
wrong becomes work. A step whose result must be seen is added here, and nowhere else.

## A new world (15 minutes)

1. **Title.** The version text; the Language and Anti-aliasing rows of the options.
2. **New world.** The choice of the game and of its packs; then the world in the list.
3. **Land.** Walk or fly over plains, forests, mountains and a cherry grove: size of the biomes, how
   thick the forests are, the shape of the trees and their leaves.
3b. **The mountains** (`docs/specs/geography.md`, delivery 1), its tests pass; in a new world. From a lowland, walk
    up to a snowy peak: foothills, a meadow in flower or a wood of spruces, patches of snow, then snow; it is colder as one goes up, and never
    sand beside snow. A range seen from 300 blocks: its outline is a mountain's, not a heap of hills. Steep sides are bare rock, and a
    river up there has gravel under it, never snow. Ibex, marmots and goats live there; iron shows near the surface. Snow falls where it lies.
3c. **The lowlands**: dunes in the desert, that end where it does; flat-topped steps in the savanna; eyes down in an oak wood, a
    birch wood and a dark one, each has its own floor. Boulders here and there, none that floats.
3d. **A world made before**: its land is as it was up to the last chunk, and ibex still come in its mountains.
3e. **From afar**: fly towards a mountain: its colours and its snow line do not change as the full chunks replace the far view.
3f. **The journey of a river** (`docs/specs/geography.md`, delivery 2), once its tests pass; in a new world. `cargo xtask world-report`
    gives where the longest rivers begin. From the ice it springs from, walk down to the sea: a valley with a floor and no wall,
    a flood plain and its marsh, bends where it is slow, then a delta that can be crossed from arm to arm. No step in the land half way
    between two rivers; no water that hangs or runs out of its bed. Away from rivers: a bog with its dark pools, an oasis in the
    middle of a desert.
3g. **Clay, peat and reeds**: their pictures, beside the blocks around them; peat burns in a furnace, half as long as coal.
3h. **The countries of rock** (`docs/specs/geography-3-regional-underground.md`, task 4), in a new world: a bare cliff shows its bands of rock, a
    little folded, and the same from 300 blocks away; the line where two countries meet, upright from top to bottom, is not ugly; the five rocks side
    by side; stone tools made of each rock's cobbles. `worldmap --layer provinces` says where each country is.
3i. **Under the ground**, same world: the halls of the limestone are large and pale, and some are flooded; under a glacier the caves are of ice; a geode, in the ash
    lands or the grey shield, opens on violet walls and lit crystals, and nothing runs nor falls from one. `cargo nextest run -p game_worldgen --test rocks --no-capture` prints where the first ones are in the world of
    seed 42 (of the limestone and the ice, the chunk column: times 32 for blocks).
3j. **Hot springs**, in the ash lands: bare pale ground that steams, pools whose bed glows in patches, a simmer. The steam is not too thick, nor the mist;
    `cargo nextest run -p game_worldgen --test journey hot_springs --no-capture` prints where the first is.
3k. **Atlas** (`python tools/atlas/atlas.py`, `tools/atlas/README.md`), once it builds: the layer Rock provinces, its five colours; click a
    place, then Cut W – E: bands of rock, caves and ores as one digs them; Measure around, then each ore of the list: how long 81 regions
    take, and whether each country has the ore it is good for. The layer Watersheds: each river is whole in one colour. With
    `--against` an older `worldgen.ron`, Compare, What changed. Search the whole world: how long it takes, and whether a few of its places
    are what they say. Creatures, Elder: go to a place marked in a new world of the same seed, one is there if the ground is grass.
4. **Water.** A river, a fall, the sea's edge. Dig a bank: the water flows. Pour and drain it with
   `/pour` and `/drain`.
5. **Caves.** Go down an entrance: size of the rooms, stalactites and stalagmites, cave biomes.
6. **Far view.** Turn it up and fly fast: no hole, no seam that jumps out.
   From a height, over a forest and over a sea: the trees go on to the horizon, as thick as near, and
   the water keeps its colour where the full chunks end, a shallow sea its sand. From the ground, with
   a short view distance: the trees past the full chunks stand on their trunks, not on walls of leaves.
6b. **Leaves closed from afar.** Over a forest, look at the leaves 8 chunks away, then fly towards them:
   the colour stays the same where their holes close, nothing jumps. Compare with `fill_holes_from: 0`
   in the options (Meshing). Beyond the full chunks too: the far leaves are a little darker than before.
   The trees more than 8 chunks away keep their trunks and every branch that shows: only those inside
   whole leaves are gone. Then "See-through blocks" off (options, Video): leaves whole up to the player,
   no hole between chunks, trees still right when one is cut or dug into; the panel "Triangles" (F3+F6) before and after.
   Trunks, branches, slabs, stairs and fences look as before from near and far: their faces now merge.

6c. **Hidden land skipped.** At view distance 32, walk between hills and turn fast, dig out of a cave, fly low
   over a ridge: nothing appears late, no hole, no flicker at the ridges. Clouds, rain and particles still
   there. Compare with "Skip what is hidden" off in the options (Video).

6d. **Where the triangles go.** F3+F6, "Triangles": the panel fits at the bottom right and its numbers are plausible;
   "Heat map of the triangles": the chunks are coloured, a forest warmer than a plain, and the colours go with it.

6e. **Sides turned away.** At view distance 32, walk and fly through a forest and a cave, go over chunk borders
   slowly, look straight down and up, break and place blocks beside you: no side ever missing, no flicker as you
   cross. Slopes, water edges and doors too. Compare with "Skip what faces away" off (options, Video; restart).

6f. **Water as you turn.** Beside a lake and over the sea at view distance 32, turn fast and look up and down:
   the water is there at once at the edges of the view, and seen through glass or ice as before.

6g. **Picture options.** Options, Video. "Smooth lighting" off: each face of one light, no dark corners, no chunk left in
   the old light nor seam between two, water, slopes and a felled tree too; then on, as before. "Brightness" from 0 to 1
   in a cave and at night: the dark is lifted, the day does not change, no seam where the full chunks end. "Interface
   size" at 50 %, 150 % and more: menus, inventory, a mod's screen and the gauges, the pointer on the right slot; F3.
   The panel "Triangles" (F3+F6) before and after "Smooth lighting": how many triangles go.
6h. **Land still loading, at 32 chunks.** Enter a world, then fly fast: what stands in for chunks not there yet is coarser
   than before (4 blocks a sample, was 2). Past the chunks nothing changes. At 12 chunks nothing changes at all.
6i. **Lighter faces where no lamp shines.** The picture is the same as before everywhere: textures, tints, leaves, slabs,
   dark corners, night and day. In the open, place a lamp and take it away several times: no chunk blinks, disappears or
   changes colour. The same in a world with no light in it yet.

## Blocks (15 minutes)

7. **Mining.** Hold the button and go from block to block; with and without the right tool; the
   cracks.
8. **Shapes.** Slabs, stairs and their corners, fences, doors, lanterns: where they are placed, what
   the crosshair takes, how they are lit.
9. **What moves by itself.** Fell a tree; let sand fall; push blocks with a piston; press a button
   and a plate; leave bare soil beside grass.
10. **Leave and come back.** Quit the world near those blocks and open it again: nothing lost, nothing
    stuck.
11. **Light.** Coloured lamps, a torch in hand, a deep hole at noon.
11b. **Signal** (ADR 0075, amended on 2026-12-26 to be close to Minecraft's). `copper_wire`: a dot where it
    turns, lines, corners, crosses, up and down steps, its colour with its strength. Then through a block:
    a lever on a wall and a lamp behind it, a wire that points at a door's wall. A `signal_torch` on a
    floor, a wall and a ceiling, put out by its block. A `signal_repeater`: its four delays, and held by
    another at its side. A `signal_comparator`: the small torch at its back tells its two ways, set by a press. A
    `signal_lamp`. Then a wire up a wall, over its top and under a ceiling, in one line. The logic blocks:
    read each one's name from its front (`signal_and`, `_or`, `_xor`, `_nand`, `_nor`, `_xnor`, `_not`,
    `_latch`, `_toggle`, `_pulse`, `_clock`, `_counter`, `_random`, `_crossing`), its lamps with what comes
    in and goes out. A `signal_observer` against a block that changes, a `signal_block`.
11c. **Free models** (ADR 0076). Under the sea: kelp, corals, their fans and the sea grass, near then going
    away (they stop at 8 chunks: is it too soon?). A cobweb. From afar, land and sea without cubes of plants.
11c2. **Plants of the land**, neither built nor tested yet: the models of `tools/plants/flora.py`, in a **new** world (an
    old one keeps the land it was made with). Walk through a plain, a wood, a desert, a jungle, snow and a beach. Look at:
    too many or too few (`chance` and `groves` of the scatters of `worldgen.ron`)? Too dark, since their leaves have one
    green and not yet the biome's? Do they stop too near (`UNTIL` of `tools/plants/to_pack.py`, 6 chunks)? How many frames a
    second in a plain, against an old world? Break grass by hand (seeds, one time in eight) and with a hoe (itself);
    place a block on grass, then on a flower: the first gives way. Pour water over them. The tab Nature has all 46.
    Their images were all drawn again (the owner saw the boards, not the game): do the veins of the leaves shimmer from
    afar? Is the spike of a foxglove, painted and not tinted, the green of its leaves? The fruit of the prickly pear,
    which hung in the air, stands on its pad.
11d. **Slopes** (ADR 0008 and ADR 0034, amendments of 2026-12-25). Place `oak_planks_slope` and
    `cobblestone_slope` in a line up a hill: walk, run, jump and sneak up and down, turn on one, walk
    across. Does the view stay smooth? The outline, the cracks, and how the sides are lit.

11e. **Night** (ADR 0080, step 1 of `docs/specs/sky.md`). Not built nor tested yet: written without
    compiling. Run `cargo run -p game --features debug_remote`, stand where a cave mouth
    and a lamp are in view under the open sky, and set six nights in turn (skill `debug-running-game`):
    `game/sky {"level": L, "tint": "#a9bbff"}` with `L` at 0.30, 0.25, 0.20, 0.16, 0.12 and 0.08; then the
    chosen one with `"darkness": 0.03` beside 0.04. You decided 0.20 under a full moon, 0.12 under a new one, and
    0.03 in caves: do they hold on your screen? Can one walk in them, and is the cave darker than the field?

11f. **Dusk and the night's sky** (ADR 0080, step 2 of `docs/specs/sky.md`). Neither built nor tested yet.
    Same build. Dusk: `game/sky {"level": 0.6, "tint": "#ffd2a8", "zenith": "#4c5cae", "horizon": "#a58fc0",
    "lit": "#ff9c6e", "lit_yaw": 90}`; night: `game/sky {"level": 0.2, "tint": "#a9bbff", "zenith": "#0a1024",
    "horizon": "#18223f"}`. Turn all around: does far land melt into the sky without a seam, and is the
    gradient free of bands and of visible grain? Look across water and through glass at the horizon, then
    from under water; all of it with anti-aliasing on and off. Then the fog's start in clear weather, now 0.60 as you decided, beside 0.45, the one of before (`fog`
    section of `client.ron`).
    The colour under water does not darken at night: is that a trouble?

11g. **A day, hour by hour** (ADR 0080, step 7 of `docs/specs/sky.md`). Neither built nor tested yet. This one
    is to tune: every colour is in `content/mossholm_survival/assets/skies/day.ron`, and F3+R shows a change
    without leaving the game. Join a world as its admin; `/time set day`, `dusk`, `night`, `dawn` or an hour
    (`/time set 18:20`) goes to a moment, `/time freeze` stops there, `/time rate 20` runs a day in a minute
    and a half. Are the day's own colours right (a darker blue high up, a pale horizon, where it was one blue)?
    Is the dawn long enough, is the light on the ground of a piece with the sky, is the night blue rather than
    grey? A wrong value in the file must change nothing on the screen and be told in the log.

11h. **Sun, moon and stars** (ADR 0080, step 8). Neither built nor tested yet. Same world. Look at the sun rise from
    behind hills (`/time set dawn`, then `/time rate 10`), cross the sky to the south and set; at night, `/time set 0`
    several times goes through the eight phases, from full to new and back: is each one right, and is the night
    without a moon darker (0.12) without being black? Turn slowly at night: the stars must not twinkle.
    Are the sizes good (9 and 7 degrees), are there too many stars (1,000)? From under water, nothing of it shows.
    The two pictures come from `tools/sky_textures/build.py`.
    Drawn again on 2027-01-02, at 32 pixels: is the sun's halo clean at noon and at dusk, can the dark part of the moon be guessed?

11i. **Clouds** (ADR 0080, step 9). Neither built, tested nor measured yet. From the ground, from above (F4, or flying)
    and from inside one, at noon, dusk and night: are they the right height (192), size (cells of 16) and number
    (0.30 of the sky), and are their colours of a piece with the sky? Do they fade without an edge far away, and
    does a disc near the horizon stay whole behind them? Options, Video, Clouds: off, flat, boxes. Then the cost:
    `cargo xtask fly-bench` with boxes and with off.

11j. **A sky for each biome** (ADR 0080, step 11). Neither built nor tested yet. Walk then fly from the plains into a
    jungle, a desert and a snowy forest, at noon and at night: does the sky change without a step one can see,
    neither too late nor too early (24 blocks around, 1.5 seconds: `blend` in the look's file, F3+R)? Are the
    three skies right: greener and hazy, dusty with few clouds, paler and grey? Teleport from one to another:
    the change must take its second and a half. Along a jagged border nothing may flicker.
11k. **The weathers** (ADR 0081, steps 12 and 13). Neither built nor tested yet. In a world with cheats, `/weather set
    overcast`, `rain`, `storm`, `clear`, each at noon, at dusk and at night (`/time set`), then `/weather free`: is
    each told from the others at a glance, is the storm dark enough without hiding the way, does each come at
    a good pace (30 to 90 seconds: `comes_s` in the rules, `comes` in the look, F3+R for the look)? Ask for another
    while one comes: nothing may jump. Cross a jungle and a desert in the rain. Then leave the game to itself for
    an hour: does each last long enough, does it rain too often?
11l. **What falls** (ADR 0081, step 14). Neither built, tested nor measured yet. `/weather set rain` then `storm`, in a
    plain, a snowy forest, a desert (nothing) and on a mountain above 180: do the pictures, their speed and their
    slant look right, near (5 blocks) and far (Options, Video, Precipitation)? Go under a tree, a ledge, a glass
    roof and into a house: dry inside, still falling outside the window? Break the roof, then put it back. At
    night, is it dim enough? Then the cost on a weak card: `cargo xtask fly-bench` in the rain with off, near, far.
    The pictures come from `tools/sky_textures/build.py`.
    Rain and snow have pictures twice as fine since 2027-01-02: is the rain still seen from afar, does a flake have a shape near?
11m. **Strikes and flashes** (ADR 0081, step 15). Neither built nor tested yet. `/weather set storm`, wait (2 a minute),
    by day and by night, with Options, Video, Flashes on reduced (the default), then full, then off: does a strike
    look right behind the hills and under the clouds, is the light of "full" soft enough, too soft? Then
    `/time set` from noon to midnight, and `/weather set` several times in a row: the sky takes about four seconds
    and nothing flashes; is that too slow? Entering a world with a far view, and raising the view distance, the fog
    now opens in some five seconds instead of at once: is that pleasant?
11n. **Particles** (ADR 0083). Break and place blocks of every kind, mine one, walk, run, jump, fall from high, jump in
    water: enough, too much, the right size? Stand under each tree (leaves, needles, petals): do they fall often
    enough, lie long enough? In a cave under a lake, or a stone put under water (and under one more): does it drip,
    and splash where it falls? The same under lava. Then the signal torch lit and not, lava, magma in the air and
    under water, sand over a hole, a glow crystal, crying obsidian. At night in the grass, fireflies; by day in
    a desert, sand; in caves and in water, dust. The emote `cheer`, its confetti (new: keep it?). Options, Video, Particles:
    off, reduced, full. Change a number of `assets/particles/falling_leaf.ron` and press F3+R.
    `/particle mossholm_survival:lava_ember`. The pictures come from `tools/particle_textures/build.py`.
    Smoke, leaves, needles, petals and bubbles were drawn again on 2027-01-02: does the smoke tear softly over a torch and lava?
11o. **Sounds** (ADR 0084), by ear, the agent having heard none: only their waves were looked at. Break, place and mine
    blocks of every kind, walk, run and sneak on them, jump, fall from high; open a door and a gate, press a button, move
    a piston; fell a tree. Is each kind the right one, and as loud as the others? In a cave, a small room and open land:
    the echo. Have someone, or a fluid, behind a wall, then open a door in it: it comes from the door. A forest by day and
    by night, a beach, high up, deep down, under water, rain in the open and under a roof, a storm's thunder. The menus.
    Options, Audio: each volume, Echoes, Walls muffle sounds, Silent in the background. Change a number of
    `assets/sounds/` and press F3+R. `/sound mossholm_survival:thunder`.
11p. **Gauges on the screen** (ADR 0086), in a world where blocks are paid for: ten hearts above the left end of the
    block bar; under water, ten bubbles above its right end that empty in fifteen seconds and come back in four,
    then go. Their pictures are `lm_life` and `lm_breath`.
11q. **Harm and death** (ADR 0086), in the same world: fall from four blocks, half a heart; from twenty-three, dead.
    On a slime block, nothing. Stand on magma, then sneak on it; step in lava; stay under water past the last
    bubble. The death screen: its red, its words, what led to it (hold your breath too long while poisoned, then fall: three lines,
    the last first, do they add up? are their colours at home in the new frame?), Respawn, Save and quit to title, in the window then in a small one, Escape then Resume, `/`. Have someone watch: the dead
    one vanishes, held item and all, and is back at the spawn point. Quit while dead, then play again.
    Is each as hard as you want it (`rules/harms/`, `rules/gauges/life.ron`, the blocks)? In creative, where nothing
    harms and no heart shows, `/harm fall 20` kills all the same.
11r. **Statuses** (ADR 0086): `/status swiftness`, `slowness`, `leaping`, `feather_fall`, then `/status <name> 0` to take
    one off: does each feel right, without a jerk as it begins or ends? `/status poison 5`; step in lava, out of it,
    then into water: the fire goes on for a while, and water ends it; the same with `/status fire_resistance`. Quit
    with one on, then play again: the time left is what it was.
11s. **What statuses and harms look like** (ADR 0086): with each of the eight, the list at the top right (icon,
    name, time left, the icon blinking at the end, the harmful ones apart), the colour over the body in third person
    and over what it holds, the particles, the sound as it begins. Fall from high, step in lava, stay under water:
    the flash, the colour over the view, the lean, the sound: too much, too little? The same seen on another player.
    Settings, Video: "Colours over the view" and "Shaking when struck" at 0. All of it is in
    `content/mossholm_survival/assets/statuses/` and `assets/harms/`, read again with F3+R.
11t. **Food and potions** (ADR 0086), neither built nor tested yet. Where blocks are paid for: `/gauge hunger
    10`, `/give bread`, hold the right button on nothing: hand to the mouth, crumbs, bites, then one less and
    hunger up. Again with `apple`, `dried_kelp` (twice as fast), `mushroom_stew` (leaves a bowl),
    `golden_apple` and `honey_bottle` (even when full), and each `potion_of_...` (drunk, leaves a bottle).
    Let go half way, change slot, mine: nothing is lost. Look at it in first person, from outside (F5) and
    on another player. `/gauge hunger 0`: life goes down to half a heart and stays there. The hunger bar is
    above the right end of the block bar, breath over it under water.
11u. **Blocks and places** (ADR 0086), neither built nor tested yet. In a copy of a block's file put
    `responds(rules: [(on: [stepped_on], do: [give(status: "mossholm_survival:leaping", lasts_s: 5)])])`: step
    on it. `safe_spawn_blocks: 16` in `server.ron`: near the spawn a fall and magma take nothing; farther, they do.
11v. **A body that shows what it lacks** (ADR 0086), neither built nor tested yet. In third person, then seen by another
    player, standing, walking and mining: `/gauge life 5` (bent, a hand on the belly, a heart that beats, the edge of
    the view red on its beat), `/gauge hunger 5` (a stomach that growls now and then), then stay under water until the
    view darkens and come up (it pants until the breath is back). Are the poses right, the sounds good, not too loud?
11w. **Items on the ground** (ADR 0091), neither built nor tested yet. In a world where blocks are paid for: throw
    one with G, a whole stack while sneaking, one by clicking beside the inventory's window. It should leave from the chest
    the way you look, slide on ice, float and drift in water, ride a belt, fall when its floor is mined. Walk over it after
    two seconds: it flies to you. Two alike thrown on one spot become one. Leave the world and come back: it is still
    there. Say if its size, its turning, the throw's strength or the distance it is taken from are not to your taste.
    Thrown in lava, it burns with its sound. The form of a new world has a button for the items at death: with DROPPED, die with
    a full inventory (`/harm`, a fall, then in lava) and take all back; with KEPT, nothing falls.
11x. **What blocks give** (ADR 0092), neither built nor tested yet. In a world where blocks are paid for: mine stone with a
    pickaxe (cobblestone falls and comes to you), then by hand (nothing). Glass and ice give nothing, a double slab two
    slabs, a door one. Fell a big tree: its logs lie as a few stacks, without a stutter. Leaves now and then give an apple.
    Fill a chest and break it: all it held is on the ground, with the chest. Water over plants gives them. In creative,
    blocks give nothing, but a chest still spills. Say if too much is left lying about.
11y. **Making things** (ADR 0092), neither built nor tested yet. In a world where blocks are paid for, with an empty
    inventory: fell a tree, open the inventory, lay a log in the small grid: planks show at the arrow's end. Click them,
    then with Shift, then drag them to a slot. Sticks (two planks, one above the other), a workbench (four planks), put
    down and used: a grid of nine. A wooden pickaxe there, then a chest. Leave things in a grid and close, walk away,
    break the workbench, quit and come back, die: all is in the inventory, or at your feet when it is full. Are the
    grids well placed in the two screens, the numbers of what is made right to you? Then the **recipe book** (button
    "Recipes"): the search, the tabs, the wheel, a recipe under the pointer shown in the grid, a click, several, one
    with Shift; typing "e" in the search must not close the screen. Does the whole fit in the window? Type "pickaxe" in
    the small grid's book: the recipes of the workbench come last, veiled, each with where it is made; a recipe you
    lack things for marks each missing one. Click what is made with Shift: under its name, "Made: 12"; with an almost
    full inventory, how many there was room for and "No room for more". Are the words well placed, long enough there?
11z. **The furnace** (ADR 0092), neither built nor tested yet. Eight cobblestones around an empty middle make one. Put
    cobblestone or sand above and logs or charcoal below: the fire lights, the block glows, smokes and crackles, the
    arrow fills in ten seconds and the flame goes down, both without a jump. Try to put sand in the fuel, anything in
    the result: it goes back. Shift-click sends each thing where it belongs. Leave it full of work, go far away or quit
    the world, come back: it is as far as if you had stayed (a stopped world stands still). Take out what it cooks:
    it begins anew; let the fire die half way: the arrow goes back. Break it: all it held is on the ground. Two
    players with it open see the same. Are the times, the fire's picture and the screen right to you?
11za. **Metals, tools and torches**, neither built nor tested yet. Fell a tree with an axe, then cut a thick piece by
    hand: logs, and a few sticks: too many, too few? Make a torch (coal or charcoal over a stick) and put it on a wall, a
    floor and a ceiling: its light, its sparks, its sound. Then mine
    iron with a pickaxe of wood (nothing) and of stone (raw iron), gold with one of stone (nothing) and of iron. Smelt,
    make the tools of each metal. Are their speeds and how long they last right to you?
11zb. **Tooltips** (ADR 0088), neither built nor tested yet. In the inventory, a chest and a workbench, rest
    the pointer on an item: its name, inside the window at every edge, gone while a stack is picked up.
    With a mod that calls `items.set_label(player, 1, {"A line", {"{0} of {1}", 3, 10}}, 0.3)`: the lines
    and the bar under the name, no blink when the bar changes, and two such stacks do not merge.
11zc. **Ore in the land**, neither built nor tested yet. In a **new** world (one made before has none), play without `/give`:
    coal in a cliff or a cave, torches, a stone pickaxe, copper and iron, then gold deep down near the lava, or not far
    under a desert. Is there too much or too little of each, are the veins too small or too big, and is what you
    look for too long to find? Somewhere are regions of great lodes of iron or copper. The amounts are in
    `content/mossholm_survival/world/worldgen.ron`, `veins`.
11zd. **The crystal that draws items** (`field`, ADR 0093), neither built nor tested yet. `/give` a "pull crystal", put
    it down with a lever beside it and throw items around, up to 8 blocks away: nothing moves. Pull the lever: it glows,
    the items leave the ground and come to it, and stay against it; one behind a wall comes to the wall and stops. Push
    the lever back: they fall. Lit again, use the crystal: it turns orange and pushes them away; one thrown over it
    hangs in the air. Say if it draws too fast or too slowly, or if you want players drawn too. Its look is provisional.
11ze. **The blocks that count** (`senses`), neither built nor tested yet. `/give` a "presence sensor", put copper wire
    and a lamp beside it: both light up as you come within three blocks, from the other side of a wall too, and go out a
    second after you left. Then an "item scale" with a wire: throw items on it, the wire carries one step more for
    every four items (F3 shows how strong), and less as you pick them up. Say if the distance and the second are right.
    Their looks are provisional.
11zf. **A structure built block by block** (`matches`, ADR 0094), neither built nor tested yet. `/give` a "shrine core"
    and build around it what `content/mossholm_survival/world/structures/shrine.ron` draws: a floor of five by five in
    cobblestone with a gold block in its middle, the core on it, a post of two stone walls at each corner, a glow
    crystal on each. With the last block the core turns gold and lights up, and who stands within six blocks heals.
    Take any block out: it goes out at once. `/why` in front of the core says what is missing: is it clear enough to
    build by? Its look is provisional.
11zg. **Items that move by themselves** (`gathers`, `throws`, ADR 0095), neither built nor tested yet. Put a chest, a
    "hopper" under it, a chest under that, and things in the first: they go down one at a time, about two and a half a
    second, and stop when all is below. Throw something onto a hopper: it takes it. A furnace with a hopper above (what
    is to be smelted), a "side hopper" against its side (coal) and a hopper under it runs alone. A lever beside a hopper
    stops it. A "dropper" with a button gives one thing a press, by its front, into a chest or onto the ground. Say if
    the pace is right. The two hoppers are drawn as plain boxes, without a hollow.
11zh. **Four more things a block can count** (`senses`), neither built nor tested yet. A "content gauge" placed against a
    chest, a copper wire beside it: the wire carries more as the chest fills, 15 only when it is full (F3). A "fluid
    gauge" under a column of water: one step a block of height. A "passage sensor": walk up to it from its front, it
    lights; from behind or from a side, it does not. A "speed sensor": run by, it lights; walk, it does not. Say which
    side of the passage sensor you would expect to be the front. Their looks are provisional.
11zi. **The first animals** (ADR 0096, step V1), neither built nor tested yet. In a world with cheats, `/creature cow`,
    then pig, sheep, hen, rabbit, roebuck, doe, stag, boar, wolf, songbird and crab. Each walks about, stops, looks
    around, goes round a wall, jumps onto a block it can reach, and stops before a cliff or a pond. Do the feet hold
    the ground, are the speeds right, do they turn too fast or too slowly (`turn_rate`), are they lit as you are in a
    cave and by a torch? Try to put a block where one stands: refused. Dig under one: it falls. Two players: both see
    the same. They do not see you yet, cannot be struck, make no sound, and go when their chunk is unloaded.
    Then the cost: `/creature cow 500` three times in a flat place, F3+P, and say the frame rate.
11zj. **Animals that live** (ADR 0097, step V2), neither built nor tested yet. In survival (who builds without paying
    frightens nobody), on grass, `/creature cow 4`, `/creature doe 3`, `/creature hen 4`. They graze or peck with the mouth at
    the ground, roam, lie down around noon and sleep at night (`/time`). Walk up to a doe: it lifts its head, looks at
    you, then runs; sneak and you get nearer; break a block and all look up. Hide behind a wall: it calms down after
    some ten seconds. Then `/creature wolf 1` beside them at dusk: they run from it with nobody near.
    Look at: how fast one lies down and gets up, its legs when it does, whether the head turns too far or too fast
    (`acts`, `fade_ms` and `head` of `assets/creatures/`), and whether they are too shy or not enough (`feels` of `creatures/`).
    Aim at one and `/why`: is it clear? `cargo xtask creature-lab cow` says how a cow spends three days.
11zk. **Tanks, pumps and pipes** (`reservoir`, `draws`, `drains`, ADR 0098), built, to be seen. `/give` a "water
    tank", a "fluid pump", some "fluid pipe" and a "fluid tap". Put the pump over a pool of water with the tank on it: the
    water rises in the glass, a source a second, eight sources in all, and two pools that renew never run dry. Stack two
    tanks: the lower one fills first. Pipes: start against the tank to fill and put each against the last, back to where
    the water is. The tap against a tank's side, opened by a click: a source appears under it. A lever beside the pump
    stops it; a copper wire beside a tank carries more as it fills. A "lava tank" does the same with lava, and neither
    takes the other's. Leave and come back: the levels are the same. Look at: the water behind the glass (does it
    flicker, does it rise smoothly?), the pace, and whether the pipe goes the way you expect. Their looks are provisional.
    Then, neither built nor tested yet, `/why` in front of a pipe: with a tank at the end, with the tank full, with eight
    pipes in a ring, with the tap closed. Does it say at once what is wrong, and does it fit in the chat?
    Neither built nor tested yet, what an update risks: `cargo xtask content-report --out /tmp/old.ron`, make `holds: 8000`
    4000 in `water_tank.ron`, then `--against /tmp/old.ron`. Is the line clear? Put the file back.
11zl. **A lock** (`content/examples`, script `lock`), its scenario not played yet. In a world made with the pack
    `examples`: `/give` a "strongbox", an "iron door" and a few "key"; their looks (a keyhole at the front, the door's leaf
    that swings), the strongbox's screen. Use one with the keys in hand: the tooltip says "Opens lock 1". A lever beside
    the door does nothing, a hopper under the strongbox takes nothing, a piston moves neither. Whether it keeps others out
    needs a second player (open to LAN): refused without the key, let in with it, and never able to break them.
11zm. **Animals that find their way** (step V3), neither built nor tested yet. A pen of fences one block high, on grass, with
    `/creature cow 3` in it: none jumps out, even when you run at them. Open a gap: they find it when they flee. A doe in the
    same pen leaps it. Put a hungry cow on bare stone behind a long wall, grass on the other side: it stops at the wall, waits
    less than a second, then goes round. Block its way as it walks: it stops and looks for another. A ring of magma: none crosses.
    A wolf and a river: it swims across to follow, and never goes in for a mere walk. Aim at one and `/why`: "goes round by".
    Look at: do they cut corners cleanly, or rub against them? Is the halt before they turn too long?
11zn. **A land that has its animals** (step V4), neither built nor tested yet. Copy a world you care about first: its database gets
    a migration. Open a new world and walk ten minutes through plains, woods, snow and shore: herds, a stag alone, crabs on
    the sand, now and then wolves. Open an old world: its land has them too. Look at how many there are, and say too many or too few,
    and of which (`one_in` and `group` of `content/mossholm_survival/world/spawns/`). Shut two cows in a pen, note where they stand, go 300
    blocks away and come back; then quit and open the world again: they are there, once each. Leave the game shut for a night: they are
    hungry and alive. Stand in a meadow for ten minutes: a rabbit or birds may come, never before your eyes.
    `/creature_remove 30` takes away those around you.
11zo. **Herds, voices, colours** (step V5), neither built nor tested yet. `/creature cow 6`, `/creature sheep 8`, `/creature hen 5` in a
    field: are they of several colours and sizes, the same ones when you come back? They stay together: walk the oldest away
    (it runs from you) and the others come after it within a minute. Run at one sheep of a scattered herd: it bleats, and those that did not
    see you lift their heads. `/creature doe 4`, then frighten one: she barks, all run. At night, `/creature wolf 3`: wait for a howl; the
    others answer once, and it is heard from far. `/weather` rain beside a house or a wood: sheep, pigs and hens go under.
    **Listen** to the voices. Say which sound false (cow, sheep, pig, hen, wolf, deer, stag, rabbit, crab, bird):
    each is replaced alone, by another recording. Are they too frequent (`every_s` of
    `creatures/`), too loud (`assets/sounds/`)? The steps of a cow and of a hen on several grounds. Then `/creature cow 500`, F3+P: the frame rate.
    **One prey a hunt**: a hungry wolf at dusk, two does: aim at the wolf and `/why`: "stalk", "about" which. Drive the other
    doe between them: it goes on after the first.
    **Their paint, 32 texels a block** (2026-12-28): beside grass and stone, near and far, is it as fine as the blocks? And their coats
    (black cow, grey sheep...)?
    **Fed by hand** (step V7a, ADR 0102), neither built nor tested yet. A hoe on grass, a dozen times: it leaves dirt and gives hay,
    sometimes seeds; are their pictures good, and is it too much or too little (`crafting/loot/cut_grass.ron`)? `/creature sheep 1`, hay in hand, walk slowly: it comes
    after you. Use the hay on it: one goes, it turns to you and eats. Again until it looks away: nothing more is taken. `/why` on it says how much it
    trusts you, and what it takes. Fed some six times it no longer runs from you; with an empty hand, stroke it. A friend beside you is still
    a stranger to it. Leave the world, come back: it knows you. Run at it, or feed it while it flees: it flees. Seeds do for the hen, an apple for
    the pig, nothing for the wolf. With a block or bread in hand beside it, you build and eat as before. How long until it trusts you: too long, too short
    (`trust` in `creatures/sheep.ron`)?
11zp. **A tool that is mended** (`mends`), neither built nor tested yet. Wear a wooden pickaxe out: it stays in its slot
    and mines as a hand. Lay it in the grid with any planks: it comes back with a quarter of its uses. The book has a
    "Mending" tab; a tool with all its uses is told as not worn yet. `/repair` gives all back at once. Is a quarter
    for one the right price?
11zq. **An item one waits for** (`cooldown`), neither built nor tested yet. No shipped item has one: add
    `cooldown: (lasts_s: 5)` to one that is eaten (`content/mossholm_survival/items/`). Once eaten, a pale veil covers it
    in the bar and in the inventory and goes down for five seconds; with the button held, the next one begins when it is
    gone. Leave and come back meanwhile: what was left is still to wait. Is the veil's colour right (`cooldown_color`)?
11zr. **What is written of an item** under the pointer, neither built nor tested yet. In the inventory: a pickaxe says its
    uses left and what mends it, in the order of `tip_facts`; the golden apple has a golden name and a line of its own
    (`assets/items/golden_apple.ron`). Is it too much text on every tool?
11zs. **A block worked by a tool**, neither built nor tested yet. A hoe on the top of coarse dirt, with nothing over it,
    makes it dirt and loses a use; sneaking, or on a side, it does nothing. Which others do you want in the game
    (logs stripped by an axe, farmland), whose blocks and textures do not exist yet?
11zt. **A tool that breaks**, neither built nor tested yet: a snap and a few grey chips from the hand, for you and for
    those near (`assets/ui/items.ron`; the sound is the engine's knock played higher). Loud enough, too much?
11zu. **Buckets**, neither built nor tested yet. Three iron ingots in a V make one. Take water in a lake, from above and
    from within; pour it against a wall, on a ladder, on a cobweb, beside lava; the same with lava. A stack of several:
    each full one goes in a slot of its own, and with the bag full only the last can be filled. Nothing flickers? Lava in
    hand lights around you: too much? Burnt in a furnace, it leaves its bucket. Are the splashes right?
11zv. **What is heard, and what is not**, neither built nor tested yet: F3+F6, "Sounds". Is the panel readable at the bottom left, and are
    its numbers those you hear, behind a wall, from afar, with a volume turned down? A sound you miss: does it say why?
11zw. **Subtitles**, neither built nor tested yet. Options, Audio: Subtitles on. At the bottom right, are they easy to read
    and out of the way of the bar? Turn: do the arrows follow? Everything at 0: are they still written? Are the words
    right (`mossholm.heard.*` and `mossholm_survival.heard.*` in the `en.ron` files), and are there too many in a forest?
11zx. **Particles, told and shared out**, neither built nor tested yet. F3+F6, "Particles": is the panel readable, and does it say why
    what you miss does not come? Look at a torch and choose "One effect alone": only its sparks and smoke? In a forest full of leaves, does
    a broken block still give all its pieces? Options, Video, Shining particles: is "steady" calm, and still clear?
    Then, in a copy of the game pack, have the lamp's `responds` give an effect as it is lit (`do: [particles(effect: ..)]`), switch a hundred at once in
    the world `lamps`, and again with `apart: (blocks: 4, seconds: 0.25)` in the effect: does it look as well, and what does the panel say
    of both? None of the shipped effects says `apart`: which should?
11zy. **What your gauges do**, neither built nor tested yet: `/vitals`, then `/vitals life`, poisoned, under water, hungry,
    after a fall with and without a resistance. Does it tell what you need to balance a pack, and is it short enough to read?
11zz. **Warnings among many sounds**, neither built nor tested yet: some hundred pistons and doors at work around you, the panel "Sounds"
    open, then be struck, burn, and stand under a roof that cracks. Are these heard through the noise, and does
    `Warnings lost for want of room` stay away?
11zza. **More hearts for a while**, neither built nor tested yet: in a copy of the game pack, a file `rules/statuses/hearty.ron` with
    `(lasts_s: 60, gauges: [(gauge: "mossholm_survival:life", max: 4, once: 4)])`, then `/status` to have it. Ten hearts
    then stand for 24: does that read well, or should there be more hearts on the screen? Leave and come back with it, let it
    end: is what is lost what you expect? With `when_max_moves: share` in `rules/gauges/life.ron`, which do you prefer?
11zzb. **What an item in hand gives**, neither built nor tested yet: in a world with the pack `examples`, `/give
    examples:charm`. In hand, blocks take two thirds of the time and are reached two blocks further; put away, no more.
    Scroll the bar while you mine: does a block ever come back? `/vitals` says "by what it holds".
11zzc. **What is worn**, neither built nor tested yet: in the same world, `/give examples:ring 3`. Two slots are over the
    crafting grid, and none without the pack: is that their place? Put one on by dragging it, one with Shift, one by its
    use in hand: each makes you walk faster, two at most. Take one off by Shift; die with one on; change mode and back;
    leave and join. Then take the pack's file `player/worn_slots/finger.ron` and `ring.ron` out: the rings are in your inventory.
    A ring is bound to who first wears it (`scripts/bound.luau`): its tooltip says so, and a second player who puts it
    on, by dragging it, with Shift or by its use, is told why it stays in their inventory.
11zzd. **What is worn is seen** (ADR 0100), neither built nor tested yet: a world with the pack `examples_worn`, `/give
    examples_worn:straw_hat` and `/give examples_worn:gloves`. The two slots of the inventory show a faint hat and faint
    gloves, and their names under the pointer. Put both on: the figure of the inventory has them, you too in third
    person, and in first person the gloves are on your hands. Walk, sneak, swim, look up: does the hat hold? A second
    player sees them, as they go on and off. Take them off by Shift: the hair and the sleeves are as before, and the slots
    show their pictures again. Is the pack's drawing to your taste (`tools/character_models/examples_worn.py`)?
11zze. **Gliding, and a flight that is lent** (ADR 0086), neither built nor tested yet: in the same world, in survival, `/give
    examples_worn:wings` and `/give examples_worn:sky_feather`. Put the wings on, jump off a height and hold the jump key:
    they open, you come down slowly and go far. Is the speed right (`glide` of `bodies/player.ron`: 8 blocks a second
    across, 1.5 down), the turn too wide? Let go and hold again; sneak: they fold. Fall from 40 blocks and open them at the
    last instant: it still hurts; open them earlier: it does not. Glide over what blows upward, into water, onto a ladder.
    Then the feather in hand: the jump key twice, you fly slowly; choose another slot in the air: you fall. Leave while you
    fly, come back: you still fly. A second player sees the wings open. The world is not marked as cheated.
11zzf. **A satchel** (ADR 0088, `docs/specs/item-components.md`, C5), neither built nor tested yet: in the same world, `/give
    examples_worn:satchel`. Dig earth, sand and stone: they go into it and not into the inventory; a log goes to the
    inventory. Use it in hand: it opens on what it holds. Move, drag, Shift-click and sort both ways: 250 a slot inside, 99
    outside; a log is refused and comes back to its slot. Throw it while it is open: it closes; pick it up: all is still
    there. Put it on the back (it stays closed) and dig again: it still takes in. Leave right after digging and come back:
    nothing is missing or doubled. Do the picture and the screen's colours suit you?
11zzg. **Striking** (ADR 0101), neither built nor tested yet: a new world with cheats, in survival, `/give mossholm_survival:iron_sword`,
    `/creature cow 5`. Aim at a cow and hold the button: two quick cuts then a wide one, over and over, the arm touching as the cow
    turns red and is heard. It runs, then dies after a few blows. Click as fast as you can: no faster than held. Aim at the ground with
    nobody near: the sword mines as before, and does not strike a cow that walks by until you let go; strike, then look at the
    ground without letting go: it does not mine. Swing at the sky.
    With a pickaxe or a bare hand, aim at a cow: struck weakly (`hand.ron`), the pickaxe
    loses no use; aim at the ground beside it: it mines, the cow feels nothing; press at the sky and
    come down to the ground without letting go: one swing, then it mines. In first person and from behind. Then join with a second client: it sees the blows.
    Is the rhythm good, the red too much, the sound right? The three blows of a sword each have their gesture (a cut, one back, a
    wide sweep), only looked at from outside, in still pictures: in first person, is the hand where it should be?
    **Pushed**: each blow sends the animal back a little and off the ground, the wide one farther; a cow, a boar and above all a bull less than a hen.
    Does it slide or jump on your screen? Is it too much (`push` of the swords and of `hand.ron`, `resists_push` in `creatures/`)? Push one off a cliff,
    into water, against a wall and a fence.
11zzk. **Players that strike one another** (ADR 0101), neither built nor tested yet: a world opened to the local network, a second client, both in survival with a
    sword. First without `/pvp`: a blow at the other does nothing, and with a pickaxe the block behind the other is mined through them. `/pvp on`: three
    hearts go in a few cuts, the red, the sound and the push are seen from both sides. While the other runs across, aim at the body you see: it is struck.
    Does the one who is pushed slide or jump on their own screen? Is the push too much, a fight too short or too long (`amount`, `push` in `items/*_sword.ron`)?
    With the pack `examples_worn`, one puts on `examples_worn:gloves`: they strike faster (a quarter), harder (half as much again), and are pushed less.
    One in a mode that nothing harms: the blow goes through. Die of it: the words, then come back. `/pvp off`, leave, open again: it is still off.
11zzh. **What animals leave**, neither built nor tested yet. Kill one of each: `/creature cow`, `pig`, `boar`, `sheep`, `hen`, `songbird`,
    `rabbit`, `doe`, `roebuck`, `stag`, `wolf`, `crab`: meat, leather or feathers lie where it was (the crab leaves nothing). Eat a raw one,
    then smelt one in a furnace and eat it. Too much or too little (`crafting/loot/`), too filling or not enough (`items/`)? Does the venison, a
    darker beef, look right beside the beef?
11zzi. **Families** (`docs/specs/fauna.md`, F1), neither built nor tested yet. In a new world, walk until you meet herds: some have a bull, a ram or
    a rooster, and young. In a world with cheats, `/creature cow 2` then `/creature calf 1` gives an orphan: only those that came
    with the land have a mother. Frighten a cow with a calf: does the calf keep up, does it go back to her after? Do chicks run behind the hen, do
    the young drink, play and sleep beside their mother? Wait some twenty minutes near a calf: it becomes a cow of the same colour. Is that too fast (`grows` of
    `creatures/calf.ron`)? `/time` to five in the morning beside a rooster: does the crow please you (computed, `tools/sounds/creatures.py`), and the voices of
    the young, which are those of the grown played higher (`assets/sounds/young_*.ron`, `peeps.ron`)? Is a wolf pup's howl right? Are there too many animals now,
    or too few (`count` in `world/spawns/`)? A young one leaves nothing where it dies.
11zzj. **Eighteen animals of the land** (`docs/specs/fauna.md`, F2), neither built nor tested yet. Walk new land of each kind, or `/creature bear`, `polar_bear`, `moose`,
    `reindeer 6`, `horse 5`, `donkey`, `goat 3`, `ibex 4`, `lynx`, `fox`, `arctic_fox`, `raccoon 2`, `badger`, `marmot 5`, `hedgehog`, `rat 4`, `mouse 3`, `salamander`.
    Walk towards a bear: it stands up, growls, then goes away at a walk. Walk towards marmots: one stands guard, whistles, all run. Towards a hedgehog, at night: it is a ball until
    you leave. `/creature fox` beside `/creature mouse 3` or a hen: it stops, then pounces (it catches nothing yet); cows do not mind it. An arctic fox beside a polar bear follows it.
    Horses gallop together now and then. Do the feet hold the ground, above all those of the smallest? In a dark cave or a cellar: do rats come, too many, too few?
    The voices: neigh, bray, whistle, squeak, chitter, yap and yowl are computed; which sound wrong? Do the calls come too often? Too many animals in one land, too few in another
    (`one_in` of `world/spawns/`)? Land you visited before gets its share of them too, once.
11zzk. **Their females and young**, neither built nor tested yet. In a new world, look for a moose cow and her red calf, a bear and her cubs, foxes and theirs, ibexes with kids on the rocks. Do the
    young keep up with their mother, and go back to her once she is calm? Kids leap about: too much? Listen to a foal, a donkey foal, a kid, a lynx kitten, a fox cub: those of the grown played
    higher, do they please you? Bear cubs, seen from near: is the mother too calm about you (she defends them with F3)?

11zzl. **They hunt, hide and defend** (`docs/specs/fauna.md`, F3), neither built nor tested yet. `/creature wolf 3`, then `/creature sheep 4` twenty blocks away, and wait until they are hungry (a few minutes; `/why`
    on one says how much): they come at a walk, run, bite and eat. Do they kill too often, or never? Does the bite show while they run? Walk up to a rabbit or a marmot at its hole: it goes in,
    and comes out later. Walk between a bear and her cub: she looks, then strikes; what does it take from you, too much? Strike a calf: the cow comes at you, though she let you near before.
    Strike a bull, a ram, a donkey: do they strike back as they should? The clips: bite, ram, maul, stomp (`target/creature_models/strikes.png`). In a safe place, and in creative, none strikes you.
    `creatures_strike_players: false` in `server.ron`: they threaten and strike nobody.
11zzm. **Songbirds fly** (`docs/specs/fauna.md`, F5), neither built nor tested yet. `/creature songbird 6` near trees, by day: they hop, peck, fly up into the leaves and down again. Walk up to
    them: they take off and land farther. Too fast, too high (`bodies/songbird.ron`, `ways` in `creatures/songbird.ron`)? Do the wings beat only in the air, do they land without sliding or trembling?
    At night they sleep in the trees. By a lake: none lands in it. In a closed room: it gives up and hops.
11zzn. **Nine animals of the air** (`docs/specs/fauna.md`, F5), neither built nor tested yet. Seen: `/creature owl`, `snowy_owl`, `woodpecker 2`, `crow 5`, `heron`, `gull 6`, `eagle`, `bat 5`, `bee 2`.
    In the air: does each glide as it should (the eagle hardly beats its wings, the crow rows, the woodpecker goes up and down), and its wings come from one to the other without a jump? The eagle goes round high
    up; is it too far to be seen? The woodpecker by a trunk: turned to it, its head in time with the sound? The heron by the water, turned to it. The gulls round you with bread in hand. The owl by day in a
    tree, by night on a mouse (`/creature mouse 3`). Five crows and an owl: they chase it. Strike a bee: they sting; do the bees stay together and not in the ground?
    Heard, never listened to so far: hoots, caws, croak, scream, drumming, bats, bees, wings. Too loud, too often? (`volume` in `assets/sounds/`, `every_s` in `voice`.)
11zzo. **Small life of the place** (`docs/specs/fauna.md`, F4), neither built nor tested yet. A **new world**, for its flowers; no command makes one appear, it comes by itself within a few seconds.
    By day in a meadow in bloom: butterflies of five colours from flower to flower. Do they seem to flutter, or to slide? Do they rest on the flowers or over them? Walk to one: does it fly off in time?
    Ladybirds in the grass: large enough to be seen, not too large? `/time` to the night, no rain: fireflies; do the light and its halo go together? In a dark cave: glow-worms under the stone; too many, too
    bright? Bees (`/creature bee 2`) on the flowers. All of them: too many, too few? (`most` and `per_s` in `assets/critters/`.) Options, Video, "Small life" at 0: none.
11zzp. **Eleven animals of the water** (`docs/specs/fauna.md`, F6), neither built nor tested yet. From a raft of blocks or in the water, `/creature salmon 5`, `trout 2`, `sardine`, `jellyfish 3`,
    `duck 4`, `frog 4`, `beaver 2`, `otter 3`, `sea_turtle`, `seal 5`; `cave_fish 3` in a dark pool. They swim up and down, their body following; sardines turn as one shoal; none leaves the
    water but on purpose, none stays stuck at a bank. Ducks float at the right height, fly off when one runs at them and come down on water; the beaver slaps its tail, the otter lies on its back,
    the seal climbs on the ice, the turtle on the sand at night. Give bread to a duck and a raw fish to an otter. A fish on the ground throws itself about. In a **new world** they come by themselves.
11zzq. **Up trunks, walls and roofs** (`docs/specs/fauna.md`, F7), neither built nor tested yet. By a tree, `/creature squirrel 3`: run at one, does it go up the trunk and scold, its feet on the
    bark, its nose the way it goes? Does it turn over cleanly as it takes hold and lets go? Stand below: it stays up; walk away: it comes down. Give it seeds. By night it sleeps up there.
    In a cave or a closed room of stone, `/creature spider 2`: over the walls, under the roof, down the next wall, without falling or shaking at the corners. Too near for too long: front legs up, a hiss, then a bite.
    `/creature bat 5` by day under a roof: head down, wings folded. `/creature woodpecker 2` by a tree: on the trunk itself, its beak on the bark in time with the sound, hopping up between two rolls.
    Heard, never listened to so far: the squirrel's chatter, the spider's hiss (computed). In a **new world** both come by themselves.
11zzr. **A mod's own creature** (`docs/specs/fauna.md`, F8), neither built nor tested yet: a world with the pack `examples_creatures`, `/creature donkey`, `/give examples_creatures:pack_saddle` and
    `/give examples_creatures:porter_bell`. Use the saddle on the donkey; ring the bell (use) at it, then at two chests of different places, the first with things in it. Does it go to the one, look back at
    its baskets, go to the other, and are the things there? Take the chest away while it walks, wall it in, fill the second chest, kill it half way: nothing is lost. An empty hand on it says what it is at.
11zzu. **Milk, wool and eggs** (`docs/specs/creatures.md`, V7b), neither built nor tested yet; the picture of the shorn sheep and ram is `target/creature_models/shorn.png`. `/give shears`,
    `/creature sheep 4` and `/creature ram`: use the shears on one. Does the wool lie at its feet, is it bare at once, in its own colour, without a flash or a box? Again: nothing, it turns away or
    lets you be. Leave and come back: still bare. `/creature cow`, a bucket: a stranger's is refused by a look away; feed it hay once, then the bucket is full, and the next one waits some eleven minutes. Drink
    it: the bucket comes back. A goat too. Leave a hen eight minutes (`/creature hen 3`): it settles, then an egg lies there. Feed a lamb by hand: it is grown sooner. Are the amounts and the times right?
    With `examples_creatures`: a saddle used on a donkey still makes a porter of it, under a low roof it does not and the saddle stays.
11zzv. **Breeding** (`docs/specs/creatures.md`, V7c), neither built nor tested yet: in a pen, `/creature sheep 2`, `/creature ram`, a stack of hay. Feed a ewe and the ram, twice each within three minutes:
    does she go to him, do they stand face to face a moment, and is a lamb there, between them, in the colours of one of the two? Does it follow her? Nothing more until both are fed again. `/why` on
    each: is it ready, and its traits (`timid`, `woolly`, `milky`)? Two goats, two pigs (up to three piglets), a hen and a rooster. Is twice right, is a day of the game right for a lamb to grow? Does the wool
    of a `woolly 1.70` differ enough from that of a `woolly 0.80`? A dozen in the pen: no more come. Leave the world and come back: the lamb is the same.
11zzw. **Animals that eat what lies** (`docs/specs/creatures.md`, V7d), neither built nor tested yet: throw a stack of hay before three sheep. Do they come, stop before it rather than on it, lower their heads,
    and does the stack go down by one each time, until they have enough? Again with a fence between one stack and them, and another in the open. Seeds before hens, by a dropper or on a belt. Two ewes and a ram fed so
    alone: do lambs come? Leave raw beef near a wolf or a bear, and stay far: does it come? Is it a nuisance that a fox eats the meat of a hen you killed, before you pick it up?
11zzx. **What the world does to animals** (`docs/specs/creatures.md`, "What the world does to one"), neither built nor tested yet: strike a cow off a cliff of ten blocks: is it hurt as it lands, and is that seen and heard? A hen or
    a goat from the same place: nothing. Pour lava beside a sheep that rests: does it burn, run, and die? A pig on `magma_block`: does it walk off it? A cow in a deep lake swims up and out; shut in under water, it
    drowns after fifteen seconds or so. Watch a herd near a cliff and a lake for some minutes: does any hurt itself by itself?
11zzy. **Hunted out, and back** (`docs/specs/creatures.md`, V10, ADR 0105), neither built nor tested yet: among sheep, `/creature_region sheep`: how many live there? Kill two and ask again. `/creature_region sheep 8` empties the
    region: walk about for some minutes, does none come? `/creature_region sheep 0`, with two dead before it: nothing more is to come. Kill three, leave for the time one takes (half an hour a sheep, ten minutes a rabbit): do they
    come back, out of your sight, and no more than died? In a world played before, do wolves you killed come back now? Fish one place out: is it empty for a while? Are these times too long or too short?
11zzz. **How they eat, and hearts** (`docs/specs/creatures.md`, "What one shows"), neither built nor tested yet; the pictures are `target/creature_models/eating.png` (the poses) and `hearts.png` (the particles, worked out from their files). Watch cows, sheep, goats, horses and hens
    graze, then sleep: is any head where it should not be? Feed one from your hand: does it hold out its muzzle, with crumbs, then a heart or two over its head? Feed it again when it is full: a shake of the head and a puff.
    Feed a ewe and a ram twice: many hearts from each, every ten seconds or so, then round both as the lamb comes. Shear one: tufts. Are there too many hearts, are they too large, do they hide the head?
11zzs. **A pack that changes the creatures of another**, neither built nor tested yet: the same world with `examples_creatures`, `/creature donkey 3` and a saddled one among them. Now and then,
    does a plain donkey come up to the one under its load, and look at it? Strike the one under its load: does it stamp, as the plain one does? `/creature woodpecker 2` by a tree, for ten seconds:
    does its head go on drumming without a jolt every two seconds?
    On ice, `/creature donkey` and `/creature cow`, and run at both: does the donkey stop where the cow slides?
    In the same world, leave a second donkey of the game, and a `donkey_foal`, within 14 blocks of the one under its load: they come to it one after the other, bray, then turn their head to their own back for three seconds. The
    foal's legs and body stay in their places: its clip was made for the larger one.
- **An oak, turf and three coats drawn again** (2027-01-02): a wood of oaks from near and from 30 blocks: does the browner bark stand well beside the boards and the leaves? On a slope, the
  turf hanging over the earth: locks of grass, or a comb? A stag, a fox and a wolf, near then far: is it hair, and does it stay calm when they run? To go back: revert
  "Put the oak, the turf and three coats in the pack". The same of the bears, the boar, the moose and its female, the reindeer, the ibex, the roebuck, the doe, the arctic fox (in its three
  coats: does its shoulder still flicker?), the marmot and the badger: revert "Give twelve more animals the new hair"; and of the roe, the female of the
  ibex, the wolf pup and the cubs of the two bears: revert "Give two females and three young the new hair".
- **A sleek coat for cattle, horses and asses** (2027-01-02): the cow, the bull, the calf, the horse, the foal, the donkey, its foal and the pack donkey, in all their colours: does one see the
  shoulder and the haunch in the sun and in the shade, and no line where the two halves of a back meet? If not: revert "Put the sleek coats in the packs".
- **A calmer coat for seven furred animals and thirteen young** (2027-01-03): the rabbit, the lynx, the goat, the raccoon, the otter, the beaver, the squirrel, and the young of the rabbit, the goat,
  the lynx, the raccoon, the deer, the roe, the moose, the reindeer, the ibex, the two foxes, the badger and the marmot: beside their parents, is it one family? From ten blocks, are they calm? If not:
  revert "Put the calmer coats in the pack".
- **The four ores of stone drawn again** (2027-01-02): in a cave, by a torch, from 3 and from 20 blocks: is each told by its form, the gold in its broken vein, the iron in its leaves? Does the light still go
  over the metal now and then? Where two blocks of copper touch, does the vein go on? To go back: revert "Put the four ores of stone in the pack".

## The player (10 minutes)

**The player is drawn again, 32 pixels to a block** (`tools/character_models/wardrobe.py`), accepted on sheets, never seen in the game. Look at yourself from behind and in front (third person), and at your arm in first person: fingers, the
sleeve rolled up, no gap at the elbow. In the other hairstyle, the tunic and other colours (`appearance` of `client.ron`): is each as good? At dusk and by torchlight, does the face stay a face? From ten blocks away, is the shirt calm? To go
back: revert "Dress the player at 32 pixels to a block".

**Pictures drawn again** (`tools/pixel_art/`): the antler, the three fish raw and cooked; the quill; and every item of the packs `examples*`. In the inventory beside the other tools, then in the hand, in first and third
person: are they of the same family? Does the bow bend without a jump between its three pictures?

**Coats of the animals drawn again** (`tools/creature_models/gallery.py`), all but the insects, and the monsters with them; never seen in the
game yet. A bear, a wolf, a fox, a cow, a sheep, a pig, an eagle, by day, at dusk and by torchlight: is it hair, wool, feathers? Too quiet or too
busy from ten blocks away? A herd of cows or horses in all its coats. Young ones beside their mothers.

**The eight woods are ours** (`tools/pixel_art/art/woods.py`): planks, barks and ends of logs, in the place of Faithful's; looked at in Python only. Before and after:
`target/pixel_art/woods_before_after.png`, where it was made. In the game: build a wall, a floor, stairs, slabs and a fence of each, and stand under a tree of each, for the branches wear the bark on
thin boxes. Is each wood known without reading its name? Is one too loud (acacia, dark oak)? At dusk, at 30 blocks: a stripe, a grid? To go back: revert the commit "Draw the eight woods".

**The rocks and the ores are ours** (`tools/pixel_art/art/rocks.py`), looked at in Python only. Faithful's, our first and ours now, side by side: `target/pixel_art/rocks_before_after.png`, where it was made.
In the game, stone first, for it is what one sees most: in a cave by torchlight, a cliff at noon, a floor: calm, or dull? Do its level beds make stripes at 30 blocks? Then the
four ores in it: is each known at a glance, copper from iron above all, at ten blocks in the dark? Do the stone spikes match the
stone? Gold, copper and iron shine now and then, each block
at its own time (`gold_ore.mossmeta` and the others; a film: `target/pixel_art/film_gold_ore_and_more.gif`): a shine, or a blink? Too often in a wall full of ore (the first `ms`
of each)? In the dark it must not show: it is drawn on the metal, which the torch lights. To go back: revert the commits "Draw the six rocks again, as reliefs" and "Draw the six rocks".

**Andesite, diorite, granite, calcite and tuff are blocks, and the six rocks are dressed** (`tools/pixel_art/art/masonry.py`; cobbled, mossy, polished, bricks, cracked, chiseled): the board was accepted in
Python, nothing was seen in the game. In creative, tab Building, each rock in a row: are the five drawn in the bar, each told from the others? Build a house of the bricks of one: do they go on over the corner and
from block to block? A chiseled block on a side, on top: is its figure upright? In survival, with the blocks given by a command: break granite (it gives its cobbles), cook these back, polish (four in a square), make
bricks (four polished), chisel (two polished, one over the other), crack (cook the bricks), add a block of moss. Then the slabs, stairs, slopes and
walls of cobbles, polished rock and bricks: do the courses of a stair follow those of the block behind it, does a wall of granite join one of stone, does a slab of calcite share a cell with one of tuff? Nothing places the five rocks underground yet. The cobbles of the five were drawn again on 2027-01-02 (granite's was ugly, in blotches): a wall, stairs and a slab of each, and the mossy ones, near and from afar.

**Earth, coarse earth, podzol, grass, sand and gravel are ours** (`tools/pixel_art/art/soils.py`), looked at in Python only. Beside Faithful's: `target/pixel_art/soils_before_after.png`, and for earth `dirt_before_after.png` (the third), for coarse earth (A) and podzol (B) `forest_before_after.png`, where they were made.
In the game, grass first, in two biomes of another green: from a hill, does one count the blocks? Is its fringe one with its top? A beach: sand, or paste? Gravel turns on its top alone
now (`random_rotation` of `gravel.ron`), for its pebbles are lit from above: does a wall of it repeat?
Earth: in a cut through a hill, does one count its clods? Coarse earth: two of its stones lie near one another, does a wall of it show them again and again? Podzol, under spruces: litter, or mud?
Is its side one with its top and with the earth under it?
To go back: take the files of those names from the commit before "Draw earth, grass, sand and gravel" (coarse earth and podzol: before "Draw coarse earth and podzol").

**The tools, the swords, the hammer, the arrow and both bows were drawn again by parts** (`tools/pixel_art/art/forge.py`, `archery.py`), chosen by the owner in Python
(`target/pixel_art/drawing/tools_before_after.png` and `bows_before_after.png`, where they were made). In the game: in the hand, in both views, is each held by its handle, the sword by its grip?
In the bar, does one tell the hoe from the axe, copper from gold, stone from iron? Draw each bow slowly: does the grip stay in the hand, do the limbs bend without a jump? Is the pale string seen
against the sky and the snow? To go back: revert "Put the new tools and bows in the pack".

**Nearly every other item was drawn again by parts** (`tools/pixel_art/art/larder.py`, `stores.py`, `smelter.py`), chosen by the owner in Python (`target/pixel_art/drawing/food_before_after.png`,
`fish_bars_before_after.png`, `stores_before_after.png`, where they were made); the apples, the bread, the bowls, the raw ores, the coals and leather stayed as they were. In the game: is each potion
known by its flask, in the hand and in the bar? Raw meat from cooked, one fish from another? Do the items that stayed still go with the others? Is the glass of an empty flask seen against the
sky? To go back: revert "Put the other items in the pack".

**Snow, clay, mud and the three ices are ours** (`tools/pixel_art/art/cold.py`), chosen by the owner in Python (`target/pixel_art/cold_before_after.png`). In the game: a snowy plain at noon,
calm, or rows? A bank of clay, a wall of it: do its level strokes make stripes? Ice over water: does one see through it as before? The crystals and the sensors wear the picture of snow under
a tint (`glow_crystal`, `pull_crystal`, `crystal_bud`, the three sensors): are they still right? To go back: revert "Draw snow, clay, mud and ice".

**The leaves of the eight trees and moss are ours** (`tools/pixel_art/art/leaves.py`), chosen by the owner on trees drawn in Python (`target/pixel_art/trees_1.png`, `trees_2.png`). In the
game: a forest at noon and at dusk, does it glitter as one walks? The crowns far away, where their holes are closed: still of the same green as near? Under a jungle and under dark oaks, is it
too dark or too closed? To go back: revert "Draw the leaves of the trees and moss".

**Cobblestone, the pistons and all that carries a signal are ours** (`tools/pixel_art/art/machines.py`), chosen by the owner in Python (`target/pixel_art/machines_before_after.png`). In the
game: a house of cobblestone, calm, or a net? A piston of each kind turned to the six sides, in and out: does the plate's edge meet on the body and on the head, is the light right on each
side? A circuit: is the twisted wire whole at its turns and up a wall, is a repeater that is on told from one that is off, which way does it point? The block of signal beside lava and magma: taken
for them? Gates and plates stand on the new polished stone. To go back: revert "Draw cobblestone, the pistons and what carries a signal".

**What stands in a house is ours** (`tools/pixel_art/art/home.py`), chosen by the owner in Python (`target/pixel_art/home_before_after.png`): the bench, a chest in the place of a barrel, books, the
door, the ladder, the torch, glass, wool, the cobweb. In the game: a door open and shut, from both sides: are the hinges where it turns? Its window: does one see through? A large window, then one with
a corner inside: is the edge whole, is it enough to know that there is glass? A long shelf: do the books go on from block to block? Tanks wear the glass. A room of wool: calm? The flame has a tip
now: does it stand right on a leaning torch? To go back: revert "Draw what stands in a house".

**What is quarried, and the blocks minerals are kept in, are ours** (`tools/pixel_art/art/quarry.py`), chosen by the owner in Python (`target/pixel_art/quarry_proposals.png`). In the game: a cliff of
sandstone of each colour: stone, or boards? Its ledge is at the top of each wall, once. Magma: does it breathe without a jump? Spikes, standing and hanging: round, lit from one side? Slime, seen
through as before, its core inside? Copper is also the traces of the gates and the pipes: still clean on them? To go back: revert "Draw what is quarried and what minerals are kept in".

**The sea, water and lava are ours** (`tools/pixel_art/art/sea.py`), chosen by the owner in Python (`target/pixel_art/sea_proposals.png`, in motion `film_sea.gif`). In the game: a lake at noon and from
afar: calm, or rows? Under water, looking up. A fall of water, a fall of lava: do they run down, without a jump? A lake of lava: does one see the block repeat? Kelp of ten blocks: one stalk, whose
bends go on from block to block? The fans of coral on the ground and the wall. To go back: revert "Draw the sea, water and lava".

**The moving belt turns** (`game_voxel` `registry/linked.rs`, `assets/blocks/conveyor_belt.ron`), neither built nor seen in the game by who wrote it; drawn in Python: `target/pixel_art/movers_proposals.png`,
`film_movers.gif`. In the game: a belt that turns left, one that turns right, one that gives onto the side of another, two that give onto both sides, facing each way, and across the edge of a chunk. Does
the bend appear as the belt beside is laid, and go when it is broken? Do the seams go on from block to block without a jump? From afar and aslant, do the bend and the joints flicker (they lie 1/256 of a block over
the box)? Held and in a slot, it is straight. Carried through a bend, one is still pushed straight along the new way: does it bother? The fan and the lamp of resin (`tools/pixel_art/art/movers.py`): does the
fan turn, do the lamps breathe each in its own time? To go back: revert "Draw belts that turn, the fan and the lamp of resin".

**The blocks of the packs `examples` and `examples_bank` each have a drawing** (`tools/pixel_art/art/stalls.py`), chosen by the owner in Python (`target/examples/avant-apres.png`), where the door was not shown.
In the game, in a world with the pack `examples_bank`: put a stall, a market, a booth, a gallery, a kiosk, a mark kiosk and a post side by side: is each known from ten blocks? A row of cables with a meter in it: does
the copper go on from block to block? Rollers in a line, in a bend, and fed by a belt: do they lie across the way they carry, and do the rails look right? The iron door, shut and open: two bands across each
half, the lock on the lower one; its edge, three sixteenths thick? The charm, the coin and the ticket, in a slot and in the hand. To go back: revert "Draw the blocks of the example packs".

**How the animals move** (`tools/animation/`, `tools/creature_models/stage.py`), their gaits made again and `fidgets` in the client; neither built nor seen in
the game yet. Films are made by `python tools/creature_models/stage.py film wolf` (`target/creature_models/film_*.gif`, at their speed and at a quarter of it). In the game:
walk beside a cow, a wolf, a horse, a hen: do their feet stay where they are put, large ones and small ones? Strike a stag, a rabbit, a boar: do they
bound, hop, charge? Too much rocking, too stiff (`Style` in `tools/animation/body_motion.py` and `behaviors.py`)? Stand before `/creature cow 8` for a minute: do they blink, turn an ear, lift a
foot, each at its own time, too often or too seldom (`fidgets` of `assets/creatures/*.ron`)? One that sleeps keeps its eyes shut. `/creature frog 4`: it leaps now. F3+P with many: the cost. At night, a cow, a doe, a donkey and a wolf that
lie down and get up: no leg jumps to the other side half way. A crow, a gull, a heron that rest: on their feet, which hung in the air before.

**From one movement to the next** (`Fades::stride`, `leads` in `character/creatures.rs`), neither built nor seen in the game by who wrote it. Follow a stag, an ibex or a doe as it breaks
into a run, then slows: do its feet slide less? So do a player's, seen from behind, from a walk to a sprint. An animal that turns: does its head go first, without a jerk as it gets there, and not
as it stands? To go back: revert "Share the step between the gaits that show, and have a head go first in a turn".

11zzt. **Tools, placements and stacks that say more** (`docs/specs/item-components.md`, C2), neither built nor tested yet: a world with the pack
    `examples_hands` and cheats, in survival. `/give examples_hands:auger`: it digs stone fast, then dirt fast too, though not as much.
    `/give examples_hands:stake 5`: a fence on grass or dirt costs two; on stone nothing happens, nor four blocks away, nor with one stake left. Throw some
    in water: they float half out; thrown apart by a block, two piles become one once at rest. `/give mossholm_survival:feather 5`, thrown from a height: does
    it drift down well, and is it good on the water?

11zzz. **Bows, spears, shields** (ADR 0106), neither built nor tested yet: a world with the packs `examples_hands` and `examples_worn` and cheats, in
    survival. `/give mossholm_survival:bow`, `/give mossholm_survival:arrow 20`, `/creature cow 3`. Hold use: the bow is pulled in three pictures, the arms
    follow (first person, from behind, on a second client). Is it in the right place in the hand, both ways (`hand`, `first_person` in
    `assets/items/bow.ron`)? Let go early, then late: nearer, farther. The arrow has its head ahead, stays in the ground, a wall, a trunk; break that block:
    it falls; walk over it: it is yours again. At a cow: hurt, pushed, the arrow lost. Is 6 of life, a second, 50 blocks a second right?
    Without arrows: the bow comes up a moment, then down. With arrows only in a worn `examples_worn:quiver`: it shoots.
    `/give examples_hands:javelin`: thrown over the shoulder, the same one is picked up, worn by one use. `/give examples_hands:bouncer 5`: four bounces,
    turning over. `/give examples_hands:buckler`: up, a blow takes a fifth (`/harm`, a wolf), and it is worn; is it well before you, or too much in the way?
    `/give examples_hands:snare_wand`: a web grows where it goes. The recipes: a bow of three sticks and three pieces of leather, four arrows of a cobblestone, a stick and a feather.
    `/truce`: nothing is drawn nor thrown any more, with a word why; arrows of a second player go through you. Again, and all is as before.
    The pictures are drawn by us: do they please beside Faithful's?
11zzzz. **What improves an item** (ADR 0107), neither built nor tested yet: a world with the pack `examples_hands` and cheats, in survival.
    `/give mossholm_survival:iron_sword`, then `/improve examples_hands:honed`: its tooltip has a green line, "Honed 1"; again, 2, then 3, then it is refused.
    `/improve examples_hands:searing` is refused beside it; `/improve examples_hands:honed 0` takes it away. In a grid, a sword and a copper ingot: the same sword,
    its wear kept, one level more, told on the tooltip before it is taken; at level 3 it is shown veiled, its tooltip says why, a click does nothing: does the veil read as "not possible"? A blow on a cow takes that much more.
    `/give examples_hands:auger`, `/improve examples_hands:bountiful 2`: twice the coal of an ore; its picture turns blue, in the slot, in the hand and for a second player.
    `/improve examples_hands:brisk 3` on another auger: it mines faster, once the server has said so (a moment after it is in hand). `/improve examples_hands:forked` on a bow: two
    more arrows, one on each side, that cannot be picked up. `/lasting` with ingots: the item lasts longer; `/fortune` with gold ingots: one drawn at random. Are the colours and the words of the lines right?
    `/give mossholm_survival:shears`, `/improve examples_hands:bountiful 2`, on a sheep: twice the wool. The improved auger thrown down keeps its blue picture, on the ground too. With the pack `examples_worn`:
    gloves worn, then `/improve examples_worn:plated` with them in hand, worn again: steel on the hands, for you and for a second player; the same image in other colours, do they want their own?
    `/apart` with two swords, one worn or improved: does the answer say enough, and is a command the place for it?
    `cargo xtask world-check` on a copy of a world, with an item's `stack: (max: ...)` lowered in a copy of the packs: the chests and players that need more slots.
11zzzzz. **How dangerous a world is** (ADR 0108), neither built nor tested yet: a world with wolves. `/danger`: "normal", and the three there are. `/danger calm`,
    strike a wolf: it runs at you and takes nothing; it still eats a sheep. `/danger hard`: its bite takes half as much again. Leave, open again: still hard.
11zzzzzz. **The night hounds** (`docs/specs/monsters.md`), neither built nor tested yet: survival, in the open, past half past eight in the evening (`/time`); they come in a few minutes, or
    `/creature bramblehound 3` ten blocks away. Are they heard before they are seen? They go round you, one runs in, bites, goes back: too often, too seldom, too hard (3 of 20 a bite)?
    Throw raw meat: they leave you for it. Stand by a torch: they stay round its light, and run in as you leave it: is five blocks right? Behind a fence, or in a doorway? At dawn they run. `/danger calm` while they hunt: gone at once. Run: they are a little faster, is that fair?
    Their voices are computed: do the whoop and the giggle please?
11zzzzzzz. **The blind one of the caves** (`stonehide`, `docs/specs/monsters.md`), neither built nor tested yet: survival, in a cave deep down, `/creature stonehide` fifteen blocks away. Stand still: it goes
    about its business. Walk: it lifts its nose, growls, comes. Sneak away: it loses you. Mine: it comes from afar. Its paw takes 5 and throws you: too much? Shoot it: hardly anything. Nearly dead, it digs in, and is better later.
    Dig a tunnel one block wide: it stays out. Lying down, are its claws on the ground? Its voices are a boar's and a stag's, played low: do they fit?
11zzzzzzzz. **The porcupine that throws** (`thornback`, `docs/specs/monsters.md`), neither built nor tested yet: survival, at night in a wood, `/creature thornback` fifteen blocks away. It rattles, comes to fourteen blocks, shakes and throws
    three quills: do they leave its back well enough, or its eyes too visibly? Stand still: one or two strike (2.5 of 20 each); walk across: they miss. Behind a tree it comes round. Run at it: it backs off, and bites against a wall.
    `/danger calm`: its quills take nothing. Two of them, one behind the other: the first is struck. Its rattle is computed: does it please? A quill and a feather make two arrows: enough?
    Strike it with a sword, then with bare hands against it: pricked from near alone.
    With the pack `examples_creatures`, the night hounds are slow in the light; boars dig flowers up; a raccoon shut in with a closed door opens it by night; shoot a donkey from ten blocks: it kicks a clod of earth at you.
11zzzzzzzzz. **The elder** (`docs/specs/monsters.md`), neither built nor tested yet: survival, by day in a clear place of a dark wood, `/creature elder` twenty blocks away. It grazes. Come to ten blocks: it lifts its head, snorts, then
    charges. Step aside as its head goes down. Strike it: its life is written at the top of the window, and goes away when you do. Under two thirds it bellows with its head up, and two or three stags come: do you see them appear? Under a third, shut
    yourself in a hut of planks, then in one of stone: it breaks the first and not the second. Is it too hard with iron and a bow, or too easy? Do its hooves sink in the ground, does it pass between the trees? Do the two voices, a stag's played
    low, please? Two antlers make a bow: look at it in the hand, drawn, and shoot far.
    Its bar is the first script of the game itself: every world now prepares the scripts as it opens, a second or two. Is that seen, in single player?
    With the pack `examples_creatures`, strike a wolf: one or two others come.
11zzzzzzzzzz. **Bodies for every animal** (`docs/specs/model-studio.md`), seen in Python alone: `/creature wolf`, `cow`, `horse`, `stag`, `sheep`, `hen`, `salmon`, `bee`, then their young. Is the paint
    the one you had? Walk round each: does light show between a leg and the belly, does a part hang in the air? Watch one run, lie down, sleep: does a thigh fold well? From thirty blocks, does one
    know them? The tint of a coat (a black sheep, a blue butterfly) is right on them too. Then the cost, which nobody measured: `/creature cow 500` in a flat place, F3+P, beside the commit before.
11zzzzzzzzzzz. **How all the other animals move** (`docs/specs/animation-studio.md`, "The eighty others"): in the pack by your word, seen in films and on sheets, **never in the game**.
    `/creature cow`, and so on with a few of each family: walking, running from you, **going up a step of a block**, stopping, asleep. Which one is not its kind? Look at the leaps, at the trot
    of the moose and the reindeer, at the wings (the body now rises as they go down), at the pauses of the fish and the seal between their strokes. The feet of eleven slide a little more
    than before as they change gait: lynx, lamb, piglet, boarlet, stonehide, thornback, badger cub, beaver, duck, eagle, songbird. Does it show?

12. **Character.** Its look from every side, its face and hair, in the hand and in third person.
    Its back, arms and legs bend in one piece: waist, chest, elbows, wrists, knees, ankles.
    Its motions (ADR 0043): stand, walk, run, jump, land, swim, tread water, mine, dance.
    In first person: look down (chest, legs and feet, standing, walking, running, sneaking), then ahead
    with an empty hand, a tool and a block; mine and place; stand against a wall: the hand stays whole.
    Settings, Controls: the three of first person, each at both ends.
    In first person, thousands of blocks from the spawn, turn slowly and walk with a block, then a tool:
    neither the hand nor what it holds trembles. A block shows its top up, the grass on top, and a tool
    stays in view while it is drawn back to strike (`first_person` in `assets/items/` changes both).
13. **Movement.** Steps, climbing, slippery and bouncing blocks; `/body` with another body, then an
    edited one. In third person (ADR 0074): mine while walking; look around standing, then walk back and
    sideways; start, stop and turn; walk, sprint and sneak, the feet hold the ground; fall from high; climb
    a ladder; fly.
14. **Items.** `/give` a tool; leave and come back. In third person: each tool, a block and a plant in
    the hand, standing, walking and mining; place a block and see the arm go out. `I` opens the
    inventory, which shows what was given, each item with its picture (a block as a cube seen from a corner, as in the bar) and a used tool with a bar (left click picks a stack up and puts it down or swaps it, right click takes half then puts one down, a double click gathers); `I` or Escape closes it, and `I`
    opens it again. A wooden tool is gone from it after 60 blocks mined with it.
    1 to 9 pick from the first places of the inventory. In survival, placing a block takes one; nothing is
    placed without it, in creative either.
14c. **A stack in hand.** In the inventory, a chest and a workbench: click a stack, it leaves its slot and follows the
    pointer by its middle, as large as in the slot. Right click: half stays. Put it down, swap it, lay one at a time,
    drag it over several slots, throw it beside the window: it never flashes back in its first slot. Try to wear
    a block: it goes back by itself after half a second. Take a thing from the crafting grid: what it made goes.
    Once with the interface at another size.
14a. **Modes** (ADR 0099), merged and tested, not seen yet.
    Create a world in survival and one in creative: the choice in the form, cheats proposed with creative, the mode
    in the list of worlds. Your worlds from before: one with cheats opens in creative, the others in survival, with
    their stacks.
    In creative: blocks go at once and give nothing, a sword breaks none, placing takes nothing, no heart nor hunger
    shows, a double tap on jump flies. `I` opens the catalogue: its tabs, the search, a click, a drag, Shift for a
    whole stack, the slot that discards (its picture is a flame for now; with Shift it empties all). The middle
    click takes the block aimed at.
    `/mode survival` then `/mode creative`, with stacks in each: each finds its own again, after a restart too. Change
    while flying high: the fall harms nothing, the next one does. Change with a chest open: it closes.
14b. **Chest.** `/give chest 2`, place one and right-click it: its 27 slots over your inventory. Put
    stacks in, take them out, Shift-click both ways, drag over several slots, double-click to gather,
    middle-click to sort. Close it, walk away and back, leave the world and come back: still there.
    It cannot be broken while it holds something (the first try on a chest not opened yet may be
    refused once). Walking away closes it. Over LAN, both see the same chest change.
    Close it with Escape, then with `I`: the mouse turns the view at once, without a click, and nothing breaks. The same
    after the inventory, the pause, the console and a death. Go to another window and come back: the click that takes
    the mouse again breaks nothing, even held, in creative too.
15. **Two players.** Open to LAN and join from another machine: the other player's motion is smooth, its
    head follows where it looks, and its arm mines, stopping when the button is let go.
    What it holds is in its hand, and its arm goes out when it places a block.
    Hold B, point and let go: each of the four emotes, seen by both; walking ends it, but for the wave.
    Is the wheel easy to aim, and do the gestures look right?
    With a pack that has a `player/wardrobes/` file in the world and its layer in `client.ron`'s `appearance`:
    both players see it when both have the pack; one without it sees the game's own in its place.
    The same with a part (`parts`, a `.glb` hung from `back_slot`): it is on the back and follows it, lit as
    the player, and gone in a world without the pack. With `plays`, it folds and flaps as the player stands,
    walks, falls and flies, without a jolt between two. A colour of hair a pack adds is there with the pack,
    and the game's own without it. A body shape of a pack beside the game's: each has its skin, and walks,
    mines and waves without its limbs coming apart.
    F3+R in the game after a change in `assets/animations/`: the player is drawn anew. Try `poise`:
    with `head_most: 10` and `lean: 0` the neck is stiff and the body stays straight.
    **Menus laid out by files** (ADR 0079): the title, the pause, the loading and saving screens,
    "Keep this display mode?", the other menus, the wheel, the console and the inventory are of one look;
    every text is easy to read. A button's words or size changed in
    `content/mossholm_survival/assets/ui/menus/` show at the next start; a colour in its
    `assets/ui/theme.ron` too.
    **The block bar** (`assets/ui/menus/block_bar.ron`): nine places at the bottom, the picked one
    framed, the item's picture in each; it shows the inventory's counts, in creative too, and follows a placement.
    **The world list** (`assets/ui/menus/solo.ron`): Solo is laid out as it was, the rows with their
    name, what is said of them, Play and Delete; Delete asks and Escape cancels; many worlds or a
    small window scroll, with New world and Back staying below; a long line wraps.
    **Small, low and narrow windows** (`responsive`, `docs/specs/interface-room.md`): the title, the pause,
    Solo, the creation form, Multiplayer and every page of the options at 640 x 360, 1280 x 360, 800 x 900 and
    1024 x 768, with the interface at 100 and 150 %: texts easy to read, no button cut. Solo's actions go above its list in
    a narrow window; dragging the edge across that width moves them once, with no flicker, and what is typed
    in the creation form stays. A menu opening shows no jump that the eye catches.
    **The buttons' states** (`mh_action_*`, `mh_soft_*`): in every menu, a button lights up under the
    mouse and sinks while held, its size and its words not moving; Play of a world open elsewhere, and
    every action while the game is busy, is grey and still easy to read; Tab's outline shows over each.
    **Named styles** (`content/mossholm_survival/assets/ui/styles.ron`, `docs/specs/ui-styles.md`): every menu's
    bright and dark buttons look as they did. Another texture written once in `action` shows, at the next
    start, on Solo's Play, the creation form's Create and the pause's Resume alike.
    **Components** (`content/mossholm_survival/assets/ui/components/`, `docs/specs/ui-components.md`): Solo's four
    questions (delete, remove what is missing, repair, new land) and the options' rows look as they did, in wide
    and narrow windows; only Delete has its bin and its red word, and the other questions have no empty room there.
    **The keyboard through the menus** (`src/ui/recall.rs`): with Tab, Enter and Escape alone, back from the
    options, Solo, the creation form and Multiplayer, the outline is on the button that opened them; Delete puts it on
    Cancel, Tab stays among the answers, and Escape goes back to the row, the list where it was; once a world is
    deleted, the next row has it. With the mouse alone, nothing is outlined and nothing jumps.
    **Motion** (`docs/specs/ui-motion.md`): a button lights up and darkens without a jump, even when the mouse goes over it
    back and forth quickly or clicks half way; pressed, its words go down one pixel and the button does not move. From the
    title to Solo and back, the landscape never darkens nor blinks. The pause comes up without hiding the world. With "Less
    motion" (options, Video), all of it is at once.
    **The pictures of the worlds** (`docs/specs/ui-previews.md`): a world played, paused and left shows in Solo the
    last place seen, with the hand and without menu, bars nor chat, not stretched in a wide window; opening the pause
    does not hitch. The worlds never paused show the lake or the dawn, always the same one. The rows of Solo have their
    texts on several lines, and their buttons are where they were.
    **Searching the worlds** (`docs/specs/ui-search.md`): in Solo, the search, the order and its way round are on one line above
    the list, on two in a narrow window, and "3 of 12" is beside the title during a search. "ete" finds "Été"; Ctrl+F goes to
    the field, Enter to the first world found, Escape empties it, then leaves. Emptied, the list is back where it was with no jump
    that the eye catches. The order chosen is there at the next start.
    **A long list of worlds** (`docs/specs/ui-long-lists.md`): with more than 32 worlds, the wheel, fast and slow, and the bar show no
    empty place and nothing jumps, going up as going down; the pictures come in. Up, Down, Page Up, Page Down, Home and End go
    from world to world. Resized half way down, the same worlds stay in sight. With 32 worlds or fewer, Solo is as it was.
    **Choices in a list** (`docs/specs/ui-popups.md`): in Solo, the order opens in a list with the pack's own textures, under its button
    or over it in a low window, never cut. A click beside it, on Delete for example, only closes it; Escape too. In Options, Video, the
    size of the screen is a list when there are more than five; the wheel scrolls it, a digit goes to the sizes that begin with it.
    **What is said beside a button**: in Solo, the pointer resting on the button that turns the order round shows words beside it,
    never cut by the window; so does Play of a world open in another game, though it is grey. Tab onto them does the same. Any
    key, click or turn of the wheel takes it away.
    **What may be done with a world** (`docs/specs/world-actions.md`): in Solo, "More", a right click anywhere on the row (on Play too,
    which it does not press) and the Menu key open the same list, whole in the window. Rename: the old name is selected, Enter
    renames, a name of spaces leaves the button grey. Copy a large world: a line says it is being copied, then "... (2)" is
    in the list and opens with the same land. Show the folder: the file explorer opens on it.
    **The light on the title** (`docs/specs/ui-effects.md`): a warm light comes from the right, where the sun is, goes down and comes back in
    eight seconds. Is it too much, or not seen? It stops with less motion, and when another window is in front. The words stay
    readable at its brightest. If it suits, a gradient may take the place of the flat dark veil of the other menus.
    **The menus read again** (`docs/specs/ui-inspector.md`): in the form of a new world, with a name typed, change a colour or a texture of its look in the
    content folder and press F3+R: the form is in the new look, the name and the focus still there, and a message says so. Break the file: nothing changes, another
    message says it. The same in the options, in the pause and with the block bar in sight.
    **The slot under the pointer** (`hover` of a screen's `slot`), not built yet: once a look gives it (`hover: "ffffff30"`), pass over empty and full slots, a
    chest, the grid and what it makes, the recipes, the catalogue and its tabs, what is worn. The count stays bright, the border of the picked slot too,
    and the name still shows. On a recipe the colour is over the count too: is it still read?
    **What an element is** (`docs/specs/ui-inspector.md`), not built yet: F3+I in the menus, in the inventory and over the block bar. The border follows the
    pointer, the panel is on the other side and readable, and says which file and which style gives a colour. Clicks still go to what is under it. F3+I again
    leaves nothing.
    **Your character in the inventory** (`docs/specs/ui-figures.md`): on the left, with its face, its hair, its clothes and its parts, the same
    as in third person, even while you play in first person. A drag turns it with the pointer, without a jerk. The recipes take its place and give it back.
    Is it too small, turned the right way when it opens? Since 2027-01-01 it has the pixels of the screen: its edges and those of its
    skin's pixels are sharp, in a small window and in the largest. Turned fast, does it follow the pointer, and does the game stay smooth?
    **What just happened**: a world deleted is told at the bottom right for four seconds, with the pack's own textures, and a click goes
    through it. In game, look whether that corner suits it, beside the subtitles.
    **The landscape behind the menus** (`fit: Cover`): it fills the window at 4:3, 16:9 and 32:9, never
    stretched, and follows a resize without a jump.
    **The creation form** (`assets/ui/menus/create.ron`): laid out as it was, the name field focused;
    typing, Enter and Escape; the mode and the cheats buttons say what is chosen; with packs installed, their
    switches, and with two games, the choice of the game.
    **Multiplayer** (`assets/ui/menus/multiplayer.ron`): laid out as it was; a world opened to
    the LAN appears, picking it fills the address and puts the keyboard on the code.
    **Options** (`assets/ui/menus/options.ron`, `key_capture.ron`): every page, Video and
    Controls first: the rows' sizes and alignment are close to the old ones but not to the
    pixel. Drag a slider, type a value out of range, change a key (the dimmed screen asking for
    it), share a key and "Keep here", and go through the rows with Up and Down.
    **Over the game** (`crosshair.ron`, `notices.ron`, `emote_wheel.ron`): the crosshair in the
    middle, and the emote wheel (its key held): the hint, the emotes around it, the one pointed
    at lit. **Console** (`console.ron`): open with T and `/`, send commands, the log fills from
    the bottom and cuts at the top; Tab, Up and Down as before.
    **A server's files** (`assets/ui/menus/loading.ron`, its `Progress` bar): join a server whose
    content has one more file than yours (copy `content/`, add `mossholm/assets/lang/fr.ron`,
    start `game_server` with `VOXEL_CONTENT_DIR` on the copy): the loading screen shows the bar,
    then the game; Cancel during a long download goes back to the title; leaving restores your
    own content.
15b. **A screen that asks, then sells.** `cargo run -p game`, a new world with the pack `examples` and cheats. Give yourself
    `examples:stall`, `examples:booth` and 40 `examples:coin`, place both blocks and use them. The stall: One, Five and Ten in sight;
    each changes the price, "Buy" says "One moment..." until it is known, then sells once however fast you click. The booth: the same in
    a list; Escape closes the list, then the screen; everything works with the keyboard alone. Buy until few are left: what
    is too many is refused, and why is read (written in the stall, in a tip in the booth). `/restock` fills them again.
    Look at both at "Interface size" 100 % and 150 %: nothing cut, the words of a choice within its button.
15c. **A market of forty offers.** The same world: give yourself `examples:market`, `examples:gallery` and 99 `examples:coin`,
    place both and use them. The market: type the name of a ware, then of a seller (Ada, Bram...); put the offers by price, turn the
    order round; choose one, "Buy". What is left goes down at once, what you bought is written below; a ring has one of each
    seller, then "Sold out". Join the club: what you buy is told there. The gallery: the same offers as pictures, with what
    is sold at the market already gone. The titles of the columns stand over them; nothing cut at 100 % and 150 %. With a second
    player (point 15), both on the same ring: one has it, the other is told, and sees neither your purchases nor the club's.
15d. **What is over the game, arranged.** In a world, life and hunger stand over the block bar as wide as it, breath over hunger under water, and no
    display covers another: `/status`, subtitles on (Options, Audio) and a small window together. Then the pause, "Arrange the displays": drag
    the bar, the gauges, the subtitles (they hold to edges and to one another, not with Alt), enlarge one, hide one, undo; the same with Tab and the
    arrows. Resize the window, quit and come back: all is where you put it. "Reset all" brings back the packs' own places.
15e. **What a script writes over the game.** The same world, with the pack `examples`: give yourself five `examples:post` and put them up one by one.
    From the first, "Put up posts" stands at the top right with a bar and "1 of 5" beside the picture of a post, then "One more" at the fourth; it goes with the fifth. Quit
    and come back in between: it is there again. It can be arranged as the others ("The errand").
15f. **Colours and pictures in the texts.** The same world, the inventory open: a ring worn once says "Bound" in gold, then the rest of the line; a tool worn out says
    so in orange. The picture of a post in the errand is as high as the words, on their line. A long line of a tooltip goes on under itself, never out of the window.
15g. **The inventory without the mouse.** Open it, leave the mouse alone: the arrows go through every slot, the grid, the recipes (past the last row shown too), the tabs;
    the tooltip and the colour follow. Enter takes a stack, Space puts one, Escape puts it back then closes, Delete throws one. Tab goes from one part to the next.
15h. **A controller.** Plugged in at the title: make a world, enter it, walk, look, break and place, open the inventory (Y), move a stack, close (B), pause (Start), without touching
    anything else. In the inventory, Y on a stack sends it away and closes nothing. The button that closes a screen does not make the character jump. Options, Controller: another button for the jump.
15i. **Easier to read.** Options, Video: "Size of the words" at 150 %, then the title, Solo, the inventory and a tooltip, in the window then in a small one: every word whole,
    every button in sight. "More contrast": nothing is seen through the panels, the borders and the outline of the focus stand out, the game is still seen in play.
    "Opacity over the game" at 30 %: the bar, the gauges and the displays, not the messages; back at 100 % they are as before.
15j. **The recipes beside the character.** The inventory, "Recipes": they open beside the character. Make the window narrower with a stack in hand: they take its place, the stack
    stays in hand, and the character is back as the window grows or the recipes close.
15k. **What a trade sounds like.** At the market of the examples (15c), a purchase is heard as something picked up, once it is made. With a second player, the ring
    that the other has just bought: a refusal, once, and the screen says why.
15l. **An item with a model, in its slot.** No shipped item has one: in `content/examples_worn/assets/items/straw_hat.ron`, for the time of the check, write
    `model: "assets/models/straw_hat.glb"` in the place of `picture`. Its slot shows the hat, whole and in its colours, then turned by `icon: (turn: (25, 30, 0))`.

15m. **What packs are told** (`docs/specs/pack-checks.md`): `cargo xtask content-report`, its warnings: is each one true, and is any missing? Then `cargo xtask loot` on a block that
    gives by chance: do the odds read well? The death screen is 11q.
15n. **What F3 shows.** F3: is the short text what you want to see first? F3+F6 opens the Debug page over the game, and closes it: are the titles, the
    search and the two presets easy to find, in a small window too? Put "Graph of the frames" on "Always", close F3: it stays; start the game again: it is still there.
    F3+G twice. F3+R after a change in a language file, a menu and a creature's look: all three are read.
15o. **Merged faces**. F3+F6, "Merged faces" and "Outlines of the merged faces" on "Always": are the lines readable on a plain, in a forest, in a cave, and do they stay still
    as you walk? Place a lamp: yellow sides appear around it. Aim at a face: the panel says how far it goes and what stops it on each side; is it true to the eye? Break a block: the lines
    follow. Is the red, what no rectangle took, a large part of the total? Off again: the frame rate is as before.
15p. **Light levels**. F3+F6, "Light" and "Light levels on the ground" on "Always": are the numbers readable from where you stand, the right way up, and is 12 blocks far enough? Place a
    lamp in a cave: they change around it. Aim under a tree, in water, behind a wall: does the panel name what took the light, and where it comes from? It ends with the light for
    creatures: wait for the night, that one falls and the drawn one's numbers do not. It should always say "right"; "WRONG" that stays for more than a moment is a defect to report.
15q. **Going to another realm** (ADR 0109), its tests not run yet. A new world with cheats and the pack `examples_realms`: `/realm arena`. Is the loading screen right, and short
    enough? The arena: night, a flat floor, your slots empty, higher jumps, a wall at 64 blocks: is it clear that the land ends there, or should it be shown? Die there: you
    come back on its floor. `/realm back`: where you stood, with all you held. `/realm quarry`: goats and agaves. Leave the world from there and come back: you are still there. No
    block, creature, sound or sky of the land left should show in the other, not even for a moment; look far away too, with the far view turned up.
15r. **Scripts in the realms** (ADR 0109), its tests not run yet. The same world with the pack `examples` too: `/duel` leads to the arena and back without a right; nothing of its floor breaks, and
    you are told why. In the quarry, put a strongbox of `examples` down where one is in the world too, at the same numbers: each locks by itself. `cargo xtask mod-test examples` and `cargo xtask mod-test examples_realms`.
15s. **A realm made and ended** (ADR 0109), its tests not run yet. The same world: with stone in your slots, `/trial` is refused, and told why; without, it leads to a hall of stone with a vault behind a door, and nothing around. Put things in a chest
    there and on the ground, `/realm back`, then `/trial` again within ten minutes: all is where it was. `/trial end`: you are sent back at once, and within some seconds told what you left, which is in your slots
    again; fill your slots first, and `/held` says what waits, `/held take` takes it once there is room. Is it clear to somebody who knows nothing of it? In `/realm quarry`, `/time set 0`, then
    `/time follow`: is it the hour of the world again?
15t. **Blocks that lead to a realm** (ADR 0109), its tests not run yet. The same world, blocks of the catalogue: walk into a `quarry_gate`; lay another in the quarry and walk into it: you come out on the first, and stay there until
    you step off and on again. Stand on a `trial_gate` for two seconds: the hall of `/trial`, and the same slab in its floor leads back. Press it: put out, its ring goes dark and it leads nowhere. Are the two gates known for what they are at a glance (a gallery one walks into, soles in a ring to stand on)? Is it clear that something is about to
    happen while you stand there, or should it be shown and heard?

## Stopping (5 minutes)

16. **A clean stop.** Each must log "stop requested", "world saved", "world closed": Ctrl+C and closing
    the terminal, on `game_server` and on `game`; `kill -TERM` on the server; and a client joined to a
    stopped server is told at once. On Windows also: the console's X, and "End task".

## References changed by an agent (10 minutes, on GitHub or in the editor)

A test compares the game with these stored results; an agent changed them on purpose, and only the owner
may say that the change was wanted (`git log -p <file>` shows each with its reason).

17. **The land**: the hashes in `crates/game_worldgen/tests/generate.rs` and in
    `crates/game_voxel/tests/far_golden.rs`. Checks 3 to 6 above are what they stand for: if the land
    is right to your eye, they are.
18. **The formats**: `pins.txt` (the wire's and the saves' bytes) and `shipped_states.txt` (the
    names of the block states). A change there comes with a new version number beside it.
19. **The load test's scenario key** in `crates/game_bots/src/scenario.rs`: it changes when the bots do
    something else, so that old and new runs are not compared.
