# Development tools O01 and O02: first read-only pass (audit V3.1, F12.1)

The owner's audit `../docs/MOSSHOLM_V4/MOSSHOLM_AUDIT_CONCEPTION_V3.md` (version 3.1, D12 and F12.1) asks for a
first read-only pass on O01 (Content Validator) and O02 (Block Inspector): what the repository
already answers, the first piece of information it cannot give, and where it would have to be
captured. Done by an agent on 2026-12-17 at `d94f3dd` (the B3-3 collision work uncommitted then,
not touching O01 or O02), reading only: nothing was compiled or run, so every output or error
text quoted comes from the code or a test, **not verified at run time**.

Two gaps between the audit and the repository: D12.2 names `game_sim/src/placement.rs` as where
placement is decided; since B3-2b it is `game_sim::resolve_place` (`edit/resolve.rs`),
`placement.rs` only choosing the state. And the audit tracker had no D12 or F12 rows (added in
`d939134`).

## 1. What the content report covers of O01

Chain: `cargo xtask content-report` (`xtask/src/main.rs`, `content_report.rs`) runs the
`game_content` example `content_report`, which calls `load_core_pack` (the server's own),
`load_core_appearances` (the strict check), `ContentReport::new`, then `to_text`, `--out` (RON)
or `--against` (`compare_reports`, `render_changes`). It writes only `--out`: no world is opened.

| O01 requirement (D12.1, D12.2) | State |
|---|---|
| Off-game compilation by the world's own code | Partial: blocks yes; appearances by the strict check (the client resolves tolerantly); `worldgen.ron` (`load_worldgen`) and characters not validated; the registry not passed through `build_snapshot` (bytes counted, the start-up encoder not run) |
| States and identities | Per type yes (states, property product, values, default, ids, longest key, preimage bytes, aliases); per state no (key, id, flags, shape: shapes only as a digest) |
| Textures | Only the layer total against 256; no list per block or face; pixels checked by the client alone |
| Deterministic report, compiled twice | Yes (`the_text_is_pinned` with two file orders; `compare_reports(new, new)` is "no change") |
| Comparison between versions and risks | Yes (types, values, aliases, shapes, support, risks marked) |
| Provenance (pack, file) | Missing: `BlockEntry::file` is lost when the registry is built; only the namespace tells the pack |
| Readable pack errors | Presentation defect: the example's `main` returns `Box<dyn Error>`, so an error prints its `Debug` form instead of `LoadError`'s `Display`; an appearance error stops the whole report (no partial report) |

## 2. The five cases of F12.1

### Case 1: a valid pack, then a missing texture

Today: removing `cobblestone.png` makes `check_entry` (`appearance.rs`) push
`ContentError::UnknownName { at: "<file>:<line>: <field>", kind: "texture", name }`, shown as
`"{at}: unknown texture `{name}`"` (pinned by `unknown_textures_name_their_file_line_and_field`).

First missing piece: the **block** (`mossholm:cobblestone_slab`, only implied by the file name)
and the expected **resource path** (`assets/textures/blocks/cobblestone.png`). Capture point:
`read_entries` computes the block name but does not pass it to `check_entry`.

Proposal: pass the name; a `ContentError::UnknownTexture { file, line, field, block, texture,
expected }` (not a wire format: no protocol version); the example prints errors with `Display`,
exits non-zero and still prints the registry's report ("texture layers: not checked"); test
`a_missing_texture_names_its_file_block_and_resource`. No cost in game.

### Case 2: two competing packs

Today: one pack loads; `build_core_registry_after` refuses any other id (`ContentError::NotCore`);
`PackManifest::depends` only validates ids and script namespaces; ADR 0011's replacement between
packs does not exist (`WrongNamespace` forbids redefining another pack's name).

First missing piece: the **load order** (no multi-pack loader, no topological sort). Its capture
point is the future loader of ADR 0011 (A6, C5, phase 6; F05 waits).

Proposal without anticipating the loader: a `packs: mossholm 0.1.0 (single-pack loader: no load
order)` line; a `type → file` table returned next to the registry (kept out of the snapshot and
the hash) and shown per type (`defined in .../blocks/x.ron`); later the winner, the replaced
definitions and the reason. `REPORT_FORMAT` 2 (older `--out` files refused).

### Case 3: a slab and partial support

Today: `resolve_place` decides; offered support exists per face and state
(`BlockRegistry::support_offered`, `FaceSupport`, `Footprint::covers`), but **both support rules
read only `SOLID`**: placing beside a block, `requires_support` (`resolve.rs`) and the break rule
(`game_server/src/edit/updates.rs`); the required support is only `Support::Below`, no footprint.
That is exactly F12.1's "insufficient result". Concrete (not run): a `requires_support` plant
placed on `cobblestone_slab[slab=bottom]` is accepted (the slab is `SOLID`) though its top offers
nothing (it stops at 8 sixteenths): D04-5, planned for B3-5.

First missing piece: the **refusal (or acceptance) step and what it read**: `EditError::NoSupport`
serves two rules; the support cell, its state and the offered mask never leave the function; the
local face cannot be recovered from the registry (shapes are stored turned, `turn_of` is private
in `game_content`). Capture point: `resolve_place`.

Proposal (the rule stays in `game_sim`): `resolve_place_traced<O: PlaceObserver>(..., &mut O)`,
`resolve_place` calling it with an empty observer (identical code after monomorphization); the
observer gets `Copy` facts, no allocation: aimed cell and state, the hit check, the branch taken
(replace, complete on click, beside, complete beside), destination and state written, the support
(cell below, state, required `Support`, `support_offered(below, PosY)` for information, the rule
applied: `SOLID`), the obstructing player box, the verdict. A read-only
`game_content::state_turn(registry, id)` reusing `turn_of` for local and world faces. The required
mask shows "none, `SOLID` rule" until B3-5. Tests: a property that the trace's verdict equals
`resolve_place` for any scene; the three witnesses (full support, a bottom slab under a plant,
accepted today with `offered: none`, pinned as a characterization, a changed cell).

### Case 4: a state changed between the click and the confirmation

Today: the client predicts with `try_edit` (`player/control.rs` `predict_edit`), a local refusal is
silent and sends nothing; `PredictedEdits` keeps `(seq, cell)` and the server's block; `edit_ack`
(`net/world_sync.rs`) logs "edit rejected by the server" at debug; `ChunkRevisions` keeps the held
revision per chunk, not tied to the prediction. The server knows the typed reason
(`FrameEdits::request` logs it at debug) and keeps `(link, seq, Option<BlockPos>)`; the wire
carries `EditResult::Rejected { pos, actual }`, no reason. Witnesses:
`two_clients_completing_one_slab_make_one_double_and_nothing_above`,
`a_second_click_on_a_slab_completed_meanwhile_is_refused`.

First missing piece: **what the server observed when it decided**: `actual` is read after the
whole frame (air when the client does not hold the chunk); the chunk's revision at the decision is
not kept (`messages.revision(chunk)` is at hand in `request`). That is D12.3's architectural risk.
Capture points: server `FrameEdits::request` (reason, cell, block and revision read then, rank in
the frame); client `predict_edit` (local refusal, or `seq`, edit, `Applied`, held revision) and
`edit_ack`.

Proposal: server `EditDecisions`, a bounded ring with a dropped-trace counter, capacity
`edit_trace_capacity` in `server.ron` (0 by default: off; a code ceiling, INV-22), filled from
`request` through an `Option<&mut _>`. Client `EditTrace`, apart from `PredictedEdits`, capacity in
`DebugSettings`, reset in `SessionReset`; each entry "predicted" (no answer yet), "accepted",
"refused (`pos`, `actual`)", "dropped without ack" (`acknowledge` closes older `seq`s) or "replaced
by a chunk" (`chunk_replaced`), plus local refusals not sent. Server test: two requests in one
frame, B replaces then A completes; A's trace holds the block and revision observed and
`TargetChanged`, and differs from the ack's `actual` when a later edit of the frame changes the
cell.

### Case 5: diagnostics disabled

Today: no collection exists, so nothing to compare. Measuring tools: `TickHistograms`, the
metrics file, `cargo xtask load-test` (bots edit; the verdict counts accepted and refused edits),
`divan`. No allocation counter; `game_sim` has no `benches/`.

Proposal: an equivalence test in the `Game` harness (trace off then on: same final world, acks,
`FrameEdits::records()` and `BlockChanged`s); a divan bench `game_sim/benches/resolve.rs`
(`resolve_place` against `resolve_place_traced` with empty and full observers; allocations through
`divan::AllocProfiler`, not verified for divan 0.1.21); the load test's tick p99 off then on (a
CPU-heavy run: ask the owner first). Expected cost when off: one `Option` branch per request on the
server (at most 8 per connection and frame), one capacity check on the client, none in `game_sim`
after monomorphization.

## 3. D12.2's acceptance tests

| Test | Today | Missing |
|---|---|---|
| O01: compile twice, compare the sorted reports | Yes | A test on the whole shipped pack: two loads, an empty `compare_reports` |
| O01: remove a texture, the error names file, block and resource | File, line, field, texture name | The block and the PNG path (case 1); the example's `Debug` output |
| O01: no world written | Yes by construction | Nothing |
| O02: full support, insufficient support, block changed between click and answer, told apart | The verdicts exist in tests | No trace: local refusal silent, server reason not on the wire, observed state not kept (cases 3 and 4) |
| O02: no server answer shows "unknown" | No | The "predicted, no answer" state in `EditTrace` |
| O02: the registry's view (id, key, type, properties, flags, shape, provenance) | Partial: the F3 overlay and `game/status` give position, face and name | Id, type, flags, shapes and supports per face, occlusion, local face: all readable from the client's registry **except provenance** (the client holds the server's snapshot: only the namespace; the file only through O01) |

Reuse: a pure `game_content::describe_state(&registry, id)`, allowed on the client, would feed both
O01's per-state lines and O02's inspector (`StatusSource::gather`, the overlay, `game/status`), and
later E01, without recoding a rule.

## 4. Local prediction or server result; a protocol change for D12.3?

O02 keeps them apart: the **prediction** (the client's traced resolver on its world, with `seq` and
held revision, always labelled "prediction"); the **server result** (`Accepted` or `Rejected { pos,
actual }`, its reason shown "not sent (protocol v14)", "unknown" before the ack); an optional local
**hypothesis** (the resolver replayed on the world updated with `actual`), always labelled as such
(F12.1: never present a client hypothesis as a confirmed reason).

D12.3 needs no protocol change: the audit itself says to keep the limit in the report when the
protocol only exposes a generic refusal. The cheapest honest alternative: in single player and for
a LAN host, server and client share the process; a bounded mailbox on the `server_metrics` model
(the client's own type, a bridge in the `game` binary, `try_lock`, never waiting) brings the
**confirmed** reason and what the server observed; against a remote server the reason stays
"unknown". If the reason must cross the wire one day: a variant at the **end** of `EditResult`,
`PROTOCOL_VERSION` 15 with changelog and golden, an ADR amendment (0014 or 0035: a semantics
change), and B3-2b's guard: no reason from past the reach for a refusal before it, or the reason
becomes an x-ray of the far world.

## 5. Proposed batches, in order

1. **O01-a**: `Display` and a partial report on error in the example; `UnknownTexture` with block
   and path; `worldgen.ron` validation and `build_snapshot` in the example.
2. **O01-b**: a `packs:` line, the source file per type, per-state lines (key, id, flags, support
   per face); `REPORT_FORMAT` 2.
3. **O02-a**: `resolve_place_traced` in `game_sim`, its equivalence test and bench.
4. **O02-b**: the client's `EditTrace` (prediction, local refusal, verdict, "unknown") and
   `describe_state` for the overlay and `game/status`.
5. **O02-c**: the server's `EditDecisions`, off by default, and the single-player mailbox; the
   trace-off/trace-on equivalence test.

For each run, as F12.1 asks: revision, scenario, command, result, limits and rollback.
