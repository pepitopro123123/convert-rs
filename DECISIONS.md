# Decisions - p2r3/convert -> Rust

Accepted 2026-12-16 from the user's "quiero que me des ese proyecto pero hecho en rust we empieza".

## ADR-001: Shape - Rust core crate + wasm/napi bindings, UI stays TS for now
Status: accepted (2026-12-16)
Context: `p2r3/convert` is a browser SPA (Preact + Vite + web workers) with a client-side
conversion engine of 154 source files / 26,442 lines and ~90 handlers under `src/handlers/`
(16,220 lines) that lean on ~60 npm packages, many browser/WASM-only (three, pdfjs-dist,
mupdf, ImageMagick wasm, typst, mediabunny, etc.). `rust-anything analyze --whole-app` labels
the repo "library" only because no CLI/server entry was found.
Decision: Build the Rust port at the repository root as a Cargo workspace. Port the engine's portable
core into the Rust crate `convert-core` (formats, settings, mime normalization, format
detection, pathfinding/TraversionGraph, common helpers, pure handlers). The Preact UI and
browser-worker glue (`src/Converter.ts`, `src/main.ts`, `src/ui/**`) are out of scope until
the core is done. Bindings: `rust-anything` unit crates use napi-rs (works with installed
Node 26) and the core crate stays plain Rust so it can later be compiled to
`wasm32-unknown-unknown` (target/toolchain not installed yet).
Consequences: `app lift` to a pure Rust app is not the cutover criterion yet; the port is
proven per unit by `rust-anything` gate (cases vs original) and by Rust unit tests mirroring
the original's tests.

## ADR-002: Handler scope - core first, handlers by dependency feasibility
Status: accepted (2026-12-16)
Context: `src/handlers/` is blocked in `analyze` by its `import.meta.glob` dynamic registry
and by browser/WASM npm deps.
Decision: Wave 1 = core units (Formats, FormatHandler, normalizeMimeType, Settings,
detectFormat, PriorityQueue, common/index+path, TraversionGraph). Wave 2 = pure handlers
(e.g. lzh, xtencode, har/text/data handlers). Handlers needing browser APIs or JS-only
libraries (three, pdfjs-dist, mupdf, typst, mediabunny, canvas, DOM) are deferred and listed
as open items in MAP.md; each is either re-implemented with native Rust crates or stays TS.
Consequences: any handler without a realistic Rust replacement is reported to the user
before being dropped.

## ADR-003: Equivalence bar - exact behavior, tolerant only where floats force it
Status: accepted (2026-12-16)
Context: Original is JS/TS; outputs include bytes, JSON objects with insertion-ordered keys,
floats in cost calculations, and thrown Error classes/messages.
Decision: Port keeps JS semantics: `f64` for JS numbers; `indexmap` where key order reaches
output; identical error class + message text; UTF-16-aware string slicing where JS indexing
is observable; byte-identical encoder output; float comparisons in recorded cases use
`--float-tolerance 1e-9` only if `record` is run with it for a numeric unit. Rust tests use
an `assert_approx` tolerance of `1e-9` relative to `max(1, |expected|)` for cost tables.
Consequences: error wording and key order are compared, not normalized away.

## ADR-004: Targets & checkpoints
Status: accepted (2026-12-16)
Context: Windows host, Rust 1.100 stable MSVC, cargo installed at `%USERPROFILE%\.cargo\bin`
(not on PATH of the agent shell), no `cc`, no wasm32 target, no wasm-bindgen CLI, no bun.
Decision: Build native for tests (`cargo test`) and napi-rs for `rust-anything` units with
`--allocator rusty_alloc` (no C compiler needed). MSRV = installed stable. License stays
GPL-2.0-or-later. Stop for user go-ahead after each wave (wave 1 core, then handler waves).
Consequences: wasm build/verification is deferred until the target and wasm-bindgen are
installed; install commands are recorded in HANDOFF.md.

## ADR-005: Core API is synchronous; browser engine glue stays outside convert-core
Status: accepted (2026-12-16)
Context: In TypeScript `TraversionGraph.searchPath` is an async generator, `FormatHandler`
methods are async and receive a browser `ConvertContext`, and `TraversionGraph` is exposed to
workers through comlink (`searchPathProxied`) and `MessagePort`. None of that is needed by
the conversion algorithms themselves.
Decision:
- `TraversionGraph::search_path` returns a synchronous `SearchPathIter` implementing
  `Iterator<Item = Vec<ConvertPathNode>>`. Cancellation is offered through
  `SearchPathOptions::is_cancelled: Option<Box<dyn FnMut() -> bool>>`; like the source it is
  polled every 1000 iterations before the counter increment, and returning `true` stops the
  search. `debug` receives the cost trace of each found path. The comlink proxy
  (`searchPathProxied`) is engine glue and omitted.
- `FormatHandler` is a sync trait (`definition`, `is_ready`, `init`, `do_convert`).
- `detect_formats` returns an empty `Vec` when nothing matches. The TS source indexes
  `matches[0].match` unconditionally and throws in that case; this is a documented deviation
  (all normal matches behave identically).
Consequences: core units are portable and testable without DOM/workers. When the web app is
wired up, async/worker proxying wraps the sync Rust core rather than living inside it.

## ADR-006: LZH malformed length fields are handled as errors, not backward seeks
Status: accepted (2026-12-16)
Context: The TS decoder reads header sizes/compressed sizes as 32-bit values and computes
cursors with JS number arithmetic. Malformed headers with huge unsigned values (interpreted
as negative signed 32-bit sizes after bitwise coercion) make the TS code:
- call `skip` with a negative length (cursor moves backwards);
- pass a negative compressed size to bounds checks/slicing;
- pass a negative original size to `new Uint8Array(originalSize)` (LH1/LH5 paths).
In Rust these would be invalid or nonsensical offsets/allocations.
Decision (deviations only for malformed archives):
- Negative `skip_bytes` length returns `ConvertError::Eof("Unexpected end of file.")`.
- Negative `compressed_size` returns
  `ConvertError::Eof("Compressed data extends beyond file bounds: need {compressed_size} bytes, only {available} available")`.
- Negative `original_size` on LH1/LH5 paths returns
  `ConvertError::General("Invalid typed array length: {n}")`.
- `-lh0-` does not allocate from `original_size`, so a negative value passes through as
  metadata, matching TS output.
Valid archives (golden fixture, multi-entry archive, level 1/2 header cases, unimplemented
methods, truncation, checksum corruption, etc.) behave identically to the TS oracle.
Consequences: no undefined behavior or huge allocation on hostile archive headers; tests in
`tests/lzh_test.rs` pin these exact errors.

## ADR-007: Oracle fixtures regenerated from pristine TS after Unicode corruption
Status: accepted (2026-12-16)
Context: The temporary copy of TS sources used to generate `traversion-oracle.json` and
`extra-oracle.json` had earlier been copied with an encoding error: proper UTF-8 arrows and
multiplication signs in `src/TraversionGraph.ts` and `src/Formats.ts` had been decoded with
the wrong code page (mojibake), and accented format names were garbled too. The saved
fixtures therefore contained garbled `reason` strings even though the original repo sources
were correct.
Decision: Restored the pristine UTF-8 TS sources into the oracle, re-applied only the
minimal import/glue patches needed to run them in Node (polyfills/comlink imports, worker
expose block, `.ts` import specifiers), and regenerated `traversion-oracle.json` and
`extra-oracle.json`. The diff against the old fixtures was confined to the affected reason
strings (7 in `debugLast.costs`, 36 across custom-edge costs); all numbers, paths, keys,
node/edge topology and event sequences were identical. `detect-oracle.json` and
`lzh-oracle.json` were checked and contained no mojibake.
Consequences: Fixtures now match the original TypeScript output byte-for-byte in UTF-8, and
the Rust port emits the proper arrow and multiplication-sign characters. No expectation was
weakened and no fixture was edited to make a failing implementation pass.

## ADR-008: Standard JS error classes are modelled in `ConvertError`
Status: accepted (2026-12-16)
Context: Handlers throw built-in JS errors whose class (`RangeError`, `TypeError`,
`SyntaxError`) is observable through the oracle harness and can be caught specifically.
Decision: Extend `ConvertError` with `TypeError`, `RangeError` and `SyntaxError` variants
(constructors `type_error`, `range_error`, `syntax_error`) next to `BadMagic`, `Eof`,
`Initialization`, `General`. `name()`, `message()` and `Display` report the JS class name and
message verbatim; `is_damaged_archive` is unchanged.
Consequences: Oracle tests compare `error.name()` and `error.message()` exactly, including
native JS messages (`Invalid code point N`, `The base64 input terminates with a single
character, excluding padding (=).`, etc.).

## ADR-009: `serde_json` keeps float round-tripping for JS number formatting
Status: accepted (2026-12-16)
Context: `minecraftLang` re-serializes parsed JSON with `JSON.stringify`-equivalent number
formatting; without exact float round-tripping serde_json can emit `1.0` or lose digits where
V8 emits the shortest round-trip form (`1` for integral f64, etc.).
Decision: Enable serde_json's `float_roundtrip` feature (alongside `preserve_order` for JS
property order) workspace-wide for `convert-core`.
Consequences: Output JSON for `minecraftLang` matches the oracle byte-for-byte on the 23
fixture cases; JS key insertion order is preserved via `IndexMap` / `preserve_order`.

## ADR-010: JS strings that can hold lone surrogates are `Vec<u16>` internally
Status: accepted (2026-12-16)
Context: `textEncoding` decodes UTF-16/UTF-32 bytes to JS strings and re-encodes them; JS
strings are sequences of UTF-16 code units that may contain unpaired surrogates. The output
format can observe them (e.g. UTF-16LE output of `[0xD800]`, UTF-32 encoding of lone
surrogates, UTF-8-Mod/UTF-1/UTF-7/EBCDIC codecs operating on code points).
Decision:
- `text_encoding` represents intermediate text as `Vec<u16>`; code point iteration, length
  classification and `String.fromCodePoint(cp)` unpaired-surrogate behavior mirror JS.
- `TextEncoder().encode(str)` is `String::from_utf16_lossy` (lone surrogates become U+FFFD).
- `TextDecoder("utf-8").decode(bytes)` is `encoding_rs::UTF_8.decode_with_bom_removal`
  (strips one leading BOM, replaces malformed sequences per WHATWG).
- `encode_utf32` consumes via `next_code_point` (valid pairs -> supplementary code point;
  lone units kept as-is), matching the TS `for...of`.
Consequences: `encoding_rs = "0.8"` added to `convert-core` (`Cargo.lock` gains
`encoding_rs 0.8.44`, `core_detect`, `multiversion_no_op`, `scopeguard`, `simdutf8`). UTF-16/32
lone-surrogate, trailing-byte and out-of-range cases match the 293-case oracle exactly.

## ADR-011: Wave 2 pure handler batch (textToSource, htmlEmbed, minecraftLang, wavebreak, textEncoding)
Status: accepted (2026-12-16)
Context: After LZH, the next handlers with no DOM/browser dependency were ported one unit at
a time with dedicated Node 26 oracle fixture generators (`handlers-oracle.mjs`,
`text-encoding-oracle.mjs` in the temp oracle directory) and integration tests in
`tests/handlers_test.rs` and `tests/text_encoding_test.rs`.
Decision: Accept the six handler modules as wave 2; each keeps exact JS semantics (error
class+message, key order, number formatting, byte output). Oracle fixtures are treated as
read-only evidence and are never edited to pass tests.
Consequences: 319 + 293 oracle cases plus 8 LZH tests are green; 54 integration tests total
(plus 5 LZH tests added while porting the decoder = 59 at the end of wave 2's second batch; see
ADR-012).
Browser/npm-bound handlers stay deferred (see MAP.md / HANDOFF.md inventory).

## ADR-012: `curani` and `exeToBat` handlers + spelling of the wave-2 handler batch
Status: accepted (2026-12-16)
Context: `src/handlers/curani.ts` (`.ani`/`.cur`/`.ico` conversions) and
`src/handlers/exeToBat.ts` (certutil batch wrapper around a base64 EXE payload) are pure
byte/text transformations with no browser or npm dependency. `curani` writes through JS
`Uint8Array` indices that may be out of range on truncated inputs; JS silently ignores those
writes and reads of missing indices yield `undefined` (so counts become `0` or `NaN`).
Decision:
- Port `curani` with bounds-checked writes (`get_mut`) and fallible reads (`get`), keeping the
  exact RIFF `LIST`/`icon` walk arithmetic (`offset = dataStart + size + (size & 1)`, nested
  `LIST` recursion, uint32 chunk sizes), the 76 + len + (len & 1) `buildSingleFrameAni`
  layout, and the TS `TypeError` messages for unsupported paths/refusals.
- Port `exeToBat` with a local RFC 4648 base64 encoder (standard alphabet, `=` padding),
  MIME equality checks (`EXE_MIME`, `formats::batch().mime`), output name
  `${stripExt(name)}.bat`, `%` -> `%%` only in the `outExe` path, and the batch template
  verbatim (no trailing newline).
- Fixtures: `tests/fixtures/curani-exe-oracle.json` (116 cases: 93 curani / 23 exeToBat,
  87 ok / 29 exact-error assertions), generated by `curani-exe-oracle.mjs` at
  `%LOCALAPPDATA%\Temp\opencode\ts-oracle\`; `tests/curani_exe_test.rs` is read-only evidence.
Consequences: `handlers/mod.rs` registers 8 modules. All 116 cases match; integration tests
total 59 (34 core + 4 handlers + 8 lzh + 1 text_encoding + 1 curani_exe + 11 traversion).

## Observation: gzip byte parity is unresolved (deferred `common/gzip.ts`)
Status: open note (2026-12-16)
Context: `common/gzip.ts` uses Web `CompressionStream("gzip")` when no level is given and
fflate otherwise. Node v26 `CompressionStream` emits header `1f 8b 08 00 00000000 00 0a`
(mtime 0, XFL 0, OS 0x0a) and matches `flate2` + `zlib-rs` for empty input (20 bytes) and
`hello hello hello` (28 bytes), but for 1000 zero bytes Node emits 29 bytes
(`...63601805a360140c77000080170b06e8030000`) vs 30 bytes from flate2/zlib-rs
(`...63601805a36014300c73000080170b06e8030000`). DecompressionStream rejects trailing junk,
double members and truncated/corrupt streams with `TypeError` (empty message for most, message
`Trailing junk found after the end of the compressed stream` for trailing/double).
Decision: Keep `flate2`/`zlib-rs` out of `convert-core` until byte parity policy is decided;
`gzip.ts`, `svgz.ts`, and gzip-dependent handlers stay deferred.

## ADR-013: `convert-cli` - native Rust executable (`convert-rs.exe`) replacing the Electron shortcut
Status: accepted (2026-12-16)
Context: The user rejected the Electron build ("no quiero que use electron") and the Electron
app was uninstalled. Wave 1 core plus 7 ported handlers are enough to ship a real native
executable, so the search/convert flow of `src/main.ts` and the per-step execution of
`src/Converter.ts` were ported into `convert-cli` over `convert-core`.
Decision:
- New crate `convert-cli` (lib `convert_cli`, bin `convert-rs` at `src/main.rs`), dependencies
  `convert-core`, `indexmap`, `serde`, `serde_json`; hand-rolled argument parser. The binary is
  named `convert-rs` (not `convert`) because Windows ships `C:\Windows\System32\convert.exe`
  (FAT -> NTFS), which wins PATH lookup over anything in the user PATH; all help/usage strings
  and version output use `convert-rs`. Cargo commands keep `-p convert-cli`.
- Commands: `convert`, `search`, `detect`, `list formats [--category <c>] [--available]`,
  `list handlers`, `help|--help|-h`, `version|--version|-V`. `--json` is available on all data
  commands. Exit codes: 0 success, 1 runtime error, 2 usage error. JSON-mode errors print
  `{"ok":false,"error":...,"kind":"usage"|"runtime"}` to stdout and leave stderr empty
  (`CliError::reported`). `--debug` traces always go to stderr with `[debug]` prefix.
- `Registry` eagerly initializes the 7 ported handlers in alphabetical order: `curani`,
  `exeToBat`, `htmlEmbed`, `minecraftLang`, `textEncoding`, `textToSource`, `wavebreak`
  (format counts 3, 2, 9, 2, 11, 10, 19).
- Name resolution tiers: 0 exact identifier (`mime(format)`), 1 short format name, 2 internal
  name, 3 extension (leading dot ignored), 4 MIME type, 5 loose substring; `resolve_choices`
  returns only the best matching tier, ties keep registry order. Tier 5 checks the MIME media
  type only (text before `;`), because otherwise short queries such as `rs` matched every
  `text/plain; charset=...` format through the word `charset`.
- From-candidates are deduplicated by `format_identifier`; target candidates by
  `(handler_name, identifier)` so two handlers offering the same format (e.g. `bat`:
  exeToBat then textToSource) are tried in order with fallback. `--handler` restricts both
  sides; `--from` overrides detection; auto-detection mirrors the UI
  `getMatchingFromFormats` (loose detection over from-choices keeping the first handler per
  identifier); `--mime` supplies a MIME hint.
- `Engine` mirrors `main.ts` / `Converter.ts`: with settings a strict search
  (`required_settings = settings`) runs first and a relaxed search follows unless
  `--strict-settings`; warnings are `"Could not find a conversion that supports all of the
  chosen settings, trying without that requirement."` and `"No step of this conversion
  supports {keys}, so {it was|they were} ignored."`. A failed path marks its executed prefix
  as a dead end and restarts the search (`MAX_PATH_ATTEMPTS = 1024`); open-ended ANY paths
  are dead ends; the last node is replaced with the target choice node when its handler name
  matches; steps resolve handler-local formats, sanitize options (dropping unknown keys with
  a warning), copy folder paths when counts match, and reject empty outputs / `"No files
  produced."`. A strict-search pre-check (`target_accepts_settings`) checks
  `path_supports_options([from_node, to_node])` (or every target choice with the same
  identifier in simple mode) and skips the strict pass when no last step accepts the
  settings; this avoids exhaustive simple-path enumeration through the `textEncoding`
  charset clique, which hung debug builds for >20 s.
- Output: `-o/--output` defaults to `.` and is created with `create_dir_all`; all targets
  are checked before writing (duplicate output names or existing files without `--overwrite`
  fail with exit 1 and write nothing). `--set key=value` parses the value as JSON when
  possible, else as a string. Text success prints `via a -> b` and `wrote <path> (<n> bytes)`
  per file; warnings are printed to stderr in text mode and included in the JSON `warnings`.
  `search` never reads input files (name-based detection only), defaults to `--limit 10`
  (0 or non-numeric is a usage error).
- Tests: `convert-cli/tests/cli_test.rs` (10 integration tests) spawns
  `CARGO_BIN_EXE_convert` in per-test temp directories and covers list/detect/search/convert,
  `ani -> ico` dead-end fallback (debug trace assertions), `txt -> rs` and `txt -> bat`
  target-handler fallback, relaxed/strict settings warnings, overwrite protection and nested
  output directories, detection overrides/`--handler`/multiple files, usage and runtime
  errors incl. JSON error bodies. `CUR_HEX`/`ANI_HEX` are embedded from the curani oracle
  fixture (46 and 122 bytes). `cargo test --workspace --no-fail-fast` passes 69 tests
  (34 core + 4 handlers + 8 lzh + 1 text_encoding + 1 curani_exe + 11 traversion + 10 CLI),
  exit 0, no warnings.
- Release: `cargo build --release -p convert-cli` produced
  `target/release/convert-rs.exe` (2,006,528 bytes, SHA-256
  `04266329C56BD653EDE90EDEE359B3B5103036FA5B4A6EF5E83777EF64CDA071`). Installed byte-identically
  at `C:\Users\Mysticcc\.local\bin\convert-rs.exe` (on the user PATH; the earlier
  `.local\bin\convert.exe` copy and stale `target/{debug,release}/convert.exe` artifacts were
  deleted). Desktop shortcut `C:\Users\Mysticcc\Desktop\convert.lnk` runs
  `C:\Windows\System32\cmd.exe /k C:\Users\Mysticcc\.local\bin\convert-rs.exe --help` with
  working directory the install dir and icon `convert-rs.exe,0`, so double-clicking shows
  usage and keeps the console open. No Electron code, dependencies or shortcuts remain.
Consequences: native `convert-rs.exe` is the only shipped CLI artifact. Still deferred: the remaining
handlers, gzip/zip parity, wasm, malformed-JSON `minecraftLang` fixture cases and optional
`cargo fmt`/`clippy`.

## ADR-014: `bson` handler + pure-Rust BSON codec

- Port `src/handlers/bson.ts` (`BsonHandler` / `bson`) and the npm `bson@7.3.3` defaults it
  relies on (`BSON.serialize(value)` with checkKeys=false/ignoreUndefined=true, and
  `BSON.deserialize(bytes)` with promoteValues=true/promoteLongs=true/useBigInt64=false/
  bsonRegExp=false/raw=false/utf8 validation) in `convert-core::handlers::bson`; no npm and no
  external BSON crate.
- Handler branches on `inputFormat.mime` and checks `outputFormat.mime` (`application/json`,
  `application/bson`) but reports unsupported errors with `outputFormat.internal` /
  `inputFormat.internal` like the TS switch; both formats are `lossless().from_to(true, true)`;
  output names use `change_ext(..., "bson"|"json")`.
- JSON -> BSON: custom JS-like `JSON.parse` (f64 numbers, `-0`, overflow -> +/-Inf, duplicate
  keys overwrite in first position, lone surrogates -> U+FFFD on UTF-8 encode) + serializer
  (int32 when safe integer within i32 and not `-0`, else double; root `null` -> `0500000000`;
  root array wrapped as `{"$convertArrayRoot": [...]}`; NUL key check except ignored keys
  `$db`/`$ref`/`$id`/`$clusterTime`; JS integer-key ordering).
- BSON -> JSON: iterative deserializer frame stack mirroring `deserializeObject` (sizes,
  UTF-8 validation, embedded docs/arrays, strings, binary incl. subtype 2/UUID, ObjectId, dates,
  regex, DBPointer/DBRef detection + `$db`/dot split, Code, Symbol, CodeWScope, Timestamp, Long
  promotion, Decimal128, Min/MaxKey, unknown types, undefined omission, duplicate keys,
  `$convertArrayRoot` wrapper unwrap on `JSON.stringify`).
- Rust `ConvertError::Bson(String)` named `"BSONError"` (`errors::ConvertError::bson`).
- Shared JS JSON helpers (`json_quote`, `js_ordered_entries`, `js_number_to_string`,
  `js_stringify_compact`) moved to `crate::js_json` and reused by `minecraft_lang`.
- Oracle: `bson-oracle.mjs` under `ts-oracle` generates `tests/fixtures/bson-oracle.json`
  with 210 cases (128 ok / 82 expected errors) covering JSON->BSON scalars, numbers, strings,
  lone surrogates, duplicate keys, key order, ignored NUL keys, BOM/invalid UTF-8/empty input,
  names, multi-file, MIME/internal mismatches, BSON->JSON doubles, strings, invalid UTF-8,
  bool/ObjectId/int32/Long promotion/dates/Decimal128/Timestamp/regex/binary/code/symbol/
  DBPointer/CodeWScope/min-max/unknown types/undefined/duplicate keys/key order/DBRef matrix/
  wrapper variants/malformed/truncated errors and names.
- Documented deviations: malformed JSON `SyntaxError` wording differs from V8 (custom parser
  reports generic `"Unexpected token in JSON"` / `"Unexpected end of JSON input"` /
  `"Unterminated string in JSON"`); invalid regex pattern/flags that would throw `SyntaxError`
  in `new RegExp` are not validated (Rust always emits `{}`; fixture uses valid patterns/flags).
- CLI: `BsonHandler` registered first alphabetically (`registry.rs`); `list handlers` has 8
  handlers / 58 choices; CLI tests updated to 11 (new BSON round-trip, detect/list assertions
  and malformed EOO input). Workspace total 72 tests (CLI 11, core 34, handlers 4, lzh 8,
  text_encoding 1, curani_exe 1, bson 2, traversion 11), no warnings.
- Release rebuilt: `target/release/convert-rs.exe` 2,120,192 bytes, SHA-256
  `B76B7060E18908AC80AAC42879BA2B7F9CF15E7A2858DA602B85D1A9F505617D`, installed at
  `C:\Users\Mysticcc\.local\bin\convert-rs.exe`; desktop shortcut unchanged (it runs the
  installed path).

## ADR-015: `toon` handler + pure-Rust `@toon-format/toon` v4.4.0 codec

- Port `src/handlers/toon.ts` (`ToonHandler` / `toon`) and the npm `@toon-format/toon` v4.4.0
  defaults it relies on (`encode(value)` / `decode(text)` with default options `strict: true`,
  `indentSize: 2`, comma delimiter and no replacer) in `convert-core::handlers::toon`; no npm
  and no external TOON crate.
- Module split under `handlers/toon/`: `value.rs` (`JsString` as UTF-16 units, `JsonValue`,
  normalized `Val`, `FieldNode`, `normalize_value`, `stringify_value`), `json.rs` (JS-like
  `parse_json` with f64 numbers, `-0`, overflow -> +/-Inf, duplicate keys overwrite in first
  position, lone surrogates -> U+FFFD on UTF-8 encode), `encode.rs` (default comma / 2-space
  encoder), `decode_scan.rs` (line scanner stripping one UTF-8 BOM on line 1 and one trailing
  `\r`, skipping `#` comments, recording blank lines, rejecting tab/partial indentation,
  `Reader` with `peek_line`/`read_line`/`last_line`/`scan_state`, string unescape helpers),
  `decode_parse.rs` (array headers, key/field lists, delimited values, primitive tokens,
  validations and `ToonDecodeError` messages), `decode.rs` (`EventBuilder` mirroring the
  upstream event-stream builder with `Slot::{Root,ObjectKey,ArrayIndex}` frames and
  `__proto__` as a normal key, recursive document/object/keyed-tabular/tabular/list decoders,
  `with_line` prefixing), `mod.rs` (`ToonHandler` wiring JSON <-> TOON).
- Handler branches on `inputFormat.mime` (`application/json` / `text/toon`), requires the
  matching output MIME else `TypeError("Unsupported output format MIME: {mime}")`, unsupported
  input -> `TypeError("Unsupported input format: {inputFormat.internal}")`; both formats are
  `lossless().from_to(true, true)`; output names use `change_ext(..., "toon"|"json", "")`.
  JSON -> TOON = `JSON.parse` + `encodeToon`; TOON -> JSON = `JSON.stringify(decodeToon(text))`
  using compact `stringify_value`.
- JS quirks preserved: `-0` decodes to `0`, non-finite numbers encode as `null`, numeric/key
  regex parsing, strict duplicate-key detection, depth-jump/indentation/blank-line rules, exact
  `ToonDecodeError` messages. Rust `ConvertError::ToonDecodeError(String)` named
  `"ToonDecodeError"` (`errors::toon_decode_error`); parser `SyntaxError`s are wrapped with the
  line prefix.
- Oracle: `toon-oracle.mjs` under `ts-oracle` (against the installed `@toon-format/toon@4.4.0`
  and pristine `toon.ts`) generates `tests/fixtures/toon-oracle.json` with 605 cases (436 ok /
  169 expected errors: 26 `TypeError`, 143 `ToonDecodeError`) covering JSON <-> TOON scalars,
  strings (quotes/escapes/unicode/surrogates), numbers incl. -0 and overflow, arrays, objects,
  keyed/tabular/list arrays, nested structures, names, multi-file, detection and MIME/internal
  mismatches plus malformed TOON inputs with exact line-numbered messages. Malformed-JSON
  inputs are excluded from the fixture because V8 `JSON.parse` wording is engine-specific; a
  Rust unit test asserts the generic `SyntaxError` class on 13 malformed JSON inputs.
- Tests: `convert-core/tests/toon_test.rs` (3 tests: 605-case oracle, malformed JSON, MIME
  errors). `convert-cli/tests/cli_test.rs`: `list_handlers_json_and_text` now expects 9
  handlers (`bson`, `curani`, `exeToBat`, `htmlEmbed`, `minecraftLang`, `textEncoding`,
  `textToSource`, `toon`, `wavebreak`) with counts `[2, 3, 2, 9, 2, 11, 10, 2, 19]`; added
  `convert_toon_round_trip_and_malformed_input` (JSON -> TOON -> JSON round trip, detect,
  duplicate-key `Line 2: Duplicate sibling key "a"`, malformed JSON). `ToonHandler` registered
  between `TextToSourceHandler` and `WavebreakHandler`; CLI detection resolves `json` to the
  first alphabetic handler offering it (`bson`), so `data.json --to toon` reports
  `from.handler = "bson"` / `to.handler = "toon"` with path `bson:json -> toon:toon` while the
  executed step is the `toon` handler; TOON -> JSON reports `toon` on both sides.
- Cleared warnings: `Line.raw`/`Line.indent` unused fields removed and `JsString::from_str`
  removed (only `from_units` is used).
- Workspace: `cargo test --workspace --no-fail-fast` exit 0, no warnings, 76 tests (CLI 12,
  core 34, handlers 4, lzh 8, text_encoding 1, curani_exe 1, bson 2, toon 3, traversion 11).
  CLI has 9 handlers / 60 format choices.
- Release rebuilt: `target/release/convert-rs.exe` 2,297,856 bytes, SHA-256
  `58EA3D2BA57B3F8095DAD0E724FD53205A2F6BB89597FAFD43B216D8E96FDEDB`, installed at
  `C:\Users\Mysticcc\.local\bin\convert-rs.exe`; desktop shortcut unchanged. Installed-exe smoke:
  `{"name":"Ada","age":30,"tags":["x","y"]}` -> TOON `name: Ada\nage: 30\ntags[2]: x,y` -> JSON
  identical; duplicate-key TOON error exit 1 with `Line 2: Duplicate sibling key "a"`;
  `list handlers` shows 9 handlers incl. `toon 2 formats ready`.

## ADR-016: Native desktop GUI (`convert-gui`, egui/eframe)
Status: accepted (2026-12-17)
Context: the user asked for a real visual app ("no tiene UI bro") after the CLI-only build and
explicitly rejected Electron. The Rust port must stay native (no Node, no browser shell).
Decision: add workspace crate `convert-gui` (binary `convert-gui`) built with
`eframe 0.38` / `egui` (glow backend, bundled default fonts + Segoe UI loaded from
`C:\Windows\Fonts\segoeui.ttf` when present) and `rfd 0.18` for native file/folder dialogs.
The GUI is a single window ("Convert", 1020x880 default, min 780x620, centered, custom RGBA
icon generated procedurally in `icon.rs` with the original rotate-arrows motif) with:
drag & drop zone plus "Agregar archivos" picker, file list (extension chip, detected format
tags, size, per-row remove, "Quitar todos"), target format combo (29 unique short names from
the 9-handler registry, default `json`), optional output folder picker, overwrite checkbox
(default off: existing files become `name (1).ext`), Convertir button + `Ctrl+Enter`, progress
row, and a results card per file (ok/error status, executed route, output path + size +
"renombrado" badge, warnings, error message, "Abrir" button opening Explorer). File paths
passed on the command line are preloaded. Dark theme by default with a light/dark toggle in
the header; palette follows the original tokens (primary `#2383e2`, dark page `#191919`,
card `#202020`, card alt `#252525`, border `#373737`).
- `src/job.rs` is the headless pipeline (`JobOptions`, `FileOutcome`, `OutputFile`,
  `convert_one`, `WorkerMsg`): it drives `convert_cli::engine::Engine::convert`, picks free
  numbered names without overwrite (`free_output_path`), writes files, and reports errors
  without panicking; 5 unit tests (numbering, size formatting, TOON->JSON next-to-input +
  rename + overwrite, custom output dir creation, invalid TOON error without output). The UI
  runs it on a worker thread and drains messages in `App::logic`/`App::ui`.
- egui 0.38 layout learnings (cost several debugging rounds): (1) `ui.horizontal` gives its
  child `max_rect` a height of only `interact_size.y` (~40 px), which makes nested
  `ScrollArea` viewports collapse to 64 px and clip rows; the page column is therefore a
  `ui.scope_builder(UiBuilder::new().max_rect(page_rect))` with an explicit tall rect inside
  the outer `ScrollArea::vertical` (`id_salt("page_scroll")`). (2) `allocate_ui_with_layout`
  allocates only the *used* rect of its closure; force column widths/heights with
  `ui.set_min_width` / `ui.set_min_size` inside. (3) `ui.with_layout(Layout::right_to_left(..))`
  placed directly in a vertical `Ui` with tall available height stretches the row vertically;
  use the bounded `row_right(ui, height, ..)` helper. (4) After a run finishes,
  `scroll_to_results` triggers `ui.scroll_to_rect(results_card_rect, Some(Align::TOP))` so the
  results are brought into view. (5) Shortcut uses `ctx.input_mut(|i| i.consume_key(
  Modifiers::COMMAND, Key::Enter))`.
- Release profile uses `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` so
  no console window appears. Built with `cargo build --release -p convert-gui`: 9,346,560
  bytes, SHA-256 `F8CDE25A587B7208B477492EA40C82CC83DC438B8D46349F2C95C2E24762796E`,
  installed at `C:\Users\Mysticcc\.local\bin\convert-gui.exe` (never `convert.exe`; Windows'
  `System32\convert.exe` shadows that name). `convert-gui.ico` (16..256 px multi-size,
  same motif rendered with Pillow/NumPy at `make_icon.py` in the temp dir) installed at
  `C:\Users\Mysticcc\.local\bin\convert-gui.ico`. Desktop shortcut `convert.lnk` recreated
  pointing to `convert-gui.exe` (workdir `C:\Users\Mysticcc`, icon `convert-gui.ico,0`);
  the old `convert.lnk` to `cmd.exe /k convert-rs --help` was deleted first by user request.
  CLI `convert-rs.exe` stays installed at `.local\bin\convert-rs.exe`.
- Verification: `cargo test --workspace --no-fail-fast` exit 0, no warnings, 81 tests
  (previous 76 + 5 `convert-gui` unit tests). Release smoke on the built exe: launching with
  `sample.toon`, `sample.json`, `broken.toon` and a real mouse click on Convertir wrote
  `sample (1).json` (40 B, `toon -> json`, renamed) and `sample (2).json` (26 B,
  `json -> bson -> json`, renamed) and showed `broken.toon` as error with the engine message
  `Line 2: Duplicate sibling key "a"`; results card auto-scrolled into view. Shortcut launch
  verified (`convert-gui.exe` process, window `Convert` 1036x919 incl. frame). `convert-rs.exe`
  untouched (2,297,856 bytes, SHA-256 `58EA3D2B...E96FDEDB`).
- Notes: OpenGL/egui windows launched from this headless agent session may start minimized
  (`iconic`); the test helper `gui-test.ps1` restores them. `tests` for the GUI stay limited to
  `job.rs` (headless); UI is verified by screenshots via the helper.

## ADR-017: GUI redesigned to mirror the original "Convert to it!" UI

Status: accepted (2026-12-20), supersedes ADR-016's simplified single-page UI (keeps the crate,
egui/eframe 0.38 + rfd 0.18, `job.rs` worker pipeline, icon motif and `.local\bin` install layout).

Context: ADR-016 shipped a functional but simplified form (one upload card, file list, combo box,
results list). The user asked to finish the GUI so it reproduces the original web app's screens,
layout, theme and interactions ("Convert to it!") while staying a native Rust app (no
Electron/Node/browser). Only the 9 ported handlers exist, so the format explorer shows the
deduplicated formats compiled into the binary (29 target formats, 42 input formats, 60 format
choices).

Decision:

- Window: title `Convert to it!`, default 1280x900, minimum 780x600, centered, icon from
  `icon.rs` (`convert-gui.ico`). `main.rs` unchanged except title/sizes.
- Painting model: `src/app/paint.rs` (~3,400 lines) hand-paints the whole chrome with
  `egui::Painter` (rects, rounded corners, strokes, soft shadows, clipped regions, vector
  icons); `src/widgets.rs` holds rounded-fill/text helpers (`fill_stroke`, `soft_shadow`,
  `wrap_galley`, `truncated_*`, `dashed_rounded_rect`, ...) and `src/icon.rs` paints every icon
  (settings gear, sliders, help, files, search, x, check, arrows, upload, folder, pause/play,
  sun/moon, category and file icons). `app.rs` (`mod paint`) holds state, input, actions and the
  worker thread. Real text inputs stay native egui `TextEdit`s with fixed ids
  (`SEARCH_EDIT_ID = "convert_search"`, `OUTPUT_EDIT_ID = "convert_output"`), placed with
  `ui.put(rect, TextEdit)` *after* the base painting so text/caret stay crisp above it;
  `place_edits` positions them from rects recorded during painting.
- Input/hit-testing: every clickable region is registered in paint order as
  `Hit { rect, action, tooltip }` via `push_hit(clip, rect, action, tooltip)`. Hover uses the
  last pointer position clipped to the painting clip rect; the last hit containing the click
  runs its `Action`. Tooltips appear for the topmost hovered hit after a short delay. Popups push
  a full-screen backdrop (`PopupDismiss`) then a `Noop` hit over the card, so clicks inside are
  swallowed and outside clicks close the popup. Wheel scrolling is manual over registered
  `ScrollRegion { rect, kind: Format|Panel|Logs|Popup, max }` entries. Popups/text edits surrender
  focus so typing cannot leak behind them.
- Screens:
  - **Upload page**: centered card with the large rotate-arrows logo, `Convert to it!` title,
    tagline "Truly universal on-device file converter.", the dropzone button (`Click to select a
    file` / `or drag and drop`) plus hint, three icon buttons (app settings popup, help popup,
    supported formats explorer), animated logo spin on hover/home, footer with "© 2026, p2r3" and
    `Source` link.
  - **Pick/Explorer page**: 56px header with logo + name and the settings-sliders button
    (toggles the right panel) and gear button (app settings popup); both show a badge with the
    number of modified settings. From → To pills (selected format name/extension or placeholder
    "input"/"output" with the format count, active blue-tinted pill for the current direction);
    search field with icon, placeholder "Search formats...", clear button, 200 ms debounce and
    immediate commit on Enter/ArrowDown (`apply_search_now`); 14 category chips with icons
    (toggled filter set); responsive card grid (`grid_metrics`: columns = floor((width+8)/208),
    8px gap, card height 54.68px → 6 columns at 1280x900) with 29 target formats or 42 input
    formats; empty state "No matching formats found" with Clear filters / Show all; bottom action
    bar with file badges (extension chip, file name, remove `x`) plus `+` add-files button, and
    `Back`/`Next` (or `Convert` when direction is To and from/to/files are ready); footer.
  - **Settings panel** (right side, 320px wide, starts under the header, own scroll region):
    "Conversion settings" title, `Reset`, `OUTPUT` section (output folder text input with
    placeholder "Same folder as input file", `Browse` via rfd folder picker, hint, overwrite
    choice `Rename` (default, `name (1).ext`) vs `Overwrite`), and `FORMAT` section ("Pick an
    output format to see its settings." / "This format doesn't expose any extra settings." /
    "Converting to {format} ({ext})."). Header badge counts non-default output dir + overwrite.
  - **Run screen** (inside the pick page area): centered file badge (file icon, name, size),
    title in Inter Thin 24px ("Converting {file}...", "Conversion paused", "Converted {n} file(s)!",
    "Conversion failed"), detail line ("TOON → JSON via toon → json"), metrics card with the
    striped progress bar (10px stripes, 28.284px period, blue / green done / red error, rounded
    clip), FROM → TO pills inside the bar area, dark log box (timestamps, info/warn/error lines,
    auto-stick to bottom, own scroll region), action row: pause / resume, discard `x` (returns to
    To direction), and the main button (`Converting. {pct}%`, `Resume`, `Try again`, or
    `Save {n} file(s)` — opens the first output file in Explorer via `open_in_explorer`).
  - **Drop overlay**: full-page translucent overlay while dragging files over the window, with
    upload icon, "Drop to upload", "Release to convert your file" and an optional chip with the
    dragged file name. Dropped/CLI/picked files must share one extension (else the invalid
    popup); adding files to an existing same-extension list appends deduplicated paths.
  - **Popups** (centered, backdrop dims/closes, Esc closes, Enter confirms except Settings):
    `Invalid selection` ("All input files must be of the same type.", Done), `Help & Info`
    (how-to steps, why-use text with bold emphasis, help video link, "Got it"),
    `App settings` fixed 704x576 card (`min(44rem,100vw-2rem)` x `min(36rem,100dvh-2rem)`):
    `GENERAL` → dark mode toggle row, `On-device conversion` info box ("{n} Rust handlers •
    {n} output formats • {n} input formats"), `Done`.
  - **Footer** on every page; links open `https://github.com/p2r3/convert`, help video
    `https://youtu.be/btUbcsTbaV8`.
- Catalog/ranking (`src/catalog.rs`, port of `FormatRanking.ts` + `FormatExplorer` logic):
  - `Catalog::new()` reads the `convert-cli` registry (9 handlers, 60 choices), unions categories
    per short format name, deduplicates input (`from`) and target (`to`) formats by
    `format_identifier`, giving **42 input / 29 target** formats; embeds
    `assets/popularity.json` (copied from the original `src/ui/popularity.json`).
  - `explorer_rows(direction, other, matching_from, show_all, term_lower, categories)` scores
    rows with the original formula (`pair + 0.001*volume + 1000*web_popularity +
    1000*same_category + 500*predicted_category`, excluding the selected other-side format),
    orders input matches by match rank when not `show_all`, then applies category and search
    filters. `format_matches_search` is a case-insensitive substring over name/format/extension/
    mime/internal/handler; `normalize_search_term` trims and drops one leading dot.
  - `detect_file` mirrors `getMatchingFromFormats` over the raw from-choices; `auto_select`
    picks the input format when the first match is `Exact` or only one identifier matched and
    switches direction to To. `PrevSelection` restores the last from/to pair when a new file of
    the same extension arrives. Input count in the From pill reflects detected matches unless
    "Show all" is on; target count is always the full unique target catalog.
- Keyboard: typing a plain printable character outside inputs on the pick page appends to the
  search and focuses it; Enter/ArrowDown in search commits immediately; arrows/Home/End move
  `card_focus` across the grid respecting column count and reveal the card; Enter selects the
  focused card (From: selects input and moves to To; To: selects target, or starts conversion if
  it was already selected and the run can start); Esc closes popup, else clears search, else
  closes panel, else moves To→From. Toolbar and popup buttons are mouse-driven.
- Conversion runs on a worker thread (existing `job.rs` + `WorkerMsg`): `Started` logs
  `Converting {name}...`, `Done` logs `Converted {name}` or the error plus warnings and updates
  progress, `Finished` sets `Done` (all outcomes ok) or `Error` with the first error as detail
  and logs `Conversion finished.` / `Conversion finished with errors.`; pause cancels remaining
  work and drops the receiver, Resume/Try again restarts from the file list; Discard stops and
  returns to To direction; Save opens the first output path in Explorer.
- Theme/typography (`src/theme.rs`): palette is translated from the original `style.css`
  custom properties (primary `#2383e2`, success `#16a34a`, danger `#ef4444`, warning `#f59e0b` /
  light `#b45309`, dark page `#191919`, card `#202020`, alt `#252525`, border `#373737`, hover
  alt `#2f2f2f`, light page/card `#ffffff`, alt `#f7f7f5`, border `#eaeaec`, text `#37352f`)
  plus derived `mix`/`alpha` colors. Initial theme follows the system preference; toggle in the
  settings popup. Fonts: all eight Inter weights 100..800 embedded from
  `convert-gui/assets/Inter-*.ttf` (SIL OFL, `Inter-LICENSE.txt`) as separate egui families,
  with `seguisym.ttf` and `consola.ttf` loaded from Windows when present and egui defaults kept
  behind them for missing glyphs.
- Bugs found and fixed during visual verification: (1) `Weight::index()` used
  `(self as usize).trailing_zeros()`, which mapped weights to the wrong font families (e.g.
  Medium/Thin rendered in Bold-ish faces); now `(self as usize / 100).saturating_sub(1)`.
  (2) `wrap_centered` now sets `job.halign = Align::Center`, and callers pass the center x
  position; subtracting `width/2` as well double-offset centered galleys left (title, detail,
  drop-overlay lines).
- Layout constants verified against the original (client 1280x900): header 56px, footer 28px,
  action bar ~69.9px, panel 320px; content columns start under the header; settings popup fixed
  704x576; search field 38.2px tall; chips 24px tall, 6.4px gaps wrapping to 2 rows.
- Verification (2026-12-20): `cargo fmt --all` exit 0; `cargo test --workspace --no-fail-fast`
  exit 0 with 90 tests (adds 14 `convert-gui` tests: 9 in `catalog.rs` for counts/popularity/
  detection/search/category/ranking + 5 existing in `job.rs`; total = 12 CLI + 34 core +
  4 handlers + 8 lzh + 1 text_encoding + 1 curani_exe + 2 bson + 3 toon + 11 traversion +
  14 GUI). `toon_file_detects_toon_and_auto_selects` now expects `FormatMatch::Extension`
  because `.toon` is not in the bundled MIME table (auto-selection still picks it as the only
  match). Release: `cargo build --release -p convert-gui` exit 0 →
  `target/release/convert-gui.exe` **12,026,368 bytes**, SHA-256
  `36DF478D0FAFF96590025A4AEE0233A8691B0B6FFBC41018EFD99A2B44C74881`, copied to
  `C:\Users\Mysticcc\.local\bin\convert-gui.exe`; `convert-gui.ico` 35,099 bytes stays;
  desktop `convert.lnk` targets it (workdir `C:\Users\Mysticcc`). Visual/behavioral checks with
  the multi-step screenshot helper `gui-steps.ps1` (client coords, real mouse/keys) on debug and
  release builds: upload page, pick page layout/positions, settings panel open, app-settings
  popup (dark mode toggle → light theme applies and persists after Done), help popup, invalid
  popup for mixed extensions, search `json` → 2 formats, search `wav` → 1 format, direction To
  (target list excludes input), full conversion `sample.toon` → `.JSON` → "Converted 1 file!"
  done screen with green stripes and logs, `Save 1 file` path, error run with `broken.toon`
  ("Conversion failed", red stripes, "Try again"), output `sample (1).json` 40 bytes
  `{"name":"Ada","age":30,"tags":["x","y"]}`; installed `.local\bin\convert-gui.exe` smoke
  screenshot `installed-upload.png`.
- Evidence screenshots live in `%LOCALAPPDATA%\Temp\opencode\` (`upload2.png`, `pick2.png`,
  `panel.png`, `popup-help.png`, `popup-settings.png`, `popup-invalid.png`, `search-json.png`,
  `s2-wav.png`, `dir-to.png`, `light-upload.png`, `run-error2.png`, `rel-pick.png`,
  `rel-run.png`, `step-selected.png`, `installed-upload.png`).
- Consequences: the desktop app now follows the original's visual structure and interaction
  model with the 9 ported handlers; the native app is the only GUI. Broader handler coverage
  will widen the same catalog automatically once handlers are registered in `convert-cli`.
  The upstream Preact web source was later removed from this fork (ADR-018); it remains
  available at `p2r3/convert`.

## ADR-018: Rust-only repository for the native port

Status: accepted (2026-12-21), supersedes the repository-layout part of ADR-001/ADR-002
(workspace under `rust/`) and completes the cleanup promised in ADR-017's consequences.

Context: the fork `pepitopro123123/convert` was created from `p2r3/convert` and initially kept
the upstream web application at the repository root, with the port under `rust/` (106 files).
The fork's README and About were rewritten for the port (commit `a494c53`), but visitors still
saw the original `src/`, `package.json`, Vite/Bun tooling and workflows, and the release's
auto-generated source archives still contained the web app. The user asked to remove the
original source code since this repository is a port, not a mirror of the upstream web app.

Decision:

- Remove all upstream web application files from `master`: `src/` (201 files), `recipe/`,
  `scripts/`, `prebuilt/`, `test/`, `.github/` workflows and issue templates, Docker files,
  Vite/Bun/TypeScript/oxlint/oxfmt configs, `index.html`, CSS, `public/`, `AGENTS.md`,
  `SECURITY.md`, `.husky/`, `.vscode/`, `.npmrc`, `.dockerignore`, `.gitattributes`,
  `.git-blame-ignore-revs` and `bun.lock` (320 tracked files deleted).
- Move the entire Rust workspace from `rust/` to the repository root with `git mv` (105
  renames), preserving history: crates `convert-core`, `convert-cli`, `convert-gui`,
  excluded `settings-rs`, docs (`DECISIONS.md`, `HANDOFF.md`, `MAP.md`, `GLOSSARY.md`),
  `scripts/gen-data.mjs`, `analysis/analyze-whole-app.json`, `audit.jsonl`, `Cargo.toml`,
  `Cargo.lock`, `.gitignore` (`/target/`) and screenshots (`docs/screenshots/`).
- Keep `README.md` and `LICENSE` at the root; rewrite the README for the Rust-only layout and
  add the application icon under `docs/assets/`.
- Update path references in `README.md`, `HANDOFF.md`, `MAP.md`, `DECISIONS.md` and
  `GLOSSARY.md` from `rust/...` to root-relative paths. No Rust source or test referenced a
  file outside `rust/` (checked with `git grep` for `../src`, `include_*!`, `build.rs` and
  `CARGO_MANIFEST_DIR`), so code and manifests needed no path edits. Only historical comments
  and porting notes still mention the original TS paths.
- Keep upstream attribution and GPL-2.0-or-later license; upstream source remains available at
  `p2r3/convert`. Existing release assets (`convert-gui.exe`, `convert-rs.exe`,
  `convert-gui.ico`) are unchanged; the empty-body release stays, and its tag is repointed to
  this cleanup commit so GitHub's generated "Source code" archives are Rust-only (the tag was
  later renamed `v0.1.0` by ADR-019).
  History is not rewritten, so prior commits still contain the upstream files.

Verification (2026-12-21, fresh clone of fork `master` at `a494c53` with this cleanup applied):

- `cargo test --workspace --no-fail-fast`: exit 0, 15 test binaries, 90 passed, 0 failed
  (same breakdown as ADR-017).
- `cargo build --release --workspace`: `Finished release profile [optimized]`; produced
  `target/release/convert-rs.exe` 2,297,856 bytes and `target/release/convert-gui.exe`
  12,026,368 bytes.
- Tracked tree after commit: only `.gitignore`, `Cargo.lock`, `Cargo.toml`, `LICENSE`,
  `README.md`, the `convert-core`/`convert-cli`/`convert-gui`/`settings-rs` crates, `docs/`
  (assets and screenshots), `scripts/gen-data.mjs`, `analysis/analyze-whole-app.json`,
  `audit.jsonl` and the four markdown docs; no upstream web files.

Consequences:

- The repository now presents itself as what it is: a native Rust port with its own source,
  docs and release binaries. Clone-and-build is shorter (`cargo build --release --workspace`
  from the root).
- Upstream commits cannot be merged directly anymore without restoring web files; porting new
  upstream handlers now requires consulting `p2r3/convert` (or a separate checkout) as external
  reference, consistent with the oracle workflow already used.
- GitHub's automatic source archives attached to the release match the Rust-only tree once
  the release tag is repointed (done at `v0.1.0`, ADR-019); contributor history and upstream
  attribution remain intact.

## ADR-019: Release publishing convention (SemVer tag, portable bundles, checksums)

Status: accepted (2026-12-21).

Context: the first published release (`id 490534926`) used tag `rust-port-v0.1.0`, title
"Rust port v0.1.0 (convert-gui + convert-rs)" and three bare assets (`convert-gui.exe`,
`convert-rs.exe`, `convert-gui.ico`) with an empty body. A review of three reference Rust
repositories showed their common publishing style:

- `aliumutidiz/frame-rust`: SemVer tag `v2.3.2`, title `frame-rust v2.3.2`, ~1.7 KB
  "What's New" body, versioned portable zip + MSI + `SHA256SUMS.txt`.
- `morluto/rea`: release-please tags `rea-agents-7.2.0`, release-please changelog body, no
  binary assets (npm distribution).
- `sheetau/towavue`: SemVer tag `v1.1.0`, direct download link + user-facing bullets in the
  body, assets `SHA256SUMS.txt`, versioned sources zip, versioned installer, stable alias
  (`towavue-setup.exe`) and updater files.

What fits this repo is the shared convention: SemVer tags, clean `product vX.Y.Z` titles,
versioned archives with stable aliases and a `SHA256SUMS.txt` file. The reference bodies are
changelogs/descriptions, which the user's public-GitHub release rule forbids here (public
release bodies must stay empty: title + assets only). Technical notes stay in `HANDOFF.md`
and `DECISIONS.md`, not in the release body.

Decision:

- Use SemVer tags `vMAJOR.MINOR.PATCH`; the current release tag is `v0.1.0`.
- Release title: `Convert to it! Rust Port v0.1.0`. Body: empty (user policy).
- Publish seven assets per release:
  - unchanged binaries/icon: `convert-gui.exe` (12,026,368 B), `convert-rs.exe` (2,297,856 B),
    `convert-gui.ico` (35,099 B);
  - portable bundle `convert-v0.1.0-windows-x64.zip` (both executables, icon, `README.md` and
    `LICENSE` under `convert-v0.1.0/`) plus stable alias `convert-windows-x64.zip`;
  - Rust-only source archive `convert-v0.1.0-sources.zip` generated with
    `git archive --format=zip --prefix=convert-v0.1.0/ v0.1.0` (exact tagged tree);
  - `SHA256SUMS.txt` with lowercase SHA-256 hashes (`<hash>  <name>`, LF) for the other six
    assets, including the stable alias, following the frame-rust/towavue convention.
- Add `scripts/package-release.ps1` (PowerShell 5.1-compatible) to build (or reuse with
  `-SkipBuild`) and write the asset set into `target\release-assets\v<version>\`. It falls
  back to `HEAD` with a warning when the tag is absent.
- Rename the existing GitHub release in place (same release id, so existing asset IDs and
  download counters stay): `tag_name` `rust-port-v0.1.0` -> `v0.1.0`, title updated, body
  still empty. Repoint the tag from `a65a746` to the final docs/tooling commit and delete the
  old remote tag. New assets are uploaded to the same release; the original three remain
  untouched and keep their hashes.

Verification (2026-12-21, after pushing the final commit and tag `v0.1.0`):

- GitHub release `490534926` reports tag `v0.1.0`, title `Convert to it! Rust Port v0.1.0`,
  body length 0 and 7 uploaded assets; `releases/tag/v0.1.0` resolves, the release badge shows
  `v0.1.0` and the old tag is removed.
- After re-downloading, every file listed in `SHA256SUMS.txt` matches its checksum, the
  original three assets still match their previous hashes, the bundle zip contains exactly
  the expected five files under `convert-v0.1.0/`, and the sources zip contains only the
  Rust-port tracked files (no upstream web files).
- The packaging script produced the uploaded assets from the installed copies in
  `%USERPROFILE%\.local\bin` with `-SkipBuild`, keeping hashes consistent with the
  already-uploaded executables (`aad90da` clean rebuild hashes differ, so installed copies
  are the source of truth for this release).

Consequences:

- Release URLs and assets are predictable (`/releases/latest/download/convert-windows-x64.zip`,
  versioned archives per tag) and checksum-verifiable like the reference repos.
- Release bodies stay blank on the public repo; users and maintainers read `README.md` and the
  repo docs for behavior changes. If the policy ever changes, a body can be filled from
  `HANDOFF.md`/`DECISIONS.md` without touching assets.
- Future releases repeat: commit docs/code, tag `vX.Y.Z`, push, create/publish the release
  with an empty body, run `scripts\package-release.ps1 -Version X.Y.Z -SkipBuild` (or without
  `-SkipBuild` for a fresh build), upload the seven assets and re-verify downloaded hashes.

## ADR-020: Product rebrand to ConvertRS with an orange logo

Status: accepted (2026-12-20). Supersedes the naming/color parts of ADR-017; all other
ADR-017 layout and behavior decisions remain.

Context: the user asked for the app logo to use an orange style and for the product name to
change to **ConvertRS**. The desktop app still mirrored the original "Convert to it!" brand
from `p2r3/convert`, including the window title, the in-app logo text, the Help heading, the
README title and a blue icon.

Decision:

- Product/brand name in the GUI and documentation: **ConvertRS** (window title, app name,
  header/upload logo text, Help heading, README title and alt text). The original project is
  still credited as "Convert to it!" by p2r3 in the README credits and Help content.
- Logo color: orange. The vector rotate-arrows logo in the UI uses `#F97316` (`LOGO_ORANGE`
  in `convert-gui/src/icon.rs`, alongside `BRAND_NAME = "ConvertRS"`); the procedural 256x256 RGBA window icon uses a
  `#FB923C -> #EA580C` vertical gradient with white arrows, and `docs/assets/icon.png` is
  recolored with the same gradient. The rest of the UI palette (primary `#2383e2`) is
  unchanged.
- Identifiers stay stable: crate/binary names `convert-gui` / `convert-rs`, executables
  `convert-gui.exe` / `convert-rs.exe`, the packaged icon name `convert-gui.ico`, and
  `scripts/package-release.ps1` are not renamed. This keeps CLI tests
  (`CARGO_BIN_EXE_convert-rs`), release asset names and download URLs valid.

Consequences:

- The desktop app and README show the ConvertRS brand; users who prefer the original name
  still find the attribution and the upstream links.
- The next release must rebuild both executables and package the regenerated orange
  `convert-gui.ico`; the existing `v0.1.0` release assets are unchanged and remain titled
  "Convert to it! Rust Port v0.1.0".
- `docs/screenshots/*.png` must be recaptured from the rebuilt GUI (blue logo/old title
  otherwise).

## ADR-021: Native pure-Rust `audio` handler (M4A/M4B/MP3/WAV/FLAC/OGG/WMA)

Status: accepted (2026-12-22), PR #6 merged (`69fe404`), shipped in `v0.3.0`.

Context: ConvertRS had no audio conversion handler; the original web app relied on
browser/WASM codecs. The goal is one native `audio` handler that decodes and encodes common
audio formats without any system ffmpeg runtime. Local ffmpeg 9.1 was used only to generate
test fixtures and cross-check output.

Decision:

- Formats: `m4a` (`MPEG-4 Audio`, `audio/mp4`), `m4b` (`MPEG-4 Audiobook`, input-only),
  `mp3`, `wav`, `flac`, `ogg` (shared `formats::{mp3,wav,flac,ogg}()` definitions) and `wma`
  (`Windows Media Audio`, `audio/x-ms-wma`, local definition). Order: `m4a, m4b, mp3, wav,
  flac, ogg, wma`; all `from_to(true, true)` except `m4b .from()`; WAV/FLAC `.lossless()`.
- Options: shared `audioBitrate`, `sampleRate`, `channels` on lossy outputs (M4A, MP3, OGG,
  WMA), `sampleRate`/`channels` on WAV/FLAC; none on M4B. Raw integer parsing happens first
  (`audioBitrate`, `sampleRate`, `channels`), then validation in that order: bitrate 8..=512
  kbps (default 128), sampleRate 1000..=384000 plus codec rate lists (MP3/WMA
  `[8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000]`, M4A 13 AAC rates incl.
  7350; omitted rate snaps to the nearest allowed, ties prefer the lower rate), channels
  1..=8 and per-codec max (MP3/WMA 2, M4A 6, WAV/FLAC/OGG 8; omitted clamps source). Handler
  errors are `range_error`; unsupported input/output are `type_error` (`Unsupported input
  format: ...` / `Unsupported output format: ...`).
- Decoders: Symphonia 0.6.1 (`aac, alac, flac, mp3, pcm, vorbis, isomp4, ogg, wav, opt-simd,
  all-meta`) for MP3, M4A/M4B (AAC/ALAC), FLAC, OGG Vorbis and WAV; own ASF muxer/demuxer
  around `oxideav-wma` 0.0.6 for WMA v1/v2. Encoders: own 16-bit PCM canonical 44-byte RIFF
  WAV writer, `rusty_flac` 0.6.0, `rusty_mp3` 1.7.1, `rusty_vorbis` 0.6.0 + `ogg` 0.9.2,
  `rusty_aac` 2.3.1 + `shiguredo_mp4` 2026.5.0 (ftyp retagged `M4A `), and `oxideav-wma`
  `WmaEncoder` (wma2) inside the own ASF muxer.
- Processing: samples are normalized to f32 and non-finite values sanitized to 0; channel
  mixing (mono downmix = mean; mono -> N duplicates into all N channels; fold extra channels
  at 0.70710678; upmix zero-pads) then a Hann-windowed sinc resampler (256-phase LUT,
  rational output length `(frames*dst + src/2)/src`, weight normalization) when the rate
  changes. Output quantization is `(s*32768).round().clamp(-32768,32767) as i16`.
- WMA v1 workaround: ffmpeg `wmadec.c` applies `mdct_norm = 1/n4; if (version == 1)
  mdct_norm *= sqrt(n4)`, which `oxideav-wma` 0.0.6 omits, leaving v1 output 1/32 at
  44.1 kHz (correlation 0.999995 with ffmpeg at a 4096-sample lag; ~50 dB SNR after x32).
  `decode_wma` post-scales tag `0x0160` streams by `sqrt(frame_length/2)` (512 <=16 kHz,
  1024 <=32 kHz, 2048 otherwise). Only fixed-block v1 streams are supported; decoded WMA
  keeps the codec lead-in latency (no trimming).
- Limitations: Symphonia's AAC decoder handles mono/stereo only, so >2-channel AAC inputs
  fail with `Failed to decode audio: unsupported feature: aac: aac too complex`, though the
  handler can encode valid 6-channel M4A. MP3/WMA outputs default to at most 2 channels.
  Shared Settings specs validate `audioBitrate` >= 1, `sampleRate` 1000..=384000 and
  `channels` 1..=8 before the handler (invalid values get CLI warnings and are dropped);
  handler-only bounds (bitrate 8..=512, discrete rates, codec channel max) surface as handler
  errors.
- Registration/tests: `AudioHandler` first in `convert-cli/src/registry.rs` and
  `handlers/mod.rs` (alphabetical order); `bench_handler` knows `"audio"`; the registry has
  11 handlers / 69 raw format choices -> 48 unique input / 35 unique output formats. New
  `convert-core/tests/audio_test.rs` (18 tests) plus 11 fixtures under
  `convert-core/tests/fixtures/audio/` (ffmpeg 9.1-generated WAV/FLAC/MP3/OGG/M4A/M4B/ALAC/
  WMA v1/v2). Updated CLI handler counts/order (13 tests; fixed the stale version assertion
  to use `CARGO_PKG_VERSION`) and GUI catalog counts 48/35/11. Dependency licenses: Symphonia
  MPL-2.0, `rusty_*` and `shiguredo_mp4` Apache-2.0, `ogg` BSD-3-Clause, `oxideav-*` MIT.

Consequences:

- ConvertRS converts audio natively on Windows x64 without ffmpeg or browser codecs; M4B is
  accepted as input only and WMA encodes as v2.
- Multichannel AAC decoding stays unavailable until Symphonia or another decoder supports
  it; 6-channel M4A output is verified with ffmpeg.
- WMA v1 output loudness depends on the documented post-scale workaround.
- Shipped in `v0.3.0`: version bump `5553926`, tag `v0.3.0` -> `7df0c2d`, release id
  `493789886` with empty body; release binaries `convert-rs.exe` 7,303,680 B (SHA-256
  `bc1548a8...`) and `convert-gui.exe` 16,883,712 B (SHA-256 `727e36da...`), 117 workspace
  tests green, all 7 assets re-downloaded and checksum-verified.

## ADR-022: Bundled optimized `oxideav-wma` and bit-exact WMA/WAV fast paths

Status: accepted (2026-12-23), local commit `39714e1` on `master`; not part of the published
`v0.3.0` binaries/assets.

Context: the native `audio` handler (ADR-021) was correct but slow on WMA: the ffmpeg 9.1
CLI benchmark had `wav->wma` 7.0366 s vs 0.2317 s and `wma->wav` 7.1412 s vs 0.0765 s, making
the overall 10-scenario geomean 1.84x in ffmpeg's favour. Profiling showed encoder time in
repeated candidate block preparation, trial emission and rate-control probes, and decoder
time in inverse MLT synthesis plus per-packet byte/PCM round-trips in the handler.

Decision:

- Vendor a modified MIT-licensed copy of `oxideav-wma` 0.0.6 at `vendor/oxideav-wma` and use
  it as a workspace path dependency (root workspace excludes it; nested `target/` and
  `Cargo.lock` are git-ignored). Keep upstream `LICENSE`, `README.md` and `CHANGELOG.md`; no
  `.git` directory is vendored. The crate remains MIT and ConvertRS remains GPL-2.0-or-later.
  There is still no runtime ffmpeg dependency; local ffmpeg 9.1 generates fixtures and
  cross-checks/benchmarks only.
- Preserve bit-exact WMA output and existing reader/cursor semantics: keep IEEE operation
  order and expressions (no FMA or reassociation). AVX2 paths are runtime-dispatched via
  `is_x86_feature_detected!("avx2")`; the crate root keeps `#![deny(unsafe_code)]` and only
  localized AVX2 intrinsics carry justified `#[allow(unsafe_code)]`. The rate-control
  probe/offset invariants remain unchanged, limited trials abort only when budget decisions
  are already determined, and winning blocks are still validated through the real
  `write_frame` path.
- Encoder fast paths in the vendored crate: shared geometry/channel analyses across
  allocation candidates; parallel per-frame analysis/views and candidate evaluation with
  deterministic election order; parallel forward MLT/FFT; AVX2 FFT/MLT stages and twiddles;
  count-only sparse coefficient scan with early abort; gain-key probe memoisation with two
  reusable scratch block buffers; packed position/level lookup and 128-bit buffered
  coefficient emission; direct frame emission into the body with checkpoint/rollback.
- Decoder/handler fast paths: deferred synthesis flush batching, parallel inverse transforms
  across blocks/channels (sequential dequantise/window/overlap order preserved), direct f32
  sample sink and interleaving to replace AudioFrame byte round-trips, AVX2 planar
  interleaved-f32 -> f64 conversion, AVX2 WAV s16 quantisation, and a canonical 44-byte
  PCM16 WAV fast decode with fallback to Symphonia. Profiling harness code is stripped from
  the vendored crate, which builds with zero warnings (`cargo check --release --offline
  --lib`, exit 0).
- Verification: vendored crate 940 tests passed (925 lib + 1 encoder_ladder + 4
  encoder_streams + 3 lsp_model + 3 sandbox_encoded + 4 vendor_streams); audio tests 18/18;
  workspace tests 117/117. Fresh release binary produces the exact reference hashes:
  WAV->WMA 968,132 B SHA-256 `3DC64E22...CD87FB`; encoded WMA->WAV 10,588,204 B SHA-256
  `49EAD016...19A0D4`; `inputs\input.wma` -> WAV SHA-256 `90E57DC3...65A0`.
- Benchmark record (`audio-work\prof\results-final2.json`, ffmpeg 9.1, CLI wall-clock, 60 s
  stereo 44.1 kHz, 2 warmups + 7 reps, median, startup included; host load 49% -> 58% with
  background RustClient/RustDedicated active): `wav->wma` 0.2118 s vs 0.2436 s (1.15x,
  ConvertRS faster), `wma->wav` 0.0839 s vs 0.0739 s (0.88x, ffmpeg faster), overall
  geomean ff/rs 1.549 (ConvertRS/ffmpeg 0.645), improved from 1.84x baseline. Output hashes
  match the references above. An earlier similar run (`results-final1.json`) read 1.16x /
  0.96x / geomean 1.557.

Consequences:

- ConvertRS now beats ffmpeg on WMA encoding in the local CLI benchmark and is close to
  parity on WMA decode; the overall WMA gap that dominated the baseline geomean is gone
  (remaining geomean gap is largely lossless/container decode paths). Host load was not
  fully quiet, so numbers are recorded with that caveat; a quiet-host rerun is optional.
- The WMA codec is now a maintained local fork rather than an unmodified crates.io
  dependency; upstream attribution/licence files stay in-tree and future upstream updates
  must be merged consciously.
- Installed local CLI updated to 7,558,656 B SHA-256
  `6B0897F129AE22C27598EE6A0D96FECDFCAD45F4659ADFA85E5CC515B7E174B9` (`convert-rs
  0.3.0`); public `v0.3.0`, `v0.2.0` and `v0.1.0` releases/assets remain unchanged.
