<div align="center">

<img src="docs/assets/icon.png" alt="ConvertRS app icon" width="104" />

# ConvertRS — Native Rust Port

**Truly universal, on-device file converter — a native desktop app and CLI written in pure Rust.**

[![Latest release](https://img.shields.io/github/v/release/pepitopro123123/convert-rs?style=flat-square&label=release&color=2383e2)](https://github.com/pepitopro123123/convert-rs/releases/latest)
[![License](https://img.shields.io/badge/license-GPL--2.0--or--later-2ea043?style=flat-square)](LICENSE)
[![Rust edition](https://img.shields.io/badge/rust-edition%202024-dea584?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-0078D4?style=flat-square&logo=windows&logoColor=white)](#download)
[![Tests](https://img.shields.io/badge/tests-117%20passing-2ea043?style=flat-square)](#testing--verification)

<br />

<a href="https://github.com/pepitopro123123/convert-rs/releases/latest/download/convert-gui.exe"><img alt="Download ConvertRS for Windows (GUI)" src="https://img.shields.io/badge/Download_for_Windows-GUI-2383e2?style=for-the-badge&logo=windows&logoColor=white" height="36"></a>
<a href="#command-line-convert-rs"><img alt="CLI reference" src="https://img.shields.io/badge/CLI_reference-convert--rs-1f2328?style=for-the-badge" height="36"></a>

<sub>Recommended for most people: the desktop app, no installer. <a href="#download">Portable bundle and CLI downloads</a>.</sub>

<br /><br />

<img src="docs/screenshots/formats.png" alt="ConvertRS native desktop app showing the format explorer with 35 output formats" width="860" />

<sub>The native format explorer — every format shown is compiled into the application.</sub>

</div>

## Overview

This repository is **ConvertRS**, a native Rust port of [p2r3/convert](https://github.com/p2r3/convert). One conversion engine powers two front ends: **convert-gui**, a desktop application that mirrors the original "Convert to it!" screens and workflow, and **convert-rs**, a scriptable command-line converter.

This standalone repository is Rust-only. The original web app source is not included here — it remains upstream at [p2r3/convert](https://github.com/p2r3/convert) and runs at [convert.to.it](https://convert.to.it/).

**No Electron, no Node.js, no browser.** The interface is painted natively with [egui/eframe](https://github.com/emilk/egui), and format detection, route search, settings handling and every handler are implemented in Rust (the native PNG → WebP handler links the bundled libwebp encoder).

## Highlights

- **One engine, two front ends.** The desktop GUI and the CLI share the same format catalog, conversion graph and handlers.
- **Graph-powered conversions.** Routes can chain through intermediate formats — for example `TOON → JSON → BSON` or `ANI → CUR → ICO` — with dead-end fallback matching the original converter.
- **On-device by design.** Files are read and written locally; there is no server, upload step or external runtime to install.
- **Small, self-contained binaries.** Around 16 MB for the GUI and 7 MB for the CLI, with fonts embedded. No installer required.
- **Faithful to the original.** Behavior was ported from the TypeScript implementation and checked against recorded oracle fixtures for handlers, detection, traversal and GUI ranking logic.

## Download

**Most people should download [`convert-gui.exe`](https://github.com/pepitopro123123/convert-rs/releases/latest/download/convert-gui.exe).** It is the ConvertRS desktop app for Windows 10/11 x64: one executable, no installer and no admin prompt.

1. Download **`convert-gui.exe`**.
2. Double-click it. If Windows SmartScreen warns about an unknown publisher, choose **More info → Run anyway** (the executables are currently unsigned; verify the hash against `SHA256SUMS.txt` if you want).
3. Drop a file into the window, choose the output format and press **Convert**.

**Not sure which file to pick?** Choose `convert-gui.exe`. The other `.exe` in the release, `convert-rs.exe`, is the **command-line version** and does not open the desktop window.

| Download | File | What it is for |
| :-- | :-- | :-- |
| **Desktop app** *(recommended)* | [`convert-gui.exe`](https://github.com/pepitopro123123/convert-rs/releases/latest/download/convert-gui.exe) | The normal ConvertRS window. Single executable, no installation. |
| **Portable bundle** | [`convert-windows-x64.zip`](https://github.com/pepitopro123123/convert-rs/releases/latest/download/convert-windows-x64.zip) | GUI + CLI + icon + README + LICENSE in one folder, for offline use. |
| **Command line (CLI)** | [`convert-rs.exe`](https://github.com/pepitopro123123/convert-rs/releases/latest/download/convert-rs.exe) | Terminal and script usage only; double-clicking it does not open the GUI. |
| **App icon** *(optional)* | [`convert-gui.ico`](https://github.com/pepitopro123123/convert-rs/releases/latest/download/convert-gui.ico) | An icon for a desktop shortcut. |

[Browse all release files and checksums →](https://github.com/pepitopro123123/convert-rs/releases/latest)

<details>
<summary><strong>Versioned bundles, source archive and checksums</strong></summary>

- Each release uses a SemVer tag (`vX.Y.Z`) and also attaches a versioned portable bundle (`convert-vX.Y.Z-windows-x64.zip`), a Rust-only source archive (`convert-vX.Y.Z-sources.zip`) and `SHA256SUMS.txt` with the SHA-256 of every asset.
- `convert-windows-x64.zip` is a stable alias that always points to the latest portable bundle.
- Verify downloads with `Get-FileHash .\convert-gui.exe -Algorithm SHA256` against `SHA256SUMS.txt`.
- Keep the CLI binary named `convert-rs.exe`. Windows already ships `C:\Windows\System32\convert.exe`, which shadows a binary named `convert` on `PATH`.

</details>

## Desktop GUI

<p align="center">
  <img src="docs/screenshots/upload.png" alt="ConvertRS upload screen" width="49%">
  <img src="docs/screenshots/run.png" alt="ConvertRS finished conversion screen" width="49%">
</p>
<p align="center"><sub>Left: upload screen. Right: a finished conversion with its route and logs.</sub></p>

1. Run `convert-gui.exe`, then click the big box to pick one or more files, or drag and drop them onto the window. Files added in the same batch must share the same extension.
2. Confirm the auto-detected input format (or choose another one) and press **Next**.
3. Search, filter by category, or browse the ranked format grid, then pick the output format.
4. Press **Convert** and follow the progress, logs and per-step route (for example `TOON → JSON via toon → json`).
5. When it finishes, press **Save ...** to reveal the output file in Explorer. The settings panel (sliders icon, top right) lets you choose an output folder and select **Rename** (`name (1).ext`) or **Overwrite** when a file already exists.

Also included:

- **App settings** (gear icon): light/dark theme toggle, plus counts of the handlers and formats compiled into the current build.
- **Help & Info**: how-to steps, why on-device conversion matters, and a link to the original help video.
- **Formats**: an explorer of every format available in the current build.
- **Logs and errors**: failed conversions show the error and offer **Try again**; running conversions can be paused or discarded.

## Command line (`convert-rs`)

`convert-rs.exe` exposes the same conversion engine from a terminal:

```powershell
convert-rs convert sample.toon --to json
convert-rs convert sample.toon --to bson --output out
convert-rs search sample.toon --to bson
convert-rs detect sample.toon
convert-rs list formats --available
convert-rs list handlers
convert-rs --help
```

Example output — the second command reaches BSON through an automatic intermediate step:

```text
> convert-rs convert sample.toon --to json
via toon -> json
wrote .\sample.json (25 bytes)

> convert-rs convert sample.toon --to bson --output out
via toon -> json -> bson
wrote out\sample.bson (30 bytes)
```

| Command | Purpose |
| :-- | :-- |
| `convert-rs convert <files...> --to <format>` | Run a conversion and write the outputs |
| `convert-rs search <files...> --to <format>` | List candidate conversion routes without running them |
| `convert-rs detect <files...>` | Show which input formats a file matches |
| `convert-rs list formats [--available] [--category <cat>]` | List known formats or formats available in this build |
| `convert-rs list handlers` | List the compiled-in handlers |
| `convert-rs help` / `version` | Show help or the version |

`convert` accepts `--from`, `--handler`, `--mime`, `-o`/`--output`, `--set key=value`, `--simple`, `--strict-settings`, `--overwrite`, `--debug` and `--json`; run `convert-rs <command> --help` for details. Data commands support `--json`. Exit codes are `0` on success, `1` on a runtime error and `2` on a usage error.

## Supported formats

The current build compiles **11 handlers**, giving **48 input formats** and **35 output formats** after deduplicating by format identifier. Conversions can chain steps through the handler graph to reach a target format.

| Handler | Converts | Details |
| :-- | :-- | :-- |
| `audio` | M4A, M4B, MP3, WAV, FLAC, OGG, WMA | Native pure-Rust audio conversion: decodes with Symphonia plus own ASF/WMA glue over `oxideav-wma`, and encodes WAV, FLAC, MP3, OGG Vorbis, M4A and WMA. Shared `audioBitrate` (8–512 kbps, default 128), `sampleRate` and `channels` options; M4B is input-only. |
| `bson` | JSON ↔ BSON | Pure-Rust BSON serialization and deserialization, including extended types such as Decimal128, Date, DBRef, UUID and `$convertArrayRoot`. |
| `curani` | ANI, CUR, ICO | Windows animated cursors and icons with all nine conversion paths, including multi-step fallbacks such as `ANI → CUR → ICO`. |
| `exeToBat` | EXE → Windows batch | Emits a self-extracting `.bat` wrapper with a Base64 payload decoded through `certutil`. |
| `htmlEmbed` | PNG, JPEG, WebP, GIF, SVG, plain text, MP4, MP3 → HTML | Packages media as a single self-contained HTML file. |
| `minecraftLang` | JSON ↔ Minecraft `.lang` | Preserves JavaScript property order when converting language files. |
| `pngWebp` | PNG → WebP | Native handler: decodes PNG in Rust and encodes lossy WebP with libwebp. Uses the shared `quality` setting (1–100, default 80); opaque images drop alpha and transparent ones emit RGBA. |
| `textEncoding` | Plain-text encodings | Includes UTF-8 (with or without BOM), UTF-16 LE/BE, UTF-32 LE/BE, UTF-1, UTF-7, UTF-8-Mod and UTF-EBCDIC, plus a generic text format. |
| `textToSource` | Plain text → source code | Emits Python, JavaScript, C, C++, Go, Windows batch, shell, C# or Rust source containing the input text. |
| `toon` | JSON ↔ TOON | Token-Oriented Object Notation encoder and decoder with strict defaults and line-numbered diagnostics. |
| `wavebreak` | Raw PCM → WAV | 18 raw sample layouts: 8/16/24/32-bit integer and 32/64-bit float, little- and big-endian. |

The original web app offers many more handlers, including browser/WASM- and npm-bound ones. Porting status, verified behaviors and known gaps are tracked in [`HANDOFF.md`](HANDOFF.md). The format explorer and CLI catalog update automatically when handlers are registered in `convert-cli`.

## Benchmarks

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/benchmarks-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/benchmarks-light.png">
    <img src="docs/assets/benchmarks-light.png" alt="Benchmark chart: ConvertRS is faster than the original TypeScript handlers in all 11 scenarios, from 1.05x on ICO to CUR to 5.66x on Text to Rust source." width="860">
  </picture>
</p>

**ConvertRS is faster in all 11 scenarios** — from 1.05× on ICO → CUR to 5.66× on Text → Rust source — and all 11 outputs are byte-identical (SHA-256) between the two engines.

These are **handler-only** medians from one machine (Windows 11 x64, AMD Ryzen 7 5700X, Rust 1.100.0, Bun 1.5.0): process startup, format detection, graph search, disk I/O, GUI rendering and the original web app's worker/comlink messaging are excluded, and the original TypeScript handlers run on Bun's JavaScriptCore JIT without browser overhead. Treat them as a comparison of the current conversion kernels, not end-to-end app latency. Raw samples, environment metadata, output sizes and SHA-256 hashes are in [`benchmarks/results/2026-12-21-windows-x64.json`](benchmarks/results/2026-12-21-windows-x64.json); methodology and reproduction steps are in [`benchmarks/README.md`](benchmarks/README.md).

<details>
<summary><strong>Exact numbers and full benchmark table</strong></summary>

ConvertRS was benchmarked against the original TypeScript handlers from [`p2r3/convert`](https://github.com/p2r3/convert) at commit `1546255`. Each engine runs its handler in-process on the same deterministic in-memory input: the Rust handler `do_convert` through [`convert-core/examples/bench_handler.rs`](convert-core/examples/bench_handler.rs), and the upstream `doConvert` under Bun 1.5.0. After 3 warmup runs, each scenario records 15 timed conversions and reports the median. Both engines must produce byte-identical output (verified with SHA-256) or the benchmark fails.

| Conversion | Handler | Input | Original TS (ms) | ConvertRS (ms) | Speedup |
| :-- | :-- | :-- | --: | --: | --: |
| JSON → TOON | `toon` | `records.json` (1.95 MiB) | 20.03 | 16.18 | 1.24× |
| TOON → JSON | `toon` | `records.toon` (1.25 MiB) | 77.18 | 31.31 | 2.46× |
| JSON → BSON | `bson` | `records.json` (1.95 MiB) | 11.62 | 3.49 | 3.33× |
| BSON → JSON | `bson` | `records.bson` (2.00 MiB) | 24.63 | 6.04 | 4.08× |
| UTF-8 text → UTF-16 LE | `textEncoding` | `text.txt` (2.00 MiB) | 17.54 | 3.38 | 5.20× |
| Text → Rust source | `textToSource` | `source.txt` (1.00 MiB) | 21.74 | 3.84 | 5.66× |
| JSON → Minecraft `.lang` | `minecraftLang` | `lang.json` (1.68 MiB) | 6.72 | 3.53 | 1.90× |
| PNG → HTML embed | `htmlEmbed` | `image.png` (4.00 MiB) | 1.29 | 0.35 | 3.73× |
| EXE → batch wrapper | `exeToBat` | `tool.exe` (3.00 MiB) | 1.05 | 0.26 | 4.07× |
| PCM s16le → WAV | `wavebreak` | `audio.s16le` (16.00 MiB) | 2.60 | 0.66 | 3.92× |
| ICO → CUR | `curani` | `icon.ico` (2.00 MiB) | 0.09 | 0.08 | 1.05× |

Speedup is original time divided by ConvertRS time; above 1× means ConvertRS is faster. ICO → CUR is the closest at 1.05×, where both sides are dominated by copying the 2 MiB output buffer. The charts in the README are rendered from this recorded JSON with [`benchmarks/render_chart.py`](benchmarks/render_chart.py).

</details>

## Architecture

```text
convert/
├── convert-core/   Core library: format catalog, settings and options, MIME normalization,
│                   format detection, traversal graph, priority queue, 11 handlers, LZH codec,
│                   benchmark handler example
├── convert-cli/    convert-rs: handler registry, format resolver, conversion engine,
│                   text/JSON output, integration tests
├── convert-gui/    Native desktop app (egui/eframe 0.38 + rfd 0.18): hand-painted UI,
│                   format catalog and ranking, worker pipeline, embedded Inter fonts
├── settings-rs/    Verification crate for the original Settings.ts semantics with recorded
│                   cases (separate excluded crate, not part of the default workspace tests)
├── benchmarks/     Handler benchmark harness, methodology and recorded results
├── scripts/        Release packaging (package-release.ps1) and porting-time data generators
├── vendor/oxideav-wma/  Bundled MIT-licensed `oxideav-wma` 0.0.6 WMA codec (modified; upstream LICENSE/README/CHANGELOG retained)
├── docs/           README assets and application screenshots
├── DECISIONS.md    Architecture decision records (ADR-001..ADR-022)
├── HANDOFF.md      Status, verification evidence, next steps and gotchas
├── MAP.md          Source-to-Rust mapping per module
└── GLOSSARY.md     Glossary of original and Rust names
```

**How a conversion runs**

1. **Resolve candidates.** The input format is detected from the file name, extension, MIME hint or an explicit `--from` override; target formats accept identifiers, short names, internal names, extensions or MIME types.
2. **Search the graph.** The traversal graph looks for the lowest-cost chain of handlers from source to target. When settings are present, a strict search runs first and the engine falls back to a relaxed search if no path honors every option.
3. **Execute and recover.** Each step runs synchronously on in-memory data. If a path fails, its executed prefix becomes a graph dead end and the search retries, turning direct refusals into multi-step routes.
4. **Write outputs.** Results go to the chosen folder (or next to the input), honoring overwrite protection and auto-renaming. The GUI reports per-step progress and logs on a worker thread.

## Build from source

Requires a recent stable [Rust toolchain](https://rustup.rs/) with Rust 2024 edition support and a Windows x64 environment.

```powershell
git clone https://github.com/pepitopro123123/convert-rs.git
cd convert-rs
cargo build --release --workspace
cargo test --workspace --no-fail-fast
```

The release binaries are written to `target\release\convert-gui.exe` and `target\release\convert-rs.exe`.

### Release packaging

Release assets are reproducible with [`scripts/package-release.ps1`](scripts/package-release.ps1). It builds the workspace (unless `-SkipBuild` is passed), writes the two executables and icon, creates the versioned portable bundle plus stable alias, generates the Rust-only source archive from the release tag with `git archive`, and writes `SHA256SUMS.txt`:

```powershell
# build from source, then package target\release
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-release.ps1 -Version 0.1.0

# or package the already installed binaries in %USERPROFILE%\.local\bin
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\package-release.ps1 -Version 0.1.0 -SkipBuild
```

Assets are written to `target\release-assets\v0.1.0\`:

```text
convert-gui.exe
convert-rs.exe
convert-gui.ico
convert-v0.1.0-windows-x64.zip
convert-windows-x64.zip
convert-v0.1.0-sources.zip
SHA256SUMS.txt
```

## Testing & verification

The workspace test suite has **117 tests** and passes from the clean Rust-only tree:

```powershell
cargo test --workspace --no-fail-fast
```

| Suite | Tests | Coverage |
| :-- | --: | :-- |
| `convert-cli` integration | 13 | Convert, search, detect, lists, settings, PNG → WebP, errors, output handling |
| `convert-core` unit | 34 | Core API, formats, settings, detection, priority queue, traversal graph |
| `audio` | 18 | Fixture decode, format encode/decode round trips, options and boundaries, channel mixing, resampling, errors |
| Handler integration | 4 | Recorded oracle cases across handlers |
| `pngWebp` | 7 | PNG variants (RGBA, RGB, grayscale), quality setting, alpha handling, errors |
| `lzh` codec | 8 | LZH decoding and encoding fixtures |
| `textEncoding` | 1 | 293 oracle cases |
| `curani` + `exeToBat` | 1 | 116 oracle cases |
| `bson` | 2 | 210 oracle cases and malformed-input checks |
| `toon` | 3 | 605 oracle cases, malformed input and MIME errors |
| Traversal graph | 11 | Search cost and candidate ordering |
| `convert-gui` unit | 15 | Catalog counts, detection, search, ranking, job pipeline, orange brand icon |
| **Total** | **117** | |

Fixtures under `convert-core/tests/fixtures/` were generated from the original TypeScript oracles (and with ffmpeg 9.1 for the `audio` handler) and kept as read-only evidence. The separate `settings-rs` crate records its own 503-case verification gate.

## Known limitations

- **Partial handler coverage.** Eleven handlers are compiled in: the nine ported from upstream plus the native `pngWebp` and `audio` handlers. The upstream web app has additional handlers that depend on browser/WASM or npm-only packages; those are not part of this build yet.
- **Audio codec limits.** AAC decoding in Symphonia supports mono and stereo only, so multichannel AAC (M4A/M4B) inputs with more than two channels are rejected; the handler can still encode 6-channel M4A. MP3 and WMA outputs are limited to two channels (more channels are folded down by default), while WAV/FLAC/OGG support up to eight. WMA decoding of WMA v1 streams assumes fixed block sizes and scales v1 output by `sqrt(frame_length/2)` to compensate for a missing normalisation in `oxideav-wma` 0.0.6; decoded WMA keeps the codec lead-in latency instead of trimming it.
- **Unsigned Windows binaries.** Builds currently target Windows x64 only and are not code-signed, so SmartScreen may warn on first launch.
- **Same-extension batches.** Files added to one GUI conversion batch must share the same extension.
- **CLI naming.** The binary is named `convert-rs.exe` to avoid colliding with Windows' built-in `convert.exe`.

## Documentation

| Document | What it covers |
| :-- | :-- |
| [`HANDOFF.md`](HANDOFF.md) | Current port status, verified behavior, next steps and gotchas |
| [`DECISIONS.md`](DECISIONS.md) | Architecture decision records (ADR-001..ADR-022) |
| [`MAP.md`](MAP.md) | Mapping from original TypeScript modules to Rust crates and tests |
| [`GLOSSARY.md`](GLOSSARY.md) | Original and Rust terminology |
| [`benchmarks/README.md`](benchmarks/README.md) | Handler benchmark methodology, recorded environment and reproduction steps |

## Contributing

Issues and pull requests are welcome in this repository:

- **Bugs and questions:** open an [issue](https://github.com/pepitopro123123/convert-rs/issues) with what you ran, what you expected and what happened, including the input format, target format and any error text.
- **Pull requests:** fork the repository, branch from `master`, and open a PR against `pepitopro123123/convert-rs:master` with a short description of the change and how you tested it. For larger changes, please open an issue first.

This repository is focused on the native Rust port. If you want to contribute a handler to the original web app, please do that upstream at [p2r3/convert](https://github.com/p2r3/convert).

## Star History

<a href="https://www.star-history.com/#pepitopro123123/convert-rs&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=pepitopro123123/convert-rs&type=Date&theme=dark" />
    <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=pepitopro123123/convert-rs&type=Date" />
    <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=pepitopro123123/convert-rs&type=Date" />
  </picture>
</a>

## Credits & license

- Original **Convert to it!** by [p2r3](https://github.com/p2r3) and contributors: [p2r3/convert](https://github.com/p2r3/convert) and [convert.to.it](https://convert.to.it/).
- Native Rust port, desktop GUI and CLI: code and documentation in this repository.
- License: [GPL-2.0-or-later](LICENSE), same as the original project.
- Embedded Inter fonts are © The Inter Project Authors, licensed under the SIL Open Font License 1.1 (see [`convert-gui/assets/Inter-LICENSE.txt`](convert-gui/assets/Inter-LICENSE.txt)).
- The `audio` handler uses third-party crates under GPL-compatible licenses: Symphonia (MPL-2.0), `rusty_aac`/`rusty_flac`/`rusty_mp3`/`rusty_vorbis` and `shiguredo_mp4` (Apache-2.0), `ogg` (BSD-3-Clause), and `oxideav-wma`/`oxideav-core` (MIT). WMA uses a bundled, modified copy of `oxideav-wma` 0.0.6 at [`vendor/oxideav-wma`](vendor/oxideav-wma); its upstream `LICENSE`, `README.md` and `CHANGELOG.md` are retained in that directory.

<div align="center">
<sub>Built with Rust, egui/eframe and rfd. Original "Convert to it!" by p2r3 and contributors.</sub>
</div>
