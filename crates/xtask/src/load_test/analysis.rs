//! What a load test's two JSON Lines files say (ADR 0030, step LT-7), without I/O: the
//! server's `metrics_file` rows (`interval`: counters and each tick phase's histogram as
//! `[µs, count]` pairs) and the bots' `stats_file` (its `end` row). The **plateau** is the
//! server's interval rows once every bot is connected, after a warm-up; its phase histograms
//! are merged exactly (the pairs are the histograms themselves) before any percentile is read.
//! A run passes only if the plateau is whole: every bot in game from its start to the end.

use crate::json::Json;

type Result<T> = std::result::Result<T, String>;

/// One tick at 30 Hz: no tick of the plateau may take longer.
pub const TICK_US: u64 = 33_334;
/// How late a tick may start (p99), a quarter of a tick: work alone hides a server that catches
/// up (coordinated omission). A starting value; the recorded runs that kept up are under 2 ms.
pub const LATENESS_P99_BUDGET_US: u64 = TICK_US / 4;
/// How much of its view a player may miss, in per mille of the send order (nearest first), in the
/// middle row of the plateau: for half of the players, and for all but one in a hundred. From the
/// runs of 2026-12-24 with 100 bots (ADR 0030): 0 for half of them, up to 438 for the hundredth
/// when all run apart in new land.
pub const VIEW_MISSING_P50_BUDGET: u64 = 100;
pub const VIEW_MISSING_P99_BUDGET: u64 = 600;

/// Below as many loaded chunks, what the server holds for its players and their links counts more
/// than the chunks, and the memory per chunk says nothing.
pub const MIN_CHUNKS_FOR_MEMORY: u64 = 20_000;

/// With fewer players, what the simulation costs without any of them is too large a share of it to
/// say what one costs.
pub const MIN_PLAYERS_FOR_COST: u64 = 50;

/// One merged phase: `(value µs, count)` pairs.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Distribution(Vec<(u64, u64)>);

impl Distribution {
    fn add(&mut self, pairs: &[Json]) -> Result<()> {
        for pair in pairs {
            let items = pair.as_array().ok_or("a histogram pair is not an array")?;
            let number = |i: usize| {
                items
                    .get(i)
                    .and_then(Json::as_f64)
                    .and_then(whole)
                    .ok_or("a histogram pair is not two whole numbers")
            };
            self.0.push((number(0)?, number(1)?));
        }
        Ok(())
    }

    pub fn samples(&self) -> u64 {
        self.0.iter().map(|&(_, count)| count).sum()
    }

    /// `None` when empty.
    pub fn mean(&self) -> Option<f64> {
        let samples = self.samples();
        let sum: f64 = (self.0.iter())
            .map(|&(value, count)| value as f64 * count as f64)
            .sum();
        (samples > 0).then(|| sum / samples as f64)
    }

    /// The smallest value at least `quantile` of the samples reach (nearest rank); 0 when
    /// empty.
    pub fn quantile(&self, quantile: f64) -> u64 {
        let mut sorted = self.0.clone();
        sorted.sort_unstable();
        let total = self.samples();
        if total == 0 {
            return 0;
        }
        // Rank in 1..=total; exact for any realistic sample count.
        let rank = ((quantile * total as f64).ceil() as u64).clamp(1, total);
        let mut seen = 0;
        for (value, count) in sorted {
            seen += count;
            if seen >= rank {
                return value;
            }
        }
        0
    }

    pub fn max(&self) -> u64 {
        self.0.iter().map(|&(value, _)| value).max().unwrap_or(0)
    }
}

/// A JSON number that is a whole, non-negative value.
fn whole(value: f64) -> Option<u64> {
    let as_int = value as u64;
    (value >= 0.0 && value.fract() == 0.0 && value < 1.8e19).then_some(as_int)
}

fn number(row: &Json, key: &str) -> u64 {
    row.get(key)
        .and_then(Json::as_f64)
        .and_then(whole)
        .unwrap_or(0)
}

/// The plateau of a server's metrics file.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ServerPlateau {
    /// Interval rows in the plateau.
    pub rows: u64,
    /// The players of the plateau: every bot.
    pub players: u64,
    pub total: Distribution,
    pub simulation: Distribution,
    pub lateness: Distribution,
    pub replication: Distribution,
    pub update: Distribution,
    pub send: Distribution,
    /// The largest per-link chunk bytes of any interval (one second by default) at p50 and p99.
    pub link_bytes_p50_max: u64,
    pub link_bytes_p99_max: u64,
    /// The bytes of all the packets a link gets in an interval, at p50 and p99 of the links: the
    /// middle one of the plateau's rows.
    pub packet_bytes_p50: Option<u64>,
    pub packet_bytes_p99: Option<u64>,
    /// The share of its view a link misses, in per mille, at p50 and p99 of the links: the middle
    /// one of the plateau's rows. `None` when a row lacks it (a server of before).
    pub view_missing_p50: Option<u64>,
    pub view_missing_p99: Option<u64>,
    pub db_pending_max: u64,
    /// Sends the database queue refused during the plateau.
    pub db_full_sends: u64,
    pub slow_ticks: u64,
    pub private_bytes_max: u64,
    pub working_set_max: u64,
    pub chunks_loaded_max: u64,
    /// The memory in RAM beyond the server's first row, by loaded chunk, at the plateau's end.
    /// `None` below [`MIN_CHUNKS_FOR_MEMORY`].
    pub memory_per_chunk: Option<u64>,
}

/// The interval rows of the last run in `text` (the server's `metrics_file` or the bots'
/// `stats_file`) whose number `playing` is at least `bots`, the first `warmup_rows` of them
/// left out.
pub fn plateau_rows(text: &str, playing: &str, bots: u64, warmup_rows: usize) -> Result<Vec<Json>> {
    let mut rows = interval_rows(text)?;
    rows.retain(|row| number(row, playing) >= bots);
    rows.drain(..warmup_rows.min(rows.len()));
    Ok(rows)
}

/// The interval rows of the last run in `text`.
fn interval_rows(text: &str) -> Result<Vec<Json>> {
    let mut rows = Vec::new();
    for (number_line, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row =
            Json::parse(line).map_err(|e| format!("metrics line {}: {e}", number_line + 1))?;
        match row.get("kind").and_then(Json::as_str) {
            // A new run in the same file: only the last one counts.
            Some("header") => rows.clear(),
            Some("interval") => rows.push(row),
            _ => {}
        }
    }
    Ok(rows)
}

/// The middle value, the lower of the two for an even count.
fn middle(mut values: Vec<u64>) -> Option<u64> {
    values.sort_unstable();
    values.get(values.len().saturating_sub(1) / 2).copied()
}

/// Reads `text`, the server's `metrics_file`: its plateau with `bots` clients.
pub fn server_plateau(text: &str, bots: u64, warmup_rows: usize) -> Result<ServerPlateau> {
    let mut plateau = ServerPlateau {
        players: bots,
        ..ServerPlateau::default()
    };
    let mut first_full_sends = None;
    let (mut missing_p50, mut missing_p99) = (Vec::new(), Vec::new());
    let (mut packets_p50, mut packets_p99) = (Vec::new(), Vec::new());
    let working_set = |row: &Json| {
        let memory = row.get("memory");
        memory.map_or(0, |memory| number(memory, "working_set_bytes"))
    };
    let at_start = interval_rows(text)?.first().map_or(0, working_set);
    for row in &plateau_rows(text, "clients", bots, warmup_rows)? {
        plateau.rows += 1;
        let phases = row.get("phases").ok_or("an interval row without phases")?;
        for (name, target) in [
            ("total", &mut plateau.total),
            ("simulation", &mut plateau.simulation),
            ("lateness", &mut plateau.lateness),
            ("replication", &mut plateau.replication),
            ("update", &mut plateau.update),
            ("send", &mut plateau.send),
        ] {
            let values = phases
                .get(name)
                .and_then(|phase| phase.get("values"))
                .and_then(Json::as_array)
                .ok_or_else(|| format!("phase {name} without values"))?;
            target.add(values)?;
        }
        let links = row.get("chunk_bytes_per_link");
        let link = |key: &str| links.map_or(0, |links| number(links, key));
        plateau.link_bytes_p50_max = plateau.link_bytes_p50_max.max(link("p50"));
        plateau.link_bytes_p99_max = plateau.link_bytes_p99_max.max(link("p99"));
        if let Some(missing) = row.get("view_missing_per_link") {
            missing_p50.push(number(missing, "p50"));
            missing_p99.push(number(missing, "p99"));
        }
        if let Some(packets) = row.get("packet_bytes_per_link") {
            packets_p50.push(number(packets, "p50"));
            packets_p99.push(number(packets, "p99"));
        }
        let chunks = number(row, "chunks_loaded");
        plateau.chunks_loaded_max = plateau.chunks_loaded_max.max(chunks);
        plateau.memory_per_chunk = (chunks >= MIN_CHUNKS_FOR_MEMORY)
            .then(|| working_set(row).saturating_sub(at_start) / chunks);
        plateau.db_pending_max = plateau.db_pending_max.max(number(row, "db_pending"));
        let full = number(row, "db_full_sends");
        let first = *first_full_sends.get_or_insert(full);
        plateau.db_full_sends = full.saturating_sub(first);
        plateau.slow_ticks = number(row, "slow_ticks");
        if let Some(memory) = row.get("memory") {
            plateau.private_bytes_max = plateau
                .private_bytes_max
                .max(number(memory, "private_bytes"));
        }
        plateau.working_set_max = plateau.working_set_max.max(working_set(row));
    }
    if packets_p50.len() as u64 == plateau.rows {
        plateau.packet_bytes_p50 = middle(packets_p50);
        plateau.packet_bytes_p99 = middle(packets_p99);
    }
    if missing_p50.len() as u64 == plateau.rows {
        plateau.view_missing_p50 = middle(missing_p50);
        plateau.view_missing_p99 = middle(missing_p99);
    }
    Ok(plateau)
}

/// The bots' side, from their stats file: its last `end` row, and what its interval rows say of
/// the bots that left.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BotsEnd {
    /// Bots that were in game at some time.
    pub joined: u64,
    /// Bots in game at the end.
    pub in_game: u64,
    /// Interval rows with fewer bots in game than in an earlier one.
    pub rows_with_bots_gone: u64,
    pub refused: u64,
    pub failed: u64,
    pub saturated: bool,
    pub thread_failures: u64,
    pub join_p99_ms: u64,
    pub edits_accepted: u64,
    pub edits_rejected: u64,
}

/// Counts the interval rows after which bots were missing: a bot that leaves never comes back
/// (`game_bots`), and [`plateau_rows`] drops those rows, the ones a falling server writes.
fn rows_with_bots_gone(text: &str) -> Result<u64> {
    let mut most = 0;
    let mut gone = 0;
    for row in &interval_rows(text)? {
        let in_game = number(row, "in_game");
        most = most.max(in_game);
        gone += u64::from(in_game < most);
    }
    Ok(gone)
}

pub fn bots_end(text: &str) -> Result<BotsEnd> {
    let mut end = None;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let row = Json::parse(line).map_err(|e| format!("bots stats: {e}"))?;
        if row.get("kind").and_then(Json::as_str) == Some("end") {
            end = Some(row);
        }
    }
    let row = end.ok_or("the bots' stats file has no end row: did the bots finish?")?;
    Ok(BotsEnd {
        joined: number(&row, "joined"),
        in_game: number(&row, "in_game"),
        rows_with_bots_gone: rows_with_bots_gone(text)?,
        refused: number(&row, "refused"),
        failed: number(&row, "failed"),
        saturated: row.get("saturated").and_then(Json::as_bool).unwrap_or(true),
        thread_failures: number(&row, "thread_failures"),
        join_p99_ms: number(&row, "join_p99_ms"),
        edits_accepted: number(&row, "edits_accepted"),
        edits_rejected: number(&row, "edits_rejected"),
    })
}

/// The rows a whole plateau has at least: half of what the run leaves after its warm-up, the bots
/// taking a while to join. One row a second (`server_ron`).
pub fn least_rows(seconds: u32, warmup_seconds: u32) -> u64 {
    u64::from(seconds.saturating_sub(warmup_seconds) / 2).max(1)
}

impl ServerPlateau {
    /// The numbers `perf/budgets.json` holds a load test to, by their names there.
    pub fn judged(&self) -> [(&'static str, Option<f64>); 3] {
        let tick = self.total.quantile(0.99) as f64 / 1_000.0;
        let simulation = (self.players >= MIN_PLAYERS_FOR_COST)
            .then(|| self.simulation.mean())
            .flatten();
        [
            ("tick_p99_ms", Some(tick)),
            (
                "memory_per_chunk_bytes",
                self.memory_per_chunk.map(|bytes| bytes as f64),
            ),
            (
                "simulation_us_per_player",
                simulation.map(|mean| mean / self.players as f64),
            ),
        ]
    }
}

/// The pass rule but for the budgets ([`ServerPlateau::judged`]): every check that failed, by name;
/// empty means the run passed.
pub fn failures(bots: u64, plateau: &ServerPlateau, end: &BotsEnd, min_rows: u64) -> Vec<String> {
    let mut failed = Vec::new();
    let mut check = |ok: bool, what: String| {
        if !ok {
            failed.push(what);
        }
    };
    check(
        plateau.rows >= min_rows,
        format!(
            "plateau rows {} < {min_rows} (not every bot connected long enough)",
            plateau.rows
        ),
    );
    check(
        plateau.total.max() <= TICK_US,
        format!(
            "a tick took {} µs > one tick ({TICK_US} µs)",
            plateau.total.max()
        ),
    );
    check(
        plateau.lateness.quantile(0.99) <= LATENESS_P99_BUDGET_US,
        format!(
            "tick lateness p99 {} µs > {LATENESS_P99_BUDGET_US} µs",
            plateau.lateness.quantile(0.99)
        ),
    );
    check(
        plateau.lateness.max() <= TICK_US,
        format!(
            "a tick started {} µs late > one tick ({TICK_US} µs)",
            plateau.lateness.max()
        ),
    );
    for (share, missing, budget) in [
        ("p50", plateau.view_missing_p50, VIEW_MISSING_P50_BUDGET),
        ("p99", plateau.view_missing_p99, VIEW_MISSING_P99_BUDGET),
    ] {
        let missing_text = missing.map_or("not measured".to_owned(), |missing| {
            format!("{missing} ‰ > {budget} ‰")
        });
        check(
            missing.is_some_and(|missing| missing <= budget),
            format!("chunks not delivered, {share} of the players' views: {missing_text}"),
        );
    }
    check(
        end.joined == bots,
        format!("joined {} of {bots} bots", end.joined),
    );
    check(
        end.in_game == bots,
        format!("{} of {bots} bots in game at the end", end.in_game),
    );
    check(
        end.rows_with_bots_gone == 0,
        format!(
            "bots gone during {} seconds of the run",
            end.rows_with_bots_gone
        ),
    );
    check(end.refused == 0, format!("{} bots refused", end.refused));
    check(
        end.failed == 0,
        format!("{} bots failed to start", end.failed),
    );
    check(
        end.thread_failures == 0,
        format!("{} bot threads failed", end.thread_failures),
    );
    check(
        !end.saturated,
        "the bots' threads fell behind: this measured the bots' machine".to_owned(),
    );
    check(
        plateau.db_full_sends == 0,
        format!("the database queue refused {} sends", plateau.db_full_sends),
    );
    failed
}
