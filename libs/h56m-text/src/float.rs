const HIGH: f64 = 4_294_967_296.0;

#[must_use]
pub fn float(number: u64) -> f64 {
    let low_half = |bits: u64| u32::try_from(bits & u64::from(u32::MAX)).map_or(0.0, f64::from);
    low_half(number >> 32) * HIGH + low_half(number)
}

#[cfg(test)]
mod tests {
    use super::float;
    use fastrand::Rng;

    #[test]
    fn a_float_is_the_closest_to_the_whole_number() {
        let mut random = Rng::with_seed(17);
        let edges = [0, 1, (1 << 53) - 1, (1 << 53) + 1, (1 << 53) + 3, u64::MAX];
        let numbers = (0..100_000).map(|_| random.u64(..) >> random.u32(..64));
        for number in edges.into_iter().chain(numbers.collect::<Vec<_>>()) {
            assert_eq!(Ok(float(number)), number.to_string().parse(), "{number}");
        }
    }
}
