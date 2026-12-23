//! Bit-level writer/reader plumbing for the entropy stage.
//!
//! ## Source and posture
//!
//! `docs/audio/wma/wma-bitstream-from-patents.md` §6 establishes that
//! the WMA Standard payload is a stream of variable-length
//! (Huffman/VLC) codewords — run-level `(R, L)` codes, escape
//! literals, matrix-delta codes — and §8 draws the MUX/DEMUX that
//! packs and unpacks them. Reading and writing prefix codes requires a
//! bit-granular cursor over a byte buffer; that machinery is
//! format-neutral **\[DSP\]**-tier plumbing (no WMA-specific fact lives
//! in it), and this module provides it so the entropy stages have a
//! carrier to run on.
//!
//! **The bit order is staged, not a convention.** The frame-layout
//! trace (`docs/audio/wma/frame-bit-layout.md`, "Bit-reader
//! primitive") pins the vendor decoder's get-bits mechanism: an
//! accumulator filled a byte at a time by left shifts, fields
//! extracted as `out = (acc >> shift) & MASK[n]` with the mask LUT
//! staged as `wma-bitreader-mask-lut`
//! ([`crate::wire_tables::BITREADER_MASK_LUT`]) — "all fields are
//! read most-significant-bit-first." The **MSB-first** order this
//! module realises (first bit written occupies the highest bit of
//! byte 0) is therefore the staged wire fact, no longer the
//! swap-point realization detail it was documented as before the
//! trace landed. A cross-check test ties [`BitReader::read_bits`] to
//! the staged mask law (`read_bits(n)` never exceeds `MASK[n]`, and
//! reading `n` of a written `value` returns `value & MASK[n]`).
//!
//! **What stays `[GAP]`:** the superframe byte layout beyond the
//! staged field order, and any container-side padding/alignment rules
//! (the packet end is byte-padded by the container; that boundary is
//! the container's, not this cursor's).
//!
//! ## Scope
//!
//! * [`BitWriter`] — append bits / n-bit fields to a growing byte
//!   buffer, MSB-first.
//! * [`BitReader`] — the exact inverse cursor over a byte slice, with
//!   an optional bit-precise stream length.
//!
//! Write→read round trips are pinned bit-for-bit by tests.

/// Append-only MSB-first bit sink over a growing byte buffer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BitWriter {
    bytes: Vec<u8>,
    /// Bits already used in the final byte (`0..8`; `0` means the
    /// buffer is byte-aligned).
    used: u8,
}

/// Minimal bit destination shared by real emission ([`BitWriter`]) and
/// dry-run size probes (a counter that only accumulates lengths).
pub trait BitSink {
    /// Whether this sink only measures how many bits are written
    /// (payload values are irrelevant, so emitters may take a
    /// length-only fast path).
    const COUNTS_ONLY: bool = false;
    /// Append one bit.
    fn write_bit(&mut self, bit: bool);
    /// Append the low `n` bits of `value`, most-significant first.
    fn write_bits(&mut self, value: u64, n: u8);
    /// Record a run of `bits` already-counted bits (used only by
    /// count-only sinks, where [`Self::COUNTS_ONLY`] is set).
    #[inline]
    fn add_counted_bits(&mut self, bits: u64) {
        let _ = bits;
    }
    /// Bit budget at which a count-only sink may stop early
    /// (`u64::MAX` = unlimited).
    #[inline]
    fn early_limit(&self) -> u64 {
        u64::MAX
    }
    /// Bits counted so far by a count-only sink.
    #[inline]
    fn counted_so_far(&self) -> u64 {
        0
    }
    /// Whether a count-only sink has already exceeded its budget.
    #[inline]
    fn over_budget(&self) -> bool {
        false
    }
}

impl BitSink for BitWriter {
    #[inline]
    fn write_bit(&mut self, bit: bool) {
        BitWriter::write_bit(self, bit);
    }

    #[inline]
    fn write_bits(&mut self, value: u64, n: u8) {
        BitWriter::write_bits(self, value, n);
    }
}

impl BitWriter {
    /// Fresh, empty writer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Total bits written so far.
    pub fn bit_len(&self) -> usize {
        if self.used == 0 {
            self.bytes.len() * 8
        } else {
            (self.bytes.len() - 1) * 8 + self.used as usize
        }
    }

    /// Whether nothing has been written.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Append a single bit.
    #[inline]
    pub fn write_bit(&mut self, bit: bool) {
        if self.used == 0 {
            self.bytes.push(if bit { 0x80 } else { 0x00 });
            self.used = 1;
        } else {
            if bit {
                let last = self.bytes.len() - 1;
                self.bytes[last] |= 1 << (7 - self.used);
            }
            self.used = (self.used + 1) & 7;
        }
    }

    /// Append the low `n` bits of `value`, most-significant first.
    ///
    /// # Panics
    ///
    /// Panics if `n > 64`.
    #[inline]
    pub fn write_bits(&mut self, value: u64, n: u8) {
        assert!(
            n <= 64,
            "oxideav-wma::bitio::BitWriter::write_bits: n must be <= 64, got {n}",
        );
        if n == 0 {
            return;
        }
        let n_usize = n as usize;
        let v = if n == 64 {
            value
        } else {
            value & ((1u64 << n) - 1)
        };
        if self.used != 0 {
            let used = self.used as usize;
            let free = 8 - used;
            let take = n_usize.min(free);
            let chunk = ((v >> (n_usize - take)) as u8) & ((1u8 << take) - 1);
            let last = self.bytes.len() - 1;
            self.bytes[last] |= chunk << (free - take);
            let rem = n_usize - take;
            if rem == 0 {
                if take == free {
                    self.used = 0;
                } else {
                    self.used += take as u8;
                }
                return;
            }
            self.used = 0;
            let low = v & ((1u64 << rem) - 1);
            let aligned = low << (64 - rem);
            let nb = (rem + 7) >> 3;
            self.bytes.extend_from_slice(&aligned.to_be_bytes()[..nb]);
            self.used = (rem & 7) as u8;
            return;
        }
        let aligned = if n == 64 { v } else { v << (64 - n_usize) };
        let nb = (n_usize + 7) >> 3;
        self.bytes.extend_from_slice(&aligned.to_be_bytes()[..nb]);
        self.used = (n_usize & 7) as u8;
    }

    /// Pad with zero bits to the next byte boundary (no-op when
    /// already aligned).
    pub fn align_to_byte(&mut self) {
        self.used = 0;
    }

    /// Finish, returning the byte buffer. A trailing partial byte is
    /// zero-padded (the padding is *not* part of [`BitWriter::bit_len`]).
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    /// Borrow the bytes written so far without finishing. A trailing
    /// partial byte is included, zero-padded exactly as
    /// [`BitWriter::into_bytes`] would emit it — pair with
    /// [`BitWriter::bit_len`] to read the live buffer through
    /// [`BitReader::with_bit_len`] while continuing to append later
    /// (the incremental-decode path).
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Snapshot enough state to undo subsequent writes
    /// ([`Self::rollback`]): buffer length, partial-byte fill and the
    /// partial byte's current value.
    #[inline]
    pub(crate) fn checkpoint(&self) -> (usize, u8, u8) {
        (
            self.bytes.len(),
            self.used,
            self.bytes.last().copied().unwrap_or(0),
        )
    }

    /// Restore a snapshot previously returned by [`Self::checkpoint`].
    #[inline]
    pub(crate) fn rollback(&mut self, checkpoint: (usize, u8, u8)) {
        let (len, used, last) = checkpoint;
        self.bytes.truncate(len);
        if len > 0 {
            self.bytes[len - 1] = last;
        }
        self.used = used;
    }
}

/// The reader ran past the end of the bit stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BitstreamEnd {
    /// Bits the failed request asked for.
    pub requested: usize,
    /// Bits that were actually left.
    pub remaining: usize,
}

impl core::fmt::Display for BitstreamEnd {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "oxideav-wma::bitio: bit stream exhausted ({} bits requested, {} remaining)",
            self.requested, self.remaining
        )
    }
}

impl std::error::Error for BitstreamEnd {}

/// MSB-first bit cursor over a byte slice — the exact inverse of
/// [`BitWriter`].
#[derive(Debug, Clone)]
pub struct BitReader<'a> {
    bytes: &'a [u8],
    /// Cursor position, in bits from the start of `bytes`.
    pos: usize,
    /// Total readable bits (allows a bit-precise stream length below
    /// the byte-padded buffer size).
    len_bits: usize,
}

impl<'a> BitReader<'a> {
    /// Reader over the whole byte slice (`bytes.len() * 8` bits).
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            len_bits: bytes.len() * 8,
        }
    }

    /// Reader over the first `len_bits` bits of the slice — the shape
    /// a [`BitWriter::bit_len`]-aware caller uses to exclude the final
    /// byte's zero padding.
    ///
    /// # Panics
    ///
    /// Panics if `len_bits > bytes.len() * 8`.
    pub fn with_bit_len(bytes: &'a [u8], len_bits: usize) -> Self {
        assert!(
            len_bits <= bytes.len() * 8,
            "oxideav-wma::bitio::BitReader::with_bit_len: len_bits {len_bits} exceeds buffer capacity {}",
            bytes.len() * 8,
        );
        Self {
            bytes,
            pos: 0,
            len_bits,
        }
    }

    /// Reader over the first `len_bits` bits of `bytes`, positioned at
    /// `pos` (clamped to the stream length) — the direct-seek counterpart
    /// of [`BitReader::with_bit_len`].
    ///
    /// # Panics
    ///
    /// Panics if `len_bits > bytes.len() * 8`.
    pub fn with_bit_len_at(bytes: &'a [u8], len_bits: usize, pos: usize) -> Self {
        let mut r = Self::with_bit_len(bytes, len_bits);
        r.pos = pos.min(len_bits);
        r
    }

    /// Bits not yet consumed.
    #[inline]
    pub fn remaining_bits(&self) -> usize {
        self.len_bits - self.pos
    }

    /// Cursor position in bits from the stream start.
    #[inline]
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Advance the cursor by `n` bits without reading them.
    ///
    /// # Errors
    ///
    /// [`BitstreamEnd`] when fewer than `n` bits remain (cursor
    /// untouched).
    #[inline]
    pub fn advance(&mut self, n: usize) -> Result<(), BitstreamEnd> {
        let remaining = self.remaining_bits();
        if n > remaining {
            return Err(BitstreamEnd {
                requested: n,
                remaining,
            });
        }
        self.pos += n;
        Ok(())
    }

    /// Read one bit.
    #[inline]
    pub fn read_bit(&mut self) -> Result<bool, BitstreamEnd> {
        if self.pos >= self.len_bits {
            return Err(BitstreamEnd {
                requested: 1,
                remaining: 0,
            });
        }
        let byte = self.bytes[self.pos >> 3];
        let bit = (byte >> (7 - (self.pos & 7))) & 1 == 1;
        self.pos += 1;
        Ok(bit)
    }

    #[inline]
    fn extract(&self, pos: usize, n: u8) -> u64 {
        let mut idx = pos >> 3;
        let mut off = (pos & 7) as u32;
        let mut left = n as u32;
        let mut out = 0u64;
        if off + left <= 64 && idx + 8 <= self.bytes.len() {
            let bytes = &self.bytes[idx..idx + 8];
            let word = u64::from_be_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6],
                bytes[7],
            ]);
            return (word << off) >> (64 - left);
        }
        while left > 0 {
            let avail = 8 - off;
            let take = left.min(avail);
            let byte = u32::from(self.bytes[idx]);
            let chunk = (byte >> (avail - take)) & ((1u32 << take) - 1);
            out = (out << take) | u64::from(chunk);
            left -= take;
            idx += 1;
            off = 0;
        }
        out
    }

    /// Read `n` bits as the low bits of a `u64`, most-significant
    /// first — the exact inverse of [`BitWriter::write_bits`].
    ///
    /// On failure the cursor is left where it was (no partial
    /// consumption).
    ///
    /// # Panics
    ///
    /// Panics if `n > 64`.
    #[inline]
    pub fn read_bits(&mut self, n: u8) -> Result<u64, BitstreamEnd> {
        assert!(
            n <= 64,
            "oxideav-wma::bitio::BitReader::read_bits: n must be <= 64, got {n}",
        );
        let want = n as usize;
        let remaining = self.remaining_bits();
        if want > remaining {
            return Err(BitstreamEnd {
                requested: want,
                remaining,
            });
        }
        if want == 0 {
            return Ok(0);
        }
        let value = self.extract(self.pos, n);
        self.pos += want;
        Ok(value)
    }

    /// Peek at the next `n` bits without advancing the cursor.
    ///
    /// # Panics
    ///
    /// Panics if `n > 64`.
    #[inline]
    pub fn peek_bits(&self, n: u8) -> Result<u64, BitstreamEnd> {
        assert!(
            n <= 64,
            "oxideav-wma::bitio::BitReader::peek_bits: n must be <= 64, got {n}",
        );
        let want = n as usize;
        let remaining = self.remaining_bits();
        if want > remaining {
            return Err(BitstreamEnd {
                requested: want,
                remaining,
            });
        }
        if want == 0 {
            return Ok(0);
        }
        Ok(self.extract(self.pos, n))
    }

    /// Skip to the next byte boundary (no-op when already aligned or
    /// when doing so would pass the stream end, in which case the
    /// cursor moves to the stream end).
    pub fn align_to_byte(&mut self) {
        let rem = self.pos % 8;
        if rem != 0 {
            self.pos = (self.pos + 8 - rem).min(self.len_bits);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---------- writer ----------

    #[test]
    fn fresh_writer_is_empty() {
        let w = BitWriter::new();
        assert!(w.is_empty());
        assert_eq!(w.bit_len(), 0);
        assert!(w.into_bytes().is_empty());
    }

    #[test]
    fn write_bit_fills_msb_first() {
        let mut w = BitWriter::new();
        w.write_bit(true);
        w.write_bit(false);
        w.write_bit(true);
        assert_eq!(w.bit_len(), 3);
        // 101 in the top three bits: 1010_0000.
        assert_eq!(w.into_bytes(), vec![0b1010_0000]);
    }

    #[test]
    fn write_bits_emits_most_significant_first() {
        let mut w = BitWriter::new();
        w.write_bits(0b1011, 4);
        w.write_bits(0b0110, 4);
        assert_eq!(w.bit_len(), 8);
        assert_eq!(w.into_bytes(), vec![0b1011_0110]);
    }

    #[test]
    fn write_bits_zero_width_is_noop() {
        let mut w = BitWriter::new();
        w.write_bits(0xFFFF, 0);
        assert!(w.is_empty());
    }

    #[test]
    fn write_bits_crosses_byte_boundaries() {
        let mut w = BitWriter::new();
        w.write_bits(0xABCD, 16);
        w.write_bits(0b101, 3);
        assert_eq!(w.bit_len(), 19);
        assert_eq!(w.into_bytes(), vec![0xAB, 0xCD, 0b1010_0000]);
    }

    #[test]
    fn write_bits_full_u64_width() {
        let mut w = BitWriter::new();
        w.write_bits(u64::MAX, 64);
        assert_eq!(w.bit_len(), 64);
        assert_eq!(w.into_bytes(), vec![0xFF; 8]);
    }

    #[test]
    #[should_panic(expected = "n must be <= 64")]
    fn write_bits_rejects_overwide_field() {
        let mut w = BitWriter::new();
        w.write_bits(0, 65);
    }

    #[test]
    fn align_to_byte_pads_with_zeros() {
        let mut w = BitWriter::new();
        w.write_bits(0b11, 2);
        w.align_to_byte();
        w.write_bits(0xFF, 8);
        assert_eq!(w.bit_len(), 16);
        assert_eq!(w.into_bytes(), vec![0b1100_0000, 0xFF]);
    }

    // ---------- reader ----------

    #[test]
    fn read_bit_consumes_msb_first() {
        let bytes = [0b1010_0000];
        let mut r = BitReader::new(&bytes);
        assert!(r.read_bit().unwrap());
        assert!(!r.read_bit().unwrap());
        assert!(r.read_bit().unwrap());
        assert_eq!(r.position(), 3);
        assert_eq!(r.remaining_bits(), 5);
    }

    #[test]
    fn read_bits_matches_write_bits() {
        let bytes = [0xAB, 0xCD];
        let mut r = BitReader::new(&bytes);
        assert_eq!(r.read_bits(4).unwrap(), 0xA);
        assert_eq!(r.read_bits(8).unwrap(), 0xBC);
        assert_eq!(r.read_bits(4).unwrap(), 0xD);
        assert_eq!(r.remaining_bits(), 0);
    }

    #[test]
    fn read_bits_zero_width_reads_nothing() {
        let bytes = [0xFF];
        let mut r = BitReader::new(&bytes);
        assert_eq!(r.read_bits(0).unwrap(), 0);
        assert_eq!(r.position(), 0);
    }

    #[test]
    fn read_past_end_fails_without_consuming() {
        let bytes = [0xFF];
        let mut r = BitReader::new(&bytes);
        let _ = r.read_bits(6).unwrap();
        let err = r.read_bits(3).unwrap_err();
        assert_eq!(
            err,
            BitstreamEnd {
                requested: 3,
                remaining: 2,
            }
        );
        // Cursor untouched by the failed read.
        assert_eq!(r.position(), 6);
        assert_eq!(r.read_bits(2).unwrap(), 0b11);
    }

    #[test]
    fn with_bit_len_excludes_padding() {
        let bytes = [0b1110_0000];
        let mut r = BitReader::with_bit_len(&bytes, 3);
        assert_eq!(r.read_bits(3).unwrap(), 0b111);
        assert_eq!(
            r.read_bit().unwrap_err(),
            BitstreamEnd {
                requested: 1,
                remaining: 0,
            }
        );
    }

    #[test]
    #[should_panic(expected = "exceeds buffer capacity")]
    fn with_bit_len_rejects_overlong_claim() {
        let bytes = [0u8];
        let _ = BitReader::with_bit_len(&bytes, 9);
    }

    #[test]
    fn reader_align_to_byte_skips_to_boundary() {
        let bytes = [0b1010_1010, 0xFF];
        let mut r = BitReader::new(&bytes);
        let _ = r.read_bits(3).unwrap();
        r.align_to_byte();
        assert_eq!(r.position(), 8);
        assert_eq!(r.read_bits(8).unwrap(), 0xFF);
        r.align_to_byte(); // already aligned: no-op
        assert_eq!(r.position(), 16);
    }

    // ---------- write → read round trip ----------

    #[test]
    fn write_read_round_trip_mixed_widths() {
        // A deterministic pseudo-random field sequence with widths
        // 1..=24 round-trips bit-for-bit.
        let mut state = 0xC0FFEE_u64;
        let mut fields = Vec::new();
        for i in 0..200u64 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let width = (i % 24 + 1) as u8;
            let value = state & ((1u64 << width) - 1);
            fields.push((value, width));
        }

        let mut w = BitWriter::new();
        for &(value, width) in &fields {
            w.write_bits(value, width);
        }
        let bit_len = w.bit_len();
        let bytes = w.into_bytes();

        let mut r = BitReader::with_bit_len(&bytes, bit_len);
        for &(value, width) in &fields {
            assert_eq!(r.read_bits(width).unwrap(), value, "width={width}");
        }
        assert_eq!(r.remaining_bits(), 0);
    }

    #[test]
    fn read_bits_obeys_the_staged_mask_law() {
        // The staged get-bits mechanism extracts a field as
        // `(acc >> shift) & MASK[n]` (frame-bit-layout.md,
        // "Bit-reader primitive"; LUT staged as
        // wma-bitreader-mask-lut). Tie this cursor to that law: an
        // n-bit read of an all-ones stream returns exactly MASK[n],
        // and reading back a written value returns value & MASK[n].
        use crate::wire_tables::BITREADER_MASK_LUT;

        let ones = [0xFFu8; 8];
        for (n, &mask) in BITREADER_MASK_LUT.iter().enumerate() {
            let mut r = BitReader::new(&ones);
            assert_eq!(r.read_bits(n as u8).unwrap(), u64::from(mask), "n={n}");
        }

        // Pseudo-random values: the write/read pair reproduces the
        // staged masking exactly (the low n bits, MSB-first).
        let mut state = 0xBADC0DE_u64;
        for i in 0..64u64 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let n = (i % 32) as u8;
            let mut w = BitWriter::new();
            w.write_bits(state, n);
            let bytes = w.into_bytes();
            let mut r = BitReader::new(&bytes);
            let mask = u64::from(BITREADER_MASK_LUT[n as usize]);
            assert_eq!(r.read_bits(n).unwrap(), state & mask, "n={n}");
        }
    }

    #[test]
    fn bitstream_end_display_and_error() {
        let e = BitstreamEnd {
            requested: 3,
            remaining: 2,
        };
        let s = format!("{e}");
        assert!(s.contains('3'));
        assert!(s.contains('2'));
        let dyn_err: &dyn std::error::Error = &e;
        assert!(dyn_err.source().is_none());
    }
}
