# Compose blocks from typed components, compiled once

A block in this game should be a RON file holding a **closed list of typed engine components plus one open door for mods, `script(id, params)`**, with **typed `permutations`** that switch components per state. At load, this list is **compiled into per-state struct-of-arrays columns**, partitioned into a shared table (simulation, mesher, hash, snapshot), a client table (appearance, ADR 0022) and a server-only table (scripts, block-entity kinds, power roles). No hot path ever walks a component list. This is Bedrock's block model (components, traits, permutations, custom components) with its weak points removed. String Molang conditions become typed conjunctions, silent "latest permutation wins" becomes a load error, per-file `format_version` becomes one version per pack, and the open-ended data event system Mojang built and then deleted is never built. ADR 0033 already has the right direction, so most of this report confirms it. It needs five additions before it can hold the owner's "Bedrock-like" brief: **permutations** (today it has no way for a `lit=true` furnace to emit light), a **schema `format` version** in `pack.ron`, a **two-pass parse** that gives every component error its own line and column (`ron` 0.12 keeps no value positions), an **exhaustive scope classification** of each component variant, and a **content hash over compiled columns** rather than over component lists. Technical blocks fit in three tiers. **Block state** holds what is finite and visible (`facing`, `active`, `formed`). The **block entity** holds what is unbounded per position (inventory, `started_at`, stored energy, controller pointer). A server-only **network object** holds what is aggregate (members, per-chunk counts, supply and demand, a satisfaction ratio). Each tier is touched only at events, and machines catch up their output as rate × elapsed time. This is the one point where every surveyed tech mod falls short of ADR 0029: Create, Immersive Engineering and Vintage Story all step something every tick or every 100 ms for nobody. Twelve decisions remain for the owner and are listed at the end.

## Bedrock's structure transfers, its Molang and silent overrides do not

Bedrock's custom block is one JSON file. It has a `description` (identifier, `states`, `traits`), a root `components` object and an optional `permutations` array. About 40 components are usable in 2026, each a small typed record with explicit limits validated at load: 1 to 32 collision boxes, at most 64 placement conditions, 1 to 54 container slots, light levels 0 to 15 ([MS Learn, block components list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/blockcomponentslist), [Bedrock Wiki, block components](https://wiki.bedrock.dev/blocks/block-components)). **Traits are engine-owned generators of reserved states.** `placement_direction` writes `minecraft:cardinal_direction` or `facing_direction` from the player's rotation, `placement_position` writes `block_face` and `vertical_half`, `connection` writes four connection booleans, and `multi_block` writes a part index from 0 to 3. Enabling a trait "alone has no visible effect" until permutations read its states ([Bedrock Wiki, block traits](https://wiki.bedrock.dev/blocks/block-traits), [MS Learn, block traits](https://learn.microsoft.com/en-us/minecraft/creator/documents/intro-block-traits)). This maps directly onto ADR 0033's `orientable(family)` and `half`.

A **permutation** is `{condition, components}`. Its condition is a Molang expression limited to `query.block_state()` with no side effects. Every matching permutation replaces whole components of the base set, and later entries win ([Bedrock Wiki, permutations](https://wiki.bedrock.dev/blocks/block-permutations), [MS Learn, states and permutations](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockstatesandpermutations)). Since a condition reads only the block's own states, the full component set of every state can be precomputed once. That is exactly ADR 0033's "components compile into per-state columns". The sources show four problems:

- **Explosion.** Permutations multiply: at most 16 values per state, a 16-bit cap of 65,536 per block, a soft world budget of the same size, and a Mojang warning that blocks Marketplace ingestion above it.
- **Verbosity.** Rotation needs one hand-written permutation per orientation; the official observer example needs 12.
- **Stringly typed conditions.** Invalid Molang conditions only became load failures in 1.19.70.
- **Churn.** A 1.26.20 restriction on per-permutation geometry was reverted one version later after a bug report ([Bedrock Wiki, format history](https://wiki.bedrock.dev/blocks/block-format-history)).

**Custom components** are Bedrock's door for script logic. A namespaced id is placed in `components` next to native ones, with JSON parameters handed to the script. The engine calls stateless hooks (`beforeOnPlayerPlace`, `onPlace`, `onBreak`, `onPlayerInteract`, `onTick`, `onStepOn`, `onRedstoneUpdate`…) on each listed component in listed order ([MS Learn, custom components](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/custom-components), [MS Learn, BlockCustomComponent](https://learn.microsoft.com/en-us/minecraft/creator/scriptapi/minecraft/server/blockcustomcomponent)). Two details matter for us.

First, in V2 the script components are **registered before block JSON loads**, "to provide better error messages when errors are found in block JSON files" ([MS Learn, Scripting V2](https://learn.microsoft.com/en-us/minecraft/creator/documents/scripting/v2-overview)). Our server must likewise load Wasm modules and their exported component schemas before it validates packs.

Second, **data components declare schedules and scripts only react**. `onTick` fires only on a block with a `minecraft:tick` component, which carries an interval range and a cap of "100 queued ticks per chunk per tick". `onRedstoneUpdate` fires only above a `redstone_consumer`'s `min_power`. The engine therefore stays in control of cost, and that cap is the direct analogue of our budgeted block-update queue. The one Bedrock hook we must not copy is `onRandomTick`, a sweep that ADR 0029 forbids.

The strongest argument for ADR 0033's "closed engine set plus scripts" comes from Bedrock's own history. Holiday Creator Features grew a **data-only event system** of triggers (`on_interact`, `on_placed`, `random_ticking`) and JSON event responses. Mojang removed all of it in favour of script custom components, and told creators "If you haven't started updating your add-on to not depend on this toggle, now is the time to start" ([Bedrock Add-Ons on X](https://x.com/Bedrock_AddOns/status/1813618531881406682?lang=en), [format history](https://wiki.bedrock.dev/blocks/block-format-history)). **Keep the data vocabulary small and closed, and put open-ended logic in a server scripting layer from day one.** Bedrock also renamed components in almost every minor version: `block_light_emission` became `light_emission` (and its value went from float to integer), `queued_ticking` became `tick`, and in 1.26.x a typo (`propogates_power`) was fixed. Bedrock survives these renames by **keeping old parsers alive per file `format_version`**, down to legacy visual quirks preserved as `full_block_v1` ([MS Learn, geometry](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_geometry)).

The other engines supply the remaining lessons:

- **Vintage Story** composes blocks the friendliest way: a JSON `behaviors` list of named, parameterised engine behaviours, chained by an explicit `EnumHandling` protocol (`PassThrough`, `Handled`, `PreventDefault`, `PreventSubsequent`) ([VS wiki, block behaviors](https://wiki.vintagestory.at/Modding:Json_Block_Behaviors), [apidocs, EnumHandling](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.EnumHandling.html)). It also shows the cost of unbounded variants. One stairs mod contributed "over 20,000 blocks just for the stairs", and a user measured **876 MB saved** by removing it ([VS ModDB](https://mods.vintagestory.at/show/mod/20052), user-reported). Its JSON patching has no diagnostics for patches that apply but do nothing ([VS wiki, JSON patching](https://wiki.vintagestory.at/Modding:JSON_Patching)).
- **Luanti** shows two sides. Its untyped integer `groups` act as cheap marker components that both engine and mods query, but typos fail silently. Its ABMs, which "run randomly on matching nodes in active mapblocks", are the cost model ADR 0029 rejects. Its LBMs, which receive `dtime_s` since the block was last active, are the precedent for catch-up ([Luanti definition tables](https://api.luanti.org/definition-tables/)).
- **Hytale** officially runs all mod logic on the server and streams assets to clients ([Hytale modding strategy](https://hytale.com/news/2025/11/hytale-modding-strategy-and-status)). This matches ADR 0013. The internal details of its block components come only from community reverse-engineering and are not relied on here.

## The block file: one closed enum, typed permutations, one format per pack

The governing rule for the schema follows from permutations. **Anything that can differ between two states of one block must be a component, because only components can be overridden per state. Top-level fields are per-type invariants.** Map colour, tags and aliases are fields. Light, shape, friction and climbability are components, even when they are a single scalar. This corrects the B1 report's line that "scalar physics such as `climbable` and `friction` are fields": an open trapdoor or a lit furnace differ exactly in such scalars. Today's `solid`, `opaque`, `breakable` and `placeable` booleans stay valid as fields in format 1. They move into the B3 shape component through the first format upgrade (see below).

The recommended file shape is a superset of today's `BlockEntry`, so every existing file keeps loading. The syntax has **not been checked against the `ron` 0.12.3 parser**. The first branch must pin it with tests, including whether a unit variant is written `replaceable` or `replaceable()`, which the B1 report's examples assumed.

```ron
// content/core/blocks/furnace.ron  ->  core:furnace (name from the path, as today)
(
    color: (90, 90, 90),                       // per-type field: map colour
    properties: { "lit": bool },               // plain properties, written only by their owner system
    components: [
        orientable(family: horizontal, from: player),   // trait: generates `facing`
        light(level: 0),                                 // B4, shared
        block_entity(kind: furnace),                     // B5, server only
    ],
    permutations: [
        (when: { "lit": true }, components: [ light(level: 13) ]),
    ],
)

// content/mymod/blocks/press.ron  ->  mymod:press
(
    color: (120, 110, 100),
    properties: { "stage": int(0, 3) },
    components: [
        orientable(family: horizontal, from: player),
        script(id: "mymod:press", params: { "cycle_ticks": 200, "max_stack": 16 }),
    ],
    permutations: [
        (when: { "stage": [2, 3] }, components: [ script(id: "mymod:press", params: { "cycle_ticks": 100, "max_stack": 16 }) ]),
    ],
)
```

**Traits generate their properties under fixed names.** `orientable(family: horizontal)` creates `facing` with the family's values, `axis` creates `axis`, and `half` creates `half`. A trait name redeclared in `properties` is a load error ("`facing` is written by `orientable`"). This is Bedrock's reserved-state model. It applies ADR 0033's wording literally ("Traits are the components that generate properties") and drops the B1 report's illustrative `property: "facing"` parameter, which allowed an enum whose values disagree with the family. Plain properties (`lit`, a crop's `age`, the press's `stage`) are always placed at their default by `placement_state`. Only their owner writes them, whether an engine system or a script command validated by the server.

**The Rust side is one externally tagged enum**, the only enum representation `ron` supports without its "limited support" caveats. It carries `#[serde(rename_all = "snake_case", deny_unknown_fields)]`. The repository's own parse test already relies on this attribute to reject unknown fields inside a file ([ron README v0.12.3](https://github.com/ron-rs/ron/blob/v0.12.3/README.md), `crates/game_content/src/blocks.rs`). Four serde shortcuts are excluded:

- `flatten`, because `deny_unknown_fields` "is not supported in combination with flatten" ([serde container attributes](https://serde.rs/container-attrs.html));
- `untagged`, which "does not produce an informative error" ([serde](https://serde.rs/container-attrs.html));
- `#[serde(other)]`, which exists only for internally or adjacently tagged enums ([serde variant attributes](https://serde.rs/variant-attrs.html));
- Bedrock's dual "simple form / object form" per component (`true` or `{...}`), which would need `untagged` and lose error quality. Each component gets **one** form: struct variants with named fields, unit variants for markers.

```rust
// game_content::blocks::component (parse level; one enum, one syntax, one error path)
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Component {
    // traits (B1): generate properties, root list only
    Orientable { family: Family, from: Source, #[serde(default)] offset: QuarterTurns },
    Half,
    // behaviour and data components, shared (predicted, hashed, in the snapshot)
    Replaceable,
    RequiresSupport { side: Face, on: Vec<String> },
    Connects { group: String },
    Light { level: u8 },                 // B4
    // Shape { .. }, Friction { .. }, Climbable  (B3)
    // server-only components
    BlockEntity { kind: BlockEntityKind }, // B5, then container, power, machine, multiblock by ADR
    Script { id: String, params: ron::Value },
}

/// Where a component's compiled data goes. Exhaustive `match`, no `_` arm:
/// a new variant does not compile until someone decides its scope.
pub const fn scope(c: &Component) -> Scope { match c { /* every variant listed */ } }
pub enum Scope { Trait, Shared, Server }
```

The `scope` function is the cheapest enforcement of the prediction boundary. It works for the same reason the repository bans `#[non_exhaustive]` on protocol enums: the compiler forces a decision on every new variant. A sibling `const fn allowed_in_permutation` encodes Bedrock's lesson that some components are root-only. In Bedrock these are `redstone_consumer`, `embedded_visual` and `flower_pottable`, plus `redstone_producer` since 1.26.20 ([format history](https://wiki.bedrock.dev/blocks/block-format-history)). In our schema, **traits are root-only**, because a trait inside a permutation would make the property set depend on itself.

**Namespacing is asymmetric by design.** Engine components use bare identifiers and belong to the engine's namespace, so no pack can collide with them. RON forces this anyway: "RON requires struct, enum, and variant names to be valid Rust identifiers", so `core:light` cannot be a variant tag ([ron README](https://github.com/ron-rs/ron/blob/v0.12.3/README.md)). Mods never add variants. Their only component is `script(id: "ns:name", params)`, the equivalent of Bedrock's namespaced custom component. The following load-time rules apply, and every violation is collected:

- the id is valid `ns:name`;
- `ns` is the pack itself or a declared dependency, mirroring the existing `WrongNamespace` rule;
- the id is exported by a loaded Wasm module, which `game_content` receives as a pure input (`&ScriptCatalog`), keeping it I/O-free;
- the params match the module's exported schema;
- the params contain **no floats**, matching ADR 0013's integer-only WIT world;
- the params stay within size and depth caps.

`ron::Value` is the right container for params precisely because "Value does not store" enums ([docs.rs ron::Value](https://docs.rs/ron/0.12.3/ron/value/enum.Value.html)). Params are therefore plain maps, sequences, integers, strings and booleans, the shape a WIT `record` or a schema check can consume without any mod type in the host. Components stay a **`Vec`, not a Bedrock-style map**. A map would need string keys and would lose typed dispatch, and serde's `BTreeMap` overwrites a duplicate key silently. A list also gives the "events in listed order" semantics Bedrock documents. Bevy's reflection (`ReflectDeserializer`, keyed by full Rust type paths) is the model to avoid ([docs.rs bevy_reflect](https://docs.rs/bevy_reflect/0.20.0/bevy_reflect/serde/struct.ReflectDeserializer.html)): it is an open registry with no notion of predicted versus server-only.

**Permutations use typed conditions, never an expression language.** `when: { "lit": true, "facing": ["north", "south"] }` is a conjunction over the block's own properties. A list means any of its values, and a disjunction is written as two permutations. At load, each condition becomes `Vec<(PropertyId, u64)>`, one bitmask of allowed value indexes per constrained property. A 64-state cap guarantees a `u64` fits. Matching a state is one AND per property. The conflict rules are stricter than Bedrock's:

1. Base components apply to every state.
2. A permutation's component replaces the base component of the same kind for the states it matches. The kind of a `script` is its id.
3. Two permutations that both match one state and both set the same kind are a **load error** that names both permutations and the state key. Bedrock silently takes the later one.

The third rule makes content order-independent and turns typos into errors. Nothing can "remove" a component. A kind may only be replaced, with `light(level: 0)` standing for "dark". Whether content ever needs removal is left open. The proposed caps are 32 permutations per block and 32 components per list. They are not sourced. The worst case is 64 states × 32 permutations × 16 property tests = **32,768 mask tests per block** (calculated), paid once at load.

**Schema versioning lives in `pack.ron`, as `format: u32`** (absent = 1, today's shape). It is distinct from `api_version`, which versions the WIT contract (`crates/game_content/src/pack.rs`, ADR 0011). Bedrock versions each file, so the same JSON means different things in two files of one pack ([format history](https://wiki.bedrock.dev/blocks/block-format-history)). A pack is released as a unit with one semver, so one version per pack halves the test matrix.

Each old shape is kept as a frozen struct (`blocks/format/v1.rs`, its own `deny_unknown_fields`) and upgraded by pure `From<BlockFileV1> for BlockFileV2`, or by `TryFrom` with positioned errors when an upgrade can fail. **Never upgrade by rewriting text or a `ron::Value`**: positions would be lost, and `Value` cannot hold the component enum. A `format` newer than the engine knows is refused with a clear error, never "parsed anyway".

B1's additions (`properties`, `components`, `permutations`) are optional fields, so they stay format 1. The first real upgrade is B3, when `solid` and `opaque` become a shape component. The repository then has **three independent version axes**, which never need to move together:

| Axis | What it versions | Bumped by |
|---|---|---|
| `format` | the author-facing file schema | a component rename |
| `api_version` | the WIT contract, for scripts | a contract change |
| `CONTENT_HASH_VERSION` | the compiled tables and the wire | a new shared column or flag bit |

The tests for this are:

- one frozen fixture folder per format version, never edited;
- an `insta` snapshot of the compiled tables per fixture, reviewed by a human;
- a test that `core` in the newest format equals its archived v1 copy upgraded;
- a proptest that no upgrade panics.

## Every error gets a file, line and column through a two-pass parse

ADR 0033 promises "every error collected, with file and line", and the current loader cannot deliver it past the first error in a file. `parse_ron_with` maps `ron`'s `SpannedError` to a positioned `ParseError`, but serde stops at a document's first error. Post-parse validation then falls back on `line_of`, whose own comment reads "text search, not a span (`ron` 0.12 keeps no positions for values)" (`crates/game_content/src/lib.rs`).

The spans `ron` does give are accurate inside nested enums. Its own test `203_error_positions.rs` pins 1-based spans for an unknown variant, an unknown field inside a struct variant, a missing field, a duplicate field and an invalid value. A custom `Deserialize` error is spanned over the consumed value ([ron 0.12.3 tests](https://docs.rs/crate/ron/0.12.3/source/tests/203_error_positions.rs), [SpannedError](https://docs.rs/ron/0.12.3/ron/error/struct.SpannedError.html)). What is missing is a way to get **several** of them per file. Neither common route fits. `ron::Value` drops enum tags and positions, and `serde_spanned::Spanned` speaks a private protocol of the `toml` deserializer that nothing in `ron`'s docs claims to recognise ([serde_spanned source](https://docs.rs/serde_spanned/1.1.3/src/serde_spanned/spanned.rs.html)).

The workable design needs no new dependency and uses `ron::value::RawValue`, which "can (de)serialize any valid RON" and implements `Deserialize` for `&'a RawValue` borrowed from the input ([docs.rs RawValue](https://docs.rs/ron/0.12.3/ron/value/struct.RawValue.html)). It has three passes:

1. **Shell pass.** Deserialize `BlockFile<'a> { color, properties, components: Vec<&'a RawValue>, permutations: Vec<PermutationFile<'a>>, … }` with `deny_unknown_fields`. A syntax error here is still one positioned error per file, which is unavoidable, since the structure past it is unknown. This needs a borrowed `parse_ron_borrowed<'a, T: Deserialize<'a>>`, because today's entry point requires `DeserializeOwned`.
2. **Component pass.** Call `raw.trim().into_rust::<Component>()` on each raw value and collect every `Err`. The slice's byte offset is `raw.get_ron().as_ptr() as usize - src.as_ptr() as usize`, a pointer-to-integer cast allowed under `unsafe_code = "forbid"`. It is checked to lie inside `src` and converted once to a line and column, so the component's relative error position becomes an absolute one.
3. **Typed validation pass.** Run on `Vec<(Span, Component)>`. It checks cross-component rules (one writer per property, duplicate kinds, permutation conflicts, unknown property names in `when`) and points each error at its component's own span, which **replaces `line_of` for components**.

The error format extends the existing `ContentError` with a spanned form: `file:line:col: at: message`. A real example would be `content/core/blocks/furnace.ron:7:9: components[1].light.level: 16 is out of range 0..=15`. The existing `at` path convention (`biomes[1].top`) remains the fallback whenever a span is unavailable, and `ron` types stay out of the public API as today. Maps where duplicates matter (`properties`, `when`, `value_aliases`) deserialize through a small `UniqueMap<K, V>` newtype whose visitor returns a custom error on a repeated key. That error is spanned automatically, per `ron`'s test above, because serde's own `BTreeMap` visitor overwrites duplicates silently. Each component is re-scanned once, roughly doubling parse work on component text. That is negligible at load for a content set of a few megabytes (inference).

Three behaviours this design depends on are **unverified** and must be the first unit tests of the branch:

- that `&RawValue` inside a `Vec` borrows a subslice of the original source;
- that `trim()` keeps it a subslice;
- that an error inside a `RawValue` parsed alone is reported relative to the slice, starting at 1:1.

If any of them fails, the fallback is the `at` path plus the component's index, never a silent wrong line.

## Compilation splits one list into shared, client and server tables

The compile step is pure and lives in `game_content`. It runs eight stages in a fixed order:

1. parse;
2. upgrade to the current format;
3. validate, collecting every error;
4. expand states: properties sorted by name, product checked with `checked_mul` and refused above 64 before allocation;
5. resolve each state's component set from the base list and the permutations;
6. lower each component into its column value;
7. assign world ids (`assign_block_ids` v2 with aliases);
8. scatter per-state values into per-id columns, with aliases sharing their canonical state's values.

Some components lower to **per-type** data, others to **per-state** columns. Traits, support rules and the `connects` group are per type: `placement_state` needs the trait parameters, and the client needs them in the snapshot to predict. Light, shape, flags and script sets vary per state. Every column is a `Vec` indexed by world `BlockId`, read through the bounds-checked `get(id) … unwrap_or(UNKNOWN_BLOCK)` pattern `BlockRegistry::flags` already uses (`crates/game_voxel/src/registry.rs`). Large or repeated values (shapes, rotated models, script sets) are interned into side tables addressed by a `u16` index. Interning sorts and deduplicates, or uses a `BTreeMap`, never `HashMap` order. At the 65,536-id cap, a `u8` column is 64 KiB, a `u16` column 128 KiB and one hook bitset 8 KiB (calculated). The design follows Azalea's per-state physics arrays and Valence's stride arithmetic, both cited in the B1 report.

| Table | Crate and consumer | Columns (by step) | In the hash and snapshot |
|---|---|---|---|
| Shared core | `game_voxel::BlockRegistry`; `game_sim`, mesher, client prediction | flags (`u8`, widening to `u16`), per-type traits and placement rules, support-rule index, `connects` group mask (B1); shape index, friction (B3); light nibbles (B4) | yes, as compiled columns |
| Client render | `game_client`, from `assets/blocks/<name>.ron` (ADR 0022) | per-state appearance: textures, rotation, render kind | no (client-side, overridable) |
| Server gameplay | `game_content::ServerBlockTable` → `game_server` | script-set index per state, one `has_hook` bitset per hook kind, block-entity kind, later power and machine parameters, drops | never |

**The hash covers compiled shared columns in id order, never the component list.** Two authorings that compile to the same tables hash the same, and a component rename, which bumps `format` only, never changes the wire. Appearance stays out of block files and out of the hash, as ADR 0022 decided. Per-state visuals reuse the **same `when:` condition type** inside appearance files, which gives one condition language and one validator for both. Bedrock instead put geometry and gameplay in one behaviour-pack file. It then had to rule that "geometry and material_instances must come together" and briefly banned per-permutation geometry ([MS Learn, geometry](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_geometry)). Our split avoids both problems.

**Prediction stays deterministic because the type system carries the split.** `compile()` returns `CompiledContent { shared: BlockRegistry, server: ServerBlockTable }`. The client never builds content: it receives the shared tables through the verified registry snapshot (ADR 0012, step N8). `ServerBlockTable` derives no `Serialize`, so it cannot reach the snapshot encoder, whose signature already takes only `&BlockRegistry`. Four layers enforce the split, none sufficient alone:

1. The exhaustive `scope` match.
2. `disallowed-types` entries for `ServerBlockTable` in `crates/game_sim/clippy.toml` and a new `crates/game_client/clippy.toml`, the mechanism INV-05 already uses. Whether the lint fires on a type reached only through a field is unverified.
3. The planned `deps-check` rule keeping `wasmtime` out of `game_sim`, `game_client` and `game_bots` (INV-17).
4. A test that editing only script components or their params leaves the snapshot preimage bytes and the content hash unchanged, while editing a shared component changes them.

**Script hooks come in two kinds, and neither ever chooses a predicted state.**

- **Veto hooks** (`allow_place`, `allow_break`) return allow or deny. Several vetoes on one block combine as AND.
- **React hooks** (`on_placed`, `on_broken`, `on_neighbour_changed`, `on_interact`, `on_timer`) return commands. The server validates those commands like client intents (ADR 0013) and applies them as new edits replicated through `BlockChanged`, never folded into the predicted edit.

`placement_state` stays the only author of a placed state. Hooks run in listed order, under per-call fuel and the per-tick budget. As in Bedrock, a hook fires only where a data component produces its event: `on_timer` needs an engine schedule component bounded by the budgeted queue, and there is no random-tick hook.

A veto creates one design choice. A shared per-state `NO_PREDICT` bit, set for blocks carrying an `allow_*` hook, would let the client wait for the ack instead of predicting and rolling back. Luanti makes the same per-node choice with `node_placement_prediction` ([Luanti definition tables](https://api.luanti.org/definition-tables/)). The bit reveals that a block has a server rule, never what the rule is. Flag bits 5 to 7 are already allotted (`LIQUID`, `REPLACEABLE`, `CONNECTS`), so taking it forces the `u16` widening now, with a hash version bump. The alternative, mispredict then roll back, costs nothing today and uses the existing `EditAck`/`BlockChanged` path.

## Machines split into state, block entity and network object, each touched only on events

Every surveyed tech system arrives at the same three tiers. **Create** keeps a shaft's axis in block state, its `speed`, `source` and network id in the kinetic block entity, and stress capacity versus load in a separate `KineticNetwork` ([KineticNetwork.java](https://github.com/Creators-of-Create/Create/blob/mc1.20.1/dev/src/main/java/com/simibubi/create/content/kinetics/KineticNetwork.java)). **GregTech CEu**, **Mekanism** and **Immersive Engineering** keep cables as per-level graph objects keyed by position: merged on placement, split by flood fill on removal, and saved per level ([GTCEu PipeNet.java](https://github.com/GregTechCEu/GregTech-Modern/blob/1.20.1/src/main/java/com/gregtechceu/gtceu/api/pipenet/PipeNet.java), [Mekanism DynamicNetwork.java](https://github.com/mekanism/Mekanism/blob/1.21.x/src/main/java/mekanism/common/lib/transmitter/DynamicNetwork.java), [IE GlobalWireNetwork.java](https://github.com/BluSunrize/ImmersiveEngineering/blob/1.21.1/src/api/java/blusunrize/immersiveengineering/api/wires/GlobalWireNetwork.java)). **Vintage Story** names mechanical-power behaviours in block JSON, but simulates each drive train as one `MechanicalNetwork` object ([MechanicalNetwork.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/Network/MechanicalNetwork.cs)). ADR 0033's tiering is therefore confirmed. The table makes it operational.

| Tier | Holds | Lives | Replicated as | Example |
|---|---|---|---|---|
| Block state | finite, visible or predicted facts: `facing`, `active`/`lit`, a controller's `formed`, at most a small signal level (≤ 16 values) | chunk voxels, one id per state | `BlockChanged`, as any edit | a lit furnace has its own light through a permutation, with no special code |
| Derived | functions of current neighbours: cable connections, fence and stair shapes | nowhere; computed where used, identically on both sides | nothing | a cable's arms, from `connects(group)` |
| Block entity (B5) | unbounded or server-only per-position data: `ContainerId` (items as SQL rows), recipe, `started_at`, current rate, stored energy, configuration, controller pointer, a capped mod blob | sparse per-chunk map on the server | allowlisted public fields only; contents inside container sessions | a furnace's input stack and when it started |
| Network object | aggregates over many positions: members by position, member count per chunk, total supply and demand, satisfaction ratio, the tick until which it holds, a shaft's speed and angle | per-world, server-only, persisted as a record | one summary per network to interested clients | a power grid at 60 % satisfaction until tick T |

**Never store an energy quantity or an item count in a state.** Java's redstone is the textbook counterexample: power is a 0–15 wire state, every level change is a block change, and changes cascade through depth-first neighbour updates. Mojang had to add a `max-chained-neighbor-updates` cap (default 1,000,000) and then rework wire to "set the new signal strength of all connected wires" before emitting fewer updates ([Minecraft Wiki, 24w33a](https://minecraft.wiki/w/Java_Edition_24w33a), [server.properties](https://minecraft.wiki/w/Server.properties)). That rework is "solve the network, then emit events", a network object in all but name. Bedrock likewise keeps producer power out of custom block states and exposes only producer, consumer and conductor roles as fixed engine components ([Bedrock Wiki, block components](https://wiki.bedrock.dev/blocks/block-components)). A redstone-like logic level may be a state property, but only for small logic, and only through the budgeted queue with a per-event bound.

**The cost model is where every surveyed system falls short of ADR 0029.**

- Create ticks every kinetic block entity every tick, runs periodic revalidation, and recomputes network totals over all members on each change. Third-party "optimizer" mods exist to throttle exactly that ([KineticBlockEntity.java](https://github.com/Creators-of-Create/Create/blob/mc1.20.1/dev/src/main/java/com/simibubi/create/content/kinetics/base/KineticBlockEntity.java), [Create Optimizer](https://www.curseforge.com/minecraft/mc-mods/create-optimizer), self-reported).
- Immersive Engineering's `update` iterates all local wire nets.
- Vintage Story re-solves every fully loaded network every 5 server ticks, whether or not anyone is near ([MechanicalPowerMod.cs](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/MechanicalPowerMod.cs)).
- Factorio solves supply and demand per network, not per entity, and its data-layout work made transfers "more than twice as fast". It still runs every tick, and its attempt to multithread the pass failed ([FFF #209](https://factorio.com/blog/post/fff-209), [FFF #421](https://factorio.com/blog/post/fff-421)).

The pieces that do fit ADR 0029 are scattered across them. Combined, they give the following design.

**Maintaining the graph.** The graph changes only on events: a member placed, broken, loaded or unloaded. Each event passes through the budgeted queue. A merge on placement is cheap. A removal flood-fills locally, and only when the removed node had two or more neighbours, as GTCEu does. A per-chunk member count (GTCEu's `ownedChunks`, VS's `inChunks`) tells a loading or unloading chunk which networks it touches.

**Solving supply and demand.** Aggregates are kept by **incremental sums**: subtract the old contribution and add the new one. Create's full recompute is O(network size) per edit. A full rebuild remains available as a load-time safety check.

The solve produces Factorio's **satisfaction ratio**: production shared evenly, so consumers slow "proportionally to the power available" ([Factorio wiki](https://wiki.factorio.com/Electric_system)). This ratio is the primitive that makes catch-up possible. While neither topology nor load changes, every machine's rate is constant, so its output when observed is `min(stock, rate × ratio × elapsed)`, bounded in replayed time and steps as ADR 0029 rule 2 requires. It is computed in integer fixed point, matching ADR 0013's integer world. Internal changes, such as a battery that empties or an input stack that runs out, happen at times that can be computed. They are scheduled as single events at tick T, not discovered by polling. Neither GregTech's "progress only if this tick's EU was paid" nor any surveyed mod's per-tick stepping can do this ([GTCEu RecipeLogic.java](https://github.com/GregTechCEu/GregTech-Modern/blob/1.20.1/src/main/java/com/gregtechceu/gtceu/api/machine/trait/recipe/RecipeLogic.java)).

**Waking machines.** Machines do no work while asleep. AE2's `TickingRequest`/`TickRateModulation` (sleep, slower, faster, urgent, woken by neighbour events) is the clearest published shape for a device that acts only while it has work ([AE2 API guide](https://guide.appliedenergistics.org/1.18/api), [TickRateModulation](https://appliedenergistics.org/javadoc/appeng/api/networking/ticking/TickRateModulation.html)). Our version replaces its periodic ticks with the computed next event.

**Client sync.** Clients receive one summary per network, as in Vintage Story, whose clients advance a shaft's angle each frame and ease toward the server value. Every visible consequence that is a block fact, such as a lamp lit, arrives as an ordinary `BlockChanged`.

**Multiblocks use events, not polling.** In GregTech CEu, the controller checks its pattern on its own load and on rotation. After a successful check it registers its footprint in a per-level position registry, and a block change inside that footprint invalidates the structure. Parts record their controller. `IS_FORMED` is a persisted, synced render state ([MultiblockControllerMachine.java](https://github.com/GregTechCEu/GregTech-Modern/blob/1.20.1/src/main/java/com/gregtechceu/gtceu/api/machine/multiblock/MultiblockControllerMachine.java)). This is exactly ADR 0033's rule ("members point to the controller, never the reverse search"), plus one missing piece: **the footprint registry**, which turns any edit inside a registered box into a recheck event in O(log n). Shapes should be data: GTCEu modpacks declare them as `aisle` patterns in KubeJS ([GTCEu docs](https://gregtechceu.github.io/GregTech-Modern/Modpacks/Examples/Example_Steam_Multiblock)). A separate debugging add-on exists only to highlight wrong blocks ([MBDebugger](https://www.curseforge.com/minecraft/mc-mods/mbdebugger)). Our validator should therefore report the first mismatching position and the expected predicate, not just "not formed".

Two different things are both called "multiblock" and should stay separate:

- a **`multi_cell` trait** for doors, beds and tall plants: a fixed 2 to 4 cell object whose part index is a state property, as in Bedrock's `multi_block` trait with `parts` 2–4 ([Bedrock Wiki, traits](https://wiki.bedrock.dev/blocks/block-traits));
- a **`multiblock` structure** for machines: a controller block entity and a pattern.

**Mod machines use the same primitives.** Data components declare roles and parameters: a later `power(role, group, rate)`, `container(slots)`, `machine(recipes)` and `multiblock(pattern)`, each server-scope except `connects`, each arriving through its own ADR after B5. The engine owns the graph, the queue and the catch-up arithmetic. `script` hooks on block-entity events supply the logic. A mod therefore cannot write a per-tick sweep, because no hook exists that would run one.

## Where this confirms or changes ADR 0033

| ADR 0033 text | Verdict | Change |
|---|---|---|
| Decision 1: one id per state, ≤ 16 properties, ≤ 64 states | **Confirmed** | Bedrock's 16 values per state and 65,536 per-block cap are the same order; VS's 20,000 stair ids justify refusing at load rather than silently dropping states as Bedrock does |
| Decision 2: closed enum, owned by one system, unknown component = error | **Confirmed** | Field name `components:` (not the B1 report's `behaviors:`); one form per component; `Vec`, not a map |
| "validated at load (every error collected, with file and line)" | **Confirmed, needs a mechanism** | Add the `RawValue` two-pass parse and `file:line:col: at:` errors; list the three unverified `ron` behaviours as the branch's first tests |
| Traits generate properties | **Confirmed, made literal** | Fixed property names per trait; redeclaring one is an error; traits root-only |
| Behaviour components `replaceable`, `requires_support`, `connects` | **Confirmed** | Add the rule "anything that varies per state is a component", which moves `friction` and `climbable` from fields to components (B3) |
| `script(id)` server-only, veto or react, never choosing a predicted state | **Confirmed, specified** | `script(id, params)`; params are plain integer data, namespaced, schema-checked against modules loaded first; listed order; hooks only where a data component schedules the event; no random tick |
| "components compile into per-state columns" | **Confirmed, specified** | Per-type versus per-state lowering; three tables; `ServerBlockTable` without `Serialize`; exhaustive `scope`; hash over compiled columns |
| (absent) per-state conditional components | **Added** | `permutations: [(when: {..}, components: [..])]`, typed conjunctions, a conflict between two matching permutations is an error, same condition type in appearance files |
| (absent) schema versioning | **Added** | `format` in `pack.ron`, frozen structs plus `From` upgrades, three version axes |
| Decision 7: flag bits | **Confirmed, one open question** | `NO_PREDICT` would force the `u16` widening now |
| Technical blocks: state / block entity / graph / controller | **Confirmed, specified** | Network object with per-chunk counts, incremental sums, local flood fill, satisfaction ratio for catch-up, computed next events, per-network client summaries; multiblock footprint registry; `multi_cell` versus `multiblock` |
| Confirmation section | **Extended** | Add: script-only edits leave the hash unchanged; every component error is positioned; two matching permutations setting one kind are refused; frozen fixture per format version |

## Open decisions for the owner

| # | Decision | Options | Recommendation |
|---|---|---|---|
| 1 | Permutation conflicts | Bedrock's "latest wins"; error | **Error**: order-independent content, typos caught |
| 2 | Removing a component in a permutation | replace only; an explicit `remove` | **Replace only** until a real block needs removal |
| 3 | Caps | per block: permutations, components per list, script-param bytes and depth | 32 / 32 / a few KiB and depth 8, all proposals to confirm on real content |
| 4 | Trait property names | fixed per trait; author-chosen | **Fixed** (`facing`, `axis`, `half`), Bedrock's reserved states |
| 5 | Schema version location | per pack; per file (Bedrock) | **Per pack**, `format` in `pack.ron`, absent = 1 |
| 6 | Vetoed placements on the client | `NO_PREDICT` shared bit (flags to `u16` now); predict and roll back | Roll back until a mod with `allow_place` exists, then the bit |
| 7 | Script-parameter schema | WIT record exported by the module; RON schema file in the pack | Open (ADR 0021's open point); either way validated before blocks load |
| 8 | Cross-pack overrides of another pack's block | none; typed overrides that fail if the target is missing | **None in B1**; VS's silent JSON patches are the cautionary tale |
| 9 | Partially loaded networks | freeze until fully loaded (VS); keep aggregate totals of unloaded members (Create); also log bounded ratio segments for unloaded machines' catch-up | Open; the third is the only one that is exact under catch-up, at the cost of a bounded per-network history |
| 10 | Network persistence | rediscover from block entities on load (VS); persist a network record with per-chunk counts | **Persist the record**: rediscovery loads every chunk of the network, which contradicts ADR 0029 |
| 11 | Signal logic | small state property through the queue; network-only | A state property ≤ 16 values for logic only, never for energy |
| 12 | Mass visual consequences (500 lamps on one grid) | one `BlockChanged` per lamp; a per-network visual flag clients apply | Open; measure in the load test before choosing |

## Conclusion

The research changes the meaning of "Bedrock-like" for this project. Bedrock's value is not its JSON vocabulary, which it renames nearly every version. It is three structural ideas: traits that own reserved states, permutations over a block's own state that can be precomputed, and script components whose events exist only where a data component schedules them. All three survive translation into a closed Rust enum. Each becomes stricter in the process: typed conditions instead of Molang, a conflict error instead of the latest permutation winning, a positioned error for every component instead of the first serde failure. Bedrock's history argues for exactly the restraint ADR 0033 already chose: its biggest breaking change came from deleting a data-driven event layer that should have been scripts from the start.

The more consequential finding concerns technical blocks. No surveyed tech mod meets ADR 0029. Each one steps a machine, a network or a validator per tick for loaded content. The pieces that do fit exist separately: Factorio's per-network satisfaction ratio, Vintage Story's network-level client sync and analytic coasting, GTCEu's per-chunk member counts and footprint registry, AE2's sleep-until-event ticking. Combined, they make a machine a pure function of time between events, so the server touches it only when something happens or someone looks. That combination is untested anywhere in the sources. It deserves a bot load test with thousands of machines before the power ADR is accepted, not after.
