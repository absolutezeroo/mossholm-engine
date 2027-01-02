//! Which rules something changes for a player, by the names a mode's file has for them: those a realm lends, against those a
//! server lets no realm change.

use super::{Flight, HELD_RULES, HeldRule, ModeRules};

/// The rules of a mode that say more than yes or no.
const OTHER_RULES: [HeldRule; 3] = [
    ("fly", |rules| !matches!(rules.fly, Flight::No)),
    ("max_fly_speed", |rules| rules.max_fly_speed != 0),
    ("more_reach", |rules| rules.reach() != 0),
];
/// What a status alone allows.
const GLIDE: &str = "glide";

/// A set of rules: those of a mode's file that change what a player may do, and `glide`, which a status allows as it does
/// `fly`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RuleSet(u32);

const _: () = assert!(HELD_RULES.len() + OTHER_RULES.len() < 32);

impl RuleSet {
    pub const NONE: Self = Self(0);

    /// Every rule there is, by its place in a set.
    pub fn known() -> impl Iterator<Item = &'static str> {
        let of_modes = HELD_RULES.iter().chain(&OTHER_RULES);
        of_modes.map(|(name, _)| *name).chain([GLIDE])
    }

    /// Those of `rules` that are not as a player has them without any mode.
    #[must_use]
    pub fn changed_by(rules: &ModeRules) -> Self {
        let of_modes = HELD_RULES.iter().chain(&OTHER_RULES);
        let changed = (0..)
            .zip(of_modes)
            .filter(|(_, (_, read))| read(rules) != read(&ModeRules::PLAIN));
        Self(changed.fold(0, |all, (place, _): (u32, _)| all | 1 << place))
    }

    /// These and the rule `name`; `None` when there is none of that name.
    #[must_use]
    pub fn and(self, name: &str) -> Option<Self> {
        let (place, _) = (0_u32..)
            .zip(Self::known())
            .find(|(_, known)| *known == name)?;
        Some(Self(self.0 | 1 << place))
    }

    /// The first rule that is in both.
    #[must_use]
    pub fn first_shared(self, other: Self) -> Option<&'static str> {
        let both = self.0 & other.0;
        let mut known = (0_u32..).zip(Self::known());
        known.find_map(|(place, name)| (both & 1 << place != 0).then_some(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rule that holds for everybody is changed by a mode where it does not.
    #[test]
    fn a_mode_changes_what_is_not_as_without_any() {
        let rules = ModeRules {
            harmed: false,
            fly: Flight::May,
            ..ModeRules::PLAIN
        };
        let changed = RuleSet::changed_by(&rules);
        let expected = (RuleSet::default().and("harmed")).and_then(|set| set.and("fly"));
        assert_eq!(Some(changed), expected);
        assert_eq!(
            RuleSet::changed_by(&ModeRules::PLAIN),
            RuleSet::default(),
            "drops, builds and the rest are no gift"
        );
        let never = RuleSet::default().and("fly").unwrap();
        assert_eq!(changed.first_shared(never), Some("fly"));
        let never = RuleSet::default().and("catalogue").unwrap();
        assert_eq!(changed.first_shared(never), None);
    }

    #[test]
    fn every_rule_has_its_name() {
        for name in RuleSet::known() {
            let one = RuleSet::default().and(name).unwrap();
            assert_eq!(one.first_shared(one), Some(name));
        }
        assert_eq!(RuleSet::default().and("inventory"), None);
    }
}
