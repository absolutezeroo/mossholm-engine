# Acceptance C of S4b-5: fly-bench runs (2026-12-11)

Owner's machine (Intel i7-10700, 8 cores; RTX 3060 Ti; Windows 11), nothing else heavy running,
window focused. Builds: `cargo build -p game --profile profiling --features debug_remote`.

- **Baseline**: commit `4a157bd` (before S4b-5b), built in a separate worktree. It still had the
  grass decoration (removed in `b722a57`), so its runs use a client settings file with the
  grass off (`VOXEL_CLIENT_CONFIG`, `grass: (enabled: false)`), to compare like with like.
- **S4b-5**: commit `4434db2`.
- Both client settings files pin `view_distance: 32`.
- Saved worlds: `cargo run -p game_server --release --example prefill_world -- --seed N` for
  N = 321, 322, 323: 47,125 chunks each (radius 34, half-height 6), 11.7 s, 4.5 MB per world.
- Runs alternated: base 301, new 311, saved 321, then 302/312/322, then 303/313/323, each
  `cargo xtask fly-bench <exe> --seed N --label L` (60 s flight north).

The fill is read from each run's whole-run telemetry (it starts at the connection, tick 17):
the time until the server holds 20,000 and 28,000 chunks (the radius-32 cylinder is 28,881).
`fly-bench` declares the game ready when the first mesh queue empties, about 450 chunks in, so
the flight starts during the fill.

## Results

| Run | 20k at | 28k at | server update mean / p99 | slow ticks | generated / read (end of run) |
|---|---|---|---|---|---|
| base 301 | 9.56 s | 13.77 s | 0.268 / 0.79 ms | 0 | |
| base 302 | 10.01 s | 14.24 s | 0.258 / 0.75 ms | 0 | |
| base 303 | 10.03 s | 14.25 s | 0.273 / 0.70 ms | 0 | |
| new 311 | 10.24 s | 14.47 s | 0.289 / 0.79 ms | 0 | 49,999 / 0 |
| new 312 | 9.94 s | 14.15 s | 0.276 / 0.72 ms | 0 | 52,051 / 0 |
| new 313 | 10.07 s | 14.26 s | 0.284 / 0.77 ms | 0 | 53,475 / 0 |
| saved 321 | 10.34 s | 14.55 s | 0.306 / 0.80 ms | 0 | 21,759 / 29,160 |
| saved 322 | 9.79 s | 14.03 s | 0.298 / 0.79 ms | 0 | 22,310 / 28,627 |
| saved 323 | 10.04 s | 14.27 s | 0.316 / 0.78 ms | 0 | 40,104 / 19,291 |

Medians of the 28k fill: base 14.24 s, new 14.26 s, saved 14.27 s. Every S4b-5 run: no load
failure, no quarantine, 100 % of acquires integrated in the next update; lookups by wait
(under 1 ms, 1-5, 5-33, 33+) e.g. new 311 `[8925, 40560, 514, 0]`, saved 321
`[8908, 41617, 394, 0]`.

Flight frame times (`cargo xtask fly-bench --compare`):

| Run | mean | p50 | p95 | p99 | worst |
|---|---|---|---|---|---|
| base 301 / 302 / 303 | 5.88 / 6.11 / 5.89 | 5.87 / 5.88 / 5.86 | 6.42 / 6.52 / 6.45 | 7.09 / 16.64 / 7.24 | 10.65 / 26.29 / 12.98 |
| new 311 / 312 / 313 | 5.96 / 6.00 / 5.91 | 5.88 / 5.87 / 5.87 | 7.03 / 6.55 / 6.66 | 7.88 / 8.81 / 7.41 | 10.19 / 27.86 / 11.35 |
| saved 321 / 322 / 323 | 5.92 / 5.94 / 5.90 | 5.87 / 5.88 / 5.88 | 6.67 / 6.84 / 6.52 | 7.63 / 7.73 / 7.35 | 10.32 / 10.90 / 11.42 |

No frame over 33 ms in any run.

## Against the criteria

- **C2, new world ≤ baseline + 3 %**: 14.26 s against 14.24 s, +0.1 %. **Passes**: the
  lookups cost the fill nothing, as the headless B2 showed.
- **C3, saved world ≤ baseline**: 14.27 s against 14.24 s (+0.2 %, inside the baseline's own
  spread of 13.77 to 14.25 s). Equal, not faster, because the fill is capped by
  `generation_tasks_per_tick` for hits and misses alike (decision 3; the same 453 updates in
  the headless B1 to B3).
- **C3, no generation during the fill**: **not met, by the protocol**: at 28k chunks the
  saved runs had generated 1,422, 1,925 and 10,017 chunks (read 26,546, 25,979, 17,887). The
  flight starts during the fill and climbs 20 to 46 blocks (one to two chunk layers above the
  prefilled half-height) and moves north, so its front and top edges leave the prefilled
  cylinder; run 323 flew at 38 blocks/s instead of 21.7. To measure it, `fly-bench` should wait
  for the full fill before flying (a `fill_ms` and a wait option, the report's open point), or
  the prefill should cover the flight path.
- **Frame times, decision 7** (median p95 and p99 within the baseline's min-max, or at most
  +5 % of its median when that range is narrower): p95 new 6.66 and saved 6.67 against 6.45
  (+3.3 %, under +5 %): passes. p99 new 7.88 and saved 7.63 against 7.24: inside the
  baseline's range (7.09 to 16.64, widened by one spike), so it passes, but it is +9 % and +5 %
  of the baseline median: to watch.
- **Server update phase within +10 % of the baseline's mean** (baseline 0.268 ms): new
  0.284 ms (+6 %) passes; saved 0.306 ms (+14 %) **does not**, by 0.04 ms a tick (0.1 % of the
  33 ms tick). Likely the per-chunk bookkeeping of loaded chunks (`ChunkSaves::mark_on_disk`
  and the B-trees of on-disk chunks, journal rows, tens of thousands of entries); to profile
  in S4b-10 before calling it explained.
- `slow_ticks`, `chunk_loads_failed` and `chunks_quarantined` stayed at 0 in every run.
