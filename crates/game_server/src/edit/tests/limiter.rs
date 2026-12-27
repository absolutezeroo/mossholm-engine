//! How often a link may edit and press.

use game_protocol::Edit;
use game_sim::{BodyMotion, EDIT_COOLDOWN_TICKS, EditCooldown, EditError};

use super::{NO_CAP, NOW, brk, editor, fixture};
use crate::edit::limiter::MAX_EDIT_LATENESS_TICKS;
use crate::edit::*;
use crate::world::ChunkResidency;

#[test]
fn rate_limit_rejects_past_the_burst_then_refills() {
    let mut f = fixture();
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    // Every request takes a token, even one the rules refuse (breaking air here).
    for _ in 0..EDIT_BURST {
        assert_eq!(
            f.edit(brk(0, 5, 0), &mut limiter),
            Err(EditRejection::Rule(EditError::BreakAir))
        );
    }
    let before = f.world.clone();
    assert_eq!(
        f.edit(brk(3, 0, 0), &mut limiter),
        Err(EditRejection::RateLimited)
    );
    assert_eq!(f.world, before);
    // One token back per EDIT_REFILL_TICKS.
    let players = [BodyMotion::DEFAULT.aabb(f.feet)];
    let later = Tick(NOW.0 + EDIT_REFILL_TICKS);
    let mut run = |now| {
        check_and_apply(
            &mut EditContext {
                world: &mut f.world,
                registry: &f.registry,
                players: &players,
                residency: &mut ChunkResidency::default(),
                caps: NO_CAP,
                now,
                scheduled: None,
                timed: None,
                worked: None,
            },
            brk(3, 0, 0),
            editor(f.feet),
            &mut limiter,
        )
    };
    assert!(run(later).is_ok());
    assert_eq!(run(later), Err(EditRejection::RateLimited));
}

#[test]
fn configured_limits_size_and_refill_the_bucket() {
    let limits = EditLimits {
        burst: 2,
        refill_ticks: 30,
        ..EditLimits::default()
    };
    let mut limiter = EditLimiter::new(NOW, &limits);
    assert!(limiter.take_token(NOW));
    assert!(limiter.take_token(NOW));
    assert!(!limiter.take_token(NOW));
    assert!(!limiter.take_token(Tick(NOW.0 + 29)));
    assert!(limiter.take_token(Tick(NOW.0 + 30)));
    // A long pause refills up to the configured burst only.
    let much_later = Tick(NOW.0 + 3_000);
    assert!(limiter.take_token(much_later));
    assert!(limiter.take_token(much_later));
    assert!(!limiter.take_token(much_later));
    // A zero refill period would divide by zero: clamped to 1.
    let mut limiter = EditLimiter::new(
        NOW,
        &EditLimits {
            refill_ticks: 0,
            ..limits
        },
    );
    assert!(limiter.take_token(Tick(NOW.0 + 1)));
}

#[test]
fn bucket_survives_tick_wrap_around() {
    let mut limiter = EditLimiter::new(Tick(u32::MAX - 1), &EditLimits::default());
    for _ in 0..EDIT_BURST {
        assert!(limiter.take_token(Tick(u32::MAX - 1)));
    }
    assert!(!limiter.take_token(Tick(u32::MAX)));
    // u32::MAX - 1 + 6 wraps to 4.
    assert!(limiter.take_token(Tick(4)));
    assert!(!limiter.take_token(Tick(4)));
}

/// The client measured its cooldown between its clicks; the packet of the first came
/// late. Measured between their arrivals, the second was refused.
#[test]
fn edits_rightly_spaced_are_accepted_however_close_they_arrive() {
    let at = |tick: u32| Tick(NOW.0 + tick);
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    // Made at 0, applied at 4; then made and applied at 6.
    for (asked, now) in [(0, 4), (6, 6), (12, 26), (18, 26), (24, 26)] {
        let made = limiter.made_at(at(asked), at(now));
        assert_eq!(made, at(asked));
        assert!(limiter.cooldown.is_ready(made), "made at {asked}");
        limiter.cooldown = EditCooldown::armed_at(made);
    }
    assert!(
        !limiter.cooldown.is_ready(limiter.made_at(at(29), at(35))),
        "made five ticks after the last"
    );
}

/// What lying about its ticks gains a client: the few edits of one lateness together after a
/// pause, then the same rate as everyone.
#[test]
fn backdated_edits_are_a_short_burst_never_a_faster_rate() {
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let mut accepted = |now: u32| {
        let now = Tick(NOW.0 + now);
        (0..=1_000)
            .rev()
            .filter(|&ago| {
                let made = limiter.made_at(Tick(now.0 - ago), now);
                let ready = limiter.cooldown.is_ready(made);
                if ready {
                    limiter.cooldown = EditCooldown::armed_at(made);
                }
                ready
            })
            .count()
    };
    assert_eq!(accepted(1_000), 3, "after a long pause");
    let ticks = 600;
    let after: usize = (1_001..=1_000 + ticks).map(&mut accepted).sum();
    assert_eq!(after, usize::try_from(ticks / EDIT_COOLDOWN_TICKS).unwrap());
}

/// The tick is the client's word: it never makes an edit sooner than it could have been.
#[test]
fn a_false_tick_never_shortens_the_cooldown() {
    let at = |tick: u32| Tick(NOW.0 + tick);
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    limiter.cooldown = EditCooldown::armed_at(at(100));
    // Before the last edit, to come, and absurd ones.
    for asked in [at(99), at(0), at(103), Tick(0), at(1 << 31), Tick(u32::MAX)] {
        let made = limiter.made_at(asked, at(102));
        assert!(
            (at(100).0..=at(102).0).contains(&made.0),
            "{asked:?}: {made:?}"
        );
        assert!(!limiter.cooldown.is_ready(made), "{asked:?}");
    }
    // A tick long gone counts for the oldest one allowed.
    assert_eq!(
        limiter.made_at(at(101), at(1_000)),
        at(1_000 - MAX_EDIT_LATENESS_TICKS)
    );
    // Across the wrap.
    let limiter = EditLimiter::new(Tick(u32::MAX), &EditLimits::default());
    assert_eq!(limiter.made_at(Tick(u32::MAX), Tick(3)), Tick(u32::MAX));
}

/// ADR 0041's amendment: presses have a bucket of their own, on top of the edits': an empty one
/// refuses a press before the world is looked at, and still lets the player break; it refills.
#[test]
fn presses_have_their_own_rate() {
    let mut f = fixture();
    let limits = EditLimits {
        interact_burst: 2,
        interact_refill_ticks: 30,
        ..EditLimits::default()
    };
    let mut limiter = EditLimiter::new(NOW, &limits);
    let who = editor(f.feet);
    let press = Edit::Interact {
        block: BlockPos::new(3, 0, 0),
        face: game_voxel::Face::PosY,
        hit: [128, 255, 128],
        expected: f.stone,
    };
    let mut run = |edit, now| {
        let mut ctx = EditContext {
            world: &mut f.world,
            registry: &f.registry,
            players: &[],
            residency: &mut ChunkResidency::default(),
            caps: NO_CAP,
            now,
            scheduled: None,
            timed: None,
            worked: None,
        };
        check_and_apply(&mut ctx, edit, who, &mut limiter)
    };
    let judged = Err(EditRejection::Rule(EditError::NotInteractive));
    assert_eq!(run(press, NOW), judged);
    assert_eq!(run(press, NOW), judged);
    assert_eq!(run(press, NOW), Err(EditRejection::RateLimited));
    assert!(run(brk(3, 0, 0), NOW).is_ok(), "edits have their own");
    let later = Tick(NOW.0 + 30);
    assert_ne!(run(press, later), Err(EditRejection::RateLimited));
}

/// ADR 0041: a request sent again, or an older one, is no request; the number wraps.
#[test]
fn a_request_sent_again_is_not_new() {
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let mut new = |seq| limiter.is_new(seq);
    assert!(new(0), "the first, whatever it is");
    assert!(!new(0));
    assert!(new(1) && new(7), "a gap: requests dropped before");
    assert!(!new(7) && !new(1) && !new(u32::MAX));
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let mut new = |seq| limiter.is_new(seq);
    assert!(new(u32::MAX) && new(0) && !new(u32::MAX));
}
