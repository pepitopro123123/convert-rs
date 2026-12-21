//! Native PNG -> WebP conversion backed by libwebp.
//!
//! Unlike the handlers ported from the original web app, this one is native to ConvertRS: it
//! decodes PNG with pure Rust (`png`) and encodes lossy WebP with libwebp (`webp`). The shared
//! `quality` setting (1-100) is honoured when converting to WebP; it defaults to 80.

use std::io::Cursor;

use crate::common::change_ext;
use crate::errors::ConvertError;
use crate::format_handler::{FileData, FileFormat, FormatHandler, HandlerDefinition};
use crate::formats;
use crate::settings::{ConvertOptions, FormatOptionDecl, FormatOptions, number_option};

/// Quality used when no `quality` option is given.
pub const DEFAULT_QUALITY: f64 = 80.0;

/// Options accepted by the WebP output format: the shared `quality` setting.
fn webp_options() -> FormatOptions {
    let mut options = FormatOptions::new();
    options.insert("quality".to_string(), FormatOptionDecl::Shared(true));
    options
}

/// Decoded PNG pixels, normalized to 8-bit RGB or RGBA.
struct DecodedImage {
    width: u32,
    height: u32,
    /// RGB (3 bytes per pixel) when `has_alpha` is false, RGBA (4 bytes per pixel) otherwise.
    pixels: Vec<u8>,
    has_alpha: bool,
}

fn invalid_png(error: impl std::fmt::Display) -> ConvertError {
    ConvertError::general(format!("Invalid PNG: {error}"))
}

/// Decodes the first frame of a PNG into 8-bit RGB/RGBA pixels.
fn decode_png(bytes: &[u8]) -> Result<DecodedImage, ConvertError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(invalid_png)?;
    let mut buffer = vec![
        0u8;
        reader
            .output_buffer_size()
            .ok_or_else(|| ConvertError::general("PNG is too large to decode"))?
    ];
    let info = reader.next_frame(&mut buffer).map_err(invalid_png)?;
    let width = info.width;
    let height = info.height;
    let pixels = &buffer[..info.buffer_size()];
    if info.bit_depth != png::BitDepth::Eight {
        return Err(ConvertError::general(format!(
            "Unsupported PNG bit depth: {:?}",
            info.bit_depth
        )));
    }

    match info.color_type {
        png::ColorType::Rgb => Ok(DecodedImage {
            width,
            height,
            pixels: pixels.to_vec(),
            has_alpha: false,
        }),
        png::ColorType::Rgba => {
            let opaque = pixels.chunks_exact(4).all(|pixel| pixel[3] == 255);
            if opaque {
                let mut rgb = Vec::with_capacity(pixels.len() / 4 * 3);
                for pixel in pixels.chunks_exact(4) {
                    rgb.extend_from_slice(&pixel[..3]);
                }
                Ok(DecodedImage {
                    width,
                    height,
                    pixels: rgb,
                    has_alpha: false,
                })
            } else {
                Ok(DecodedImage {
                    width,
                    height,
                    pixels: pixels.to_vec(),
                    has_alpha: true,
                })
            }
        }
        png::ColorType::Grayscale => {
            let mut rgb = Vec::with_capacity(pixels.len() * 3);
            for &gray in pixels {
                rgb.extend_from_slice(&[gray, gray, gray]);
            }
            Ok(DecodedImage {
                width,
                height,
                pixels: rgb,
                has_alpha: false,
            })
        }
        png::ColorType::GrayscaleAlpha => {
            let opaque = pixels.chunks_exact(2).all(|pixel| pixel[1] == 255);
            if opaque {
                let mut rgb = Vec::with_capacity(pixels.len() / 2 * 3);
                for pixel in pixels.chunks_exact(2) {
                    rgb.extend_from_slice(&[pixel[0], pixel[0], pixel[0]]);
                }
                Ok(DecodedImage {
                    width,
                    height,
                    pixels: rgb,
                    has_alpha: false,
                })
            } else {
                let mut rgba = Vec::with_capacity(pixels.len() * 2);
                for pixel in pixels.chunks_exact(2) {
                    rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
                }
                Ok(DecodedImage {
                    width,
                    height,
                    pixels: rgba,
                    has_alpha: true,
                })
            }
        }
        other => Err(ConvertError::general(format!(
            "Unsupported PNG color type: {other:?}"
        ))),
    }
}

/// Encodes normalized pixels as lossy WebP at `quality` (1-100).
fn encode_webp(image: &DecodedImage, quality: f64) -> Vec<u8> {
    let quality = quality.clamp(1.0, 100.0) as f32;
    let encoder = if image.has_alpha {
        webp::Encoder::from_rgba(&image.pixels, image.width, image.height)
    } else {
        webp::Encoder::from_rgb(&image.pixels, image.width, image.height)
    };
    encoder.encode(quality).to_vec()
}

/// Converts PNG images to lossy WebP.
pub struct PngWebpHandler {
    definition: HandlerDefinition,
    ready: bool,
}

impl PngWebpHandler {
    /// Creates the handler in its uninitialized state.
    pub fn new() -> Self {
        let supported = vec![
            formats::png().builder("png").from(),
            formats::webp().builder("webp").options(webp_options()).to(),
        ];
        Self {
            definition: HandlerDefinition::with_formats("pngWebp", supported),
            ready: false,
        }
    }
}

impl Default for PngWebpHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl FormatHandler for PngWebpHandler {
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
        if input_format.internal != "png" {
            return Err(ConvertError::type_error(format!(
                "Unsupported input format: {}",
                input_format.internal
            )));
        }
        if output_format.internal != "webp" {
            return Err(ConvertError::type_error(format!(
                "Unsupported output format: {}",
                output_format.internal
            )));
        }
        let quality = number_option(Some(options), "quality").unwrap_or(DEFAULT_QUALITY);
        let mut output_files = Vec::with_capacity(input_files.len());
        for file in input_files {
            let image = decode_png(&file.bytes)?;
            output_files.push(FileData {
                name: change_ext(&file.name, &output_format.extension, ""),
                path: None,
                bytes: encode_webp(&image, quality),
            });
        }
        Ok(output_files)
    }
}
