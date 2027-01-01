---
name: rust-workspace-conventions
description: Use when creating or modifying a Cargo.toml, adding a dependency or a crate, fixing a clippy error, choosing an error type, or wondering how to do in idiomatic Rust what you would do in C#. Covers workspace.dependencies, additive Bevy features, thiserror/anyhow, lints, newtypes, edition 2024.
---

# Rust workspace conventions

The workspace is flat (`crates/*`), with a virtual manifest, `resolver = "3"` and `edition = "2024"` (ADR 0001). The dependency rules between crates are in `AGENTS.md` and are checked by `cargo xtask deps-check`.

## 1. Adding an external dependency

1. Check that it is not already in `[workspace.dependencies]` of the root `Cargo.toml`.
2. If it is missing:
   - check on crates.io the date of the latest release, Bevy compatibility (`bevy ^0.20` range in its dependencies) and the license (allowed list in `deny.toml`);
   - rule out abandoned crates (known examples: `bincode`, `laminar`, `simdnoise`, `building-blocks`).
3. Declare it **only once** at the root:
   ```toml
   [workspace.dependencies]
   foo = { version = "1.2", default-features = false }
   ```
4. Inherit it in the crate that uses it, adding only the features you need:
   ```toml
   [dependencies]
   foo = { workspace = true, features = ["bar"] }
   ```
5. Check:
   ```sh
   cargo check -p <crate>
   cargo tree -p <crate> -i foo        # who pulls in foo, and which version
   cargo deny check                     # licenses, CVEs, duplicates, banned crates
   cargo xtask deps-check               # layering rules
   ```
6. If the `cargo add` command has to be run, it asks for confirmation (`ask` rule). Never edit `Cargo.lock` by hand.

Pitfalls:
- **Features are additive** across the whole graph. A feature enabled by a single crate is enabled everywhere that crate is compiled together with the others. This is why Bevy is declared `default-features = false` at the root: the server must never pull in `bevy_render`.
- A workspace dependency **cannot** be `optional = true` at the root. Put `optional` on the crate side.
- Rust 1.100 enables `cargo::unused_dependencies` (warn): a dependency that is declared but unused gives a warning. Only declare it when you start using it.
- `[dev-dependencies]` for test crates (proptest, insta, divan): they do not end up in the binaries.

## 2. Creating a crate

1. Before creating one, ask yourself whether it is really needed. A module in an existing crate is often enough. A new crate is justified by a dependency boundary (for example "without Bevy") or by compile time.
2. Create `crates/<name>/` (folder = exact crate name, `game_` prefix) with `src/lib.rs` or `src/main.rs`.
3. Minimal `Cargo.toml`:
   ```toml
   [package]
   name = "game_xxx"
   description = "One sentence."
   version.workspace = true
   edition.workspace = true
   rust-version.workspace = true
   license.workspace = true
   publish.workspace = true

   [lints]
   workspace = true
   ```
4. Add it to `[workspace.dependencies]` (`game_xxx = { path = "crates/game_xxx" }`) if other crates use it.
5. Update the workspace map in `AGENTS.md` and `docs/ARCHITECTURE.md`, and the dependency rules in `crates/xtask/src/main.rs`: the crate's row in `ALLOWED_DEPS` (the workspace crates it may depend on, the map's "May depend on" column) and, if needed, `FORBIDDEN_DEPS` (external crates it must not pull in). `cargo xtask deps-check` refuses a workspace crate without a row.
6. Create `crates/<name>/AGENTS.md` (local rules, short) and `crates/<name>/CLAUDE.md` containing `@AGENTS.md`.
7. Check: `cargo check --workspace && cargo xtask deps-check`.

## 3. Errors: no exceptions, `Result`s

| Context | Tool | Example |
|---|---|---|
| Library (`game_protocol`, `game_voxel`, `game_persistence`) | `thiserror`: typed error enum | `DecodeError::TrailingBytes(usize)` |
| Binary, tests (`xtask` is std only: `Result<T, String>`) | `anyhow::Result` + `.context("…")` | `load_config().context("reading server.ron")?` |
| Bevy system | the system returns `Result` | `fn sys(q: Query<…>) -> Result { let x = q.single()?; Ok(()) }` |

Rules:
- No `unwrap()`/`expect()`/`panic!` in `game_protocol`, `game_server`, `game_persistence` (lints `clippy::unwrap_used`/`expect_used`/`panic`, warnings locally and blocking in CI). Tests are exempt through `clippy.toml`.
- Replacement idioms:
  ```rust
  let Some(editor) = editor else {
      return Err(EditRejection::NoPlayer);
  };
  let chunk = world.chunk(pos).ok_or(EditRejection::NotLoaded(block))?;
  let n = u8::try_from(len).map_err(|_| MyError::TooLong { max: 255, got: len })?;
  ```
- An `unwrap` is acceptable only if the invariant is proven locally and documented, and only outside the crates above. It then takes the form `#[expect(clippy::unwrap_used, reason = "…")]`. `#[expect]` warns on the day it becomes unnecessary, which `#[allow]` does not.
- Since Bevy 0.20, a panic in a system goes through the error handler instead of crashing. That is no reason to panic: the server configures a handler that logs.

## 4. Lints

- The configuration is in `[workspace.lints]` of the root `Cargo.toml`. Test allowances are in `clippy.toml`.
- **Warning**: a `clippy.toml` in a crate (for example `crates/game_sim/clippy.toml`) **replaces** the root one instead of extending it. Copy the root keys.
- `unsafe_code = "forbid"` cannot be overridden with `#[allow]`. For the exception, see INV-07 in `docs/INVARIANTS.md` (dedicated crate, ADR).
- To disable a lint locally: `#[expect(clippy::xxx, reason = "why")]`, as close as possible to the code concerned, never at crate level without an ADR.
- Common Bevy warnings already allowed: `type_complexity`, `too_many_arguments`. The crates with few or no systems (all but the client, the server, the bots and `game`) turn `too_many_arguments` on again at the top of their `lib.rs`: past seven, give the reason in an `#[expect]`, and group parameters in a struct only when they are one thing.

## 5. Types: fail at compile time rather than at run time

- **Newtypes** for each value space: `struct ChunkPos { x, y, z: i32 }`, `struct Tick(u32)`, `struct PlayerId(NonZeroU32)`, `struct BlockId(u16)`. Mixing up a chunk position and a block position becomes a compile error.
- Private constructors + `fn new(…) -> Result<Self, _>` to guarantee an invariant (example: `BoundedText<const MAX: usize>`).
- `#[must_use]` on functions where ignoring the result is a bug.
- Exhaustive `match` on protocol enums, **without** a `_ =>` arm and **without** `#[non_exhaustive]`: adding a variant must break the compilation of every handler.
- `BTreeMap` rather than `HashMap` when iteration order affects a result (mandatory in `game_sim`).

## 6. Edition 2024: what is surprising

- `std::env::set_var`/`remove_var` are `unsafe`, so they are forbidden here. Pass configuration explicitly.
- Temporaries in an `if let` are dropped earlier, and `impl Trait` in return position captures all lifetimes in scope (control it with `use<..>`).
- `gen` is a reserved keyword. `unsafe extern` blocks and `#[unsafe(no_mangle)]` attributes are the new form.
- Rust 1.100: the `!` type can be used everywhere (`Result<T, !>` for an infallible path), and `core::mem::DropGuard` runs cleanup code on scope exit.

## 7. Pointers for a C#/.NET developer

| C# | Rust here |
|---|---|
| `class` with methods | `struct` + `impl`; shared behavior goes through a `trait` (≈ interface) |
| Exceptions | `Result<T, E>` + `?`; `panic!` = bug, not control flow |
| `null` | `Option<T>`; `let Some(x) = … else { … }` |
| GC, references everywhere | ownership: a value has one owner, you lend it with `&` (read) or `&mut` (exclusive write) |
| `async/await` + `Task` | `async` + tokio on the services side (DB, login); **never** in the tick's Bevy systems |
| Orleans grains | non-spatial entities (profile, guild, chat) = tokio tasks + channels; spatial world = Bevy ECS in a single process |
| DI container | Bevy plugins + `Resource` |
| `.csproj` / `.sln` | crate / workspace |
| NuGet `PackageReference` | `[workspace.dependencies]` + `dep.workspace = true` |
| xUnit / FsCheck / Verify | `#[test]` + nextest / proptest / insta |

When you use a non-obvious idiom (explicit lifetime, `Arc<Mutex<_>>`, generic trait, `impl Trait`), explain it in one or two sentences in the commit message.

## Final check

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo nextest run --workspace --locked
cargo xtask deps-check
cargo deny check
```
