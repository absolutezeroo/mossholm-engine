//! The text of the triangles' panel: pure formatting of a [`TriangleReport`].

use super::report::{Made, TriangleReport};

/// `count` in three figures or so: `812`, `41.2k`, `7.25M`.
pub fn short(count: u64) -> String {
    let count = count as f64;
    if count < 1000.0 {
        format!("{count:.0}")
    } else if count < 999_950.0 {
        format!("{:.1}k", count / 1e3)
    } else {
        format!("{:.2}M", count / 1e6)
    }
}

/// How many times fewer triangles than unmerged.
fn merged(made: &Made) -> String {
    if made.drawn == 0 {
        return "-".to_owned();
    }
    format!("/{:.1}", made.unmerged as f64 / made.drawn as f64)
}

/// The panel's lines, with `blocks` of the blocks at most.
pub fn report_lines(report: &TriangleReport, blocks: usize) -> Vec<String> {
    let (view, buckets, made) = (&report.in_view, &report.buckets, &report.made);
    let mut lines = vec![
        format!(
            "Triangles in view: {} in {} chunks  (loaded {}, far view {})",
            short(view.triangles),
            view.chunks,
            short(report.loaded),
            short(report.far_view)
        ),
        format!(
            "  opaque {}  cutout {}  blended {}  models {}",
            short(buckets.opaque),
            short(buckets.cutout),
            short(buckets.translucent),
            short(buckets.models)
        ),
    ];
    if report.passes.is_empty() {
        lines.push("Sent to the card: not told (debug.gpu_timings, or not this card)".to_owned());
    } else {
        lines.push("Sent to the card, and left on the screen:".to_owned());
        lines.extend(report.passes.iter().map(|pass| {
            format!(
                "  {:<22}{:>8}{:>8}",
                pass.name,
                short(pass.sent),
                short(pass.on_screen)
            )
        }));
    }
    lines.push("By distance, in chunks:".to_owned());
    lines.extend(report.rings.iter().map(|ring| {
        let to = ring.to.map_or_else(String::new, |to| to.to_string());
        format!(
            "  {:<8}{:>8}  in {} chunks",
            format!("{}-{to}", ring.from),
            short(ring.drawn.triangles),
            ring.drawn.chunks
        )
    }));
    lines.push(format!(
        "Counted block by block: {} of {} chunks",
        report.counted.chunks, view.chunks
    ));
    lines.push(format!(
        "  unmerged {}  drawn {} ({})",
        short(made.unmerged),
        short(made.drawn),
        merged(made)
    ));
    lines.push(format!(
        "  cubes {}  shapes and fluids {}  models {}  moving parts {}",
        short(made.cubes),
        short(made.shapes),
        short(made.models),
        short(report.moving_parts)
    ));
    lines.push(format!(
        "  kept from merging by occlusion {}, light {}, both {}",
        short(made.by_occlusion),
        short(made.by_light),
        short(made.by_shading)
    ));
    lines.push(format!(
        "{:<34}{:>8}{:>8}{:>10}{:>8}",
        "Block", "drawn", "merged", "occlusion", "light"
    ));
    lines.extend(report.blocks.iter().take(blocks).map(|block| {
        let made = &block.made;
        format!(
            "  {:<32}{:>8}{:>8}{:>10}{:>8}",
            block.name,
            short(made.drawn),
            merged(made),
            short(made.by_occlusion),
            short(made.by_light)
        )
    }));
    lines.push("Heaviest chunks:".to_owned());
    lines.extend(report.heaviest.iter().map(|heavy| {
        let [x, y, z] = heavy.chunk;
        let mostly = heavy.mostly.as_deref().unwrap_or("not counted yet");
        format!("  {x} {y} {z}: {}  {mostly}", short(heavy.triangles))
    }));
    lines
}

#[cfg(test)]
mod tests {
    use super::super::report::{BlockPart, Drawn, HeavyChunk, Pass, Ring};
    use super::*;

    #[test]
    fn counts_are_short() {
        let shown = [0, 999, 1000, 41_240, 999_949, 999_950, 7_250_000].map(short);
        assert_eq!(
            shown,
            ["0", "999", "1.0k", "41.2k", "999.9k", "1.00M", "7.25M"]
        );
    }

    #[test]
    fn a_report_is_written_whole() {
        let made = Made {
            drawn: 1000,
            unmerged: 4500,
            by_light: 200,
            ..Made::default()
        };
        let part = |name: &str| BlockPart {
            name: name.to_owned(),
            made,
        };
        let drawn = Drawn {
            chunks: 3,
            triangles: 2000,
        };
        let report = TriangleReport {
            in_view: drawn,
            rings: vec![Ring {
                from: 8,
                to: None,
                drawn,
            }],
            blocks: vec![part("ns:a"), part("ns:b")],
            heaviest: vec![HeavyChunk {
                chunk: [1, -2, 3],
                triangles: 1500,
                mostly: Some("ns:a".to_owned()),
            }],
            passes: vec![Pass {
                name: "blended",
                sent: 10,
                on_screen: 5,
            }],
            ..TriangleReport::default()
        };
        let lines = report_lines(&report, 1);
        let has = |line: &str| assert!(lines.iter().any(|l| l == line), "{line:?} in {lines:#?}");
        has("Triangles in view: 2.0k in 3 chunks  (loaded 0, far view 0)");
        has("  blended                     10       5");
        has("  8-          2.0k  in 3 chunks");
        has("  ns:a                                1.0k    /4.5         0     200");
        has("  1 -2 3: 1.5k  ns:a");
        assert!(!lines.iter().any(|line| line.contains("ns:b")), "one block");
    }
}
