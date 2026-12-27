# Mossholm · UI architecture and delivery plan

27 December 2026 · [Engine revision fccf288](https://github.com/absolutezeroo/mossholm-engine/tree/fccf28872c2b1de5ada7e50ce865e2dda0eda200) · Technical design review · Suggested path `docs/design/ui/UI_ARCHITECTURE.md`

**Decision proposed.** Keep the validated RON format. First make one button behave identically in a native menu and a pack screen. Then prove that the world browser works in a narrow window, with a keyboard and long translations. These two changes unlock more design freedom than adding another set of textures.

This review covers the files linked below. It draws on source inspection. No runtime, frame time or accessibility results are claimed. Work packages are recommendations to reconcile with active branches before implementation. The responsive and Lake archives are separate prototypes. Their Rust changes do not count as upstream features.

## 1. Scope and prior work

| Existing reference | Responsibility to keep | Contribution of this document |
|---|---|---|
| `MOSSHOLM_UI_GUIDELINES.md` | Visual direction, palette, control states, keyboard and translation checks | How the runtime can implement those rules consistently |
| Inventory, containers and interfaces guide | Slot ownership, recipe operations, server validation and recovery | How layout changes preserve selection, pending actions and focus |
| [ADR 0079](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/docs/adr/0079-the-game-s-own-menus-are-looks-in-packs-filled-by-a-closed-l.md) | A shared look format, local menus and a finite set of actions | Extend reusable presentation while keeping authority boundaries |

## 2. What the code supports today

| Evidence | Present behavior | Consequence for designers |
|---|---|---|
| [Layout](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_content/src/screens/look.rs#L500) · [Bevy mapping](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/ui/look.rs#L65) | Rows, columns, pixel and percent sizes, margins, anchors, growth, clipping and maximum width. [Tabs](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/ui/tabs.rs#L33) already wrap. | General layouts lack independent alignment axes, grid tracks, aspect ratio and conditional reflow. Reuse tab behavior where appropriate. |
| [Menu scale](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/ui/scale.rs#L19) · [Inventory scale](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/screens/view.rs#L122) | At the default factor, menu scale stays at 1 on a 4K logical window. The upper limit never drops below 1. Inventory uses a separate integer canvas. | Increasing resolution does not automatically enlarge default controls. Applying the same reduction twice can shrink the inventory excessively. |
| [ButtonTextures](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_content/src/screens/look.rs#L487) · [Screen](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/screens/view.rs#L302) · [Menu](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/looks.rs#L1096) | Pack screens process state images. Menu buttons use a static element image and [theme feedback](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/ui/button.rs#L142). | The same artwork can mask hover feedback in a menu. Share visual state resolution. Keep input dispatch separate. |
| [Solo contract](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_content/src/screens/menu.rs#L229) · [World data](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/menu/solo.rs) | World rows expose name and details, require play and delete, and disable icons. | A real thumbnail needs a source, an allowed binding and a renderer. The decorative vistas in Lake can repeat. |
| [Validation](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_content/src/screens/load.rs#L443) · [Menu refresh](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/looks.rs#L494) · [Options](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/menu/options.rs) | Menus reject `enabled_if` and `visible: false`. Refresh can destroy descendants. Options can rebuild rows. | Do not assume pack screen flags work on menus. Track focus and scroll using stable keys across rebuilds. Measure rebuild cost before rewriting. |

## 3. Implementation sequence

### UI-01 · P0 · One visual state contract

Build a shared resolver in `game_client/src/ui`. Use the existing button textures and nine-slice support. Resolve disabled, pressed, hovered and resting faces in that order. Fall back to the normal texture, then the existing image or themed surface. Keep keyboard focus visible above every enabled state. Selection and validation errors have their own markers. Preserve existing button names, tab order, shortcuts and action handlers.

**Acceptance.** Use the same opaque test texture on Solo Play and the recipe drawer button. Capture mouse, keyboard and disabled states where supported. One activation fires exactly once. A missing optional state falls back predictably. Existing unmodified packs load.

### UI-02 · P0 · Scale, layout and typography

Separate OS scaling, player preference and available space. Expose automatic and manual choices. Preserve saved preferences during migration. Base decisions on logical space inside the parent after padding. Recompute on resize, DPI, locale and font changes. Keep inventory slots on whole pixel steps where possible. If the canvas cannot fit, use a compact layout or scrolling.

Extend the schema in stages. Start with minimum sizes, maximum height, edge padding, alignment on each axis, wrapping and image fit. Then add grid, aspect ratio, bounded lengths and container breakpoints. Keep existing scalar padding and `center` valid. Give explicit axis fields precedence over legacy shortcuts. Reject contradictory bounds. Document units and defaults.

**Pilot.** On wide windows the world list sits beside creation controls. When their measured minimum widths plus spacing exceed the panel, move creation above the list. Move row actions below the name when needed. Hide decorative artwork before removing metadata. Keep delete confirmation, recovery prompts and keyboard access. Preserve text input and cursor during reflow.

Give headings, body text, captions and values distinct font roles. Support fallback glyphs, alignment, line spacing, wrapping, line limits and ellipsis with access to the full label. Never truncate a destructive confirmation or editable value. Validate French accents and long pack names.

### UI-03 · P0 · Reusable styles and components

Resolve engine defaults, pack theme, named style, variant and local overrides in a documented order. Apply state overrides within each level. Use typed color, spacing, font and duration values. Compile reusable button, world row, settings row and modal definitions into the existing tree at load time. Keep `Template` for engine-provided rows. Pass actions as typed slots drawn from the surrounding menu contract.

**Acceptance.** Changing one primary style updates Play, Create and Resume. Reject cyclic inheritance, unknown properties, duplicate IDs and excessive expansion. Validate the expanded tree against existing size, depth and action limits. Report the pack, file and component chain. Keep the last valid view during development reload.

### UI-04 · P1 · Motion and navigation

Start with opacity, color and visual transforms. Suggested timings are 100 ms for hover, 70 ms for press and 180 ms for a panel. Reverse from the current value on interruption. Avoid resizing the layout on each frame. Keep hit regions stable for button feedback. During a screen transition only one tree receives input. Reduced motion must reach the same final state immediately. Cancel ongoing effects when a node disappears.

Use stable screen, list and item IDs to restore the previous tab, scroll anchor, selection and focus. Trap focus inside a modal. Escape closes the deepest active layer and restores the opener or nearest surviving row. Test rapid navigation, key capture cancellation, display rollback and deletion of the selected world. Test zero-duration transitions.

### UI-05 · P1 · World previews and typed data

1. Capture the local world after a rendered frame, without HUD or chat. Save a bounded thumbnail asynchronously. A failed thumbnail write must never block saving the world.
2. Resolve a preview by stable world ID. Check file size, decoded dimensions and format. Keep file paths private to the client. Load visible rows first. Drop late results when a row is recycled.
3. Extend the Solo contract and renderer together. Keep the current text fields and required actions. Display a neutral fallback for absent, corrupt or legacy previews. Never load a world merely to draw its card.
4. Expose separate fields for mode, last played and compatibility only where reliable data exists. Use typed comparisons and formatting with bounded evaluation. Publish changes only for affected rows. Server-owned screens keep their existing validation and revision rules.

### UI-06 · P1/P2 · Widgets, effects and 3D

| Priority | Deliverable | First test |
|---|---|---|
| P1 | General search, dropdown, radio group, context menu, tooltip, notification and confirmation | Filter 100 worlds, open a menu, cancel, clear the filter and return to the same world |
| P1 | Virtualized lists and grids if profiling warrants it | Scroll 1,000 synthetic rows and 10,000 catalogue entries. Recycled cells must never activate the previous item |
| P2 | Drawer, accordion, split view, horizontal scrolling, color picker and reusable key capture | Resize a modded options screen while editing a value |
| P2 | Gradients, outlines, shadows, masks, tint and sprite animation. Gate blur behind a quality setting | Confirm legibility with effects disabled and compare GPU time |
| P2 | Reusable 3D viewport for a block, then an item, character and creature | Reuse [character rendering](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_client/src/character.rs) and [skin data](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/game_content/src/skins.rs). Stop rendering hidden views and free their targets on close |

## 4. How to integrate the existing prototypes

| Prototype shortcut | Durable replacement |
|---|---|
| `_cover_16x9` texture suffix | Declare image fit, source aspect and focal anchor. Test 4∶3 and 32∶9 cropping. |
| `mh_light_cover_16x9` and a dedicated animation system | Use a looping opacity track with reduced motion support. Keep the static landscape usable by itself. |
| `mh_vista0` and a folder-based illustration choice | Move decorative fallback choice to the pack. Use a typed local preview for real images. |

Keep artwork names out of the shared renderer. Migrate the pack with the new capabilities in the same change. A second pack with completely different filenames must demonstrate the same behavior. Local menus remain available before connecting. Server-side gameplay checks continue regardless of UI state. No client Luau is required.

## 5. Development tools and release criteria

Start measurement with UI-01. Extend [menu-check](https://github.com/absolutezeroo/mossholm-engine/blob/fccf28872c2b1de5ada7e50ce865e2dda0eda200/crates/xtask/src/menu_check.rs#L137) and its existing captures. The following commands target the reviewed checkout. Run them in the development environment. The proposed inspector, preview command and automatic layout assertions are future work.

```sh
cargo test -p game_client ui::scale --locked
cargo build -p game --features debug_remote --locked
cargo xtask menu-check target/debug/game --offscreen
```

On Windows use `target/debug/game.exe`. Review captures in `target/debug-captures`. Check logs for fallback menus. A click test alone can pass while the wrong pack is displayed.

| Test group | Evidence required |
|---|---|
| Layout | 960 × 540, 1024 × 768, 1280 × 720, 1920 × 1080, 3440 × 1440, 3840 × 2160 and 5120 × 1440. Record OS scale, logical window size and effective factor. Try 50%, 100%, 150% and maximum. Verify bounds and pointer hits after resizing. |
| Input | Mouse and keyboard, long French and English labels, empty and large lists, missing pack, broken preview, failed save, cancel and retry. Document controller coverage separately. |
| Correctness | One action per activation. No lost field on resize. No action reaches a covered screen. No inventory mutation during purely visual changes. Old packs retain their original bindings. |
| Performance | Compare idle, scrolling, tab change and opening inventory under identical settings. Record median and p95 CPU layout time, GPU time, live and rebuilt nodes, draw calls and texture memory. Repeat 50 open/close cycles and investigate persistent growth. |

**Developer tooling.** Add a development-only inspector showing the selected node, source RON, resolved style, bounds, clipping, focus, binding and current state. Preview with fixture data. Reload valid changes while preserving field values. Make layout checks distinguish intentional clipping inside a scroll area from inaccessible actions. Freeze motion and test data for screenshot comparisons.

**First delivery.** Submit UI-01 with paired captures, a test pack and a regression test. Follow with the compact Solo browser. Keep new RON examples out of public pack documentation until the loader accepts them. Recheck each work item against the current branch before assigning it.
