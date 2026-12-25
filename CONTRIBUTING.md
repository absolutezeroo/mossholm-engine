# Contributing

Mossholm is an engine for creating voxel games. Its rules for code, tests and documents are in
[`AGENTS.md`](AGENTS.md); run `cargo xtask ci` before you propose a change.

## Licence of what you send

- **The engine** (`crates/`, `docs/`, `tools/`) is under the GNU General Public License, version 3
  only ([`LICENSE`](LICENSE)). By proposing a change to it, you agree that your change is under the
  same licence, and you say that you have the right to give it.
- **The packs of this repository** (`content/`) keep, file by file, the licence their `CREDITS.md`
  gives. A file you did not make comes with its author, its source and its licence there; a file
  whose licence forbids sharing it is refused.

## Licence of your own pack

A pack made of data files and assets is its author's work: the project asks for no licence of its
choice. Choose one and write it in the pack, in a `LICENSE` or a `CREDITS.md` at its root, so that
players and servers know what they may do with it. What a mod's code will need is settled with the
step that brings it.
