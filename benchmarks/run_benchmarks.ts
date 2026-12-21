// Comparison benchmark: ConvertRS handlers (Rust, in-process example binary) vs the
// original p2r3/convert TypeScript handlers (executed in Bun, in-process).
//
// Usage (run with Bun from the repository root):
//   bun benchmarks/run_benchmarks.ts --upstream <path to p2r3/convert checkout> \
//       [--rust-bench target/release/examples/bench_handler.exe] \
//       [--workdir <temp dir>] [--reps 7] [--warmup 1] [--quick] [--json <file>]
//
// Both sides receive the same deterministic synthetic input bytes in memory and measure
// only `handler.doConvert` (no process startup, graph search, file output, UI or worker
// overhead). Outputs are compared by SHA-256.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");

type Args = Record<string, string | boolean>;
function parseArgs(argv: string[]): Args {
  const args: Args = {};
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (!arg.startsWith("--")) throw new Error(`unexpected argument: ${arg}`);
    const key = arg.slice(2);
    if (key === "quick") {
      args[key] = true;
    } else {
      const value = argv[++i];
      if (value === undefined) throw new Error(`missing value for --${key}`);
      args[key] = value;
    }
  }
  return args;
}

const cliArgs = parseArgs(process.argv.slice(2));
const quick = cliArgs.quick === true;
const reps = Number(cliArgs.reps ?? (quick ? 1 : 15));
const warmup = Number(cliArgs.warmup ?? (quick ? 1 : 3));
const upstreamRoot = resolve(String(cliArgs.upstream ?? ""));
const rustBench = resolve(
  String(cliArgs["rust-bench"] ?? join(repoRoot, "target", "release", "examples", "bench_handler.exe")),
);
const workdir = resolve(String(cliArgs.workdir ?? join(os.tmpdir(), "convertrs-bench")));
const inputsDir = join(workdir, "inputs");
const outputsDir = join(workdir, "outputs");

function fail(message: string): never {
  console.error(`benchmark error: ${message}`);
  process.exit(1);
}

if (!cliArgs.upstream) {
  fail("--upstream <path to a p2r3/convert checkout> is required");
}
if (!existsSync(join(upstreamRoot, "src", "handlers", "toon.ts"))) {
  fail(`--upstream does not look like a p2r3/convert checkout: ${upstreamRoot}`);
}
if (!existsSync(rustBench)) {
  fail(
    `Rust benchmark binary not found: ${rustBench}\n` +
      "build it with: cargo build --release -p convert-cli --example bench_handler",
  );
}

// ---------------------------------------------------------------------------
// Deterministic synthetic inputs
// ---------------------------------------------------------------------------

const SCALE = quick ? 0.004 : 1;

function mulberry32(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function randomBytes(seed: number, length: number): Uint8Array {
  const out = new Uint8Array(length);
  const words = new Uint32Array(out.buffer, 0, Math.floor(length / 4));
  let state = seed >>> 0 || 1;
  for (let i = 0; i < words.length; i++) {
    state ^= state << 13;
    state >>>= 0;
    state ^= state >>> 17;
    state ^= state << 5;
    state >>>= 0;
    words[i] = state;
  }
  for (let i = words.length * 4; i < length; i++) {
    state ^= state << 13;
    state >>>= 0;
    state ^= state >>> 17;
    state ^= state << 5;
    state >>>= 0;
    out[i] = state & 0xff;
  }
  return out;
}

function scaled(full: number, minimum: number): number {
  return Math.max(minimum, Math.round(full * SCALE));
}

function makeRecordsJson(rowCount: number): Uint8Array {
  const rng = mulberry32(0x5eed1234);
  const categories = ["books", "electronics", "garden", "toys", "kitchen", "sports", "music", "office"];
  const adjectives = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet"];
  const rows = [];
  for (let i = 0; i < rowCount; i++) {
    rows.push({
      id: i,
      sku: `SKU-${String(i).padStart(6, "0")}`,
      name: `Item ${i} ${adjectives[i % adjectives.length]}`,
      category: categories[i % categories.length],
      price: Math.round((5 + rng() * 495) * 100) / 100,
      stock: Math.floor(rng() * 5000),
      active: i % 3 !== 0,
      score: Math.round(rng() * 1000) / 10,
      tag: `group-${i % 37}`,
      description: `Generated row ${i} for the ConvertRS benchmark dataset with some repeated descriptive text.`,
    });
  }
  const doc = { dataset: "convertrs-bench", version: 1, rows };
  return new TextEncoder().encode(JSON.stringify(doc));
}

function makeLangJson(entryCount: number): Uint8Array {
  const words = ["stone", "grass", "diamond", "pickaxe", "village", "portal", "creeper", "torch", "chest", "water"];
  const obj: Record<string, string> = {};
  for (let i = 0; i < entryCount; i++) {
    obj[`menu.generated.entry.${String(i).padStart(5, "0")}`] =
      `Label entry ${i} for ${words[i % words.length]} and ${words[(i * 7) % words.length]}`;
  }
  return new TextEncoder().encode(JSON.stringify(obj));
}

function makeRepeatedText(lines: string[], targetBytes: number): Uint8Array {
  const chunks: string[] = [];
  let bytes = 0;
  let i = 0;
  while (bytes < targetBytes) {
    const line = lines[i % lines.length] + "\n";
    chunks.push(line);
    bytes += Buffer.byteLength(line, "utf8");
    i++;
  }
  return new TextEncoder().encode(chunks.join(""));
}

function makeText(): Uint8Array {
  return makeRepeatedText(
    [
      "The quick brown fox jumps over the lazy dog. 0123456789",
      "Café naïve résumé — déjà vu; all ASCII punctuation stays.",
      "日本語のテキストと中文文本，以及한국어 문장입니다.",
      "Кириллица и ελληνικό κείμενο δοκιμής.",
      "Emoji markers: 🚀 ✨ 🎉 — surrogate pairs in UTF-16.",
      'Tabs\tand "quotes" plus backslashes \\ are preserved.',
    ],
    scaled(2 * 1024 * 1024, 1024),
  );
}

function makeSourceText(): Uint8Array {
  return makeRepeatedText(
    [
      "plain line with words",
      'double "quotes" and single \'quotes\'',
      "backslashes \\ and \\\\ pairs",
      "percent % signs and cmd chars ^ & | < > %",
      'tabs\tand unicode 日本語 café 🚀, backtick ` and ${template} braces',
      "control \u0001 \u0007 \u001b \u007f markers",
      "carriage return line end\r",
    ],
    scaled(1 * 1024 * 1024, 512),
  );
}

function makePng(): Uint8Array {
  const bytes = randomBytes(0x0a11ce, scaled(4 * 1024 * 1024, 8192));
  bytes.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a], 0);
  return bytes;
}

function makeExe(): Uint8Array {
  const bytes = randomBytes(0x0e0e0e, scaled(3 * 1024 * 1024, 6144));
  bytes.set([0x4d, 0x5a], 0);
  return bytes;
}

function makeIco(): Uint8Array {
  const bytes = randomBytes(0x1c0101, scaled(2 * 1024 * 1024, 4096));
  bytes.fill(0, 0, 6);
  bytes[2] = 1; // type: icon
  bytes[4] = 1; // one image
  return bytes;
}

function makePcm(): Uint8Array {
  return randomBytes(0x0a0d10, scaled(16 * 1024 * 1024, 32768));
}

if (existsSync(workdir)) rmSync(workdir, { recursive: true, force: true });
mkdirSync(inputsDir, { recursive: true });
mkdirSync(outputsDir, { recursive: true });

const generated: Record<string, Uint8Array> = {
  "records.json": makeRecordsJson(scaled(8000, 40)),
  "lang.json": makeLangJson(scaled(25000, 40)),
  "text.txt": makeText(),
  "source.txt": makeSourceText(),
  "image.png": makePng(),
  "tool.exe": makeExe(),
  "icon.ico": makeIco(),
  "audio.s16le": makePcm(),
};
for (const [name, bytes] of Object.entries(generated)) {
  writeFileSync(join(inputsDir, name), bytes);
}

// ---------------------------------------------------------------------------
// Scenarios (one or more per ported handler)
// ---------------------------------------------------------------------------

type Scenario = {
  id: string;
  title: string;
  handler: string;
  handlerFile: string;
  from: string;
  to: string;
  input: string;
};

const scenarios: Scenario[] = [
  { id: "toon-encode", title: "JSON → TOON", handler: "toon", handlerFile: "handlers/toon.ts", from: "json", to: "toon", input: "records.json" },
  { id: "toon-decode", title: "TOON → JSON", handler: "toon", handlerFile: "handlers/toon.ts", from: "toon", to: "json", input: "records.toon" },
  { id: "bson-encode", title: "JSON → BSON", handler: "bson", handlerFile: "handlers/bson.ts", from: "json", to: "bson", input: "records.json" },
  { id: "bson-decode", title: "BSON → JSON", handler: "bson", handlerFile: "handlers/bson.ts", from: "bson", to: "json", input: "records.bson" },
  { id: "text-encoding-utf16le", title: "UTF-8 text → UTF-16 LE", handler: "textEncoding", handlerFile: "handlers/textEncoding.ts", from: "txt", to: "utf16le", input: "text.txt" },
  { id: "text-to-source-rust", title: "Text → Rust source", handler: "textToSource", handlerFile: "handlers/textToSource.ts", from: "txt", to: "rs", input: "source.txt" },
  { id: "minecraft-lang-encode", title: "JSON → Minecraft .lang", handler: "minecraftLang", handlerFile: "handlers/minecraftLang.ts", from: "json", to: "minecraft-lang", input: "lang.json" },
  { id: "html-embed-png", title: "PNG → HTML (base64 embed)", handler: "htmlEmbed", handlerFile: "handlers/htmlEmbed.ts", from: "png", to: "html", input: "image.png" },
  { id: "exe-to-bat", title: "EXE → batch wrapper", handler: "exeToBat", handlerFile: "handlers/exeToBat.ts", from: "exe", to: "bat", input: "tool.exe" },
  { id: "wavebreak-s16le", title: "PCM s16le → WAV", handler: "wavebreak", handlerFile: "handlers/wavebreak.ts", from: "s16le", to: "wav", input: "audio.s16le" },
  { id: "curani-ico-cur", title: "ICO → CUR", handler: "curani", handlerFile: "handlers/curani.ts", from: "ico", to: "cur", input: "icon.ico" },
];

// ---------------------------------------------------------------------------
// Upstream TypeScript handlers (loaded from the p2r3/convert checkout)
// ---------------------------------------------------------------------------

type TsFormat = { internal: string; name: string; format: string; extension: string; mime: string };
type TsHandler = {
  name: string;
  supportedFormats: TsFormat[];
  ready: boolean;
  init(): Promise<void>;
  doConvert(
    files: { name: string; bytes: Uint8Array }[],
    inputFormat: TsFormat,
    outputFormat: TsFormat,
  ): Promise<{ name: string; bytes: Uint8Array }[]>;
};

const handlerCache = new Map<string, TsHandler>();
async function loadHandler(scenario: Scenario): Promise<TsHandler> {
  const existing = handlerCache.get(scenario.handlerFile);
  if (existing) return existing;
  const module = await import(pathToFileURL(join(upstreamRoot, "src", scenario.handlerFile)).href);
  const handler = new module.default() as TsHandler;
  if (!handler.ready) await handler.init();
  if (handler.name !== scenario.handler) {
    throw new Error(`handler name mismatch for ${scenario.handlerFile}: ${handler.name}`);
  }
  handlerCache.set(scenario.handlerFile, handler);
  return handler;
}

function findFormat(handler: TsHandler, internal: string, field: "in" | "out"): TsFormat {
  const format = handler.supportedFormats.find((f) => f.internal === internal);
  if (!format) throw new Error(`format ${internal} not found on handler ${handler.name}`);
  if (field === "in" && !(format as any).from) throw new Error(`${internal} is not a from format`);
  if (field === "out" && !(format as any).to) throw new Error(`${internal} is not a to format`);
  return format;
}

// Prepare derived inputs (TOON and BSON) with the upstream encoders.
{
  const records = new Uint8Array(readFileSync(join(inputsDir, "records.json")));
  for (const [id, scenario, outputName] of [
    ["toon", scenarios.find((s) => s.id === "toon-encode")!, "records.toon"],
    ["bson", scenarios.find((s) => s.id === "bson-encode")!, "records.bson"],
  ] as const) {
    const handler = await loadHandler(scenario);
    const inFmt = findFormat(handler, scenario.from, "in");
    const outFmt = findFormat(handler, scenario.to, "out");
    const result = await handler.doConvert([{ name: "records.json", bytes: records }], inFmt, outFmt);
    if (!result.length) throw new Error(`failed to prepare ${id} input`);
    const bytes = new Uint8Array(result[0].bytes);
    writeFileSync(join(inputsDir, outputName), bytes);
    generated[outputName] = bytes;
  }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

const sha256 = (bytes: Uint8Array | string) => createHash("sha256").update(bytes).digest("hex");

function median(values: number[]): number {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

function mean(values: number[]): number {
  return values.reduce((sum, value) => sum + value, 0) / values.length;
}

function round(value: number, digits = 3): number {
  const factor = 10 ** digits;
  return Math.round(value * factor) / factor;
}

function commandOutput(command: string, args: string[]): string | undefined {
  const result = spawnSync(command, args, { encoding: "utf8" });
  if (result.status !== 0) return undefined;
  return (result.stdout ?? "").trim();
}

// ---------------------------------------------------------------------------
// Benchmark loop
// ---------------------------------------------------------------------------

type ScenarioResult = {
  id: string;
  title: string;
  handler: string;
  from: string;
  to: string;
  inputFile: string;
  inputBytes: number;
  outputName: string;
  upstream: {
    samplesMs: number[];
    medianMs: number;
    minMs: number;
    meanMs: number;
    outputBytes: number;
    outputSha256: string;
  };
  convertRs: {
    samplesMs: number[];
    medianMs: number;
    minMs: number;
    meanMs: number;
    outputBytes: number;
    outputSha256: string;
  };
  speedup: number;
  outputsMatch: boolean;
};

const results: ScenarioResult[] = [];

for (const scenario of scenarios) {
  const inputPath = join(inputsDir, scenario.input);
  const inputBytes = new Uint8Array(readFileSync(inputPath));
  const handler = await loadHandler(scenario);
  const inFmt = findFormat(handler, scenario.from, "in");
  const outFmt = findFormat(handler, scenario.to, "out");

  // --- upstream TypeScript handler, in-process ---
  let upstreamOut: { name: string; bytes: Uint8Array } | undefined;
  for (let i = 0; i < warmup; i++) {
    const warm = await handler.doConvert([{ name: scenario.input, bytes: inputBytes }], inFmt, outFmt);
    if (!warm.length) throw new Error(`${scenario.id}: upstream warmup returned no files`);
  }
  const upstreamSamples: number[] = [];
  for (let i = 0; i < reps; i++) {
    const started = performance.now();
    const converted = await handler.doConvert([{ name: scenario.input, bytes: inputBytes }], inFmt, outFmt);
    const elapsed = performance.now() - started;
    if (!converted.length || !converted[0].bytes.length) {
      throw new Error(`${scenario.id}: upstream conversion returned no bytes`);
    }
    upstreamSamples.push(elapsed);
    upstreamOut = { name: converted[0].name, bytes: new Uint8Array(converted[0].bytes) };
  }
  if (!upstreamOut) throw new Error(`${scenario.id}: no upstream output`);

  // --- ConvertRS handler, in-process Rust example binary ---
  const rustOutputPath = join(outputsDir, `${scenario.id}.out`);
  rmSync(rustOutputPath, { force: true });
  const rustRun = spawnSync(
    rustBench,
    [
      scenario.handler,
      scenario.from,
      scenario.to,
      inputPath,
      String(reps),
      rustOutputPath,
      String(warmup),
    ],
    { encoding: "utf8" },
  );
  if (rustRun.status !== 0) {
    throw new Error(
      `${scenario.id}: ConvertRS benchmark failed (exit ${rustRun.status})\n${rustRun.stderr ?? ""}`,
    );
  }
  const rustJson = JSON.parse((rustRun.stdout ?? "").trim()) as { samplesMs: number[] };
  const rustOut = new Uint8Array(readFileSync(rustOutputPath));
  const rustSamples = rustJson.samplesMs;
  if (rustSamples.length !== reps) throw new Error(`${scenario.id}: unexpected Rust sample count`);

  const upstreamSha = sha256(upstreamOut.bytes);
  const rustSha = sha256(rustOut);
  const outputsMatch = upstreamSha === rustSha;
  const upstreamMedian = median(upstreamSamples);
  const rustMedian = median(rustSamples);

  const result: ScenarioResult = {
    id: scenario.id,
    title: scenario.title,
    handler: scenario.handler,
    from: scenario.from,
    to: scenario.to,
    inputFile: scenario.input,
    inputBytes: inputBytes.length,
    outputName: upstreamOut.name,
    upstream: {
      samplesMs: upstreamSamples.map((v) => round(v)),
      medianMs: round(upstreamMedian),
      minMs: round(Math.min(...upstreamSamples)),
      meanMs: round(mean(upstreamSamples)),
      outputBytes: upstreamOut.bytes.length,
      outputSha256: upstreamSha,
    },
    convertRs: {
      samplesMs: rustSamples.map((v) => round(v)),
      medianMs: round(rustMedian),
      minMs: round(Math.min(...rustSamples)),
      meanMs: round(mean(rustSamples)),
      outputBytes: rustOut.length,
      outputSha256: rustSha,
    },
    speedup: round(upstreamMedian / rustMedian, 2),
    outputsMatch,
  };
  results.push(result);

  console.log(
    `${scenario.id.padEnd(24)} ${(inputBytes.length / 1048576).toFixed(2).padStart(7)} MiB  ` +
      `TS ${upstreamMedian.toFixed(2).padStart(8)} ms  Rust ${rustMedian.toFixed(2).padStart(8)} ms  ` +
      `${result.speedup.toFixed(2).padStart(6)}x  match=${outputsMatch ? "yes" : "NO"}`,
  );
}

// ---------------------------------------------------------------------------
// Summary document
// ---------------------------------------------------------------------------

const rustc =
  commandOutput("rustc", ["--version"]) ??
  commandOutput(join(os.homedir(), ".cargo", "bin", "rustc.exe"), ["--version"]) ??
  "unknown";
const upstreamCommit = commandOutput("git", ["-C", upstreamRoot, "rev-parse", "HEAD"]) ?? "unknown";
const repoCommit = commandOutput("git", ["-C", repoRoot, "rev-parse", "HEAD"]) ?? "unknown";
const repoStatus = commandOutput("git", ["-C", repoRoot, "status", "--porcelain"]) ?? "";
const cpu = os.cpus()[0]?.model ?? "unknown";

const document = {
  generatedAt: new Date().toISOString(),
  environment: {
    os: `${os.type()} ${os.release()} (${os.version()})`,
    platform: process.platform,
    arch: process.arch,
    cpu,
    logicalCores: os.cpus().length,
    memoryGiB: round(os.totalmem() / 1024 ** 3, 1),
    bun: process.versions.bun,
    rustc,
    upstream: { path: upstreamRoot, commit: upstreamCommit },
    convertRs: { commit: repoCommit, dirty: repoStatus.length > 0 },
  },
  settings: { reps, warmup, quick },
  scenarios: results,
};

const allMatch = results.every((r) => r.outputsMatch);
const mismatches = results.filter((r) => !r.outputsMatch).map((r) => r.id);
console.log("");
if (!allMatch) {
  console.log(`OUTPUT MISMATCH in: ${mismatches.join(", ")}`);
} else {
  console.log(`All ${results.length} scenario outputs are byte-identical (SHA-256) between engines.`);
}

if (cliArgs.json) {
  const jsonPath = resolve(String(cliArgs.json));
  mkdirSync(dirname(jsonPath), { recursive: true });
  writeFileSync(jsonPath, JSON.stringify(document, null, 2) + "\n");
  console.log(`Wrote ${jsonPath}`);
}

if (!allMatch) process.exit(1);
