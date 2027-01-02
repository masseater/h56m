use std::collections::HashMap;
use std::f64::consts::{FRAC_1_SQRT_2, LOG2_E};

use crate::float::float;

const MANTISSA: u64 = (1 << 52) - 1;
const HALF: u64 = 1022 << 52;
const LN_2_HIGH: f64 = f64::from_bits(0x3fe6_2e42_fee0_0000);
const LN_2_LOW: f64 = f64::from_bits(0x3dea_39ef_3579_3c76);
const ODD: [f64; 4] = [
    f64::from_bits(0x3fe5_5555_5555_5593),
    f64::from_bits(0x3fd2_4924_9422_9359),
    f64::from_bits(0x3fc7_4664_96cb_03de),
    f64::from_bits(0x3fc2_f112_df3e_5244),
];
const EVEN: [f64; 3] = [
    f64::from_bits(0x3fd9_9999_9997_fa04),
    f64::from_bits(0x3fcc_71c5_1d8e_78af),
    f64::from_bits(0x3fc3_9a09_d078_c69f),
];

fn series(parts: &[f64], x: f64) -> f64 {
    parts.iter().rev().fold(0.0, |sum, part| part + x * sum)
}

fn natural(fraction: f64) -> f64 {
    let (fraction, twos) = if fraction < FRAC_1_SQRT_2 {
        (fraction * 2.0, -1.0)
    } else {
        (fraction, 0.0)
    };
    let over = fraction - 1.0;
    let ratio = over / (2.0 + over);
    let square = ratio * ratio;
    let fourth = square * square;
    let rest = square * series(&ODD, fourth) + fourth * series(&EVEN, fourth);
    let half = 0.5 * over * over;
    twos * LN_2_HIGH - ((half - (ratio * (half + rest) + twos * LN_2_LOW)) - over)
}

fn log2(share: f64) -> f64 {
    let [high, low, ..] = share.to_be_bytes();
    let exponent = i32::from(u16::from_be_bytes([high, low]) >> 4) - 1022;
    let mantissa = share.to_bits() & MANTISSA;
    if mantissa == 0 {
        return f64::from(exponent - 1);
    }
    natural(f64::from_bits(mantissa | HALF)) * LOG2_E + f64::from(exponent)
}

fn summed(shares: impl Iterator<Item = f64>) -> f64 {
    shares.fold(0.0, |entropy, share| entropy - share * log2(share))
}

#[must_use]
pub fn entropy(text: &[u8]) -> f64 {
    let mut counts = [0_u32; 256];
    for byte in text {
        counts[usize::from(*byte)] += 1;
    }
    let all = float(text.len() as u64);
    summed(
        counts
            .iter()
            .filter(|count| **count > 0)
            .map(|count| f64::from(*count) / all),
    )
}

#[must_use]
pub fn letter_entropy(text: &str) -> f64 {
    let mut narrow = [0_u32; 128];
    let mut wide = HashMap::new();
    let mut order = Vec::new();
    for letter in text.chars() {
        let count = narrow
            .get_mut(letter as usize)
            .unwrap_or_else(|| wide.entry(letter).or_insert(0));
        if *count == 0 {
            order.push(letter);
        }
        *count += 1;
    }
    let one = 1.0 / float(text.len() as u64);
    let counts = order
        .iter()
        .filter_map(|letter| narrow.get(*letter as usize).or_else(|| wide.get(letter)));
    summed(counts.map(|count| f64::from(*count) * one))
}

#[cfg(test)]
mod tests {
    use super::{entropy, letter_entropy, log2};

    #[test]
    fn a_logarithm_is_exact_for_a_power_of_two_and_close_for_the_rest() {
        for power in 0..40 {
            assert_eq!(log2(2_f64.powi(-power)), -f64::from(power));
        }
        for (count, all) in (1..60).flat_map(|all| (1..=all).map(move |count| (count, all))) {
            let share = f64::from(count) / f64::from(all);
            assert!((log2(share) - share.log2()).abs() < 1e-14, "{share}");
        }
    }

    #[test]
    fn entropy_counts_bytes_and_letter_entropy_counts_letters() {
        assert_eq!(entropy(b""), 0.0);
        assert_eq!(letter_entropy(""), 0.0);
        assert_eq!(entropy(b"abcd"), 2.0);
        assert_eq!(letter_entropy("abcd"), 2.0);
        assert_eq!(entropy("éé".as_bytes()), 1.0);
        assert_eq!(letter_entropy("éé"), 0.5);
    }
}
