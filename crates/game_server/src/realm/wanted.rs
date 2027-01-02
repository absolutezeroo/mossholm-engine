//! [`WantedRealms`]: where a domain that is below the one that opens realms (`realms`) asks for one and hears of it, a tick
//! later. As there, who waits for a realm asks at each tick, and one that stops asking keeps nothing.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_persistence::RealmId;

/// Which realm: the file that describes it, and whose it is among those of that file.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct RealmName {
    /// `pack:name`.
    pub name: String,
    /// Empty for the only one of its file.
    pub key: String,
}

impl RealmName {
    /// The only one of the file `name`.
    #[must_use]
    pub fn only(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            key: String::new(),
        }
    }
}

/// What becomes of a realm that is wanted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Wanted {
    /// It may open yet.
    Opens,
    Open(RealmId),
    /// Not without somebody mending something.
    Never,
}

/// The realms that are wanted, each with what became of it at the last tick, and whether it was asked for since.
#[derive(Resource, Default, Debug)]
pub(crate) struct WantedRealms(BTreeMap<RealmName, (Wanted, bool)>);

impl WantedRealms {
    /// The realm `of` is wanted in this tick.
    pub(crate) fn ask(&mut self, of: &RealmName) -> Wanted {
        if let Some((answer, asked)) = self.0.get_mut(of) {
            *asked = true;
            return *answer;
        }
        self.0.insert(of.clone(), (Wanted::Opens, true));
        Wanted::Opens
    }

    /// Whether none is.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Says what becomes of each that was asked for since the last time, and forgets the others.
    pub(crate) fn answer(&mut self, mut becomes: impl FnMut(&RealmName) -> Wanted) {
        self.0.retain(|of, (answer, asked)| {
            let wanted = std::mem::take(asked);
            if wanted {
                *answer = becomes(of);
            }
            wanted
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_realm_is_wanted_for_as_long_as_it_is_asked_for() {
        let mut wanted = WantedRealms::default();
        let arena = RealmName::only("m:arena");
        assert_eq!(wanted.ask(&arena), Wanted::Opens);
        let open = Wanted::Open(RealmId::MAIN);
        wanted.answer(|_| open);
        assert_eq!(wanted.ask(&arena), open);
        wanted.answer(|_| Wanted::Never);
        // Nobody asked since.
        wanted.answer(|_| panic!("it is wanted no more"));
        assert!(wanted.is_empty());
        assert_eq!(wanted.ask(&arena), Wanted::Opens);
    }
}
