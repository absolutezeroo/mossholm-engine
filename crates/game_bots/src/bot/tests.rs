//! The bot's pure parts.

use super::*;

#[test]
fn chunks_are_acknowledged_in_whole_counts_never_zero() {
    assert_eq!(chunk_acks(0).count(), 0);
    assert_eq!(chunk_acks(7).collect::<Vec<_>>(), [7]);
    assert_eq!(
        chunk_acks(u64::from(u16::MAX)).collect::<Vec<_>>(),
        [u16::MAX]
    );
    assert_eq!(
        chunk_acks(u64::from(u16::MAX) * 2 + 3).collect::<Vec<_>>(),
        [u16::MAX, u16::MAX, 3]
    );
}

#[test]
fn a_bot_app_has_the_protocol_and_no_content() {
    let app = bot_app();
    assert!(app.world().contains_resource::<BotStats>());
    assert!(app.world().contains_resource::<BotInput>());
    // No registry: the client simulation never moves the bot's player.
    assert!(!app.world().contains_resource::<game_sim::Blocks>());
}

#[test]
fn bots_connect_only_to_this_machine_or_a_private_network() {
    let local = [
        "127.0.0.1:5000",
        "10.1.2.3:5000",
        "172.16.0.9:5000",
        "172.31.255.1:5000",
        "192.168.1.20:5000",
        "169.254.3.4:5000",
        "[::1]:5000",
        "[fd12:3456::1]:5000",
        "[fe80::1]:5000",
    ];
    for address in local {
        assert!(
            is_local_address(address.parse().expect("an address")),
            "{address}"
        );
    }
    let public = [
        "8.8.8.8:5000",
        "172.32.0.1:5000",
        "192.169.0.1:5000",
        "[2001:db8::1]:5000",
        "0.0.0.0:5000",
    ];
    for address in public {
        assert!(
            !is_local_address(address.parse().expect("an address")),
            "{address}"
        );
    }
}
