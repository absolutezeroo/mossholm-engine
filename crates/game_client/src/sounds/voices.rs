//! What is heard now ([`Voices`]): each sound started ([`Plays`]) becomes a voice, followed until it ends:
//! how far it is, what is between it and the ear, what the place gives back of it. When there are too many
//! the faintest give way. All of it goes on without a sound card, which only plays the result
//! ([`engine`](super::engine)).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use bevy::platform::cell::SyncCell;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_content::sounds::{Category, Sound};
use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos};
use kira::DefaultBackend;

use super::acoustics::echo::{ECHOES, Echo, echo};
use super::acoustics::room::Room;
use super::acoustics::walls::{ALL_TONES, Through, through};
use super::acoustics::{Wall, Walls};
use super::engine::{Engine, Heard, Output, Starts};
use super::options::SoundSettings;
use super::recordings::{Asked, Recording, Recordings};
use crate::coords::block_at;
use crate::particles::Dice;

/// The most sounds started in a frame.
const MOST_PLAYS: usize = 256;
/// The same sound again this soon and this near is the same one, in seconds and in blocks.
const SAME_S: f64 = 0.04;
const SAME_BLOCKS: f32 = 4.0;
/// A sound whose recording is not read this long after it should be heard is not heard.
const TOO_LATE_S: f64 = 0.15;
/// How far a sound is heard as soon as it is made, in blocks, and how fast it goes past it, in blocks a
/// second.
const AT_ONCE: f32 = 16.0;
const SOUND_SPEED: f32 = 340.0;
/// How often what is between a voice and the ear is looked at, in seconds, and how many in a frame.
const LOOK_S: f64 = 0.2;
const MOST_LOOKS: usize = 12;
/// How often the echo of one that goes on is worked out again, in seconds, and how many in a frame.
const ECHO_S: f64 = 2.0;
const MOST_ECHOES: usize = 2;
/// One worked out this near and this recently is taken again.
const ECHO_NEAR: f32 = 4.0;
const ECHO_KEPT_S: f64 = 8.0;
const ECHOES_KEPT: usize = 16;
/// How long one that gives way takes to go, one that is no longer there, and those of a world that is left.
const GIVES_WAY: Duration = Duration::from_millis(30);
const GOES: Duration = Duration::from_millis(400);
/// Under it nothing is heard.
pub const SILENT: f32 = 0.002;
/// The tones and the loudness left under a fluid, of what is over it, and of what is in it too.
const OTHER_SIDE: (f32, f32) = (650.0, 0.5);
const UNDER_TOO: f32 = 3500.0;

/// A sound to start.
#[derive(Clone, Debug)]
pub struct Play {
    pub sound: Arc<Sound>,
    /// Where; all around when `None`.
    pub at: Option<Vec3>,
    /// Over what its file says.
    pub loud: f32,
    pub pitch: f32,
    pub delay_s: f32,
}

impl Play {
    pub fn at(sound: &Arc<Sound>, at: Vec3) -> Self {
        Self {
            at: Some(at),
            ..Self::around(sound)
        }
    }

    pub fn around(sound: &Arc<Sound>) -> Self {
        Self {
            sound: Arc::clone(sound),
            at: None,
            loud: 1.0,
            pitch: 1.0,
            delay_s: 0.0,
        }
    }

    pub fn loud(self, loud: f32) -> Self {
        Self { loud, ..self }
    }
}

/// A sound that is there as long as it is told.
#[derive(Clone, Debug)]
pub struct GoesOn {
    pub sound: Arc<Sound>,
    pub at: Option<Vec3>,
    pub loud: f32,
    /// It is in the fluid the ear is in.
    pub under: bool,
}

/// What starts this frame, and what goes on, by a name of whoever tells it.
#[derive(Resource, Default, Debug)]
pub struct Plays {
    once: Vec<Play>,
    goes_on: BTreeMap<String, GoesOn>,
}

impl Plays {
    /// Past [`MOST_PLAYS`] in a frame, it does not start.
    pub fn push(&mut self, play: Play) {
        if self.once.len() < MOST_PLAYS && play.loud > 0.0 {
            self.once.push(play);
        }
    }

    /// Told each frame, or it goes.
    pub fn goes_on(&mut self, name: String, one: GoesOn) {
        if one.loud > SILENT {
            self.goes_on.insert(name, one);
        }
    }

    #[cfg(test)]
    pub fn started(&self) -> impl Iterator<Item = (&str, f32)> {
        self.once
            .iter()
            .map(|play| (play.sound.name.as_str(), play.loud))
    }

    #[cfg(test)]
    pub fn going_on(&self) -> &BTreeMap<String, GoesOn> {
        &self.goes_on
    }
}

/// The ear.
#[derive(Clone, Copy, Debug)]
pub struct Ear {
    pub at: Vec3,
    /// It is in a fluid.
    pub under: bool,
}

/// What is around the ear; nothing in the menus.
pub struct Place<'a> {
    pub world: Option<&'a VoxelWorld>,
    pub walls: &'a Walls,
    pub room: &'a Room,
}

impl Place<'_> {
    fn wall(&self, pos: BlockPos) -> Wall {
        self.world
            .map_or(Wall::OPEN, |world| self.walls.at(world, pos))
    }

    fn fluid(&self, at: Vec3) -> bool {
        let fluid = self.world.and_then(|world| world.fluid(block_at(at)));
        fluid.is_some_and(|fluid| fluid != BlockId::AIR)
    }

    /// Whether a sound at `at` is made under a fluid: in it, and away from the air. What runs, falls or is
    /// waded through is heard as it is.
    fn drowned(&self, at: Vec3) -> bool {
        const BESIDE: [Vec3; 5] = [Vec3::Y, Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z];
        let airy = |at: Vec3| !self.fluid(at) && self.wall(block_at(at)) == Wall::OPEN;
        self.fluid(at) && !BESIDE.into_iter().any(|beside| airy(at + beside))
    }
}

/// A sound that is heard, or about to be.
struct Voice {
    sound: Arc<Sound>,
    /// The recording it plays.
    #[cfg_attr(
        not(any(test, feature = "debug_remote")),
        expect(dead_code, reason = "only told by the tools")
    )]
    file: String,
    /// Of one that goes on: the name it is told by.
    name: Option<String>,
    at: Option<Vec3>,
    /// What its file and who starts it ask for.
    loud: f32,
    /// When it was started, when it is heard, and how long it lasts: `None` for one that goes on.
    born_s: f64,
    starts_s: f64,
    lasts_s: Option<f64>,
    under: bool,
    through: Option<Through>,
    looked_s: f64,
    echo: Echo,
    echoed_s: f64,
    heard: Heard,
    /// It is on its way out, until then.
    leaves_s: Option<f64>,
    output: Option<SyncCell<Output>>,
}

impl Voice {
    fn leave(&mut self, now: f64, fade: Duration) {
        if self.leaves_s.is_none() {
            self.leaves_s = Some(now + fade.as_secs_f64());
            if let Some(output) = &mut self.output {
                output.get().stop(fade);
            }
        }
    }

    fn over(&mut self, now: f64) -> bool {
        if let Some(leaves) = self.leaves_s {
            // Its end is played before its track is taken away.
            return now > leaves + 0.1;
        }
        let ends = self.lasts_s.map(|lasts| self.starts_s + lasts);
        match (&mut self.output, ends) {
            (Some(output), Some(ends)) => output.get().ended() || now > ends + 2.0,
            (None, Some(ends)) => now > ends,
            (_, None) => false,
        }
    }
}

/// A sound whose recording is being read.
struct Waiting {
    play: Play,
    file: String,
    since_s: f64,
}

/// An echo worked out.
struct Echoed {
    at: Vec3,
    ear: Vec3,
    when_s: f64,
    echo: Echo,
}

/// A voice, for who looks at them.
#[cfg(any(test, feature = "debug_remote"))]
#[cfg_attr(
    not(feature = "debug_remote"),
    expect(dead_code, reason = "read by the tools alone")
)]
#[derive(Clone, Debug)]
pub struct Told {
    pub sound: String,
    pub file: String,
    pub category: Category,
    pub goes_on: bool,
    pub at: Option<Vec3>,
    pub heard: Heard,
    pub started_s: f64,
}

/// What is heard (module doc).
#[derive(Resource, Default)]
pub struct Voices {
    all: Vec<Voice>,
    waiting: Vec<Waiting>,
    /// The recording each sound played last.
    last: HashMap<String, usize>,
    echoed: Vec<Echoed>,
    dice: Dice,
    now_s: f64,
    /// The last ones started.
    #[cfg(any(test, feature = "debug_remote"))]
    pub recent: std::collections::VecDeque<Told>,
}

/// How much of a sound is left at `far` blocks when it is heard from `from`.
fn left_at(far: f32, from: f32) -> f32 {
    let share = (1.0 - far / from.max(1.0)).clamp(0.0, 1.0);
    share * share
}

/// The recording to play of `count`: another than `last`.
fn another(count: usize, last: Option<usize>, dice: &mut Dice) -> usize {
    match last.filter(|&last| last < count && count > 1) {
        Some(last) => {
            let drawn = dice.below(count - 1);
            drawn + usize::from(drawn >= last)
        }
        None => dice.below(count),
    }
}

/// What a frame works with.
pub struct Frame<'a> {
    pub now_s: f64,
    pub seconds: f32,
    pub ear: Ear,
    pub place: Place<'a>,
    pub settings: &'a SoundSettings,
}

impl Voices {
    /// How `voice` is heard, once looked at.
    fn heard(voice: &Voice, frame: &Frame<'_>) -> Heard {
        let sound = &voice.sound;
        let category = frame.settings.of(sound.category);
        let through = voice.through.unwrap_or_else(|| {
            let ear = frame.ear.at;
            Through::free(voice.at.unwrap_or(ear), ear)
        });
        let (mut tones, mut left) = (through.tones, through.left);
        let under = match voice.at {
            _ if sound.muffled <= 0.0 => frame.ear.under,
            Some(at) => frame.place.drowned(at) || voice.under,
            None => voice.under,
        };
        if under != frame.ear.under {
            (tones, left) = (tones.min(OTHER_SIDE.0), left * OTHER_SIDE.1);
        } else if under && sound.muffled > 0.0 {
            tones = tones.min(UNDER_TOO);
        }
        let near = voice
            .at
            .map_or(1.0, |_| left_at(through.far, sound.heard_from));
        // The place rings as loud wherever one is in it, the sound itself does not.
        let rings = sound.echoes * (1.0 + through.far / 8.0).min(2.5);
        Heard {
            at: voice.at.map(|_| through.at),
            far: through.far,
            loud: (voice.loud * near * left * category).min(4.0),
            tones,
            echo: voice.echo.map(|echo| (echo * rings).clamp(0.0, 1.0)),
        }
    }

    /// Looks at what is between `voice` and the ear.
    fn look(voice: &mut Voice, frame: &Frame<'_>) {
        voice.looked_s = frame.now_s;
        let Some(at) = voice.at else {
            return;
        };
        let ear = frame.ear.at;
        let far = at.distance(ear) > voice.sound.heard_from;
        voice.through = Some(if far || !frame.settings.walls {
            Through::free(at, ear)
        } else {
            through(at, ear, voice.sound.muffled, frame.place.room, &|pos| {
                frame.place.wall(pos)
            })
        });
    }

    /// What the place gives back of `voice`: worked out, or as one near it when `work` runs out.
    fn ring(&mut self, place: usize, frame: &Frame<'_>, work: &mut usize) {
        let Some(voice) = self.all.get_mut(place) else {
            return;
        };
        voice.echoed_s = frame.now_s;
        let wanted = frame.settings.echoes.quality();
        let (Some(at), Some(quality), true) = (voice.at, wanted, voice.sound.echoes > 0.0) else {
            voice.echo = [0.0; ECHOES];
            return;
        };
        let ear = frame.ear.at;
        let kept = self.echoed.iter().find(|one| {
            one.at.distance(at) < ECHO_NEAR
                && one.ear.distance(ear) < ECHO_NEAR
                && frame.now_s - one.when_s < ECHO_KEPT_S
        });
        if let Some(kept) = kept {
            voice.echo = kept.echo;
        } else if *work > 0 {
            *work -= 1;
            let found = echo(at, ear, quality, &|pos| frame.place.wall(pos));
            voice.echo = found;
            if self.echoed.len() >= ECHOES_KEPT {
                self.echoed.remove(0);
            }
            self.echoed.push(Echoed {
                at,
                ear,
                when_s: frame.now_s,
                echo: found,
            });
        } else if voice.echo == [0.0; ECHOES]
            && let Some(last) = self.echoed.last()
        {
            voice.echo = last.echo;
        }
    }

    /// Whether [`room_for`](Self::room_for) would make room.
    fn has_room(&self, loud: f32, most: usize) -> bool {
        let here = || self.all.iter().filter(|voice| voice.leaves_s.is_none());
        here().count() < most || here().any(|voice| voice.heard.loud < loud)
    }

    /// Makes room for one as loud as `loud`; `false` when it is the faintest.
    fn room_for(&mut self, loud: f32, most: usize, now: f64) -> bool {
        let here = self.all.iter().filter(|voice| voice.leaves_s.is_none());
        if here.count() < most {
            return true;
        }
        let faintest = (self.all.iter_mut())
            .filter(|voice| voice.leaves_s.is_none())
            .min_by(|a, b| a.heard.loud.total_cmp(&b.heard.loud));
        match faintest {
            Some(voice) if voice.heard.loud < loud => {
                voice.leave(now, GIVES_WAY);
                true
            }
            _ => false,
        }
    }

    /// Whether `play` is worth a voice: far away, or as another that has just started, it is not.
    fn worth(&self, play: &Play, frame: &Frame<'_>) -> bool {
        let sound = &play.sound;
        if frame.settings.whole() * frame.settings.of(sound.category) <= 0.0 {
            return false;
        }
        let near = |at: Vec3| at.distance(frame.ear.at) < sound.heard_from;
        let same = |voice: &Voice| {
            let beside = match (voice.at, play.at) {
                (Some(a), Some(b)) => a.distance(b) < SAME_BLOCKS,
                (None, None) => true,
                _ => false,
            };
            beside && voice.sound.name == sound.name && frame.now_s - voice.born_s < SAME_S
        };
        let held = self.waiting.iter();
        play.at.is_none_or(near)
            && !self.all.iter().any(same)
            && !held.into_iter().any(|one| {
                one.play.sound.name == sound.name
                    && one
                        .play
                        .at
                        .unwrap_or_default()
                        .distance(play.at.unwrap_or_default())
                        < SAME_BLOCKS
            })
    }

    /// Starts `play` with `recording`, read `waited` seconds after it was asked for.
    fn start(
        &mut self,
        Waiting {
            play,
            file,
            since_s,
        }: Waiting,
        recording: &Recording,
        frame: &Frame<'_>,
        engine: Option<&mut Engine<DefaultBackend>>,
        work: &mut (usize, usize),
    ) {
        let now = frame.now_s;
        let far = play.at.map_or(0.0, |at| at.distance(frame.ear.at));
        let late = if far > AT_ONCE {
            far / SOUND_SPEED
        } else {
            0.0
        };
        let delay = (f64::from(play.delay_s.max(0.0) + late) - (now - since_s)).max(0.0);
        let sound = &play.sound;
        // The oldest of the same gives way.
        let mut same: Vec<usize> = (self.all.iter().enumerate())
            .filter(|(_, voice)| {
                voice.name.is_none() && voice.leaves_s.is_none() && voice.sound.name == sound.name
            })
            .map(|(place, _)| place)
            .collect();
        same.sort_by(|&a, &b| self.all[a].born_s.total_cmp(&self.all[b].born_s));
        for &place in same
            .iter()
            .take((same.len() + 1).saturating_sub(sound.at_once.max(1)))
        {
            self.all[place].leave(now, GIVES_WAY);
        }

        let pitch = (sound.pitch.at(self.dice.share()) * play.pitch).clamp(0.1, 8.0);
        let loud = sound.volume.at(self.dice.share()) * play.loud;
        let starts = Starts {
            pitch,
            delay: Duration::from_secs_f64(delay),
            loops: false,
            comes: Duration::ZERO,
        };
        let voice = Voice {
            sound: Arc::clone(sound),
            file,
            name: None,
            at: play.at,
            loud,
            born_s: now,
            starts_s: now + delay,
            lasts_s: Some(f64::from(recording.seconds() / pitch)),
            under: false,
            through: None,
            looked_s: now,
            echo: [0.0; ECHOES],
            echoed_s: now,
            heard: silent_heard(),
            leaves_s: None,
            output: None,
        };
        self.add(voice, recording, starts, frame, engine, work);
    }

    /// Looks at `voice` for the first time, and has it played when there is room for it.
    fn add(
        &mut self,
        mut voice: Voice,
        recording: &Recording,
        starts: Starts,
        frame: &Frame<'_>,
        engine: Option<&mut Engine<DefaultBackend>>,
        work: &mut (usize, usize),
    ) {
        // Not even with nothing between: it is not worth a look.
        voice.heard = Self::heard(&voice, frame);
        if !self.has_room(voice.heard.loud, frame.settings.most) {
            return;
        }
        if work.0 > 0 {
            work.0 -= 1;
            Self::look(&mut voice, frame);
        } else {
            // Soon.
            voice.looked_s = 0.0;
        }
        voice.heard = Self::heard(&voice, frame);
        let faint = voice.heard.loud <= SILENT && !starts.loops;
        if faint || !self.room_for(voice.heard.loud, frame.settings.most, frame.now_s) {
            return;
        }
        self.all.push(voice);
        let place = self.all.len() - 1;
        self.ring(place, frame, &mut work.1);
        let voice = &mut self.all[place];
        voice.heard = Self::heard(voice, frame);
        if let Some(engine) = engine {
            let output = engine.start(recording, starts, voice.heard);
            voice.output = output.map(SyncCell::new);
        }
        #[cfg(any(test, feature = "debug_remote"))]
        {
            let told = Self::told(&self.all[place]);
            if self.recent.len() >= 128 {
                self.recent.pop_front();
            }
            self.recent.push_back(told);
        }
    }

    /// Starts what `plays` asks for, follows every voice, and forgets those that end.
    pub fn follow(
        &mut self,
        frame: &Frame<'_>,
        plays: &mut Plays,
        recordings: &mut Recordings,
        mut engine: Option<&mut Engine<DefaultBackend>>,
    ) {
        let now = frame.now_s;
        self.now_s = now;
        // The looks and the echoes left to this frame.
        let mut work = (MOST_LOOKS, MOST_ECHOES);

        for play in std::mem::take(&mut plays.once) {
            if !self.worth(&play, frame) || play.sound.files.is_empty() {
                continue;
            }
            let last = self.last.get(&play.sound.name).copied();
            let drawn = another(play.sound.files.len(), last, &mut self.dice);
            self.last.insert(play.sound.name.clone(), drawn);
            self.waiting.push(Waiting {
                file: play.sound.files[drawn].clone(),
                play,
                since_s: now,
            });
        }
        for one in std::mem::take(&mut self.waiting) {
            match recordings.ask(&one.file) {
                Asked::Here(recording) => {
                    self.start(one, &recording, frame, engine.as_deref_mut(), &mut work);
                }
                Asked::Wait => {
                    if now - one.since_s <= f64::from(one.play.delay_s) + TOO_LATE_S {
                        self.waiting.push(one);
                    }
                }
                Asked::Never => {}
            }
        }
        recordings.settle();
        self.keep_going(frame, plays, recordings, engine, &mut work);

        // Those looked at the longest ago first.
        let mut due: Vec<usize> = (0..self.all.len())
            .filter(|&place| now - self.all[place].looked_s >= LOOK_S)
            .collect();
        due.sort_by(|&a, &b| self.all[a].looked_s.total_cmp(&self.all[b].looked_s));
        // Those that start do not take all of it.
        for place in due.into_iter().take(work.0.max(MOST_LOOKS / 3)) {
            Self::look(&mut self.all[place], frame);
        }
        for place in 0..self.all.len() {
            let voice = &self.all[place];
            if voice.name.is_some() && now - voice.echoed_s >= ECHO_S && work.1 > 0 {
                self.ring(place, frame, &mut work.1);
            }
        }
        self.all.retain_mut(|voice| {
            voice.heard = Self::heard(voice, frame);
            if voice.leaves_s.is_none()
                && let Some(output) = &mut voice.output
            {
                output.get().hear(voice.heard);
            }
            !voice.over(now)
        });
    }

    /// Those that go on: as they are told, and no longer when they are not.
    fn keep_going(
        &mut self,
        frame: &Frame<'_>,
        plays: &mut Plays,
        recordings: &mut Recordings,
        mut engine: Option<&mut Engine<DefaultBackend>>,
        work: &mut (usize, usize),
    ) {
        let now = frame.now_s;
        let mut wanted = std::mem::take(&mut plays.goes_on);
        let follows = (frame.seconds * 6.0).clamp(0.0, 1.0);
        for voice in self.all.iter_mut().filter(|voice| voice.leaves_s.is_none()) {
            let Some(name) = &voice.name else {
                continue;
            };
            let told = wanted.remove(name);
            // A file read again may say another thing of it.
            let Some(told) = told.filter(|told| told.sound == voice.sound) else {
                voice.leave(now, GOES);
                continue;
            };
            voice.loud = told.sound.volume.at(0.5) * told.loud;
            voice.under = told.under;
            match (&mut voice.at, told.at) {
                // Another block of the same is the nearest now: it goes there.
                (Some(at), Some(to)) => *at = at.lerp(to, follows),
                (at, to) => *at = to,
            }
        }
        for (name, told) in wanted {
            let sound = &told.sound;
            let silent = frame.settings.whole() * frame.settings.of(sound.category) <= 0.0;
            let count = sound.files.len();
            if silent || count == 0 {
                continue;
            }
            // Always the same of those it has: it is asked for again until it is read.
            let file = &sound.files[name.len() % count];
            let Asked::Here(recording) = recordings.ask(file) else {
                continue;
            };
            let voice = Voice {
                sound: Arc::clone(sound),
                file: file.clone(),
                name: Some(name),
                at: told.at,
                loud: sound.volume.at(0.5) * told.loud,
                born_s: now,
                starts_s: now,
                lasts_s: None,
                under: told.under,
                through: None,
                looked_s: now,
                echo: [0.0; ECHOES],
                echoed_s: now,
                heard: silent_heard(),
                leaves_s: None,
                output: None,
            };
            let starts = Starts {
                pitch: sound.pitch.at(0.5),
                delay: Duration::ZERO,
                loops: true,
                comes: GOES,
            };
            self.add(
                voice,
                &recording,
                starts,
                frame,
                engine.as_deref_mut(),
                work,
            );
        }
    }

    /// The world is left: what is of it goes.
    pub fn leave_world(&mut self) {
        self.waiting.retain(|one| of_the_menus(&one.play.sound));
        self.echoed.clear();
        let now = self.now_s;
        for voice in &mut self.all {
            if !of_the_menus(&voice.sound) {
                voice.leave(now, GOES);
            }
        }
    }

    #[cfg(any(test, feature = "debug_remote"))]
    fn told(voice: &Voice) -> Told {
        Told {
            sound: voice.sound.name.clone(),
            file: voice.file.clone(),
            category: voice.sound.category,
            goes_on: voice.name.is_some(),
            at: voice.at,
            heard: voice.heard,
            started_s: voice.starts_s,
        }
    }

    /// Those heard now.
    #[cfg(any(test, feature = "debug_remote"))]
    pub fn now(&self) -> impl Iterator<Item = Told> {
        let here = self.all.iter().filter(|voice| voice.leaves_s.is_none());
        here.map(Self::told)
    }
}

/// Whether `sound` goes on out of a world.
fn of_the_menus(sound: &Sound) -> bool {
    matches!(sound.category, Category::Interface | Category::Music)
}

fn silent_heard() -> Heard {
    Heard {
        at: None,
        far: 0.0,
        loud: 0.0,
        tones: ALL_TONES,
        echo: [0.0; ECHOES],
    }
}

#[cfg(test)]
mod tests;
