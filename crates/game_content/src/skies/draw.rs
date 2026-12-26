//! A draw that tells nothing of the secret it is made with.

/// Four random numbers for `what`, the same each time for the same `secret`. A keyed BLAKE3 hash:
/// whoever sees the draws, or what is made of them, learns neither the secret nor the draws to come,
/// where the mixing used for the land can be undone (ADR 0081).
#[must_use]
pub fn secret_draw(secret: &[u8; 32], what: [u64; 3]) -> [u64; 4] {
    let mut asked = [0; 24];
    for (bytes, number) in asked.as_chunks_mut::<8>().0.iter_mut().zip(what) {
        *bytes = number.to_le_bytes();
    }
    let drawn = blake3::keyed_hash(secret, &asked);
    let mut numbers = [0; 4];
    for (number, bytes) in numbers.iter_mut().zip(drawn.as_bytes().as_chunks::<8>().0) {
        *number = u64::from_le_bytes(*bytes);
    }
    numbers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_thing_asked_has_a_draw_of_its_own() {
        let draw = |secret: u8, what| secret_draw(&[secret; 32], what);
        let first = draw(1, [0, 0, 0]);
        assert_eq!(first, draw(1, [0, 0, 0]));
        let others = [
            draw(2, [0, 0, 0]),
            draw(1, [1, 0, 0]),
            draw(1, [0, 1, 0]),
            draw(1, [0, 0, 1]),
        ];
        for (at, other) in others.iter().enumerate() {
            assert_ne!(*other, first);
            assert!(!others[..at].contains(other));
        }
        assert_ne!(first[0], first[1]);
    }
}
