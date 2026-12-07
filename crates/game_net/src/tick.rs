//! lightyear's `LocalTimeline` is the only clock; `game_sim::Tick` is a copy of it.

use bevy::prelude::*;
use lightyear::prelude::{LocalTimeline, TimelineSystems};

/// Copies the timeline right after lightyear increments it in `FixedFirst`. The timeline also
/// steps during rollbacks and jumps on resync (`LocalTimelineShift`): copying it every fixed
/// step follows both, so `FixedUpdate` always sees the tick being simulated.
pub(crate) fn plugin(app: &mut App) {
    app.add_systems(
        FixedFirst,
        copy_timeline_tick.after(TimelineSystems::IncrementLocal),
    );
}

fn copy_timeline_tick(timeline: Res<'_, LocalTimeline>, mut tick: ResMut<'_, game_sim::Tick>) {
    tick.0 = timeline.tick().0;
}
