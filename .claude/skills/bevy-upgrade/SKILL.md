---
name: bevy-upgrade
description: Covers the procedure for upgrading Bevy (for example 0.20 to 0.21) and its whole ecosystem in the MMO workspace. Includes checking that lightyear/replicon, bevy_mod_outline, bevy_vox_scene and the other crates are compatible, the grouped bump in workspace.dependencies and rust-toolchain.toml, the checklist drawn from the official migration guide, fixing crate by crate from the bottom up, tests with schedule shuffling, visual verification, and updating the docs and skills that quote APIs. Use when the user asks to move to a new version of Bevy or of the ecosystem, to update the Bevy dependencies, or when a dependency requires a newer Bevy version.
---

# Upgrade Bevy

Bevy ships a major version roughly every 3 to 5 months, each with about 80 migration items (0.18 in January 2026, 0.19 around June 2026, 0.20 on 2026-10-08). Bevy tracks the latest stable Rust release. An upgrade is done **in a dedicated PR**, with no functional change at all.

## 1. Prerequisite: is the ecosystem ready?

For each Bevy dependency in the root `Cargo.toml`, check on crates.io (*Dependencies* tab of the latest version) that it accepts the new version:

| Crate | Why it is blocking |
|---|---|
| `lightyear` (or `bevy_replicon` + backend) | networking: no game without it |
| `bevy_mod_outline` | outlines |
| `bevy_vox_scene` | MagicaVoxel models |
| any other `bevy_*` crate added since | — |

If a blocking crate is not ready: **we wait**. Note the date in the PR or an issue, and do not fork without an ADR. Networking often decides the timing of the upgrade.

## 2. Prepare

1. Dedicated branch `chore/bevy-0.XX`, clean tree, CI green at the start.
2. Read the release notes and the official migration guide: `https://bevy.org/learn/migration-guides/0-AA-to-0-BB/`.
3. Create `docs/upgrades/bevy-0.BB.md` with the list of guide items that **affect us**. For each one: `grep` in the code (renamed types, removed methods), checkbox, affected crate.
4. Identify silent behavior changes (which compile but change the result), the most dangerous ones. Examples from 0.20: weak ordering in built-in schedules, panics routed to the error handler, WESL shaders.

## 3. Do the bump

1. In `[workspace.dependencies]`, bump `bevy` and all the ecosystem crates **together**.
2. Bump `rust-toolchain.toml` if the new Bevy version requires a newer Rust.
3. `cargo update -p bevy` (and the others): the command asks for confirmation. Never touch `Cargo.lock` by hand.
4. `cargo tree -d | head -50`: check that there are not two Bevy versions left, which is the sign of an ecosystem crate that is not up to date yet.

## 4. Fix from the bottom up

Order: `game_sim`, then `game_net`, then `game_server`, then `game_client`. `game_voxel`, `game_protocol` and `game_persistence` have no Bevy and should not change.

For each crate:
```sh
cargo check -p game_sim --all-targets 2>&1 | head -60
```
- Fix following the guide, tick the checklist, commit per crate or per theme.
- No opportunistic refactoring, no `#[allow(deprecated)]` without a note in the checklist.
- An API name you cannot find: search the local docs (`cargo doc -p bevy --no-deps --open`) or the examples in the Bevy repository at the new tag, not from memory.

## 5. Verify

```sh
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo nextest run --workspace --locked
cargo test --doc --workspace
cargo xtask deps-check            # the server has not picked up a rendering feature
```
- `game_sim` tests with several schedule shuffle seeds (`debug` feature): the upgrade often changes the implicit order.
- Real launch: `cargo run -p game_server`, then `cargo run -p game_client --features dev`, connect, move, edit a block, outlines, fog. Read the client logs: shader errors only show up at runtime.
- Quick performance comparison (skill `performance-profiling`): server tick duration and client frame time, before and after.

## 6. Update the knowledge

- `grep -rn "0\.20" AGENTS.md crates/*/AGENTS.md docs .agents/skills`: update the versions and the quoted APIs.
- The skills that name Bevy APIs (`add-gameplay-system`, `toon-rendering`, `netcode-prediction`, `testing-strategy`): fix the names, then run `cargo xtask sync-skills`.
- ADR only if the upgrade forces a change of decision (for example switching network library because lightyear does not keep up).

## Pitfalls

- Upgrading Bevy without waiting for the network library: two Bevy versions in the graph, incomprehensible type errors ("expected `bevy_ecs::Entity`, found `bevy_ecs::Entity`").
- Mixing the upgrade with features: the PR becomes impossible to review and to revert.
- Relying on a tutorial or on memory for API names: they change with every version.
- Forgetting `rust-toolchain.toml`: CI fails on a Rust version that is too old.
- Not launching the client: broken shaders, black toon material, while `cargo check` is green.
