//! Native pure-Rust audio conversion: WAV, FLAC, MP3, Ogg Vorbis, M4A/M4B and WMA.
//!
//! Decoding uses `symphonia` (AAC/ALAC in MP4/M4A/M4B, MP3, FLAC, PCM WAV, Vorbis in
//! Ogg) plus a small ASF demuxer around `oxideav-wma` for WMA v1/v2. Encoding uses an
//! in-house 16-bit PCM WAV writer, `rusty_flac`, `rusty_mp3`, `rusty_vorbis` + `ogg`,
//! `rusty_aac` + `shiguredo_mp4` and `oxideav-wma` wrapped in an in-house ASF muxer.
//!
//! Output options (all shared settings): `audioBitrate` in kbps (lossy outputs only),
//! `sampleRate` in Hz and `channels`.

use std::io::Cursor;
use std::num::NonZeroU32;

use serde_json::Value;

use crate::common::change_ext;
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats::{self, Category, FormatCategory, FormatDefinition};
use crate::settings::{ConvertOptions, FormatOptionDecl, FormatOptions};

/// Bitrate used when `audioBitrate` is omitted (kbps).
const DEFAULT_BITRATE_KBPS: u32 = 128;
/// Bounds of the shared `audioBitrate` option (kbps).
const MIN_BITRATE_KBPS: i64 = 8;
const MAX_BITRATE_KBPS: i64 = 512;
/// Generic bounds of the shared `sampleRate` option (Hz).
const MIN_SAMPLE_RATE: i64 = 1000;
const MAX_SAMPLE_RATE: i64 = 384_000;
/// Bounds of the shared `channels` option.
const MIN_CHANNELS: i64 = 1;
const MAX_CHANNELS: i64 = 8;

/// Sample rates supported by MPEG Layer III (and accepted by the WMA encoder).
const MP3_WMA_RATES: [u32; 9] = [8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000];

/// Sample rates supported by the AAC encoder (and the MP4 `esds` config).
const AAC_RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];

/// Ogg serial number written into every page of encoded streams.
const OGG_SERIAL: u32 = 0x5253_4f4e;

// ---------------------------------------------------------------------------
// Formats and options
// ---------------------------------------------------------------------------

fn m4a_format() -> FormatDefinition {
    FormatDefinition::new(
        "MPEG-4 Audio",
        "m4a",
        "m4a",
        "audio/mp4",
        FormatCategory::Single(Category::Audio),
    )
}

fn m4b_format() -> FormatDefinition {
    FormatDefinition::new(
        "MPEG-4 Audiobook",
        "m4b",
        "m4b",
        "audio/mp4",
        FormatCategory::Single(Category::Audio),
    )
}

fn wma_format() -> FormatDefinition {
    FormatDefinition::new(
        "Windows Media Audio",
        "wma",
        "wma",
        "audio/x-ms-wma",
        FormatCategory::Single(Category::Audio),
    )
}

/// Options for lossy outputs: `audioBitrate`, `sampleRate`, `channels`.
fn lossy_options() -> FormatOptions {
    let mut options = FormatOptions::new();
    options.insert("audioBitrate".to_string(), FormatOptionDecl::Shared(true));
    options.insert("sampleRate".to_string(), FormatOptionDecl::Shared(true));
    options.insert("channels".to_string(), FormatOptionDecl::Shared(true));
    options
}

/// Options for lossless outputs (WAV, FLAC): `sampleRate`, `channels`.
fn lossless_options() -> FormatOptions {
    let mut options = FormatOptions::new();
    options.insert("sampleRate".to_string(), FormatOptionDecl::Shared(true));
    options.insert("channels".to_string(), FormatOptionDecl::Shared(true));
    options
}

/// Converts between audio formats.
pub struct AudioHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl AudioHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            m4a_format()
                .builder("m4a")
                .options(lossy_options())
                .from_to(true, true),
            m4b_format().builder("m4b").from(),
            formats::mp3()
                .builder("mp3")
                .options(lossy_options())
                .from_to(true, true),
            formats::wav()
                .builder("wav")
                .options(lossless_options())
                .lossless()
                .from_to(true, true),
            formats::flac()
                .builder("flac")
                .options(lossless_options())
                .lossless()
                .from_to(true, true),
            formats::ogg()
                .builder("ogg")
                .options(lossy_options())
                .from_to(true, true),
            wma_format()
                .builder("wma")
                .options(lossy_options())
                .from_to(true, true),
        ];
        Self {
            definition: HandlerDefinition::with_formats("audio", supported),
            ready: false,
        }
    }
}

impl Default for AudioHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for AudioHandler {
    fn definition(&self) -> &HandlerDefinition {
        &self.definition
    }

    fn is_ready(&self) -> bool {
        self.ready
    }

    fn init(&mut self) -> Result<(), ConvertError> {
        self.ready = true;
        Ok(())
    }

    fn do_convert(
        &mut self,
        input_files: &[FileData],
        input_format: &FileFormat,
        output_format: &FileFormat,
    ) -> Result<Vec<FileData>, ConvertError> {
        self.do_convert_with_options(
            input_files,
            input_format,
            output_format,
            &ConvertOptions::new(),
        )
    }

    fn do_convert_with_options(
        &mut self,
        input_files: &[FileData],
        input_format: &FileFormat,
        output_format: &FileFormat,
        options: &ConvertOptions,
    ) -> Result<Vec<FileData>, ConvertError> {
        let input_id = input_format.internal.as_str();
        if !matches!(
            input_id,
            "m4a" | "m4b" | "mp3" | "wav" | "flac" | "ogg" | "wma"
        ) {
            return Err(ConvertError::type_error(format!(
                "Unsupported input format: {input_id}"
            )));
        }
        let output_id = output_format.internal.as_str();
        let Some(codec) = OutputCodec::from_internal(output_id) else {
            return Err(ConvertError::type_error(format!(
                "Unsupported output format: {output_id}"
            )));
        };
        let settings = validate_options(codec, options)?;
        let mut output_files = Vec::with_capacity(input_files.len());
        for file in input_files {
            let bytes = convert_bytes(&file.bytes, input_id, codec, &settings)?;
            output_files.push(FileData {
                name: change_ext(&file.name, &output_format.extension, ""),
                path: None,
                bytes,
            });
        }
        Ok(output_files)
    }
}

// ---------------------------------------------------------------------------
// Output codec and option validation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutputCodec {
    M4a,
    Mp3,
    Wav,
    Flac,
    Ogg,
    Wma,
}

impl OutputCodec {
    fn from_internal(internal: &str) -> Option<Self> {
        match internal {
            "m4a" => Some(Self::M4a),
            "mp3" => Some(Self::Mp3),
            "wav" => Some(Self::Wav),
            "flac" => Some(Self::Flac),
            "ogg" => Some(Self::Ogg),
            "wma" => Some(Self::Wma),
            _ => None,
        }
    }

    fn is_lossy(self) -> bool {
        matches!(self, Self::M4a | Self::Mp3 | Self::Ogg | Self::Wma)
    }

    fn max_channels(self) -> u32 {
        match self {
            Self::Mp3 | Self::Wma => 2,
            Self::M4a => 6,
            Self::Wav | Self::Flac | Self::Ogg => 8,
        }
    }

    /// Discrete sample rates accepted by the codec, if it restricts them.
    fn allowed_rates(self) -> Option<&'static [u32]> {
        match self {
            Self::Mp3 | Self::Wma => Some(&MP3_WMA_RATES),
            Self::M4a => Some(&AAC_RATES),
            Self::Wav | Self::Flac | Self::Ogg => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct AudioSettings {
    bitrate_kbps: u32,
    sample_rate: Option<u32>,
    channels: Option<u32>,
}

/// Parses one option value as an integer, mirroring a JS `Number.isInteger` check.
fn parse_integer_option(options: &ConvertOptions, key: &str) -> Result<Option<i64>, ConvertError> {
    let Some(value) = options.get(key) else {
        return Ok(None);
    };
    let Value::Number(number) = value else {
        return Err(ConvertError::range_error(format!(
            "Invalid {key}: expected an integer"
        )));
    };
    if let Some(integer) = number.as_i64() {
        return Ok(Some(integer));
    }
    if let Some(unsigned) = number.as_u64() {
        return Err(ConvertError::range_error(format!(
            "Invalid {key}: {unsigned} is out of range"
        )));
    }
    if let Some(float) = number.as_f64() {
        // 2^63 is exactly representable; i64::MAX is not, so use an exclusive upper bound.
        if float.is_finite()
            && float.fract() == 0.0
            && float >= -9_223_372_036_854_775_808.0
            && float < 9_223_372_036_854_775_808.0
        {
            return Ok(Some(float as i64));
        }
    }
    Err(ConvertError::range_error(format!(
        "Invalid {key}: expected an integer"
    )))
}

fn validate_options(
    codec: OutputCodec,
    options: &ConvertOptions,
) -> Result<AudioSettings, ConvertError> {
    // Stage 1: parse the raw values in a fixed order.
    let bitrate_raw = if codec.is_lossy() {
        parse_integer_option(options, "audioBitrate")?
    } else {
        None
    };
    let sample_rate_raw = parse_integer_option(options, "sampleRate")?;
    let channels_raw = parse_integer_option(options, "channels")?;

    // Stage 2: validate in bitrate -> sampleRate -> channels order.
    let bitrate_kbps = match bitrate_raw {
        Some(kbps) => {
            if !(MIN_BITRATE_KBPS..=MAX_BITRATE_KBPS).contains(&kbps) {
                return Err(ConvertError::range_error(format!(
                    "audioBitrate must be between {MIN_BITRATE_KBPS} and {MAX_BITRATE_KBPS} kbps, got {kbps}"
                )));
            }
            kbps as u32
        }
        None => DEFAULT_BITRATE_KBPS,
    };

    let sample_rate = match sample_rate_raw {
        Some(rate) => {
            if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&rate) {
                return Err(ConvertError::range_error(format!(
                    "sampleRate must be between {MIN_SAMPLE_RATE} and {MAX_SAMPLE_RATE} Hz, got {rate}"
                )));
            }
            let rate = rate as u32;
            if let Some(allowed) = codec.allowed_rates() {
                if !allowed.contains(&rate) {
                    return Err(ConvertError::range_error(format!(
                        "Unsupported sample rate for this output format: {rate}"
                    )));
                }
            }
            Some(rate)
        }
        None => None,
    };

    let max_channels = codec.max_channels();
    let channels = match channels_raw {
        Some(ch) => {
            if !(MIN_CHANNELS..=MAX_CHANNELS).contains(&ch) {
                return Err(ConvertError::range_error(format!(
                    "channels must be between {MIN_CHANNELS} and {MAX_CHANNELS}, got {ch}"
                )));
            }
            if ch > i64::from(max_channels) {
                return Err(ConvertError::range_error(format!(
                    "This output format supports at most {max_channels} channels, got {ch}"
                )));
            }
            Some(ch as u32)
        }
        None => None,
    };

    Ok(AudioSettings {
        bitrate_kbps,
        sample_rate,
        channels,
    })
}

/// Picks the allowed rate closest to `rate`; ties prefer the lower rate.
fn nearest_rate(rate: u32, allowed: &[u32]) -> u32 {
    let mut best = allowed[0];
    let mut best_diff = best.abs_diff(rate);
    for &candidate in &allowed[1..] {
        let diff = candidate.abs_diff(rate);
        if diff < best_diff || (diff == best_diff && candidate < best) {
            best = candidate;
            best_diff = diff;
        }
    }
    best
}

// ---------------------------------------------------------------------------
// Decoded audio and DSP helpers
// ---------------------------------------------------------------------------

struct DecodedAudio {
    sample_rate: u32,
    channels: usize,
    /// Interleaved f32 samples normalized to [-1, 1].
    samples: Vec<f32>,
}

fn sanitize(samples: &mut [f32]) {
    for sample in samples.iter_mut() {
        if !sample.is_finite() {
            *sample = 0.0;
        }
    }
}

/// Remixes interleaved samples from `src_channels` to `dst_channels` channels.
fn mix_channels(samples: &[f32], src_channels: usize, dst_channels: usize) -> Vec<f32> {
    if src_channels == dst_channels {
        return samples.to_vec();
    }
    let frames = samples.len() / src_channels;
    let mut out = vec![0.0f32; frames * dst_channels];
    if dst_channels == 1 {
        let divisor = src_channels as f32;
        for (index, frame) in samples.chunks_exact(src_channels).enumerate() {
            let mut sum = 0.0f32;
            for &sample in frame {
                sum += sample;
            }
            out[index] = sum / divisor;
        }
    } else if src_channels == 1 {
        for (index, &sample) in samples.iter().enumerate() {
            let base = index * dst_channels;
            for channel in 0..dst_channels {
                out[base + channel] = sample;
            }
        }
    } else if dst_channels < src_channels {
        for (index, frame) in samples.chunks_exact(src_channels).enumerate() {
            let base = index * dst_channels;
            for channel in 0..dst_channels {
                out[base + channel] = frame[channel];
            }
            for channel in dst_channels..src_channels {
                out[base + channel % dst_channels] += frame[channel] * 0.70710678f32;
            }
        }
    } else {
        for (index, frame) in samples.chunks_exact(src_channels).enumerate() {
            let base = index * dst_channels;
            out[base..base + src_channels].copy_from_slice(frame);
        }
    }
    out
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        let pi_x = std::f64::consts::PI * x;
        pi_x.sin() / pi_x
    }
}

fn resample_kernel(t: f64, cutoff: f64, half_width: f64) -> f64 {
    if t.abs() >= half_width {
        return 0.0;
    }
    let window = 0.5 * (1.0 + (std::f64::consts::PI * t / half_width).cos());
    sinc(cutoff * t) * window
}

/// Band-limited resampler (Hann-windowed sinc with a 256-phase interpolated LUT).
fn resample(samples: &[f32], src_rate: u32, dst_rate: u32, channels: usize) -> Vec<f32> {
    if src_rate == dst_rate {
        return samples.to_vec();
    }
    let frames = samples.len() / channels;
    let out_frames =
        ((frames as u128 * dst_rate as u128 + src_rate as u128 / 2) / src_rate as u128) as usize;
    let cutoff = (dst_rate as f64 / src_rate as f64).min(1.0);
    let half_width = (8.0 * (src_rate as f64 / dst_rate as f64).max(1.0)).ceil() as i64;
    let taps = (2 * half_width + 1) as usize;
    const PHASES: usize = 256;

    // Row r holds the kernel for fractional offset r / PHASES; the last row is phase 1.0.
    let mut table = vec![0.0f64; (PHASES + 1) * taps];
    for row in 0..=PHASES {
        let frac = row as f64 / PHASES as f64;
        let base = row * taps;
        for j in -half_width..=half_width {
            let t = j as f64 - frac;
            table[base + (j + half_width) as usize] = resample_kernel(t, cutoff, half_width as f64);
        }
    }

    let mut out = vec![0.0f32; out_frames * channels];
    let src_rate_u = u128::from(src_rate);
    let dst_rate_u = u128::from(dst_rate);
    for n in 0..out_frames {
        let num = n as u128 * src_rate_u;
        let i0 = (num / dst_rate_u) as i64;
        let frac = (num % dst_rate_u) as f64 / dst_rate as f64;
        let phase = frac * PHASES as f64;
        let p0 = (phase.floor() as usize).min(PHASES - 1);
        let alpha = phase - p0 as f64;
        let row0 = &table[p0 * taps..(p0 + 1) * taps];
        let row1 = &table[(p0 + 1) * taps..(p0 + 2) * taps];
        let out_base = n * channels;
        for channel in 0..channels {
            let mut sum = 0.0f64;
            let mut weight_sum = 0.0f64;
            for j in -half_width..=half_width {
                let frame_index = i0 + j;
                if frame_index < 0 || frame_index as usize >= frames {
                    continue;
                }
                let tap = (j + half_width) as usize;
                let weight = row0[tap] * (1.0 - alpha) + row1[tap] * alpha;
                sum += f64::from(samples[frame_index as usize * channels + channel]) * weight;
                weight_sum += weight;
            }
            out[out_base + channel] = if weight_sum.abs() <= 1e-12 {
                0.0
            } else {
                (sum / weight_sum) as f32
            };
        }
    }
    out
}

/// Converts normalized f32 samples to 16-bit signed integers.
fn quantize(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|&sample| (sample * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect()
}

fn quantize_s16le_bytes(samples: &[f32]) -> Vec<u8> {
    let quantized = quantize(samples);
    let mut bytes = Vec::with_capacity(quantized.len() * 2);
    for sample in quantized {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[allow(unsafe_code)]
unsafe fn decode_wav_pcm16_avx2(data: &[u8], count: usize, out: &mut Vec<f32>) {
    use std::arch::x86_64::*;
    out.clear();
    debug_assert!(out.capacity() >= count);
    debug_assert!(data.len() >= count * 2);
    let dst = out.as_mut_ptr();
    let scale = _mm256_set1_ps(1.0 / 32768.0);
    // SAFETY: caller guarantees AVX2 and sizes; multiplication by
    // 2^-15 is exact and equals the scalar division bit-for-bit.
    unsafe {
        let src = data.as_ptr() as *const i16;
        let mut i = 0usize;
        while i + 16 <= count {
            let a = _mm_loadu_si128(src.add(i) as *const __m128i);
            let b = _mm_loadu_si128(src.add(i + 8) as *const __m128i);
            let fa = _mm256_mul_ps(
                _mm256_cvtepi32_ps(_mm256_cvtepi16_epi32(a)),
                scale,
            );
            let fb = _mm256_mul_ps(
                _mm256_cvtepi32_ps(_mm256_cvtepi16_epi32(b)),
                scale,
            );
            _mm256_storeu_ps(dst.add(i), fa);
            _mm256_storeu_ps(dst.add(i + 8), fb);
            i += 16;
        }
        while i + 8 <= count {
            let a = _mm_loadu_si128(src.add(i) as *const __m128i);
            let fa = _mm256_mul_ps(
                _mm256_cvtepi32_ps(_mm256_cvtepi16_epi32(a)),
                scale,
            );
            _mm256_storeu_ps(dst.add(i), fa);
            i += 8;
        }
        while i < count {
            let sample = i16::from_le_bytes([data[2 * i], data[2 * i + 1]]);
            *dst.add(i) = sample as f32 / 32768.0;
            i += 1;
        }
    }
    // SAFETY: the loop above initialised exactly `count` elements.
    unsafe {
        out.set_len(count);
    }
}

fn decode_bytes(bytes: &[u8], input_id: &str) -> Result<DecodedAudio, String> {
    if input_id == "wma" {
        return decode_wma(bytes);
    }
    if input_id == "wav" {
        if let Some(decoded) = decode_wav_pcm16_fast(bytes) {
            return Ok(decoded);
        }
    }
    let extension = if input_id == "m4b" { "m4a" } else { input_id };
    decode_symphonia(bytes, extension)
}

/// Fast path for canonical 16-bit PCM WAV: parse the RIFF header
/// directly and convert little-endian `i16` samples to `f32` the same
/// way Symphonia does (`sample as f32 / 32768.0`). Anything unusual
/// (other sample formats, malformed/truncated chunks, unusual layout)
/// returns `None` and falls back to the Symphonia decoder so error
/// messages and edge-case handling stay identical.
fn decode_wav_pcm16_fast(bytes: &[u8]) -> Option<DecodedAudio> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let riff_len = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if riff_len < 4 {
        return None;
    }
    let riff_end = (u64::from(riff_len) + 8).min(bytes.len() as u64) as usize;
    let mut pos = 12usize;
    let mut format: Option<(u16, u32, u16)> = None;
    while pos.checked_add(8)? <= riff_end {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let body_start = pos + 8;
        let body_end = body_start.checked_add(size)?;
        if body_end > bytes.len() {
            return None;
        }
        if id == b"fmt " {
            if size < 16 || format.is_some() {
                return None;
            }
            let tag = u16::from_le_bytes([bytes[body_start], bytes[body_start + 1]]);
            let channels = u16::from_le_bytes([bytes[body_start + 2], bytes[body_start + 3]]);
            let rate = u32::from_le_bytes([
                bytes[body_start + 4],
                bytes[body_start + 5],
                bytes[body_start + 6],
                bytes[body_start + 7],
            ]);
            let byte_rate = u32::from_le_bytes([
                bytes[body_start + 8],
                bytes[body_start + 9],
                bytes[body_start + 10],
                bytes[body_start + 11],
            ]);
            let block_align =
                u16::from_le_bytes([bytes[body_start + 12], bytes[body_start + 13]]);
            let bits = u16::from_le_bytes([bytes[body_start + 14], bytes[body_start + 15]]);
            let expected_align = channels.checked_mul(2)?;
            let expected_rate = rate.checked_mul(u32::from(expected_align))?;
            if tag != 1
                || bits != 16
                || channels == 0
                || channels > MAX_CHANNELS as u16
                || rate == 0
                || block_align != expected_align
                || byte_rate != expected_rate
            {
                return None;
            }
            format = Some((channels, rate, block_align));
        } else if id == b"data" {
            let (channels, rate, block_align) = format?;
            let frame_bytes = usize::from(block_align);
            if size == 0 || size % frame_bytes != 0 || body_end != bytes.len() {
                return None;
            }
            let data = &bytes[body_start..body_end];
            let count = size / 2;
            #[cfg(target_arch = "x86_64")]
            if count >= 8 && std::is_x86_feature_detected!("avx2") {
                let mut samples: Vec<f32> = Vec::with_capacity(count);
                // SAFETY: AVX2 checked above; `data` holds `count` i16
                // little-endian values and `samples` has that capacity.
                unsafe {
                    decode_wav_pcm16_avx2(data, count, &mut samples);
                }
                return Some(DecodedAudio {
                    sample_rate: rate,
                    channels: usize::from(channels),
                    samples,
                });
            }
            let mut samples: Vec<f32> = Vec::with_capacity(count);
            for chunk in data.chunks_exact(2) {
                let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
                samples.push(sample as f32 / 32768.0);
            }
            return Some(DecodedAudio {
                sample_rate: rate,
                channels: usize::from(channels),
                samples,
            });
        } else {
            pos = body_end + (size & 1);
            continue;
        }
        pos = body_end + (size & 1);
    }
    None
}

fn decode_symphonia(bytes: &[u8], extension: &str) -> Result<DecodedAudio, String> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error as SymphoniaError;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
    use symphonia::core::meta::MetadataOptions;

    let source = MediaSourceStream::new(
        Box::new(Cursor::new(bytes.to_vec())),
        MediaSourceStreamOptions::default(),
    );
    let mut hint = Hint::new();
    hint.with_extension(extension);
    let mut reader = symphonia::default::get_probe()
        .probe(
            &hint,
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|error| error.to_string())?;

    let (track_id, audio_params) = {
        let track = reader
            .default_track(TrackType::Audio)
            .or_else(|| reader.first_track(TrackType::Audio))
            .ok_or_else(|| "no audio track found".to_string())?;
        let audio_params = track
            .codec_params
            .as_ref()
            .and_then(|params| params.audio())
            .cloned()
            .ok_or_else(|| "audio track has no codec parameters".to_string())?;
        (track.id, audio_params)
    };

    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&audio_params, &AudioDecoderOptions::default())
        .map_err(|error| error.to_string())?;

    let mut samples: Vec<f32> = Vec::new();
    let mut buffer: Vec<f32> = Vec::new();
    let mut stream_format: Option<(u32, usize)> = None;

    loop {
        let packet = match reader.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(SymphoniaError::IoError(error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(error) => return Err(error.to_string()),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let rate = decoded.spec().rate();
                let channels = decoded.spec().channels().count();
                if rate == 0 || channels == 0 || channels > MAX_CHANNELS as usize {
                    return Err(format!(
                        "unsupported audio stream: {rate} Hz, {channels} channels"
                    ));
                }
                if let Some((expected_rate, expected_channels)) = stream_format {
                    if expected_rate != rate || expected_channels != channels {
                        return Err("audio stream format changed mid-stream".to_string());
                    }
                } else {
                    stream_format = Some((rate, channels));
                }
                buffer.clear();
                decoded.copy_to_vec_interleaved::<f32>(&mut buffer);
                if buffer.len() % channels != 0 {
                    return Err("decoded audio frame is not aligned to channel count".to_string());
                }
                sanitize(&mut buffer);
                samples.extend_from_slice(&buffer);
            }
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(error) => return Err(error.to_string()),
        }
    }

    let Some((sample_rate, channels)) = stream_format else {
        return Err("no audio data decoded".to_string());
    };
    if samples.is_empty() {
        return Err("no audio data decoded".to_string());
    }
    Ok(DecodedAudio {
        sample_rate,
        channels,
        samples,
    })
}

// ---------------------------------------------------------------------------
// WMA / ASF
// ---------------------------------------------------------------------------

const ASF_HEADER_GUID: [u8; 16] = [
    0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11, 0xa6, 0xd9, 0x00, 0xaa, 0x00, 0x62, 0xce, 0x6c,
];
const ASF_FILE_PROPERTIES_GUID: [u8; 16] = [
    0xa1, 0xdc, 0xab, 0x8c, 0x47, 0xa9, 0xcf, 0x11, 0x8e, 0xe4, 0x00, 0xc0, 0x0c, 0x20, 0x53, 0x65,
];
const ASF_STREAM_PROPERTIES_GUID: [u8; 16] = [
    0x91, 0x07, 0xdc, 0xb7, 0xb7, 0xa9, 0xcf, 0x11, 0x8e, 0xe6, 0x00, 0xc0, 0x0c, 0x20, 0x53, 0x65,
];
const ASF_HEADER_EXTENSION_GUID: [u8; 16] = [
    0xb5, 0x03, 0xbf, 0x5f, 0x2e, 0xa9, 0xcf, 0x11, 0x8e, 0xe3, 0x00, 0xc0, 0x0c, 0x20, 0x53, 0x65,
];
const ASF_HEADER_EXTENSION_RESERVED_GUID: [u8; 16] = [
    0x11, 0xd2, 0xd3, 0xab, 0xa9, 0xba, 0xcf, 0x11, 0x8e, 0xe6, 0x00, 0xc0, 0x0c, 0x20, 0x53, 0x65,
];
const ASF_AUDIO_MEDIA_GUID: [u8; 16] = [
    0x40, 0x9e, 0x69, 0xf8, 0x4d, 0x5b, 0xcf, 0x11, 0xa8, 0xfd, 0x00, 0x80, 0x5f, 0x5c, 0x44, 0x2b,
];
const ASF_AUDIO_SPREAD_GUID: [u8; 16] = [
    0x50, 0xcd, 0xc3, 0xbf, 0x8f, 0x61, 0xcf, 0x11, 0x8b, 0xb2, 0x00, 0xaa, 0x00, 0xb4, 0xe2, 0x20,
];
const ASF_DATA_GUID: [u8; 16] = [
    0x36, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11, 0xa6, 0xd9, 0x00, 0xaa, 0x00, 0x62, 0xce, 0x6c,
];

/// Size of the ASF header object written by the muxer (3 subobjects).
const ASF_HEADER_SIZE: usize = 294;
/// Size of the fixed ASF data object prefix before packet payloads.
const ASF_DATA_PREFIX: usize = 50;

fn asf_error(message: impl std::fmt::Display) -> String {
    format!("Invalid ASF/WMA file: {message}")
}

fn asf_slice(bytes: &[u8], offset: usize, len: usize) -> Result<&[u8], String> {
    let end = offset
        .checked_add(len)
        .ok_or_else(|| asf_error("offset overflow"))?;
    bytes
        .get(offset..end)
        .ok_or_else(|| asf_error("truncated data"))
}

fn asf_u16(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice = asf_slice(bytes, offset, 2)?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn asf_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = asf_slice(bytes, offset, 4)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn asf_u64(bytes: &[u8], offset: usize) -> Result<u64, String> {
    let slice = asf_slice(bytes, offset, 8)?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

struct WmaStream {
    tag: u16,
    channels: u16,
    sample_rate: u32,
    avg_bytes_per_sec: u32,
    extra: Vec<u8>,
    stream_number: u8,
    payloads: Vec<Vec<u8>>,
}

/// Reads an ASF variable-size integer field (DO_2BITS: type in the low two bits).
fn read_do2(
    bytes: &[u8],
    cur: &mut usize,
    limit: usize,
    bits: u8,
    default: u32,
) -> Result<u32, String> {
    let width = match bits & 3 {
        0 => return Ok(default),
        1 => 1,
        2 => 2,
        _ => 4,
    };
    let end = cur
        .checked_add(width)
        .ok_or_else(|| asf_error("offset overflow"))?;
    if end > limit {
        return Err(asf_error("truncated packet field"));
    }
    let value = match width {
        1 => u32::from(bytes[*cur]),
        2 => u32::from(u16::from_le_bytes([bytes[*cur], bytes[*cur + 1]])),
        _ => u32::from_le_bytes([
            bytes[*cur],
            bytes[*cur + 1],
            bytes[*cur + 2],
            bytes[*cur + 3],
        ]),
    };
    *cur = end;
    Ok(value)
}

/// Parses an ASF/WMA file into its audio stream description and decoded payload blocks.
fn parse_asf(bytes: &[u8]) -> Result<WmaStream, String> {
    if bytes.len() < 30 || bytes[0..16] != ASF_HEADER_GUID {
        return Err(asf_error("missing ASF header"));
    }
    let header_size =
        usize::try_from(asf_u64(bytes, 16)?).map_err(|_| asf_error("header size out of range"))?;
    let header_count = asf_u32(bytes, 24)?;
    if bytes[28..30] != [0x01, 0x02] {
        return Err(asf_error("invalid header reserved field"));
    }
    if header_size < 30 || header_size > bytes.len() {
        return Err(asf_error("invalid header size"));
    }

    let mut file_data_packets: Option<u64> = None;
    let mut min_packet_size = 0u32;
    let mut max_packet_size = 0u32;
    let mut stream_counter = 0u32;
    let mut object_count = 0u32;
    let mut audio: Option<WmaStream> = None;

    let mut pos = 30usize;
    while pos < header_size {
        if pos + 24 > header_size {
            return Err(asf_error("truncated header object"));
        }
        let guid = &bytes[pos..pos + 16];
        let obj_size = usize::try_from(asf_u64(bytes, pos + 16)?)
            .map_err(|_| asf_error("header object size out of range"))?;
        if obj_size < 24 {
            return Err(asf_error("invalid header object size"));
        }
        let end = pos
            .checked_add(obj_size)
            .ok_or_else(|| asf_error("header object size overflow"))?;
        if end > header_size {
            return Err(asf_error("header object exceeds header"));
        }
        object_count += 1;

        if guid == ASF_FILE_PROPERTIES_GUID {
            if obj_size < 104 {
                return Err(asf_error("file properties object is too small"));
            }
            file_data_packets = Some(asf_u64(bytes, pos + 56)?);
            min_packet_size = asf_u32(bytes, pos + 92)?;
            max_packet_size = asf_u32(bytes, pos + 96)?;
        } else if guid == ASF_STREAM_PROPERTIES_GUID {
            if obj_size < 78 {
                return Err(asf_error("stream properties object is too small"));
            }
            stream_counter += 1;
            if stream_counter > 127 {
                return Err(asf_error("too many streams"));
            }
            if audio.is_none() && bytes[pos + 24..pos + 40] == ASF_AUDIO_MEDIA_GUID {
                let tsd_len = asf_u32(bytes, pos + 64)? as usize;
                let ecd_len = asf_u32(bytes, pos + 68)? as usize;
                let fits = 78usize
                    .checked_add(tsd_len)
                    .and_then(|value| value.checked_add(ecd_len))
                    .is_some_and(|needed| needed <= obj_size);
                if tsd_len < 18 || !fits {
                    return Err(asf_error("invalid audio stream properties"));
                }
                let wf = pos + 78;
                let tag = asf_u16(bytes, wf)?;
                let channels = asf_u16(bytes, wf + 2)?;
                let sample_rate = asf_u32(bytes, wf + 4)?;
                let avg_bytes_per_sec = asf_u32(bytes, wf + 8)?;
                let block_align = asf_u16(bytes, wf + 12)?;
                let _bits_per_sample = asf_u16(bytes, wf + 14)?;
                let cb_size = asf_u16(bytes, wf + 16)? as usize;
                let extra_len = cb_size.min(tsd_len - 18);
                let extra = asf_slice(bytes, wf + 18, extra_len)?.to_vec();
                if tag != 0x0160 && tag != 0x0161 {
                    return Err(asf_error("unsupported audio codec in stream properties"));
                }
                if sample_rate == 0 {
                    return Err(asf_error("invalid sample rate"));
                }
                if channels == 0 || channels > 2 {
                    return Err(asf_error("unsupported channel count"));
                }
                if block_align == 0 {
                    return Err(asf_error("invalid block alignment"));
                }
                audio = Some(WmaStream {
                    tag,
                    channels,
                    sample_rate,
                    avg_bytes_per_sec,
                    extra,
                    stream_number: stream_counter as u8,
                    payloads: Vec::new(),
                });
            }
        }
        pos = end;
    }
    if object_count != header_count {
        return Err(asf_error("header object count mismatch"));
    }
    let Some(mut audio) = audio else {
        return Err(asf_error("no audio stream found"));
    };

    // Locate the top-level Data object after the header.
    let mut data_location: Option<(usize, usize, u64)> = None;
    let mut obj_pos = header_size;
    while obj_pos + 24 <= bytes.len() {
        let guid = &bytes[obj_pos..obj_pos + 16];
        let obj_size = usize::try_from(asf_u64(bytes, obj_pos + 16)?)
            .map_err(|_| asf_error("object size out of range"))?;
        if obj_size < 24 {
            return Err(asf_error("invalid top-level object size"));
        }
        let end = obj_pos
            .checked_add(obj_size)
            .ok_or_else(|| asf_error("object size overflow"))?;
        if end > bytes.len() {
            return Err(asf_error("top-level object exceeds file"));
        }
        if guid == ASF_DATA_GUID {
            if obj_size < ASF_DATA_PREFIX {
                return Err(asf_error("data object is too small"));
            }
            let data_packets = asf_u64(bytes, obj_pos + 40)?;
            data_location = Some((obj_pos + ASF_DATA_PREFIX, end, data_packets));
            break;
        }
        obj_pos = end;
    }
    let Some((payload_start, data_end, data_packets)) = data_location else {
        return Err(asf_error("no data object found"));
    };

    let packet_size_default = if max_packet_size > 0 {
        max_packet_size
    } else if min_packet_size > 0 {
        min_packet_size
    } else {
        3200
    };
    let target = if data_packets > 0 {
        data_packets
    } else if let Some(count) = file_data_packets.filter(|&count| count > 0) {
        count
    } else {
        ((data_end - payload_start) as u64) / u64::from(packet_size_default)
    };
    if target == 0 {
        return Err(asf_error("data object contains no packets"));
    }

    let audio_stream_number = audio.stream_number;
    let mut payloads: Vec<Vec<u8>> = Vec::new();
    let mut assembly: Vec<u8> = Vec::new();
    let mut filled: usize = 0;
    let mut parsed: u64 = 0;
    let mut pos = payload_start;

    while parsed < target && pos.checked_add(11).is_some_and(|end| end <= data_end) {
        if bytes[pos] != 0x82 || bytes[pos + 1] != 0 || bytes[pos + 2] != 0 {
            return Err(asf_error("invalid packet header"));
        }
        let flags = bytes[pos + 3];
        let property = bytes[pos + 4];
        let mut cur = pos + 5;

        let packet_length = read_do2(bytes, &mut cur, data_end, flags >> 5, packet_size_default)?;
        if packet_length == 0 || packet_length >= (1 << 29) {
            return Err(asf_error("invalid packet length"));
        }
        let packet_end = pos
            .checked_add(packet_length as usize)
            .ok_or_else(|| asf_error("packet length overflow"))?;
        if packet_end > data_end {
            return Err(asf_error("packet exceeds data object"));
        }
        let _sequence = read_do2(bytes, &mut cur, packet_end, flags >> 1, 0)?;
        let padsize = read_do2(bytes, &mut cur, packet_end, flags >> 3, 0)? as usize;
        if padsize >= packet_length as usize {
            return Err(asf_error("invalid padding size"));
        }
        if cur.checked_add(6).is_none_or(|end| end > packet_end) {
            return Err(asf_error("truncated packet header"));
        }
        cur += 6; // packet timestamp (u32) + duration (u16)

        let (segments, segsize_type) = if flags & 0x01 != 0 {
            if cur >= packet_end {
                return Err(asf_error("truncated segment count"));
            }
            let value = bytes[cur];
            cur += 1;
            ((value & 0x3f) as usize, value)
        } else {
            (1usize, 0x80u8)
        };

        let mut payload_end = packet_end - padsize;
        if cur > payload_end {
            return Err(asf_error("packet header exceeds payload area"));
        }
        let mut remaining_pad = padsize;

        for _ in 0..segments {
            if cur >= payload_end {
                return Err(asf_error("truncated payload header"));
            }
            let num = bytes[cur];
            cur += 1;
            let stream_id = num & 0x7f;

            let _payload_seq = read_do2(bytes, &mut cur, payload_end, property >> 4, 0)?;
            let frag_offset = read_do2(bytes, &mut cur, payload_end, property >> 2, 0)?;
            let replic_size = read_do2(bytes, &mut cur, payload_end, property, 0)? as usize;
            let replic_end = cur
                .checked_add(replic_size)
                .ok_or_else(|| asf_error("replicated data overflow"))?;
            if replic_end > payload_end {
                return Err(asf_error("replicated data exceeds payload area"));
            }

            let mut frag_offset_target = 0usize;
            let mut obj_size = 0usize;
            if replic_size >= 8 {
                if cur.checked_add(8).is_none_or(|end| end > payload_end) {
                    return Err(asf_error("truncated replicated data"));
                }
                obj_size = asf_u32(bytes, cur)? as usize;
                if obj_size == 0 || obj_size >= (1 << 24) {
                    return Err(asf_error("invalid object size"));
                }
                // bytes[cur + 4..cur + 8] hold the fragment timestamp (unused).
                frag_offset_target = frag_offset as usize;
                cur = replic_end;
            } else if replic_size == 1 {
                cur = replic_end;
            } else if replic_size != 0 {
                return Err(asf_error("unsupported replicated data length"));
            }

            let frag_size = if flags & 0x01 != 0 {
                read_do2(bytes, &mut cur, payload_end, segsize_type >> 6, 0)? as usize
            } else {
                payload_end - cur
            };
            let available = payload_end - cur;
            if frag_size > available {
                let diff = frag_size - available;
                if diff > remaining_pad {
                    return Err(asf_error("payload fragment exceeds padding"));
                }
                payload_end += diff;
                remaining_pad -= diff;
            }
            if cur
                .checked_add(frag_size)
                .is_none_or(|end| end > payload_end)
            {
                return Err(asf_error("truncated payload"));
            }
            let payload = &bytes[cur..cur + frag_size];
            cur += frag_size;

            if stream_id == audio_stream_number {
                if replic_size >= 8 {
                    if frag_offset_target > obj_size
                        || payload.len() > obj_size - frag_offset_target
                    {
                        assembly = vec![0u8; obj_size];
                        filled = 0;
                        continue;
                    }
                    if assembly.len() != obj_size || (frag_offset_target == 0 && filled > 0) {
                        assembly = vec![0u8; obj_size];
                        filled = 0;
                    }
                    assembly[frag_offset_target..frag_offset_target + payload.len()]
                        .copy_from_slice(payload);
                    filled = filled.max(frag_offset_target + payload.len());
                    if filled >= obj_size {
                        payloads.push(std::mem::take(&mut assembly));
                        filled = 0;
                    }
                } else if !payload.is_empty() {
                    payloads.push(payload.to_vec());
                }
            }
        }

        pos = packet_end;
        parsed += 1;
    }

    if payloads.is_empty() {
        return Err(asf_error("no audio payloads found"));
    }
    audio.payloads = payloads;
    Ok(audio)
}

fn decode_wma(bytes: &[u8]) -> Result<DecodedAudio, String> {
    use oxideav_core::Decoder as _;
    let conv_prof = std::env::var_os("CONV_PROF").is_some();
    let t0 = std::time::Instant::now();
    let stream = parse_asf(bytes)?;
    let channels = stream.channels as usize;
    let t_parse = t0.elapsed();
    let mut params =
        oxideav_core::CodecParameters::audio(oxideav_core::CodecId::new(if stream.tag == 0x0160 {
            "wma1"
        } else {
            "wma2"
        }));
    params.sample_rate = Some(stream.sample_rate);
    params.channels = Some(stream.channels);
    params.bit_rate = Some(u64::from(stream.avg_bytes_per_sec.max(1)) * 8);
    params.tag = Some(oxideav_core::CodecTag::wave_format(stream.tag));
    params.extradata = stream.extra.clone();

    let mut decoder =
        oxideav_wma::WmaDecoder::from_params(&params).map_err(|error| error.to_string())?;
    let mut samples: Vec<f32> = Vec::new();
    {
        let per_sec = u64::from(stream.avg_bytes_per_sec.max(1));
        let estimate = (bytes.len() as u64)
            .saturating_mul(u64::from(stream.sample_rate))
            .saturating_mul(u64::from(stream.channels))
            / per_sec;
        let estimate = usize::try_from(estimate).unwrap_or(usize::MAX).min(1 << 29);
        samples.reserve(estimate.saturating_add(4096));
    }
    let time_base = oxideav_core::TimeBase::new(1, i64::from(stream.sample_rate));
    let t1 = std::time::Instant::now();
    for payload in stream.payloads {
        let packet = oxideav_core::Packet::new(0, time_base, payload);
        decoder
            .send_packet(&packet)
            .map_err(|error| error.to_string())?;
    }
    let t_send = t1.elapsed();
    let t2 = std::time::Instant::now();
    decoder
        .flush_into_samples(&mut samples)
        .map_err(|error| error.to_string())?;
    let t_flush = t2.elapsed();
    if conv_prof {
        eprintln!(
            "dec_wma: parse={:?} send={:?} flush={:?}",
            t_parse, t_send, t_flush
        );
    }

    if samples.is_empty() {
        return Err("no audio data decoded".to_string());
    }

    // `oxideav-wma` 0.0.6 synthesises every block with the v2 normalisation only. WMA v1
    // additionally scales each block by `sqrt(block_len / 2)` (ffmpeg `wmadec.c`:
    // `mdct_norm = 1 / n4; if (version == 1) mdct_norm *= sqrt(n4)`), which the crate
    // omits, leaving v1 output 16-32x too quiet (1/32 at 44.1 kHz, frame_length 2048).
    // Fixed-block v1 streams use one block size for the whole file, so post-scaling the
    // decoded samples restores the documented loudness.
    if stream.tag == 0x0160 {
        let frame_length = match stream.sample_rate {
            0..=16_000 => 512u32,
            16_001..=32_000 => 1024,
            _ => 2048,
        };
        let gain = ((frame_length / 2) as f32).sqrt();
        for sample in &mut samples {
            *sample *= gain;
        }
        sanitize(&mut samples);
    }

    Ok(DecodedAudio {
        sample_rate: stream.sample_rate,
        channels,
        samples,
    })
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

/// Quantise `samples` into little-endian signed 16-bit PCM at `dst`,
/// exactly matching `(sample * 32768.0).round().clamp(-32768.0, 32767.0) as i16`
/// (`round` = nearest, half away from zero; NaN converts to 0), AVX2.
/// Returns the number of leading samples written (a multiple of 16);
/// the caller handles the remainder scalar.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[allow(unsafe_code)]
unsafe fn quantize_s16_avx2(samples: &[f32], dst: &mut [u8]) -> usize {
    use std::arch::x86_64::*;
    let n = samples.len();
    let mut i = 0usize;
    let scale = _mm256_set1_ps(32768.0);
    let half = _mm256_set1_ps(0.5);
    let minv = _mm256_set1_ps(-32768.0);
    let maxv = _mm256_set1_ps(32767.0);
    let sign = _mm256_set1_ps(-0.0);
    let zero = _mm256_setzero_ps();
    // SAFETY: AVX2 availability is checked by the caller; the loop
    // stays within `samples` (16 f32 per step) and `dst` (32 bytes).
    unsafe {
        while i + 16 <= n {
            let v0 = _mm256_mul_ps(_mm256_loadu_ps(samples.as_ptr().add(i)), scale);
            let v1 = _mm256_mul_ps(_mm256_loadu_ps(samples.as_ptr().add(i + 8)), scale);
            // round half away from zero = sign(x) * floor(|x| + 0.5)
            let a0 = _mm256_andnot_ps(sign, v0);
            let a1 = _mm256_andnot_ps(sign, v1);
            let f0 = _mm256_floor_ps(_mm256_add_ps(a0, half));
            let f1 = _mm256_floor_ps(_mm256_add_ps(a1, half));
            let r0 = _mm256_or_ps(f0, _mm256_and_ps(v0, sign));
            let r1 = _mm256_or_ps(f1, _mm256_and_ps(v1, sign));
            let c0 = _mm256_min_ps(_mm256_max_ps(r0, minv), maxv);
            let c1 = _mm256_min_ps(_mm256_max_ps(r1, minv), maxv);
            // NaN samples convert to 0 (`as i16` of NaN).
            let nan0 = _mm256_cmp_ps(v0, v0, _CMP_UNORD_Q);
            let nan1 = _mm256_cmp_ps(v1, v1, _CMP_UNORD_Q);
            let c0 = _mm256_blendv_ps(c0, zero, nan0);
            let c1 = _mm256_blendv_ps(c1, zero, nan1);
            let q0 = _mm256_cvttps_epi32(c0);
            let q1 = _mm256_cvttps_epi32(c1);
            let packed = _mm256_packs_epi32(q0, q1);
            let ordered = _mm256_permute4x64_epi64(packed, 0xD8);
            _mm256_storeu_si256(dst.as_mut_ptr().add(i * 2) as *mut __m256i, ordered);
            i += 16;
        }
    }
    i
}

fn encode_wav(
    samples: &[f32],
    rate: u32,
    channels: u16,
    _bitrate_kbps: u32,
) -> Result<Vec<u8>, String> {
    let data_len = samples
        .len()
        .checked_mul(2)
        .ok_or_else(|| "WAV data is too large".to_string())?;
    let data_len_u32 = u32::try_from(data_len).map_err(|_| "WAV data is too large".to_string())?;
    let riff_size = 36u32
        .checked_add(data_len_u32)
        .ok_or_else(|| "WAV data is too large".to_string())?;
    let block_align = channels
        .checked_mul(2)
        .ok_or_else(|| "WAV channel count is too large".to_string())?;
    let byte_rate = rate
        .checked_mul(u32::from(block_align))
        .ok_or_else(|| "WAV byte rate is too large".to_string())?;

    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len_u32.to_le_bytes());
    let base = out.len();
    out.resize(base + data_len, 0);
    let dst = &mut out[base..];
    let mut done = 0usize;
    #[cfg(target_arch = "x86_64")]
    {
        if samples.len() >= 16 && std::is_x86_feature_detected!("avx2") {
            done = unsafe { quantize_s16_avx2(samples, dst) };
        }
    }
    for (slot, &sample) in dst[done * 2..]
        .chunks_exact_mut(2)
        .zip(samples[done..].iter())
    {
        let quantized = (sample * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
        slot.copy_from_slice(&quantized.to_le_bytes());
    }
    Ok(out)
}

fn encode_flac(
    samples: &[f32],
    rate: u32,
    channels: u16,
    _bitrate_kbps: u32,
) -> Result<Vec<u8>, String> {
    let bytes = quantize_s16le_bytes(samples);
    let mut encoder = rusty_flac::Encoder::new(rate, u32::from(channels), 16)
        .map_err(|error| error.to_string())?;
    encoder
        .push_s16le_bytes(&bytes)
        .map_err(|error| error.to_string())?;
    Ok(encoder.finish())
}

fn encode_mp3(
    samples: &[f32],
    rate: u32,
    channels: u16,
    bitrate_kbps: u32,
) -> Result<Vec<u8>, String> {
    let mut encoder = rusty_mp3::Mp3Encoder::new(rusty_mp3::Mp3EncoderConfig {
        bitrate_kbps,
        vbr_quality: None,
    });
    encoder
        .push_pcm_f32(samples, channels, rate)
        .map_err(|error| error.to_string())?;
    encoder.finish();
    let mut out = Vec::new();
    loop {
        match encoder.next_packet() {
            Ok(packet) => out.extend_from_slice(&packet),
            Err(rusty_mp3::Error::Eof) | Err(rusty_mp3::Error::Again) => break,
            Err(error) => return Err(error.to_string()),
        }
    }
    if out.is_empty() {
        return Err("MP3 encoder produced no output".to_string());
    }
    Ok(out)
}

fn encode_ogg(
    samples: &[f32],
    rate: u32,
    channels: u16,
    bitrate_kbps: u32,
) -> Result<Vec<u8>, String> {
    use ogg::writing::{PacketWriteEndInfo, PacketWriter};

    let mut encoder = rusty_vorbis::VorbisEncoder::new(rusty_vorbis::VorbisEncoderConfig {
        bitrate_bps: Some(bitrate_kbps * 1000),
        ..Default::default()
    });
    encoder
        .push_pcm_f32(samples, channels, rate)
        .map_err(|error| error.to_string())?;
    encoder.finish();

    let mut packets = Vec::new();
    loop {
        match encoder.next_packet() {
            Ok(packet) => {
                if packet.data.is_empty() {
                    return Err("Vorbis encoder produced an empty packet".to_string());
                }
                packets.push(packet);
            }
            Err(rusty_vorbis::Error::Eof) | Err(rusty_vorbis::Error::Again) => break,
            Err(error) => return Err(error.to_string()),
        }
    }
    if packets.is_empty() {
        return Err("Vorbis encoder produced no output".to_string());
    }

    let mut writer = PacketWriter::new(Vec::<u8>::new());
    let last_index = packets.len() - 1;
    for (index, packet) in packets.iter().enumerate() {
        let end_info = if index == last_index {
            PacketWriteEndInfo::EndStream
        } else if packet.pts == 0 && packet.duration == 0 {
            PacketWriteEndInfo::EndPage
        } else {
            PacketWriteEndInfo::NormalPacket
        };
        let absgp = packet.pts.max(0) as u64;
        writer
            .write_packet(packet.data.as_slice(), OGG_SERIAL, end_info, absgp)
            .map_err(|error| error.to_string())?;
    }
    Ok(writer.into_inner())
}

fn encode_m4a(
    samples: &[f32],
    rate: u32,
    channels: u16,
    bitrate_kbps: u32,
) -> Result<Vec<u8>, String> {
    use shiguredo_mp4::boxes::{AudioSampleEntryFields, EsdsBox, Mp4aBox, SampleEntry};
    use shiguredo_mp4::descriptors::{
        DecoderConfigDescriptor, DecoderSpecificInfo, EsDescriptor, SlConfigDescriptor,
    };
    use shiguredo_mp4::mux::{Mp4FileMuxer, Sample};
    use shiguredo_mp4::{FixedPointNumber, TrackKind, Uint};

    let bitrate_bps = bitrate_kbps * 1000;
    let mut config = rusty_aac::AacEncoderConfig::default();
    config.bitrate_bps = bitrate_bps;
    let mut encoder = rusty_aac::AacEncoder::new(config);
    encoder
        .push_pcm(samples, channels, rate)
        .map_err(|error| error.to_string())?;
    encoder.finish();

    let mut frames = Vec::new();
    loop {
        match encoder.next_packet() {
            Ok(packet) => frames.push(packet),
            Err(rusty_aac::Error::Eof) | Err(rusty_aac::Error::Again) => break,
            Err(error) => return Err(error.to_string()),
        }
    }
    if frames.is_empty() {
        return Err("AAC encoder produced no output".to_string());
    }

    let timescale = NonZeroU32::new(rate).ok_or_else(|| "invalid sample rate".to_string())?;
    let sample_entry = SampleEntry::Mp4a(Mp4aBox {
        audio: AudioSampleEntryFields {
            data_reference_index: AudioSampleEntryFields::DEFAULT_DATA_REFERENCE_INDEX,
            channelcount: channels,
            samplesize: AudioSampleEntryFields::DEFAULT_SAMPLESIZE,
            samplerate: FixedPointNumber::new(rate.min(u32::from(u16::MAX)) as u16, 0u16),
        },
        esds_box: EsdsBox {
            es: EsDescriptor {
                es_id: EsDescriptor::MIN_ES_ID,
                stream_priority: EsDescriptor::LOWEST_STREAM_PRIORITY,
                depends_on_es_id: None,
                url_string: None,
                ocr_es_id: None,
                dec_config_descr: DecoderConfigDescriptor {
                    object_type_indication:
                        DecoderConfigDescriptor::OBJECT_TYPE_INDICATION_AUDIO_ISO_IEC_14496_3,
                    stream_type: DecoderConfigDescriptor::STREAM_TYPE_AUDIO,
                    up_stream: DecoderConfigDescriptor::UP_STREAM_FALSE,
                    buffer_size_db: Uint::<u32, 24>::new(0),
                    max_bitrate: bitrate_bps,
                    avg_bitrate: bitrate_bps,
                    dec_specific_info: Some(DecoderSpecificInfo {
                        payload: rusty_aac::audio_specific_config_bytes(rate, channels),
                    }),
                },
                sl_config_descr: SlConfigDescriptor,
            },
        },
        unknown_boxes: Vec::new(),
    });

    let mut muxer = Mp4FileMuxer::new().map_err(|error| error.to_string())?;
    let mut out = muxer.initial_boxes_bytes().to_vec();
    for (index, frame) in frames.iter().enumerate() {
        let data_offset =
            u64::try_from(out.len()).map_err(|_| "M4A output is too large".to_string())?;
        out.extend_from_slice(&frame.data);
        muxer
            .append_sample(&Sample {
                track_kind: TrackKind::Audio,
                sample_entry: if index == 0 {
                    Some(sample_entry.clone())
                } else {
                    None
                },
                keyframe: true,
                timescale,
                duration: frame.duration,
                composition_time_offset: None,
                data_offset,
                data_size: frame.data.len(),
            })
            .map_err(|error| error.to_string())?;
    }

    let finalized = muxer.finalize().map_err(|error| error.to_string())?;
    let target_len = out
        .len()
        .checked_add(finalized.moov_box_size())
        .ok_or_else(|| "M4A output is too large".to_string())?;
    out.resize(target_len, 0);
    for (offset, chunk) in finalized.offset_and_bytes_pairs() {
        let start =
            usize::try_from(offset).map_err(|_| "M4A moov offset is out of range".to_string())?;
        let end = start
            .checked_add(chunk.len())
            .ok_or_else(|| "M4A output is too large".to_string())?;
        if end > out.len() {
            return Err("M4A muxer wrote outside the output buffer".to_string());
        }
        out[start..end].copy_from_slice(chunk);
    }

    // Retag the leading 28-byte ftyp box as an M4A container.
    if out.len() >= 28 && &out[4..8] == b"ftyp" {
        out[8..12].copy_from_slice(b"M4A ");
        out[12..16].copy_from_slice(&0u32.to_be_bytes());
        out[16..20].copy_from_slice(b"M4A ");
        out[20..24].copy_from_slice(b"isom");
        out[24..28].copy_from_slice(b"iso2");
    }
    Ok(out)
}

fn wma_dts(payload_index: u128, block_align: usize, bitrate_bps: u32) -> u32 {
    let ticks = (payload_index * block_align as u128 * 8000) / bitrate_bps as u128;
    ticks.min(u32::MAX as u128) as u32
}

fn encode_wma(
    samples: &[f32],
    rate: u32,
    channels: u16,
    bitrate_kbps: u32,
) -> Result<Vec<u8>, String> {
    use oxideav_core::Encoder as _;

    let bitrate_bps = bitrate_kbps * 1000;
    let mut params = oxideav_core::CodecParameters::audio(oxideav_core::CodecId::new("wma2"));
    params.sample_rate = Some(rate);
    params.channels = Some(channels);
    params.bit_rate = Some(u64::from(bitrate_bps));
    params.tag = Some(oxideav_core::CodecTag::wave_format(0x0161));
    params.extradata = Vec::new();

    let conv_prof = std::env::var_os("CONV_PROF").is_some();
    let t0 = std::time::Instant::now();
    let mut encoder =
        oxideav_wma::WmaEncoder::from_params(&params).map_err(|error| error.to_string())?;
    let t_setup = t0.elapsed();
    let block_align = usize::from(encoder.block_align());
    if block_align == 0 || block_align > usize::from(u16::MAX) {
        return Err("WMA encoder produced an invalid block alignment".to_string());
    }
    let channels_usize = usize::from(channels);
    let total_frames = samples.len() / channels_usize;
    let mut position = 0usize;
    let t1 = std::time::Instant::now();
    while position < total_frames {
        let count = (total_frames - position).min(65_536);
        let chunk = &samples[position * channels_usize..(position + count) * channels_usize];
        let mut data = vec![0u8; chunk.len() * 4];
        for (slot, &sample) in data.chunks_exact_mut(4).zip(chunk.iter()) {
            slot.copy_from_slice(&sample.to_le_bytes());
        }
        let frame = oxideav_core::Frame::Audio(oxideav_core::AudioFrame {
            samples: count as u32,
            pts: Some(position as i64),
            data: vec![data],
        });
        encoder
            .send_frame(&frame)
            .map_err(|error| error.to_string())?;
        position += count;
    }

    let t_send = t1.elapsed();
    // Capture the encoder's WAVEFORMATEXTENSIBLE before flushing completes the stream.
    let output_params = encoder.output_params().clone();
    let t2 = std::time::Instant::now();
    encoder.flush().map_err(|error| error.to_string())?;
    let t_flush = t2.elapsed();

    let extradata = &output_params.extradata;
    if extradata.len() != 10 || extradata[4..6] != [0x0f, 0x00] {
        return Err("WMA encoder produced unexpected codec configuration".to_string());
    }

    let t3 = std::time::Instant::now();
    let mut payloads: Vec<Vec<u8>> = Vec::new();
    loop {
        match encoder.receive_packet() {
            Ok(packet) => {
                if packet.data.len() != block_align {
                    return Err(format!(
                        "WMA packet size mismatch: expected {block_align}, got {}",
                        packet.data.len()
                    ));
                }
                payloads.push(packet.data);
            }
            Err(error) if error.is_starved() => break,
            Err(error) => return Err(error.to_string()),
        }
    }
    let t_recv = t3.elapsed();
    if payloads.is_empty() {
        return Err("WMA encoder produced no output".to_string());
    }
    let t4 = std::time::Instant::now();

    // --- ASF muxing -------------------------------------------------------
    let block_align_u32 = block_align as u32;
    let block_align_u16 = block_align as u16;
    let candidate = 13usize + 17 + block_align;
    let packet_size = if candidate <= 3200 { 3200 } else { candidate };
    let n_max = (((packet_size - 12) / (17 + block_align)).max(1)).min(63);
    let num_packets = payloads.len().div_ceil(n_max);
    let num_packets_u64 =
        u64::try_from(num_packets).map_err(|_| "WMA stream has too many packets".to_string())?;
    let packet_payload_bytes = num_packets_u64
        .checked_mul(packet_size as u64)
        .ok_or_else(|| "WMA stream is too large".to_string())?;
    let file_size = (ASF_HEADER_SIZE as u64 + ASF_DATA_PREFIX as u64)
        .checked_add(packet_payload_bytes)
        .ok_or_else(|| "WMA stream is too large".to_string())?;
    let data_object_size = (ASF_DATA_PREFIX as u64)
        .checked_add(packet_payload_bytes)
        .ok_or_else(|| "WMA stream is too large".to_string())?;

    let send_duration = ((total_frames as u128 * 10_000_000) / u128::from(rate)) as u64;
    let play_duration = send_duration
        .checked_add(31_000_000)
        .ok_or_else(|| "WMA stream is too long".to_string())?;
    let avg_bytes_per_sec = (bitrate_bps / 8).max(1);

    let mut out = Vec::with_capacity(file_size as usize);

    // Header object (294 bytes).
    out.extend_from_slice(&ASF_HEADER_GUID);
    out.extend_from_slice(&(ASF_HEADER_SIZE as u64).to_le_bytes());
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&[0x01, 0x02]);

    // File Properties object (104 bytes).
    out.extend_from_slice(&ASF_FILE_PROPERTIES_GUID);
    out.extend_from_slice(&104u64.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]); // file id
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&116_444_736_000_000_000u64.to_le_bytes());
    out.extend_from_slice(&num_packets_u64.to_le_bytes());
    out.extend_from_slice(&play_duration.to_le_bytes());
    out.extend_from_slice(&send_duration.to_le_bytes());
    out.extend_from_slice(&3100u64.to_le_bytes()); // preroll
    out.extend_from_slice(&2u32.to_le_bytes()); // flags: seekable
    out.extend_from_slice(&(packet_size as u32).to_le_bytes());
    out.extend_from_slice(&(packet_size as u32).to_le_bytes());
    out.extend_from_slice(&bitrate_bps.to_le_bytes()); // max bitrate

    // Header Extension object (46 bytes, empty extension data).
    out.extend_from_slice(&ASF_HEADER_EXTENSION_GUID);
    out.extend_from_slice(&46u64.to_le_bytes());
    out.extend_from_slice(&ASF_HEADER_EXTENSION_RESERVED_GUID);
    out.extend_from_slice(&6u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    // Stream Properties object (114 bytes).
    out.extend_from_slice(&ASF_STREAM_PROPERTIES_GUID);
    out.extend_from_slice(&114u64.to_le_bytes());
    out.extend_from_slice(&ASF_AUDIO_MEDIA_GUID);
    out.extend_from_slice(&ASF_AUDIO_SPREAD_GUID);
    out.extend_from_slice(&0u64.to_le_bytes()); // time offset
    out.extend_from_slice(&28u32.to_le_bytes()); // type-specific data length
    out.extend_from_slice(&8u32.to_le_bytes()); // error-correction data length
    out.extend_from_slice(&1u16.to_le_bytes()); // stream number 1, unencrypted
    out.extend_from_slice(&0u32.to_le_bytes()); // reserved
    // WAVEFORMATEX (28 bytes).
    out.extend_from_slice(&0x0161u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&avg_bytes_per_sec.to_le_bytes());
    out.extend_from_slice(&block_align_u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(&10u16.to_le_bytes()); // cbSize
    out.extend_from_slice(extradata); // 10 bytes
    // Error Correction Data (8 bytes).
    let [ba_lo, ba_hi] = block_align_u16.to_le_bytes();
    out.extend_from_slice(&[0x01, ba_lo, ba_hi, ba_lo, ba_hi, 0x01, 0x00, 0x00]);

    // Data object header + prefix (50 bytes); packet payloads follow.
    out.extend_from_slice(&ASF_DATA_GUID);
    out.extend_from_slice(&data_object_size.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]); // file id
    out.extend_from_slice(&num_packets_u64.to_le_bytes());
    out.extend_from_slice(&0x0101u16.to_le_bytes());
    debug_assert_eq!(out.len(), ASF_HEADER_SIZE + ASF_DATA_PREFIX);

    for (chunk_index, chunk) in payloads.chunks(n_max).enumerate() {
        let count = chunk.len();
        let first_index = (chunk_index * n_max) as u128;
        let mut packet = vec![0u8; packet_size];
        let remaining = packet_size - 12 - count * (17 + block_align);
        let (flags, pad_field_len) = if remaining == 0 {
            (0x01u8, 0usize)
        } else if remaining <= 256 {
            packet[5] = (remaining - 1) as u8;
            (0x09u8, 1usize)
        } else {
            packet[5..7].copy_from_slice(&((remaining - 2) as u16).to_le_bytes());
            (0x11u8, 2usize)
        };
        packet[0] = 0x82;
        packet[1] = 0x00;
        packet[2] = 0x00;
        packet[3] = flags;
        packet[4] = 0x5d;

        let header = 5 + pad_field_len;
        let first_dts = wma_dts(first_index, block_align, bitrate_bps);
        packet[header..header + 4].copy_from_slice(&first_dts.to_le_bytes());
        let duration = if count <= 1 {
            0u16
        } else {
            let last_dts = wma_dts(first_index + (count - 1) as u128, block_align, bitrate_bps);
            last_dts.saturating_sub(first_dts).min(u32::from(u16::MAX)) as u16
        };
        packet[header + 4..header + 6].copy_from_slice(&duration.to_le_bytes());
        packet[header + 6] = 0x80 | (count as u8);

        let mut cursor = header + 7;
        for (offset, payload) in chunk.iter().enumerate() {
            let payload_index = first_index + offset as u128;
            packet[cursor] = 0x01; // stream number 1, key frame
            packet[cursor + 1] = ((payload_index + 1) % 256) as u8;
            packet[cursor + 2..cursor + 6].copy_from_slice(&0u32.to_le_bytes());
            packet[cursor + 6] = 8; // replicated data length
            packet[cursor + 7..cursor + 11].copy_from_slice(&block_align_u32.to_le_bytes());
            let frag_timestamp =
                3100u32.saturating_add(wma_dts(payload_index, block_align, bitrate_bps));
            packet[cursor + 11..cursor + 15].copy_from_slice(&frag_timestamp.to_le_bytes());
            packet[cursor + 15..cursor + 17].copy_from_slice(&block_align_u16.to_le_bytes());
            cursor += 17;
            packet[cursor..cursor + block_align].copy_from_slice(payload);
            cursor += block_align;
        }
        out.extend_from_slice(&packet);
    }
    if conv_prof {
        eprintln!(
            "enc_wma: setup={:?} send={:?} flush={:?} recv={:?} mux={:?} total={:?}",
            t_setup,
            t_send,
            t_flush,
            t_recv,
            t4.elapsed(),
            t0.elapsed()
        );
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Orchestration
// ---------------------------------------------------------------------------

fn encode_audio(
    samples: &[f32],
    rate: u32,
    channels: u16,
    codec: OutputCodec,
    settings: &AudioSettings,
) -> Result<Vec<u8>, String> {
    match codec {
        OutputCodec::M4a => encode_m4a(samples, rate, channels, settings.bitrate_kbps),
        OutputCodec::Mp3 => encode_mp3(samples, rate, channels, settings.bitrate_kbps),
        OutputCodec::Wav => encode_wav(samples, rate, channels, settings.bitrate_kbps),
        OutputCodec::Flac => encode_flac(samples, rate, channels, settings.bitrate_kbps),
        OutputCodec::Ogg => encode_ogg(samples, rate, channels, settings.bitrate_kbps),
        OutputCodec::Wma => encode_wma(samples, rate, channels, settings.bitrate_kbps),
    }
}

fn convert_bytes(
    bytes: &[u8],
    input_id: &str,
    codec: OutputCodec,
    settings: &AudioSettings,
) -> Result<Vec<u8>, ConvertError> {
    let conv_prof = std::env::var_os("CONV_PROF").is_some();
    let t0 = std::time::Instant::now();
    let decoded = decode_bytes(bytes, input_id)
        .map_err(|error| ConvertError::general(format!("Failed to decode audio: {error}")))?;
    let t_dec = t0.elapsed();
    if decoded.sample_rate == 0 || decoded.channels == 0 || decoded.channels > MAX_CHANNELS as usize
    {
        return Err(ConvertError::general(format!(
            "Failed to decode audio: unsupported audio stream ({} Hz, {} channels)",
            decoded.sample_rate, decoded.channels
        )));
    }

    let src_rate = decoded.sample_rate;
    let src_channels = decoded.channels;
    // Every decoder returns finite samples (non-finite values are zeroed).
    let mut output_samples = decoded.samples;

    let dst_channels = match settings.channels {
        Some(channels) => channels as usize,
        None => (src_channels as u32).clamp(1, codec.max_channels()) as usize,
    };
    let dst_rate = match settings.sample_rate {
        Some(rate) => rate,
        None => match codec.allowed_rates() {
            Some(allowed) => nearest_rate(src_rate, allowed),
            None => src_rate,
        },
    };

    let mut transformed = false;
    if src_channels != dst_channels {
        output_samples = mix_channels(&output_samples, src_channels, dst_channels);
        transformed = true;
    }
    if src_rate != dst_rate {
        output_samples = resample(&output_samples, src_rate, dst_rate, dst_channels);
        transformed = true;
    }
    if transformed {
        sanitize(&mut output_samples);
    }
    if output_samples.is_empty() {
        return Err(ConvertError::general(
            "Failed to encode audio: no audio samples",
        ));
    }

    let channels = u16::try_from(dst_channels)
        .map_err(|_| ConvertError::general("Failed to encode audio: too many channels"))?;
    let t1 = std::time::Instant::now();
    let out = encode_audio(&output_samples, dst_rate, channels, codec, settings)
        .map_err(|error| ConvertError::general(format!("Failed to encode audio: {error}")))?;
    if conv_prof {
        eprintln!(
            "conv: dec={:?} enc={:?} total={:?}",
            t_dec,
            t1.elapsed(),
            t0.elapsed()
        );
    }
    Ok(out)
}
