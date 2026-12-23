# Glossary - p2r3/convert -> Rust

| Original term | Meaning | Rust name |
| --- | --- | --- |
| `IFormatDefinition` | basic format info: name, format, extension, mime, category | `FormatDefinition` (struct); alias `IFormatDefinition` |
| `FileFormat` | a format from one handler's perspective: basic info + from/to/internal/lossless/options | `FileFormat` (struct) |
| `FormatDefinition` (class) | holds a shared format definition and makes builders | `FormatDefinition` + `FormatBuilder` |
| `FormatBuilder` | fluent builder: lossless/options then from/to/fromTo/nowhere | `FormatBuilder` (`from_to(from, to)`, `from()`, `to()`, `nowhere()`, `from_value(bool)`, `to_value(bool)`) |
| `formatIdentifier(format)` | `mime(format)` unique id across handlers | `format_identifier` |
| `sameFormat(a, b)` | same mime AND same short `format`; two absent formats are equal | `same_format` |
| `FileData` | file name + optional folder path + bytes | `FileData` |
| `HandlerDefinition` | handler name, supportedFormats, offload, abortable, quality | `HandlerDefinition` |
| `FormatHandler` | handler interface: ready, init(), doConvert() | `FormatHandler` trait (sync core, ADR-005) |
| `ConvertPathNode` | handler + format (+ optional options) for one path step | `ConvertPathNode` |
| `stripHandler` | copies the display-relevant fields of a handler | `strip_handler` |
| `CategoryType` / `Category` | format category strings (image, vector, ...) | `Category` enum (`as_str`, `FromStr`, serde lowercase) |
| `CategoryType[] \| CategoryType` | one category or several on a format | `FormatCategory` (untagged serde) |
| `SpecialFormats.ANY` | placeholder accepting any input/output | `special_formats::any() -> FormatDefinition` |
| `Formats` | table of all shared format definitions (233 in source order) | `formats::all()` returning `(key, FormatDefinition)` pairs plus snake_case accessors (`formats::png()`, `formats::zip()`, ...); `FORMAT_COUNT` |
| `Formats` category helpers | `isCategory` | `is_category` |
| `normalizeMimeType` | canonicalizes alias MIME types | `normalize_mime_type` |
| `Settings` | table of shared conversion options and their specs | `settings()` -> `&IndexMap<String, SharedSetting>` (built once) |
| `OptionSpec` | option validation spec: number/enum/boolean/string | `OptionSpec` (`OptionDisplay` + `OptionSpecKind`) |
| `SharedSetting` | shared spec with `content: true` | `SharedSetting` |
| `FormatOptions` | per-format options: `true` (shared) or inline spec | `FormatOptions` = `IndexMap<String, FormatOptionDecl>` |
| `ConvertOptions` | map of option name to user value | `ConvertOptions` = `IndexMap<String, serde_json::Value>` |
| `isValidOption` | validates a value against an option spec | `is_valid_option` |
| `sanitizeOptions` | keeps only valid options for a format | `sanitize_options` |
| `qualifyKey` / `localKey` | shared key or `handler/key` for handler-local options | `qualify_key` / `local_key` |
| `distributeOptions` | pushes settings into each path node that supports them | `distribute_options` -> `DistributeResult { path, unsupported }` |
| `pathSupportsOptions` | every setting is accepted by some step of the path | `path_supports_options` |
| `detectFormatMatches` | ranks formats for a file by exact/extension/mime/loose match | `detect_format_matches` -> `Vec<FormatMatchEntry>` |
| `detectFormats` | best matches only | `detect_formats` (empty Vec on no match, ADR-005) |
| `getMimeCandidates` | normalized MIME guesses from type, name, aliases | `get_mime_candidates` |
| `mime.getType` | `mime@4.1.2` extension lookup | `mime_get_type` (generated `mime_table.rs`) |
| `PriorityQueue` | binary min-heap with a comparator | `PriorityQueue` |
| `TraversionGraph` | graph of format nodes and handler conversion edges; A* path search | `TraversionGraph` |
| `searchPath` | async generator of candidate conversion paths by increasing cost | `search_path` -> sync `SearchPathIter` (ADR-005) |
| `searchPathProxied` | comlink worker proxy around `searchPath` | omitted (engine glue, ADR-005) |
| `calculateEdgeCosts` | Dijkstra cost to/from a node, with optimistic ANY pricing | internal edge-cost cache; public query is `get_format_costs(format, Direction::From/To, optimistic)` |
| `CostEntry` | one labelled cost component | `CostEntry { reason, cost }`; trace form `CostEntryWithStep` |
| `handlerSizes` | bytes each handler downloads on first use | `GraphInitOptions::handler_sizes` |
| `dataSaver` | weigh download size much more | `GraphInitOptions::data_saver` |
| `strictCategories` | only allow category crossings with explicit handler costs | `GraphInitOptions::strict_categories` |
| `SearchPathOptions` | simpleMode, isCancelled, debug, requiredSettings | `SearchPathOptions` |
| `addPathEventListener` | listener `(state, path)` for searching/found/skipped | `add_path_event_listener` (also `skipped` state) |
| `add/update/remove/hasCategoryChangeCost` | handler-aware category crossing costs | same names snake_case on `TraversionGraph` |
| `add/update/remove/hasCategoryAdaptiveCost` | costs for category sequences | same names snake_case on `TraversionGraph` |
| `addDeadEndPath` / `clearDeadEndPaths` | prefix paths to exclude from search results | `add_dead_end_path` / `clear_dead_end_paths` |
| `GraphData` | nodes, edges, categoryChangeCosts, categoryAdaptiveCosts | `GraphData` (serde camelCase) |
| `stripExt`/`getExt`/`changeExt` | extension helpers (last dot > 0 rule) | `strip_ext`/`get_ext`/`change_ext` |
| `splitPath`/`joinPath`/`filePath`/`extractedParent` | folder-path helpers | `common::path::{split_path, join_path, file_path, extracted_parent}` |
| `LZHDecoder` / `LZHEncoder` | LHA/LZH archive reader/writer | `handlers::lzh::{LZHDecoder, LZHEncoder}` |
| `LHAFile` | decoded LHA entry | `handlers::lzh::LHAFile` |
| `LHAFileInput` | entry passed to the encoder | `handlers::lzh::LHAFileInput` |
| `calculateCRC16` | CRC-16/ARC used by LZH headers | `handlers::lzh::encoder::calculate_crc16` |
| error classes | `BadMagicError`, `EOFError`, `InitializationError`, plain `Error`, standard JS `TypeError`/`RangeError`/`SyntaxError`, npm `BSONError`, `ToonDecodeError` | `ConvertError::{BadMagic, Eof, Initialization, General, TypeError, RangeError, SyntaxError, Bson, ToonDecodeError}` (`Bson` named `"BSONError"`, `ToonDecodeError` named `"ToonDecodeError"`) |
| `textEncodingHandler` | re-encodes text between 11 text encodings with BOM detection/stripping | `handlers::text_encoding::TextEncodingHandler` |
| `toUTF1` / `fromUTF1` | UTF-1 encode/decode (with malformed/truncated `RangeError`s) | `handlers::text_encoding::extra_utf::{to_utf1, from_utf1}` |
| `toUTF7` / `fromUTF7` / `U7decode` | UTF-7 encode/decode (JS UTF-16 code unit semantics) | `extra_utf::{to_utf7, from_utf7}` (internal `u7_decode`) |
| `encodeUTF8Mod` / `decodeUTF8Mod` | UTF-8-Mod codec | `extra_utf::{encode_utf8_mod, decode_utf8_mod}` |
| `encodeUTFEBCDIC` / `decodeUTFEBCDIC` | UTF-EBCDIC codec over `TO_EBCDIC`/`FROM_EBCDIC` | `extra_utf::{encode_utf_ebcdic, decode_utf_ebcdic}` |
| `decodeUTF16` / `encodeUTF16` | UTF-16LE/BE byte conversion, lone surrogates preserved | internal to `text_encoding` (`Vec<u16>` text) |
| `decodeUTF32` / `encodeUTF32` | UTF-32LE/BE, out-of-range `RangeError` | internal to `text_encoding` |
| `TextDecoder("utf-8")` / `TextEncoder` | WHATWG UTF-8 decode (BOM strip, replacement) / encode (lone surrogates -> U+FFFD) | `encoding_rs` + `String::from_utf16_lossy` |
| `textToSourceHandler` | embeds a text file into another language's source | `handlers::text_to_source::TextToSourceHandler` |
| `htmlEmbedHandler` | embeds a file as an HTML data/embed snippet | `handlers::html_embed::HtmlEmbedHandler` |
| `minecraftLangHandler` | converts Minecraft language JSON files (JS property order + number serialization) | `handlers::minecraft_lang::MinecraftLangHandler` |
| `wavebreakHandler` | converts Wavebreak sample data (19 formats, endian/bit-depth transforms) | `handlers::wavebreak::WavebreakHandler` |
| `curaniHandler` | `.ani`/`.cur`/`.ico` conversions (RIFF ACON walker, single-frame `.ani` builder, header edits) | `handlers::curani::CurAniHandler` |
| `findFirstAniIcon` | walks RIFF `LIST` chunks for the first `icon` chunk | internal `curani::find_first_ani_icon` |
| `buildSingleFrameAni` | wraps a `.cur` in an `.ani` with one `fram`/`icon` frame and `anih` 36-byte header | internal `curani::build_single_frame_ani` |
| `exeToBatHandler` | wraps an EXE payload in a certutil batch script (`-----BEGIN PAYLOAD-----` block) | `handlers::exe_to_bat::ExeToBatHandler` |
| `generateBatchWrapper` | batch template with `%`-escaped `outExe` path and `${stripExt(name)}.bat` output name | internal `exe_to_bat::generate_batch_wrapper` |
| `bsonHandler` | converts JSON <-> BSON (BSON root must be an object; root arrays wrapped) | `handlers::bson::BsonHandler` |
| `bson` npm codec | `BSON.serialize` defaults (checkKeys=false, ignoreUndefined=true) and `BSON.deserialize` defaults (promoteValues, promoteLongs, no raw, no bsonRegExp) | internal to `handlers::bson`: `JsVal`, `parse_json`, `serialize_bson`, `deserialize_bson`, `json_from_bson` |
| `to_potential_dbref` / Decimal128 | BSON DBRef detection (requires plain `$ref` string + non-null `$id` + only `$ref`/`$id`/`$db`) and IEEE 754 decimal128 (BID) formatting | internal `handlers::bson::to_potential_dbref`, `decimal128_to_string` |
| `$convertArrayRoot` | wrapper key used so root JSON arrays can be serialized as BSON documents and unwrapped on the way back | `handlers::bson::ARRAY_ROOT_KEY` |
| `toonHandler` | converts JSON <-> TOON (`Text/toon`) using `@toon-format/toon` defaults | `handlers::toon::ToonHandler` |
| `@toon-format/toon` codec | default `encode`/`decode` (strict true, indentSize 2, comma delimiter); UTF-16 `JsString`, normalized `Val`, `FieldNode`, JS-like `parse_json`, encoder, scanner/parser/event builder | internal to `handlers::toon`: `value::{JsString, JsonValue, Val, FieldNode, normalize_value, stringify_value}`, `json::parse_json`, `encode::encode_toon`, `decode_scan::{Reader, Line}`, `decode_parse`, `decode::{EventBuilder, decode_toon}` |
| `ToonDecodeError` | decoder `SyntaxError` subclass with `Line N: ` prefix | `ConvertError::ToonDecodeError(String)` (`name() == "ToonDecodeError"`), `errors::toon_decode_error`; parser errors wrapped by `decode::with_line` |
| `json_quote` etc. | JS JSON helpers shared by handlers | `crate::js_json::{json_quote, js_ordered_entries, js_number_to_string, js_stringify_compact}` (used by `bson`, `minecraft_lang`) |
| `audio` (native handler; no upstream TS counterpart) | converts audio files (decode, mix/resample, re-encode) without system ffmpeg | `handlers::audio::AudioHandler` / `audio` (first handler in the registry) |
| audio formats | `m4a` (MPEG-4 Audio), `m4b` (MPEG-4 Audiobook, input only), `mp3`, `wav`, `flac`, `ogg`, `wma` (Windows Media Audio, `audio/x-ms-wma`) | `handlers::audio::{m4a_format, m4b_format, wma_format}` + shared `formats::{mp3,wav,flac,ogg}()`; order m4a, m4b, mp3, wav, flac, ogg, wma; WAV/FLAC `lossless()`; `lossy_options`/`lossless_options` |
| audio options | shared `audioBitrate` (8..=512 kbps, default 128), `sampleRate` (1000..=384000 + codec rate lists, nearest rate when omitted), `channels` (1..=8 and per-codec max, clamped when omitted) | `handlers::audio::{parse_integer_option, validate_options, nearest_rate, AudioSettings}`; all validation errors are `range_error` |
| audio decode/encode | Symphonia (MP3/M4A/M4B/FLAC/OGG/WAV) + own ASF glue around `oxideav-wma`; WAV (own RIFF), `rusty_flac`, `rusty_mp3`, `rusty_vorbis`+`ogg`, `rusty_aac`+`shiguredo_mp4`, `oxideav-wma` encoders | `handlers::audio::{decode_symphonia, parse_asf, decode_wma, encode_wav, encode_flac, encode_mp3, encode_ogg, encode_m4a, encode_wma, encode_audio, convert_bytes}` |
| WMA v1 gain workaround | `oxideav-wma` 0.0.6 omits ffmpeg's WMA v1 `sqrt(block_len/2)` MDCT normalisation; v1 decodes 1/32 at 44.1 kHz | `handlers::audio::decode_wma` post-scales tag `0x0160` streams by `sqrt(frame_length/2)` (512/1024/2048 by rate) |
| bundled WMA codec | modified MIT copy of OxideAV `oxideav-wma` 0.0.6 at `vendor/oxideav-wma`; upstream `LICENSE`, `README.md` and `CHANGELOG.md` kept | workspace path dependency `oxideav-wma`; its build `target/` and `Cargo.lock` are git-ignored |
| channel mix / resampler | mono mean downmix, mono->N duplicate, 0.70710678 fold for extra channels, zero-pad upmix; Hann-windowed sinc LUT (256 phases) | `handlers::audio::{sanitize, mix_channels, sinc, resample_kernel, resample, quantize, quantize_s16le_bytes}` |
| oracle fixture | golden JSON generated by running pristine TS under Node | `tests/fixtures/*-oracle.json`, tests in `tests/handlers_test.rs`, `tests/text_encoding_test.rs`, `tests/curani_exe_test.rs`, `tests/bson_test.rs`, `tests/toon_test.rs` |
| `convert-cli`, `convert-rs.exe` | native Rust CLI over `convert-core` replacing the Electron build | crate `convert-cli`, Cargo bin `convert-rs`; installed at `C:\Users\Mysticcc\.local\bin\convert-rs.exe` (not named `convert.exe`: Windows' system32 `convert.exe` shadows it on PATH) |
| `Registry` / `FormatChoice` | initialized handlers and their `(handler, format, mode)` choices | `convert_cli::registry::{Registry, FormatChoice}` (`handler_index`, `handler_name`, `format`; `identifier()`) |
| name resolution tiers | 0 identifier, 1 short name, 2 internal, 3 extension, 4 MIME, 5 loose substring (MIME media type only) | `convert_cli::resolve::{format_match_score, resolve_choices}` (best tier only; ties keep registry order) |
| `detect_matches` | UI `getMatchingFromFormats` equivalent: loose detection over from-choices, first handler per identifier | `convert_cli::resolve::detect_matches` |
| `Engine::search` / `Engine::convert` | list candidate routes / run `tryConvertByTraversing` over the ported handlers | `convert_cli::engine::{Engine, SearchRequest, ConvertRequest, FoundPath, SearchGroup}` |
| `target_accepts_settings` | pre-check that some last step can honour all chosen settings before the strict search | `convert_cli::engine::Engine::target_accepts_settings` (skips strict search with a trace line when false) |
| `MAX_PATH_ATTEMPTS` | maximum candidate paths one search phase may execute before giving up (1024) | `convert_cli::engine::MAX_PATH_ATTEMPTS` |
| `--strict-settings` | fail instead of relaxing settings when no route supports them all | CLI flag on `convert` |
| `--json`, exit codes | machine-readable result/error output; 0 ok, 1 runtime, 2 usage | `convert_cli::{run, CliError, ErrorKind}`; JSON errors `{ok:false,error,kind}` on stdout |
| Preact UI (`src/ui/**`, `src/main.ts`, `src/worker.ts`) | original browser interface | not ported as code; the native crate `convert-gui` mirrors its screens and behavior (ADR-016/ADR-017); no Electron/Node/browser |
| `convert-gui`, `convert-gui.exe` | native desktop GUI mirroring the "Convert to it!" web UI (ADR-017, supersedes ADR-016 layout) | crate `convert-gui`, Cargo bin `convert-gui`; `eframe 0.38`/`egui` + `rfd 0.18`; window "ConvertRS" 1280x900 (min 780x600); installed at `C:\Users\Mysticcc\.local\bin\convert-gui.exe` + `convert-gui.ico`; desktop shortcut `convert.lnk` opens it |
| `ConvertApp` | GUI state and screens | `convert_gui::app::ConvertApp` (`view: Upload|Pick`, `files`, `prev_selection`, `from_id`/`to_id`, `direction`, `show_all`, `search_input`/`search_term` + debounce, `categories`, `card_focus`, `panel_open`, `output_dir`, `overwrite`, `popup`, `run`, `hits`, `scroll_regions`, worker channel, deferred dialogs/opens) |
| `View` / `PopupKind` / `RunState` | screens, popup variants, conversion run states | `convert_gui::app::{View::{Upload, Pick}, PopupKind::{Invalid, Help, Settings}, RunState::{Running, Paused, Done, Error}}` |
| `Hit` / `Action` / `push_hit` | painted clickable regions and what they do; popups swallow clicks via `Noop` hits and `PopupDismiss` backdrop | `convert_gui::app::{Hit { rect, action, tooltip }, Action}`, `paint.rs` `push_hit(clip, rect, action, tooltip)` (paint order = hit priority); `hovered(pointer, clip, rect)` for hover/tooltips |
| `paint.rs` / `widgets.rs` / `icon.rs` | hand-painted GUI chrome, drawing helpers, vector icons/app icon | `convert-gui/src/app/paint.rs` (screens, popups, overlay, footer, stripes, `wrap_centered`), `widgets.rs` (`fill_stroke`, `soft_shadow`, `wrap_galley`, `truncated_*`, ...), `icon.rs` (`Icon`, `paint_icon`, `paint_logo`, `paint_file_icon`, `app_icon`) |
| `SEARCH_EDIT_ID` / `OUTPUT_EDIT_ID` | real egui `TextEdit`s placed after painting for search and output-folder inputs | `convert_gui::app::{SEARCH_EDIT_ID, OUTPUT_EDIT_ID}` (`"convert_search"`, `"convert_output"`), placed by `paint.rs::place_edits` |
| Format explorer catalog | original `FormatRanking.ts` + `FormatExplorer` logic over compiled handlers | `convert_gui::catalog::{Catalog, CatalogFormat, Direction, Detection, Popularity}`: 48 input / 35 target unique formats from 11 handlers (69 raw choices), embedded `assets/popularity.json`, `explorer_rows`, `detect_file`, `auto_select`, `format_matches_search`, `normalize_search_term` (9 unit tests) |
| `JobOptions` / `FileOutcome` / `OutputFile` | one GUI conversion run and its per-file result | `convert_gui::job::{JobOptions, FileOutcome, OutputFile, convert_one, WorkerMsg}` (headless, 5 unit tests); `free_output_path` implements `name (n).ext`; `format_size` renders `B/KB/MB/GB` |
| `Weight` / `Weight::index` / `wrap_centered` | embedded Inter 100..800 font families; centered wrapped text | `convert_gui::theme::{Weight, font, install_fonts}` (`Weight::index = weight/100 - 1`), `paint.rs::wrap_centered` (`job.halign = Align::Center`, callers pass `center.x`) |
| layout constants | original page metrics reproduced by the GUI | `paint.rs`: `FOOTER_H 28.0`, `HEADER_H 56.0`, `BAR_H 69.9`, `PANEL_W 320.0`; settings popup fixed 704x576 |
