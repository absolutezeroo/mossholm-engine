# Visibility / interest management in lightyear 0.31.0 + bevy_replicon 0.45.9 (Bevy 0.20), at source level

Source conventions. `REG` = `C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`. Local citations are `crate/path:lines` under `REG` (read-only sources of the exact locked versions: `Cargo.lock` pins `bevy_replicon 0.45.9`; the workspace asks for `lightyear = "0.31"`). GitHub `main` sources are marked **[main]**. Lightyear's `main` declares workspace version 0.31.0 but may hold unreleased changes. Anything from another version is marked. Nothing was compiled or run. Earlier context, not repeated here: `research_notes/Server load testing with bots/lightyear_bots_and_limits.md` (Q4 there lists the O(entities × clients) paths in general).

## Q1. bevy_replicon 0.45.9 visibility: data model, when filters are evaluated, cost, memory, what the client sees

### Takeaway
Replicon keeps visibility as a per-client **blacklist** (`ClientVisibility.hidden: EntityHashMap<FiltersMask>`, where a set bit means "hidden"). An absent entry means visible. Filters are evaluated only by observers on insert/remove of the filter components, never every tick. Hiding is cheap to *store per change*, but in 0.45.9 `collect_changes` still visits **every client for every entity in a scanned archetype**, with one hash lookup per (entity, client) and more per (entity, component, client). Hidden pairs skip the serialization but not the iteration. Players move every tick, so their archetype is always scanned, and the cost grows like players × clients (quadratic at 1000 players).

### Cited Findings
**Data model**
- `ClientVisibility` (a component on each client/link entity) holds `hidden: EntityHashMap<FiltersMask>` ("Stores only entities that have some hidden data"), `lost: EntityHashMap<FiltersMask>` (bits that became hidden this tick) and `changed: EntityHashSet` (entities whose visibility changed this tick, "can't take the archetype fast path"). — `bevy_replicon-0.45.9/src/server/visibility/client_visibility.rs:9-33`
- `ClientVisibility::set(entity, bit, visible)`: when made visible, it clears the bit and removes the map entry once the mask is empty. When hidden, `hidden.entry(entity).or_default()`, then it inserts the bit and records it in `lost` and `changed`. Calls that do not change the state are idempotent (one hash lookup). — `client_visibility.rs:153-179`
- `FiltersMask(u32)`. A set bit means "this filter hides its data". At most 32 filters/scopes per app: `register_scope` panics past `u32::BITS`. — `server/visibility/filters_mask.rs:11-15`; `server/visibility/registry.rs:53-61`
- `AuthorizedClient` requires `ClientTicks, ClientVisibility, PriorityMap, Updates, Mutations, DeferredUpdates`, so every authorized client carries these per-client maps. — `bevy_replicon-0.45.9/src/server.rs:1340-1349`
- A filter's scope is `VisibilityScope::{Entity, Components(mask), AllExcept(mask)}`. With `Scope = Entity` the whole entity is hidden; with `SingleComponent<C>` or a tuple, only those components are. Overlapping filters combine as logical AND. An entity that lacks the filter component counts as hidden for that filter. — `shared/replication/visibility.rs:330-339`; `server/visibility.rs:20-43`
- `ScopeLifetime` (new in the 0.45 line): `WhileVisible` (spawned when it becomes visible, despawned when hidden), `AfterFirstVisibility` (kept on the client after its first sight, no updates while hidden, despawns and removals made while hidden are *not* replayed), `AlwaysPresent` (initial state always sent, then paused). — `shared/replication/visibility.rs:341-380`; the table at `lightyear_replication-0.31.0/src/visibility/immediate.rs:10-16`

**When filters are evaluated (observers only, never per tick)**
- `add_visibility_filter::<F>()` registers 5 observers: `update_for_new_clients` (on `Insert<ClientVisibility>`, loops over **all entities with F**), `on_insert` (on `Insert<F>` on an entity, loops over **all clients**), `on_client_insert` (on `Insert<F::ClientComponent>` on a client, loops over **all entities with F**), `on_remove` (it sets visible for all clients), and `on_client_remove` (loops over all entities with F). — `bevy_replicon-0.45.9/src/server/visibility.rs:93-237`
- `VisibilityFilter: Component<Mutability = Immutable>`: the filter component cannot be mutated in place, so "moving" means re-inserting it, which fires `on_insert` → O(clients) `is_visible` calls. — `shared/replication/visibility.rs` (trait header); `server/visibility.rs:132-157`
- Manual control: `FilterRegistry::register_scope::<Entity>(world, registry, ScopeLifetime)` returns a `FilterBit`, and you then call `ClientVisibility::set` yourself. The docs recommend this "when visibility needs to be updated only for specific entities or clients, because re-inserting a filter component would trigger recalculation of `is_visible` for all affected entities". Their distance example uses `players.iter_combinations::<2>()` (O(P²) per run). — `client_visibility.rs:53-151`

**Send-side processing (`PostUpdate`, chain `prepare_messages → collect_mappings → collect_despawns → collect_removals → collect_changes → send_messages`, only when `ServerTick` changed)**
- The chain is gated by `run_if(resource_changed::<ServerTick>)`. — `server.rs:186-202`
- `collect_despawns`: for each real despawn, it loops over **all clients** (removes the entity from `ticks.entities`, `ClientVisibility`, `PriorityMap`). Then, per client, it walks `visibility.iter_lost()` and writes a **despawn** into that client's update message for every entity newly hidden at `WhileVisible` entity scope that the client had received. It also removes the client's `PriorityMap` entry. — `server.rs:514-594`
- `collect_removals` drains `lost` per client and writes component removals for hidden component scopes. — `server.rs:597-774` (drain at 688-)
- `collect_changes`: first, every `visibility.changed` entity marks its archetype dirty (so regained visibility forces a scan). — `server.rs:809-815`. An archetype is **skipped entirely** only if the scan is not invalidated, the archetype is not dirty, it has no pending replication, and none of its replicated component columns changed since the last pass. — `server.rs:826-842`; `ReplicationScan` doc `server.rs:1280-1306`
- In a scanned archetype, for **every entity**, `needs_replication` iterates over the clients (`any`). For a client that hides the entity it does a hash lookup and moves on. For the others it checks ticks and change ticks. — `server.rs:1085-1120`
- For each entity that passes, the 0.45.9 code runs three loops over **all clients**: (1) an insertion pre-check (one `visibility.get` per client), (2) per replicated component, `visibility.get(entity).hidden_component_lifetime(..)` per client, where `continue` fires if hidden `WhileVisible`, and (3) per client again for tick bookkeeping and new-entity spawn. So a hidden client still costs about (1 + components + 1) hash lookups per changed entity. — `server.rs:856-1050`
- Serialize once, reuse for every client: components are written once into `SerializedData` (`write_cached_component`), and clients store ranges. — `server.rs:945-990`; Shatur's explanation: https://github.com/cBournhonesque/lightyear/issues/1350 (comment of 2025-12-14)

**Measured cost (other people's benchmarks, same code shape)**
- Replicon #799 (0.45.7, Bevy 0.20.1, M4): N clients = N entities, each client sees 40 neighbours via a manual `register_scope::<Entity>(WhileVisible)` bit, all others hidden with `set(.., false)`. Update ms/tick: 125 → 0.38, 250 → 1.17, 500 → 5.1, **1000 → 25.0** (100% changed). With 10% changed, 1000 → 10.0 ms. "The cost per (entity, client) pair stays flat at about 20-25 ns… every client is touched for every entity". — https://github.com/simgine/bevy_replicon/issues/799
- Replicon #793 (0.45.5): 300 bots, about 390 visible entities per client, `ClientVisibility::set` from an AoI system, 10 Hz: `collect_changes` = **41.4 ms per server tick**. RSS grows by about 0.13 MB per client, "part of it seems to be the per-client visibility maps". — https://github.com/simgine/bevy_replicon/issues/793
- A lightyear user profiled `collect_changes` as the bottleneck with rooms: "Lightyear's `Rooms` provides the correct visibility semantics and reduces bandwidth, but it does not reduce traversal… replicated entities × replicated components × connected clients". The lightyear maintainer confirms that rooms are implemented on replicon visibility. — https://github.com/cBournhonesque/lightyear/issues/1350 (tidely 2026-08-22, cBournhonesque 2026-08-24)
- Replicon #780: on a 47k-entity world with almost nothing changing, `collect_changes` "still visits every replicated entity for every client". The 0.45.0 early skip reduced this from 65% to 10% of a core. — https://github.com/simgine/bevy_replicon/issues/780

**Newer patch releases (not the locked version)**
- **0.45.11 (2026-12-06), commit 06fb70ef "Cache entity visibility for each client"**: computes each client's `FiltersMask` and `hidden_entity_lifetime` once per entity into a `Local<Vec<EntityVisibility>>`, and skips fully hidden (`WhileVisible`) clients in the later loops. It still loops over all clients once per entity. — https://github.com/simgine/bevy_replicon/commit/06fb70ef ; crates.io versions: 0.45.9 2026-12-01, 0.45.10 2026-12-05, 0.45.11 2026-12-06 (https://crates.io/api/v1/crates/bevy_replicon/versions)
- With 1000 bots moving: `collect_changes` per run 225 ms (0.45.7) → **48 ms (0.45.11)**, but replication traffic went from 3.6 to 5.2 MB/s (in that run the frame rate went 4 → 16.5 fps). Shatur: "The visibility rework is still needed". Under discussion: a granted-client list per entity, so the cost "only scales with the clients that see or hold it". — https://github.com/simgine/bevy_replicon/issues/799 (comments 2026-11-24 → 2026-12-08)
- lightyear_replication 0.31.0 depends on `bevy_replicon = "0.45.2"` (caret), so 0.45.11 is semver-compatible. — `lightyear_replication-0.31.0/Cargo.toml:101-104`
- The commits between 0.45.7 and 0.45.9 are a mutation-ack fix (#798) and resource-entity cleanup (#802), with no change to the collection loop. So #799's 0.45.7 numbers apply to 0.45.9. — https://api.github.com/repos/simgine/bevy_replicon/commits (log)

**What the client receives, and in which order**
- Update message (reliable, ordered) sections are applied in this order: `USERDATA, MAPPINGS, DESPAWNS, REMOVALS, CHANGES`. — `shared/replication/message_flags.rs:10-14`; `client.rs:399-470`
- Visibility loss at `WhileVisible` → a despawn in the client's update message for that replication tick (`collect_despawns`). Visibility gain → the entity's `ClientTicks` entry is gone, so it is "new for client". All its components are written as insertions in the update message, and any pending mutations are merged into the update "to keep entity updates atomic". — `server.rs:572-591`, `server.rs:1002-1050`; `server/replication_messages/updates.rs` (doc on `changes`: "if the entity just became visible for a client, we serialize it as part of the update message")
- The client gets no "you are now hidden" marker for retained lifetimes. Replicon #740 is still open. — https://github.com/simgine/bevy_replicon/issues/740 ; `lightyear_replication-0.31.0/src/visibility/immediate.rs:30-34`

### Inferences
- Memory is O(hidden pairs), not O(visible pairs). With "hide everything far", 1000 players each seeing about 40 others gives about 960k map entries (Entity 8 B + mask 4 B + hashbrown overhead, roughly 16-24 MB), plus every other replicated entity (mobs, dropped items) times every client that does not see it. A whitelist-shaped design does not exist in 0.45.9.
- Because the filter runs only on insert/remove, the *maintenance* cost is driven by our own movement events. The *replication-pass* cost is driven by (entities in scanned archetypes) × (all clients), whatever the visibility. At 1000 players on 0.45.9 that is the dominant term (about 25 ms/tick with all players moving, per #799). 0.45.11 cuts the constant but not the shape.
- Splitting stationary entities (most blocks-as-entities, resting items) into archetypes that do not change lets the archetype fast path skip them entirely. Moving players and mobs cannot benefit.

### Gaps
- I did not find a published benchmark of 0.45.11 at 100 players. The #799 table suggests about 0.4-1.2 ms per tick at 125-250 (0.45.7). Our own load test (LT series) is the authority.
- I did not measure the per-entry size of `EntityHashMap<FiltersMask>` in Bevy 0.20. The figures above are estimates.

## Q2. lightyear 0.31.0: Replicate targets, rooms, immediate visibility, and prediction/interpolation

### Takeaway
In 0.31 everything lightyear offers is built **on replicon's visibility bits**: `Replicate`/`PredictionTarget`/`InterpolationTarget`/`ControlledBy` are `VisibilityFilter`s, `Rooms` is a `VisibilityFilter` (bitset intersection), and `VisibilityExt::{gain,lose}_visibility*` writes three manual `register_scope::<Entity>` bits. They compose with logical AND. There are no `RoomEvent`s in 0.31. Room ids are `u16`, allocated monotonically with no way to free them, and `allocate()` panics on overflow.

### Cited Findings
**Targets**
- `ReplicationMode::{SingleSender, SingleClient, SingleServer(NetworkTarget), Sender(Entity), Server(Entity, NetworkTarget), Target(NetworkTarget), Manual(Vec<Entity>)}`. `is_visible_for` is "fail closed": a link without `RemoteId` receives nothing. `Manual` uses `Vec::contains`, and `Server(..)` is `unimplemented!`. — `lightyear_replication-0.31.0/src/send.rs:55-110`
- `NetworkTarget::targets`: `All`, `AllExceptSingle`, `AllExcept(list).contains`, `Only(list).contains`, `Single`, `None`. — `lightyear_connection-0.31.0/src/network_target.rs:310-319`
- `Replicate = ReplicationTarget<()>` is an immutable component and a `VisibilityFilter { ClientComponent = RemoteId, Scope = Entity, LIFETIME = WhileVisible }`. You retarget with `insert`, which re-evaluates against all links, and it "composes (logical AND) with rooms and manual visibility". — `send.rs:129-248`
- `PredictionTarget` / `InterpolationTarget` are filters with `Scope = SingleComponent<PredictedSend>` / `<InterpolatedSend>`, i.e. they gate only a marker component, not the entity. `ControlledBy` is a filter with `Scope = SingleComponent<ControlledSend>`, visible only to `owner`. — `send.rs:330-347, 419-440`; `control.rs:66-74`
- `handle_new_client_visibility` (on `Add<ClientVisibility>`) backfills by looping over **all** `Replicate`, `PredictionTarget`, `InterpolationTarget` and `ControlledBy` entities for each new link: O(entities) per join. — `send.rs:715-772`
- `SendPlugin` registers `add_visibility_filter::<Replicate>()`, `<PredictionTarget>`, `<InterpolationTarget>` and inits `VisibilityBits`. — `send.rs:774-822`
- The replication tick (replicon `ServerTick`) advances only when the global `ReplicationMetadata` timer fires and a fixed step ran. The interval "has to be shared across all senders". — `send.rs:570-620`; `lightyear_replication-0.31.0/src/metadata.rs` (`ReplicationMetadata { timer }`)

**Immediate visibility (`VisibilityExt`)**
- `VisibilityBits` registers three `Entity` scopes: `WhileVisible`, `AfterFirstVisibility`, `AlwaysPresent`. `lose_visibility` / `lose_visibility_retained` / `lose_visibility_always_present` clear all three, then set one. `gain_visibility` clears all three. Implemented for `World` (immediate) and `Commands` (deferred). — `lightyear_replication-0.31.0/src/visibility/immediate.rs:69-252, 278-318`
- `set_visibility` recursively propagates through `ReplicateLikeChildren` unless a child has `VisibilityOverridden`. — `immediate.rs:273-318`
- `gain_visibility` "clears every manual visibility constraint. Other constraints such as replication, prediction, interpolation, control, rooms, and user-defined visibility filters still apply". — `immediate.rs:156-160`
- `clear_retained_visibility_on_despawn` loops over **all senders** for every despawned `Replicating` entity, so that real despawns reach retained copies. — `immediate.rs:383-403`
- "Visibility is cached, so after you set an entity as `visible` for a client, it will remain relevant until you change the setting again". — `immediate.rs:40-41`; book: https://github.com/cBournhonesque/lightyear/blob/main/book/src/concepts/advanced_replication/interest_management.md **[main]**

**Rooms**
- `RoomId(u16)` with a private field. `RoomAllocator { next_id }`, and `allocate()` does `checked_add(1).expect("RoomId overflow")`. No free or recycle API exists: ids 0..=65534 are usable and the next `allocate()` panics. — `lightyear_replication-0.31.0/src/visibility/room.rs:49-94`
- `Rooms { rooms: FixedBitSet }` is `#[component(immutable)]`. Its `VisibilityFilter` (`ClientComponent = Self`, `Scope = Entity`, default `WhileVisible`) has `is_visible = other.is_some_and(|o| self.rooms.intersection_count(&o.rooms) > 0)`. The bitset grows to the highest room id it contains. — `room.rs:96-165`
- `RoomPlugin` = `add_visibility_filter::<Rooms>()` + hierarchy mirroring observers + `backfill_rooms_for_new_client` (on `Add<ClientVisibility>`, it loops over all entities with `Rooms`). — `room.rs:377-432`
- There is no `RoomEvent`, `RoomManager`, `add_entity`/`add_client` API in 0.31. You manage membership only by inserting/removing `Rooms` on entities and on link entities. — `room.rs` (whole file); grep for `RoomEvent` in `lightyear_replication-0.31.0` returns nothing
- Book: rooms are for "semi-static layouts… a map could be divided into a grid of 2D squares, where each square is its own room". — `room.rs:1-20`; the book page above **[main]**

**Examples [main]**
- `examples/network_visibility/src/server.rs`: all **players** share one room (`Rooms::single(player_room)` on the player and on the link), so every player sees every player. Distance-based interest is applied only to circles, with **immediate** `gain_visibility`/`lose_visibility*`, recomputed per client only when the player's `Position` changed (`Ref<Position>::is_changed`), with a linear scan over circles. A code comment says "in real game, you would have a spatial index (kd-tree)". The player is spawned with `Replicate::to_clients(All)`, `PredictionTarget::to_clients(Single(id))`, `InterpolationTarget::to_clients(AllExceptSingle(id))`, `ControlledBy { owner: link }`. — https://github.com/cBournhonesque/lightyear/blob/main/examples/network_visibility/src/server.rs
- `examples/priority/src/server.rs`: props with `ReplicatePriority(1.0 | 0.025 | 0.0125)`, and the link gets `Transport::new(PriorityConfig::new(3000))` (a 3 KB/s cap). — https://github.com/cBournhonesque/lightyear/blob/main/examples/priority/src/server.rs
- The `main` examples folder holds `auth, avian_2d, avian_3d, bevy_enhanced_inputs, delta_compression, deterministic_replication, fps, lobby, network_visibility, priority, replication_groups, simple_box, simple_setup, timeline_switch`. There is no "spatial" example. — https://api.github.com/repos/cBournhonesque/lightyear/contents/examples

### Inferences
- **The own predicted player must stay visible to its owner.** Every filter ANDs, and `PredictionTarget` only gates a marker component. Any entity-scope `WhileVisible` hide of the owner's own player (a room it is not in, or `lose_visibility`) despawns the predicted entity on its client. Rule: the AoI code must never touch the (own player, own link) pair. With rooms, the link's room set must always contain the cell of its own player, and when the player and its link change rooms in the same tick the link must be updated so that no tick passes in which they share no room.
- Re-entering interpolated players arrive as fresh spawns (full insert). Interpolation has no history for them, so expect one or two snapped frames. A `lose_visibility_retained` (`AfterFirstVisibility`) policy avoids the respawn, but leaves a stale ghost with no client-side signal (#740). That is unacceptable for players unless the client hides entities that receive no updates, or the server sends a "gone" message.
- Room ids cannot be minted per chunk in an unbounded world. You would need a fixed pool of pre-allocated `RoomId`s recycled by our own cell → RoomId map (the type gives no other constructor), and you would have to keep the highest id small because every `Rooms` bitset grows to it.

### Gaps
- I did not verify release notes 0.27 → 0.31 page by page. The current design (all on replicon) is what the 0.31.0 source shows. `lightyear_replication` before the replicon switch is described as "now deprecated and replaced by replicon" (https://github.com/cBournhonesque/lightyear/issues/1350, 2026-08-24).

## Q3. Priority and bandwidth limiting (replicon and lightyear)

### Takeaway
There are two independent mechanisms. **Replicon priority** (`ReplicatePriority` per entity, `PriorityMap` per client) throttles only *mutations*, per (client, entity), by accumulating `priority × ticks since the last acknowledged mutation` until it reaches ≥ 1. It is the only per-client, per-entity rate knob. **Lightyear's `PriorityManager`** orders whole transport messages per link by `message priority × channel priority` under an optional per-link byte quota (`governor`). It is **disabled by default**, has no accumulation across ticks in 0.31, and sees replicon's output as a few opaque messages with priority 1.0.

### Cited Findings
**Replicon**
- `ReplicatePriority(f32)` docs: "we multiply the difference between the last acknowledged tick and `ServerTick` by the priority. If the result is greater than or equal to 1.0, we send mutations… priority accumulates across server ticks until an entity is acknowledged, at which point its priority is reset… base priority 0.5 → no more often than once every 2 ticks… Priority is ignored when the entity has any component insertion or removal for the client." — `bevy_replicon-0.45.9/src/server.rs:1352-1375`
- `PriorityMap(EntityHashMap<f32>)` is a per-client override. Lookup order: `priority_map.get(entity)` → `ReplicatePriority` → 1.0. — `server.rs:1377-1401`, `server.rs:931-942`
- Code: `tick_diff = server_tick - entity_ticks.server_tick`, send if `changed_entity_added || has_removals || base_priority * tick_diff >= 1.0`, else set `has_pending_replication = true`, which keeps the archetype off the fast path on later ticks. — `server.rs:921-945`
- `entity_ticks.server_tick` moves only on **ack** (`ack_mutate_message`: `if entity_ticks.server_tick.is_older(mutate_info.server_tick) { … = mutate_info.server_tick }`). — `shared/replication/client_ticks.rs:67-100`
- `PriorityMap` entries are removed on despawn and on `WhileVisible` visibility loss. — `server.rs:567-568, 587`
- Unacked mutations are considered lost after `mutations_timeout` (default 10 s; "live at least `mutations_timeout`, and at most `2*mutations_timeout`"). — `server.rs:96-99, 117-123`
- Shatur: "our prioritization is replication-based and it only affects mutations without a strong cap. We just accumulate the priority for each entity and send it when it's >= 1.0. This is similar to how it's done in Unreal Engine's Iris." — https://github.com/cBournhonesque/lightyear/issues/1350 (2025-12-14)
- Replicon 0.45.9 has no `send_rate`, no per-rule period, no per-client tick rate. `ReplicationMode` is only `OnChange` / `Once`. — grep over `bevy_replicon-0.45.9/src`; `shared/replication/rules.rs`

**Lightyear transport**
- `PriorityConfig { bandwidth_quota: governor::Quota, enabled: bool }`. The default is `56000 B/s, enabled: false` ("mostly for testing"). `PriorityConfig::new(bytes_per_second)` enables it with burst = rate, and `with_burst_size` sets the burst. — `lightyear_transport-0.31.0/src/packet/priority_manager.rs:13-52`
- `prioritize`: if disabled, all candidates get priority 0 and are sorted only for packing. If enabled, `effective_priority = candidate.message.priority * channel_priority`, sorted descending, every flush. There is no carried-over accumulation in this code. — `priority_manager.rs:98-136`
- `BandwidthLimiter::consume_packet_quota`: when the quota is exhausted, "stop sending for this tick". — `priority_manager.rs:161-192`
- `ChannelSettings.priority` (default 1.0): "The final priority of a message will be `MessagePriority * ChannelPriority`". `retry_unsent_messages` (default true) controls whether unreliable messages rejected by the limiter stay queued. Reliable messages are always kept. — `lightyear_transport-0.31.0/src/channel/builder.rs:96-128`; the discard happens at `channel/send.rs:446-450`
- Per-message priority API: `Transport::send_with_priority::<C>(bytes, priority)` / `send_mut_with_priority`. The quota is per `Transport` (per link): `Transport::new(priority_config)`. — `builder.rs:239-245, 459-493`
- Replicon channels in lightyear: Updates = `OrderedReliable`, priority **10.0**. Mutations = `UnorderedUnreliable`, priority **1.0**, `retry_unsent_messages: false` ("a later mutation contains fresher component state"). MutationAcks = reliable, 10.0. — `lightyear_replication-0.31.0/src/channels.rs:47-79`
- Replicon messages are handed to the transport with message priority `1.0`. — `lightyear_replication-0.31.0/src/server.rs:220`
- The lightyear maintainer describes its older priority as "done jointly between replication and normal messages (shared bandwidth cap…)". — https://github.com/cBournhonesque/lightyear/issues/1350 (2025-12-14)

### Inferences
- `PriorityMap` gives "send far players less often": for each observer client, set `priority_map[other] = f(distance)` (for example 1.0 near, 0.25 mid, 0.1 far). It throttles only mutations. Spawns, despawns and insertions still go out at once. Its maintenance is ordinary hash inserts on the same events as the AoI update. Because the reset happens on *ack* and not on send, once the threshold is reached it re-sends every tick until the ack comes back. The effective period is about `1/p` ticks with about `RTT/tick` sends per period, not exactly one. At 20 Hz replication and 100 ms RTT, p = 0.1 means about 2 sends per 10 ticks.
- `PriorityMap` reduces bandwidth and serialization, but **not** the iteration in `collect_changes`. The throttled pair is still visited, and `has_pending_replication` even keeps the archetype scanned.
- The lightyear byte quota is a safety cap, not interest management. Under pressure it drops whole replicon mutate messages (all entities of that tick for that client). Replicon then re-sends them later because they are unacked, and the oldest pending state goes out again.

### Gaps
- I did not verify how replicon splits mutations into several messages per tick (`MutationsSplit`) or the MTU behaviour under lightyear. That matters for how much one dropped message loses.

## Q4. Options for "replicate a player only to clients within R chunks"

### Takeaway
The cheapest correct design on these versions is **(c): our own spatial grid (cell = 1 chunk column or N chunks), and on cell crossings only, diff the observer sets and call `ClientVisibility::set` on one manual `register_scope::<Entity>(WhileVisible)` bit (or lightyear's `VisibilityExt`), with hysteresis, plus `PriorityMap` for distance tiers**. Rooms (a) cost O(all entities) per client cell change and O(all clients) per entity cell change through observers, use bitsets that grow with room ids, and the allocator cannot free ids. A distance `VisibilityFilter` (b) cannot work, because filters are immutable and evaluated only on insert. Multi-world (d) only helps disjoint shards, which an open world is not. All options leave the 0.45.9 `collect_changes` cost at roughly (scanned entities × all clients). Only a replicon upgrade (0.45.11 now, the planned visibility rework later) or fewer replicated entities per scanned archetype reduces that.

### Cited Findings
- (a) Rooms per cell: each re-insert of the player's `Rooms` fires replicon `on_insert` → `is_visible` (`FixedBitSet::intersection_count`) for **every client**. Each re-insert of a link's `Rooms` fires `on_client_insert` → `is_visible` for **every entity with `Rooms`**. Plus lightyear's mirroring observers for hierarchies. — `bevy_replicon-0.45.9/src/server/visibility.rs:132-179`; `lightyear_replication-0.31.0/src/visibility/room.rs:159-165, 263-284`
- (a) Room ids are `u16`, never freed, and `allocate()` panics on overflow. — `room.rs:49-94`
- (a) The lightyear docs position rooms as "semi-static", and their only example puts all players in one room. — `room.rs:1-20`; network_visibility example **[main]** (link in Q2)
- (b) A `VisibilityFilter` must be `Component<Mutability = Immutable>` and is evaluated only on insert/remove of the filter or client component. The replicon doc shows a distance filter (`VisibilityPosition(Vec2)` vs `ClientView { position, radius }`) with `ScopeLifetime::AfterFirstVisibility`, but it only re-evaluates when one of those components is re-inserted (O(clients) or O(entities) per re-insert). — `shared/replication/visibility.rs` (LIFETIME doc example); `server/visibility.rs:93-237`
- (c) Replicon's own docs recommend `ClientVisibility::set` with a `register_scope` bit for range-based visibility, precisely to avoid filter re-evaluation over all entities. — `client_visibility.rs:53-151`. Lightyear's example does the same with `VisibilityExt`, recomputed only on `Position` change. — network_visibility example **[main]**
- (c) Both replicon #793 and #799 report exactly this setup at 300 and 1000 clients. The pass cost is the bottleneck, not the `set` calls. — https://github.com/simgine/bevy_replicon/issues/793 ; https://github.com/simgine/bevy_replicon/issues/799
- (d) Shatur: "If you have world partitions, you probably need multi-world setup anyway since all queries in the game will have this problem". A user who moved each game world into its own `SubApp`/`World` found that the lightyear integration "expects the Replicon state and Lightyear connection/transport entities to live in the same world", so replicated entities from all worlds still had to live in the main app. Shared connections across worlds would be needed and are not implemented. — https://github.com/cBournhonesque/lightyear/issues/1350 (Shatur 2026-08-25, tidely 2026-08-28/31)
- Replicon's maintainer rejected an entity → candidate-clients traversal in the current loop ("This will be slower because we don't iterate over entities, we iterate over archetypes"), but later accepted a visibility rework with per-entity granted client lists (#799, in progress). — https://github.com/cBournhonesque/lightyear/issues/1350 (2026-08-25); https://github.com/simgine/bevy_replicon/issues/799 (2026-11-24 → 2026-12-08)

### Inferences
**Cost model per option** (P = players and clients, E = replicated entities, k = entities per observer within R, c = cells crossed per tick)

| Option | Per cell crossing (entity side) | Per cell crossing (observer side) | Per replication tick | Memory | Pitfalls |
|---|---|---|---|---|---|
| (a) Rooms per cell | O(P) `is_visible` (bitset AND over up to maxRoomId/64 words) | O(E) `is_visible` | collect_changes O(scanned E × P) | hidden pairs ≈ P × (E − k), plus a bitset per entity and per link sized to the highest room id | id pool management; observer cost on every crossing; a link in (2R+1)² rooms makes the bitsets dense; own player must stay in a shared room |
| (b) Distance `VisibilityFilter` | O(P) on re-insert | O(E) on re-insert | same | same | must re-insert immutable components to re-evaluate; on its own it is not continuous |
| (c) Own grid + `ClientVisibility::set` | O(observers whose interest set changed) hash ops | O(entities entering/leaving the window) hash ops | same | same hidden-pair map, *but* the map default is "visible": every (client, entity) pair must be explicitly hidden at spawn/join, an O(P) or O(E) backfill | default-visible means a newly spawned entity leaks to everyone until hidden in the same tick, so hide in the spawn observer/command; hysteresis; never hide the own player |
| (d) Several replicon worlds | — | — | scales per shard | per shard | not supported by lightyear 0.31 with shared connections; an open world has no disjoint shards |

- Choose (c). Keep a server-side `HashMap<CellPos, SmallVec<Entity>>` (game_sim/game_server spatial index, which we need anyway for ADR 0029-style AoI). When a player crosses a cell boundary, compute the entered and left cells of its interest window: O(window edge) cells, not the full window. For each other player in entered cells call `set(.., true)` both ways. For left cells (beyond the hysteresis radius) call `set(.., false)`. This costs O(players near the moving edge) per crossing, independent of P.
- Hysteresis: gain at Chebyshev distance ≤ R cells, lose at > R + 1 (or a 1-chunk margin). This avoids despawn/spawn thrash for players walking along a border. Each thrash costs a reliable despawn and a full-snapshot spawn in the Updates channel (priority 10) plus an interpolation restart.
- Distance tiers: on the same crossing events, set `PriorityMap` for the observer: 1.0 within R/2, lower beyond. This is what gives "far players less often", within the limits noted in Q3.
- Whatever option we pick, the replication-pass cost at 1000 players is set by replicon's loop. Plan for `cargo update -p bevy_replicon` to 0.45.11 (semver-compatible) and measure with the LT bots, then track the #799 rework. At 100 players the #799 numbers suggest well under 1 ms per replication tick.

### Gaps
- I found no lightyear or replicon example of per-cell rooms or a grid-based AoI at scale. The only public numbers (#793, #799) use manual `ClientVisibility::set`.
- I could not confirm whether the replicon visibility rework (#799) will keep the `ClientVisibility::set` API, so (c) may need porting.

## Q5. Can the update rate be lowered per distance with these versions?

### Takeaway
Yes, but only through replicon's per-(client, entity) `PriorityMap` (or the per-entity `ReplicatePriority`). Neither replicon 0.45.9 nor lightyear 0.31 has a per-rule send period, a per-client replication rate, or carried-over priority accumulation in the transport. Lightyear's replication interval is one global timer.

### Cited Findings
- Per-client per-entity mutation throttling: `PriorityMap` → `ReplicatePriority` → 1.0, with send when `p × (server_tick − last_acked_tick) ≥ 1`. It is bypassed on insertion or removal. — `bevy_replicon-0.45.9/src/server.rs:921-945, 1352-1401`
- No `send_rate` / period in replicon rules: `ReplicationMode::{OnChange, Once}` only. — `bevy_replicon-0.45.9/src/shared/replication/rules.rs`
- Lightyear: the replication tick advances on a single `ReplicationMetadata` timer shared by all senders, and `SenderMetadata.send_interval` is advertised once to each receiver for interpolation timing. — `lightyear_replication-0.31.0/src/send.rs:570-620`; `metadata.rs` (`ReplicationMetadata`, `send_sender_metadata`)
- Lightyear transport priority is a per-flush sort with an optional byte cap (disabled by default). Replicon messages enter at message priority 1.0 on channels with priority 10 (Updates) and 1 (Mutations). — `lightyear_transport-0.31.0/src/packet/priority_manager.rs:13-136`; `lightyear_replication-0.31.0/src/channels.rs:47-79`; `lightyear_replication-0.31.0/src/server.rs:220`

### Inferences
- A far player throttled at p = 0.25 is sent about every 4 replication ticks (plus RTT-driven repeats). The client's interpolation buffer must tolerate gaps of that length for those entities. Lightyear interpolates using the advertised global `send_interval`, so throttled entities will hit the interpolation buffer's extrapolation or hold path. Check this before choosing low priorities for visible players.
- Lowering the global replication interval (lightyear `ReplicationMetadata`) is the only lever that cuts `collect_changes` *calls*. It trades latency for every entity.

### Gaps
- I did not verify how lightyear 0.31's interpolation handles per-entity update gaps longer than `send_interval` (lightyear_interpolation was not read). That needs checking before relying on aggressive priorities.
