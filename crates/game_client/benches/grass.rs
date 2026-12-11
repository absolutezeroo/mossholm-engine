//! `cargo bench -p game_client --bench grass`: the blade generation of a meadow chunk (1024
//! grass blocks, 20 blades each at full density), whole and one 8×8-column section (what an
//! edit rebuilds in its frame), with and without the Bevy mesh (attribute quantization).
//! Step G6 of `reports/Stylized grass.md`: the edit spike left after the grass sections.

use divan::{Bencher, black_box};
use game_client::bench::MeadowBench;

fn main() {
    divan::main();
}

/// `None`: the whole chunk; `Some(5)`: one section.
const WHAT: [Option<usize>; 2] = [None, Some(5)];

#[divan::bench(args = WHAT)]
fn blades(bencher: Bencher<'_, '_>, section: Option<usize>) {
    let meadow = MeadowBench::default();
    bencher.bench(|| black_box(&meadow).run(section, false));
}

#[divan::bench(args = WHAT)]
fn blades_and_mesh(bencher: Bencher<'_, '_>, section: Option<usize>) {
    let meadow = MeadowBench::default();
    bencher.bench(|| black_box(&meadow).run(section, true));
}
