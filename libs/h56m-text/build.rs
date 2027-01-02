use std::io::Read;
use std::path::Path;
use std::{env, fs};

use tiktoken_rs::CoreBPE;

#[path = "src/table.rs"]
mod table;

const RANKS: u32 = 100_256;

fn packed<'a>(entries: impl ExactSizeIterator<Item = (&'a [u8], u32)>) -> Vec<u8> {
    let slots = (entries.len() * 5 / 4).next_power_of_two();
    let mut heads = vec![(0_u32, 0_u32); slots];
    let mut blob = Vec::new();
    for (key, value) in entries {
        assert!(key.len() < 256, "a key fits its length in one byte");
        let mut slot = table::hash(key) & (slots - 1);
        while heads[slot].0 != 0 {
            slot = (slot + 1) & (slots - 1);
        }
        let head = u32::try_from(blob.len() << 8 | key.len()).expect("an offset fits");
        heads[slot] = (head, value);
        blob.extend_from_slice(key);
    }
    assert!(blob.len() < 1 << 24, "an offset fits in three bytes");
    let slots = u32::try_from(slots).expect("the number of slots fits");
    let mut out = slots.to_le_bytes().to_vec();
    for (head, value) in heads {
        out.extend(head.to_le_bytes());
        out.extend(value.to_le_bytes());
    }
    out.extend(blob);
    out
}

fn tokens(bpe: &CoreBPE) -> Vec<Vec<u8>> {
    (0..RANKS)
        .map(|rank| bpe.decode_bytes(&[rank]).expect("every rank has a token"))
        .collect()
}

fn write(name: &str, entries: &[(&[u8], u32)]) {
    let bytes = packed(entries.iter().copied());
    let table = table::Table(Box::leak(bytes.clone().into_boxed_slice()));
    for (key, value) in entries {
        assert_eq!(table.get(key), Some(*value));
    }
    let out = env::var_os("OUT_DIR").expect("cargo sets OUT_DIR");
    fs::write(Path::new(&out).join(name), bytes).expect("OUT_DIR is writable");
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/table.rs");
    println!("cargo::rerun-if-changed=assets/words.txt.gz");
    let tokens = tokens(&tiktoken_rs::cl100k_base().expect("cl100k"));
    let ranks: Vec<(&[u8], u32)> = tokens.iter().map(Vec::as_slice).zip(0..).collect();
    write("ranks.bin", &ranks);
    let mut words = String::new();
    flate2::read::GzDecoder::new(&include_bytes!("assets/words.txt.gz")[..])
        .read_to_string(&mut words)
        .expect("the word list is there");
    let words: Vec<(&[u8], u32)> = words
        .lines()
        .filter(|word| !word.is_empty())
        .map(|word| (word.as_bytes(), 1))
        .collect();
    write("words.bin", &words);
}
