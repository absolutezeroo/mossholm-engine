# Trace file formats, and how a person and an agent read the same capture

Researched 2026-12-25. "Main" means a repository's main branch read that day. Nothing was installed or run except a small size script (marked "measured here"). **The SQL below was assembled from documented tables and was not executed.**

## Overview: which format, viewer and agent path

### Takeaway
Perfetto protobuf (`TrackEvent`) is the best supported choice. One file serves the web timeline and an offline SQL command line that has an "agent mode" made for coding agents. Chrome JSON opens in the same tools, but Perfetto calls it legacy and supports it on a best-effort basis.

### Cited Findings
- Versions on 2026-12-25: Perfetto v60.0 (changelog 2026-12-09, GitHub release 2026-12-18) — [CHANGELOG](https://github.com/google/perfetto/blob/main/CHANGELOG), [releases](https://github.com/google/perfetto/releases). The live UI's stable channel reported v60.0 — [ui.perfetto.dev](https://ui.perfetto.dev/)
- Tracy v0.15.1, 2026-12-18 — [Tracy NEWS](https://github.com/wolfpld/tracy/blob/master/NEWS)
- Firefox `profiler-cli` 0.19.0, 2026-12-18 — [npm registry](https://registry.npmjs.org/@firefox-devtools/profiler-cli)
- samply 0.13.1, 2025-02-01 — [crates.io](https://crates.io/crates/samply)
- Speedscope v1.25.0, 2025-12-03 — [releases](https://github.com/jlfwong/speedscope/releases)

### Inferences

| Candidate | Person's viewer | Agent or shell access | Spans + counters + cross-thread flows | Main weakness |
|---|---|---|---|---|
| Perfetto protobuf | Perfetto UI, hosted or self-hosted | `trace_processor` SQL, sessions, agent mode, official skill | All three, native | Binary: needs an encoder |
| Chrome JSON | Same UI | Same SQL | All three | Largest file; strict nesting; legacy |
| Tracy `.tracy` | Tracy desktop app, the richest live view | `tracy-csvexport` (aggregates), official Python MCP server | Zones, plots, locks, GPU; no item flows found | Reader tied to Tracy's code and version |
| Firefox processed JSON | profiler.firefox.com | `profiler-cli` | Samples, markers, counters; no arrows found | Built around sampling |
| Speedscope | speedscope.app, offline zip | none found | Nested frames only | No counters, flows or arguments |
| CTF 2 | Not established | `babeltrace2` | Generic events | No span or flow meaning of its own |
| OTLP JSON lines | Needs a backend | none found | Spans and links | No thread track; metrics in another file |

- Recommended: write `TrackEvent` protobuf as the single capture file, and generate a short text summary beside it.

### Gaps
- No independent comparison of these viewers on a game workload was found.

## Chrome Trace Event JSON

### Takeaway
Easy to write by hand and still opened by the Perfetto UI. In the array form a cut file still loads; in the `{"traceEvents": …}` form it is reported as incomplete. Timestamps are in microseconds; a fraction gives nanoseconds in Perfetto.

### Cited Findings
**Status**
- Perfetto: "The JSON trace format is considered a legacy trace format and is supported on a best-effort basis"; it recommends emitting TrackEvent instead — [Perfetto FAQ](https://perfetto.dev/docs/faq)

**Event types the UI shows**
- `B`/`E` and `X` (slices), `I` (instants), `C` (counter tracks), `M` (process and thread names), `s`/`t`/`f` (flow arrows) — [Other formats](https://perfetto.dev/docs/getting-started/other-formats)
- The importer also handles nestable async events `b`/`e`/`n` and lowercase `i` — [json_trace_parser.cc](https://github.com/google/perfetto/blob/main/src/trace_processor/importers/json/json_trace_parser.cc)
- `B`/`E` and `X` events must nest on a thread. Overlapping ones are out of spec; Perfetto puts them on an overflow track and advises async events — [Other formats](https://perfetto.dev/docs/getting-started/other-formats)
- The format document marks sample events as deprecated and also has a "Deprecated" row in its phase table — [Trace Event Format](https://docs.google.com/document/d/1CvAClvFfyA5R-PhYUmn5OOQtYMH4h6I0nSsKchNAySU/preview)

**Units and precision**
- `ts` and `dur` are in microseconds. `displayTimeUnit` ("ms" or "ns", default "ms") changes only the display — [Trace Event Format](https://docs.google.com/document/d/1CvAClvFfyA5R-PhYUmn5OOQtYMH4h6I0nSsKchNAySU/preview)
- Perfetto multiplies `ts` by 1000 and rounds to an integer nanosecond, so `1.234` becomes 1234 ns — [json_trace_tokenizer.cc](https://github.com/google/perfetto/blob/main/src/trace_processor/importers/json/json_trace_tokenizer.cc)

**Truncated files**
- The specification makes the closing `]` of the array form optional, for programs that cannot finish writing — [Trace Event Format](https://docs.google.com/document/d/1CvAClvFfyA5R-PhYUmn5OOQtYMH4h6I0nSsKchNAySU/preview)
- Perfetto accepts end of file inside the array only for the bare-array form. Otherwise it returns "JSON trace file is incomplete (ERR:tp-corrupt)". A trailing comma is tolerated — [json_trace_tokenizer.cc](https://github.com/google/perfetto/blob/main/src/trace_processor/importers/json/json_trace_tokenizer.cc)

**File size**
- The documentation gives a memory limit, not a file limit: 2 GB is typical in a browser, counted on runtime memory. The in-memory form can be 2-4x an uncompressed proto trace — [Large traces](https://perfetto.dev/docs/visualization/large-traces)
- Past that, `trace_processor server http FILE` parses natively and the UI connects to `127.0.0.1:9001` — [Large traces](https://perfetto.dev/docs/visualization/large-traces)

**Rust writer**
- `tracing-chrome` 0.7.2 (2024-03-15, MIT) — [crates.io](https://crates.io/crates/tracing-chrome). It writes the bare-array form, with `B`/`E`, `b`/`e` and `i` events — [crate source](https://docs.rs/crate/tracing-chrome/0.7.2/source/src/lib.rs)

### Inferences
- Bytes per span are in the next section.
- If JSON is kept as a fallback, use the bare array and one `X` event per line: a crash then loses only the last line, and text tools can read it.

### Gaps
- No published JSON file size limit for the Perfetto UI was found, nor a JSON-specific memory inflation factor.
- How the UI presents a truncated dictionary-form file (error only, or error plus partial data) was not tested.

## Perfetto protobuf (TracePacket / TrackEvent)

### Takeaway
Uncompressed it was about half to a third of JSON's size in our synthetic test, and it needs only varints, fixed64 and length-prefixed fields, so a small dependency-free writer is realistic. A file cut mid-packet still loads. Several Rust writers exist; none is an obvious default.

### Cited Findings
**Model**
- A trace is a stream of `TracePacket`s. The documentation says programs with their own tracing should emit TrackEvent directly — [FAQ](https://perfetto.dev/docs/faq), [Converting to Perfetto](https://perfetto.dev/docs/getting-started/converting)
- `TracePacket` fields a writer needs: `timestamp` = 8, `trusted_packet_sequence_id` = 10, `track_event` = 11, `interned_data` = 12, `sequence_flags` = 13, `timestamp_clock_id` = 58, `trace_packet_defaults` = 59, `track_descriptor` = 60, `clock_snapshot` = 6 — [trace_packet.proto](https://github.com/google/perfetto/blob/main/protos/perfetto/trace/trace_packet.proto)
- `TrackEvent` fields: `type` = 9 (1 begin, 2 end, 3 instant, 4 counter, 5 state), `track_uuid` = 11, `name_iid` = 10 or `name` = 23, `category_iids` = 3, `debug_annotations` = 4, `counter_value` = 30, `double_counter_value` = 44, `flow_ids` = 47 (fixed64), `terminating_flow_ids` = 48, `correlation_id` = 52 — [track_event.proto](https://github.com/google/perfetto/blob/main/protos/perfetto/trace/track_event/track_event.proto)
- Flows: events that share a flow ID form a chain ordered by timestamp, across threads. An ID can be reused after `terminating_flow_ids` — [track_event.proto](https://github.com/google/perfetto/blob/main/protos/perfetto/trace/track_event/track_event.proto)
- Correlation IDs group events of one logical operation without claiming causality — [Converting](https://perfetto.dev/docs/getting-started/converting)
- Counter tracks have units (ns, count, bytes, or a custom name), a multiplier and an incremental mode — [counter_descriptor.proto](https://github.com/google/perfetto/blob/main/protos/perfetto/trace/track_event/counter_descriptor.proto)
- Interning: a string is sent once per packet sequence, then referenced by number. The first packet sets flags 1\|2, later ones 2 — [Synthetic TrackEvent guide](https://perfetto.dev/docs/reference/synthetic-track-event)
- Sequence-local clocks can be incremental, so each packet carries a small time delta — [clock_snapshot.proto](https://github.com/google/perfetto/blob/main/protos/perfetto/trace/clock_snapshot.proto)

**Truncation**
- When the remaining bytes are fewer than the packet's declared size, the tokenizer returns OK and waits for more; the end-of-file step has no check for leftover bytes — [proto_trace_tokenizer.h](https://github.com/google/perfetto/blob/main/src/trace_processor/importers/proto/proto_trace_tokenizer.h), [proto_trace_reader.cc](https://github.com/google/perfetto/blob/main/src/trace_processor/importers/proto/proto_trace_reader.cc)

**Rust writers** (versions and dates from crates.io, 2026-12-25)

| Crate | Version, date | Licence | How it works |
|---|---|---|---|
| [`perfetto-sdk`](https://crates.io/crates/perfetto-sdk) (Google) | 1.3.0, 2026-12-21 | Apache-2.0 | Bindings over the C library, statically linked by default |
| [`tracing-perfetto-file`](https://crates.io/crates/tracing-perfetto-file) | 0.1.1, 2026-08-22 | Apache-2.0 | `tracing` layer; writes protobuf directly, no protoc or SDK; annotations, counters, `follows_from` as flows |
| [`perfetto-recorder`](https://crates.io/crates/perfetto-recorder) | 0.3.3, 2026-07-16 | MIT OR Apache-2.0 | Own `scope!` macro, `prost`; counters; README: no async, no flows |
| [`micromegas-perfetto`](https://crates.io/crates/micromegas-perfetto) | 0.34.0, 2026-11-26 | Apache-2.0 | Async streaming writer; depends on DataFusion and tokio |
| [`tracing-perfetto-sdk-layer`](https://crates.io/crates/tracing-perfetto-sdk-layer) (Modal) | 0.13.1, 2026-03-02 | Apache-2.0 | `tracing` layers, one backed by the C++ SDK |
| [`tracing-perfetto`](https://crates.io/crates/tracing-perfetto) | 0.1.5, 2025-01-02 | MIT | `tracing` layer |
| [`perfetto-writer`](https://crates.io/crates/perfetto-writer) | 0.3.2, 2025-11-14 | MIT | Small writer; no repository listed |

- Cost claimed by the authors, on different machines, so not comparable with each other:
  - `perfetto-recorder`: 61 ns per span while recording, then about 563 ns per span to convert afterwards — [README](https://crates.io/crates/perfetto-recorder)
  - `tracing-perfetto-file`: 239 ns per span, against 1,123 for `tracing-chrome` and 310 for connected `tracing-tracy` — [README](https://crates.io/crates/tracing-perfetto-file)

### Inferences
- **Measured here** (synthetic: 100,000 spans, 8 names, 8 threads, random times; protobuf bytes were not loaded in Perfetto):

| Encoding | Bytes per span | With one integer argument | gzip -6, no argument |
|---|---|---|---|
| JSON, one `X` event | 95.0 | 117.9 | 12.9 |
| Protobuf, names inline (begin + end) | 56.4 | 69.2 | 11.4 |
| Protobuf, interned | 44.0 | 51.8 | 10.7 |
| Protobuf, interned, default track, delta clock | 31.7 | 39.5 | 10.4 |

- After gzip the formats are close, so protobuf's gain is mostly raw size, native flows and tracks, and official support.
- By hand, a writer needs one packet type for events, one for track descriptors and one that defines interned strings. Start with inline names (no state, any packet can be lost), then intern if size matters.
- Recording into per-thread buffers and encoding afterwards keeps encoding cost out of the frame.

### Gaps
- Truncation behaviour was read from the source, not tested with a cut file.
- `tracing-perfetto-file` is at 0.1.x and four months old; its robustness in long runs was not assessed.

## trace_processor: offline queries, and the agent workflow

### Takeaway
`trace_processor` is an Apache-2.0 native binary that answers SQL offline. Since v59 it detects a coding agent and prints capped markdown. Google ships an official agent skill, not an MCP server; MCP servers are community projects.

### Cited Findings
**Install and run offline on Linux**
- The documented download is a Python 3 wrapper that fetches the native binary on first use into `~/.local/share/perfetto/prebuilts` — [Trace Processor](https://perfetto.dev/docs/analysis/trace-processor)
- For an offline machine, take `trace_processor_shell` from the release's `linux-amd64.zip` (16.1 MB in v60.0) — [Using AI, offline install](https://perfetto.dev/docs/getting-started/using-ai), [v60.0 assets](https://github.com/google/perfetto/releases/tag/v60.0). From v60 the binary needs glibc 2.23 — [CHANGELOG](https://github.com/google/perfetto/blob/main/CHANGELOG)
- Licence: Apache-2.0 — [LICENSE](https://github.com/google/perfetto/blob/main/LICENSE)
- One query: `trace_processor query FILE "SQL"`, or `-f file.sql`. Default output is CSV — [CLI reference](https://perfetto.dev/docs/reference/trace-processor-cli)
- Many queries: `trace_processor server unix --name s --daemonize FILE`, then `trace_processor query --remote s "SQL"`, then `server kill s`. Tables created in one call remain for the next; idle sessions end after 30 minutes — [Command-line analysis](https://perfetto.dev/docs/getting-started/command-line-analysis)

**Agent mode**
- Added in the v59 series — [CHANGELOG](https://github.com/google/perfetto/blob/main/CHANGELOG). It turns on when a variable such as `CLAUDECODE` or `AI_AGENT` is set, stdout is not a terminal and no `--format` is given — [CLI reference](https://perfetto.dev/docs/reference/trace-processor-cli#agent-mode)
- Output is compact markdown, capped at 1000 rows, 10,000 bytes and 500 characters per cell. A capped result shows at most 20 rows at each end plus the row count. Errors are one line of JSON — [CLI reference](https://perfetto.dev/docs/reference/trace-processor-cli#agent-mode)

**SQL building blocks**
- `slices.with_context` gives `thread_slice` with thread and process names — [with_context.sql](https://github.com/google/perfetto/blob/v60.0/src/trace_processor/perfetto_sql/stdlib/slices/with_context.sql)
- `slice_self_dur` gives time spent outside child slices — [self_dur.sql](https://github.com/google/perfetto/blob/main/src/trace_processor/perfetto_sql/stdlib/slices/self_dur.sql)
- `PERCENTILE(dur, 99)` is used in Perfetto's own metrics — [android_frame_timeline_metric.sql](https://github.com/google/perfetto/blob/main/src/trace_processor/metrics/sql/android/android_frame_timeline_metric.sql)
- `_interval_intersect!` intersects interval tables — [intersect.sql](https://github.com/google/perfetto/blob/v60.0/src/trace_processor/perfetto_sql/stdlib/intervals/intersect.sql)
- Flows are rows of `flow(slice_out, slice_in)`, with `FOLLOWING_FLOW` and `PRECEDING_FLOW` to walk a chain — [PerfettoSQL](https://perfetto.dev/docs/analysis/perfetto-sql-getting-started)
- `dur = -1` means the slice was still open at the end of the trace — [querying.md](https://github.com/google/perfetto/blob/main/ai/skills/perfetto/infra-references/querying.md)
- `trace_processor summarize` computes metrics declared in a spec file — [CLI reference](https://perfetto.dev/docs/reference/trace-processor-cli). Its aggregations include a percentile — [Trace summary](https://perfetto.dev/docs/analysis/trace-summary). The CLI reference labels the `metrics` command "legacy v1"
- Python package `perfetto` 0.60.0, 2026-12-18, Apache-2.0 — [PyPI](https://pypi.org/project/perfetto/)

**Official and community agent integrations**
- Official skill for Claude Code, Codex, Cursor and others; it bundles the `trace_processor` wrapper and also ships as a zip for offline installs — [Using AI with Perfetto](https://perfetto.dev/docs/getting-started/using-ai)
- An MCP bridge to the running UI is only a draft, RFC-0036: "a candidate direction, not a committed design" — [RFC-0036](https://flutter.googlesource.com/third_party/perfetto/+/refs/heads/rfcs/0036-external-agent-mcp.md)
- Community: `perfetto-mcp` (Python) 0.1.4, 2026-04-10, 226 stars — [GitHub](https://github.com/antarikshc/perfetto-mcp); `perfetto-mcp-rs` 0.17.1, 2026-07-10, 24 stars, up to 5000 rows per query — [GitHub](https://github.com/tooluse-labs/perfetto-mcp-rs)

### Inferences
Starting queries, **not executed**:

```sql
-- 1. Time per span name with percentiles
INCLUDE PERFETTO MODULE slices.with_context;
SELECT name, COUNT(*) AS n, SUM(dur)/1e6 AS total_ms,
       PERCENTILE(dur, 50)/1e6 AS p50_ms,
       PERCENTILE(dur, 99)/1e6 AS p99_ms, MAX(dur)/1e6 AS max_ms
FROM thread_slice WHERE dur > 0
GROUP BY name ORDER BY total_ms DESC LIMIT 20;

-- 2. What overlapped the 10 slowest frames (frame span named 'frame')
WITH f AS (SELECT id, ts, dur FROM slice
           WHERE name = 'frame' ORDER BY dur DESC LIMIT 10)
SELECT f.id AS frame, f.dur/1e6 AS frame_ms, s.thread_name, s.name,
       SUM(MIN(s.ts+s.dur, f.ts+f.dur) - MAX(s.ts, f.ts))/1e6 AS overlap_ms
FROM f JOIN thread_slice s ON s.ts < f.ts+f.dur AND s.ts+s.dur > f.ts
WHERE s.name != 'frame'
GROUP BY f.id, s.thread_name, s.name ORDER BY frame_ms DESC, overlap_ms DESC;

-- 3. How busy each thread was (top-level spans only, so no double count)
SELECT thread_name, SUM(dur)/1e6 AS busy_ms,
       100.0*SUM(dur)/(trace_end()-trace_start()) AS busy_pct
FROM thread_slice WHERE depth = 0 AND dur > 0
GROUP BY utid ORDER BY busy_ms DESC;

-- 4. Wait between two stages of an item, through flows
SELECT a.name AS from_stage, b.name AS to_stage, COUNT(*) AS n,
       PERCENTILE(b.ts-(a.ts+a.dur), 50)/1e6 AS p50_wait_ms,
       PERCENTILE(b.ts-(a.ts+a.dur), 99)/1e6 AS p99_wait_ms
FROM flow JOIN slice a ON flow.slice_out = a.id
          JOIN slice b ON flow.slice_in = b.id
GROUP BY 1, 2 ORDER BY p99_wait_ms DESC;
```

- Query 3 measures time inside spans, not CPU time. A purely in-process capture has no kernel scheduling data, so a thread blocked inside a span looks busy. Recording thread CPU time, or merging a system trace, is needed to tell them apart.
- For latency from first to last stage, also store the item's identifier as an argument on each span: grouping by it is simpler than walking flows.
- A shell command plus a small file of tested queries covers the need; an MCP server adds little for an agent that already has a shell.

### Gaps
- No timing of `trace_processor` on a game-sized trace was found.

## Alternatives, and what each cannot represent

### Takeaway
Tracy is the strongest interactive alternative and now has an official MCP server, but its files are read only through its own code. Firefox Profiler has the best command line for sampled stacks, so it complements span captures rather than replacing them.

### Cited Findings
**Tracy** (3-clause BSD — [LICENSE](https://github.com/wolfpld/tracy/blob/master/LICENSE))
- `tracy-csvexport` prints, per zone: total, count, mean, min, max and standard deviation. `-u` lists each zone with timestamp and duration; `-g`, `-m` and `-p` export GPU zones, messages and plots — [manual source](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex)
- `-F` (added in 0.15.0) prints frame statistics with p75, p90, p99 and p99.9. Zone rows have no percentile column — [manual source](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex), [NEWS](https://github.com/wolfpld/tracy/blob/master/NEWS)
- Official MCP server since 0.14.0 (2026-08-09): a separate Python process built with the server bindings. It loads captures, connects to live programs and runs Python against the trace — [NEWS](https://github.com/wolfpld/tracy/blob/master/NEWS), [manual source](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex)
- A community C++ server, `tracy-mcp`, offers hotspots, frames and capture comparison — [GitHub](https://github.com/HTRMC/tracy-mcp)
- `tracy-import-chrome` converts Chrome JSON to `.tracy` — [manual source](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex). Version 0.14.1 dropped loading of pre-0.11 traces — [NEWS](https://github.com/wolfpld/tracy/blob/master/NEWS)

**Firefox Profiler and samply**
- `profiler-cli` (MPL-2.0, Node 24 or later) keeps a profile loaded in a daemon and prints hot functions, call trees and markers, with `--json`, limits, zoom and filters — [README](https://github.com/firefox-devtools/profiler/tree/main/profiler-cli)
- `--with-samply` symbolicates samply recordings — [README](https://github.com/firefox-devtools/profiler/tree/main/profiler-cli)
- On Linux samply collects only on-CPU samples, so waiting is invisible — [samply README](https://github.com/mstange/samply)
- Perfetto imports this JSON (samples and markers), but not its counters, and drops same-name markers that partly overlap on a thread — [Other formats](https://perfetto.dev/docs/getting-started/other-formats)

**Speedscope** (MIT)
- The file holds shared frames plus "evented" (balanced open/close) or "sampled" profiles with one unit each — [format specification](https://github.com/jlfwong/speedscope/blob/main/src/lib/file-format-spec.ts). It has no counters, flows or event arguments

**Common Trace Format**
- LTTng 2.15.0 (February 2026) made CTF 2 its default; Babeltrace 2 reads it since 2.1 — [LTTng announcement](https://lists.lttng.org/pipermail/lttng-dev/2026-February/031057.html)
- CTF is not in Perfetto's list of importable formats — [Other formats](https://perfetto.dev/docs/getting-started/other-formats)

**OTLP**
- The file exporter specification has status "Development": JSON lines, one signal type (traces, metrics or logs) per file — [OTLP file exporter](https://opentelemetry.io/docs/specs/otel/protocol/file-exporter/)
- A span has 16-byte and 8-byte IDs, nanosecond start and end, attributes, events and links; there is no thread field — [trace.proto](https://github.com/open-telemetry/opentelemetry-proto/blob/main/opentelemetry/proto/trace/v1/trace.proto). OTLP is not in Perfetto's list either — [Other formats](https://perfetto.dev/docs/getting-started/other-formats)

### Inferences
- samply answers "which function inside this span is slow"; spans answer "which frame, which thread, which item waited". The two can share a timeline, since Perfetto opens an archive of several traces.

### Gaps
- A search of Tracy's manual for flows found no arrows linking one item across threads; this is absence of evidence, not a documented limit.
- Whether a `.tracy` file cut mid-write opens was not established, nor whether Trace Compass reads CTF 2 today.

## Privacy and opening a local trace automatically

### Takeaway
ui.perfetto.dev processes the trace in the browser and uploads it only if the user confirms sharing. The exact UI can be self-hosted from a release zip, and an official script opens a local file in it.

### Cited Findings
- "The Perfetto UI is client-only"; posted traces "are not sent to any server" — [Deep linking](https://perfetto.dev/docs/visualization/deep-linking-to-perfetto-ui)
- Sharing uploads the trace after a confirmation: "The trace will be accessible by anybody with the permalink" — [trace_share_utils.ts](https://github.com/google/perfetto/blob/v60.0/ui/src/frontend/trace_share_utils.ts)
- Usage telemetry is on by default and can be turned off. It states that trace contents are not logged, and applies only on ui.perfetto.dev and localhost — [index.ts](https://github.com/google/perfetto/blob/main/ui/src/frontend/index.ts)
- Self-hosting: `perfetto-ui.zip` (18.0 MB in v60.0) is the deployed build; unzip it and serve it with any static server, for example `python3 -m http.server 8080` — [Embedding, self-hosting](https://perfetto.dev/docs/visualization/embedding-the-ui). It is attached to releases from v57.2 — [releases](https://github.com/google/perfetto/releases)
- `tools/open_trace_in_ui FILE` serves the file on `127.0.0.1:9001` and opens the UI on it. `--origin` selects another UI address, `-n` does not open a browser — [script](https://github.com/google/perfetto/blob/main/tools/open_trace_in_ui)
- The script uses port 9001 because it is "the only one allowed by the CSP" — [script](https://github.com/google/perfetto/blob/main/tools/open_trace_in_ui)
- A page on localhost can also send the trace by `postMessage`; `file://` pages cannot — [Deep linking](https://perfetto.dev/docs/visualization/deep-linking-to-perfetto-ui)
- URL parameters set the initial view: `visStart`/`visEnd`, `ts`/`dur` to select a slice, `query`, and `startupCommands` to pin tracks — [Deep linking](https://perfetto.dev/docs/visualization/deep-linking-to-perfetto-ui)
- samply: "All data is kept locally … until you choose to upload" — [README](https://github.com/mstange/samply)
- A Tracy capture stores source paths, user and computer name, and possibly source copies and screenshots; `tracy-update -s` strips much of it — [manual source](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex)

### Inferences
- An agent can hand the developer a link that opens on the exact slow frame, by filling `ts` and `dur` from its query.
- A command of ours can do what the script does: serve one file on 127.0.0.1:9001 with a CORS header, then open the browser.

### Gaps
- Whether current browsers show a permission prompt when ui.perfetto.dev fetches from 127.0.0.1 was not tested.

## What makes profiling output useful to an LLM agent

### Takeaway
The best evidence is Perfetto's own evaluation: capable models already write correct SQL, so the gains come from keeping the trace loaded, short instructions and ready-made queries. Raw traces should never enter the context.

### Cited Findings
**Perfetto's measured findings** — [skill CONTRIBUTING](https://github.com/google/perfetto/blob/main/ai/skills/CONTRIBUTING.md)
- With only the binary available, Opus answered nearly every test question correctly
- "Warm sessions are the single biggest efficiency win"; without guidance, agents re-parse the trace for every query
- An earlier version with mandatory setup, checklists and a report file made simple questions three times slower for the same answer
- Workflows that say "run this SQL file, then interpret these columns" are repeatable; "explore the heap" is not
- Without the skill, a weaker model invented a memory leak

**How they test it** — [evals README](https://github.com/google/perfetto/blob/main/ai/evals/README.md)
- Cases include trap traces with nothing to find, and questions where a wrong method gives a plausible wrong number
- A trial costs $0.1 to $3 with Opus

**Chrome DevTools (2026-01-30)** — [Efficient token usage](https://developer.chrome.com/blog/designing-devtools-efficient-token-usage)
- Raw traces are several megabytes of JSON and would exhaust the context
- They send a text summary first, then let the agent fetch details through narrow functions
- Repeated JSON keys were replaced by one line per node (`id;name;duration;selfTime;…`) with the format explained once. The post gives no overall percentage saved

**Tool output size**
- Claude Code limits tool responses to 25,000 tokens by default; Anthropic recommends filtering, pagination, truncation with guidance, and readable names over opaque IDs — [Writing tools for agents](https://www.anthropic.com/engineering/writing-tools-for-agents)

**Failure modes from practitioners** (lower-quality sources)
- Agents change code that was never hot, tune to the benchmark, or read a raw profile until the context fills — [developertoolkit.ai](https://developertoolkit.ai/en/claude-code/operate/performance/), seen only as a search summary
- Advice: give a top-20 self-time table and a baseline timing; re-measure yourself; parallel agents share the CPU and skew timings — [DEV Community](https://dev.to/gabrielanhaia/dont-tell-your-coding-agent-make-it-faster-hand-it-a-cpu-profile-49fi), whose author sells a related tool

**SQL traps to state in the instructions** — [querying.md](https://github.com/google/perfetto/blob/main/ai/skills/perfetto/infra-references/querying.md)
- `SPAN_JOIN` on overlapping spans silently gives wrong rows
- Slices with `dur = -1` need special handling
- Numeric IDs are not stable between runs, so report names

### Inferences
Suggested output for each capture:
1. The trace file.
2. A text summary of one or two screens: build and settings, duration, frame p50/p95/p99/max, top 20 spans by self time, busy share per thread, queue lengths, stage latencies, and the ten worst frames with timestamps.
3. A folder of tested `.sql` files, run by name.
4. A comparison mode for two captures that shows count, p50 and p99 with their differences, and marks changes inside run-to-run noise.

Also record what the capture does not contain (dropped events, no scheduling data, GPU timing off), so an agent reports a gap instead of guessing.

### Gaps
- No controlled study comparing summary tables, SQL access and raw data for the same profiling question was found.
- No published token counts for typical trace summaries were found.
