use std::borrow::Cow;

use rayon::prelude::*;

const REPLACEMENT: u32 = 0x00bd_bfef;
const BLOCK: usize = 64;
const PART: usize = 1 << 16;
const AROUND: usize = 3;

type Window = [u8; AROUND + BLOCK + AROUND];

const fn continues(byte: u8) -> bool {
    byte & 0xc0 == 0x80
}

fn may_follow(lead: u8, second: u8) -> bool {
    let is_lead = (0xc2..=0xf4).contains(&lead);
    let is_early = lead == 0xe0 && second < 0xa0 || lead == 0xf0 && second < 0x90;
    let is_late = lead == 0xed && second >= 0xa0 || lead == 0xf4 && second >= 0x90;
    is_lead && continues(second) && !is_early && !is_late
}

fn window(bytes: &[u8], at: usize) -> Window {
    let mut window = [0; AROUND + BLOCK + AROUND];
    let from = at.saturating_sub(AROUND);
    let to = bytes.len().min(at + BLOCK + AROUND);
    window[AROUND + from - at..][..to - from].copy_from_slice(&bytes[from..to]);
    window
}

fn widths(window: &Window) -> [u8; BLOCK] {
    const LEADS: usize = AROUND + BLOCK;
    let [mut second, mut third, mut fourth, mut whole] = [[0; LEADS]; 4];
    for at in 0..LEADS {
        let lead = window[at];
        let two = may_follow(lead, window[at + 1]);
        let three = two && lead >= 0xe0 && continues(window[at + 2]);
        let four = three && lead >= 0xf0 && continues(window[at + 3]);
        second[at] = u8::from(two);
        third[at] = u8::from(three);
        fourth[at] = u8::from(four);
        whole[at] = u8::from(two && lead < 0xe0 || three && lead < 0xf0 || four);
    }
    std::array::from_fn(|at| {
        let at = at + AROUND;
        let kept = u8::from(window[at].is_ascii())
            | whole[at]
            | second[at - 1] & whole[at - 1]
            | third[at - 2] & whole[at - 2]
            | fourth[at - 3] & whole[at - 3];
        let is_dropped = second[at - 1] | third[at - 2] | fourth[at - 3];
        kept | (3 * ((kept | is_dropped) ^ 1))
    })
}

fn push_replaced(bytes: &[u8], widths: &[u8; BLOCK], out: &mut Vec<u8>) {
    let mut letters = [0; BLOCK];
    for ((letter, byte), width) in letters.iter_mut().zip(bytes).zip(widths) {
        let is_replaced = u32::from(width >> 1).wrapping_neg();
        *letter = u32::from(*byte) & !is_replaced | REPLACEMENT & is_replaced;
    }
    let mut block = [0; 1 << u8::BITS];
    let mut end = 0_u8;
    for (letter, width) in letters[..bytes.len()].iter().zip(widths) {
        if let Some(place) = block[usize::from(end)..].first_chunk_mut() {
            *place = letter.to_le_bytes();
        }
        end = end.wrapping_add(*width);
    }
    out.extend_from_slice(&block[..usize::from(end)]);
}

pub fn decoded(bytes: &[u8]) -> Cow<'_, [u8]> {
    let Err(error) = std::str::from_utf8(bytes) else {
        return Cow::Borrowed(bytes);
    };
    let valid = error.valid_up_to() / PART * PART;
    let replaced = |part: usize| {
        let from = valid + part * PART;
        let to = bytes.len().min(from + PART);
        let mut out = Vec::with_capacity(2 * (to - from));
        for at in (from..to).step_by(BLOCK) {
            let block = &bytes[at..to.min(at + BLOCK)];
            let widths = widths(&window(bytes, at));
            if widths == [1; BLOCK] {
                out.extend_from_slice(block);
            } else {
                push_replaced(block, &widths, &mut out);
            }
        }
        out
    };
    let parts = (0..(bytes.len() - valid).div_ceil(PART)).into_par_iter();
    let mut parts: Vec<Vec<u8>> = parts.map(replaced).collect();
    if valid > 0 {
        parts.insert(0, bytes[..valid].to_vec());
    }
    Cow::Owned(parts.concat())
}

#[cfg(test)]
mod tests {
    use super::decoded;
    use fastrand::Rng;

    #[test]
    fn replaces_what_the_standard_library_replaces() {
        const PARTS: [&[u8]; 12] = [
            b"a",
            b"\n",
            "é".as_bytes(),
            "日".as_bytes(),
            "\u{1f600}".as_bytes(),
            b"\xc3",
            b"\xe0\x80",
            b"\xed\xa0\x80",
            b"\xf0\x9f\x98",
            b"\xf4\x90",
            b"\x80",
            b"\xff",
        ];
        let mut random = Rng::with_seed(13);
        for _ in 0..5_000 {
            let bytes: Vec<u8> = (0..random.usize(..150))
                .flat_map(|_| random.choice(PARTS).unwrap().iter().copied())
                .collect();
            let expected = String::from_utf8_lossy(&bytes);
            assert_eq!(&*decoded(&bytes), expected.as_bytes(), "{bytes:?}");
        }
        for _ in 0..200 {
            let bytes: Vec<u8> = (0..random.usize(..500))
                .map(|_| random.usize(..256) as u8)
                .collect();
            let expected = String::from_utf8_lossy(&bytes);
            assert_eq!(&*decoded(&bytes), expected.as_bytes(), "{bytes:?}");
        }
    }
}
