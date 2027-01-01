//! What mods keep on a stack (`docs/specs/mod-data.md`): one compartment for each pack, all of
//! them in one value of bytes, the form saved (`item.data`). Equal compartments write equal bytes,
//! which is what tells two stacks apart.
//!
//! The form: each compartment in the order of its pack's name, as the name's length (one byte), the
//! name, the value's length (four bytes, big end first) and the value.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::num::NonZeroU32;
use std::sync::Arc;

use game_protocol::{BoundedList, BoundedText, Label, LabelLine, MAX_LABEL_LINES};

/// What a stack carries. Told apart by a hash before its bytes, so that sorting a container of
/// stacks with large data does not read them all against each other.
#[derive(Clone, Debug)]
pub struct StackData {
    hash: u64,
    bytes: Arc<[u8]>,
}

impl PartialEq for StackData {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
            && (Arc::ptr_eq(&self.bytes, &other.bytes) || self.bytes == other.bytes)
    }
}

impl Eq for StackData {}

impl StackData {
    pub(crate) fn new(bytes: impl Into<Arc<[u8]>>) -> Self {
        let bytes = bytes.into();
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self {
            hash: hasher.finish(),
            bytes,
        }
    }

    /// What new items carry of the value `value` of the pack `pack`, with what it shows, `label`: within the `most`
    /// bytes that a stack carries.
    pub(crate) fn of_new(
        pack: &str,
        value: Option<&[u8]>,
        label: Option<&[u8]>,
        most: usize,
    ) -> Result<Option<Self>, &'static str> {
        let data = value.and_then(|value| Self::with(None, pack, Some(value)));
        let data = match label {
            Some(label) => Self::with(data.as_ref(), &label_name(pack), Some(label)),
            None => data,
        };
        if data.as_ref().is_some_and(|data| data.bytes().len() > most) {
            return Err("more data than a stack carries");
        }
        Ok(data)
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The same, to be kept: shared, not copied.
    pub(crate) fn into_bytes(self) -> Arc<[u8]> {
        self.bytes
    }

    /// The number a client tells stacks with different data apart by; never 0, which is none.
    pub(crate) fn mark(&self) -> u32 {
        let folded = u32::try_from((self.hash >> 32) ^ (self.hash & u64::from(u32::MAX)));
        folded
            .ok()
            .and_then(NonZeroU32::new)
            .map_or(1, NonZeroU32::get)
    }

    /// What the mods show on it: their lines in the order of their names, as many as a tooltip
    /// takes, and the first bar.
    pub(crate) fn label(&self) -> Option<Label> {
        let mut lines = Vec::new();
        let mut bar = None;
        let mut rest = &self.bytes[..];
        while let Some((name, value, after)) = next(rest) {
            if name.starts_with(&[LABEL])
                && let Some(label) = read_label(value)
            {
                lines.extend_from_slice(label.lines.as_slice());
                bar = bar.or(label.bar);
            }
            rest = after;
        }
        lines.truncate(MAX_LABEL_LINES);
        let lines = BoundedList::new(lines)?;
        let label = Label {
            lines,
            bar,
            ..Label::default()
        };
        (label != Label::default()).then_some(label)
    }

    /// The compartment of `pack`; `None` when it has none, or the bytes are not of this form.
    pub(crate) fn compartment(&self, pack: &str) -> Option<&[u8]> {
        let mut rest = &self.bytes[..];
        while let Some((name, value, after)) = next(rest) {
            if name == pack.as_bytes() {
                return Some(value);
            }
            rest = after;
        }
        None
    }

    /// `data` with `value` as the compartment of `pack`, or without that compartment for `None`:
    /// `None` once it holds none. Bytes that are not of this form are left out.
    pub(crate) fn with(data: Option<&Self>, pack: &str, value: Option<&[u8]>) -> Option<Self> {
        let mut compartments = BTreeMap::new();
        let mut rest = data.map_or(&[][..], Self::bytes);
        while let Some((name, held, after)) = next(rest) {
            compartments.insert(name, held);
            rest = after;
        }
        match value {
            Some(value) => compartments.insert(pack.as_bytes(), value),
            None => compartments.remove(pack.as_bytes()),
        };
        let mut bytes = Vec::new();
        for (name, value) in compartments {
            let (Ok(named), Ok(held)) = (u8::try_from(name.len()), u32::try_from(value.len()))
            else {
                continue;
            };
            bytes.push(named);
            bytes.extend_from_slice(name);
            bytes.extend_from_slice(&held.to_be_bytes());
            bytes.extend_from_slice(value);
        }
        (!bytes.is_empty()).then(|| Self::new(bytes))
    }
}

/// The first byte of the name of a pack's label: no pack's name holds it, so no script reads a
/// label as data.
const LABEL: u8 = b'~';

/// The compartment that holds what the pack `pack` shows on a stack.
pub(crate) fn label_name(pack: &str) -> String {
    format!("{}{pack}", char::from(LABEL))
}

/// `label` as it is kept: its lines (their number, then each as its text and its values, each
/// after its length in one byte), then whether it has a bar, and the bar (big end first).
pub(crate) fn write_label(label: &Label) -> Vec<u8> {
    fn text(bytes: &mut Vec<u8>, text: &str) {
        let length = u8::try_from(text.len()).unwrap_or(0);
        bytes.push(length);
        bytes.extend(text.bytes().take(usize::from(length)));
    }
    let lines = label.lines.as_slice();
    let mut bytes = vec![u8::try_from(lines.len()).unwrap_or(0)];
    for line in lines {
        text(&mut bytes, line.text.as_str());
        bytes.push(u8::try_from(line.args.as_slice().len()).unwrap_or(0));
        for arg in line.args.as_slice() {
            text(&mut bytes, arg.as_str());
        }
    }
    match label.bar {
        Some(bar) => {
            bytes.push(1);
            bytes.extend_from_slice(&bar.to_be_bytes());
        }
        None => bytes.push(0),
    }
    bytes
}

/// [`write_label`] read back; `None` for bytes that are not of that form.
fn read_label(bytes: &[u8]) -> Option<Label> {
    fn text<const MAX: usize>(rest: &mut &[u8]) -> Option<BoundedText<MAX>> {
        let (&length, after) = rest.split_first()?;
        let (text, after) = after.split_at_checked(usize::from(length))?;
        *rest = after;
        BoundedText::new(std::str::from_utf8(text).ok()?)
    }
    let (&count, mut rest) = bytes.split_first()?;
    let mut lines = Vec::new();
    for _ in 0..count {
        let line = text(&mut rest)?;
        let (&values, after) = rest.split_first()?;
        rest = after;
        let args = (0..values)
            .map(|_| text(&mut rest))
            .collect::<Option<Vec<_>>>()?;
        lines.push(LabelLine {
            text: line,
            args: BoundedList::new(args)?,
        });
    }
    let bar = match rest.split_first()? {
        (0, _) => None,
        (_, bar) => Some(u16::from_be_bytes(*bar.first_chunk()?)),
    };
    Some(Label {
        lines: BoundedList::new(lines)?,
        bar,
        ..Label::default()
    })
}

/// The first compartment of `bytes` as its pack and its value, and what follows it.
fn next(bytes: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let (&named, rest) = bytes.split_first()?;
    let (name, rest) = rest.split_at_checked(usize::from(named))?;
    let (held, rest) = rest.split_first_chunk::<4>()?;
    let held = usize::try_from(u32::from_be_bytes(*held)).ok()?;
    let (value, rest) = rest.split_at_checked(held)?;
    Some((name, value, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(data: Option<&StackData>, pack: &str, value: &[u8]) -> StackData {
        StackData::with(data, pack, Some(value)).unwrap()
    }

    #[test]
    fn each_pack_has_its_own_and_their_order_changes_nothing() {
        let ab = set(Some(&set(None, "a", b"1")), "b", b"22");
        let ba = set(Some(&set(None, "b", b"22")), "a", b"1");
        assert_eq!(ab, ba);
        assert_eq!(ab.compartment("a"), Some(&b"1"[..]));
        assert_eq!(ab.compartment("b"), Some(&b"22"[..]));
        assert_eq!(ab.compartment("c"), None);
        // An empty value is a compartment still.
        assert_eq!(set(None, "a", b"").compartment("a"), Some(&b""[..]));
        let a = StackData::with(Some(&ab), "b", None).unwrap();
        assert_eq!(a, set(None, "a", b"1"));
        assert_ne!(a, set(None, "a", b"2"));
        assert_eq!(StackData::with(Some(&a), "a", None), None);
    }

    fn label(lines: &[&str], bar: Option<u16>) -> Label {
        let lines = lines.iter().map(|&line| LabelLine {
            text: BoundedText::new(line).unwrap(),
            args: BoundedList::new(vec![BoundedText::new("7").unwrap()]).unwrap(),
        });
        Label {
            lines: BoundedList::new(lines.collect()).unwrap(),
            bar,
            ..Label::default()
        }
    }

    #[test]
    fn what_each_pack_shows_is_put_together_and_is_no_data_of_theirs() {
        let first = write_label(&label(&["one", "two", "three"], None));
        let second = write_label(&label(&["four", "five"], Some(9)));
        let a = set(None, &label_name("a"), &first);
        let both = set(Some(&a), &label_name("b"), &second);
        assert_eq!(a.label(), Some(label(&["one", "two", "three"], None)));
        assert_eq!(
            both.label(),
            Some(label(&["one", "two", "three", "four"], Some(9)))
        );
        assert_eq!(both.compartment("a"), None);
        assert_ne!(a.mark(), 0);
        assert_eq!(set(None, "a", b"1").label(), None);
    }

    #[test]
    fn a_label_cut_short_shows_nothing() {
        let whole = write_label(&label(&["one"], Some(1)));
        for length in 0..whole.len() {
            assert_eq!(read_label(&whole[..length]), None, "{length}");
        }
        assert_eq!(read_label(&whole), Some(label(&["one"], Some(1))));
    }

    #[test]
    fn bytes_cut_short_are_read_as_nothing() {
        let whole = set(None, "ns", b"value");
        for length in 0..whole.bytes().len() {
            let cut = StackData::new(whole.bytes()[..length].to_vec());
            assert_eq!(cut.compartment("ns"), None, "{length}");
        }
    }
}
