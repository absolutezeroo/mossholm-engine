# Mossholm · UI extensions and delivery plan

28 December 2026 · [Reviewed revision 0c2d0e93][rev] · Companion to [MOSSHOLM_UI_ARCHITECTURE.md][base] · Suggested path `docs/design/ui/MOSSHOLM_UI_EXTENSIONS.md`

**Recommended first delivery.** Give a pack author a working quantity selector in a shop opened by the server. Let the player change the quantity, see a server quote, confirm once and recover if the stock changes. Run the same interaction with two different looks. This single screen tests the boundary between local input, pack presentation and gameplay better than a gallery of disconnected controls.

Sections 6–12 continue the original document. UI-01 through UI-06 keep their existing identifiers. UI-07 follows the repository proposal. UI-08 through UI-16 are proposed work packages. Source inspection establishes the starting point. Runtime results, performance budgets and owner approvals remain open. Examples below describe behavior and test data. They do not introduce public RON or Luau syntax.

## 6. What to carry forward

| Evidence at the reviewed revision | Keep | Remaining decision |
|---|---|---|
| [Roadmap][road] and [UI-07 proposal][tools] | Solo search, long lists, world actions, effects and the player figure have dedicated implementations or specifications. | Verify each feature in its actual context. A Solo list and a shop list have different owners. |
| [Element catalogue][look] and [screen renderer][view] | A shared vocabulary already exists. The screen renderer groups several menu kinds, including text fields, choices and lists, into empty branches. | Decide which kinds each context accepts. Require validation and rendering to agree. |
| [Screen definition][def] and [server sessions][server] | Definitions name slots, values and actions. One server screen is open per player. Requests share ordering with inventory operations. | Add typed input through this path. Keep a client look replaceable independently of gameplay. |
| [Script API][api] and [UI messages][wire] | Scripts can open, close, inspect the current screen, publish scalar values and display items. They receive press and close events. | Add committed input and bounded collections. Keep inventory changes on the authoritative inventory path. |
| [HUD definitions][hud] and [slot interactions][pick] | Packs can show gauges together. Slots already support splitting, gathering, quick transfer, sorting and distribution. | Coordinate HUD placement and test that overlays never intercept inventory gestures unintentionally. |
| [Interface sounds][audio] | The theme supplies sounds. The client chooses one event per frame and limits slider sounds. | Extend that policy only where a real screen needs distinct feedback. |

The distinction between **declared**, **rendered**, **interactive** and **tested** matters. Track these four facts for each widget and context. A working title menu alone cannot establish that the same control works in a server screen.

### 6.1 UI-07 · P0 · Finish the tools

Follow [the existing proposal][tools]. Keep F3+R for menu resources, F3+I for read-only inspection, F3+U for screen preview and the existing language and character reload paths. A single shortcut that reloads every asset type would require a separate dependency and recovery design.

- Build a candidate set of menu looks, overlays, theme, styles and components. Validate the complete set before swapping. If two reloads overlap, only the newest request may commit. Keep the last valid set on failure.
- Preserve compatible drafts, caret, focus, selection and scroll anchors by stable identity. If the target vanished, choose the nearest surviving control. Reload must never confirm a dialog, repeat a command or reopen a server session.
- Keep origin data beside the resolved look. Report pack, file, component chain, winning style, active responsive rule, logical bounds, physical bounds and clipping ancestors. Show file positions only where the parser supplies them. Hide sensitive field contents in exported diagnostics.
- Make the inspector transparent to pointer and keyboard input. Keep remote automation separately gated. Measure disabled overhead before describing it as free.
- Check reachability after layout settles. A clipped row inside a scroll container passes only if scrolling can reveal its action. A decorative overlay that ignores input must not count as an obstruction. Test a deliberately broken button and an intentionally clipped list.

**Exit check.** Edit the shared action style with a draft name in Solo. Introduce a component cycle and reload. The original draft, focus and usable buttons survive. Correct the file, reload and verify the winning style in the inspector. Save both the failure diagnostic and the successful capture.

## 7. Delivery order and ownership

| Order | Work package | Depends on | First proof |
|---|---|---|---|
| 1 | UI-07 · P0 · Developer tools | Existing loaders and menu-check | Failed reload leaves Solo usable |
| 2 | UI-08 · P0 · Interactive pack screens | Screen contracts and session handling | One quantity choice and a server quote |
| 3 | UI-09 · P0 · Dynamic collections | UI-08 identity and submission rules | A filtered shop survives stock changes |
| 4 | UI-16 · P1 · Test automation and profiling | Start fixtures with UI-07, extend with every delivery | Reproduce and diagnose a stale selection |
| 5 | UI-10 · P1 · HUD composition | Existing gauges and pack ordering | Two packs share a corner at 960 × 540 |
| 6 | UI-11 · P1 · Localized rich text | Translation system and typed values | One item description in two languages |
| 7 | UI-13 · P1 · Input and accessibility | Start focus rules with UI-08 | Complete a trade without a mouse |
| 8 | UI-12 · P1 · Layout primitives | Measured screen requirements | One equipment panel reflows without losing selection |
| 9 | UI-15 · P2 · Sound overrides | Existing theme and event priority | One audible result for a confirmed action |
| 10 | UI-14 · P2 · Visuals and previews | UI-16 measurements and a real consumer | One preview releases its resources on close |

Numbers identify the work. The order reflects delivery priority. A HUD or typography change can proceed independently if it does not depend on new protocol fields. Every package includes its own tests.

### 7.1 A common widget catalogue

Use one capability table for validation, documentation and parameterized tests. Separate presentation from the action handler. A control may share its layout, state images, focus outline, animation and sound while dispatching different typed actions.

| Capability | Local menu | Server-opened screen | Passive HUD |
|---|---|---|---|
| Text, images, style, layout and decorative motion | Local sources | Declared data and permitted local presentation | Permitted gauges and display data |
| Tabs, scroll, filter, expanded section | Local state | Local unless a declared request is needed | No interaction during play |
| Choice, text, switch, slider | Existing menu binding | Proposed typed input with explicit commit | Editor preview only |
| Repeated rows | Engine list | Proposed bounded data source | Bounded display rows where approved |
| Gameplay action | Only the menu's existing actions | Named screen action checked by the server | None |
| Real item transfer | Inventory path if applicable | Existing slot groups and slot actions | None |
| World path, folder, display settings or quit | Only the relevant menu | Forbidden | Forbidden |

This table is the **target policy**. Expand components before checking the surrounding context. A component cannot grant a capability the enclosing screen lacks. Reject unsupported bindings with pack, file, element path and permitted alternatives. First scan shipped looks and documented compatibility cases for previously ignored fields. Provide a migration diagnostic before tightening any legacy behavior.

## 8. Interactive screens and data

### UI-08 · P0 · Scriptable interfaces

**First slice.** Use a fixed set of quantities, for example 1, 5 and 10. Present the same declared choice as radios in one pack and a dropdown in another. Let a signed-in player request a quote. Use a button for confirmation. A static shop fixture can exercise this before UI-09 exists.

**Responsibilities**

1. Extend [ScreenDef][def] with a bounded declaration for player input. Keep published values separate from editable drafts. Start with one choice kind and stable option keys. Add toggles, bounded integers and single-line text after the first slice passes.
2. Reuse shared controls in [the client renderer][view]. Bind each to a session and field identity. Hover, focus, dropdown opening, typing and slider dragging stay local. Escape cancels the deepest edit. A user commit emits one request. Programmatic refresh emits none.
3. Extend [the protocol][wire] and [server session handler][server] together. Validate the active player session, declared field, input kind, bounds, enabled gameplay conditions and request budget. Resolve indexes against the agreed definition. Keep screen requests in the existing ordered queue.
4. Expose a committed input event in [the script API description][api]. Include the player, screen, field and typed accepted value. Route the response to the originating session. Avoid one callback per keystroke. A callback failure must release pending UI and leave the prior authoritative value available.
5. Present accepted, rejected and superseded outcomes. For text rejection, retain the editable draft and show a localized reason. A late reply cannot overwrite a newer draft. After close or replacement discard the old session's pending UI.

**Commit policy**

| Control | Local work | Commit point |
|---|---|---|
| Choice or switch | Navigate, highlight, cancel | Explicit selection or toggle |
| Slider | Preview the prospective number | Release or keyboard confirmation, with a defined cancel path |
| Text field | Edit, select and compose text | Explicit submit or form confirmation. Never submit while an IME composition is active |
| Multi-field form | Change drafts independently | One validated set of fields, or named errors with no partial gameplay mutation |

**Confirmation safety.** Bind the displayed quote to its player, session, product, quantity, price and stock revision. Confirm with a request identity. Recheck stock, price, funds and inventory capacity at execution. Commit debit and delivery together through the gameplay service. A duplicate confirmation receives the existing result. A changed price requires a fresh confirmation. A timeout is an unknown outcome until reconciled. Never retry a purchase automatically.

**Acceptance.** Try two looks, keyboard and pointer, a disabled option, rapid double activation, a closed session and two players contesting the last unit. Exactly one buyer receives it and pays once. The other keeps their funds and receives a recoverable reason. If a transaction service is unavailable, use a test fixture and report the live trade as unverified.

### UI-09 · P0 · Dynamic data binding

**Problem.** The current definition documents 64 values, 64 actions and 256 total slots. Representing every shop row as an independent set of scalar fields would consume that contract quickly. A display item remains a picture. It cannot confer ownership.

Introduce a separate bounded collection declaration with typed columns, a stable row identity, allowed row actions and a maximum page size. Keep the row template in the look. Reuse the Solo virtualization behavior where its assumptions hold. Split shared scrolling code only after a second consumer demonstrates the need.

| State | Example | Owner |
|---|---|---|
| Collection identity | Shop offers for this session and query | Server |
| Row identity | Offer 42, even if several offers sell stone | Server |
| Content revision | Stock or price changed since the previous result | Server |
| Query generation | The player changed the filter while a page was in flight | Client, echoed in replies |
| Presentation | Row template, tooltip, scroll anchor and highlighted row | Client |

**Update rules**

- Open with a bounded snapshot. Apply a patch only if its base revision matches. Ignore duplicates. On a gap, request one fresh page and suspend affected row actions until synchronized.
- Apply inserts, removals and updates together. Preserve focus and scrolling by row ID. If the selected row disappears, clear the quote and move focus to a surviving neighbor. Never transfer confirmation to the new occupant of the same index.
- Sort and filter locally for a complete small dataset. For paged data, query the full dataset on the server with a stable tie-breaker. Discard replies for superseded queries. Distinguish loading, empty catalogue, no results, unavailable and retry states.
- Bound rows, columns, encoded bytes, string lengths, outstanding requests, cache pages and update rate. Set numerical limits from traces and existing transport limits before enabling user packs. Charge script-generated updates against existing budgets.
- Keep input handling independent of mounted rows. Keyboard navigation requests the next logical row, scrolls it into view and waits for mounting before moving focus. Cancel pointer activation if the row identity changed during the press.

**Illustrative test trace.** These are fixture values for a test harness.

| Step | Stimulus | Required observation |
|---|---|---|
| 1 | Query 8 returns offer 42 at price 10, stock 1, revision 17 | Select 42 and display price 10 |
| 2 | A second player buys the last unit at revision 18 | Clear the first quote and disable purchase |
| 3 | A delayed page from query 7 arrives with stock 1 | Stock remains unavailable |
| 4 | A patch expects revision 19 while the client holds 18 | Request one refresh. No purchase occurs |
| 5 | Refresh removes 42 and puts offer 61 in its former position | Focus may move to 61. The player must explicitly choose it |

**Acceptance.** Exercise 0, 1, 32, 33, 1,000 and 5,000 offers. The boundary cases check for accidental coupling to Solo's threshold. Measure mounted nodes, bytes per change, input latency and focus stability. A one-row price change must not rebuild every visible control or retransmit the full catalogue.

## 9. Gameplay presentation

### UI-10 · P1 · HUD composition

**Pilot.** A survival pack shows hunger and stamina. A quest pack adds an objective in the same corner. Preserve the existing [gauge bindings and replacement rules][hud]. Allocate space after resolving explicit replacements.

1. Reserve space for the hotbar, chat, notices and essential status information. Define named anchor regions, stack direction, spacing, minimum size and collapse priority. Resolve ties by stable pack and widget IDs.
2. On overflow, simplify optional artwork, collapse secondary details, then move lower-priority widgets to a defined fallback region. Provide a compact indication of hidden objectives. Keep critical warnings visible.
3. Add a local edit mode with drag, keyboard movement, snap, scale, hide, undo and reset. Store overrides by pack and widget ID relative to the safe region. Clamp them after a display change. A missing pack leaves no empty reserved space.
4. Introduce objective rows, boss bars, temporary loot messages, effects, cooldowns and casting indicators as consumers appear. Reuse an existing timed value where it represents the required behavior. Group repeated gains. Never let a transient message evict a persistent warning.
5. Treat world markers, waypoint arrows and damage numbers as a separate projection feature. Only use information already authorized for that player. Specify distance, occlusion, overlap and lifetime before drawing them.

**Acceptance.** Load the same packs in both permitted orders. At 960 × 540 and ultrawide, add chat and a warning during a quest update. Verify that equipped slots remain usable. Save a custom layout, remove one pack, change resolution, restore it and reset. Passive HUD nodes take no gameplay focus.

### UI-11 · P1 · Localized rich text

**Pilot.** An iron pickaxe tooltip has a localized title, a durability value, an ore icon, a requirement and a warning. Translate the sentence as one unit so translators can move placeholders. Use the existing [item tooltip code][tip] as the first consumer.

- Begin with typed spans for literal text, translation keys, bounded numbers, item icons with a text alternative and semantic roles such as warning or bonus. Let each pack map roles to approved colors and font variants.
- Keep player names and script strings as literal text. Resolve icons through approved asset IDs. Limit span count, nesting, text length and icon dimensions. Fall back to plain text when decoration is unavailable.
- Measure after shaping and wrapping. Include locale, font, scale, width and resolved content in cache invalidation. Support fallback glyphs and plural forms. Allow line limits with a way to read the full text. Preserve essential warnings and destructive confirmations.
- Add focusable inline actions only when they map to declared actions. Defer dialogue reveal effects until a dialogue screen needs them. Reduced motion and Skip reveal the full text immediately.

**Acceptance.** Compare French and English with counts 0, 1 and 2, a long translated label, accented characters, a missing icon, a missing glyph and a name containing markup characters. Confirm that meaning survives monochrome presentation and enlarged text.

### UI-12 · P1 · Layout primitives driven by screens

**Pilot.** Put equipment beside the character on wide windows and beneath it on small ones. Use the existing [responsive system][responsive] first. Base transitions on the usable parent size. Preserve selected gear, carried stack, focus and last scroll position through repeated resizing.

| Demand | First approach | Add a primitive when |
|---|---|---|
| Equipment or shop cards | Existing rows, columns and responsive rules | The number of columns must follow measured card width. Add a bounded grid with a deterministic final row |
| Categories and tags | Reuse wrapping behavior where available | Several consumers need wrapping with consistent keyboard order |
| Options with sections | Component plus existing visibility controls | A genuine accordion needs shared expansion, focus and state restoration |
| Master/detail view | Two panels and a compact alternative | A user-adjustable divider needs persistence and keyboard control |
| Character colors | Preset swatches | Free color selection is supported by the underlying appearance contract |
| Rankings | Rows with aligned columns | Shared tracks, sorting and accessible headers justify a table |
| Skills, maps and radial tools | Dedicated interaction prototype | Pan, zoom, graph navigation or directional selection has a documented consumer |

For every addition specify minimum size, overflow, focus order, clipping, supported units and the behavior of legacy packs. A drawer must define input capture and dismissal. Treat trees, carousels, horizontal scrolling and free positioning as deferred candidates. Avoid introducing a general expression language for layout.

**Acceptance.** Resize while holding an inventory stack and while a tooltip is open. The same item remains selected, visual moves do not send slot actions, and the next click targets the visible slot. Verify at least one unrelated pack with different textures.

### UI-13 · P1 · Input and accessibility

**Pilot.** From an open shop, choose a row, adjust quantity, confirm, dismiss the result and return to gameplay using only the keyboard. Repeat with a controller after controller bindings exist. Reuse [row focus behavior][focus] and keep glyphs in sync with the active device and player bindings.

- Define semantic actions for navigation, activation, back, secondary action and tab switching. Preserve existing editing shortcuts. Keep physical inputs configurable. A device switch must not replay the last press.
- In a grid, move by logical neighbors. Remember the preferred column across short rows. Give a picked stack explicit actions for placing, splitting and cancelling. Require deliberate intent before dropping outside the inventory.
- Trap focus inside a modal. Escape or Back closes the deepest layer. Restore the opener or the nearest surviving row. Close an orphaned popup without selecting a value. Prevent the dismissal click from reaching the world.
- Test independent text enlargement, a high-contrast palette, status cues beyond color, adjustable HUD opacity, cursor size and existing reduced motion. Provide programmatic names, values, roles and disabled reasons for core controls. Verify actual assistive output before claiming screen-reader support.
- Exercise composition, paste, selection and cancellation with international input. Defer touch-specific gestures until a target device and a complete inventory interaction model are chosen.

**Acceptance.** Run the pilot with a mouse unplugged. Switch devices while a list is open. Hold a directional input, then open a destructive dialog. The held input cannot confirm it. Repeat after changing text size. Record separately which devices were actually tested.

## 10. Optional presentation features

### UI-14 · P2 · Visuals and model previews

The [player figure][figure] already has a consumer. Keep that implementation as a reference. Before choosing a general viewport, compare a cached image and an interactive preview for one block or tool. Prefer a cached image for repeated static rows. Reserve live rotation and zoom for the selected detail panel.

- Define framing from model bounds, lighting, pixel sampling, rotation limits, reset and fallback artwork. Cache by model, material, appearance, scale and asset generation. Invalidate only affected entries.
- Stop updates for hidden previews. Limit simultaneous targets and texture sizes. Retire resources on close or reload. A late render must not appear on another selected item. Add creature previews when a real creature screen exists.
- Inventory the [existing effects][fx] before adding masks, gradients, shadows or animation tracks. Prototype each against a real pack. Gate blur behind quality settings and retain an opaque high-contrast fallback.
- For optional exit transitions, release input ownership immediately. An outgoing visual copy cannot receive clicks, reopen a session or delay cancellation. Reduced motion reaches the final state directly.

**Acceptance.** Rapidly switch 50 selections, hide the panel, reopen it and reload the look. Check correct identity, target count and GPU memory after warm-up. Compare captures and GPU times with effects disabled. A missing model must leave the action label and interaction usable.

### UI-15 · P2 · Sound overrides

[The current sound resolver][audio] already handles sliding, pressing, choosing, toggling, closing, opening and refusal. It prioritizes one result per frame and spaces slider feedback by 60 ms. Preserve those defaults.

**Pilot.** Give a trade confirmation a distinct success cue only after server acceptance. A button press may give neutral local feedback. A rejected trade has one refusal cue and a visible explanation. Bind the outcome to the request identity so repeated replies remain silent.

Allow an optional style override, an explicit silent choice and inheritance from the theme. Resolve names through the existing sound catalogue. Keep hover and focus cues opt-in, rate limited and suppressed during reload, layout changes and automatic focus restoration. Consider inventory movement, crafting and notification sounds only after checking the gameplay event already emitted.

**Acceptance.** A cycler press produces one chosen cue. Sweeping across a grid does not create an audio burst. Muting interface audio leaves every outcome understandable. Unmodified packs retain their original cues. If no pack needs an override, close this package after documenting the current behavior.

## 11. UI-16 · P1 · Repeatable testing and profiling

Begin the fixtures during UI-07. Extend [menu-check][check] for local menus. Use a disposable world and a real screen session for server interactions. Use bots for concurrent gameplay and stock contention. A server bot cannot establish that a button was visible, focused or clickable on the rendered client.

### 11.1 Test layers

| Layer | Check | Evidence on failure |
|---|---|---|
| Loader | Invalid bindings, component cycle, unsupported context, exceeded limits, old pack | Source path, rule and expanded element path |
| Client | Layout, focus, clipping, reachability, reflow, transitions | Capture, viewport, focus path, hit target and blocking ancestor |
| Client and server | Typed commits, session change, duplicate confirmation, rejected trade | Ordered event trace with sensitive text omitted and before/after totals |
| Two players | Last unit, simultaneous changes and disconnect during confirmation | Authoritative stock, balances and item counts for both players |
| Visual | Stable localized screens under controlled time | Reference, actual capture, difference image and renderer metadata |
| Endurance | Repeated open, filter, resize, reload and close | Frame timings, allocations, live nodes, preview targets and retained state |

### 11.2 Campaigns

- **Each change.** Run loader and targeted client tests, one legacy pack, the edited feature's fixture and one intentionally invalid case. Verify that the negative control actually fails for the expected reason.
- **Before merge.** Exercise title, Solo, options, pause, inventory, one container and the reference shop when available. Include a narrow window, a common desktop resolution, both languages, keyboard traversal and reduced motion.
- **Nightly.** Rotate 640 × 360, 960 × 540, 1024 × 768, 1280 × 720, 1920 × 1080, 3440 × 1440, 3840 × 2160 and 5120 × 1440. Cover automatic, minimum supported, enlarged and maximum UI scales. Treat unsupported sizes as diagnostic probes. Include one live resize and one actual DPI change on a suitable runner.
- **Release.** Check the full supported matrix, a second pack, controller hardware, visible animation timing and sound by ear. Record outstanding subjective checks in [OWNER_CHECKS.md][owner]. Mark skipped, unsupported, failed and passed cases separately.

Use a fixed world, locale, font set and time for image comparisons. Freeze decorative animation only for reference captures. Test motion separately. Record the active pack so an engine fallback cannot pass as the intended look. Compare stable regions with reviewed tolerances. Never automatically replace the reference on failure.

### 11.3 Measurements and replay

Measure the same build, machine, resolution and pack before and after each change. Separate idle, typing, scrolling, page updates, inventory opening and preview rendering. Report median and p95 CPU layout time, GPU time where available, total frame time, mounted and rebuilt nodes, transmitted bytes and peak texture memory. Track 50 open/close cycles after warm-up and investigate persistent growth.

For the 1,000-row case, use 16.7 ms at 60 Hz as a **proposed total frame target** on a named reference PC. Allocate the UI portion after measuring the rest of the frame. Record worst stalls separately. A 10,000-row stress run is diagnostic. Hardware-independent correctness checks can block immediately. Establish repeatable timing baselines before making performance a merge gate.

Save revision, pack IDs, fixture seed, viewport, scale, locale, inputs, logical target IDs and ordered server outcomes. Replay by waiting for a named condition with a bounded timeout. Use physical pointer coordinates in dedicated hit tests. Keep screenshots and traces inside disposable test directories. Exclude real player chat, paths and free-form private input from shared reports.

### 11.4 Existing starting commands

Run from the repository root in an isolated development environment. The current menu route covers its existing screens. It does not execute the proposed shop scenarios.

```sh
cargo test -p game_client ui::scale --locked
cargo build -p game --features debug_remote --locked
cargo xtask menu-check target/debug/game --offscreen
```

On Windows use `target/debug/game.exe`. Review captures in `target/debug-captures`. Keep remote automation restricted to the test environment. A future component gallery can reuse F3+U and fixture data to render normal, hovered, disabled, focused, error and empty states. Add it when the same fixtures are useful to pack authors.

## 12. Handoff and release criteria

### First implementation tickets

| Ticket | Deliverable | Completion evidence |
|---|---|---|
| UI-07a | Reload one complete menu resource set | Valid, invalid and overlapping reload cases preserve the last good menu |
| UI-07b | Inspect the same button through two style layers | Reported winner matches the displayed style and the inspector takes no focus |
| UI-07c | Add layout failures to the existing checker | Covered button fails, scrollable row passes, unreachable scroll action fails |
| UI-08a | Inventory supported controls by context and freeze a compatibility fixture | Loader and renderer agree for each tested kind |
| UI-08b | Define one typed choice and its commit lifecycle | Contract tests cover valid, stale, rejected and duplicate events |
| UI-08c | Bind radios and dropdown to that same choice | Two looks send identical semantic input and receive the same quote |
| UI-08d | Complete the trade fixture with two players | One debit, one delivery and no stale confirmation |
| UI-09a | Replace the fixed offer with a bounded snapshot | Stable selection across reordering and page changes |
| UI-09b | Add differential updates and resynchronization | The five-step trace in section 8 passes and produces a replay artifact |

### Compatibility decisions before changing the wire format

1. Preserve the separation between hashed gameplay definitions and replaceable client looks. Ensure optional empty additions do not silently change existing canonical hashes. Record golden fixtures for old definitions.
2. Document the protocol compatibility choice before sending a new message. Use existing negotiation if supported, otherwise coordinate a protocol revision and a clear incompatible-version outcome. Never reinterpret an old action index as a new field.
3. Keep legacy button-only screens operational. Provide a migration example for pack authors once the loader, runtime and script API agree. Keep experimental examples out of published API references until then.
4. Keep local menus usable without a server. A visual pack cannot introduce a new server action. Server Luau owns gameplay decisions. No client Luau runtime is required for this plan.

**Definition of done.** Each delivery includes the smallest real consumer, a second look or compatibility fixture, a failing test that demonstrates the original problem, recovery behavior and a short owner check for anything subjective. Update the roadmap with separate implementation and verification status. Keep future widget ideas deferred until a screen demonstrates the need.

[rev]: https://github.com/absolutezeroo/mossholm-engine/tree/0c2d0e93892c27d6617c667da847a228e9c92966
[base]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/docs/design/ui/MOSSHOLM_UI_ARCHITECTURE.md
[road]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/docs/ROADMAP.md
[tools]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/docs/specs/ui-inspector.md
[look]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_content/src/screens/look.rs
[view]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_client/src/screens/view.rs
[def]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_content/src/screens/definition.rs
[server]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_server/src/screens.rs
[api]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_content/src/script_api/description.rs
[wire]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_protocol/src/ui.rs
[hud]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_content/src/screens/hud.rs
[pick]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_client/src/screens/pick.rs
[audio]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_client/src/sounds/interface.rs
[tip]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_client/src/screens/tip/facts.rs
[responsive]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_content/src/screens/responsive.rs
[focus]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_client/src/ui/focus.rs
[figure]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_client/src/screens/figure.rs
[fx]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/game_content/src/screens/effects.rs
[check]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/crates/xtask/src/menu_check.rs
[owner]: https://github.com/absolutezeroo/mossholm-engine/blob/0c2d0e93892c27d6617c667da847a228e9c92966/docs/OWNER_CHECKS.md
