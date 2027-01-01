//! How far a reader went in what a frame recorded. Several follow the same records, each called more than once while the
//! frame settles and writes more: each must see every record, and see it once.

/// The place of one reader.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) struct ReadSoFar(usize);

impl ReadSoFar {
    /// What came in `records` since the last call, which is read from now on.
    pub(super) fn rest_of<'a, T>(&mut self, records: &'a [T]) -> &'a [T] {
        let rest = records.get(self.0..).unwrap_or_default();
        self.0 = records.len();
        rest
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reader_sees_each_record_once() {
        let (mut one, mut other) = (ReadSoFar::default(), ReadSoFar::default());
        let mut records = vec!['a', 'b'];
        assert_eq!(one.rest_of(&records), ['a', 'b']);
        assert!(one.rest_of(&records).is_empty());
        // Between two readings of one, and before the first of the other.
        records.push('c');
        assert_eq!(one.rest_of(&records), ['c']);
        assert_eq!(other.rest_of(&records), ['a', 'b', 'c']);
        assert!(other.rest_of(&records).is_empty());
    }
}
