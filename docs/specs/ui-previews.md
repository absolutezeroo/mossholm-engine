# World previews and typed data in Solo (UI-05)

**Proposal, 2026-12-28: nothing of it is coded.** After `docs/specs/ui-motion.md`. Would amend ADR 0079 (a
new element, more values), and ADR 0020 (one more file in a world's folder).

## Why

Every world of the Solo list has the same picture, and one line, `details`, says all the rest joined by dashes. A
pack can neither show the world nor place its mode, its last game or its trouble where it wants.

## What there is, and what follows

- The interface is drawn **after** the world, on the same image (`ui_pass`, after `PostProcess` of `Core3d`). An
  ordinary screenshot (`Screenshot::primary_window`) has it. So the picture is copied between the two: the menu
  need not be hidden for a frame, nor the world drawn a second time.
- The client never touches a world's files (ADR 0018): it makes the picture, the `game` binary keeps it.
- The integrated server's thread holds the world's lock until all is saved. Whoever writes later could
  meet another game, or a deletion.
- The list reads `world.ron` and looks at the database without opening it. It stays so: **no world is loaded for its card**.

## 1. Taking the picture

- **When**: each time the pause opens over a world of this process (`LocalWorld`), its first frame. "Save and quit"
  is behind it, so the picture is the last place seen. Never on a remote server.
- **What**: the world as the camera draws it, the hand included, without display, menu, chat nor F3 panels.
- **How**: a pass between `PostProcess` and `ui_pass` draws the image, cut to 16:9 at its middle, into a texture of
  **480 x 270**; Bevy's `ReadbackOnce` brings it back some frames later, and a background task makes a PNG of
  it. The frame only pays that small pass, and only on that frame.
- **Memory**: one picture waiting at most; a newer one replaces it.

## 2. Keeping it

- `preview.png`, in the world's folder: it follows a world that is copied or renamed, and goes with a deleted one. A new world
  that takes a deleted one's folder name cannot have its picture.
- **Written by the server's thread, once the database is saved and closed, before the lock is released**, from a
  mailbox it never waits on. A failure is logged and changes nothing of what the thread returns: the world is saved
  already. The same path serves a closed window.
- To `preview.png.tmp`, then renamed: whole or absent. No flush forced to the disk: a lost picture is not a lost world.
- Not ready in time (paused and left at once, or a crash): the picture before stays.

## 3. Reading it

- The list gives each world, beside what it says today, whether there is a picture and its **stamp** (time and size of the
  file). No path reaches a menu, a pack, nor a log of the interface.
- The menu asks for pictures by world id; the `game` binary reads and decodes them off the main thread, one at a time, in a queue apart
  from the list's.
- **Refused, and then as if absent**: what is not a plain file (a link), more than **1 MiB**, not a PNG, a side of 0 or above **512**
  pixels, judged on the header before anything is decoded, or damaged. Told once in the log.
- **Rows in sight first**, then those one height of the list away. Others are not read.
- An answer is for a world **and its stamp**. If the row is gone, or its stamp changed, it is dropped. A list
  read again with the same stamp keeps the picture: no blink.
- At most **32** kept (about 16 MB), the furthest from sight going first; all given back when Solo closes.

## 4. Showing it: an element

    (
        kind: Preview(fallback: ["mh_dawn", "mh_lake"], fit: Cover),
        layout: (width: Px(128), height: Px(72)),
    )

- In a `List` whose items have a preview: `worlds` alone today (`ListSpec::preview`). Elsewhere, refused at loading.
  It needs a width and a height, so that nothing moves when the picture arrives.
- `fallback`: 1 to 8 textures of the pack, required, checked as those of an `Image`. It is shown until the picture arrives, and stays if there is none.
  With several, each world always has the same one, drawn from its id: the choice is the pack's, no name nor
  folder is known to the engine.
- `Icon` stays what it is, the picture of a thing of a pack.

## 5. Values and conditions of a world

`name` and `details` stay, unchanged. Beside them:

| Value | What it says | Absent when |
|---|---|---|
| `last-played` | "5 min ago" | the file system gives no time |
| `mode` | the mode's name | the world's file cannot be read, or it has none |
| `packs` | its game if several are installed, its added packs | there are none |
| `cheats` | allowed, or already used | neither |
| `status` | what is wrong, as today | it is ready |

An absent value is not built, as today: no empty line, and nothing invented.

What a row may ask in `visible_if`, new for the items of a list (`ListSpec::conditions`):

| Condition | Holds when |
|---|---|
| `ready` | it opens without a question |
| `asks` | Play asks something first (missing content, damaged spawn, new land) |
| `blocked` | it cannot be played (open elsewhere, unreadable, partly deleted) |

Exactly one holds. An interrupted removal resumes without asking: `ready`, with its `status`. They are computed from the typed
status, never from its words. **No expression** in looks: names from a closed list, so their cost is
known and a typing mistake is refused at loading.

A picture that arrives touches its row alone. A list read again is still built whole, as today: it is rare, and the
focus and the scroll are kept.

## Compatibility

A look that uses none of this is drawn as today, by any pack. Worlds without a picture show the fallback. An older version of the
game ignores `preview.png`, and deletes it with the world. Nothing changes on the network, in the
database, nor in the screens of servers.

## Tests

1. Format: each refusal (`Preview` out of a list or in another one, no size, no fallback, unknown texture, unknown
   condition); the old looks still load; exactly one condition for each status.
2. File: absent, empty, cut, too big, too wide, another format, a link, a folder of that name: always the fallback, never a
   panic nor a missing world.
3. Writing: a failure at each step leaves the world saved, closed and unlocked, and the old picture whole; with
   nothing in the mailbox nothing waits; a world deleted right after leaving is gone whole.
4. Menu: rows in sight asked first; a late answer dropped after a deletion, after a new stamp and after Solo closed; the
   cap of 32; the same stamp asked once.
5. Taking: once a pause, never on a remote server; the pass and its shader compiled by the shader tests. That the
   interface is not in the picture is seen in the real game, without a window (`menu-check --offscreen`).

## First user

The survival pack's `solo.ron`: the picture in place of the cube, then name, `last-played` with `mode`, and `status` in
the colour of notices.

## Out of scope

A picture chosen or taken by the player, sorting and searching the list, pictures of servers in Multiplayer, a preview turning in
3D (UI-06), building again only the rows that changed.

## Order of work

1. Values and conditions (useful alone). 2. The element, its fallback, reading. 3. Taking and writing. One commit each.

## Decisions for the owner

1. **When**: as the pause opens (recommended). A timer as well would cover a game closed without a pause, for a pass and
   a PNG each time.
2. **The hand in the picture**: kept (recommended, it is what the player sees). Without it, the world must be drawn once
   more.
3. **Size**: 480 x 270, some hundreds of KB a world.
4. **Where**: in the world's folder (recommended), so who receives a copied world sees its picture. Else a client's
   folder, with names to keep in step.
5. **Conditions**: three names (recommended) rather than comparisons written in looks.

## Approaches weighed

1. A copy before the interface is drawn (**proposed**).
2. An ordinary screenshot, the interface hidden for a frame: less code, but a blink at each pause.
3. A second camera into a small image: simple to write, but a whole world drawn again on that frame, and each system that
   expects one camera to be told of two.
