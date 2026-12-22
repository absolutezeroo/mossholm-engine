# Command system: network design and Rust implementation options (server-authoritative, Bevy 0.20.1 + lightyear 0.31.0)

Research date: 2026-12-12. Crate facts come from the crates.io JSON API (`https://crates.io/api/v1/crates/<name>`, fetched 2026-12-12) unless another source is given. Nothing was compiled. "Verified" means read in the source named; "not verified" means inferred or seen only in a search-result snippet.

## 1. Wire design: raw command line vs structured pre-parsed intent

### Takeaway
The two reference games both send the **raw command line as a bounded string** and parse on the server: Minecraft Java (`chat_command`, a string up to 32767 UTF-16 units, without the leading `/`) and Luanti (commands are chat messages starting with `/`, parsed server-side by the registered handler). For a postcard protocol with no schema evolution this is also the most stable choice: one `ClientMessage::Command { line: BoundedString }` variant never changes when commands, arguments or mods change, so `PROTOCOL_VERSION` is not bumped per command.

### Cited Findings
- Minecraft Java serverbound **Chat Command** (`chat_command`, play id 7): single field `Command: String (max 32767)`, "The command typed by the client excluding the `/`." — [minecraft.wiki, Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- **Signed Chat Command** (`chat_command_signed`, play id 8): `Command` String (32767), `Timestamp` Long, `Salt` Long, array of argument signatures (`Argument name` String max 16, `Signature` 256 bytes not length-prefixed; array listed as max 8 entries), `Message Count` VarInt, `Acknowledged` Fixed BitSet (20), `Checksum` Byte. — [minecraft.wiki Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- The signatures exist for chat reporting: message-type arguments of commands like `/msg` are "signed arguments", signed like normal chat messages and relayed to other players as chat — [Aizistral chat-reporting gist (search snippet, not fetched)](https://gist.github.com/Aizistral/61553d6d76b998da9a52afd49c9ead76); Paper exposes a `SignedMessageResolver` for such arguments — [PaperMC docs (search snippet)](https://docs.papermc.io/paper/dev/command-api/arguments/adventure/). The signatures are about **player-to-player message attribution**, not about authority over the command itself: the server still parses the raw string.
- Packet IDs "tend to move around as packets are added and removed, so hardcoding them is highly discouraged"; packets max 2097151 bytes; strings max 32767 — [minecraft.wiki Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Luanti: `core.register_chatcommand("foo", { privs = { interact = true }, func = function(name, param) return true, "You said " .. param .. "!" end })`; `param` is "everything a player writes after the chatcommand name"; commands are chat messages beginning with `/` and also pass through `core.register_on_chat_message`; subcommand parsing is left to the mod (`param:split(" ")`, Lua patterns) — [Luanti Modding Book, Chat and Commands](https://rubenwardy.com/minetest_modding_book/en/players/chat.html)
- Luanti commands take a player **name**, not a player object, because mods can run commands for offline players (e.g. IRC bridge) — [Luanti Modding Book](https://rubenwardy.com/minetest_modding_book/en/players/chat.html)

### Inferences
- **Raw line (recommended)**: authority stays 100% server-side (the server tokenizes, resolves the command, checks permission, validates every argument against live state). Mods add commands without any wire change. Versioning: a single variant appended once to `ClientMessage`; the line's grammar is "data", not schema, so postcard's lack of schema evolution does not matter. Cost: the client cannot be trusted for anything anyway, so pre-parsing on the client buys nothing for security.
- **Structured intent per command** (e.g. `ClientMessage::Teleport { x, y, z }`): every new command or argument = new variant or new field = `PROTOCOL_VERSION` bump + changelog + golden test; impossible for server-side mods to add commands without a protocol change; duplicates the grammar on both sides. Only worth it for commands that are really gameplay intents with a dedicated UI (e.g. "break block", "trade"), which should be regular `ClientMessage` intents, not text commands.
- **Hybrid worth considering**: raw line on the wire, plus an optional client-side parse used only for UX (highlighting, completion) driven by a server-sent schema (section 3). The server never trusts the client's parse.
- Bound the line far below Minecraft's 32767: a small cap (e.g. 256 or 512 bytes of UTF-8, read from config per INV-22) and reject control characters; decide whether the bound is bytes or chars (Minecraft counts UTF-16 units, which is a different thing again).
- Signed arguments (Minecraft) are a feature for reportable player chat; nothing in this project needs them now. If `/msg`-like commands are added later, chat moderation is better handled by server-side logging of the message under the player id.

### Gaps
- Vanilla Minecraft's practical server-side cap on command length (the client UI limit of 256 chars is widely cited but I did not find a primary source this session).
- Luanti's network packet (`TOSERVER_CHAT_MESSAGE`) field limits were not fetched; the `api.luanti.org/chat-commands/` URL returned 404.

## 2. Replies and errors: structured feedback vs text, localization

### Takeaway
Brigadier-style parsers return a **typed syntax error with a cursor position** into the input; Luanti returns `(success: bool, message: string)`; clap returns a typed `ErrorKind` plus rendered styled text. For a postcard protocol, a reply that is a typed result (`Ok` / error kind enum + byte span + optional message key and arguments) lets the client localize later without a wire change, provided the error-kind enum only grows at the end.

### Cited Findings
- Luanti command handlers return "up to two values, the first being a Boolean indicating success" and the second a message for the user — [Luanti Modding Book](https://rubenwardy.com/minetest_modding_book/en/players/chat.html); a `false` return with no string shows the help text instead (older docs, via search) — [Debian source of builtin chatcommands.lua (search result, not fetched)](https://sources.debian.org/src/minetest/5.3.0%2Brepack-2.1%2Bdeb11u1/builtin/common/chatcommands.lua)
- azalea-brigadier 0.16.0: `execute(&self, input, source: S) -> Result<i32, CommandSyntaxError>`; `parse(&self, StringReader, S) -> ParseResults`; errors live in `azalea_brigadier::errors` — [docs.rs CommandDispatcher](https://docs.rs/azalea-brigadier/0.16.0+mc26.1/azalea_brigadier/command_dispatcher/struct.CommandDispatcher.html) (the variants and cursor fields were not visible on the fetched page: not verified).
- Minecraft suggestions reply carries a `Tooltip` as an optional **text component** (structured, translatable), not a plain string — [minecraft.wiki Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- clap 4.6.10 `Error`: `kind()` (typed `ErrorKind`, e.g. `InvalidSubcommand`, `MissingRequiredArgument`, `ValueValidation`), `context()` (feature `error-context`), `render() -> StyledStr`, `print()` returns `io::Result<()>` (does not exit), `exit()` returns `!` — [docs.rs clap::Error](https://docs.rs/clap/4.6.10/clap/error/struct.Error.html). clap errors are English text with no byte position into the original line.

### Inferences
- Suggested reply shape (server to client): `CommandReply { request_id: u16 /* or u32 */, outcome: CommandOutcome }` with `CommandOutcome = Ok { feedback: Vec<Feedback> } | Err(CommandError)` and `CommandError` = `{ kind: CommandErrorKind, span: Option<(u16, u16)> /* byte offsets in the sent line */, detail: BoundedString }`. `CommandErrorKind` examples: `UnknownCommand`, `NotPermitted`, `Syntax`, `InvalidArgument`, `OutOfRange`, `TargetNotFound`, `RateLimited`, `Cooldown`, `Internal`. Append-only, never `#[non_exhaustive]` (AGENTS.md rule).
- Localization later: send a message **key + arguments** (e.g. `"command.tp.success"`, args) rather than final English text, or send both (key + fallback English) so mod commands without translations still display. Unknown-command must not leak which privileged commands exist: answer `UnknownCommand` for commands the player is not allowed to see (same as not filtered tree, section 3).
- Bound every reply: number of feedback lines, string length, span within the original line length.
- A `request_id` echoed in the reply lets the client match replies to lines (Minecraft does this for suggestions via a transaction id) and lets tests assert on outcomes.

### Gaps
- azalea-brigadier `CommandSyntaxError` / `BuiltInError` variant list and cursor API: page fetch did not expose them; read the `errors` module source at tag `0.16.0+mc26.1` before deciding.

## 3. Tab completion over the network

### Takeaway
Minecraft uses **both**: the server sends a permission-aware command graph once (Commands packet) so the client parses and completes locally, and for argument nodes tagged `minecraft:ask_server` the client sends a Suggestions Request (transaction id + text before cursor) and gets back (id, start, length, matches + optional tooltip). Paper caps tab-complete abuse with a counter (increment 1, limit 500, then kick). A server-sent schema filtered by permission is a good idea for this project too, but it must be bounded, versioned as data (not as postcard schema), and not relied on for authority.

### Cited Findings
- Command graph: nodes `root`, `literal`, `argument`; flags byte: bits `0x03` type, `0x04` executable, `0x08` has redirect, `0x10` has suggestions type, `0x20` restricted ("Set if the node requires the player to have a permission level above 0"); children as VarInt indices; argument nodes carry a parser id + properties (e.g. `brigadier:string` SINGLE_WORD / QUOTABLE_PHRASE / GREEDY_PHRASE, `brigadier:integer` with optional min/max) and an optional suggestions type — [minecraft.wiki Command data](https://minecraft.wiki/w/Java_Edition_protocol/Command_data)
- Clients "are expected to implement all parsers, including properties"; an unknown parser forces the client to stop unpacking because "the structure of the remainder of the packet cannot be guessed" — [minecraft.wiki Command data](https://minecraft.wiki/w/Java_Edition_protocol/Command_data). This is the versioning hazard of a schema that encodes parser kinds as closed enums.
- Suggestion types include `minecraft:ask_server`, `minecraft:all_recipes`, `minecraft:available_sounds`, `minecraft:summonable_entities`; an unrecognised type falls back to `ask_server` — [minecraft.wiki Command data](https://minecraft.wiki/w/Java_Edition_protocol/Command_data)
- Commands packet: `Nodes` (prefixed array) + `Root index`; "Each redirect or child node must refer only to nodes that have already been declared" — [minecraft.wiki Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Command Suggestions Request: `Transaction Id` VarInt, `Text` String (max 32500), "All the text behind the cursor including the `/`". Response: `ID`, `Start`, `Length`, `Matches` (array of match String max 32767 + optional Tooltip text component). "The server responds with a list of auto-completions of the last word sent to it." — [minecraft.wiki Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Permission predicates live on nodes (`requires`); vanilla checks permission only on the root literal, sub-nodes are open once the root is — [Fuji mod docs (search snippet)](https://fuji-fabric.github.io/Modules/command_permission); the tree must be **re-sent** after permission changes (a mod adds a "resend" for this) and dynamic suggestions leaked to players without permission until filtered — [Wizards of Lua changelog (search snippet)](https://modrinth.com/mod/wizards-of-lua/version/2.8.0-1.21.1); Spigot bug: completions added through Commodore appear regardless of permission — [SPIGOT-4486 (search snippet)](https://hub.spigotmc.org/jira/si/jira.issueviews:issue-html/SPIGOT-4486/SPIGOT-4486.html)
- Paper `spam-limiter`: `tab-spam-increment` 1, `tab-spam-limit` 500 ("until the server kicks the player for spam"), `incoming-packet-threshold` 300; `packet-limiter.all-packets`: 500 packets per 7.0 s, action `KICK` or `DROP`, per-packet overrides — [Paper global configuration](https://docs.papermc.io/paper/reference/global-configuration/)
- azalea-brigadier exposes `get_completion_suggestions(parse)` and `get_completion_suggestions_with_cursor(parse, cursor)` and `get_smart_usage(node, &source)` (permission-aware usage strings) — [docs.rs CommandDispatcher](https://docs.rs/azalea-brigadier/0.16.0+mc26.1/azalea_brigadier/command_dispatcher/struct.CommandDispatcher.html)

### Inferences
- Recommended phasing: (1) no network completion at first, only a server-sent **list of command names + one-line usage** the player may run (filtered by permission, re-sent when roles change); (2) later a richer schema; (3) request/response only for dynamic values (player names, item ids) with a transaction id.
- Make the schema **data, not enum structure**: encode argument kinds as a small append-only enum with an `Unknown`-tolerant client policy (client treats an unrecognised kind as "free text, ask server"), mirroring Minecraft's fallback for suggestion types but avoiding its "unknown parser aborts the whole packet" failure (e.g. length-prefix each node so a client can skip one it does not understand). Under postcard, a new kind still changes the wire for older clients; since client and server must match `PROTOCOL_VERSION` anyway, this mostly matters for the PROTOCOL bump discipline.
- Abuse: completion requests are cheap to send and can be expensive to serve (searching players, registries). Rate limit them separately from executions (token bucket), cap matches per reply (e.g. 32-64) and string lengths, drop (not queue) requests over the limit, and only keep the latest outstanding request per connection. The server-sent schema itself must be bounded (node count, name length) and sent rarely (on join, on role change), not per keystroke.
- Never put privileged commands in the schema for players who cannot run them (information leak), and keep the server's check authoritative regardless of what the client showed.

### Gaps
- Exact vanilla `sendCommands` filtering code (whether it prunes by `canUse` on every node or only the root): only community snippets found.

## 4. Rate limiting, abuse and audit logging

### Takeaway
Reference servers use a per-connection decaying counter (vanilla Minecraft: +20 per chat/command, decremented each tick, kick over a threshold; Paper: configurable counters for tab completion and a global packet limiter with KICK/DROP). For this project: a per-connection token bucket for command lines (and a separate one for completion requests), per-command cooldowns stored server-side, a strike counter for failed commands leading to drop then disconnect, and an audit log of privileged commands with player id + command name + outcome, never IPs or free-text arguments that may contain personal data.

### Cited Findings
- Vanilla: the server decrements `chatSpamTickCount` every tick while `detectRateSpam()` adds 20 per message, so low tick rates make spam kicks easier; kick message key `disconnect.spam` — [MC-276819 (search snippet, not fetched)](https://bugs-legacy.mojang.com/browse/MC-276819); one result says that in Minecraft 26.1.2 commands and chat share a single spam throttler (not verified).
- Paper limits listed in section 3 (tab spam 1/500, packet limiter 500 per 7 s, KICK or DROP) — [Paper global configuration](https://docs.papermc.io/paper/reference/global-configuration/)
- `governor` 0.10.4 (MIT, last release 2025-12-16, ~103M downloads) is the common Rust GCRA rate limiter — [crates.io governor](https://crates.io/crates/governor). It uses a clock abstraction (wall-clock by default).

### Inferences
- Server-side only, so `game_sim` determinism is not involved; still, a hand-written bucket counted in **server ticks** (like vanilla's tick counter) is simple, deterministic in tests and needs no dependency; `governor` adds little for one bucket per connection. The project's server-authority-review skill already prescribes token buckets.
- Suggested policy (all tunables in `server.ron`, INV-22): max line length; bucket capacity/refill for command lines; separate bucket for completion requests; per-command cooldown declared in the command definition; failed-command strike counter (unknown command, not permitted, syntax error) with a decay, then temporary drop of command messages, then disconnect; rate-limited replies are themselves bounded (one `RateLimited` reply per window, not one per dropped line, to avoid amplifying).
- Log spam: log failed commands at `debug`, aggregate counts per connection, and log once at `warn` when a connection crosses the strike threshold. Never log the raw line at `info` (it may contain private messages or names).
- Audit log for privileged commands: structured `tracing` event (target e.g. `audit`) with `player_id`, `command` (registered name, not the raw line), outcome, maybe a hash or a whitelisted, bounded set of arguments (e.g. target `PlayerId`, block position); no IP, no account e-mail. Consider persisting audit events in SQLite through the writer thread (INV-09: not blocking the tick) if moderation needs history.

### Gaps
- Exact vanilla thresholds (the commonly cited 200 for chat kick) not found in a primary source.

## 5. Rust crates for parsing commands on the server

### Takeaway
No crate is a clear fit. **clap 4.6.10** can parse in-game lines (`multicall(true)` + `try_get_matches_from(shlex::split(line))`, never exits) but is CLI-shaped: English, unpositioned, styled-terminal errors, `OsString`-based, ~377-596 KiB binary overhead, and no notion of a typed game context (player, permissions, entity lookup). **azalea-brigadier 0.16.0+mc26.1** (MIT, March 2026) is the only maintained Brigadier port, closely tied to Minecraft (versioned per MC release, `Arc<RwLock<…>>` nodes, `i32` results). A **small hand-written parser** (tokenizer + typed argument parsers producing spans) is the best fit for a typed registry, positioned errors, a serialisable schema and Wasm-registered commands.

### Cited Findings (crates.io API, fetched 2026-12-12)
| Crate | Latest | Released | Licence | Notes |
|---|---|---|---|---|
| clap | 4.6.10 | 2026-11-24 | MIT OR Apache-2.0 | MSRV 1.85; depends on `clap_builder =4.6.10`, `clap_derive =4.6.9` (opt); ~1.46 billion downloads |
| clap_lex | 1.1.2 | 2026-11-16 | MIT OR Apache-2.0 | clap's low-level lexer |
| shlex | 2.0.1 | 2026-05-17 | MIT OR Apache-2.0 | no dependencies; 2.0.0 2026-05-16, previous 1.3.0 2024-01-22; MSRV 1.46 |
| shell-words | 1.1.1 | 2025-12-10 | MIT/Apache-2.0 | |
| azalea-brigadier | 0.16.0+mc26.1 | 2026-03-28 | MIT | repo azalea-rs/azalea; deps `parking_lot`, optional `azalea-buf`/`azalea-chat`; dev-deps bevy_ecs/bevy_app 0.18.1 (tests only); ~47.6k downloads; releases track MC versions (0.15.1+mc1.21.11 2026-02-03, 0.15.0 2025-12-19, 0.14.0 2025-09-28) |
| brigadier_rs | 0.2.0 | 2022-11-13 | MIT OR Apache-2.0 | FalconMC; deps nom 7, anyhow; unmaintained since 2022 |
| oberst / oberst_proc | 0.1.3 | 2024-07-17 | MIT | "type-safe command parser and dispatcher inspired by Brigadier"; ~4k downloads |
| oxidized-commands | 0.1.0-dev.d93a27b | 2026-04-10 | MIT | "Brigadier-compatible command framework — CommandDispatcher, parsing engine, tab completion"; pre-release, 181 downloads |
| iosonism | 0.1.0 | 2021-11-29 | — | abandoned |
| valence_command | 0.0.1 | 2023-02-07 | MIT | placeholder-level release, 1.6k downloads |
| bpaf | 0.9.29 | 2026-11-12 | MIT OR Apache-2.0 | alternative CLI parser |
| argh | 0.1.19 | 2026-03-16 | BSD-3-Clause | alternative CLI parser |
| winnow | 1.0.5 | 2026-11-05 | MIT | parser combinators |
| chumsky | 0.14.2 | 2026-11-17 | MIT | parser combinators with rich errors |
| nom | 8.0.0 | 2025-01-26 | MIT | parser combinators |

- clap `try_get_matches_from`: "This method WILL NOT exit when `--help` or `--version` (or short versions) are used", returns `DisplayHelp` / `DisplayVersion` error kinds instead; "The first argument will be parsed as the binary name unless `Command::no_binary_name` is used"; it panics on contradictory settings in debug builds — [docs.rs clap::Command](https://docs.rs/clap/4.6.10/clap/struct.Command.html)
- clap `no_binary_name`: "For shells / REPLs, see `Command::multicall`". `multicall` doc lists "Custom shells or REPLs where there isn't a single top-level command"; it strips argv[0] and parses it as the first argument, reports subcommands "as if they were the top-level command"; cannot be combined with `no_binary_name`; "The multicall command cannot have arguments" — [clap source v4.6.10, command.rs](https://raw.githubusercontent.com/clap-rs/clap/v4.6.10/clap_builder/src/builder/command.rs)
- clap's own `examples/repl.rs` uses `shlex::split` on each line, then `try_get_matches_from`, `multicall(true)` and a custom `help_template` — [docs.rs clap::Command](https://docs.rs/clap/4.6.10/clap/struct.Command.html)
- Binary size overhead (release, rustc 1.94.0, argparse-rosetta-rs): clap 4.5.60 574 KiB, clap-minimal 377 KiB, clap_derive 596 KiB, bpaf 256 KiB, argh 38 KiB, clap_lex 28 KiB, pico-args 24 KiB; full build clap 3 s, clap_derive 4 s — [argparse-rosetta-rs README](https://raw.githubusercontent.com/rosetta-rs/argparse-rosetta-rs/main/README.md) (measured on clap 4.5.60, not 4.6.10).
- azalea-brigadier API: `CommandDispatcher<S>` with `register(ArgumentBuilder<S>) -> Arc<RwLock<CommandNode<S>>>`, `parse`, `execute -> Result<i32, CommandSyntaxError>`, `find_node`, `get_all_usage(node, &S, restricted)`, `get_smart_usage`, `get_completion_suggestions[_with_cursor]`; nodes behind `parking_lot::RwLock`; the source `S` is passed by value — [docs.rs CommandDispatcher](https://docs.rs/azalea-brigadier/0.16.0+mc26.1/azalea_brigadier/command_dispatcher/struct.CommandDispatcher.html); example: `subject.register(literal("foo").executes(|_| 42)); subject.execute("foo", Arc::new(CommandSource {}))` — [docs.rs azalea_brigadier](https://docs.rs/azalea-brigadier/0.16.0+mc26.1/azalea_brigadier/)

### Inferences
- **clap**: works mechanically, but (a) help/errors are terminal-styled English (`StyledStr`), no span into the line, no localisation keys; (b) the `-`/`--` flag grammar is unusual for game commands and lets a player trigger `--help` output paths; (c) arguments are `OsString` and need a second, game-aware validation (player names, block ids, permission per subcommand); (d) no serialisable schema for client completion (clap_complete targets shells); (e) a Wasm mod cannot build a `clap::Command` across the Wasm boundary; it would need its own descriptor anyway. Acceptable for an **admin console on the server's stdin** (local operator, trusted), not ideal for player-facing commands. bevy_console already uses clap that way on the client.
- **azalea-brigadier**: closest to the Minecraft model (graph, completion, usage filtered by source), but Minecraft-versioned releases, `Arc<RwLock<_>>` per node, closures rather than Bevy systems, `i32` results; coupling the project's command grammar to a port of another game's library is a risk for a solo developer. Worth reading as design reference; adopting it would need an ADR. Its Minecraft-specific types sit behind optional features (`azalea-buf`, `azalea-chat`), so the core is usable standalone (not verified by build).
- **Tokenizer**: `shlex` 2.0.1 (zero deps) is fine for "words with quotes" but returns owned strings without positions and implements POSIX-shell rules (backslashes, `#`?) that players do not expect; a hand-written tokenizer of ~50 lines that yields `(token, byte_span)` with simple double-quote support gives positioned errors. Note shlex 1.x had a past advisory on quoting (RUSTSEC-2024-0006, concerned `quote`/`join`, not `split`; not re-verified this session).
- **Hand-written registry (recommended)**: `CommandSpec { name, aliases, permission, args: Vec<ArgSpec>, cooldown, … }` where `ArgSpec { name, kind: ArgKind /* Int{min,max}, Float{min,max}, Word, Greedy, PlayerName, BlockId, BlockPos, Bool, Enum(Vec<String>) */, optional }`. The same `CommandSpec` is (1) the parser's input, (2) serialised to the client as the completion schema, (3) the shape a Wasm mod fills through its host API. Parsing produces `ParsedArgs` (typed values) or `CommandError { kind, span }`. Pure, no Bevy, unit/proptest/fuzz-friendly; could live in `game_protocol` (types shared with the client schema) or a server module, with only data types in `game_protocol`.

### Gaps
- Whether azalea-brigadier builds without the azalea feature crates in a non-Minecraft project, and its error variants, were not verified (no compilation allowed).
- oberst/oxidized-commands source quality was not reviewed (low adoption; oxidized-commands is a dev pre-release).

## 6. Bevy 0.20 patterns: registry populated by plugins, executing with world access, future Wasm mods

### Takeaway
Bevy 0.20.1 (bevy_ecs 0.20.1 released 2026-10-28) has the one-shot system API needed: `World::register_system` returns `SystemId<I, O>`, `World::run_system_with(id, input) -> Result<O, RegisteredSystemError<I, O>>`, and deferred `Commands::run_system_with(id, input)`. A `CommandRegistry` resource mapping command names to `(CommandSpec, SystemId<In<CommandInvocation>, CommandResult>)`, filled through an `App` extension trait by each plugin, executed by one exclusive dispatcher system that drains validated invocations, is the idiomatic shape. A Wasm mod would register a spec plus a generic "call into the guest" handler system keyed by mod and command id.

### Cited Findings (docs.rs, bevy_ecs 0.20.1)
- `pub struct SystemId<I: SystemInput = (), O = ()>`: "An identifier for a registered system", `Copy`, `Eq`, `Hash`; `entity()` / `from_entity()`; conversions with a new `SystemHandle<I, O>` / `SystemHandleTemplate` type — [docs.rs SystemId](https://docs.rs/bevy_ecs/0.20.1/bevy_ecs/system/struct.SystemId.html) (`SystemHandle`'s own page returned 404; its semantics are not verified).
- World: `register_system<I, O, M>(&mut self, system: impl IntoSystem<I, O, M> + 'static) -> SystemId<I, O>`; `register_boxed_system(BoxedSystem<I, O>) -> SystemId<I, O>`; `register_system_cached`; `unregister_system(id) -> Result<RemovedSystem<I, O>, RegisteredSystemError<I, O>>`; `run_system<O>(id) -> Result<O, RegisteredSystemError<(), O>>`; `run_system_with<I, O>(id, input: I::Inner<'_>) -> Result<O, RegisteredSystemError<I, O>>`; `run_system_cached[_with]`; `RunSystemOnce` trait implemented for `&mut World` — [docs.rs World](https://docs.rs/bevy_ecs/0.20.1/bevy_ecs/world/struct.World.html)
- Observers: `World::add_observer`, `World::trigger`, `trigger_with`, `trigger_ref` — [docs.rs World](https://docs.rs/bevy_ecs/0.20.1/bevy_ecs/world/struct.World.html)
- Commands: `run_system(id)`, `run_system_with<I>(id, input: I::Inner<'static>)` (input must be `Send`), `register_system` (each registration gets its own id), `unregister_system`, `run_system_cached[_with]` (only zero-sized system types: no capturing closures), `trigger`, `queue` / `queue_handled`; failures of `run_system*` / `unregister_system` "logged at the warn level", not sent to the fallback error handler — [docs.rs Commands](https://docs.rs/bevy_ecs/0.20.1/bevy_ecs/system/struct.Commands.html)
- bevy_ecs 0.20.1, bevy_dev_tools 0.20.1: released 2026-10-28 — [crates.io bevy_ecs](https://crates.io/crates/bevy_ecs)

### Inferences
- **Registry**: `#[derive(Resource)] struct CommandRegistry { by_name: BTreeMap<CommandName, RegisteredCommand> }` (BTreeMap for deterministic iteration, consistent with the project's no-HashMap-iteration habit even though this is server-only). `RegisteredCommand { spec: CommandSpec, handler: CommandHandler }` with `enum CommandHandler { System(SystemId<In<CommandInvocation>, CommandResult>), Mod { mod_id, command_id } }`.
- **App extension trait** (`trait AppCommandExt { fn add_game_command<M>(&mut self, spec: CommandSpec, system: impl IntoSystem<In<CommandInvocation>, CommandResult, M> + 'static) -> &mut Self; }`) implemented with `self.world_mut().register_system(system)` then inserting into the resource; reject duplicate names at startup (panic in plugin build is acceptable at startup only if the project's no-panic rule allows it there: `game_server` forbids `panic!` outside tests, so return/log a startup error instead).
- **Execution**: the network receive system validates the line (bounds, rate limit), parses against the spec, checks permission, then pushes an invocation into a queue resource; an exclusive system (`fn(&mut World)`) drains the queue and calls `world.run_system_with(id, invocation)`, mapping `RegisteredSystemError` to `CommandErrorKind::Internal`. Prefer `World::run_system_with` over `Commands::run_system_with` because it returns the handler's `O` (the `CommandResult`) synchronously so the reply can be built; `Commands::run_system_with` discards the output and only logs failures at warn. Commands then run inside the server tick, so handlers must not block (INV-09); long work (DB) goes through the existing writer channel and replies later.
- **Observers** are an alternative (`trigger(CommandInvoked { … })`) but return no value and allow several observers per event, which does not match "exactly one handler per command"; keep observers for side events like `CommandExecuted` (audit, metrics).
- **Wasm mods (future)**: the host exposes `register_command(spec)` at mod load; the registry stores `CommandHandler::Mod`; a single host system receives `In<CommandInvocation>`, calls the guest export (wasmtime) with the typed parsed args, and translates the guest's result into `CommandResult`. Because the spec is plain data, mod commands get the same parsing, permission checks, rate limiting, schema to client and audit as built-in ones. Guest execution must be fuel/epoch-bounded to respect the tick budget (not researched here).

### Gaps
- `SystemHandle` (new in 0.20?) semantics: docs.rs page 404; check the Bevy 0.20 migration guide before choosing `SystemId` vs `SystemHandle`.
- `RegisteredSystemError` variants not fetched.
- wasmtime host-function patterns for command registration were not researched in this scope.

## 7. Existing Bevy console crates

### Takeaway
Bevy console crates are **client-side developer consoles** (UI, history, local completion) that dispatch to local systems; none provides server authority, network transport, permissions or rate limiting. They are not suitable as the command system of a server-authoritative game; at most one could serve as the client's input UI that sends the raw line to the server (the project already has its own UI stack, so even that is optional).

### Cited Findings (crates.io API, 2026-12-12)
| Crate | Latest | Released | Bevy req | Licence | Notes |
|---|---|---|---|---|---|
| bevy_console | 0.19.0 | 2026-10-10 | `bevy ^0.20`, `bevy_egui ^0.43` | MIT | deps clap ^4.5, shlex ^1.3, trie-rs, bevy_console_derive ^0.6.0; versions 0.18.0 (2026-08-01), 0.17.1 (2026-01-25) |
| chill_bevy_console | 0.4.0 | 2026-10-09 | `bevy ^0.20` | MIT OR Apache-2.0 | "configurable developer console plugin"; ~1.1k downloads |
| bevy_minibuffer | 0.8.0 | 2026-10-19 | `bevy ^0.20.0` | MIT OR Apache-2.0 | "gamedev console inspired by classic Unix text editors" |
| bevy_commodore | 0.3.0 | 2026-08-24 | `bevy ^0.19.1` (not 0.20) | MIT | "A text command framework for the bevy engine" |
| bevy_repl | 0.4.1 | 2026-11-01 | `bevy ^0.16.1` (not 0.20) | MIT | REPL for headless Bevy apps (ratatui, clap, shell-words) |
| slowchop_console | 0.1.3 | 2024-02-19 | old | — | Quake-style console |
| bevy_dev_console | 0.0.0 | 2024-02-09 | — | — | name reservation only |

- bevy_console README: "A simple Half-Life inspired console with support for argument parsing powered by clap"; features: clap parsing, history, completion, ANSI colours, key bindings, capturing Bevy logs; commands are structs deriving `Parser` + `ConsoleCommand`, registered with `.add_console_command::<T, _>(system)`, the system reads `ConsoleCommand<T>` and calls `take()`; nothing about networking or servers — [RichoDemus/bevy-console](https://github.com/RichoDemus/bevy-console)

### Inferences
- bevy_console requires bevy_egui (a client-side UI dependency) and parses on the client: wrong side for authority, and pulling egui into the server is out of the question (`game_server` must not depend on rendering crates).
- bevy_repl's idea (a REPL on a headless server's stdin) is relevant for an **operator console** on the dedicated server, but it targets Bevy 0.16; a small stdin reader thread feeding the same `CommandRegistry` with an "operator" source (all permissions, audited as `operator`) is simple and avoids the dependency.
- Recommendation: do not adopt a Bevy console crate for the command system; build the client chat/command input in the project's own UI, sending the raw line.

### Gaps
- chill_bevy_console and bevy_minibuffer READMEs were not read; their client-only nature is inferred from descriptions and dependency lists.
