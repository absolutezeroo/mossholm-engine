//! The text of the sounds' panel: pure formatting of a [`SoundReport`].

use crate::sounds::acoustics::walls::ALL_TONES;
use crate::sounds::voices::{Missed, Told, Why};

/// What the panel shows.
#[derive(Default, Debug)]
pub struct SoundReport {
    /// The sound card is open.
    pub card: bool,
    /// What the player leaves of everything, 0 to 1.
    pub everything: f32,
    /// The most heard at once.
    pub most: usize,
    /// The most of them that do not warn.
    pub most_others: usize,
    /// How open the place is and how large, 0 to 1 both, and whether the ear is in a fluid; `None` in the
    /// menus.
    pub place: Option<(f32, f32, bool)>,
    pub now_s: f64,
    /// The loudest first.
    pub heard: Vec<Told>,
    /// Those that should go on and are not heard.
    pub going: Vec<Missed>,
    /// The last ones that did not start or gave way, the latest first.
    pub missed: Vec<Missed>,
    pub counts: Vec<(Why, u64)>,
    /// How many of those that warn were lost for want of room.
    pub warnings: u64,
    pub twice: u64,
    pub last_twice: Option<String>,
}

fn percent(share: f32) -> String {
    format!("{:.0}%", share * 100.0)
}

fn heard_line(told: &Told, now_s: f64) -> String {
    let (heard, shares) = (&told.heard, &told.shares);
    let tones = if heard.tones >= ALL_TONES {
        "all".to_owned()
    } else {
        format!("{:.0} Hz", heard.tones)
    };
    let far = told.at.map_or_else(
        || "around".to_owned(),
        |_| format!("{:.0}/{:.0}", heard.far, told.heard_from),
    );
    let echo = heard.echo.iter().copied().fold(0.0_f32, f32::max);
    let since = if told.goes_on {
        "goes on".to_owned()
    } else {
        // One from afar is still on its way.
        format!("{:.1} s", now_s - told.started_s)
    };
    format!(
        "{:>5.2}{:>6.2}{:>6.2}{:>6.2}{:>6.2}{:>9}{:>8}{:>6.2}  {:<8} {:<10}{} ({}){}{}",
        heard.loud,
        shares.asked,
        shares.distance,
        shares.between,
        shares.setting,
        tones,
        far,
        echo,
        since,
        format!("{:?}", told.category).to_lowercase(),
        told.sound,
        told.file,
        if told.from_server {
            ", from the server"
        } else {
            ""
        },
        if told.warns { ", warns" } else { "" },
    )
}

/// Which one is not heard, where, and why.
fn missed_line(one: &Missed) -> String {
    let at = one.at.map_or_else(String::new, |at| {
        format!(" at {:.0} {:.0} {:.0}", at.x, at.y, at.z)
    });
    format!("{}{at}: {}", one.sound.name, one.why.words())
}

/// The panel's lines, with `most` at most of those heard, of those that should go on and of those missed.
pub fn report_lines(report: &SoundReport, most: usize) -> Vec<String> {
    let place = report
        .place
        .map_or_else(String::new, |(open, size, fluid)| {
            let fluid = if fluid { ", in a fluid" } else { "" };
            format!(
                "  place: open {}, large {}{fluid}",
                percent(open),
                percent(size)
            )
        });
    let mut lines = vec![
        format!(
            "Sounds: {} heard of {} at most, {} that do not warn, everything at {}, {}{place}",
            report.heard.len(),
            report.most,
            report.most_others,
            percent(report.everything),
            if report.card {
                "card open"
            } else {
                "no sound card"
            },
        ),
        " loud=asked *dist *wall  *set    tones  blocks  echo  since    kind      sound (recording)"
            .to_owned(),
    ];
    let more = |lines: &mut Vec<String>, count: usize| {
        if count > most {
            lines.push(format!("  and {} more", count - most));
        }
    };
    let heard = report.heard.iter().take(most);
    lines.extend(heard.map(|told| heard_line(told, report.now_s)));
    more(&mut lines, report.heard.len());

    if !report.going.is_empty() {
        lines.push("Should go on, not heard:".to_owned());
        let going = report.going.iter().take(most);
        lines.extend(going.map(|one| format!("  {}", missed_line(one))));
        more(&mut lines, report.going.len());
    }
    if !report.missed.is_empty() {
        lines.push("Not heard, the latest first:".to_owned());
        let missed = report.missed.iter().take(most);
        lines.extend(missed.map(|one| {
            let ago = report.now_s - one.when_s;
            format!("  {ago:>5.1} s ago  {}", missed_line(one))
        }));
    }
    if !report.counts.is_empty() {
        let counts = report.counts.iter();
        let counts: Vec<String> = counts
            .map(|(why, count)| format!("{} {count}", why.words()))
            .collect();
        lines.push(format!("In this world: {}", counts.join(", ")));
    }
    if report.warnings > 0 {
        lines.push(format!(
            "Warnings lost for want of room: {}",
            report.warnings
        ));
    }
    if report.twice > 0 {
        lines.push(format!(
            "Started here and told by the server too: {} (last {})",
            report.twice,
            report.last_twice.as_deref().unwrap_or("-")
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use bevy::math::Vec3;
    use game_content::sounds::Category;

    use super::*;
    use crate::sounds::engine::Heard;
    use crate::sounds::tests::sounds;
    use crate::sounds::voices::Shares;

    fn told(name: &str) -> Told {
        Told {
            sound: format!("t:{name}"),
            file: "t:one".to_owned(),
            category: Category::Weather,
            heard_from: 24.0,
            goes_on: false,
            from_server: false,
            warns: false,
            at: Some(Vec3::ZERO),
            heard: Heard {
                at: Some(Vec3::ZERO),
                far: 12.0,
                loud: 0.1,
                tones: 1800.0,
                echo: [0.1, 0.3, 0.2],
            },
            shares: Shares {
                asked: 0.8,
                distance: 0.25,
                between: 0.5,
                setting: 1.0,
            },
            started_s: 8.5,
        }
    }

    #[test]
    fn each_sound_says_what_makes_it_as_loud_as_it_is() {
        let all = Told {
            goes_on: true,
            from_server: true,
            warns: true,
            at: None,
            heard: Heard {
                tones: ALL_TONES,
                ..told("far").heard
            },
            ..told("near")
        };
        let report = SoundReport {
            card: true,
            everything: 0.64,
            most: 48,
            most_others: 43,
            place: Some((0.7, 0.3, true)),
            now_s: 10.0,
            heard: vec![told("far"), all, told("other")],
            ..SoundReport::default()
        };
        let lines = report_lines(&report, 2);
        assert_eq!(
            lines[0],
            "Sounds: 3 heard of 48 at most, 43 that do not warn, everything at 64%, card open  place: open 70%, large 30%, in a fluid"
        );
        assert_eq!(
            lines[2],
            " 0.10  0.80  0.25  0.50  1.00  1800 Hz   12/24  0.30  1.5 s    weather   t:far (t:one)"
        );
        assert_eq!(
            lines[3],
            " 0.10  0.80  0.25  0.50  1.00      all  around  0.30  goes on  weather   t:near (t:one), from the server, warns"
        );
        assert_eq!(lines[4..], ["  and 1 more"]);
    }

    #[test]
    fn what_is_not_heard_says_why() {
        let sound = sounds(&[("one", r#"(files: ["one"])"#)]).sounds["t:one"].clone();
        let missed = |why| Missed {
            sound: sound.clone(),
            at: None,
            why,
            when_s: 7.5,
        };
        let report = SoundReport {
            now_s: 10.0,
            going: vec![missed(Why::Shut)],
            missed: vec![Missed {
                at: Some(Vec3::new(12.0, 64.0, -3.0)),
                ..missed(Why::TooFar)
            }],
            counts: vec![(Why::TooFar, 4), (Why::Same, 2)],
            warnings: 1,
            twice: 3,
            last_twice: Some("t:one".to_owned()),
            ..SoundReport::default()
        };
        let lines = report_lines(&report, 5);
        assert_eq!(
            lines[2..],
            [
                "Should go on, not heard:",
                "  t:one: shut off by the player",
                "Not heard, the latest first:",
                "    2.5 s ago  t:one at 12 64 -3: too far",
                "In this world: too far 4, the same just started 2",
                "Warnings lost for want of room: 1",
                "Started here and told by the server too: 3 (last t:one)",
            ]
        );
    }
}
