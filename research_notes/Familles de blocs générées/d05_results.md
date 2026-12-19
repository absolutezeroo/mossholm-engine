# D05 experiment: results (2026-12-19)

The experiment of `reports/Familles de blocs générées.md` ("The D05 experiment"), run on the base pack itself instead of a test folder: the owner chose the offline generator (option B), names `{material}_{shape}` from the base block, an override table, and to supply new wood textures later. So the three "species" are the materials that already have textures (cobblestone, stone, oak planks; oak log for slabs only) and the two shapes are slab and stairs. The scenarios of steps 2 to 5 ran on a copy of the pack (`cargo xtask families --pack <copy>`, `cargo xtask content-report --pack <copy> --against <report>`), never on the shipped files.

Tools: `game_content::families` (`expand`, commit `a3a377d`), `cargo xtask families [--check]` (`6cfa22c`), the family `content/mossholm/families/stone_and_wood.ron` (`3578ddc`).

| Step | What was done | Measured | Result |
|---|---|---|---|
| 1. Equivalence | The five hand-written members (cobblestone slab and stairs, stone, oak planks and oak log slabs) replaced by the family's output | `cargo xtask content-report` text before and after; `--against` | **Identical**, text and provenance included (`defined in mossholm/blocks/<member>.ron` unchanged): ids, preimage, shape digests, flags, appearances' layers. Passes. |
| 2. Shared edit | The stairs' upper step moved one sixteenth (one string in the family) | Files written; `compare_reports` | 1 input edit, 3 files rewritten (the three stairs), **exactly 3 risks** "shapes changed". Passes. |
| 3. Single-member override | `(member: "stone_stairs", color: (150, 150, 160))` added | Files written; `--check`; `compare_reports` | 1 file rewritten, no drift. **Finding**: `compare_reports` lists no change for a map colour change (the colour is hashed, but the report has no colour line); a gap of the content report (D11), not of the families. |
| 4. Rename | The shape `slab` renamed `half` | Orphans; `compare_reports` | The tool names the 8 orphaned files and deletes nothing (it fails until a person removes them); after removal, **4 risks** "block type removed; its rows become placeholders": the generator emits no aliases, by design. A rename stays a human decision (the owner keeps `{material}_{shape}` names); a shape's `former_names` generating `aliases` is the follow-up if one is ever needed. |
| 5. Removal | The oak planks material removed from `members` | Orphans; `compare_reports` | 4 orphans named; after removal, ids 72 → 57, 2 risks "type removed" (placeholders: the D05 behaviour pinned by `a_missing_packs_block_still_holds_what_stands_on_it`). Passes. |
| 6. Provenance | Where does `stone_stairs`' look come from? | Hops | The report says `defined in mossholm/blocks/stone_stairs.ron`; that file's first two lines name `families/stone_and_wood.ron`, material `stone`, shape `stairs`: **one hop**. |
| 7. Limits | The shipped pack with the two new stairs | `content-report` | ids 72 / 65,536; preimage 5,342 / 4 MiB; longest key 53 / 96 bytes; 16 / 256 texture layers. About 67 preimage bytes per id (removing 15 ids saved 1,009 bytes). Extrapolated, 30 species × (slab 7, stairs 8, a 16-state fence, a 32-state door) ≈ 1,890 ids (2.9 %) and ≈ 127 KB (3 %): far from the caps. The key cap holds (`mossholm:dark_oak_planks_stairs[facing=north,half=bottom]` is 57 bytes). The first real limit is texture layers: three textures per species (planks, log side, log top) and a door's two make 150 for 30 species, before anything else. |
| 8. Friction | Wiring | Lines, time | Per member: 2 lines in `test_support` (block and appearance), its states in `shipped_core_pack_loads` (7 to 8 lines). `cargo xtask families --check` takes under a second once built, in `cargo xtask ci`; `cargo nextest` also catches drift (`the_shipped_generated_files_are_the_families_expansion`). Adding the two stairs was two edits of `members` and the list lines. |

## Decision rule (the report's proposal)

Promote shape profiles to the pack format (option D) if, at scale, the shared-edit and single-member scenarios cost more than one input edit plus one command, or if overrides need more than an exact-name table. Both scenarios cost exactly one edit and one command, and the override table sufficed. **Keep B**; revisit when a second family (fences, doors) or the multi-pack loader arrives.

## Follow-ups found

- The content report's comparison ignores map colours (step 3).
- A shape or material rename has no alias path yet (step 4): add `former_names` only when a rename is decided.
- Texture layers are the first limit for many species (step 7): watch them with each new wood.
