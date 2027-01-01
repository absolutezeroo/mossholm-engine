# What tries the interface (UI-16)

UI-16 has no end: each step of the interface brings its own. This says where each thing is tried, and what a change of the interface runs. Decided on 2026-12-31 without waiting for the owner, who had asked for it.

## 1. Where

| What may break | Tried by | Says on failure |
|---|---|---|
| A file of a pack: an unknown name, a circle, too many, what is refused | `game_content/src/screens/`, each module's tests; `pack_reference`'s examples | The file, the element, the component it came from |
| A menu that does not fit: every shipped one, in eight windows from 640 x 360 to 5120 x 1440, at 50, 100 and 150 %, the title and the options with the largest words too | `ui/test_support.rs`: `WINDOWS`, `show_in`, `assert_reachable`, laid out by Bevy without a card | The widget, the window, what is over it |
| The focus, the scroll, what is typed, through a layout that changes or files read again | `ui/responsive`, `ui/long`, `menu/again`, `screens/room` | |
| A choice, an offer, a press, answered late, twice or never | `screens/asked`, `game_server/src/screens/` | |
| Two players and one last thing | `game_server/tests/connection/stall.rs`; `cargo xtask qa` for chance ones, played again from their folder (`docs/specs/playtesting.md`) | The trace, the report, the world |
| A long list | `ui/long/tests.rs`, its measures by hand | |
| The real game, drawn | `cargo xtask menu-check <game> --offscreen` | A picture, the buttons out of their place, the log |
| What only an eye or an ear judges | `docs/OWNER_CHECKS.md`, 15 and after | |

`menu-check` goes, since this step, through the largest words with contrast, in the options and on the title, and through the screen of the inventory and one of its buttons.

## 2. What a change runs

- **Any**: the tests of the crate changed, with one wrong file or one refusal among them: a test that cannot fail tries nothing.
- **A menu, a look, the size or the place of anything**: `menu-check --offscreen`, and its pictures looked at.
- **What the server is told or tells**: `connection` tests of `game_server`.

## 3. Left out, and why

- **Pictures compared with others kept**: cards and drivers draw letters otherwise. The pictures of `menu-check` are for the eye. To take up again if a fault passes by the three above.
- **A target of time**: a frame's is the game's, measured with its profiler (`cargo xtask fly-bench --capture`); the interface has a budget of its own the day a measure says that it weighs.
- **Another language**: English is the only one shipped. A long word is tried by the tests (`looks/tests.rs`), with a sentence longer than any.
- **A screen reader**: the widgets say what they are; nobody tried one, so nothing is claimed.
