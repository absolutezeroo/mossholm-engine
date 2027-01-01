//! The list `harms` of the death screen: what led to it, in words.

use game_content::status_looks::StatusLooks;
use game_protocol::{DeathLine, DeathPart};

use crate::looks::Item;
use crate::texts::Texts;

/// Each line as the packs' look shows it. A protection whose look is kept out of the player's list is left out.
pub(super) fn items(lines: &[DeathLine], looks: Option<&StatusLooks>, texts: &Texts) -> Vec<Item> {
    (lines.iter())
        .filter_map(|line| item(line, looks, texts))
        .collect()
}

fn item(line: &DeathLine, looks: Option<&StatusLooks>, texts: &Texts) -> Option<Item> {
    let (name, took, holds) = match &line.what {
        DeathPart::Harm { harm, taken } => {
            (texts.name("harm", harm.as_str()), took(*taken), Vec::new())
        }
        DeathPart::Ended { status } => {
            let id = status.as_str();
            let look = looks.and_then(|looks| looks.statuses.get(id));
            if look.is_some_and(|look| look.hidden) {
                return None;
            }
            let key = look.and_then(|look| look.name.as_deref());
            let name = key.map_or_else(|| texts.name("status", id), |key| texts.get(key));
            (name, texts.get("mossholm.death.ended"), vec!["ended"])
        }
    };
    let ago = match line.ago_s {
        0 => texts.get("mossholm.death.just_now"),
        seconds => texts.say("mossholm.death.ago", &[&seconds]),
    };
    Some(Item {
        values: vec![("name", name), ("took", took), ("ago", ago)],
        holds,
        ..Item::default()
    })
}

/// What a harm took, in thousandths, to the nearest tenth, and never nothing: `-6`, `-2.5`.
fn took(taken: u32) -> String {
    let tenths = (taken.saturating_add(50) / 100).max(1);
    match tenths % 10 {
        0 => format!("-{}", tenths / 10),
        part => format!("-{}.{part}", tenths / 10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_taken_is_told_to_the_tenth() {
        let told = [1, 949, 950, 2_500, 6_000, 19_999, u32::MAX].map(took);
        assert_eq!(
            told,
            ["-0.1", "-0.9", "-1", "-2.5", "-6", "-20", "-4294967.2"]
        );
    }
}
