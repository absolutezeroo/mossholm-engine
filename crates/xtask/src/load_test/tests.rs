//! The load test's pure parts: options, the run's server.ron and bot flags, the affinity
//! masks, and the analysis of both JSON Lines files on fixtures.

use super::analysis::{self, TICK_US};
use super::*;

fn args(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

#[test]
fn options_are_read_and_checked() {
    let options = parse_args(&args(
        "--bots 200 --threads 8 --seconds 300 --label crowd-1",
    ))
    .unwrap();
    assert_eq!(
        (options.bots, options.threads, options.seconds),
        (200, 8, 300)
    );
    assert_eq!(options.label, "crowd-1");
    assert!(parse_args(&args("--bots 0")).is_err());
    assert!(parse_args(&args("--bots 1025")).is_err());
    assert!(parse_args(&args("--seconds 10 --warmup 10")).is_err());
    assert!(parse_args(&args("--label a/b")).is_err());
    assert!(parse_args(&args("--what")).is_err());
}

/// The bots start in the run folder: a path relative to where the command was typed, as in the
/// usage lines of `config/load-test/*.ron`, would name no file there.
#[test]
fn the_bots_get_their_config_by_an_absolute_path() {
    let relative = Path::new("config/load-test/crowd.ron");
    let options = parse_args(&args("--bots-config config/load-test/crowd.ron")).unwrap();
    let bots = bots_args(&options);
    let flag = bots.iter().position(|arg| arg == "--config").unwrap();
    let given = Path::new(&bots[flag + 1]);
    assert!(given.is_absolute(), "{}", given.display());
    assert_eq!(given, std::env::current_dir().unwrap().join(relative));
}

#[test]
fn a_missing_bots_config_stops_the_run_at_once() {
    let error = run(&args("--dry-run --bots-config no/such/file.ron")).unwrap_err();
    assert!(error.contains("--bots-config: no file"), "{error}");
}

#[test]
fn the_runs_server_ron_fits_its_bots() {
    let options = Options {
        bots: 1_000,
        ..Options::default()
    };
    let ron = server_ron(&options, None);
    assert!(
        !ron.contains("allow_cheats") && !ron.contains("mode:"),
        "{ron}"
    );
    let asked = server_ron(&options, Some(&scenario("a")));
    assert!(
        asked.ends_with(
            "\n    allow_cheats: true,\n    mode: \"ns:free\",\n    packs: [\"ns\"],\n    some_most: 3,\n)\n"
        ),
        "{asked}"
    );
    assert!(ron.contains("max_players: 1008,"), "{ron}");
    // The server refuses a queue smaller than generation_max_tasks (128) + max_players:
    // (1,024 + 1,008) rounded up to a power of two.
    assert!(ron.contains("db_queue_capacity: 2048,"), "{ron}");
    assert!(ron.contains("bind_addr: \"127.0.0.1:5100\","), "{ron}");
    assert!(
        ron.contains("metrics_file: \"server-metrics.jsonl\","),
        "{ron}"
    );
    let capped = server_ron(
        &Options {
            bots: 1_024,
            ..Options::default()
        },
        false,
        "",
    );
    assert!(capped.contains("max_players: 1024,"), "{capped}");
    let flags = bots_args(&options).join(" ");
    assert!(flags.contains("--bots 1000") && flags.contains("--stats-file bots-stats.jsonl"));
}

/// Failed before on Linux, which numbers the second thread of every core after the first of all:
/// the server and the bots each had one thread of the same eight cores.
#[test]
fn server_and_bots_never_share_a_physical_core() {
    let linux = |cpu: u32| Some(format!("{},{}\n", cpu % 8, cpu % 8 + 8));
    let cores = physical_cores(16, linux);
    assert_eq!(cores.len(), 8);
    assert_eq!(affinity_masks(&cores), (0x0F0F, 0xF0F0));
    let paired = |cpu: u32| Some(format!("{}-{}", cpu - cpu % 2, cpu - cpu % 2 + 1));
    assert_eq!(
        affinity_masks(&physical_cores(16, paired)),
        (0x00FF, 0xFF00)
    );
    // Cores with one thread, beside cores with two.
    let mixed = |cpu: u32| {
        Some(if cpu < 2 {
            "0-1".to_owned()
        } else {
            cpu.to_string()
        })
    };
    assert_eq!(physical_cores(4, mixed), [vec![0, 1], vec![2], vec![3]]);

    // Windows says nothing here, and numbers a core's threads side by side.
    let unknown = |_: u32| None;
    assert_eq!(
        affinity_masks(&physical_cores(16, unknown)),
        (0x00FF, 0xFF00)
    );
    assert_eq!(affinity_masks(&physical_cores(2, unknown)), (0b01, 0b10));
    assert_eq!(affinity_masks(&physical_cores(1, unknown)), (0b01, 0b10));
    let (server, bots) = affinity_masks(&physical_cores(64, unknown));
    assert_eq!((server & bots, server | bots), (0, u64::MAX));
}

/// An interval row: `clients` connected, every phase with these `[µs, count]` values.
fn interval(clients: u64, total: &str, full_sends: u64) -> String {
    let phase = |values: &str| format!("{{\"samples\":1,\"values\":{values}}}");
    format!(
        "{{\"kind\":\"interval\",\"clients\":{clients},\"db_pending\":3,\"db_full_sends\":{full_sends},\
         \"slow_ticks\":0,\"chunk_bytes_per_link\":{{\"links\":{clients},\"p50\":100,\"p99\":900,\"max\":1000}},\
         \"view_missing_per_link\":{{\"links\":{clients},\"p50\":100,\"p99\":300,\"max\":400}},\
         \"memory\":{{\"working_set_bytes\":1048576,\"private_bytes\":2097152}},\
         \"phases\":{{\"total\":{t},\"simulation\":{z},\"lateness\":{z},\"replication\":{z},\"update\":{z},\"send\":{z}}}}}",
        t = phase(total),
        z = phase("[[1,30]]"),
    )
}

#[test]
fn the_plateau_merges_the_rows_with_every_bot_after_the_warm_up() {
    let text = [
        "{\"kind\":\"header\"}".to_owned(),
        interval(10, "[[50000,30]]", 0),
        "{\"kind\":\"header\"}".to_owned(),
        // Ramping up: not the plateau.
        interval(4, "[[40000,30]]", 0),
        // Warm-up row of the plateau, left out.
        interval(10, "[[39000,30]]", 0),
        interval(10, "[[5000,29],[20000,1]]", 2),
        interval(10, "[[6000,30]]", 2),
    ]
    .join("\n");
    let plateau = analysis::server_plateau(&text, 10, 1).unwrap();
    assert_eq!(plateau.rows, 2);
    assert_eq!(plateau.total.samples(), 60);
    // Sorted: 29 at 5 ms, 30 at 6 ms, 1 at 20 ms. The 30th of 60 is 6 ms; the 99th
    // percentile (rank 60) is the one slow tick.
    assert_eq!(plateau.total.quantile(0.5), 6000);
    assert_eq!(plateau.total.quantile(0.99), 20_000);
    assert_eq!(plateau.total.max(), 20_000);
    assert_eq!(plateau.link_bytes_p99_max, 900);
    assert_eq!(
        plateau.db_full_sends, 0,
        "refusals before the plateau do not count"
    );
    assert_eq!(plateau.private_bytes_max, 2_097_152);
}

/// The bots' file of a run: a row for each number of bots in game, then the end with `in_game`.
fn bots_file(in_game_rows: &[u64], in_game: u64) -> String {
    let mut text = "{\"kind\":\"header\"}\n".to_owned();
    for row in in_game_rows {
        text.push_str(&format!("{{\"kind\":\"interval\",\"in_game\":{row}}}\n"));
    }
    text.push_str(&format!(
        "{{\"kind\":\"end\",\"joined\":10,\"in_game\":{in_game},\"refused\":0,\"failed\":0,\
         \"saturated\":false,\"thread_failures\":0,\"join_p99_ms\":300}}"
    ));
    text
}

fn six_rows(row: impl Fn(u64) -> String) -> analysis::ServerPlateau {
    let rows: Vec<String> = (0..6).map(row).collect();
    analysis::server_plateau(&rows.join("\n"), 10, 0).unwrap()
}

#[test]
fn the_verdict_lists_every_failed_check() {
    let good_end = analysis::bots_end(&bots_file(&[4, 10, 10], 10)).unwrap();
    let fast = six_rows(|_| interval(10, "[[3000,30]]", 0));
    let failed = analysis::failures(10, &fast, &good_end, 5);
    assert!(failed.is_empty(), "{failed:#?}");

    let slow = six_rows(|i| interval(10, &format!("[[16001,30],[{},1]]", TICK_US + 1), i));
    let bad_end = analysis::BotsEnd {
        joined: 9,
        refused: 1,
        saturated: true,
        ..good_end
    };
    let failed = analysis::failures(10, &slow, &bad_end, 7);
    assert_eq!(failed.len(), 6, "{failed:#?}");
    // The seventh: its p99, against the budget of the file.
    let budgets = Budgets::load(&crate::workspace_root().join(crate::perf::BUDGETS_FILE)).unwrap();
    let over = |plateau: &analysis::ServerPlateau| {
        let judged = budgets.judge_metrics("load-test", &plateau.judged());
        assert_eq!(judged.len(), 3, "each has their budget: {judged:?}");
        judged.iter().filter(|judged| judged.failed).count()
    };
    assert_eq!((over(&fast), over(&slow)), (0, 1));
    assert!(
        analysis::bots_end("{\"kind\":\"header\"}").is_err(),
        "no end row"
    );
}

/// Each of these runs passed before: the rows without every bot were dropped, and
/// neither the ticks' lateness nor the chunks' delivery was looked at.
#[test]
fn a_run_that_lost_bots_ran_late_or_starved_its_players_fails() {
    let fast = || six_rows(|_| interval(10, "[[3000,30]]", 0));
    let whole = analysis::bots_end(&bots_file(&[10, 10], 10)).unwrap();
    let one = |plateau: &analysis::ServerPlateau, end: &analysis::BotsEnd, says: &str| {
        let failed = analysis::failures(10, plateau, end, 5);
        assert_eq!(failed.len(), 1, "{says}: {failed:#?}");
        assert!(failed[0].contains(says), "{failed:?}");
    };

    // Two bots left for good, then one that left and is counted again at the end.
    let left = analysis::bots_end(&bots_file(&[10, 10, 8, 8], 8)).unwrap();
    assert_eq!((left.in_game, left.rows_with_bots_gone), (8, 2));
    assert_eq!(analysis::failures(10, &fast(), &left, 5).len(), 2);
    let back = analysis::bots_end(&bots_file(&[10, 9, 10], 10)).unwrap();
    one(&fast(), &back, "bots gone during 1 seconds");

    // One tick of the 180 starts more than a tick late; then many start a little late.
    let late = |values: &str| {
        let row = interval(10, "[[3000,30]]", 0);
        let on_time = "\"lateness\":{\"samples\":1,\"values\":[[1,30]]}";
        assert!(row.contains(on_time));
        let late = format!("\"lateness\":{{\"samples\":1,\"values\":{values}}}");
        six_rows(|_| row.replace(on_time, &late))
    };
    let once = late(&format!("[[1,3000],[{},1]]", TICK_US + 1));
    one(&once, &whole, "late > one tick");
    let often = late(&format!("[[{},30]]", analysis::LATENESS_P99_BUDGET_US + 1));
    one(&often, &whole, "tick lateness p99");

    // One player in a hundred without most of their view, half of them without a good part of
    // it, and a server that does not say.
    let missing = |p50: u64, p99: u64| {
        let row = interval(10, "[[3000,30]]", 0);
        let some = "\"p50\":100,\"p99\":300";
        assert!(row.contains(some));
        six_rows(|_| row.replace(some, &format!("\"p50\":{p50},\"p99\":{p99}")))
    };
    let starved = missing(0, analysis::VIEW_MISSING_P99_BUDGET + 1);
    one(&starved, &whole, "p99 of the players' views");
    let slow = missing(analysis::VIEW_MISSING_P50_BUDGET + 1, 400);
    one(&slow, &whole, "p50 of the players' views");
    let silent = six_rows(|_| {
        interval(10, "[[3000,30]]", 0).replace("view_missing_per_link", "of_another_version")
    });
    assert_eq!(analysis::failures(10, &silent, &whole, 5).len(), 2);
}

#[test]
fn a_whole_plateau_is_half_of_the_run_after_its_warm_up() {
    assert_eq!(analysis::least_rows(180, 20), 80);
    // Never nothing at all.
    assert_eq!(analysis::least_rows(21, 20), 1);
}

/// The plan names what makes two runs comparable (never the label or the port), and the
/// comparison says how each metric stands against the median of the earlier runs.
#[test]
fn a_recorded_run_is_compared_with_its_plan() {
    let one = parse_args(&args("--bots 100 --threads 8 --seconds 180 --label a")).unwrap();
    let other_label = parse_args(&args(
        "--bots 100 --threads 8 --seconds 180 --label b --port 5200",
    ))
    .unwrap();
    let played = scenario("0a1b");
    assert_eq!(
        plan(&one, &played),
        "100b-8t-180s-w20-seed1-world7-scenario0a1b"
    );
    assert_eq!(plan(&one, &played), plan(&other_label, &played));
    assert_ne!(plan(&one, &played), plan(&one, &scenario("0a1c")));
    // The key says what the file holds: its name and its path say nothing more.
    let file = parse_args(&args(
        "--bots 100 --threads 8 --seconds 180 --bots-config a/b.ron",
    ))
    .unwrap();
    assert_eq!(plan(&one, &played), plan(&file, &played));
    let unpinned = parse_args(&args("--bots 100 --threads 8 --seconds 180 --no-pin")).unwrap();
    assert_ne!(plan(&one, &played), plan(&unpinned, &played));
    let scattered = "--bots 100 --threads 8 --seconds 180 --scatter 2000";
    let scattered = parse_args(&args(scattered)).unwrap();
    assert!(plan(&scattered, &played).ends_with("-scatter2000"));
    assert!(parse_args(&args("--record")).unwrap().record);
    let text = comparison(
        "p",
        &[
            compared("tick_p99_us", 11_000.0, &[9_000.0, 10_000.0, 12_000.0]),
            compared("send_p99_us", 5_000.0, &[]),
        ],
    );
    assert!(text.contains("median of 3 runs"), "{text}");
    assert!(text.contains("+10.0 %"), "{text}");
    assert!(text.contains("(first run of this plan)"), "{text}");
}

fn compared(name: &'static str, value: f64, past: &[f64]) -> Compared {
    Compared {
        name,
        value,
        least: 1_000.0,
        past: past.to_vec(),
    }
}

/// Failed before (audit 2, PERFORMANCE-04): a recorded run that doubled was only printed.
#[test]
fn a_run_far_over_its_plans_usual_numbers_fails() {
    let past = [10_000.0, 10_200.0, 9_900.0];
    let drifted = |value: f64, past: &[f64]| !drifts(&[compared("m", value, past)]).is_empty();
    assert!(!drifted(12_400.0, &past), "under a quarter");
    assert!(drifted(12_600.0, &past));
    assert!(!drifted(5_000.0, &past), "less is no drift");
    assert!(!drifted(30_000.0, &past[..2]), "too few runs to say");
    // A quarter more of a small number, and a plan whose runs differ as much by themselves.
    assert!(!drifted(1_900.0, &[1_000.0, 1_000.0, 1_000.0]));
    assert!(!drifted(
        15_000.0,
        &[10_000.0, 16_000.0, 9_000.0, 17_000.0, 10_000.0]
    ));
}

/// The server's memory beyond its start, by chunk, once there are enough of them; and what each
/// link got, all channels together (audit 2, PERFORMANCE-02 and 04).
#[test]
fn the_plateau_says_the_memory_per_chunk_and_the_bytes_per_link() {
    let row = |chunks: u64, mib: u64, packets: u64| {
        interval(10, "[[3000,30]]", 0)
            .replace(
                "\"clients\":10",
                &format!(
                    "\"clients\":10,\"chunks_loaded\":{chunks},\"packet_bytes_per_link\":\
                     {{\"links\":10,\"p50\":{packets},\"p99\":{}}}",
                    packets * 3
                ),
            )
            .replace(
                "\"working_set_bytes\":1048576",
                &format!("\"working_set_bytes\":{}", mib << 20),
            )
    };
    let read = |rows: &[String]| analysis::server_plateau(&rows.join("\n"), 10, 0).unwrap();
    let start = interval(0, "[[3000,30]]", 0).replace(
        "\"working_set_bytes\":1048576",
        "\"working_set_bytes\":104857600",
    );
    let few = read(&[start.clone(), row(19_999, 500, 1_000)]);
    assert_eq!(few.memory_per_chunk, None);
    let many = read(&[
        start,
        row(20_000, 300, 1_000),
        row(25_600, 400, 5_000),
        row(25_600, 400, 2_000),
    ]);
    // 300 MiB beyond the start, for 25,600 chunks.
    assert_eq!(many.memory_per_chunk, Some(12 << 10));
    assert_eq!(many.chunks_loaded_max, 25_600);
    assert_eq!(many.packet_bytes_p50, Some(2_000));
    assert_eq!(many.packet_bytes_p99, Some(6_000));
    // A server of before says nothing of its packets.
    assert_eq!(
        read(&[interval(10, "[[3000,30]]", 0)]).packet_bytes_p50,
        None
    );
}

/// What a player costs in the simulation as it runs, which the bench of the movement alone does
/// not say (audit 2, PERFORMANCE-10).
#[test]
fn the_simulation_is_judged_per_player_once_there_are_enough() {
    let cost = |bots: u64| {
        let row = interval(bots, "[[3000,30]]", 0).replace(
            "\"simulation\":{\"samples\":1,\"values\":[[1,30]]}",
            "\"simulation\":{\"samples\":30,\"values\":[[400,20],[700,10]]}",
        );
        let plateau = analysis::server_plateau(&row, bots, 0).unwrap();
        let judged = plateau.judged();
        let found = judged
            .iter()
            .find(|(name, _)| *name == "simulation_us_per_player");
        found.expect("measured").1
    };
    assert_eq!(cost(100), Some(5.0), "500 µs on average");
    assert_eq!(cost(49), None);
}

fn scenario(key: &str) -> Scenario {
    Scenario::parse(&format!(
        "{{\"key\":\"{key}\",\"bots\":{{\"crowd\":60,\"builder\":40}},\
         \"requires\":{{\"server.fluid_steps\":100}},\"needs_rights\":true,\"mode\":\"ns:free\",\
         \"packs\":[\"ns\"],\"settings\":{{\"some_most\":3}},\"first_id\":7,\"new\":1}}"
    ))
    .unwrap()
}

#[test]
fn a_scenario_is_read_from_the_bots_description() {
    let read = scenario("0a1b");
    assert_eq!(read.to_string(), "0a1b: 60 crowd, 40 builder");
    assert_eq!(read.requires, [("server.fluid_steps".to_owned(), 100)]);
    assert!(read.needs_rights);
    assert_eq!((read.first_id, read.mode.as_str()), (7, "ns:free"));
    for wrong in [
        "",
        "{}",
        "{\"key\":\"\",\"bots\":{},\"requires\":{}}",
        "{\"key\":\"a\"}",
    ] {
        assert!(Scenario::parse(wrong).is_err(), "{wrong}");
    }
}
