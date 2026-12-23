//! In-process handler benchmark used by `benchmarks/run_benchmarks.ts`.
//!
//! Usage:
//!   bench_handler <handler> <from-internal> <to-internal> <input> <reps> <output> [warmup]
//!
//! Calls the selected handler's `do_convert` directly (no registry, graph search or disk
//! output) so the Rust side measures the same thing as the upstream TypeScript harness:
//! pure handler time on bytes already in memory. The last output is written to `<output>`
//! so the caller can verify it against the TypeScript result.
//!
//! Prints one JSON object with the per-iteration times in milliseconds.

use convert_core::format_handler::{FileData, FileFormat, FormatHandler};
use convert_core::handlers::{
    audio::AudioHandler, bson::BsonHandler, curani::CurAniHandler, exe_to_bat::ExeToBatHandler,
    html_embed::HtmlEmbedHandler, minecraft_lang::MinecraftLangHandler, png_webp::PngWebpHandler,
    text_encoding::TextEncodingHandler, text_to_source::TextToSourceHandler, toon::ToonHandler,
    wavebreak::WavebreakHandler,
};
use std::path::Path;
use std::time::Instant;

fn create_handler(name: &str) -> Option<Box<dyn FormatHandler>> {
    match name {
        "audio" => Some(Box::new(AudioHandler::new())),
        "bson" => Some(Box::new(BsonHandler::new())),
        "curani" => Some(Box::new(CurAniHandler::new())),
        "exeToBat" => Some(Box::new(ExeToBatHandler::new())),
        "htmlEmbed" => Some(Box::new(HtmlEmbedHandler::new())),
        "minecraftLang" => Some(Box::new(MinecraftLangHandler::new())),
        "pngWebp" => Some(Box::new(PngWebpHandler::new())),
        "textEncoding" => Some(Box::new(TextEncodingHandler::new())),
        "textToSource" => Some(Box::new(TextToSourceHandler::new())),
        "toon" => Some(Box::new(ToonHandler::new())),
        "wavebreak" => Some(Box::new(WavebreakHandler::new())),
        _ => None,
    }
}

fn fail(message: &str) -> ! {
    eprintln!("bench_handler: {message}");
    std::process::exit(1);
}

fn find_format(formats: &[FileFormat], internal: &str) -> Option<FileFormat> {
    formats.iter().find(|f| f.internal == internal).cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 6 || args.len() > 7 {
        fail("usage: bench_handler <handler> <from> <to> <input> <reps> <output> [warmup]");
    }
    let handler_name = &args[0];
    let from_internal = &args[1];
    let to_internal = &args[2];
    let input_path = &args[3];
    let reps: usize = args[4].parse().unwrap_or_else(|_| fail("invalid reps"));
    let output_path = &args[5];
    let warmup: usize = args
        .get(6)
        .map(|raw| raw.parse().unwrap_or_else(|_| fail("invalid warmup")))
        .unwrap_or(1);

    let mut handler = create_handler(handler_name).unwrap_or_else(|| fail("unknown handler"));
    if !handler.is_ready() {
        handler
            .init()
            .unwrap_or_else(|e| fail(&format!("init failed: {e}")));
    }
    let formats = handler
        .definition()
        .supported_formats
        .clone()
        .unwrap_or_default();
    let input_format =
        find_format(&formats, from_internal).unwrap_or_else(|| fail("unknown input format"));
    let output_format =
        find_format(&formats, to_internal).unwrap_or_else(|| fail("unknown output format"));

    let bytes = std::fs::read(input_path).unwrap_or_else(|e| fail(&format!("read failed: {e}")));
    let name = Path::new(input_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| input_path.clone());
    let input_files = vec![FileData {
        name,
        path: None,
        bytes,
    }];

    for _ in 0..warmup {
        if let Err(error) = handler.do_convert(&input_files, &input_format, &output_format) {
            fail(&format!("warmup failed: {error}"));
        }
    }

    let mut samples = Vec::with_capacity(reps);
    let mut last = Vec::new();
    for _ in 0..reps {
        let started = Instant::now();
        let result = handler.do_convert(&input_files, &input_format, &output_format);
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        match result {
            Ok(mut files) => {
                if files.is_empty() {
                    fail("handler returned no files");
                }
                last = files.remove(0).bytes;
                samples.push(elapsed_ms);
            }
            Err(error) => fail(&format!("conversion failed: {error}")),
        }
    }

    std::fs::write(output_path, &last).unwrap_or_else(|e| fail(&format!("write failed: {e}")));

    let sample_text = samples
        .iter()
        .map(|ms| format!("{ms:.4}"))
        .collect::<Vec<_>>()
        .join(", ");
    println!(
        "{{\"handler\":\"{handler_name}\",\"from\":\"{from_internal}\",\"to\":\"{to_internal}\",\"samplesMs\":[{sample_text}],\"outputSize\":{}}}",
        last.len()
    );
}
