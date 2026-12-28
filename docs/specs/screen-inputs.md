# Screens that take a choice from the player (UI-08)

**The owner accepted the five recommendations on 2026-12-28** (at the end), with these points: the confirmation is generic, of shops or of
anything else; options are refused one by one, each with a reason in the player's language; looks can draw every state; the ticket stall's exchange is
one transaction; `on_entered` leaves room for the kinds to come, none written now; the server decides everything, and old packs load as they were.
Section 8 of
`docs/design/ui/MOSSHOLM_UI_EXTENSIONS.md` is the plan this follows. It amends ADR 0071, whose values go from the server to the client only.

## Why

A screen that a mod opens has slots and buttons. It cannot ask "how many?": a pack makes one action for each answer (`buy_1`, `buy_5`,
`buy_10`), and nothing ties the price the player reads to what the server does when the button is pressed. Two quick clicks on "Buy" are two
sales.

## What there is, and what follows

- The definition (`screens/<name>.ron`) lists slots, values and actions, and is hashed; the look is free and is not. **An input goes in the
  definition**, how it is drawn in the look.
- `Radio` and `Dropdown` exist in menus, with their keyboard, their popup and their drawing by packs. The loader refuses them in a server's
  screen today, as it does the other widgets of menus: no pack can hold one that is silently ignored.
- What a client asks of a screen is queued with the inventory's requests, in the order asked, at one rate (a burst of 20, then ten a second),
  and **what goes past the rate is dropped without an answer**. An input that waits for an answer must always get one.
- `transactions` already makes an exchange whole or not at all (`content/examples/scripts/shop.luau`: coins for a ticket).
- A client and a server of different protocol versions refuse each other cleanly at the handshake. The content hash starts with a version
  byte: each change of its layout moves every hash, on purpose and in sight. An existing definition stays valid as it is written.

## 1. What a pack writes

The definition:

    (
        values: [(name: "price", kind: Number(min: 0, max: 9999))],
        inputs: [(
            name: "quantity",
            kind: Choice(options: ["one", "five", "ten"], start: "one"),
            reasons: ["sold_out"],
        )],
        actions: ["buy"],
        confirms: [(action: "buy", of: ["quantity", "price"])],
    )

- `inputs`: 16 at most. A `Choice` has 2 to 32 options, each a key of 1 to 32 of `[a-z0-9_]`, once. `start` is the one made at the opening, the
  first if left out. Names are not shared with `values`.
- `reasons`: why a script may refuse an option, 16 keys at most, none of them an option's. A reason is a name, never a sentence: each client words it.
- `confirms`: an action that commits the player to what it reads (section 3): values, inputs or both, at least one. Nothing in it is of a trade: to claim a
  place, to give up something for good, to start what cannot be stopped. Left out, an action is as today.

One look, then another, for the same definition:

    (kind: Radio(of: "quantity"), layout: (direction: Row, gap: 8)),
    (kind: Dropdown(of: "quantity"), layout: (width: Px(120))),

- Both may say how they are drawn, as in menus, or take the drawing of the `menus` looks.
- The words of an option are the text `<pack>.screen.<screen>.quantity.five` of the language files, those of a reason
  `<pack>.screen.<screen>.quantity.sold_out`.
- A look draws each input once: one that leaves an input out, draws it twice or names an unknown one is a load error.

What a look may show, in `visible_if` and `enabled_if`, beside the flags of the definition:

| Name | Holds while |
|---|---|
| `quantity.waiting` | The player's last choice is not answered yet |
| `quantity.refused` | The last one was refused, until another is made |
| `buy.due` | What it commits to is not known yet: a price is being worked out, or a choice made is refused by now |
| `buy.ready` | It can be pressed |
| `buy.changed` | It cannot for half a second: what it commits to changed without the player |
| `buy.sent` | Pressed, and not answered yet |

- One of the four of an action holds at any time, and the engine disables its button in all but `ready`: a look that shows none of them works.
- A `Text` shows `quantity.choice`, the words of the choice made (to repeat it beside the button), and `quantity.why`, why the last one was refused.
- In what draws an option: `chosen` or `other`, as in menus, and `allowed` or `refused`, with the value `why`. A refused option's button is disabled.
- These names have a dot, which no name of a definition has: no pack's flag is hidden by them.

## 2. A choice, from the click to the script

1. Opening the list, going through it and Escape stay on the client. **Making a choice sends one message.** What the server or a script sets
   sends none.
2. The choice shows at once, and waits. One is under way per input: another made meanwhile replaces it on the screen, and only the last is
   sent, once the first is answered.
3. The server checks the session, the input, the option, that the option is allowed now, that the player is alive, and the rate. It then holds
   the choice itself: **a script is told of what is already accepted**, and a script that fails leaves nothing waiting.
4. Each request gets an answer with the choice the server holds: accepted, or refused and why (`NotAllowed`, `TooFast`, `Dead`). A refused choice
   goes back to that one, unless the player has made another since. A closed session is not answered.
5. A session's inputs go with it. Opened again, a screen starts from `start`.

For scripts, in `screens`:

| | |
|---|---|
| `on_entered { player, screen, name, value }` | An input was given a new value by the player. A choice's value is its key, a text |
| `input(player, screen, input)` | What the server holds; nothing if that screen is not open |
| `set_input(player, screen, input, value)` | Sets it, without `on_entered` |
| `refuse_option(player, screen, input, option, reason)` | It cannot be made, for one of the `reasons`. The one made stays made, but no offer is made of it |
| `allow_option(player, screen, input, option)` | It can again |
| `on_pressed` gains `inputs` | Every input **as it was when the button was pressed**, by name: a choice made just after does not change what is bought |

**The kinds to come** need no other event, message nor function: `value` is what its kind says (a text for a choice; a boolean, a number and a text later), as
`input` gives it and `set_input` takes it. A script reads it by the input's name, which says its kind. On the wire it is one enum, whose variants are
appended; in the engine, one function judges a value against its kind, and one names it for scripts.

## 3. A confirmation is of what was read

For an action of `confirms`, the server makes an **offer**: a number that stands for the inputs and values of its `of`, as told to the player.

- There is an offer once a script has set every value of `of`, and while no input of it holds a refused option. The button is disabled without one.
- Without a value in `of`, there is one at once, and another after each press.
- A number the server moves by itself (`ScreenCourse`, a machine's progress) is not set by a script, and an offer would wait for it for ever: such a value in `of`
  is a load error.
- A choice made in one of those inputs ends the offer, until the script has set those values again, even to the same numbers. So the price of one is not
  accepted for ten while the script works it out. This holds for a script that goes by `input`, what is held now: one that goes by the event's `value`, heard late,
  may set the price of a choice already left.
- A value that changes makes another offer. If the player did nothing for it, the button takes no press for half a second: the price may
  move under the finger.
- The press sends the offer's number. The server accepts the current one only, once: **a second click, a replayed message or an old price does
  nothing**, and the client is told the current offer again. After it, the script sets the values for there to be another: until then the button
  says that something is under way (`buy.due`).
- The offer covers what was read, not what is true at that moment: stock, funds and room are the script's to check in its `transactions.open`, as it does today.
- A lost link is never followed by a retry. The exchange was made or was not, and the inventory says which.

## 4. On the wire

Protocol 66, content hash version 35, appended:

- `ClientIntent::ScreenInput { session: u16, input: u8, value: InputValue }`, `InputValue::Choice(u8)`: an option by its place.
- `ClientIntent::ScreenConfirm { session: u16, action: u8, offer: u32 }`. `ScreenAction` stays, and is refused for an action of `confirms`.
- `UiToClient::ScreenInput { session, input, now, answer: Option<InputAnswer> }`: no answer when a script set it.
- `UiToClient::ScreenOption { session, input, option: u8, refused: Option<u8> }`: a reason by its place, or that it is allowed.
- `UiToClient::ScreenOffer { session, action, offer: Option<u32> }`, once a tick at most, after the values it covers.

They use the existing queue and rate. The other kinds (yes or no, bounded number, line of text) are later variants of `InputValue`, each
with its first screen.

## 5. Failure modes, written as tests before the code

- **Content**: caps, a key twice, an unknown `start`, a name in `of` that does not exist, a look that misses or repeats an input; a definition
  without `inputs` reads as before.
- **A hostile client**: closed session, input or option out of range, option not allowed, action of `confirms` without an offer, offer old or
  used, a flood. Nothing changes, the refusal is counted, and each input and each press gets an answer.
- **Order**: "ten, buy" in one frame buys nothing at the price of one; "buy, ten" in one frame gives the script the choice as it was.
- **Scripts**: a script that fails in `on_entered`; one that opens another screen there; one that sets the input again.
- **Client**: a script's change while a choice waits; a late answer; the screen closed with the list open; Escape closes the list, then the
  screen; the inventory key while a letter goes through the list; keyboard alone; the same messages from the two looks.
- **Two players and one last ticket**: one pays once and has it, the other keeps its coins and reads why.

## 6. Steps

All six are written on 2026-12-28, not compiled nor tested yet. The stall's two looks are two screens with the same definition, `stall` (every choice in sight)
and `booth` (a list), each opened by a block of its own: a screen has one look, and only its own pack gives it.

1. One table of which element each context accepts (menu, server's screen, HUD), read by the loader and by a test that goes through every kind;
   today's looks as the fixture.
2. Definition, look, snapshot.
3. Messages and server, reviewed with `server-authority-review`.
4. Client: the two widgets in a server's screen.
5. Script API. It changes `wit/`, so the owner runs `cargo xtask script-api` and `cargo xtask script-guest`.
6. The ticket stall of `content/examples` with its screen, and its two looks.

Not here: lists of offers (UI-09), a `tip` on an option not allowed, the other kinds of input, and closing a script's screen when the player walks away from the
block it used (a script does it).

## Decisions of the owner

All five as recommended.

1. **Who accepts a choice.** *Recommended:* the engine, by the definition and by what the script allowed beforehand; the script is told after. Else each choice waits for a
   script's yes, and a script that fails or is slow holds the screen.
2. **Offers (section 3) in the engine.** *Recommended:* yes. Else each mod guards itself against double clicks and old prices, and most will not.
3. **One event for every kind of input**, `on_entered` with a typed value. *Recommended:* yes. Else one event a kind (`on_chosen`, `on_switched`...).
4. **The words of an option** come from a language key made of its names. *Recommended:* yes: every look shows the same words, in every language. Else each look
   writes them.
5. **The proof is a real exchange**, the ticket stall and its coins, which `transactions` allows today. *Recommended:* yes. Else a shop made for the tests
   only.
