//! Prefix-code machinery over the **exact vendor codeword
//! assignments** of [`crate::wire_codes`].
//!
//! The staged trace pins the reader as MSB-first in stream order
//! (`frame-bit-layout.md`, bit-reader primitive), so decoding walks
//! the stream one bit at a time, extending the candidate codeword
//! until it matches a staged `(length, code)` entry. Every staged
//! table satisfies the Kraft equality exactly (checked at
//! construction), so on a complete table any bit pattern resolves to
//! a symbol — a decode can only fail by running out of bits.
//!
//! [`ExactVlc::new`] validates the table it is handed: in-range
//! codewords, no duplicate `(length, code)`, and Kraft completeness.
//! The shared singletons ([`coef_vlc`], [`scale_vlc`], [`gain_vlc`])
//! build once and are cheap to reuse; [`runlevel_map`] pairs each
//! coefficient table with its staged 2-based companion map.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::bitio::{BitReader, BitSink, BitWriter, BitstreamEnd};
use crate::wire_codes::{
    COEF_CODES_CLASS1, COEF_CODES_CLASS1_ALT, COEF_CODES_CLASS2, COEF_CODES_CLASS2_ALT,
    COEF_CODES_CLASS3, COEF_CODES_CLASS3_ALT, GAIN_CODES, RUNLEVEL_CLASS1, RUNLEVEL_CLASS1_ALT,
    RUNLEVEL_CLASS2, RUNLEVEL_CLASS2_ALT, RUNLEVEL_CLASS3, RUNLEVEL_CLASS3_ALT, SCALE_CODES,
};

/// Construction failures for [`ExactVlc`] — none is reachable from
/// the staged tables (pinned by test), but the validation is kept so
/// a transcription defect fails loudly rather than desynchronising a
/// parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExactVlcError {
    /// A codeword does not fit in its declared length.
    CodeOutOfRange {
        /// Offending symbol index.
        symbol: usize,
    },
    /// Two symbols share one `(length, code)` pair.
    DuplicateCode {
        /// The second symbol carrying the duplicate.
        symbol: usize,
    },
    /// A zero-length or over-long (> 32) codeword.
    BadLength {
        /// Offending symbol index.
        symbol: usize,
    },
    /// The lengths do not satisfy the Kraft equality (the staged
    /// tables are all complete prefix codes).
    KraftIncomplete,
}

impl core::fmt::Display for ExactVlcError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ExactVlcError::CodeOutOfRange { symbol } => {
                write!(
                    f,
                    "oxideav-wma::wire_vlc: codeword of symbol {symbol} exceeds its length"
                )
            }
            ExactVlcError::DuplicateCode { symbol } => {
                write!(
                    f,
                    "oxideav-wma::wire_vlc: symbol {symbol} duplicates an earlier codeword"
                )
            }
            ExactVlcError::BadLength { symbol } => {
                write!(
                    f,
                    "oxideav-wma::wire_vlc: symbol {symbol} has a zero or >32 bit length"
                )
            }
            ExactVlcError::KraftIncomplete => {
                write!(
                    f,
                    "oxideav-wma::wire_vlc: table is not a complete prefix code"
                )
            }
        }
    }
}

impl std::error::Error for ExactVlcError {}

/// Decode failures for [`ExactVlc::decode_symbol`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VlcDecodeError {
    /// The bitstream ended inside a codeword.
    Bitstream(BitstreamEnd),
    /// No staged codeword matches (unreachable on a complete table
    /// with bits remaining; kept for defence in depth).
    InvalidCodeword,
}

impl core::fmt::Display for VlcDecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            VlcDecodeError::Bitstream(e) => write!(f, "oxideav-wma::wire_vlc: {e}"),
            VlcDecodeError::InvalidCodeword => {
                write!(f, "oxideav-wma::wire_vlc: bits match no staged codeword")
            }
        }
    }
}

impl std::error::Error for VlcDecodeError {}

impl From<BitstreamEnd> for VlcDecodeError {
    fn from(e: BitstreamEnd) -> Self {
        VlcDecodeError::Bitstream(e)
    }
}

/// A prefix code realised from an explicit staged `(length, code)`
/// table — the vendor's own bit assignment, not a canonical
/// reconstruction.
#[derive(Debug, Clone)]
pub struct ExactVlc {
    entries: &'static [(u8, u32)],
    max_len: u8,
    /// `by_len[l]` maps a codeword of length `l` to its symbol.
    by_len: Vec<HashMap<u32, u16>>,
    /// Width of the flat MSB-first decode prefix table.
    primary_bits: u8,
    /// Packed `(length << 16) | symbol` indexed by the next
    /// `primary_bits` stream bits; `0` falls back to the bit walk.
    primary: Vec<u32>,
}

impl ExactVlc {
    /// Build and validate a decoder over a staged table.
    ///
    /// # Errors
    ///
    /// See [`ExactVlcError`]; unreachable for the staged tables.
    pub fn new(entries: &'static [(u8, u32)]) -> Result<Self, ExactVlcError> {
        let max_len = entries.iter().map(|&(l, _)| l).max().unwrap_or(0);
        if max_len == 0 || max_len > 32 {
            return Err(ExactVlcError::BadLength { symbol: 0 });
        }
        let mut by_len: Vec<HashMap<u32, u16>> = vec![HashMap::new(); usize::from(max_len) + 1];
        // Kraft sum in units of 2^-max_len.
        let mut kraft: u64 = 0;
        for (symbol, &(len, code)) in entries.iter().enumerate() {
            if len == 0 || len > max_len {
                return Err(ExactVlcError::BadLength { symbol });
            }
            if len < 32 && code >= (1u32 << len) {
                return Err(ExactVlcError::CodeOutOfRange { symbol });
            }
            let slot = u16::try_from(symbol).map_err(|_| ExactVlcError::BadLength { symbol })?;
            if by_len[usize::from(len)].insert(code, slot).is_some() {
                return Err(ExactVlcError::DuplicateCode { symbol });
            }
            kraft += 1u64 << (max_len - len);
        }
        if kraft != 1u64 << max_len {
            return Err(ExactVlcError::KraftIncomplete);
        }
        let primary_bits = max_len.min(12);
        let table_len = 1usize << primary_bits;
        let mut primary = vec![0u32; table_len];
        for (symbol, &(len, code)) in entries.iter().enumerate() {
            if len <= primary_bits {
                let shift = usize::from(primary_bits - len);
                let base = (code as usize) << shift;
                let packed = (u32::from(len) << 16) | symbol as u32;
                let span = 1usize << shift;
                for slot in &mut primary[base..base + span] {
                    *slot = packed;
                }
            }
        }
        Ok(Self {
            entries,
            max_len,
            by_len,
            primary_bits,
            primary,
        })
    }

    /// Symbol alphabet size.
    pub fn symbol_count(&self) -> usize {
        self.entries.len()
    }

    /// Longest codeword, in bits.
    pub fn max_len(&self) -> u8 {
        self.max_len
    }

    /// The staged `(length, code)` of `symbol`, if in range.
    pub fn entry(&self, symbol: usize) -> Option<(u8, u32)> {
        self.entries.get(symbol).copied()
    }

    /// Read one codeword MSB-first, returning its symbol.
    ///
    /// # Errors
    ///
    /// [`VlcDecodeError::Bitstream`] when the reader runs dry inside
    /// a codeword.
    #[inline]
    pub fn decode_symbol(&self, reader: &mut BitReader<'_>) -> Result<u16, VlcDecodeError> {
        let pb = self.primary_bits;
        if reader.remaining_bits() >= usize::from(pb) {
            let prefix = reader
                .peek_bits(pb)
                .expect("remaining bits checked for primary lookup") as usize;
            let entry = self.primary[prefix];
            if entry != 0 {
                let len = (entry >> 16) as u8;
                let symbol = (entry & 0xffff) as u16;
                reader
                    .advance(usize::from(len))
                    .expect("primary entry fits inside peeked bits");
                return Ok(symbol);
            }
        }
        let mut code: u32 = 0;
        for len in 1..=self.max_len {
            code = (code << 1) | u32::from(reader.read_bit()?);
            if let Some(&symbol) = self.by_len[usize::from(len)].get(&code) {
                return Ok(symbol);
            }
        }
        Err(VlcDecodeError::InvalidCodeword)
    }

    /// Append `symbol`'s staged codeword to any sink. Returns `false`
    /// (writing nothing) if the symbol is out of range.
    #[inline]
    pub fn encode_symbol_to<S: BitSink>(&self, symbol: usize, writer: &mut S) -> bool {
        match self.entries.get(symbol) {
            Some(&(len, code)) => {
                writer.write_bits(u64::from(code), len);
                true
            }
            None => false,
        }
    }

    /// Append `symbol`'s staged codeword to `writer`. Returns `false`
    /// (writing nothing) if the symbol is out of range.
    #[inline]
    pub fn encode_symbol(&self, symbol: usize, writer: &mut BitWriter) -> bool {
        self.encode_symbol_to(symbol, writer)
    }
}

fn singleton(cell: &'static OnceLock<ExactVlc>, table: &'static [(u8, u32)]) -> &'static ExactVlc {
    cell.get_or_init(|| ExactVlc::new(table).expect("staged table validated by tests"))
}

/// The coefficient VLC for `(class, alt)` — the staged six-descriptor
/// registration crossing (`frame-bit-layout.md` §4). Returns `None`
/// for a class outside `1..=3`.
pub fn coef_vlc(class: u8, alt: bool) -> Option<&'static ExactVlc> {
    static C1: OnceLock<ExactVlc> = OnceLock::new();
    static C2: OnceLock<ExactVlc> = OnceLock::new();
    static C3: OnceLock<ExactVlc> = OnceLock::new();
    static C1A: OnceLock<ExactVlc> = OnceLock::new();
    static C2A: OnceLock<ExactVlc> = OnceLock::new();
    static C3A: OnceLock<ExactVlc> = OnceLock::new();
    Some(match (class, alt) {
        (1, false) => singleton(&C1, &COEF_CODES_CLASS1),
        (2, false) => singleton(&C2, &COEF_CODES_CLASS2),
        (3, false) => singleton(&C3, &COEF_CODES_CLASS3),
        (1, true) => singleton(&C1A, &COEF_CODES_CLASS1_ALT),
        (2, true) => singleton(&C2A, &COEF_CODES_CLASS2_ALT),
        (3, true) => singleton(&C3A, &COEF_CODES_CLASS3_ALT),
        _ => return None,
    })
}

/// The staged 2-based `(run, |level|)` companion map for
/// `(class, alt)`; `map[s - 2]` expands coefficient symbol `s >= 2`.
pub fn runlevel_map(class: u8, alt: bool) -> Option<&'static [(u16, u16)]> {
    Some(match (class, alt) {
        (1, false) => &RUNLEVEL_CLASS1,
        (2, false) => &RUNLEVEL_CLASS2,
        (3, false) => &RUNLEVEL_CLASS3,
        (1, true) => &RUNLEVEL_CLASS1_ALT,
        (2, true) => &RUNLEVEL_CLASS2_ALT,
        (3, true) => &RUNLEVEL_CLASS3_ALT,
        _ => return None,
    })
}

/// The 121-symbol spectral-envelope exponent delta VLC
/// (delta = `symbol − 60`, `frame-bit-layout.md` §3).
pub fn scale_vlc() -> &'static ExactVlc {
    static SCALE: OnceLock<ExactVlc> = OnceLock::new();
    singleton(&SCALE, &SCALE_CODES)
}

/// The 37-symbol noise-band gain delta VLC (delta = `symbol − 18`,
/// `frame-bit-layout.md` §2.1).
pub fn gain_vlc() -> &'static ExactVlc {
    static GAIN: OnceLock<ExactVlc> = OnceLock::new();
    singleton(&GAIN, &GAIN_CODES)
}

/// Reverse companion lookup for the encoder mirror: `(run, |level|)`
/// → coefficient symbol, over a staged 2-based companion map. When a
/// pair appears more than once in a map (the staged tables carry a
/// handful of duplicate rows), the symbol with the **shortest staged
/// codeword** wins — the choice an encoder wants and one every
/// decoder resolves identically (both symbols expand to the same
/// pair).
#[derive(Debug, Clone)]
pub struct RunLevelIndex {
    max_run: u16,
    max_level: u16,
    stride: usize,
    /// Dense `(run, level)` table; `0` marks an absent pair and every
    /// stored symbol is at least `2`.
    table: Vec<u16>,
    /// Parallel dense table with the winning symbol's codeword packed
    /// as `(length << 24) | code` (`0` = absent) for the emitter.
    packed: Vec<u32>,
    /// Parallel dense table of the coded pair's total bits including
    /// the sign bit (`length + 1`), `0` = escape — the count-only
    /// path's lighter one-byte lookup.
    lens: Vec<u8>,
}

impl RunLevelIndex {
    fn build(map: &[(u16, u16)], vlc: &ExactVlc) -> Self {
        let mut max_run = 0u16;
        let mut max_level = 0u16;
        for &(run, level) in map {
            if level == 0 {
                continue;
            }
            max_run = max_run.max(run);
            max_level = max_level.max(level);
        }
        let stride = usize::from(max_level) + 1;
        let mut table = vec![0u16; (usize::from(max_run) + 1) * stride];
        for (i, &(run, level)) in map.iter().enumerate() {
            if level == 0 {
                // The class-2 maps close with a literal (0, 0) row —
                // a sentinel, not an emittable pair (§4: level 0 is
                // never an event).
                continue;
            }
            let symbol = (i + 2) as u16;
            let slot = &mut table[usize::from(run) * stride + usize::from(level)];
            if *slot == 0 {
                *slot = symbol;
            } else {
                let cur = *slot;
                let cur_len = vlc
                    .entry(usize::from(cur))
                    .map(|(l, _)| l)
                    .unwrap_or(u8::MAX);
                let new_len = vlc
                    .entry(usize::from(symbol))
                    .map(|(l, _)| l)
                    .unwrap_or(u8::MAX);
                if new_len < cur_len {
                    *slot = symbol;
                }
            }
        }
        let packed: Vec<u32> = table
            .iter()
            .map(|&symbol| {
                if symbol == 0 {
                    return 0u32;
                }
                match vlc.entry(usize::from(symbol)) {
                    Some((len, code)) => {
                        debug_assert!((len as u32) <= 63 && code < (1u32 << 24));
                        (u32::from(len) << 24) | code
                    }
                    None => 0,
                }
            })
            .collect();
        // An extra all-zero row maps out-of-range runs without a branch
        // or bounds check in the count-only and write hot loops, and
        // the all-zero column 0 maps over-wide levels the same way.
        let mut padded_packed = packed;
        let extra = stride;
        padded_packed.resize(padded_packed.len() + extra, 0);
        let mut lens: Vec<u8> = padded_packed
            .iter()
            .map(|&entry| {
                if entry == 0 {
                    0
                } else {
                    ((entry >> 24) as u8).wrapping_add(1)
                }
            })
            .collect();
        lens.resize((usize::from(max_run) + 2) * stride, 0);
        Self {
            max_run,
            max_level,
            stride,
            table,
            packed: padded_packed,
            lens,
        }
    }

    /// The symbol coding `(run, |level|)`, if the map carries the
    /// pair. `level` must be the absolute value (signs travel as the
    /// §4 trailing sign bit).
    #[inline]
    pub fn symbol(&self, run: u16, level: u16) -> Option<u16> {
        if run > self.max_run || level == 0 || level > self.max_level {
            return None;
        }
        let symbol = self.table[usize::from(run) * self.stride + usize::from(level)];
        if symbol == 0 { None } else { Some(symbol) }
    }

    /// The winning symbol's `(codeword length, codeword)` packed for
    /// one `(run, |level|)` pair, avoiding the second VLC lookup in
    /// the emitter. `level` must be the absolute value; out-of-range
    /// or uncoded pairs return `None` (the escape form is used).
    #[inline]
    pub fn coded(&self, run: usize, level: u32) -> Option<(u8, u32)> {
        if run > usize::from(self.max_run) || level == 0 || level > u32::from(self.max_level) {
            return None;
        }
        let entry = self.packed[run * self.stride + level as usize];
        if entry == 0 {
            None
        } else {
            Some(((entry >> 24) as u8, entry & 0x00ff_ffff))
        }
    }

    /// Total bits of the coded pair `(run, |level|)` plus its sign
    /// (`len + 1`), for count-only sinks; `None` when the pair takes
    /// the escape form.
    #[inline]
    pub fn coded_bits(&self, run: usize, level: u32) -> Option<u8> {
        let n = self.coded_bits_fast(run, level);
        if n == 0 { None } else { Some(n) }
    }

    /// Branchless packed `(length << 24) | code` lookup, or `0` when
    /// the pair is uncoded/out of range. `level` must be nonzero.
    #[inline(always)]
    pub fn coded_packed_fast(&self, run: usize, level: u32) -> u32 {
        debug_assert!(level >= 1);
        let max_run = usize::from(self.max_run);
        let row = if run > max_run { max_run + 1 } else { run };
        let max_level = u32::from(self.max_level);
        let col = if level > max_level { 0usize } else { level as usize };
        let idx = row * self.stride + col;
        debug_assert!(idx < self.packed.len());
        #[allow(unsafe_code)]
        // SAFETY: `row <= max_run + 1`, `col <= max_level = stride - 1`,
        // and `packed` has `(max_run + 2) * stride` entries.
        unsafe {
            *self.packed.get_unchecked(idx)
        }
    }

    /// Branchless count-only lookup: coded bits (`length + 1`) or `0`
    /// when the pair takes the escape form. `level` must be nonzero.
    /// Out-of-range runs read the extra zero row and over-wide levels
    /// read column `0` (also always zero), so one arithmetic index
    /// suffices and stays in bounds by construction.
    #[inline(always)]
    pub fn coded_bits_fast(&self, run: usize, level: u32) -> u8 {
        debug_assert!(level >= 1);
        let max_run = usize::from(self.max_run);
        let row = if run > max_run { max_run + 1 } else { run };
        let max_level = u32::from(self.max_level);
        let col = if level > max_level { 0usize } else { level as usize };
        let idx = row * self.stride + col;
        debug_assert!(idx < self.lens.len());
        #[allow(unsafe_code)]
        // SAFETY: `row <= max_run + 1`, `col <= max_level = stride - 1`,
        // and `lens` has `(max_run + 2) * stride` entries.
        let n = unsafe { *self.lens.get_unchecked(idx) };
        n
    }
}

/// The reverse `(run, |level|) → symbol` index for `(class, alt)` —
/// the encoder-side counterpart of [`runlevel_map`].
pub fn runlevel_index(class: u8, alt: bool) -> Option<&'static RunLevelIndex> {
    static IDX: OnceLock<[RunLevelIndex; 6]> = OnceLock::new();
    let all = IDX.get_or_init(|| {
        let combos = [
            (1u8, false),
            (2, false),
            (3, false),
            (1, true),
            (2, true),
            (3, true),
        ];
        combos.map(|(c, a)| {
            RunLevelIndex::build(
                runlevel_map(c, a).expect("staged combo"),
                coef_vlc(c, a).expect("staged combo"),
            )
        })
    });
    let slot = match (class, alt) {
        (1, false) => 0,
        (2, false) => 1,
        (3, false) => 2,
        (1, true) => 3,
        (2, true) => 4,
        (3, true) => 5,
        _ => return None,
    };
    Some(&all[slot])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::huffman::HuffmanCode;

    const ALL_CODE_TABLES: [(&str, &[(u8, u32)]); 8] = [
        ("class1", &COEF_CODES_CLASS1),
        ("class2", &COEF_CODES_CLASS2),
        ("class3", &COEF_CODES_CLASS3),
        ("class1_alt", &COEF_CODES_CLASS1_ALT),
        ("class2_alt", &COEF_CODES_CLASS2_ALT),
        ("class3_alt", &COEF_CODES_CLASS3_ALT),
        ("scale", &SCALE_CODES),
        ("gain", &GAIN_CODES),
    ];

    #[test]
    fn all_staged_tables_build_as_complete_prefix_codes() {
        for (name, table) in ALL_CODE_TABLES {
            let vlc = ExactVlc::new(table).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(vlc.symbol_count(), table.len(), "{name}");
        }
    }

    #[test]
    fn staged_alphabet_sizes_match_the_docs_index() {
        // docs/audio/wma/tables/README.md index row counts.
        assert_eq!(COEF_CODES_CLASS1.len(), 666);
        assert_eq!(COEF_CODES_CLASS2.len(), 1336);
        assert_eq!(COEF_CODES_CLASS3.len(), 476);
        assert_eq!(COEF_CODES_CLASS1_ALT.len(), 555);
        assert_eq!(COEF_CODES_CLASS2_ALT.len(), 1072);
        assert_eq!(COEF_CODES_CLASS3_ALT.len(), 435);
        assert_eq!(SCALE_CODES.len(), 121);
        assert_eq!(GAIN_CODES.len(), 37);
        assert_eq!(RUNLEVEL_CLASS1.len(), 664);
        assert_eq!(RUNLEVEL_CLASS2.len(), 1334);
        assert_eq!(RUNLEVEL_CLASS3.len(), 474);
        assert_eq!(RUNLEVEL_CLASS1_ALT.len(), 553);
        assert_eq!(RUNLEVEL_CLASS2_ALT.len(), 1070);
        assert_eq!(RUNLEVEL_CLASS3_ALT.len(), 433);
    }

    #[test]
    fn every_coef_table_pairs_with_a_companion_map_two_short() {
        // The companion maps are 2-based: alphabet = map + the two
        // reserved sentinels (escape = 0, EOB = 1 per §4).
        for (class, alt) in [
            (1, false),
            (2, false),
            (3, false),
            (1, true),
            (2, true),
            (3, true),
        ] {
            let vlc = coef_vlc(class, alt).unwrap();
            let map = runlevel_map(class, alt).unwrap();
            assert_eq!(vlc.symbol_count(), map.len() + 2, "class {class} alt {alt}");
        }
    }

    #[test]
    fn decode_round_trips_every_symbol_of_every_table() {
        for (name, table) in ALL_CODE_TABLES {
            let vlc = ExactVlc::new(table).unwrap();
            let mut w = crate::bitio::BitWriter::new();
            for s in 0..vlc.symbol_count() {
                assert!(vlc.encode_symbol(s, &mut w), "{name} symbol {s}");
            }
            let total_bits: usize = table.iter().map(|&(l, _)| usize::from(l)).sum();
            let bytes = w.into_bytes();
            let mut r = BitReader::with_bit_len(&bytes, total_bits);
            for s in 0..vlc.symbol_count() {
                assert_eq!(
                    vlc.decode_symbol(&mut r).unwrap(),
                    u16::try_from(s).unwrap(),
                    "{name} symbol {s}"
                );
            }
        }
    }

    #[test]
    fn complete_tables_resolve_arbitrary_bits() {
        // Kraft-complete ⇒ any bit pattern with enough bits decodes.
        let vlc = coef_vlc(3, false).unwrap();
        let bytes: Vec<u8> = (0..64u32).map(|i| (i * 37 + 11) as u8).collect();
        let mut r = BitReader::new(&bytes);
        while r.remaining_bits() >= usize::from(vlc.max_len()) {
            vlc.decode_symbol(&mut r).unwrap();
        }
    }

    #[test]
    fn vendor_assignment_is_not_the_canonical_reconstruction() {
        // The staged codes are the vendor's own bit assignment; the
        // canonical MSB-first rebuild from the same lengths differs
        // on every table (docs/audio/wma/tables/README.md). Guard the
        // fact so nobody "simplifies" back to from_lengths.
        for (name, table) in ALL_CODE_TABLES {
            let lengths: Vec<u8> = table.iter().map(|&(l, _)| l).collect();
            let canonical = HuffmanCode::from_lengths(&lengths).unwrap();
            let differs =
                (0..table.len()).any(|s| canonical.code_of(s) != Some(u64::from(table[s].1)));
            assert!(
                differs,
                "{name}: canonical reconstruction unexpectedly matches"
            );
        }
    }

    #[test]
    fn scale_and_gain_spot_checks_against_the_staged_csvs() {
        // First rows of wma-huffman-scale-codelen.csv /
        // wma-huffman-gain-codelen.csv.
        assert_eq!(SCALE_CODES[0], (18, 0b111111111111101000));
        assert_eq!(SCALE_CODES[60], SCALE_CODES[60]); // center exists
        assert_eq!(GAIN_CODES.len(), 37);
        // §3 zero-delta center: symbol 60 carries the shortest code.
        let min_len = SCALE_CODES.iter().map(|&(l, _)| l).min().unwrap();
        assert_eq!(SCALE_CODES[60].0, min_len);
    }

    #[test]
    fn runlevel_maps_ramp_within_constant_level_groups() {
        // Staged layout property: RUN counts up within each
        // constant-LEVEL group; LEVEL is nondecreasing group-to-group.
        for (class, alt) in [
            (1, false),
            (2, false),
            (3, false),
            (1, true),
            (2, true),
            (3, true),
        ] {
            let map = runlevel_map(class, alt).unwrap();
            for (i, w) in map.windows(2).enumerate() {
                let (r0, l0) = w[0];
                let (r1, l1) = w[1];
                // The two class-2 maps close with a literal (0, 0)
                // row — staged as-is, outside the ramp.
                if i + 2 == map.len() && (r1, l1) == (0, 0) {
                    continue;
                }
                assert!(
                    (l1 == l0 && r1 == r0 + 1) || (l1 > l0),
                    "class {class} alt {alt}: ({r0},{l0}) -> ({r1},{l1})"
                );
            }
        }
    }

    #[test]
    fn runlevel_index_inverts_every_emittable_pair() {
        for (class, alt) in [
            (1, false),
            (2, false),
            (3, false),
            (1, true),
            (2, true),
            (3, true),
        ] {
            let map = runlevel_map(class, alt).unwrap();
            let idx = runlevel_index(class, alt).unwrap();
            let vlc = coef_vlc(class, alt).unwrap();
            for (i, &(run, level)) in map.iter().enumerate() {
                if level == 0 {
                    continue; // the class-2 (0, 0) sentinel row
                }
                let sym = idx
                    .symbol(run, level)
                    .unwrap_or_else(|| panic!("class {class} alt {alt}: ({run},{level}) missing"));
                // The chosen symbol expands back to the same pair …
                let (r2, l2) = map[usize::from(sym) - 2];
                assert_eq!((r2, l2), (run, level), "class {class} alt {alt}");
                // … and codes no longer than the row it stands for.
                let chosen_len = vlc.entry(usize::from(sym)).unwrap().0;
                let row_len = vlc.entry(i + 2).unwrap().0;
                assert!(
                    chosen_len <= row_len,
                    "class {class} alt {alt} symbol {sym}"
                );
            }
        }
    }

    #[test]
    fn runlevel_index_rejects_uncoded_pairs() {
        let idx = runlevel_index(3, false).unwrap();
        // Level 0 is never an event; absurd pairs are absent.
        assert_eq!(idx.symbol(0, 0), None);
        assert_eq!(idx.symbol(5000, 1), None);
        assert_eq!(idx.symbol(0, 60_000), None);
        assert!(runlevel_index(0, false).is_none());
        assert!(runlevel_index(4, true).is_none());
    }
}
