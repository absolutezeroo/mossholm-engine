# Mossholm · UI guidelines

**Grove · Survival pack** · 28 December 2026 · Suggested path `docs/design/ui/MOSSHOLM_UI_GUIDELINES.md`

Use this guide when drawing a screen, editing a look or reviewing a capture. The values in sections 1–3 come from the survival pack at [0c2d0e93][pack]. The composition rules and review checklist are design recommendations. Other packs may choose their own visual identity.

## 1. Visual direction

Keep the world visible. On the title screen, place the logo and primary action against a quiet part of the landscape. Protect the lake and skyline from overlapping panels. When the window narrows, crop decorative scenery before shrinking the controls. Avoid adding a decorative character unrelated to the player's world.

Use dark matte surfaces, pale lettering, moss accents and restrained warm metal details. Give the primary action the brightest surface. Reserve the gold outline for keyboard focus. Pixel detail belongs on edges, icons and pressed faces. Keep the area behind text quiet.

| Role | Pack value | Use |
|---|---|---|
| Backdrop | `#111217B9` | Translucent veil over scenery. The final byte is alpha |
| Loading backdrop | `#232428` | Opaque background while loading |
| Body / secondary text | `#F8F3DF` / `#C7C5B9` | Labels and supporting information |
| Heading / section | `#FFF5DA` / `#C6D879` | Screen title and section labels |
| Ink | `#102321` | Text on the bright action surface |
| Focus | `#FFD179` | Keyboard outline |
| Notice / danger | `#FFAF96` | Warnings and irreversible actions, always paired with explicit wording |
| Field | `#191B1D` | Editable surface |
| Default button / border | `#41464A` / `#696D68` | Theme fallback when a textured face is absent |

Check text against the final composited image, especially over snow, water, sky and torchlight. If the label disappears, strengthen the local backing before adding a shadow to every letter.

## 2. Type and spacing

Sizes below are design units before UI scaling. Preserve the player's scale preference.

| Role | Current size | Guidance |
|---|---:|---|
| Theme title | 48 | Reserve for a major title |
| `heading` | 30 | Name the current screen |
| `hero` | 24 | One prominent invitation on the title screen |
| Button | 20 | Use short verbs |
| `section` | 19 | Group related settings |
| Row / notice | 18 | Values, metadata and recovery instructions |
| Small | 15 | Optional supporting details |

Start with the theme's 48-unit button height, 40-unit row height, 10-unit list gap and 6-unit tab gap. The default button width is 250 and the compact width is 122. Let translated labels determine whether the compact option fits. Preserve room for the 3-unit focus outline and its 2-unit offset.

On large screens, constrain reading width and let scenery or useful list content take the remaining space. In a narrow parent, move actions to a new row, then stack columns. Scroll the content if necessary. Keep the focused control visible during reflow.

## 3. Controls and motion

Use the named styles in [styles.ron][styles]. The following is a property fragment for an existing menu button.

```ron
style: "action",
```

| Style | Intended use | Example |
|---|---|---|
| `hero` | Inherits the primary face with larger text | Play |
| `action` | Main forward action in the current task | Create world, Join |
| `soft` | Secondary navigation or cancellation | Options, Back, Cancel |
| `danger` | Text treatment for an irreversible action | Delete world |
| `heading`, `section` | Text hierarchy | Options, Video |

A danger text style alone does not supply a button surface. Retain the appropriate interactive face and apply the warning treatment to the label through the supported component or style binding.

Both primary and secondary faces use a four-unit slice and dedicated normal, hover, pressed and disabled textures. Preserve the corners and stretch the center. Keep the pointer target fixed. The pressed content moves down two units.

| State entered | Current duration | Review check |
|---|---:|---|
| Hover | 115 ms | The face brightens without moving adjacent controls |
| Pressed | 60 ms | The content sits lower while held |
| Normal | 100 ms | Leaving midway returns smoothly |
| Disabled | 90 ms | Activation stops immediately, even while the face changes |

Both styles use the Out curve. Keep focus visible above every enabled face. Selected, focused and unavailable must remain distinguishable. With reduced motion, show the final state immediately. Never make a player wait for an animation to accept input.

## 4. Screen recipes

| Screen | Composition | Narrow-window behavior |
|---|---|---|
| Title | Logo, one Play action and a compact group of secondary actions | Protect the logo and controls. Crop decorative artwork |
| Solo | Keep search and order near the list. A row pairs a preview with name, metadata, status and actions | Move creation above the list. Wrap row actions before clipping the world name |
| Create world | Group name and essential settings first. Keep advanced settings visually subordinate | Use one scrolling column. Preserve the draft and reveal invalid fields |
| Options | Align labels and values. Make the current category visible | Stack the value below a long label. Keep the selected tab reachable |
| Pause | Let the world remain recognizable behind the veil. Put Resume first | Keep Resume and exit reachable without overlapping |
| Inventory and crafting | Align slot grids. Give the carried stack, hovered slot and selected recipe distinct feedback | Keep slots usable and move secondary detail out of the way first |
| HUD | Keep the aiming area clear. Group related gauges near their owner | Protect the hotbar and warnings before decorative elements |
| Error or confirmation | Name the affected world and consequence. Offer a safe way back | Wrap the full consequence. Never truncate the target of an irreversible action |

### Inventory detail

Highlight only the slot under the pointer. Keep a separate marker for keyboard focus. Draw the carried stack above the grid without stealing pointer input. Move the tooltip to the opposite side near an edge. On a rejected move, restore the authoritative quantity and explain the rejection when useful.

### Copy and recovery

Choose a verb that names the action. Localize every visible string through the pack's language resources. Keep player-supplied names literal. Examples below show intended wording, not translation keys.

| Situation | English | Français |
|---|---|---|
| Filter has no matches | No worlds match your search. | Aucun monde ne correspond à ta recherche. |
| Destructive confirmation | Delete “Oak Valley”? This cannot be undone. | Supprimer « Oak Valley » ? Cette action est irréversible. |
| Save failed | Saving failed. Keep this world open and try again. | Échec de la sauvegarde. Garde ce monde ouvert et réessaie. |

Only offer recovery actions the screen can perform. Persistent problems stay visible until resolved. A short success message may disappear on its own.

## 5. Review before merging

- [ ] Capture a narrow window, 1280 × 720, 1920 × 1080, ultrawide and 4K. Record logical size, OS scaling and UI scale.
- [ ] Compare French and English with a long world name, accented characters and a large text setting where supported.
- [ ] Navigate by keyboard alone. Open a dialog, cancel it and confirm focus returns to the opener or a surviving neighbor.
- [ ] Check hover, press, drag away, release, disabled and rapid repeat. One activation produces one action. A popup dismissal never clicks through.
- [ ] Check an empty list, a full list, a missing preview, a blocked world and a failed save using disposable data.
- [ ] Resize during editing and scrolling. Keep the draft, selection and visible anchor. Check the lowest reachable action.
- [ ] Repeat with reduced motion. Check the static result over bright and dark scenes.
- [ ] Compare the actual pack against the expected style. An engine fallback can remain clickable while showing the wrong artwork.

Record the screen, pack revision, input device, expected result and capture for any failure. Mark untested cases explicitly.

For engine behavior and delivery work, see [MOSSHOLM_UI_ARCHITECTURE.md](MOSSHOLM_UI_ARCHITECTURE.md) and [MOSSHOLM_UI_EXTENSIONS.md](MOSSHOLM_UI_EXTENSIONS.md). The [theme][theme] and [named styles][styles] remain the reference for shipped values.

[pack]: https://github.com/absolutezeroo/mossholm-engine/tree/0c2d0e93892c27d6617c667da847a228e9c92966/content/mossholm_survival/assets/ui
[theme]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/content/mossholm_survival/assets/ui/theme.ron
[styles]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/content/mossholm_survival/assets/ui/styles.ron
