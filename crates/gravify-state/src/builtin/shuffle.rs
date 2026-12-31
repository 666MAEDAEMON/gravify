//! A shuffle in which every order is as likely as any other. The usual one brings late what was heard lately.

/// Mixes `list`. The same seed gives the same order.
pub fn shuffle<T>(list: &mut [T], mut seed: u64) {
    let mut next = move || {
        // SplitMix64, by Sebastiano Vigna, in the public domain.
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    for last in (1..list.len()).rev() {
        let count = last as u64 + 1;
        // Numbers at the end that would favour the first places are thrown again.
        let fair = u64::MAX - u64::MAX % count;
        let pick = std::iter::repeat_with(&mut next).find(|n| *n < fair).unwrap_or(0) % count;
        list.swap(last, pick as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::shuffle;
    use std::collections::HashMap;

    #[test]
    fn every_order_comes_as_often_as_the_others() {
        let mut seen = HashMap::<[u8; 4], u32>::new();
        let rounds = 24_000;
        for seed in 0..rounds {
            let mut list = [0, 1, 2, 3];
            shuffle(&mut list, seed);
            *seen.entry(list).or_default() += 1;
        }
        assert_eq!(seen.len(), 24);
        // A thousand each. Five standard deviations are about 155.
        assert!(seen.values().all(|n| (845..1155).contains(n)), "{seen:?}");
    }

    #[test]
    fn nothing_is_lost_and_short_lists_are_no_trouble() {
        for n in [0, 1, 2, 5_000] {
            let mut list: Vec<u32> = (0..n).collect();
            shuffle(&mut list, 7);
            list.sort();
            assert!(list.into_iter().eq(0..n));
        }
    }
}
