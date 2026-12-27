# Named styles and components of the interface (UI-03)

Third step of `docs/design/ui/MOSSHOLM_UI_ARCHITECTURE.md`, after `docs/specs/button-states.md` and
`docs/specs/interface-room.md`. **Proposed: nothing of it is written.** Packs will depend on the format,
so the owner decides it first; it then amends ADR 0079.

## Why

The survival pack's menus write the four textures of its main button 8 times and those of its other
button 11 times, the panel's image 9 times, a row's 6 times. Another picture for the main button is 8
edits in 8 places, and one forgotten shows. A pack that wants the game's menus with other buttons has to
copy every menu whole, and then misses each later change of them.

## 3a: styles

A pack's `assets/ui/styles.ron`:

    (
        colors: {
            "ink": "102321",
            "leaf": "bcf379",
        },
        styles: {
            "action": (
                slice: 4,
                textures: (normal: "mh_action", hover: "mh_action_hover", pressed: "mh_action_pressed", disabled: "mh_action_disabled"),
                text: (color: "ink"),
            ),
            "action_large": (base: "action", text: (size: 24)),
            "card": (image: "mh_page", slice: 8),
        },
    )

and in a look:

    (kind: Button(on_click: [Do("play")]), style: "action", children: [...])

- **What a style says**: how an element is drawn, never where it is nor what it does: `image`, `slice`,
  `textures`, `frame`, and `text` (`color`, `size`) for the texts inside it. No `layout`, no action, no
  condition: a style can neither hide a button nor push it out of a window.
- **Order**, the last one kept, property by property: the engine's defaults, the theme, the style's `base`
  and its own, the element. For a text: its own, else the nearest styled element around it. The
  `textures` go as one: a style with `normal` alone does not take the hover of its base, which would be
  another picture's.
- **A variant is a style with a `base`**: one idea in place of two.
- **Names** are `stem` for the pack's own, `pack:stem` for another's it depends on, as textures are.
- **A later pack replaces a style** by writing it under its full name
  (`"mossholm_survival:action": (...)`): every menu that uses it follows, without a copy of any menu.
  The same for a colour.
- **Colours**: a name of `colors`, one of the theme's, or a code, wherever a look takes a colour.
- **Resolved when the packs are read** (`game_content`), into the elements the client already draws: no
  search while playing, and nothing new in `looks.rs` or `screens/view.rs`. Mod screens and displays
  take styles as menus do.

**Refused**, with the pack, the file and the chain (`action_large > action > action_large`): a `base` that
comes back to itself or is more than 8 deep, an unknown style or colour, an unknown property, `textures`
on what is not a button, more than 256 styles or colours in a pack. A menu refused falls back on the
engine's, as today.

**Compatibility**: a look without `style` is read and drawn as before.

## 3b: components

A tree written once, `assets/ui/components/<name>.ron`, with slots filled where it is used:

    (kind: Component(of: "choice", actions: {"yes": "confirm-delete", "no": "cancel-delete"}, texts: {"yes": "mossholm.solo.delete"}))

It is put in place of the element when the packs are read, **before** the checks: the size, depth and
action limits, the required actions and the `responsive` rules are judged on the whole tree. An action is
passed from the menu, so a component can ask nothing the menu may not. First users: Solo's four
questions, which are one tree written four times, and the rows of the options.

It is a second delivery: styles remove most of the repetition alone, and the slots deserve their own
review once styles are in use.

## Approaches weighed

1. Styles resolved in `game_content` when the packs are read (**proposed**): one place for both drawing
   codes, every mistake told at the start.
2. Styles kept and looked up by the client: a style could change while a menu is open, at the cost of a
   second resolution in each drawing code.
3. More fields in `theme.ron`: no new file, but one main button for every pack, named by the engine.

## Decisions for the owner

1. A style draws and never lays out (no `layout` in it). Proposed: yes.
2. A later pack may replace a style or a colour of a pack it depends on, by its full name. Proposed: yes.
3. Styles first, components second. Proposed: yes.

## Plan

Each step: the tests, then the code.

1. `game_content/src/screens/style.rs`: reading, inheritance, refusals. Tests: the order property by
   property, each refusal with its chain, a cycle of one, two and three.
2. Resolution of a look before `LookCheck`. Tests: the same tree with styles and written out by hand are
   equal; an old look is unchanged; a second pack's replacement reaches a menu it does not have.
3. The survival pack's menus moved to styles. Test: each menu resolved is equal to what it was before,
   element by element.
4. Solo's Play, the creation form's Create and the pause's Resume follow one change of one style.

## Not here

Durations and transitions (UI-04), fonts by role, live reload, an inspector.
