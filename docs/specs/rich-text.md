# Texts with roles and pictures

UI-11 of the roadmap (`docs/design/ui/MOSSHOLM_UI_EXTENSIONS.md`, section 9). Decided by the agent on 2026-12-31, the owner having left the choices of the interface to it.

A text of a language file (ADR 0073) is words and arguments, all in one colour. "Needs 3 iron" cannot show which part is the warning, nor what iron looks like, unless a look cuts the sentence into pieces: a translator then cannot move them, nor count.

## 1. What a translator writes

A text is one sentence, whole, in which three things may stand beside `{0}`:

| Written | Shown |
|---|---|
| `<warning>Worn out</>` | The words in the colour the theme gives to `warning` |
| `<item:my_pack:coin>`, `<item:{0}>` | The picture of that item, as high as the words |
| `<name:my_pack:coin>`, `<name:{0}>` | Its name in the player's language |

    "my_pack.cost": (one: "Costs <item:{1}> {0} <name:{1}>", other: "Costs <item:{1}> {0} <name:{1}>")

- It is of the text, not of what is put in it: an argument, a player's name, a script's words are shown as they are, whatever they hold.
- What is not one of these stays as it is written: `<` alone, `<b>` without `</>`, `<item:?>`. No text there was changes. A role inside another is none.
- A role the theme does not have shows its words in the colour around them.
- **A picture never carries the meaning alone.** While an item has none, or where there is no world, its name stands in its place, unless the same text names it. A role is a colour, never the only sign: the words say it too.
- Where a text can only be plain (a button's name for a tool, the console, the log), roles go, names stay, pictures are said as above.
- The content report tells a translation whose roles and pictures are not those of the English text, as it does for arguments.

## 2. What a pack chooses

`assets/ui/theme.ron` has `roles`, by name: the engine gives `warning`, `bonus`, `malus`, `quiet` and `strong`. A pack changes one, or adds its own, and any pack may use it.

    roles: {"warning": "ffc78c", "my_pack_rare": "c58cff"}

## 3. A sentence with several values

A look's `Text` takes `with`, the names that stand for `{0}`, `{1}`... in its `text`, in a mod's screen, in a row of its lists and in a display:

    (kind: Text(text: "my_pack.hud.posts", with: ["done", "done max"]))
    "my_pack.hud.posts": "{0} of {1} posts"

The sentence is counted and turned as each language wants, and what a script says in a display is worded in the reader's language: the script gives a number, a text or, in a row, an item; the look gives the key.

## 4. Where it is shown

Every `Text(text: ..)` of a look, in a menu, a screen and a display, and the lines of an item's tooltip: the words of its file, what the game says of it, the lines a script writes when they are keys. A line longer than the tooltip is wide goes on under itself: `tip_width` of a slot's look, 160 of its pixels when left out.

What the game itself puts in a text by code (`Texts::say`) is plain.

## 5. Left out

- Nested roles, bold and slanted words: one font has one weight here.
- Words that are clicked: an action has a button.
- Texts that appear letter by letter: no dialogue screen asks for it.

## 6. Failure modes, each a test

- A name that holds `<warning>`; an argument that is no item's name in `<item:{0}>`; a tag cut by the end of the text; `</>` alone.
- An item no pack has; one whose picture comes later; one the text names too.
- French and English for 0, 1 and 2; a translation that moves the picture.
- A tooltip whose line is wider than the window.

## Decisions

1. **Tags in the text** (chosen), or a list of typed parts in the file. The second is safer to read by a program and unreadable for a translator, who then no longer has one sentence.
2. **Closed by `</>`** (chosen), or by its name. There is no nesting to tell apart, and a name closed wrong would be one more mistake.
3. **Roles in the theme, by name, open** (chosen), or a closed list. A pack of magic has words of its own.
4. **Tags in language files alone** (chosen), or also in what scripts write. A script would let a player's name be a warning.
