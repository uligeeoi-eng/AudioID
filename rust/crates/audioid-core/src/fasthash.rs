//! Cheap hashing for the matcher's vote maps (R1).
//!
//! std's `HashMap` hashes with SipHash, which is built against hash flooding; the keys here
//! are our own small integers, so a single multiply-xor-shift mix is enough and much cheaper.
//! The mix is spelled out (splitmix64 finalizer) because a plain multiplication would not
//! spread the slot number, which sits in the *high* bits of a vote key, into the low bits that
//! pick the bucket.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// A `HashMap` with the [`Mix64`] hasher. Iteration order is fixed for a given content, but
/// callers must not rely on it for results (ties are always broken explicitly).
pub(crate) type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<Mix64>>;

/// Hasher for integer keys: every write is folded into the state and mixed.
#[derive(Default)]
pub(crate) struct Mix64(u64);

/// splitmix64 finalizer.
fn mix(v: u64) -> u64 {
    let mut z = v;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Hasher for Mix64 {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }

    fn write_u16(&mut self, v: u16) {
        self.write_u64(u64::from(v));
    }

    fn write_u32(&mut self, v: u32) {
        self.write_u64(u64::from(v));
    }

    fn write_u64(&mut self, v: u64) {
        self.0 = mix(self.0 ^ v);
    }
}

/// Number of low bits that carry the offset.
const OFFSET_BITS: u32 = 48;
const OFFSET_MASK: u64 = (1 << OFFSET_BITS) - 1;

/// One `u64` per `(slot, offset)` vote: the slot in the upper 16 bits, the offset (signed) in
/// the lower 48. Two's complement keeps the offset's sign, so `offset - 1` / `+ 1` must be taken
/// as `vote_key(slot, offset ± 1)`, never as `key ± 1`: for `offset = -1` the addition would
/// carry into the slot bits.
pub(crate) fn vote_key(slot: u16, offset: i64) -> u64 {
    (u64::from(slot) << OFFSET_BITS) | (offset as u64 & OFFSET_MASK)
}

pub(crate) fn split_vote_key(k: u64) -> (u16, i64) {
    // Shift the 48-bit offset to the top and back to sign-extend it.
    let offset = ((k << (64 - OFFSET_BITS)) as i64) >> (64 - OFFSET_BITS);
    ((k >> OFFSET_BITS) as u16, offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::hash::BuildHasher;

    #[test]
    fn vote_key_round_trips() {
        for (s, o) in [(0u16, 0i64), (7, -5), (65_534, 1 << 40), (1, -(1 << 40))] {
            assert_eq!(split_vote_key(vote_key(s, o)), (s, o));
        }
    }

    #[test]
    fn slots_with_equal_offset_spread_over_buckets() {
        let h = BuildHasherDefault::<Mix64>::default();
        let low: HashSet<u64> = (0..1000u16)
            .map(|s| h.hash_one(vote_key(s, 5)) & 1023)
            .collect();
        assert!(low.len() > 500, "only {} distinct buckets", low.len());
    }

    #[test]
    fn neighbour_of_minus_one_stays_in_its_slot() {
        // Adding one to the key of offset -1 carries into the slot bits: the neighbour must be
        // built with `vote_key`.
        assert_ne!(vote_key(7, -1).wrapping_add(1), vote_key(7, 0));
        assert_eq!(split_vote_key(vote_key(7, -1 + 1)), (7, 0));
    }

    #[test]
    fn fast_map_behaves_like_a_map() {
        let mut m: FastMap<u64, u32> = FastMap::default();
        for i in 0..5000u16 {
            *m.entry(vote_key(i % 97, i64::from(i) - 2500)).or_insert(0) += 1;
        }
        assert_eq!(m.len(), 5000);
        assert_eq!(m.get(&vote_key(0, -2500)), Some(&1));
        let mut by_slot: FastMap<u16, u32> = FastMap::default();
        for i in 0..100u16 {
            by_slot.insert(i, u32::from(i));
        }
        assert_eq!(by_slot[&42], 42);
    }
}
