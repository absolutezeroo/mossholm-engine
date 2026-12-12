# LT-1: the runner at rest and the cost of the tick histograms

Measured on 2026-12-12 on the owner's development machine (Windows 11), release build, with
`cargo nextest run -p game_server --release --run-ignored only --no-capture idle_runner_pace_and_recording_cost`
(`crates/game_server/src/metrics/tests.rs`): `shutdown::run` driving an app with
`MinimalPlugins` and the metrics plugin only (no network, no world), 300 ticks (about ten
seconds), other programs open as usual. One run: a first look, not a noise floor (LT-8 does
A/A runs).

| Phase | Samples | p50 | p99 | p99.9 / max |
|---|---|---|---|---|
| total (work) | 301 | 253 µs | 333 µs | 527 µs |
| receive | 301 | 84 µs | 150 µs | 192 µs |
| simulation | 301 | 70 µs | 120 µs | 141 µs |
| update | 301 | 30 µs | 53 µs | 93 µs |
| send | 301 | 62 µs | 86 µs | 205 µs |
| replication | 301 | 4 µs | 11 µs | 12 µs |
| period | 300 | 33.663 ms | 34.079 ms | 34.431 ms |
| lateness | 300 | 320 µs | 724 µs | 1.07 ms |

Recording one tick in the eight histograms: **53 ns** (one million records of the same tick,
`black_box`ed), about 0.0002 % of a 33.3 ms tick. The histograms are not a measurable cost.

## What it says

- **The sleep is precise on this machine.** Lateness stays under about 1 ms, so the runner's
  `std::thread::sleep` is not stuck on Windows' default 15.6 ms timer (an open question of
  `reports/Server load testing with bots.md`): Rust's standard library uses a high-resolution
  waitable timer for `sleep` on Windows (not re-verified in its sources here; the numbers are
  what matter).
- **The runner drifts by about 0.3 ms per tick.** It sleeps `TICK_DURATION` minus the time since
  the tick started, so each period is the tick plus the sleep's overshoot: the median period is
  33.663 ms, not 33.333 ms, about 29.7 server updates per second. The simulation does not lose
  time: lightyear's fixed loop accumulates real time and runs a second fixed step about once
  every hundred updates (expected from the numbers, not counted here). Lateness at rest is
  therefore never zero: about 0.3 ms is the runner's own floor, and load-test verdicts on
  lateness must be read above it.
- **A possible later change, not part of LT-1:** a runner that aims at absolute deadlines
  (`next = previous deadline + TICK_DURATION`, resynchronised after a long stall) would remove
  the drift and the periodic double step. It changes the server's loop, so it waits for the
  load test's results and its own review.
- **Replication at rest is about 4 µs**: with no clients, Replicon's send set has nothing to
  collect. The number only becomes meaningful with bots (LT-8).
