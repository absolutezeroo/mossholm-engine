# Commands

What each command of the repository does, its options, and where its results go. `AGENTS.md` lists them in short and says who
may run which: an agent compiles nothing here unless the owner asks for it. Read the row of a command before you use it or give it to the owner.
A new command, or a new option, is told here; `AGENTS.md` gets its name when an agent must know that it exists.

## Build, test, run

| Goal | Command |
|---|---|
| Fast loop (one crate) | `cargo check -p game_voxel` |
| **After a change, all at once**: format, lint, every generated file written again (families, programs, skills, configuration examples, code map, pack reference, script API, protocol pins), the checks, every test, the content report, the quality report. It goes on after a step that fails, sums up at the end and names the files to commit; what was said, why a step failed and the summary are in `target/all.log`, which an agent reads rather than have it pasted | `cargo xtask all` |
| Check everything quickly | `cargo xtask check` |
| Format | `cargo fmt --all` (check: `cargo fmt --all --check`) |
| Lint (blocking in CI) | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Tests | `cargo nextest run --workspace --locked` then `cargo test --doc --workspace` (nextest skips doctests). While working, run only the changed crate's: `cargo nextest run --workspace --locked -E 'package(game_sim)'` (same features, so no new Bevy build; the crates that use it are not tested: run everything once, at the end) |
| A single test | `cargo nextest run -p game_voxel palette::` (filters by module path/name) |
| Tests the ordinary run leaves out (`#[ignore]`, and many more damaged messages) | `cargo xtask long-tests` (groups `long`, `damaged`, `gpu`, `lan`; `--cases N`), after a change of a decoder, of the saves or of lightyear |
| A playtest case that failed (`docs/specs/playtesting.md`: two players on the real server, `tests/connection/chest.rs`; its trace, report and world are in `target/qa/runs/`) | `cargo xtask qa issues` groups the runs kept by what went wrong; `cargo xtask qa replay <run folder>` (`--times N`, 3 by default) plays one again and says how often it ends the same way, and what first went differently |
| What the item files of a pack promise, played on the server's own rules, and what nobody checked (`docs/specs/playtesting.md`, "The pack lab"): stacks, how fast a tool mines, wear by mining and by consuming, what is consumed | `cargo xtask qa content [pack]` (the game's pack by default; `--content DIR`); runs `game_server`'s `pack_lab` example, without a world nor scripts. By check, `7/10 exercised, 6/10 passed`, then each that failed (what came, what was expected), is blocked (and why), missing (the lab cannot play it) or told by a scenario of `mod-test`. A hole never makes it fail: a failed check does, a pack that does not load, and a file of `tests/lab/` that is wrong. All of it in `target/qa/content/<pack>.json`. A pack says what is not to be checked, and which scenario is about what, in `tests/lab/<name>.ron` |
| insta snapshots | `cargo insta test --check`; never run `cargo insta accept`: review is done by a human |
| Licenses / CVEs | `cargo deny check` |
| Full CI locally | `cargo xtask ci` (fmt, clippy, nextest, clippy + debug tests with the dev feature `debug_remote`, clippy + config tests of the `load_test` build in `target/load-test` (ADR 0030), doctests, deny, deps-check, env-check, engine-names, sync-skills, config-template, codemap, pack-reference, perf budgets, families --check, grow --check, protocol-check, dist --check), then a reminder of the long tests |
| What the CI says of a commit, the errors of each job that failed, as soon as that job is over (needs `gh`, compiles nothing) | `python tools/ci/errors.py [commit]` (the last push by default; `--wait [JOB]` waits for `clippy`, or `all`; `--job WORD`; `(since <commit> or earlier)` marks an error that was there before the push) |
| Run | Single player (client + integrated server): `cargo run -p game` (title, Solo). Network: `cargo run -p game_server`, then `VOXEL_CONNECT_ADDR=127.0.0.1:5000 cargo run -p game_client --features dev` (joins at once and retries until the server answers), or without the variable the title's Multiplayer screen (Join); `cargo run -p game --features dev` offers both |

## Checks of the code, and generated files

| Goal | Command |
|---|---|
| Dependency rules between crates, and between the domains (top-level modules) of each: they have an order, and no new link goes up in it (`crates/xtask/src/deps_check/domain_order.txt`) | `cargo xtask deps-check` |
| What a change does to the shape of the code, to read before a review: long functions, wide structs, the same code twice, new links and ways round between domains, what to test (`docs/specs/quality-report.md`; it fails for nothing it finds) | `cargo xtask quality diff` (`--base REVISION`, `origin/mossholm/foundation` by default; `--head COMMIT`, else the working tree; all of it in `target/quality/diff.json`) |
| Environment read only by the config layers (INV-22) | `cargo xtask env-check` |
| Engine code names only the engine pack's built-ins (INV-16, ADR 0039) | `cargo xtask engine-names` |
| Versioned protocol | `cargo xtask protocol-check origin/mossholm/foundation`; after a new version, `cargo xtask protocol-check --pin` (each format's golden bytes pinned to its version, checked by the tests) |
| Default config files | `cargo xtask config-template` (check: `--check`) |
| Code map (`docs/CODEMAP.md` + interactive graph `target/codemap/index.html`) | `cargo xtask codemap` (check: `--check`) |
| The script runtime's guest (`crates/game_script/guest/mossholm.wasm`, committed; after a change of its sources, of `wit/` or of the Luau release; needs wasi-sdk in `target/tools/` or `WASI_SDK_PATH`) | `cargo xtask script-guest` |

## Content, packs and mods

| Goal | Command |
|---|---|
| What each file of a pack may hold (`docs/pack-reference/`, generated from the types `game_content` reads; a new kind of file, or a function that reads a field, is listed in `crates/xtask/src/pack_reference.rs`) | `cargo xtask pack-reference` (check: `--check`, in `cargo xtask ci`) |
| What a mod's script sees and may ask (`wit/`, `docs/script-api/`, written from `game_content::script_api`) | `cargo xtask script-api` (check: `--check`, in `cargo xtask ci`) |
| Every kind of pack file and every script module has its place in `docs/MODDING_SURFACE.md` (a test too, so the CI checks it) | `cargo xtask modding-surface` |
| Content report of the content folder (a game and every pack made for it, loaded together, `--game ID` when several are installed; ids, preimage bytes, longest keys, texture layers against their caps, per block type; audit D05/D11) | `cargo xtask content-report` (`--content DIR`, default `content/`; `--out old.ron` saves it, `--against old.ron` lists what an update changed, risks marked); runs `game_content`'s `content_report` example |
| A new mod (a block, its script, a test), then its scripts played without the game (ADR 0050) | `cargo xtask mod-new <id>`, `cargo xtask mod-test <id>` (`--content DIR`, default `content/`) |
| What a block gives when it goes, and why (ADR 0092: each entry of its `drops` passed over or drawn, the numbers, where it stops, its exact odds, then how often over many blocks); and what every block and table gives on average, kept or compared with an older file | `cargo xtask loot <block[state]>` (`--by broken`, `--tool ITEM`, `--biome NAME`, `--table NAME`, `--seed N`, `--times N`, `--pack ID`, `--content DIR`), `cargo xtask loot --yields FILE` or `--against FILE`; runs `game_server`'s `loot` example |
| Block families (audit D05: a pack's `families/*.ron` written as ordinary block and appearance files; never edit a generated file) | `cargo xtask families` (check: `--check`, in `cargo xtask ci`; orphans are named, never deleted) |
| Animated textures from an existing pack (`.png.mcmeta` rewritten as our `.mossmeta`, ADR 0022; the game reads only ours) | `cargo xtask mossmeta <files> --out <pack>/assets/textures/blocks`, then copy the PNG strips beside them |

## Pictures and animals

| Goal | Command |
|---|---|
| A picture of an item or a block (skill `pixel-art`) | `python tools/pixel_art/studio.py sheet NAME`, look at `target/pixel_art/NAME.png`, mend, then `install NAME --seen CODE --notes "..."`; `check` says whether the packs hold what the scripts draw, and measures it again; `report --pack` measures every block texture of the pack; `layers NAME` shows the parts of one drawn by parts; `views NAME` every size, its tones, its doubtful pixels, in a hand or as cubes; `variants NAME [--hold seed=3]` several of it, each with what makes it; `catalogue` all the library can do; `python tools/pixel_art/profiles.py approve NAME` once the owner accepted an item; the whole of it: `docs/specs/art-pipeline.md` |
| The coat of an animal or a monster (same skill, its own criteria) | `python tools/creature_models/gallery.py sheet NAME...`, look at `target/creature_models/seen_NAME.png`, mend, then `install NAME... --seen CODE --notes "..."`; `trial NAME...` a coat on trial (`pelts.py`) under the one it has; `seams NAME...` where the coat stops at an edge; `check`; `creatures.py` draws them all for review and writes in no pack |
| How an animal or a monster moves (skill `creature-animation`; done before its coat is installed, which writes the model) | `python tools/creature_models/stage.py sheet NAME...`, look at `target/creature_models/motion_NAME.png`, mend, then `seen NAME... --seen CODE --notes "..."`; `film NAME` at its speed and at a quarter of it; `check` |
| An animal as the game moves it, from one clip to the next: it sets off, runs, turns, jumps, stops (same skill; `docs/specs/animation-studio.md`) | `python tools/creature_models/studio.py sheet NAME...`, look at `target/creature_models/journeys_NAME.png`; `film NAME... [--of "goes up"]`, the pack above and the scripts below, needs `ffmpeg`; `numbers NAME...`; `clips NAME...`, the motions on trial; `family NAME... [--clip fly]`, one film of several, a column each. Nothing of it enters a pack |

## Worlds and creatures

| Goal | Command |
|---|---|
| What a world needs before it opens with the current content, without opening it (ADR 0037: missing blocks with their cells and chunks and the consent token, mixed cells with a missing half or no rule, unreadable chunks, a removal interrupted, the backups; and the slots missing for stacks past what the packs let one hold) | `cargo xtask world-check <world dir>` (`--content DIR`, default `content/`; read-only, refuses a world another process holds, non-zero when action is needed; a world on an older schema gets its block table checked, its chunks not scanned); runs `game_server`'s `world_check` example |
| Creatures lived in without the game (ADR 0097: how long and how often each deed is done, what the gauges come to, the deeds none ever did), on a flat field | `cargo xtask creature-lab <kind>[=count] ...` (`--days N`, `--floor BLOCK`, `--content DIR`; several kinds together show who hunts whom); runs `game_server`'s `creature_lab` example. What many of them cost, three runs side by side: `cargo xtask creature-lab <kind>=1000 --scene scattered\|packed\|panic\|maze\|farm` (`--seconds N`; with the machine idle) |
| World report (the whole world drawn and measured from its 2D fields: seas, ponds, distance to the sea, heights, biomes and which of them touch, cost; before committing a change of the land) | `cargo xtask world-report` (`--seeds 42,7`, `--against old-worldgen.ron` puts another settings file beside the content's, `--with PACK` adds what a pack changes of the land, `--out DIR`, default `target/world-report/`) |
| Atlas: a world's map in the browser (biomes, heights, climate, rock provinces, watersheds), its cave openings, its rare places, where creatures and bosses come, cuts through the land, the ores and the cost of its regions; two lands held against each other | `python tools/atlas/atlas.py` (`--with PACK`, `--against FILE or FOLDER` another `worldgen.ron` or another checkout, `--binary FILE` skips the build, `--port`; `tools/atlas/README.md`) |

## Measures

| Goal | Command |
|---|---|
| Fly benchmark (frame pacing, two builds) | `cargo build -p game --profile profiling --features debug_remote`, then `cargo xtask fly-bench target/profiling/game --label a` (one per build, alternately), then `cargo xtask fly-bench --compare target/fly-bench/fly-a-*.jsonl target/fly-bench/fly-b-*.jsonl`; skill `debug-running-game` |
| A world made to be measured (`perf/scenes/*.ron`: thousands of signals, lamps, pistons, water cells or items at work, one scene each, and `machines`, some of each) | `cargo xtask bench-world all` makes them once (`--worlds DIR`: copies to play in by hand), then `cargo xtask fly-bench <game> --suite` plays every one and prints them side by side, or `--world water --still --capture` one of them: each run begins from the same world. For flights, scene `land` (`bench-world land`, `--world land`): the generated land, its settings kept as they were that day |
| Where the time goes (ADR 0077: frames, server ticks, every system, threads, each chunk's way, in the ordinary `debug_remote` build) | `cargo xtask fly-bench ... --capture`, or F3+P (`game/capture`) in a running game; then `cargo xtask profile` (the last capture's summary; `--compare before.txt after.txt` what changed between two; `--query frames` and others in SQL, with Perfetto's `trace_processor_shell` in `target/tools/`; the timeline in `ui.perfetto.dev`) |
| Menu loop on the real game (title, options with the largest words, Solo, New world, Play, the inventory, leave, Play again, Delete, Quit; screenshots) | `cargo build -p game --features debug_remote`, then `cargo xtask menu-check target/debug/game` (opens the window about a minute: ask first; `--offscreen` opens none, ADR 0054); skill `debug-running-game` |
| Load test (ADR 0030: the `load_test` server and the bots, profiling build in `target/load-test`, pinned to separate cores, a verdict) | `cargo xtask load-test --bots 100 --threads 8 --seconds 180 --label crowd` (`--dry-run` shows the plan; the run folder is `target/load-test/runs/`; `--record` appends its numbers to `perf/history/<machine>.jsonl` and fails on a rise of more than a quarter over the earlier runs of the same plan); uses most of the CPU for minutes: ask first |
| Mesher bench | `cargo bench -p game_voxel --bench mesher` |
| Performance budgets (`perf/budgets.json`: each measured quantity, its source, budget, accepted debt and why; `reports/Performance regression tooling.md`) | `cargo xtask perf budgets --check` (in `cargo xtask ci`) |
| Performance gate (the owner's choice: by hand, after touching `game_voxel`, `game_worldgen`, light, meshing or streaming, before committing; ~2 min, machine idle, no compile running) | `cargo xtask perf gate` (the `gate` budgets' benches at high priority, judged against their budgets and the machine's last runs, a failure measured once more, the run recorded in `perf/history/<machine>.jsonl`); first time on a machine `cargo xtask perf calibrate`; a cost meant to stay `cargo xtask perf accept <id> --reason "..."`; the trend page of every machine's history `cargo xtask perf report` (`target/perf/index.html`, `LATEST.md`) |

## Disk and archives

| Goal | Command |
|---|---|
| The game as an archive for this system (executables of the `dist` profile, packs, every licence; published nowhere) | `cargo xtask dist` (`--check`, in `cargo xtask ci`: only judges what would go in; `--private`: licences not settled or changes not committed, never to share) |
| Free disk space (Cargo keeps every build variant forever: hundreds of GB) | `cargo xtask target-gc` removes the artifact folders no build touched for 3 days (`--keep-days N`, `--dry-run`) in every build folder of the repository: the workspace crates' units in the main one (`$CARGO_TARGET_DIR` or `target/`), in a side one (`target/<name>/`, `target-agents/`) every unit once nothing was built there for that long, and in `$CARGO_BUILD_BUILD_DIR` each working tree's folder the same way, whole once its tree is removed; a removed one that is needed again is rebuilt. See "Working trees and build folders" |

## Build folders

The rules are in `AGENTS.md`, "Working trees and build folders". Here is how it is set up, and why.

- **Why variants cost.** Each build variant of Bevy at opt-level 3 costs minutes of CPU and GBs of disk, and Cargo keeps every variant it ever built (`target/` reached 440 GB on 2026-12-22). Cargo's build lock makes concurrent builds wait for each other: one build at a time, which is what the CPU can take.
- **Where things go.** Final artifacts go to the folder `CARGO_TARGET_DIR` names, intermediates to a folder per working tree: `CARGO_BUILD_BUILD_DIR=$HOME/.cache/cargo-build/{workspace-path-hash}` (Cargo's `build.build-dir`, its template resolved per workspace path). On the owner's machine (Linux since 2026-12-23) they are `~/.cache/cargo-target/voxel-mmo` and `~/.cache/cargo-build/...`, on a btrfs disk, set in `.claude/settings.local.json` (`env`) for Claude Code; a session or a terminal without them exports both on every cargo command.
- **Why one shared intermediate folder is wrong.** Cargo's unit hashes for the workspace's own crates do not depend on the tree's path and freshness is by write time, so trees would build and test each other's code (it broke another session's Stop hook on 2026-12-22).
- **A new tree does not compile the dependencies again.** On the owner's machine `.git/hooks/post-checkout` (local, not versioned) shares another tree's compiled dependencies with it (reflinks) when `git worktree add` creates it, never the workspace's crates, which each tree compiles itself. A clone without the hook builds Bevy once per tree.
- **A worktree that Claude Code makes itself** (`EnterWorktree`) runs no git hook: before its first build, run the hook once from that worktree, `"$(git rev-parse --git-common-dir)/hooks/post-checkout" 0000000000000000000000000000000000000000 HEAD 1`.
- **Paths of the binaries.** Those the commands above name as `target/<profile>/...` (`game` for `fly-bench` and `menu-check`; `game.exe` on Windows) are then in `$CARGO_TARGET_DIR/<profile>/...`; results (`target/fly-bench`, `target/load-test/runs`, `target/codemap`...) stay in the repository's `target/`.
- **Feature sets that exist.** Each new combination of `-p` and `--features` is one more full Bevy build kept on disk. Today `cargo test`/`clippy`/`check --all-targets` and `cargo run -p game` already resolve different Bevy features (`game_sim`'s dev-dependency turns on `debug`), and `-p game_server`, `-p game_sim`, `-p game_net` and `-p game_bots` each resolve their own set. Check a new combination with `cargo tree -p <crate> [--features ...] -i bevy_ecs --depth 0 -f '{f}'` before making it a habit.
