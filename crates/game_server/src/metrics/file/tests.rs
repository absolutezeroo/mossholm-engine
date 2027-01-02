//! The metrics file on a headless app, with in-memory writers: the rows and their contents, a
//! stalled writer that never holds the tick up, a writer that fails, the file itself.

use crate::realm::MainState as _;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::*;
use crate::mechanisms::BlockCounters;

/// What the writer thread wrote, shared with the test.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .expect("not poisoned")
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Shared {
    fn rows(&self) -> Vec<Value> {
        let bytes = self.0.lock().expect("not poisoned").clone();
        String::from_utf8(bytes)
            .expect("UTF-8")
            .lines()
            .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
            .collect()
    }
}

/// A writer that waits, at its first write, until the test lets it go: a stalled disk.
struct Stalled(Mutex<std::sync::mpsc::Receiver<()>>);

impl Write for Stalled {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // Released (or the test ended): write normally from then on.
        let _ = self.0.lock().expect("not poisoned").recv();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A writer whose every write fails: a full disk.
struct Failing;

impl Write for Failing {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("disk full"))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The metrics alone with a metrics file on `out`, a row every `interval_ticks` ticks.
fn app(out: Box<dyn Write + Send>, interval_ticks: u32, queue_rows: usize) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::metrics::plugin));
    install(&mut app, out, interval_ticks, queue_rows, Header::bare()).expect("thread started");
    app
}

fn file(app: &App) -> &MetricsFile {
    app.world().resource::<MetricsFile>()
}

#[test]
fn a_run_writes_a_header_its_intervals_and_an_end() {
    let out = Shared::default();
    let mut app = app(Box::new(out.clone()), 3, QUEUE_ROWS);
    for _ in 0..7 {
        app.update();
    }
    write_end(app.world_mut());
    // Dropping the app closes the queue and waits for the writer.
    drop(app);
    let rows = out.rows();
    let kinds: Vec<&str> = rows
        .iter()
        .map(|row| row["kind"].as_str().expect("a kind"))
        .collect();
    assert_eq!(kinds, ["header", "interval", "interval", "end"]);
    assert_eq!(rows[0]["format"], FORMAT_VERSION);
    for interval in &rows[1..3] {
        let total = &interval["phases"]["total"];
        // Each interval holds its own three ticks: the histograms start again after a row.
        assert_eq!(total["samples"], 3, "{interval}");
        let counted: u64 = total["values"]
            .as_array()
            .expect("values")
            .iter()
            .map(|pair| pair[1].as_u64().expect("a count"))
            .sum();
        assert_eq!(counted, 3, "the values are the whole histogram");
        assert_eq!(interval["dropped_rows"], 0);
        assert_eq!(
            interval["phases"].as_object().expect("phases").len(),
            TickPhase::ALL.len()
        );
    }
    assert_eq!(rows[1]["ticks"], 3);
    assert_eq!(rows[2]["ticks"], 6);
    let end = &rows[3];
    assert_eq!(end["ticks"], 7);
    assert_eq!(end["phases"]["total"]["samples"], 7);
    // The first tick has no period: six of seven.
    assert_eq!(end["phases"]["period"]["samples"], 6);
}

/// What reads the file (`cargo xtask load-test`) names the block mechanisms' counters as the row's own.
#[test]
fn the_block_counters_are_the_rows_own() {
    let out = Shared::default();
    let mut app = app(Box::new(out.clone()), 1, QUEUE_ROWS);
    let mut updates = crate::mechanisms::BlockUpdates::default();
    updates.broken = 4;
    updates.flow.steps = 7;
    app.insert_main(updates)
        .init_main::<crate::realm::RealmBlocks>();
    app.update();
    drop(app);
    let rows = out.rows();
    let interval = &rows[1];
    assert_eq!(interval["kind"], "interval");
    assert_eq!(interval["blocks_broken"], 4);
    assert_eq!(interval["fluid_steps"], 7);
    let names = serde_json::to_value(BlockCounters::default()).expect("numbers");
    for name in names.as_object().expect("a struct").keys() {
        assert!(interval[name].is_u64(), "{name}");
    }
}

/// A reader finds a column by its name, in files written by other builds: a name never changes nor goes, and a new
/// one is added here.
#[test]
fn an_interval_row_has_these_columns() {
    let out = Shared::default();
    let mut app = app(Box::new(out.clone()), 1, QUEUE_ROWS);
    app.update();
    drop(app);
    let rows = out.rows();
    let blocks = serde_json::to_value(BlockCounters::default()).expect("numbers");
    let blocks = blocks.as_object().expect("a struct");
    let mut columns: Vec<&str> = (rows[1].as_object().expect("a row").keys())
        .map(String::as_str)
        .filter(|name| !blocks.contains_key(*name))
        .collect();
    columns.sort_unstable();
    let expected = [
        "acks_dropped",
        "bytes_sent",
        "chunk_bytes_per_link",
        "chunk_loads_failed",
        "chunks_generated",
        "chunks_generating",
        "chunks_in_flight",
        "chunks_loaded",
        "chunks_quarantined",
        "chunks_read",
        "chunks_sent",
        "clients",
        "collapses_cells",
        "collapses_made",
        "creatures",
        "creatures_moving",
        "db_full_sends",
        "db_pending",
        "dropped_rows",
        "edit_requests_dropped",
        "edits_accepted",
        "edits_rejected",
        "far_builds",
        "far_tile_bytes",
        "far_tiles_built",
        "far_tiles_cached",
        "far_tiles_sent",
        "inputs_rejected",
        "interest_hidden",
        "interest_queued",
        "interest_received",
        "interest_shown",
        "joins_refused",
        "kind",
        "lying",
        "lying_moving",
        "memory",
        "packet_bytes_per_link",
        "phases",
        "players_joining",
        "players_online",
        "realms",
        "realms_ended",
        "realms_made",
        "slow_ticks",
        "system_failures",
        "t_ms",
        "throttled_links",
        "tick",
        "ticks",
        "view_missing_per_link",
        "visible_pairs",
        "world_clock",
    ];
    assert_eq!(columns, expected);
}

#[test]
fn a_stalled_writer_never_holds_the_tick_up() {
    let (release, wait): (Sender<()>, _) = std::sync::mpsc::channel();
    let mut app = app(Box::new(Stalled(Mutex::new(wait))), 1, 1);
    // Declared after the app, so dropped before it even when an assertion fails: the writer
    // is released before the app's drop waits for it (else a failure would hang the test).
    let release = release;
    // The writer takes the header and stalls on it; the queue holds one row; the tick goes on
    // and drops the rest. With a blocking send this loop would never end.
    for _ in 0..10 {
        app.update();
    }
    let dropped = file(&app).dropped_rows();
    // Nine if the writer had already taken the header off the queue, ten if not yet.
    assert!((9..=10).contains(&dropped), "{dropped}");
    // Every row the queue still holds is written once the disk comes back.
    drop(release);
    drop(app);
}

#[test]
fn a_failed_write_stops_the_file_and_the_rows_are_counted() {
    let mut app = app(Box::new(Failing), 1, QUEUE_ROWS);
    // The header's write fails: the writer stops and closes its end of the queue.
    let started = Instant::now();
    while !file(&app).writer_stopped() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the writer never stopped"
        );
        std::thread::yield_now();
    }
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(file(&app).dropped_rows(), 3);
    write_end(app.world_mut());
    assert_eq!(file(&app).dropped_rows(), 4);
}

#[test]
fn the_file_is_appended_never_truncated() {
    let temp = crate::test_support::TempDir::new("metrics", "append");
    let path = temp.0.join("metrics.jsonl");
    std::fs::write(&path, "{\"kind\":\"earlier run\"}\n").expect("written");
    let out = open(&path).expect("opened");
    let mut app = app(Box::new(out), 1, QUEUE_ROWS);
    app.update();
    drop(app);
    let text = std::fs::read_to_string(&path).expect("read");
    let kinds: Vec<String> = text
        .lines()
        .map(|line| {
            let row: Value = serde_json::from_str(line).expect("JSON");
            row["kind"].as_str().expect("a kind").to_owned()
        })
        .collect();
    assert_eq!(kinds, ["earlier run", "header", "interval"]);
}

#[test]
fn a_file_that_cannot_be_opened_is_an_error() {
    let temp = crate::test_support::TempDir::new("metrics", "missing");
    let path = temp.0.join("no such folder").join("metrics.jsonl");
    assert!(matches!(open(&path), Err(MetricsFileError::Open { .. })));
}

#[test]
fn a_server_without_a_metrics_file_writes_nothing() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::metrics::plugin));
    app.update();
    assert!(app.world().get_resource::<MetricsFile>().is_none());
    // The end of the run still works without a file.
    crate::metrics::end_of_run(app.world_mut());
}

#[test]
fn link_bytes_are_a_nearest_rank_distribution() {
    assert_eq!(LinkSpread::of(Vec::new()), LinkSpread::default());
    let one = LinkSpread::of(vec![5]);
    assert_eq!((one.links, one.p50, one.p99, one.max), (1, 5, 5, 5));
    let hundred: Vec<u64> = (1..=100).collect();
    let spread = LinkSpread::of(hundred);
    assert_eq!(
        (spread.links, spread.p50, spread.p99, spread.max),
        (100, 50, 99, 100)
    );
}

#[test]
fn each_row_counts_the_bytes_each_link_got_during_its_interval() {
    use crate::streaming::{ChunkStream, StreamingLimits};

    let out = Shared::default();
    let mut app = app(Box::new(out.clone()), 1, QUEUE_ROWS);
    let stream = |bytes: u64| {
        let mut stream = ChunkStream::new(&StreamingLimits::default());
        stream.sent_bytes = bytes;
        stream
    };
    let first = app.world_mut().spawn(stream(100)).id();
    app.world_mut().spawn(stream(300));
    app.update();
    app.world_mut()
        .get_mut::<ChunkStream>(first)
        .expect("spawned")
        .sent_bytes = 400;
    app.update();
    drop(app);
    let rows = out.rows();
    let per_link = |row: &Value| {
        let bytes = &row["chunk_bytes_per_link"];
        (
            bytes["links"].clone(),
            bytes["p50"].clone(),
            bytes["max"].clone(),
        )
    };
    // Since they connected: 100 and 300.
    assert_eq!(per_link(&rows[1]), (2.into(), 100.into(), 300.into()));
    // Then only what each got since the last row: 300 and 0.
    assert_eq!(per_link(&rows[2]), (2.into(), 0.into(), 300.into()));
}

/// Failed before: a run whose players waited for their chunks could not be told from
/// one that delivered them.
#[test]
fn a_row_says_how_much_of_its_view_each_link_misses() {
    use crate::streaming::{ChunkStream, StreamingLimits};
    let out = Shared::default();
    let mut app = app(Box::new(out.clone()), 1, QUEUE_ROWS);
    app.world_mut()
        .spawn(ChunkStream::new(&StreamingLimits::default()));
    app.update();
    drop(app);
    let missing = &out.rows()[1]["view_missing_per_link"];
    assert_eq!(
        (&missing["links"], &missing["p50"]),
        (&1.into(), &1000.into())
    );
}

#[test]
fn rows_carry_the_process_memory_where_it_can_be_read() {
    let out = Shared::default();
    let mut app = app(Box::new(out.clone()), 1, QUEUE_ROWS);
    app.update();
    write_end(app.world_mut());
    drop(app);
    let rows = out.rows();
    for row in &rows[1..] {
        let memory = &row["memory"];
        if sysinfo::IS_SUPPORTED_SYSTEM {
            let working_set = memory["working_set_bytes"].as_u64().expect("a size");
            let private = memory["private_bytes"].as_u64().expect("a size");
            // A running test process holds at least a megabyte of each.
            assert!(working_set > 1 << 20, "{memory}");
            assert!(private > 1 << 20, "{memory}");
        } else {
            assert!(memory.is_null(), "{memory}");
        }
    }
}

#[test]
fn dropping_the_file_never_waits_long_for_a_stalled_writer() {
    let (release, wait): (Sender<()>, _) = std::sync::mpsc::channel();
    let app = app(Box::new(Stalled(Mutex::new(wait))), 1, QUEUE_ROWS);
    // Released only after the drop: the writer is stuck on the header the whole time.
    let release = release;
    let started = Instant::now();
    drop(app);
    let took = started.elapsed();
    // The bound plus a generous margin for a loaded machine; a join without a bound would
    // never return here.
    assert!(took >= WRITER_JOIN_TIMEOUT, "{took:?}");
    assert!(
        took < WRITER_JOIN_TIMEOUT + Duration::from_secs(10),
        "{took:?}"
    );
    drop(release);
}

#[test]
fn no_interval_row_is_written_while_the_server_stops() {
    let out = Shared::default();
    let mut app = app(Box::new(out.clone()), 1, QUEUE_ROWS);
    app.update();
    write_end(app.world_mut());
    // The stopping frames run after the `end` row.
    app.insert_resource(crate::schedule::Stopping);
    app.update();
    app.update();
    drop(app);
    let kinds: Vec<String> = out
        .rows()
        .iter()
        .map(|row| row["kind"].as_str().expect("a kind").to_owned())
        .collect();
    assert_eq!(kinds, ["header", "interval", "end"]);
}

/// Every channel's bytes, not the chunks' alone: replication had no number (audit 2,
/// PERFORMANCE-04).
#[test]
fn a_row_counts_every_packet_of_each_link_during_its_interval() {
    use crate::streaming::{ChunkStream, StreamingLimits};

    let out = Shared::default();
    let mut app = app(Box::new(out.clone()), 2, QUEUE_ROWS);
    let mut link = Link::default();
    link.send(vec![0_u8; 700].into());
    link.send(vec![0_u8; 300].into());
    let link = app
        .world_mut()
        .spawn((link, ChunkStream::new(&StreamingLimits::default())))
        .id();
    // Nothing takes the packets away here: each update counts them again.
    for _ in 0..4 {
        app.update();
    }
    let mut link = app.world_mut().get_mut::<Link>(link).expect("the link");
    let queue: Vec<usize> = link.send.drain().map(|packet| packet.len()).collect();
    assert_eq!(queue, [700, 300], "counted, in the order they were queued");
    drop(app);
    let rows = out.rows();
    let sent = |row: usize| rows[row]["packet_bytes_per_link"]["max"].as_u64().unwrap();
    assert_eq!(sent(1), 2_000, "{}", rows[1]);
    assert_eq!(sent(2), 2_000, "only since the last row");
    assert_eq!(rows[2]["packet_bytes_per_link"]["links"], 1);
}

/// On Linux `private_bytes` was the virtual size: 1,142 MiB for a server holding 80.
#[test]
fn a_linux_process_private_memory_is_its_anonymous_pages() {
    let status = "Name:\tserver\nVmSize:\t 1169408 kB\nVmRSS:\t   81920 kB\nRssAnon:\t   61440 kB\n\
                  RssFile:\t   20480 kB\nVmSwap:\t    1024 kB\n";
    assert_eq!(private_bytes(status), Some(62_464 * 1024));
    assert_eq!(private_bytes("Name:\tserver\n"), None);
    let sampled = MemorySampler::new().sample().expect("this process");
    assert!(sampled.private_bytes > 0);
    if cfg!(target_os = "linux") {
        assert!(sampled.private_bytes < 64 * sampled.working_set_bytes.max(1));
    }
}

/// A server with many realms writes as much as one with a few.
#[test]
fn the_realms_that_keep_the_most_columns_have_a_row_each() {
    use game_persistence::RealmId;
    use game_worldgen::ColumnShare;

    let used = |number: u32| RealmUse {
        number: RealmId::new(number).unwrap_or(RealmId::MAIN),
        name: format!("a:{number}"),
        key: String::new(),
        players: 1,
        chunks: 10,
        columns: ColumnShare {
            held: number as usize,
            ..ColumnShare::default()
        },
    };
    let few = RealmRow::all((0..8).map(used).collect());
    assert_eq!(few.len(), 8);
    assert_eq!(few[0].name.as_deref(), Some("a:7"));
    let many = RealmRow::all((0..20).map(used).collect());
    assert_eq!(many.len(), 9);
    let others = many.last().unwrap();
    assert_eq!((&others.name, others.realms), (&None, 12));
    assert_eq!((others.players, others.chunks), (12, 120));
    assert_eq!(others.columns, (0..12).sum::<usize>());
}
