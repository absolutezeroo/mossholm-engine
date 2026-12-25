//! A capture as a Perfetto trace, the format its timeline (`ui.perfetto.dev`, which reads the file
//! in the browser) and its SQL shell (`trace_processor`) open: a list of `TracePacket`s in the
//! protobuf encoding, of which only three forms are needed (a varint, a 64-bit number, a length and
//! its bytes), so no library is.
//!
//! What it draws: a track per thread with its scopes, a track per loop ([`Measure::on_track`]), a
//! curve per count, and the journeys, each item a bar cut in its stages. Items overlap, and the
//! bars of one track must nest, so a journey takes as many tracks of the same name as it has items
//! at once; the timeline shows them as one.
//!
//! The field numbers are those of Perfetto's `protos/perfetto/trace/` (`trace_packet.proto`,
//! `track_event/track_event.proto`, `track_descriptor.proto`, `debug_annotation.proto`,
//! `interned_data.proto`), read on 2026-12-25.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};

use crate::record::{Event, Work};
use crate::{Capture, Item, Journey, Trip};

/// Bytes in the protobuf encoding.
#[derive(Default)]
struct Message(Vec<u8>);

impl Message {
    fn varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.0.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }

    fn number(&mut self, field: u32, value: u64) -> &mut Self {
        self.varint(u64::from(field) << 3);
        self.varint(value);
        self
    }

    fn double(&mut self, field: u32, value: f64) -> &mut Self {
        self.varint(u64::from(field) << 3 | 1);
        self.0.extend(value.to_le_bytes());
        self
    }

    fn bytes(&mut self, field: u32, bytes: &[u8]) -> &mut Self {
        self.varint(u64::from(field) << 3 | 2);
        self.varint(bytes.len() as u64);
        self.0.extend(bytes);
        self
    }

    fn text(&mut self, field: u32, text: &str) -> &mut Self {
        self.bytes(field, text.as_bytes())
    }

    fn message(&mut self, field: u32, fill: impl FnOnce(&mut Self)) -> &mut Self {
        let mut inner = Self::default();
        fill(&mut inner);
        self.bytes(field, &inner.0)
    }
}

// `TracePacket`.
const TIMESTAMP: u32 = 8;
const SEQUENCE_ID: u32 = 10;
const TRACK_EVENT: u32 = 11;
const INTERNED_DATA: u32 = 12;
const SEQUENCE_FLAGS: u32 = 13;
const TRACK_DESCRIPTOR: u32 = 60;
/// The names below are new, and this packet needs those given before.
const NEW_NAMES: u64 = 1;
const NEEDS_NAMES: u64 = 2;
// `TrackEvent`.
const ANNOTATION: u32 = 4;
const EVENT_TYPE: u32 = 9;
const NAME_ID: u32 = 10;
const TRACK: u32 = 11;
const COUNT: u32 = 44;
const BEGIN: u64 = 1;
const END: u64 = 2;
const INSTANT: u64 = 3;
const COUNTER: u64 = 4;
// `DebugAnnotation`.
const ANNOTATION_DOUBLE: u32 = 5;
const ANNOTATION_TEXT: u32 = 6;
const ANNOTATION_NAME: u32 = 10;

/// The process's own track; the others are numbered from there.
const PROCESS_TRACK: u64 = 1;
/// The process number written: the real one says nothing useful and changes at every run.
const PROCESS: u64 = 1;

/// A thing written on a bar.
enum Note<'a> {
    Text(&'static str, &'a str),
    Number(&'static str, f64),
}

struct Writer {
    file: Message,
    names: HashMap<&'static str, u64>,
    tracks: u64,
}

impl Capture {
    /// The capture as a file for Perfetto. `about` is written on a first event: what was run and
    /// with which settings, never anything about a person.
    #[must_use]
    pub fn to_perfetto(&self, about: &[(&'static str, String)]) -> Vec<u8> {
        let mut writer = Writer {
            file: Message::default(),
            names: HashMap::new(),
            tracks: PROCESS_TRACK,
        };
        writer.start(self);
        let lost = self.lost().to_string();
        let mut notes: Vec<Note<'_>> = about
            .iter()
            .map(|(name, value)| Note::Text(name, value))
            .collect();
        notes.push(Note::Text("events lost", &lost));
        let track = writer.track("capture");
        writer.event(track, INSTANT, self.started, Some("capture"), &notes);

        let mut apart: BTreeMap<&str, Vec<Span>> = BTreeMap::new();
        let mut counts: BTreeMap<&'static str, Vec<(u64, f64)>> = BTreeMap::new();
        for (thread, number) in self.threads.iter().zip(1..) {
            let mut spans = Vec::new();
            for event in &thread.events {
                match *event {
                    Event::Span {
                        work,
                        started,
                        duration,
                        item,
                    } => {
                        let span = Span {
                            from: started,
                            to: started + duration,
                            work,
                            item,
                        };
                        match work.track {
                            Some(name) => apart.entry(name).or_default().push(span),
                            None => spans.push(span),
                        }
                    }
                    Event::Count { name, at, value } => {
                        counts.entry(name).or_default().push((at, value));
                    }
                }
            }
            let track = writer.thread(&thread.name, number);
            writer.nested(track, spans);
        }
        for (name, spans) in apart {
            let track = writer.track(name);
            writer.nested(track, spans);
        }
        for (name, values) in counts {
            let track = writer.counter(name);
            for (at, value) in values {
                writer.packet(at, |event| {
                    event
                        .number(EVENT_TYPE, COUNTER)
                        .number(TRACK, track)
                        .double(COUNT, value);
                });
            }
        }
        writer.journeys(&self.trips);
        writer.file.0
    }
}

struct Span {
    from: u64,
    to: u64,
    work: &'static Work,
    item: Option<Item>,
}

impl Writer {
    /// The first packet: every name used, by number, and the process.
    fn start(&mut self, capture: &Capture) {
        let works = capture.threads.iter().flat_map(|thread| {
            thread.events.iter().filter_map(|event| match event {
                Event::Span { work, .. } => Some(work.name),
                Event::Count { .. } => None,
            })
        });
        let journeys = capture
            .trips
            .iter()
            .flat_map(|(journey, _)| journey.stages().iter().copied().chain([journey.name()]));
        for name in works.chain(journeys).chain(["capture"]) {
            let next = self.names.len() as u64 + 1;
            self.names.entry(name).or_insert(next);
        }
        let mut names: Vec<(u64, &str)> =
            self.names.iter().map(|(&name, &id)| (id, name)).collect();
        names.sort_unstable();
        self.file.message(1, |packet| {
            packet
                .number(SEQUENCE_ID, 1)
                .number(SEQUENCE_FLAGS, NEW_NAMES)
                .message(INTERNED_DATA, |data| {
                    for (id, name) in names {
                        data.message(2, |entry| {
                            entry.number(1, id).text(2, name);
                        });
                    }
                });
        });
        self.describe(|track| {
            track.number(1, PROCESS_TRACK).message(3, |process| {
                process.number(1, PROCESS).text(6, "game");
            });
        });
    }

    fn describe(&mut self, fill: impl FnOnce(&mut Message)) {
        self.file.message(1, |packet| {
            packet
                .number(SEQUENCE_ID, 1)
                .message(TRACK_DESCRIPTOR, fill);
        });
    }

    fn next_track(&mut self) -> u64 {
        self.tracks += 1;
        self.tracks
    }

    /// A track named `name` under the process.
    fn track(&mut self, name: &str) -> u64 {
        let id = self.next_track();
        self.describe(|track| {
            track.number(1, id).text(2, name).number(5, PROCESS_TRACK);
        });
        id
    }

    fn thread(&mut self, name: &str, number: u64) -> u64 {
        let id = self.next_track();
        self.describe(|track| {
            track.number(1, id).message(4, |thread| {
                // Not the process's number: that would be its main thread.
                thread
                    .number(1, PROCESS)
                    .number(2, PROCESS + number)
                    .text(5, name);
            });
        });
        id
    }

    fn counter(&mut self, name: &str) -> u64 {
        let id = self.next_track();
        self.describe(|track| {
            track
                .number(1, id)
                .text(2, name)
                .number(5, PROCESS_TRACK)
                .message(8, |_| {});
        });
        id
    }

    fn packet(&mut self, at: u64, fill: impl FnOnce(&mut Message)) {
        self.file.message(1, |packet| {
            packet
                .number(TIMESTAMP, at)
                .number(SEQUENCE_ID, 1)
                .number(SEQUENCE_FLAGS, NEEDS_NAMES)
                .message(TRACK_EVENT, fill);
        });
    }

    fn event(&mut self, track: u64, kind: u64, at: u64, name: Option<&str>, notes: &[Note<'_>]) {
        let name = name.and_then(|name| self.names.get(name).copied());
        self.packet(at, |event| {
            event.number(EVENT_TYPE, kind).number(TRACK, track);
            if let Some(name) = name {
                event.number(NAME_ID, name);
            }
            for note in notes {
                event.message(ANNOTATION, |annotation| {
                    match *note {
                        Note::Text(name, text) => annotation
                            .text(ANNOTATION_NAME, name)
                            .text(ANNOTATION_TEXT, text),
                        Note::Number(name, value) => annotation
                            .text(ANNOTATION_NAME, name)
                            .double(ANNOTATION_DOUBLE, value),
                    };
                });
            }
        });
    }

    /// The spans of one track, each inside or after the others: written in the order they begin
    /// and end, the outer one first when two begin together.
    fn nested(&mut self, track: u64, mut spans: Vec<Span>) {
        spans.sort_by_key(|span| (span.from, Reverse(span.to)));
        let mut open: Vec<u64> = Vec::new();
        for span in spans {
            while let Some(end) = open.pop_if(|end| *end <= span.from) {
                self.event(track, END, end, None, &[]);
            }
            let item = span.item.map(place);
            let notes: Vec<Note<'_>> = item.iter().map(|item| Note::Text("item", item)).collect();
            self.event(track, BEGIN, span.from, Some(span.work.name), &notes);
            // One that would outlast what holds it (two clock reads apart) ends with it.
            open.push(open.last().map_or(span.to, |outer| span.to.min(*outer)));
        }
        while let Some(end) = open.pop() {
            self.event(track, END, end, None, &[]);
        }
    }

    fn journeys(&mut self, trips: &[(&'static Journey, Trip)]) {
        let mut by_journey: BTreeMap<&str, (&'static Journey, Vec<Trip>)> = BTreeMap::new();
        for &(journey, trip) in trips {
            let (_, trips) = by_journey
                .entry(journey.name())
                .or_insert_with(|| (journey, Vec::new()));
            trips.push(trip);
        }
        for (journey, mut trips) in by_journey.into_values() {
            let from = |trip: &Trip| journey.span(trip, journey.first_drawn()).0;
            trips.sort_by_key(from);
            // The tracks, by when their last bar ends.
            let mut free: BinaryHeap<Reverse<(u64, u64)>> = BinaryHeap::new();
            for trip in &trips {
                let track = match free.peek() {
                    Some(&Reverse((end, track))) if end <= from(trip) => {
                        free.pop();
                        track
                    }
                    _ => self.track(journey.name()),
                };
                self.trip(track, journey, trip);
                free.push(Reverse((journey.end(trip), track)));
            }
        }
    }

    fn trip(&mut self, track: u64, journey: &'static Journey, trip: &Trip) {
        let first = journey.first_drawn();
        let item = place(trip.item);
        let mut notes = vec![
            Note::Text("item", &item),
            Note::Text("reason", journey.reason(trip)),
            Note::Text("ending", journey.ending(trip)),
        ];
        for (stage, &name) in journey.stages().iter().enumerate().take(first) {
            let (from, to) = journey.span(trip, stage);
            notes.push(Note::Number(name, (to - from) as f64 / 1e6));
        }
        let (from, _) = journey.span(trip, first);
        self.event(track, BEGIN, from, Some(journey.name()), &notes);
        for (stage, &name) in journey.stages().iter().enumerate().skip(first) {
            let (from, to) = journey.span(trip, stage);
            if to > from {
                self.event(track, BEGIN, from, Some(name), &[]);
                self.event(track, END, to, None, &[]);
            }
        }
        self.event(track, END, journey.end(trip), None, &[]);
    }
}

/// `x y z`.
fn place([x, y, z]: Item) -> String {
    format!("{x} {y} {z}")
}

#[cfg(test)]
mod tests;
