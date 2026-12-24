# Rust technical stack for an integrated content/mod editor (Bevy 0.20, RON + serde)

State as of 2026-12-24. Versions, dependency requirements and dates come from the crates.io sparse index; API claims come from the published `.crate` sources. "Probe" marks a measurement made for these notes (`cargo tree`, or a small program using ron 0.12.3, ron2 0.6.1 and serde_path_to_error 0.1.20), kept in the session scratchpad `/tmp/claude-1000/s/619662426741/scratchpad/{deps,probe}` (temporary).

## Key question 1: UI options compatible with Bevy 0.20

### Takeaway
The only Bevy-integrated stack that is compatible today and has docking, undo-capable text fields and node graphs is `bevy_egui` 0.43.2, **which pins egui 0.36, two minor versions behind egui 0.38**, so every egui add-on must be pinned to its older egui-0.36 release. First-party `bevy_ui`/Feathers still has no undo, no placeholder and no validation in text fields, and no docking; no official Bevy editor has shipped.

### Cited Findings

**Baseline**
- Bevy latest is 0.20.1 (2026-10-28), MSRV 1.97.1. — [index: bevy](https://index.crates.io/be/vy/bevy)
- Bevy 0.20 was announced 2026-10-08. — [Bevy 0.20](https://bevy.org/news/bevy-0-20/)

**egui family**
- `bevy_egui` 0.43.2 (2026-12-11) requires `bevy_* ^0.20.0`, `egui ^0.36`, `winit ^0.30`. It is the newest release. — [index: bevy_egui](https://index.crates.io/be/vy/bevy_egui)
- egui and eframe latest are 0.38.1 (2026-12-15); eframe 0.38.1 uses `wgpu ^30`, `winit ^0.30.13`. — [index: egui](https://index.crates.io/eg/ui/egui), [index: eframe](https://index.crates.io/ef/ra/eframe)
- `bevy-inspector-egui` 0.38.0 (2026-10-17) requires Bevy 0.20, `bevy_egui ^0.43`, `egui ^0.36`. — [index](https://index.crates.io/be/vy/bevy-inspector-egui)

**Add-on compatibility matrix (the main trap)**

| Crate | Use with bevy_egui 0.43 (egui 0.36) | Newest (egui required) | Source |
|---|---|---|---|
| egui_dock | 0.21.1 (2026-08-06) | 0.23.0 (0.38) | [index](https://index.crates.io/eg/ui/egui_dock) |
| egui_tiles | 0.17.1 (2026-08-18) | 0.19.0 (0.38) | [index](https://index.crates.io/eg/ui/egui_tiles) |
| egui-snarl (node graph) | 0.12.0 (2026-08-26) | 0.14.0 (0.38) | [index](https://index.crates.io/eg/ui/egui-snarl) |
| egui-file-dialog | 0.15.0 (2026-08-08) | 0.17.0 (0.38) | [index](https://index.crates.io/eg/ui/egui-file-dialog) |
| egui_code_editor | 0.4.2 (2026-10-07) | 0.5.2 (0.38) | [index](https://index.crates.io/eg/ui/egui_code_editor) |
| egui_graphs (graph viewer) | 0.32.0 (2026-08-31) | 0.33.0 (0.38) | [index](https://index.crates.io/eg/ui/egui_graphs) |
| egui-probe (derive forms) | 0.13.0 (2026-08-26) | 0.15.0 (0.38) | [index](https://index.crates.io/eg/ui/egui-probe) |
| egui_inbox | 0.13.0 (2026-08-06) | 0.15.0 (0.38) | [index](https://index.crates.io/eg/ui/egui_inbox) |
| egui-graph-edit | none | 0.9.1 (0.35), 2026-07-13 | [index](https://index.crates.io/eg/ui/egui-graph-edit) |
| egui_node_graph2 | none | 0.7.0 (0.29), 2024-11-03 | [index](https://index.crates.io/eg/ui/egui_node_graph2) |

- Probe: `bevy_egui = "0.43.2"` plus `egui_dock = "0.23"` resolves **both egui 0.36.2 and egui 0.38.1** (cargo reports no error; the two sets of types are distinct). With `egui_dock 0.21`, `egui-snarl 0.12`, `egui-file-dialog 0.15`, `bevy-inspector-egui 0.38` there is one egui (0.36.2). — probe `deps/mismatch`, `deps/beditor`

**egui text input quality**
- egui 0.36 `TextEdit` has built-in undo/redo (Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z), consumes IME events, and has `multiline`, `password`, `hint_text`, `char_limit`, `code_editor`, custom `layouter`. — [egui 0.36.2 text_edit/builder.rs](https://docs.rs/crate/egui/0.36.2/source/src/widgets/text_edit/builder.rs)
- egui 0.36.2 fixed "Don't interrupt IME composition when re-requesting existing focus"; 0.37.0 added AccessKit `SetValue`/`ReplaceSelectedText` on TextEdit and double/triple-click-drag selection. — [egui releases](https://github.com/emilk/egui/releases)
- An older egui report describes some Chinese Pinyin IME punctuation not being committed (seen on 0.27.2). — [egui #4486](https://github.com/emilk/egui/issues/4486) (search summary, issue page not read)
- `bevy_egui` forwards Bevy `Ime` preedit/commit events to egui and calls winit `set_ime_allowed` from egui's output. — [bevy_egui input.rs](https://docs.rs/crate/bevy_egui/0.43.2/source/src/input.rs)
- `bevy_egui` default features: `manage_clipboard` (arboard + smithay-clipboard), `open_url`, `default_fonts`, `render`, `bevy_ui`, `picking`; `accesskit` is optional. — [Cargo.toml](https://docs.rs/crate/bevy_egui/0.43.2/source/Cargo.toml)

**Embedding a 3D preview with egui**
- `EguiUserTextures::add_image(EguiTextureHandle)` returns an `egui::TextureId` for a Bevy `Image` (also `remove_image`, `image_id`). — [bevy_egui lib.rs](https://docs.rs/crate/bevy_egui/0.43.2/source/src/lib.rs)
- The crate ships `render_to_image_widget` and `render_egui_to_image` examples; UI systems go in the `EguiPrimaryContextPass` schedule (multi-pass mode). — [bevy_egui docs](https://docs.rs/bevy_egui/0.43.2/bevy_egui/)

**Docking and dialogs**
- egui_dock: tabs open/close, move and resize between nodes, drag tabs out into new egui windows, programmatic layout control. — [README 0.21.1](https://docs.rs/crate/egui_dock/0.21.1/source/README.md)
- egui_tiles: horizontal/vertical/grid layouts, tabs, drag-and-drop docking. — [README 0.17.1](https://docs.rs/crate/egui_tiles/0.17.1/source/README.md)
- egui-snarl: typed data nodes, `SnarlViewer` trait, custom node content, context menus, UI scaling, multi-connections, serde serialization. — [README 0.12.0](https://docs.rs/crate/egui-snarl/0.12.0/source/README.md)
- `rfd` 0.18.0 (2026-11-07), native file dialogs, sync and async; default features `xdg-portal` + `wayland`, GTK3/GTK4 optional. — [Cargo.toml](https://docs.rs/crate/rfd/0.18.0/source/Cargo.toml), [index](https://index.crates.io/3/r/rfd)
- rfd recommends spawning dialogs on the main thread and awaiting elsewhere; on macOS async dialogs need a windowed app. — [rfd lib.rs](https://docs.rs/crate/rfd/0.18.0/source/src/lib.rs)

**First-party bevy_ui / bevy_ui_widgets / Feathers**
- Feathers 0.20 adds color input with picker, scrollable list view, dropdown select, lazy menu; number input can be scrubbed with soft/hard limits; `bevy_ui_widgets` gained headless tabs. — [Bevy 0.20](https://bevy.org/news/bevy-0-20/)
- `EditableText` (bevy_text 0.20.1) supports: cursor/selection, clipboard (needs `system_clipboard`), per-char filter, max length, multi-line with soft wrap and scroll, IME, bidirectional text. — [editing.rs](https://docs.rs/crate/bevy_text/0.20.1/source/src/editing.rs)
- Listed as **planned but not implemented**: placeholder, **undo/redo**, text validation, password masking, form submission, AccessKit, mobile keyboard, overwrite mode. It "is not intended to form the basis for a full-featured text editor". — [same file](https://docs.rs/crate/bevy_text/0.20.1/source/src/editing.rs)
- IME routing and candidate-window positioning are handled in `bevy_ui_widgets`. — [text_input.rs](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/text_input.rs)
- Feathers describes itself as widgets "for building editors and inspectors", deliberately public for tooling, not for game UI. It has pane/subpane/group containers. — [bevy_feathers 0.20.1 source](https://docs.rs/crate/bevy_feathers/0.20.1/source/src/lib.rs)
- A text search of bevy_feathers and bevy_ui_widgets 0.20.1 found no docking, splitter, tree view or file dialog. — [feathers source](https://docs.rs/crate/bevy_feathers/0.20.1/source/src/), [ui_widgets source](https://docs.rs/crate/bevy_ui_widgets/0.20.1/source/src/)
- `bevy_ui::ViewportNode` renders a render target (camera) into a UI node. — [viewport.rs](https://docs.rs/crate/bevy_ui/0.20.1/source/src/widget/viewport.rs)

**Official Bevy editor and third-party editors**
- The 0.20 post presents new features as "essential components of a Bevy scene editor", not an editor; a `.bsn` asset format is still only planned. — [Bevy 0.20](https://bevy.org/news/bevy-0-20/)
- Official editor work is in a prototypes repository still marked as in heavy development. — [bevy_editor_prototypes](https://bevyengine.github.io/bevy_editor_prototypes/) (search summary)
- Jackdaw 0.20.2 (2026-11-10) requires `bevy ^0.20`, MIT/Apache-2.0, "A 3D level editor built with Bevy". — [index](https://index.crates.io/ja/ck/jackdaw), [Cargo.toml](https://docs.rs/crate/jackdaw/0.20.2/source/Cargo.toml)
- Its README says "Very early in dev, expect bugs and changes!"; features are brush modelling, a "VERY wip" texture/material browser, `.bsn` scenes, custom components and inspector panels; custom editors depend on `jackdaw_editor`. — [README](https://docs.rs/crate/jackdaw/0.20.2/source/README.md)
- It publishes reusable-looking crates `jackdaw_panels` and `jackdaw_node_graph` (both 0.20.2, Bevy 0.20). — [index](https://index.crates.io/ja/ck/jackdaw_panels), [index](https://index.crates.io/ja/ck/jackdaw_node_graph)

**Standalone / non-Bevy UI**
- Slint 1.19.1 (2026-11-24), MSRV 1.95. — [index](https://index.crates.io/sl/in/slint)
- Slint license is `GPL-3.0-only OR Royalty-free-2.0 OR Software-3.0 (commercial)` (seen on the 1.17.0 listing). — [license listing](https://components.espressif.com/components/slint/slint/versions/1.17.0/license?language=en)
- Slint has Bevy examples (Slint hosting Bevy rendering, and Bevy hosting a Slint texture), seen in the 1.16.0 tree. — [example README](https://cdn.jsdelivr.net/gh/slint-ui/slint@1.16.0/examples/bevy/bevy-hosts-slint/README.md)
- Slint's text item has its own undo/redo stacks and IME preedit handling. — [i-slint-core 1.19.1 items/text.rs](https://docs.rs/crate/i-slint-core/1.19.1/source/items/text.rs)
- iced latest is 0.14.0 (2025-12-07); `iced_wgpu` 0.14.0 uses `wgpu ^27`, Bevy 0.20.1 uses `wgpu ^30`. — [index: iced](https://index.crates.io/ic/ed/iced), [index: iced_wgpu](https://index.crates.io/ic/ed/iced_wgpu), [index: bevy_render](https://index.crates.io/be/vy/bevy_render)
- A search of iced_widget 0.14.2 sources found no undo/redo in text_input or text_editor; `text_input` does implement IME `input_method`. — [iced_widget 0.14.2 text_input.rs](https://docs.rs/crate/iced_widget/0.14.2/source/src/text_input.rs)
- Tauri stable is 2.13.1 (2026-12-12), 3.0 is in alpha (3.0.0-alpha.7); wry 0.58.2. Dioxus stable 0.7.10 (0.8 alpha). — [index: tauri](https://index.crates.io/ta/ur/tauri), [index: wry](https://index.crates.io/3/w/wry), [index: dioxus](https://index.crates.io/di/ox/dioxus)
- Sharing a window between Bevy and Tauri is awkward: Bevy uses winit, Tauri uses tao. — [users.rust-lang.org thread](https://users.rust-lang.org/t/how-to-create-2-windows-in-the-same-time-on-macos/131412) (search summary, page not read)
- A community demo notes Bevy-as-WASM inside Tauri (WebGL2) may not perform satisfactorily and uses a native overlay instead. — [demo](https://www.github.com/langyo/native-bevy-with-tauri-hud-demo) (search summary)
- Another project renders Bevy into the Tauri window surface with a transparent React layer, after removing WinitPlugin on desktop. — [PR](https://github.com/KBVE/kbve/pull/7791) (search summary)

**Dependency cost (probe: unique name+version pairs, `cargo tree -e normal,build`, Linux target, default features; not a compile-time measure)**

| Set | Packages | Crate names absent from the current workspace Cargo.lock |
|---|---|---|
| bevy 0.20.1 (default) | 406 | 0 |
| + bevy_egui | 434 | 20 |
| + bevy_egui, inspector, egui_dock, egui-snarl, egui-file-dialog | 450 | 31 |
| bevy + jackdaw_editor | 604 | 131 |
| eframe 0.38 alone | 282 | 59 |
| iced 0.14 alone | 244 | 59 |
| slint 1.19 alone | 349 | 109 |
| tauri 2 alone | 246 | 101 |

— probe `deps/counts.txt`, compared by name with `/mnt/data/Developpment/voxel-mmo/Cargo.lock`

### Inferences
- **Recommendation:** a separate editor binary (its own crate) using Bevy + `bevy_egui` 0.43.2, with `egui_dock` 0.21.1 (or `egui_tiles` 0.17.1), `egui-snarl` 0.12.0 if visual logic is wanted, and `egui-file-dialog` 0.15.0 (pure egui) or `rfd` (native). It reuses the game's renderer and mesher for the block preview, and has the smallest new-dependency count among the options with a 3D preview.
- Pin egui add-ons with exact minor versions and add a check (`cargo tree -d` or a `deny.toml` ban on duplicate egui). A plain `cargo add egui_dock` picks 0.23.0 and breaks types.
- The egui stack trails Bevy/egui releases: upgrading Bevy or egui means moving `bevy_egui`, inspector and every add-on together.
- Feathers is a poor base for a form-heavy editor today: without undo, placeholder or validation in text fields and without docking, those would have to be written in-house. Revisit at Bevy 0.21+.
- Feathers/Jackdaw would give a Bevy-native look; Jackdaw is a level editor, so it does not provide data-form editing for content definitions.
- A separate eframe/iced/Slint/web app still needs a Bevy process or a second renderer for an accurate 3D preview. iced cannot share a wgpu device or textures with Bevy 0.20 (wgpu 27 vs 30).
- Project constraints (from `/mnt/data/Developpment/voxel-mmo/AGENTS.md`): a new editor crate needs an entry in the allowed-dependency table (`xtask`), dependencies must go through `[workspace.dependencies]`, and every new feature combination is one more full Bevy build on disk.

### Gaps
- No reliable compile-time or binary-size figures; only crate counts were measured.
- No current (2026) egui/winit IME test report on Linux Wayland; needs a hands-on test with fcitx5/ibus and dead keys (French layout included).
- Accessibility of bevy_egui's `accesskit` feature, and HiDPI text quality, not evaluated.
- No dated 2026 official-editor roadmap status found.
- Dioxus + Bevy integration not researched.

## Key question 2: Schema-driven editor generation

### Takeaway
No ready-made "serde types → complete egui form" path exists: `schemars` sees serde attributes, doc comments, defaults and bounds but needs a home-made renderer; `bevy_reflect` has a ready inspector but describes Rust structs rather than the file format and is a Bevy dependency. Hand-written `Deserialize` logic is invisible to all of them.

### Cited Findings
**schemars (JSON Schema)**
- Latest 1.2.3 (2026-10-12). — [index](https://index.crates.io/sc/he/schemars)
- Honors serde `rename`, `rename_all`, `tag`/`content`/`untagged`, `default`, `skip*`, `flatten`, `with`, `deny_unknown_fields`, `transparent`, etc. — [attributes.md](https://docs.rs/crate/schemars_derive/1.2.1/source/attributes.md)
- Doc comments become `description` (a leading markdown heading becomes `title`). — [same](https://docs.rs/crate/schemars_derive/1.2.1/source/attributes.md)
- `default` removes the field from `required` and sets the schema `default` (serialized via `serialize_with`/`with` if present). — [same](https://docs.rs/crate/schemars_derive/1.2.1/source/attributes.md)
- `range`, `length`, `pattern`, format constraints are read from `#[schemars(...)]`, or from `validator`/`garde` attributes. — [same](https://docs.rs/crate/schemars_derive/1.2.1/source/attributes.md)
- Custom wire formats need `#[schemars(with = "Type")]` or `#[schemars(schema_with = "fn")]`. — [same](https://docs.rs/crate/schemars_derive/1.2.1/source/attributes.md)
- A search found no egui crate that generates forms from JSON Schema; `schemaui` does it for terminal/web UIs. — [schemaui README](https://docs.rs/crate/schemaui/0.3.2/source/README.md)

**bevy_reflect**
- Latest 0.20.1. — [index](https://index.crates.io/be/vy/bevy_reflect)
- Feature `reflect_documentation` captures doc comments, exposed on `TypeInfo`, "for displaying tooltips in an editor". — [lib.rs](https://docs.rs/crate/bevy_reflect/0.20.1/source/src/lib.rs)
- Typed custom attributes per type/field/variant, e.g. `#[reflect(@RangeInclusive::<f32>::new(0.0, 1.0))]`. — [attributes.rs](https://docs.rs/crate/bevy_reflect/0.20.1/source/src/attributes.rs)
- `bevy-inspector-egui` builds UI from `Reflect`, with `InspectorOptions` per field; its default features include `documentation` (= `bevy_reflect/reflect_documentation`). — [lib.rs](https://docs.rs/crate/bevy-inspector-egui/0.38.0/source/src/lib.rs), [Cargo.toml](https://docs.rs/crate/bevy-inspector-egui/0.38.0/source/Cargo.toml)

**facet and others**
- `facet` latest stable 0.46.5 (2026-05-26); 0.50 is still at rc.7. — [index](https://index.crates.io/fa/ce/facet)
- `facet-egui` 0.35.0 (recursive struct/enum/list/map/option editing, variant switching) requires `egui ^0.35` and `facet ^0.50.0-rc.5`, so it does **not** fit bevy_egui 0.43. — [index](https://index.crates.io/fa/ce/facet-egui), [README](https://docs.rs/crate/facet-egui/0.35.0/source/README.md)
- `egui-probe` derives edit widgets from types via its own derive macro and attributes (use 0.13.0 for egui 0.36). — [README](https://docs.rs/crate/egui-probe/0.13.0/source/README.md), [index](https://index.crates.io/eg/ui/egui-probe)
- `serde-reflection` 0.7.0 extracts formats by tracing the actual `Serialize`/`Deserialize` impls. Restrictive hand-written `Deserialize` impls work only if sample values are supplied; `flatten` and `tag` are unsupported. — [README](https://docs.rs/crate/serde-reflection/0.7.0/source/README.md)
- `ron2` has its own derive (`FromRon`/`ToRon`), schema generation and an LSP, and is **not** serde-compatible. — [README](https://docs.rs/crate/ron2/0.6.1/source/README.md)
- `ron-lsp` 0.1.4 validates `.ron` files against Rust types named in a header comment (`/* @[crate::models::User] */`), with a `ron-lsp check` CLI; it depends on `ron ^0.11`. — [README](https://docs.rs/crate/ron-lsp/0.1.4/source/README.md), [index](https://index.crates.io/ro/n-/ron-lsp)

### Inferences
- Reflection and derive-based schemas describe the Rust type, not what a custom deserializer accepts. With hand-written `Deserialize` (shorthand forms, string→id parsing, cross-field checks, defaults computed in code) the generator loses: alternative syntaxes, those defaults, bounds enforced in code, and custom error rules. Each needs a duplicate declaration that can drift.
- What works best with custom serde: a two-layer design. Plain serde-derived "file model" structs (with schemars attributes) used by both loader and editor, then a separate validation step (`TryFrom`) into runtime types. The editor calls the **real loader** to validate, so the schema only drives widgets, never correctness.
- **Recommendation:** schemars 1.x (or a small in-house descriptor) → a small egui form renderer (bool, number with range, string, enum-variant combo, option toggle, list, map, id picker). Id references (block, texture, item) need custom widgets whatever the generator.
- `bevy_reflect` on content types would put a Bevy crate into the content crate, which this repository forbids (`game_content`: no Bevy, per `AGENTS.md`); mirror types in the editor would duplicate the model.
- A drift test (every shipped content file validates against the generated schema and round-trips) is needed if schema and loader can diverge.

### Gaps
- How schemars 1.x renders externally tagged enums with data (serde's default, the usual RON case) into `oneOf` was not verified from a primary source; check the generated output on real types.
- JSON Schema cannot express RON-specific syntax (tuple structs, unit types, `char`); the fidelity on real content types was not tested.

## Key question 3: Editing RON without destroying comments and layout

### Takeaway
`ron2` 0.6.1 is the one maintained, lossless, mutable RON AST: a probe confirmed byte-exact round-trip and comment-preserving edit of a value. It is young, pre-1.0 and not serde-based, so use it only for writing and keep `ron`+serde as the authority for reading and validating.

### Cited Findings
- `ron` 0.12.3 (2026-10-28) is the serde crate; it gives no round-trip guarantee through `ron::Value`. — [README](https://docs.rs/crate/ron/0.12.3/source/README.md), [index](https://index.crates.io/3/r/ron)
- `ron2` 0.6.1 (2026-11-27), MSRV 1.90, MIT/Apache-2.0, repository under the ron-rs organization, "derived from ron"; 8 published versions. — [index](https://index.crates.io/ro/n2/ron2), [Cargo.toml](https://docs.rs/crate/ron2/0.6.1/source/Cargo.toml), [README](https://docs.rs/crate/ron2/0.6.1/source/README.md)
- Its AST keeps trivia (comments, whitespace) and spans on nodes, uses `Cow` so nodes can be mutated in place; `parse_document` then `serialize_document` reproduces the source byte for byte; edited/synthetic nodes serialize to what they contain. — [ast/mod.rs](https://docs.rs/crate/ron2/0.6.1/source/src/ast/mod.rs), [ast/ser.rs](https://docs.rs/crate/ron2/0.6.1/source/src/ast/ser.rs)
- `format_expr_at` formats one expression for a given column/depth to replace a value inside existing text. — [fmt.rs](https://docs.rs/crate/ron2/0.6.1/source/src/fmt.rs)
- ron2 README: don't use it if you need serde compatibility. — [README](https://docs.rs/crate/ron2/0.6.1/source/README.md)
- **Probe:** on a file with `#![enable(implicit_some)]`, line comments, a block comment and blank lines: `roundtrip identical: true`; changing `hardness: 3` to `9` through the AST (`NumberExpr.raw`) changed only that token, all comments kept. — probe `probe/src/main.rs`
- **Probe:** the same file read with `ron::from_str` and re-written with `ron::ser::to_string_pretty` lost every comment, the `#![enable(...)]` header, blank lines, and re-expanded `Slab(height: 4)` over three lines. — probe
- `ron-edit` 0.2.0: 3 releases, last 2023-03-30; its author warns the AST will probably be reworked. — [index](https://index.crates.io/ro/n-/ron-edit), [docs](https://docs.rs/ron-edit)
- `tree-sitter-ron` 0.2.0: last 2023-02-22. — [index](https://index.crates.io/tr/ee/tree-sitter-ron)
- `kdl` 6.7.1 (another format) and `toml_edit` 0.25.22 (TOML) are maintained, but neither edits RON. — [index: kdl](https://index.crates.io/3/k/kdl), [index: toml_edit](https://index.crates.io/to/ml/toml_edit)

### Inferences
- Options, best first:
  1. **ron2 AST splice:** parse, edit only the touched node, serialize; then re-parse the result with the real `ron`+serde loader before writing, and refuse to save if it disagrees. Guards against dialect differences between ron2 and ron.
  2. **Editor-owned generated files** (plain `ron` serialization, "generated, do not edit" header): trivial and safe, but hand edits and comments are lost. The repository already uses this pattern for block families (`cargo xtask families`).
  3. **Sidecar/overlay/patch files** merged by the loader: preserves hand files but adds merge semantics to the loader and two places to look.
  4. tree-sitter-ron + manual splicing: stale grammar, no model layer.
- A mixed policy is practical: files created by the editor are editor-owned; existing hand-written files are patched with ron2 or opened read-only when they use unsupported constructs.
- Traps: inserting fields/list items needs trivia and indentation handling (not covered by the probe, which only replaced a scalar); deleting an item can orphan or delete its comment; a field omitted because of `#[serde(default)]` must be inserted, not edited.
- Pin `ron2` exactly (`=0.6.x`): fast-moving pre-1.0 API.

### Gaps
- ron2 parser parity with ron 0.12.3 (extensions `unwrap_newtypes`, `unwrap_variant_newtypes`, raw identifiers) not tested; run a round-trip over all real content files.
- ron2's real-world adoption and issue-tracker health not assessed.
- Insert/remove/reorder behaviour not probed.

## Key question 4: Errors with file, line and column through serde/RON

### Takeaway
`ron` already returns line:column spans, and combining it with `serde_path_to_error` yields an exact field path plus span; a probe confirmed it. Errors found after deserialization (cross-references, bounds) have no span and need a path→AST lookup.

### Cited Findings
- `ron::error::SpannedError { code, span: Span { start: Position{line,col}, end } }`; `ron::Deserializer::span_error(code)` is public. — [error.rs](https://docs.rs/crate/ron/0.12.3/source/src/error.rs), [de/mod.rs](https://docs.rs/crate/ron/0.12.3/source/src/de/mod.rs)
- `serde_path_to_error` 0.1.20 (2025-09-15). — [index](https://index.crates.io/se/rd/serde_path_to_error)
- Pattern (probe): `let mut de = ron::Deserializer::from_str(src)?; serde_path_to_error::deserialize(&mut de)` then on error `de.span_error(e.into_inner())`. Output:
  - wrong type inside a struct variant: `path="shapes[1].Slab.height" span=10:21-10:22 Expected integer`
  - u8 overflow: `path="hardness" span=7:17-7:20 Integer is out of bounds`
  - unknown field (with `deny_unknown_fields`): `path="hardnes" span=7:5-7:12`, message lists the expected fields
  - unknown variant: `path="shapes[0]" span=9:9-9:12`, message lists the variants — probe
- `ron2` offers `Spanned<T>` around values through its own `FromRon` derive. — [README](https://docs.rs/crate/ron2/0.6.1/source/README.md)

### Inferences
- The file name must be attached by the caller: keep `(path, source)` and wrap errors as `file:line:col: field.path: message`.
- Keep the path/span pipeline in the content loader (not only the editor), so hand-edited files get the same messages.
- For semantic validation, emit a structured `(field path, message)` and resolve the path to a span with the ron2 AST; the same path drives highlighting the right form widget.
- Errors raised inside custom `Deserialize` code (`Error::custom`) are positioned where the parser stands when they surface, which may be after the offending value.
- Check `deny_unknown_fields` on file models: without it, a typo is silently ignored and an editor cannot warn. `flatten` and tagged/untagged enums go through buffering and have limited RON support, degrading paths and spans ([ron README](https://docs.rs/crate/ron/0.12.3/source/README.md)).

### Gaps
- Column unit (chars, graphemes or bytes) for non-ASCII lines not verified.
- Spans for `flatten`/internally tagged cases not probed.
- No `Spanned<T>` usable through serde was found in ron 0.12.3 (text search only).

## Key question 5: Hot reload for data and textures

### Takeaway
Bevy's watcher (300 ms debounce) covers textures loaded through `AssetServer`; data files read by a non-Bevy loader need their own reload path. The editor should write atomically and watchers should watch directories, not files.

### Cited Findings
- Bevy's default asset source uses a 300 ms debounce; watching needs the `file_watcher` feature. — [source.rs](https://docs.rs/crate/bevy_asset/0.20.1/source/src/io/source.rs)
- bevy_asset 0.20.1 uses `notify-debouncer-full` 0.7.0 (not available on wasm32); a dangling rename "From" is treated as a removal. — [Cargo.toml](https://docs.rs/crate/bevy_asset/0.20.1/source/Cargo.toml), [file_watcher.rs](https://docs.rs/crate/bevy_asset/0.20.1/source/src/io/file/file_watcher.rs)
- Latest `notify` is 9.0.1 (2026-12-19), `notify-debouncer-full` 0.8.0. — [index](https://index.crates.io/no/ti/notify), [index](https://index.crates.io/no/ti/notify-debouncer-full)
- notify known problems: network filesystems may emit no events; on WSL2, Windows-side changes may not be seen; editors differ (truncate vs replace); with inotify the watch follows the inode, so replacing a file can stop notifications: watch the parent directory and filter paths, checking all paths of a rename event; `PollWatcher` is the fallback; FSEvents has watched-path limits. — [notify lib.rs](https://docs.rs/crate/notify/9.0.1/source/src/lib.rs)
- Atomic-write helpers: `atomic-write-file` 0.3.1 (2026-08-11); `tempfile` 3.27.0 (`NamedTempFile::persist`); `atomicwrites` 0.4.4 was last released 2024-09-19. — [index](https://index.crates.io/at/om/atomic-write-file), [index](https://index.crates.io/te/mp/tempfile), [index](https://index.crates.io/at/om/atomicwrites)

### Inferences
- Save = temp file in the same directory, flush/sync, rename over the target. Reload = debounce, re-read the whole pack, validate, swap only on success, keep the last good state and show errors otherwise.
- The editor's preview should not depend on the watcher at all: it holds the model in memory and rebuilds the preview mesh/textures on change. The watcher is only for external edits (IDE, image editor); compare content hashes to ignore its own writes.
- A running game should not hot-swap ids or registries casually: block additions/removals change id assignment and texture arrays. A "restart the preview world" action is safer than live registry patching.
- A rebuilt texture array (layer count or size change) is a new GPU resource; test reload of PNG + meta pairs written separately (debounce can catch one without the other).
- The repository sits on an NTFS volume (per `AGENTS.md`); test inotify behaviour there (ntfs3 vs ntfs-3g/FUSE) rather than assuming.

### Gaps
- No primary source read on inotify watch limits (`max_user_watches`) or on NTFS-on-Linux event delivery.
- Bevy behaviour on partially written images not checked.

## Key question 6: Luau tooling relevant to an editor

### Takeaway
`luau-lsp` can be given the mod API as a definition file (and spawned over stdio as a language server), but that format is declared unstable. Blockly has no Luau generator, only Lua 5.1; a native alternative is an egui-snarl graph with a home-made Luau emitter.

### Cited Findings
- Latest luau-lsp is 1.71.0 (2026-12-13). — [releases](https://github.com/JohnnyMorganz/luau-lsp/releases)
- Definitions: `--definitions:@name=PATH` (repeatable); docs: `--docs=PATH`; `luau-lsp lsp` serves over stdin/stdout. "Definitions file syntax is unstable and undocumented. It may change at any time". — [editors/README](https://github.com/JohnnyMorganz/luau-lsp/blob/main/editors/README.md)
- VS Code settings `luau-lsp.types.definitionFiles` and `luau-lsp.types.documentationFiles`; Roblox definitions are preloaded by default and disabled through `luau-lsp.platform.type`; CI checking via `luau-lsp analyze`. — [README](https://github.com/JohnnyMorganz/luau-lsp/blob/main/README.md)
- Blockly (npm latest 13.5.1) ships generators for JavaScript ES5, Python 3, **Lua 5.1**, Dart 2, PHP 7; custom generators are supported. — [npm](https://registry.npmjs.org/blockly/latest), [Blockly docs](https://docs.blockly.com/guides/create-custom-blocks/code-generation/overview)
- `full_moon` 3.2.0 (2026-12-15) is a lossless Lua 5.1–5.4 and Luau parser in Rust. — [README](https://docs.rs/crate/full_moon/3.2.0/source/README.md), [index](https://index.crates.io/fu/ll/full_moon)
- `stylua` 2.7.0 (2026-12-13), `mlua` 0.12.3 (2026-11-22). — [index](https://index.crates.io/st/yl/stylua), [index](https://index.crates.io/ml/ua/mlua)

### Inferences
- Ship with the editor a generated `*.d.luau` for the mod API plus a settings file for external editors; generate it from the same Rust source as the bindings, and pin the luau-lsp version because the format can change.
- Embedding a full code editor is costly: `egui_code_editor` gives highlighting, not LSP. "Open in external IDE" plus `luau-lsp analyze` diagnostics shown in the editor is the cheap path.
- Blockly is JavaScript, so it requires a web view (Tauri/wry window or browser page) beside a native egui editor. A node graph in egui-snarl 0.12 avoids the web stack but the code generator, type checking of wires and undo are all yours to write.
- For visual logic, keep the graph/blocks file as the source of truth and generate Luau one-way; round-tripping hand-edited Luau back into blocks is not realistic.
- Blockly's Lua 5.1 output would likely run on Luau for simple constructs but would be untyped and needs testing.

### Gaps
- No maintained Blockly→Luau generator found (one search).
- The `declare` syntax details for definition files were not verified from a primary source.
- Whether egui-snarl has built-in undo: its README feature list does not mention it.
