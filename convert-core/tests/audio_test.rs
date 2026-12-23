//! Tests for the native pure-Rust audio handler (WAV, FLAC, MP3, Ogg Vorbis, M4A/M4B, WMA).
//!
//! Fixtures under `tests/fixtures/audio/` were generated locally with ffmpeg 9.1 from a
//! synthesized 440 Hz tone (see the file names for the encoded format). Synthetic PCM inputs
//! for mixing and resampling checks are built in memory by the helpers below.

use convert_core::errors::ConvertError;
use convert_core::format_handler::{FileData, FileFormat, FormatHandler};
use convert_core::formats::{Category, FormatCategory};
use convert_core::handlers::audio::AudioHandler;
use convert_core::settings::{ConvertOptions, FormatOptionDecl};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;

const ASF_HEADER_GUID: [u8; 16] = [
    0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11, 0xa6, 0xd9, 0x00, 0xaa, 0x00, 0x62, 0xce, 0x6c,
];

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/audio")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn formats(handler: &AudioHandler) -> HashMap<String, FileFormat> {
    handler
        .definition()
        .supported_formats
        .as_ref()
        .expect("supported formats")
        .iter()
        .map(|format| (format.internal.clone(), format.clone()))
        .collect()
}

fn initialized() -> AudioHandler {
    let mut handler = AudioHandler::new();
    handler.init().expect("init");
    handler
}

fn file(name: &str, bytes: Vec<u8>) -> FileData {
    FileData {
        name: name.to_string(),
        path: None,
        bytes,
    }
}

fn convert_named(
    handler: &mut AudioHandler,
    from: &str,
    to: &str,
    name: &str,
    bytes: Vec<u8>,
) -> Result<Vec<FileData>, ConvertError> {
    let formats = formats(handler);
    let from_format = formats
        .get(from)
        .unwrap_or_else(|| panic!("missing input format {from}"))
        .clone();
    let to_format = formats
        .get(to)
        .unwrap_or_else(|| panic!("missing output format {to}"))
        .clone();
    handler.do_convert(&[file(name, bytes)], &from_format, &to_format)
}

fn convert_to(
    handler: &mut AudioHandler,
    from: &str,
    to: &str,
    bytes: Vec<u8>,
) -> Result<Vec<u8>, ConvertError> {
    convert_named(handler, from, to, "input.bin", bytes).map(|mut files| {
        assert_eq!(files.len(), 1);
        files.remove(0).bytes
    })
}

fn convert_with_options(
    handler: &mut AudioHandler,
    from: &str,
    to: &str,
    bytes: Vec<u8>,
    options: &[(&str, Value)],
) -> Result<Vec<u8>, ConvertError> {
    let formats = formats(handler);
    let from_format = formats[from].clone();
    let to_format = formats[to].clone();
    let mut map = ConvertOptions::new();
    for (key, value) in options {
        map.insert((*key).to_string(), value.clone());
    }
    let outputs = handler.do_convert_with_options(
        &[file("input.bin", bytes)],
        &from_format,
        &to_format,
        &map,
    )?;
    assert_eq!(outputs.len(), 1);
    Ok(outputs.into_iter().next().unwrap().bytes)
}

fn expect_error(result: Result<Vec<u8>, ConvertError>) -> ConvertError {
    match result {
        Ok(bytes) => panic!("expected an error, got {} bytes", bytes.len()),
        Err(error) => error,
    }
}

// ---------------------------------------------------------------------------
// Synthetic WAV inputs and WAV parsing
// ---------------------------------------------------------------------------

fn encode_test_wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
    assert!(channels >= 1);
    assert_eq!(samples.len() % usize::from(channels), 0);
    let data_len = u32::try_from(samples.len() * 2).expect("test wav size");
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

fn constant_wav(rate: u32, channels: u16, values: &[i16], frames: usize) -> Vec<u8> {
    assert_eq!(usize::from(channels), values.len());
    let mut samples = Vec::with_capacity(frames * values.len());
    for _ in 0..frames {
        samples.extend_from_slice(values);
    }
    encode_test_wav(rate, channels, &samples)
}

/// Stereo/mono tone where every channel can carry a different frequency.
fn tone_wav(rate: u32, frequencies: &[f64], frames: usize) -> Vec<u8> {
    assert!(!frequencies.is_empty());
    let channels = frequencies.len() as u16;
    let mut samples = Vec::with_capacity(frames * frequencies.len());
    for frame in 0..frames {
        for (channel, &frequency) in frequencies.iter().enumerate() {
            let amplitude = if channel == 0 { 14000.0 } else { 9000.0 };
            let t = frame as f64 / f64::from(rate);
            let value = (amplitude * (2.0 * std::f64::consts::PI * frequency * t).sin()).round();
            samples.push(value as i16);
        }
    }
    encode_test_wav(rate, channels, &samples)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Wav {
    rate: u32,
    channels: u16,
    samples: Vec<i16>,
}

impl Wav {
    fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }

    fn channel(&self, channel: usize) -> impl Iterator<Item = i16> + '_ {
        let channels = usize::from(self.channels);
        self.samples.iter().skip(channel).step_by(channels).copied()
    }
}

/// Parses the canonical 44-byte PCM WAV written by the handler.
fn parse_wav(bytes: &[u8]) -> Wav {
    assert!(bytes.len() >= 44, "wav too short");
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(
        u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize,
        bytes.len() - 8,
        "RIFF size"
    );
    assert_eq!(&bytes[8..12], b"WAVE");
    assert_eq!(&bytes[12..16], b"fmt ");
    assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 16);
    assert_eq!(
        u16::from_le_bytes(bytes[20..22].try_into().unwrap()),
        1,
        "PCM tag"
    );
    let channels = u16::from_le_bytes(bytes[22..24].try_into().unwrap());
    let rate = u32::from_le_bytes(bytes[24..28].try_into().unwrap());
    let byte_rate = u32::from_le_bytes(bytes[28..32].try_into().unwrap());
    let block_align = u16::from_le_bytes(bytes[32..34].try_into().unwrap());
    assert_eq!(byte_rate, rate * u32::from(channels) * 2, "byte rate");
    assert_eq!(block_align, channels * 2, "block align");
    assert_eq!(
        u16::from_le_bytes(bytes[34..36].try_into().unwrap()),
        16,
        "bits"
    );
    assert_eq!(&bytes[36..40], b"data");
    let data_len = u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize;
    assert_eq!(bytes.len(), 44 + data_len, "data size");
    assert_eq!(data_len % (usize::from(channels) * 2), 0);
    let samples = bytes[44..]
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    Wav {
        rate,
        channels,
        samples,
    }
}

fn decode_to_wav(handler: &mut AudioHandler, input_id: &str, bytes: Vec<u8>) -> Wav {
    let out = convert_to(handler, input_id, "wav", bytes).expect("decode to wav");
    parse_wav(&out)
}

fn rms(wav: &Wav) -> f64 {
    let sum: f64 = wav
        .samples
        .iter()
        .map(|&sample| {
            let value = f64::from(sample) / 32768.0;
            value * value
        })
        .sum();
    (sum / wav.samples.len() as f64).sqrt()
}

/// Estimates a pure tone's frequency from positive-going zero crossings in the middle 80%.
fn approx_freq_hz(wav: &Wav, channel: usize) -> f64 {
    let samples: Vec<f64> = wav.channel(channel).map(f64::from).collect();
    let trim = samples.len() / 10;
    let segment = &samples[trim..samples.len() - trim];
    let mut crossings = 0usize;
    for index in 1..segment.len() {
        if segment[index - 1] < 0.0 && segment[index] >= 0.0 {
            crossings += 1;
        }
    }
    crossings as f64 * f64::from(wav.rate) / segment.len() as f64
}

// ---------------------------------------------------------------------------
// Definition
// ---------------------------------------------------------------------------

#[test]
fn definition_declares_audio_formats_options_and_flags() {
    let mut handler = AudioHandler::new();
    let definition = handler.definition();
    assert_eq!(definition.name, "audio");
    let supported = definition.supported_formats.as_deref().expect("formats");
    assert_eq!(
        supported
            .iter()
            .map(|f| f.internal.as_str())
            .collect::<Vec<_>>(),
        vec!["m4a", "m4b", "mp3", "wav", "flac", "ogg", "wma"]
    );

    struct Expected {
        internal: &'static str,
        name: &'static str,
        extension: &'static str,
        mime: &'static str,
        from: bool,
        to: bool,
        lossless: bool,
        options: Option<&'static [&'static str]>,
    }
    let expected = [
        Expected {
            internal: "m4a",
            name: "MPEG-4 Audio",
            extension: "m4a",
            mime: "audio/mp4",
            from: true,
            to: true,
            lossless: false,
            options: Some(&["audioBitrate", "sampleRate", "channels"]),
        },
        Expected {
            internal: "m4b",
            name: "MPEG-4 Audiobook",
            extension: "m4b",
            mime: "audio/mp4",
            from: true,
            to: false,
            lossless: false,
            options: None,
        },
        Expected {
            internal: "mp3",
            name: "MP3 Audio",
            extension: "mp3",
            mime: "audio/mpeg",
            from: true,
            to: true,
            lossless: false,
            options: Some(&["audioBitrate", "sampleRate", "channels"]),
        },
        Expected {
            internal: "wav",
            name: "Waveform Audio File Format",
            extension: "wav",
            mime: "audio/wav",
            from: true,
            to: true,
            lossless: true,
            options: Some(&["sampleRate", "channels"]),
        },
        Expected {
            internal: "flac",
            name: "Free Lossless Audio Codec",
            extension: "flac",
            mime: "audio/flac",
            from: true,
            to: true,
            lossless: true,
            options: Some(&["sampleRate", "channels"]),
        },
        Expected {
            internal: "ogg",
            name: "Ogg Audio",
            extension: "ogg",
            mime: "audio/ogg",
            from: true,
            to: true,
            lossless: false,
            options: Some(&["audioBitrate", "sampleRate", "channels"]),
        },
        Expected {
            internal: "wma",
            name: "Windows Media Audio",
            extension: "wma",
            mime: "audio/x-ms-wma",
            from: true,
            to: true,
            lossless: false,
            options: Some(&["audioBitrate", "sampleRate", "channels"]),
        },
    ];

    for (format, want) in supported.iter().zip(expected.iter()) {
        let label = want.internal;
        assert_eq!(format.format, want.internal, "{label}: format");
        assert_eq!(format.name, want.name, "{label}: name");
        assert_eq!(format.extension, want.extension, "{label}: extension");
        assert_eq!(format.mime, want.mime, "{label}: mime");
        assert_eq!(
            format.category,
            FormatCategory::Single(Category::Audio),
            "{label}: category"
        );
        assert_eq!(format.from, want.from, "{label}: from");
        assert_eq!(format.to, want.to, "{label}: to");
        assert_eq!(format.lossless, want.lossless, "{label}: lossless");
        match want.options {
            None => assert!(format.options.is_none(), "{label}: expected no options"),
            Some(keys) => {
                let options = format.options.as_ref().expect("options");
                assert_eq!(
                    options.keys().map(String::as_str).collect::<Vec<_>>(),
                    keys.to_vec(),
                    "{label}: option order"
                );
                for (key, declaration) in options {
                    assert!(
                        matches!(declaration, FormatOptionDecl::Shared(true)),
                        "{label}: {key} should use the shared setting"
                    );
                }
            }
        }
    }

    assert!(!handler.is_ready());
    handler.init().expect("init");
    assert!(handler.is_ready());
}

// ---------------------------------------------------------------------------
// Decoding fixtures (generated with ffmpeg 9.1)
// ---------------------------------------------------------------------------

#[test]
fn decodes_every_fixture_to_wav() {
    let mut handler = initialized();
    let fixtures: &[(&str, &str, u32, u16, usize)] = &[
        ("tone_mono_44100.wav", "wav", 44100, 1, 66150),
        ("tone_stereo_48000.wav", "wav", 48000, 2, 57600),
        ("tone.flac", "flac", 44100, 1, 66150),
        ("tone.mp3", "mp3", 44100, 1, 66150),
        ("tone.ogg", "ogg", 44100, 1, 66150),
        ("tone.m4a", "m4a", 44100, 1, 67584),
        ("tone.m4b", "m4b", 44100, 1, 67584),
        ("tone_alac.m4a", "m4a", 44100, 1, 66150),
        ("tone_v1.wma", "wma", 44100, 1, 68608),
        ("tone_v2.wma", "wma", 44100, 1, 68608),
        ("tone_stereo_v2.wma", "wma", 48000, 2, 60416),
    ];
    for &(name, input_id, rate, channels, frames) in fixtures {
        let wav = decode_to_wav(&mut handler, input_id, fixture(name));
        assert_eq!(wav.rate, rate, "{name}: rate");
        assert_eq!(wav.channels, channels, "{name}: channels");
        assert_eq!(wav.frames(), frames, "{name}: frames");
        assert!(
            rms(&wav) > 0.05,
            "{name}: expected audible tone, rms={}",
            rms(&wav)
        );
        if channels == 1 {
            let frequency = approx_freq_hz(&wav, 0);
            assert!(
                (frequency - 440.0).abs() < 3.0,
                "{name}: dominant frequency {frequency}"
            );
        }
    }
}

#[test]
fn lossless_inputs_and_roundtrips_are_sample_identical() {
    let mut handler = initialized();
    let canonical =
        convert_to(&mut handler, "flac", "wav", fixture("tone.flac")).expect("flac to wav");
    // Canonical 44-byte-header WAV of the 1.5 s 440 Hz tone.
    assert_eq!(canonical.len(), 132344);
    let source = parse_wav(&canonical);
    assert_eq!(source.rate, 44100);
    assert_eq!(source.channels, 1);
    assert_eq!(source.frames(), 66150);

    // Other lossless encodings of the same source produce the same canonical WAV.
    for (input_id, name) in [("m4a", "tone_alac.m4a"), ("wav", "tone_mono_44100.wav")] {
        let decoded = convert_to(&mut handler, input_id, "wav", fixture(name)).expect("decode");
        assert_eq!(decoded, canonical, "{name} should decode to the same PCM");
    }

    // WAV -> FLAC -> WAV is byte-identical and FLAC is smaller.
    let flac = convert_to(&mut handler, "wav", "flac", canonical.clone()).expect("wav to flac");
    assert!(flac.starts_with(b"fLaC"));
    assert!(flac.len() < canonical.len());
    let back = convert_to(&mut handler, "flac", "wav", flac).expect("flac to wav");
    assert_eq!(back, canonical);

    // WAV -> WAV is the identity for canonical input.
    let identity = convert_to(&mut handler, "wav", "wav", canonical.clone()).expect("wav to wav");
    assert_eq!(identity, canonical);

    // ALAC fixture re-encoded as FLAC keeps every sample.
    let alac_flac =
        convert_to(&mut handler, "m4a", "flac", fixture("tone_alac.m4a")).expect("alac to flac");
    let alac_back = convert_to(&mut handler, "flac", "wav", alac_flac).expect("flac to wav");
    assert_eq!(alac_back, canonical);
}

// ---------------------------------------------------------------------------
// Encoding and roundtrips
// ---------------------------------------------------------------------------

#[test]
fn encodes_every_output_format_and_roundtrips() {
    let mut handler = initialized();
    let source = convert_to(&mut handler, "flac", "wav", fixture("tone.flac")).expect("source");
    let source_wav = parse_wav(&source);
    let source_rms = rms(&source_wav);

    // (output internal id, magic check helper, expected decoded metadata)
    let outputs: &[(&str, fn(&[u8]))] = &[
        ("wav", |bytes| {
            assert!(bytes.starts_with(b"RIFF"));
            assert_eq!(&bytes[8..12], b"WAVE");
        }),
        ("flac", |bytes| assert!(bytes.starts_with(b"fLaC"))),
        ("mp3", |bytes| {
            assert!(
                bytes.starts_with(b"ID3")
                    || (bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] & 0xE0 == 0xE0),
                "mp3 sync"
            );
        }),
        ("ogg", |bytes| assert!(bytes.starts_with(b"OggS"))),
        ("m4a", |bytes| {
            assert!(bytes.len() > 12);
            assert_eq!(&bytes[4..8], b"ftyp");
            assert_eq!(&bytes[8..12], b"M4A ");
        }),
        ("wma", |bytes| assert!(bytes.starts_with(&ASF_HEADER_GUID))),
    ];

    for &(target, check_magic) in outputs {
        let encoded = convert_to(&mut handler, "wav", target, source.clone())
            .unwrap_or_else(|error| panic!("wav -> {target}: {error:?}"));
        check_magic(&encoded);
        // Every encoded file (including lossy ones) decodes back through the handler, except
        // multi-channel AAC which is covered separately.
        let decoded = decode_to_wav(&mut handler, target, encoded);
        assert_eq!(decoded.rate, 44100, "{target}: rate");
        assert_eq!(decoded.channels, 1, "{target}: channels");
        let frequency = approx_freq_hz(&decoded, 0);
        assert!(
            (frequency - 440.0).abs() < 3.0,
            "{target}: frequency {frequency}"
        );
        let decoded_rms = rms(&decoded);
        assert!(
            (decoded_rms - source_rms).abs() < 0.02,
            "{target}: rms {decoded_rms} vs {source_rms}"
        );
        match target {
            "wav" | "flac" => {
                assert_eq!(decoded.samples, source_wav.samples, "{target}: lossless");
                assert_eq!(decoded.frames(), 66150, "{target}: frames");
            }
            "mp3" | "ogg" => {
                assert_eq!(decoded.frames(), 66150, "{target}: frames");
            }
            "m4a" => {
                // AAC pads the stream to whole 1024-sample frames (66 * 1024).
                assert_eq!(decoded.frames(), 67584, "{target}: frames");
            }
            "wma" => {
                // WMA v2 superframe padding on a 1.5 s source.
                assert_eq!(decoded.frames(), 68608, "{target}: frames");
            }
            other => panic!("unhandled target {other}"),
        }
    }
}

#[test]
fn do_convert_matches_empty_options() {
    let mut handler = initialized();
    let source = tone_wav(44100, &[440.0], 4410);
    let formats = formats(&handler);
    let plain = handler
        .do_convert(
            &[file("song.wav", source.clone())],
            &formats["wav"],
            &formats["mp3"],
        )
        .expect("do_convert");
    let with_empty = handler
        .do_convert_with_options(
            &[file("song.wav", source)],
            &formats["wav"],
            &formats["mp3"],
            &ConvertOptions::new(),
        )
        .expect("do_convert_with_options");
    assert_eq!(plain, with_empty);
}

#[test]
fn six_and_eight_channel_outputs() {
    let mut handler = initialized();
    let six_values = [1000i16, 2000, 3000, 4000, 5000, 6000];
    let eight_values = [1000i16, 2000, 3000, 4000, 5000, 6000, 7000, 8000];
    let six = constant_wav(48000, 6, &six_values, 256);
    let eight = constant_wav(48000, 8, &eight_values, 256);

    // FLAC keeps 6 and 8 channels bit-exactly.
    for (source, channels, values) in [
        (&six, 6u16, &six_values[..]),
        (&eight, 8, &eight_values[..]),
    ] {
        let flac = convert_to(&mut handler, "wav", "flac", source.clone()).expect("wav to flac");
        let back = decode_to_wav(&mut handler, "flac", flac);
        assert_eq!(back.rate, 48000);
        assert_eq!(back.channels, channels);
        assert_eq!(back.frames(), 256);
        let interleaved: Vec<i16> = (0..256).flat_map(|_| values.iter().copied()).collect();
        assert_eq!(back.samples, interleaved, "{channels}ch flac roundtrip");
    }

    // WAV keeps 8 channels bit-exactly.
    let wav = convert_to(&mut handler, "wav", "wav", eight.clone()).expect("wav to wav");
    let parsed = parse_wav(&wav);
    assert_eq!(parsed.channels, 8);
    assert_eq!(parsed.rate, 48000);
    assert_eq!(parsed.frames(), 256);
    let interleaved: Vec<i16> = (0..256)
        .flat_map(|_| eight_values.iter().copied())
        .collect();
    assert_eq!(parsed.samples, interleaved);

    // Vorbis supports up to 8 channels; the roundtrip keeps layout and length.
    let eight_short = constant_wav(48000, 8, &eight_values, 100);
    let ogg = convert_to(&mut handler, "wav", "ogg", eight_short).expect("8ch ogg");
    let ogg_back = decode_to_wav(&mut handler, "ogg", ogg);
    assert_eq!(ogg_back.rate, 48000);
    assert_eq!(ogg_back.channels, 8);
    assert_eq!(ogg_back.frames(), 100);

    // MP3 and WMA clamp the default channel count to stereo.
    let mp3 = convert_to(&mut handler, "wav", "mp3", six.clone()).expect("6ch to mp3");
    let mp3_back = decode_to_wav(&mut handler, "mp3", mp3);
    assert_eq!(mp3_back.channels, 2);
    assert_eq!(mp3_back.rate, 48000);
    let wma = convert_to(&mut handler, "wav", "wma", six).expect("6ch to wma");
    let wma_back = decode_to_wav(&mut handler, "wma", wma);
    assert_eq!(wma_back.channels, 2);
    assert_eq!(wma_back.rate, 48000);

    // AAC accepts up to 6 channels (produces a valid MP4 container with an esds 5.1 config).
    let m4a = convert_to(&mut handler, "wav", "m4a", six_wav()).expect("6ch to m4a");
    assert_eq!(&m4a[4..8], b"ftyp");
    assert_eq!(&m4a[8..12], b"M4A ");
    // Symphonia's AAC decoder only handles mono/stereo, so the 6-channel stream cannot be
    // decoded back by this handler; asking for stereo works.
    let stereo = convert_with_options(
        &mut handler,
        "wav",
        "m4a",
        six_wav(),
        &[("channels", json!(2))],
    )
    .expect("6ch to stereo m4a");
    let stereo_back = decode_to_wav(&mut handler, "m4a", stereo);
    assert_eq!(stereo_back.channels, 2);
    assert_eq!(stereo_back.rate, 48000);
}

fn six_wav() -> Vec<u8> {
    constant_wav(48000, 6, &[1000, 2000, 3000, 4000, 5000, 6000], 256)
}

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

#[test]
fn option_range_and_type_errors() {
    let mut handler = initialized();
    let source = tone_wav(44100, &[440.0], 4410);
    let cases: &[(&str, &str, Value, &str)] = &[
        (
            "mp3",
            "audioBitrate",
            json!(4),
            "audioBitrate must be between 8 and 512 kbps, got 4",
        ),
        (
            "mp3",
            "audioBitrate",
            json!(513),
            "audioBitrate must be between 8 and 512 kbps, got 513",
        ),
        (
            "ogg",
            "audioBitrate",
            json!(-1),
            "audioBitrate must be between 8 and 512 kbps, got -1",
        ),
        (
            "mp3",
            "audioBitrate",
            json!(128.5),
            "Invalid audioBitrate: expected an integer",
        ),
        (
            "mp3",
            "audioBitrate",
            json!("128"),
            "Invalid audioBitrate: expected an integer",
        ),
        (
            "mp3",
            "audioBitrate",
            json!(true),
            "Invalid audioBitrate: expected an integer",
        ),
        (
            "mp3",
            "audioBitrate",
            json!(u64::MAX),
            "Invalid audioBitrate: 18446744073709551615 is out of range",
        ),
        (
            "mp3",
            "sampleRate",
            json!(999),
            "sampleRate must be between 1000 and 384000 Hz, got 999",
        ),
        (
            "wav",
            "sampleRate",
            json!(999),
            "sampleRate must be between 1000 and 384000 Hz, got 999",
        ),
        (
            "wav",
            "sampleRate",
            json!(384001),
            "sampleRate must be between 1000 and 384000 Hz, got 384001",
        ),
        (
            "wav",
            "sampleRate",
            json!(44100.5),
            "Invalid sampleRate: expected an integer",
        ),
        (
            "wav",
            "sampleRate",
            json!("44100"),
            "Invalid sampleRate: expected an integer",
        ),
        (
            "mp3",
            "sampleRate",
            json!(44101),
            "Unsupported sample rate for this output format: 44101",
        ),
        (
            "mp3",
            "sampleRate",
            json!(7350),
            "Unsupported sample rate for this output format: 7350",
        ),
        (
            "wma",
            "sampleRate",
            json!(44101),
            "Unsupported sample rate for this output format: 44101",
        ),
        (
            "m4a",
            "sampleRate",
            json!(9000),
            "Unsupported sample rate for this output format: 9000",
        ),
        (
            "m4a",
            "sampleRate",
            json!(192000),
            "Unsupported sample rate for this output format: 192000",
        ),
        (
            "wav",
            "channels",
            json!(0),
            "channels must be between 1 and 8, got 0",
        ),
        (
            "wav",
            "channels",
            json!(9),
            "channels must be between 1 and 8, got 9",
        ),
        (
            "wav",
            "channels",
            json!(2.5),
            "Invalid channels: expected an integer",
        ),
        (
            "mp3",
            "channels",
            json!(3),
            "This output format supports at most 2 channels, got 3",
        ),
        (
            "wma",
            "channels",
            json!(3),
            "This output format supports at most 2 channels, got 3",
        ),
        (
            "m4a",
            "channels",
            json!(7),
            "This output format supports at most 6 channels, got 7",
        ),
        (
            "flac",
            "channels",
            json!(9),
            "channels must be between 1 and 8, got 9",
        ),
    ];
    for (target, key, value, message) in cases {
        let error = expect_error(convert_with_options(
            &mut handler,
            "wav",
            target,
            source.clone(),
            &[(key, value.clone())],
        ));
        assert_eq!(error.name(), "RangeError", "{target} {key}={value}");
        assert_eq!(error.message(), *message, "{target} {key}={value}");
    }
}

#[test]
fn option_parsing_and_validation_order() {
    let mut handler = initialized();
    let source = tone_wav(44100, &[440.0], 4410);

    // Stage 1 parses raw values in the order bitrate -> sampleRate -> channels.
    let error = expect_error(convert_with_options(
        &mut handler,
        "wav",
        "mp3",
        source.clone(),
        &[("audioBitrate", json!(4)), ("sampleRate", json!(44100.5))],
    ));
    assert_eq!(error.message(), "Invalid sampleRate: expected an integer");

    let error = expect_error(convert_with_options(
        &mut handler,
        "wav",
        "mp3",
        source.clone(),
        &[("channels", json!(3.5)), ("sampleRate", json!(44100.5))],
    ));
    assert_eq!(error.message(), "Invalid sampleRate: expected an integer");

    // Stage 2 validates in bitrate -> sampleRate -> channels order, regardless of insertion.
    let error = expect_error(convert_with_options(
        &mut handler,
        "wav",
        "mp3",
        source.clone(),
        &[
            ("channels", json!(3)),
            ("sampleRate", json!(44101)),
            ("audioBitrate", json!(4)),
        ],
    ));
    assert_eq!(
        error.message(),
        "audioBitrate must be between 8 and 512 kbps, got 4"
    );

    let error = expect_error(convert_with_options(
        &mut handler,
        "wav",
        "mp3",
        source.clone(),
        &[
            ("channels", json!(3)),
            ("sampleRate", json!(44101)),
            ("audioBitrate", json!(128)),
        ],
    ));
    assert_eq!(
        error.message(),
        "Unsupported sample rate for this output format: 44101"
    );

    let error = expect_error(convert_with_options(
        &mut handler,
        "wav",
        "mp3",
        source.clone(),
        &[
            ("channels", json!(3)),
            ("sampleRate", json!(44100)),
            ("audioBitrate", json!(128)),
        ],
    ));
    assert_eq!(
        error.message(),
        "This output format supports at most 2 channels, got 3"
    );

    // Lossless outputs ignore audioBitrate entirely, even when malformed.
    let out = convert_with_options(
        &mut handler,
        "wav",
        "wav",
        source.clone(),
        &[("audioBitrate", json!("not-a-number"))],
    )
    .expect("wav ignores audioBitrate");
    assert_eq!(parse_wav(&out).rate, 44100);

    // ...but sampleRate under 1000 is still rejected on lossless outputs.
    let error = expect_error(convert_with_options(
        &mut handler,
        "wav",
        "wav",
        source.clone(),
        &[("audioBitrate", json!(4)), ("sampleRate", json!(999))],
    ));
    assert_eq!(
        error.message(),
        "sampleRate must be between 1000 and 384000 Hz, got 999"
    );

    // Integer-valued floats are accepted, like JS Number.isInteger.
    let out = convert_with_options(
        &mut handler,
        "wav",
        "wav",
        source.clone(),
        &[("sampleRate", json!(44100.0)), ("channels", json!(1.0))],
    )
    .expect("integer-valued floats accepted");
    assert_eq!(parse_wav(&out).samples, parse_wav(&source).samples);

    let out = convert_with_options(
        &mut handler,
        "wav",
        "mp3",
        source.clone(),
        &[("audioBitrate", json!(128.0))],
    )
    .expect("integer-valued float bitrate accepted");
    assert!(!out.is_empty());
}

#[test]
fn accepts_option_boundaries() {
    let mut handler = initialized();
    let source = tone_wav(44100, &[440.0], 441);

    // Lossy bitrate bounds 8..=512 kbps are accepted by every lossy encoder.
    for target in ["mp3", "ogg", "m4a", "wma"] {
        for bitrate in [8, 512] {
            let out = convert_with_options(
                &mut handler,
                "wav",
                target,
                source.clone(),
                &[("audioBitrate", json!(bitrate))],
            )
            .unwrap_or_else(|error| panic!("{target} bitrate {bitrate}: {error:?}"));
            assert!(!out.is_empty(), "{target} bitrate {bitrate}");
        }
    }

    // Sample-rate bounds and unrestricted (WAV/FLAC/Ogg) rates.
    for rate in [1000u32, 384000] {
        let out = convert_with_options(
            &mut handler,
            "wav",
            "wav",
            source.clone(),
            &[("sampleRate", json!(rate))],
        )
        .expect("wav rate bound");
        let parsed = parse_wav(&out);
        assert_eq!(parsed.rate, rate);
        assert!(parsed.frames() > 0);
    }
    let unrestricted = convert_with_options(
        &mut handler,
        "wav",
        "wav",
        source.clone(),
        &[("sampleRate", json!(44101))],
    )
    .expect("wav rate 44101");
    assert_eq!(parse_wav(&unrestricted).rate, 44101);

    // Codec-specific rate tables (MP3/WMA 9 rates, AAC 13 rates).
    for rate in [
        8000u32, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000,
    ] {
        for target in ["mp3", "wma"] {
            let out = convert_with_options(
                &mut handler,
                "wav",
                target,
                source.clone(),
                &[("sampleRate", json!(rate))],
            )
            .unwrap_or_else(|error| panic!("{target} rate {rate}: {error:?}"));
            assert!(!out.is_empty());
        }
    }
    for rate in [
        7350u32, 8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 64000, 88200, 96000,
    ] {
        let out = convert_with_options(
            &mut handler,
            "wav",
            "m4a",
            source.clone(),
            &[("sampleRate", json!(rate))],
        )
        .unwrap_or_else(|error| panic!("m4a rate {rate}: {error:?}"));
        assert!(!out.is_empty());
    }

    // Channel bounds 1..=8 on WAV and 1..=6 / 1..=2 on AAC / MP3+WMA.
    for channels in 1..=8u16 {
        let out = convert_with_options(
            &mut handler,
            "wav",
            "wav",
            source.clone(),
            &[("channels", json!(channels))],
        )
        .expect("wav channels bound");
        assert_eq!(parse_wav(&out).channels, channels);
    }
    for channels in 1..=6u16 {
        let out = convert_with_options(
            &mut handler,
            "wav",
            "m4a",
            source.clone(),
            &[("channels", json!(channels))],
        )
        .expect("m4a channels bound");
        assert!(!out.is_empty());
    }
    for channels in 1..=2u16 {
        for target in ["mp3", "wma"] {
            let out = convert_with_options(
                &mut handler,
                "wav",
                target,
                source.clone(),
                &[("channels", json!(channels))],
            )
            .expect("codec stereo bound");
            assert!(!out.is_empty());
        }
    }
}

#[test]
fn bitrate_changes_lossy_output_size() {
    let mut handler = initialized();
    let source = tone_wav(44100, &[440.0], 22050);
    let encoded = |handler: &mut AudioHandler, target: &str, bitrate: i64| {
        convert_with_options(
            handler,
            "wav",
            target,
            source.clone(),
            &[("audioBitrate", json!(bitrate))],
        )
        .unwrap_or_else(|error| panic!("{target} {bitrate}: {error:?}"))
    };
    let mp3_low = encoded(&mut handler, "mp3", 32);
    let mp3_high = encoded(&mut handler, "mp3", 192);
    assert!(mp3_low.len() < mp3_high.len());
    let m4a_low = encoded(&mut handler, "m4a", 32);
    let m4a_high = encoded(&mut handler, "m4a", 192);
    assert!(m4a_low.len() < m4a_high.len());
    let ogg_low = encoded(&mut handler, "ogg", 32);
    let ogg_high = encoded(&mut handler, "ogg", 192);
    assert!(ogg_low.len() < ogg_high.len());
}

// ---------------------------------------------------------------------------
// Sample-rate defaults and resampling
// ---------------------------------------------------------------------------

#[test]
fn default_sample_rate_snaps_to_nearest_allowed() {
    let mut handler = initialized();
    let check = |handler: &mut AudioHandler, source_rate: u32, target: &str| -> u32 {
        let frames = (source_rate as usize / 10).max(441);
        // Use 441 frames at low rates and scale up so clips last a few milliseconds.
        let frames = if source_rate < 8000 {
            441
        } else {
            frames.min(4800)
        };
        let source = tone_wav(source_rate, &[440.0], frames);
        let encoded = convert_to(handler, "wav", target, source)
            .unwrap_or_else(|error| panic!("{source_rate} -> {target}: {error:?}"));
        let decoded = decode_to_wav(handler, target, encoded);
        decoded.rate
    };

    // Ties prefer the lower rate: 46050 is 1950 away from both 44100 and 48000.
    assert_eq!(check(&mut handler, 46050, "mp3"), 44100);
    assert_eq!(check(&mut handler, 46050, "m4a"), 44100);
    assert_eq!(check(&mut handler, 47000, "mp3"), 48000);
    assert_eq!(check(&mut handler, 47000, "m4a"), 48000);
    assert_eq!(check(&mut handler, 47000, "wma"), 48000);
    assert_eq!(check(&mut handler, 20000, "mp3"), 22050);
    assert_eq!(check(&mut handler, 20000, "wma"), 22050);
    assert_eq!(check(&mut handler, 20000, "m4a"), 22050);
    assert_eq!(check(&mut handler, 20000, "ogg"), 20000);
    assert_eq!(check(&mut handler, 20000, "wav"), 20000);
    assert_eq!(check(&mut handler, 20000, "flac"), 20000);
    assert_eq!(check(&mut handler, 96000, "mp3"), 48000);
    assert_eq!(check(&mut handler, 96000, "wma"), 48000);
    assert_eq!(check(&mut handler, 96000, "m4a"), 96000);
    assert_eq!(check(&mut handler, 96000, "ogg"), 96000);
    assert_eq!(check(&mut handler, 96000, "wav"), 96000);
    assert_eq!(check(&mut handler, 44100, "mp3"), 44100);
    assert_eq!(check(&mut handler, 48000, "m4a"), 48000);
    assert_eq!(check(&mut handler, 32000, "m4a"), 32000);
    assert_eq!(check(&mut handler, 8000, "mp3"), 8000);
    assert_eq!(check(&mut handler, 8000, "m4a"), 8000);
}

#[test]
fn explicit_sample_rate_resamples_to_expected_lengths() {
    let mut handler = initialized();
    let source = fixture("tone_mono_44100.wav"); // 66150 frames @ 44100
    let resampled = |handler: &mut AudioHandler, rate: u32, channels: Option<u32>| {
        let mut options = vec![("sampleRate", json!(rate))];
        if let Some(channels) = channels {
            options.push(("channels", json!(channels)));
        }
        convert_with_options(handler, "wav", "wav", source.clone(), &options)
            .unwrap_or_else(|error| panic!("wav rate {rate}: {error:?}"))
    };

    let expected_frames = |dst: u32, frames: u64, src: u64| -> usize {
        ((frames * u64::from(dst) + src / 2) / src) as usize
    };
    for rate in [8000u32, 22050, 44100, 48000, 96000] {
        let parsed = parse_wav(&resampled(&mut handler, rate, None));
        assert_eq!(parsed.rate, rate);
        assert_eq!(parsed.channels, 1);
        assert_eq!(
            parsed.frames(),
            expected_frames(rate, 66150, 44100),
            "44100 -> {rate} frames"
        );
        let frequency = approx_freq_hz(&parsed, 0);
        assert!(
            (frequency - 440.0).abs() < 3.0,
            "44100 -> {rate}: {frequency}"
        );
    }

    // Explicit rate equal to the source is the identity.
    let same = resampled(&mut handler, 44100, None);
    let identity = convert_to(&mut handler, "wav", "wav", source.clone()).expect("identity");
    assert_eq!(same, identity);

    // Stereo fixture: 57600 frames @ 48000 -> 44100 gives floor((57600*44100 + 24000)/48000).
    let stereo = fixture("tone_stereo_48000.wav");
    let out = convert_with_options(
        &mut handler,
        "wav",
        "wav",
        stereo.clone(),
        &[("sampleRate", json!(44100))],
    )
    .expect("stereo 48000 -> 44100");
    let parsed = parse_wav(&out);
    assert_eq!(parsed.rate, 44100);
    assert_eq!(parsed.channels, 2);
    assert_eq!(parsed.frames(), expected_frames(44100, 57600, 48000));

    // Resampling happens after mixing: 57600@48000 2ch -> 8000 mono.
    let down = convert_with_options(
        &mut handler,
        "wav",
        "wav",
        stereo,
        &[("sampleRate", json!(8000)), ("channels", json!(1))],
    )
    .expect("stereo downmix+downsample");
    let parsed = parse_wav(&down);
    assert_eq!(parsed.rate, 8000);
    assert_eq!(parsed.channels, 1);
    assert_eq!(parsed.frames(), expected_frames(8000, 57600, 48000));
}

#[test]
fn resampling_preserves_dc_and_sine_tones() {
    let mut handler = initialized();

    // DC is preserved across down/up-sampling (edge taps are normalized).
    let mono_dc = constant_wav(44100, 1, &[16384], 441);
    for rate in [22050u32, 8000, 48000] {
        let out = convert_with_options(
            &mut handler,
            "wav",
            "wav",
            mono_dc.clone(),
            &[("sampleRate", json!(rate))],
        )
        .expect("dc resample");
        let parsed = parse_wav(&out);
        assert_eq!(parsed.rate, rate);
        for (index, sample) in parsed.samples.iter().enumerate() {
            assert!(
                (*sample - 16384).abs() <= 2,
                "rate {rate} sample {index}: {sample}"
            );
        }
    }
    let stereo_dc = constant_wav(48000, 2, &[16384, -16384], 240);
    let out = convert_with_options(
        &mut handler,
        "wav",
        "wav",
        stereo_dc,
        &[("sampleRate", json!(44100))],
    )
    .expect("stereo dc resample");
    let parsed = parse_wav(&out);
    assert_eq!(parsed.frames(), 221);
    for index in 0..parsed.frames() {
        let left = parsed.sample_at(index, 0);
        let right = parsed.sample_at(index, 1);
        assert!((left - 16384).abs() <= 2, "left frame {index}: {left}");
        assert!((right + 16384).abs() <= 2, "right frame {index}: {right}");
    }

    // Sine tones keep their frequency and per-channel layout on 48k -> 44.1k and 48k -> 8k.
    let sine48 = tone_wav(48000, &[440.0, 220.0], 48000);
    let out = convert_with_options(
        &mut handler,
        "wav",
        "wav",
        sine48.clone(),
        &[("sampleRate", json!(44100))],
    )
    .expect("48k -> 44.1k");
    let parsed = parse_wav(&out);
    assert_eq!(parsed.rate, 44100);
    assert_eq!(parsed.channels, 2);
    assert_eq!(parsed.frames(), 44100);
    assert!((approx_freq_hz(&parsed, 0) - 440.0).abs() < 3.0);
    assert!((approx_freq_hz(&parsed, 1) - 220.0).abs() < 3.0);

    let out = convert_with_options(
        &mut handler,
        "wav",
        "wav",
        sine48,
        &[("sampleRate", json!(8000))],
    )
    .expect("48k -> 8k");
    let parsed = parse_wav(&out);
    assert_eq!(parsed.rate, 8000);
    assert_eq!(parsed.frames(), 8000);
    assert!((approx_freq_hz(&parsed, 0) - 440.0).abs() < 6.0);
    assert!((approx_freq_hz(&parsed, 1) - 220.0).abs() < 6.0);

    // Upsampling 22.05k -> 44.1k doubles the frame count and keeps the tone.
    let short = tone_wav(22050, &[440.0], 2205);
    let out = convert_with_options(
        &mut handler,
        "wav",
        "wav",
        short,
        &[("sampleRate", json!(44100))],
    )
    .expect("22.05k -> 44.1k");
    let parsed = parse_wav(&out);
    assert_eq!(parsed.frames(), 4410);
    assert!((approx_freq_hz(&parsed, 0) - 440.0).abs() < 3.0);

    // Resampling also applies through lossy outputs (8 kHz MP3 roundtrip).
    let source = tone_wav(48000, &[440.0], 4800);
    let mp3 = convert_with_options(
        &mut handler,
        "wav",
        "mp3",
        source,
        &[("sampleRate", json!(8000))],
    )
    .expect("8k mp3");
    let decoded = decode_to_wav(&mut handler, "mp3", mp3);
    assert_eq!(decoded.rate, 8000);
    assert_eq!(decoded.frames(), 800);
    assert!((approx_freq_hz(&decoded, 0) - 440.0).abs() < 6.0);
}

// ---------------------------------------------------------------------------
// Channel mixing
// ---------------------------------------------------------------------------

trait WavAccess {
    fn sample_at(&self, frame: usize, channel: usize) -> i16;
}

impl WavAccess for Wav {
    fn sample_at(&self, frame: usize, channel: usize) -> i16 {
        self.samples[frame * usize::from(self.channels) + channel]
    }
}

#[test]
fn channel_mixing_matrix() {
    let mut handler = initialized();
    let mix = |handler: &mut AudioHandler, source: Vec<u8>, channels: u32| -> Wav {
        let out = convert_with_options(
            handler,
            "wav",
            "wav",
            source,
            &[("channels", json!(channels))],
        )
        .expect("mix channels");
        parse_wav(&out)
    };

    // 3ch [3277, 6554, 9830] (1000 frames).
    let three = constant_wav(44100, 3, &[3277, 6554, 9830], 1000);

    let mono = mix(&mut handler, three.clone(), 1);
    assert_eq!(mono.channels, 1);
    assert_eq!(mono.frames(), 1000);
    assert!(
        mono.samples.iter().all(|&s| (s - 6554).abs() <= 1),
        "3ch -> 1ch mean"
    );

    let stereo = mix(&mut handler, three.clone(), 2);
    assert_eq!(stereo.channels, 2);
    assert_eq!(stereo.frames(), 1000);
    // out[0] = 3277 + 9830 * 0.70710678 = 10227.9 -> 10228; out[1] = 6554.
    assert!(
        stereo.sample_at(0, 0) == 10228,
        "got {}",
        stereo.sample_at(0, 0)
    );
    assert!(
        stereo.sample_at(0, 1) == 6554,
        "got {}",
        stereo.sample_at(0, 1)
    );
    assert!((0..1000).all(|i| stereo.sample_at(i, 0) == 10228 && stereo.sample_at(i, 1) == 6554));

    let six = mix(&mut handler, three.clone(), 6);
    assert_eq!(six.channels, 6);
    assert_eq!(six.frames(), 1000);
    assert_eq!(
        (0..6).map(|c| six.sample_at(0, c)).collect::<Vec<_>>(),
        vec![3277, 6554, 9830, 0, 0, 0],
        "3ch -> 6ch zero-pads"
    );

    // 3ch passthrough preserves samples exactly.
    let three_back = convert_with_options(&mut handler, "wav", "wav", three.clone(), &[])
        .expect("3ch passthrough");
    assert_eq!(parse_wav(&three_back).channels, 3);
    assert_eq!(parse_wav(&three_back).samples, parse_wav(&three).samples);

    // Stereo (8192, -8192) -> mono cancels to exactly zero (mean).
    let anti = constant_wav(44100, 2, &[8192, -8192], 256);
    let mono = mix(&mut handler, anti, 1);
    assert!(
        mono.samples.iter().all(|&s| s == 0),
        "stereo mean cancellation"
    );

    // Mono 16384 -> stereo duplicates; -> 8ch fills all 8 channels with the same value.
    let one = constant_wav(44100, 1, &[16384], 256);
    let stereo = mix(&mut handler, one.clone(), 2);
    assert_eq!(stereo.channels, 2);
    for frame in 0..256 {
        assert_eq!(stereo.sample_at(frame, 0), 16384);
        assert_eq!(stereo.sample_at(frame, 1), 16384);
    }
    let eight = mix(&mut handler, one, 8);
    assert_eq!(eight.channels, 8);
    for frame in 0..256 {
        for channel in 0..8 {
            assert_eq!(
                eight.sample_at(frame, channel),
                16384,
                "mono -> 8ch frame {frame} channel {channel}"
            );
        }
    }

    // 8ch [1000..8000] -> mono is the mean (4500); -> stereo folds the tail with *0.70710678.
    let eight_values = [1000i16, 2000, 3000, 4000, 5000, 6000, 7000, 8000];
    let eight_src = constant_wav(48000, 8, &eight_values, 128);
    let mono = mix(&mut handler, eight_src.clone(), 1);
    assert!(
        mono.samples.iter().all(|&s| (s - 4500).abs() <= 1),
        "8ch mean"
    );
    let stereo = mix(&mut handler, eight_src, 2);
    // ch0 = 1000 + (3000 + 5000 + 7000) * 0.70710678 = 11606.6 -> 11607
    // ch1 = 2000 + (4000 + 6000 + 8000) * 0.70710678 = 14727.9 -> 14728
    let left = stereo.sample_at(0, 0);
    let right = stereo.sample_at(0, 1);
    assert!((left - 11607).abs() <= 1, "left {left}");
    assert!((right - 14728).abs() <= 1, "right {right}");
    assert!((0..128).all(|i| stereo.sample_at(i, 0) == left && stereo.sample_at(i, 1) == right));

    // Default channel count: 3ch stays 3 on WAV, 6ch stays 6 on AAC (encode) and clamps to 2
    // on MP3; 8ch stays 8 on OGG/FLAC.
    let six = constant_wav(48000, 6, &[1000, 2000, 3000, 4000, 5000, 6000], 441);
    let mp3 = convert_to(&mut handler, "wav", "mp3", six).expect("6ch default mp3");
    assert_eq!(decode_to_wav(&mut handler, "mp3", mp3).channels, 2);
}

// ---------------------------------------------------------------------------
// Format validation, names and errors
// ---------------------------------------------------------------------------

#[test]
fn m4b_is_input_only_and_format_errors_are_type_errors() {
    let mut handler = initialized();
    let formats = formats(&handler);
    let source = tone_wav(44100, &[440.0], 441);

    // M4B cannot be an output format.
    let error = handler
        .do_convert(
            &[file("song.wav", source.clone())],
            &formats["wav"],
            &formats["m4b"],
        )
        .expect_err("m4b output should fail");
    assert_eq!(error.name(), "TypeError");
    assert_eq!(error.message(), "Unsupported output format: m4b");

    // Unsupported input is rejected before any decoding happens.
    let mut avi = formats["wav"].clone();
    avi.internal = "avi".to_string();
    let error = handler
        .do_convert(
            &[file("song.wav", b"garbage".to_vec())],
            &avi,
            &formats["flac"],
        )
        .expect_err("avi input should fail");
    assert_eq!(error.name(), "TypeError");
    assert_eq!(error.message(), "Unsupported input format: avi");

    // M4B input is accepted (decoded as M4A).
    let wav = decode_to_wav(&mut handler, "m4b", fixture("tone.m4b"));
    assert_eq!(wav.rate, 44100);
    assert_eq!(wav.channels, 1);
    assert_eq!(wav.frames(), 67584);
}

#[test]
fn decode_errors_are_reported_as_general_errors() {
    let mut handler = initialized();

    let error = expect_error(convert_to(
        &mut handler,
        "wav",
        "flac",
        b"definitely not a wav file".to_vec(),
    ));
    assert_eq!(error.name(), "Error");
    assert!(
        error.message().starts_with("Failed to decode audio: "),
        "unexpected message: {}",
        error.message()
    );

    let error = expect_error(convert_to(&mut handler, "wav", "flac", Vec::new()));
    assert_eq!(error.name(), "Error");
    assert!(
        error.message().starts_with("Failed to decode audio: "),
        "unexpected message for empty input: {}",
        error.message()
    );

    let error = expect_error(convert_to(
        &mut handler,
        "wma",
        "wav",
        b"not an asf file".to_vec(),
    ));
    assert_eq!(error.name(), "Error");
    assert_eq!(
        error.message(),
        "Failed to decode audio: Invalid ASF/WMA file: missing ASF header"
    );

    let mut truncated = fixture("tone_v2.wma");
    truncated.truncate(100);
    let error = expect_error(convert_to(&mut handler, "wma", "wav", truncated));
    assert_eq!(error.name(), "Error");
    assert!(
        error
            .message()
            .starts_with("Failed to decode audio: Invalid ASF/WMA file: "),
        "unexpected message: {}",
        error.message()
    );
}

#[test]
fn multiple_files_keep_input_order_and_change_extensions() {
    let mut handler = initialized();
    let formats = formats(&handler);
    let source = tone_wav(44100, &[440.0], 441);
    let inputs = vec![
        FileData {
            name: "first.wav".to_string(),
            path: Some("folder".to_string()),
            bytes: source.clone(),
        },
        FileData {
            name: "archive.song.wav".to_string(),
            path: Some("folder".to_string()),
            bytes: source.clone(),
        },
        FileData {
            name: ".hidden.wav".to_string(),
            path: None,
            bytes: source,
        },
    ];
    let outputs = handler
        .do_convert(&inputs, &formats["wav"], &formats["flac"])
        .expect("multi-file conversion");
    assert_eq!(outputs.len(), 3);
    let names: Vec<&str> = outputs.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["first.flac", "archive.song.flac", ".hidden.flac"]
    );
    for output in &outputs {
        assert!(output.path.is_none(), "handler outputs loose files");
        assert!(output.bytes.starts_with(b"fLaC"));
    }

    // Every input file is decoded independently (two different tones).
    let low = tone_wav(44100, &[220.0], 22050);
    let high = tone_wav(44100, &[880.0], 22050);
    let outputs = handler
        .do_convert(
            &[file("a.wav", low), file("b.wav", high)],
            &formats["wav"],
            &formats["wav"],
        )
        .expect("two files");
    assert_eq!(outputs.len(), 2);
    assert_eq!(outputs[0].name, "a.wav");
    assert_eq!(outputs[1].name, "b.wav");
    assert!((approx_freq_hz(&parse_wav(&outputs[0].bytes), 0) - 220.0).abs() < 3.0);
    assert!((approx_freq_hz(&parse_wav(&outputs[1].bytes), 0) - 880.0).abs() < 3.0);
}

// ---------------------------------------------------------------------------
// Lossy decoder options sanity (default bitrate)
// ---------------------------------------------------------------------------

#[test]
fn default_bitrate_is_128_kbps() {
    let mut handler = initialized();
    let source = tone_wav(44100, &[440.0], 44100);
    let default = convert_to(&mut handler, "wav", "mp3", source.clone()).expect("default mp3");
    let explicit = convert_with_options(
        &mut handler,
        "wav",
        "mp3",
        source.clone(),
        &[("audioBitrate", json!(128))],
    )
    .expect("128k mp3");
    assert_eq!(default, explicit);
    let wav = parse_wav(&source);
    assert_eq!(wav.frames(), 44100);
}
