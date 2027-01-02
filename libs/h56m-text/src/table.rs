const SLOT: usize = 8;

pub const EMPTY: u64 = 0xcbf2_9ce4_8422_2325;

pub struct Table(pub &'static [u8]);

pub const fn mixed(hash: u64, byte: u8) -> u64 {
    (hash ^ byte as u64).wrapping_mul(0x0100_0000_01b3)
}

pub const fn folded(hash: u64) -> usize {
    let [a, b, c, d, ..] = (hash ^ (hash >> 32)).to_le_bytes();
    u32::from_le_bytes([a, b, c, d]) as usize
}

pub fn hash(key: &[u8]) -> usize {
    folded(key.iter().copied().fold(EMPTY, mixed))
}

fn word(data: &[u8], at: usize) -> u32 {
    data[at..]
        .first_chunk()
        .map_or(0, |bytes| u32::from_le_bytes(*bytes))
}

impl Table {
    pub fn get(&self, key: &[u8]) -> Option<u32> {
        self.find(key, hash(key))
    }

    pub fn find(&self, key: &[u8], hash: usize) -> Option<u32> {
        let slots = word(self.0, 0) as usize;
        let (heads, blob) = self.0[4..].split_at(slots * SLOT);
        let mut slot = hash & (slots - 1);
        loop {
            let head = word(heads, slot * SLOT);
            if head == 0 {
                return None;
            }
            if (head & 255) as usize == key.len() && blob[(head >> 8) as usize..].starts_with(key) {
                return Some(word(heads, slot * SLOT + 4));
            }
            slot = (slot + 1) & (slots - 1);
        }
    }
}
