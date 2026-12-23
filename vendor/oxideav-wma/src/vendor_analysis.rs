//! Vendor-wire encoder **signal stage**: PCM → forward lapped
//! transform → envelope extraction → quantisation → rate control —
//! the forward mirror of [`crate::vendor_decode`], feeding
//! [`crate::vendor_encode::VendorBitWriter`].
//!
//! ## Mirror contract
//!
//! Every numeric rule here is the exact inverse of the decode
//! composition (single source of truth — the decode-side functions
//! themselves are called for the shared pieces):
//!
//! * **Geometry** — a block of half-length `M` at slot
//!   `[pos, pos + M)` is analysed from the `2M` input samples
//!   `[pos − M/2, pos + 3M/2)`, windowed by the same
//!   neighbour-matched transition window the synthesiser applies
//!   (`vendor_decode::transition_window`), then forward-transformed
//!   by the same oddly-stacked basis (bare cosine bank; the decoder's
//!   `2/M`-normalised inverse + windowed overlap-add reconstructs —
//!   the TDAC identity is pinned by test).
//! * **Quantisation** — the decoder computes
//!   `spec = q · w_band · 10^((g − 64)/20) · ABS_SCALE` with
//!   `w_band = 10^((e − e_max)/16)` (`vendor_decode::band_weights`,
//!   `total_gain_multiplier`); the encoder divides by exactly that
//!   factor and rounds. Envelope exponents come from per-band RMS on
//!   the staged ladder's own 1.25 dB/step scale, anchored so the
//!   loudest band sits at exponent 40, chain-clamped to the scale
//!   VLC's ±60 delta range.
//! * **Stereo** — the §5 mid/side forward carries the halving
//!   (`m = (l + r)/2`, `s = (l − r)/2`), since the decoder's inverse
//!   is the unhalved `l = m + s`, `r = m − s`.
//! * **Rate control** — per frame, one shared gain offset over the
//!   per-block base gains is searched so the emitted frame fits the
//!   §1 bounds ([`crate::vendor_encode::VendorBitWriter::max_frame_bits`])
//!   and tracks the configuration's average bits per frame. Raising
//!   the total gain enlarges the quantisation step (the decode
//!   composition multiplies by it), which is the coarseness knob.
//!
//! The emitted timeline mirrors the decoder's fixed
//! `frame_length / 2` lead-in: decoding an encoded stream yields
//! `frame_length / 2` near-zero samples followed by the input.

use std::sync::Arc;

use rayon::prelude::*;

use crate::stream_config::StreamConfig;
use crate::vendor_decode::{ABS_SCALE, total_gain_multiplier, transition_window};
use crate::vendor_encode::{EmitError, EncBlockData, EncChannelData, EncEnvelope, VendorBitWriter};
use crate::vendor_frame::{NoiseSpec, ReuseRule, escape_level_width};

/// Per-block stereo policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StereoMode {
    /// Elect per frame: both the independent and the mid/side
    /// realisation are rate-controlled to the frame's bit target and
    /// the lower noise-to-mask cost wins (r457; the r454 rule was an
    /// open-loop side-energy threshold).
    #[default]
    Auto,
    /// Never fold; both channels code independently.
    Independent,
    /// Always fold to mid/side.
    Joint,
}

/// Per-frame block-size policy (VBL streams).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlockPolicy {
    /// Full-length blocks on steady frames; split to shorter blocks
    /// (size index 1, or 2 where the stream allows it) on frames with
    /// a strong intra-frame energy transient.
    #[default]
    Auto,
    /// Every frame uses this size index for all its blocks.
    Fixed(u8),
    /// Every frame uses this explicit schedule: the first `len`
    /// entries of `indices` are size indices whose sizes must sum to
    /// `frame_length` (checked at construction).
    Pattern {
        /// Size indices (only the first `len` are used).
        indices: [u8; 8],
        /// Number of live entries in `indices` (1..=8).
        len: u8,
    },
}

/// Which §2.1 noise-substitution sub-stream policy the emitter
/// follows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum NoisePolicy {
    /// The black-box-measured policy for the configuration
    /// ([`crate::vendor_frame::measured_noise_policy`]).
    #[default]
    Measured,
    /// No F3/F4 bits at all (measurement hook).
    Off,
    /// An explicit parse hypothesis (measurement hook).
    Spec(NoiseSpec, ReuseRule),
}

/// How the per-band envelope (the §4 weighting matrix the decoder
/// shapes the quantisation noise with) is elected.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Allocation {
    /// **Per-frame election** (the default): the flat, half-whitened
    /// and full masking-curve envelopes ([`ADAPTIVE_BETAS`]) are each
    /// rate-controlled to the frame's bit target and the one with the
    /// lowest noise-to-mask cost wins. Measured rate-matched (r457):
    /// at 16–64 kbps the flat envelope wins both SNR and
    /// noise-to-mask (shaping spends bits on masked bands and forces
    /// a coarser global step), at 128 kbps and above — where the
    /// format's 9-bit peak ceiling binds and bits are free — the
    /// shaped envelopes win noise-to-mask; the election tracks that
    /// crossover per frame instead of fixing a rule.
    #[default]
    Adaptive,
    /// Exponents from the per-band RMS: the quantisation noise
    /// follows the band energy (constant per-band SNR). The r454
    /// rule.
    Rms,
    /// **Masking-driven** (the default): the patent §4 Bark-scale
    /// masking curve — every band's energy spread across the Bark
    /// axis at the patent-pinned asymmetric slopes
    /// ([`crate::masking::SpreadingSlopes::PATENT`]), combined by
    /// maximum — sets the exponents, so the noise follows the
    /// masking threshold instead of the band energy: bands the
    /// spread curve says are masked by louder neighbours are
    /// quantised coarser (their bits go to the bands that are
    /// heard), bands standing clear of the curve keep their
    /// resolution. `beta` is the patent's optional partial-whitening
    /// exponent applied to the energy weights (`1.0` = the full
    /// curve, `0.0` = flat).
    Masking {
        /// Partial-whitening exponent β ∈ [0, 1].
        beta: f64,
    },
    /// Every band at the anchor: unshaped (white) quantisation noise
    /// — the MSE-optimal allocation at a given rate, and the
    /// measurement baseline the two shaped rules are compared
    /// against.
    Flat,
}

/// The default quantiser dead zone (rounding threshold offset, in
/// steps; r457 rate-matched measurement).
pub const DEFAULT_DEAD_ZONE: f64 = 0.2;

/// The partial-whitening exponents [`Allocation::Adaptive`] elects
/// between per frame: flat (β = 0), half-whitened, and the full
/// masking curve.
pub const ADAPTIVE_BETAS: [f64; 3] = [0.0, 0.5, 1.0];

/// Encoder tuning (all fields have working defaults).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EncoderSettings {
    /// The §2.1 sub-stream policy.
    pub noise: NoisePolicy,
    /// Envelope / bit-allocation rule.
    pub allocation: Allocation,
    /// §2.1 noise substitution on the encode side: on streams whose
    /// policy carries the sub-stream, a walk band is flagged and sent
    /// as its F4 gain (the measured level law,
    /// [`crate::vendor_decode::noise_band_rms`], inverted on the
    /// band's RMS) whenever coding it at the elected step would
    /// recover less than three quarters of its energy — a spectral
    /// hole, or a few isolated ±1s standing in for noise — so the
    /// decoder fills it with noise at the right level; the flagged
    /// bins leave the coefficient axis, which is bits saved. Bands
    /// whose coefficients carry their energy (tonal content) are
    /// coded.
    pub noise_substitution: bool,
    /// Quantiser dead zone: the rounding threshold offset in steps,
    /// `0.0` = round-to-nearest, `0.5` = truncate toward zero.
    /// Values around 0.15–0.25 are the usual rate–distortion sweet
    /// spot for entropy-coded uniform quantisers (a coefficient just
    /// above half a step costs more bits than the distortion it
    /// removes); the rate controller re-spends the saved bits as a
    /// finer step.
    pub dead_zone: f64,
    /// Stereo folding policy.
    pub stereo: StereoMode,
    /// Block-size scheduling policy.
    pub blocks: BlockPolicy,
    /// Target peak |q| the per-block base gain aims at (clamped to
    /// the escape ceiling of the resulting gain tier).
    pub target_peak_q: f64,
    /// The exponent the loudest band of every envelope sits at (the
    /// staged ladder's index scale, 1.25 dB/step); see
    /// [`ENVELOPE_ANCHOR`].
    pub envelope_anchor: i32,
    /// How many ladder steps below the anchor an exponent may fall;
    /// see [`ENVELOPE_RANGE`].
    pub envelope_range: i32,
}

impl Default for EncoderSettings {
    fn default() -> Self {
        Self {
            noise: NoisePolicy::Measured,
            allocation: Allocation::default(),
            noise_substitution: true,
            dead_zone: DEFAULT_DEAD_ZONE,
            stereo: StereoMode::Auto,
            blocks: BlockPolicy::Auto,
            target_peak_q: 350.0,
            envelope_anchor: ENVELOPE_ANCHOR,
            envelope_range: ENVELOPE_RANGE,
        }
    }
}

/// Encoder failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeError {
    /// A wire-emission failure (see [`EmitError`]).
    Emit(EmitError),
    /// `push` was handed per-channel slices of unequal length or the
    /// wrong channel count.
    BadInput {
        /// What was wrong, statically.
        what: &'static str,
    },
    /// A [`BlockPolicy::Fixed`] index outside the stream's block-size
    /// set.
    BadPolicyIndex {
        /// The offending index.
        index: u8,
    },
}

impl core::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            EncodeError::Emit(e) => write!(f, "{e}"),
            EncodeError::BadInput { what } => write!(f, "oxideav-wma: {what}"),
            EncodeError::BadPolicyIndex { index } => {
                write!(
                    f,
                    "oxideav-wma: fixed block-size index {index} out of range"
                )
            }
        }
    }
}

impl std::error::Error for EncodeError {}

impl From<EmitError> for EncodeError {
    fn from(e: EmitError) -> Self {
        EncodeError::Emit(e)
    }
}

/// The vendor-wire encoder: buffered PCM in (±1.0 float,
/// channel-planar), `block_align`-byte §1 codec packets out.
///
/// Latency: two frames of input are buffered before the first frame
/// encodes (one for the analysis window's forward reach, one for the
/// F1 one-ahead pipeline's next-frame schedule); [`Self::finish`]
/// zero-pads and drains.
#[derive(Debug, Clone)]
pub struct VendorEncoder {
    cfg: StreamConfig,
    settings: EncoderSettings,
    writer: VendorBitWriter,
    /// Per-channel buffered input; `input[ch][0]` is absolute sample
    /// `input_base`.
    input: Vec<Vec<f64>>,
    input_base: u64,
    /// Total samples pushed per channel.
    pushed: u64,
    /// Frames fully encoded so far.
    encoded_frames: u64,
    /// The previous frame's last block size (windowing context across
    /// frames).
    prev_block_size: Option<u16>,
    /// Per-frame average bit budget from the container bitrate.
    target_frame_bits: u64,
    /// The §2.1 sub-stream the emitter carries (`None` = inactive),
    /// for the noise-band election.
    noise_spec: Option<NoiseSpec>,
    /// Precomputed per-block-size band geometry (edges, bin ranges and
    /// Bark band centres) — constant for the stream configuration.
    geometry: Vec<Option<BandGeometry>>,
    /// The schedule already computed for the next frame (avoids
    /// recomputing it when that frame encodes).
    next_schedule: Option<Vec<u8>>,
}

/// Per-block-size band geometry shared by every frame and candidate:
/// the exponent-band partition, the coded bin range and the Bark
/// centre of each band (used by the masking model).
#[derive(Debug, Clone)]
struct BandGeometry {
    block_size: u16,
    coef_start: usize,
    coef_end: usize,
    edges: Vec<u16>,
    barks: Vec<f64>,
}

impl VendorEncoder {
    /// An encoder for one stream configuration with default settings
    /// (both envelope paths — §3 VLC exponents and, since r459, the
    /// §3.1 line-spectral indices — are encodable).
    ///
    /// # Errors
    ///
    /// As [`Self::with_settings`] with the default settings.
    pub fn new(cfg: &StreamConfig) -> Result<Self, EncodeError> {
        Self::with_settings(cfg, EncoderSettings::default())
    }

    /// An encoder with explicit [`EncoderSettings`].
    ///
    /// # Errors
    ///
    /// As [`Self::new`], plus [`EncodeError::BadPolicyIndex`] for an
    /// out-of-range [`BlockPolicy::Fixed`] index.
    pub fn with_settings(
        cfg: &StreamConfig,
        settings: EncoderSettings,
    ) -> Result<Self, EncodeError> {
        match settings.blocks {
            BlockPolicy::Fixed(index) => {
                if cfg.block_size_for_index(index).is_none() || (!cfg.vbl_enabled && index != 0) {
                    return Err(EncodeError::BadPolicyIndex { index });
                }
            }
            BlockPolicy::Pattern { indices, len } => {
                let len = usize::from(len).clamp(1, indices.len());
                let mut total = 0u32;
                for &index in &indices[..len] {
                    match cfg.block_size_for_index(index) {
                        Some(size) if cfg.vbl_enabled || index == 0 => total += u32::from(size),
                        _ => return Err(EncodeError::BadPolicyIndex { index }),
                    }
                }
                if total != u32::from(cfg.frame_length) {
                    return Err(EncodeError::BadPolicyIndex { index: indices[0] });
                }
            }
            BlockPolicy::Auto => {}
        }
        let (writer, noise_spec) = match settings.noise {
            NoisePolicy::Measured => (
                VendorBitWriter::new(cfg)?,
                crate::vendor_frame::measured_noise_policy(cfg).map(|(spec, _)| spec),
            ),
            NoisePolicy::Off => (VendorBitWriter::new(cfg)?.without_noise(), None),
            NoisePolicy::Spec(spec, reuse) => (
                VendorBitWriter::new(cfg)?
                    .with_noise(spec)
                    .with_reuse(reuse),
                Some(spec),
            ),
        };
        let target_frame_bits =
            (u64::from(cfg.avg_bytes_per_sec) * 8 * u64::from(cfg.frame_length))
                / u64::from(cfg.sample_rate);
        let mut geometry: Vec<Option<BandGeometry>> = Vec::new();
        let mut idx = 0u8;
        while let Some(block_size) = cfg.block_size_for_index(idx) {
            let edges = crate::band_partition::exponent_band_edges(cfg.sample_rate, block_size);
            let barks: Vec<f64> = (0..edges.len() - 1)
                .map(|b| {
                    let centre = (f64::from(edges[b]) + f64::from(edges[b + 1])) / 2.0;
                    crate::masking::bark_from_hz(
                        centre * f64::from(cfg.sample_rate) / (2.0 * f64::from(block_size)),
                    )
                })
                .collect();
            geometry.push(Some(BandGeometry {
                block_size,
                coef_start: usize::from(cfg.coef_start(block_size)),
                coef_end: usize::from(cfg.coef_end(block_size)),
                edges,
                barks,
            }));
            idx = idx.saturating_add(1);
            if usize::from(idx) > 32 {
                break;
            }
        }
        Ok(Self {
            cfg: cfg.clone(),
            settings,
            writer,
            input: vec![Vec::new(); usize::from(cfg.channels)],
            input_base: 0,
            pushed: 0,
            encoded_frames: 0,
            prev_block_size: None,
            target_frame_bits,
            noise_spec,
            geometry,
            next_schedule: None,
        })
    }

    /// The stream configuration this encoder emits for.
    pub fn config(&self) -> &StreamConfig {
        &self.cfg
    }

    /// Append PCM (one slice per channel, equal lengths, ±1.0
    /// convention) and encode every frame that has become ready.
    ///
    /// # Errors
    ///
    /// [`EncodeError`] — the encoder is unusable after an error.
    pub fn push(&mut self, pcm: &[Vec<f64>]) -> Result<(), EncodeError> {
        if pcm.len() != self.input.len() {
            return Err(EncodeError::BadInput {
                what: "push: one slice per channel required",
            });
        }
        let len = pcm[0].len();
        if pcm.iter().any(|c| c.len() != len) {
            return Err(EncodeError::BadInput {
                what: "push: per-channel slices must have equal length",
            });
        }
        for (buf, chan) in self.input.iter_mut().zip(pcm.iter()) {
            buf.extend_from_slice(chan);
        }
        self.pushed += len as u64;
        // Frame k is ready once frame k+1's PCM is complete (the F1
        // pipeline needs the next frame's schedule, and the analysis
        // window reaches frame_length/2 past the frame end).
        let flen = u64::from(self.cfg.frame_length);
        let ready = self.pushed / flen;
        if ready >= 2 {
            let end = ready - 1;
            if end > self.encoded_frames {
                self.encode_batch(self.encoded_frames, end, false)?;
            }
        }
        Ok(())
    }

    /// Close the stream: zero-pad the input to whole frames, encode
    /// the tail, and return every §1 packet.
    ///
    /// # Errors
    ///
    /// [`EncodeError`].
    pub fn finish(mut self) -> Result<Vec<Vec<u8>>, EncodeError> {
        let flen = u64::from(self.cfg.frame_length);
        let total_frames = self.pushed.div_ceil(flen).max(1);
        // Pad so every frame's PCM and analysis lookahead exist.
        let need = (total_frames + 1) * flen;
        let pad = (need - self.pushed) as usize;
        for buf in &mut self.input {
            buf.extend(std::iter::repeat_n(0.0, pad));
        }
        self.pushed = need;
        if self.encoded_frames < total_frames {
            self.encode_batch(self.encoded_frames, total_frames, true)?;
        }
        Ok(self.writer.finish()?)
    }

    /// Input sample `abs` of channel `ch` (0 outside the pushed
    /// range).
    fn sample(&self, ch: usize, abs: i64) -> f64 {
        if abs < 0 {
            return 0.0;
        }
        let abs = abs as u64;
        if abs < self.input_base || abs >= self.pushed {
            return 0.0;
        }
        self.input[ch][(abs - self.input_base) as usize]
    }

    /// Drop input no analysis window can reach any more.
    fn drain_input(&mut self) {
        let flen = u64::from(self.cfg.frame_length);
        let keep_from = (self.encoded_frames * flen).saturating_sub(flen / 2);
        if keep_from > self.input_base {
            let drop = (keep_from - self.input_base) as usize;
            for buf in &mut self.input {
                buf.drain(..drop);
            }
            self.input_base = keep_from;
        }
    }

    /// The frame's block-size schedule (a list of size indices whose
    /// sizes sum to `frame_length`).
    fn schedule(&self, frame: u64) -> Vec<u8> {
        if !self.cfg.vbl_enabled || self.cfg.n_block_sizes <= 1 {
            return vec![0];
        }
        let split_index = match self.settings.blocks {
            BlockPolicy::Fixed(i) => return vec![i; 1usize << i],
            BlockPolicy::Pattern { indices, len } => {
                return indices[..usize::from(len).clamp(1, indices.len())].to_vec();
            }
            BlockPolicy::Auto => {
                // Deepest split considered: index 2 (quarter frame)
                // where the stream allows it, else 1.
                if self.cfg.n_block_sizes >= 4 {
                    2u8
                } else {
                    1u8
                }
            }
        };
        // Transient probe: max/min energy over 16 sub-windows of the
        // frame (channel mix).
        let flen = i64::from(self.cfg.frame_length);
        let base = frame as i64 * flen;
        let sub = usize::from(self.cfg.frame_length) / 16;
        let mut energies = [0.0f64; 16];
        for (w, e) in energies.iter_mut().enumerate() {
            let mut acc = 0.0;
            for i in 0..sub {
                let abs = base + (w * sub + i) as i64;
                for ch in 0..self.input.len() {
                    let v = self.sample(ch, abs);
                    acc += v * v;
                }
            }
            *e = acc / sub as f64;
        }
        let peak = energies.iter().cloned().fold(0.0, f64::max);
        let floor = energies.iter().cloned().fold(f64::INFINITY, f64::min);
        let transient = peak > 1e-9 && peak > 60.0 * (floor + 1e-12);
        if transient {
            vec![split_index; 1usize << split_index]
        } else {
            vec![0]
        }
    }

    /// Encode a contiguous run of ready frames `[start, end)` in one
    /// batch: all frames' analyses and block views are computed in
    /// parallel (frame-independent), then rate control / election /
    /// emission run frame by frame in order so bitstream state stays
    /// deterministic.
    fn encode_batch(&mut self, start: u64, end: u64, final_is_last: bool) -> Result<(), EncodeError> {
        debug_assert_eq!(start, self.encoded_frames);
        let count = (end - start) as usize;
        if count == 0 {
            return Ok(());
        }
        let last_frame = end - 1;
        let start_sched = match self.next_schedule.take() {
            Some(s) => s,
            None => self.schedule(start),
        };
        let mut scheds: Vec<Vec<u8>> = Vec::with_capacity(count + 1);
        scheds.push(start_sched);
        for frame in (start + 1)..=end {
            if frame == end && final_is_last {
                break;
            }
            let s = self.schedule(frame);
            scheds.push(s);
        }
        let frames: Vec<PreparedFrame> = {
        (start..end)
            .into_par_iter()
            .map(|k| {
                let off = (k - start) as usize;
                let sched = &scheds[off];
                let next_first = if final_is_last && k == last_frame {
                    None
                } else {
                    Some(scheds[off + 1][0])
                };
                let prev_before = if k == start {
                    self.prev_block_size
                } else {
                    let prev_sched = &scheds[off - 1];
                    let idx = *prev_sched.last().expect("schedule is non-empty");
                    self.cfg.block_size_for_index(idx)
                };
                let analysed = {
                    self.analyse_frame(k, sched, next_first, prev_before)
                };
                let want_joint = self.input.len() == 2
                    && match self.settings.stereo {
                        StereoMode::Independent => false,
                        StereoMode::Joint => true,
                        StereoMode::Auto => {
                            !{
                                self.noise_region_unbalanced(&analysed)
                            }
                        }
                    };
                let views = {
                    analysed
                        .iter()
                        .map(|(idx, specs)| self.build_views(*idx, specs, want_joint))
                        .collect()
                };
                PreparedFrame {
                    analysed,
                    views,
                    want_joint,
                }
            })
            .collect()
        };
        {
        for (off, k) in (start..end).enumerate() {
            let frame = &frames[off];
            let sched = &scheds[off];
            let last = final_is_last && k == last_frame;
            let next_first = if last { None } else { Some(scheds[off + 1][0]) };
            {
                self.encode_analysed_frame(k, frame, next_first)
            }?;
            self.encoded_frames = k + 1;
            let last_idx = *sched.last().expect("schedule is non-empty");
            self.prev_block_size = self.cfg.block_size_for_index(last_idx);
            self.next_schedule = if last {
                None
            } else {
                Some(scheds[off + 1].clone())
            };
        }
        Ok::<(), EncodeError>(())
        }?;
        self.drain_input();
        Ok(())
    }

    /// Analyse every block of frame `k`: the forward transform per
    /// channel (independent across channels), with the previous/next
    /// block sizes for the transition windows.
    fn analyse_frame(
        &self,
        k: u64,
        sched: &[u8],
        next_first: Option<u8>,
        prev_before: Option<u16>,
    ) -> Vec<(u8, Vec<Vec<f64>>)> {
        let flen = i64::from(self.cfg.frame_length);
        let mut pos = k as i64 * flen;
        let mut analysed: Vec<(u8, Vec<Vec<f64>>)> = Vec::with_capacity(sched.len());
        for (bi, &idx) in sched.iter().enumerate() {
            let m = i64::from(
                self.cfg
                    .block_size_for_index(idx)
                    .expect("schedule uses valid indices"),
            );
            let prev = if bi == 0 {
                prev_before.map(i64::from).unwrap_or(m)
            } else {
                i64::from(
                    self.cfg
                        .block_size_for_index(sched[bi - 1])
                        .expect("valid"),
                )
            };
            let next = sched
                .get(bi + 1)
                .map(|&i| i64::from(self.cfg.block_size_for_index(i).expect("valid")))
                .or_else(|| {
                    next_first.map(|i| i64::from(self.cfg.block_size_for_index(i).expect("valid")))
                })
                .unwrap_or(m);
            // 2M input window at [pos − M/2, pos + 3M/2), transition
            // windowed exactly as the synthesiser will window its
            // inverse. The channels are independent: evaluate them in
            // parallel and keep channel order in the result.
            let eval_channel = |ch: usize| -> Vec<f64> {
                let mut time: Vec<f64> = {
                    (0..2 * m)
                        .map(|n| self.sample(ch, pos - m / 2 + n))
                        .collect()
                };
                transition_window(&mut time, prev as usize, next as usize);
                forward_transform(&time)
            };
            let specs: Vec<Vec<f64>> = if self.input.len() == 2 {
                let (left, right) = rayon::join(|| eval_channel(0), || eval_channel(1));
                vec![left, right]
            } else {
                (0..self.input.len()).map(eval_channel).collect()
            };
            analysed.push((idx, specs));
            pos += m;
        }
        analysed
    }

    /// Rate-control, elect and emit one already-analysed frame.
    fn encode_analysed_frame(
        &mut self,
        k: u64,
        frame: &PreparedFrame,
        next_first: Option<u8>,
    ) -> Result<(), EncodeError> {
        let analysed = &frame.analysed;
        let views = &frame.views;
        // The frame's bit target. The §1 bounds are hard; the target
        // paces the stream at the configuration's average bits per
        // frame with a reservoir: the budget not spent by earlier
        // frames (or overspent) carries forward, so busy frames may
        // borrow up to one average frame and quiet frames hand their
        // surplus on — total rate lands at the nominal while the
        // per-frame allocation follows the material.
        let max_bits = self.writer.max_frame_bits().saturating_sub(8);
        let avg = self.target_frame_bits as i64;
        let planned = (k as i64 + 1) * avg;
        let credit = planned - self.writer.position() as i64;
        let target = (avg + credit.clamp(-avg / 2, avg)).clamp(avg / 4, max_bits as i64) as u64;

        // Candidates: envelope rule × stereo mode, each rate-controlled
        // to the same target; the lowest noise-to-mask cost wins.
        let allocations: Vec<Allocation> = match self.settings.allocation {
            Allocation::Adaptive => ADAPTIVE_BETAS
                .iter()
                .map(|&beta| Allocation::Masking { beta })
                .collect(),
            other => vec![other],
        };
        let stereo_modes: Vec<bool> = if self.input.len() == 2 {
            match self.settings.stereo {
                StereoMode::Independent => vec![false],
                StereoMode::Joint => vec![true],
                StereoMode::Auto if !frame.want_joint => vec![false],
                StereoMode::Auto => vec![false, true],
            }
        } else {
            vec![false]
        };
        let mut elected: Option<(FrameCost, Vec<EncBlockData>)> = None;
        let candidates: Vec<(Allocation, bool)> = allocations
            .iter()
            .flat_map(|&allocation| stereo_modes.iter().map(move |&joint| (allocation, joint)))
            .collect();
        let results: Vec<Result<Option<(FrameCost, Vec<EncBlockData>)>, EncodeError>> =
            {
                candidates
                    .par_iter()
                    .map(|&(allocation, joint)| {
                let prepared: Vec<PreparedBlock> = analysed
                    .iter()
                    .zip(views.iter())
                    .map(|((_, specs), view)| {
                        {
                            self.prepare_block(view, specs, allocation, joint)
                        }
                    })
                    .collect();
                let Some((_, blocks)) = {
                    self.rate_control(&prepared, target, max_bits, next_first)
                }?
                else {
                    return Ok(None);
                };
                let cost = {
                    frame_cost(&prepared, &blocks)
                };
                Ok(Some((cost, blocks)))
            })
            .collect()
            };
        {
            for result in results {
                let Some((cost, blocks)) = result? else {
                    continue;
                };
                let better = match &elected {
                    Some((c, _)) => cost.better_than(c),
                    None => true,
                };
                if better {
                    elected = Some((cost, blocks));
                }
            }
            Ok::<(), EncodeError>(())
        }?;
        let blocks = match elected {
            Some((cost, blocks)) => {
                let _ = cost;
                blocks
            }
            None => analysed
                .iter()
                .map(|(idx, specs)| silent_block(*idx, specs.len()))
                .collect(),
        };
        {
            self.writer.write_frame(&blocks, next_first)
        }?;
        Ok(())
    }

    /// Rate control for one candidate realisation: one shared gain
    /// offset over the per-block base gains, bisected to the finest
    /// setting whose frame fits `target` (bits(offset) is monotone
    /// non-increasing up to VLC granularity). `None` when even the
    /// coarsest realisation breaks the hard §1 bound.
    fn rate_control(
        &self,
        prepared: &[PreparedBlock],
        target: u64,
        max_bits: u64,
        next_first: Option<u8>,
    ) -> Result<Option<(u64, Vec<EncBlockData>)>, EncodeError> {
        let dead_zone = self.settings.dead_zone;
        let scratch_blocks = |prepared: &[PreparedBlock]| -> Vec<EncBlockData> {
            prepared
                .iter()
                .map(|p| EncBlockData {
                    size_index: p.size_index,
                    joint_stereo: p.joint_stereo,
                    total_gain: 1,
                    channels: (0..p.chans.len())
                        .map(|_| EncChannelData::default())
                        .collect(),
                })
                .collect()
        };
        let realise_into = |offset: i32, blocks: &mut Vec<EncBlockData>| {
            for (slot, p) in blocks.iter_mut().zip(prepared.iter()) {
                realise_block_into(p, offset, dead_zone, slot);
            }
        };
        let block_gain = |p: &PreparedBlock, offset: i32| -> u32 {
            let base = p
                .chans
                .iter()
                .flatten()
                .map(|c| c.base_gain)
                .max()
                .unwrap_or(64);
            ((base as i32 + offset).clamp(1, 250) as u32).max(p.min_gain)
        };
        let gain_key = |prepared: &[PreparedBlock], offset: i32| -> Vec<u32> {
            prepared.iter().map(|p| block_gain(p, offset)).collect()
        };
        struct Probe {
            key: Vec<u32>,
            bits: u64,
            offset: i32,
        }
        let mut probes: Vec<Probe> = Vec::new();
        // Two reusable realisation buffers: `cur` receives the current
        // probe, and `best` holds the winning probe's blocks. A fresh
        // probe that wins is handed over by swapping the two vectors
        // (no copy), so only the final winner's buffers survive the
        // call and per-probe allocations are paid once per candidate.
        let mut cur_blocks = scratch_blocks(prepared);
        let mut best_blocks = scratch_blocks(prepared);
        let eval = |probes: &mut Vec<Probe>,
                        cur: &mut Vec<EncBlockData>,
                        offset: i32,
                        limit: u64|
         -> Result<(usize, bool), EncodeError> {
            let key = gain_key(prepared, offset);
            if let Some(pos) = probes.iter().position(|p| p.key == key) {
                return Ok((pos, false));
            }
            realise_into(offset, cur);
            let bits = self
                .writer
                .trial_frame_bits_limited(cur, next_first, limit)?;
            probes.push(Probe { key, bits, offset });
            Ok((probes.len() - 1, true))
        };
        let (mut lo, mut hi) = (-80i32, 160i32);
        let (first, first_fresh) = eval(&mut probes, &mut cur_blocks, hi, max_bits)?;
        let coarse_bits = probes[first].bits;
        if coarse_bits > max_bits {
            return Ok(None);
        }
        debug_assert!(first_fresh);
        std::mem::swap(&mut cur_blocks, &mut best_blocks);
        let mut best_blocks_idx = Some(first);
        let mut best_bits = coarse_bits;
        let mut best_idx = first;
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            let (idx, fresh) = eval(&mut probes, &mut cur_blocks, mid, target)?;
            let bits = probes[idx].bits;
            if bits <= target {
                hi = mid;
                best_bits = bits;
                best_idx = idx;
                if fresh {
                    std::mem::swap(&mut cur_blocks, &mut best_blocks);
                    best_blocks_idx = Some(idx);
                } else if best_blocks_idx != Some(idx) {
                    // A duplicate gain key won without a fresh
                    // realisation; reconstruct its identical blocks.
                    realise_into(probes[idx].offset, &mut best_blocks);
                    best_blocks_idx = Some(idx);
                }
            } else {
                lo = mid;
            }
        }
        debug_assert_eq!(best_blocks_idx, Some(best_idx));
        Ok(Some((best_bits, best_blocks)))
    }

    /// Envelope + normalised spectra + base gain for one block
    /// (everything gain-offset-independent) under one envelope rule
    /// and stereo mode, from the block's shared (allocation- and
    /// stereo-view-independent) band analyses.
    fn build_views(&self, size_index: u8, specs: &[Vec<f64>], want_joint: bool) -> BlockViews {
        let geom = self.geometry[usize::from(size_index)]
            .as_ref()
            .expect("valid block size index");
        let analyse = |spec: &[f64]| -> Option<ChannelShared> {
            analyse_channel(geom, spec)
        };
        let independent: Vec<Option<ChannelShared>> = if specs.len() == 2 {
            let (a, b) = rayon::join(|| analyse(&specs[0]), || analyse(&specs[1]));
            vec![a, b]
        } else {
            specs.iter().map(|s| analyse(s)).collect()
        };
        let mut folded: Vec<Vec<f64>> = Vec::new();
        let mut joint: Vec<Option<ChannelShared>> = Vec::new();
        if want_joint && specs.len() == 2 {
            // §5 stereo fold (with the encoder-side halving), computed
            // once and shared by every joint allocation candidate.
            let mut mid = Vec::with_capacity(specs[0].len());
            let mut side = Vec::with_capacity(specs[0].len());
            {
                for (&l, &r) in specs[0].iter().zip(specs[1].iter()) {
                    mid.push((l + r) / 2.0);
                    side.push((l - r) / 2.0);
                }
            };
            let (m, s) = rayon::join(|| analyse(&mid), || analyse(&side));
            joint = vec![m, s];
            folded = vec![mid, side];
        }
        BlockViews {
            size_index,
            independent,
            folded,
            joint,
        }
    }

    fn prepare_block(
        &self,
        view: &BlockViews,
        specs: &[Vec<f64>],
        allocation: Allocation,
        joint: bool,
    ) -> PreparedBlock {
        let geom = self.geometry[usize::from(view.size_index)]
            .as_ref()
            .expect("valid block size index");
        let block_size = geom.block_size;
        let channels = specs.len();
        let joint = joint && channels == 2;
        let (used_specs, shared): (&[Vec<f64>], &[Option<ChannelShared>]) = if joint {
            (&view.folded, &view.joint)
        } else {
            (specs, &view.independent)
        };
        let mut chans = Vec::with_capacity(channels);
        for (spec, sh) in used_specs.iter().zip(shared.iter()) {
            chans.push(sh.as_ref().map(|s| {
                prepare_channel(
                    &self.cfg,
                    spec,
                    geom,
                    s,
                    &self.settings,
                    allocation,
                )
            }));
        }
        let peak = chans
            .iter()
            .flatten()
            .map(|c| c.peak)
            .fold(0.0f64, f64::max);
        let walk = self.noise_walk(block_size, &geom.edges, geom.coef_start, geom.coef_end);
        PreparedBlock {
            size_index: view.size_index,
            joint_stereo: joint,
            chans,
            min_gain: min_gain_for_peak(peak),
            edges: geom.edges.clone(),
            coef_start: geom.coef_start,
            walk,
        }
    }

    /// Whether any block's §2.1 noise region carries left and right
    /// at levels further apart than [`JOINT_NOISE_BALANCE_DB`]. A
    /// joint block's substituted bands are filled with independent
    /// noise in the sum and the difference channel, which the §5
    /// inverse spreads equally over left and right — each side then
    /// gets the *average* of the two levels (measured on the
    /// sandbox-encoded separated-stereo fixtures re-encoded: +3.4 /
    /// −1.1 dB in the noise region), so such frames stay independent.
    fn noise_region_unbalanced(&self, analysed: &[(u8, Vec<Vec<f64>>)]) -> bool {
        let limit = 10f64.powf(JOINT_NOISE_BALANCE_DB / 10.0);
        analysed.iter().any(|(idx, specs)| {
            let Some(block_size) = self.cfg.block_size_for_index(*idx) else {
                return false;
            };
            let coef_start = usize::from(self.cfg.coef_start(block_size));
            let coef_end = usize::from(self.cfg.coef_end(block_size));
            let Some(walk) = self.noise_walk(block_size, &[], coef_start, coef_end) else {
                return false;
            };
            let energy = |spec: &[f64]| -> f64 {
                walk.iter()
                    .map(|&(lo, hi)| {
                        spec[coef_start + lo..coef_start + hi]
                            .iter()
                            .map(|v| v * v)
                            .sum::<f64>()
                    })
                    .sum()
            };
            let (l, r) = (energy(&specs[0]), energy(&specs[1]));
            l > 0.0 && r > 0.0 && (l / r > limit || r / l > limit)
        })
    }

    /// The §2.1 walk of a block — the bands the encoder may
    /// substitute, `(lo, hi)` on the coded axis — when the stream
    /// carries the sub-stream and the setting is on.
    fn noise_walk(
        &self,
        block_size: u16,
        _edges: &[u16],
        coef_start: usize,
        _coef_end: usize,
    ) -> Option<Vec<(usize, usize)>> {
        if !self.settings.noise_substitution {
            return None;
        }
        let spec = self.noise_spec?;
        Some(
            crate::vendor_frame::noise_walk_bands_for(&self.cfg, block_size, &spec)
                .into_iter()
                .map(|(lo, hi)| {
                    (
                        usize::from(lo).max(coef_start) - coef_start,
                        usize::from(hi).max(coef_start) - coef_start,
                    )
                })
                .collect(),
        )
    }
}

/// How a noise-substituted band counts in the election cost, as a
/// fraction of its signal energy (encoder tuning): the decoder fills
/// it with noise at the right level, which is neither a hole (1.0)
/// nor a faithful reconstruction (0.0). The same figure is the
/// substitution threshold: a walk band whose coded reconstruction
/// leaves more than this fraction of its energy as error is
/// substituted.
const SUBSTITUTION_ERROR_WEIGHT: f64 = 0.25;

/// The left/right level difference in a block's §2.1 noise region
/// beyond which the joint stereo candidate is not offered (encoder
/// tuning; see `VendorEncoder::noise_region_unbalanced`).
const JOINT_NOISE_BALANCE_DB: f64 = 3.0;

/// The election cost of a realised frame (see [`frame_cost`]).
#[derive(Debug, Clone, Copy, PartialEq)]
struct FrameCost {
    /// Reconstruction noise energy **above the masking threshold**,
    /// summed over every coded channel and band — the audible part.
    audible: f64,
    /// Total reconstruction noise energy (the MSE).
    mse: f64,
}

impl FrameCost {
    /// The scalar the election minimises: the MSE, inflated by the
    /// fraction of it that is audible — `mse · (1 + audible/mse)^γ`
    /// with γ = [`AUDIBLE_FRACTION_EXPONENT`]. Two candidates whose
    /// noise is all masked compare by plain MSE; a candidate with a
    /// third of its noise above threshold must beat an all-masked
    /// one by ≈ 2.5 dB of MSE to win.
    fn scalar(&self) -> f64 {
        if self.mse <= 0.0 {
            return 0.0;
        }
        self.mse * (1.0 + self.audible / self.mse).powf(AUDIBLE_FRACTION_EXPONENT)
    }

    fn better_than(&self, other: &FrameCost) -> bool {
        self.scalar() < other.scalar()
    }
}

/// γ in the election scalar ([`FrameCost::scalar`]) — encoder
/// tuning, chosen on the r457 rate-matched sweep so that the flat
/// envelope keeps winning where it wins both SNR and noise-to-mask
/// (≤ 64 kbps) and the shaped envelopes take over where audibility
/// improves at a small SNR cost (128 kbps and above).
const AUDIBLE_FRACTION_EXPONENT: f64 = 2.0;

/// How far below the §4 Bark-spread masker curve the masking
/// threshold sits, in dB (the masker-to-threshold offset the patent
/// excerpt does not pin — encoder tuning; a single constant serves
/// every band since only the audibility test uses it, the envelope
/// shaping being relative).
const MASKING_OFFSET_DB: f64 = 10.0;

/// The election cost of a realised frame: over every coded channel
/// and band the reconstruction noise (the decode composition on the
/// coded axis, `q · w · step`, against the analysed spectrum) is
/// split into the part above the band's masking threshold — the
/// Bark-spread curve over the band energies at the patent slopes,
/// [`MASKING_OFFSET_DB`] down — and the total; [`FrameCost::scalar`]
/// folds the two into the number the election minimises.
fn frame_cost(prepared: &[PreparedBlock], blocks: &[EncBlockData]) -> FrameCost {
    let offset = 10f64.powf(-MASKING_OFFSET_DB / 10.0);
    let mut cost = FrameCost {
        audible: 0.0,
        mse: 0.0,
    };
    for (prep, block) in prepared.iter().zip(blocks.iter()) {
        let divisor = total_gain_multiplier(block.total_gain.max(1)) * ABS_SCALE;
        let sub_scale = SUBSTITUTION_ERROR_WEIGHT.sqrt();
        let bands = prep.edges.len() - 1;
        for (chan, enc) in prep.chans.iter().zip(block.channels.iter()) {
            let Some(chan) = chan else { continue };
            // Fast path for the common no-substitution block: the coded
            // coefficients line up one-to-one with the envelope-normalised
            // bins, so the band loop is a pair of contiguous slices with
            // the same floating-point expression order as the general
            // iterator form.
            if prep.walk.is_none()
                && enc.noise_flags.is_empty()
                && enc.coefficients.len() == chan.normalised.len()
                && chan.weights.len() == chan.normalised.len()
            {
                let norm = &chan.normalised;
                let weights = &chan.weights;
                let coeffs = &enc.coefficients;
                for b in 0..bands {
                    let lo = usize::from(prep.edges[b]).max(prep.coef_start) - prep.coef_start;
                    let hi = usize::from(prep.edges[b + 1])
                        .min(prep.coef_start + norm.len())
                        .saturating_sub(prep.coef_start);
                    if lo >= hi {
                        continue;
                    }
                    let mut noise = 0.0f64;
                    if enc.coded {
                        for ((&x, &w), &q) in norm[lo..hi]
                            .iter()
                            .zip(weights[lo..hi].iter())
                            .zip(coeffs[lo..hi].iter())
                        {
                            let err = (x - f64::from(q) * divisor) * w;
                            noise += err * err;
                        }
                    } else {
                        for (&x, &w) in norm[lo..hi].iter().zip(weights[lo..hi].iter()) {
                            let err = x * w;
                            noise += err * err;
                        }
                    }
                    let threshold = chan.band_threshold[b] * offset * (hi - lo) as f64;
                    cost.audible += (noise - threshold).max(0.0);
                    cost.mse += noise;
                }
                continue;
            }
            // The coded axis with the substituted bins restored as
            // `None`: consumed on the fly from the emitted coefficient
            // stream (flagged walk bands skip their bins).
            let mut src = enc.coefficients.iter();
            let walk = prep.walk.as_deref();
            let mut wp = 0usize;
            let mut k_cursor = 0usize;
            for b in 0..bands {
                let lo = usize::from(prep.edges[b]).max(prep.coef_start) - prep.coef_start;
                let hi = usize::from(prep.edges[b + 1])
                    .min(prep.coef_start + chan.normalised.len())
                    .saturating_sub(prep.coef_start);
                if lo >= hi {
                    continue;
                }
                // Any gap before this band consumes coefficients in
                // order (edges are a partition, so none in practice).
                while k_cursor < lo {
                    let _ = src.next();
                    k_cursor += 1;
                }
                let mut noise = 0.0;
                for k in lo..hi {
                    let flagged = walk.is_some_and(|walk| {
                        while wp < walk.len() && k >= walk[wp].1 {
                            wp += 1;
                        }
                        wp < walk.len()
                            && enc.noise_flags.get(wp).copied().unwrap_or(false)
                            && k >= walk[wp].0
                    });
                    let err = if flagged {
                        // A substituted bin: the decoder fills it with
                        // noise at the band's level — counted at
                        // SUBSTITUTION_ERROR_WEIGHT of the signal
                        // energy rather than as a hole.
                        chan.normalised[k] * chan.weights[k] * sub_scale
                    } else {
                        let q = if enc.coded {
                            f64::from(src.next().copied().unwrap_or(0))
                        } else {
                            0.0
                        };
                        (chan.normalised[k] - q * divisor) * chan.weights[k]
                    };
                    noise += err * err;
                }
                k_cursor = hi;
                let threshold = chan.band_threshold[b] * offset * (hi - lo) as f64;
                cost.audible += (noise - threshold).max(0.0);
                cost.mse += noise;
            }
        }
    }
    cost
}

/// The smallest gain in `[1, 250]` whose escape ceiling
/// (`2^w_lvl(g) - 1`) admits `peak` under the decode composition —
/// the floor that keeps the rate loop's "finer" direction from
/// clipping the loudest coefficients.
fn min_gain_for_peak(peak: f64) -> u32 {
    if peak <= 0.0 {
        return 1;
    }
    for g in 1..=250u32 {
        let ceiling = ((1i64 << escape_level_width(g)) - 1) as f64;
        if peak / (total_gain_multiplier(g) * ABS_SCALE.abs()) <= ceiling {
            return g;
        }
    }
    250
}

/// A block after analysis, before gain-offset realisation.
#[derive(Debug, Clone)]
struct PreparedBlock {
    size_index: u8,
    joint_stereo: bool,
    chans: Vec<Option<PreparedChannel>>,
    /// Smallest B1 gain whose escape-level ceiling admits the
    /// block's peak |q| (the level literal is `w_lvl(g)` bits, so a
    /// finer gain must never push the peak past `2^w_lvl - 1`).
    min_gain: u32,
    /// The block's exponent-band partition (bin edges).
    edges: Vec<u16>,
    /// First coded bin (§0.3).
    coef_start: usize,
    /// The §2.1 walk on the coded axis (`(lo, hi)` per walked band),
    /// when the encoder may substitute.
    walk: Option<Vec<(usize, usize)>>,
}

/// A channel with signal: its envelope and envelope-normalised
/// coded-axis spectrum.
#[derive(Debug, Clone)]
struct PreparedChannel {
    /// The envelope to emit: §3 exponents, or the §3.1 indices whose
    /// decoder-exact envelope `weights` carries.
    envelope: EncEnvelope,
    /// `spec[k] / w_band[k]` over the coded axis.
    normalised: Vec<f64>,
    /// Heuristic B1 gain putting the peak |q| at the target.
    base_gain: u32,
    /// Peak |spec / w| over the coded axis.
    peak: f64,
    /// The band weights on the coded axis (`w_band[k]`).
    weights: Vec<f64>,
    /// Per band, the masking-threshold power per coefficient (the
    /// Bark-spread curve over the band energies, patent slopes) the
    /// election cost divides the reconstruction noise by.
    band_threshold: Arc<Vec<f64>>,
}

/// The anchor exponent the loudest band sits at (inside both the
/// staged ladder's 113 entries and the v1 base field's range).
pub const ENVELOPE_ANCHOR: i32 = 40;
/// How far below the anchor a band's exponent may fall — 24 steps
/// (30 dB). Measured against the black-box reference decoder
/// (crafted single-coefficient frames sweeping the band exponent
/// with the anchor pinned): the per-band weight laws agree within
/// 0.4 dB down to 24 steps below the anchor, then diverge sharply
/// (the reference decays ~5 dB faster by 40 steps and saturates,
/// and clamps below exponent 0), so the encoder keeps every emitted
/// exponent inside the well-matched regime — quieter bands spend a
/// few more bits instead of landing in the divergent region.
pub const ENVELOPE_RANGE: i32 = 24;

/// A channel's shared per-block analysis: band RMS, masking curve and
/// the per-band threshold powers. Independent of the allocation rule
/// and (per stereo view) shared across every allocation candidate.
#[derive(Debug, Clone)]
struct ChannelShared {
    rms: Vec<f64>,
    rms_max: f64,
    curve: Vec<f64>,
    band_threshold: Arc<Vec<f64>>,
}

/// Per-block spectra views and their shared analyses: the independent
/// channels plus (when a joint candidate is considered) the §5 folded
/// mid/side spectra.
struct BlockViews {
    size_index: u8,
    independent: Vec<Option<ChannelShared>>,
    folded: Vec<Vec<f64>>,
    joint: Vec<Option<ChannelShared>>,
}

/// A ready frame after parallel pre-analysis: its per-block spectra and
/// block views, plus whether joint stereo is still in play.
struct PreparedFrame {
    analysed: Vec<(u8, Vec<Vec<f64>>)>,
    views: Vec<BlockViews>,
    want_joint: bool,
}

/// Compute the allocation-independent band statistics of one spectrum
/// (silent channels yield `None`: F2 = 0).
fn analyse_channel(geom: &BandGeometry, spec: &[f64]) -> Option<ChannelShared> {
    let edges = &geom.edges;
    let coef_start = geom.coef_start;
    let coef_end = geom.coef_end;
    let bands = edges.len() - 1;
    // Per-band RMS over the coded range.
    let (rms, rms_max) = {
        let mut rms = vec![0.0f64; bands];
        for (b, r) in rms.iter_mut().enumerate() {
            let lo = usize::from(edges[b]).max(coef_start);
            let hi = usize::from(edges[b + 1]).min(coef_end);
            if lo >= hi {
                continue;
            }
            let e: f64 = spec[lo..hi].iter().map(|v| v * v).sum();
            *r = (e / (hi - lo) as f64).sqrt();
        }
        let rms_max = rms.iter().cloned().fold(0.0, f64::max);
        (rms, rms_max)
    };
    if rms_max <= 1e-12 {
        return None; // silent channel: F2 = 0
    }

    // The §4 masking curve over the band energies: every band's
    // per-coefficient level (dB) spread across the Bark axis at the
    // patent slopes, combined by maximum. Silent bands sit far below
    // every masker.
    let (curve, band_threshold): (Vec<f64>, Arc<Vec<f64>>) =
        {
            let levels: Vec<f64> = rms
                .iter()
                .map(|r| 20.0 * (r.max(rms_max * 1e-6)).log10())
                .collect();
            let curve = crate::masking::spread_masking(
                &levels,
                &geom.barks,
                crate::masking::SpreadingSlopes::PATENT,
            );
            let band_threshold = Arc::new(curve.iter().map(|m| 10f64.powf(m / 10.0)).collect());
            (curve, band_threshold)
        };
    Some(ChannelShared {
        rms,
        rms_max,
        curve,
        band_threshold,
    })
}

fn prepare_channel(
    cfg: &StreamConfig,
    spec: &[f64],
    geom: &BandGeometry,
    shared: &ChannelShared,
    settings: &EncoderSettings,
    allocation: Allocation,
) -> PreparedChannel {
    {
        prepare_channel_inner(cfg, spec, geom, shared, settings, allocation)
    }
}

#[allow(unsafe_code)]
fn prepare_channel_inner(
    cfg: &StreamConfig,
    spec: &[f64],
    geom: &BandGeometry,
    shared: &ChannelShared,
    settings: &EncoderSettings,
    allocation: Allocation,
) -> PreparedChannel {
    let block_size = geom.block_size;
    let edges = &geom.edges;
    let coef_start = geom.coef_start;
    let coef_end = geom.coef_end;
    let target_peak_q = settings.target_peak_q;
    let anchor = settings.envelope_anchor;
    let range = settings.envelope_range;
    let floor = anchor - range;
    let bands = edges.len() - 1;
    let rms = &shared.rms;
    let rms_max = shared.rms_max;
    let curve = &shared.curve;
    let band_threshold = Arc::clone(&shared.band_threshold);

    // The per-band weight target the exponents follow (module docs
    // and [`Allocation`]): band RMS, the masking curve partially
    // whitened by β (energy weights 10^(m/10) raised to β, back in
    // the amplitude domain: 10^(m·β/20)), or flat.
    let (target, _target_max, exponents) = {
    let target: Vec<f64> = match allocation {
        Allocation::Rms => rms.to_vec(),
        Allocation::Flat => vec![rms_max; bands],
        Allocation::Masking { beta } => {
            let beta = beta.clamp(0.0, 1.0);
            curve.iter().map(|m| 10f64.powf(m * beta / 20.0)).collect()
        }
        Allocation::Adaptive => unreachable!("expanded to its candidates by the frame loop"),
    };
    let target_max = target.iter().cloned().fold(0.0, f64::max).max(1e-300);
    let exponents = {
    let mut exponents = Vec::with_capacity(bands);
    let mut prev: Option<i32> = None;
    for (b, t) in target.iter().enumerate() {
        let rel = if *t > 0.0 && rms[b] > 0.0 {
            (16.0 * (t / target_max).log10()).round() as i32
        } else {
            -range
        };
        let mut e = (anchor + rel).clamp(floor, anchor);
        if let Some(p) = prev {
            e = e.clamp(p - 60, p + 60);
        } else if cfg.version == crate::header::Version::V1 {
            e = e.clamp(10, 41);
        }
        exponents.push(e);
        prev = Some(e);
    }
    exponents
    };
    (target, target_max, exponents)
    };

    // Envelope-normalised spectrum over the coded axis, using the
    // decoder's own weight function: the §3 band weights of the
    // exponents (built directly from the block geometry's band edges,
    // with no full-length scratch), or — on a §3.1 stream — the
    // decoder-exact envelope of the ten indices fitted to the same
    // per-band target (`W[i] / max W`, the role the band weight plays
    // there).
    let (envelope, normalised, weights, base_gain, peak) =
        {
            let n_coded = coef_end - coef_start;
            let (envelope, weights, mut normalised) = if cfg.exp_vlc {
                let mut weights = vec![1.0f64; n_coded];
                if !exponents.is_empty() {
                    let e_max = exponents.iter().copied().max().unwrap_or(0);
                    for (b, pair) in edges.windows(2).enumerate() {
                        let lo = usize::from(pair[0]).max(coef_start);
                        let hi = usize::from(pair[1]).min(coef_end);
                        if lo >= hi {
                            continue;
                        }
                        let e = exponents.get(b).copied().unwrap_or(e_max);
                        let weight = crate::vendor_decode::envelope_weight(e - e_max);
                        for slot in &mut weights[lo - coef_start..hi - coef_start] {
                            *slot = weight;
                        }
                    }
                }
                (
                    EncEnvelope::Exponents(exponents),
                    weights,
                    vec![0.0f64; n_coded],
                )
            } else {
                let n = usize::from(block_size);
                let mut per_bin = vec![0.0f64; n];
                for b in 0..bands {
                    let lo = usize::from(edges[b]);
                    let hi = usize::from(edges[b + 1]).min(n);
                    for slot in &mut per_bin[lo..hi] {
                        *slot = target[b];
                    }
                }
                let grid = usize::from(cfg.lsp_grid_len(block_size));
                let (indices, env) =
                    crate::lsp_analysis::fit_lsp_envelope(&per_bin, coef_start, coef_end, grid);
                let inv_max = 1.0 / f64::from(env.max);
                let weights: Vec<f64> = env
                    .weights
                    .iter()
                    .map(|&w| f64::from(w) * inv_max)
                    .collect();
                let weights = weights[coef_start..coef_end].to_vec();
                (
                    EncEnvelope::Lsp(indices),
                    weights,
                    vec![0.0f64; n_coded],
                )
            };
            let spec_coded = &spec[coef_start..coef_end];
            let mut peak = 0.0f64;
            #[cfg(target_arch = "x86_64")]
            {
                if n_coded >= 4 && is_x86_feature_detected!("avx2") {
                    // SAFETY: AVX2 availability checked just above.
                    peak = unsafe { normalise_avx2(spec_coded, &weights, &mut normalised) };
                } else {
                    for i in 0..n_coded {
                        let v = spec_coded[i] / weights[i];
                        normalised[i] = v;
                        peak = peak.max(v.abs());
                    }
                }
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                for i in 0..n_coded {
                    let v = spec_coded[i] / weights[i];
                    normalised[i] = v;
                    peak = peak.max(v.abs());
                }
            }

            // Base gain: peak |q| ≈ target under the decode composition
            // |spec| = |q| · w · 10^((g − 64)/20) · |ABS_SCALE|.
            let base_gain = if peak > 0.0 {
                let mult = peak / (target_peak_q * ABS_SCALE.abs());
                (64.0 + 20.0 * mult.log10()).round().clamp(1.0, 250.0) as u32
            } else {
                64
            };
            (envelope, normalised, weights, base_gain, peak)
        };
    PreparedChannel {
        envelope,
        normalised,
        base_gain,
        peak,
        weights,
        band_threshold,
    }
}

/// The F4 gain reproducing a band's RMS under the measured level law
/// (`rms = 10^((G − 64)/20) · w · |ABS_SCALE|`, inverted on the
/// envelope-normalised RMS), clamped to the wire range.
fn noise_gain_for_rms(normalised_rms: f64) -> i32 {
    if normalised_rms <= 0.0 {
        return -19;
    }
    (64.0 + 20.0 * (normalised_rms / ABS_SCALE.abs()).log10())
        .round()
        .clamp(-19.0, 108.0) as i32
}

/// Realise a prepared block at a gain offset: round the normalised
/// spectra with the block's B1 gain, clamping |q| to the escape
/// ceiling of the gain's level-width tier; with a §2.1 walk, walk
/// bands that quantised to nothing but carry signal are flagged and
/// sent as their gain (their bins leave the coefficient axis).
fn realise_block_into(
    prep: &PreparedBlock,
    offset: i32,
    dead_zone: f64,
    out: &mut EncBlockData,
) {
    {
        realise_block_into_inner(prep, offset, dead_zone, out)
    }
}

/// Quantise one channel's normalised spectrum exactly as
/// `(x.abs() + 0.5 - dead_zone).floor().max(0.0) as i64` clamped to
/// `ceiling`, signed by `x < 0.0`, into `out` (keeping its
/// allocation), and report whether any bin is nonzero.
#[allow(unsafe_code)]
fn quantise_channel_into(
    normalised: &[f64],
    divisor: f64,
    dead_zone: f64,
    ceiling: i64,
    out: &mut Vec<i32>,
) -> bool {
    out.clear();
    let n = normalised.len();
    if out.capacity() < n {
        out.reserve_exact(n);
    }
    let mut any = false;
    #[cfg(target_arch = "x86_64")]
    {
        if n >= 4 && is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 availability checked just above; `out` is
            // empty with capacity at least `n`.
            unsafe {
                quantise_avx2(normalised, divisor, dead_zone, ceiling, out, &mut any);
            }
            return any;
        }
    }
    for &v in normalised {
        out.push(quantise_scalar(v, divisor, dead_zone, ceiling, &mut any));
    }
    any
}

/// Four-lane AVX2 divide of `spec` by the per-bin band weights with
/// the peak |quotient| accumulated in the same pass: per-lane IEEE
/// binary64 `divpd` (same result as scalar `/`, no FMA) and a
/// NaN-ignoring maximum matching `f64::max`. Returns the peak |q| over
/// the whole slice, including the scalar tail.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[allow(unsafe_code)]
unsafe fn normalise_avx2(spec: &[f64], weights: &[f64], out: &mut [f64]) -> f64 {
    use std::arch::x86_64::*;

    let n = spec.len();
    debug_assert_eq!(weights.len(), n);
    debug_assert_eq!(out.len(), n);
    let full = n & !3usize;
    let sign_bit = _mm256_set1_pd(-0.0);
    let zero = _mm256_setzero_pd();
    let mut maxv = zero;
    unsafe {
        let sp = spec.as_ptr();
        let wp = weights.as_ptr();
        let dp = out.as_mut_ptr();
        let mut i = 0usize;
        while i < full {
            let s = _mm256_loadu_pd(sp.add(i));
            let w = _mm256_loadu_pd(wp.add(i));
            let v = _mm256_div_pd(s, w);
            _mm256_storeu_pd(dp.add(i), v);
            let av = _mm256_andnot_pd(sign_bit, v);
            // `f64::max(acc, x)` ignores NaN; maxpd with a second NaN
            // returns that NaN, so mask non-ordered lanes to zero
            // (the accumulator starts at and stays non-negative).
            let ord = _mm256_cmp_pd(av, av, _CMP_ORD_Q);
            let safe = _mm256_and_pd(av, ord);
            maxv = _mm256_max_pd(maxv, safe);
            i += 4;
        }
    }
    let mut lanes = [0.0f64; 4];
    #[allow(unsafe_code)]
    unsafe {
        _mm256_storeu_pd(lanes.as_mut_ptr(), maxv);
    }
    let mut peak = lanes[0].max(lanes[1]).max(lanes[2]).max(lanes[3]);
    let mut i = full;
    while i < n {
        let v = spec[i] / weights[i];
        out[i] = v;
        peak = peak.max(v.abs());
        i += 1;
    }
    peak
}

#[inline]
fn quantise_scalar(
    v: f64,
    divisor: f64,
    dead_zone: f64,
    ceiling: i64,
    any: &mut bool,
) -> i32 {
    let x = v / divisor;
    let q = (x.abs() + 0.5 - dead_zone).floor().max(0.0) as i64;
    let q = q.min(ceiling) as i32 * if x < 0.0 { -1 } else { 1 };
    *any |= q != 0;
    q
}

/// Four-lane AVX2 realisation of [`quantise_scalar`]: every lane
/// performs the same IEEE binary64 operations in the same order
/// (`div`, `+0.5`, `-dead_zone`, floor, clamp, truncate, sign), with
/// no FMA contraction, so results are bit-identical to the scalar
/// path. The ceiling is the escape-level maximum (`<= 8191`), so the
/// clamped value always converts to a positive i32 exactly.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[allow(unsafe_code)]
unsafe fn quantise_avx2(
    normalised: &[f64],
    divisor: f64,
    dead_zone: f64,
    ceiling: i64,
    out: &mut Vec<i32>,
    any: &mut bool,
) {
    use std::arch::x86_64::*;

    let n = normalised.len();
    let full = n & !3usize;
    unsafe {
    let src = normalised.as_ptr();
    let dst = out.as_mut_ptr();
    let div = _mm256_set1_pd(divisor);
    let half = _mm256_set1_pd(0.5);
    let dead = _mm256_set1_pd(dead_zone);
    let zero = _mm256_setzero_pd();
    let ceil = _mm256_set1_pd(ceiling as f64);
    let sign_bit = _mm256_set1_pd(-0.0);
    let int_zero = _mm_setzero_si128();
    let mut anyv = int_zero;
    let mut i = 0usize;
    while i < full {
        let v = _mm256_loadu_pd(src.add(i));
        let x = _mm256_div_pd(v, div);
        let absx = _mm256_andnot_pd(sign_bit, x);
        let t = _mm256_add_pd(absx, half);
        let t = _mm256_sub_pd(t, dead);
        let t = _mm256_round_pd(t, _MM_FROUND_TO_NEG_INF | _MM_FROUND_NO_EXC);
        // `f64::max(0.0)` maps NaN to 0.0; ordered-mask does that
        // before `maxpd(_, +0.0)` clamps negatives.
        let ordered = _mm256_cmp_pd(t, t, _CMP_ORD_Q);
        let t = _mm256_and_pd(t, ordered);
        let t = _mm256_max_pd(t, zero);
        let t = _mm256_min_pd(t, ceil);
        let neg = _mm256_cmp_pd(x, zero, _CMP_LT_OQ);
        let signed = _mm256_xor_pd(t, _mm256_and_pd(neg, sign_bit));
        let q = _mm256_cvttpd_epi32(signed);
        anyv = _mm_or_si128(anyv, q);
        _mm_storeu_si128(dst.add(i) as *mut __m128i, q);
        i += 4;
    }
    if _mm_movemask_epi8(_mm_cmpeq_epi32(anyv, int_zero)) != 0xffff {
        *any = true;
    }
    out.set_len(full);
    }
    let mut idx = full;
    while idx < n {
        out.push(quantise_scalar(normalised[idx], divisor, dead_zone, ceiling, any));
        idx += 1;
    }
}

/// Reuse a scratch envelope slot: exponents/LSP copy into the
/// existing allocation instead of cloning a fresh `Vec` every trial.
fn set_envelope(dst: &mut Option<EncEnvelope>, src: &EncEnvelope) {
    match (dst.as_mut(), src) {
        (Some(EncEnvelope::Exponents(d)), EncEnvelope::Exponents(s)) => d.clone_from(s),
        (Some(EncEnvelope::Lsp(d)), EncEnvelope::Lsp(s)) => *d = *s,
        _ => *dst = Some(src.clone()),
    }
}

fn realise_block_into_inner(
    prep: &PreparedBlock,
    offset: i32,
    dead_zone: f64,
    out: &mut EncBlockData,
) {
    let base = prep
        .chans
        .iter()
        .flatten()
        .map(|c| c.base_gain)
        .max()
        .unwrap_or(64);
    let gain = ((base as i32 + offset).clamp(1, 250) as u32).max(prep.min_gain);
    let ceiling = (1i64 << escape_level_width(gain)) - 1;
    let divisor = total_gain_multiplier(gain) * ABS_SCALE;
    if out.channels.len() < prep.chans.len() {
        out.channels
            .resize_with(prep.chans.len(), EncChannelData::default);
    }
    let mut any_nonzero = false;
    for (ch, prepared) in out.channels.iter_mut().zip(prep.chans.iter()) {
        let Some(p) = prepared else {
            *ch = EncChannelData::default();
            continue;
        };
        let EncChannelData {
            coded,
            envelope,
            noise_flags,
            noise_gains,
            coefficients,
        } = ch;
        let mut any = quantise_channel_into(
            &p.normalised,
            divisor,
            dead_zone,
            ceiling,
            coefficients,
        );
        let mut substituted = false;
        // §2.1 election by cost: a walk band is substituted when coding
        // it recovers less than `1 − SUBSTITUTION_ERROR_WEIGHT` of its
        // energy — the coded reconstruction (a hole, or a few isolated
        // ±1s standing in for noise) is then worse than the noise fill
        // the decoder can put there, and cheaper too.
        if let Some(walk) = prep.walk.as_ref() {
            // Flags are elected top-down and kept as a suffix of the
            // walk: once a band is coded, every band below it is coded
            // too, so no coded coefficient ever follows a flagged band
            // (the reference decoder places coefficients after a
            // flagged band two bins off — a quirk the suffix form never
            // exercises).
            noise_flags.clear();
            noise_flags.resize(walk.len(), false);
            let mut suffix = true;
            for (b, &(lo, hi)) in walk.iter().enumerate().rev() {
                let energy: f64 = p.normalised[lo..hi].iter().map(|v| v * v).sum();
                let coded_error: f64 = p.normalised[lo..hi]
                    .iter()
                    .zip(coefficients[lo..hi].iter())
                    .map(|(x, &q)| {
                        let e = x - f64::from(q) * divisor;
                        e * e
                    })
                    .sum();
                let flag = suffix
                    && lo < hi
                    && energy > 0.0
                    && coded_error > SUBSTITUTION_ERROR_WEIGHT * energy;
                suffix &= flag;
                noise_flags[b] = flag;
            }
            noise_gains.clear();
            // The decoder scales flagged band `k` by
            // `F(gain_k) · ratio_k` on the per-bin envelope,
            // `ratio_k = sqrt(P_k / P_last)` with `P` the band's mean
            // squared envelope and `P_last` the last flagged band's
            // (§2.1 / §3.1 normalisers): the band's level is
            // `F(gain_k) · ratio_k · rms(w)`, so the gain carries
            // `target / ratio_k` where `target = rms(spec) / rms(w)`.
            let mean_sq = |lo: usize, hi: usize| -> f64 {
                p.weights[lo..hi].iter().map(|w| w * w).sum::<f64>() / (hi - lo) as f64
            };
            let p_last = walk
                .iter()
                .zip(noise_flags.iter())
                .filter(|&(&(lo, hi), &f)| f && lo < hi)
                .map(|(&(lo, hi), _)| mean_sq(lo, hi))
                .next_back()
                .unwrap_or(0.0);
            for (&(lo, hi), &flag) in walk.iter().zip(noise_flags.iter()) {
                if !flag {
                    continue;
                }
                let spec_energy: f64 = p.normalised[lo..hi]
                    .iter()
                    .zip(p.weights[lo..hi].iter())
                    .map(|(v, w)| (v * w) * (v * w))
                    .sum();
                let w_energy: f64 = p.weights[lo..hi].iter().map(|w| w * w).sum();
                let p_k = mean_sq(lo, hi);
                let ratio = if p_last > 0.0 && p_k > 0.0 {
                    (p_k / p_last).sqrt()
                } else {
                    1.0
                };
                let rms = if w_energy > 0.0 {
                    (spec_energy / w_energy).sqrt() / ratio
                } else {
                    0.0
                };
                let mut gain = noise_gain_for_rms(rms);
                if let Some(&prev) = noise_gains.last() {
                    gain = gain.clamp(prev - 18, prev + 18);
                }
                noise_gains.push(gain);
            }
            if noise_gains.is_empty() {
                noise_flags.clear();
            } else {
                substituted = true;
                // Drop the flagged bins from the coefficient axis in
                // place (walk bands are ascending and disjoint).
                let len = coefficients.len();
                let mut cursor = 0usize;
                let mut dst = 0usize;
                for (&(lo, hi), &flag) in walk.iter().zip(noise_flags.iter()) {
                    if !flag {
                        continue;
                    }
                    if cursor < lo {
                        coefficients.copy_within(cursor..lo, dst);
                        dst += lo - cursor;
                    }
                    cursor = hi;
                }
                if cursor < len {
                    coefficients.copy_within(cursor..len, dst);
                    dst += len - cursor;
                }
                coefficients.truncate(dst);
                any = true;
            }
        } else {
            noise_flags.clear();
            noise_gains.clear();
        }
        let has_coeff = if substituted {
            coefficients.iter().any(|&q| q != 0)
        } else {
            any
        };
        any_nonzero |= has_coeff;
        if any {
            *coded = true;
            set_envelope(envelope, &p.envelope);
        } else {
            *coded = false;
            *envelope = None;
            coefficients.clear();
        }
    }
    out.channels.truncate(prep.chans.len());
    // A block whose coded channels quantised to nothing (a bit-starved
    // realisation, or flagged bands only) carries the smallest total
    // gain: on noise-enabled streams every coded bin is dithered at
    // `0.02 · F(total_gain)` (the staged §2.1 law, which the decoder
    // reproduces), so a coarse gain on an all-zero block would be
    // decoded as loud noise rather than silence. Flagged bands are
    // unaffected — their level is their own F4 gain.
    out.size_index = prep.size_index;
    out.joint_stereo = prep.joint_stereo;
    out.total_gain = if any_nonzero { gain } else { 1 };
}

/// The all-uncoded fallback (rate control found nothing feasible).
fn silent_block(size_index: u8, channels: usize) -> EncBlockData {
    EncBlockData {
        size_index,
        joint_stereo: false,
        total_gain: 1,
        channels: (0..channels)
            .map(|_| EncChannelData {
                coded: false,
                envelope: None,
                noise_flags: Vec::new(),
                noise_gains: Vec::new(),
                coefficients: Vec::new(),
            })
            .collect(),
    }
}

/// Forward lapped transform (bare cosine bank), the mirror of
/// `vendor_decode::inverse_transform`: the fast staged-set path where
/// the size is typed, a direct evaluation of the same oddly-stacked
/// basis otherwise.
pub(crate) fn forward_transform(windowed: &[f64]) -> Vec<f64> {
    let mut out = Vec::new();
    forward_transform_into(windowed, &mut out);
    out
}

/// Forward transform into a reusable output buffer, mirroring
/// [`crate::vendor_decode::inverse_transform_into`].
pub(crate) fn forward_transform_into(windowed: &[f64], out: &mut Vec<f64>) {
    let two_m = windowed.len();
    let m = two_m / 2;
    if let Ok(bs) = crate::block::BlockSize::from_samples(m as u16) {
        let mlt = crate::mlt::Mlt::new(bs);
        mlt.forward_into(windowed, out)
            .expect("length matches by construction");
        return;
    }
    out.clear();
    out.resize(m, 0.0);
    for (k, slot) in out.iter_mut().enumerate() {
        let mut acc = 0.0;
        for (n, &x) in windowed.iter().enumerate() {
            let angle = std::f64::consts::PI / m as f64
                * (n as f64 + 0.5 + m as f64 / 2.0)
                * (k as f64 + 0.5);
            acc += x * angle.cos();
        }
        *slot = acc;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::header::Version;
    use crate::packet::PacketAssembler;
    use crate::vendor_decode::BlockSynth;
    use crate::vendor_frame::FrameParser;

    /// Decode packets with the crate's own chain (mirroring the
    /// vendor test harness) into per-channel PCM.
    fn decode_packets(cfg: &StreamConfig, packets: &[Vec<u8>]) -> Vec<Vec<f64>> {
        let mut asm = PacketAssembler::new(cfg);
        for p in packets {
            asm.push_packet(p).unwrap();
        }
        let stream = asm.finish();
        let body_starts: Vec<u64> = stream.packets.iter().map(|p| p.body_start_bit).collect();
        let mut parser = FrameParser::new(cfg, &body_starts);
        let mut synth = BlockSynth::new(cfg);
        let mut pcm: Vec<Vec<f64>> = vec![Vec::new(); usize::from(cfg.channels)];
        let mut cursor = stream.packets[0].frames_start_bit();
        for (i, rec) in stream.packets.iter().enumerate() {
            if cursor != rec.frames_start_bit() {
                cursor = rec.frames_start_bit();
                parser.raise_latch();
            }
            let mut reader = stream.reader_at(cursor);
            for f in 0..rec.header.frame_count {
                let frame = parser
                    .parse_frame(&mut reader)
                    .unwrap_or_else(|e| panic!("packet {i} frame {f}: {e}"));
                for block in &frame.blocks {
                    for (ch, chan) in synth.block(block).into_iter().enumerate() {
                        pcm[ch].extend_from_slice(&chan);
                    }
                }
            }
            cursor = reader.position() as u64;
        }
        for (ch, chan) in synth.flush().into_iter().enumerate() {
            pcm[ch].extend_from_slice(&chan);
        }
        pcm
    }

    /// SNR of `decoded` against `original` at the chain's fixed
    /// `frame_length / 2` lead-in.
    fn snr_db(cfg: &StreamConfig, original: &[f64], decoded: &[f64]) -> f64 {
        let lead = usize::from(cfg.frame_length) / 2;
        let n = original.len().min(decoded.len().saturating_sub(lead));
        assert!(n > 0, "no overlap");
        let (mut sig, mut err) = (0.0f64, 0.0f64);
        for t in 0..n {
            let a = original[t];
            let b = decoded[t + lead];
            sig += a * a;
            err += (a - b) * (a - b);
        }
        10.0 * (sig / err.max(1e-30)).log10()
    }

    /// Rich but band-limited test material: a few inharmonic tones
    /// with slow amplitude drift.
    fn material(sample_rate: u32, len: usize, seed: u64) -> Vec<f64> {
        let mut out = vec![0.0f64; len];
        let freqs = [211.0, 487.0, 1021.0, 2333.0];
        for (i, f) in freqs.iter().enumerate() {
            let amp = 0.12 / (i + 1) as f64;
            let phase = (seed as f64) * 0.37 + i as f64;
            for (t, o) in out.iter_mut().enumerate() {
                let drift = 1.0
                    + 0.3
                        * (2.0 * std::f64::consts::PI * 0.7 * t as f64 / sample_rate as f64
                            + phase)
                            .sin();
                *o += amp
                    * drift
                    * (2.0 * std::f64::consts::PI * f * t as f64 / sample_rate as f64 + phase)
                        .sin();
            }
        }
        out
    }

    #[test]
    fn forward_transform_is_the_tdac_inverse_of_the_decode_chain() {
        // Pure transform identity, no quantisation: window → forward
        // → (2/M) inverse → window → overlap-add over equal-size
        // blocks reconstructs the interior exactly.
        let m = 256usize;
        let n_blocks = 6;
        let signal: Vec<f64> = (0..m * n_blocks)
            .map(|t| ((t * 37 + 11) % 101) as f64 / 50.5 - 1.0)
            .collect();
        let sample = |i: i64| -> f64 {
            if i < 0 || i as usize >= signal.len() {
                0.0
            } else {
                signal[i as usize]
            }
        };
        let mut recon = vec![0.0f64; m * n_blocks + m];
        for b in 0..n_blocks {
            let pos = (b * m) as i64;
            let mut time: Vec<f64> = (0..2 * m as i64)
                .map(|n| sample(pos - (m as i64) / 2 + n))
                .collect();
            crate::vendor_decode::transition_window(&mut time, m, m);
            let spec = forward_transform(&time);
            let mut inv = crate::vendor_decode::inverse_transform(&spec);
            crate::vendor_decode::transition_window(&mut inv, m, m);
            for (n, &v) in inv.iter().enumerate() {
                let abs = pos - (m as i64) / 2 + n as i64;
                if abs >= 0 && (abs as usize) < recon.len() {
                    recon[abs as usize] += v;
                }
            }
        }
        // Interior (past the first half-block, before the last).
        for t in m / 2..m * n_blocks - m / 2 {
            assert!(
                (recon[t] - signal[t]).abs() < 1e-9,
                "t={t}: {} vs {}",
                recon[t],
                signal[t]
            );
        }
    }

    #[test]
    fn mixed_size_tdac_identity_holds_across_transitions() {
        // 512 → 128 → 128 → 512 with neighbour-matched windows.
        let sizes = [512usize, 128, 128, 512, 256, 512];
        let total: usize = sizes.iter().sum();
        let signal: Vec<f64> = (0..total)
            .map(|t| ((t * 29 + 5) % 97) as f64 / 48.5 - 1.0)
            .collect();
        let sample = |i: i64| -> f64 {
            if i < 0 || i as usize >= signal.len() {
                0.0
            } else {
                signal[i as usize]
            }
        };
        let mut recon = vec![0.0f64; total + 1024];
        let mut pos = 0i64;
        for (bi, &m) in sizes.iter().enumerate() {
            let prev = if bi == 0 { m } else { sizes[bi - 1] };
            let next = if bi + 1 == sizes.len() {
                m
            } else {
                sizes[bi + 1]
            };
            let mut time: Vec<f64> = (0..2 * m as i64)
                .map(|n| sample(pos - (m as i64) / 2 + n))
                .collect();
            crate::vendor_decode::transition_window(&mut time, prev, next);
            let spec = forward_transform(&time);
            let mut inv = crate::vendor_decode::inverse_transform(&spec);
            crate::vendor_decode::transition_window(&mut inv, prev, next);
            for (n, &v) in inv.iter().enumerate() {
                let abs = pos - (m as i64) / 2 + n as i64;
                if abs >= 0 && (abs as usize) < recon.len() {
                    recon[abs as usize] += v;
                }
            }
            pos += m as i64;
        }
        for t in 256..total - 256 {
            assert!(
                (recon[t] - signal[t]).abs() < 1e-9,
                "t={t}: {} vs {}",
                recon[t],
                signal[t]
            );
        }
    }

    #[test]
    fn mono_encode_decode_reaches_transparent_snr_at_generous_bitrate() {
        // Mono 44.1 kHz at a high bitrate: the quantiser, not the
        // budget, limits fidelity. The wire format itself bounds the
        // peak-relative resolution: a loud block's feasible gains all
        // fall in the w_lvl = 9 tier (escape ceiling 511), so ~9 bits
        // of peak dynamic range plus the 25-band envelope shaping is
        // the format's own ceiling — the same 18-27 dB envelope the
        // vendor streams measure against the black-box reference.
        let cfg = StreamConfig::derive(Version::V2, 44_100, 1, 24_000, 8918, 0x0003).unwrap();
        let mut enc = VendorEncoder::new(&cfg).unwrap();
        let signal = material(44_100, 44_100, 1);
        enc.push(std::slice::from_ref(&signal)).unwrap();
        let packets = enc.finish().unwrap();
        assert!(!packets.is_empty());
        let decoded = decode_packets(&cfg, &packets);
        let snr = snr_db(&cfg, &signal, &decoded[0]);
        assert!(snr > 24.0, "mono high-rate SNR {snr:.2} dB");
    }

    #[test]
    fn stereo_vbl_encode_decode_round_trips_with_joint_blocks() {
        let cfg = StreamConfig::derive(Version::V2, 22_050, 2, 8000, 1488, 0x0017).unwrap();
        assert!(cfg.vbl_enabled);
        let mut enc = VendorEncoder::new(&cfg).unwrap();
        let left = material(22_050, 33_075, 2);
        // Highly correlated right channel: Auto picks joint.
        let right: Vec<f64> = left.iter().map(|v| v * 0.9).collect();
        enc.push(&[left.clone(), right.clone()]).unwrap();
        let packets = enc.finish().unwrap();
        let decoded = decode_packets(&cfg, &packets);
        let snr_l = snr_db(&cfg, &left, &decoded[0]);
        let snr_r = snr_db(&cfg, &right, &decoded[1]);
        assert!(snr_l > 18.0, "left SNR {snr_l:.2} dB");
        assert!(snr_r > 18.0, "right SNR {snr_r:.2} dB");
    }

    #[test]
    fn transient_material_splits_blocks_under_auto_policy() {
        let cfg = StreamConfig::derive(Version::V2, 22_050, 2, 8000, 1488, 0x0017).unwrap();
        let mut enc = VendorEncoder::new(&cfg).unwrap();
        let n = 8192usize;
        let mut left = vec![0.0f64; n];
        // A click train: sharp attacks inside otherwise quiet frames.
        for (i, v) in left.iter_mut().enumerate() {
            if i % 1500 > 1400 {
                *v = 0.7 * (((i * 13) % 7) as f64 / 3.5 - 1.0);
            }
        }
        let right = left.clone();
        // The schedule probe must split at least one frame.
        enc.push(&[left, right]).unwrap();
        let any_split =
            (0..(n as u64 / u64::from(cfg.frame_length))).any(|k| enc.schedule(k).len() > 1);
        assert!(any_split, "transient frames must split");
        let packets = enc.finish().unwrap();
        // And the result still decodes cleanly through the own chain.
        let decoded = decode_packets(&cfg, &packets);
        assert!(decoded[0].iter().all(|v| v.is_finite()));
    }

    #[test]
    fn low_bitrate_frames_respect_the_s1_bounds() {
        // The staged cand_stereo22k geometry: 744-byte packets,
        // 2047-bit frame cap. Dense material must still emit legal
        // frames (rate control coarsens).
        let cfg = StreamConfig::derive(Version::V2, 22_050, 2, 4006, 744, 0x0017).unwrap();
        let mut enc = VendorEncoder::new(&cfg).unwrap();
        let left = material(22_050, 22_050, 3);
        let right = material(22_050, 22_050, 4);
        enc.push(&[left.clone(), right]).unwrap();
        let packets = enc.finish().unwrap();
        // Every packet parses and every boundary closes (the decode
        // harness asserts internally via unwraps).
        let decoded = decode_packets(&cfg, &packets);
        let snr = snr_db(&cfg, &left, &decoded[0]);
        assert!(snr > 5.0, "32 kbps stereo SNR {snr:.2} dB");
        // Rough rate sanity: within 3x of the nominal bitrate.
        let seconds = 22_050.0 / 22_050.0;
        let bytes: usize = packets.iter().map(|p| p.len()).sum();
        assert!(
            (bytes as f64) < 3.0 * seconds * 4006.0 + 2.0 * 744.0,
            "{bytes} bytes"
        );
    }

    #[test]
    fn silence_encodes_to_uncoded_blocks_and_decodes_to_silence() {
        let cfg = StreamConfig::derive(Version::V2, 22_050, 1, 2003, 744, 0x000f).unwrap();
        let mut enc = VendorEncoder::new(&cfg).unwrap();
        enc.push(&[vec![0.0; 4096]]).unwrap();
        let packets = enc.finish().unwrap();
        let decoded = decode_packets(&cfg, &packets);
        assert!(decoded[0].iter().all(|&v| v.abs() < 1e-12));
    }

    #[test]
    fn bad_input_and_policy_are_typed_errors() {
        let cfg = StreamConfig::derive(Version::V2, 22_050, 2, 4006, 744, 0x0017).unwrap();
        let mut enc = VendorEncoder::new(&cfg).unwrap();
        assert!(matches!(
            enc.push(&[vec![0.0; 10]]),
            Err(EncodeError::BadInput { .. })
        ));
        assert!(matches!(
            enc.push(&[vec![0.0; 10], vec![0.0; 11]]),
            Err(EncodeError::BadInput { .. })
        ));
        assert!(matches!(
            VendorEncoder::with_settings(
                &cfg,
                EncoderSettings {
                    blocks: BlockPolicy::Fixed(7),
                    ..EncoderSettings::default()
                }
            ),
            Err(EncodeError::BadPolicyIndex { index: 7 })
        ));
        // LSP-path configuration accepted (r459).
        let lsp = StreamConfig::derive(Version::V2, 8000, 1, 1000, 640, 0x0026).unwrap();
        assert!(VendorEncoder::new(&lsp).is_ok());
    }

    #[test]
    fn no_reservoir_profile_encodes_one_frame_per_packet() {
        // The ACM catalogue's headerless geometry (flags2 = 0x0001).
        let cfg = StreamConfig::derive(Version::V2, 22_050, 2, 4005, 186, 0x0001).unwrap();
        assert!(!cfg.bit_reservoir);
        let mut enc = VendorEncoder::new(&cfg).unwrap();
        let left = material(22_050, 8192, 7);
        let right: Vec<f64> = left.iter().map(|v| v * 0.8).collect();
        enc.push(&[left.clone(), right]).unwrap();
        let packets = enc.finish().unwrap();
        // frames = ceil(8192 / 1024) = 8 packets of 186 bytes.
        assert_eq!(packets.len(), 8);
        assert!(packets.iter().all(|p| p.len() == 186));
        let decoded = decode_packets(&cfg, &packets);
        let snr = snr_db(&cfg, &left, &decoded[0]);
        assert!(snr > 3.0, "tiny-packet profile SNR {snr:.2} dB");
    }
    /// Material with a low-level hiss above the §2.1 cutoff at
    /// 16 kbps: the hiss bands quantise to nothing and are elected as
    /// noise bands; the stream parses with flags set and decodes.
    #[test]
    fn holes_above_the_cutoff_are_noise_substituted() {
        let cfg = StreamConfig::derive(Version::V2, 22_050, 1, 2003, 744, 0x000f).unwrap();
        let n = 22_050usize * 2;
        let mut state = 0x1234_5678_9abc_def1u64;
        let signal: Vec<f64> = (0..n)
            .map(|t| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let white = (state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
                0.2 * (2.0 * std::f64::consts::PI * 440.0 * t as f64 / 22_050.0).sin()
                    + 0.01 * white
            })
            .collect();
        let count_flags = |ns: bool| -> (usize, usize, Vec<Vec<u8>>) {
            let settings = EncoderSettings {
                noise_substitution: ns,
                ..EncoderSettings::default()
            };
            let mut enc = VendorEncoder::with_settings(&cfg, settings).unwrap();
            enc.push(std::slice::from_ref(&signal)).unwrap();
            let packets = enc.finish().unwrap();
            let mut asm = PacketAssembler::new(&cfg);
            for p in &packets {
                asm.push_packet(p).unwrap();
            }
            let stream = asm.finish();
            let body_starts: Vec<u64> = stream.packets.iter().map(|p| p.body_start_bit).collect();
            let mut parser = FrameParser::new(&cfg, &body_starts);
            let (mut flagged, mut walked) = (0usize, 0usize);
            let mut cursor = stream.packets[0].frames_start_bit();
            for rec in stream.packets.iter() {
                if cursor != rec.frames_start_bit() {
                    cursor = rec.frames_start_bit();
                    parser.raise_latch();
                }
                let mut reader = stream.reader_at(cursor);
                for _ in 0..rec.header.frame_count {
                    let frame = parser.parse_frame(&mut reader).unwrap();
                    for b in &frame.blocks {
                        for c in &b.channels {
                            walked += c.noise_flags.len();
                            flagged += c.noise_flags.iter().filter(|&&f| f).count();
                        }
                    }
                }
                cursor = reader.position() as u64;
            }
            (flagged, walked, packets)
        };
        let (flagged, walked, packets) = count_flags(true);
        assert!(walked > 0, "the policy walks bands on this stream");
        assert!(
            flagged * 2 > walked,
            "hiss bands should be substituted: {flagged}/{walked}"
        );
        let (none, _, _) = count_flags(false);
        assert_eq!(none, 0);
        // And the stream decodes to the tone.
        let decoded = decode_packets(&cfg, &packets);
        let snr = snr_db(&cfg, &signal, &decoded[0]);
        assert!(snr > 15.0, "SNR {snr:.2} dB");
    }
}
