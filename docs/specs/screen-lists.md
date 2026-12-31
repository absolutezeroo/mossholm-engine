# Lists that the server fills, row by row (UI-09)

**The owner accepted the five recommendations on 2026-12-28** (at the end), with precisions that are written in below: lists for everyone, for one player or for a set of
them; budgets in bytes; only changed rows sent after the loading, grouped by tick; numbers that protect from old references, a row removed and made again included; a clean start
after a loading cut short; performance measured with 5,000 rows and 100 then 500 players; and no pages, but room for them. After `docs/specs/screen-inputs.md`
(UI-08) and `docs/specs/ui-long-lists.md`. It follows section 8 of `docs/design/ui/MOSSHOLM_UI_EXTENSIONS.md`, and leaves out part of it: section 6 says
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

- `columns` have the kinds of `values`: number, yes or no, text, item. A row gives them all. None is called as something a row has besides (`why`, `chosen`...).
- `reasons` are worded by the texts `<pack>.screen.<screen>.<list>.<reason>`.
- One input at most is a row of each list: a row then shows whether it is the one chosen.
- `Row(of: ..)`: one row of that list, or none, which is what it starts on.

The look: elements that menus have, allowed from now on in a screen.

    (kind: Scroll, layout: (height: Px(120)), children: [
        (kind: List(of: "offers"), layout: (gap: 2), children: [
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
- **As written in step 4.** A `List` goes in a `Scroll`, which has a `height` or `grow: true`; its rows are one under the other without a `direction`, and with
  `direction: Row` side by side on as many lines as it takes, all of them built: for some tens of rows. A row has `Panel`, `Text`, `Image`, `Icon` and
  `Button`, whose `fill` and conditions may name a column; no `name`, for there are as many as rows. Its button does `choose`, and shows or hides what is beside
  the list; an action is asked for beside it. Nothing holds while no script has shown anything in the list. How many of an item a column has is not shown.
- A search and an order, both optional: `TextField(of: "offers.search")` and `Cycler(of: "offers.order")`, over the columns the definition lists in `search` and
  `orders`. Both stay on the client: nothing is sent.
- **As written in step 6.** `search: ["ware", "seller"]` names columns that are texts or items, an item being searched by its name in the player's language;
  `orders: ["price", "ware"]` names columns of any kind: numbers from the least, words as a reader has them, flags that are true first. The order the rows were given in
  comes before those, and rows that are equal keep it. The words of the orders are the texts `<pack>.screen.<screen>.<list>.order.<column>`, and `...order.given`.
  - The look may draw each once, or not at all: the search is a `TextField`, the order a `Cycler`, a `Dropdown` or a `Radio`. Buttons may do `offers.clear`, which can be pressed while something is typed, and
    `offers.reverse`. `offers.searching`, `offers.no_match` and `offers.reversed` are conditions, `offers.found` a value ("3 of 100").
  - The keys are those of Solo: Ctrl+F to the field, Enter or Down from it to the first row found, Escape empties it before it closes the screen.
  - A row filtered out stays chosen, and its offer stands: the look shows beside the list what is about to be bought. What is typed and chosen goes with the screen.

## 2. A list is shared, and shown to who may see it

A script fills a **source**, by a name of its own, then shows it to players. New module `lists`:

| | |
|---|---|
| `lists.create(source, screen, list, players)` | An empty source, with the columns of that list. Without `players` it is for everyone; with them, for those alone. One of that name is dropped first |
| `lists.allow(source, player)`, `lists.forbid(source, player)` | One more, one less, of a source that is not for everyone |
| `lists.set(source, rows)` | Adds rows, or replaces those of the same `id`: `{ { id = "bread", ware = .., price = 3, left = 10 } }`. With `refused = "sold_out"`, nobody can choose it; `false` is as nothing, for `left == 0 and "sold_out"` |
| `lists.remove(source, ids)` | |
| `lists.drop(source)` | The source goes. Screens that show it are left with an empty list |
| `screens.show_list(player, screen, list, source)` | What that player's open screen shows, until it is closed or shown another |

- **Three uses, one mechanism**: for everyone (a market), for one player (`players = { player }`: its quests), for a set (a guild, a party).
- **The server holds who may see a source**, and checks it when it is shown and when a row is chosen. A script that shows it to another by mistake is refused. One who
  is forbidden while looking has, in that tick, an empty list, no row chosen and no offer. Nothing of a source goes to a client before it is shown to it.
- **One change is one command, however many look**: the server tells each player who has the list open, in the same tick.
- A source is not saved: a script fills it from its `storage`, in a handler, for none runs as the scripts load: the first time it is to be shown, which a variable of the script tells. A reload of the
  scripts drops those of each script, the players it allowed go with it, and so does the variable: who had a list open sees it empty until the screen is opened again.
- A source belongs to its pack; no other fills it nor shows it.
- Rows stand in the order they were first given. Another order is the look's, by a column.
- `on_entered` tells the row's `id`, as `input` and the `inputs` of `on_pressed` do: nothing while none is chosen. `screens.set_input` chooses one by its `id`, and none with `nil`.
- A row gives every column, but an item left out: nothing is shown there. A name that is no column is refused, for it is a mistake.

## 3. A row chosen, then confirmed

**What stands for a row** is its `id` for scripts, and for the wire a number that the server gives it as it is made:

- never used again while the server runs, **by any source**: a row removed and made again with the same `id` has another, and so has the same row of a source dropped and
  filled again. A choice that arrives late finds its own row or nothing, whatever list the screen shows by then;
- kept when the row is replaced by `lists.set`: it is the same row, changed;
- in the order the rows were first given, which is that of the list.

**What UI-08 gives is enough for the confirmation**, and is used as it is: an offer has a number too, taken once, and ended by any change of what it stands for. It is not enough for
the choice, which carries no offer: hence the row's number.

- A `confirms` of a `Row` commits to **the row as it reads**: any change of its columns ends the offer and makes another, with the half second of UI-08. No script has to set a price again.
- Removed, refused, or no longer to be seen, the row can be confirmed no more: the offer ends **in the tick of the change**, before any press is judged.
- With a value in `of` too (a price for five), the script sets it as today.
- An offer is made only of a row **that player's client was sent as it now is**: one still on its way has none.
- Two players and one last unit: the first press sells; the script sets `left` to 0 and `refused`; the second press is for an offer that is gone. **When both presses come in the same tick**, both
  offers stood as they were judged: the script is told of both, one after the other, and looks at its own stock before it sells, as for any action.
- A row that goes (removed, forbidden, its source dropped, another shown) leaves none chosen, and the client is told so. A row refused stays chosen, as an option does, without an offer.

## 4. How it travels

**Each change of a source has a number, and each player who looks goes over the source in passes.** A pass takes the rows in their order and sends those changed since the pass before
began. The loading is the first pass: everything is new to it.

- Rows are sent a few messages a tick, the first ones first: the list can be read at once and grows.
- **After the loading only what changed goes**: a row changed several times in a tick is sent once, as it is at the end of it. One changed during a long pass may be sent twice, never as it was before.
- **A pass always ends**, for it follows the rows and not the changes: when more changes at each tick than can be sent, every row is still told in its turn. Going by the last changes would send the
  first rows again and again, and the last never.
- A removed row leaves its number, told once to those who may have it. The last 1,000 are kept, or as many as the source has rows if that is more: a player who was that late starts again from nothing.
- **A row is encoded once, as it is set**, and those bytes go to all who look.
- A player costs a few numbers, not a queue: a slow client costs no more than another. Nothing changed is one comparison a player.
- What is sent is bounded for each player and **for the whole server**, for 500 loadings at once would be 70 MB a second. Three quarters are for changes, the rest and what they leave for loadings; both are
  given in turn, so that nobody waits for all the others.

**A loading cut short leaves nothing behind.** What was sent goes with the screen, whatever closed it (the player, a script, a death, the link lost, the source dropped). Opened again, the list starts from
nothing with a new session, and the client throws away what it held as the first message comes. Rows still on their way from the session before are known by its number. The client keeps nothing
from one opening to the next, and asks for nothing: there is no timeout to choose and no state "half loaded" to repair.

Messages, appended; a new protocol version and content hash version. The inputs of UI-08 and packs without a list stay as they are.

- `UiToClient::ListShown { session, list, extent }`: starts from nothing. `extent` is `Whole`, the one there is today.
- `ListRows { session, list, loaded, rows }`: each row with its number, why it is refused, and its columns. `loaded` once the first pass has ended. The rows go as bytes, for they are encoded once.
- `ListGone { session, list, rows }`.
- `InputValue::Row(Option<..>)`: the number of a row, or none.

## 5. Bounds

| | |
|---|---|
| Lists in a screen; columns of one | 4; 8 |
| Rows of a source; of all those of a pack | 5,000; 100,000, for the smallest row takes some hundred bytes of the server's memory |
| A row on the wire; a text column; its `id` | 256 bytes; 64 characters; 64 bytes |
| Rows in one command; in all that one event asks | 16 KiB as the script writes them, about 150; 64 KiB (`script_answer_kib`) |
| Bytes of a source; of all those of a pack | 1 MiB; 8 MiB |
| Rows a pack sets and removes in a tick | 1,000 |
| Sources of a pack; players a source is for, if not everyone | 1,024; 1,024 |
| Sent to one player, in a tick, for all the lists of its screen | 4,800 bytes, about 4 messages |
| Sent by the server for all lists, in a tick | 256 KiB |

The last two are settings of `server.ron` (INV-22), `screen_list_bytes_per_player` and `screen_list_bytes_per_tick`; what is sent is also taken from what each link may be sent, as its chunks are. The rows
do not wait for the chunks: they take half of what a tick gives a link at most, and stop only when a slow link has too much on its way. The others are of the format: a script can count on them. Past one, the command is refused whole and the script told; nothing is
cut in silence. What does not fit in a command or an event is an error of the script, which loses that event (ADR 0104), as for all it asks. A source of more than some hundred rows is thus filled in several events, with a timer; the first ones can
be shown meanwhile.

## 6. What the plan has that is left out, and the room kept for it

- **Revisions, patches with a base, refresh after a gap**: the channel is ordered and loses nothing. A gap cannot be, short of a fault, for which the client leaves
  as for any message that makes no sense. Steps 3 and 4 of the plan's trace become: nothing late can arrive, shown by a test that closes, opens and changes the source in one tick.
- **Pages and queries answered by the server**: with the whole list there, a search answers in the frame, finds an item by its name in the
  player's own language, which the server does not know, and no answer can come late.

**Pages can come later without breaking what is here:**

- a list is said `Whole` on the wire; a page is another `extent`, appended. A definition without `pages` stays whole;
- the order is said by the rows' numbers, never counted from what has arrived; `loaded` is said too. A client that holds a part of a list needs nothing else;
- a row is chosen by its number, not by its place: choosing one that is not on the page is already possible;
- scripts fill a source and never say what is sent of it: `lists.*` does not change, nor do the scripts there are;
- the conditions of a look (`offers.loading`, `offers.empty`, `offers.no_match`) say what the player sees, not how much of the list is there.

## 7. Failure modes, each a test first

- **Content**: caps, a column twice, a `Row` of an unknown list, a look that draws a list twice or none, an old definition whose bytes do not move.
- **Hostile client**: a row of another source, one removed, a number never given, a choice while the list is still coming, a flood.
- **Who may see**: a list shown to one it is not for; a player forbidden while looking, with a row chosen and an offer, in the tick of its press; no byte of a private source to another client.
- **Loading cut short**: closed after the first message, opened again in the same tick; the source dropped or the scripts read again half way; another source shown in the same screen; the link lost and the player back.
- **Identity**: a row removed and made again with the same `id`, before a late choice and before a late press; a row removed and one added in its place, in the same tick as a press; the row of the focus gone; the order changed under a mouse button held down: nothing is chosen but what was pointed at.
- **Scripts**: a source filled in ten commands; a row of a wrong kind (nothing of that command is made); reload with 16 players looking; a source dropped while it is shown.
- **Traffic**: 0, 1, 32, 33, 1,000 and 5,000 rows; one price changed sends one row; every row changed at each tick keeps a bounded memory and lets the loadings end; 500 loadings at once stay within the server's budget and all end.
- **Client**: rows in sight only, the same number of nodes for 1,000 and 5,000; keyboard from the first to the last; a price that changes is written in its row, which is not built again, and moves neither the scroll nor the focus.

## 8. Performance, and when it is done

- **By count, in the ordinary tests**: rows encoded, messages and bytes sent for 1, 100 and 500 players who look; nodes built on the client for 1,000 and 5,000 rows.
- **By time, by hand**, the machine idle
  (`cargo test -p game_server --profile profiling --lib measure_the_lists -- --ignored --nocapture`): a measure of the server's part, 5,000 rows, **100 then 500 players**, with 0, 1, 50 and 1,000 rows changed in one tick, a loading of all at once, and
  500 presses in the tick of a change. The players are in memory: 500 real links need a load test of their own, and the cap on players stays as it is (INV-30).
- Aimed at: under 1 ms of the tick with 500 players and 50 rows changed, nothing at all when nothing changes; 4 ms at most in the worst of the cases above. On the client, the targets of
  `ui-long-lists.md`. What is measured is written here, reached or not.

### Measured: the server's part (step 1, 2026-12-28, owner's machine, `profiling`)

Microseconds of a tick, the rows set included, 5,000 rows in the list: median, 95th in a hundred, longest.

| In a tick | 100 players | 500 players |
|---|---|---|
| All loading at once | 54, 74, 83 | 140, 151, 185 |
| Nothing changed | 8, 8, 11 | 31, 33, 42 |
| 1 row changed | 13, 16, 24 | 66, 76, 96 |
| 50 rows changed | 130, 265, 541 | 286, 431, 667 |
| 5,000 rows changed | 2,624, 6,166, 8,678 | 2,751, 5,498, 8,781 |

- **50 rows for 500 players is under 1 ms, as aimed at.** Only 5,000 rows changed at every tick is past the 4 ms, as much for 100 players as for 500: the cost is that of setting the rows, not of telling
  them. Hence the 1,000 rows a pack changes in a tick (section 5), added after this measure and still to be measured.
- **50 rows changed at every tick for 500 players is more than the 256 KiB**: each player is then told about 9 rows a tick, and a change takes about 0.2 s to come. Nobody buys at an old price meanwhile, for
  an offer needs the row told as it is (section 3).
- **500 loadings of 5,000 rows at once take about 13 s in all**, the first rows about 0.3 s; 100 take about 3 s. Computed from the budget, not measured.

### Measured: both parts, once written (step 7, 2026-12-30, owner's machine, `profiling`)

The server's part again, with the 1,000 rows a pack changes in a tick at most; same columns.

| In a tick | 100 players | 500 players |
|---|---|---|
| All loading at once | 53, 55, 70 | 142, 147, 209 |
| Nothing changed | 6, 6, 11 | 30, 32, 39 |
| 1 row changed | 13, 13, 28 | 66, 68, 88 |
| 50 rows changed | 128, 136, 160 | 293, 304, 336 |
| 1,000 rows changed | 582, 1,214, 1,583 | 685, 1,077, 1,691 |

- **Every target is reached**: 0.3 ms with 500 players and 50 rows changed (1 ms aimed at), 1.7 ms in the worst case (4 ms).
- Nothing changed is not nothing at all: 30 microseconds for 500 players, the comparison made for each.

The client's part: what a frame spends to search 5,000 rows and put them in order, in microseconds
(`cargo test -p game_client --profile profiling --lib measure_the_arranging -- --ignored --nocapture`).

| In a frame | median, 95th, longest |
|---|---|
| Arranged for the first time, by a number | 1,864, 2,149, 2,310 |
| Put in order by a number | 482, 720, 1,795 |
| By the name of an item | 538, 788, 876 |
| By a text | 3,483, 5,554, 6,529 |
| A search that finds all, the list by a text | 2,892, 3,614, 4,249 |
| A search that finds few | 209, 215, 251 |
| 40 rows changed, by a text | 2,800, 2,991, 3,734 |
| 40 more rows, by a text, from none to all | 1,707, 3,904, 4,125 |

- **What a player does stays far under the 16.7 ms** of `ui-long-lists.md`: 6.5 ms at the longest.
- **What comes back tick after tick is under the 4 ms, at the 95th**, but takes most of them: a list of 5,000 rows put in order by a text costs about 3 ms in each frame that is told of a change, 30 times
  a second at most, and none in the others. Accepted: it takes the longest list there may be, in its slowest order, changing without end. Were it too much one day, the rows changed alone could be put back
  in their places.
- Not in these numbers: the frame that then draws the rows in sight, which `ui-long-lists.md` measures for the menus.

## 9. Steps

All seven are written, measured, and tested by the CI (2026-12-30). What each is in the code:

- on the server, `screens/lists.rs` (1), `screens/shown.rs` and `screens/inputs.rs` (3), `scripts/lists.rs` (5);
- on the client, `ui/long/kept.rs`, `screens/rows.rs` and `screens/lists.rs` (4), `screens/rows/arranged.rs` (6). F3+U shows a screen with 40 rows made up in each of its lists;
- `examples:market` and `examples:gallery` (7): one script, `scripts/market.luau`, its scenario `tests/market.ron`, which `cargo xtask mod-test examples` plays without looking at the columns, and two tests
  with two clients in `tests/connection/stall.rs`.

Left: the owner's check of the market in the game (`OWNER_CHECKS.md`, 15c).

1. Sources on the server, without network nor script: rows, numbers, passes, budgets, who may see, and their measure. First, for it changes no format.
2. Definition, and the kind `Row` of an input: content, checks, snapshot.
3. Messages, choice and offer of a row; review by the `reviewer` agent.
4. `ui::long` and `List` in a screen; the client.
5. Script API (`cargo xtask script-api`, `script-guest`).
6. Search and orders in a screen.
7. A market in `content/examples`: 40 offers, two looks (rows, then a grid of pictures), two players and the last unit, a list for one player and one for a set; then the measures.

Not here: a button that acts on its row without choosing it, rows a player changes or moves, lists over the game (UI-10).

## Decisions of the owner

All five as recommended.

1. **Shared sources** (section 2). *Recommended:* yes. Else each player's rows are set apart: simpler to explain, but a sale is told by the script to each player who looks, which is
   what broke the stall.
2. **The whole list on the client, 5,000 rows at most, no pages** (section 6). *Recommended:* yes. Else pages and queries at once: no limit, but a search that waits for the server, does not know the
   player's language, and answers that can cross.
3. **Choosing a row is an input** (section 3), with the offers of UI-08. *Recommended:* yes. Else buttons in each row that act at once: one click less, but a second way to buy, with its own guards.
4. **`confirms` covers the whole row**: a change of any column ends the offer. *Recommended:* yes. Else the columns that count are listed: fewer pauses when only the stock moves,
   but a pack that forgets one sells at a price nobody read.
5. **Sources are not saved.** *Recommended:* yes, the script has its `storage`. Else the engine saves them, and two copies of a stock may disagree after a crash.
