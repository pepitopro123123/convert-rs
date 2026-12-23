# MAP - p2r3/convert -> Rust

Goal: Rust reimplementation of `https://github.com/p2r3/convert` (cloned at
`C:\Users\Mysticcc\convert`), starting from the portable conversion core and growing through
handlers. See `DECISIONS.md` for ADRs, `GLOSSARY.md` for names and `HANDOFF.md` for the
current handoff.

## Workspace layout

- `settings-rs/` - rust-anything napi unit for `src/Settings.ts` (`isShared`, `qualifyKey`).
- `convert-core/` - hand-ported Rust core library. Wave 1 (browser-free core) is complete;
  wave 2 has ten pure handler modules ported (LZH, textToSource, htmlEmbed, minecraftLang,
  wavebreak, textEncoding + xtencode, curani, exeToBat, bson, toon) plus two native handlers
  (`pngWebp`, `audio`).
- `benchmarks/` - handler benchmark harness (`run_benchmarks.ts`, `README.md`) and README
  chart renderer (`render_chart.py` → `docs/assets/benchmarks-{light,dark}.png`): compares the
  Rust handlers in-process (`convert-core/examples/bench_handler.rs`) with the upstream
  TypeScript handlers under Bun, verifies outputs by SHA-256, and stores recorded runs under
  `benchmarks/results/` (`2026-12-21-windows-x64.json`: ConvertRS faster in 11/11
  scenarios, 11/11 outputs byte-identical).
- `convert-cli/` - native CLI (`convert-rs.exe`): registry of the 11 compiled handlers, format
  name resolution/detection, conversion engine (search, dead-end retry, per-step execution,
  strict/relaxed settings), `--json` output. Installed copy at
  `C:\Users\Mysticcc\.local\bin\convert-rs.exe`. Named `convert-rs` because Windows'
  `C:\Windows\System32\convert.exe` shadows `convert` on PATH.
- `convert-gui/` - native desktop GUI mirroring the original "Convert to it!" UI
  (`convert-gui.exe`, egui/eframe 0.38 + rfd 0.18, no Electron/Node/browser): manually painted
  upload page, explorer (From→To pills, search, category chips, ranked card grid, action bar),
  320px settings panel, run screen (striped progress, logs, pause/discard/save), Invalid/Help/
  Settings popups, full-page drop overlay, footer, light/dark themes, embedded Inter fonts.
  Installed at `C:\Users\Mysticcc\.local\bin\convert-gui.exe` (+ `convert-gui.ico`); desktop
  shortcut `C:\Users\Mysticcc\Desktop\convert.lnk` opens it.
- `scripts/gen-data.mjs` - extracts `formats_table.rs`, `mime_table.rs` and
  `normalize_mime.rs` from the TypeScript sources / npm data.
- `convert-core/tests/fixtures/` - golden fixtures generated from the TypeScript oracles
  (`detect-oracle.json`, `lzh-oracle.json`, `traversion-oracle.json`, `extra-oracle.json`,
  `handlers-oracle.json`, `text-encoding-oracle.json`, `curani-exe-oracle.json`,
  `bson-oracle.json`, `toon-oracle.json`).

## Units

| Unit | Crate / module | State | Cases / tests | Notes |
| --- | --- | --- | --- | --- |
| `src/Settings.ts` (napi unit) | `settings-rs` (napi, 2 exports) | done (gate passed 2026-12-16, 503/503) | 503 recorded cases | `isShared`, `qualifyKey` stay proven against TS; the rest of Settings is ported in `convert-core::settings` |
| `src/errors.ts` | `convert-core::errors` | done (wave 1) | `core_test.rs` | `ConvertError` kinds, names, messages, display and damaged-archive predicate |
| `src/FormatHandler.ts` | `convert-core::format_handler` | done (wave 1) | `core_test.rs` | `FileFormat`, `FormatBuilder`, `FileData`, `HandlerDefinition`, `ConvertPathNode`, sync `FormatHandler` trait |
| `src/Formats.ts` | `convert-core::formats` | done (wave 1) | `core_test.rs` | `Category`, `FormatCategory`, `FormatDefinition`, 233 shared formats + `special_formats::any()` |
| `src/normalizeMimeType.ts` | `convert-core::normalize_mime` | done (wave 1) | `core_test.rs` | 47 alias mappings generated into Rust |
| `src/common/index.ts`, `src/common/path.ts` | `convert-core::common`, `convert-core::common::path` | done (wave 1) | `core_test.rs` | extension/text/record helpers and virtual archive path helpers |
| `src/PriorityQueue.ts` | `convert-core::priority_queue` | done (wave 1) | `core_test.rs` | exact sift behavior including ties and NaN comparator results |
| `src/detectFormat.ts` | `convert-core::detect_format` | done (wave 1) | `core_test.rs` + `detect-oracle.json` | port of `mime@4.1.2` `getType` over the package's own 1240-entry extension -> MIME table; normalization aliases; match ordering |
| `src/Settings.ts` (full) | `convert-core::settings` | done (wave 1) | `core_test.rs` | shared settings table, option specs/validation (using `regress`), sanitize/qualify, path support, distribute |
| `src/TraversionGraph.ts` | `convert-core::traversion_graph` | done (wave 1) | `traversion_graph_test.rs` + `traversion-oracle.json`, `extra-oracle.json` | graph init, edge costs, Dijkstra format costs, A* `search_path` iterator, events, cancellation, dead ends, required settings, category change/adaptive APIs |
| `src/handlers/lzh/` | `convert-core::handlers::lzh` | done (wave 2) | `lzh_test.rs` + `lzh-oracle.json` | `LZHDecoder` (`-lh0-`, `-lh1-`, `-lh4-`..`-lh7-`, `-lhd-`), `LZHEncoder` (level 0 stored), CRC-16/ARC, byte-identical encoder output |
| `src/handlers/textToSource.ts` | `convert-core::handlers::text_to_source` | done (wave 2) | `handlers_test.rs` (55 cases) | `TextToSourceHandler` / `textToSource` |
| `src/handlers/htmlEmbed.ts` | `convert-core::handlers::html_embed` | done (wave 2) | `handlers_test.rs` (12 cases) | `HtmlEmbedHandler` / `htmlEmbed` |
| `src/handlers/minecraftLang.ts` | `convert-core::handlers::minecraft_lang` | done (wave 2) | `handlers_test.rs` (23 cases) | `MinecraftLangHandler` / `minecraftLang`, JS property order + JS number serialization |
| `src/handlers/wavebreak.ts` | `convert-core::handlers::wavebreak` | done (wave 2) | `handlers_test.rs` (229 cases) | `WavebreakHandler` / `wavebreak`, 19 formats, endian reversal, sign-bit XOR, `RangeError` on invalid width |
| `src/handlers/textEncoding.ts`, `xtencode/**` | `convert-core::handlers::text_encoding` | done (wave 2) | `text_encoding_test.rs` (293 cases) + `text-encoding-oracle.json` | `TextEncodingHandler` (11 formats, BOM cascade, BOM strip/add rules); `extra_utf`: UTF-1, UTF-7, UTF-8-Mod, UTF-EBCDIC; `encoding_rs` for WHATWG UTF-8; `Vec<u16>` strings for lone-surrogate fidelity |
| `src/handlers/curani.ts` | `convert-core::handlers::curani` | done (wave 2) | `curani_exe_test.rs` (93 cases) + `curani-exe-oracle.json` | `CurAniHandler` / `curani`; RIFF ACON walker, `buildSingleFrameAni`, header byte edits, bounds-safe JS typed-array writes/reads, exact TypeError/Error messages |
| `src/handlers/exeToBat.ts` | `convert-core::handlers::exe_to_bat` | done (wave 2) | `curani_exe_test.rs` (23 cases) + `curani-exe-oracle.json` | `ExeToBatHandler` / `exeToBat`; base64 payload, certutil batch template, MIME checks, `stripExt` naming |
| `src/handlers/bson.ts` | `convert-core::handlers::bson` | done (ADR-014) | `bson_test.rs` (210 cases) + `bson-oracle.json` | `BsonHandler` / `bson`; pure-Rust port of npm `bson@7.3.3` defaults: JSON-like parse + serializer, iterative deserializer, Decimal128/Date/DBRef/UUID semantics, `$convertArrayRoot` wrapper; deviations: malformed-JSON `SyntaxError` wording, no `RegExp` validation |
| `src/handlers/toon.ts` | `convert-core::handlers::toon` | done (ADR-015) | `toon_test.rs` (605 cases) + `toon-oracle.json` | `ToonHandler` / `toon`; pure-Rust port of `@toon-format/toon@4.4.0` default codec (strict, indentSize 2, comma): UTF-16 `JsString`/`Val`, JS-like JSON parse, encoder, event-builder decoder; exact `ToonDecodeError` line-prefixed messages; deviations: malformed-JSON `SyntaxError` wording |
| native audio (no upstream TS) | `convert-core::handlers::audio` | done (ADR-021) | `audio_test.rs` (18) + `tests/fixtures/audio/` | `AudioHandler` / `audio`; formats `m4a`, `m4b` (input only), `mp3`, `wav`, `flac`, `ogg`, `wma`; Symphonia 0.6.1 decoders + own ASF glue around `oxideav-wma` 0.0.6; encoders WAV (own canonical RIFF), `rusty_flac` 0.6.0, `rusty_mp3` 1.7.1, `rusty_vorbis` 0.6.0 + `ogg` 0.9.2, `rusty_aac` 2.3.1 + `shiguredo_mp4` 2026.5.0, `oxideav-wma` `WmaEncoder`; options `audioBitrate` (8..=512 kbps, default 128), `sampleRate`, `channels`; channel mix + Hann-windowed sinc resampler; WMA v1 post-scale workaround; AAC decode stereo-only |
| `pngWebp` (native) | `convert-core::handlers::png_webp` | done | `png_webp_test.rs` (7) + CLI `png_to_webp_honours_quality` | Native PNG -> lossy WebP via `png` 0.18 + `webp` 0.3.1/libwebp; shared `quality` option (default 80); opaque pixels drop alpha; `FormatHandler::do_convert_with_options` carries sanitized step options |
| `src/common/canvas.ts`, `dom.ts`, `gzip.ts`, `wav.ts`, `zip.ts` | - | open | - | browser/npm helpers; decide per helper (gzip -> flate2? zip -> zip? wav pure?, dom/canvas browser-only or TS side) |
| `src/handlers/{css,config,...}.ts` | - | candidates (wave 2) | - | `css.ts` needs less/sass, `config.ts` needs confbox, `lzh.ts` wrapper/har.ts need `common/zip.ts` (JSZip), `gzip.ts`/`svgz.ts`/`nbt.ts` need gzip helper, `json.ts` needs yaml/papaparse/parseXML |
| `src/handlers/` (remaining) | - | deferred | - | inventory in `HANDOFF.md`; browser/WASM/npm-bound or require `common/{gzip,zip,wav}.ts` first |
| `src/Converter.ts` (per-step `doConvert`), `src/main.ts` (search flow) | `convert-cli` (`src/engine.rs`, `src/registry.rs`, `src/resolve.rs`) | done (ADR-013..015, ADR-021) | `convert-cli/tests/cli_test.rs` (13 tests) | `Registry` (11 handlers, 69 raw choices -> 48 unique input / 35 unique output formats), `Engine::{search, convert}`: best-tier name resolution, UI-style loose detection, target handler fallback, strict/relaxed settings + `target_accepts_settings` pre-check, dead-end prefix retry (`MAX_PATH_ATTEMPTS = 1024`), handler-local formats, sanitize/dropped-option warnings, folder copy, empty-output checks |
| CLI front end (`convert-rs.exe`) | `convert-cli` (`src/lib.rs`, `src/main.rs`) | done (ADR-013) | `convert-cli/tests/cli_test.rs` | commands `convert`, `search`, `detect`, `list formats`, `list handlers`, `help`, `version`; `--json`, `--debug`, `--simple`, `--strict-settings`, `--overwrite`, `--set`; exit 0/1/2; release exe installed in `.local\bin\convert-rs.exe` (named `-rs` to avoid Windows' system32 `convert.exe`) |
| Native desktop GUI (`convert-gui.exe`) | `convert-gui` (`main.rs`, `app.rs`, `app/paint.rs`, `widgets.rs`, `theme.rs`, `icon.rs`, `catalog.rs`, `job.rs`, `assets/`) | done (ADR-016, redesigned per ADR-017) | `cargo test -p convert-gui` (15 unit tests: 9 `catalog.rs` + 5 `job.rs` + 1 `icon.rs`) + real-click screenshot runs (`gui-steps.ps1`) | egui/eframe 0.38 (glow) + rfd 0.18; window "ConvertRS" 1280x900 (min 780x600); manual painting with `Hit`/`Action` hit-testing and real `TextEdit`s for search/output folder; upload page, pick/explorer page (56px header, From→To pills, 200ms debounced search + type-to-search + keyboard grid navigation, 14 category chips, responsive card grid, bottom action bar with file badges + Back/Next/Convert), 320px settings panel (output folder, Rename/Overwrite, format section), run screen (file badge, title/detail, striped progress metrics card, logs, pause/discard/Save/Try again), Invalid/Help/Settings popups (settings card 704x576), full-page drop overlay, footer; Inter 100..800 embedded, light/dark palettes from original CSS tokens; release exe 12,026,368 B SHA-256 `36DF478D...C74881` installed in `.local\bin\convert-gui.exe` + `convert-gui.ico`; desktop shortcut `convert.lnk` opens it |
| `src/ui/popularity.json`, `FormatRanking.ts`, `FormatExplorer` logic | `convert-gui/src/catalog.rs` | done (ADR-017) | `catalog.rs` 9 tests | 48 unique input / 35 unique target formats deduped by identifier from the 11 compiled handlers (69 choices); embedded `assets/popularity.json`; `explorer_rows` rank formula, match-rank ordering, category/search filters, `detect_file`/`auto_select` |
| `src/ui/**`, `src/worker.ts`, build tooling (`scripts/build/**`, `buildCache.js`, `recipe/**`) | - | out of scope (ADR-001) | - | Preact UI / worker glue / build tooling are not ported; the native GUI mirrors the web UI's screens and behavior instead (ADR-016/ADR-017) |

## Test evidence (2026-12-20)

`cargo test --workspace --no-fail-fast` passes with no warnings, exit 0:

- `tests/core_test.rs`: 34 tests (formats, format handler, normalize MIME, settings, format
  detection incl. `detect-oracle.json`, priority queue, common helpers, virtual paths, errors).
- `tests/handlers_test.rs`: 4 tests over `handlers-oracle.json` (319 cases: textToSource 55,
  htmlEmbed 12, minecraftLang 23, wavebreak 229).
- `tests/lzh_test.rs`: 8 tests (oracle golden archive, oracle edge cases, byte-identical encoder,
  round trips, CRC vectors, checksum-ignore, malformed-size deviations).
- `tests/text_encoding_test.rs`: 1 test over `text-encoding-oracle.json` (293 cases: 256 ok /
  37 expected errors; 11x11 format matrix, empty files, BOM cascade, UTF-7 BOM variants,
  repeated UTF-8 BOMs, WHATWG UTF-8 replacement, UTF-16/32 lone surrogates and errors,
  UTF-1/UTF-7/UTF-8-Mod/UTF-EBCDIC boundaries and malformed inputs, multi-file names).
- `tests/curani_exe_test.rs`: 1 test over `curani-exe-oracle.json` (116 cases: 93 curani /
  23 exeToBat, 87 ok / 29 expected errors; 3x3 format matrix, padding lengths, truncated
  buffers, entry counts, ANI chunk walker variants, multi-file, names, MIME mismatches).
- `tests/bson_test.rs`: 2 tests over `bson-oracle.json` (210 cases: 128 ok / 82 expected
  errors; JSON<->BSON scalars, numbers, strings, lone surrogates, duplicate/key ordering,
  ignored NUL keys, BOM/invalid UTF-8, names, multi-file, MIME mismatches, bytes/dates/
  Decimal128/Timestamp/regex/binary/code/symbol/DBPointer/CodeWScope/unknown types/undefined/
  DBRef matrix/`$convertArrayRoot` wrapper/malformed/truncated) plus malformed-JSON error
  class coverage.
- `tests/toon_test.rs`: 3 tests over `toon-oracle.json` (605 cases: 436 ok / 169 expected
  errors — 26 `TypeError`, 143 `ToonDecodeError`; JSON<->TOON scalars, strings/escapes/unicode/
  surrogates, numbers incl. `-0`/overflow, arrays/objects/keyed-tabular/tabular/list, nesting,
  names, multi-file, detect/MIME/internal mismatches, malformed TOON with exact line-numbered
  messages) plus malformed-JSON `SyntaxError` class (13 inputs) and MIME error messages.
- `tests/traversion_graph_test.rs`: 11 tests (all `traversion-oracle.json` scenarios: init,
  categories, strict categories, adaptive costs, paths/costs/debug/events; all
  `extra-oracle.json` graph scenarios: dead ends, required settings, distribution, simple mode,
  cancellation, empty graphs, custom handler cost configs; plus API semantics).
- `convert-cli/tests/cli_test.rs`: 12 tests spawning `CARGO_BIN_EXE_convert-rs` in temp dirs
  (list handlers/formats JSON+text, detect name/MIME, search direct+multistep paths and
  limits/debug, `ani -> ico` dead-end fallback, `txt -> rs` and `txt -> bat` target-handler
  fallback, relaxed vs `--strict-settings`, overwrite protection/nested output dir, detection
  overrides/`--handler`/multi-file, JSON<->BSON round trip + malformed BSON error, JSON<->TOON
  round trip + duplicate-key `ToonDecodeError` + malformed JSON, usage/runtime errors and JSON
  error bodies).
- `convert-gui` unit tests: 15 tests — `src/catalog.rs` 9 (deduplicated counts 42/29, embedded
  popularity parsing, `.toon`/`.json` detection + auto-selection, explorer filtering/show-all,
  To-specific ordering/exclusion, search/category filters, search term normalization) and
  `src/job.rs` 5 (numbered output names, size formatting, TOON->JSON next to input + rename +
  overwrite, custom output dir creation, invalid TOON error with no output written) and
  `src/icon.rs` 1 (orange app icon gradient, white arrows, ConvertRS brand constants).

Total: 91 tests (34 core + 4 handlers + 8 lzh + 1 text_encoding + 1 curani_exe +
2 bson + 3 toon + 11 traversion + 12 CLI + 15 GUI), exit 0. `settings-rs` keeps its recorded
503/503 gate result. `TO_EBCDIC` was checked mechanically against `extraUTF.ts`: 256/256
entries identical.

Test evidence (2026-12-22, branch `feat/audio-m4a`, ADR-021): `cargo test --workspace
--no-fail-fast` green, 117 tests (13 CLI + 18 `audio_test.rs` + 34 core + 4 handlers + 7
pngWebp + 8 lzh + 1 textEncoding + 1 curani/exe + 2 bson + 3 toon + 11 traversion + 15 GUI).
CLI registry now 11 handlers / 69 raw choices -> 48 unique input / 35 unique output formats
(GUI catalog test asserts 48/35/11). `cli_test.rs::convert_errors_usage_and_help` now reads
`CARGO_PKG_VERSION` instead of the stale `0.1.0` literal. Audio tests cover 11 ffmpeg 9.1
fixtures under `convert-core/tests/fixtures/audio/`, every output format roundtrip, option
boundaries, channel mixing, resampling and error messages.

Benchmark harness (2026-12-21, commit `eab343e`): `benchmarks/run_benchmarks.ts` runs 11
scenarios covering all 9 compiled handlers against a `p2r3/convert` checkout at upstream
`1546255` (Rust in-process release example vs upstream TypeScript under Bun 1.5.0; 3 warmups,
15 reps, SHA-256 byte-identical outputs required). Recorded run in
`benchmarks/results/2026-12-21-windows-x64.json` (Windows 11 x64, Ryzen 7 5700X, rustc
1.100.0): 11/11 outputs identical; ConvertRS faster in all 11 scenarios (1.05x `curani`
ICO -> CUR up to 5.66x `textToSource`). Handler-only numbers exclude startup, graph search,
I/O and browser/worker overhead.

Release evidence (2026-12-16, ADR-015): `cargo build --release -p convert-cli` produced
`target/release/convert-rs.exe` (2,297,856 bytes, SHA-256
`58EA3D2BA57B3F8095DAD0E724FD53205A2F6BB89597FAFD43B216D8E96FDEDB`), copied identically to
`C:\Users\Mysticcc\.local\bin\convert-rs.exe`. `Get-Command convert-rs` resolves to that
install path; `convert-rs --version` prints `convert-rs 0.1.0`. Earlier release smoke covers
`txt -> rs`, `cur -> ani`, `ani -> ico` dead-end fallback, `search`, BSON round trip; ADR-015
smoke on the installed exe: `{"name":"Ada","age":30,"tags":["x","y"]}` -> TOON
`name: Ada\nage: 30\ntags[2]: x,y` -> JSON identical, duplicate-key TOON exits 1 with
`Line 2: Duplicate sibling key "a"`, and `list handlers` shows 9 handlers incl. `toon 2 formats
ready`. Desktop shortcut `convert.lnk` verified via WScript.Shell (target/args/workdir/icon).

Release evidence (2026-12-17, ADR-016, simplified UI later superseded by ADR-017):
`cargo build --release -p convert-gui` produced
`target/release/convert-gui.exe` (9,346,560 bytes, SHA-256
`F8CDE25A587B7208B477492EA40C82CC83DC438B8D46349F2C95C2E24762796E`), copied identically to
`C:\Users\Mysticcc\.local\bin\convert-gui.exe`; icon `convert-gui.ico` installed next to it;
desktop shortcut `C:\Users\Mysticcc\Desktop\convert.lnk` now targets `convert-gui.exe`
(workdir `C:\Users\Mysticcc`, icon `convert-gui.ico,0`). Release smoke on the built exe:
`sample.toon`, `sample.json`, `broken.toon` + real mouse click on Convertir -> wrote
`sample (1).json` (40 B, route `toon -> json`, "renombrado") and `sample (2).json` (26 B, route
`json -> bson -> json`, "renombrado"), `broken.toon` shown as error with
`Line 2: Duplicate sibling key "a"`; results card auto-scrolled into view. Shortcut launch
verified (process `C:\Users\Mysticcc\.local\bin\convert-gui.exe`, window `Convert`
1036x919 incl. frame). `convert-rs.exe` remains installed unchanged.

Release evidence (2026-12-20, ADR-017): `cargo build --release -p convert-gui` produced
`target/release/convert-gui.exe` (12,026,368 bytes, SHA-256
`36DF478D0FAFF96590025A4AEE0233A8691B0B6FFBC41018EFD99A2B44C74881`), copied identically to
`C:\Users\Mysticcc\.local\bin\convert-gui.exe`; `convert-gui.ico` (35,099 bytes, SHA-256
`1A8953E1139302AB5FB9E496A7E935A5BA67D206C556E3D715F9464AF5AF0A55`) unchanged;
desktop shortcut `C:\Users\Mysticcc\Desktop\convert.lnk` targets the installed exe (workdir
`C:\Users\Mysticcc`, icon `convert-gui.ico,0`). Release smoke with real mouse/keyboard steps
(`gui-steps.ps1`): launch with `sample.toon` → pick page → click `.JSON` card → `Convert` →
done screen ("Converted 1 file!", "TOON → JSON via toon → json", green striped bar, logs,
"Save 1 file") and `sample (1).json` (40 B, `{"name":"Ada","age":30,"tags":["x","y"]}`) was
written next to the input with rename numbering. Debug-build checks: upload page, settings
panel, app-settings popup + light theme, help popup, invalid-selection popup (mixed
extensions), search `json` → 2 formats, search `wav` → 1 format, direction To, error run
`broken.toon` ("Conversion failed", red stripes, "Try again"); installed exe smoke screenshot
`installed-upload.png`. Screenshots in `%LOCALAPPDATA%\Temp\opencode\` (`upload2.png`,
`pick2.png`, `panel.png`, `popup-help.png`, `popup-settings.png`, `popup-invalid.png`,
`search-json.png`, `s2-wav.png`, `dir-to.png`, `light-upload.png`, `run-error2.png`,
`rel-pick.png`, `rel-run.png`, `step-selected.png`, `installed-upload.png`). `convert-rs.exe`
untouched (2,297,856 bytes, SHA-256 `58EA3D2BA57B3F8095DAD0E724FD53205A2F6BB89597FAFD43B216D8E96FDEDB`).
Published on fork `pepitopro123123/convert`: commit `a65a746` on `master`, tag/release
`rust-port-v0.1.0` (body length 0) with the three assets, all re-downloaded and SHA-256
matched to the local installed copies. Release publishing was later standardized in
ADR-019: release `490534926` is tagged `v0.1.0` (title "Convert to it! Rust Port v0.1.0",
empty body) with the same three binaries plus the portable bundle (+ stable alias),
Rust-only sources archive and `SHA256SUMS.txt`, generated by `scripts/package-release.ps1`.

## Open questions / next steps

1. Wave 2: continue with portable handlers; add malformed-JSON fixture cases for
   `minecraftLang` (JSON.parse error wording deviation to document).
2. ~~Build a native Rust executable/CLI target~~ done (ADR-013). After any rebuild, refresh the
   installed copy: `Copy-Item target\release\convert-rs.exe $env:USERPROFILE\.local\bin\convert-rs.exe -Force`
   (`convert-rs` is on the user PATH via `.local\bin`; do not install as `convert.exe`, which
   is shadowed by `C:\Windows\System32\convert.exe`). Same for the GUI (ADR-016, redesigned
   per ADR-017): `cargo build --release -p convert-gui` then copy `convert-gui.exe` to
   `.local\bin` (close any running `convert-gui` first).
3. Inventory the remaining handlers into: pure-portable / Rust-crate replaceable /
   browser-or-WASM-only. Report deferred ones instead of silently dropping them.
4. Wasm/napi consumption: `wasm32-unknown-unknown` target and `wasm-bindgen-cli` not installed
   on this machine (as of 2026-12-16); wasm build unverified.
5. `common/{gzip,zip,wav}.ts`: evaluate small Rust crates or port natively; `gzip` -> flate2,
   `zip` -> zip, `wav` pure Rust; unblocks several handlers. Gzip byte parity (ADR-012 note)
   still open.
6. Optional: `cargo fmt` / `cargo clippy` pass (not run).

## Commands

Cargo is not on the default PATH of the agent shell:

`$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`

- `cargo test --workspace --no-fail-fast` (from the repository root)
- `cargo test --workspace` for the short summary
- `cargo build --release -p convert-core --example bench_handler` then
  `bun benchmarks/run_benchmarks.ts --upstream <path to p2r3/convert checkout>`
  (add `--quick` for a smoke run; `--json <file>` to save a run)
- `rust-anything gate settings-rs` (earlier verified; recorded in `audit.jsonl`)
- TypeScript oracle scripts used to make fixtures live outside the repo in
  `%LOCALAPPDATA%\Temp\opencode\ts-oracle\` (not required to build or test Rust).
