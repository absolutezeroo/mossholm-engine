# Mossholm

A voxel game engine and its first game, a survival sandbox, written in Rust: a world of blocks with a plain voxel look, made from content packs, and a server built for many players. Realistic survival mechanics (seasons, food, heat) are the direction of the game, not in it yet. The aim is 100 players with ease, then 1000 (ADR 0029); what has been measured so far is in `docs/ROADMAP.md`.

**It is not finished.** The technical foundations come first: server, network, world generation, saves, mods. Gameplay is thin, and world and network formats still change without notice: a world made today may be refused by a later version.

## What is there

- **An authoritative server** and a client that predicts its own player, over UDP (lightyear). Single player runs the same server inside the game; a world can be opened to the local network.
- **A large land** (65,536 blocks a side) generated from a seed: biomes, caves, seas, water that flows and trees that fall; a far view of 2 km, up to 4.
- **Blocks as data.** Shapes, states, light, supports, fluids, the way a body moves on them are components that a content pack combines in text files. The game itself (`content/mossholm_survival`) is such a pack: the engine knows nothing of it.
- **Saves** in one SQLite file per world, each tick written whole or not at all.
- **Tools**: tests that run client and server together, benches with budgets, load-test bots, a content report, a world report.

What is planned and in which order: `docs/ROADMAP.md`.

## Try it

You need [rustup](https://rustup.rs) (it installs the pinned toolchain by itself) and, on Linux, `libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev`. The first build compiles Bevy and takes several minutes.

```sh
cargo run -p game --release                       # the game: title, Solo, Multiplayer
cargo run -p game_server --release                # a dedicated server, on 127.0.0.1:5000
```

`cargo xtask dist` makes an archive for this system: the two executables, the packs, and the licence of every library in them (`--check` only judges what would go in). The version and the commit it was built from are on the title screen and at the top of the log.

The server writes its settings in `server.ron` at its first start; every setting is described in `config/server.ron.example`, the client's in `config/client.ron.example`. Playing on a local network: `docs/LAN.md`.

**Do not open a server to the Internet.** The network library has known vulnerabilities, and the server refuses any address beyond the local network until they are fixed (ADR 0003, INV-20).

## Make a pack

A pack is a folder with a `pack.ron`, beside the others in `content/`. The two packs there are the examples to read: `content/mossholm` (what the engine needs) and `content/mossholm_survival` (the game). A world loads its game pack, what it depends on, and the packs it chose: tick yours when you make the world (Solo, New world), or name it in `packs` (`server.ron` for a new world of a dedicated server, the world's `world.ron` for one that exists; ADR 0072). `cargo xtask content-report` loads the game with every pack made for it, and names each mistake with its file. To aim at a kind of material of the game rather than at one block (its soil, rock, logs, planks, leaves, ores...), name one of its tags (`content/mossholm_survival/tags/blocks/`), `"#mossholm_survival:soil"`; to add your own block to it, write `tags: ["mossholm_survival:soil"]` in the block's file. The block components: `docs/specs/block-components.md`; how packs are loaded: `crates/game_content/DESIGN.md`.

## Read the code

| Document | What it says |
|---|---|
| `docs/ARCHITECTURE.md` | the crates, who may depend on whom, and why |
| `docs/CODEMAP.md` | every module and what it does (generated) |
| `docs/INVARIANTS.md` | the rules that always hold, and how each is checked |
| `docs/adr/` | the decisions, with the options refused |
| `docs/PITFALLS.md` | the defects found so far, and the rule that prevents each |
| `docs/GLOSSARY.md` | the vocabulary |
| `docs/COMMANDS.md` | every command, its options, and where its results go |
| `AGENTS.md`, `crates/*/AGENTS.md` | the commands and the rules to work here, for people and for coding agents |
| `docs/agents/KIT.md` | how the coding agents are set up |

Before a change is proposed: `cargo xtask ci` (format, lints, tests, licences, architecture rules), and [`CONTRIBUTING.md`](CONTRIBUTING.md) for the licence of what you send and of your own pack.

## License

The source code is under the GNU General Public License, version 3 only (`LICENSE`). Third-party files of the content packs keep their own licences: see each pack's `CREDITS.md` (for the game pack, `content/mossholm_survival/CREDITS.md`). Code adapted from other projects, and the font built into the game, are listed in `THIRD_PARTY_NOTICES.md`.
