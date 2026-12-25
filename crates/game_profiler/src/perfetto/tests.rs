//! The file read back by a small decoder of its own: the packets, in order, as text. That Perfetto
//! reads it too is checked with `trace_processor` (`cargo xtask profile`).

use super::*;
use crate::Measure;
use crate::capture::empty;
use crate::record::ThreadEvents;

/// A field of a message: its number and its value.
enum Value<'a> {
    Number(u64),
    Double(f64),
    Bytes(&'a [u8]),
}

fn varint(bytes: &mut &[u8]) -> u64 {
    let mut value = 0;
    for shift in (0..).step_by(7) {
        let (&byte, rest) = bytes.split_first().expect("a whole number");
        *bytes = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            break;
        }
    }
    value
}

fn fields(mut bytes: &[u8]) -> Vec<(u32, Value<'_>)> {
    let mut fields = Vec::new();
    while !bytes.is_empty() {
        let key = varint(&mut bytes);
        let value = match key & 7 {
            0 => Value::Number(varint(&mut bytes)),
            1 => {
                let (value, rest) = bytes.split_first_chunk().unwrap();
                bytes = rest;
                Value::Double(f64::from_le_bytes(*value))
            }
            2 => {
                let length = varint(&mut bytes) as usize;
                let (value, rest) = bytes.split_at(length);
                bytes = rest;
                Value::Bytes(value)
            }
            other => panic!("wire type {other}"),
        };
        fields.push(((key >> 3) as u32, value));
    }
    fields
}

fn number(fields: &[(u32, Value<'_>)], field: u32) -> Option<u64> {
    fields.iter().find_map(|(number, value)| match value {
        Value::Number(value) if *number == field => Some(*value),
        _ => None,
    })
}

fn bytes<'a>(fields: &[(u32, Value<'a>)], field: u32) -> Vec<&'a [u8]> {
    fields
        .iter()
        .filter_map(|(number, value)| match value {
            Value::Bytes(value) if *number == field => Some(*value),
            _ => None,
        })
        .collect()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// Each event as `track@time name [note=value ...]`, `track@time end` or `track@time =count`.
fn events(file: &[u8]) -> Vec<String> {
    let packets: Vec<_> = bytes(&fields(file), 1).into_iter().map(fields).collect();
    let mut names = HashMap::new();
    let mut tracks = HashMap::new();
    let mut out = Vec::new();
    for packet in &packets {
        assert_eq!(number(packet, SEQUENCE_ID), Some(1));
        for data in bytes(packet, INTERNED_DATA) {
            for entry in bytes(&fields(data), 2) {
                let entry = fields(entry);
                names.insert(number(&entry, 1).unwrap(), text(bytes(&entry, 2)[0]));
            }
        }
        for track in bytes(packet, TRACK_DESCRIPTOR) {
            let track = fields(track);
            let thread = bytes(&track, 4).first().map(|thread| {
                let thread = fields(thread);
                text(bytes(&thread, 5)[0])
            });
            let name = thread.or_else(|| bytes(&track, 2).first().map(|name| text(name)));
            let known = tracks.insert(number(&track, 1).unwrap(), name.unwrap_or_default());
            assert!(known.is_none(), "a track is described once");
        }
        for event in bytes(packet, TRACK_EVENT) {
            let event = fields(event);
            let at = number(packet, TIMESTAMP).unwrap();
            let track = &tracks[&number(&event, TRACK).unwrap()];
            let what = match number(&event, EVENT_TYPE).unwrap() {
                END => "end".to_owned(),
                COUNTER => match event.last() {
                    Some((COUNT, Value::Double(value))) => format!("={value}"),
                    _ => panic!("a counter without a value"),
                },
                _ => {
                    let mut what = names[&number(&event, NAME_ID).unwrap()].clone();
                    for note in bytes(&event, ANNOTATION) {
                        let note = fields(note);
                        let name = text(bytes(&note, ANNOTATION_NAME)[0]);
                        let value = match &note[1] {
                            (_, Value::Bytes(value)) => text(value),
                            (_, Value::Double(value)) => value.to_string(),
                            (_, Value::Number(value)) => value.to_string(),
                        };
                        what = format!("{what} [{name}={value}]");
                    }
                    what
                }
            };
            out.push(format!("{track}@{at} {what}"));
        }
    }
    out
}

static OUTER: Measure = Measure::new("outer");
static INNER: Measure = Measure::new("inner");
static FRAME: Measure = Measure::turn_of("frames", "frame");
static TRIPS: Journey = Journey::new(
    "trip",
    &["wait", "work", "leave"],
    &["new"],
    &["used", "lost"],
)
.drawn_from(1);

fn span(measure: &'static Measure, started: u64, ended: u64, item: Option<Item>) -> Event {
    Event::Span {
        work: measure.work(),
        started,
        duration: ended - started,
        item,
    }
}

#[test]
fn numbers_are_written_as_protobuf_does() {
    let mut message = Message::default();
    message.number(1, 150).text(2, "testing").double(3, 1.0);
    // The first two are the examples of the protobuf encoding's own page.
    assert_eq!(
        message.0,
        [
            &[0x08, 0x96, 0x01][..],
            &[0x12, 0x07, 0x74, 0x65, 0x73, 0x74, 0x69, 0x6e, 0x67],
            &[0x19, 0, 0, 0, 0, 0, 0, 0xf0, 0x3f],
        ]
        .concat()
    );
}

#[test]
fn scopes_nest_on_their_thread_and_loops_and_counts_have_their_tracks() {
    // As a buffer holds them: in the order they ended.
    let capture = Capture {
        threads: vec![ThreadEvents {
            name: "worker (0)".to_owned(),
            events: vec![
                span(&INNER, 10, 20, Some([1, -2, 3])),
                span(&INNER, 20, 30, None),
                span(&OUTER, 10, 40, None),
                Event::Count {
                    name: "queue",
                    at: 41,
                    value: 2.5,
                },
                span(&FRAME, 0, 50, None),
                span(&INNER, 60, 60, None),
            ],
            lost: 3,
        }],
        ..empty()
    };
    let file = capture.to_perfetto(&[("build", "test".to_owned())]);
    assert_eq!(
        events(&file),
        [
            "capture@0 capture [build=test] [events lost=3]",
            "worker (0)@10 outer",
            "worker (0)@10 inner [item=1 -2 3]",
            "worker (0)@20 end",
            "worker (0)@20 inner",
            "worker (0)@30 end",
            "worker (0)@40 end",
            "worker (0)@60 inner",
            "worker (0)@60 end",
            "frames@0 frame",
            "frames@50 end",
            "queue@41 =2.5",
        ]
    );
}

#[test]
fn items_at_once_take_a_track_each_and_share_it_after() {
    let trip = |x: i32, ending: u8, moments: [u64; 4]| {
        let mut all = [0; crate::MAX_STAGES + 1];
        all[..4].copy_from_slice(&moments);
        let item = [x, 0, 0];
        let (reason, moments) = (0, all);
        (
            &TRIPS,
            Trip {
                item,
                reason,
                ending,
                moments,
            },
        )
    };
    let capture = Capture {
        trips: vec![
            trip(1, 0, [1_000_000, 3_000_000, 3_000_010, 3_000_020]),
            // Overlaps the first, and was given up in its second stage.
            trip(2, 1, [1, 3_000_005, 0, 3_000_030]),
            trip(3, 0, [1, 3_000_020, 3_000_025, 3_000_025]),
        ],
        ..empty()
    };
    let file = capture.to_perfetto(&[]);
    let tracks = bytes(&fields(&file), 1)
        .into_iter()
        .filter(|packet| {
            let descriptor = bytes(&fields(packet), TRACK_DESCRIPTOR).concat();
            bytes(&fields(&descriptor), 2) == [b"trip"]
        })
        .count();
    assert_eq!(tracks, 2);
    assert_eq!(
        events(&file)[1..],
        [
            "trip@3000000 trip [item=1 0 0] [reason=new] [ending=used] [wait=2]",
            "trip@3000000 work",
            "trip@3000010 end",
            "trip@3000010 leave",
            "trip@3000020 end",
            "trip@3000020 end",
            "trip@3000005 trip [item=2 0 0] [reason=new] [ending=lost] [wait=3.000004]",
            "trip@3000005 work",
            "trip@3000030 end",
            "trip@3000030 end",
            "trip@3000020 trip [item=3 0 0] [reason=new] [ending=used] [wait=3.000019]",
            "trip@3000020 work",
            "trip@3000025 end",
            "trip@3000025 end",
        ]
    );
}
