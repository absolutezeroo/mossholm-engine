//! The bots' pace is the server's: `game_bots` may not depend on the server, so its limits are
//! written twice, and compared here. Slower, a bot would load the server less than a player may;
//! faster, the run would measure refusals.

use game_bots::behaviour::IntentKind;
use game_server::{
    DEFAULT_APPEARANCE_COOLDOWN_TICKS, DEFAULT_COMMAND_REFILL_TICKS,
    DEFAULT_SLOT_ACTION_REFILL_TICKS, DEFAULT_VIEW_COOLDOWN_TICKS, EDIT_REFILL_TICKS,
};

#[test]
fn the_bots_keep_to_the_servers_default_limits() {
    for (kind, server) in [
        (IntentKind::EditRequest, EDIT_REFILL_TICKS),
        (IntentKind::Command, DEFAULT_COMMAND_REFILL_TICKS),
        (IntentKind::SetViewDistance, DEFAULT_VIEW_COOLDOWN_TICKS),
        // The far view's cooldown is the view distance's (`game_server::far`).
        (IntentKind::SetFarView, DEFAULT_VIEW_COOLDOWN_TICKS),
        (IntentKind::SetAppearance, DEFAULT_APPEARANCE_COOLDOWN_TICKS),
        (IntentKind::SlotAction, DEFAULT_SLOT_ACTION_REFILL_TICKS),
    ] {
        assert_eq!(kind.interval_ticks(), u64::from(server), "{kind:?}");
    }
}
