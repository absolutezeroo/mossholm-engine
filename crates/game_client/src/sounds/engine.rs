//! What plays (ADR 0084): Kira, given to the sound card. Every sound has a track of its own, with a filter
//! that takes its high tones and three ways to the echoes of the place; how loud it is, where it comes
//! from and what is left of it are worked out by [`voices`](super::voices) and only told here. The card is
//! opened on a task: the game never waits for it, and goes on without one.

use std::time::Duration;

use bevy::math::{Quat, Vec3};
use kira::backend::Backend;
use kira::effect::compressor::CompressorBuilder;
use kira::effect::filter::{FilterBuilder, FilterHandle, FilterMode};
use kira::effect::reverb::ReverbBuilder;
use kira::listener::ListenerHandle;
use kira::sound::PlaybackState;
use kira::sound::static_sound::StaticSoundHandle;
use kira::sound::streaming::StreamingSoundHandle;
use kira::track::{
    MainTrackBuilder, SendTrackBuilder, SendTrackHandle, SpatialTrackBuilder, SpatialTrackHandle,
    TrackBuilder, TrackHandle,
};
use kira::{
    AudioManager, AudioManagerSettings, Capacities, Decibels, Mix, PlaybackRate, StartTime, Tween,
};

use super::acoustics::echo::{ECHOES, Echo};
use super::acoustics::walls::ALL_TONES;
use super::recordings::Recording;

/// How long a change takes, so that none clicks.
const EASE: Duration = Duration::from_millis(80);
/// The tracks there may be: those that end are gone a little after.
const TRACKS: usize = 512;
/// How long each echo rings and how soon its high tones go: the feedback and the damping of its effect.
const RINGS: [(f64, f64); ECHOES] = [(0.55, 0.55), (0.8, 0.45), (0.93, 0.35)];
/// How much louder an echo is made: the effect is a quiet one.
const RAISED: f32 = 6.0;
/// Nearer than this, in blocks, a sound is less and less on one side.
const SIDED_FROM: f32 = 2.0;

fn ease(duration: Duration) -> Tween {
    Tween {
        duration,
        ..Tween::default()
    }
}

/// A loudness, 1 being as recorded, in decibels.
fn decibels(loud: f32) -> Decibels {
    if loud > 0.001 {
        Decibels(20.0 * loud.log10())
    } else {
        Decibels::SILENCE
    }
}

/// How a sound is heard now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Heard {
    /// Where it seems to come from; from all around when `None`.
    pub at: Option<Vec3>,
    /// How far that is, in blocks.
    pub far: f32,
    /// 1 as recorded.
    pub loud: f32,
    /// The tones left, up to this many Hz.
    pub tones: f32,
    /// How much of it goes to each echo.
    pub echo: Echo,
}

/// How it starts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Starts {
    /// 1 as recorded, 2 an octave higher.
    pub pitch: f32,
    pub delay: Duration,
    /// It goes around until it is stopped.
    pub loops: bool,
    /// How long it takes to come.
    pub comes: Duration,
}

enum Track {
    From(Box<SpatialTrackHandle>),
    Around(Box<TrackHandle>),
}

enum Playing {
    Short(Box<StaticSoundHandle>),
    Long(Box<StreamingSoundHandle<std::convert::Infallible>>),
}

/// A sound that plays.
pub struct Output {
    track: Track,
    playing: Playing,
    filter: FilterHandle,
    echoes: [kira::track::SendTrackId; ECHOES],
    told: Heard,
}

/// Whether `a` and `b` differ enough to be heard.
fn differ(a: f32, b: f32) -> bool {
    (a - b).abs() > 0.01 * a.abs().max(b.abs()).max(0.01)
}

impl Output {
    /// Tells how it is heard now, what changed alone.
    pub fn hear(&mut self, now: Heard) {
        let (was, tween) = (self.told, ease(EASE));
        if differ(was.loud, now.loud) {
            match &mut self.track {
                Track::From(track) => track.set_volume(decibels(now.loud), tween),
                Track::Around(track) => track.set_volume(decibels(now.loud), tween),
            }
        }
        if differ(was.tones, now.tones) {
            self.filter.set_cutoff(f64::from(now.tones), tween);
        }
        if let (Track::From(track), Some(at)) = (&mut self.track, now.at)
            && was.at != now.at
        {
            track.set_position(at.to_array(), tween);
        }
        if let Track::From(track) = &mut self.track
            && differ(sided(was.far), sided(now.far))
        {
            track.set_spatialization_strength(sided(now.far), tween);
        }
        for (place, id) in self.echoes.into_iter().enumerate() {
            let [was, now] = [was, now].map(|heard| heard.echo[place]);
            if differ(was, now) {
                // The track always has the three.
                let _ = match &mut self.track {
                    Track::From(track) => track.set_send(id, decibels(now), tween),
                    Track::Around(track) => track.set_send(id, decibels(now), tween),
                };
            }
        }
        self.told = now;
    }

    pub fn stop(&mut self, fade: Duration) {
        match &mut self.playing {
            Playing::Short(sound) => sound.stop(ease(fade)),
            Playing::Long(sound) => sound.stop(ease(fade)),
        }
    }

    pub fn ended(&self) -> bool {
        let state = match &self.playing {
            Playing::Short(sound) => sound.state(),
            Playing::Long(sound) => sound.state(),
        };
        state == PlaybackState::Stopped
    }
}

impl Drop for Output {
    /// The thread that decodes a long one ends once it is stopped, not when it is forgotten.
    fn drop(&mut self) {
        self.stop(Duration::ZERO);
    }
}

/// How much on one side a sound `far` blocks away is.
fn sided(far: f32) -> f32 {
    0.8 * (far / SIDED_FROM).clamp(0.0, 1.0)
}

/// The sound card, or what stands for it in the tests.
pub struct Engine<B: Backend> {
    manager: AudioManager<B>,
    ear: ListenerHandle,
    echoes: [SendTrackHandle; ECHOES],
    whole: f32,
}

impl<B: Backend> Engine<B> {
    /// Opens it. May take long: not on the main thread.
    pub fn open(backend: B::Settings) -> Result<Self, String>
    where
        B::Error: std::fmt::Debug,
    {
        let settings = AudioManagerSettings::<B> {
            capacities: Capacities {
                sub_track_capacity: TRACKS,
                ..Capacities::default()
            },
            main_track_builder: MainTrackBuilder::new()
                .volume(Decibels::SILENCE)
                .with_effect(
                    // Many at once do not go over what the card takes.
                    CompressorBuilder::new()
                        .threshold(-12.0)
                        .ratio(4.0)
                        .attack_duration(Duration::from_millis(5))
                        .release_duration(Duration::from_millis(150)),
                ),
            internal_buffer_size: 128,
            backend_settings: backend,
        };
        let mut manager = AudioManager::<B>::new(settings).map_err(|error| format!("{error:?}"))?;
        let echoes = RINGS.map(|(feedback, damping)| {
            let ring = ReverbBuilder::new()
                .feedback(feedback)
                .damping(damping)
                .stereo_width(1.0)
                .mix(Mix::WET);
            manager.add_send_track(
                SendTrackBuilder::new()
                    .volume(Decibels(RAISED))
                    .with_effect(ring),
            )
        });
        let [Ok(short), Ok(middle), Ok(long)] = echoes else {
            return Err("no room for three echoes".to_owned());
        };
        let ear = manager
            .add_listener(Vec3::ZERO.to_array(), [0.0, 0.0, 0.0, 1.0])
            .map_err(|error| error.to_string())?;
        Ok(Self {
            manager,
            ear,
            echoes: [short, middle, long],
            whole: 0.0,
        })
    }

    /// Where the ear is, which way it looks, and how loud everything is.
    pub fn listen(&mut self, at: Vec3, looks: Quat, whole: f32) {
        let tween = ease(Duration::from_millis(30));
        self.ear.set_position(at.to_array(), tween);
        self.ear.set_orientation(looks.to_array(), tween);
        if self.whole != whole {
            self.whole = whole;
            (self.manager.main_track()).set_volume(decibels(whole), ease(EASE));
        }
    }

    /// Starts `recording`; `None` when there are too many.
    pub fn start(&mut self, recording: &Recording, how: Starts, heard: Heard) -> Option<Output> {
        let echoes = [0, 1, 2].map(|place: usize| self.echoes[place].id());
        let filter = FilterBuilder::new()
            .mode(FilterMode::LowPass)
            .cutoff(f64::from(heard.tones.min(ALL_TONES)));
        let volume = decibels(heard.loud);
        let (mut track, filter) = match heard.at {
            Some(at) => {
                let mut track = SpatialTrackBuilder::new()
                    .volume(volume)
                    .sound_capacity(1)
                    .sub_track_capacity(0)
                    // How it fades with the distance is worked out here.
                    .attenuation_function(None)
                    .spatialization_strength(sided(heard.far))
                    .persist_until_sounds_finish(false);
                let filter = track.add_effect(filter);
                for (id, loud) in echoes.into_iter().zip(heard.echo) {
                    track = track.with_send(id, decibels(loud));
                }
                let track = (self.manager)
                    .add_spatial_sub_track(&self.ear, at.to_array(), track)
                    .ok()?;
                (Track::From(Box::new(track)), filter)
            }
            None => {
                let mut track = TrackBuilder::new()
                    .volume(volume)
                    .sound_capacity(1)
                    .sub_track_capacity(0);
                let filter = track.add_effect(filter);
                for (id, loud) in echoes.into_iter().zip(heard.echo) {
                    track = track.with_send(id, decibels(loud));
                }
                let track = self.manager.add_sub_track(track).ok()?;
                (Track::Around(Box::new(track)), filter)
            }
        };
        let rate = PlaybackRate(f64::from(how.pitch));
        let start = StartTime::Delayed(how.delay);
        let comes = (!how.comes.is_zero()).then(|| ease(how.comes));
        let playing = match recording {
            Recording::Short(data) => {
                let mut data = (*data)
                    .playback_rate(rate)
                    .start_time(start)
                    .fade_in_tween(comes);
                if how.loops {
                    data = data.loop_region(..);
                }
                let sound = match &mut track {
                    Track::From(track) => track.play(data),
                    Track::Around(track) => track.play(data),
                };
                Playing::Short(Box::new(sound.ok()?))
            }
            Recording::Long {
                bytes,
                rate: frames_per_s,
                frames,
            } => {
                let mut data = Recording::as_it_plays(bytes, *frames_per_s, *frames)
                    .playback_rate(rate)
                    .start_time(start)
                    .fade_in_tween(comes);
                if how.loops {
                    data = data.loop_region(..);
                }
                let sound = match &mut track {
                    Track::From(track) => track.play(data),
                    Track::Around(track) => track.play(data),
                };
                Playing::Long(Box::new(sound.ok()?))
            }
        };
        Some(Output {
            track,
            playing,
            filter,
            echoes,
            told: heard,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use kira::Frame;
    use kira::backend::Renderer;
    use kira::sound::static_sound::{StaticSoundData, StaticSoundSettings};

    use super::*;

    const RATE: u32 = 48_000;

    /// A card that gives what it would play.
    struct Card(Option<Renderer>);

    impl Backend for Card {
        type Settings = ();
        type Error = Infallible;

        fn setup((): (), _: usize) -> Result<(Self, u32), Infallible> {
            Ok((Self(None), RATE))
        }

        fn start(&mut self, renderer: Renderer) -> Result<(), Infallible> {
            self.0 = Some(renderer);
            Ok(())
        }
    }

    /// The loudness left and right over `seconds`.
    fn plays(engine: &mut Engine<Card>, seconds: f32) -> [f32; 2] {
        let renderer = engine.manager.backend_mut().0.as_mut().unwrap();
        let blocks = (seconds * RATE as f32 / 128.0) as usize;
        let (mut sums, mut out) = ([0.0_f32; 2], [0.0_f32; 256]);
        for _ in 0..blocks {
            out.fill(0.0);
            renderer.on_start_processing();
            renderer.process(&mut out, 2);
            for frame in out.as_chunks::<2>().0 {
                sums[0] += frame[0] * frame[0];
                sums[1] += frame[1] * frame[1];
            }
        }
        sums.map(|sum| (sum / (blocks * 128) as f32).sqrt())
    }

    /// A tone of `hertz` over `seconds`.
    fn tone(hertz: f32, seconds: f32) -> Recording {
        let frames = (0..(RATE as f32 * seconds) as usize).map(|frame| {
            let turn = frame as f32 / RATE as f32 * hertz * std::f32::consts::TAU;
            Frame::from_mono(turn.sin() * 0.2)
        });
        Recording::Short(Box::new(StaticSoundData {
            sample_rate: RATE,
            frames: frames.collect(),
            settings: StaticSoundSettings::default(),
            slice: None,
        }))
    }

    const PLAIN: Starts = Starts {
        pitch: 1.0,
        delay: Duration::ZERO,
        loops: false,
        comes: Duration::ZERO,
    };

    fn heard(at: Option<Vec3>) -> Heard {
        Heard {
            at,
            far: at.map_or(0.0, Vec3::length),
            loud: 1.0,
            tones: ALL_TONES,
            echo: [0.0; ECHOES],
        }
    }

    fn engine() -> Engine<Card> {
        let mut engine = Engine::<Card>::open(()).unwrap();
        engine.listen(Vec3::ZERO, Quat::IDENTITY, 1.0);
        plays(&mut engine, 0.2);
        engine
    }

    #[test]
    fn a_sound_comes_from_its_side_and_ends() {
        let mut engine = engine();
        let right = heard(Some(Vec3::X * 6.0));
        let output = engine.start(&tone(440.0, 0.5), PLAIN, right).unwrap();
        let [left, right] = plays(&mut engine, 0.4);
        assert!(right > 0.05 && right > left * 1.5, "{left} {right}");
        assert!(!output.ended());
        plays(&mut engine, 0.4);
        assert!(output.ended());
        assert!(plays(&mut engine, 0.1)[1] < 1e-4);
        drop(output);
        // Its track goes with it.
        plays(&mut engine, 0.1);
        assert_eq!(engine.manager.num_sub_tracks(), 0);
    }

    /// High tones go through a wall less than low ones.
    #[test]
    fn the_filter_takes_the_high_tones() {
        let through = |hertz: f32, tones: f32| {
            let mut engine = engine();
            let heard = Heard {
                tones,
                ..heard(None)
            };
            let output = engine.start(&tone(hertz, 1.0), PLAIN, heard);
            let loud = plays(&mut engine, 0.5)[0];
            drop(output);
            loud
        };
        assert!(through(3000.0, 400.0) < through(3000.0, ALL_TONES) * 0.1);
        assert!(through(100.0, 400.0) > through(100.0, ALL_TONES) * 0.8);
    }

    /// The long echo is still there well after the sound; without any, nothing is. Neither is louder than
    /// the sound itself.
    #[test]
    fn an_echo_rings_on() {
        let after = |echo: Echo| {
            let mut engine = engine();
            let heard = Heard {
                echo,
                ..heard(Some(Vec3::Z * 3.0))
            };
            let output = engine.start(&tone(440.0, 0.3), PLAIN, heard);
            let loud = plays(&mut engine, 0.3)[0];
            let _ = plays(&mut engine, 0.15);
            let rings = plays(&mut engine, 0.4)[0];
            drop(output);
            (loud, rings)
        };
        let (_, dry) = after([0.0; ECHOES]);
        let (loud, rings) = after([0.0, 0.0, 1.0]);
        assert!(dry < 1e-4, "{dry}");
        assert!(rings > 0.002 && rings < loud, "{rings} after {loud}");
        assert!(
            after([1.0, 0.0, 0.0]).1 < rings,
            "a short one is over sooner"
        );
    }

    #[test]
    fn a_late_one_comes_later_and_one_that_loops_goes_on() {
        let mut engine = engine();
        let late = Starts {
            delay: Duration::from_millis(300),
            ..PLAIN
        };
        let output = engine.start(&tone(440.0, 0.2), late, heard(None));
        assert!(plays(&mut engine, 0.25)[0] < 1e-4);
        assert!(plays(&mut engine, 0.25)[0] > 0.02);
        drop(output);
        let loops = Starts {
            loops: true,
            ..PLAIN
        };
        let mut output = engine.start(&tone(440.0, 0.2), loops, heard(None)).unwrap();
        plays(&mut engine, 1.0);
        assert!(!output.ended() && plays(&mut engine, 0.2)[0] > 0.05);
        output.hear(Heard {
            loud: 0.0,
            ..heard(None)
        });
        plays(&mut engine, 0.2);
        assert!(plays(&mut engine, 0.1)[0] < 1e-3);
        output.stop(Duration::from_millis(50));
        plays(&mut engine, 0.2);
        assert!(output.ended());
    }
}
