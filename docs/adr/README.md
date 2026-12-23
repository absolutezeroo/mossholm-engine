# Architecture decisions (ADR)

An ADR = one decision, its context and its consequences. The template is in `0000-template.md`, the procedure in the `write-adr` skill.

As long as an ADR is "Proposed", the decision is a recommendation: validate it (status "Accepted") or reject it before building on it.

| No. | Title | Status |
|---|---|---|
| 0001 | [Flat Cargo workspace with a virtual manifest](0001-workspace-layout.md) | Proposed |
| 0002 | [Authoritative server with a fixed 30 Hz step](0002-authoritative-server-tick-rate.md) | Proposed (amended on 2026-12-07, 2026-12-12 and 2026-12-20) |
| 0003 | [Networking stack: lightyear 0.31](0003-networking-stack.md) | Proposed (amended on 2026-12-07 and 2026-12-12) |
| 0004 | [Serialisation: postcard, bitcode for the hot path](0004-serialization.md) | Proposed (amended on 2026-12-07 and 2026-12-12) |
| 0005 | [Chunk format: paletted 32³](0005-chunk-format.md) | Proposed (amended on 2026-12-07 and 2026-12-12) |
| 0006 | [Persistence: SQLite, one file per world, item transactions](0006-persistence.md) | Proposed (amended on 2026-12-08, 2026-12-10, 2026-12-11 and 2026-12-12) |
| 0007 | [Fixed-point simulation at 1/4096 of a block, without transcendental functions](0007-fixed-point-simulation.md) | Proposed |
| 0008 | [In-house kinematic character controller, without a physics engine](0008-in-house-kinematic-controller.md) | Proposed |
| 0009 | [Data-driven content, `BlockId` = id in the world's name→id table](0009-data-driven-content.md) | Proposed (amended on 2026-12-07 and 2026-12-12) |
| 0010 | [`game_content` crate, pure and Bevy-free, for packs, ids and the content hash](0010-crate-game-content.md) | Proposed |
| 0011 | [Packs with a `pack.ron` manifest, topological order with ties broken by id, enforced namespace](0011-packs-and-manifest.md) | Proposed (amendment of 2026-12-08, one file per definition: accepted) |
| 0012 | [The server sends the client a hash-verified registry snapshot, never code](0012-content-synchronisation.md) | Proposed (amended on 2026-12-07 and 2026-12-12) |
| 0013 | [Server-side Wasm mod scripts, on wasmtime, with a WIT contract (component model)](0013-wasmtime-script-runtime-and-component-model.md) | Superseded by ADR-0050 (2026-12-22) |
| 0014 | [Chunks pushed by the server on a reliable ordered `World` channel, edits acknowledged by `seq` and checked by revision](0014-server-pushed-chunks.md) | Proposed |
| 0015 | [Pure `game_worldgen` crate, without Bevy, deterministic from the seed](0015-crate-game-worldgen.md) | Proposed (amended on 2026-12-07 and 2026-12-12) |
| 0016 | [Coarse global map computed at server start, read-only input to chunk generation](0016-coarse-global-map-computed-at-server-start.md) | Proposed |
| 0017 | [Static water, non-solid `core:water` block placed by generation, `LIQUID` flag](0017-static-water.md) | Superseded by ADR-0047 (2026-12-22) |
| 0018 | [Integrated server for solo and LAN, in a `game` binary that assembles `game_client` and `game_server`](0018-integrated-server-solo-and-lan.md) | Proposed (amended on 2026-12-11 and 2026-12-12) |
| 0019 | [Biome tint: per-column biome ids in `ChunkData`, blended client-side into the vertex colour](0019-biome-tint.md) | Proposed |
| 0020 | [Layered configuration in RON: server file, world settings locked at creation, client file](0020-layered-configuration.md) | Accepted |
| 0021 | [Block definition model: one id per state, engine behaviours selected by data, fields split by consumer](0021-block-definition-model.md) | Accepted |
| 0022 | [Block appearance: 32×32 texture array, client-side appearance files, three render buckets, box models](0022-block-appearance.md) | Accepted (amended 2026-12-20; amendments of 2026-12-22 and 2026-12-23 Proposed) |
| 0023 | [Item definition model: one file per item type, optional sections, generated block items, name-keyed persistence, shared mining formula](0023-item-definition-model.md) | Accepted |
| 0024 | [Inventories authoritative in the ECS, persisted through one ordered item journal (amends ADR 0006)](0024-inventory-persistence-ordered-journal.md) | Accepted |
| 0025 | [Inventory protocol: closed slot intents with expectations, server-computed results, slot deltas on a new `Ui` channel](0025-inventory-protocol.md) | Accepted |
| 0026 | [Server-granted fly mode: a held input bit simulated in `game_sim`, gated by a replicated capability](0026-server-granted-fly-mode.md) | Accepted |
| 0027 | [Local agent debug channel: Bevy Remote Protocol on loopback, behind a dev feature, with an allowlist of methods](0027-local-agent-debug-channel.md) | Accepted |
| 0028 | [Client app states and in-process session lifecycle](0028-client-app-states-and-in-process-session-lifecycle.md) | Proposed (amended 2026-12-22: the options screen) |
| 0029 | [Realistic survival sandbox on large servers: 100 players with ease, 1000 as the target](0029-realistic-survival-sandbox-on-large-servers.md) | Proposed |
| 0030 | [Load-test bots in a `game_bots` crate, measured through server tick histograms](0030-load-test-bots-and-server-tick-histograms.md) | Proposed |
| 0031 | [Commands, capabilities and ranked roles, noclip and spectator](0031-commands-capabilities-and-ranked-roles-noclip-and-spectator.md) | Accepted |
| 0032 | [Player interest management: a server grid of chunk columns drives replication visibility, then distance bands and a visible cap for crowds](0032-player-interest-management-by-cell-grid.md) | Proposed |
| 0033 | [Block states as resolved ids, blocks composed of typed components, placement by inputs](0033-block-states-and-components.md) | Proposed (the owner approved its sixteen decisions on 2026-12-13; the component schema is refined by `reports/Modular block components.md` before B1-6; `becomes` amendment Proposed 2026-12-23) |
| 0034 | [Block shapes per consumer on a 1/16 grid, one local frame](0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md) | Accepted (2026-12-17) |
| 0035 | [Placement resolved from the aimed cell by one shared function](0035-placement-resolved-from-the-aimed-cell.md) | Accepted (2026-12-17) |
| 0036 | [Two-part cells: halves as states, a second layer per chunk](0036-two-part-cells-halves-as-states-a-second-layer-per-chunk.md) | Accepted (2026-12-17, amended 2026-12-18) |
| 0037 | [Missing content is removed after a verified backup, with consent bound to what is removed](0037-missing-content-removed-after-a-verified-backup.md) | Accepted |
| 0038 | [Lost support checks are rebuilt when chunks load, never stored](0038-lost-support-checks-are-rebuilt-when-chunks-load.md) | Accepted |
| 0039 | [The engine pack `mossholm` holds only built-ins, the game is the pack `mossholm_survival`](0039-engine-pack-mossholm-and-game-pack-mossholm-survival.md) | Accepted (amended 2026-12-19) |
| 0040 | [Block tags are declared on blocks and merged as a union](0040-block-tags-are-declared-on-blocks-and-merged-as-a-union.md) | Accepted |
| 0041 | [Blocks change state by a validated interact edit with an expected state](0041-blocks-change-state-by-a-validated-interact-edit-with-an-exp.md) | Accepted (`interact` amendment Proposed 2026-12-22) |
| 0042 | [Light is computed by the client from blocks, the server sends only the open sky](0042-light-is-computed-by-the-client-from-blocks-the-server-sends.md) | Accepted (amended 2026-12-20, three times; light thread amendment Proposed 2026-12-21, dampening Proposed 2026-12-23) |
| 0043 | [Player characters are blocky humanoids with layered pixel skins composited on the GPU](0043-player-characters-are-blocky-humanoids-with-layered-pixel-sk.md) | Accepted (2026-12-20, amended twice 2026-12-21) |
| 0044 | [The base rendering is plain voxel shading; cast shadows and the toon look are shader packs](0044-the-base-rendering-is-plain-voxel-shading-cast-shadows-and-t.md) | Proposed (2026-12-21) |
| 0045 | [Connected structures collapse in one bounded event when they lose the ground](0045-connected-structures-collapse-in-one-bounded-event-when-they.md) | Proposed (2026-12-21; `falls` amendment 2026-12-22, `span` and `chance` 2026-12-23) |
| 0046 | [Far view: the server streams surface tiles the client draws as scaled chunk meshes](0046-far-view-the-server-streams-surface-tiles-the-client-draws-a.md) | Proposed (2026-12-21) |
| 0047 | [Fluids live in their own chunk layer and flow by budgeted scheduled events](0047-fluids-live-in-their-own-chunk-layer-and-flow-by-budgeted-sc.md) | Proposed (2026-12-22) |
| 0048 | [The options menu edits the client's settings live, and the game writes `client.ron` at runtime](0048-the-options-menu-edits-client-settings-live-and-the-game-wri.md) | Proposed (2026-12-22) |
| 0049 | [Client input goes through bevy_enhanced_input actions, with bindings stored in the game's own format](0049-client-input-goes-through-bevy-enhanced-input-actions-with-b.md) | Proposed (2026-12-22) |
| 0050 | [Mods are written in Luau, behind the WIT contract, inside a sandbox with deterministic budgets](0050-mods-are-written-in-luau-behind-the-wit-contract-inside-a-sa.md) | Accepted (2026-12-22) |
| 0051 | [Movement surfaces and climbing are predicted block data in fixed point](0051-movement-surfaces-and-climbing-are-predicted-block-data-in-f.md) | Proposed (2026-12-22) |
| 0052 | [A persisted world clock and one per-chunk scheduler for scheduled block events](0052-a-persisted-world-clock-and-one-per-chunk-scheduler-for-sche.md) | Proposed (2026-12-22) |
| 0053 | [Timed block processes are pure functions of the world clock, caught up at load](0053-timed-block-processes-are-pure-functions-of-the-world-clock-.md) | Proposed (2026-12-22, amended 2026-12-23) |
| 0054 | [AI agents play the real client offscreen, through an MCP server over the debug channel](0054-ai-agents-play-the-real-client-offscreen-through-an-mcp-serv.md) | Proposed (2026-12-22) |
| 0056 | [Blocks of several cells are one state per part, held together by the support rule](0056-blocks-of-several-cells-are-one-state-per-part-held-together.md) | Proposed (2026-12-23) |
| 0057 | [A push moves blocks one cell in one set of changes, drawn by the clients](0057-a-push-moves-blocks-one-cell-in-one-set-of-changes.md) | Proposed (2026-12-23) |
| 0058 | [A block answers what happens to it with a closed table of rules, on the server](0058-a-block-answers-what-happens-to-it-with-a-closed-table-of-ru.md) | Proposed (2026-12-23) |
| 0059 | [The moving parts of a block stay in its chunk's mesh, and the vertex shader puts them in place](0059-the-moving-parts-of-a-block-stay-in-its-chunks-mesh-and-the-.md) | Proposed (2026-12-23) |
| 0060 | [A block spreads onto the cells around it, judged on the cell it takes, when something there changes](0060-a-block-spreads-onto-the-cells-around-it-when-one-of-them-changes.md) | Proposed (2026-12-23) |
