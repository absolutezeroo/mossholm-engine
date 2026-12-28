# Reusable components of the interface (UI-03, second part)

After `docs/specs/ui-styles.md`, which says how an element is drawn; this says once how several are put
together. Validated by the owner on 2026-12-28; first users: Solo's four questions and the options' three rows.
Amends ADR 0079.

## Why

In the survival pack, Solo's four questions were one arrangement written four times: two actions, a word and,
for one, a picture changed. The three rows of the options were one card around other contents. A correction
was to be made in each, and a pack that wanted another card copied the menus whole.

## The file

One a component, `assets/ui/components/<name>.ron`: what it is given, then its elements.

    // question.ron
    (
        texts: ["yes"],
        actions: ["yes", "no"],
        images: {"icon": Optional(None)},
        styles: {"yes": Optional(None)},
        root: (kind: Panel, layout: (direction: Column, gap: 7), children: [
            (kind: List(of: "question"), children: [(kind: Text(value: "line"))]),
            (kind: Button(on_click: [Do("$yes")]), children: [
                (kind: Image(texture: "$icon"), layout: (width: Px(16), height: Px(16))),
                (kind: Text(text: "$yes"), style: "$yes"),
            ]),
            (kind: Button(on_click: [Do("$no")]), children: [(kind: Text(text: "mossholm.menu.cancel"))]),
        ]),
    )

In a menu:

    (
        kind: Component(
            of: "question",
            texts: {"yes": "mossholm.solo.delete"},
            actions: {"yes": "confirm-delete", "no": "cancel-delete"},
            images: {"icon": "mh_trash"},
            styles: {"yes": "danger"},
            place: (width: Percent(100)),
        ),
        visible_if: "ask-delete",
    )

And one with **parts**, whole elements put where its `Part` is:

    // row.ron
    (
        parts: ["words", "controls"],
        root: (kind: Panel, image: "mh_page", slice: 8, children: [
            (kind: Panel, layout: (direction: Column, grow: true), children: [(kind: Part(of: "words"))]),
            (kind: Panel, layout: (gap: 12, center: true), children: [(kind: Part(of: "controls"))]),
        ]),
    )

    (kind: Component(of: "row", parts: {"words": [(kind: Text(value: "label"))], "controls": [...]}))

### What it is given

| Table | Marked by | Needed |
|---|---|---|
| `texts`, keys of the language files | `text: "$name"` | always |
| `actions` | `Do("$name")` | always |
| `parts`, lists of elements | `Part(of: "name")`, once each | always |
| `images`, textures | `"$name"` where a texture goes | `Required`, or `Optional(..)` |
| `styles` | `style: "$name"` | `Required`, or `Optional(..)` |

- Each has its own table, so an action never stands for a text. What is listed and what is given are the
  same names, or the use is refused; a text, an action or a part that goes nowhere is refused too.
- **Three states of an optional one**: left out gives its default (`Optional("name")`), a value gives that
  value, `None` turns it off whatever the default. A `Required` one takes no `None`, nor an optional one passed on.
- **An Image turned off is no element**: nothing of it is left, no gap either. So it holds nothing, and is
  not the `root`. A `slice` with no texture left goes too.
- No size, no spacing, no colour: a style or `place` says those.

### Where it stands

The element that uses it says `visible_if` and nothing else beside; `place` has `at`, `from`, `width`, `height`,
`max_width`, `margin` and `grow`, a closed list. No element is added around the component.

**What `place` says wins**, one property at a time, over the outermost element's layout and over its
`responsive` rules: that property is taken out of each rule, the others stay. `None` takes one off. The
direction, gap and padding stay the component's.

### Whose names

- Textures, styles, colours and components named in a component are of its author's pack, or of one that pack
  depends on. What it is given is of who gives it. A menu may so use a component that names what the menu's
  own pack does not know.
- The `name` of an element, and what `Show`, `Hide` and `Toggle` refer to, is of one use of a component: `icon`
  in the second component of a menu is `2/icon`, in the first one inside it `2/1/icon`. The same files give the
  same names. No author can write a `/`. The elements of a part keep the names of who wrote them.
- Actions, lists, fields, values and conditions are the engine's: they are common to all.

### Another pack's

`assets/ui/components/<pack>/<name>.ron` takes the place of `pack:name`, of a pack this one depends on: whole, never
merged. **It may be used exactly as the first was**: the same texts, actions and parts; every image and style of
the first, those optional still so; and more of these, optional. Otherwise it is left out and the first stays.
Each is held to the first, not to one another: what one adds is no promise to a third pack.

## When it is done

When the packs are read: styles, components, then for each menu its components put in place, its styles, and every
check it had. The client builds an ordinary look: nothing of a component is left in a frame.

The checks are so made on the whole: 512 elements, 16 deep, actions allowed and required, conditions, lists, unique
names, `responsive`. A required action given through a component counts.

Bounds: 256 files a pack and the size of a screen's file each; 64 names a table; 512 elements a file; components 8
one in another; none that comes back to itself. The elements are counted **while they are written**: components
that hold one another many times stop at the 513th element, before they take any memory.

## What is said

The file, then the components the element came from, the outermost first:

    .../menus/solo.ron: in a:question > a:answers: unknown menu action `confirm-lost`

- A faulty component is left out alone, with those that use it. A menu using one is refused, and the one
  before it stays.
- A menu whose components cannot be put in place says only that: the other checks would speak of
  a look that is not the file's.
- For components that come back to themselves, or go too deep, what took the place of another is left out first.

## Not covered

Menus only: a mod's screen and a display refuse a `Component`. The engine's own menus use none, as the program
reads them without a pack. Transitions (UI-04) and reading the files again while the game runs are works of
their own.

## Approaches weighed

1. Elements put in place when the packs are read, with typed things given (**chosen**).
2. A copy whose elements are then changed by name from outside: renaming one inside breaks, unseen, the packs
   that use it.
3. A language of templates with conditions and loops: `visible_if` and `List` do it, and it would be a second
   language to check.

## Code and tests

`game_content::screens::component` (`read.rs`: files, contracts, cycles; `place.rs`: putting in place), called by
`check_menu`; the files are read by `game_client::looks`. Tests: `component/tests.rs` (each look against the same
written by hand, each refusal, the shipped components against what the menus had), and `looks/tests.rs` (another
pack's `question.ron` in the real menus).
