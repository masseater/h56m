const SLOT: usize = 8;

pub struct Table(pub &'static [u8]);

pub fn hash(key: &[u8]) -> usize {
    let mixed = key.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    (mixed ^ (mixed >> 32)) as usize
}

fn word(data: &[u8], at: usize) -> u32 {
    data[at..]
        .first_chunk()
        .map_or(0, |bytes| u32::from_le_bytes(*bytes))
}

impl Table {
    pub fn get(&self, key: &[u8]) -> Option<u32> {
        let slots = word(self.0, 0) as usize;
        let (heads, blob) = self.0[4..].split_at(slots * SLOT);
        let mut slot = hash(key) & (slots - 1);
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
