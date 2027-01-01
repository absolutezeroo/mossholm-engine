//! Integer sine and cosine of a `u16` yaw, in Q16 (65 536 = 1.0). No `f32::sin` (ADR 0007).
//!
//! The table is computed at compile time by a `const fn` (Taylor series in `f64`). Floating
//! point in `const` evaluation is done by the compiler with a software implementation, so the
//! table is the same on every platform; at run time only integer lookups happen.

/// Q16 fixed-point one (factors and directions are multiplied by this).
pub(crate) const Q16_ONE: i32 = 1 << 16;

/// Table resolution: 4096 steps per turn, so `yaw >> 4` indexes it (0.088° per step).
const STEPS_PER_QUARTER: usize = 1024;

/// `sin` on the first quarter turn, `QUARTER_SINE[i] = round(sin(i / 1024 · π/2) · 65536)`,
/// endpoints included (1025 entries).
static QUARTER_SINE: [i32; STEPS_PER_QUARTER + 1] = quarter_sine_table();

const fn quarter_sine_table() -> [i32; STEPS_PER_QUARTER + 1] {
    let mut table = [0; STEPS_PER_QUARTER + 1];
    let mut i = 0;
    while i <= STEPS_PER_QUARTER {
        let x = (i as f64) / (STEPS_PER_QUARTER as f64) * core::f64::consts::FRAC_PI_2;
        // Taylor series: x - x³/3! + x⁵/5! - ... ; 12 terms are exact to ~1e-20 on [0, π/2].
        let mut term = x;
        let mut sum = 0.0;
        let mut n = 1.0;
        let mut k = 0;
        while k < 12 {
            sum += term;
            term = -term * x * x / ((n + 1.0) * (n + 2.0));
            n += 2.0;
            k += 1;
        }
        // Non-negative value: adding 0.5 then truncating rounds to nearest.
        table[i] = (sum * Q16_ONE as f64 + 0.5) as i32;
        i += 1;
    }
    table
}

/// `sin(yaw)` in Q16, with `yaw` in 1/65536 of a turn.
pub fn sin_q16(yaw: u16) -> i32 {
    let step = usize::from(yaw >> 4); // 0..4096
    let quadrant = step / STEPS_PER_QUARTER; // 0..4
    let i = step % STEPS_PER_QUARTER; // 0..1024: both indexes below are always in bounds
    match quadrant {
        0 => QUARTER_SINE[i],
        1 => QUARTER_SINE[STEPS_PER_QUARTER - i],
        2 => -QUARTER_SINE[i],
        _ => -QUARTER_SINE[STEPS_PER_QUARTER - i],
    }
}

/// `cos(yaw)` in Q16: `sin` a quarter turn later.
pub fn cos_q16(yaw: u16) -> i32 {
    sin_q16(yaw.wrapping_add(1 << 14))
}

/// Which way a body looks, one block being `Q16_ONE`: `yaw` and `pitch` as in `MoveInput`, `astray` angles added to them, in
/// 1/65536 of a turn.
pub(crate) fn looking(yaw: u16, pitch: i8, astray: (i32, i32)) -> [i64; 3] {
    let turned = |angle: i32| u16::try_from(angle.rem_euclid(65_536)).unwrap_or(0);
    // A quarter of a turn is 16,384, and -128 counts as -127 (`MoveInput::pitch`).
    let up = turned(i32::from(pitch.max(-127)) * 16_384 / 127 + astray.1);
    let yaw = turned(i32::from(yaw) + astray.0);
    let (level, one) = (i64::from(cos_q16(up)), i64::from(Q16_ONE));
    [
        -level * i64::from(sin_q16(yaw)) / one,
        i64::from(sin_q16(up)),
        -level * i64::from(cos_q16(yaw)) / one,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "f64::sin is only the reference the table is checked against, never simulated"
    )]
    fn table_matches_f64_sin_within_one_lsb() {
        for step in 0..4096u16 {
            let yaw = step << 4;
            let angle = f64::from(step) / 4096.0 * core::f64::consts::TAU;
            let expected_sin = angle.sin() * 65536.0;
            let expected_cos = angle.cos() * 65536.0;
            assert!(
                (f64::from(sin_q16(yaw)) - expected_sin).abs() <= 1.0,
                "sin step {step}"
            );
            assert!(
                (f64::from(cos_q16(yaw)) - expected_cos).abs() <= 1.0,
                "cos step {step}"
            );
        }
    }

    #[test]
    fn cardinal_values_are_exact() {
        assert_eq!((sin_q16(0), cos_q16(0)), (0, Q16_ONE));
        assert_eq!((sin_q16(0x4000), cos_q16(0x4000)), (Q16_ONE, 0));
        assert_eq!((sin_q16(0x8000), cos_q16(0x8000)), (0, -Q16_ONE));
        assert_eq!((sin_q16(0xC000), cos_q16(0xC000)), (-Q16_ONE, 0));
        // The low 4 bits are below the table resolution.
        assert_eq!(sin_q16(0xFFFF), sin_q16(0xFFF0));
    }
}
