//! The clips laid over what a body does on the bones they key, under what its arm strikes for (ADR 0074):
//! that of the emote a player plays, and that of the item it consumes (ADR 0086). Timed from their start,
//! so that who arrives in the middle sees them where they are; another one comes in as the last one goes
//! out.

use std::time::Duration;

use super::clips::{Pose, Skeleton};
use super::first_person::Raised;
use super::slots::OverClip;

/// What is played, by the server's word.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Playing {
    /// Its clip's, for [`super::Clips::emote`] or [`super::Clips::consume`].
    pub place: usize,
    /// Changes at each start.
    pub since: u32,
    /// Seconds since then.
    pub elapsed: f32,
    /// Its player ends it. The server says so too, later for its own player.
    pub ended: bool,
}

/// One that shows, coming in or going out.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Shown {
    place: usize,
    since: u32,
    time: f32,
    /// From 0 to 1.
    weight: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Overlay {
    /// At most one coming in, the last; the others go out.
    shown: Vec<Shown>,
    /// The start of the one its player ended: it does not come back.
    ended: Option<u32>,
}

impl Overlay {
    /// Goes on by `seconds`, `clips` giving the clip of each place. Each comes in its own fade, or `fade`, and goes out in the longer of the
    /// two: raised arms that come up at once would fall as fast.
    pub fn advance<'a>(
        &mut self,
        seconds: f32,
        playing: Option<Playing>,
        clips: impl Fn(usize) -> Option<&'a OverClip>,
        fade: Duration,
    ) {
        if let Some(playing) = playing.filter(|playing| playing.ended) {
            self.ended = Some(playing.since);
        }
        let playing = playing.filter(|playing| self.ended != Some(playing.since));
        let is = |shown: &Shown, playing: Playing| {
            (shown.place, shown.since) == (playing.place, playing.since)
        };
        if let Some(playing) = playing
            && !self.shown.iter().any(|shown| is(shown, playing))
        {
            self.shown.push(Shown {
                place: playing.place,
                since: playing.since,
                time: playing.elapsed,
                weight: 0.0,
            });
        }
        self.shown.retain_mut(|shown| {
            let Some(look) = clips(shown.place) else {
                return false;
            };
            let step = |over: Duration| {
                let over = over.as_secs_f32();
                if over > 0.0 { seconds / over } else { 1.0 }
            };
            let comes = look.fade.unwrap_or(fade);
            match playing.filter(|&playing| is(shown, playing)) {
                Some(playing) => {
                    shown.time = playing.elapsed;
                    shown.weight = (shown.weight + step(comes)).min(1.0);
                    true
                }
                None => {
                    shown.time += seconds;
                    shown.weight -= step(comes.max(fade));
                    shown.weight > 0.0
                }
            }
        });
    }

    /// How much of the pose is theirs, from 0 to 1.
    pub fn weight(&self) -> f32 {
        let shown = self.shown.iter().map(|shown| shown.weight);
        shown.fold(0.0, f32::max)
    }

    pub fn lay<'a>(&self, clips: impl Fn(usize) -> Option<&'a OverClip>, pose: &mut Pose) {
        for shown in &self.shown {
            if let Some(over) = clips(shown.place) {
                pose.lay(&over.clip, shown.at(over), shown.eased());
            }
        }
    }

    /// As [`Self::lay`], for its own player: without a clip of its own, the arms are let go to the one the
    /// others see.
    pub fn raise<'a>(
        &self,
        skeleton: &Skeleton,
        clips: impl Fn(usize) -> Option<&'a OverClip>,
        raised: &mut Raised,
    ) {
        for shown in &self.shown {
            let over = clips(shown.place);
            match over.and_then(|over| Some((over, over.first_person.as_ref()?))) {
                Some((over, clip)) => raised.over(skeleton, clip, shown.at(over), shown.eased()),
                None => raised.give_way(shown.eased()),
            }
        }
    }
}

impl Shown {
    /// Where it is in its clip, in seconds.
    fn at(&self, over: &OverClip) -> f32 {
        let length = over.clip.length();
        if over.once {
            self.time.min(length)
        } else {
            self.time % length
        }
    }

    /// Its weight, so that it leaves and joins what is under it without a jolt.
    fn eased(&self) -> f32 {
        self.weight * self.weight * (3.0 - 2.0 * self.weight)
    }
}

#[cfg(test)]
mod tests {
    use super::super::clips::BonePose;
    use super::super::clips::tests::{apart, shipped_clips};
    use super::super::slots::Clips;
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;
    const FADE: Duration = Duration::from_millis(200);

    fn playing(clips: &Clips, name: &str, since: u32, elapsed: f32) -> Playing {
        Playing {
            place: clips.emote_named(name).unwrap(),
            since,
            elapsed,
            ended: false,
        }
    }

    /// The bones with `emote` alone over the rest.
    fn pose(emote: &Overlay, clips: &Clips) -> Vec<BonePose> {
        let mut pose = Pose::default();
        pose.rest(&clips.skeleton);
        emote.lay(|place| clips.emote(place), &mut pose);
        pose.bones().to_vec()
    }

    fn most_apart(a: &[BonePose], b: &[BonePose]) -> f32 {
        (a.iter().zip(b))
            .map(|(a, b)| apart(a.rotation, b.rotation))
            .fold(0.0, f32::max)
    }

    /// From one emote to another, then to none: no bone jumps on the way, and nothing is left.
    #[test]
    fn emotes_come_and_go_smoothly() {
        let clips = shipped_clips();
        let names: Vec<String> = clips.emotes().map(str::to_owned).collect();
        assert!(names.len() >= 2, "{names:?}");
        let mut emote = Overlay::default();
        let rest = pose(&emote, &clips);
        let mut last = rest.clone();
        for (turn, name) in names.iter().chain([&names[0]]).enumerate() {
            let turn = u32::try_from(turn).unwrap();
            let mut most: f32 = 0.0;
            for frame in 0_u16..90 {
                let now = playing(&clips, name, turn, f32::from(frame) * FRAME);
                emote.advance(FRAME, Some(now), |place| clips.emote(place), FADE);
                let held = pose(&emote, &clips);
                let step = most_apart(&held, &last);
                assert!(step < 40.0, "{name}, frame {frame}: {step} degrees");
                most = most.max(most_apart(&held, &rest));
                last = held;
            }
            assert!(most > 10.0, "{name}: {most}");
            assert_eq!(emote.shown.len(), 1, "{emote:?}");
        }
        for _ in 0..60 {
            emote.advance(FRAME, None, |place| clips.emote(place), FADE);
        }
        assert!(emote.shown.is_empty(), "{emote:?}");
        assert!(most_apart(&pose(&emote, &clips), &rest) < 1e-3);
    }

    /// Who arrives late is in step with who saw it start, once it came in.
    #[test]
    fn a_late_arrival_is_in_step() {
        let clips = shipped_clips();
        for name in clips.emotes().map(str::to_owned).collect::<Vec<_>>() {
            let (mut first, mut late) = (Overlay::default(), Overlay::default());
            for frame in 0_u16..200 {
                let now = playing(&clips, &name, 7, f32::from(frame) * FRAME);
                first.advance(FRAME, Some(now), |place| clips.emote(place), FADE);
                if frame >= 100 {
                    late.advance(FRAME, Some(now), |place| clips.emote(place), FADE);
                }
            }
            assert!(most_apart(&pose(&first, &clips), &pose(&late, &clips)) < 1e-3);
        }
    }

    /// One's own movement ends it before the server says so, and standing again before then does not
    /// bring it back; another start does.
    #[test]
    fn what_a_movement_ended_does_not_come_back() {
        let clips = shipped_clips();
        let name = clips.emotes().next().unwrap().to_owned();
        let mut emote = Overlay::default();
        let mut run = |since, ended| {
            for frame in 0_u16..60 {
                let mut now = playing(&clips, &name, since, f32::from(frame) * FRAME);
                now.ended = ended && frame == 0;
                emote.advance(FRAME, Some(now), |place| clips.emote(place), FADE);
            }
            emote.shown.len()
        };
        assert_eq!(run(1, false), 1);
        assert_eq!(run(1, true), 0);
        assert_eq!(run(1, false), 0);
        assert_eq!(run(2, false), 1);
    }
    /// What an item is consumed with, seen from outside and from the eyes: the hand goes up to the
    /// mouth, and comes back once it is over.
    #[test]
    fn a_hand_goes_to_the_mouth_and_back() {
        let clips = shipped_clips();
        let item = game_content::items::ItemType {
            name: "mod:thing".to_owned(),
            max_stack: 1,
            durability: None,
            places: None,
            tool: None,
            consumed: None,
            cooldown: None,
            holds: None,
            spares_blocks: false,
            strikes: None,
        };
        let place = clips.consume_with(&item).expect("the shipped one");
        assert!(clips.consume(place).unwrap().first_person.is_some());
        let mut consume = Overlay::default();
        let turned = |consume: &Overlay| {
            let mut pose = Pose::default();
            pose.rest(&clips.skeleton);
            consume.lay(|place| clips.consume(place), &mut pose);
            let arm = clips.skeleton.acting_arm().unwrap();
            let rest = clips.skeleton.rests().nth(arm).unwrap();
            apart(pose.bones()[arm].rotation, rest.rotation)
        };
        for frame in 0_u16..60 {
            let now = Playing {
                place,
                since: 1,
                elapsed: f32::from(frame) * FRAME,
                ended: false,
            };
            consume.advance(FRAME, Some(now), |place| clips.consume(place), FADE);
        }
        assert!(turned(&consume) > 30.0, "{}", turned(&consume));
        for _ in 0..60 {
            consume.advance(FRAME, None, |place| clips.consume(place), FADE);
        }
        assert!(turned(&consume) < 1e-3);
    }
}
