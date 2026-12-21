//! Port of `src/handlers/wavebreak.ts`: wraps raw PCM / float audio into a WAV container.

use crate::common::change_ext;
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;

/// JS `ToNumber` for the two-character slice (or empty string) used for the bit depth.
fn js_to_number(text: &str) -> f64 {
    let trimmed = text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if trimmed.is_empty() {
        return 0.0;
    }
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        return u64::from_str_radix(hex, 16)
            .map(|v| v as f64)
            .unwrap_or(f64::NAN);
    }
    if let Some(bin) = trimmed
        .strip_prefix("0b")
        .or_else(|| trimmed.strip_prefix("0B"))
    {
        return u64::from_str_radix(bin, 2)
            .map(|v| v as f64)
            .unwrap_or(f64::NAN);
    }
    if let Some(oct) = trimmed
        .strip_prefix("0o")
        .or_else(|| trimmed.strip_prefix("0O"))
    {
        return u64::from_str_radix(oct, 8)
            .map(|v| v as f64)
            .unwrap_or(f64::NAN);
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
}

/// Port of `wavebreakHandler`.
pub struct WavebreakHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl WavebreakHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::wav().builder("wav").lossless().to(),
            formats::s16le().builder("s16le").lossless().from(),
            formats::u8().builder("u8").lossless().from(),
            formats::s24le().builder("s24le").lossless().from(),
            formats::s32le().builder("s32le").lossless().from(),
            formats::f32le().builder("f32le").lossless().from(),
            formats::f64le().builder("f64le").lossless().from(),
            formats::s8().builder("s8").from(),
            formats::u16le().builder("u16le").from(),
            formats::u24le().builder("u24le").from(),
            formats::u32le().builder("u32le").from(),
            formats::s16be().builder("s16be").lossless().from(),
            formats::s24be().builder("s24be").lossless().from(),
            formats::s32be().builder("s32be").lossless().from(),
            formats::f32be().builder("f32be").lossless().from(),
            formats::f64be().builder("f64be").lossless().from(),
            formats::u16be().builder("u16be").from(),
            formats::u24be().builder("u24be").from(),
            formats::u32be().builder("u32be").from(),
        ];
        Self {
            definition: HandlerDefinition::with_formats("wavebreak", supported),
            ready: false,
        }
    }
}

impl Default for WavebreakHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for WavebreakHandler {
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
        _output_format: &FileFormat,
    ) -> Result<Vec<FileData>, ConvertError> {
        let mime = input_format.mime.as_str();
        let mime_bytes = mime.as_bytes();
        let mime_at = |index: usize| mime_bytes.get(index).copied().unwrap_or(0);
        // `me.length < 9` in UTF-16 code units; all format MIME types are ASCII.
        let is8 = mime.encode_utf16().count() < 9;
        let bd: f64 = if is8 {
            8.0
        } else {
            let slice: String = mime
                .encode_utf16()
                .skip(7)
                .take(2)
                .map(|u| u as u8 as char)
                .collect();
            js_to_number(&slice)
        };
        let float_format = f64::from(u8::from(mime_at(6) == b'f'));
        let width = bd / 8.0;
        // With a non-numeric / zero width the TS code builds a zero-length ArrayBuffer and
        // `r.set(head1, 0)` throws before producing output.
        if !width.is_finite() || width <= 0.0 || width.fract() != 0.0 || width > 255.0 {
            return Err(ConvertError::range_error("offset is out of bounds"));
        }
        let w = width as usize;
        // The TS reducer ends with `(b[0] * b[1]) / a[0]` where `b` is the original `[2, width]`
        // and `a[0]` is the last non-zero remainder: for even widths this is `width`, otherwise
        // `2 * width`; `width = 0` yields `0`.
        let b = [2.0_f64, width];
        let mut a = [2.0_f64, width];
        let g = loop {
            if a[1] == 0.0 {
                break (b[0] * b[1]) / a[0];
            }
            a = [a[1], a[0] % a[1]];
        };

        let mut output_files = Vec::new();
        for file in input_files {
            let len = file.bytes.len();
            if len > 0xffff_ff00 {
                // TS logs "data too large. maximum size 4,294,967,040 bytes." and skips the file.
                continue;
            }
            let sz = (g * (len as f64 / g).ceil()) as usize;
            let n32 = |value: usize| -> [u8; 4] { (value as u32).to_le_bytes() };

            let needs_xor = float_format == 0.0 && (mime_at(6) == b'u') != is8;
            let mut r = Vec::with_capacity(sz + 44);
            r.extend_from_slice(b"RIFF");
            r.extend_from_slice(&n32(sz + 36));
            r.extend_from_slice(b"WAVE");
            r.extend_from_slice(b"fmt ");
            r.extend_from_slice(&n32(16));
            r.extend_from_slice(&[(1.0 + 2.0 * float_format) as u8, 0, 1, 0]);
            let sample_rate = if is8 { 22050.0 } else { 44100.0 };
            r.extend_from_slice(&n32(sample_rate as usize));
            r.extend_from_slice(&n32((sample_rate * width) as usize));
            r.extend_from_slice(&[w as u8, 0, bd as u8, 0]);
            r.extend_from_slice(b"data");
            r.extend_from_slice(&n32(sz));

            if mime_at(9) == b'b' {
                r.resize(sz + 44, 0);
                for (i, &byte) in file.bytes.iter().enumerate() {
                    let index = 44 + i + w - 1;
                    let Some(index) = index.checked_sub(2 * (i % w)) else {
                        continue;
                    };
                    if index < r.len() {
                        r[index] = byte;
                    }
                }
            } else {
                r.extend_from_slice(&file.bytes);
                if r.len() < sz + 44 {
                    r.resize(sz + 44, 0);
                }
            }

            if needs_xor {
                let mut base = 0;
                while base < len {
                    let index = 44 + base + w - 1;
                    if index < r.len() {
                        r[index] ^= 0x80;
                    }
                    base += w;
                }
            }

            output_files.push(FileData {
                name: change_ext(&file.name, "wav", ""),
                path: None,
                bytes: r,
            });
        }
        Ok(output_files)
    }
}
