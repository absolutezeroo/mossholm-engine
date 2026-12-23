# Development-only MCP server in Rust that drives the running game

Facts as of 2026-12-22. Nothing was compiled or run. "Local" links are files of this repository, read in the `tools/ai-control` worktree. Statements under *Inferences* are mine; anything marked **not verified** was not checked in a primary source.

**Short answer.** Use `rmcp` 3.17 over stdio, without its macros, in its own small binary crate, with the tool list built from one table shared with the game. Hand-writing the server is feasible (tools only, no Bevy, no tokio) and is the fallback. It means owning two protocol eras, because Claude Code probes for the 2026-07-28 revision and falls back to the older handshake. Expose about 8 to 10 consolidated tools, return screenshots inline *and* as a path, and put bounded waits in the MCP process, never in the game's HTTP listener, which serves one request at a time.

## 1. What is the current MCP revision, what changed, and what does Claude Code support?

### Takeaway
The current revision is 2026-07-28. It is stateless: there is no `initialize`, every request carries its version in `_meta`, and servers must answer `server/discover`. Claude Code v2.1.323+ supports it and still accepts servers on the older handshake, so either era works today.

### Cited Findings
**Protocol changes since 2025-11-25**
- The `initialize`/`notifications/initialized` handshake is removed. Every request carries `io.modelcontextprotocol/protocolVersion` and `io.modelcontextprotocol/clientCapabilities` in `_meta`. Servers MUST implement `server/discover` — [Key Changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog)
- A request missing a required `_meta` field MUST be rejected with `-32602` — [Base protocol](https://modelcontextprotocol.io/specification/2026-07-28/basic/index). An unsupported version MUST get `-32022` with the `supported` list — [Versioning](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning)
- Every result carries `resultType` (`"complete"` or `"input_required"`). `tools/list` and `server/discover` results must carry `ttlMs` and `cacheScope` — [Key Changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog)
- `ping` and `logging/setLevel` are removed. Roots, Sampling and Logging are deprecated; the suggested replacement for Logging on stdio is `stderr` — [Key Changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog)
- Servers SHOULD return `tools/list` in a deterministic order, for client caching and prompt-cache hits — [Key Changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog)
- Sessions are gone: state across calls uses explicit handles returned by one tool and passed to the next. An expired handle should return a tool error that says so — [Tools, Stateful Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- Tasks moved to the extension `io.modelcontextprotocol/tasks`, polled with `tasks/get`; `tasks/result` and `tasks/list` are gone — [Key Changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog)

**Tool results**
- Content items are text, image (base64 `data` + `mimeType`), audio, resource links and embedded resources. `structuredContent` may be any JSON value and must match `outputSchema` when one is declared. A tool returning it SHOULD also return the JSON as text — [Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- Bad arguments and business failures belong in a result with `isError: true` (the model can correct itself). JSON-RPC errors are for unknown tools and malformed requests — [Tools, Error Handling](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- Annotations (`readOnlyHint`, `idempotentHint`...) are untrusted hints unless the server is trusted — [Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)

**stdio rules**
- One JSON-RPC message per line, no embedded newline, nothing else on stdout, logs on stderr. The server must not send requests. It should exit promptly at end of stdin. A client should restart a server that dies — [stdio transport](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio)
- Cancellation is `notifications/cancelled` with the request id; the server should stop and must send nothing more for it — [stdio transport](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio)
- Progress is optional and only allowed with the client's `progressToken`; values must increase — [Progress](https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/progress)

**Claude Code**
- From v2.1.323 it connects only through its v2 runtime (MCP TypeScript SDK 2.x), which supports 2026-07-28. It asks stdio servers whether they support that revision; others use the earlier handshake — [Claude Code MCP, client runtimes](https://code.claude.com/docs/en/mcp#mcp-client-runtimes)
- When `MCP_PROTOCOL_NEGOTIATION` is unset it can skip asking a stdio server for 7 days, for example after the server exited when asked. `auto` forces the probe, `legacy` disables it — [same page](https://code.claude.com/docs/en/mcp#mcp-client-runtimes)
- MCP tasks work for stdio servers on 2026-07-28 (terminal CLI v2.1.304+). A reply with `resultType: "task"` is only valid when the request advertised the extension — [MCP tasks](https://code.claude.com/docs/en/mcp#mcp-tasks-for-server-authors)
- `readOnlyHint` also lets Claude Code run a tool's calls in parallel with other read-only calls — [Mark tools safe to call twice](https://code.claude.com/docs/en/mcp#mark-tools-that-are-safe-to-call-twice)

### Inferences
- Tasks are not worth implementing first. Our longest game actions are a minute or so, and Claude Code backgrounds long plain calls by itself (section 3).
- The channel is on one machine for one developer, so prompts, resources, elicitation and subscriptions can all be left out. Declaring only `tools` without `listChanged` avoids `subscriptions/listen`.

### Gaps
- The docs do not say whether Claude Code validates `structuredContent` against `outputSchema`, or whether the model sees `structuredContent`, the text block, or both. Test before relying on either.

## 2. `rmcp` or a small hand-written stdio server?

### Takeaway
`rmcp` 3.17.0 is current, Apache-2.0, MSRV 1.88, and needs tokio, which the workspace already locks at 1.54.1. The recommended feature set adds about 10 packages. Its cost is churn (three majors in five months of 2026); its benefit is both protocol eras, cancellation and framing already debugged.

### Cited Findings
**`rmcp` facts**
- 3.17.0 was published 2026-12-22, licence Apache-2.0, `rust-version` 1.88 — [crates.io API](https://crates.io/api/v1/crates/rmcp). The workspace toolchain is 1.100 and Apache-2.0 is allowed — local `Cargo.toml`, `deny.toml`
- Majors: 1.0.0 on 2026-03-03, 2.0.0 on 2026-06-29, 3.0.0 on 2026-07-28. 25 more 3.x releases followed up to 3.17.0, none yanked — [crates.io API](https://crates.io/api/v1/crates/rmcp)
- 2.0 aligned the types with 2025-11-25; 3.0 brought stateless lifecycle, new handler return types, tasks and split metadata types — [changelog](https://github.com/modelcontextprotocol/rust-sdk/blob/main/CHANGELOG.md), [3.0.0 release notes](https://github.com/modelcontextprotocol/rust-sdk/releases/tag/rmcp-v3.0.0)
- It follows SemVer and runs `cargo-semver-checks`. An MSRV rise can ship in a minor — [VERSIONING.md](https://github.com/modelcontextprotocol/rust-sdk/blob/main/VERSIONING.md)
- Always-on dependencies include tokio (`sync, macros, rt, time`), tokio-util, futures, indexmap, jiff, tracing, unicode-general-category, and serde with `rc`. The `server` feature adds schemars, uuid and pastey; `transport-io` adds tokio `io-std` and `net` — [crates.io dependencies](https://crates.io/api/v1/crates/rmcp/3.17.0/dependencies)
- The default features pull chrono, which has advisory RUSTSEC-2026-0543. The README documents building without it and says chrono will leave the defaults in the next major — [rmcp README](https://github.com/modelcontextprotocol/rust-sdk/blob/main/crates/rmcp/README.md). The workspace already ignores that advisory because of lightyear — local `deny.toml`

**`rmcp` API**
- `MyServer.serve(stdio()).await?` then `.waiting().await?`. Images are `ContentBlock::image(base64, "image/png")`. Tool failures are `Ok(CallToolResult::error(..))`; an `Err(McpError)` is a protocol error — [README](https://github.com/modelcontextprotocol/rust-sdk/blob/main/README.md)
- Structured output is `Json<T>` with `T: JsonSchema` — [structured_output.rs](https://github.com/modelcontextprotocol/rust-sdk/blob/rmcp-v3.17.0/examples/servers/src/structured_output.rs)
- `RequestContext` carries `ct`, a token cancelled when the client cancels, plus `meta` and `peer` (`peer.notify_progress`) — [service.rs](https://github.com/modelcontextprotocol/rust-sdk/blob/rmcp-v3.17.0/crates/rmcp/src/service.rs)
- Tools can be built at run time without macros: implement `ServerHandler::list_tools`/`call_tool`, or use `ToolRoute::new_dyn` — [server.rs](https://github.com/modelcontextprotocol/rust-sdk/blob/rmcp-v3.17.0/crates/rmcp/src/handler/server.rs), [tool.rs](https://github.com/modelcontextprotocol/rust-sdk/blob/rmcp-v3.17.0/crates/rmcp/src/handler/server/router/tool.rs)
- On Windows both stdio transports use tokio's blocking stdin. A pending read cannot be cancelled, so runtime shutdown can wait for input or EOF — [io.rs](https://github.com/modelcontextprotocol/rust-sdk/blob/rmcp-v3.17.0/crates/rmcp/src/transport/io.rs)
- stdio and lifecycle bugs were still being fixed this month: missing `resultType` (3.15), blank lines skipped and decoding resumed after a bad line (3.14), a frame cut by a dropped send (3.13), oversized requests left unanswered (3.12.1) — [changelog](https://github.com/modelcontextprotocol/rust-sdk/blob/main/CHANGELOG.md)

**What `Cargo.lock` already holds** (local `Cargo.lock`, 907 packages)

| Status | Packages |
|---|---|
| Present | tokio 1.54.1, tokio-macros, mio, futures 0.3.34, serde, serde_json 1.0.157, thiserror 2.0.21, tracing, indexmap 2.14.2, base64 0.23.1, uuid, pastey, pin-project-lite, percent-encoding, unicode-normalization, chrono, sha2, dyn-clone |
| New, without macros (about 10) | rmcp, tokio-util, unicode-general-category, jiff, jiff-core, schemars, schemars_derive, serde_derive_internals, ref-cast, ref-cast-impl |
| Also new with `macros` | rmcp-macros, darling, darling_core, darling_macro, ident_case, strsim |

- `game_persistence` and `game_server` already declare tokio — local `crates/game_persistence/Cargo.toml`, `crates/game_server/Cargo.toml`

**Prior art**
- `bevy_brp_mcp` 0.24.1 (2026-12-19, MIT OR Apache-2.0, Bevy 0.20) is an MCP server for the Bevy Remote Protocol, built on `rmcp`, `schemars` and `reqwest`, and it depends on `bevy` — [crates.io](https://crates.io/crates/bevy_brp_mcp), [its Cargo.toml](https://github.com/natepiano/bevy_brp/blob/main/mcp/Cargo.toml)

### Inferences

| Hand-written server must implement | Needed for |
|---|---|
| Line reader and one locked stdout writer; parse errors answered `-32700`; clean exit at EOF | stdio |
| `server/discover`, `_meta` checks, `-32022`, `resultType`, `ttlMs`/`cacheScope` | 2026-07-28 |
| `initialize`, `notifications/initialized`, `ping` | clients on the older handshake, and Claude Code in compatibility mode |
| `tools/list`, `tools/call`, `isError`, image blocks, base64 | tools |
| Calls on worker threads while the reader keeps reading, a cancel flag per request id, progress | cancellation |

- I estimate 400 to 600 lines with tests, comparable to the existing HTTP transport. A single-threaded loop is the tempting shortcut and the wrong one: it cannot see a cancel while a wait is running.
- What would break a hand-written server: a new revision (Claude Code would fall back to `initialize` for as long as it keeps doing so), a missing required field, or a stray `println!`. None of these fail at compile time.
- **Recommendation: `rmcp = { version = "3.17", default-features = false, features = ["server", "transport-io"] }`**, no macros, a current-thread tokio runtime, and the blocking loopback client in `spawn_blocking`. Keep every `rmcp` type in one module, so a 4.0 or a switch to hand-written touches one file.
- Choose hand-written instead if "no async runtime in dev tools" matters more than protocol upkeep.
- `bevy_brp_mcp` does not fit as is: ADR 0027 already rejected its companion plugin, it depends on Bevy, and nothing I read shows it sending our bearer token (**not verified**).
- The server should not live in `xtask`, which is deliberately std-only (local `crates/xtask/Cargo.toml`). It needs its own crate and a line in `ALLOWED_DEPS`.

### Gaps
- That exact feature set was not compiled; the README's chrono-free example also lists `base64` and `macros`.
- `rmcp` turns on `serde/rc`. If the workspace does not already enable it, `--workspace` builds would rebuild serde's dependents once, Bevy included. Check with `cargo tree -i serde -e features` before adding it. Building the new crate alone with `-p` does not involve Bevy.

## 3. What are the Claude Code specifics?

### Takeaway
Defaults are generous: 30 s to start, about 28 h per call, 30 min idle on stdio, 25,000 output tokens. The constraints that shape the design are the 2-minute automatic backgrounding, tool search deferring every tool by default, and no automatic restart of a dead stdio server in an interactive session.

### Cited Findings
**Configuration**
- Project servers live in `.mcp.json` at the project root. Interactive sessions ask for approval; `claude -p` and Agent SDK sessions load them without asking — [Project scope](https://code.claude.com/docs/en/mcp#project-scope)
- `${VAR}` and `${VAR:-default}` expand in `command`, `args` and `env`. `CLAUDE_PROJECT_DIR` is set in the server's environment, not in Claude Code's, so in `.mcp.json` it needs a default such as `${CLAUDE_PROJECT_DIR:-.}` — [stdio servers](https://code.claude.com/docs/en/mcp#option-3-add-a-local-stdio-server)
- No `.mcp.json` exists in the repository today — local listing
- Permission rules use `mcp__<server>__<tool>` or `mcp__<server>__*` — [Permissions](https://code.claude.com/docs/en/permissions)

**Time**

| Limit | Default | Setting |
|---|---|---|
| Startup | 30 s | `MCP_TIMEOUT` |
| Whole call | about 28 h | `MCP_TOOL_TIMEOUT`, or per-server `timeout` (progress does not extend it) |
| Idle, no response or progress | 30 min on stdio | `CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT` |
| Moved to a background task | 2 min, main conversation only | `CLAUDE_CODE_MCP_AUTO_BACKGROUND_MS` |

Sources: [Time limits](https://code.claude.com/docs/en/mcp#time-limits-on-mcp-tool-calls), [Automatic backgrounding](https://code.claude.com/docs/en/mcp#automatic-backgrounding-of-long-tool-calls), [Environment variables](https://code.claude.com/docs/en/env-vars)
- Subagent calls are not moved to the background, nor are calls in non-interactive mode by default — [Automatic backgrounding](https://code.claude.com/docs/en/mcp#automatic-backgrounding-of-long-tool-calls)

**Output size** ([Output limits](https://code.claude.com/docs/en/mcp#mcp-output-limits-and-warnings))
- Default maximum is 25,000 tokens, with a warning above 10,000. A larger text result is saved to a file and replaced by its path.
- Text over 50,000 characters goes to a file whatever its token count, unless the tool sets `_meta["anthropic/maxResultSizeChars"]` (ceiling 500,000).
- Error text over about 11,000 characters keeps only its first and last 5,000.

**Images**
- A PNG, JPEG, GIF or WebP result is shown to Claude inline, possibly downscaled. Since v2.1.283 the original is also saved and its path given. Image results stay subject to `MAX_MCP_OUTPUT_TOKENS` — [Images in tool results](https://code.claude.com/docs/en/mcp#images-in-tool-results)
- Cost is `⌈w/28⌉ × ⌈h/28⌉` tokens. 1920x1080 costs 2,691 on Claude 4.7 and later, and 1,560 (downsized) on other models. Maximum 10 MB base64 per image on the Claude API; stricter dimension limits apply above 20 images in one request — [Vision](https://platform.claude.com/docs/en/build-with-claude/vision)

**Tool search** ([Scale with MCP tool search](https://code.claude.com/docs/en/mcp#scale-with-mcp-tool-search))
- On by default at any tool count: only tool names and server instructions load at start. `ENABLE_TOOL_SEARCH=auto` instead defers once definitions reach 10% of the context window. There is no fixed cap per server.
- `alwaysLoad: true` on the server, or `_meta["anthropic/alwaysLoad"]` on one tool, loads it upfront.
- Server instructions and upfront descriptions are cut at 4,096 characters, deferred descriptions at 16,384. Search reads only the first 4,096.

**Schemas and names**
- `anyOf`/`oneOf`/`allOf` at the schema root is flattened into one object, so the server must still validate the combination — [Root-level combinator](https://code.claude.com/docs/en/mcp#tool-input-schemas-with-a-root-level-combinator)
- Claude API tool names match `^[a-zA-Z0-9_-]{1,128}$` — [Define tools](https://platform.claude.com/docs/en/agents-and-tools/tool-use/define-tools). Claude Code drops a tool whose full `mcp__server__tool` name exceeds 128 characters — [Long names](https://code.claude.com/docs/en/mcp#tools-with-names-longer-than-128-characters)

**Restart**
- If a stdio server exits mid-session, an interactive session marks it failed until someone picks Reconnect in `/mcp`. `claude -p` and Agent SDK sessions restart it on the next call — [Stdio servers that exit](https://code.claude.com/docs/en/mcp#stdio-servers-that-exit-or-fail-to-start)
- On Windows, Claude Code closes the server's stdin, then kills its process tree if it is still running 300 ms later — [How Claude Code stops a stdio server](https://code.claude.com/docs/en/mcp#how-claude-code-stops-a-stdio-server)

### Inferences
- **The MCP server must outlive the game.** It starts with no game running, lists all its tools anyway, connects per call, and re-reads the token file each time. The game writes a new token at each start (local `remote/http.rs`), so a cached token turns into a 401 after a restart.
- **Never let the game's state change the tool list.** A static list avoids `listChanged` and keeps the prompt cache warm.
- **The running `.exe` is locked on Windows.** Microsoft's LNK1168 page says to check that an executable is not already running when the linker cannot write it ([LNK1168](https://learn.microsoft.com/en-us/cpp/error-messages/tool-errors/linker-tools-error-lnk1168)). `CARGO_TARGET_DIR` is shared by every worktree here, so one open session could block another's rebuild. Point `.mcp.json` at a copy outside the target folder, installed by an `xtask` command.
- Avoid `cargo run` in `.mcp.json`: a cold build passes the 30 s startup limit and can wait on the build lock.
- If the server launches the game, a forced stop kills the game with it (process tree). A clean exit within 300 ms may leave the game orphaned instead (**not verified**). Track what was started and stop only that at EOF.
- **Project root.** The docs warn against depending on the working directory. Reading `CLAUDE_PROJECT_DIR` needs an entry in `env-check`'s allowlist (INV-22); a `--root` argument needs none, but the `.` default then depends on the working directory.
- A 1280x720 image costs 46 × 26 = 1,196 tokens. Offer a `max_edge` option defaulting near 1280, and keep the full file on disk.

### Gaps
- How Claude Code counts an image against `MAX_MCP_OUTPUT_TOKENS` is not documented.
- The working directory Claude Code gives a stdio server is not stated on the page.

## 4. How should the tools be designed?

### Takeaway
Few consolidated tools, each doing a complete step of the workflow and returning the state after it. Block for short bounded waits inside the MCP server; return a handle or a path for anything longer.

### Cited Findings
- "More tools don't always lead to better outcomes": prefer a few tools aimed at high-impact workflows over wrapping each endpoint — [Writing tools for agents](https://www.anthropic.com/engineering/writing-tools-for-agents)
- Group related operations in one tool with an `action` parameter; prefix names by service; return only high-signal fields; write at least 3 to 4 sentences per description — [Define tools](https://platform.claude.com/docs/en/agents-and-tools/tool-use/define-tools)
- Tool selection degrades beyond 30 to 50 available tools — [Tool search tool](https://platform.claude.com/docs/en/agents-and-tools/tool-use/tool-search-tool)
- A `response_format` of `concise` or `detailed` cut one example from 206 to 72 tokens. Filter, paginate and truncate with sensible defaults, and tell the agent when output was cut — [Writing tools for agents](https://www.anthropic.com/engineering/writing-tools-for-agents)
- Errors should state a specific fix, ideally with a valid example, not a code or a traceback — [Writing tools for agents](https://www.anthropic.com/engineering/writing-tools-for-agents)
- Evaluate with realistic multi-call tasks, tracking tool errors, calls and tokens — [Writing tools for agents](https://www.anthropic.com/engineering/writing-tools-for-agents)
- `bevy_brp_extras` takes the opposite approach at the method level: one method per mouse, keyboard and gamepad gesture, over 20 in total — [bevy_brp_mcp README](https://github.com/natepiano/bevy_brp/blob/main/mcp/README.md)

### Inferences
**Constraints from our channel** (local `remote/http.rs`, `remote/screenshot.rs`, `remote_settings.rs`)
- The listener handles one connection at a time and waits up to 5 s for a frame. A wait held inside a game request would block every other call, including a stop. So the MCP server waits by polling `game/status` every 50 to 200 ms, watching its cancel token.
- `game/screenshot` returns before the file exists. The MCP tool should wait for the file, then return the image and its path.
- `game/key` returns at once while keys stay held up to 60 s. The MCP tool should offer to wait for the end, then return the new state.
- Cancelling a wait does not release held keys: the channel has no "release all" method today. One is needed for a safe cancel.

**Candidate surface** (server name `game`; names are proposals)

| Tool | Actions | Hint | Load |
|---|---|---|---|
| `session` | `start`, `stop`, `state`, `open_world`, `leave` | mutating | upfront |
| `observe` | concise state by default, `sections`, `detailed` | read-only | upfront |
| `screenshot` | `max_edge`, optional camera placement first | see below | upfront |
| `act` | keys, look, move, use, with `wait` | mutating | upfront |
| `wait_until` | a named condition, `timeout_ms` | read-only | upfront |
| `menu` | list, activate, fill, set | mutating | deferred |
| `camera` | free camera, back to player | idempotent | deferred |
| `measure` | telemetry and profile start/stop, summary + file path | mutating | deferred |
| `inspect` | read-only ECS and schedule built-ins | read-only | deferred |

- `screenshot` writes a file and may move the camera, so it should not claim `readOnlyHint`.
- `wait_until` takes an enum of conditions (`connected`, `terrain_meshed`, `on_ground`, `position_near`, `menu_screen`), not an expression language. Default 10 s and cap at 100 s, below the 2-minute backgrounding. On timeout, return the last observed state and what was missing.
- Every mutating tool returns the state after the action, which saves an `observe` call.
- Telemetry files and full profiles stay on disk; return a summary and the path.

| Situation | Error the agent should read |
|---|---|
| Connection refused | "No game is listening on 127.0.0.1:15742. Call `session` with action `start`, or run `cargo run -p game --features debug_remote`." |
| 401 | "The game refused the token in `<path>`. It was probably started from another worktree." |
| No answer in time | "The game did not answer within 5 s: the window may be minimized or a frame is stuck." |
| Bad value | "`duration_ms` is 90000; the maximum is 60000. Example: `{...}`." |

### Gaps
- No measured comparison exists for few versus many tools when driving a game. Decide with a dozen recorded scenarios on this project.

## 5. How can one table generate validation, help, MCP schemas and docs?

### Takeaway
Put the method table and parameter types in a small Bevy-free crate used by both the game and the MCP server. Derive schemas with `schemars` there, and generate the skill's method reference from it with a `--check` command, as the repository already does for config templates.

### Cited Findings
- `RemoteMethods` maps a name to a system id and nothing else. `rpc.discover` can therefore list names but not parameters — bevy_remote 0.20.1 `src/lib.rs`, local Cargo registry; confirmed by the [bevy_brp_mcp README](https://github.com/natepiano/bevy_brp/blob/main/mcp/README.md)
- `bevy_brp_extras` solves this with a second catalogue beside the table: name, description, backing method and optional raw JSON schemas. Each catalogue request is validated against the live `RemoteMethods` — [bevy_brp_mcp README](https://github.com/natepiano/bevy_brp/blob/main/mcp/README.md)
- `schemars` 1.2.3 is MIT, MSRV 1.74 — [crates.io API](https://crates.io/api/v1/crates/schemars). It reads Serde attributes (`deny_unknown_fields` becomes `additionalProperties: false`), doc comments as descriptions, and validator-style attributes such as `range` and `length` — [schemars attributes](https://graham.cool/schemars/deriving/attributes/)
- `rmcp` generates JSON Schema 2020-12 from `schemars` types — [README](https://github.com/modelcontextprotocol/rust-sdk/blob/main/README.md)
- Our methods already have the raw material: a `METHOD` constant, a `Params` struct with `deny_unknown_fields` and doc comments, and registration through `add_method` — local `crates/game_client/src/debug/remote.rs`, `remote/screenshot.rs`

### Inferences

| Option | For | Against |
|---|---|---|
| A. `schemars` on shared `Params` types | Types, validation and schema cannot drift; doc comments become descriptions | 5 new packages (already pulled by `rmcp`); limits that live in `RemoteSettings` are not in the type |
| B. Const table (`ParamSpec { name, kind, min, max, doc }`) | No dependency; schema and validator come from the same bounds | Nested objects get awkward; a second description beside the Serde types |
| C. The game describes itself (`game/describe`) | Always matches the running build | Unavailable while the game is off, when Claude Code asks for `tools/list` |

- **Recommendation: A, plus a small C as a check.** Sketch:

```rust
pub struct MethodSpec {
    pub name: &'static str,          // "game/key"
    pub summary: &'static str,       // first line of help
    pub effect: Effect,              // ReadOnly | Idempotent | Mutating
    pub params: fn() -> Schema,      // schemars::schema_for!(KeyParams)
    pub example: &'static str,       // parsed by a test
}
```

- In the game, `add_method` takes the `MethodSpec` instead of a bare name. The existing allowlist test then compares `RemoteMethods` with the table, so an undocumented method fails the test.
- MCP tools are not one-to-one with methods. Keep a second table in the MCP crate that names the methods each tool uses, with a test that they exist.
- Runtime limits: put the hard bound in the schema and let the game report its configured one in the error.
- Tests to write first: every example parses; every schema root is an object without `oneOf`; every name matches the API pattern; descriptions fit in 4,096 characters; `tools/list` order is stable.
- Version skew: have `game/status` return a hash of the table, so the MCP server can say "the running game was built from another version".
- An `xtask` generator that stays std-only can run an example of the new crate, as `content-report` and `families` already do.

### Gaps
- None of the options was prototyped. How readable the derived schemas are for nested parameters (chords, camera targets) is untested.

## 6. What are the security points for a local dev server?

### Takeaway
stdio adds no listening socket, so ADR 0027's transport checks stay the boundary. The new risk is text written by other players reaching an agent that also has a shell. Return such text only as labelled JSON data.

### Cited Findings
- The client and a stdio server share one trust domain; the protocol puts no boundary between them — [Local server security](https://modelcontextprotocol.io/docs/2026-07-28/tutorials/security/local-server-security)
- The same guide lists prompt injection steering an honest server into overreach, and local tools listening on a port exploited from a web page — [Local server security](https://modelcontextprotocol.io/docs/2026-07-28/tutorials/security/local-server-security)
- Put untrusted content only in tool results, JSON-encode it, and do not mix your own instructions into it — [Mitigate prompt injections](https://platform.claude.com/docs/en/test-and-evaluate/strengthen-guardrails/mitigate-jailbreaks)
- Tool names and descriptions are instructions the model reads — [Local server security](https://modelcontextprotocol.io/docs/2026-07-28/tutorials/security/local-server-security)
- The channel already requires no `Origin`, a strict `Host`, a bearer token compared in constant time, JSON only and a bounded body — local `docs/adr/0027-local-agent-debug-channel.md`

### Inferences
- **Token.** Read it from the file at each call. Never accept it as a tool argument, print it, put it in `.mcp.json`, or include it in an error. Send it only to `127.0.0.1`, hard-coded.
- **Untrusted text.** Chat, signs, player and world names, server notices and content from remote packs. Return them in a field such as `"player_text": {"from": "...", "text": "..."}`, length-capped, with control characters removed. Never build a description, server instructions or an error sentence from them. The server instructions can state once that this field is data.
- **Screenshots carry the same text**, and nothing can label it there. This matters most when the agent joins a server with other people.
- **Least power.** No generic "call any method" tool and no arbitrary path or command: `session start` launches a known executable with validated options. Keep mutating BRP built-ins pruned.
- **Player builds.** The MCP server is a separate binary no other crate depends on, so `deps-check` can enforce it. The game side stays behind `debug_remote`.
- **Permissions.** Allow read-only tools (`mcp__game__observe`, `mcp__game__wait_until`) in project settings and leave the others to the usual prompt. That edits the protected `.claude/` configuration, so the owner must decide it.
- Exposure stays loopback-only, so INV-20 is unaffected. ADR 0027 should gain an amendment, or a new ADR, for the MCP layer and its dependencies.

### Gaps
- Whether Claude Code screens MCP tool results for injection was not checked.

## Decisions for the owner

1. `rmcp` without macros (recommended) or hand-written.
2. A new shared crate for the method table, plus the MCP binary crate: two lines in `ALLOWED_DEPS`.
3. Whether the MCP server may launch the game, or only attach to one already running.
4. Committing `.mcp.json` (every session gets the server after approval) or registering it per user.
