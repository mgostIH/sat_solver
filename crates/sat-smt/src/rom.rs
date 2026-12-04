//! Immutable byte-backed tables (`RomTable`) for first-class read-only memory.

use crate::bv::{BvVal, mask64};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Byte order of a multi-byte table read.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Endian {
    Little,
    Big,
}

/// Identifies a table registered with [`crate::Terms::add_rom`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RomId(pub(crate) u32);

impl RomId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Bytes `bytes[k]` live at address `base + k`.
///
/// A `size`-byte read at address `a` (an `addr_width`-bit value) reads the bytes at
/// `(a + k) mod 2^addr_width` for `k < size`; each byte outside `[base, base + len)`
/// reads as zero. Reads are therefore total and split exactly into byte reads. Use
/// [`crate::Terms::rom_in_bounds`] to state the in-bounds precondition explicitly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RomTable {
    pub base: u64,
    pub bytes: Arc<[u8]>,
}

impl RomTable {
    pub fn new(base: u64, bytes: impl Into<Arc<[u8]>>) -> RomTable {
        RomTable { base, bytes: bytes.into() }
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The byte at `address`, zero outside the table.
    pub fn byte(&self, address: u64) -> u8 {
        address
            .checked_sub(self.base)
            .and_then(|offset| usize::try_from(offset).ok())
            .and_then(|offset| self.bytes.get(offset).copied())
            .unwrap_or(0)
    }

    /// Whether all `size` bytes at `address` lie inside the table without wrapping
    /// around the 64-bit address space (a table may extend past `u64::MAX`, whose bytes
    /// no read reaches).
    pub fn contains(&self, address: u64, size: u32) -> bool {
        address.checked_add(u64::from(size).saturating_sub(1)).is_some()
            && address
                .checked_sub(self.base)
                .and_then(|offset| offset.checked_add(u64::from(size)))
                .is_some_and(|end| end <= self.bytes.len() as u64)
    }

    /// The `addr_width`-bit addresses at which a `size`-byte read covers a table byte,
    /// in increasing order; every other address reads zero. `None` when there are more
    /// than `limit`.
    pub fn touching(&self, size: u32, addr_width: u32, limit: u64) -> Option<Vec<u64>> {
        let mask = mask64(addr_width);
        let mut out = BTreeSet::new();
        for offset in 0..self.bytes.len() as u64 {
            // Table bytes past the end of the address space are never read.
            let Some(at) = self.base.checked_add(offset).filter(|&at| at <= mask) else { break };
            out.extend((0..u64::from(size)).map(|k| at.wrapping_sub(k) & mask));
            if out.len() as u64 > limit {
                return None;
            }
        }
        Some(out.into_iter().collect())
    }

    /// A read of at most 8 bytes, following the type-level read semantics.
    pub fn read_u64(&self, address: u64, size: u32, endian: Endian, addr_width: u32) -> u64 {
        debug_assert!((1..=8).contains(&size));
        let mask = mask64(addr_width);
        let mut value = 0u64;
        for k in 0..size {
            let byte = u64::from(self.byte(address.wrapping_add(u64::from(k)) & mask));
            let shift = match endian {
                Endian::Little => 8 * k,
                Endian::Big => 8 * (size - 1 - k),
            };
            value |= byte << shift;
        }
        value
    }

    /// A read of any size as an `8 * size`-bit value.
    pub fn read(&self, address: u64, size: u32, endian: Endian, addr_width: u32) -> BvVal {
        let mask = mask64(addr_width);
        let mut bytes: Vec<u8> = (0..size).map(|k| self.byte(address.wrapping_add(u64::from(k)) & mask)).collect();
        if endian == Endian::Big {
            bytes.reverse();
        }
        BvVal::from_le_bytes(&bytes, 8 * size)
    }
}
