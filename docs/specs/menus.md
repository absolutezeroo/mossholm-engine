# The interface in `.ron`

The owner's rule (2026-12-26): everything the interface shows is set in `.ron`, the game's own
menus as much as the screens of mods. A pack changes it without engine code.

## Steps

1. **Theme** (written): every colour and size of `UiTheme` in a pack's `assets/ui/theme.ron`,
   the engine pack's first.
2. **The widgets' values** (written): the lengths of `src/ui/` and the console's colours and
   sizes, in the theme. The lengths of each menu in `src/menu/` go with its look file (step 3),
   so they are not moved twice.
3. **Menu layouts**: each menu (title, pause, loading, saving, solo, create, multiplayer,
   options) laid out by a look file. The screen catalogue has panels, texts, images and buttons;
   the menus also need what an engine fills: a button that asks an engine action (by name, from a
   closed list), a list (worlds, servers, packs), text fields, switches, sliders, cyclers, tabs.
   A menu's logic stays code; where and how each piece shows is the file's. The
   catalogue and the actions are a format packs depend on: ADR 0079. The title and the pause
   menu first (**written**); then loading, saving and the display's question
   (**written**); then solo and its confirmations (**written**, with the lists and the scrolled
   column), create (**written**, with text fields, switches and cyclers), multiplayer (**written**) and
   the options (**written**, with tabs, the widgets of settings and row templates).
4. **Over the game**: the block bar, the crosshair, the emote wheel and the notices
   (**written**), and the console (**written**), each a look file. F3 and F4 are developer tools and stay code.

## What stays code

What the interface does: the actions themselves, the clicks on slots, the keys (rebound in the
options). What is said is already data (the language files, ADR 0073).

## Failure modes, written as tests before the code

A missing or broken file keeps the built-in value and says so in the log, never a menu that
cannot be used: the title screen must always offer a way to quit. A layout that leaves out an
action a menu needs (Back, Quit) is refused, as a whole. A pack cannot name an engine action
that is not in the list.
