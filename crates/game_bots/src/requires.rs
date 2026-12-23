//! What a scenario must have exercised (`requires` in `bots.ron`): counters, each with the least
//! it must rise by while every bot plays. `cargo xtask load-test` checks them after the run and
//! fails one that measured nothing. Here, only their names.

use std::collections::BTreeMap;

use crate::behaviour::{IntentKind, Mix, Profile};

/// By counter name, the least it must rise by.
pub type Requires = BTreeMap<String, u64>;

/// The counts of an action that a scenario may require ([`crate::behaviour::IntentCounts`]).
const COUNTS: [&str; 3] = ["sent", "accepted", "rejected"];

/// Why `name` cannot be required of bots that play `mix`; `None` if it can. A server's counter
/// is only known to the server: `cargo xtask load-test` looks for it in its first row.
pub(crate) fn refusal(name: &str, mix: Mix) -> Option<String> {
    let mut parts = name.split('.');
    let (first, second, third) = (parts.next(), parts.next(), parts.next());
    if parts.next().is_some() {
        return Some(wrong_name());
    }
    match (first, second, third) {
        (Some("server"), Some(field), None) if !field.is_empty() => None,
        (Some(behaviour), Some(kind), Some(count)) => {
            let known =
                IntentKind::ALL.iter().any(|known| known.name() == kind) && COUNTS.contains(&count);
            let weight = |(profile, weight): &(Profile, u32)| {
                (profile.name() == behaviour).then_some(*weight)
            };
            match mix.weights().iter().find_map(weight) {
                Some(0) if known => Some(format!("no bot plays `{behaviour}` in this mix")),
                Some(_) if known => None,
                _ => Some(wrong_name()),
            }
        }
        _ => Some(wrong_name()),
    }
}

fn wrong_name() -> String {
    let kinds = IntentKind::ALL.map(IntentKind::name).join(", ");
    format!(
        "expected `server.<number of its interval rows>` or `<behaviour>.<action>.<count>`, \
         action one of {kinds}, count one of {}",
        COUNTS.join(", ")
    )
}
