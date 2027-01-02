//! What a client is shown when its player goes to another realm (ADR 0109): a land, then another, over channels that
//! keep no order between them.
//!
//! The link counts them ([`LandShown`]). On the `World` channel the client is told of the next one before anything of it,
//! and answers once it has forgotten the last (`ClientIntent::RealmEntered`). Until then nothing it asks is of the new
//! land. On the creatures' channel and on that of the far land nothing of the new one is sent before the answer either, and
//! a mark comes first ([`LandMark`]), by which the client knows that what follows is of it.
//!
//! Who keeps what a link was told of the land it leaves forgets it at [`LandLeft`].

use bevy::prelude::*;
use game_persistence::RealmId;

/// On a link: the land its client is shown, the one its player is in.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct LandShown {
    /// 0 for the main one, if the player joined in it: the client is told nothing of it.
    epoch: u32,
    /// The client forgot the one before.
    entered: bool,
}

impl Default for LandShown {
    fn default() -> Self {
        Self {
            epoch: 0,
            entered: true,
        }
    }
}

impl LandShown {
    /// Another land, which the client is to be told of by that epoch.
    pub(crate) fn next(self) -> Self {
        Self {
            // Never again that of the first one.
            epoch: self.epoch.wrapping_add(1).max(1),
            entered: false,
        }
    }

    pub(crate) const fn epoch(self) -> u32 {
        self.epoch
    }

    /// Whether what the client asks is of this land.
    pub(crate) const fn is_entered(self) -> bool {
        self.entered
    }

    /// The client says that it forgot the land before that of `epoch`. Whether that was awaited.
    pub(crate) fn answer(&mut self, epoch: u32) -> bool {
        let awaited = !self.entered && self.epoch == epoch;
        self.entered |= awaited;
        awaited
    }
}

/// The last land whose mark was sent on a channel, for whoever fills that channel.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct LandMark(u32);

/// What may be sent of a land on a channel that has marks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Marked {
    /// Nothing: the client would take it for something of the land it leaves.
    NotYet,
    /// The mark of that epoch, then the rest.
    First(u32),
    Already,
}

impl LandMark {
    /// What may be sent now of `land`; the mark it asks for is sent.
    pub(crate) fn of(&mut self, land: LandShown) -> Marked {
        if !land.entered {
            return Marked::NotYet;
        }
        if self.0 == land.epoch {
            return Marked::Already;
        }
        self.0 = land.epoch;
        Marked::First(land.epoch)
    }
}

/// The client of `link` is shown another land than that of `from` from now on, whose stream of chunks is there already.
#[derive(Event, Clone, Copy, Debug)]
pub(crate) struct LandLeft {
    pub link: Entity,
    pub from: RealmId,
}

/// Whoever keeps `T` on a link forgets it all with the land the client leaves.
pub(crate) fn forgets_with_land<
    T: Component<Mutability = bevy::ecs::component::Mutable> + Default,
>(
    app: &mut App,
) {
    app.add_observer(
        |left: On<'_, '_, LandLeft>, mut links: Query<'_, '_, &mut T>| {
            if let Ok(mut kept) = links.get_mut(left.link) {
                *kept = T::default();
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_land_is_entered_by_its_own_answer_once() {
        let first = LandShown::default();
        assert!(first.is_entered());
        let mut land = first.next();
        assert!(!land.answer(0), "that of the land before");
        assert!(!land.answer(2), "one that was never told");
        assert!(!land.is_entered());
        assert!(land.answer(1));
        assert!(land.is_entered());
        assert!(!land.answer(1), "nothing is awaited any more");
        // Two in a row: the answer to the first is late.
        let mut land = land.next().next();
        assert!(!land.answer(2));
        assert!(land.answer(3));
    }

    #[test]
    fn a_mark_comes_once_and_after_the_answer() {
        let (mut mark, mut land) = (LandMark::default(), LandShown::default());
        assert_eq!(mark.of(land), Marked::Already, "the land of the join");
        land = land.next();
        assert_eq!(mark.of(land), Marked::NotYet);
        land.answer(1);
        assert_eq!(mark.of(land), Marked::First(1));
        assert_eq!(mark.of(land), Marked::Already);
    }

    /// The numbers go round, and the first land's never comes back.
    #[test]
    fn the_numbers_go_round_past_the_first() {
        let last = LandShown {
            epoch: u32::MAX,
            entered: true,
        };
        assert_eq!(last.next().epoch(), 1);
    }
}
