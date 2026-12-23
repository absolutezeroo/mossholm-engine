//! The runner's arithmetic: merging snapshots and the saturation rule.

use super::*;

#[test]
fn snapshots_merge_counters_and_distributions() {
    let mut a = Snapshot::new();
    a.started = 3;
    a.joined = 2;
    a.chunks_received = 40;
    a.join_ms.saturating_record(100);
    let mut b = Snapshot::new();
    b.started = 4;
    b.refused = 1;
    b.chunks_received = 2;
    b.join_ms.saturating_record(300);
    a.merge(&b);
    assert_eq!(
        (a.started, a.joined, a.refused, a.chunks_received),
        (7, 2, 1, 42)
    );
    assert_eq!(a.join_ms.len(), 2);
    assert!(a.join_ms.max() >= 300);
}

#[test]
fn a_run_is_saturated_when_its_threads_fall_a_tick_behind() {
    let tick_us = u64::try_from(TICK_DURATION.as_micros()).unwrap_or(u64::MAX);
    let mut on_time = Snapshot::new();
    for _ in 0..1_000 {
        on_time.lateness_us.saturating_record(200);
    }
    // One late iteration in a thousand is under the 99th percentile.
    on_time.lateness_us.saturating_record(tick_us * 3);
    assert!(!on_time.saturated());
    let mut behind = Snapshot::new();
    for _ in 0..1_000 {
        behind.lateness_us.saturating_record(tick_us * 2);
    }
    assert!(behind.saturated());
}

/// The counts of two threads' builders add up, by profile, and the rows keep the sums that
/// `cargo xtask load-test` reads.
#[test]
fn what_each_behaviour_sent_is_merged_and_written() {
    let builders = |sent, in_game| {
        let mut intents = IntentTable::default();
        for _ in 0..sent {
            intents.merge(&one_accepted_edit());
        }
        BehaviourCounts {
            bots: 2,
            in_game,
            intents,
        }
    };
    let mut a = Snapshot::new();
    a.behaviours.insert(Profile::Builder, builders(3, 2));
    let mut b = Snapshot::new();
    b.behaviours.insert(Profile::Builder, builders(4, 1));
    b.behaviours.insert(
        Profile::Idle,
        BehaviourCounts {
            bots: 5,
            ..default()
        },
    );
    a.merge(&b);
    assert_eq!(a.intents(IntentKind::EditRequest).accepted, 7);

    let row = Row::Interval(Interval::new(Instant::now(), &a));
    let row = serde_json::to_value(&row).unwrap();
    assert_eq!(row["edits_sent"], 7);
    assert_eq!(row["edits_accepted"], 7);
    assert_eq!(
        row["behaviours"],
        serde_json::json!({
            "idle": { "bots": 5, "in_game": 0, "intents": {} },
            "builder": {
                "bots": 4,
                "in_game": 3,
                "intents": {
                    "edit_request": { "sent": 7, "accepted": 7, "rejected": 0, "held_back": 0 },
                },
            },
        })
    );
}

/// What a builder counts for one accepted edit.
fn one_accepted_edit() -> IntentTable {
    use crate::behaviour::{Answer, BehaviourParams, BotRng};
    let mut builder = Behaviour::new(
        Profile::Builder,
        BotRng::for_bot(1, 1),
        &BehaviourParams::default(),
    );
    let feet = Some(game_voxel::BlockPos::new(0, 5, 0));
    while builder.decide(feet, &[], &[], None).intents.is_empty() {}
    builder.hear(&[Answer::Edit {
        seq: 1,
        result: game_protocol::EditResult::Accepted,
    }]);
    builder.counts().clone()
}
