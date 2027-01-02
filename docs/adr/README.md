# Architecture decisions (ADR)

An ADR = one decision, its context and its consequences. The template is in `0000-template.md`, the procedure in the `write-adr` skill.

Amendments are dated in each file, under the decision; the table does not repeat them.

As long as an ADR is "Proposed", the decision is a recommendation: validate it (status "Accepted") or reject it before building on it.

On 2026-12-23 the owner accepted every decision that was built by then, with its amendments that were built: one that says "Proposed" in its text was so when written.

On 2026-12-25, asked about the decisions built since (0052, 0053 and 0056 to 0060), the owner left it to the agent to accept them, with thorough research wherever there was a doubt. Each was compared with the code, and says where the code differs and what is recommended for its open points. What is recommended there and not built is still a proposal.

Later that day the owner accepted what was built and still said "Proposed": ADR 0072 and 0073, the amendments of ADR 0014, `interact` (0041), `falls`, `span` and `chance` (0045), which worlds distrust the fluid they generated (0047); and chose how a world of an older generator opens (0020).

On 2027-01-01 the owner accepted the decisions on creatures: ADR 0096, 0097, 0102, 0103 and 0105.

Still proposed: ADR 0054, whose MCP server is not built. The shared scheduler (0047) was not built: the fluids keep their own (0052).

| No. | Title | Status |
|---|---|---|
| 0001 | [Flat Cargo workspace with a virtual manifest, crates split by layer](0001-workspace-layout.md) | Accepted (2026-12-23) |
| 0002 | [Authoritative server, fixed-step simulation at 30 Hz](0002-authoritative-server-tick-rate.md) | Accepted (2026-12-23) |
| 0003 | [lightyear 0.31 networking stack (bevy_replicon 0.45 as the alternative)](0003-networking-stack.md) | Accepted (2026-12-23) |
| 0004 | [postcard serialisation, bitcode reserved for the measured hot path, bincode forbidden](0004-serialization.md) | Accepted (2026-12-23) |
| 0005 | [Paletted 32³ chunks (Uniform / Paletted / Direct)](0005-chunk-format.md) | Accepted (2026-12-23) |
| 0006 | [SQLite (one file per world, amendment of 2026-12-08), transactions for items, write-behind for the rest](0006-persistence.md) | Accepted (2026-12-23) |
| 0007 | [Fixed-point simulation at 1/4096 of a block, without transcendental functions](0007-fixed-point-simulation.md) | Accepted (2026-12-23) |
| 0008 | [In-house kinematic character controller, without a physics engine](0008-in-house-kinematic-controller.md) | Accepted (2026-12-23) |
| 0009 | [Data-driven content, `BlockId` = id in the world's name→id table](0009-data-driven-content.md) | Accepted (2026-12-23) |
| 0010 | [`game_content` crate, pure and Bevy-free, for packs, ids and the content hash](0010-crate-game-content.md) | Accepted (2026-12-23) |
| 0011 | [Packs with a `pack.ron` manifest, topological order with ties broken by id, enforced namespace](0011-packs-and-manifest.md) | Accepted (2026-12-23) |
| 0012 | [The server sends the client a hash-verified registry snapshot, never code](0012-content-synchronisation.md) | Accepted (2026-12-23) |
| 0013 | [Server-side Wasm mod scripts, on wasmtime, with a WIT contract (component model)](0013-wasmtime-script-runtime-and-component-model.md) | Superseded by ADR-0050 (2026-12-22) |
| 0014 | [Chunks pushed by the server on a reliable ordered `World` channel, edits acknowledged by `seq` and checked by revision](0014-server-pushed-chunks.md) | Accepted (2026-12-23) |
| 0015 | [Pure `game_worldgen` crate, without Bevy, deterministic from the seed](0015-crate-game-worldgen.md) | Accepted (2026-12-23) |
| 0016 | [Coarse global map computed at server start, read-only input to chunk generation](0016-coarse-global-map-computed-at-server-start.md) | Accepted (2026-12-23) |
| 0017 | [Static water, non-solid `core:water` block placed by generation, `LIQUID` flag](0017-static-water.md) | Superseded by ADR-0047 (2026-12-22) |
| 0018 | [Integrated server for solo and LAN, in a new `game` binary that assembles `game_client` and `game_server`](0018-integrated-server-solo-and-lan.md) | Accepted (2026-12-23) |
| 0019 | [Biome tint: per-column biome ids in `ChunkData`, colours in the content, blended client-side into the vertex colour](0019-biome-tint.md) | Accepted (2026-12-23) (amendment on what an id is and how a tint is drawn Proposed 2026-12-26) |
| 0020 | [Layered configuration in RON: server file, world settings locked at creation, client file](0020-layered-configuration.md) | Accepted |
| 0021 | [Block definition model: one id per state, engine behaviours selected by data, fields split by consumer](0021-block-definition-model.md) | Accepted |
| 0022 | [Block appearance: 32×32 texture array, client-side appearance files, three render buckets, box models](0022-block-appearance.md) | Accepted (amendments of 2026-12-22 and 2026-12-23 Proposed; 2,048 texture layers since 2027-01-02) |
| 0023 | [Item definition model: one file per item type, optional sections, generated block items, name-keyed persistence, shared mining formula](0023-item-definition-model.md) | Accepted |
| 0024 | [Inventories authoritative in the ECS, persisted through one ordered item journal (amends ADR 0006)](0024-inventory-persistence-ordered-journal.md) | Accepted |
| 0025 | [Inventory protocol: closed slot intents with expectations, server-computed results, slot deltas on a new `Ui` channel](0025-inventory-protocol.md) | Accepted |
| 0026 | [Server-granted fly mode: a held input bit simulated in `game_sim`, gated by a replicated capability](0026-server-granted-fly-mode.md) | Accepted |
| 0027 | [Local agent debug channel: Bevy Remote Protocol on loopback, behind a dev feature, with an allowlist of methods](0027-local-agent-debug-channel.md) | Accepted |
| 0028 | [Client app states and in-process session lifecycle](0028-client-app-states-and-in-process-session-lifecycle.md) | Accepted (2026-12-23) (amended 2026-12-22: the options screen) |
| 0029 | [Realistic survival sandbox on large servers: 100 players with ease, 1000 as the target](0029-realistic-survival-sandbox-on-large-servers.md) | Accepted (2026-12-23) |
| 0030 | [Load-test bots in a `game_bots` crate, measured through server tick histograms](0030-load-test-bots-and-server-tick-histograms.md) | Accepted (2026-12-23) |
| 0031 | [Commands, capabilities and ranked roles, noclip and spectator](0031-commands-capabilities-and-ranked-roles-noclip-and-spectator.md) | Accepted |
| 0032 | [Player interest management: a server grid of chunk columns drives replication visibility, then distance bands and a visible cap for crowds](0032-player-interest-management-by-cell-grid.md) | Accepted (2026-12-23) |
| 0033 | [Block states as resolved ids, blocks composed of typed components, placement by inputs](0033-block-states-and-components.md) | Accepted (2026-12-23) (its component schema is refined by `reports/Modular block components.md`; `becomes` amendment Proposed 2026-12-23, `property_aliases` amendment Proposed 2026-12-28) |
| 0034 | [Block shapes per consumer on a 1/16 grid, one local frame](0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md) | Accepted (2026-12-17) |
| 0035 | [Placement resolved from the aimed cell by one shared function](0035-placement-resolved-from-the-aimed-cell.md) | Accepted (2026-12-17) |
| 0036 | [Two-part cells: halves as states, a second layer per chunk](0036-two-part-cells-halves-as-states-a-second-layer-per-chunk.md) | Accepted (2026-12-17) |
| 0037 | [Missing content is removed after a verified backup, with consent bound to what is removed](0037-missing-content-removed-after-a-verified-backup.md) | Accepted |
| 0038 | [Lost support checks are rebuilt when chunks load, never stored](0038-lost-support-checks-are-rebuilt-when-chunks-load.md) | Accepted |
| 0039 | [The engine pack `mossholm` holds only built-ins, the game is the pack `mossholm_survival`](0039-engine-pack-mossholm-and-game-pack-mossholm-survival.md) | Accepted |
| 0040 | [Block tags are declared on blocks and merged as a union](0040-block-tags-are-declared-on-blocks-and-merged-as-a-union.md) | Accepted |
| 0041 | [Blocks change state by a validated interact edit with an expected state](0041-blocks-change-state-by-a-validated-interact-edit-with-an-exp.md) | Accepted (`interact` amendment accepted 2026-12-25; `use` proposed) |
| 0042 | [Light is computed by the client from blocks, the server sends only the open sky](0042-light-is-computed-by-the-client-from-blocks-the-server-sends.md) | Accepted (light thread amendment Proposed 2026-12-21, flat light and brightness Proposed 2026-12-27, dampening Proposed 2026-12-23) |
| 0043 | [Player characters are blocky humanoids with layered pixel skins composited on the GPU](0043-player-characters-are-blocky-humanoids-with-layered-pixel-sk.md) | Accepted (2026-12-20; 32 texels to a block since 2027-01-02) |
| 0044 | [The base rendering is plain voxel shading; cast shadows and the toon look are shader packs](0044-the-base-rendering-is-plain-voxel-shading-cast-shadows-and-t.md) | Accepted (2026-12-23) |
| 0045 | [Connected structures collapse in one bounded event when they lose the ground](0045-connected-structures-collapse-in-one-bounded-event-when-they.md) | Accepted (2026-12-23) (`falls`, `span` and `chance` amendments accepted 2026-12-25) |
| 0046 | [Far view: the server streams surface tiles the client draws as scaled chunk meshes](0046-far-view-the-server-streams-surface-tiles-the-client-draws-a.md) | Accepted (2026-12-23; hidden level and exact tiles in parts Proposed 2026-12-27) |
| 0047 | [Fluids live in their own chunk layer and flow by budgeted scheduled events](0047-fluids-live-in-their-own-chunk-layer-and-flow-by-budgeted-sc.md) | Accepted (2026-12-23) (amendment on which worlds distrust their generated fluid accepted 2026-12-25) |
| 0048 | [The options menu edits the client's settings live, and the game writes `client.ron` at runtime](0048-the-options-menu-edits-client-settings-live-and-the-game-wri.md) | Accepted (2026-12-23) |
| 0049 | [Client input goes through bevy_enhanced_input actions, with bindings stored in the game's own format](0049-client-input-goes-through-bevy-enhanced-input-actions-with-b.md) | Accepted (2026-12-23) |
| 0050 | [Mods are written in Luau, behind the WIT contract, inside a sandbox with deterministic budgets](0050-mods-are-written-in-luau-behind-the-wit-contract-inside-a-sa.md) | Accepted (2026-12-22) |
| 0051 | [Movement surfaces and climbing are predicted block data in fixed point](0051-movement-surfaces-and-climbing-are-predicted-block-data-in-f.md) | Accepted (2026-12-23) |
| 0052 | [A persisted world clock and one per-chunk scheduler for scheduled block events](0052-a-persisted-world-clock-and-one-per-chunk-scheduler-for-sche.md) | Accepted (2026-12-25) |
| 0053 | [Timed block processes are pure functions of the world clock, caught up at load](0053-timed-block-processes-are-pure-functions-of-the-world-clock-.md) | Accepted (2026-12-25) |
| 0054 | [AI agents play the real client offscreen, through an MCP server over the debug channel](0054-ai-agents-play-the-real-client-offscreen-through-an-mcp-serv.md) | Proposed (2026-12-22) |
| 0055 | [Bodies are pack data in the content snapshot, named by a predicted component](0055-bodies-are-pack-data-in-the-content-snapshot-named-by-a-predicted-component.md) | Proposed (2026-12-22) |
| 0056 | [Blocks of several cells are one state per part, held together by the support rule](0056-blocks-of-several-cells-are-one-state-per-part-held-together.md) | Accepted (2026-12-25) |
| 0057 | [A push moves blocks one cell in one set of changes, drawn by the clients](0057-a-push-moves-blocks-one-cell-in-one-set-of-changes.md) | Accepted (2026-12-25) |
| 0058 | [A block answers what happens to it with a closed table of rules, on the server](0058-a-block-answers-what-happens-to-it-with-a-closed-table-of-ru.md) | Accepted (2026-12-25) |
| 0059 | [The moving parts of a block stay in its chunk's mesh, and the vertex shader puts them in place](0059-the-moving-parts-of-a-block-stay-in-its-chunks-mesh-and-the-.md) | Accepted (2026-12-25) |
| 0060 | [A block spreads onto the cells around it, judged on the cell it takes, when something there changes](0060-a-block-spreads-onto-the-cells-around-it-when-one-of-them-changes.md) | Accepted (2026-12-25) |
| 0070 | [A block edit is applied at the tick its client made it](0070-a-block-edit-is-applied-at-the-tick-its-client-made-it.md) | Accepted (2026-12-23) |
| 0071 | [Mod screens are free layouts in packs, split from a server-side definition of what they bind](0071-mod-screens-are-free-layouts-in-packs-split-from-a-server-si.md) | Accepted (2026-12-24) |
| 0073 | [Texts are keys, found in one language file per pack and language](0073-texts-are-keys-found-in-one-language-file-per-pack-and-language.md) | Accepted (2026-12-25) |
| 0072 | [A world chooses its game pack and its add-on packs, in its `world.ron`](0072-a-world-chooses-its-game-pack-and-its-add-on-packs.md) | Accepted (2026-12-25) |
| 0074 | [Player animation is a stack of layers the engine owns and packs fill](0074-player-animation-is-a-stack-of-layers-the-engine-owns-and-pa.md) | Proposed (2026-12-25) |
| 0075 | [A signal is worked out from its sources, one network at a time](0075-a-signal-is-worked-out-from-its-sources-one-network-at-a-tim.md) | Proposed (2026-12-25) |
| 0076 | [A block may be drawn from a free model of turned quads](0076-a-block-may-be-drawn-from-a-free-model-of-turned-quads.md) | Proposed (2026-12-25) |
| 0077 | [The game's own profiler records, and Perfetto shows](0077-the-games-own-profiler-records-and-perfetto-shows.md) | Accepted (2026-12-25) |
| 0078 | [Block mechanisms are a domain under the world and the edits, with one contract](0078-block-mechanisms-are-a-domain-under-the-world-and-the-edits.md) | Accepted (2026-12-26) |
| 0079 | [The game's own menus are looks in packs, filled by a closed list of engine elements](0079-the-game-s-own-menus-are-looks-in-packs-filled-by-a-closed-l.md) | Accepted (2026-12-26) |
| 0080 | [The hour is a saved anchor over the world clock, and a pack describes the sky in rules and looks](0080-the-hour-is-a-saved-anchor-and-a-pack-describes-the-sky.md) | Proposed (2026-12-26) |
| 0081 | [Weather is a sequence of dated spells the server computes, and clients never get its seed](0081-weather-is-a-computed-sequence-of-dated-spells.md) | Proposed (2026-12-26) |
| 0082 | [A character is assembled from what the world's packs bring, and stays a look](0082-a-character-is-assembled-from-what-the-world-s-packs-bring.md) | Proposed (2026-12-26) |
| 0083 | [Particles are effects described by packs, and simulated on the client's processor](0083-particles-are-effects-of-packs-the-client-simulates.md) | Proposed (2026-12-26) |
| 0084 | [Sounds are described by packs, started by what the client sees, and heard through the world's own blocks](0084-sounds-are-described-by-packs-and-the-client-works-out-how-t.md) | Proposed (2026-12-26) |
| 0085 | [The card skips what the land hides, by cutting the opaque pass in two](0085-the-card-skips-what-the-land-hides-by-cutting-the-opaque-pas.md) | Proposed (2026-12-26) |
| 0086 | [Gauges, harm and statuses are pack data the server judges, that scripts may read and change](0086-gauges-harm-and-statuses-are-pack-data-judged-by-the-server.md) | Accepted (2027-01-01) |
| 0087 | [The sides of a chunk that face away are left out, by drawing a run of its indices](0087-the-sides-of-a-chunk-that-face-away-are-left-out-by-drawing-a-run-of-its-indices.md) | Proposed (2026-12-26) |
| 0088 | [A container's stacks belong to its cell, not to its block](0088-a-container-s-stacks-belong-to-its-cell-not-to-its-block.md) | Accepted (2027-01-01; amended 2026-12-27: spilled when its block goes) |
| 0089 | [The work behind the frame shares a number of places, counted from the machine](0089-the-work-behind-the-frame-shares-a-number-of-places.md) | Proposed (2026-12-26) |
| 0090 | [A whole block's face takes eight bytes a corner, and every index two](0090-a-whole-block-s-face-takes-eight-bytes-a-corner.md) | Accepted (2026-12-27; amended 2026-12-27: by mesh without lamp light) |
| 0091 | [Stacks lying in the world belong to their chunk, and are told by messages](0091-stacks-lying-in-the-world-belong-to-their-chunk.md) | Accepted (2027-01-01) |
| 0092 | [Drops and recipes are pack data, and recipes name a kind of place](0092-drops-and-recipes-are-pack-data-and-recipes-name-a-kind-of-place.md) | Proposed (2026-12-27) |
| 0093 | [What a field does is worked out on both sides, from an index of the fields by chunk](0093-what-a-field-does-is-worked-out-on-both-sides-from-an-index-by-chunk.md) | Proposed (2026-12-27) |
| 0094 | [A structure built block by block is looked for around its core, which remembers how far it is right](0094-a-structure-is-looked-for-around-its-core.md) | Proposed (2026-12-27) |
| 0095 | [Stacks are moved by the block that wants them, which sleeps while it cannot](0095-stacks-are-moved-by-the-block-that-wants-them-and-sleeps-otherwise.md) | Proposed (2026-12-27) |
| 0096 | [A creature belongs to its chunk, moves by a player's inputs, and is told by messages](0096-a-creature-belongs-to-its-chunk-moves-by-a-player-s-inputs-and-is-told-by-messages.md) | Accepted (2027-01-01) |
| 0097 | [A creature picks among the deeds of its file, by rank then by weight](0097-a-creature-picks-among-the-deeds-of-its-file-by-rank-then-by-weight.md) | Accepted (2027-01-01) |
| 0098 | [A block keeps an amount of one fluid, and the block that wants it moves it](0098-a-block-keeps-an-amount-of-one-fluid-and-the-block-that-wants-it-moves-it.md) | Proposed (2026-12-27) |
| 0099 | [A mode is a file of rules, and each player is in one](0099-a-mode-is-a-file-of-rules-and-each-player-is-in-one.md) | Accepted (2027-01-01) |
| 0100 | [What is worn lies in slots of the player that packs declare](0100-what-is-worn-lies-in-slots-of-the-player-that-packs-declare.md) | Accepted (2027-01-01) |
| 0101 | [Who is struck is found by the server, in what the attacker saw](0101-who-is-struck-is-found-by-the-server-in-what-the-attacker-saw.md) | Accepted (2026-12-28) |
| 0102 | [What a player does to a creature is a rule of its file, and what comes of it is saved with it](0102-what-a-player-does-to-a-creature-is-a-rule-of-its-file.md) | Accepted (2027-01-01) |
| 0103 | [Small life that only makes a place alive is each client's own](0103-small-life-that-only-makes-a-place-alive-is-each-clients-own.md) | Accepted (2027-01-01) |
| 0104 | [A failing script loses its event, and a pack out of commands waits](0104-a-failing-script-loses-its-event-and-a-noisy-pack-waits.md) | Accepted (2026-12-31) |
| 0105 | [What died in a region is counted, and time makes it up](0105-what-died-in-a-region-is-counted-and-time-makes-it-up.md) | Accepted (2027-01-01) |
| 0106 | [What flies is a function both sides know](0106-what-flies-is-a-function-both-sides-know.md) | Accepted (2027-01-01) |
| 0107 | [What improves a stack is a file, which the stack carries by name](0107-what-improves-a-stack-is-a-file-the-stack-carries-by-name.md) | Accepted (2027-01-01) |
| 0108 | [How dangerous a world is, is a file of the packs, changed any day](0108-how-dangerous-a-world-is-is-a-file-of-the-packs-changed-any-day.md) | Proposed (2027-01-01) |
| 0109 | [A server holds several realms: each is an entity with its own state, and whoever is in one says which](0109-a-server-holds-several-realms-each-is-an-entity-with-its-own.md) | Proposed (2027-01-01) |
| 0110 | [Rock lies in provinces apart from the surface, in flat layers between upright borders](0110-rock-lies-in-provinces-apart-from-the-surface.md) | Proposed (2027-01-02) |
