//! The recordings of the packs ([`Recordings`]): their files are kept as they are, and decoded on a task
//! the first time a sound plays them. A short one is then kept decoded, within a bound, those not played
//! for the longest dropped first; a long one is decoded as it plays. A server's packs may hold anything:
//! a file is judged before its decoder sees it ([`judge`]), no more is decoded than it said, only a few are
//! read at once, and one its decoder fails on is silent from there on.

mod judge;

use std::collections::BTreeMap;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use bevy::log::warn;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use kira::Frame;
use kira::sound::static_sound::{StaticSoundData, StaticSoundSettings};
use kira::sound::streaming::{Decoder, StreamingSoundData};
use symphonia::core::audio::{Audio, GenericAudioBufferRef};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioDecoder;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::units::Timestamp;

/// How long a recording is at most, in seconds.
pub const LONGEST_S: u32 = 120;
/// Past it, in seconds, a recording is decoded as it plays.
const SHORT_S: u32 = 10;
/// The frames a second it has.
const RATES: std::ops::RangeInclusive<u32> = 8_000..=48_000;
/// The most bytes of recordings kept decoded.
const MOST_KEPT: usize = 64 << 20;
/// The frames of a chunk of silence, where nothing can be decoded.
const SILENCE: usize = 1024;
/// How far before the frame asked for the decoding begins again, in frames: a block of the format is
/// whole only with the one before it.
const BEFORE: usize = 8192;
/// The most packets read for one chunk: a file of empty ones does not hold a thread.
const MOST_PACKETS: usize = 512;

/// The most recordings read at once: what each takes is not counted before it is read.
const MOST_AT_ONCE: usize = 4;

/// A file as it was read.
pub type Bytes = Arc<[u8]>;

/// Why a recording is not played.
#[derive(thiserror::Error, Debug)]
pub enum BadRecording {
    #[error("{0}")]
    Judged(#[from] judge::Fault),
    #[error("its decoder broke on it")]
    Broken,
    #[error("not an Ogg Vorbis file: {0}")]
    Unread(#[from] symphonia::core::errors::Error),
    #[error("no sound in it")]
    Nothing,
    #[error("{0} frames a second, expected 8,000 to 48,000")]
    Rate(u32),
    #[error("{0} channels, expected 1 or 2")]
    Channels(usize),
    #[error("{0} seconds, at most {LONGEST_S}")]
    Long(u64),
}

/// A file being decoded.
struct Reader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    rate: u32,
    /// How many it has in all.
    frames: usize,
    /// The next one to give.
    at: usize,
}

impl Reader {
    /// Opens a file that [`judge`] took, and looks at what it says of itself.
    fn open(bytes: &Bytes) -> Result<Self, BadRecording> {
        let stream =
            MediaSourceStream::new(Box::new(Cursor::new(Arc::clone(bytes))), Default::default());
        let format = symphonia::default::get_probe().probe(
            &Default::default(),
            stream,
            Default::default(),
            Default::default(),
        )?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or(BadRecording::Nothing)?;
        let Some(CodecParameters::Audio(says)) = track.codec_params.as_ref() else {
            return Err(BadRecording::Nothing);
        };
        let rate = says.sample_rate.unwrap_or(0);
        if !RATES.contains(&rate) {
            return Err(BadRecording::Rate(rate));
        }
        let channels = says
            .channels
            .as_ref()
            .map_or(0, |channels| channels.count());
        if !(1..=2).contains(&channels) {
            return Err(BadRecording::Channels(channels));
        }
        let frames = track.num_frames.unwrap_or(0);
        if frames == 0 {
            return Err(BadRecording::Nothing);
        }
        let most = u64::from(rate) * u64::from(LONGEST_S);
        if frames > most {
            return Err(BadRecording::Long(frames / u64::from(rate)));
        }
        let decoder =
            symphonia::default::get_codecs().make_audio_decoder(says, &Default::default())?;
        Ok(Self {
            track: track.id,
            rate,
            frames: usize::try_from(frames).map_err(|_| BadRecording::Nothing)?,
            at: 0,
            decoder,
            format,
        })
    }

    /// The next frames, exactly from [`at`](Self::at) on; `None` past the last or when the file does not
    /// hold.
    fn next(&mut self) -> Option<Vec<Frame>> {
        let left = self.frames.checked_sub(self.at).filter(|&left| left > 0)?;
        for _ in 0..MOST_PACKETS {
            let packet = self.format.next_packet().ok()??;
            if packet.track_id != self.track {
                continue;
            }
            // A damaged packet is skipped: what it held is silent.
            let Ok(buffer) = self.decoder.decode(&packet) else {
                continue;
            };
            let mut frames = frames_of(&buffer);
            let from = usize::try_from(packet.pts.get()).unwrap_or(0);
            if from + frames.len() <= self.at {
                continue;
            }
            if from <= self.at {
                frames.drain(..self.at - from);
            } else {
                // What is missing before it; past a second of it, the file does not hold.
                let missing = (from - self.at).min(left);
                if missing > self.rate as usize {
                    return None;
                }
                frames.splice(0..0, std::iter::repeat_n(Frame::ZERO, missing));
            }
            frames.truncate(left);
            self.at += frames.len();
            return Some(frames);
        }
        None
    }

    /// Goes to the frame `at`; `None` when it cannot.
    fn go(&mut self, at: usize) -> Option<()> {
        if at == self.at {
            return Some(());
        }
        self.at = at.min(self.frames);
        let before = i64::try_from(self.at.saturating_sub(BEFORE)).unwrap_or(0);
        let to = SeekTo::Timestamp {
            ts: Timestamp::new(before),
            track_id: self.track,
        };
        self.format.seek(SeekMode::Accurate, to).ok()?;
        self.decoder.reset();
        Some(())
    }
}

fn frames_of(buffer: &GenericAudioBufferRef<'_>) -> Vec<Frame> {
    // What the only format read here decodes to.
    let GenericAudioBufferRef::F32(buffer) = buffer else {
        return Vec::new();
    };
    // A file may hold no number, or one that would hurt.
    let safe = |value: f32| {
        if value.is_finite() {
            value.clamp(-1.0, 1.0)
        } else {
            0.0
        }
    };
    match (buffer.plane(0), buffer.plane(1)) {
        (Some(left), Some(right)) => (left.iter().zip(right))
            .map(|(&left, &right)| Frame::new(safe(left), safe(right)))
            .collect(),
        (Some(one), None) => one.iter().map(|&one| Frame::from_mono(safe(one))).collect(),
        _ => Vec::new(),
    }
}

/// A long recording, decoded as it plays. Kira's thread asks again without end when nothing comes: it
/// always gets something, silence when the file does not hold.
struct AsItPlays {
    bytes: Bytes,
    rate: u32,
    frames: usize,
    /// Opened by the thread that decodes, not by the one that starts the sound.
    reader: Option<Reader>,
    at: usize,
    /// Where its decoder failed: silent from there on, without trying again.
    fails_at: Option<usize>,
}

impl AsItPlays {
    fn new(bytes: Bytes, rate: u32, frames: usize) -> Self {
        Self {
            bytes,
            rate,
            frames,
            reader: None,
            at: 0,
            fails_at: None,
        }
    }

    /// The frames from [`at`](Self::at) on; `None` when it fails, or past the end.
    fn read(&mut self) -> Option<Vec<Frame>> {
        let reader = match &mut self.reader {
            Some(reader) => reader,
            none => none.insert(Reader::open(&self.bytes).ok()?),
        };
        reader.go(self.at)?;
        reader.next().filter(|frames| !frames.is_empty())
    }
}

impl Decoder for AsItPlays {
    type Error = std::convert::Infallible;

    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn num_frames(&self) -> usize {
        self.frames
    }

    fn decode(&mut self) -> Result<Vec<Frame>, Self::Error> {
        let silent = self.at >= self.fails_at.unwrap_or(self.frames);
        let found = if silent {
            None
        } else {
            // A file made to break its decoder ends its own sound, not Kira's thread.
            let found = catch_unwind(AssertUnwindSafe(|| self.read()))
                .ok()
                .flatten();
            if found.is_none() {
                (self.fails_at, self.reader) = (Some(self.at), None);
            }
            found
        };
        let frames = found.unwrap_or_else(|| vec![Frame::ZERO; SILENCE]);
        self.at += frames.len();
        Ok(frames)
    }

    fn seek(&mut self, index: usize) -> Result<usize, Self::Error> {
        self.at = index;
        Ok(index)
    }
}

/// A recording that can be played.
#[derive(Clone)]
pub enum Recording {
    Short(Box<StaticSoundData>),
    Long {
        bytes: Bytes,
        rate: u32,
        frames: usize,
    },
}

impl std::fmt::Debug for Recording {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a recording of {:.2} s", self.seconds())
    }
}

impl Recording {
    /// Reads `bytes`, and decodes it when it is short.
    fn read(bytes: &Bytes) -> Result<Self, BadRecording> {
        judge::judge(bytes)?;
        catch_unwind(AssertUnwindSafe(|| Self::decoded(bytes))).unwrap_or(Err(BadRecording::Broken))
    }

    fn decoded(bytes: &Bytes) -> Result<Self, BadRecording> {
        let mut reader = Reader::open(bytes)?;
        let (rate, frames) = (reader.rate, reader.frames);
        if frames > (rate * SHORT_S) as usize {
            return Ok(Self::Long {
                bytes: Arc::clone(bytes),
                rate,
                frames,
            });
        }
        let mut all = Vec::with_capacity(frames);
        while let Some(next) = reader.next() {
            all.extend(next);
        }
        if all.is_empty() {
            return Err(BadRecording::Nothing);
        }
        Ok(Self::Short(Box::new(StaticSoundData {
            sample_rate: rate,
            frames: all.into(),
            settings: StaticSoundSettings::default(),
            slice: None,
        })))
    }

    /// How long it lasts, played as it is.
    #[must_use]
    pub fn seconds(&self) -> f32 {
        let (frames, rate) = match self {
            Self::Short(data) => (data.frames.len(), data.sample_rate),
            Self::Long { frames, rate, .. } => (*frames, *rate),
        };
        frames as f32 / rate.max(1) as f32
    }

    /// The bytes it takes decoded.
    fn bytes(&self) -> usize {
        match self {
            Self::Short(data) => std::mem::size_of_val(&*data.frames),
            Self::Long { .. } => 0,
        }
    }

    /// The sound of a long one.
    #[must_use]
    pub fn as_it_plays(
        bytes: &Bytes,
        rate: u32,
        frames: usize,
    ) -> StreamingSoundData<std::convert::Infallible> {
        StreamingSoundData::from_decoder(AsItPlays::new(Arc::clone(bytes), rate, frames))
    }
}

enum Slot {
    Read {
        recording: Recording,
        /// When it was last asked for, by the count of the asks.
        asked: u64,
    },
    /// It does not hold: told once.
    Bad,
}

/// What asking for a recording gives.
#[derive(Debug)]
pub enum Asked {
    Here(Recording),
    /// It is being read: ask again.
    Wait,
    /// There is none, or it does not hold.
    Never,
}

/// The recordings of the packs, by name (module doc).
#[derive(Default)]
pub struct Recordings {
    files: BTreeMap<String, Bytes>,
    slots: BTreeMap<String, Slot>,
    /// Those being read.
    reading: BTreeMap<String, Task<Result<Recording, BadRecording>>>,
    asks: u64,
}

impl Recordings {
    pub fn new(files: BTreeMap<String, Bytes>) -> Self {
        Self {
            files,
            ..Self::default()
        }
    }

    /// The recording `name`; it is read by the first who asks.
    pub fn ask(&mut self, name: &str) -> Asked {
        self.asks += 1;
        self.settle();
        match self.slots.get_mut(name) {
            Some(Slot::Read { recording, asked }) => {
                *asked = self.asks;
                return Asked::Here(recording.clone());
            }
            Some(Slot::Bad) => return Asked::Never,
            None => {}
        }
        let Some(bytes) = self.files.get(name) else {
            return Asked::Never;
        };
        if self.reading.len() < MOST_AT_ONCE && !self.reading.contains_key(name) {
            let bytes = Arc::clone(bytes);
            let task = AsyncComputeTaskPool::get().spawn(async move { Recording::read(&bytes) });
            self.reading.insert(name.to_owned(), task);
        }
        Asked::Wait
    }

    /// Takes those that are read, whether they are still wanted or not: what they hold then counts.
    pub fn settle(&mut self) {
        let mut done = Vec::new();
        self.reading.retain(|name, task| match check_ready(task) {
            None => true,
            Some(read) => {
                done.push((name.clone(), read));
                false
            }
        });
        if done.is_empty() {
            return;
        }
        for (name, read) in done {
            let slot = match read {
                Ok(recording) => Slot::Read {
                    recording,
                    asked: self.asks,
                },
                Err(error) => {
                    warn!("the recording `{name}` is not played: {error}");
                    Slot::Bad
                }
            };
            self.slots.insert(name, slot);
        }
        self.keep();
    }

    /// Drops those asked for the longest ago past what is kept. One that plays goes on.
    fn keep(&mut self) {
        let mut read: Vec<(u64, &String, usize)> = (self.slots.iter())
            .filter_map(|(name, slot)| match slot {
                Slot::Read { recording, asked } => Some((*asked, name, recording.bytes())),
                Slot::Bad => None,
            })
            .collect();
        read.sort_unstable();
        let mut held: usize = read.iter().map(|(.., bytes)| bytes).sum();
        let mut gone = Vec::new();
        for (_, name, bytes) in read {
            if held <= MOST_KEPT {
                break;
            }
            held -= bytes;
            gone.push(name.clone());
        }
        for name in gone {
            self.slots.remove(&name);
        }
    }

    /// The bytes held decoded.
    #[cfg(any(test, feature = "debug_remote"))]
    pub fn held(&self) -> usize {
        let slots = self.slots.values().map(|slot| match slot {
            Slot::Read { recording, .. } => recording.bytes(),
            Slot::Bad => 0,
        });
        slots.sum()
    }
}

#[cfg(test)]
mod tests {
    use bevy::tasks::TaskPool;

    use super::*;
    use crate::content::default_content_dir;

    fn shipped(name: &str) -> Bytes {
        let (pack, file) = name.split_once(':').unwrap();
        let folder = default_content_dir().join(pack).join("assets/audio");
        std::fs::read(folder.join(format!("{file}.ogg")))
            .unwrap()
            .into()
    }

    /// Every recording of the shipped packs is read, as long as it says, and none is too loud.
    #[test]
    fn the_shipped_recordings_are_read() {
        let mut count = 0;
        for pack in ["mossholm", "mossholm_survival"] {
            let folder = default_content_dir().join(pack).join("assets/audio");
            for file in std::fs::read_dir(folder).unwrap() {
                let path = file.unwrap().path();
                let bytes: Bytes = std::fs::read(&path).unwrap().into();
                assert!(bytes.len() <= game_content::sounds::MAX_RECORDING_BYTES);
                let read = Recording::read(&bytes);
                let read = read.unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                assert!(read.seconds() > 0.005, "{}", path.display());
                if let Recording::Short(data) = &read {
                    let says = Reader::open(&bytes).unwrap().frames;
                    assert_eq!(data.frames.len(), says, "{}", path.display());
                }
                count += 1;
            }
        }
        assert!(count > 150, "{count}");
    }

    /// Decoded as it plays, a long one gives the same frames, back at its start or in its middle too: it
    /// goes around without a seam.
    #[test]
    fn a_long_one_goes_back_to_the_very_frame() {
        let folder = default_content_dir().join("mossholm_survival/assets/audio");
        let long = std::fs::read_dir(folder).unwrap().find_map(|file| {
            let bytes: Bytes = std::fs::read(file.unwrap().path()).unwrap().into();
            match Recording::read(&bytes).unwrap() {
                Recording::Long {
                    bytes,
                    rate,
                    frames,
                } => Some((bytes, rate, frames)),
                Recording::Short(_) => None,
            }
        });
        let (bytes, rate, frames) = long.expect("a long one is shipped");
        let mut plays = AsItPlays::new(bytes, rate, frames);
        let mut from = |at: usize, count: usize| {
            plays.seek(at).unwrap();
            let mut all = Vec::new();
            while all.len() < count {
                all.extend(plays.decode().unwrap());
            }
            all.truncate(count);
            all
        };
        let first = from(0, 60_000);
        assert!(first.iter().any(|frame| frame.left != 0.0));
        assert_eq!(from(50_000, 5_000), first[50_000..55_000]);
        assert_eq!(from(0, 5_000), first[..5_000]);
        // Past its end it is silent, and does not end.
        assert_eq!(from(frames, 100), vec![Frame::ZERO; 100]);
    }

    /// Cut, damaged or not one at all: told, or shorter, never stuck.
    #[test]
    fn a_damaged_file_never_holds_the_game() {
        assert!(Recording::read(&Vec::new().into()).is_err());
        assert!(Recording::read(&b"OggS and then nothing of the kind".to_vec().into()).is_err());
        let whole = shipped("mossholm:mhx_splash_small_1");
        for cut in (0..whole.len()).step_by(whole.len() / 23) {
            let _ = Recording::read(&whole[..cut].into());
            let mut changed = whole.to_vec();
            for byte in changed.iter_mut().skip(cut).take(40) {
                *byte ^= 0x5a;
            }
            let _ = Recording::read(&changed.into());
        }
        // What its decoder fails on is silent from there on, and the file is not opened again.
        let half = whole[..whole.len() / 2].into();
        for (bytes, says) in [(half, 4_000_000), (Vec::new().into(), 4_000_000)] {
            let mut plays = AsItPlays::new(bytes, 32_000, says);
            for _ in 0..200 {
                assert!(!plays.decode().unwrap().is_empty());
            }
            assert!(plays.fails_at.is_some() && plays.reader.is_none());
            assert_eq!(plays.decode().unwrap(), vec![Frame::ZERO; SILENCE]);
        }
    }

    /// Its table of steps would have the decoder stop the program, and what it asks for the memory.
    #[test]
    fn a_file_made_to_break_its_decoder_is_refused() {
        let sync = (24, 0x0056_4342);
        for book in [
            vec![
                sync,
                (16, 0),
                (24, 1),
                (1, 0),
                (1, 0),
                (5, 0),
                (4, 1),
                (32, 0),
                (32, 0),
                (6, 0),
            ],
            vec![
                sync,
                (16, 32),
                (24, 1 << 17),
                (1, 1),
                (5, 16),
                (18, 1 << 17),
                (4, 1),
                (32, 0),
            ],
        ] {
            let file: Bytes = judge::tests::with_books(200, &book).into();
            assert!(matches!(
                Recording::read(&file),
                Err(BadRecording::Judged(_))
            ));
        }
    }

    /// Asked for at once and then forgotten, they are counted all the same.
    #[test]
    fn those_nobody_waits_for_are_held_within_the_bound() {
        AsyncComputeTaskPool::get_or_init(TaskPool::new);
        let folder = default_content_dir().join("mossholm_survival/assets/audio");
        let long = std::fs::read_dir(folder).unwrap().find_map(|file| {
            let bytes: Bytes = std::fs::read(file.unwrap().path()).unwrap().into();
            let read = Recording::read(&bytes).unwrap();
            (read.bytes() > 1_000_000).then_some((bytes, read.bytes()))
        });
        let (bytes, each) = long.expect("one of a few seconds is shipped");
        let count = MOST_KEPT / each + 12;
        let names: Vec<String> = (0..count).map(|one| format!("a:{one}")).collect();
        let files = names.iter().map(|name| (name.clone(), Arc::clone(&bytes)));
        let mut recordings = Recordings::new(files.collect());
        let mut read = 0;
        for name in &names {
            // Until there is room to read it, then never again.
            while !recordings.reading.contains_key(name) {
                assert!(matches!(recordings.ask(name), Asked::Wait));
                assert!(recordings.reading.len() <= MOST_AT_ONCE);
                std::thread::yield_now();
            }
            read += 1;
            assert!(recordings.held() <= MOST_KEPT);
        }
        while !recordings.reading.is_empty() {
            recordings.settle();
        }
        assert_eq!(read, count);
        assert!(recordings.held() <= MOST_KEPT && recordings.held() > MOST_KEPT / 2);
    }

    #[test]
    fn one_is_read_once_and_a_bad_one_never_again() {
        AsyncComputeTaskPool::get_or_init(TaskPool::new);
        let files = [
            ("a:good", shipped("mossholm:mhx_splash_small_1")),
            ("a:bad", vec![1, 2, 3].into()),
        ];
        let files = files.map(|(name, bytes)| (name.to_owned(), bytes));
        let mut recordings = Recordings::new(files.into());
        let mut settled = |name: &str| loop {
            match recordings.ask(name) {
                Asked::Wait => std::thread::yield_now(),
                other => break matches!(other, Asked::Here(_)),
            }
        };
        assert!(settled("a:good") && settled("a:good"));
        assert!(!settled("a:bad") && !settled("a:none"));
        assert!(recordings.held() > 10_000);
    }
}
