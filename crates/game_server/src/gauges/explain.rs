//! What a player's gauges do and why, in words ([`Explains`]): how fast each goes and by what, what its
//! statuses leave of a harm, and what last struck it. For `/vitals`.
//!
//! It is a tool for who makes a pack or runs a server: like `crate::explain`'s, its words are English and
//! written here. Changes are counted from 1, as one counts them in the file.

use game_sim::{Doing, GaugeNames, Gauges, Pull, PulledBy, Statuses, Stopped, TICK_HZ};

use super::PlayerGauges;
use super::harm::{BodyRules, LastHarm};
use super::status::Moment;

/// A value in thousandths as a person reads it: `12`, `12.5`, `-0.25`.
pub(crate) fn shown(value: i32) -> String {
    let (whole, part) = (value.unsigned_abs() / 1000, value.unsigned_abs() % 1000);
    let sign = if value < 0 { "-" } else { "" };
    if part == 0 {
        return format!("{sign}{whole}");
    }
    let part = format!("{part:03}");
    format!("{sign}{whole}.{}", part.trim_end_matches('0'))
}

fn a_second(each_s: i32) -> String {
    let sign = if each_s > 0 { "+" } else { "" };
    format!("{sign}{}/s", shown(each_s))
}

fn seconds(ticks: u64) -> String {
    format!("{:.1} s", ticks as f64 / f64::from(TICK_HZ))
}

/// `pack:name` without its pack.
fn short(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, path)| path)
}

/// All that a player does, as a gauge's `when` names it.
fn doing(doing: Doing) -> String {
    let named = [
        (Doing::WALKING, "walking"),
        (Doing::SPRINTING, "sprinting"),
        (Doing::SNEAKING, "sneaking"),
        (Doing::SWIMMING, "swimming"),
        (Doing::FLYING, "flying"),
        (Doing::GLIDING, "gliding"),
        (Doing::STILL, "still"),
        (Doing::IN_FLUID, "in_fluid"),
        (Doing::BREATHLESS, "breathless"),
        (Doing::UNHARMED, "in a mode nothing harms"),
        (
            Doing::UNDRAINED,
            "in a mode where nothing goes down by itself",
        ),
        (Doing::SAFE, "in a safe place"),
    ];
    let does = named.iter().filter(|(what, _)| doing.has(*what));
    let does: Vec<&str> = does.map(|(_, name)| *name).collect();
    if does.is_empty() {
        "nothing they ask about".to_owned()
    } else {
        does.join(", ")
    }
}

/// A player's gauges and all they go by.
pub(crate) struct Explains<'a> {
    pub names: &'a GaugeNames,
    pub rules: &'a Gauges,
    pub bodies: &'a BodyRules,
    pub gauges: &'a PlayerGauges,
    pub statuses: Option<&'a Statuses>,
    /// All its gauges stand still.
    pub dead: bool,
    pub at: Moment,
}

impl Explains<'_> {
    /// Every gauge, what the player does, its statuses, what it resists and what last struck it.
    pub fn all(&self) -> Vec<String> {
        let mut lines: Vec<String> = (0..self.names.iter().len())
            .filter_map(|number| self.gauge(number))
            .collect();
        lines.push(if self.dead {
            "dead: all of them stand still".to_owned()
        } else {
            format!("doing: {}", doing(self.gauges.held.doing()))
        });
        let statuses: Vec<String> = (self.statuses.into_iter())
            .flat_map(|statuses| statuses.iter())
            .map(|held| {
                let left = held.left(self.at.next);
                let kind = self.bodies.statuses.number(held.name.as_str());
                let by_items = kind.is_some_and(|kind| self.bodies.given.decides(kind));
                let left = match left {
                    Some(left) => format!(" for {}", seconds(u64::from(left))),
                    None if by_items => " by what it holds or where it is".to_owned(),
                    None => String::new(),
                };
                format!("{}{left}", times(short(held.name.as_str()), held.times))
            })
            .collect();
        if !statuses.is_empty() {
            lines.push(format!("it has {}", statuses.join(", ")));
        }
        let resists: Vec<String> = (self.gauges.harmed.resists.iter())
            .map(|&(harm, percent)| format!("{percent}% of {}", self.harm(harm)))
            .collect();
        if !resists.is_empty() {
            lines.push(format!("it resists {}", resists.join(", ")));
        }
        if let Some(last) = &self.gauges.harmed.last {
            lines.push(self.last(last));
        }
        lines
    }

    /// The gauge `number`, and each thing that moves it or would.
    pub fn one(&self, number: usize) -> Vec<String> {
        let mut lines: Vec<String> = self.gauge(number).into_iter().collect();
        lines.extend(self.raised(number));
        let given_by = self.given_by();
        let mut waits = Vec::new();
        for pull in self.rules.pulls(&self.gauges.held, number, self.at.clock) {
            let by = match pull.by {
                PulledBy::Change(at) => {
                    if pull.stopped == Some(Stopped::When) {
                        waits.push(format!("{} ({})", at + 1, a_second(pull.each_s)));
                        continue;
                    }
                    format!("its change {}", at + 1)
                }
                PulledBy::Move(at) => given_by.get(at).cloned().unwrap_or_default(),
            };
            lines.push(format!("{by}: {}", pulled(&pull)));
        }
        if !waits.is_empty() {
            lines.push(format!("not now: its changes {}", waits.join(", ")));
        }
        if self.dead {
            lines.push("dead: it stands still".to_owned());
        }
        lines
    }

    fn gauge(&self, number: usize) -> Option<String> {
        let (name, _) = self.names.get(number)?;
        let max = self.gauges.max(number)?;
        let value = self
            .gauges
            .value(self.rules, number, self.at.clock)
            .map(shown)?;
        let rate = self.gauges.held.flows().get(number)?.rate();
        let rate = if rate == 0 {
            String::new()
        } else {
            format!(" {}", a_second(rate))
        };
        Some(format!("{} {value} of {}{rate}", short(name), shown(max)))
    }

    /// Each status that moves the highest value of the gauge `number`, and by how much.
    fn raised(&self, number: usize) -> impl Iterator<Item = String> {
        let held = self.statuses.into_iter().flat_map(|all| all.iter());
        held.flat_map(move |held| {
            let raises =
                (self.bodies.statuses.of(held)).map_or(&[][..], |kind| kind.raises.as_slice());
            let of_it = raises.iter().filter(move |(gauge, _)| *gauge == number);
            of_it.map(move |(_, by)| {
                let by = by.saturating_mul(i32::from(held.times));
                let sign = if by > 0 { "+" } else { "" };
                let status = times(short(held.name.as_str()), held.times);
                format!("{status}: its highest value {sign}{}", shown(by))
            })
        })
    }

    /// The status each of `Sway::moves` comes from: in the order `Lasting::settle` writes them.
    fn given_by(&self) -> Vec<String> {
        let held = self.statuses.into_iter().flat_map(|all| all.iter());
        held.flat_map(|held| {
            let moves = (self.bodies.statuses.of(held)).map_or(0, |kind| kind.moves.len());
            std::iter::repeat_n(times(short(held.name.as_str()), held.times), moves)
        })
        .collect()
    }

    fn harm(&self, kind: u16) -> &str {
        self.bodies.kind(kind).map_or("?", |kind| short(&kind.name))
    }

    fn last(&self, last: &LastHarm) -> String {
        let spared = if last.safe {
            ", in a safe place".to_owned()
        } else if last.of_mode {
            ", spared by its mode".to_owned()
        } else if last.resisted > 0 {
            format!(", {}% resisted", last.resisted)
        } else {
            String::new()
        };
        format!(
            "last struck by {} ({}) {} ago: {} asked{spared}, {} taken",
            self.harm(last.kind),
            last.source.as_str(),
            seconds(self.at.clock.saturating_sub(last.at)),
            shown(last.asked),
            shown(last.taken),
        )
    }
}

fn times(name: &str, times: u8) -> String {
    if times > 1 {
        format!("{name} x{times}")
    } else {
        name.to_owned()
    }
}

fn pulled(pull: &Pull<'_>) -> String {
    let harm = (pull.harm).map_or_else(String::new, |harm| format!(" as {}", short(harm)));
    match pull.stopped {
        None if pull.comes == pull.each_s => format!("{}{harm}", a_second(pull.each_s)),
        None => format!(
            "{}{harm}, the rest of {} resisted",
            a_second(pull.comes),
            a_second(pull.each_s)
        ),
        Some(Stopped::When) => format!("{}{harm}, not now", a_second(pull.each_s)),
        Some(Stopped::Safe) => format!("nothing, in a safe place ({})", a_second(pull.each_s)),
        Some(Stopped::Mode) => {
            format!("nothing, its mode spares it ({})", a_second(pull.each_s))
        }
    }
}
