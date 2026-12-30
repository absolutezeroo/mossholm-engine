# The folders of a pack, grouped by role

Asked by the owner on 2026-12-30 ("models, skins, interface, recipes, tags, all in the same place").
The layout and why: ADR 0011, amendment of 2026-12-30. This page says what had to follow, and how it is checked.

| What | Where | Checked by |
|---|---|---|
| Files moved, unchanged names; `worldgen.ron` not changed by a byte, since a world compares its text | `content/*/` | `the_repository_content_loads_from_disk` |
| Readers of the folders | `PackTexts::read`, `PackRules::read` (`game_content`), `startup` (`game_server`), `content` (`game_client`), the examples `content_report`, `families`, `worldmap` | the tests of each, `cargo xtask content-report` |
| A folder left at its former place is an error with the new one | `listing::moved_entries` | `what_a_pack_has_at_an_old_place_is_told_with_the_new_one`, and `startup`'s test of what is refused |
| `tags/blocks/` travels, nothing else of `tags/`, no link above it is followed | `assets::is_asset_path`, `ServedAssets::read` | `only_the_packs_asset_folders_travel`, `a_link_out_of_the_pack_is_not_served` |
| Purchased models stay out of the repository at both places | `.gitignore` | `git check-ignore` |
| Generators write to the new places | `tools/character_models/`, `tools/creature_models/`, `tools/item_models/`, `tools/grower/` | run again, they change nothing |

Not done: subfolders inside `blocks/`, `items/` or `crafting/recipes/`. The owner does not mind the long lists.
