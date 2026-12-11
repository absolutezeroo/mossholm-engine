# Bench results: chunk load path (measured 2026-12-11)

Bench: `cargo bench -p game_persistence --bench chunk_loads` (`crates/game_persistence/benches/chunk_loads.rs`), release (bench profile), on the owner's Windows 11 machine, SSD, the world file in the system temp folder. Fixture: 10,000 checkpoints of a realistic paletted chunk (224 bytes, zstd level 1) committed in ticks of 64 (`Request::CommitTick`), filled in 0.86 s. Each load goes through the public API (`ChunkLoads::try_load`, then spin on `try_recv`): one deferred read transaction (BEGIN, the blob SELECT, the journal SELECT, COMMIT) on a reader task's dedicated sqlx 0.9.1 connection. Page cache warmed by one pass of hits first. Tag: primary (measured in this repo).

| Readers | Hit, one at a time (p50 / p95 / p99 / max) | Miss, one at a time (p50 / p95 / p99 / max) | Hits, 64 in flight | Misses, 64 in flight |
|---|---|---|---|---|
| 1 | 115.0 / 157.8 / 198.4 / 531.1 µs | 103.3 / 142.6 / 167.6 / 2,496.3 µs | 8,217 loads/s | 7,896 loads/s |
| 2 | 138.4 / 171.0 / 218.8 / 451.8 µs | 131.3 / 169.4 / 257.2 / 1,323.8 µs | 11,689 loads/s | 15,065 loads/s |
| 4 | 136.3 / 171.4 / 224.5 / 373.9 µs | 129.9 / 163.3 / 217.2 / 404.7 µs | 25,825 loads/s | 27,478 loads/s |

Observations (inference from the table):

- A miss costs about as much as a hit (~0.1 ms): the cost is the thread hops and the transaction, not the B-tree descent.
- Throughput scales with readers (8 k, ~13 k, ~27 k loads/s), far above the ~1,920 chunks/s that bound the radius-32 fill (generation cap of 64 tasks per tick at 30 Hz).
- The latency that matters in the server is the once-per-tick drain (up to 33 ms), about 300 times the measured round trip.
- Not measured here: a cold cache, a hard disk, loads while the writer commits, batched keys (`json_each`), the server's real fill (fly-bench).
