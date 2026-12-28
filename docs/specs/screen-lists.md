# Lists that the server fills, row by row (UI-09)

**Proposed on 2026-12-28, waiting for the owner's decisions** (at the end). Nothing is written yet. After `docs/specs/screen-inputs.md` (UI-08) and
`docs/specs/ui-long-lists.md`. It follows section 8 of `docs/design/ui/MOSSHOLM_UI_EXTENSIONS.md`, and leaves out part of it: section 6 says
what, and why.

## Why

A mod's screen has 64 values and 256 slots at most, each with a name of its own. A market of 200 offers does not fit, nor does a list of quests whose
length changes. And what many players look at is told player by player, by the script: the review of UI-08 found that a stall with eleven
players at it asked for more commands than one event may.

## What there is, and what follows

- Menus have `List`, whose children are drawn once for each item, and past 32 rows build only what is in sight (`ui::long`). It was written for more than Solo:
  a menu gives keys, then an item on request. **A screen can be its second user.**
- `UiChannel` is reliable and ordered. A message is never lost, nor read before the one sent before it: a client's copy cannot miss a change.
- An input has a kind, and `on_entered`, `input` and `confirms` do not depend on which (UI-08). **Choosing a row is one more kind of input**, not another
  mechanism.
- One event asks 64 commands at most, and a value a script gives holds 16 KiB.

## 1. What a pack writes

The definition:

    (
        lists: [(
            name: "offers",
            columns: [
                (name: "ware", kind: Item),
                (name: "price", kind: Number(min: 0, max: 9999)),
                (name: "left", kind: Number(min: 0, max: 9999)),
            ],
            reasons: ["sold_out"],
        )],
        inputs: [(name: "offer", kind: Row(of: "offers"))],
        actions: ["buy"],
        confirms: [(action: "buy", of: ["offer"])],
    )

- `columns` have the kinds of `values`: number, yes or no, text, item. A row gives them all.
- `Row(of: ..)`: one row of that list, or none, which is what it starts on.

The look: elements that menus have, allowed from now on in a screen.

    (kind: Scroll, layout: (height: Px(120)), children: [
        (kind: List(of: "offers"), children: [
            (kind: Button(on_click: [Do("choose")]), children: [
                (kind: Icon(of: "ware"), layout: (width: Px(16), height: Px(16))),
                (kind: Text(value: "price")),
                (kind: Text(value: "why"), visible_if: "refused"),
            ]),
        ]),
    ])
    (kind: Text(text: "examples.screen.market.none"), visible_if: "offers.empty"),

- In a row: the columns as values, its flags as conditions, and `chosen`, `other`, `allowed`, `refused`, `why` as in a choice of UI-08.
- Beside it: `offers.loading`, `offers.empty`, and, with a search, `offers.no_match`. Exactly one of these or none holds.
- `Icon(of: ..)` is new: the column it shows. An item's name is a text the client makes, in the player's language: `Text(value: "ware.name")`.
- A search and an order, both optional: `TextField(of: "offers.search")` and `Cycler(of: "offers.order")`, over the columns the definition lists in `search` and
  `orders`. Both stay on the client: nothing is sent.

## 2. A list is shared, and shown to who opens it

A script fills a **source**, by a name of its own, then shows it to players. New module `lists`:

| | |
|---|---|
| `lists.create(source, screen, list)` | An empty source, with the columns of that list. One of that name is emptied |
| `lists.set(source, rows)` | Adds rows, or replaces those of the same `id`: `{ id = "bread", ware = .., price = 3, left = 10 }`. With `refused = "sold_out"`, nobody can choose it |
| `lists.remove(source, ids)` | |
| `lists.drop(source)` | The source goes. Screens that show it are left with an empty list |
| `screens.show_list(player, screen, list, source)` | What that player's open screen shows, until it is closed or shown another |

- **One change is one command, however many look**: the server tells each player who has the list open, in the same tick.
- What is one player's own (its quests) is a source named after it, `"quests/" .. player`. No second mechanism.
- A source is not saved: a script fills it as it loads, from its `storage`. A reload of the scripts drops those of each script.
- A source belongs to its pack; no other fills it nor shows it.
- Rows stand in the order they were first given. Another order is the look's, by a column.
- `on_entered` tells the row's `id`, as `input` does, which gives nothing while none is chosen.

## 3. A row chosen, then confirmed

- **A row is its `id`, never its place.** The server gives each a number of its own, never used again while the source lives: a choice that arrives late finds its
  row or none. It is never another that took its place.
- A `confirms` of a `Row` commits to **the row as it reads**: any change of its columns ends the offer and makes another, with the half second of UI-08. No script has to set a price again.
- Removed, or refused, the row is chosen no more or can no longer be confirmed: the offer ends **in the tick of the change**, before any press is judged.
- With a value in `of` too (a price for five), the script sets it as today.
- Two players and one last unit: the first press sells; the script sets `left` to 0 and `refused`; the second press is for an offer that is gone.

## 4. How it travels

- As a screen shows a source, its rows are sent whole, a few messages a tick, the first rows first: the list can be read at once and grows. 5,000 rows of about 40 bytes
  are 200 KB: less than many a view of the land.
- Then only what changes: **a row changed several times in a tick is sent once**, and one not sent yet is not sent twice.
- The server keeps, for each player, how far it has sent and which rows changed since: never a queue of messages, so a slow client costs no more than a mark for each row.
- Messages, appended: `UiToClient::ListShown { session, list, rows }` (how many are coming), `ListRows { session, list, rows }`, `ListGone { session, list, rows }`.
  `InputValue::Row(Option<u32>)`. A new protocol version and content hash version; the inputs of UI-08 and packs without a list stay as they are.

## 5. Bounds

| | |
|---|---|
| Lists in a screen; columns of one | 4; 8 |
| Rows of a source | 5,000 |
| A row on the wire; a text column | 256 bytes; 64 bytes |
| Sources and bytes of a pack | 1,024; 8 MiB |
| Sent to one player | 4 messages of 1,200 bytes a tick |

To be measured before they are final. Past one, the command is refused and the script told; nothing is cut in silence.

## 6. What the plan has that is left out

- **Revisions, patches with a base, refresh after a gap**: the channel is ordered and loses nothing. A gap cannot be, short of a fault, for which the client leaves
  as for any message that makes no sense. Steps 3 and 4 of the plan's trace become: nothing late can arrive, shown by a test that closes, opens and changes the source in one tick.
- **Pages and queries answered by the server**: with the whole list there, a search answers in the frame, finds an item by its name in the
  player's own language, which the server does not know, and no answer can come late. The price: 5,000 rows at most. A world's market of 100,000 sales would need pages: they can be
  added to a list later, without changing what is here.

## 7. Failure modes, each a test first

- **Content**: caps, a column twice, a `Row` of an unknown list, a look that draws a list twice or none, an old definition whose bytes do not move.
- **Hostile client**: a row of another source, one removed, a number never given, a choice while the list is still coming, a flood.
- **Identity**: a row removed and one added in its place, in the same tick as a press; the row of the focus gone; the order changed under a mouse button held down: nothing is chosen but what was pointed at.
- **Scripts**: a source filled in ten commands; a row of a wrong kind (nothing of that command is made); reload with 16 players looking; a source dropped while it is shown.
- **Traffic**: 0, 1, 32, 33, 1,000 and 5,000 rows; one price changed sends one row; a slow client with every row changed at each tick keeps a bounded memory.
- **Client**: rows in sight only, the same number of nodes for 1,000 and 5,000; keyboard from the first to the last; a price that changes builds one row again, and moves neither the scroll nor the focus.

## 8. Steps

1. `ui::long` and `List` given to a second user, on a test screen; Solo as it is.
2. Definition, look, snapshot.
3. Sources on the server, messages, choice and offer of a row; review by the `reviewer` agent.
4. Client.
5. Script API (`cargo xtask script-api`, `script-guest`).
6. Search and orders in a screen.
7. A market in `content/examples`: 40 offers, two looks (rows, then a grid of pictures), two players and the last unit; then the measures.

Not here: a button that acts on its row without choosing it, rows a player changes or moves, lists over the game (UI-10).

## Decisions for the owner

1. **Shared sources** (section 2). *Recommended:* yes. Else each player's rows are set apart: simpler to explain, but a sale is told by the script to each player who looks, which is
   what broke the stall.
2. **The whole list on the client, 5,000 rows at most, no pages** (section 6). *Recommended:* yes. Else pages and queries at once: no limit, but a search that waits for the server, does not know the
   player's language, and answers that can cross.
3. **Choosing a row is an input** (section 3), with the offers of UI-08. *Recommended:* yes. Else buttons in each row that act at once: one click less, but a second way to buy, with its own guards.
4. **`confirms` covers the whole row**: a change of any column ends the offer. *Recommended:* yes. Else the columns that count are listed: fewer pauses when only the stock moves,
   but a pack that forgets one sells at a price nobody read.
5. **Sources are not saved.** *Recommended:* yes, the script has its `storage`. Else the engine saves them, and two copies of a stock may disagree after a crash.
