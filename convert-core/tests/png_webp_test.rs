//! Tests for the native PNG -> WebP handler.

use convert_core::format_handler::{FileData, FileFormat, FormatHandler};
use convert_core::handlers::png_webp::PngWebpHandler;
use convert_core::settings::{ConvertOptions, FormatOptionDecl};
use serde_json::json;

fn encode_png(width: u32, height: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(data).expect("png data");
    }
    out
}

fn file(name: &str, bytes: Vec<u8>) -> FileData {
    FileData {
        name: name.to_string(),
        path: None,
        bytes,
    }
}

fn png_and_webp(handler: &PngWebpHandler) -> (FileFormat, FileFormat) {
    let supported = handler
        .definition()
        .supported_formats
        .as_ref()
        .expect("formats");
    let png = supported
        .iter()
        .find(|f| f.internal == "png")
        .expect("png format")
        .clone();
    let webp = supported
        .iter()
        .find(|f| f.internal == "webp")
        .expect("webp format")
        .clone();
    (png, webp)
}

fn options_with_quality(quality: i64) -> ConvertOptions {
    let mut options = ConvertOptions::new();
    options.insert("quality".to_string(), json!(quality));
    options
}

fn convert_png(
    handler: &mut PngWebpHandler,
    name: &str,
    png: Vec<u8>,
    quality: Option<i64>,
) -> Vec<u8> {
    let (png_format, webp_format) = png_and_webp(handler);
    let outputs = match quality {
        Some(quality) => handler.do_convert_with_options(
            &[file(name, png)],
            &png_format,
            &webp_format,
            &options_with_quality(quality),
        ),
        None => handler.do_convert(&[file(name, png)], &png_format, &webp_format),
    }
    .expect("conversion succeeds");
    assert_eq!(outputs.len(), 1);
    outputs.into_iter().next().unwrap().bytes
}

#[test]
fn definition_declares_png_to_webp_with_quality_option() {
    let mut handler = PngWebpHandler::new();
    let definition = handler.definition();
    assert_eq!(definition.name, "pngWebp");
    let supported = definition.supported_formats.as_deref().expect("formats");
    assert_eq!(supported.len(), 2);
    assert_eq!(supported[0].format, "png");
    assert!(supported[0].from);
    assert!(!supported[0].to);
    assert_eq!(supported[1].format, "webp");
    assert_eq!(supported[1].extension, "webp");
    assert_eq!(supported[1].mime, "image/webp");
    assert!(!supported[1].from);
    assert!(supported[1].to);
    let options = supported[1].options.as_ref().expect("webp options");
    assert!(matches!(
        options.get("quality"),
        Some(FormatOptionDecl::Shared(true))
    ));
    assert!(!handler.is_ready());
    handler.init().expect("init");
    assert!(handler.is_ready());
}

#[test]
fn converts_rgba_png_to_webp_with_alpha() {
    let mut handler = PngWebpHandler::new();
    handler.init().expect("init");
    let (png_format, webp_format) = png_and_webp(&handler);

    // 8x8: left half transparent red, right half opaque blue. The pixel checked is far from
    // the colour boundary, so 4:2:0 chroma subsampling does not bleed between halves.
    let size = 8usize;
    let mut rgba = Vec::new();
    for _y in 0..size {
        for x in 0..size {
            if x < 4 {
                rgba.extend_from_slice(&[255, 0, 0, 0]);
            } else {
                rgba.extend_from_slice(&[0, 0, 255, 255]);
            }
        }
    }
    let png = encode_png(size as u32, size as u32, png::ColorType::Rgba, &rgba);
    let outputs = handler
        .do_convert_with_options(
            &[file("skin.png", png)],
            &png_format,
            &webp_format,
            &options_with_quality(100),
        )
        .expect("conversion succeeds");
    assert_eq!(outputs[0].name, "skin.webp");
    let bytes = &outputs[0].bytes;
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WEBP");
    assert_eq!(&bytes[12..16], b"VP8X", "alpha WebP has an extended header");

    let decoded = webp::Decoder::new(bytes).decode().expect("valid WebP");
    assert_eq!(
        (decoded.width(), decoded.height()),
        (size as u32, size as u32)
    );
    assert!(matches!(decoded.layout(), webp::PixelLayout::Rgba));
    assert!(decoded.is_alpha());
    assert_eq!(decoded.len(), size * size * 4);
    // Transparent pixel keeps alpha 0; opaque pixel keeps alpha 255 and stays blue.
    assert_eq!(decoded[3], 0);
    let opaque = (2 * size + 6) * 4;
    assert_eq!(decoded[opaque + 3], 255);
    assert!(
        decoded[opaque + 2] > 200
            && decoded[opaque + 2] > decoded[opaque] + 100
            && decoded[opaque + 2] > decoded[opaque + 1] + 100,
        "blue channel dominates at opaque pixel: {:?}",
        &decoded[opaque..opaque + 4]
    );
}

#[test]
fn opaque_rgba_png_drops_alpha_and_uses_simple_lossy_bitstream() {
    let mut rgba = Vec::new();
    for i in 0..16u8 {
        rgba.extend_from_slice(&[i * 15, 255 - i * 15, 128, 255]);
    }
    let png = encode_png(4, 4, png::ColorType::Rgba, &rgba);
    let mut handler = PngWebpHandler::new();
    handler.init().expect("init");
    let bytes = convert_png(&mut handler, "opaque.png", png, None);

    assert_eq!(
        &bytes[12..16],
        b"VP8 ",
        "opaque WebP uses a simple bitstream"
    );
    let decoded = webp::Decoder::new(&bytes).decode().expect("valid WebP");
    assert_eq!((decoded.width(), decoded.height()), (4, 4));
    assert!(matches!(decoded.layout(), webp::PixelLayout::Rgb));
    assert!(!decoded.is_alpha());
    assert_eq!(decoded.len(), 4 * 4 * 3);
}

#[test]
fn quality_option_controls_lossy_size_and_defaults_to_eighty() {
    let mut pixels = Vec::with_capacity(32 * 32 * 3);
    let mut state: u32 = 0x1234_5678;
    for _ in 0..32 * 32 * 3 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        pixels.push((state >> 24) as u8);
    }
    let png = encode_png(32, 32, png::ColorType::Rgb, &pixels);

    let mut handler = PngWebpHandler::new();
    handler.init().expect("init");
    let default_bytes = convert_png(&mut handler, "noise.png", png.clone(), None);
    let q10 = convert_png(&mut handler, "noise.png", png.clone(), Some(10));
    let q80 = convert_png(&mut handler, "noise.png", png.clone(), Some(80));
    let q95 = convert_png(&mut handler, "noise.png", png, Some(95));

    assert_eq!(default_bytes, q80, "default quality is 80");
    assert!(
        q10.len() < q80.len(),
        "q10 {} < q80 {}",
        q10.len(),
        q80.len()
    );
    assert!(
        q80.len() < q95.len(),
        "q80 {} < q95 {}",
        q80.len(),
        q95.len()
    );
}

#[test]
fn converts_grayscale_and_grayscale_alpha_pngs() {
    let mut handler = PngWebpHandler::new();
    handler.init().expect("init");

    let gray = encode_png(2, 2, png::ColorType::Grayscale, &[0, 85, 170, 255]);
    let bytes = convert_png(&mut handler, "gray.png", gray, Some(100));
    let decoded = webp::Decoder::new(&bytes).decode().expect("valid WebP");
    assert_eq!((decoded.width(), decoded.height()), (2, 2));
    assert!(matches!(decoded.layout(), webp::PixelLayout::Rgb));
    assert_eq!(decoded.len(), 2 * 2 * 3);
    // Opaque grayscale expands to equal RGB channels (within lossy tolerance).
    assert!(decoded[0] < 20 && decoded[1] < 20 && decoded[2] < 20);

    let mut gray_alpha = Vec::new();
    for i in 0..4u8 {
        gray_alpha.extend_from_slice(&[i * 60, if i % 2 == 0 { 255 } else { 128 }]);
    }
    let ga = encode_png(2, 2, png::ColorType::GrayscaleAlpha, &gray_alpha);
    let bytes = convert_png(&mut handler, "gray_alpha.png", ga, Some(100));
    let decoded = webp::Decoder::new(&bytes).decode().expect("valid WebP");
    assert!(matches!(decoded.layout(), webp::PixelLayout::Rgba));
    assert!(decoded.is_alpha());
    assert_eq!(decoded.len(), 2 * 2 * 4);
    assert_eq!(decoded[3], 255);
    assert!(decoded[7] < 200, "second pixel keeps reduced alpha");
}

#[test]
fn converts_multiple_files_and_keeps_output_names() {
    let mut handler = PngWebpHandler::new();
    handler.init().expect("init");
    let (png_format, webp_format) = png_and_webp(&handler);
    let opaque = encode_png(1, 1, png::ColorType::Rgb, &[10, 20, 30]);
    let inputs = vec![
        file("first.png", opaque.clone()),
        file("second.PNG", opaque),
    ];
    let outputs = handler
        .do_convert(&inputs, &png_format, &webp_format)
        .expect("conversion succeeds");
    assert_eq!(outputs.len(), 2);
    assert_eq!(outputs[0].name, "first.webp");
    assert_eq!(outputs[1].name, "second.webp");
    for output in &outputs {
        assert_eq!(&output.bytes[0..4], b"RIFF");
        assert_eq!(&output.bytes[8..12], b"WEBP");
    }
}

#[test]
fn rejects_invalid_png_and_unsupported_formats() {
    let mut handler = PngWebpHandler::new();
    handler.init().expect("init");
    let (png_format, webp_format) = png_and_webp(&handler);
    let empty = ConvertOptions::new();

    let error = handler
        .do_convert_with_options(
            &[file("bad.png", b"not a png".to_vec())],
            &png_format,
            &webp_format,
            &empty,
        )
        .unwrap_err();
    assert!(
        error.message().contains("Invalid PNG"),
        "{}",
        error.message()
    );

    let png = encode_png(1, 1, png::ColorType::Rgb, &[1, 2, 3]);
    let error = handler
        .do_convert_with_options(
            &[file("ok.png", png.clone())],
            &webp_format,
            &webp_format,
            &empty,
        )
        .unwrap_err();
    assert!(
        error.message().contains("Unsupported input format"),
        "{}",
        error.message()
    );
    let error = handler
        .do_convert_with_options(&[file("ok.png", png)], &png_format, &png_format, &empty)
        .unwrap_err();
    assert!(
        error.message().contains("Unsupported output format"),
        "{}",
        error.message()
    );
}
