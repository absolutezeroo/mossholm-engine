//! The text of the particles' panel: pure formatting of a [`ParticleReport`].

use std::time::Duration;

use game_content::particles::Matters;

use crate::particles::pool::{Only, There};

/// What the panel shows.
#[derive(Debug)]
pub(crate) struct ParticleReport {
    /// Each effect, those with the most particles first.
    pub there: Vec<There>,
    /// The most particles at once.
    pub most: usize,
    pub decor_share: f32,
    pub kept_for_warnings: f32,
    /// What is kept of them all.
    pub only: Option<Only>,
}

fn matters(matters: Matters) -> &'static str {
    match matters {
        Matters::Decor => "decor",
        Matters::Event => "event",
        Matters::Warning => "warning",
    }
}

fn micros(time: Duration) -> f32 {
    time.as_secs_f32() * 1e6
}

/// The panel's lines, with `most` effects at most.
pub(crate) fn report_lines(report: &ParticleReport, most: usize) -> Vec<String> {
    let there = &report.there;
    let count: usize = there.iter().map(|one| one.now).sum();
    let emitters: usize = there.iter().map(|one| one.emitters).sum();
    let time: Duration = there.iter().map(|one| one.row.a_frame).sum();
    let mut lines = vec![format!(
        "Particles: {count} of {} at most, {emitters} emitters at work, moved in {:.0} us a frame",
        report.most,
        micros(time),
    )];
    lines.push(format!(
        "  decor fills {:.0}% of them, events {:.0}%, warnings all",
        (report.decor_share.min(1.0 - report.kept_for_warnings)) * 100.0,
        (1.0 - report.kept_for_warnings) * 100.0,
    ));
    if let Some(only) = &report.only {
        lines.push(format!("  ONLY {only} (the others are set aside)"));
    }
    lines.push("  now   a s  a start    us  matters  effect".to_owned());
    for one in there.iter().take(most) {
        let row = &one.row;
        lines.push(format!(
            "{:>5}{:>6.0}{:>9.1}{:>6.0}  {:<8} {}",
            one.now,
            row.per_s,
            row.born as f64 / row.starts.max(1) as f64,
            micros(row.a_frame),
            matters(row.matters),
            row.name,
        ));
        let refused: Vec<String> = (row.refused())
            .map(|(why, count)| format!("{} {count}", why.words()))
            .collect();
        if !refused.is_empty() {
            lines.push(format!("        not: {}", refused.join(", ")));
        }
    }
    if there.len() > most {
        lines.push(format!("  and {} more", there.len() - most));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::tally::{Tally, Why};
    use crate::particles::tests::effects;

    #[test]
    fn each_effect_says_what_it_comes_to() {
        let files = [
            ("dust", "(matters: decor, emitters: [()])"),
            ("chips", "(emitters: [()])"),
        ];
        let effects = effects(&files);
        let mut tally = Tally::default();
        for name in ["t:dust", "t:chips"] {
            let row = tally.row(&effects.effects[name]);
            tally.starts(row);
            tally.starts(row);
            tally.born(row, 5);
        }
        tally.refuse(0, Why::Room, 7);
        tally.refuse(0, Why::TooFar, 2);
        // Half a second: what goes by the second is known.
        tally.frame(0.5);
        let there = |row: usize, now, emitters| There {
            row: tally.rows()[row].clone(),
            now,
            emitters,
        };
        let report = ParticleReport {
            there: vec![there(0, 4, 3), there(1, 1, 0)],
            most: 4096,
            decor_share: 0.6,
            kept_for_warnings: 0.1,
            only: Some(Only::effect("t:dust".to_owned())),
        };
        let lines = report_lines(&report, 1);
        let expected = [
            "Particles: 5 of 4096 at most, 3 emitters at work, moved in 0 us a frame",
            "  decor fills 60% of them, events 90%, warnings all",
            "  ONLY t:dust (the others are set aside)",
            "  now   a s  a start    us  matters  effect",
            "    4    10      2.5     0  decor    t:dust",
            "        not: started too far 2, no room left 7",
            "  and 1 more",
        ];
        assert_eq!(lines, expected);
    }
}
