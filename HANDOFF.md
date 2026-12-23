# HANDOFF - p2r3/convert -> Rust

Date: 2026-12-21
Layout (ADR-018): the fork is now a Rust-only repository. The upstream web app source and
tooling were removed from `master`, and this Cargo workspace moved from `rust/` to the
repository root. Run builds and tests from the repo root.
Repo: cloned from upstream `p2r3/convert` at `e74a00f` (`C:\Users\Mysticcc\convert`); the Rust
port is committed (`a65a746`, rebased on fork `master` `1546255`) and pushed to the fork
`https://github.com/pepitopro123123/convert` (`master`, cleanup commit `aad90da`). Public
release (empty body, ADR-019): `https://github.com/pepitopro123123/convert/releases/tag/v0.1.0`,
title "Convert to it! Rust Port v0.1.0", assets `convert-gui.exe` (12,026,368 B),
`convert-rs.exe` (2,297,856 B), `convert-gui.ico` (35,099 B),
`convert-v0.1.0-windows-x64.zip` (+ stable alias `convert-windows-x64.zip`),
`convert-v0.1.0-sources.zip` and `SHA256SUMS.txt`, all re-downloaded and hash-verified
against the published checksums.
Workspace crates: `convert-core` (library) + `convert-cli` (native binary
`convert-rs.exe`, done - see ADR-013) + `convert-gui` (native desktop GUI mirroring the
original "Convert to it!" UI, `convert-gui.exe`, done - see ADR-016/ADR-017). Installed CLI:
`C:\Users\Mysticcc\.local\bin\convert-rs.exe`; installed GUI:
`C:\Users\Mysticcc\.local\bin\convert-gui.exe` (+ `convert-gui.ico`); desktop shortcut
`C:\Users\Mysticcc\Desktop\convert.lnk` opens the GUI. The CLI binary is named `convert-rs`
(not `convert`) because Windows' built-in `C:\Windows\System32\convert.exe` shadows `convert`
on PATH.

Branding (ADR-020, 2026-12-20): product name **ConvertRS** (window title, in-app logo,
Help heading, README) with an orange logo (`#f97316`; app icon gradient `#fb923c` ->
`#ea580c` with white arrows). `docs/assets/icon.png` and
`docs/screenshots/{upload,formats,run}.png` were recaptured from the rebuilt release GUI;
`convert-gui.ico` was regenerated (34,810 B, 7 sizes 16..256). Rebuilt `convert-gui.exe`
(12,026,368 B, SHA-256 `6E84EA3CAFD11F3E26A2D14F2203288ECF32FB01894F43CB6B6E110C424038B7`)
and `convert-rs.exe` (2,297,856 B, SHA-256
`BF4E8718E01B3A7F0DC563EC9731A4E85F810DFBA943A25DE7AD3B2DBD5EB24D`) are installed in
`.local\bin` with the orange `convert-gui.ico`; published `v0.1.0` release assets and
`scripts/package-release.ps1` are untouched. Workspace tests: 91 passed (new
`icon::tests::brand_is_convert_rs_with_orange_app_icon`).

Benchmarks (2026-12-20, branch `feat/convert-rs-branding`, commit `bba5318`): added
`benchmarks/run_benchmarks.ts`, `benchmarks/README.md` and
`convert-core/examples/bench_handler.rs`. It compares handler `do_convert`/`doConvert`
in-process on identical deterministic inputs (Rust release example vs upstream TypeScript
under Bun 1.5.0, upstream commit `1546255`; 3 warmups, 15 reps, SHA-256 byte-identical
outputs required). Recorded run in `benchmarks/results/2026-12-20-windows-x64.json`
(superseded by the 2026-12-21 run below)
(Windows 11 x64, Ryzen 7 5700X, rustc 1.100.0, Bun 1.5.0): 11/11 outputs identical;
ConvertRS faster in 3/11 (Text -> Rust source 4.61x, UTF-8 -> UTF-16 LE 3.55x, TOON -> JSON
1.29x) and slower in 8/11 (notably PNG -> HTML embed 0.10x, ICO -> CUR 0.15x, EXE -> batch
0.16x, JSON -> TOON 0.25x, JSON -> BSON 0.36x, BSON -> JSON 0.42x); see
README "Benchmarks" for the full table and caveats (handler-only, excludes startup/graph/I/O,
upstream runs on Bun's JIT without browser/worker overhead). No production code changed;
`cargo fmt --all -- --check` exit 0; `cargo test --workspace --no-fail-fast` exit 0 (91
tests); quick benchmark smoke and final detached run exit 0. Not pushed.

Hotpath optimization (2026-12-21, PR #2 merged at `eab343e`): optimized the TOON, BSON,
Minecraft `.lang`, HTML embed, EXE-to-BAT and CUR/ANI handlers with streaming fast paths,
SIMD base64 and `mimalloc`. New recorded run in
`benchmarks/results/2026-12-21-windows-x64.json` (same machine/toolchain): 11/11 outputs
byte-identical; ConvertRS is now faster in all 11 scenarios (1.05x ICO -> CUR up to 5.66x
Text -> Rust source). README "Benchmarks" and `benchmarks/README.md` were updated to the new
run. README now leads with light/dark benchmark charts
(`docs/assets/benchmarks-light.png`, `docs/assets/benchmarks-dark.png`) rendered from the
JSON by `benchmarks/render_chart.py`, with the exact table under a collapsible details block.

## Native PNG -> WebP handler (2026-12-21)

Added `pngWebp` (native to ConvertRS, not an upstream port): `convert-core/src/handlers/png_webp.rs`,
registered in `convert-cli/src/registry.rs` between `minecraftLang` and `textEncoding`. Input
`png` (`image/png`), output `webp` (`image/webp`) with the shared `quality` option (1-100,
default 80). Decodes PNG with `png` 0.18 (`EXPAND | STRIP_16`, RGBA/RGB/grayscale/grayscale-alpha;
opaque images drop alpha), encodes lossy WebP with `webp` 0.3.1 (`libwebp-sys` 0.9.6 bundled,
statically compiled; default features off). `FormatHandler` gained
`do_convert_with_options(..., &ConvertOptions)` with a default delegating to `do_convert`; the
engine now calls it with the step's sanitized options, so handlers can honour format options.
Catalog counts: 10 handlers, 42 input formats, 30 output formats. Tests: `convert-core/tests/
png_webp_test.rs` (7) + `png_to_webp_honours_quality` in `convert-cli/tests/cli_test.rs`.
Usage: `convert-rs convert image.png --to webp --set quality=70` (GUI uses default 80).

Committed on `master` as `d2b94a6` (handler) and `d20d0ba` (workspace version bumped to 0.2.0),
annotated tag `v0.2.0` (`7c241af`), both pushed to `https://github.com/pepitopro123123/convert-rs`.
Release published 2026-12-21T23:50:34Z: `https://github.com/pepitopro123123/convert-rs/releases/tag/v0.2.0`
(id `492025214`), title "Convert to it! Rust Port v0.2.0", short changelog body (609 chars: the
new `pngWebp` handler, exposed format options, `do_convert_with_options`, 0.2.0 bump and 99
tests; added at the user's request, see ADR-019), assets
`convert-gui.exe` (12,634,112 B, SHA-256 `8ee8b981...`), `convert-rs.exe` (3,012,608 B, SHA-256
`df42b652...`), `convert-gui.ico` (34,810 B), `convert-v0.2.0-windows-x64.zip` + alias
`convert-windows-x64.zip` (6,750,219 B), `convert-v0.2.0-sources.zip` (2,324,512 B) and
`SHA256SUMS.txt` (525 B), all re-downloaded and hash-verified; `v0.1.0` untouched. The binaries
in `C:\Users\Mysticcc\.local\bin` are still v0.1.0 (not reinstalled yet).

## Native audio handler (2026-12-22, branch `feat/audio-m4a`, ADR-021)

Added the native pure-Rust `audio` handler (`convert-core/src/handlers/audio.rs`), registered
first in `convert-cli/src/registry.rs` / `handlers/mod.rs` (alphabetical order): decodes M4A,
M4B, MP3, WAV, FLAC, OGG and WMA with `symphonia` 0.6.1 plus own ASF muxer/demuxer around
`oxideav-wma` 0.0.6, and encodes WAV (own canonical 44-byte RIFF writer), FLAC
(`rusty_flac` 0.6.0), MP3 (`rusty_mp3` 1.7.1), OGG Vorbis (`rusty_vorbis` 0.6.0 + `ogg`
0.9.2), M4A (`rusty_aac` 2.3.1 + `shiguredo_mp4` 2026.5.0 with `M4A ` ftyp) and WMA
(`oxideav-wma` `WmaEncoder`, wma2). No system ffmpeg runtime; local ffmpeg 9.1 only built
fixtures/cross-checks. Formats: `m4a`, `m4b` (input only), `mp3`, `wav`, `flac`, `ogg`, `wma`
(local `Windows Media Audio`/`audio/x-ms-wma` def). Options: shared `audioBitrate` (8..=512
kbps, default 128), `sampleRate` and `channels` on lossy outputs; `sampleRate`/`channels` on
WAV/FLAC; none on M4B. Channel mix (mono mean downmix, mono->N duplicate, 0.70710678 fold
for extra channels, zero-pad upmix) and Hann-windowed sinc resampler with 256-phase LUT.
WMA v1 workaround: `oxideav-wma` 0.0.6 omits ffmpeg's v1 `sqrt(block_len/2)` MDCT factor
(output 1/32 at 44.1 kHz, correlation 0.999995 at 4096-sample lag); `decode_wma` post-scales
tag `0x0160` by `sqrt(frame_length/2)` (512/1024/2048 by rate), reaching ~50 dB SNR vs
ffmpeg. Known limits: Symphonia AAC decode is mono/stereo only (>2-channel AAC inputs fail;
6-channel M4A output is valid and ffmpeg-decodes); WMA decode keeps codec lead-in latency
(no trim); WMA v1 fixed-block streams only. Fixtures: 11 files in
`convert-core/tests/fixtures/audio/` (595,472 B); tests:
`convert-core/tests/audio_test.rs` (18 tests: definitions, options/parse order/boundaries,
mix matrix, resample, lossless byte-identical roundtrips, fixtures decode, all output
formats roundtrip, errors). Registry now 11 handlers / 69 raw choices -> 48 unique input and
35 unique output formats; GUI `catalog.rs` counts updated 48/35/11; CLI `cli_test.rs`
handler order/counts updated and the stale `--version` assertion fixed to use
`CARGO_PKG_VERSION` (was hard-coded `0.1.0` after the 0.2.0 bump). Workspace:
`cargo test --workspace --no-fail-fast` green, 117 tests (13 CLI + 18 audio + 34 core + 4
handlers + 7 pngWebp + 8 lzh + 1 textEncoding + 1 curani/exe + 2 bson + 3 toon + 11 graph +
15 GUI). Release verification: `cargo build --release --workspace` (1m35s), installed to
`.local\bin`: `convert-rs.exe` 7,303,680 B (SHA-256 `E53C43A23480C0AAA38DF8337D39FD0EAB6BC7CBEF19AFAB43C26DCBDC8A265C`)
and `convert-gui.exe` 16,883,712 B (SHA-256 `FA6BDC4B66ABB359981F7515542D9A17ABAA986CD5DF2D2B37862CA5C6AD3714`).
CLI smoke: encodes WAV -> FLAC/MP3/OGG/M4A/WMA, decodes every fixture to WAV (ffprobe
matches codecs/rates/channels; WMA v1 RMS 0.08836 vs v2 0.08837), `--set
audioBitrate=64 --set sampleRate=48000 --set channels=2` on M4A, and `--to mp3 --set
channels=6` exits 1 with the 2-channel error. GUI release smoke: WAV -> FLAC via format
search, wrote `tone.flac` (19,573 B, FLAC 44.1 kHz mono 1.5 s) and showed "Converted 1
file!". Work log:
`C:\Users\Mysticcc\AppData\Local\Temp\opencode\convert-migration\audio-notes.md`.
Committed as `c9f3a9d` on `feat/audio-m4a`; pushed and PR #6 opened:
`https://github.com/pepitopro123123/convert-rs/pull/6` (no release created).

## v0.3.0 release (2026-12-22, PR #6 merged)

PR #6 (`feat/audio-m4a`, ADR-021) merged into `master` at `69fe404`; local `master` pulled.
Bumped workspace version 0.2.0 -> 0.3.0 (`Cargo.lock`, `convert-cli/Cargo.toml`,
`convert-core/Cargo.toml`, `convert-gui/Cargo.toml`; commit `5553926` "Bump version to
0.3.0") and refreshed `docs/screenshots/formats.png` (116,764 B, 1280x900, client crop
8,31,1280x900 from `audio-work\shots-030\raw.png`; shows ConvertRS, `.TOON -> 35 output
formats`, 35 format cards including MP3/WAV/M4A/OGG/FLAC/WMA; commit `7df0c2d`). Annotated
tag `v0.3.0` (`7fa0583225dae30bac3bbd74bb46dc9318376349` -> `7df0c2d`); `master` + tag pushed
to `https://github.com/pepitopro123123/convert-rs`. Release build `cargo build --release
--workspace` (18.17s, detached `rel-build-030.log`) installed to `.local\bin`:
`convert-rs.exe` 7,303,680 B SHA-256
`bc1548a84e7efe919f929b48611016746caad7d2804723674b688302245849cf` (`--version` =
`convert-rs 0.3.0`), `convert-gui.exe` 16,883,712 B SHA-256
`727e36da2c8e56152ecc38113740ecf75e4b8470d2be0e5140640f9eaac4a37b` and `convert-gui.ico`
34,810 B SHA-256 `83c23a4748770bacb7defe3ab37974f7346eeb52a672f2edb68684448b92e496`.
Workspace tests on 0.3.0: 117 passed, 0 failed (`ws-test-030.log`). CLI smoke (0.3.0
binary): WAV -> FLAC 19,573 B, WAV -> M4A with `audioBitrate=96 sampleRate=48000 channels=2`
19,325 B (ffprobe: aac 48000 Hz 2ch), WAV -> WMA 18,266 B (wmav2 44100 Hz mono), all valid.
GUI release smoke: WAV -> FLAC via format search wrote `tone.flac` 19,573 B (flac 44.1 kHz
mono 1.5 s), screenshot `audio-work\gui-smoke-030\gui-converted.png`.

Assets written by `scripts\package-release.ps1 -Version 0.3.0 -SkipBuild` to
`target\release-assets\v0.3.0\`: `convert-gui.exe`, `convert-rs.exe`, `convert-gui.ico`,
`convert-v0.3.0-windows-x64.zip` + alias `convert-windows-x64.zip` (10,214,328 B, SHA-256
`c0da16dc35759d3b39f9bdcb28204791a2c27f23c5113b66a6533c385be21e5b`),
`convert-v0.3.0-sources.zip` (2,487,222 B, SHA-256
`4294363e04997b54cd5a005af39966f298e3b7f6e20f6e54653b76cbf93d4a80`) and `SHA256SUMS.txt`
(525 B). ZIP contents verified: bundle has the 5 expected files under `convert-v0.3.0/`;
sources zip has 163 entries including `audio.rs`, `docs/screenshots/formats.png`, the 0.3.0
crate manifests and no upstream web files.

Release published 2026-12-23T00:25:08Z:
`https://github.com/pepitopro123123/convert-rs/releases/tag/v0.3.0` (id `493789886`), title
"Convert to it! Rust Port v0.3.0", body empty (0 chars, public-release rule, ADR-019).
Uploaded 7 assets: `convert-gui.exe` (id 924768894), `convert-gui.ico` (924769560),
`convert-rs.exe` (924769870), `convert-v0.3.0-sources.zip` (924770188),
`convert-v0.3.0-windows-x64.zip` (924770622), `convert-windows-x64.zip` (924771118),
`SHA256SUMS.txt` (924771306). Post-publish verification: API `releases/latest` -> id
`493789886`, tag `v0.3.0`, bodyLen 0, 7 uploaded assets; all assets re-downloaded from
`releases/download/v0.3.0/` into `audio-work\release-verify-030\` and every SHA-256 matches
`SHA256SUMS.txt`; `v0.1.0` (id `490604287`, bodyLen 0) and `v0.2.0` (id `492025214`, bodyLen
609) unchanged.

## Audio/WMA optimization (2026-12-23, ADR-022)

Local commit `39714e1` "Optimize WMA encode/decode and WAV paths (bit-exact)" (76 files)
significantly speeds up WMA encode/decode and the shared WAV/audio handler paths without
changing output bytes or adding an ffmpeg runtime dependency:

- Vendor a modified MIT copy of `oxideav-wma` 0.0.6 at `vendor/oxideav-wma` as a path
  dependency (root workspace excludes it; nested `target/` and `Cargo.lock` git-ignored;
  upstream `LICENSE`, `README.md`, `CHANGELOG.md` kept, no `.git`). The crate keeps
  `#![deny(unsafe_code)]` with localized justified AVX2 `#[allow(unsafe_code)]`, runtime
  `is_x86_feature_detected!("avx2")` dispatch and zero profiling instrumentation; vendor lib
  `cargo check --release --offline --lib` exits 0 with zero warnings. IEEE operation order is
  preserved (no FMA/reassociation) and the rate-control probe/trial-abort invariants are
  unchanged.
- Encoder: shared frame analyses/geometry across candidates, parallel frame analysis and
  candidate evaluation in deterministic election order, parallel forward MLT/FFT, AVX2
  FFT/MLT stages + twiddles, count-only sparse coefficient scan with early budget abort,
  gain-key probe memoisation, two reusable scratch block buffers, packed lookup + 128-bit
  buffered coefficient emission, direct body bit-writer checkpoint/rollback.
- Decoder/audio handler (`convert-core/src/handlers/audio.rs`): deferred synthesis flush
  batching, parallel inverse transforms across blocks/channels with sequential
  dequantise/window/overlap order, direct f32 sample sink (no AudioFrame byte round-trip),
  AVX2 planar f32->f64 conversion, AVX2 WAV s16 quantisation, canonical 44-byte PCM16 WAV
  fast decode with Symphonia fallback.
- Verification: vendored crate 940 tests passed (925 lib + 1 encoder_ladder + 4
  encoder_streams + 3 lsp_model + 3 sandbox_encoded + 4 vendor_streams); audio tests 18/18;
  workspace tests 117/117; fresh release build (`vendor-release2`, 33.22s). Exact reference
  hashes from the fresh binary and benchmark: WAV->WMA 968,132 B SHA-256 `3DC64E22...CD87FB`;
  encoded WMA->WAV 10,588,204 B SHA-256 `49EAD016...19A0D4`; `inputs\input.wma` -> WAV
  SHA-256 `90E57DC3...65A0`.
- CLI benchmark vs ffmpeg 9.1 (60 s stereo 44.1 kHz; 2 warmups + 7 reps, median, startup
  included; host load 49% -> 58% with background RustClient/RustDedicated active;
  `audio-work\prof\results-final2.json`): `wav->wma` 0.2118 s vs 0.2436 s (**1.15x**, ConvertRS
  faster; baseline 7.0366 s vs 0.2317 s); `wma->wav` 0.0839 s vs 0.0739 s (0.88x; baseline
  7.1412 s vs 0.0765 s, now near parity); overall 10-scenario geomean ff/rs = 1.549 vs 1.84
  baseline. An earlier run with load rising 41% -> 100% (`results-final1.json`) measured 1.16x
  encode, 0.96x decode, geomean 1.557; output hashes exact in both. Host was not fully quiet,
  so treat absolute times with that caveat.
- Installed local CLI replaced: `C:\Users\Mysticcc\.local\bin\convert-rs.exe` 7,558,656 B
  SHA-256 `6B0897F129AE22C27598EE6A0D96FECDFCAD45F4659ADFA85E5CC515B7E174B9` (`--version` =
  `convert-rs 0.3.0`); previous binary backed up at
  `audio-work\prof\convert-rs-v0.3.0-installed.exe`. No new release published; public
  `v0.3.0`, `v0.2.0` and `v0.1.0` release assets remain unchanged. Full work log:
  `audio-work\prof\opt-notes.md`.

## Status

Wave 1 (browser-free core of `p2r3/convert`) is **ported and green**. Wave 2 has **ten pure
handler modules** ported and oracle-verified against the original TypeScript under Node 26:

- `convert-core` modules:
  - `errors` (`ConvertError`: BadMagic, Eof, Initialization, General, TypeError, RangeError,
    SyntaxError, Bson, ToonDecodeError; `name()`, `message()`, `Display`, `is_damaged_archive`)
  - `formats` (`Category`, `FormatCategory`, `FormatDefinition`, 233 generated shared format
    definitions via `formats::all()` / accessors, `special_formats::any()`)
  - `format_handler` (`FileFormat`, `FormatBuilder`, `FileData`, `HandlerDefinition`,
    `ConvertPathNode`, sync `FormatHandler` trait, `format_identifier`, `same_format`,
    `strip_handler`)
  - `normalize_mime` (47 alias mappings generated from `normalizeMimeType.ts`)
  - `common` and `common::path` (ext/encoding helpers, `is_string_record`, `join_path`,
    `file_path`, `split_path`, `extracted_parent`)
  - `priority_queue` (exact binary heap/comparator semantics incl. ties and NaN)
  - `settings` (shared settings table, option specs, validation with `regress`, sanitize /
    qualify / local key, `path_supports_options`, `step_supports`, `distribute_options`)
  - `detect_format` (port of `mime@4.1.2` `getType` using the package's own 1240-entry
    extension table, normalization aliases, ordering/ties, best-only detection)
  - `traversion_graph` (graph init/topology, edge cost breakdown, Dijkstra format costs,
    A* sync iterator `search_path`, path events, cancellation every 1000 iterations, debug
    traces, dead-end prefixes, required settings, simple mode, category change/adaptive APIs,
    `GraphData` camelCase serde, deep-copy snapshots, `print()`)
  - `handlers::lzh` (`LZHDecoder`, `LZHEncoder`, `LHAFile`, `LHAFileInput`,
    `calculate_crc16`; stored level-0 encoder byte-identical to TS; decoder handles `-lh0-`,
    `-lh1-`, `-lh4-`..`-lh7-`, `-lhd-`, DOS timestamps, filename sanitization, warnings).
    Note: this is the decoder/encoder module, not the JS `lzh.ts` ZIP-fallback wrapper; there is
    no `FormatHandler` impl for LZH yet.
  - `handlers::text_to_source` (`TextToSourceHandler`; plain text -> py/js/c/cpp/go/bat/sh/cs/rs)
  - `handlers::html_embed` (`HtmlEmbedHandler`; image/audio/video/text/svg -> HTML embed)
  - `handlers::minecraft_lang` (`MinecraftLangHandler`; JSON <-> `.lang`, JS property order and
    number serialization via `serde_json` `float_roundtrip` + `preserve_order`)
  - `handlers::wavebreak` (`WavebreakHandler`; 19 sample/raw formats -> WAV)
  - `handlers::text_encoding` (`TextEncodingHandler`; 11 text encodings, BOM cascade;
    `extra_utf`: UTF-1, UTF-7, UTF-8-Mod, UTF-EBCDIC; `Vec<u16>` intermediate strings for
    lone-surrogate fidelity; `encoding_rs` WHATWG UTF-8)
  - `handlers::curani` (`CurAniHandler`; `.ani`/`.cur`/`.ico` 3x3 paths, RIFF `LIST`/`icon`
    walker, single-frame ANI builder, bounds-safe JS typed-array header edits)
  - `handlers::exe_to_bat` (`ExeToBatHandler`; EXE -> certutil batch wrapper with base64 payload,
    `%` -> `%%` in `outExe`, `${stripExt(name)}.bat`, MIME equality checks)
  - `handlers::bson` (`BsonHandler`; JSON <-> BSON, pure-Rust port of npm `bson@7.3.3` defaults:
    custom JS-like JSON parse, serializer, iterative deserializer, Decimal128/Date/DBRef/UUID,
    `$convertArrayRoot` wrapper, `BSONError`; documented deviations: malformed-JSON `SyntaxError`
    wording and no `RegExp` validation)
  - `handlers::toon` (`ToonHandler`; JSON <-> TOON, pure-Rust port of npm `@toon-format/toon@4.4.0`
    defaults: `strict: true`, `indentSize: 2`, comma delimiter; modules `value` (`JsString` UTF-16
    units, `JsonValue`, normalized `Val`, `FieldNode`, `normalize_value`, `stringify_value`),
    `json` (JS-like `parse_json`), `encode` (`encode_toon`), `decode_scan` (`Reader`, `Line`,
    scanner/unescape), `decode_parse` (headers/fields/values/primitives + validations), `decode`
    (`EventBuilder`, decoders, `with_line`), `mod` (handler); `ToonDecodeError` with `Line N: `
    prefix; documented deviation: malformed-JSON `SyntaxError` wording)
- `convert-cli/` (native CLI, wave 3, ADR-013): crate `convert-cli`, lib `convert_cli`,
  binary `convert-rs` (`[[bin]] name = "convert-rs"`); help/usage/version say `convert-rs`.
  - `src/registry.rs`: `FormatChoice { handler_index, handler_name, format }`, `Registry::new`
    eagerly initializes the 9 handlers in order `bson`, `curani`, `exeToBat`, `htmlEmbed`,
    `minecraftLang`, `textEncoding`, `textToSource`, `toon`, `wavebreak` (60 choices).
  - `src/resolve.rs`: `format_match_score` (tiers 0 identifier, 1 short name, 2 internal,
    3 extension, 4 MIME, 5 loose substring over format/internal/extension/MIME media type/
    name), best-tier `resolve_choices`, `from_choices`/`to_choices` (handler filter),
    `detect_matches` (loose detection, first handler per identifier).
  - `src/engine.rs`: `Engine { registry, graph, warnings, trace }`, `search`, `convert`,
    `search_and_convert` (strict then relaxed unless `--strict-settings`, dead ends,
    `MAX_PATH_ATTEMPTS = 1024`, open-ended ANY dead ends, last-node replacement),
    `target_accepts_settings` (skips strict search when no last step accepts the settings),
    `attempt_convert_path` (handler-local formats, sanitize/dropped-option warnings, folder
    copy, empty-output checks).
  - `src/lib.rs`: `run(args)` + `CliError { kind, message, reported, exit_code() }`, JSON DTOs,
    arg parsing, help texts, `cmd_list`/`list_formats`/`list_handlers`/`cmd_detect`/
    `cmd_search`/`cmd_convert`; `src/main.rs` maps errors to exit codes (0 ok, 1 runtime,
    2 usage).
  - `tests/cli_test.rs`: 12 end-to-end tests spawning `CARGO_BIN_EXE_convert-rs` in temp dirs.

- `convert-gui/` (native desktop GUI, ADR-016/ADR-017): crate `convert-gui`, binary
  `convert-gui`; deps `convert-cli`, `convert-core`, `serde_json`, `eframe 0.38` (glow,
  default_fonts, accesskit, clipboard) and `rfd 0.18`; no Electron / Node / browser.
  - `src/main.rs`: eframe entry, window "ConvertRS" 1280x900 (min 780x600, centered), app
    icon; `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`.
  - `src/app.rs`: `ConvertApp` state, actions, keyboard/mouse/clipboard-agnostic input,
    drag & drop, rfd dialogs, worker thread (`job::convert_one` → `WorkerMsg`), search
    debounce/`apply_search_now`, type-to-search and grid navigation, popups, run state machine
    (pause/resume/discard/save/try again). `mod paint` is the child painting module.
  - `src/app/paint.rs` (~3,400 lines): hand-painted chrome (upload card, 56px header, From→To
    pills, search field, category chips, responsive card grid, settings panel 320px wide, run
    screen with striped progress bar + logs, drop overlay, Invalid/Help/Settings popups, footer),
    `Hit { rect, action, tooltip }` list (`push_hit`) for click/hover/tooltips, scroll regions,
    real `TextEdit`s placed after painting (`SEARCH_EDIT_ID`, `OUTPUT_EDIT_ID`). Constants:
    `FOOTER_H 28.0`, `HEADER_H 56.0`, `BAR_H 69.9`, `PANEL_W 320.0`.
  - `src/widgets.rs`: rounded fills/strokes, soft shadows, text/galley helpers
    (`fill_stroke`, `wrap_galley`, `fmt_ls`, `truncated_*`, `dashed_rounded_rect`, ...).
  - `src/theme.rs`: palette from the original CSS tokens (primary `#2383e2`, success
    `#16a34a`, danger `#ef4444`, dark/light variants) and embedded Inter weights 100..800
    (`assets/Inter-*.ttf`, SIL OFL + `Inter-LICENSE.txt`) as per-weight font families, with
    `seguisym.ttf`/`consola.ttf` from Windows when present and egui defaults as fallback;
    system theme initial preference.
  - `src/icon.rs`: RGBA 256x256 app icon generated procedurally (orange rounded square + white
    rotate arcs/arrowheads, 4x4 supersampling) and vector painters (`Icon::Settings`,
    `HelpCircle`, `Files`, `Sliders`, `Search`, `X`, `Check`, `ArrowRight`, `Upload`, `Folder`,
    `Pause`, `Play`, `Sun`, `Moon`, category/file icons, `paint_logo`).
  - `src/catalog.rs`: `Catalog` from the `convert-cli` registry (9 handlers, 60 choices → 42
    unique input / 29 unique target formats deduped by identifier, unioned categories),
    embedded `assets/popularity.json` (from original `src/ui/popularity.json`),
    `explorer_rows` ranking + category/search filters, `detect_file`/`auto_select`,
    `FormatMatch` ranking; 9 unit tests.
  - `src/job.rs`: headless pipeline (`JobOptions`, `OutputFile`, `FileOutcome`, `WorkerMsg`,
    `format_size`, `numbered_name`, `free_output_path`, `convert_one`) over
    `Engine::convert`; writes outputs next to input or to `output_dir`, auto-renames without
    overwrite, returns route/warnings/error; 5 unit tests.
  - `assets/`: `popularity.json`, `Inter-{Thin,ExtraLight,Light,Regular,Medium,SemiBold,Bold,ExtraBold}.ttf`,
    `Inter-LICENSE.txt`.
- Supporting files:
  - `scripts/gen-data.mjs` generates `formats_table.rs`, `normalize_mime.rs`,
    `mime_table.rs` from the TS source / npm `mime` data.
  - `convert-core/tests/fixtures/`: `detect-oracle.json`, `lzh-oracle.json`,
    `traversion-oracle.json`, `extra-oracle.json`, `handlers-oracle.json` (319 cases),
    `text-encoding-oracle.json` (293 cases), `curani-exe-oracle.json` (116 cases),
    `bson-oracle.json` (210 cases: 128 ok / 82 expected errors, ADR-014),
    `toon-oracle.json` (605 cases: 436 ok / 169 expected errors, ADR-015). All generated from
    the TS oracles and treated as read-only evidence.

## Verification (fresh on 2026-12-20, after the ADR-017 GUI redesign)

```
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
Set-Location C:\Users\Mysticcc\convert
cargo fmt --all
cargo test --workspace --no-fail-fast
```

Result: exit code 0:

- `convert-cli/tests/cli_test.rs`: 12 passed
- `convert-core/tests/core_test.rs`: 34 passed
- `convert-core/tests/handlers_test.rs`: 4 passed (319 oracle cases)
- `convert-core/tests/lzh_test.rs`: 8 passed
- `convert-core/tests/text_encoding_test.rs`: 1 passed (293 oracle cases)
- `convert-core/tests/curani_exe_test.rs`: 1 passed (116 oracle cases)
- `convert-core/tests/bson_test.rs`: 2 passed (210 oracle cases + malformed JSON)
- `convert-core/tests/toon_test.rs`: 3 passed (605 oracle cases + malformed JSON + MIME errors)
- `convert-core/tests/traversion_graph_test.rs`: 11 passed
- `convert-gui` unit tests: 15 passed (9 `src/catalog.rs` + 5 `src/job.rs` + 1 `src/icon.rs`)

Total 91 tests. `settings-rs` keeps its earlier 503/503 napi gate
(`audit.jsonl`); it is a separate excluded crate and not part of `cargo test --workspace`.

Release (2026-12-16, after ADR-015): `cargo build --release -p convert-cli` exit 0 ->
`target/release/convert-rs.exe` 2,297,856 bytes, SHA-256
`58EA3D2BA57B3F8095DAD0E724FD53205A2F6BB89597FAFD43B216D8E96FDEDB`, copied byte-identically
to `C:\Users\Mysticcc\.local\bin\convert-rs.exe` (on user PATH). `Get-Command convert-rs`
resolves to `.local\bin\convert-rs.exe`; `convert-rs --version` prints `convert-rs 0.1.0`.
Release smoke on the installed exe (ADR-015): `{"name":"Ada","age":30,"tags":["x","y"]}` ->
TOON `name: Ada\nage: 30\ntags[2]: x,y` -> JSON `{"name":"Ada","age":30,"tags":["x","y"]}`
(matching bytes); duplicate-key TOON input exits 1 with `Line 2: Duplicate sibling key "a"`;
malformed JSON exits 1 with `Unexpected token in JSON`; `list handlers` shows 9 handlers incl.
`toon` (`2 formats`, ready). Earlier smoke re-run on the installed exe: BSON round trip
(`{"a":1,"arr":[true,"x",null],"neg":-0}` -> 51-byte BSON -> JSON with `"neg":0`), `txt -> rs`
(48 bytes, `fn main() { println!("{}", "hello \"world\""); }`), `cur -> ani` (122 bytes),
`ani -> ico` via `ani -> cur -> ico` after dead-end fallback (44-byte ICO, magic
`00-00-01-00`), `search cur -> ico` (2 paths: direct cost 1.7209473750504807 and
`cur -> ani -> ico` 3.4418947501009614). Desktop shortcut `convert.lnk` was later repurposed
for the GUI (ADR-016).

Release GUI evidence (2026-12-20, ADR-017 redesign): `cargo build --release -p convert-gui`
exit 0 -> `target/release/convert-gui.exe` 12,026,368 bytes, SHA-256
`36DF478D0FAFF96590025A4AEE0233A8691B0B6FFBC41018EFD99A2B44C74881`, copied byte-identically
to `C:\Users\Mysticcc\.local\bin\convert-gui.exe`; `convert-gui.ico` (16..256 px) unchanged at
`C:\Users\Mysticcc\.local\bin\convert-gui.ico`; desktop shortcut `C:\Users\Mysticcc\Desktop\convert.lnk`:
target `C:\Users\Mysticcc\.local\bin\convert-gui.exe`, workdir `C:\Users\Mysticcc`, icon
`convert-gui.ico,0`. Verified with real mouse/keyboard steps (`gui-steps.ps1`): release exe
launched with `sample.toon` showed the original-style pick page, clicking the `.JSON` card and
`Convert` produced the done screen ("Converted 1 file!", "TOON → JSON via toon → json", green
striped bar, logs, "Save 1 file") and wrote `sample (1).json` (40 B,
`{"name":"Ada","age":30,"tags":["x","y"]}`); debug-build checks covered upload page, settings
panel, app settings popup + light theme, help popup, invalid-selection popup, search filters
(`json` -> 2 formats, `wav` -> 1), direction To, error run with `broken.toon` ("Conversion
failed", red stripes, "Try again"); installed `.local\bin\convert-gui.exe` smoke screenshot
`installed-upload.png`. Screenshots in `%LOCALAPPDATA%\Temp\opencode\` (`upload2.png`,
`pick2.png`, `panel.png`, `popup-help.png`, `popup-settings.png`, `popup-invalid.png`,
`search-json.png`, `s2-wav.png`, `dir-to.png`, `light-upload.png`, `run-error2.png`,
`rel-pick.png`, `rel-run.png`, `step-selected.png`, `installed-upload.png`). `convert-rs.exe`
untouched (2,297,856 bytes, SHA-256 `58EA3D2B...E96FDEDB`).

Earlier ADR-016 release GUI evidence (2026-12-17, superseded UI): release exe 9,346,560 bytes,
SHA-256 `F8CDE25A587B7208B477492EA40C82CC83DC438B8D46349F2C95C2E24762796E`, installed at the
same `.local\bin` path; window "Convert" 1020x880, simplified single-page form (file list,
target combo, overwrite checkbox, results card with "Abrir").

## Decisions (ADR-001..022 in `DECISIONS.md`)

- ADR-022 (2026-12-23): vendored modified MIT `oxideav-wma` 0.0.6 at `vendor/oxideav-wma`
  (with upstream attribution/licence files) and bit-exact WMA/WAV fast paths; local commit
  `39714e1`. WMA encode 0.2118 s vs ffmpeg 0.2436 s (1.15x faster), decode 0.0839 s vs
  0.0739 s (near parity), overall ff/rs geomean 1.549 (from 1.84); details above and in
  `DECISIONS.md`. Existing public releases unchanged.
- ADR-021 (2026-12-22): native pure-Rust `audio` handler (M4A, M4B input-only, MP3, WAV,
  FLAC, OGG, WMA) with shared `audioBitrate`/`sampleRate`/`channels` options; codecs,
  processing, WMA v1 gain workaround, AAC stereo-only decode limitation and test counts
  detailed in the "Native audio handler" section above and in `DECISIONS.md`. Merged via
  PR #6 (`69fe404`) and shipped in `v0.3.0` (release `493789886`, empty body).
- ADR-001/002: Cargo workspace at the repository root with `convert-core`; Preact UI, worker glue and
  `Converter.ts` out of scope until core complete. No Electron.
- ADR-018 (2026-12-21): repository is a Rust-only port. Upstream web app source, assets, build
  tooling and workflows were removed from `master`; the Cargo workspace moved from `rust/` to the
  repository root; `README.md` and `LICENSE` stay at the root. No Rust source or test referenced
  files outside the old `rust/` tree.
- ADR-019 (2026-12-21): release publishing aligned with the reference Rust repos: SemVer tag
  `vX.Y.Z` and clean release title, body kept empty per the user's public-release rule (`v0.1.0`
  stays empty; for `v0.2.0` the user asked to publish the changelog in the release body, so it
  lists the added features without hashes or internal details; `v0.3.0` is empty again).
  Versioned portable bundle + stable alias, Rust-only sources archive from the tag, and
  `SHA256SUMS.txt`. Release `490534926` renamed in place from `rust-port-v0.1.0` to `v0.1.0`;
  `scripts/package-release.ps1` reproduces the asset set.
- ADR-003..004: exact TS semantics for core, sync `FormatHandler` + sync `search_path` iterator,
  `detect_formats` empty-on-no-match deviation.
- ADR-005: sync core API (`SearchPathOptions::is_cancelled` polled every 1000 iterations).
- ADR-006: LZH malformed negative sizes return errors (intentional deviation).
- ADR-007: oracle fixtures regenerated from clean UTF-8 TS (arrow / multiplication-sign
  characters match byte-for-byte).
- ADR-008: JS `TypeError`/`RangeError`/`SyntaxError` variants in `ConvertError`.
- ADR-009: `serde_json` `float_roundtrip` + `preserve_order`.
- ADR-010: `Vec<u16>` text for `textEncoding`; `encoding_rs` for WHATWG UTF-8.
- ADR-011: wave-2 pure handler batch.
- ADR-012: `curani` + `exeToBat` batch (116 oracle cases, bounds-safe typed-array semantics) and
  a note that gzip byte parity between Node `CompressionStream` and `flate2`/`zlib-rs` is
  unresolved (1000-zero-byte input: 29 vs 30 bytes), so `flate2` is not a dependency.
- ADR-013: `convert-cli` native executable (`convert-rs.exe`): CLI commands/`--json`/exit codes,
  resolution tiers (loose substring limited to MIME media type), engine with dead-end retry,
  strict/relaxed settings and `target_accepts_settings` pre-check, output overwrite checks,
  10 CLI tests (69 total), release build installed to `.local\bin\convert-rs.exe` + desktop
  shortcut `convert.lnk` (cmd.exe /k help). Renamed from `convert` after `Get-Command convert`
  resolved to Windows' built-in `C:\Windows\System32\convert.exe`. Electron fully removed.
- ADR-014: `bson` handler (`BsonHandler`) + pure-Rust port of npm `bson@7.3.3` defaults
  (custom JS-like JSON parse, serializer, iterative deserializer, Decimal128/Date/DBRef/UUID,
  `$convertArrayRoot` wrapper); `ConvertError::Bson` (`BSONError`); shared JS JSON helpers
  moved to `crate::js_json` and reused by `minecraft_lang`. Oracle: 210 cases (128 ok / 82
  expected errors). CLI registry now 8 handlers / 58 choices, 11 CLI tests, 72 total.
  Documented deviations: malformed-JSON `SyntaxError` wording differs from V8; invalid
  regex pattern/flags that would throw `SyntaxError` in `new RegExp` are not validated.
  Release rebuilt (2,120,192 bytes, SHA-256 `B76B7060...F505617D`) and installed.
- ADR-015: `toon` handler (`ToonHandler`) + pure-Rust port of `@toon-format/toon@4.4.0` defaults
  (strict, indentSize 2, comma delimiter; `value`/`json`/`encode`/`decode_scan`/`decode_parse`/
  `decode`/`mod`); `ConvertError::ToonDecodeError` (`ToonDecodeError`, `Line N: ` prefix).
  Oracle `toon-oracle.json`: 605 cases (436 ok / 169 expected errors: 26 TypeError, 143
  ToonDecodeError); malformed JSON covered by Rust unit test (generic `SyntaxError` wording
  deviation). CLI registry now 9 handlers / 60 choices, 12 CLI tests, 76 total. Release rebuilt
  (2,297,856 bytes, SHA-256 `58EA3D2B...E96FDEDB`) and installed.
- ADR-016: native desktop GUI `convert-gui` (egui/eframe 0.38 glow + rfd 0.18, no Electron/Node/
  browser): first version, window "Convert" 1020x880, simplified single-page form (drag & drop,
  29 target names, output folder, overwrite toggle, results list with route/size/"renombrado"/
  "Abrir"); its UI was redesigned by ADR-017 (window title/size, pages and visual language now
  mirror the original "Convert to it!" web UI).
- ADR-017: GUI mirroring the original "Convert to it!" UI: `app/paint.rs` manual painting +
  `Hit { rect, action, tooltip }` hit-testing, real egui `TextEdit`s placed after painting,
  upload/pick/run screens, From→To pills, debounced search + type-to-search + keyboard grid
  navigation, 14 category chips, responsive card grid, 320px settings panel (output folder,
  Rename/Overwrite, format section), Invalid/Help/Settings popups (settings card 704x576),
  full-page drop overlay, footer, light/dark themes, striped progress + logs + pause/discard/
  save/try-again, Inter 100..800 embedded fonts. `catalog.rs` ports the explorer ranking with
  embedded `popularity.json` (42 input / 29 target formats deduped from the 9 handlers).
  Fixed `Weight::index()` font-family mapping and centered wrapped-text halign. 14 GUI unit
  tests (9 catalog + 5 job), 90 workspace tests; release exe 12,026,368 bytes SHA-256
  `36DF478D...C74881`; verified via real-click screenshot runs (`gui-steps.ps1`).

## Handler inventory / gap (as of 2026-12-17)

Temp scan: `%TEMP%\handler-inventory.txt` (~98 entries under `src/handlers/`).

- Ported as `FormatHandler` (9): `bson`, `curani`, `exeToBat`, `htmlEmbed`, `minecraftLang`,
  `textEncoding`, `textToSource`, `toon`, `wavebreak`. Plus `lzh` decoder/encoder core (no
  wrapper).
- Pure-ish but not ported / needs a Rust crate parity decision:
  - `config` (needs `confbox`: JSON5/JSONC/YAML/TOML/INI parse/stringify parity)
  - `chessjs` (needs chess.js rules)
  - `vectorDrawable` (xmldom/XML serialization, ~700 lines)
  - `css` (less/sass compilation), `json` (yaml/papaparse/parseXML)
  - gzip-based: `gzip`, `svgz`, `nbt`, `infiniteCraft`, etc. (blocked on gzip parity policy;
    `CompressionStream` output differs from flate2/zlib-rs on some inputs)
- ZIP-wrapper dependent (need `common/zip.ts` JSZip byte parity, unresolved):
  `lzh.ts`, `har`, `tar`, `jszip`, `wad`, `brarchive`, `kra`, `krz`, ...
- Need missing generated `built/` artifacts (repo has only `prebuilt/*.tar.gz`, no `built/`):
  `rpgmvp`, `batToExe`, `htmlToExe`, `shToElf`, `terraniaWld`, `gopherJs` (also Worker-based),
  7z/libopenmpt/clang/ffmpeg descriptors, `turbowarp-packager`.
- Browser/DOM/canvas/WASM/npm-bound (deferred): `aperturePicture`, `aseprite`, `azw3`, `bbmodel`,
  `bruh`, `bsor`, image/audio/video converters using three/pdfjs/mupdf/typst/mediabunny/
  ImageMagick/FFmpeg wasm, `infiniteCraft` (uses gzip + randomness), etc.
- `gopherJs.ts` uses a browser `Worker` (not pure).
- `common/{gzip,zip,wav}.ts` are not implemented in Rust (`wav` -> wavefile package output
  parity; current `wavebreak` writes WAV manually and matches its oracle).

## Where things are / how to reproduce oracle data

- Temp TS oracle: `%LOCALAPPDATA%\Temp\opencode\ts-oracle\` with restored TS copies (`src/`)
  and scripts: `handlers-oracle.mjs`, `text-encoding-oracle.mjs`, `curani-exe-oracle.mjs`,
  `bson-oracle.mjs`, `toon-oracle.mjs`, `traversion-oracle.mjs`, `extra-oracle.mjs`,
  `lzh-oracle.mjs`, `detect-oracle.mjs`, `oracle.mjs`.
- Node 26.13.1. No `node_modules` at the repo root; the temp oracle dir has its own.
- To regenerate a handler oracle: copy the handler TS file into
  `<oracle>/src/handlers/<name>.ts`, patch `.js` import specifiers to `.ts` where needed, run
  the generator script from inside the oracle directory (ESM relative imports require it).
- Windows PowerShell 5.1: no `&&`; use `;`. Console mojibake is cosmetic; check JSON fixtures
  read as UTF-8 with Node when in doubt.

## Next steps (priority order)

1. ~~Build `convert-cli`~~ done (ADR-013): commands `convert`, `search`, `detect`,
   `list formats`, `list handlers`, `help`, `version`; engine mirrors `Converter.ts` /
   `main.ts`; 12 CLI integration tests. After any rebuild, refresh the installed copy:
   `Copy-Item C:\Users\Mysticcc\convert\target\release\convert-rs.exe $env:USERPROFILE\.local\bin\convert-rs.exe -Force`
   (never install as `convert.exe`).
   ~~Native GUI~~ done (ADR-016, redesigned per ADR-017 to mirror the original "Convert to it!"
   UI): `cargo build --release -p convert-gui` then kill running `convert-gui`, copy
   `target\release\convert-gui.exe` to `.local\bin\convert-gui.exe` (desktop `convert.lnk`
   points there). Use the detached runner for long release builds; poll its log.
2. Continue pure handler ports where feasible (evaluate `config`/`vectorDrawable`/`chessjs`);
   skip gzip/zip-dependent ones until parity policy decided. `toon` done (ADR-015).
3. Optional: malformed-JSON fixture cases for `minecraftLang`; `cargo fmt` / `cargo clippy`.
4. Wasm/napi consumption: `wasm32-unknown-unknown` target and `wasm-bindgen-cli` were not
   installed as of 2026-12-16; wasm build unverified.
5. Open gzip/zip parity question (ADR-012 note): Node `CompressionStream` vs `flate2`/zlib-rs
   produce different byte lengths on some inputs; JSZip byte parity also unresolved.

## Gotchas encountered

- Cargo is at `%USERPROFILE%\.cargo\bin`, not on default PATH in the shell.
- Shell is Windows PowerShell 5.1: no `&&`; use `;` and check `$LASTEXITCODE`. Add
  `--no-fail-fast` to cargo test to run all test binaries even if one fails. Capture cargo
  output via `cmd /c "cargo ... 2>&1" | Out-File -Encoding utf8 <log>`.
- `serde_json::Value` + `preserve_order` and `IndexMap` preserve insertion order; custom
  handler edges can carry a different handler-local `FileFormat` than the node's first-seen
  format (compare mime/format, not struct equality).
- In `FormatBuilder`, finish chains with `.from_to(bool, bool)` / `.from()` / `.to()` /
  `.nowhere()`; there is no zero-arg `from_to` (JS `.fromTo()` == `.from_to(true, true)`).
- `traversion_graph::search_path` returns a lazy iterator borrowing the graph mutably;
  `add_dead_end_path` needs `&mut graph`, so drop the iterator before registering a dead end.
- `convert-cli` target resolution only keeps the best matching tier; ties keep registry order.
  Tier 5 (loose substring) skips MIME parameters after `;`, otherwise `--to rs` matched every
  `text/plain; charset=...` format through `charset` (found when `--handler textEncoding`
  loosened `rs` to `UTF-8 without BOM`).
- Debug builds of strict-settings search through the 11-format `textEncoding` charset clique
  are extremely slow without `Engine::target_accepts_settings`; do not remove the pre-check.
- `cargo test` spawns the CLI binary in temp dirs; `run_json` output paths are relative to the
  child cwd (`.\foo` / `out\clip.ico`), tests normalize backslashes.
- Windows ships `C:\Windows\System32\convert.exe` (FAT -> NTFS); `Get-Command convert` resolves
  to it, not to `.local\bin`. The Rust binary is therefore `convert-rs` (Cargo `[[bin]] name =
  "convert-rs"`), and its tests use `env!("CARGO_BIN_EXE_convert-rs")`. The `convert`
  subcommand name (`convert-rs convert file --to rs`) is unchanged.
- BSON handler branches on `inputFormat.mime` (`application/json` / `application/bson`) and
  validates `outputFormat.mime`; unsupported-format errors report `outputFormat.internal` /
  `inputFormat.internal` like the TS switch. Root JSON arrays are wrapped as
  `{"$convertArrayRoot": [...]}` on JSON -> BSON and unwrapped on BSON -> JSON. BSON numbers
  serialize as int32 when they are safe integers in i32 range and not `-0`, else double.
- The TOON handler uses `@toon-format/toon` v4.4.0 defaults (strict, indentSize 2, comma
  delimiter). Decoded TOON numbers use JS `parseFloat` semantics (`-0` -> `0`); non-finite
  numbers encode as `null`; duplicate sibling keys throw `ToonDecodeError` with `Line N: `
  prefix. `toon-oracle.json` excludes malformed JSON cases (V8 wording is engine-specific), so
  Rust generic `SyntaxError` wording is covered by `malformed_json_is_reported_as_syntax_error`.
  CLI `json -> toon` detection reports `from.handler = "bson"` (first alphabetic handler offering
  `json`) and `to.handler = "toon"` with path `bson:json -> toon:toon`, while the executed step
  is the `toon` handler.
- The BSON oracle generator `bson-oracle.mjs` lives in `ts-oracle/` (needs its local `bson`
  npm package); regenerate with `node bson-oracle.mjs` from that directory and copy
  `bson-oracle.json` into `tests/fixtures/`. Malformed JSON errors in Rust use a custom parser,
  so `SyntaxError` messages are generic and differ from V8's wording.
- GUI/egui 0.38 (ADR-017): all chrome is manually painted via `egui::Painter` in
  `convert-gui/src/app/paint.rs`; only the search and output-folder inputs are real egui
  `TextEdit`s (`SEARCH_EDIT_ID`, `OUTPUT_EDIT_ID`) placed *after* the base painting with
  `ui.put(rect, TextEdit)` so their text/caret sit above painted widgets. Clickable regions go
  through `push_hit(clip, rect, action, tooltip)` in paint order; the topmost hit under the
  pointer runs on click; popups push a full-screen `PopupDismiss` backdrop and a card `Noop`
  hit so clicks inside the card are swallowed and outside clicks dismiss. `Hit` rects must be
  clipped to that widget's clip rect (rows scrolled under the header/bar otherwise steal
  clicks). Mouse wheel is manual over `scroll_regions`.
- Fonts: `Weight::index()` must be `(self as usize / 100).saturating_sub(1)` (NOT
  `trailing_zeros()`, which mapped weights to wrong Inter families). For centered wrapped text,
  `wrap_centered` sets `job.halign = Align::Center`; egui centers glyphs around the passed galley
  origin, so callers pass `center.x` (subtracting `width/2` double-offsets text left).
- Headless/agent session: debug GUI builds attach a console and often start minimized; release
  builds use `windows_subsystem = "windows"`. `%LOCALAPPDATA%\Temp\opencode\gui-steps.ps1`
  (`-Exe`, `-Files`, `-Steps "click:x,y; wait:s; type:text; shot:path; ..."`) finds window
  `ConvertRS` via `EnumWindows`, restores/moves it (do NOT include `0x0002` in
  `SetWindowPos` flags), clicks client coords via `ClientToScreen` + `mouse_event`, and saves
  PNGs. Screenshots include the 31px title bar + 8px borders; client area is 1280x900. Useful
  client coords (1280x900): From pill (533,104), To pill (750,104), search (400,165), first
  card center (120,322), Back (1130,848), Convert (1223,850), header sliders button (1241,28),
  gear (1194,28); upload page settings/help/formats icon buttons (594/641/689, 594); settings
  popup dark-mode row (500,290), Done (640,696); run screen discard X around (428,655), Save
  button center around (666,655). A transient system dialog ("dotnet.exe - Advertencia del
  sistema / Unknown Hard Error") sometimes overlays screenshots and can make the first click
  miss; rerun. `gui-test.ps1` is the older single-shot helper (patched for the new title).
- GUI checks that need multi-file arguments: call from PowerShell with
  `powershell -Command "& '...gui-steps.ps1' -Files @('a','b') -Steps ..."` (passing an array
  through `-File`/`-Files` binds only the first item).
- `convert-gui` release exe/ico are installed to `C:\Users\Mysticcc\.local\bin` (not the repo);
  the Desktop shortcut `convert.lnk` targets `convert-gui.exe` with icon `convert-gui.ico,0`.
  The old `convert.lnk` (cmd.exe /k --help) was deleted at the user's request. Do not install
  any binary as `convert.exe` (Windows System32 shadowing).
- `convert-gui` assets: `popularity.json` is a copy of original `src/ui/popularity.json`; Inter
  weights are in `convert-gui/assets/Inter-*.ttf` (SIL OFL, `Inter-LICENSE.txt`). Catalog
  deduplicates by `format_identifier` so only the 9 compiled handlers' formats appear (42 input
  / 29 target). `toon_file_detects_toon_and_auto_selects` expects `FormatMatch::Extension`
  (`.toon` not in bundled MIME table; auto-select still picks it as the unique match).
