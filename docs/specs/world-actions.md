# Renaming, copying and showing a world's folder, in a context menu (UI-06)

**The owner accepted the five recommendations on 2026-12-28** (at the end). After `docs/specs/ui-popups.md`, whose section 5 waited
for these actions. Amends ADR 0020 (the name of a world) and ADR 0079 (the element that opens actions).

## Why

- **A name is for good.** A typing mistake, or a world that became something else, stays in the list.
- **Nothing can be tried safely.** Before a pack is removed or a large work begun, a player has no copy but by hand, in a folder, where copying the
  database of an open world may give a damaged one.
- **The folder is hard to find**, and several texts of the game ask to put a file in it (a backup, a database moved by an antivirus).

## What there is, and what follows

- A world **is its folder's name**; the name shown is a label of `world.ron`. That file is **written once** (ADR 0020), and ADR 0028 already says that
  renaming needs a place that may change.
- `game_persistence` makes **verified copies** of a database (`WorldProbe::back_up`: `VACUUM INTO`, `quick_check`, the rows of every table counted), without
  opening the world for writing. A file copy is not one.
- `world_store::create` claims a free folder name in one step, and `delete` leaves a marker so that a stop half way never gives a world that opens with part of
  its data. A copy needs both.
- The list says a folder is a world when it has a `world.ron`: **written last, it makes a copy exist all at once.**
- The client never touches these files: the `game` binary answers each `SoloRequest`, one at a time, off the frame.
- `ui::popup` places something beside its button, closes it with one Escape and gives the focus back. `Tell(PlayerMessage)` tells what was done.

## 1. Rename

- The new name goes in **`world.name`** in the world's folder: the name alone, written beside then renamed over. It comes before the name of `world.ron`, which is
  never touched. Missing, too long or not a valid name: the one of `world.ron` is shown, as if there were no file.
- **The folder keeps its name**: backups, consents (their tokens are bound to it) and a dedicated server's settings name the world by it.
- The same rules as at creation (`validate_display_name`): 1 to 32 characters, one visible, none hidden. Two worlds may have the same name, as today.
- What the LAN announces and what the questions say read it too. An older build shows the first name and opens the world.
- Refused while another game or server holds the world.
- On the screen: a question in the place of the list, as Delete's, with a field that holds the name now, all selected. Enter renames, Escape goes back; a name that is not
  valid leaves the button waiting and says why.

## 2. Copy

- **At once, without a question**: it destroys nothing, and Delete undoes it. The copy is named after the world, "Home (2)", then "Home (3)", cut to 32 characters; its folder is
  the first one free. It can be renamed after.
- **What is copied**: `world.ron` as it is, the database by a verified copy, the mark that the world was started, its picture; the new name in `world.name`. Not the lock, nor
  `backups` (they are of the other world, and may be many times its size), nor a file the game does not know.
- **In order**: the source's lock taken; a free folder claimed and locked; a marker `world.copying` written in it; everything else, each flushed to the disk; `world.ron` last; the marker removed.
  Stopped anywhere before `world.ron`, there is no world. Stopped between the two, the copy is whole: the marker alone goes.
- **What is left of a copy that was stopped** is removed the next time Solo reads the worlds, only in a folder that has the marker, no `world.ron` and a free lock.
- A disk that fills up, or any failure: what was made is removed, the source was only read, and the reason is above the list.
- **Which worlds**: ready, or that ask something first (missing content, damaged spawn, older land): that is when a copy is most useful. Not one held by another
  game, unreadable, partly deleted, or whose removal of content was interrupted (its database names a backup the copy would not have).
- The copy asks its own questions again: a consent is for one world.
- While it lasts, Solo's other actions wait, as for any request today, and a line says so. Closing the game leaves nothing (above). No bar and no Cancel at first: `VACUUM INTO` tells
  nothing of its progress.
- Done: `PlayerMessage::WorldCopied`, and the copy is brought in sight. The focus stays where the player has it.

## 3. Show the folder

- The system's file manager is started by the `game` binary: `xdg-open`, `open` or `explorer`, the path as one argument, never through a shell. No new dependency.
- Only the folder of a world of the list, its id checked as for Delete, and never a link. Nothing waits for that program.
- For every world, unreadable and partly deleted ones above all: that is where a player has something to put back or look at.
- It cannot be started: `PlayerMessage::FolderNotShown`, with the path to go to by hand.

## 4. The context menu

    (kind: Actions, children: [
        (kind: Button(on_click: [Do("open")]), children: [(kind: Text(text: "mossholm.solo.more"))]),
        (kind: Popup, children: [
            (kind: Button(on_click: [Do("rename")]), children: [..]),
            (kind: Button(on_click: [Do("copy")]), children: [..]),
            (kind: Button(on_click: [Do("show-folder")]), children: [..]),
            (kind: Button(on_click: [Do("delete")]), children: [..]),
        ]),
    ])

- A new element, `Actions`: a button and what it opens, as a `Dropdown`, but its `Popup` is built **once**, with the actions, the values, the conditions and the tips of the item it is in. Any element
  may be in it but another widget. It goes in the items of `worlds` alone for now: their menu builds what it opens. Nothing in the engine says which actions, nor how it looks.
- It is built as it opens, from the world as it is then.
- The button opens it, and so do a **right click anywhere on the row** and the **Menu key** (or Shift+F10) with the keyboard in the row. It is beside the button, even after a right click:
  one place to learn, and no other way to place a popup.
- Up, Down, Home and End go through it, a letter too; Tab and Escape close it. An action that waits is there, disabled, with its tip.
- `rename`, `copy` and `show-folder` are **optional**: a look made before is as it was, and one may put them as plain buttons in the row.
- The engine's look and the survival pack's keep Play in the row and put the rest in the menu.

## Compatibility

Nothing of a world made before changes. No schema, no protocol, no format version. `world.name` is ignored by older builds, and a server refuses no world for it.

## Failure modes, each a test first

1. Copy killed at each step (`failpoints`): never a world that opens with part of its data; the source opens and holds the same rows; what is left goes.
2. Copy: disk full, the source held by another process, the source opened meanwhile, every folder name taken, a world never started (no database), a link in the place of the folder.
3. Rename: killed while written; `world.name` empty, of 10 MB, not text, a folder; the name of the LAN; a world copied after it was renamed.
4. Two requests in one frame; the world deleted from outside between the click and the request.
5. The menu open, then: the list read again, a long list that throws the row away, another row's right click, Escape, the game started.
6. Every shipped look and those of older packs, unchanged but for the shipped Solo.

## Out of scope

Moving a world to another machine, restoring a backup from the menu, a name for a backup, several worlds at once, renaming a world being played.

## Order of work

1. `world_store`: rename and copy, with their kill points. 2. The requests, the binary, the messages; the folder shown. 3. `Actions` and the right click, over a test menu. 4. Solo and its question, both looks.
Each a commit that builds alone.

## Decisions for the owner

1. **The new name in a file of its own, `world.name`** (recommended), or `world.ron` written again: one file, but the rule that it never changes after creation goes, and a write that fails touches what holds the seed.
2. **Copy at once with a numbered name** (recommended), or ask for the name first: one more step each time, and the field exists for Rename.
3. **Backups are not copied** (recommended), or they are: a copy may then take many times the size of the world.
4. **Delete goes in the menu, Play alone stays in the row** (recommended), or Delete stays too: seen at once, but the row keeps two large buttons, one of them dangerous.
5. **A new element `Actions`** (recommended), or an engine menu drawn by itself on a right click: less to write in a look, but packs could not decide what is in it nor where its button is.

## Approaches weighed

1. The verified copy of the backups, taken out of the folder it writes in (**proposed**): written, tested and killed at each step already.
2. Copying the files with the lock held: faster, no space made anew, but a write-ahead log left by a crash makes such a copy wrong, silently.
3. Hard links or copy-on-write files: instant on some disks only, and SQLite writes in place.
