# Shipping the game as one pack among others

All content (blocks, items, recipes, mobs) must live in RON files grouped into **packs**, the base game being the `core` pack, loaded by exactly the same code as mods. The Rust engine keeps only flat tables indexed by `BlockId`, built at startup. Three identities coexist for a block: the **namespaced name** (`core:stone`), the stable identity in files; the **world id**, assigned once and for all in a name→id table persisted per world and append-only; and the **flags** in tables (`solid`, `opaque`, `breakable`…), the only thing read by `game_sim` and the mesher. By taking `BlockId` = world id, the chunk blobs of ADR 0005 stay unchanged: no palette has to be remapped on load, and a block whose pack has disappeared keeps its id and its name under an **"unknown" substitute** that comes back as is if the pack comes back. The server sends the client a **registry snapshot** (definitions in id order, checked by a content hash in the handshake) and never sends it code. Scripted behaviour runs **on the server side only**, in **wasmtime** (Cranelift x86-64, fuel, `StoreLimits`, no WASI), behind a narrow "event → commands" API whose commands Rust systems validate and then apply. Running mod code in prediction is technically possible with deterministic Wasm, but no shipped game does it according to the sources consulted: it is an exception to postpone, with its own ADR. The work starts with the data registry that replaces the five current placeholders, then packs, persistence and network synchronisation; the scripting runtime comes last.

## A block has three identities: the name, the world id, the flag in a table

### What Minecraft and Luanti do, and why we follow them

The two serious references **never persist a raw runtime numeric id**. Minecraft writes block state **names** into the palette of each chunk section, and `data` only contains indices into that palette ([minecraft.wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)). Its numeric block and item ids are hard-coded in the client and "can and often do change between versions". For registries driven by data packs, on the other hand, "The ordering of the entries in the Entries array defines the numeric IDs" of the session, sent to the client during the configuration phase, and "If an entry is not mentioned in a Registry Data packet, it will not exist in the game session" ([minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)). Luanti assigns its `u16` content ids as registration goes, and they are only guaranteed "throughout execution of the mod" ([Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). On disk, each 16³ mapblock embeds its own id→name table ([Luanti world_format.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/world_format.md)), and on load `correctBlockNodeIds` rewrites each id. An unregistered name goes through `allocateDummy(name)`, which keeps the name, so nothing is lost in the rewrite ([luanti src/mapblock.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapblock.cpp)).

A game whose blocks are data must apply to blocks what Minecraft reserves for its dynamic registries. Veloren, the reference Rust project, keeps its block types in a `#[repr(u8)]` enum so that `is_fluid` is a simple bit test, "a very common operation used in meshing that could do with being *very* fast" ([veloren block.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/block.rs)). Flat `Vec<BlockFlags>` tables indexed by `BlockId` give the same speed (one indexed access plus a mask) while staying data-driven. We therefore get Veloren's speed and Luanti's flexibility.

### The world table becomes the `BlockId` space

The notes leave two options open: names in the palette of each chunk (Minecraft), or a name→id table per world with a palette remap on load. A simpler variant dominates both of them for this project: **the runtime `BlockId` is directly the id of the world table**. At startup, the server reads the persisted table, keeps every existing id, appends new names at the end in a deterministic order (pack load order, then sorted by name; never the order of a `HashMap`, invariant 5), and never reuses an id. Concrete consequences:

- The ADR 0005 codec (palette of `u16`, canonical encoding, insta snapshots) does not change. No chunk is remapped on load.
- `BlockId::AIR = 0` remains the only fixed id, reserved for `core:air`.
- A name whose pack has disappeared keeps its id. The registry gives it the **"unknown" substitute** definition (solid, opaque, unbreakable, not placeable, magenta colour), modelled on Luanti's `CONTENT_UNKNOWN` and `"unknown"` item ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). The name stays in the table, so putting the pack back restores the content without a migration.
- A rename goes through an **alias** in the data (`"old:name" -> "new:name"`), like Luanti's `core.register_alias`, "for maintaining backwards compatibility" ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). At startup, the alias points the new name at the old one's id.

The limits of this choice are known. There is **a single world per server process**, since two worlds have two tables. The ceiling is **65,535 names over the whole life of the world**, since ids are never reused (engineering estimate: largely enough for a solo developer; to watch if third-party mods arrive en masse). Finally, the "global registry" semantics written in ADR 0005 and in `GLOSSARY.md` become "per-world registry", which requires an ADR. **Items in the SQL database** follow a simpler rule: the item row stores the type's **name** (`text`), not an id. The overhead is negligible for relational rows, and it is exactly what Minecraft does with its components, where the stack only stores its differences from the type's default values ([minecraft.wiki, Data component format](https://minecraft.wiki/w/Data_component_format)). Numeric ids are only used where size matters: chunk blobs and the network.

### The five current placeholders and what replaces them

| Current placeholder | Replacement |
|---|---|
| `BEDROCK = BlockId(u16::MAX)` in `crates/game_sim/src/edit.rs` | A `core:bedrock` block with `breakable: false, placeable: false` in the `core` pack; the constant disappears, tests build a test registry |
| `is_breakable` / `is_placeable` (same file) | `registry.flags(id)`; an id missing from the registry (`.get(id)` returns `None`, invariant 3) is refused with a typed error, which the current comment admits it cannot do ("unknown ids cannot be rejected yet") |
| `is_solid` = "solid = not air" in `crates/game_sim/src/collision.rs` | `SOLID` flag (the unknown substitute is solid, so that a player does not fall through the content of a removed mod) |
| `is_opaque` in the `game_voxel` mesher (`ponytail:` comment on water, glass and foliage) | `OPAQUE` flag; the mesher receives `&BlockRegistry` (or the slice of flags) |
| `block_color` and `GRASS`/`DIRT`/`STONE`/`SAND = BlockId(1..4)` in `game_client` (`chunks.rs`, `demo_world.rs`) | `color` field of the definition, on the visual side; the demo world resolves `core:grass` etc. at startup via `registry.id_of(name)` |

### The format: RON, unknown fields refused, two-pass validation

**RON** is the natural choice: it maps Rust enums and structs directly, accepts comments and returns errors with line and column (`SpannedError`, `Position { line, col }`), at version 0.12.3 ([docs.rs ron SpannedError](https://docs.rs/ron/latest/ron/error/struct.SpannedError.html); [crates.io ron](https://crates.io/crates/ron)). Veloren already uses it via `assets_manager` ([veloren assets lib.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/assets/src/lib.rs)). TOML 1.x remains defensible for flat files, but nested enums are verbose in it. JSON is only worthwhile with a `schemars` schema for autocompletion in the editor ([schemars README](https://raw.githubusercontent.com/GREsau/schemars/master/README.md)). YAML is to be avoided, because `serde_yaml` and `serde_yml` are deprecated ([crates.io serde_yml](https://crates.io/crates/serde_yml)). All content structs carry `#[serde(deny_unknown_fields)]`: a typo in a field must produce an error, not a silent default value. `#[serde(default)]` gives the values of a standard full cube, which is enough to replace inheritance.

Validation happens in two passes. Serde checks syntax and types, with the position. A hand-written Rust pass then checks the cross-cutting rules:

- names matching `^[a-z][a-z0-9_]*:[a-z0-9_/]+$`;
- namespace equal to the pack id;
- no duplicates;
- at most 65,535 entries;
- existing cross-references (a recipe that cites an unknown item, for example).

This pass **collects all errors** into a `thiserror` error instead of stopping at the first. `garde`/`validator` are superfluous for a dozen rules. At the start we set aside Vintage Story-style variants (`variantgroups`, wildcard `…ByType` ([VS wiki, Registry Object JSON Parsing](https://wiki.vintagestory.at/Modding:Registry_Object_JSON_Parsing))) and `parent` inheritance: we will add them when a real family (16 wools, planks per wood species) justifies them.

### Where each piece lives in the crate map

The repository's rules settle almost everything: `game_voxel` and `game_protocol` forbid Bevy, `game_sim` forbids I/O. The **types** of the block registry (`BlockFlags`, `BlockRegistry`, substitute definition) go into `game_voxel`, since the mesher needs them and `game_voxel` depends on nothing. The flags are hand-written `u8` constants, without the `bitflags` crate. Pack **parsing** (RON, manifests, dependency resolution, id assignment, hash) is pure logic, shared by the server and the client; it deserves a new crate without Bevy, `game_content` (depends on `game_voxel`), created as soon as items and recipes arrive, which have nothing to do in `game_voxel`. This new crate changes the map of ADR 0001 and `cargo xtask deps-check`, so it requires an ADR. **File reading** stays in the binaries (`game_server`, `game_client`), which pass a `&str` to the pure functions. `game_sim` receives the built registry as a `Resource` and only reads it. `game_persistence` stores the world table. Bevy hot reload (`file_watcher`, "limited uses in published games" ([docs.rs bevy::asset](https://docs.rs/bevy/latest/bevy/asset/index.html))) is reserved, in dev, for client visuals: reloading gameplay data online would change the `BlockId`s and the prediction under the client's feet.

## The `core` pack goes through the same path as mods

### A six-field manifest is enough

All the engines studied share the same skeleton: a folder or an archive, a small manifest, a namespace equal to the mod id, and the base game shipped as the first pack. Luanti loads "games" that are collections of mods ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). Minecraft's vanilla features come from a built-in data pack ([minecraft.wiki, Data pack](https://minecraft.wiki/w/Data_pack)). Factorio makes `base` the default dependency ([Factorio Mod structure](https://lua-api.factorio.com/latest/auxiliary/mod-structure.html)). At Vintage Story, mods depend on `"game"` and `"survival"` ([VS wiki, Modinfo](https://wiki.vintagestory.at/Modding:Modinfo)). Hytale sums up the philosophy: "we built the game with the tools that we deliver with the game" ([Hytale Modding Strategy](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)).

A six-field `pack.ron` covers what these systems have in common:

- `id`, in the format `[a-z][a-z0-9_]*`, which also serves as the namespace (`id:thing`);
- `version` in semver;
- a display name;
- `depends` and `optional_depends` with semver ranges;
- `api_version`, the version of the scripts' host API, distinct from `PROTOCOL_VERSION`.

We set aside Vintage Story's `side`/`requiredOnClient` field ([VS wiki, Modinfo](https://wiki.vintagestory.at/Modding:Modinfo)). Here, the client never loads a pack itself: it receives the server's snapshot, so the question "is this mod required on the client?" does not arise. We also set aside the per-pack `networkVersion`, since the content hash already detects any difference. The repository's `content/core/` folder contains `pack.ron`, `blocks.ron` and later `items.ron` and `recipes.ron`; a third-party pack has the same shape.

### Load order, namespacing and overrides

The load order is a **topological sort on dependencies, with ties broken by pack id**, like Factorio ("dependencies first and their internal names second" ([Factorio Data lifecycle](https://lua-api.factorio.com/latest/auxiliary/data-lifecycle.html))). Same set of packs ⇒ same order ⇒ same new ids ⇒ same hash. A cycle, a missing dependency or an out-of-range version stops the server with the complete list of errors (for optional dependencies, a warning is enough, as Fabric distinguishes ([fabric.mod.json spec](https://wiki.fabricmc.net/documentation:fabric_mod_json_spec))).

Namespacing is **enforced by the loader**: a pack only registers `its_id:*` names. This is Luanti's rule, "to prevent conflicting names from corrupting maps" ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). To override another pack's name, a pack must **declare a hard dependency** on that pack, like Luanti's `:` prefix. The override then replaces the whole definition, and the last pack in the order wins, like Minecraft data pack files. Vintage Story's RFC 6902-style structured patches "significantly improve mod interoperability", but they have their pitfalls ("Patching the patches does not work" ([VS wiki, JSON Patching](https://wiki.vintagestory.at/Modding:JSON_Patching))). They are only worth their cost with an ecosystem of third-party mods that touch the same definitions: we set them aside for now. Mergeable collections (tags, tool groups) merge by default, like Minecraft tags that "merge their content with the files loaded from earlier packs" unless `"replace": true` ([minecraft.wiki, Data pack](https://minecraft.wiki/w/Data_pack)).

### Items, recipes, mobs: the same mould, later

Items follow the Minecraft model: the definition carries the default values (`max_stack`, `places_block: Option<name>`, tags), the instance in the database only stores its differences ([minecraft.wiki, Data component format](https://minecraft.wiki/w/Data_component_format)). Recipes only reference names, validated in the cross-reference pass. Mobs are declarative definitions (AABB size, fixed-point speed, loot table) whose behaviour stays in Rust or in server script. None of these registries is useful before the inventory and NPCs exist. The plan therefore introduces them when those workstreams start, not before.

## The client receives data, never code

### The content hash separates the protocol from the data

Engines separate the protocol version (the code) from the content set (the data). Minecraft's vanilla data pack can change without a protocol version bump, and `Known Packs` carries a pack version ([minecraft.wiki, Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)). Hytale shows the opposite limit: a change of content schema can force a protocol bump, and its update notes warn that "anything pointing at the old ids no longer resolves" after renames ([Hytale Update 7](https://hytale.com/news/2026/10/modder-facing-patch-notes-update-7)). For this project:

- `PROTOCOL_VERSION`, governed by ADR and golden-tested, only moves if the **format** of messages changes.
- The handshake gains a `content_hash: [u8; 32]` field, the hash of the canonical postcard serialisation of the registry snapshot.
- The server builds this snapshot in id order, from `Vec`/`BTreeMap`, so the hash is reproducible and also usable in determinism tests.

### A registry snapshot, cached by hash

Luanti sends the client all node definitions in a single zstd-compressed blob (`TOCLIENT_NODEDEF`, `TOCLIENT_ITEMDEF`), and its mods "are contained and ran solely on the server side. Definitions and media files are automatically transferred to the client" ([Luanti networkprotocol.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/networkprotocol.h); [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). This is the model to copy, because prediction requires it: `game_sim` runs on both sides, so the client must have **exactly** the same block flags as the server. The safest is for it to receive them from the server instead of re-reading them from its own files. The minimal flow:

1. The client announces the `content_hash` of the last snapshot it has in cache.
2. If they differ, the server sends `RegistrySnapshot`, zstd-compressed: the definitions in id order (name, flags, colour, and later texture key), with a **total size declared up front**.
3. The client checks the size, decodes without panicking (typed error), recomputes the hash, builds its `BlockRegistry` and writes the snapshot to `cache/content/<hash>.bin`.
4. The client sends `Ready`, and the game starts.

Minecraft's "Known Packs" mechanism, where a client already equipped with the `core` pack avoids receiving its data ([minecraft.wiki, Registry data](https://minecraft.wiki/w/Java_Edition_protocol/Registry_data)), is a needless optimisation at the start. A snapshot of a few hundred blocks weighs a few tens of KiB (unmeasured estimate), and the hash cache makes subsequent connections free.

On the lightyear side, this assumes a client "loading content" state before replication, and a dedicated reliable channel or pre-game messages. The notes do not cover how lightyear 0.31 handles custom handshake data: this is **to be verified** before writing the ADR. A new channel requires in any case an ADR, `PROTOCOL_VERSION` + 1, a changelog entry and a golden (invariant 6). A `BlockId` received from the client, for example in `Edit::Place`, is validated by `registry.get(id)` on the server side, never indexed directly (invariant 3).

### Binary assets come later, with declared caps

As long as the toon style relies on one colour per block, the snapshot is enough. When textures, sounds or models arrive in third-party packs, we will take up Luanti's protocol:

- `TOCLIENT_ANNOUNCE_MEDIA` lists the files with one hash per file;
- the client only requests the hashes missing from its cache;
- the server sends the files in compressed batches;
- an optional HTTP mirror (`remote_media`) can offload the game server ([networkprotocol.h](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/networkprotocol.h); [Luanti settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)).

The safeguards come from Luanti and Hytale. Only **allowlisted** formats travel (Luanti: png/jpg/tga, ogg, glTF… "Other formats won't be sent to the client"). Each file and the total are **capped and declared up front**: Hytale now requires the server to "declare the true asset size in `AssetInitialize`", the client cuts off any server that sends more than declared, and an asset is capped at 256 MiB ([Hytale Update 7](https://hytale.com/news/2026/10/modder-facing-patch-notes-update-7)). Luanti, for its part, does not handle files beyond about 16 MB ([lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)). Finally, the hash is checked **before** caching. Sending happens outside the tick (invariant 8).

What never travels to the client is code. Hytale says it bluntly: "we don't intend to support any client mods", so that a player joins a modded server "without downloading external mods or juggling client packs" ([Hytale Modding Strategy](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)). Luanti keeps its client mods disabled by default and labelled experimental ([settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)).

## wasmtime on the server side, behind an event → commands API

### Runtime comparison as of 7 December 2026

| Option | Isolation | CPU / memory limit | Determinism | Windows | Verdict |
|---|---|---|---|---|---|
| **wasmtime** 51.0.1 | Wasm sandbox; 2 critical escapes in April 2026 (Winch, Cranelift aarch64), **Cranelift x86-64 not affected** | Fuel ("completely deterministic") or epochs (~10% slowdown); `StoreLimits` | Explicit settings: canonicalised NaNs, deterministic relaxed SIMD, fuel | `x86_64-pc-windows-msvc` Tier 1 | **Chosen for the server** |
| **wasmi** 2.0.5 | Interpreter, two external audits | Built-in fuel | "deterministic execution" claimed | Pure Rust | Kept in reserve for a possible predicted Wasm |
| **extism** 1.41.0 | wasmtime | Limiters and timers | Those of wasmtime | — | Set aside: depends on `wasmtime ^49`, lagging behind the pace of fixes |
| **mlua 0.12 + Luau** | Sandbox designed for hostile code, "not formally proven" | `set_interrupt`, `set_memory_limit`; memory **unlimited by default** | All numbers `f64` | C/C++ code via unsafe | Credible alternative, bad for prediction |
| **Rhai** 1.27 / **Rune** 0.14 | Pure Rust, operation limits | Budgets, size limits | Rhai `only_i32` + `no_float` | Pure Rust | Simpler to embed, no multi-language tooling |
| **bevy_mod_scripting** 0.24 | Reflective access to any `Reflect` component | `tick_budget` in steps, not in time | Non-deterministic `pairs` order | — | Set aside: the opposite of a capability-based API |
| Rust dylib (`abi_stable`) | None, assumes "a benign source" | None | — | — | Rejected |
| wasvy 0.0.11 / oxeon 0.0.14 | wasmtime | — | — | — | Too young (0.0.x) |

Sources for the table: [wasmtime tiers](https://docs.wasmtime.dev/stability-tiers.html), [wasmtime interrupting](https://docs.wasmtime.dev/examples-interrupting-wasm.html), [wasmtime deterministic execution](https://docs.wasmtime.dev/examples-deterministic-wasm-execution.html), [Bytecode Alliance advisories 2026-04-09](https://bytecodealliance.org/articles/wasmtime-security-advisories), [wasmi README](https://github.com/wasmi-labs/wasmi), [extism runtime Cargo.toml](https://github.com/extism/extism/blob/main/runtime/Cargo.toml), [docs.rs mlua](https://docs.rs/mlua/latest/mlua/struct.Lua.html), [Luau sandboxing](https://luau.org/sandbox), [docs.rs rhai](https://docs.rs/rhai/latest/rhai/), [rune README](https://github.com/rune-rs/rune), [BMS releases](https://github.com/makspll/bevy_mod_scripting/releases), [BMS pipeline](https://makspll.github.io/bevy_mod_scripting/ScriptPipeline/pipeline.html), [abi_stable README](https://github.com/rodrimati1992/abi_stable_crates), [wasvy](https://docs.rs/crate/wasvy/latest), [oxeon](https://docs.rs/oxeon); versions read from the crates.io API on 2026-12-07.

### Why wasmtime wins, and how to configure it

wasmtime is the only runtime that ticks all of isolation, CPU and memory limits, documented determinism settings and Tier 1 Windows support, which is useful since development happens on Windows. Its release policy is explicit: one major version on the 20th of each month, and the versions **divisible by 12 are LTS maintained for 24 months**, with security fixes backported to all supported versions ([wasmtime release policy](https://docs.wasmtime.dev/stability-release.html)). The April 2026 fixes came out in 43.0.1, 42.0.2, 36.0.7 and 24.0.7, which confirms that 24 and 36 are LTS ([Bytecode Alliance](https://bytecodealliance.org/articles/wasmtime-security-advisories)). We deduce that 48 would be the current LTS, but this is **a deduction, to be verified** before pinning a version.

Luau is the honest alternative: it is the only Lua dialect whose sandbox is designed for hostile code (read-only globals, bytecode refused). Its own documentation nevertheless admits that it is "not formally proven", that isolation within one VM is not guaranteed and that memory is not limited by default ([Luau sandboxing](https://luau.org/sandbox)). PUC Lua and LuaJIT have a history of escapes through malicious bytecode, to the point that Peter Cawley concludes that "Lua should be sandboxed at the operating-system-process level" ([corsix.org](http://www.corsix.org/content/malicious-luajit-bytecode)). bevy_mod_scripting gives scripts reflective access to any `Reflect` component ([BMS book](https://makspll.github.io/bevy_mod_scripting/)): this is convenient solo, but it is the opposite of a capability-based API on a server exposed to the Internet. Its removal of the Rhai backend between 0.22 and 0.24 also shows that a language can disappear between two minor versions ([BMS releases](https://github.com/makspll/bevy_mod_scripting/releases)).

The chosen configuration, with the reason for each choice:

- **Cranelift on x86-64, never Winch.** The two critical escapes of April 2026 targeted Winch and Cranelift aarch64, and "Users of Cranelift on x86-64 were not affected by either".
- **No WASI.** Capabilities only go through explicit, read-only host functions (`get_block`, `block_name`).
- **One `Store` per mod, with `StoreLimits`.** `memory_size` is unlimited by default ([docs.rs StoreLimitsBuilder](https://docs.rs/wasmtime/latest/wasmtime/struct.StoreLimitsBuilder.html)), so an explicit cap is needed, for example 64 MiB.
- **Fuel per hook call.** It is deterministic, so a mod that exceeds its budget exceeds it at the same place in tests on Windows and in production on Linux, without a timer thread. Epochs are cheaper but depend on real time. The overhead of fuel is not quantified anywhere in the sources: **to be measured**.
- **A "core" Wasm ABI rather than the component model.** The host writes the event in postcard into linear memory, and the guest returns a list of commands in postcard. This stays consistent with ADR 0004, avoids the component model's string transcoding (a hot spot of the 2026 advisories), and keeps the door open to wasmi, which does not support components. The price is real: wit-bindgen offers typed, versioned interfaces, and guests in **C# (native AOT)**, Go or C/C++ in addition to Rust ([wit-bindgen README](https://github.com/bytecodealliance/wit-bindgen)), which will appeal to a .NET developer. This trade-off is settled in the ADR.
- **A trap disables the mod and logs, never a server panic.** A trap covers exhausted fuel, exceeded memory or unreadable commands (invariant 3).

### The narrow API: events in, validated commands out

A hook has the shape `on_block_broken(BlockPos, BlockId, PlayerId) -> Vec<Command>`. The commands (`SetBlock`, `SpawnEntity`, `GiveItem`…) are **not** executed by the script: a server Rust system validates them (world bounds, maximum number of commands per call, existing block name), then applies them through the same paths as the rest of the game. Items go through the transactional path of invariant 7. This split extends the invariant "the client sends intents", here "the mod returns intents", and it remains auditable by the `server-authority-review` skill. Luanti's Modding Book draws the same lesson on the security side: "never trust the user", and recheck permissions in the handler ([Luanti Modding Book – Security](https://rubenwardy.com/minetest_modding_book/en/quality/security.html)).

That leaves invariant 8 (nothing blocking in the tick). A fuel-bounded hook is pure computation, without I/O. Running it in the tick with a **total budget per tick** is defensible, but it is a clarification of the invariant that must be written in the ADR. Heavy work (worldgen features, for example) goes into tasks outside the tick.

## Mod code stays out of prediction, unless an explicit ADR says otherwise

All the references consulted keep mod **logic** on the server side. Hytale only has server Java plugins. Paper plugins only run on the server ([Fabric wiki, server-side mods](https://wiki.fabricmc.net/serverside-mods)). Roblox states that the client's role "is to render the world and send user input to the server" ([Roblox security tactics](https://create.roblox.com/docs/scripting/security/security-tactics)). Vintage Story is the exception: its C# mods run on both sides, but they are trusted DLLs, not isolated code ([VS wiki, Server-Client Considerations](https://wiki.vintagestory.at/index.php/Modding:Server-Client_Considerations)). Factorio shows the price of the other path: in lockstep, "All game instances need the installation of exactly the same game-versions and mods" ([Factorio wiki Multiplayer](https://wiki.factorio.com/Multiplayer)). **No source describes a shipped game that runs third-party mod code in client prediction.**

The default choice is therefore clear. A mod influences prediction **only through declarative data**: block flags, and later properties such as `friction` or `bounce` in fixed point, read by Rust systems of `game_sim`. When a scripted effect (a block that explodes when broken, for example) is not predicted, the client is wrong for one round trip, then replication corrects it. This is the behaviour of Roblox, Hytale and Paper. When a mod needs a predicted behaviour, the right answer is almost always to widen the declarative vocabulary rather than run its code on the client.

If one day code really must run in `game_sim`, the recipe is known, but it is heavy:

- **Byte-identical modules** on the client and the server, included in the content hash. This is an exception to the "never code to the client" rule.
- **A deterministic runtime.** Either wasmi on both sides, or wasmtime with fuel, `cranelift_nan_canonicalization`, relaxed SIMD deterministic or disabled, non-growable or pre-reserved memory, and `memory_init_cow` disabled ([wasmtime deterministic execution](https://docs.wasmtime.dev/examples-deterministic-wasm-execution.html)).
- **An integer-only ABI**, which reflects the i32 at 1/4096 rule of ADR 0007.
- **Deterministic fuel exhaustion**: same budget, same trap point.

Luau is poorly suited to it (all numbers are doubles, and `pairs` is not deterministic according to BMS). wasmi has a clear advantage there: an interpreter has the same semantics on all client CPUs and does not risk the JIT compilation bugs specific to aarch64. Yet Apple Silicon clients are aarch64, and `aarch64-apple-darwin` is only Tier 2 in wasmtime ([wasmtime tiers](https://docs.wasmtime.dev/stability-tiers.html)). The "core" ABI chosen above keeps this door open at no cost today.

## Decisions to record in ADRs (status "Proposed")

| ADR | Decision | Why an ADR |
|---|---|---|
| 0009 Data-driven content | Namespaced registry; `BlockId` = id of the append-only world table, `AIR = 0` fixed; unknown substitute (solid, unbreakable, keeps the name); aliases; RON + `deny_unknown_fields`; `core` pack; SQL items stored by name | Changes the "global registry" semantics of ADR 0005 and the glossary; freezes a disk format |
| 0010 `game_content` crate | New crate without Bevy (depends on `game_voxel`) for packs, manifests, id assignment and the hash | Modifies the map of ADR 0001 and `cargo xtask deps-check` (can be merged into 0009) |
| 0011 Packs and manifest | `pack.ron` (id, semver version, dependencies, `api_version`); topological sort with ties broken by id; enforced namespace; override only with a hard dependency, whole definition, last one wins; no patches | Public contract for mod authors |
| 0012 Content synchronisation | `content_hash` in the handshake; `RegistrySnapshot` postcard + zstd; caps declared up front; client cache by hash; hash algorithm; pre-game state or dedicated lightyear channel; later, allowlisted assets | New channel or handshake semantics (invariant 6) |
| 0013 Scripting runtime | wasmtime (Cranelift x86-64, pinned LTS), no WASI, `Store` + `StoreLimits` per mod, fuel per call, core ABI + postcard (or component model/WIT), event → commands API, per-tick budget | New major dependency; clarifies invariant 8; versioned host-guest contract |
| Later, if needed | Shared and predicted mod code in `game_sim` (wasmi or deterministic wasmtime) | Exception to "no code to the client" and constraints of ADR 0007 |

The SQL migrations (`block_names`, `world_packs`) follow the `persistence-change` skill, and they fall under ADR 0009 rather than a separate ADR.

## Unverified or deduced claims

| Claim | Status |
|---|---|
| 48 is wasmtime's current LTS | Deduced from the "divisible by 12" rule, not read |
| Two new Cranelift ARM64 escapes in October 2026 (CVE-2026-115889, CVE-2026-115893) | Secondary sources ([SOCRadar](https://socradar.io/blog/wasmtime-sandbox-escape-cranelift/)); primary GHSAs not read |
| Spectre mitigations would block CVE-2026-34971 | Third-party mirror ([JLSEC-2026-1360](https://security.julialang.org/advisories/JLSEC-2026-1360/)), in tension with the critical note |
| wasmi 2.0 about 2.2 times faster than 1.x | Secondary aggregator ([zeli.app](https://zeli.app/story/49521031)) |
| Overhead of fuel compared with epochs, cost of a host-guest call, throughput of wasmi versus wasmtime | No measurement found |
| Handling of custom handshake data and of a pre-game state in lightyear 0.31 | Not covered by the notes |
| Size of a registry snapshot of a few hundred blocks (tens of KiB); 65,535-name ceiling sufficient | Engineering estimates |
| Versions of `semver`, of a hash crate (`blake3` or `sha2`) and of `json-patch` | Not verified; these crates are not yet in `[workspace.dependencies]` |
| Bevy 0.20 compatibility of `bevy_asset_loader` 0.28.1 | Not verified (`bevy_common_assets` 0.18 is) |
| Exact names of Rhai's limits API (`set_max_operations`, etc.) | Chapter not read |
| Rendering of an unknown node on the Luanti client side, layout of its media cache | Not documented in the pages read |
| Automatic download of mod DLLs by Vintage Story on connection | Community sources only |

## Implementation plan in small steps

Each row is a PR of about fewer than 400 lines. The corresponding ADRs are written (status "Proposed") and approved before the code they govern. Steps that touch a client message, a server handler or persistence go through the `reviewer` subagent.

| # | Crate | What is built | What is tested |
|---|---|---|---|
| **A. Data registry (replaces the placeholders)** | | | |
| A0 | `docs/adr` | ADR 0009 (and 0010 if the crate is separate) | — |
| A1 | `game_voxel` | `registry.rs`: `BlockFlags` (`u8` constants: `SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`), `BlockRegistry` (`Vec` tables indexed by `BlockId`, `get(id) -> Option`, `id_of(name)`), constructor that enforces `core:air` = 0, substitute definition | Unit tests (air at 0, id outside the table → `None`); proptest round trip `id_of(name_of(id)) == id` |
| A2 | `game_voxel` | The mesher takes `&BlockRegistry`; `is_opaque` disappears | Existing mesher tests; a non-opaque block does not hide the neighbouring face; **insta snapshots possibly modified, to flag for human review** |
| A3 | `game_sim` | Registry as a `Resource`; `collision::is_solid` and `try_edit` read the flags; removal of `BEDROCK`, `is_breakable`, `is_placeable`; new `EditError` variant for an unknown id | Unbreakable block refused; id outside the registry refused; unknown substitute solid; existing headless App tests unchanged |
| A4 | `game_content` (new) or `game_voxel` | `content/core/pack.ron` + `blocks.ron`; pure `parse_blocks(&str)` with `ron` + `deny_unknown_fields`; cross validation that collects all errors | Misspelled field refused; duplicate; wrong namespace; insta on the error messages; the shipped `core` pack loads without errors |
| A5 | `game_client` | Reading the `core` pack at startup (I/O in the binary); `block_color` and `GRASS`/`DIRT`/`STONE`/`SAND` replaced by the registry | The demo world resolves its names; visual check of the rendering |
| **B. Packs and manifest** | | | |
| B1 | `game_content` | `pack.ron` manifest (semver, dependencies, `api_version`); topological sort with ties broken by id | Proptest: same order whatever the discovery order; cycle, missing dependency, out-of-range version → listed errors |
| B2 | `game_content` | Enforced namespace; override with a hard dependency (last one wins); aliases | Override without dependency refused; alias resolved; cross-pack duplicate refused |
| B3 | `game_content` | `items.ron`, `recipes.ron` (then mobs), **only when the inventory starts** | Cross-references recipe → item → block |
| **C. Persistence and synchronisation** | | | |
| C1 | `game_content` + `game_persistence` | Pure `assign_ids(existing_table, defs) -> table`; migration `block_names(id integer CHECK 0..65535 PRIMARY KEY, name text UNIQUE)` (not `smallint`, which is signed and too small for a `u16`) and `world_packs(pack_id, version, hash)`; loading and insertion in one transaction at startup | Proptest: existing ids never change, no reuse, air at 0; `#[sqlx::test]` round trip |
| C2 | `game_server` | Startup: pack discovery → resolution → world table → registry with substitutes → content hash; log of added or removed packs | Removing a pack keeps the ids and produces substitutes; putting it back restores the blocks; same content ⇒ same hash |
| C3 | `game_protocol` | ADR 0012; `content_hash` in the handshake; bounded `RegistrySnapshot` message (number of entries, name length, declared size); `PROTOCOL_VERSION` + 1, changelog | Proptest round trip; insta golden of the bytes; decoder fuzz target; maximum size refused |
| C4 | `game_net`, `game_server`, `game_client` | Client "loading content" state; snapshot sent if the hash differs; hash check, cache `cache/content/<hash>.bin`, `Ready`; server validation of any received `BlockId` | Client and server in the same process over an in-memory transport; tampered or oversized snapshot refused; reconnection served from the cache; `server-authority-review` review |
| C5 | same | Later: asset manifest (path, hash, size), allowlist, caps, sending outside the tick | File outside the list or exceeding the cap refused; wrong hash not cached |
| **D. Scripting runtime** | | | |
| D1 | `docs/adr` | ADR 0013 (runtime, ABI, limits, per-tick budget); wasmtime (verified LTS) added to `[workspace.dependencies]`, `cargo deny check` | — |
| D2 | `game_server` (`mods` module, extracted into a crate only if compile time requires it) | Cranelift `Engine` + fuel, `Store` + `StoreLimits` per mod, no WASI import, loading of the `.wasm` files from the pack's `scripts/` folder, `on_block_broken` call that returns postcard commands; a trap disables the mod | Test guests written in WAT: infinite loop → fuel exhausted; memory bomb → limit; unreadable commands → rejection; the server never panics |
| D3 | `game_server` | Validation and application of commands through the existing paths (block editing, later transactional items); cap on commands per call and per-tick budget | Headless App: an "explosive block" mod modifies the world; command outside the world refused; budget exceeded → calls deferred; `reviewer` review |
| D4 | `mod_sdk` (new, target `wasm32-unknown-unknown`) | Small guest-side Rust SDK (shared event and command types, postcard serialisation) + an example mod | The example mod compiles and passes the D3 test; the wasm target in `rust-toolchain.toml` is **to be approved** |
| D5 | `game_sim` | **Only if a real need appears**: shared and predicted Wasm (dedicated ADR) | Same seed and same inputs ⇒ same state on client and server, including the fuel trap point |

## Conclusion

The key point of this research is that the world id can **be** the `BlockId`. Minecraft and Luanti remap ids on load, because their runtime ids are ephemeral. By making the id persistent per world and append-only, we remove this remap, keep the codec and goldens of ADR 0005 intact, and get the preservation of unknown content for free. The price (one world per server, 65,535 names in total) is small for this project. Likewise, shared prediction, which seemed to complicate mods, actually simplifies synchronisation: since the client must have byte-identical flags, the safest solution is to receive them from the server with a hash, which rules out any client code from the outset.

For scripts, what matters is not the speed of the runtime but the shape of the API. An "event → validated commands" interface makes wasmtime, Luau or Rhai almost interchangeable, keeps mods within the server authority model already checked by the repository's skills, and leaves the door open to a shared deterministic Wasm if one day a behaviour really must be predicted. The order of the plan follows from this: data first (it removes placeholders and unblocks everything else), mod code last, when the command path already exists to host it.
