# Item, inventory, hotbar, tool and crafting design and UX for a cartoon voxel MMO, and Bevy 0.20 UI tooling

Scope: the design and player experience of items, inventories, hotbars, tools and crafting in voxel sandbox games and
MMOs; MMO item flows (bank, mail, trade, loot, death); accessibility; and the Bevy 0.20 UI options to build them.
Project context read first: `reports/Block system.md` (items are SQL rows, never in chunk or mod blobs; container
contents travel only inside server-owned sessions on a new `Ui` channel; clicks are closed-enum intents with a revision)
and `research_notes/Block system/block_entities.md` (Q5 container sessions; UI declared by data, slot groups with
filters and `take_only`). Today the client's 1-9 keys pick a placeable block (`crates/game_client/src/player/control.rs`,
"the hotbar until there is an inventory"); tool models exist (wooden axe, hammer, hoe, pickaxe, shovel, sword).

Source quality legend: wiki pages of the game (minecraft.wiki, terraria.wiki.gg, oldschool.runescape.wiki,
warcraft.wiki.gg, wiki.vintagestory.at) are treated as primary for mechanics; crates.io API and docs.rs as primary for
versions and APIs; bevy.org release notes as primary. Guides and news sites are flagged as secondary.

## Q1. Inventory models and how they feel (slots vs weight, stack sizes, sorting, quick stack, favourites)

### Takeaway
Every successful sandbox uses a **slot grid whose first row is the hotbar**, with per-item stack caps; weight is an
additional friction layer (Valheim) that only pays off when hauling is meant to be gameplay. Stack caps have trended
**up** (Terraria 999 → 9999), and the quality-of-life layer that players now expect is: sort, quick-stack to nearby
containers, favourite/lock slots that sorting and dumping never touch, and shift-click transfer.

### Cited Findings
**Minecraft (grid + hotbar)**
- Inventory: "4 armor slots, 27 storage slots, 9 hotbar slots, and an off-hand slot", plus a 2×2 crafting grid that
  stores nothing. — [Inventory](https://minecraft.wiki/w/Inventory)
- Stack sizes: most items 64, projectiles and similar 16, items with durability do not stack; via components/commands
  stacks can reach 99 (Java) or 127 (Bedrock). — [Inventory](https://minecraft.wiki/w/Inventory)
- The `max_stack_size` item component arrived in snapshot 24w12a (1.20.5 cycle) and "stack sizes up to 99 are now
  explicitly supported"; vanilla defaults stayed 1/16/64. — [MC-269837](https://bugs.mojang.com/browse/MC-269837);
  Bedrock's equivalent component defaults to 64 —
  [minecraft:max_stack_size](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/itemreference/examples/itemcomponents/minecraft_max_stack_size)
- Controls players learn once and reuse everywhere: shift-click moves a stack between hotbar/main or to/from an open
  container; number keys 1-9 over a slot swap it with that hotbar slot (F = off-hand in Java); double-click gathers
  same items into one stack; left-drag splits evenly across slots, right-drag places one per slot; Q drops one,
  Ctrl+Q drops the stack; scroll wheel cycles the hotbar. Bedrock got keyboard 1-9 hotbar swapping only in 1.21.120.
  — [Inventory](https://minecraft.wiki/w/Inventory)

**Terraria (big flat grid, QoL buttons)**
- 40 main slots (4×10), a 10-slot hotbar on keys 0-9, 4 coin slots, 4 ammo slots, 1 trash slot. — [Inventory](https://terraria.wiki.gg/wiki/Inventory)
- Max stack on Desktop/Console/Mobile is 9999; 1.4.4 "Increased maximum stack size from 999 to 9999". — [Inventory](https://terraria.wiki.gg/wiki/Inventory)
- Favourites (Alt+click, added 1.3.0.1): favourited items "cannot be dropped, quick trashed, or moved by 'Quick Stack to
  Nearby Chests' or 'Sort Inventory.'" — [Inventory](https://terraria.wiki.gg/wiki/Inventory)
- Quick Stack to Nearby Chests "moves items in the inventory to nearby storage items that have a same item in it"
  (button added 1.3.0.1); Sort Inventory (button 1.3.1) sorts by category and leaves the hotbar and favourites alone.
  — [Inventory](https://terraria.wiki.gg/wiki/Inventory)
- Trash slot: an item placed there is deleted when replaced; since 1.3.0.1 the trashed item is also deleted on death.
  — [Inventory](https://terraria.wiki.gg/wiki/Inventory)

**Valheim (slots + weight)** — the Valheim wikis refused automated fetches (HTTP 402); figures below are secondary.
- 32 slots (8×4), the top row doubles as the hotbar; 300 base carry weight; over the limit you are "Encumbered":
  slow movement, walking drains stamina, no stamina regeneration. — [Mobalytics guide](https://mobalytics.gg/gamebase/guides/valheim-inventory-management-guide) (secondary)
- Megingjord belt raises carry weight (300 → 450 per one guide); carts and some mounts bypass weight.
  Sources disagree on further totals (one claims 1,150). — [Screen Rant](https://screenrant.com/valheim-increase-inventory-weight-limit-haldor-megingjord/),
  [Timesaver](https://timesaver.gg/blog/valheim-carry-weight-how-to-increase) (secondary, conflicting)

**Vintage Story (bags as slot progression)**
- Bags go in "one of the four hotbar slots with a basket icon"; each bag slot is independent; capacities: hand basket
  3, hunter's backpack 4, linen sack 5, leather backpack 6, sturdy leather backpack 8, mining bag 12 and sturdy mining
  bag 14 ("Only for stones, ores, minerals, and metals"). "Only empty containers can be placed inside inventory
  slots." — [Inventory](https://wiki.vintagestory.at/Inventory)
- Controls: Shift+click moves the whole stack between container and inventory; right-click takes half a stack;
  Ctrl+middle-click takes items one by one; Ctrl+Q drops the active hotbar slot. — [Controls](https://wiki.vintagestory.at/Controls)

**Veloren (bags)** — 18 base slots, 4 bag slots; bags add capacity only when equipped; removing a bag that leaves too
little space drops the excess on the ground. — [Bags (old revision)](https://wiki.veloren.net/wiki/Bags?oldid=9221)
(old page revision, may be outdated)

**Hytale (early access, 2026)** — secondary sources only: main inventory of 36 stacks plus hotbar; backpack and its
two upgrades each add a row of 9 slots (crafted, e.g. Backpack Upgrade 1 at Workbench Tier 3).
— [PC Gamer](https://www.pcgamer.com/games/survival-crafting/hytale-backpack-upgrade-inventory),
[GameTyrant](https://gametyrant.com/news/how-to-increase-inventory-size-in-hytale) (secondary). No official source
for vanilla stack sizes was found; many community mods raise them (defaults 200, 999, 1000…), which suggests players
found vanilla caps low. — [MegaStacks](https://www.curseforge.com/hytale/mods/megastacks), [StackWise](https://www.curseforge.com/hytale/mods/stackwise) (inference from mod existence)

**Old School RuneScape (28 slots as economy lever)**
- 28 backpack slots; stackables (coins, runes, arrows) take one slot regardless of count; anything beyond 28 goes to
  the bank. The wiki calls the limit "integral to the Old School RuneScape economy": it forces bank trips, slows
  gathering and keeps prices up; without it Runecrafting would be "ridiculously easy". — [Inventory](https://oldschool.runescape.wiki/w/Inventory)

**Stardew Valley** — vanilla stack cap is 999 (mods advertise going "beyond the default limit of 999"); the 1.6 patch
notes found did not mention a stack change. — [Stack Everything Redux](https://www.nexusmods.com/stardewvalley/mods/22381) (secondary; the official wiki refused fetching)

**Diablo-style grids (tetris)** — Diablo IV gave every item one slot; a secondary article attributes the move away from
variable-size grids to controller play on console, and reports Diablo V returning to Diablo II-style grids.
— [PowerUp Gaming](https://powerupgaming.co.uk/2026/09/16/diablo-v-is-bringing-back-diablo-ii-style-grid-inventories/) (secondary, not confirmed by Blizzard).
Kotaku reported the D4 frustration that gems took slots; the director said gems would stop occupying inventory.
— [Kotaku](https://kotaku.com/diablo-4-news-iv-inventory-bag-management-1850722800) (secondary)

### Inferences
- **Slots, not weight, for the base model.** Weight doubles the UI (two limits to read) and only adds value where
  hauling is the gameplay (Valheim carts, Albion mounts). Slot limits already give the OSRS-style economic pacing.
  Weight can come later as a per-item number in data if hauling becomes a pillar.
- **Hotbar = first row of the main grid** (Minecraft, Valheim, Terraria): one model, one slot schema, one set of
  intents. Bags (Vintage Story/Veloren/Hytale/WoW) are the natural progression vector for capacity in an MMO and map
  to "a container inside a slot" in our container-session design (VS: only empty bags may be stored).
- **Stack cap per item kind in content data**, not a global constant (Minecraft's `max_stack_size` component, Bedrock
  default 64). Unique items (tools, gear with durability or rolls) cap at 1 and get a unique `ItemId` (matches the
  open "stack rows vs unique ItemId per stack" question in block_entities.md).
- The QoL set that players treat as table stakes (shift-click, sort, quick-stack nearby, favourite lock, split/half)
  must exist as **server intents** (closed enum `SlotAction`), since the server is authoritative: `Sort`,
  `QuickStackNearby`, `ToggleLock` are cheap to add to the enum but must be designed in from the start so the enum
  stays append-only (INV-06).
- Variable-size (tetris) grids hurt controller play and slot-intent simplicity; avoid.

### Gaps
- Valheim exact numbers (wiki unreachable, sources conflict); Hytale vanilla stack sizes; Trove and Cube World
  inventory models (no reliable sources found in the time available); no designer-authored rationale for 64 vs 99 vs
  999 was found.

## Q2. Hotbar and tool use: tool modes, auto-selecting tools, durability, breaking feedback, tier pacing

### Takeaway
Mining feel in voxel games comes from a **progress-driven crack overlay plus per-material sound and particles**, a short
fixed delay between breaks, and break time = hardness × (right tool ? 1.5 : 5) ÷ tool speed. Tool tiers multiply speed
and gate harvesting. Modern sandboxes add **tool modes** (Vintage Story F menu) and **auto-select** (Terraria Shift)
to cut hotbar juggling.

### Cited Findings
- Break time (Minecraft): base seconds = hardness × 1.5 if the tool can harvest the block, × 5 otherwise; tool speed
  multipliers wood 2, stone 4, copper 4, iron 5, diamond 6, netherite 8, gold 9, shears 12; Efficiency adds level²+1;
  a block breaks when accumulated damage exceeds hardness × 30, instantly if the first tick does; "a 6 tick (3⁄10
  second) delay" between breaks except instant ones; underwater ×5, airborne ×5 (×25 floating in water); harder ores
  need a higher-tier pickaxe to drop anything. — [Breaking](https://minecraft.wiki/w/Breaking)
- Crack feedback: cracks appear on the block and it breaks once the animation fully covers it. — [Breaking](https://minecraft.wiki/w/Breaking)
- Durability (Minecraft): gold 32, wood 59, stone 131, copper 191, iron 250, diamond 1561, netherite 2031; "The
  durability bar starts at green" and goes through yellow/orange to red; at zero the item is destroyed, except elytra,
  which enter a broken, unusable-until-repaired state; Unbreaking: chance to lose durability 1/(1+level); repair by
  combining two items gives the sum + 5% (crafting/grindstone) or + 12% (anvil). — [Durability](https://minecraft.wiki/w/Durability)
- Tool modes (Vintage Story): F = "Select tool/clayforming mode" (e.g. prospecting pick modes, clay brush 1×1/2×2/3×3).
  — [Controls](https://wiki.vintagestory.at/Controls); with chisel and hammer, F opens the tool-mode menu (grid size,
  rotate, flip). — [Chisel](https://wiki.vintagestory.at/index.php/Chisel) (page flagged outdated by the wiki).
  Area-mining (3×3) is mod content, not vanilla. — [Mining Tools mod](https://mods.vintagestory.at/miningtools),
  [Flexible Tools](https://mods.vintagestory.at/flexibletools)
- Auto-select (Terraria): hold Left Shift (controller: L3) — "When held, it will try to select the appropriate tool to
  interact with the object under the cursor", falling back to a light source; Smart Cursor (Ctrl) auto-targets tiles
  for the held tool; number keys 0-9 select hotbar slots; scroll cycles. — [Controls](https://terraria.wiki.gg/wiki/Controls)
- Terraria 1.4.5.0: a hotbar slot change made during an item use takes effect when the use finishes. — [Inventory](https://terraria.wiki.gg/wiki/Inventory)
- Game-feel practice (secondary): treat a break like a combat hit (sound + particles make it readable); prefer burst,
  directional particles; hit-stop of ~35–90 ms freezing the animation, not the world; tier feedback into small/medium/
  large presets; tune by switching effects off one at a time. — [eastondev](https://eastondev.com/blog/en/posts/dev/20260521-game-feedback-feel/),
  [GameDesignerX](https://gamedesignerx.com/blog/hit-feedback-in-frames-designing-impact-with-hit-stop-shake-and-knockback) (secondary)
- XAG 103: critical visual feedback should also have audio (and optionally haptic) cues; Grounded uses distinct
  sounds for a miss, a hit and a kill. — [XAG 103](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/103)

### Inferences
- Our block data already plans "mining (break time, tool tier, material, sounds)" in the registry snapshot (Block
  system report). Keep Minecraft's shape: `hardness` per block, `tool_kind` + `tier` gate per block, `speed` per tool
  tier in item data, wrong-tool penalty factor as a tunable in config (memory: every tunable in validated data).
- **Server authority for mining**: the client sends `StartBreak{pos}` / `FinishBreak{pos}` intents (or start + cancel);
  the server checks held tool, reach and that elapsed ticks ≥ expected break ticks − tolerance (fast-break cheat).
  The crack overlay is a purely client-side prediction driven by the same formula from the shared registry.
- Crack overlay: 10 progress stages is the convention; in our textured terrain it is a separate decal mesh on the
  targeted block, not a texture swap in the array (keeps the shared terrain material, toon-rendering skill).
- **Feedback tiers**: per-hit (small tick sound + 2–4 particles in the block's colour), break (pop sound per material,
  burst of particles, tiny camera-free hit-stop on the tool animation only), wrong tool (dull sound + slower cracks +
  a one-time hint "needs a stone pickaxe"). Audio must back every visual cue (XAG 103).
- **Durability in an MMO**: Minecraft destroys tools at 0; an MMO tool with an `ItemId`, possibly traded or bought,
  should instead become "broken" (unusable, repairable) like elytra — fewer support tickets and no silent loss.
  Show the bar only when damaged, plus a low-durability warning.
- **Tool modes as data**: a per-tool list of modes (`single`, `3x1`, `vein`…) chosen with one key and a small radial;
  hoe/shovel/hammer modes fit our existing tools. Mode selection is an intent (server validates the effect).
- **Auto-select** reduces the 6-tool juggling of our current models; implement as a client-side hotbar selection that
  sends the normal `SelectSlot` intent, so the server never needs to trust it.
- Tier pacing (wood → stone → iron…): Minecraft's speed ladder (2/4/5/6/8) is roughly ×1.5–2 per tier; an MMO paces
  tiers with material availability and station tiers (see Q3) more than with raw speed.

### Gaps
- No primary source found on how MMOs specifically pace gathering-tool tiers (OSRS level requirements, Albion T1–T8)
  — not fetched. No developer talk on Minecraft's mining feel was found; the crack-stage count (10) is convention, not
  re-verified on the wiki page fetched.

## Q3. Crafting UX: grid vs list, stations, knowledge/unlocks, queues, discoverability

### Takeaway
The field has converged on **list crafting filtered to what you can make, gated by nearby stations, with a searchable
recipe book**; even Minecraft layered a recipe book (2017) over its grid. The big recent QoL step is **crafting from
nearby storage** (Terraria 1.4.5.0, Hytale). Unlocks by "having touched the ingredients" (Valheim, Minecraft recipe
book) give discovery without a wiki.

### Cited Findings
- Minecraft recipe book: added in Java 1.12 "World of Color" (7 June 2017). — [minecraft.net](https://minecraft.net/en-us/article/world-color-released);
  recipes unlock on criteria, mostly holding a specific item (boats when touching water, chests after filling ten
  slots); "Show craftable" toggle shows only recipes with materials on hand; clicking shows the recipe in the grid and
  shift-click "puts all available materials in the crafting grid"; by default unlocks are not required to craft unless
  the `doLimitedCrafting` gamerule is true. — [Recipe book](https://minecraft.wiki/w/Recipe_book)
- Terraria: "Items will only be shown in the Crafting Window if the player has all ingredients"; station recipes appear
  while standing near the station, several stations at once; the Guide NPC is the way to browse recipes you cannot
  make yet; 1.4.5.0 overhauled the window (filter tabs, search), added craft-from-nearby-storage (placed storage within
  37.5 tiles), 1.4.5.4 added Shift batch crafting ×10, and 1.4.5.5 **restored the classic window as a toggle**.
  — [Recipes/Crafting](https://terraria.wiki.gg/wiki/Crafting)
- Valheim: a recipe unlocks once you have picked up every material it needs (materials only seen in containers do not
  count). — [SuperCheats](https://www.supercheats.com/valheim/how-to-learn-new-crafting-recipes),
  [ContainersUnlockRecipes mod](https://thunderstore.io/c/valheim/p/CrawlingMuffin/ContainersUnlockRecipes/) (secondary);
  station build range 20 at level 1 and upgrades must be within 5 m. — [Nexus mod page](https://www.nexusmods.com/valheim/mods/105),
  [Timesaver](https://timesaver.gg/blog/valheim-workbench-upgrades-crafting-station-levels) (secondary)
- Hytale: workbenches pull materials from nearby chests; vanilla range disputed (7×3 vs ~15×6). — [nerdschalk](https://nerdschalk.com/how-to-hide-storage-in-hytale-pull-items-from-hidden-chests/),
  [Workbench Chest Link mod](https://www.curseforge.com/hytale/mods/workbench-chest-link) (secondary, conflicting)
- Albion Online: crafting/refining returns a percentage of resources (≈15% base in a royal city, ≈43.5% with Focus;
  higher in specialty cities); Premium characters generate 10,000 Focus/day up to 30,000. — [Heaven Guardian](https://heaven-guardian.com/albion-online-refining-guide/) (secondary, patch-dependent)
- Grounded (as XAG example): missing ingredients shown with needed/available counts, red number, a warning symbol and a
  text label — never colour alone. — [XAG 103](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/103)
- EVE Online industry: time-based server-side jobs; the 2025 rework changed slots, and CCP sources conflict on whether
  slots still exist. — [EVE Industry](https://eveonline.com/article/eve-industry-all-you-want-to-know),
  [Industry update](https://forums.eveonline.com/t/industry-update/487378.md)

### Inferences
- **List crafting fits server authority far better than grid crafting.** A list craft is one intent
  `Craft { station, recipe: RecipeId, count }` → one SQL transaction (INV-07) with ingredient checks; grid crafting
  needs a per-player virtual container session, slot moves and a server-computed result slot (block_entities.md
  "Stateless UI"), i.e. many more messages and a dupe surface. Grid shape-recipes also mostly reward wiki lookup.
- Recommended model: stations (workbench, furnace, anvil…) as block entities; opening one shows a searchable,
  filterable recipe list (craftable first, uncraftable greyed **with a lock icon/text**, XAG 103); recipes are data
  in packs; unlock by first pickup of all ingredients (Valheim) plus explicit unlock items for MMO progression; a
  hand-craft list (no station) for basics.
- **Craft from nearby containers**: very high QoL, but server-side it means the craft transaction reads/locks several
  containers; scope it to containers within the station's radius that the player may access, all in one transaction.
  Can come after v1.
- **Timers**: instant or short cast-time crafts (Terraria hold-to-repeat, Shift ×10) for basics; timed jobs that run
  while away (furnace, EVE) belong to block-entity processes already planned with the deterministic scheduler.
- Terraria's restoring the classic window after an overhaul is a caution: keep a dense list view option.

### Gaps
- No primary design talk on grid vs list crafting; no official Valheim/Hytale numbers; crafting queue UX in Western
  MMOs (WoW cast-time crafting, crafting orders) not fetched.

## Q4. MMO item flows: bank, mail, trading safeguards, loot rules, rarity, drop feedback, death penalties

### Takeaway
Trading safeguards that work are **structural**: a two-step confirm, acceptance reset on any change, explicit
"something was removed" warnings, full numbers on the final screen, cancel on distance, and an option to refuse trades.
Mail adds delay and cash-on-delivery as anti-scam levers. Loot has swung personal ↔ group in WoW; rarity colours are
the WoW palette but must not be the only cue.

### Cited Findings
**Trading**
- OSRS trade window: "Your Offer", "Trader's Offer" and a wealth-transfer scale based on Grand Exchange prices (red when
  lopsided); removing an item leaves a red flashing exclamation where it was and accepting triggers a double-check
  warning; both players accept on screen 1, then a second confirmation screen where nothing can move, showing amounts
  in full (e.g. "10M" becomes 10,435,672) and changed items in red; "Other player declined trade" added against scams;
  trades are final; 2003 anti-scam update colour-coded and comma-separated values; 2023 setting to hide the Trade
  option. — [Trade](https://oldschool.runescape.wiki/w/Trade)
- WoW trade window: both click Trade, each side highlights green; any change to a pane removes its green highlight and
  needs a new click; a warning confirms money before completion; trades cancel when out of range; no trade with a
  logging-out character; option to ignore all trades; the "will not be traded" slot lets a crafter enchant your item
  inside the same trade so you only confirm after the enhancement is applied. — [Trade](https://warcraft.wiki.gg/wiki/Trade)

**Mail**
- WoW mail: cross-account mail with items or money arrives after one hour (same-account immediately); C.O.D. items
  stay in the mail until the recipient agrees to pay; mail stays 30 days then returns to sender; extra attachment
  slots since 2.3. — [Mail](https://warcraft.wiki.gg/wiki/Mail)

**Bank**
- OSRS bank: 400 (F2P) / 900 (members) base slots, +20 each for PIN, Authenticator and account link, buyable to 1,410;
  up to 9 tabs; placeholders keep a slot's position when withdrawn; search with value filters (`>10k`); deposit
  inventory/worn buttons (each can be disabled); deposit locks for specific inventory slots; Withdraw-X remembers the
  amount; "Withdraw-All but one"; notes toggle; optional 4-digit bank PIN. — [Bank](https://oldschool.runescape.wiki/w/Bank)

**Loot rules**
- WoW Personal Loot since 5.0.4 (2012), raids in 6.0.2; 8.0.1 (2018) made it "the sole option in all situations";
  Personal Loot items tradable within the group if not an item-level upgrade for the holder; 6.2.0 raised reward rates
  to compensate items that cannot be redistributed. — [Personal loot](https://warcraft.wiki.gg/wiki/Personal_loot)
- Master Loot was removed in BfA (reasons reported: slow, tied to DKP, abused by "split raiding" funnelling).
  — [Mein-MMO](https://mein-mmo.de/en/world-of-warcraft-removes-the-loot-master,217617/) (secondary)
- Dragonflight brought Group Loot back as the only raid option and removed item-level trade restrictions in raids.
  — [Raider.io](https://www.raider.io/news/460-group-loot-in-vault-of-the-incarnates-do-we-like-it),
  [Dot Esports](https://dotesports.com/wow/news/blizzard-is-bringing-group-loot-back-to-raids-in-wow-dragonflight) (secondary; current 2026 rules not verified)

**Rarity colours**
- WoW qualities: Poor #9d9d9d, Common #ffffff, Uncommon #1eff00, Rare #0070dd, Epic #a335ee, Legendary #ff8000,
  Artifact #e6cc80, Heirloom #00ccff; quality is "defined by the item's text color". — [Quality](https://warcraft.wiki.gg/wiki/Quality)
- XAG 103 names exactly this case: "if rare items have a blue highlight and legendary items have an orange highlight,
  the player should be able to configure those colors by using presets, or ideally, free choice of color."
  — [XAG 103](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/103)

**Drop feedback**
- Path of Exile item filters (official since the original staff announcement) choose drop sounds by number and volume;
  community filters cluster colours, minimap icons and light beams "to minimize the cognitive efforts required to make
  good decisions"; false-positive sounds/beams annoy players. — [Item Filters (staff)](https://www.pathofexile.com/forum/view-thread/1235695/filter-account-type/staff),
  [Maxroll FilterBlade launch](https://maxroll.gg/poe2/news/filterblade-launch-for-path-of-exile-2),
  [NeverSink thread](https://www.pathofexile.com/forum/view-thread/1246208/page/393)

**Death penalties**
- OSRS: keep the 3 most valuable items (+1 with Protect Item; 0 when skulled); the rest go to a gravestone with 15
  minutes to reclaim (timer paused while logged out), tiered reclaim fees capped at 500k, then Death's Office (5% fee
  over 100k); Wilderness >20: unprotected items go to the killer. — [Items Kept on Death](https://oldschool.runescape.wiki/w/Items_Kept_on_Death)
- Albion Online: yellow zones = knockdown, no item loss, durability loss; red/black = full loot; on full death some
  carried items are destroyed and others lose durability. Exact percentages only from an unofficial doc (30% destroyed,
  20–40% durability). — [SteamDB patch note](https://steamdb.info/patchnotes/11757200),
  [Albion Free Market](https://albionfreemarket.com/articles/view/albion-online-guide-to-zones-and-flagging) (secondary)

### Inferences
- **Trade window spec for us** (server-authoritative, session-based like containers): both offers are server state;
  any change resets both acceptances; removal shows a persistent marker on the other side; two stages (offer →
  read-only review with full numbers, changed lines marked with icon + colour); cancel on distance/logout/combat if
  wanted; a "decline all trades" setting; the final swap is one SQL transaction (INV-07) with an idempotency key.
  Show an estimated value only once there is a market to base it on.
- **Mail**: arrives later than direct trade for cross-account transfers, supports C.O.D., expires back to sender;
  items in mail are SQL rows like everywhere else.
- **Bank**: OSRS features that matter early are tabs, search, placeholders, deposit-all with locked slots. The bank is
  just another container kind on the session system (opened at a bank block entity/NPC).
- **Loot**: for a cooperative cartoon MMO, **personal loot by default** (no ninja-looting, no loot drama, server simply
  writes rows to each player) with tradability among eligible group members for a window; group rolls can be an
  option later. Loot as ground items should be **owner-reserved** for a time then public.
- **Rarity**: a 5–6 tier palette (grey/white/green/blue/purple/orange is the genre convention) always paired with a
  frame shape or corner glyph and the tier name in the tooltip, colours re-mappable in settings.
- **Death**: a cartoon, PvE-first game should start mild: no item loss on PvE death, durability hit or a
  reclaimable grave; harsher rules only in opt-in zones. Decision for the owner (see Q7).

### Gaps
- Tooltip and comparison design (side-by-side compare, stat deltas) — no primary source fetched; Valheim tombstone
  numbers (wiki unreachable); current WoW loot rules in 2026; any measured data on scam rates before/after OSRS
  changes.

## Q5. Accessibility and readability: icons at small sizes, colour-blind rarity, controller, UI scale, tooltip density

### Takeaway
Concrete targets exist: PC text ≥ 18 px at 1080p (console 26 px), scalable to 200% **including icons/glyphs**; no
information by colour alone; locked/unavailable states need a symbol, not only grey; rarity colours configurable.
Icons must pass a silhouette test at real slot size.

### Cited Findings
- XAG 101 minimum default text: console 26 px at 1080p (52 px at 4K); PC/VR 18 px at 1080p (36 px at 4K); players
  can scale text to 200% without loss of content; icons/glyphs scale with text up to 200%; text inside icons meets the
  same minimum; at least one sans-serif option; ≤ 80 characters per line; line spacing ≥ 1.5. — [XAG 101](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/101)
- XAG 103: "Color alone should never be used to represent information"; colour-coded critical content also needs
  shape, pattern, icon or text; unavailable controls not only greyed (Sea of Thieves locked items: grey + chains + lock
  icon; Forza: "Not available" label). — [XAG 103](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/103)
- Game Accessibility Guidelines: use colour as back-up to text, symbol, pattern or shape. — [GAG](https://gameaccessibilityguidelines.com/ensure-no-essential-information-is-conveyed-by-a-fixed-colour-alone/)
- Celia Hodent (Epic, GDC talks): icons should be self-explanatory; Fortnite resource icons used as a clarity example;
  "minimum workload" counts both button presses and mental effort. — [Developing UX Practices at Epic Games](https://celiahodent.com/ux-practices-epic-games/)
- Icon readability (secondary): silhouette test (fill solid black, still distinguishable), check in grayscale/blur and at
  real in-game size, design the set together, avoid shared silhouettes. — [Game Developer](https://gamedeveloper.com/design/icon-design-rules-you-should-know),
  [madegooddesigns](https://madegooddesigns.com/?p=5494) (secondary). League of Legends' shop revamp made items look like
  colour squares that a colour-blind player could no longer tell apart by shape. — [Dot Esports](https://dotesports.com/?p=325370) (secondary)
- Controller: Bevy has opt-in automatic directional navigation (0.18, `AutoDirectionalNavigation`) and manual
  overrides. — [Bevy 0.18](https://bevy.org/news/bevy-0-18/), [example](https://bevy.org/examples/ui-user-interface/auto-directional-navigation);
  Terraria maps Auto Select to L3. — [Controls](https://terraria.wiki.gg/wiki/Controls)

### Inferences
- Slot size: with UI scale 1.0 at 1080p, a 48–64 px slot holds a readable 32–48 px icon and an 18 px stack count;
  counts need an outline or shadow (Fenyx example in XAG 101) since they sit over art.
- Our icons are renders of voxel models; low-poly voxel shapes already read well in silhouette, but a top-down 3/4
  render of a 1/32-grid model can blob at 32 px. Render icons from the same `.bbmodel` with a fixed icon camera and a
  thick toon outline, and review the whole set in grayscale at 32 px.
- Rarity = frame colour + frame shape/corner gem + tooltip label; rarity palette is a client setting (C5).
- Tooltip density: two levels (short: name, rarity, key stat; extended on a modifier key: full stats, comparison), so
  default tooltips stay under the 80-character lines and do not cover the grid.
- Controller support should be designed now even if shipped later: slot grids are uniform (no tetris) so directional
  navigation is trivial; every drag action has a click/button equivalent (pick up → move → place), which also helps
  motor-impaired players and touchpads.

### Gaps
- No primary research found on optimal slot/icon pixel sizes specifically; numbers above are inference from XAG text
  minima.

## Q6. Bevy 0.20 UI tooling (verified versions, December 2026)

### Takeaway
Native **bevy_ui + headless `bevy_ui_widgets` + `bevy_picking` drag events** cover a game inventory in 0.20: drag and
drop, directional/tab navigation, text input (0.19), em/rem sizing (0.20), `UiScale`. **bevy_egui 0.43.1** supports
Bevy 0.20 and is the right tool for dev/debug panels, not for the cartoon game UI. Of the third-party game-UI crates,
only **bevy_hui 0.8.0** and **bevy_flair 0.9.0** target Bevy 0.20 today; haalka, bevy_lunex and bevy_cobweb_ui lag;
sickle_ui is abandoned.

### Cited Findings
**Bevy core**
- Bevy 0.20 released 8 Oct 2026. UI items: Feathers (described as Bevy's "opinionated editor-centric UI toolkit") gains
  Color Input, List View/Scrollbar, Dropdown, Lazy Menu, `ThemeContext` + `SemanticToken` theming; headless `TabList`/
  `Tab`/`SelectedTab`; `FixedNode` (positioned relative to the viewport); `em`/`rem` units via `EmSize`/`RemSize`,
  default font size `rem(1)`; elliptical `CornerRadius`; `InlineBox`/`InlineImage` for images inline with text (item
  icons in tooltips/chat); BSN `Ready` event and **BSN syntax changes**. — [Bevy 0.20](https://bevy.org/news/bevy-0-20/);
  migration: `Node` now requires `EmSize`. — [Migration 0.19→0.20](https://bevy.org/learn/migration-guides/0-19-to-0-20/)
- Bevy 0.19 (19 Jun 2026): `EditableText` (IME, clipboard, selection, multiline; no placeholder/undo/password yet);
  text engine moved **from cosmic-text to parley**; `FontSource`, variable-font weight/width/style, `LetterSpacing`,
  `FontSize` in Rem/Vw/Vh; Feathers ported to BSN; `AccessibleLabel` for AccessKit. — [Bevy 0.19](https://bevy.org/news/bevy-0-19/)
- `bevy::ui_widgets` (0.20): `Button`, `Checkbox`, `Dialog`/`ModalDialog`, `ListBox`/`ListItem`, `MenuButton`/
  `MenuPopup`, `RadioGroup`, `ScrollArea`, `Scrollbar`, `Slider`, `Tab`/`TabList`, `TextInput`, a `popover` module for
  positioning popups and tooltips; they "have no inherent styling". — [docs.rs ui_widgets](https://docs.rs/bevy/0.20.0/bevy/ui_widgets/index.html)
- Picking drag events in 0.20: `PointerDragStart`, `PointerDrag`, `PointerDragEnd`, `PointerDragEnter`,
  `PointerDragOver`, `PointerDragDrop`, `PointerDragLeave`. — [docs.rs picking::events](https://docs.rs/bevy/0.20.0/bevy/picking/events/index.html);
  official examples "UI Drag and Drop" (swaps two nodes on drop) and "Picking / Drag and Drop". — [UI Drag and Drop](https://bevy.org/examples/ui-user-interface/ui-drag-and-drop/),
  [Picking DnD](https://bevy.org/examples/picking/dragdrop-picking/) (the 0.20 copies were not separately verified)
- `bevy::input_focus`: `directional_navigation` ("A manual navigation framework for moving between focusable elements
  based on directional input"), `tab_navigation`, `AutoFocus`, `InputDispatchPlugin` routing keyboard and gamepad
  button events to the focused entity. — [docs.rs input_focus](https://docs.rs/bevy/0.20.0/bevy/input_focus/index.html)
- `UiScale`: "A multiplier to fixed-sized UI values"; "will only affect fixed UI values like `Val::Px`".
  — [docs.rs UiScale](https://docs.rs/bevy/0.20.0/bevy/ui/struct.UiScale.html)

**Third-party crates (crates.io API, checked 2026-12-08)**
| Crate | Latest | Released | Bevy requirement | Status for us |
|---|---|---|---|---|
| bevy_egui | 0.43.1 | 2026-10-10 | `^0.20.0` (egui `^0.36`) | compatible — [versions](https://crates.io/api/v1/crates/bevy_egui/versions), [deps](https://crates.io/api/v1/crates/bevy_egui/0.43.1/dependencies) |
| bevy_hui | 0.8.0 | 2026-10-11 | `^0.20` | compatible — [versions](https://crates.io/api/v1/crates/bevy_hui/versions), [deps](https://crates.io/api/v1/crates/bevy_hui/0.8.0/dependencies) |
| bevy_flair | 0.9.0 | 2026-10-14 | `^0.20.0` | compatible (CSS-like styling) — [versions](https://crates.io/api/v1/crates/bevy_flair/versions), [deps](https://crates.io/api/v1/crates/bevy_flair/0.9.0/dependencies) |
| bevy_lunex | 0.7.0 | 2026-08-31 | `^0.19` | not yet 0.20 — [versions](https://crates.io/api/v1/crates/bevy_lunex/versions), [deps](https://crates.io/api/v1/crates/bevy_lunex/0.7.0/dependencies) |
| haalka | 0.7.1 | 2026-02-11 | `^0.18` | two versions behind — [versions](https://crates.io/api/v1/crates/haalka/versions), [deps](https://crates.io/api/v1/crates/haalka/0.7.1/dependencies) |
| bevy_cobweb_ui | 0.22.2 | 2026-01-14 | `^0.17` | three versions behind — [versions](https://crates.io/api/v1/crates/bevy_cobweb_ui/versions), [deps](https://crates.io/api/v1/crates/bevy_cobweb_ui/0.22.2/dependencies) |
| sickle_ui | 0.4.0 | 2024-10-03 | (old) | abandoned on crates.io — [versions](https://crates.io/api/v1/crates/sickle_ui/versions) |

### Inferences
- **Recommendation: native bevy_ui for all player-facing UI** (hotbar, inventory, containers, crafting, trade,
  tooltips). Reasons: zero new dependency (rung 1 of the dependency rule; AGENTS forbids crates lagging Bevy), every
  needed primitive exists in 0.20 (picking drag events, headless widgets, popover for tooltips, directional nav,
  `InlineImage`, em/rem, `UiScale`), and Bevy upgrades never wait on a third party (bevy_lunex/haalka/cobweb history
  shows 1–3 release lags).
- **bevy_egui 0.43 for dev tools only**, behind the client's `dev` feature (item spawner, inventory inspector);
  egui's immediate-mode look does not fit a cartoon UI and its input capture conflicts with game input.
- Avoid Feathers for the game UI: it is explicitly editor-centric. Useful for an in-game editor later.
- **Data-driven layouts**: block_entities.md wants container UIs declared by data (slot groups, positions, filters,
  progress bars). Write our own small RON → bevy_ui spawner for slot grids rather than adopting BSN files as the data
  format: BSN syntax changed in 0.20 and would leak engine churn into content packs. bevy_hui (HTML-like templates,
  Bevy 0.20) is the fallback if hand-built layouts become painful; bevy_flair could provide stylesheet theming later —
  both optional, neither needed for v1.
- **Cartoon theming** with native tools: 9-slice `ImageNode` frames (chunky rounded borders, drop shadow),
  `BoxShadow`, a rounded display font via `FontSource` plus a sans-serif fallback (XAG 101), outlined stack counts;
  `UiScale` covers `Val::Px` only, so size everything in `px` or `rem` and drive both `UiScale` and `RemSize` from the
  C5 UI-scale setting (inference from the UiScale doc note; verify `Val::Percent`/`Vw` behaviour in practice).
- **Drag and drop on a server-authoritative inventory**: the drag is purely visual; on `PointerDragDrop` the client
  sends one `SlotAction::Move{from,to,count}` intent with the session revision, shows a pending ghost, and snaps
  back if the server rejects (block_entities.md Q5). Click-to-pick-up/click-to-place must also exist (controller,
  accessibility).
- Item icons: render 3D models to textures at load time (Bevy render-to-image) or pre-bake PNGs in the content
  pipeline; pre-baking keeps the client cheap and lets packs ship hand-touched icons. Decision deferred to the item
  ADR.

### Gaps
- The 0.20 versions of the drag-and-drop examples and of `AutoDirectionalNavigation`'s module path were not opened;
  bevy_lunex's git main may already support 0.20 (only crates.io was checked); bevy_hui and bevy_flair maintenance
  depth (contributors, issue response) not assessed.

## Q7. Recommendations for our MMO and decisions for the project owner

### Takeaway
Ship a familiar Minecraft/Valheim-style **slot grid with the hotbar as its first row**, per-item stack caps in data,
unique-id tools with a broken state, list crafting at stations, OSRS/WoW-grade trade safeguards, personal loot, and
build it all in native bevy_ui. The main open choices are stack cap, weight, death penalty, crafting style and loot
model.

### Cited Findings
- (All supporting citations are in Q1–Q6; this section only combines them.)

### Inferences
**Recommended design (v1)**
1. **Inventory**: 9-slot hotbar + 3×9 main grid (36, same as Minecraft) + equipment slots + bag slots that add rows
   (Hytale/VS/Veloren pattern) as MMO progression. No weight in v1. No trash slot (MMO: deleting needs confirm).
2. **Stacks**: per-item `max_stack` in item RON; proposed defaults: building blocks and raw materials 99, tools/gear 1
   (unique `ItemId`, durability, possibly affixes), currency stored outside slots (wallet, like Terraria coin slots /
   OSRS stackable coins).
3. **Hotbar**: selection is a client→server intent (server must know the held item for reach, tool checks and what
   others see); 1–9 + scroll; middle-click "pick block" fetches the matching item from the inventory; hold-key
   auto-select tool (Terraria); tool modes on one key with a small radial (Vintage Story), modes declared in data.
4. **QoL intents from day one in the `SlotAction` enum**: Move, Split/Half, QuickMove (shift-click), GatherSame
   (double-click), Sort (skips locked), ToggleLock (favourite), QuickStackNearby (later), DropOne/DropStack.
5. **Mining feedback**: progress crack decal, per-material hit/break sounds, coloured particle bursts, tool swing
   animation hit-stop, wrong-tool hint; server validates break duration.
6. **Durability**: bar shown only when damaged, warning at ~10%, tool becomes broken (repairable) at 0, never deleted.
7. **Crafting**: list crafting at stations with search, filters, craftable-first, greyed + lock icon for unknown;
   unlock on first pickup of all ingredients; Shift = ×10 batch; craft-from-nearby-containers later.
8. **Trading**: session-based trade window; changes reset acceptance; removal markers; second read-only review screen
   with full numbers; cancel on distance; "block trade requests" setting; one SQL transaction.
9. **Loot**: personal, owner-reserved ground drops; rarity = colour + frame shape + label, palette configurable.
10. **Death**: no item loss in PvE v1; durability loss or a timed grave if a penalty is wanted.
11. **UI tech**: native bevy_ui + bevy_ui_widgets + picking; bevy_egui 0.43.1 dev-only; our own RON slot-layout
    spawner; text ≥ 18 px at 1080p, UI scale 75–200%, icons scale with text.

**Decisions for the owner (with trade-offs)**
| # | Decision | Option A | Option B | Notes |
|---|---|---|---|---|
| D1 | Capacity limit | Slots only (recommended) | Slots + weight (Valheim) | Weight = hauling gameplay and economic pacing, but a second limit to read and more UI. |
| D2 | Default stack cap | 99 (readable 2 digits, MMO economy pressure, OSRS-like bank trips) | 999 (builder-friendly, Stardew/old Terraria) | Terraria went to 9999 after players asked for less friction; MMO economies like more pressure. Per-item override in data either way. |
| D3 | Crafting style | List at stations + recipe book (recommended) | Minecraft grid + recipe book | Grid = discovery puzzle and Minecraft familiarity, but a virtual container session, more protocol, more dupe surface. |
| D4 | Recipe knowledge | Unlock by touching ingredients (Valheim) | Explicit unlocks (books, trainers, skill levels) | MMO progression usually wants B for some recipes; both can coexist. |
| D5 | Death penalty | None/durability (cozy) | Grave with timer (OSRS) | Full loot (Albion) contradicts a cartoon PvE identity; reserve for opt-in zones. |
| D6 | Loot model | Personal (recommended) | Group/need-greed | WoW swung both ways; personal avoids drama and is simplest server-side. |
| D7 | Tools at 0 durability | Broken, repairable (recommended) | Destroyed (Minecraft) | Destroying traded MMO items causes support issues and feels bad. |
| D8 | Tool tiers | Speed + harvest gate (Minecraft) | Harvest gate only, speed from skill | Interacts with any future skill system. |
| D9 | Icons | Pre-baked PNGs from `.bbmodel` in content pipeline | Runtime render-to-texture | Pre-baked = cheap client, editable; runtime = always in sync. |
| D10 | Third-party UI crate | None (native) | bevy_hui templates / bevy_flair CSS | Adds an upgrade dependency on each Bevy bump. |

### Gaps
- These are design inferences; none has been playtested. Several sourced numbers are secondary (Valheim, Hytale,
  Albion, Stardew) and should be re-checked if a decision hinges on them.
