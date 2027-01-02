//! The shipped models, moved by the bodies of their kinds.

use std::collections::BTreeSet;

use bevy::gltf::{Gltf, GltfNode};
use game_content::creature_looks::CreatureLooks;
use game_content::creatures::Between;
use game_sim::BodyMotion;

use super::super::clips::BonePose;
use super::super::clips::tests::{apart, loaded, wait_for};
use super::*;
use crate::content::{default_content_dir, load_creature_looks, load_critters};

const FRAME: f32 = 1.0 / 60.0;

/// Those of creatures: critters have the clips they need, and no more.
fn looks() -> CreatureLooks {
    let mut looks = load_creature_looks(&default_content_dir(), None).unwrap();
    for critter in load_critters(&default_content_dir(), None)
        .unwrap()
        .values()
    {
        looks.remove(&critter.look);
    }
    looks
}

/// What it plays when it is told to, without what it does by itself: an ear that flicks is not an act that is seen.
fn animator(looks: &CreatureLooks, name: &str) -> CreatureAnimator {
    let mut look = CreatureLook::clone(&looks[name]);
    look.fidgets.clear();
    with_fidgets(&look, name)
}

/// As [`animator`], with all that `look` has.
fn with_fidgets(look: &CreatureLook, name: &str) -> CreatureAnimator {
    let (clips, problems) = clips(look, &look.clip_models());
    assert!(problems.is_empty(), "{name}: {problems:?}");
    let one = OneOfAKind { own: 0, size: 1.0 };
    CreatureAnimator::new(Arc::new(clips.unwrap()), Vec::new(), one)
}

/// What `look` plays, of its own model and of `others`, those that only give it clips and are loaded.
fn clips(look: &CreatureLook, others: &BTreeSet<&str>) -> (Option<CreatureClips>, Vec<String>) {
    let (mut app, model) = loaded(&default_content_dir(), look.model.clone());
    let server = app.world().resource::<AssetServer>().clone();
    let others: Vec<(String, Handle<Gltf>)> = (others.iter())
        .map(|path| ((*path).to_owned(), server.load((*path).to_owned())))
        .collect();
    for (_, other) in &others {
        wait_for(&mut app, other);
    }
    let world = app.world();
    let gltfs = world.resource::<Assets<Gltf>>();
    let others = (others.iter())
        .map(|(path, other)| (path.clone(), gltfs.get(other).unwrap()))
        .collect();
    let models = Models {
        body: gltfs.get(&model).unwrap(),
        others: &others,
        nodes: world.resource::<Assets<GltfNode>>(),
        animations: world.resource::<Assets<AnimationClip>>(),
    };
    let (unread, mut problems) = UnreadClips::find(models, look);
    let clips = unread.map(|unread| {
        let (clips, more) = unread.read();
        problems.extend(more);
        clips
    });
    (clips, problems)
}

fn motion(speed: f32, on_ground: bool) -> Motion {
    Motion {
        speed,
        vertical: if on_ground { 0.0 } else { -8.0 },
        on_ground,
        sneaking: false,
        flying: false,
        gliding: false,
        lying: false,
        climbing: false,
        gait: Gait::of(&BodyMotion::DEFAULT),
        fluid: None,
    }
}

fn played(animator: &mut CreatureAnimator, motion: Motion, frames: u32) -> Vec<BonePose> {
    does(animator, motion, (None, None), frames)
}

/// As [`played`], doing an act and looking somewhere.
fn does(
    animator: &mut CreatureAnimator,
    motion: Motion,
    (act, faces): (Option<&str>, Option<Faces>),
    frames: u32,
) -> Vec<BonePose> {
    let act = act.map(|act| ActName::new(act).unwrap());
    for _ in 0..frames {
        let does = (act.as_ref(), faces);
        animator.advance(FRAME, motion, does, &AnimationSettings::default());
    }
    animator.pose.bones().to_vec()
}

fn widest(a: &[BonePose], b: &[BonePose]) -> f32 {
    assert!(a.len() == b.len() && !a.is_empty());
    let turns = a.iter().zip(b).map(|(a, b)| apart(a.rotation, b.rotation));
    turns.fold(0.0, f32::max)
}

/// Every shipped creature has its three clips, and walks and runs without a jump of its legs.
#[test]
fn the_shipped_creatures_move() {
    let looks = looks();
    assert!(!looks.is_empty());
    let gait = Gait::of(&BodyMotion::DEFAULT);
    for name in looks.keys() {
        let mut animator = animator(&looks, name);
        played(&mut animator, motion(0.0, true), 30);
        assert_eq!(animator.fades.current(), BodySlot::Idle, "{name}");
        let still = animator.pose.bones().to_vec();
        for (speed, slot) in [(gait.walk, BodySlot::Walk), (gait.run, BodySlot::Run)] {
            played(&mut animator, motion(speed, true), 1);
            assert_eq!(animator.fades.current(), slot, "{name}");
            let mut stepped: f32 = 0.0;
            for _ in 0..60 {
                let now = played(&mut animator, motion(speed, true), 1);
                stepped = stepped.max(widest(&still, &now));
            }
            assert!(stepped > 10.0, "{name}: {slot:?}: {stepped}");
        }
    }
}

/// Its wings beat as it climbs or hangs in one place, are held out as it goes down, and now one, now the other on its way.
#[test]
fn one_that_glides_does_so_between_two_climbs() {
    let glides = Glides {
        for_s: Between::new(2.0, 4.0),
        beats_s: Between::one(1.0),
    };
    let flies = |speed: f32, sneaking: bool| Motion {
        flying: true,
        sneaking,
        ..motion(speed, false)
    };
    let mut wings = Wings::default();
    let mut out = |motion: Motion, climbs: bool| -> usize {
        let frames = (0..1200).filter(|_| wings.go_on(glides, FRAME, motion, climbs));
        frames.count()
    };
    assert_eq!(out(flies(6.0, false), true), 0);
    assert_eq!(out(flies(0.2, false), false), 0);
    assert_eq!(out(flies(6.0, true), false), 1200);
    // Of twenty seconds, some three quarters.
    let on_its_way = out(flies(6.0, false), false);
    assert!((700..1080).contains(&on_its_way), "{on_its_way}");
}

/// The shipped ones that fly play it, and those that glide have a clip for it.
#[test]
fn the_shipped_creatures_that_fly_beat_their_wings() {
    let looks = looks();
    let fliers = looks
        .iter()
        .filter(|(_, look)| look.plays.contains_key(&BodySlot::Fly));
    let mut seen = 0;
    for (name, look) in fliers {
        seen += 1;
        assert_eq!(
            look.glides.is_some(),
            look.plays.contains_key(&BodySlot::Glide),
            "{name}"
        );
        let mut animator = animator(&looks, name);
        let still = played(&mut animator, motion(0.0, true), 30);
        for slot in [BodySlot::Fly, BodySlot::Glide] {
            if !look.plays.contains_key(&slot) {
                continue;
            }
            let glides = slot == BodySlot::Glide;
            let flies = Motion {
                flying: !glides,
                gliding: glides,
                ..motion(5.0, false)
            };
            let open = played(&mut animator, flies, 40);
            assert_eq!(animator.does(), slot, "{name}");
            assert!(widest(&still, &open) > 30.0, "{name}: {slot:?}");
        }
    }
    assert!(seen >= 10, "{seen}");
}

/// Those that hold on to blocks step as they go over them, any way, and stand there at rest.
#[test]
fn the_shipped_creatures_that_climb_step_over_what_they_hold() {
    let looks = looks();
    let climbers = looks
        .iter()
        .filter(|(_, look)| look.plays.contains_key(&BodySlot::Climb));
    let mut seen = 0;
    for (name, _) in climbers {
        seen += 1;
        let mut animator = animator(&looks, name);
        let still = played(&mut animator, motion(0.0, true), 30);
        for (speed, vertical) in [(0.0, 2.5), (0.0, -2.5), (2.5, 0.0)] {
            let goes = Motion {
                vertical,
                sneaking: vertical < 0.0,
                ..motion(speed, false)
            };
            let goes = over_a_block(goes, 0.5);
            let mut stepped: f32 = 0.0;
            for _ in 0..60 {
                let now = played(&mut animator, goes, 1);
                stepped = stepped.max(widest(&still, &now));
            }
            assert_eq!(animator.does(), BodySlot::Climb, "{name}");
            assert!(stepped > 10.0, "{name}: {stepped}");
            let rests = Motion {
                vertical: 0.0,
                ..motion(0.0, false)
            };
            played(&mut animator, over_a_block(rests, 0.5), 2);
            assert_eq!(animator.does(), BodySlot::Idle, "{name}");
        }
    }
    assert!(seen >= 2, "{seen}");
}

/// Every shipped critter beats its wings in the air, moves its legs as it crawls, and none jumps from one to the other.
#[test]
fn the_shipped_critters_move() {
    let looks = load_creature_looks(&default_content_dir(), None).unwrap();
    let critters = load_critters(&default_content_dir(), None).unwrap();
    assert!(critters.len() >= 4);
    let still = motion(0.0, true);
    for (name, critter) in &critters {
        let mut animator = animator(&looks, &critter.look);
        let rests = played(&mut animator, still, 30);
        let farthest = |animator: &mut CreatureAnimator, motion: Motion, act| {
            let frames = (0..60).map(|_| does(animator, motion, (act, None), 1));
            frames.fold(0.0, |far: f32, now| far.max(widest(&rests, &now)))
        };
        if critter.flies.is_some() {
            let flies = Motion {
                flying: true,
                ..motion(1.5, false)
            };
            assert!(farthest(&mut animator, flies, None) > 20.0, "{name}");
            assert_eq!(animator.does(), BodySlot::Fly, "{name}");
        }
        if critter.crawls.is_some() {
            played(&mut animator, still, 60);
            let crawl = Some(game_content::critters::CRAWL);
            assert!(farthest(&mut animator, still, crawl) > 5.0, "{name}");
        }
    }
}

/// One without a clip for a fall goes on standing, and walks again where it lands; one with wings beats them.
#[test]
fn one_falls_with_what_it_has() {
    let looks = looks();
    for (name, falls) in [
        ("mossholm_survival:cow", BodySlot::Idle),
        ("mossholm_survival:hen", BodySlot::Fall),
    ] {
        let mut animator = animator(&looks, name);
        let walk = Gait::of(&BodyMotion::DEFAULT).walk;
        played(&mut animator, motion(walk, true), 20);
        played(&mut animator, motion(walk, false), 20);
        assert_eq!(animator.fades.current(), falls, "{name}");
        played(&mut animator, motion(walk, true), 1);
        assert_eq!(animator.fades.current(), BodySlot::Walk, "{name}");
    }
}

/// Every act of a shipped look comes in and goes without a jump, and is over once the creature walks, but for those
/// that are played on the move.
#[test]
fn the_shipped_creatures_do_what_they_are_told_to() {
    let looks = looks();
    let still = motion(0.0, true);
    for (name, look) in &looks {
        assert!(!look.acts.is_empty(), "{name}");
        for (act, says) in &look.acts {
            let mut animator = animator(&looks, name);
            assert_eq!(animator.clips.head.is_some(), look.head.is_some());
            let mut last = played(&mut animator, still, 30);
            let stands = last.clone();
            let mut farthest: f32 = 0.0;
            let mut frames = |animator: &mut CreatureAnimator, act: Option<&str>| {
                for _ in 0..90 {
                    let now = does(animator, still, (act, None), 1);
                    let jump = widest(&last, &now);
                    // A bird pecks fast.
                    assert!(jump < 25.0, "{name}: {act:?}: {jump}");
                    farthest = farthest.max(widest(&stands, &now));
                    last = now;
                }
            };
            frames(&mut animator, Some(act));
            assert_eq!(animator.acting.0.len(), 1, "{name}: {act}");
            frames(&mut animator, None);
            assert!(animator.acting.0.is_empty(), "{name}: {act}");
            assert!(farthest > 5.0, "{name}: {act}: {farthest}");

            does(&mut animator, still, (Some(act), None), 90);
            let walk = motion(Gait::of(&BodyMotion::DEFAULT).walk, true);
            // Said to do it still, as a message on its way may.
            does(&mut animator, walk, (Some(act), None), 20);
            let goes_on = usize::from(says.moving);
            assert_eq!(
                animator.acting.0.len(),
                goes_on,
                "{name}: {act} as it walks"
            );
        }
    }
}

/// A clip of the model of another pack, made for a larger one, moves the bones of the same names from where this one
/// has them. One whose model is not loaded shows nothing, and costs nothing else.
#[test]
fn an_act_may_play_the_clip_of_another_model() {
    let looks = looks();
    let name = "mossholm_survival:donkey_foal";
    let look = &looks[name];
    assert_ne!(look.acts["wonder"].model, None);
    let mut foal = animator(&looks, name);
    let rests: Vec<BonePose> = foal.clips.body.skeleton.rests().copied().collect();
    let still = motion(0.0, true);
    let stands = played(&mut foal, still, 30);
    let mut turned: f32 = 0.0;
    for _ in 0..180 {
        let now = does(&mut foal, still, (Some("wonder"), None), 1);
        turned = turned.max(widest(&stands, &now));
        for (rest, bone) in rests.iter().zip(&now) {
            let far = rest.translation.distance(bone.translation);
            // The larger one's body is 0.3 higher.
            assert!(far < 0.1, "{far}");
        }
    }
    assert!(turned > 20.0, "{turned}");

    let (clips, problems) = clips(look, &BTreeSet::new());
    let told = [
        "the act `wonder`: `load`: its model is not loaded",
        "the fidget `looks_back`: `load`: its model is not loaded",
    ];
    assert_eq!(problems, told);
    let clips = clips.unwrap();
    assert_eq!(clips.fidgets.len(), look.fidgets.len() - 1);
    assert!(!clips.acts.contains_key("wonder") && clips.acts.contains_key("graze"));
}

/// One that strikes on the run is seen to strike, over the steps it goes on with.
#[test]
fn a_blow_is_seen_over_the_steps() {
    let looks = looks();
    let gait = Gait::of(&BodyMotion::DEFAULT);
    let strike = |act: Option<&str>| {
        let mut animator = animator(&looks, "mossholm_survival:wolf");
        let runs = motion(gait.run, true);
        played(&mut animator, runs, 30);
        // Frame after frame: a blow comes back to where it began.
        let frames: Vec<_> = (0..45)
            .map(|_| does(&mut animator, runs, (act, None), 1))
            .collect();
        assert_eq!(animator.fades.current(), BodySlot::Run);
        frames
    };
    let (runs, bites) = (strike(None), strike(Some("bite")));
    let far = runs
        .iter()
        .zip(&bites)
        .map(|(one, other)| widest(one, other));
    let far = far.fold(0.0, f32::max);
    assert!(far > 5.0, "{far}");
}

/// From one act to another, it never stands up in between; one its model has no clip for shows nothing.
#[test]
fn one_act_comes_in_over_another() {
    let looks = looks();
    let mut animator = animator(&looks, "mossholm_survival:cow");
    let still = motion(0.0, true);
    does(&mut animator, still, (Some("lie"), None), 90);
    does(&mut animator, still, (Some("sleep"), None), 10);
    let shown: Vec<_> = (animator.acting.0.iter())
        .map(|fading| (fading.name.as_str().to_owned(), fading.shown))
        .collect();
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0], ("lie".to_owned(), 1.0));
    assert!(shown[1].0 == "sleep" && shown[1].1 < 1.0);
    // Back and forth without end, no more than a few are kept.
    for turn in 0..40 {
        let act = if turn % 2 == 0 { "lie" } else { "graze" };
        does(&mut animator, still, (Some(act), None), 1);
        assert!(animator.acting.0.len() <= MOST_FADING);
    }
    does(&mut animator, still, (Some("dances"), None), 120);
    assert!(animator.acting.0.is_empty());
}

/// The head comes round to who it looks at, no further than its look says, and back.
#[test]
fn a_head_turns_as_far_as_it_may() {
    let looks = looks();
    let name = "mossholm_survival:wolf";
    let mut animator = animator(&looks, name);
    let still = motion(0.0, true);
    let most = looks[name].head.as_ref().unwrap().side.to_radians();
    let to = |yaw| Some(Faces { yaw, pitch: 0.0 });
    does(&mut animator, still, (None, to(3.0)), 1);
    assert!(animator.faces.yaw > 0.0 && animator.faces.yaw < most / 2.0);
    does(&mut animator, still, (None, to(3.0)), 120);
    assert!((animator.faces.yaw - most).abs() < 0.01);
    does(&mut animator, still, (None, to(-0.5)), 120);
    assert!((animator.faces.yaw + 0.5).abs() < 0.01);
    does(&mut animator, still, (None, None), 120);
    assert!(animator.faces.yaw.abs() < 0.01);
}

/// Every shipped creature whose look names fidgets has the clips of all of them, and is seen to do some without a jump.
#[test]
fn the_shipped_creatures_are_never_quite_still() {
    let looks = looks();
    let still = motion(0.0, true);
    let mut seen = 0;
    for (name, look) in &looks {
        let mut animator = with_fidgets(look, name);
        assert_eq!(animator.clips.fidgets.len(), look.fidgets.len(), "{name}");
        if look.fidgets.is_empty() {
            continue;
        }
        seen += 1;
        let mut last = played(&mut animator, still, 1);
        let mut moved = 0;
        for _ in 0..3600 {
            let now = played(&mut animator, still, 1);
            moved += usize::from(animator.fidgets.playing() > 0);
            let jump = widest(&last, &now);
            assert!(jump < 35.0, "{name}: {jump}");
            last = now;
        }
        assert!(moved > 60, "{name}: {moved}");
    }
    assert!(seen > 60, "{seen}");
}

/// Two of a kind are not at the same point of their clip, and the larger one goes farther in a step.
#[test]
fn no_two_of_a_kind_are_in_step() {
    let looks = looks();
    let look = &looks["mossholm_survival:cow"];
    let clips = Arc::new(clips(look, &look.clip_models()).0.unwrap());
    let one =
        |own, size| CreatureAnimator::new(Arc::clone(&clips), Vec::new(), OneOfAKind { own, size });
    let still = motion(0.0, true);
    let (first, second) = (
        played(&mut one(1, 1.0), still, 1),
        played(&mut one(2, 1.0), still, 1),
    );
    assert!(widest(&first, &second) > 0.1);

    let stride = look.plays[&BodySlot::Walk].stride.unwrap();
    let walk = motion(stride, true);
    let mut large = one(1, 2.0);
    let mut plain = one(1, 1.0);
    // A second: a whole stride of the one, half of one of the other, which is then on its other foot.
    let (far, near) = (played(&mut large, walk, 60), played(&mut plain, walk, 60));
    assert!(widest(&far, &near) > 10.0);
}
