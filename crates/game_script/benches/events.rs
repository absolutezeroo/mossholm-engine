//! What running scripts costs a server.

#![expect(clippy::expect_used, reason = "a benchmark stops on a broken setup")]

use game_content::blocks::ScriptParam;
use game_script::{
    BlocksBrokenEvent, Event, Guest, InnerStack, Limits, Pos, ScriptHost, ScriptWorld, Stack,
};

struct Nowhere;

impl ScriptWorld for Nowhere {
    fn block(&self, _: (i32, i32, i32)) -> Option<String> {
        None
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

    fn position(&self, _: u32) -> Option<(i32, i32, i32)> {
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
                at: Pos { x: 0, y: 0, z: 0 },
                origin: Pos { x: 0, y: 0, z: 0 },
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
