# Seeing why the interface is drawn so, and reading the menus again

**The owner accepted the five recommendations on 2026-12-28** (at the end). The three parts are written, with what section 6.1 of `docs/design/ui/MOSSHOLM_UI_EXTENSIONS.md` adds. Section 5 of
`docs/design/ui/MOSSHOLM_UI_ARCHITECTURE.md`, the last large part of that document.

## Why

- **A change of a menu needs the game closed and opened again**: `looks::install` reads the menus once, at the start. The screens of mods have F3+U, the
  languages F3+L, the characters F3+A (one key since 2027-01-02: F3+R reads all of them).
- **Nothing says where what is seen comes from.** A button's colour may be of the theme, of a style, of the style it is based on, of a component, of
  another pack's change, or of the element. Today one reads five files to know.
- **A button cut off or under another is found by eye.**

## 1. The menus read again: F3+R

- The menus, the displays over the game, the styles, the components and the theme are read again, on a task.
- Asked again before the end, the read begins again: the last one asked is the one kept.
- What holds is drawn at once: the menu open is built again, with what was typed, its scroll and its focus.
- What does not hold keeps the menus as they were, and the log says why, as at the start. A message says which of the two happened.
- The pictures of the interface are read again too: one drawn over keeps its name.
- What is on the screen for a moment (the loading, a question over a menu, the console, the wheel of emotes) is drawn from the new files the next time it opens.

## 2. The inspector: F3+I

The element under the pointer has a border, and a panel says of it:

- its kind, its name, and the path to it from the root of its look;
- its file and its pack, and the component it is of;
- its style, and for each property whether it is of the theme, of a style (which), or of the element;
- its place and its size, in the pixels of a look and in those of the window, each thing that cuts it, and what is under it;
- its `responsive` rules that hold, by their number in the file, and the room they were read for;
- its state: hovered, pressed, disabled, with the focus; the value and the conditions it follows.

It is drawn over all, takes no click and no focus, and moves nothing. Off, it costs nothing. It works in the menus, in the screens of mods and over the game.

## 3. Checked by a program

`game/menu` also gives what is wrong on the screen: a button out of the window, cut by what is not a `Scroll`, or under another. What a `Scroll` hides is
right, and is not told. Neither is a button under what opens over the menu, a list or a question: that is another layer. A button that no scrolling shows whole is
told, and so is one under a panel that takes its clicks. `cargo xtask menu-check` fails when there is one, at each screen it goes through, once the menu has settled, and keeps a picture of it.

## What it asks of the loader

An element forgets its file once the styles and the components are put in place. An **origin** is noted as the look is read (file, component, styles by
property), and `Element` carries a pointer to it that no file can write: the format of the packs does not change, and two looks that say the same are equal.

## The five decisions

1. **Order** (recommended): reading again, then the inspector, then the check. The first is the smallest and serves every day.
2. **In every build, under F3** (recommended), as the other tools: whoever makes a pack needs it. Or in the development builds alone.
3. **The inspector only shows** (recommended). Changing a value there would mean writing the packs' files back.
4. **Reading again is asked by a key** (recommended). Or the files are watched, and each save shows by itself: a new dependency, and half-written files to pass over.
5. **The keys F3+R and F3+I** (recommended): free, and at the same place on an AZERTY and a QWERTY keyboard.

## Not here

A drawer, an accordion, a split view, a color picker: an element is added when a screen needs it, and none does.
