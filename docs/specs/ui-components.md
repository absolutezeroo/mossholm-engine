# Reusable components of the interface (UI-03, second part)

After `docs/specs/ui-styles.md`, which says how an element is drawn; this says once how several are put
together. **Proposed: nothing of it is written.** Packs will depend on the format, so the owner decides it
first; it then amends ADR 0079.

## Why

In the survival pack, Solo's four questions are one tree written four times: two actions, a word and, for
one, a picture change. The three rows of the options are one card (same picture, padding and width under
which it folds) around other contents. A correction of one is to be made in each, and a pack that wants
another card copies the menus whole.

## The format

One file a component, `assets/ui/components/<name>.ron`. It lists what it is given, then its tree:

    (
        texts: ["yes"],
        actions: ["yes", "no"],
        root: (
            kind: Panel,
            layout: (direction: Column, gap: 7),
            children: [
                (kind: List(of: "question"), children: [(kind: Text(value: "line", color: "notice_text"))]),
                (kind: Panel, layout: (gap: 14), children: [
                    (kind: Button(on_click: [Do("$yes")]), children: [(kind: Text(text: "$yes"))]),
                    (kind: Button(on_click: [Do("$no")]), children: [(kind: Text(text: "mossholm.menu.cancel"))]),
                ]),
            ],
        ),
    )

In a menu:

    (
        kind: Component(
            of: "question",
            texts: {"yes": "mossholm.solo.repair"},
            actions: {"yes": "confirm-repair", "no": "cancel-repair"},
        ),
        visible_if: "ask-repair",
    )

A component may also take **parts**, whole elements put where its tree has `Part(of: ..)`:

    // components/row.ron
    (
        parts: ["words", "controls"],
        root: (kind: Panel, image: "mh_page", slice: 8, layout: (...), children: [
            (kind: Panel, layout: (direction: Column, grow: true), children: [(kind: Part(of: "words"))]),
            (kind: Panel, layout: (gap: 12, center: true), children: [(kind: Part(of: "controls"))]),
        ]),
    )

- **Three kinds of things given**: `texts` (keys of the language files), `actions` and `parts`. Each has its
  own table, so an action never stands for a text. `$name` marks where one goes, as for colours.
- **All must be given, and nothing else**: a component never offers a button that does nothing.
- **Names** are of the pack that writes them: textures, styles and components of a component's tree are of
  its own pack, what a menu gives is of the menu's. `pack:name` is of a pack it `depends` on.
- **The element that uses it** may say `visible_if`, which goes on the root. Its place is that of the
  component's root; to place it otherwise, it is put in a `Panel`.
- **A component may use others**, 8 deep.
- **A later pack replaces a component** by a file of the same whole name, `components/<pack>/<name>.ron`, whole:
  a tree has no properties to merge. It takes exactly the same things, or it is left out.

## Safety

The tree is put in place when the packs are read, **before** every check. So a menu's limits (512
elements, 16 deep), its allowed and required actions, its lists, its `responsive` rules and its unique names are
judged on the whole tree, as today. A component can ask nothing its menu may not. Elements are counted
while they are put in place, and it stops at the limit: components using one another cannot fill the memory.

Refused, with the file and the path (`solo > question > button_row`): a component that comes back to itself,
an unknown one, a thing not given or not taken, `$name` that is not listed, a `Part` outside of a component.
A menu that uses one left out is refused, and the menu before it is kept.

The order is components, then styles, then the checks: a style reaches the words of a button whose text
was given to a component.

## Approaches weighed

1. Trees put in place when the packs are read, with typed things given (**proposed**).
2. A component as a copy of a tree whose elements are then changed by name from outside: nothing to
   declare, but renaming an element inside a component breaks the packs that use it, unseen.
3. A general language of templates, with conditions and loops: `visible_if` and `List` already do it, and it
   would be a second language to check.

## Decisions for the owner

1. Things given are declared and typed, all required. Proposed: yes.
2. A component is replaced whole by a later pack, never merged. Proposed: yes.
3. The element that uses one says `visible_if` alone. Proposed: yes, more when a menu needs it.
4. First users: Solo's four questions and the options' three rows. Proposed: yes.

## Plan

Each step: the tests, then the code.

1. `screens/component.rs`: reading, things given, parts, refusals. Tests: a tree with components equal to
   one written by hand; each refusal; the limit of elements reached by components in one another.
2. `check_menu`: components, then styles, then the checks. Tests: a required action given to a component
   counts; one left out refuses the menu; a component of a second pack in place of the first's.
3. The survival pack's questions and rows moved. Test: each menu is equal to what it was, but for the
   whole names.

## Not here

Values given to a component (numbers, colours: a style does it), transitions (UI-04), live reload.
