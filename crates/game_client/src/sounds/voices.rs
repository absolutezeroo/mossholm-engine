//! What is heard now ([`Voices`]): each sound started ([`Plays`]) becomes a voice, followed until it ends:
//! how far it is, what is between it and the ear, what the place gives back of it. When there are too many
//! the faintest give way. All of it goes on without a sound card, which only plays the result
//! ([`engine`](super::engine)). What is not heard is kept with why ([`Unheard`]).

mod unheard;

use std::collections::{BTreeMap, BTreeSet};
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
pub use unheard::{Missed, Unheard, Why};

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
/// Under it a sound is not told in words: who listens would hardly notice it.
const LEAST_SAID: f32 = 0.02;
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
    /// The server told of it: a rule, a script or a command starts it.
    pub from_server: bool,
    /// This client's own player makes it.
    pub own: bool,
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
            from_server: false,
            own: false,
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
    /// How many did not fit in this frame.
    crowded: usize,
}

impl Plays {
    /// Past [`MOST_PLAYS`] in a frame, it does not start; one that warns takes the place of the last that does not.
    pub fn push(&mut self, play: Play) {
        if play.loud <= 0.0 {
            return;
        }
        if self.once.len() < MOST_PLAYS {
            self.once.push(play);
            return;
        }
        self.crowded += 1;
        if play.sound.warns
            && let Some(other) = self.once.iter().rposition(|other| !other.sound.warns)
        {
            self.once[other] = play;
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

/// A sound that starts, for who reads it ([`subtitles`](super::subtitles)): its file `says` something.
#[derive(Clone, Debug)]
pub struct Spoken {
    pub sound: Arc<Sound>,
    /// Where it is heard from; from all around when `None`.
    pub at: Option<Vec3>,
    /// This client's own player makes it.
    pub own: bool,
    /// When it is heard: later than it starts, from afar.
    pub when_s: f64,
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

/// What makes a sound as loud as it is heard: the product of the four.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shares {
    /// What its file and who starts it ask for, 1 as recorded.
    pub asked: f32,
    /// What is left of it so far away, 0 to 1.
    pub distance: f32,
    /// What walls and fluids leave of it, 0 to 1.
    pub between: f32,
    /// What the player leaves of its category, 0 to 1. What it leaves of everything is not in it.
    pub setting: f32,
}

/// A sound that is heard, or about to be.
struct Voice {
    sound: Arc<Sound>,
    /// The recording it plays.
    file: String,
    from_server: bool,
    own: bool,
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
    shares: Shares,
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
#[derive(Clone, Debug)]
pub struct Told {
    pub sound: String,
    pub file: String,
    pub category: Category,
    /// From how far it is heard, in blocks.
    pub heard_from: f32,
    pub goes_on: bool,
    pub from_server: bool,
    pub warns: bool,
    pub at: Option<Vec3>,
    pub heard: Heard,
    pub shares: Shares,
    pub started_s: f64,
}

/// The room there is for one more sound.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Spare {
    Free,
    /// That of the voice of this place, which gives way.
    Of(usize),
    None,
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
    unheard: Unheard,
    /// What starts in this frame, in words.
    said: Vec<Spoken>,
    /// Those that should go on but are shut off, and were told in words already, by their name.
    said_shut: BTreeSet<String>,
    /// The last ones started.
    #[cfg(any(test, feature = "debug_remote"))]
    pub recent: std::collections::VecDeque<Told>,
}

/// How much of a sound is left at `far` blocks when it is heard from `from`.
fn left_at(far: f32, from: f32) -> f32 {
    let share = (1.0 - far / from.max(1.0)).clamp(0.0, 1.0);
    share * share
}

/// Whether two sounds come from about the same place.
fn beside(one: Option<Vec3>, other: Option<Vec3>) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => one.distance(other) < SAME_BLOCKS,
        (None, None) => true,
        _ => false,
    }
}

/// How long a sound made `far` blocks away takes to come, in seconds.
fn late(far: f32) -> f32 {
    if far > AT_ONCE {
        far / SOUND_SPEED
    } else {
        0.0
    }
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
    /// What starts is told in words too.
    pub in_words: bool,
}

impl Voices {
    /// Works out how `voice` is heard, once looked at.
    fn hear(voice: &mut Voice, frame: &Frame<'_>) {
        let (heard, shares) = Self::heard(voice, frame);
        voice.heard = heard;
        voice.shares = shares;
    }

    fn heard(voice: &Voice, frame: &Frame<'_>) -> (Heard, Shares) {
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
        let heard = Heard {
            at: voice.at.map(|_| through.at),
            far: through.far,
            loud: (voice.loud * near * left * category).min(4.0),
            tones,
            echo: voice.echo.map(|echo| (echo * rings).clamp(0.0, 1.0)),
        };
        let shares = Shares {
            asked: voice.loud,
            distance: near,
            between: left,
            setting: category,
        };
        (heard, shares)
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

    /// The room there is for one as loud as `loud`, that `warns` or not.
    fn spare(&self, warns: bool, loud: f32, settings: &SoundSettings) -> Spare {
        let faintest = |warns: bool| {
            (self.all.iter().enumerate())
                .filter(|(_, voice)| voice.leaves_s.is_none() && voice.sound.warns == warns)
                .min_by(|(_, a), (_, b)| a.heard.loud.total_cmp(&b.heard.loud))
        };
        let count = |warns: bool| {
            let here = self.all.iter().filter(|voice| voice.leaves_s.is_none());
            here.filter(|voice| voice.sound.warns == warns).count()
        };
        let others = count(false);
        let free = others + count(true) < settings.most;
        if free && (warns || others < settings.most_others()) {
            return Spare::Free;
        }
        // One that warns and is heard takes the place of any other; without any, that of a fainter warning.
        let gives_way = match faintest(false) {
            Some(other) if warns && loud > SILENT => Some(other),
            None if warns => faintest(true).filter(|(_, voice)| voice.heard.loud < loud),
            other => other.filter(|(_, voice)| voice.heard.loud < loud),
        };
        gives_way.map_or(Spare::None, |(place, _)| Spare::Of(place))
    }

    /// Makes room for `new`; `false` when there is none.
    fn room_for(&mut self, new: &Voice, settings: &SoundSettings, now: f64) -> bool {
        match self.spare(new.sound.warns, new.heard.loud, settings) {
            Spare::Free => true,
            Spare::Of(place) => {
                let voice = &mut self.all[place];
                voice.leave(now, GIVES_WAY);
                (self.unheard).add(&voice.sound, voice.at, Why::GaveWay, now);
                true
            }
            Spare::None => false,
        }
    }

    /// Why `play` is not worth a voice, when it is not: far away, or as another that has just started.
    fn unworthy(&self, play: &Play, frame: &Frame<'_>) -> Option<Why> {
        let sound = &play.sound;
        if frame.settings.whole() * frame.settings.of(sound.category) <= 0.0 {
            return Some(Why::Shut);
        }
        // Not `>=`: from nowhere (no number) is too far.
        let near = |at: Vec3| at.distance(frame.ear.at) < sound.heard_from;
        if !play.at.is_none_or(near) {
            return Some(Why::TooFar);
        }
        let same = |voice: &Voice| {
            beside(voice.at, play.at)
                && voice.sound.name == sound.name
                && frame.now_s - voice.born_s < SAME_S
        };
        let held =
            |one: &Waiting| one.play.sound.name == sound.name && beside(one.play.at, play.at);
        let twice = self.all.iter().any(same) || self.waiting.iter().any(held);
        twice.then_some(Why::Same)
    }

    /// Tells in words of `play`, that the player shut off, if it would be heard otherwise; whether it is told.
    fn say_shut(&mut self, play: &Play, frame: &Frame<'_>, looks: &mut usize) -> bool {
        let sound = &play.sound;
        if !frame.in_words || sound.says.is_none() {
            return false;
        }
        let ear = frame.ear.at;
        let way = match play.at {
            None => None,
            Some(at) if at.distance(ear) >= sound.heard_from => return false,
            Some(at) if frame.settings.walls && *looks > 0 => {
                *looks -= 1;
                let wall = |pos| frame.place.wall(pos);
                Some(through(at, ear, sound.muffled, frame.place.room, &wall))
            }
            Some(at) => Some(Through::free(at, ear)),
        };
        let left = way.map_or(1.0, |way| way.left * left_at(way.far, sound.heard_from));
        let loud = sound.volume.at(0.5) * play.loud * left;
        // From nowhere (no number), it is not heard either.
        if !loud.is_finite() || loud < LEAST_SAID {
            return false;
        }
        let far = play.at.map_or(0.0, |at| at.distance(ear));
        self.said.push(Spoken {
            sound: Arc::clone(sound),
            at: way.map(|way| way.at),
            own: play.own,
            when_s: frame.now_s + f64::from(play.delay_s.max(0.0) + late(far)),
        });
        true
    }

    /// `voice` is not heard after all.
    fn refuse(&mut self, voice: &Voice, why: Why, now: f64) {
        if voice.name.is_some() {
            self.unheard.add_going(&voice.sound, voice.at, why, now);
        } else {
            self.unheard.add(&voice.sound, voice.at, why, now);
        }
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
        let delay = (f64::from(play.delay_s.max(0.0) + late(far)) - (now - since_s)).max(0.0);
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
            let voice = &mut self.all[place];
            voice.leave(now, GIVES_WAY);
            (self.unheard).add(&voice.sound, voice.at, Why::AtOnce, now);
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
            from_server: play.from_server,
            own: play.own,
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
            heard: SILENT_HEARD,
            shares: NO_SHARES,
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
        Self::hear(&mut voice, frame);
        let room = self.spare(voice.sound.warns, voice.heard.loud, frame.settings);
        if room == Spare::None {
            self.refuse(&voice, Why::Faintest, frame.now_s);
            return;
        }
        if work.0 > 0 {
            work.0 -= 1;
            Self::look(&mut voice, frame);
        } else {
            // Soon.
            voice.looked_s = 0.0;
        }
        Self::hear(&mut voice, frame);
        if voice.heard.loud <= SILENT && !starts.loops {
            self.refuse(&voice, Why::Nothing, frame.now_s);
            return;
        }
        if !self.room_for(&voice, frame.settings, frame.now_s) {
            self.refuse(&voice, Why::Faintest, frame.now_s);
            return;
        }
        self.all.push(voice);
        let place = self.all.len() - 1;
        self.ring(place, frame, &mut work.1);
        let voice = &mut self.all[place];
        Self::hear(voice, frame);
        if frame.in_words && voice.sound.says.is_some() && voice.heard.loud >= LEAST_SAID {
            self.said.push(Spoken {
                sound: Arc::clone(&voice.sound),
                at: voice.heard.at,
                own: voice.own,
                when_s: voice.starts_s,
            });
        }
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

        self.unheard.begin_frame();
        self.said.clear();
        (self.unheard).count(Why::Crowded, std::mem::take(&mut plays.crowded));
        for play in std::mem::take(&mut plays.once) {
            self.unheard.ask(&play, now);
            if let Some(why) = self.unworthy(&play, frame) {
                if why == Why::Shut {
                    self.say_shut(&play, frame, &mut work.0);
                }
                self.unheard.add(&play.sound, play.at, why, now);
                continue;
            }
            if play.sound.files.is_empty() {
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
                    } else {
                        (self.unheard).add(&one.play.sound, one.play.at, Why::Unread, now);
                    }
                }
                Asked::Never => {
                    (self.unheard).add(&one.play.sound, one.play.at, Why::Broken, now);
                }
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
            Self::hear(voice, frame);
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
        self.said_shut.retain(|name| wanted.contains_key(name));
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
            if count == 0 {
                continue;
            }
            if silent {
                self.unheard.add_going(sound, told.at, Why::Shut, now);
                // Once, as it begins.
                if !self.said_shut.contains(&name) {
                    let play = Play {
                        at: told.at,
                        ..Play::around(sound).loud(told.loud)
                    };
                    if self.say_shut(&play, frame, &mut work.0) {
                        self.said_shut.insert(name);
                    }
                }
                continue;
            }
            // Always the same of those it has: it is asked for again until it is read.
            let file = &sound.files[name.len() % count];
            let recording = match recordings.ask(file) {
                Asked::Here(recording) => recording,
                Asked::Wait => {
                    self.unheard.add_going(sound, told.at, Why::Unread, now);
                    continue;
                }
                Asked::Never => {
                    self.unheard.add_going(sound, told.at, Why::Broken, now);
                    continue;
                }
            };
            let voice = Voice {
                sound: Arc::clone(sound),
                file: file.clone(),
                from_server: false,
                own: false,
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
                heard: SILENT_HEARD,
                shares: NO_SHARES,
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
        self.unheard = Unheard::default();
        self.said.clear();
        self.said_shut.clear();
        self.waiting.retain(|one| of_the_menus(&one.play.sound));
        self.echoed.clear();
        let now = self.now_s;
        for voice in &mut self.all {
            if !of_the_menus(&voice.sound) {
                voice.leave(now, GOES);
            }
        }
    }

    fn told(voice: &Voice) -> Told {
        Told {
            sound: voice.sound.name.clone(),
            file: voice.file.clone(),
            category: voice.sound.category,
            heard_from: voice.sound.heard_from,
            goes_on: voice.name.is_some(),
            from_server: voice.from_server,
            warns: voice.sound.warns,
            at: voice.at,
            heard: voice.heard,
            shares: voice.shares,
            started_s: voice.starts_s,
        }
    }

    /// Those heard now.
    pub fn now(&self) -> impl Iterator<Item = Told> {
        let here = self.all.iter().filter(|voice| voice.leaves_s.is_none());
        here.map(Self::told)
    }

    /// What starts in this frame, in words.
    pub fn said(&self) -> &[Spoken] {
        &self.said
    }

    /// Those that are not, and why.
    pub fn unheard(&self) -> &Unheard {
        &self.unheard
    }

    /// When the last frame was, in seconds since the game began.
    pub fn now_s(&self) -> f64 {
        self.now_s
    }
}

/// Whether `sound` goes on out of a world.
fn of_the_menus(sound: &Sound) -> bool {
    matches!(sound.category, Category::Interface | Category::Music)
}

/// Before it is worked out.
const SILENT_HEARD: Heard = Heard {
    at: None,
    far: 0.0,
    loud: 0.0,
    tones: ALL_TONES,
    echo: [0.0; ECHOES],
};
const NO_SHARES: Shares = Shares {
    asked: 0.0,
    distance: 0.0,
    between: 0.0,
    setting: 0.0,
};

#[cfg(test)]
mod tests;
