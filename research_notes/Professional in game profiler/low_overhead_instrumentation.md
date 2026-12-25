# Low-overhead, runtime-switched instrumentation in safe Rust

Research date: 2026-12-25. Method: crate sources were downloaded from crates.io and read directly; web pages were fetched the same day. "Source" links to docs.rs point at the exact version read. Nothing was compiled or measured for these notes: every number is somebody else's measurement, with its conditions, or arithmetic that is labelled as such in *Inferences*.

Versions read (crates.io release date): puffin 0.20.0 (2026-03-18), fastrace 0.7.19 (2026-07-31), fastant 0.1.11 (2025-11-25), minstant 0.1.7 (2024-02-24), quanta 0.13.0 (2026-09-27), tracing-chrome 0.7.2 (2024-03-15), tracy-client 0.19.1 (2026-11-27), perfetto-sdk 1.3.0 (2026-12-21), tracing-perfetto-sdk 1.0.0 (2026-05-13), tokio-metrics 0.5.2 (2026-08-28), hdrhistogram 7.6.0 (2026-07-18), histogram 1.6.5 (2026-11-03), metrics-util 0.20.4, thread_local 1.1.10 (2026-07-10), async-executor 1.14.1 (2026-11-02), async-task 4.8.0, bevy_tasks / bevy_app 0.20.1.

## Clock: what does a timestamp cost, and is it safe and consistent?

### Takeaway
Use `std::time::Instant`: safe, no dependency, consistent across cores, and reported at roughly 20-30 ns per read on x86-64 desktops. TSC crates save perhaps 10-20 ns per read on Linux, contain `unsafe`, and have weaker guarantees; on Windows fastant and minstant simply fall back to `std`. A scope needs two reads, so the clock is most of the cost of an enabled scope.

### Cited Findings

**What `Instant` calls**
- `Instant::now()` uses `clock_gettime(CLOCK_MONOTONIC)` on Unix and `QueryPerformanceCounter` (QPC) on Windows; the docs warn that these calls may change — [std Instant](https://doc.rust-lang.org/std/time/struct.Instant.html)
- `Instant` never goes backwards on tier 1 platforms, barring hardware, VM or OS bugs. `duration_since`, `elapsed` and subtraction saturate to zero, and future Rust versions may reintroduce panics; `checked_duration_since` detects the case — [std Instant](https://doc.rust-lang.org/std/time/struct.Instant.html)
- On Windows, std (toolchain 1.100 source) converts each QPC reading to nanoseconds inside `now()` and treats two instants less than one QPC tick apart in the wrong order as equal — [std source, sys/time/windows.rs](https://github.com/rust-lang/rust/blob/master/library/std/src/sys/time/windows.rs) (read from the local 1.100 toolchain; the link is to the current master)

**Measured costs**

| Clock | Cost per read | Conditions | Source |
|---|---|---|---|
| `std::time::Instant::now` | 26.9 ns | Xeon E5-2630 v4 2.2 GHz, CentOS 7, criterion; old (published in the minstant README) | [minstant 0.1.7](https://docs.rs/crate/minstant/0.1.7/source/README.md) |
| `minstant::Instant::now` | 10.5 ns | same run | same |
| `quanta` | 31.6 ns (slower than std) | same run, older quanta | same |
| `std::time::Instant::now` | 21.6 ns | Windows 11 Pro build 26200, crate author's bench | [clock-lib 1.0.0](https://docs.rs/crate/clock-lib/1.0.0/source/docs/PERFORMANCE.md) |
| `Instant::elapsed` | 23.2 ns | same run | same |
| QPC / RDTSC | 13 ns / 6.4 ns | i7-6700K, Windows 10 22H2, C++ (article of June 2024) | [Habr](https://habr.com/en/articles/818965) |
| `CLOCK_MONOTONIC_RAW` | about 22 ns | i7-6700K, Ubuntu 22.04, C++ | same |
| QPC over TSC / RDTSC | 30 ns / 30 ns "typical access time" | Microsoft's generic table, 3 GHz CPU | [Microsoft, 2025-12-13 revision](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps) |
| tsc clocksource (Java `currentTimeMillis`) | about 33 ns (3.37 s for 100 M calls) | EC2 Xen guest, Ubuntu | [Gregg 2021](https://www.brendangregg.com/blog/2021-09-26/the-speed-of-time.html) |
| xen clocksource (no vDSO) | about 680 ns (68.3 s for 100 M calls) | same guest | same |

- quanta's own README only claims to be "on par" with std, "if not better" — [quanta 0.13.0](https://docs.rs/crate/quanta/0.13.0/source/README.md)

**The slow case: no TSC**
- When Windows cannot use the TSC, QPC needs a system call and is "frequently in the vicinity of 0.8 - 1.0 microseconds". With the TSC there is no kernel transition — [Microsoft](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps)
- On Linux the active source is readable at `/sys/devices/system/clocksource/clocksource0/current_clocksource`; fastant reads this same file to decide whether the TSC can be trusted — [fastant tsc_now.rs](https://docs.rs/crate/fastant/0.1.11/source/src/tsc_now.rs)

**Resolution**
- The QPC frequency is fixed at 10 MHz "always in some newer versions of Windows", that is one tick = 100 ns — [Microsoft](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps)
- Precision = max(resolution, access time) — same source.

**Consistency across cores**
- QPC results are consistent across processors; readings from *different threads* within ±1 tick have ambiguous order. Microsoft "strongly discourage[s]" direct RDTSC/RDTSCP — [Microsoft](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps)
- quanta's listed caveats: hotplug behaviour undefined, raw values "may time warp", TSC readings may drift from the reference clock; calibration blocks for up to 200 ms, usually 10-20 ms — [quanta 0.13.0 lib.rs](https://docs.rs/crate/quanta/0.13.0/source/src/lib.rs)
- `CLOCK_MONOTONIC` is subject to frequency adjustments, `CLOCK_MONOTONIC_RAW` is not — [clock_gettime(2)](https://man7.org/linux/man-pages/man2/clock_gettime.2.html)

**Suspend: Linux and Windows differ**
- Linux `CLOCK_MONOTONIC` "does not count time that the system is suspended" — [clock_gettime(2)](https://man7.org/linux/man-pages/man2/clock_gettime.2.html)
- QPC *includes* time in standby, hibernate or connected standby — [Microsoft](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps)
- std leaves suspend behaviour unspecified — [std Instant](https://doc.rust-lang.org/std/time/struct.Instant.html)

**Safety and platform reach of the TSC crates**
- fastant uses `unsafe` (`UnsafeCell` statics, `_rdtsc`) and a constructor run *before* `main` that spins at least 20 ms to calibrate (loops of more than 10 ms until two agree within 0.001 %). minstant is its origin — [fastant tsc_now.rs](https://docs.rs/crate/fastant/0.1.11/source/src/tsc_now.rs)
- fastant and minstant use the TSC only on Linux x86/x86_64 and fall back to `std::time` elsewhere — [fastant README](https://docs.rs/crate/fastant/0.1.11/source/README.md), [minstant README](https://docs.rs/crate/minstant/0.1.7/source/README.md)
- `quanta::Clock` can be mocked, and offers a cached "recent" time updated by an upkeep thread, "4-10x faster" than `now` — [quanta 0.13.0 lib.rs](https://docs.rs/crate/quanta/0.13.0/source/src/lib.rs)

**Injecting the clock (for crates that may not read it)**
- puffin takes its clock as a plain function pointer, `type NsSource = fn() -> i64`, replaceable per thread with `ThreadProfiler::initialize(now_ns, reporter)`; its default is `Instant` relative to a process-wide `LazyLock` start — [puffin lib.rs](https://docs.rs/crate/puffin/0.20.0/source/src/lib.rs), [thread_profiler.rs](https://docs.rs/crate/puffin/0.20.0/source/src/thread_profiler.rs)

### Inferences
- `forbid(unsafe_code)` applies to our crate's own code, not to dependencies, so a TSC crate is *legal*. It is not *worth it*: at best about 15 ns saved per read, only on Linux, for a pre-`main` constructor and a second time base.
- Store time as `u64` nanoseconds since one process-wide `Instant` (puffin's approach). 8 bytes, comparable between threads, subtractable, and wraps after about 584 years.
- On Windows any single scope shorter than about 100 ns reads 0 or 100 ns. Only the mean over many calls means something there.
- A scope open during a suspend becomes hours long on Windows and not on Linux. Cap or flag implausible durations before they reach a maximum or a histogram.
- Log the clocksource (Linux) or a start-up calibration ("median cost of 1000 `Instant::now()`") in every capture header. A machine on HPET would silently make instrumentation 20-40 times dearer.
- For the pure crates: do not give them a clock. Either (a) time them from the caller, or (b) let them accept a generic observer (`trait Probe { fn enter(&mut self, phase: Phase); }` with a no-op implementation) that a clock-owning crate implements. (b) keeps them deterministic and monomorphises to nothing.
- One clock read can serve two purposes: the end of phase N is the start of phase N+1. A "lap" API for sequential phases needs N+1 reads instead of 2N.

### Gaps
- No trustworthy published figure for `Instant::now()` on a 2024+ kernel and CPU with a current toolchain was found; the Linux figures are old or in C++/Java. Measure on the target machines.
- The machine used for this research reports `tsc` as its clocksource, with `constant_tsc` and `nonstop_tsc`; the cost there was not measured (no builds allowed).

## Recording: how do existing tools buffer events, and what does it cost?

### Takeaway
All the fast tools write to a per-thread buffer and hand over batches; none takes a global lock per event. In safe Rust, a thread-local handle to an `Arc<Mutex<buffer>>` that a global registry also holds is the simplest sound design: the uncontended lock costs a few nanoseconds, less than one clock read, and it solves thread exit and idle threads by construction.

### Cited Findings

**Cost per event or scope**

| Tool | Figure | Conditions | Source |
|---|---|---|---|
| puffin, on | "around 54 ns" per scope | MacBook Pro M1 Max | [puffin lib.rs](https://docs.rs/crate/puffin/0.20.0/source/src/lib.rs) |
| puffin, on | "around 50-200 ns" | README, no machine given | [README](https://docs.rs/crate/puffin/0.20.0/source/README.md) |
| Tracy (C++) | 2.25 ns per zone (begin + end) | 37.7 ms of extra wall time over 16,777,216 zones, **on 12 parallel threads** | [Tracy manual, "Performance impact"](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex) |
| Tracy | 15 ns per zone | author's FAQ, v0.4 era (seen in a search excerpt only) | [FAQ mirror](https://gitmirror.hak8or.com/general/tracy/raw/tag/v0.4/FAQ.md) |
| fastrace | 27.8 µs for a 1000-span trace, 3.4 µs for 100 spans | project's own benchmark; CPU of this table not stated | [fastrace README](https://github.com/fast/fastrace/blob/main/README.md) |
| tokio `tracing` | 29x to 124x slower than fastrace for the same trace, by CPU | same project's benchmark, so a competitor's figure | same |

**Mechanisms**
- **puffin**: a `thread_local! RefCell<ThreadProfiler>` holds a growing byte stream; begin writes the scope, end patches its size. When depth returns to 0 the thread locks the *global* profiler and appends its stream, allocating the thread name (`to_owned`) each time — [thread_profiler.rs](https://docs.rs/crate/puffin/0.20.0/source/src/thread_profiler.rs), [global_profiler.rs](https://docs.rs/crate/puffin/0.20.0/source/src/global_profiler.rs)
- puffin reads the clock *last* in begin and *first* in end, "such that it doesn't include serialization" — [puffin data.rs](https://docs.rs/crate/puffin/0.20.0/source/src/data.rs)
- **tracing-chrome**: each enter and each exit builds a `Callsite` with two owned `String`s and sends it on an unbounded `std::sync::mpsc` channel to a writer thread that serialises JSON. Nothing bounds the queue — [tracing-chrome lib.rs](https://docs.rs/crate/tracing-chrome/0.7.2/source/src/lib.rs)
- **fastrace**: spans go into a thread-local queue of at most 10,240 spans (when full, `start_span` returns `None`: the *newest* span is dropped), then as batches through a per-thread `rtrb` SPSC ring of 10,240 commands to a collector thread, which is woken early when less than half the ring is free. If the ring is full, the sender keeps an unbounded `VecDeque` — [local_span_stack.rs](https://docs.rs/crate/fastrace/0.7.19/source/src/local/local_span_stack.rs), [span_queue.rs](https://docs.rs/crate/fastrace/0.7.19/source/src/local/span_queue.rs), [spsc.rs](https://docs.rs/crate/fastrace/0.7.19/source/src/util/spsc.rs), [command_bus.rs](https://docs.rs/crate/fastrace/0.7.19/source/src/util/command_bus.rs)
- **Tracy**: a per-thread queue of 32-byte items in blocks of 128; the zone-begin assembly is a TLS lookup, a bounds check, `rdtsc`, and stores of the time and a pointer to a *static* source location — [Tracy manual](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex)
- By default Tracy stores events in memory until a server connects; this can reach "a couple of gigabytes" and is never released to the OS. `TRACY_ON_DEMAND` avoids it at an extra cost per event — same manual, "On-demand profiling"
- **Perfetto**: one shared memory buffer per producer process (256 KB by default), one `TraceWriter` per thread, order guaranteed within a writer only; chunks are "single-writer single-thread lock-free arenas" — [Buffers](https://perfetto.dev/docs/concepts/buffers), [API and ABI](https://perfetto.dev/docs/design-docs/api-and-abi)
- An official Rust SDK for Perfetto now exists (perfetto-sdk 1.3.0) and wraps the C library by FFI — [perfetto-sdk README](https://docs.rs/crate/perfetto-sdk/1.3.0/source/README.md)
- **hdrhistogram's `Recorder`**: per-thread histograms merged at a "phase shift"; an idle recorder blocks the reader until a timeout unless it calls `idle()` — [hdrhistogram sync](https://docs.rs/crate/hdrhistogram/7.6.0/source/src/sync/mod.rs)

**Primitive costs**
- Uncontended lock + unlock, one thread: `std::sync::Mutex` 3.40 ns, `parking_lot::Mutex` 3.78 ns, no lock 0.62 ns (criterion, machine not stated, December 2024; the author says to take it "with an absolutely massive grain of salt") — [users.rust-lang.org](https://users.rust-lang.org/t/mutex-overhead-in-realtime-context/122550)
- The std futex mutex takes a free lock with one compare-exchange; the contended path is marked cold — [std source](https://doc.rust-lang.org/src/std/sys/sync/mutex/futex.rs.html)
- Contention and false sharing: loads of an atomic took about 300 ms when other threads only read, about 3 s on the same older x86-64 machine when another thread wrote it (350 → 500 ms on an M1, 250 → 650 ms on a recent AMD). Writes to *neighbouring* atomics on the same cache line had a similar effect; `#[repr(align(64))]` removed it — [Rust Atomics and Locks, ch. 7](https://mara.nl/atomics/hardware.html)

**When threads end or stay idle**
- TLS destructors are best effort: not run on the main thread with pthread TLS on Unix, and on Windows process exit they may run only on the thread that causes the exit. `with` panics if the key is destroyed; `try_with` returns an error — [std LocalKey](https://doc.rust-lang.org/std/thread/struct.LocalKey.html)
- The `thread_local` crate keeps per-thread objects after the thread exits, until the container is dropped, and a later thread may inherit an object because ids are recycled. Reading all threads' values needs `&mut` access — [thread_local lib.rs](https://docs.rs/crate/thread_local/1.1.10/source/src/lib.rs)
- Perfetto flushes partially filled pages only at the end of the trace unless `flush_period_ms` is set; it recommends 10-30 s, because idle threads otherwise leave stale events — [Buffers](https://perfetto.dev/docs/concepts/buffers)

**Bounded memory**
- Perfetto offers both policies: `RING_BUFFER` overwrites the oldest data, `DISCARD` drops new data once full. Losses are counted (`chunks_overwritten`, `trace_writer_packet_loss`) — [Buffers](https://perfetto.dev/docs/concepts/buffers)
- Trap of overwriting: anything emitted only once (interned names, thread names) can be overwritten; Perfetto re-emits it periodically (`IncrementalStateConfig.clear_period_ms`) — same page.
- Go 1.25's flight recorder keeps the last seconds of trace in memory, bounded by `MinAge` (advised: about twice the event being investigated) and `MaxBytes`. The program writes a snapshot when *it* detects the problem, and the example keeps only the first — [Go blog, 2025-09-26](https://go.dev/blog/flight-recorder)
- LLVM XRay's flight data recorder mode records to a "fixed-size circular queue of buffers" — [LLVM XRay](https://llvm.org/docs/XRay.html)

### Inferences
- **Reading Tracy's 2.25 ns correctly**: it is wall time divided by zones on 12 threads. If all 12 were busy, the CPU cost per zone is about 37.7 ms × 12 / 16.8 M ≈ 27 ns. That agrees with two clock reads and with the other tools. Nobody records a scope in 2 ns of CPU time.
- **Recommended safe structure**: `static REGISTRY: Mutex<Vec<Arc<ThreadBuffer>>>`; `thread_local! { static LOCAL: Arc<ThreadBuffer> }` registers itself on first use; `ThreadBuffer { name, events: Mutex<Ring> }`.
  - Only the owner writes, so the lock is contended only while a reader drains.
  - The registry's `Arc` keeps the events of a finished thread: no reliance on destructors. The reader removes a buffer when it is empty and `Arc::strong_count == 1`.
  - An idle thread needs no flush: the reader reaches in.
  - The reader swaps the buffer for an empty preallocated one under the lock (constant time) and formats outside the lock.
  - Use `try_with` (a scope may drop during TLS destruction) and `PoisonError::into_inner` (a panicking task must not disable profiling).
- **Write one complete event `(start, duration)` when the scope closes**, not a begin and an end. It halves writes, and a ring that overwrites the oldest can never leave an unmatched half. The price: scopes still open at the snapshot are missing (next section).
- A fixed-size `Copy` event avoids allocation: start `u64`, duration `u64` (or `u32` × 16 ns), name index `u32`, item id `u64`, depth `u16`. About 32 bytes, Tracy's size too.
- Memory arithmetic at 32 bytes: 100,000 events/s = 3.2 MB/s; 65,536 events per thread = 2 MB; 16 threads = 32 MB. Allocate the ring when recording is first enabled, not at start-up.
- Keep names and thread names in tables *outside* the ring, so overwriting never loses them.
- Policy: overwrite the oldest by default (the flight recorder: "what happened before this hitch"); stop when full only for a requested capture with a known start. In both cases count drops and print the count in the output.
- `crossbeam::ArrayQueue::force_push` is an alternative ring, but a multi-producer queue pays atomics per event for a property we do not need. `rtrb` (used by fastrace) is the lock-free SPSC option if the lock ever shows in a profile; it cannot overwrite the oldest from the producer side.
- Aggregates (counts, sums, histograms) should not be rebuilt from the timeline: atomics on the static marker survive a ring overflow and need no reader.

### Gaps
- No published measurement was found for the exact recommended design (TLS + uncontended std `Mutex` + ring write + two `Instant` reads). Adding the parts gives roughly 50-70 ns per scope, in puffin's range; it must be benchmarked.
- Perfetto's documentation pages read give no cost per event.

## Runtime switch: what does a disabled scope cost, and what happens at the edges?

### Takeaway
A relaxed load of a static `AtomicBool` plus a predictable branch costs about a nanosecond or less, in every measurement found. The risk is not cost but edges: decide once at scope entry, keep the decision in the guard, and tag events with a recording session.

### Cited Findings
- puffin off: "less than 1 ns" per scope in the docs, "1-2 ns" in another comment, "1 ns on an M1 MacBook Pro (plus some stack space)" in the README. It is one `AtomicBool` loaded `Relaxed` — [puffin lib.rs](https://docs.rs/crate/puffin/0.20.0/source/src/lib.rs), [README](https://docs.rs/crate/puffin/0.20.0/source/README.md)
- `tracing` with no subscriber: 0.70 ns for `span!`, 0.47 ns for span + enter, 0.46 ns for the reference "relaxed_load" bench, after a change that cut the disabled cost by 50-70 %. The gain came from making `Drop` an inlined "is it empty?" test, with the real work in a separate non-inlined function; before, dropping a disabled span always cost a call (machine not stated) — [tokio-rs/tracing PR 1974](https://github.com/tokio-rs/tracing/pull/1974)
- tracing checks a static `MAX_LEVEL` with a `Relaxed` load, then a cached per-callsite interest — [tracing-core metadata.rs](https://docs.rs/crate/tracing-core/0.1.37/source/src/metadata.rs), [callsite.rs](https://docs.rs/crate/tracing-core/0.1.37/source/src/callsite.rs)
- tracing-perfetto-sdk describes its disabled check as "a single atomic load" — [README](https://docs.rs/crate/tracing-perfetto-sdk/1.0.0/source/README.md)
- On x86-64 and ARM64 a relaxed load or store compiles to the same instruction as a non-atomic one; `fetch_add` becomes `lock add` / `lock xadd` on x86-64 — [Rust Atomics and Locks, ch. 7](https://mara.nl/atomics/hardware.html)

**Edges in existing tools**
- puffin's macro builds the guard only if scopes are on at entry; the guard then always records its end — [puffin lib.rs](https://docs.rs/crate/puffin/0.20.0/source/src/lib.rs)
- Tracy on demand keeps a zone "only if both its begin and end events occur during that connection"; a zone started later inside an older open one "appear[s] … as top-level" — [Tracy manual](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex)
- puffin reports a thread's data only when its outermost scope closes, so a thread inside one long scope shows nothing until then — [thread_profiler.rs](https://docs.rs/crate/puffin/0.20.0/source/src/thread_profiler.rs)

### Inferences
- Guard shape: `Option<Active>` where `Active { marker, start, session }`. `None` when off; `Drop` is `#[inline]` with `if let Some(active) = self.0.take() { active.finish() }` and `finish` is `#[inline(never)]`. This is the tracing lesson applied.
- The flag is read-mostly, but a frequently written atomic on the same cache line would make every disabled scope slow (see the false-sharing figures above). Give the switch its own cache line, away from counters.
- `Relaxed` is enough: another thread sees the change slightly later. No other data depends on the flag, provided buffers sit behind their mutex.
- Starting and stopping is therefore *not* a clean cut. Replace the `bool` by an `AtomicU32` session number (0 = off). A guard stores the session it saw and `finish` drops the event if the session changed: this discards spans open across a stop and restart, and stragglers of the previous capture.
- Spans open when recording starts are lost (their start was never read). Accept it and document it: "scopes already open are not shown".
- Spans open when a snapshot is taken: keep a small per-thread "open scopes" stack in the same `ThreadBuffer`, so that a snapshot can show them as unfinished. This is what makes a flight recorder useful during a freeze; it costs a second lock per scope, so restrict it to coarse scopes.
- Two independent switches fit two needs: *aggregates* (cheap, could stay on) and *timeline* (memory). Both can be bits of one atomic, so that a disabled scope still does one load.

### Gaps
- No measurement was found of the indirect cost of disabled scopes (blocked inlining or vectorisation around a guard with `Drop`). It is a real risk in inner loops and can only be seen by benchmarking the instrumented function itself.

## Histograms: which one gives percentiles cheaply, with a known error?

### Takeaway
A log-linear histogram (HdrHistogram / H2) in an array of relaxed atomics is the best fit: the index is integer arithmetic (`leading_zeros` and shifts), the error bound is fixed, memory is constant, and merging and intervals are plain addition and subtraction of counts. 16 to 32 buckets per power of two (6.25 % to 3.1 % error) is enough for a profiler.

### Cited Findings

**Log-linear (HDR / H2)**
- HdrHistogram records in "3-6 nanoseconds on modern (circa 2014) Intel CPUs", never allocates while recording, and its size depends only on range and precision — [HdrHistogram](https://hdrhistogram.github.io/HdrHistogram/)
- The `histogram` crate (H2) has a relative error of `2^-grouping_power`. Dense `u64` counters over the full `u64` range: 6.25 % = 8 KiB, 3.13 % = 15 KiB, 1.56 % = 30 KiB, 0.78 % = 58 KiB, 0.1 % = 440 KiB; `u32` counters halve that — [histogram config.rs](https://docs.rs/crate/histogram/1.6.5/source/src/config.rs)
- Its `AtomicHistogram` uses relaxed operations per bucket and offers `load()` (copy) and `drain()` (swap with 0) — [atomic.rs](https://docs.rs/crate/histogram/1.6.5/source/src/atomic.rs)

**Exponential**
- Prometheus native histograms: bucket limits `(2^(2^-n))^i`, standard schemas −4 to 8, each step doubling the resolution; schema 3 has a growth factor of about 1.091 and schema 5 about 1.022. Two schemas merge by reducing the finer one. Stable as of v3.8.0 — [Prometheus specification](https://prometheus.io/docs/specs/native_histograms/)
- DDSketch: `γ = (1+α)/(1−α)`. With α = 1 %, 2048 buckets cover 80 µs to 1 year. Under 5 s for 100 million insertions (so < 50 ns each) on a 3.1 GHz MacBook Pro, merge in about 10 µs or less. The paper finds HDR Histogram faster to insert than standard DDSketch, whose index needs a logarithm — [Masson et al., PVLDB 2019](https://arxiv.org/pdf/1908.10693)
- metrics-util's `Summary` is a DDSketch at 8 bytes per bucket (2048 buckets ≈ 16 KiB). Collapsing the smallest buckets loses accuracy for low quantiles, "typically q=0.05 and below" — [summary.rs](https://docs.rs/crate/metrics-util/0.20.4/source/src/storage/summary.rs)
- metrics-util's `AtomicBucket` instead stores *every raw sample* in a linked list of blocks with "no limit" — [bucket.rs](https://docs.rs/crate/metrics-util/0.20.4/source/src/storage/bucket.rs)

**Interval statistics and merging**
- "Compatible bucket snapshots can be subtracted to obtain interval counts if the recorder has not reset or overflowed; subtracting percentile values does not produce an interval percentile" — [histogram README](https://docs.rs/crate/histogram/1.6.5/source/README.md)
- Atomic loads and drains visit buckets one by one and "do not establish one instantaneous histogram-wide reporting boundary"; taking a snapshot and then clearing while writers run "can lose observations" — same README.
- hdrhistogram provides `add` and `subtract` — [hdrhistogram lib.rs](https://docs.rs/crate/hdrhistogram/7.6.0/source/src/lib.rs)

**Coordinated omission**
- Tene: it is "a measurement methodology problem in load testers": a stalled tester stops sending, so the bad samples are never taken — [mechanical-sympathy list](https://groups.google.com/g/mechanical-sympathy/c/icNZJejUHfE)
- hdrhistogram's `record_correct(value, interval)` adds decreasing synthetic values when a value exceeds the expected interval; `clone_correct` does it afterwards; never use both on the same data — [hdrhistogram lib.rs](https://docs.rs/crate/hdrhistogram/7.6.0/source/src/lib.rs)

### Inferences
- Implementation, all safe: for `v < 2^(g+1)` index = v; otherwise `e = 63 - v.leading_zeros()`, `index = ((e - g + 1) << g) + ((v >> (e - g)) - (1 << g))`. Clamp to the last bucket. Property tests: the index is monotonic, bucket limits contain the value, error ≤ `2^-g`.
- Size with g = 5 and values capped at 2^40 ns (18 minutes): 1152 buckets ≈ 9 KiB of `u64`. With g = 4: 592 buckets ≈ 4.7 KiB. 200 markers cost 1-2 MB, so allocate a marker's histogram on its first recorded sample (`OnceLock<Box<[AtomicU64]>>`).
- Reporting the bucket's midpoint halves the worst error. Always report the *exact* maximum from a separate `fetch_max`: it is the number that matters for a hitch.
- **Prefer cumulative counters + subtraction to drain-and-reset**: several readers (overlay, file, remote tool) can each keep their own previous snapshot. A reset serves only one.
- A maximum cannot be subtracted. For an interval, use the highest non-empty bucket of the difference, or a separate `swap(0)` maximum per window. State which one is shown.
- Buckets, count and sum are read at slightly different instants. Derive the total from the *buckets*, so percentiles are always consistent with it, and use `saturating_sub` between snapshots.
- Contention: a marker hit by 8 workers at once bounces its cache line. At one record per task of 100 µs or more this is noise. For markers hit millions of times per second, shard per thread and add up on read.
- **Coordinated omission in a game**: a loop that takes one sample per frame under-weights long frames. Percentiles *per frame* answer "how many frames are bad"; time-weighted figures (share of time spent in frames over X ms) answer "how much of the play time is bad". Report both; do not back-fill synthetic samples in a profiler. For task latency, measure from the *submission*, not from the first poll: this is the same trap.

### Gaps
- No measured cost was found for a relaxed `fetch_add` histogram record in Rust under realistic contention.

## Thread pools: measuring occupancy, queue length and wait for a pool one does not own

### Takeaway
bevy_tasks exposes no statistics, so the submitted future must be wrapped: record submission, each poll's start and end, completion, and drop. A wrapper written with an async block and `poll_fn` needs no `unsafe`. The main trap is cancellation: a dropped `Task` stays in the queue and its future is destroyed later, by a worker.

### Cited Findings

**What the pool exposes: almost nothing**
- async-executor's `Debug` output does contain active tasks, global queue length, each local queue length and sleepers, and its only public query is `is_empty` — [async-executor lib.rs](https://docs.rs/crate/async-executor/1.14.1/source/src/lib.rs)
- bevy_tasks wraps the executor and replaces that `Debug` with an empty `Executor` struct; `TaskPool` offers `thread_num()` — [bevy_tasks executor.rs](https://docs.rs/crate/bevy_tasks/0.20.1/source/src/executor.rs), [task_pool.rs](https://docs.rs/crate/bevy_tasks/0.20.1/source/src/task_pool.rs)
- `TaskPoolThreadAssignmentPolicy` has `on_thread_spawn` and `on_thread_destroy` callbacks, run on the pool's thread — [bevy_app task_pool_plugin.rs](https://docs.rs/crate/bevy_app/0.20.1/source/src/task_pool_plugin.rs)
- Default sizes: IO and async compute each take 25 % of cores (1 to 4 threads), compute takes the rest — same file.

**How tasks are scheduled**
- `spawn` pushes to one global unbounded queue; each worker has a local queue of 512 and steals half of the global queue at a time, then from other workers; a worker yields after 200 tasks — [async-executor lib.rs](https://docs.rs/crate/async-executor/1.14.1/source/src/lib.rs)
- A thread that calls `TaskPool::scope` also executes the pool's tasks while it waits, by default; the docs warn that it "can run tasks unrelated to the scope and delay when the scope returns" — [task_pool.rs](https://docs.rs/crate/bevy_tasks/0.20.1/source/src/task_pool.rs)

**Cancellation by drop**
- Dropping a `Task` only marks it closed. If it was neither queued nor running, it is *scheduled once more* "so that its future gets dropped by the executor" — [async-task task.rs](https://docs.rs/crate/async-task/4.8.0/source/src/task.rs)
- A closed task that is popped drops its future without polling it; one closed *while running* finishes the current poll first, and its output is dropped if it completed — [async-task raw.rs](https://docs.rs/crate/async-task/4.8.0/source/src/raw.rs)

**What tokio-metrics measures and why**
- Per task: `first_poll_delay` (from instrumentation to first poll), `scheduled` (from wake to poll: "spent longer in tokio's queues"), `idle` (from the end of a poll to the wake: waiting for something external), poll durations split into fast and slow, `dropped_count`. The split answers three questions: polls too long, queues too long, or external waits too long — [tokio-metrics task.rs](https://docs.rs/crate/tokio-metrics/0.5.2/source/src/task.rs)
- It measures wakes by substituting its own waker, and takes three `Instant::now()` per poll plus several `SeqCst` atomics — same file.
- Trap it documents: the delay starts at *instrumentation*, so building a future long before spawning it inflates the first-poll delay — same file.
- `dropped_count` increments on every drop, finished or not — same file.
- Runtime side: `busy_ratio` = busy time of all workers / elapsed; `global_queue_depth` is a current value; local queue depth, steal counts and the poll-time histogram need `tokio_unstable` — [RuntimeMetrics](https://docs.rs/tokio-metrics/latest/tokio_metrics/struct.RuntimeMetrics.html)
- fastrace offers the two useful views of an async task: `in_span` (one span for the whole life) and `enter_on_poll` (one short span per poll) — [fastrace future.rs](https://docs.rs/crate/fastrace/0.7.19/source/src/future.rs)
- Tracy needs explicit fiber enter/leave marks to follow work that changes thread, and the option costs extra on every zone — [Tracy manual, "Fibers"](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex)

**USE method**
- Utilisation: "the average time that the resource was busy servicing work"; saturation: "the degree to which the resource has extra work which it can't service, often queued"; errors: "the count of error events" — [Brendan Gregg](https://www.brendangregg.com/usemethod.html)
- For a thread pool: utilisation is "the time threads were busy processing work", saturation "the number of requests waiting to be serviced by the thread pool" — same page.
- A 70 % average over seconds "can hide short bursts of 100% utilization" — same page.

**Little's law**
- Over a finite window, L = λW is an *exact* identity, even if the system is not empty at either end, provided λ counts the items present at the start as well as arrivals, and W counts only the time spent inside the window — [Little 2011, theorem LL.2](https://people.cs.umass.edu/~emery/classes/cmpsci691st/readings/OS/Littles-Law-50-Years-Later.pdf)

**The operating system's view (Linux)**
- `/proc/<pid>/schedstat` gives time on the CPU (ns), time waiting on a run queue (ns) and the number of time slices — [kernel docs](https://docs.kernel.org/scheduler/sched-stats.html)

### Inferences
- **Safe wrapper, std only.** `Future` projection by hand needs `unsafe`, but this does not:
  ```rust
  fn track<F: Future>(pool: &'static PoolStats, future: F) -> impl Future<Output = F::Output> {
      let mut job = Job::submitted(pool);          // counts it, reads the clock; now, not at first poll
      async move {
          let mut future = std::pin::pin!(future);
          let out = std::future::poll_fn(|cx| {
              let _poll = job.poll();              // guard: queue wait on the first, busy time on drop
              future.as_mut().poll(cx)
          }).await;
          job.finish();
          out
      }
  }
  ```
  `job` is captured by the async block, so its `Drop` runs even if the future is never polled. That is how "dropped before being polled" is detected. `Drop` must do nothing after `finish()`. The function must not itself be `async fn`, or submission would be recorded at the first poll.
- **States**: submitted → (waiting) → polling ↔ suspended → finished, or cancelled before the first poll, or cancelled between polls. Counters per pool and job kind: `submitted, started, finished, cancelled_waiting, cancelled_started`; histograms: `queue_wait`, `busy` (sum of polls), `latency` (submission to finish).
- **Queue length** = submitted − started − cancelled_waiting. Keep one gauge atomic, incremented at submission and decremented at the first poll or drop; it cannot go negative, whereas a difference of separately read counters can.
- **Trap: the cancelled task is late.** Because the executor destroys the future, the drop time is when a worker reached it, not when the owner cancelled. Cancelled tasks therefore still count in the queue, truthfully: they occupy slots. To know the *cancellation* time, record it on the owner's side.
- **Trap: finished is not used.** A task whose handle is dropped during its last poll counts as finished though its result is thrown away. Count "result applied" where the result is received; `finished − applied` is wasted work, which is an important number for a mesher.
- **Trap: utilisation in intervals.** If busy time is added at the end of each poll, a 200 ms poll makes one interval read 0 % and another read over 100 %. Keep per worker an atomic `busy_since` (0 = idle) and define the *cumulative* busy time at a snapshot as `busy_total + (now − busy_since)` when busy; the interval is the difference of two such snapshots, so nothing is counted twice. The two atomics are read separately, so clamp the difference to `[0, interval]`.
- **Utilisation** = busy time in the interval / (interval × threads). **Idle time** = the rest. **Saturation** = queue length and queue wait. **Errors** = panics, cancellations, wasted results.
- The denominator is wrong if `scope` callers help: a thread outside the pool may run the job. Record the *thread* of each poll; attribute time to "worker" or "helper" using a thread-local set by `on_thread_spawn`.
- **Blind spot**: only wrapped futures are seen. Work submitted by the engine itself (systems, asset loading, pipeline compilation) occupies the same threads, so "idle" really means "not running *our* jobs". On Linux, reading `/proc/self/task/<tid>/schedstat` for each registered worker gives true CPU time without `unsafe`; the thread id can be read once from the `/proc/thread-self` link in `on_thread_spawn`. The gap between wall busy time and CPU time also shows preemption, i.e. more threads than cores. There is no std-only equivalent on Windows.
- **Little's law as a self-check**: average queue length over an interval should equal (arrival rate) × (mean wait). A lasting disagreement reveals a bug in the counters. It also gives a quick estimate, wait ≈ queue length / throughput: 400 queued at 2000 jobs/s is 200 ms.
- Work across several polls: for CPU jobs that yield on purpose, `queue_wait` covers only the first wait. Time between polls mixes re-queueing and external waiting; separating them needs tokio-metrics' custom waker (`std::task::Wake` on an `Arc` is safe). Not worth it unless jobs really await something.

### Gaps
- No published measurement of utilisation or queue wait for `bevy_tasks` was found, nor a crate that instruments it.
- `pin_project!` (pin-project-lite) states it is "completely safe" to use, but its macro expands to `unsafe` blocks; that `forbid(unsafe_code)` accepts it was **not verified** here. The wrapper above avoids the question; it was not compiled either.

## Observer effect: how to test the profiler's own overhead and keep a budget

### Takeaway
Budget by arithmetic (events per frame × cost per event), verify by running the same workload with the profiler off, on, and compiled out, and never instrument work whose duration is close to the cost of a scope.

### Cited Findings
- Tracy derives its published overhead exactly this way: the same job with and without instrumentation, difference divided by the number of zones — [Tracy manual](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex)
- Tracy also estimates each zone's own cost and shows it on the timeline — [Tracy README mirror](https://gitea.hak8or.com/mirrors/tracy/raw/commit/16e9bcfe758b293dddb7e4d9cf7d205637cbf9cb/README.md) (seen in a search excerpt only)
- tokio-metrics ships a benchmark of its poll overhead that runs on every CPU at once, so it includes contention on shared counters — [poll_overhead.rs](https://docs.rs/crate/tokio-metrics/0.5.2/source/benches/poll_overhead.rs)
- XRay avoids short functions by default: only functions of at least 200 instructions, or containing a loop, get instrumentation points — [LLVM XRay](https://llvm.org/docs/XRay.html)
- Measuring close to the clock's resolution carries a ±1 tick quantisation error; precision is the larger of resolution and access time — [Microsoft](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps)
- puffin's `profile_function_if!` / `profile_scope_if!` skip a scope by condition, "to avoid profiler overhead for functions that are sometimes fast and called often" — [puffin lib.rs](https://docs.rs/crate/puffin/0.20.0/source/src/lib.rs)
- Gregg's case shows how far clock reads can go: 30 % of CPU time on a VM whose clocksource needed a system call, 1.6 % after switching to the TSC — [Gregg 2021](https://www.brendangregg.com/blog/2021-09-26/the-speed-of-time.html)

### Inferences
- **Budget example**, at an assumed 60 ns per enabled scope: 1000 scopes in a frame = 60 µs, 0.36 % of a 16.7 ms frame; 10,000 = 0.6 ms, 3.6 %. Disabled at 1 ns: 1 µs and 10 µs. Reasonable rule: at most 1 % of the frame enabled, unmeasurable disabled.
- **Smallest useful scope**: for a cost of 60 ns, about 6 µs keeps the distortion under 1 %, and 600 ns under 10 %. Below that, time the whole batch and *count* the items.
- A scope's own reading contains roughly one clock read (the tail of the first plus the head of the second); its *parent* contains the full cost of every child. Many small children therefore inflate the parent, not themselves. Print children count next to parent time so that the reader can see it.
- Do not subtract an estimated overhead from the displayed values: it makes small scopes noisy or negative. Show the estimate (`events × calibrated cost`) as a separate line.
- Self-tests that are stable enough to automate: (1) events recorded = scopes run − drops counted; (2) no allocation in the hot path after warm-up; (3) memory never exceeds the bound under a flood; (4) off means no event and no clock read, checked with an injected counting clock. Leave nanosecond assertions to a benchmark, with a generous budget: they are flaky on shared machines.
- Benchmarks worth having: disabled scope, enabled scope (aggregates), enabled scope (timeline), record from all cores on *one* marker, and one real workload (for example meshing a fixed set of chunks) off against on. The last is the only one that catches lost inlining and cache effects.
- Self-reporting: count events per frame and drops, time the reader's own drain, and show "profiler: N events, about X µs" in the output.

### Gaps
- No recent peer-reviewed measurement of scope-instrumentation overhead in games or in Rust was found; the figures come from tool authors.

## API design: what do the good libraries do?

### Takeaway
A macro that expands to a `static` marker, registered on first use, returning a `#[must_use]` guard that records on drop; names are `&'static str`; a numeric item id is attached separately from the name. Keep one always-compiled path for coarse scopes; reserve a Cargo feature for very hot ones.

### Cited Findings
- **Static marker, first-use registration**: puffin's macro declares `static SCOPE_ID: OnceLock<ScopeId>` *inside* the enabled branch, so a disabled scope never registers — [puffin lib.rs](https://docs.rs/crate/puffin/0.20.0/source/src/lib.rs)
- tracy-client passes a `&'static SpanLocation` made by a macro, "a statically allocated location information for a span" — [tracy-client span.rs](https://docs.rs/crate/tracy-client/0.19.1/source/src/span.rs)
- **Names**: Tracy identifies a zone by its static source location; a name set per call "won't be used in the process of grouping the zones for statistical purposes" — [Tracy manual](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex)
- Perfetto interns names automatically; `StaticString` promises that the contents never change, otherwise "silent trace data corruption" — [Track events](https://perfetto.dev/docs/instrumentation/track-events)
- **Item data**: puffin scopes take a separate `data: &str`, written into the stream next to the id — [puffin data.rs](https://docs.rs/crate/puffin/0.20.0/source/src/data.rs)
- **`#[must_use]`** is on fastrace's `Span` and on tracy-client's `span()` — [fastrace span.rs](https://docs.rs/crate/fastrace/0.7.19/source/src/span.rs), [tracy-client span.rs](https://docs.rs/crate/tracy-client/0.19.1/source/src/span.rs)
- **Compile-time removal**: fastrace records nothing unless the *application* enables its `enable` feature, so libraries can be instrumented freely — [fastrace README](https://github.com/fast/fastrace/blob/main/README.md)
- `profiling` is a facade whose backends are all off by default, with "no additional overhead" — [profiling README](https://docs.rs/crate/profiling/1.0.18/source/README.md)
- tracy-client is always linked through FFI and enabled by default; its defaults include system tracing, sampling and network *broadcast* — [tracy-client Cargo.toml](https://docs.rs/crate/tracy-client/0.19.1/source/Cargo.toml)
- Tracy's manual warns against running instrumented builds on networks one does not control: the port has no authentication, and whoever reaches it has "effectively the same access as the profiled process" — [Tracy manual, "Security and trust model"](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex)

### Inferences
- Shape that follows from the above (sketch, not compiled):
  ```rust
  #[must_use = "the scope ends when the guard is dropped; bind it to a name, not to `_`"]
  pub struct Scope { active: Option<Active> }

  macro_rules! scope {
      ($name:literal) => { $crate::scope!($name, 0) };
      ($name:literal, $item:expr) => {{
          static MARKER: $crate::Marker = $crate::Marker::new($name, module_path!(), line!());
          MARKER.enter(|| $item)       // closure: the id is not computed when disabled
      }};
  }
  ```
  `Marker::new` must be `const`; its counters are atomics and its histogram a `OnceLock`, all safe in a `static`.
- `#[must_use]` does not catch `let _ = scope!(…)`, which drops at once and measures nothing. Clippy's `let_underscore_must_use` lint reports it.
- Take only literals (or `&'static str`) as names. A formatted name per chunk destroys grouping, allocates, and grows the name table without bound. Put the chunk, entity or job number in the `u64` item id; this also links "submitted", "polled" and "applied" events of one job in the timeline.
- A guard held across an `.await` measures wall time including suspension and may drop on another thread. Make the guard `!Send` (`PhantomData<*const ()>`), so that the compiler rejects it in a future sent to a pool, and offer `track(future)` for that case.
- Always on against feature: about 1 ns per coarse scope costs nothing noticeable, and a build that needs recompiling to be profiled is exactly the delay to avoid. A feature is justified only for scopes in loops running millions of times per second, where the branch or the lost vectorisation counts.
- A new feature also creates one more build variant of everything that depends on the crate; a runtime switch does not.
- Registration order depends on execution, so ids are not stable between runs. Export *names* in files, never bare ids, or captures cannot be compared.

### Gaps
- hotpath 0.34.0 (2026-12-10), a recent Rust profiler with future, channel and thread monitoring, looks relevant to API design; the documentation page read gives neither its overhead nor its method, and its source was not studied.
- `metrique`, `rtrb` and `tracing-tracy` were downloaded but not studied beyond what is cited.
