//! `convert-core`: the Rust port of the portable conversion core of `p2r3/convert`.
//!
//! Wave 1 covers the browser-free core under `src/` (formats, format handler, MIME
//! normalization, settings, format detection, priority queue, common helpers,
//! TraversionGraph). The Preact UI, `Converter.ts` and the engine glue stay in TypeScript;
//! see `rust/MAP.md` and `rust/DECISIONS.md`.

#[global_allocator]
static GLOBAL_ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub mod common;
pub mod detect_format;
pub mod errors;
pub mod format_handler;
pub mod formats;
pub mod normalize_mime;
pub mod priority_queue;
pub mod settings;
pub mod traversion_graph;

pub(crate) mod base64;
pub(crate) mod js_json;

pub mod handlers;
