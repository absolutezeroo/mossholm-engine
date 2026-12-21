//! `fly-bench --profile`: the game's per-system times over the flight (`game/profile`, which
//! needs a build with `bevy/trace`), printed and kept; `--compare-profile a.json b.json` puts
//! two of them side by side, the largest change first (Unity Profile Analyzer's table).

use std::collections::BTreeMap;

use crate::json::Json;

/// Rows printed per group.
pub const PRINTED: usize = 25;
/// Rows the game is asked for per group (kept in the file).
pub const KEPT: usize = 200;

/// The groups of `game/profile`'s answer, in print order, with their headings.
const GROUPS: &[(&str, &str)] = &[
    ("systems", "client systems"),
    ("server", "integrated server systems"),
    (
        "other",
        "other spans (schedules, executor, render nodes: they contain systems)",
    ),
];

/// One row of a profile: label and ms per frame.
fn rows(profile: &Json, group: &str) -> Vec<(String, f64)> {
    profile
        .get(group)
        .and_then(Json::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(|row| {
            Some((
                row.get("label")?.as_str()?.to_owned(),
                row.get("ms_per_frame")?.as_f64()?,
            ))
        })
        .collect()
}

/// The profile as text: frames covered, then each group's top rows.
pub fn report(profile: &Json) -> String {
    let frames = profile.get("frames").and_then(Json::as_f64).unwrap_or(0.0);
    let seconds = profile.get("seconds").and_then(Json::as_f64).unwrap_or(0.0);
    let mut out = format!("profile: {frames:.0} frames over {seconds:.1} s\n");
    if profile.get("system_spans").and_then(Json::as_bool) != Some(true) {
        out.push_str(
            "profile: no system span seen: build the game with `--features debug_remote,bevy/trace`\n",
        );
    }
    for (group, heading) in GROUPS {
        let rows = rows(profile, group);
        if rows.is_empty() {
            continue;
        }
        let total: f64 = rows.iter().map(|(_, ms)| ms).sum();
        out.push_str(&format!(
            "\n{heading} (top {} listed sum {total:.2} ms/frame)\n",
            rows.len().min(PRINTED)
        ));
        out.push_str(&format!("{:>9}  {}\n", "ms/frame", "span"));
        for (label, ms) in rows.iter().take(PRINTED) {
            out.push_str(&format!("{ms:>9.3}  {}\n", short(label)));
        }
    }
    out
}

/// Two profiles side by side: each label's ms per frame in both, the difference and its
/// share, sorted by the absolute difference.
pub fn compare(a: &Json, b: &Json) -> String {
    let mut out = String::new();
    for (group, heading) in GROUPS {
        let mut table: BTreeMap<String, (f64, f64)> = BTreeMap::new();
        for (label, ms) in rows(a, group) {
            table.entry(label).or_default().0 = ms;
        }
        for (label, ms) in rows(b, group) {
            table.entry(label).or_default().1 = ms;
        }
        if table.is_empty() {
            continue;
        }
        let mut diffs: Vec<(String, f64, f64)> = table
            .into_iter()
            .map(|(label, (before, after))| (label, before, after))
            .collect();
        diffs.sort_by(|x, y| {
            (y.2 - y.1)
                .abs()
                .total_cmp(&(x.2 - x.1).abs())
                .then_with(|| x.0.cmp(&y.0))
        });
        out.push_str(&format!("\n{heading}\n"));
        out.push_str(&format!(
            "{:>9} {:>9} {:>9} {:>8}  {}\n",
            "a ms", "b ms", "diff", "change", "span"
        ));
        for (label, before, after) in diffs.iter().take(PRINTED) {
            let change = if *before > 0.0 {
                format!("{:+.0}%", (after / before - 1.0) * 100.0)
            } else {
                "new".to_owned()
            };
            out.push_str(&format!(
                "{before:>9.3} {after:>9.3} {:>+9.3} {change:>8}  {}\n",
                after - before,
                short(label)
            ));
        }
    }
    out
}

/// A label without the `system: ` prefix and with module paths kept readable.
fn short(label: &str) -> &str {
    label.strip_prefix("system: ").unwrap_or(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(systems: &[(&str, f64)], spans: bool) -> Json {
        let rows = |list: &[(&str, f64)]| {
            Json::Array(
                list.iter()
                    .map(|(label, ms)| {
                        Json::Object(vec![
                            ("label".into(), Json::String((*label).into())),
                            ("ms_per_frame".into(), Json::Number(*ms)),
                        ])
                    })
                    .collect(),
            )
        };
        Json::Object(vec![
            ("frames".into(), Json::Number(600.0)),
            ("seconds".into(), Json::Number(10.0)),
            ("system_spans".into(), Json::Bool(spans)),
            ("systems".into(), rows(systems)),
            ("server".into(), rows(&[])),
            ("other".into(), rows(&[("schedule: Update", 9.0)])),
        ])
    }

    #[test]
    fn a_profile_lists_its_groups() {
        let text = report(&profile(
            &[("system: a::mesh", 2.5), ("system: b::sight", 1.0)],
            true,
        ));
        assert!(
            text.starts_with("profile: 600 frames over 10.0 s"),
            "{text}"
        );
        assert!(
            text.contains("client systems (top 2 listed sum 3.50 ms/frame)"),
            "{text}"
        );
        assert!(text.contains("    2.500  a::mesh"), "{text}");
        assert!(text.contains("schedule: Update"));
        assert!(!text.contains("bevy/trace"));
        assert!(report(&profile(&[], false)).contains("bevy/trace"));
    }

    #[test]
    fn a_comparison_puts_the_largest_change_first() {
        let a = profile(&[("system: x", 1.0), ("system: y", 3.0)], true);
        let b = profile(
            &[("system: x", 1.1), ("system: y", 1.0), ("system: z", 0.5)],
            true,
        );
        let text = compare(&a, &b);
        let lines: Vec<&str> = text
            .lines()
            .filter(|l| l.ends_with("  y") || l.ends_with("  z") || l.ends_with("  x"))
            .collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert!(
            lines[0].ends_with("  y") && lines[0].contains("-67%"),
            "{text}"
        );
        assert!(
            lines[1].ends_with("  z") && lines[1].contains("new"),
            "{text}"
        );
        assert!(
            lines[2].ends_with("  x") && lines[2].contains("+10%"),
            "{text}"
        );
    }
}
