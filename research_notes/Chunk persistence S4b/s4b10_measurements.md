# S4b-10 measurements (2026-12-11)

Owner's desktop (Windows 11, SSD), release builds at low priority, the machine in use
(numbers are noisy: one run each unless noted). Commands:

- `cargo bench -p game_persistence --bench chunk_commits` (new in S4b-10);
- `cargo bench -p game_persistence --bench chunk_loads` (S4b-5, plus the S4b-10 phase "while
  writing");
- `cargo nextest run -p game_server --release --run-ignored only --no-capture fill_radius_32`
  (S4b-5e, now with the world database's writer plugged in and update times reported).

## Real chunk sizes

A prefilled radius-34 world (`worlds/bench-321`, `prefill_world`, real generator): 47,125
chunks, 4.6 MB file (about 1 MiB per 10,000 chunks). Compressed blob sizes: 87.6 % uniform (4
bytes), 3.5 % 64 to 256 bytes, 8.2 % 256 to 1,024, 0.7 % 1 to 4 KiB, none above 1,686 bytes;
mean of the non-uniform ones 436 bytes. The benches' "realistic" chunk (224 bytes) is a typical
surface chunk; the worst case below (16 KiB of random block kinds) is far beyond any generated
chunk.

## Tick commit time (`chunk_commits`)

300 ticks per run, each with 8 journal rows and N checkpoints (keys going round 10,000, new rows
then upserts), committed one after the other (`call_blocking`: the writer's round trip).

| synchronous | per tick | blob | p50 | p95 | p99 | max | checkpoints/s | shutdown |
|---|---|---|---|---|---|---|---|---|
| NORMAL | 1 | 224 B | 0.44 ms | 0.62 ms | 0.79 ms | 1.06 ms | 2,194 | 20 ms |
| NORMAL | 16 | 224 B | 1.41 ms | 3.95 ms | 14.4 ms | 21.3 ms | 8,406 | 19 ms |
| NORMAL | 64 | 224 B | 4.40 ms | 18.1 ms | 21.7 ms | 25.3 ms | 11,306 | 21 ms |
| FULL | 1 | 224 B | 3.06 ms | 3.73 ms | 5.39 ms | 6.82 ms | 315 | 20 ms |
| FULL | 16 | 224 B | 4.43 ms | 6.91 ms | 13.3 ms | 15.2 ms | 3,323 | 21 ms |
| FULL | 64 | 224 B | 8.45 ms | 19.6 ms | 21.9 ms | 41.4 ms | 6,717 | 24 ms |
| NORMAL | 16 | 16,430 B | 2.37 ms | 37.4 ms | 40.6 ms | 44.4 ms | 2,729 | 11 ms |
| NORMAL | 64 | 16,430 B | 9.60 ms | 47.4 ms | 58.4 ms | 80.1 ms | 3,669 | 47 ms |
| FULL | 16 | 16,430 B | 6.05 ms | 32.1 ms | 37.5 ms | 46.7 ms | 1,808 | 15 ms |
| FULL | 64 | 16,430 B | 13.6 ms | 45.3 ms | 51.5 ms | 105 ms | 3,167 | 47 ms |

An earlier run with the machine busier gave p99 up to 150 ms in the heavy rows: the tails move
with the load, the medians and throughputs much less.

Reading:

- **`chunk_checkpoints_per_tick` = 64 stays.** At most 64 × 30 = 1,920 checkpoints/s are asked
  for, and only while the scheduler has that much to do. The writer sustains 11,300/s with
  typical chunks under NORMAL (×5.9), 6,700/s under FULL (×3.5), and 3,200 to 3,700/s even with
  16 KiB random chunks (×1.6 to ×1.9).
- **Tails above a tick (33 ms) do not reach the tick.** They are SQLite's WAL checkpoints (the
  WAL copied into the main file) inside some commits. The tick never waits for the writer
  (`try_send`); a slow commit only delays later replies, and while more than one commit is
  unanswered the scheduler adds nothing optional (S4b-6a back-pressure), so the journal edits
  wait for always goes first.
- **`shutdown_close_reserve_ms` = 500 stays**: the writer's shutdown (`wal_checkpoint(TRUNCATE)`,
  `optimize`) took 11 to 47 ms.
- **File size**: about 1 MiB per 10,000 real chunks; the benches' 2.7 to 4.2 MiB per 10,000
  include the journal and the pages freed by upserts.

## Loads while the writer commits (`chunk_loads`, "while writing")

2 readers, one load at a time, 2,000 loads, while another thread commits 64 checkpoints of
224 bytes every 33 ms (31 ticks committed meanwhile):

| | p50 | p95 | p99 | max |
|---|---|---|---|---|
| hit, idle writer | 165 µs | 192 µs | 265 µs | 440 µs |
| hit, writer committing | 170 µs | 213 µs | 296 µs | 664 µs |
| miss, idle writer | 154 µs | 176 µs | 208 µs | 344 µs |
| miss, writer committing | 156 µs | 183 µs | 236 µs | 644 µs |

WAL readers are not blocked by the writer: the explored saves cost loads a few µs at the tail.
No reader-side batching is needed (`reports/Chunk loads and server shutdown.md` decision 3 keeps
its provisional batch size of 1).

## Server update time during a radius-32 fill (`fill_radius_32`)

One stream at radius 32, half-height 4 (28,881 chunks), real generator, paced at 30 Hz, the
world database's writer plugged in (so a new world's explored chunks get their first saves):

| world | ticks | update p50 | p95 | p99 | max | mean |
|---|---|---|---|---|---|---|
| no database | 453 | 0.492 ms | 0.609 ms | 0.756 ms | 0.924 ms | 0.499 ms |
| new (first saves) | 453 | 0.667 ms | 0.769 ms | 0.870 ms | 1.037 ms | 0.669 ms |
| saved | 453 | 0.539 ms | 0.669 ms | 0.746 ms | 0.775 ms | 0.551 ms |

- Every explored chunk had its first save by the end of the fill: the scheduler's 64 a tick
  keeps pace with the 64 acquires a tick.
- The first saves cost 0.17 ms a tick on a new world (building 64 checkpoints from the cached
  messages); a saved world costs 0.05 ms more than no database (integrating loaded chunks and
  their bookkeeping, `ChunkSaves::mark_on_disk`). That is the "+14 %" of acceptance C
  (`research_notes/Chunk existence index/acceptance_c.md`, 0.04 ms), explained and negligible:
  the worst update is 1 ms of a 33 ms tick.

## Not measured

A cold cache and an HDD (no HDD on this machine); a WAL grown past its auto-checkpoint (the
writer never lets it); FULL on a laptop disk. `fly-bench`'s wait-for-fill option is not needed
any more: the headless fill above answers the server-side question.
