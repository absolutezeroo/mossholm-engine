//! What mods keep on a stack (`docs/specs/mod-data.md`): one compartment for each pack, all of
//! them in one value of bytes, the form saved (`item.data`). Equal compartments write equal bytes,
//! which is what tells two stacks apart.
//!
//! The form: each compartment in the order of its pack's name, as the name's length (one byte), the
//! name, the value's length (four bytes, big end first) and the value.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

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

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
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

    #[test]
    fn bytes_cut_short_are_read_as_nothing() {
        let whole = set(None, "ns", b"value");
        for length in 0..whole.bytes().len() {
            let cut = StackData::new(whole.bytes()[..length].to_vec());
            assert_eq!(cut.compartment("ns"), None, "{length}");
        }
    }
}
