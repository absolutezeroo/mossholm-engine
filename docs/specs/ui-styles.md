# Named styles of the interface (UI-03)

Third step of `docs/design/ui/MOSSHOLM_UI_ARCHITECTURE.md`, after `docs/specs/button-states.md` and
`docs/specs/interface-room.md`. Validated by the owner on 2026-12-28, for buttons and their words first.
Amends ADR 0079. Reusable components and transitions are works of their own (at the end).

## Why

The survival pack's menus wrote the four textures of its main button 8 times and those of its other
button 11 times. Another picture for the main button was 8 edits, and one forgotten showed. A pack that
wanted the game's menus with other buttons had to copy every menu whole, and then missed each later
change of them.

## The file

A pack's `assets/ui/styles.ron`:

    (
        colors: {
            "ink": "102321",
            "quiet": "faint_text",
        },
        styles: {
            "action": (
                slice: 4,
                textures: (normal: "mh_action", hover: "mh_action_hover", pressed: "mh_action_pressed", disabled: "mh_action_disabled"),
                text: (color: "$ink"),
            ),
            "action_large": (base: "action", text: (size: 24)),
            "action_still": (base: "action", textures: (hover: None)),
        },
    )

and in a menu:

    (style: "action", kind: Button(on_click: [Do("play")]), children: [...])
    (style: "action", set: (text: (size: 14)), kind: Button(on_click: [Do("delete")]), children: [...])

- **What a style says**: how an element is drawn, never where it is nor what it does. `image`, `slice`,
  `textures` (`normal`, `hover`, `pressed`, `disabled`) and `text` (`color`, `size`). A style can neither
  hide a button nor push it out of a window.
- **Inheritance**, property by property, a single texture and a single property of the words included: a
  property left out is that of the `base`.
- **`None` turns off** what is inherited: one state (`hover: None`), or a group (`textures: None`). What
  comes over a group turned off starts from nothing. A `slice` does nothing where no texture is left.
- **`set`** changes one property for one element, with the words of a style but `base`.
- **Colours** are named in `colors` and used as `$ink` or `$pack:ink`, in a style's `text`, a `set` and a
  menu's `Text`. The `$` tells a name from a code (`facade` is both) and from the theme's (`faint_text`).

**Order**, the last one kept, property by property:

1. the engine's and the theme's;
2. the style's bases, from the first;
3. the style; at 2 and 3, what other packs change of a style comes right after what its own pack says;
4. the element's `set`;
5. the element's own fields. A `textures` written in a Button is then all its own.

A Button's `text` goes to every `Text` inside it, however deep, up to a Button in it with a style of its
own; under that text's own style, `set` and fields.

## Between packs

- A bare name is of the pack that writes it, wherever it ends up being used; `pack:name` is of a pack it
  `depends` on.
- A pack changes the style of one it depends on by its whole name:
  `"mossholm_survival:action": (textures: (normal: "mine"))`. Only what is written changes, for every menu
  that uses it, whichever pack the menu is of. It cannot say a `base`. A colour is replaced the same way.
  Several packs come one after another in the order of their folders, as they do for menus.
- The menu needs not depend on a pack that changes its styles: its textures are judged where they are
  written.

## What is refused

Each with its file, and for a chain its path (`a:x > a:y > a:x`): a `base` that comes back to itself, more
than 8 styles one on another, an unknown style, colour, texture or property, a name outside of `depends`,
an entry written twice, `textures` without a `normal` where a Button uses them, `textures` on a `Text`, a
style on another kind of element, more than 256 styles or colours in a file.

A wrong style is left out alone, with those based on it; a wrong change of another pack's style is left
out and the style stays. A menu that uses a style left out is refused, and the menu before it is kept, as
for any error.

## How

`game_content::screens::style`. `Styles::read` reads every pack's file, before any menu, and makes each
style whole. `check_menu` then writes them into the elements (`Styles::dress`) before its checks: the look
it gives has no `style` left, and is equal to one written out by hand. The client draws it with the code it
had: nothing is looked up while playing.

**Compatibility.** A look without `style` is read as before. The engine's own menus have none: they are
built into the program, which reads them without any pack.

**To extend it.** A property is a field of `Style`, which stops compiling until it says how it is inherited.
A kind of element is an arm of `Dressing::element`. Sizes or fonts by name are tables beside `colors`, read by the
same `gather` and used with the same `$`. Mod screens and the displays over the game refuse `style` for
now: they need only call `dress`.

## Tests

- `screens/style/tests.rs`: each rule above, as a look with styles equal to one written by hand; each
  refusal with its words.
- `looks/tests.rs`: the 19 buttons of the shipped menus are drawn with the textures, the slice and the
  colours they had; a pack of one style file changes the 8 buttons of one style, in 7 menus, Solo's Play, Create and Resume
  among them.

## Approaches weighed

1. Styles put in place when the packs are read (**chosen**): one place, every mistake told at the start.
2. Styles kept and looked up by the client: a style could change while a menu is open, at the cost of a
   second resolution in each drawing code.
3. More fields in `theme.ron`: no new file, but one main button for every pack, named by the engine.

## Later, each its own work

- Components: a tree written once and filled where it is used. Solo's four questions are one tree
  written four times.
- Transitions (UI-04), fonts by role, live reload, styles of the other elements.
