//! What running scripts costs a server.

#![expect(clippy::expect_used, reason = "a benchmark stops on a broken setup")]

use game_content::blocks::ScriptParam;
use game_script::{
    BlocksBrokenEvent, Event, Guest, InnerStack, Limits, Pos, ScriptHost, ScriptWorld, Stack,
};

struct Nowhere;

impl ScriptWorld for Nowhere {
    fn block(&self, (x, y, z): (i32, i32, i32)) -> Option<String> {
        // Eight kinds, none beside itself: the worst a box is made of.
        Some(format!(
            "ns:block_{}[facing=north]",
            (x + y + z).rem_euclid(8)
        ))
    }

    fn origin(&self, _: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        None
    }

    fn revision(&self, _: (i32, i32, i32)) -> Option<u32> {
        None
    }

    fn properties(&self, _: &str) -> Option<ScriptParam> {
        None
    }

    fn position(&self, _: u32) -> Option<Pos> {
        None
    }

    fn held(&self, _: u32) -> Option<String> {
        None
    }

    fn gauge(&self, _: u32, _: &str) -> Option<f64> {
        None
    }

    fn gauge_max(&self, _: u32, _: &str) -> Option<f64> {
        None
    }

    fn has_status(&self, _: u32, _: &str) -> bool {
        false
    }

    fn status_left(&self, _: u32, _: &str) -> Option<f64> {
        None
    }

    fn count(&self, _: u32, _: &str) -> u32 {
        0
    }

    fn worn(&self, _: u32) -> Vec<game_script::WornStack> {
        Vec::new()
    }

    fn yaw(&self, _: u32) -> Option<f64> {
        None
    }

    fn pitch(&self, _: u32) -> Option<f64> {
        None
    }

    fn slot(&self, _: u32) -> Option<u32> {
        None
    }

    fn items(&self, _: u32) -> Vec<String> {
        Vec::new()
    }

    fn stack(&self, _: u32, _: u32) -> Option<Stack> {
        None
    }

    fn stack_data(&self, _: &str, _: u32, _: u32) -> Option<Vec<u8>> {
        None
    }

    fn block_data(&self, _: &str, _: (i32, i32, i32)) -> Option<Vec<u8>> {
        None
    }

    fn container_data(&self, _: &str, _: (i32, i32, i32), _: u32) -> Option<Vec<u8>> {
        None
    }

    fn container_stack(&self, _: (i32, i32, i32), _: u32) -> Option<Stack> {
        None
    }

    fn inside(&self, _: u32, _: u32) -> Vec<InnerStack> {
        Vec::new()
    }

    fn container_inside(&self, _: (i32, i32, i32), _: u32) -> Vec<InnerStack> {
        Vec::new()
    }

    fn container_count(&self, _: (i32, i32, i32), _: &str) -> Option<u32> {
        None
    }

    fn container_space(&self, _: (i32, i32, i32), _: &str) -> Option<u32> {
        None
    }

    fn container_items(&self, _: (i32, i32, i32)) -> Vec<String> {
        Vec::new()
    }

    fn hour(&self) -> f64 {
        12.0
    }

    fn day(&self) -> u32 {
        1
    }

    fn weather(&self) -> Option<String> {
        None
    }

    fn weather_left(&self) -> Option<f64> {
        None
    }

    fn players(&self) -> Vec<u32> {
        Vec::new()
    }

    fn screen(&self, _: u32) -> Option<String> {
        None
    }

    fn params(&self, _: &str, _: &str) -> Option<ScriptParam> {
        None
    }

    fn ticks(&self) -> u64 {
        0
    }

    fn tick_rate(&self) -> u32 {
        30
    }
}

fn main() {
    divan::main();
}

/// One hundred players break a block in the same tick, one script hearing each.
#[divan::bench]
fn a_hundred_events(bencher: divan::Bencher<'_, '_>) {
    let guest = Guest::compile().expect("the guest compiles");
    let mut host: ScriptHost<Nowhere> =
        ScriptHost::new(&guest, Limits::default(), &[]).expect("the guest loads");
    let source = "blocks.on_broken(function(event) items.give(event.player, 'ns:item', 1) end)";
    host.load("ns:bench", source).expect("loads");
    bencher.bench_local(|| {
        for player in 1..=100 {
            host.push(Event::BlocksBroken(BlocksBrokenEvent {
                player,
                at: Pos {
                    x: 0,
                    y: 0,
                    z: 0,
                    realm: None,
                },
                origin: Pos {
                    x: 0,
                    y: 0,
                    z: 0,
                    realm: None,
                },
                part: 0,
                block: "ns:block".to_owned(),
                was: "ns:block".to_owned(),
                revision: 1,
            }));
        }
        let (_, tick) = host.run(Nowhere);
        assert!(
            tick.failures.is_empty() && tick.waiting == 0,
            "{:?}",
            tick.failures
        );
    });
}

/// One handler of a broken block, `source`, run once.
fn one_event(bencher: divan::Bencher<'_, '_>, source: &str) {
    let guest = Guest::compile().expect("the guest compiles");
    let mut host: ScriptHost<Nowhere> =
        ScriptHost::new(&guest, Limits::default(), &[]).expect("the guest loads");
    let source = format!("blocks.on_broken(function(event) {source} end)");
    host.load("ns:bench", &source).expect("loads");
    bencher.bench_local(|| {
        host.push(Event::BlocksBroken(BlocksBrokenEvent {
            player: 1,
            at: Pos {
                x: 0,
                y: 0,
                z: 0,
                realm: None,
            },
            origin: Pos {
                x: 0,
                y: 0,
                z: 0,
                realm: None,
            },
            part: 0,
            block: "ns:block".to_owned(),
            was: "ns:block".to_owned(),
            revision: 1,
        }));
        let (_, tick) = host.run(Nowhere);
        assert!(tick.failures.is_empty(), "{:?}", tick.failures);
        tick.steps
    });
}

/// A box of so many cells a side: 1, 2, 11 and 128 questions. A question should cost about as much whatever it asks, or
/// the steps of a tick no longer say how long it lasts: to be put beside `cells_one_by_one`.
#[divan::bench(args = [1, 4, 7, 16])]
fn a_box_of_cells(bencher: divan::Bencher<'_, '_>, side: u32) {
    let last = side - 1;
    let source = format!(
        "blocks.get_box({{ x = 0, y = 0, z = 0 }}, {{ x = {last}, y = {last}, z = {last} }})"
    );
    one_event(bencher, &source);
}

/// As many questions of a cell each.
#[divan::bench(args = [1, 2, 11, 128])]
fn cells_one_by_one(bencher: divan::Bencher<'_, '_>, questions: u32) {
    one_event(
        bencher,
        &format!("for _ = 1, {questions} do blocks.get(event.at) end"),
    );
}

/// Compiling the guest, once a server's run.
#[divan::bench(sample_count = 3, sample_size = 1)]
fn the_guest_compiled() -> Guest {
    Guest::compile().expect("the guest compiles")
}

/// Loading one script, with the VM it runs in.
#[divan::bench]
fn a_script_loaded(bencher: divan::Bencher<'_, '_>) {
    let guest = Guest::compile().expect("the guest compiles");
    let mut host: ScriptHost<Nowhere> =
        ScriptHost::new(&guest, Limits::default(), &[]).expect("the guest loads");
    bencher.bench_local(|| {
        host.clear();
        host.load("ns:bench", "blocks.on_broken(function() end)")
            .expect("loads");
    });
}
