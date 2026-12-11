# Lightyear security fixes for the X1 gate: state as of 2026-12-11

Method: crates.io API, GitHub REST API (unauthenticated, read on 2026-12-11 ~22:00 UTC), GitHub compare view `0.31.0...main`, raw files at commit `95ab999b`, docs.rs status endpoint, cargo-deny docs on `main`, and the local crates.io sources of 0.31.0 (`C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/lightyear*-0.31.0/`). Nothing below comes from memory; items not verified are in "Gaps".

## 1. Has a version after 0.31.0 been published?

### Takeaway
No. 0.31.0 (2026-10-21) is still the latest lightyear on crates.io, there is no GitHub release, and the workspace version on `main` is still `0.31.0`. No 0.31.1 tag or release branch exists.

### Cited Findings
- crates.io version list, newest first: 0.31.0 (2026-10-21T05:10:13Z), 0.30.1 (2026-09-16), 0.30.0 (2026-09-13), 0.29.0 (2026-08-10), 0.28.0 (2026-06-26); none yanked — [crates.io API](https://crates.io/api/v1/crates/lightyear/versions)
- The GitHub releases endpoint returns an empty list (no GitHub Releases are used) — [GitHub API releases](https://api.github.com/repos/cBournhonesque/lightyear/releases)
- The only tag matching `0.31` is `refs/tags/0.31.0` (annotated tag object `7696343f`, tagger date 2026-10-21T05:14:57Z, message "Lightyear 0.31.0", pointing to commit `8a926d6f`); no `v0.31*` tag — [matching-refs 0.31](https://api.github.com/repos/cBournhonesque/lightyear/git/matching-refs/tags/0.31), [tag object](https://api.github.com/repos/cBournhonesque/lightyear/git/tags/7696343f840e152d50288bc0cd1fa2419a33e71a)
- The tag commit `8a926d6f` is **not an ancestor of `main`**: the release PR #1805 was squash-merged as `ee50df66` ("Release 0.31.0 (#1805)", 2026-10-21T04:35:47Z). Compare `8a926d6...ee50df66` reports "diverged", ahead 1 / behind 1, with merge base `94d9bc99` ("Upgrade to Bevy 0.20 (#1804)"); the release commit only bumps versions 0.30.0 -> 0.31.0 in 51 Cargo.toml/README files — [compare tag vs release commit](https://github.com/cBournhonesque/lightyear/compare/8a926d6fece6a0cf04c2747de90c01258524fe0d...ee50df6664338ff1eb4b3885c8525fa3c9030691)
- On `main` at `95ab999b`: `[workspace.package] version = "0.31.0"`, `rust-version = "1.97.1"`, `bevy = { version = "0.20", default-features = false, ... }`, `bevy_replicon = { version = "0.45.2", default-features = false, ... }` — [main Cargo.toml @ 95ab999b](https://raw.githubusercontent.com/cBournhonesque/lightyear/95ab999b288f4285a7ae53c7da85e67081534891/Cargo.toml)
- No release notes for 0.31: issue #1811 is still open. Maintainer comment (2026-11-05): "There aren't many changes in behaviour; the main one is related that non-Server entities can now contain multiple LinkOf entities. I will try to publish the release notes, I have been very busy recently" — [issue #1811](https://github.com/cBournhonesque/lightyear/issues/1811)
- docs.rs: `{"doc_status":false,"version":"0.31.0"}` (no docs built); `https://docs.rs/lightyear/0.31.0/lightyear/` redirects (302) to the crate page — [docs.rs status](https://docs.rs/crate/lightyear/0.31.0/status.json)
- The published 0.31.0 `lightyear_transport` source contains no `max_fragmented_message_size` (grep of the local registry copy), i.e. the crates.io 0.31.0 does not contain #1808 — local source `lightyear_transport-0.31.0/src`
- Published 0.31.0 depends on `bevy_app ^0.20`, `bevy_ecs ^0.20` — [crates.io 0.31.0 dependencies](https://crates.io/api/v1/crates/lightyear/0.31.0/dependencies)

### Inferences
- The ADR's preferred path ("move to a 0.31.1 if it exists") is not available today. The fallback (git `rev` of `main`) is the only way to get the three fixes.
- A git dependency on `main` will still report version `0.31.0`, so `Cargo.lock` will show `lightyear 0.31.0 (git+https://github.com/cBournhonesque/lightyear?rev=...)`; any other crate in our tree requiring `lightyear = "0.31"` from crates.io would pull a second copy (none expected, but worth checking with `cargo tree -d` at migration time).
- Maintainer activity is low (last merge 2026-11-24, several external PRs open 1-3 weeks without review), so a 0.31.1 is not imminent on evidence available.

### Gaps
- Whether the published 0.31.0 tarball was built from `8a926d6` or from `ee50df66` was not verified (contents should be identical apart from history; not diffed).
- No public statement on a planned 0.31.1 or 0.32 date was found.

## 2. Status of the tracked PRs and issues, and new security-relevant items since 2026-12-07

### Takeaway
#1808, #1812, #1818 are merged and are the only fix commits on `main` after the release besides #1806 and #1809. #1815 is still open, but an external fix PR (#1823) now exists, plus two more DoS-hardening PRs (#1824 ordered-channel cap, #1819 disconnect on protocol mismatch), all unmerged. No new security issue or PR was opened after 2026-12-07 (only dependabot bumps).

### Cited Findings
Tracked items (state read 2026-12-11):
- #1808 "fix(transport): bound the size of fragmented messages before allocating": merged 2026-10-27T14:42:10Z, commit `2bf05791` — [PR #1808](https://github.com/cBournhonesque/lightyear/pull/1808)
- #1812 "fix(netcode): disconnect a single client when the server triggers `Disconnect`": merged 2026-11-05T16:25:56Z, commit `736e1695` (maintainer review: "LGTM!") — [PR #1812](https://github.com/cBournhonesque/lightyear/pull/1812)
- #1818 "fix(protocol): check the component protocol against Replicon's protocol hash": merged 2026-11-24T17:02:19Z, commit `95ab999b` — [PR #1818](https://github.com/cBournhonesque/lightyear/pull/1818)
- #1815 "Unfinished fragmented messages on reliable channels have no total cap": **open**, 0 comments, last update 2026-11-09. Body: `FragmentReceiver::cleanup` only runs for unreliable channels; on a reliable channel `prepare_receive` accepts any id up to half the `u16` space ahead, so a peer can open ~32k unfinished messages "~32k × 16 MiB with the default" that are never freed. Also notes: a refused fragment's packet is already acked so a legitimate oversized message is lost for good (and blocks an ordered channel); and the `TransportPlugin` receive loop (`link.recv.drain().try_for_each(...)`) stops at the first erroring packet and drops the rest of that link's packets for the frame. The reporter says they carry a local patch on 0.31.0 with "1 MiB per message, 4 MiB of unfinished messages per channel" — [issue #1815](https://github.com/cBournhonesque/lightyear/issues/1815)
- #1813 `debug_assert!(false)` panic in `sync_last_confirmed_checkpoint` after client stalls: open; maintainer (2026-11-05): "Agreed, we can remove it and make sure that things recover fine in case of client stall" (no fix PR found) — [issue #1813](https://github.com/cBournhonesque/lightyear/issues/1813)
- #1827 (rollback keeps current value with no history at rollback tick; Avian `merge_islands` panic) and #1828 (frame interpolation and rollback restores mark unchanged components as changed): both open, opened 2026-12-04, 0 comments — [issue #1827](https://github.com/cBournhonesque/lightyear/issues/1827), [issue #1828](https://github.com/cBournhonesque/lightyear/issues/1828)
- #1816 "`Server received a different input for an already-simulated tick` during Host Client gameplay in 0.31": open, 6 comments, last update 2026-11-11 — [issue #1816](https://github.com/cBournhonesque/lightyear/issues/1816)
- #1811 (release notes / docs): open, see section 1 — [issue #1811](https://github.com/cBournhonesque/lightyear/issues/1811)

New or not previously tracked items (all open, none merged):
- #1823 "fix(transport): cap the bytes reserved by unfinished fragmented messages" (2026-11-29), for #1815: per-channel-receiver total, new `ChannelReceiveError::UnfinishedFragmentedMessagesTooLarge`, default `DEFAULT_MAX_UNFINISHED_FRAGMENTED_BYTES` = 64 MiB per channel, configurable with `Transport::with_max_unfinished_fragmented_bytes` / `set_max_unfinished_fragmented_bytes`; deliberately no expiry on reliable channels; rejected fragment is still acked (left for a follow-up) — [PR #1823](https://github.com/cBournhonesque/lightyear/pull/1823)
- #1824 "fix(transport): cap the bytes an ordered channel holds out of order" (2026-11-29): an ordered reliable channel can be made to hold ~32k completed messages; adds `ChannelReceiveError::OrderedMessagesTooLarge`, default `DEFAULT_MAX_HELD_ORDERED_BYTES` = 64 MiB per channel, `Transport::with_max_held_ordered_bytes`; "the error is documented as fatal for the link" — [PR #1824](https://github.com/cBournhonesque/lightyear/pull/1824)
- #1819 "fix(protocol): disconnect a client whose protocol differs from the server's" (2026-11-17, stacked on #1818): today `receive_verify_protocol` returns `ProtocolCheckError` from an observer, which "Under Bevy's default error handler ... panics, so a player who joins a server of another build loses the whole app". Fix adds `DisconnectedReason::ProtocolMismatch(..)` and removes `ProtocolCheckError` (breaking) — [PR #1819](https://github.com/cBournhonesque/lightyear/pull/1819)
- #1825 "feat(netcode): build connect tokens without Bevy" (2026-11-29): makes `lightyear_netcode` with `default-features = false` only tokens and keys, no Bevy (57 crates instead of 107); "No public API changes when `client` or `server` is enabled" — [PR #1825](https://github.com/cBournhonesque/lightyear/pull/1825)
- #1650 "fix(transport): disconnect links without ack progress" (2026-08-03, still open): transport-wide ACK-progress watchdog, disconnect after 10 s without progress, "Fixes #167" — [PR #1650](https://github.com/cBournhonesque/lightyear/pull/1650)
- #1826 `RawClient` never becomes `Connected` when `LocalAddr` arrives after `Linked` (2026-12-04; aeronet/WebTransport path, not netcode/UDP) — [issue #1826](https://github.com/cBournhonesque/lightyear/issues/1826)
- #1821 reducing native input delay can overwrite a queued one-tick press (2026-11-23, reproduced on 0.30.1; same write path cited on main at `736e1695`, `crates/inputs/inputs/src/client.rs`) — [issue #1821](https://github.com/cBournhonesque/lightyear/issues/1821)
- Items opened since 2026-12-07: only #1830 to #1833, all `chore(deps)` dependabot bumps (metrics, egui_extras, approx, metrics-util); #1829 "Clear rollback histories when a client's connection ends" opened 2026-12-05 — [issues list](https://api.github.com/repos/cBournhonesque/lightyear/issues?state=all&sort=created&direction=desc&per_page=40)

### Inferences
- With #1808 alone, a connected client can still pin roughly 32k × (max fragmented size) per reliable channel (#1815) and, separately, ~32k completed messages per ordered channel (#1824). Lowering `max_fragmented_message_size` to what our largest message needs (our chunk payloads, not 16 MiB) shrinks the #1815 bound proportionally but does not remove it. Example arithmetic: 64 KiB cap × 32,768 ids ≈ 2 GiB per reliable channel, still too much; so #1815 remains a real DoS residual for a public server unless #1823/#1824 land or we carry a patch.
- #1819 matters for us: without it, a client of another build may panic on protocol mismatch (default error handler). Our netcode `protocol_id = PROTOCOL_VERSION` refuses mismatched builds earlier, which mostly sidesteps it, but only if `PROTOCOL_VERSION` is bumped on every protocol-relevant change.

### Gaps
- Contents of the 6 comments on #1816 were not read.
- No CVE/RustSec advisory exists for lightyear as far as checked here (RustSec database was not queried directly: unverified).

## 3. Which `main` commit to pin, and what changed since tag 0.31.0

### Takeaway
Pin `95ab999b288f4285a7ae53c7da85e67081534891` (HEAD of `main` since 2026-11-24). It contains #1808, #1812 and #1818, still targets Bevy 0.20 / bevy_replicon 0.45.2 / MSRV 1.97.1, and is only 5 commits past the 0.31.0 release. None of the areas we use (channel/message registration, `InputPlugin`/inputs_native, interpolation, `LinkConditionerConfig`, netcode `Authentication`, crossbeam, `Stop`) had a source change; the public API only gains items. Behaviour changes are limited to RTT/bandwidth clocks and the rollback snap tick.

### Cited Findings
- `main` history after the release (newest first): `95ab999b` #1818 (2026-11-24), `736e1695` #1812 (2026-11-05), `efdc18e9` #1809 "fix(prediction): snap to the previous tick's confirmed value during rollback" (2026-10-27), `2bf05791` #1808 (2026-10-27), `2976b479` #1806 "fix: keep RTT and bandwidth quota on the application clock" (2026-10-27), `ee50df66` Release 0.31.0 #1805 — [commits on main](https://github.com/cBournhonesque/lightyear/commits/main)
- Compare `0.31.0...main`: status "diverged", main ahead by 6 (incl. the squashed release commit), behind by 1 (the tag commit itself). Source files changed (besides version bumps in Cargo.toml files): `connection/netcode/src/server_plugin.rs` (+36/-1), `core/lightyear/Cargo.toml`, `core/lightyear/src/protocol.rs` (+8/-5), `core/sync/src/ping/{manager,plugin,store}.rs`, `replication/prediction/src/predicted_history.rs` (+22/-4), `transport/transport/src/channel/{builder,fragments,fragments/receive,receive}.rs`, `transport/transport/src/packet/priority_manager.rs`, `transport/transport/src/plugin.rs`, tests and two CHANGELOGs. No file under `inputs/`, `io/crossbeam/src`, `io/link/src`, `io/udp/src`, `replication/interpolation/src`, `transport/messages/src`, `connection/connection/src` changed — [compare 0.31.0...main](https://github.com/cBournhonesque/lightyear/compare/0.31.0...main)
- #1808 API (additive): `Transport::with_max_fragmented_message_size(self, usize) -> Self` and `Transport::set_max_fragmented_message_size(&mut self, usize)`; default `DEFAULT_MAX_FRAGMENTED_MESSAGE_SIZE = 16 * 1024 * 1024` (`pub(crate)`, not exported); the check is `num_fragments.checked_mul(fragment_size)` against the limit **before** `FragmentConstructor::new` allocates; the limit is also re-applied to receivers recreated on `reset` and on `add_channel_receive*`. New error variant `ChannelReceiveError::FragmentedMessageTooLarge { size, limit }` — [compare, builder.rs / receive.rs](https://github.com/cBournhonesque/lightyear/compare/0.31.0...main)
- `ChannelReceiveError` is **not** `#[non_exhaustive]` in 0.31.0 (local source `lightyear_transport-0.31.0/src/channel/receive.rs` line 17), so the new variant is semver-breaking only for code that matches it exhaustively. Our workspace has no reference to `ChannelReceiveError`, `ProtocolCheckError` or `max_fragmented` (grep of `D:/Developpment/voxel-mmo/crates`).
- #1812: adds an observer `NetcodeServerPlugin::disconnect(trigger: On<Disconnect>, ...)` that, for a `ClientOf` entity `With<Connected>`, `Without<HostClient>`, `Without<SkipNetcode>`, with `PeerId::Netcode(id)`, calls `netcode_server.inner.disconnect(client_id, &mut link.send)` and inserts `Disconnecting`; `Stop` is untouched. Triggering `Disconnect` on a non-matching entity returns `Ok(())` silently. Test added in `crates/tests/src/client_server/connection.rs` (+34) — [compare, server_plugin.rs](https://github.com/cBournhonesque/lightyear/compare/0.31.0...main)
- #1818: `ProtocolCheck.components` changes from `Option<u64>` (constant `ComponentRegistry::finish()`) to `Option<bevy_replicon::prelude::ProtocolHash>`; fields are private. The `replication` feature of `lightyear` now enables `dep:bevy_replicon` directly. Mismatch still only returns `Err(ProtocolCheckError::Component)` from the client observer (no disconnect: that is #1819) — [compare, protocol.rs](https://github.com/cBournhonesque/lightyear/compare/0.31.0...main)
- Wire impact of #1818: `ProtocolCheck` is a serde-serialized event and its `components` field type changes, so a 0.31.0 peer and a `95ab999b` peer are not wire-compatible on that event. `ProtocolHash` in bevy_replicon 0.45.9 derives `Resource, Event, Serialize, Deserialize, Reflect, Debug, PartialEq, Eq, Clone, Copy` and is computed by `ProtocolHasher`, which offers `add_custom` ("You can include custom data (e.g., a game version)") — local source `bevy_replicon-0.45.9/src/shared/protocol.rs` lines 21-25, 158-161
- #1806 behaviour change: ping/pong timestamps and the bandwidth limiter now use Bevy `Time<Real>` (`real_time.last_update()` / `real_time.elapsed()`) instead of `Instant::now()`; the `governor` limiter uses a `FakeRelativeClock` advanced from `Time<Real>`. CHANGELOG: "`PingStore::push_new` and `PingStore::remove` use `bevy_platform::time::Instant`". The ping send/receive systems now return early if `Time<Real>::last_update()` is `None` — [compare, sync/ping/plugin.rs, priority_manager.rs, sync/CHANGELOG.md](https://github.com/cBournhonesque/lightyear/compare/0.31.0...main)
- #1809 behaviour change: `snap_to_confirmed_during_rollback` now uses the confirmed value at `timeline.tick() - 1` (start of the replayed tick) instead of `tick()` — [compare, predicted_history.rs](https://github.com/cBournhonesque/lightyear/compare/0.31.0...main)

### Inferences
- Expected migration cost from crates.io 0.31.0 to `rev = "95ab999b..."`: a `[workspace.dependencies]` change (git + rev), `Cargo.lock` regeneration through cargo, a `deny.toml` `allow-git` entry, and new code to set the fragment cap. No compile-breaking change is expected for our usage (we do not name `ChannelReceiveError` or `ProtocolCheckError`), but this is an inference from the diff, not a build.
- #1806 is good for our tests: tests that drive time with `TimeUpdateStrategy::ManualInstant/ManualDuration` now get coherent RTT and bandwidth quota (previously wall clock). Any test that asserted RTT or bandwidth behaviour under manual time on 0.31.0 may change result.
- #1809 is a prediction correctness fix; tests asserting exact rollback snap values may change.
- Where to set the cap: `Transport` is built per link; `with_max_fragmented_message_size` must be applied wherever we create/insert `Transport` (server `ClientOf` links and client link), or via `set_max_fragmented_message_size` in an observer on `Add<Transport>`. The value belongs in `server.ron`/`client.ron` per INV-22/ADR 0020.
- Because the tag commit is not on `main`, use `rev =` (not `tag = "0.31.0"`), which also satisfies a `required-git-spec = "rev"` policy.

### Gaps
- Not compiled (per instructions); actual compile impact on `game_net`/`game_server`/`game_client` unverified.
- Whether lightyear's `Transport` is reachable from a server-side observer before the first packet is received on a new `ClientOf` (ordering of `Add<Transport>` vs first receive) was not checked in source.

## 4. Connect tokens: what lightyear offers for server-side issuance

### Takeaway
Everything needed to issue netcode tokens from a separate login/backend service exists in 0.31.0 (`ConnectToken::build(...).generate()?.try_into_bytes()`, 256-byte user data, 2048-byte token, configurable expiry and timeouts, internal vs public addresses), plus a server-side `user_data` callback and a `ConnectionRequestHandler` hook to deny requests. Today `lightyear_netcode` cannot be used without Bevy; PR #1825 (open) would fix that for a standalone token service.

### Cited Findings
- `ConnectToken::build(server_addresses, protocol_id: u64, client_id: u64, private_key: Key) -> ConnectTokenBuilder`; builder methods `expire_seconds(i32)` ("Negative values will disable expiry", default `TOKEN_EXPIRE_SEC = 30`), `timeout_seconds(i32)` (default `CONNECTION_TIMEOUT_SEC`), `user_data([u8; USER_DATA_BYTES])`, `internal_addresses(A) -> Result` (addresses the server checks vs public ones the client dials), `generate() -> Result<ConnectToken, Error>`; `ConnectToken::try_into_bytes() -> [u8; CONNECT_TOKEN_BYTES]` ("2048-byte array"), `try_from_bytes(&[u8]) -> Result<Self, InvalidTokenError>`, `expire_timestamp()`; up to 32 server addresses (`MAX_SERVERS_PER_CONNECT`); private data encrypted with XChaCha20Poly1305 under the shared private key with a random nonce from `OsRng`; `crypto::generate_key()` creates keys — local source `lightyear_netcode-0.31.0/src/token.rs` lines 1-30, 300-460, `crypto.rs:39`
- `Server::token(client_id, server_addr) -> ConnectTokenBuilder<SocketAddr>` builds a token from an existing netcode server; `ServerConfig::token_expire_secs`, `connection_request_handler(Arc<dyn ConnectionRequestHandler>)` — local source `lightyear_netcode-0.31.0/src/server.rs` lines 357-368, 1079-1084
- Server-side callback receives the token's user data: `on_connect(|idx, _, _user_data, ctx| ...)`; the server stores `user_data: token.user_data` per client — local source `lightyear_netcode-0.31.0/src/server.rs` lines 95, 469, 526-529, 769
- `ConnectionRequestHandler::handle_request(&self, client_id: PeerId) -> Option<DeniedReason>`; default accepts all — local source `lightyear_connection-0.31.0/src/shared.rs` lines 18-28
- `Authentication::Token(ConnectToken)` is the production path; `Authentication::Manual { server_addr, client_id, private_key, protocol_id }` is documented "only useful for testing purposes. In production, the client should not have access to the `private_key`"; `Authentication::None` is the default — local source `lightyear_netcode-0.31.0/src/auth.rs` lines 22-45
- `lightyear_netcode` features: `default = ["std", "client", "server"]`; `client`/`server` pull `lightyear_connection`, `lightyear_transport`, `aeronet_io`, `bevy_ecs/std`, `bevy_time` — local `lightyear_netcode-0.31.0/Cargo.toml` lines 32-58
- Upstream example `examples/auth`: a backend task (Tokio `TcpListener`) in the server process generates a `ConnectToken` per request with the shared private key and sends `try_into_bytes()` to the client; README: token "is sent to the client using a secure method of your choice (TCP+TLS, websockets, HTTPS, etc.)" — tag `0.31.0` `examples/auth/README.md`, `examples/auth/src/server.rs` lines 87-123 ([repo path](https://github.com/cBournhonesque/lightyear/tree/0.31.0/examples/auth))
- PR #1825 (open) would make `lightyear_netcode` with `default-features = false` Bevy-free for token issuance — [PR #1825](https://github.com/cBournhonesque/lightyear/pull/1825)

### Inferences
- For us: a login service (could live in `game_server` initially, on its own async task, not in the tick: INV-09) issues tokens whose `client_id` is derived from the account and whose 256 bytes of `user_data` carry the account identity; the game server reads `user_data` in `on_connect` and maps it to a `PlayerId`. The private key must come from a secret source, not `server.ron` (INV-22 "no secret in a config file").
- The token transport (HTTPS/TLS) is out of lightyear's scope; the example uses plain TCP, which is not acceptable beyond localhost.
- `Server::token` is convenient when the backend runs in the same process as the netcode server.

### Gaps
- How `on_connect`/`user_data` are surfaced through the Bevy plugin layer (`NetcodeServer` component / an event or component on the `ClientOf` entity) in 0.31.0 was not traced; only the inner `Server` API was read.
- Whether `client_id` collisions (two tokens with the same id) are rejected by the netcode server was not checked.

## 5. cargo-deny `allow-git` for exactly one repository

### Takeaway
Keep `unknown-git = "deny"` and add the single exact URL to `allow-git`; optionally require `rev` pins with `required-git-spec = "rev"` and fail on stale entries with `unused-allowed-source = "deny"`.

### Cited Findings
- `allow-git`: "Configure which git urls are allowed for crate sources. If a crate's source is not in one of the listed urls, then the `unknown-git` setting will determine how it is handled. Note that the url must match exactly, though `.git` is stripped if it exists". Example: `[sources] allow-git = ["https://github.com/EmbarkStudios/cargo-deny"]` — [cargo-deny docs, sources cfg](https://github.com/EmbarkStudios/cargo-deny/blob/main/docs/src/checks/sources/cfg.md)
- `private` (prefix match on host+path) and `allow-org` (`[sources.allow-org] github = [...]`) are broader alternatives; the docs say allowing all of GitHub this way "is not recommended" — same source
- `required-git-spec`: values `any` (default), `branch`, `tag`, `rev`, from least to most specific; "using a less specific specifier will also allow all of the more specific ones" — same source
- `unused-allowed-source`: `warn` (default) / `allow` / `deny` when an `allow-git` entry is not in the graph — same source
- Our current `deny.toml` `[sources]`: `unknown-registry = "deny"`, `unknown-git = "deny"` (lines 50-52 of `D:/Developpment/voxel-mmo/deny.toml`)
- Latest cargo-deny on crates.io: 0.22.3 (crate updated 2026-12-03) — [crates.io API](https://crates.io/api/v1/crates/cargo-deny)

### Inferences
- Resulting config sketch (not applied):
  ```toml
  [sources]
  unknown-registry = "deny"
  unknown-git = "deny"
  required-git-spec = "rev"
  unused-allowed-source = "deny"
  allow-git = ["https://github.com/cBournhonesque/lightyear"]
  ```
  `unused-allowed-source = "deny"` makes the entry fail CI once we return to a crates.io release, which forces removing it.
- All lightyear sub-crates come from the same git source URL, so one entry covers them.

### Gaps
- `required-git-spec` and `unused-allowed-source` were read from the docs on `main`; that they exist with the same names in the cargo-deny version installed locally/CI was not checked.
