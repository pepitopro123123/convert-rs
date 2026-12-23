//! End-to-end tests for the native `convert` binary.
//!
//! Each test spawns `CARGO_BIN_EXE_convert-rs` inside its own temp directory and checks exit
//! codes, text output, JSON output and produced files.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "convert-cli-test-{}-{}-{}",
            std::process::id(),
            label,
            id
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(&path, bytes).expect("write fixture file");
        path
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.path.join(name)).unwrap_or_else(|e| panic!("read {name}: {e}"))
    }

    fn exists(&self, name: &str) -> bool {
        self.path.join(name).exists()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct Output {
    status: i32,
    stdout: String,
    stderr: String,
}

fn run_in(dir: Option<&Path>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_convert-rs"));
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let output = command.args(args).output().expect("spawn convert");
    Output {
        status: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn run(args: &[&str]) -> Output {
    run_in(None, args)
}

fn run_json(dir: Option<&Path>, args: &[&str]) -> Value {
    let output = run_in(dir, args);
    assert_eq!(
        output.status, 0,
        "convert {args:?} failed: stdout={} stderr={}",
        output.stdout, output.stderr
    );
    serde_json::from_str(&output.stdout)
        .unwrap_or_else(|e| panic!("invalid JSON from convert {args:?}: {e}\n{}", output.stdout))
}

fn hex_to_bytes(hex: &str) -> Vec<u8> {
    assert!(hex.len() % 2 == 0);
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex byte"))
        .collect()
}

/// 46-byte sample `.cur` from the curani oracle fixture (`cur->ani` input).
const CUR_HEX: &str =
    "000002000200ec11365b80a5caef14395e83a8cdf2173c6186abd0f51a3f6489aed3f81d42678cb1d6fb20456a8f";
/// 122-byte single-frame `.ani` from the curani oracle fixture (`cur->ani` output).
const ANI_HEX: &str = "524946467200000041434f4e616e696824000000240000000100000001000000000000000000000000000000000000000b000000010000004c4953543a0000006672616d69636f6e2e000000000002000200ec11365b80a5caef14395e83a8cdf2173c6186abd0f51a3f6489aed3f81d42678cb1d6fb20456a8f";
/// 8x8 RGBA PNG with transparent pixels (random pixels, fixed seed).
const PNG_RGBA_HEX: &str = "89504e470d0a1a0a0000000d4948445200000008000000080806000000c40fbe8b0000011349444154789c010801f7fe00a54dca00182530ffbb1d6dff132cdeffd6237bff2ed91e003f721fffcb1971ff01174494ffbf05a800c713f800c362fd00c0603801debc37fff00e1900ab97a300007c2999fffdafe5ff93253cffd654af004dfad7ff1427a0ffaeb3feffe9232fff020ec9880022efff00fea07501359806ff094125000a48f30094cbcd00dfdbfa0102cbf3ac006fa8f801fd0f06ffb78a9800d41f510058087300b6dfbb01c80421ff00d6bda300401be9ffc8cbccffc935f6ffcd1f61ff226ae1005338aeff1a3400ff004d33baff0d246affc04c81ffb1baf2ff3e3bf900eef5f7ff9f2b49ff34af87ff01f5520bff74674000a4dfe3007823270131b753ffbcf1d2005b11ec002f42a8006ecb81cfed51699b0000000049454e44ae426082";
/// 8x8 RGB PNG without alpha.
const PNG_RGB_HEX: &str = "89504e470d0a1a0a0000000d49484452000000080000000808020000004b6d29dc000000d349444154789c01c80037ff000e8ff18463b0e4b2ba29703474f064ac68f700f5b02b3dc60066f45bdeaa2ccaedcd2b5157410e4dee4af2b34f430a07340147de6325301d0087fb3aef5b9d9bdfa7b88d63329f10f96b005848f23d1fa6f7361d7f618d1532e70e20e2a6668de7f47e042c1ff3ee8d98d10d84a6993a100bb419e320a31bb9497cea00cbf9537252dcceadd764b6a32fbb09adeae109c4a99720390175352b1256e9d5ff2e7cfa8d7479d8e19176304b082c2f080410f5469bfccdc67e6bed8473ca7df63c0cfcff8e7a1361f5583360ee9352b0630000000049454e44ae426082";

#[test]
fn list_handlers_json_and_text() {
    let values = run_json(None, &["list", "handlers", "--json"]);
    let handlers = values.as_array().expect("array");
    let names: Vec<&str> = handlers
        .iter()
        .map(|h| h["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "audio",
            "bson",
            "curani",
            "exeToBat",
            "htmlEmbed",
            "minecraftLang",
            "pngWebp",
            "textEncoding",
            "textToSource",
            "toon",
            "wavebreak"
        ]
    );
    let counts: Vec<usize> = handlers
        .iter()
        .map(|h| h["supportedFormats"].as_array().unwrap().len())
        .collect();
    assert_eq!(counts, vec![7, 2, 3, 2, 9, 2, 2, 11, 10, 2, 19]);
    let audio_formats: Vec<&str> = handlers[0]["supportedFormats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["format"].as_str().unwrap())
        .collect();
    assert_eq!(
        audio_formats,
        vec!["m4a", "m4b", "mp3", "wav", "flac", "ogg", "wma"]
    );
    let curani_formats: Vec<&str> = handlers[2]["supportedFormats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["format"].as_str().unwrap())
        .collect();
    assert_eq!(curani_formats, vec!["ani", "cur", "ico"]);

    let text = run(&["list", "handlers"]);
    assert_eq!(text.status, 0, "stderr={}", text.stderr);
    assert!(text.stdout.contains("HANDLER"));
    assert!(text.stdout.contains("audio"));
    assert!(text.stdout.contains("curani"));
    assert!(text.stdout.contains("3 formats"));
    assert!(text.stdout.contains("textToSource"));
    assert!(text.stdout.contains("toon"));
    assert!(text.stdout.contains("wavebreak"));
    assert!(text.stdout.contains("19 formats"));
    assert!(text.stdout.contains("ready"));
    assert!(!text.stdout.contains("init failed"));
}

#[test]
fn list_formats_shared_and_available() {
    let shared = run_json(None, &["list", "formats", "--json"]);
    let shared = shared.as_array().expect("array");
    assert_eq!(shared.len(), convert_core::formats::all().len());
    assert!(shared.len() >= 233);
    let png = shared
        .iter()
        .find(|f| f["format"] == "png")
        .expect("png in shared table");
    assert_eq!(png["mime"], "image/png");
    assert_eq!(png["extension"], "png");

    let available = run_json(None, &["list", "formats", "--available", "--json"]);
    let available = available.as_array().expect("array");
    assert!(!available.is_empty());
    assert!(available.iter().all(|f| f["handler"].is_string()));
    let curani_ani = available
        .iter()
        .find(|f| f["handler"] == "curani" && f["format"] == "ani")
        .expect("curani ani");
    assert_eq!(curani_ani["from"], true);
    assert_eq!(curani_ani["to"], true);
    assert_eq!(
        curani_ani["identifier"],
        "application/x-navi-animation(ani)"
    );
    let exe = available
        .iter()
        .find(|f| f["handler"] == "exeToBat" && f["format"] == "exe")
        .expect("exeToBat exe");
    assert_eq!(exe["from"], true);
    assert_eq!(exe["to"], false);
    let batch_handlers: Vec<&str> = available
        .iter()
        .filter(|f| f["format"] == "batch")
        .map(|f| f["handler"].as_str().unwrap())
        .collect();
    assert_eq!(batch_handlers, vec!["exeToBat", "textToSource"]);

    let audio = run_json(None, &["list", "formats", "--category", "audio", "--json"]);
    let audio = audio.as_array().expect("array");
    assert!(!audio.is_empty());
    for entry in audio {
        let category = &entry["category"];
        let has_audio = category == "audio"
            || category
                .as_array()
                .is_some_and(|list| list.iter().any(|c| c == "audio"));
        assert!(has_audio, "non-audio entry: {entry}");
    }

    let image_available = run_json(
        None,
        &[
            "list",
            "formats",
            "--available",
            "--category",
            "image",
            "--json",
        ],
    );
    let image_available = image_available.as_array().expect("array");
    assert!(image_available.iter().any(|f| f["format"] == "ico"));
    assert!(
        image_available
            .iter()
            .all(|f| f["handler"] != "textToSource")
    );

    let text_table = run(&["list", "formats", "--available"]);
    assert_eq!(text_table.status, 0);
    assert!(text_table.stdout.contains("HANDLER"));
    assert!(text_table.stdout.contains("from,to"));

    let bad_category = run(&["list", "formats", "--category", "nope"]);
    assert_eq!(bad_category.status, 2);
    assert!(bad_category.stderr.contains("unknown category"));
}

#[test]
fn detect_names_mime_and_empty_matches() {
    let tmp = TempDir::new("detect");
    let values = run_json(
        Some(tmp.path()),
        &["detect", "sample.cur", "notes.zzzz", "--json"],
    );
    let files = values.as_array().expect("array");
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["file"], "sample.cur");
    assert_eq!(files[0]["name"], "sample.cur");
    let matches = files[0]["matches"].as_array().expect("matches");
    assert!(!matches.is_empty());
    assert_eq!(matches[0]["format"], "cur");
    assert_eq!(matches[0]["handler"], "curani");
    assert_eq!(matches[0]["identifier"], "image/vnd.microsoft.icon(cur)");
    let match_kind = matches[0]["match"].as_str().unwrap();
    assert!(
        match_kind == "exact" || match_kind == "extension",
        "unexpected match kind {match_kind}"
    );
    // text/plain(txt) and text/plain(text) share MIME type; deduplicated by identifier.
    let identifiers: Vec<&str> = matches
        .iter()
        .map(|m| m["identifier"].as_str().unwrap())
        .collect();
    let unique: std::collections::HashSet<&&str> = identifiers.iter().collect();
    assert_eq!(unique.len(), identifiers.len());
    assert!(files[1]["matches"].as_array().unwrap().is_empty());

    let by_mime = run_json(
        Some(tmp.path()),
        &[
            "detect",
            "--mime",
            "application/x-navi-animation",
            "mystery.bin",
            "--json",
        ],
    );
    let by_mime = by_mime.as_array().expect("array");
    let first = &by_mime[0]["matches"][0];
    assert_eq!(first["format"], "ani");
    assert_eq!(first["handler"], "curani");
    assert_eq!(first["match"], "mime");

    let text = run_in(Some(tmp.path()), &["detect", "sample.cur"]);
    assert_eq!(text.status, 0, "stderr={}", text.stderr);
    assert!(text.stdout.contains("sample.cur:"));
    assert!(text.stdout.contains("curani"));
    assert!(text.stdout.contains("image/vnd.microsoft.icon(cur)"));

    let no_files = run(&["detect"]);
    assert_eq!(no_files.status, 2);
    assert!(no_files.stderr.contains("at least one file"));
}

#[test]
fn search_lists_direct_and_multistep_paths() {
    let tmp = TempDir::new("search");
    let values = run_json(
        Some(tmp.path()),
        &["search", "clip.ani", "--to", "ico", "--json"],
    );
    let groups = values.as_array().expect("groups");
    assert_eq!(groups.len(), 1);
    let group = &groups[0];
    assert_eq!(group["from"]["handler"], "curani");
    assert_eq!(group["from"]["format"], "ani");
    assert_eq!(group["to"]["handler"], "curani");
    assert_eq!(group["to"]["format"], "ico");
    let paths = group["paths"].as_array().expect("paths");
    assert_eq!(paths.len(), 2);

    let formats_of = |path: &Value| -> Vec<String> {
        path["formats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f.as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(formats_of(&paths[0]), vec!["ani", "ico"]);
    assert_eq!(formats_of(&paths[1]), vec!["ani", "cur", "ico"]);
    assert_eq!(
        paths[1]["handlers"],
        serde_json::json!(["curani", "curani", "curani"])
    );
    for path in paths {
        let cost = path["cost"].as_f64().expect("cost");
        assert!(cost > 0.0);
        let steps = path["steps"].as_array().expect("steps");
        assert_eq!(steps.len(), path["formats"].as_array().unwrap().len());
        assert_eq!(steps[0]["format"], "ani");
        assert!(steps[0]["handler"].is_string());
        let costs = path["costs"].as_array().expect("costs");
        assert!(!costs.is_empty());
        assert!(costs[0]["step"].is_number());
        assert!(costs[0]["reason"].is_string());
        assert!(costs[0]["cost"].is_number());
    }
    let direct_cost = paths[0]["cost"].as_f64().unwrap();
    let multi_cost = paths[1]["cost"].as_f64().unwrap();
    assert!(direct_cost <= multi_cost);

    let limited = run_json(
        Some(tmp.path()),
        &[
            "search", "clip.ani", "--to", "ico", "--limit", "1", "--json",
        ],
    );
    assert_eq!(limited[0]["paths"].as_array().unwrap().len(), 1);

    let explicit_from = run_json(
        Some(tmp.path()),
        &[
            "search",
            "mystery.zzzz",
            "--from",
            "ani",
            "--to",
            "ico",
            "--json",
        ],
    );
    assert_eq!(explicit_from[0]["from"]["format"], "ani");
    assert_eq!(explicit_from[0]["paths"].as_array().unwrap().len(), 2);

    let text = run_in(Some(tmp.path()), &["search", "clip.ani", "--to", "ico"]);
    assert_eq!(text.status, 0, "stderr={}", text.stderr);
    assert!(text.stdout.contains("from curani:ani"));
    assert!(text.stdout.contains("to curani:ico"));
    assert!(text.stdout.contains("ani -> ico"));
    assert!(text.stdout.contains("ani -> cur -> ico"));

    let debug = run_in(
        Some(tmp.path()),
        &["search", "clip.ani", "--to", "ico", "--debug"],
    );
    assert_eq!(debug.status, 0);
    assert!(debug.stderr.contains("[debug]"));

    let undetected = run_in(Some(tmp.path()), &["search", "mystery.zzzz", "--to", "ico"]);
    assert_eq!(undetected.status, 1);
    assert!(undetected.stderr.contains("could not detect input format"));

    let bad_limit = run_in(
        Some(tmp.path()),
        &["search", "clip.ani", "--to", "ico", "--limit", "0"],
    );
    assert_eq!(bad_limit.status, 2);
    assert!(bad_limit.stderr.contains("invalid --limit"));
}

#[test]
fn convert_ani_to_ico_uses_dead_end_fallback() {
    let tmp = TempDir::new("ani-ico");
    let ani = hex_to_bytes(ANI_HEX);
    assert_eq!(ani.len(), 122);
    let cur = hex_to_bytes(CUR_HEX);
    tmp.write("clip.ani", &ani);

    let values = run_json(
        Some(tmp.path()),
        &["convert", "clip.ani", "--to", "ico", "-o", "out", "--json"],
    );
    assert_eq!(values["ok"], true);
    assert_eq!(values["from"]["format"], "ani");
    assert_eq!(values["to"]["format"], "ico");
    let path_formats: Vec<&str> = values["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["format"].as_str().unwrap())
        .collect();
    assert_eq!(path_formats, vec!["ani", "cur", "ico"]);
    let files = values["files"].as_array().expect("files");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["name"], "clip.ico");
    assert_eq!(files[0]["size"], 46);
    let output_path = files[0]["output"].as_str().unwrap().replace('\\', "/");
    assert!(output_path.ends_with("out/clip.ico"), "{output_path}");
    assert_eq!(values["warnings"], serde_json::json!([]));

    let ico = tmp.read("out/clip.ico");
    assert_eq!(ico.len(), cur.len());
    assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
    assert_eq!(&ico[4..10], &cur[4..10]);
    // cur -> ico sets the icon type and zeroes/fills the entry bytes at 10 + 16*n.
    assert_eq!(&ico[10..14], &[1, 0, 0, 0]);
    assert_eq!(&ico[26..30], &[1, 0, 0, 0]);
    assert_eq!(&cur[0..4], &[0, 0, 2, 0]);
    assert_ne!(ico[10..14], cur[10..14]);

    // Text mode with --overwrite reports the multi-step route.
    let text = run_in(
        Some(tmp.path()),
        &[
            "convert",
            "clip.ani",
            "--to",
            "ico",
            "-o",
            "out",
            "--overwrite",
        ],
    );
    assert_eq!(text.status, 0, "stderr={}", text.stderr);
    assert!(
        text.stdout.contains("via ani -> cur -> ico"),
        "{}",
        text.stdout
    );
    assert!(text.stdout.contains("wrote"));
    assert!(text.stderr.is_empty(), "{}", text.stderr);

    // Debug trace shows the refused direct step, its dead end and the retried route.
    let debug = run_in(
        Some(tmp.path()),
        &[
            "convert",
            "clip.ani",
            "--to",
            "ico",
            "-o",
            "out",
            "--overwrite",
            "--debug",
        ],
    );
    assert_eq!(debug.status, 0);
    assert!(debug.stderr.contains("found path ani -> ico"));
    assert!(debug.stderr.contains("marked dead end: ani -> ico"));
    assert!(
        debug
            .stderr
            .contains("Refuse to convert from .ani directly to .ico"),
        "{}",
        debug.stderr
    );
    assert!(debug.stderr.contains("found path ani -> cur -> ico"));
}

#[test]
fn convert_text_to_source_and_bat_target_fallback() {
    let tmp = TempDir::new("txt");
    let input = b"hello \"world\"\n";
    tmp.write("hello.txt", input);

    let rs_json = run_json(
        Some(tmp.path()),
        &["convert", "hello.txt", "--to", "rs", "-o", "out", "--json"],
    );
    assert_eq!(rs_json["ok"], true);
    assert_eq!(rs_json["to"]["handler"], "textToSource");
    assert_eq!(rs_json["to"]["format"], "rs");
    let rs_formats: Vec<&str> = rs_json["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["format"].as_str().unwrap())
        .collect();
    assert_eq!(rs_formats, vec!["text", "rs"]);
    assert_eq!(rs_json["files"][0]["name"], "hello.rs");
    let expected_rs = "fn main() { println!(\"{}\", \"hello \\\"world\\\"\\n\"); }";
    assert_eq!(tmp.read("out/hello.rs"), expected_rs.as_bytes());

    // `bat` is offered by exeToBat (reachable only from EXE) and textToSource; the target
    // candidate order tries exeToBat first, finds no route and falls back to textToSource.
    let bat_json = run_json(
        Some(tmp.path()),
        &["convert", "hello.txt", "--to", "bat", "-o", "out", "--json"],
    );
    assert_eq!(bat_json["ok"], true);
    assert_eq!(bat_json["to"]["handler"], "textToSource");
    assert_eq!(bat_json["to"]["format"], "batch");
    let bat_formats: Vec<&str> = bat_json["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["format"].as_str().unwrap())
        .collect();
    assert_eq!(bat_formats, vec!["text", "batch"]);
    assert_eq!(bat_json["files"][0]["name"], "hello.bat");
    let expected_bat =
        "@echo off\r\nchcp 65001 >nul\r\necho(hello ^\"world^\"\r\necho(\r\npause\r\n";
    assert_eq!(
        String::from_utf8(tmp.read("out/hello.bat")).unwrap(),
        expected_bat
    );

    let text = run_in(
        Some(tmp.path()),
        &["convert", "hello.txt", "--to", "rs", "-o", "out2"],
    );
    assert_eq!(text.status, 0, "stderr={}", text.stderr);
    assert!(text.stdout.contains("via text -> rs"), "{}", text.stdout);
    assert!(text.stdout.contains("wrote"));
    assert!(text.stderr.is_empty(), "stderr={}", text.stderr);
    assert_eq!(tmp.read("out2/hello.rs"), expected_rs.as_bytes());
}

#[test]
fn convert_settings_relaxed_and_strict() {
    let tmp = TempDir::new("settings");
    tmp.write("hello.txt", b"hi");

    let json = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "hello.txt",
            "--to",
            "rs",
            "--set",
            "quality=90",
            "--set",
            "width=640",
            "-o",
            "out",
            "--json",
        ],
    );
    assert_eq!(json["ok"], true);
    let warnings: Vec<&str> = json["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w.as_str().unwrap())
        .collect();
    assert_eq!(
        warnings,
        vec![
            "Could not find a conversion that supports all of the chosen settings, trying without that requirement.",
            "No step of this conversion supports quality, width, so they were ignored.",
        ]
    );
    assert!(tmp.exists("out/hello.rs"));

    let text = run_in(
        Some(tmp.path()),
        &[
            "convert",
            "hello.txt",
            "--to",
            "rs",
            "--set",
            "quality=90",
            "-o",
            "out2",
        ],
    );
    assert_eq!(text.status, 0, "stderr={}", text.stderr);
    assert!(text.stdout.contains("via text -> rs"));
    assert!(
        text.stderr.contains(
            "warning: Could not find a conversion that supports all of the chosen settings"
        )
    );
    assert!(
        text.stderr
            .contains("warning: No step of this conversion supports quality, so it was ignored.")
    );

    let strict = run_in(
        Some(tmp.path()),
        &[
            "convert",
            "hello.txt",
            "--to",
            "rs",
            "--set",
            "quality=90",
            "--strict-settings",
            "-o",
            "out_strict",
        ],
    );
    assert_eq!(strict.status, 1);
    assert!(
        strict.stderr.contains("supporting all chosen settings"),
        "{}",
        strict.stderr
    );
    assert!(!tmp.exists("out_strict/hello.rs"));

    let strict_json = run_in(
        Some(tmp.path()),
        &[
            "convert",
            "hello.txt",
            "--to",
            "rs",
            "--set",
            "quality=90",
            "--strict-settings",
            "-o",
            "out_strict",
            "--json",
        ],
    );
    assert_eq!(strict_json.status, 1);
    assert!(strict_json.stderr.is_empty(), "{}", strict_json.stderr);
    let body: Value = serde_json::from_str(&strict_json.stdout).expect("json error body");
    assert_eq!(body["ok"], false);
    assert_eq!(body["kind"], "runtime");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("supporting all chosen settings")
    );

    // Without settings, --strict-settings is a no-op and conversion succeeds.
    let plain_strict = run_in(
        Some(tmp.path()),
        &[
            "convert",
            "hello.txt",
            "--to",
            "rs",
            "--strict-settings",
            "-o",
            "out_plain",
        ],
    );
    assert_eq!(plain_strict.status, 0, "stderr={}", plain_strict.stderr);
    assert!(tmp.exists("out_plain/hello.rs"));
}

#[test]
fn convert_overwrite_protection_and_output_directory() {
    let tmp = TempDir::new("overwrite");
    tmp.write("hello.txt", b"hi");
    tmp.write("out/hello.rs", b"keep me");

    let refused = run_in(
        Some(tmp.path()),
        &["convert", "hello.txt", "--to", "rs", "-o", "out"],
    );
    assert_eq!(refused.status, 1);
    assert!(
        refused.stderr.contains("output file exists"),
        "{}",
        refused.stderr
    );
    assert!(refused.stderr.contains("--overwrite"));
    assert_eq!(tmp.read("out/hello.rs"), b"keep me");

    let refused_json = run_in(
        Some(tmp.path()),
        &["convert", "hello.txt", "--to", "rs", "-o", "out", "--json"],
    );
    assert_eq!(refused_json.status, 1);
    assert!(refused_json.stderr.is_empty());
    let body: Value = serde_json::from_str(&refused_json.stdout).unwrap();
    assert_eq!(body["ok"], false);
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("output file exists")
    );
    assert_eq!(tmp.read("out/hello.rs"), b"keep me");

    let overwritten = run_in(
        Some(tmp.path()),
        &[
            "convert",
            "hello.txt",
            "--to",
            "rs",
            "-o",
            "out",
            "--overwrite",
        ],
    );
    assert_eq!(overwritten.status, 0, "stderr={}", overwritten.stderr);
    assert_ne!(tmp.read("out/hello.rs"), b"keep me");
    assert_eq!(
        tmp.read("out/hello.rs"),
        b"fn main() { println!(\"{}\", \"hi\"); }"
    );

    // Missing nested output directories are created (long --output form).
    let nested = run_in(
        Some(tmp.path()),
        &[
            "convert",
            "hello.txt",
            "--to",
            "py",
            "--output",
            "nested/deep/dir",
        ],
    );
    assert_eq!(nested.status, 0, "stderr={}", nested.stderr);
    assert_eq!(tmp.read("nested/deep/dir/hello.py"), b"print(\"hi\")");
}

#[test]
fn convert_detection_overrides_handler_and_multiple_files() {
    let tmp = TempDir::new("detect-overrides");
    tmp.write("mystery.dat", b"hi");
    tmp.write("hello.txt", b"hello");
    tmp.write("a.txt", b"A");
    tmp.write("b.txt", b"B");

    // MIME hint drives detection for an unknown extension.
    let by_mime = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "mystery.dat",
            "--mime",
            "text/plain",
            "--to",
            "py",
            "-o",
            "out_mime",
            "--json",
        ],
    );
    assert_eq!(by_mime["ok"], true);
    assert_eq!(tmp.read("out_mime/mystery.py"), b"print(\"hi\")");

    // Explicit --from overrides the extension.
    let by_from = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "mystery.dat",
            "--from",
            "txt",
            "--to",
            "py",
            "-o",
            "out_from",
            "--json",
        ],
    );
    assert_eq!(by_from["ok"], true);
    assert_eq!(tmp.read("out_from/mystery.py"), b"print(\"hi\")");

    // --handler restricts both resolution sides.
    let restricted = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "hello.txt",
            "--handler",
            "textToSource",
            "--from",
            "text",
            "--to",
            "rs",
            "-o",
            "out_handler",
            "--json",
        ],
    );
    assert_eq!(restricted["ok"], true);
    assert_eq!(restricted["from"]["handler"], "textToSource");
    assert_eq!(restricted["to"]["handler"], "textToSource");
    assert_eq!(
        tmp.read("out_handler/hello.rs"),
        b"fn main() { println!(\"{}\", \"hello\"); }"
    );

    let handler_no_target = run_in(
        Some(tmp.path()),
        &[
            "convert",
            "hello.txt",
            "--handler",
            "textEncoding",
            "--to",
            "rs",
        ],
    );
    assert_eq!(handler_no_target.status, 1);
    assert!(
        handler_no_target
            .stderr
            .contains("handler textEncoding has no target format matching \"rs\""),
        "{}",
        handler_no_target.stderr
    );

    let unknown_handler = run_in(
        Some(tmp.path()),
        &["convert", "hello.txt", "--handler", "nope", "--to", "rs"],
    );
    assert_eq!(unknown_handler.status, 1);
    assert!(unknown_handler.stderr.contains("unknown handler: nope"));
    assert!(unknown_handler.stderr.contains("curani"));

    // Multiple inputs convert in order to multiple outputs.
    let multi = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "a.txt",
            "b.txt",
            "--to",
            "py",
            "-o",
            "out_multi",
            "--json",
        ],
    );
    assert_eq!(multi["ok"], true);
    let files = multi["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["name"], "a.py");
    assert_eq!(files[1]["name"], "b.py");
    assert_eq!(tmp.read("out_multi/a.py"), b"print(\"A\")");
    assert_eq!(tmp.read("out_multi/b.py"), b"print(\"B\")");
}

#[test]
fn convert_bson_round_trip_and_malformed_input() {
    let tmp = TempDir::new("bson");
    tmp.write("data.json", br#"{"a":1}"#);
    tmp.write("array.json", b"[1,2]");

    let to_bson = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "data.json",
            "--to",
            "bson",
            "-o",
            "out",
            "--json",
        ],
    );
    assert_eq!(to_bson["ok"], true);
    assert_eq!(to_bson["from"]["handler"], "bson");
    assert_eq!(to_bson["from"]["format"], "json");
    assert_eq!(to_bson["to"]["handler"], "bson");
    assert_eq!(to_bson["to"]["format"], "bson");
    let path: Vec<&str> = to_bson["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["format"].as_str().unwrap())
        .collect();
    assert_eq!(path, vec!["json", "bson"]);
    assert_eq!(to_bson["files"][0]["name"], "data.bson");
    // {"a": 1} -> int32 element "a" = 1, document size 12.
    let expected_bson = hex_to_bytes("0c0000001061000100000000");
    assert_eq!(tmp.read("out/data.bson"), expected_bson);

    let to_json = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "out/data.bson",
            "--to",
            "json",
            "-o",
            "out2",
            "--json",
        ],
    );
    assert_eq!(to_json["ok"], true);
    assert_eq!(to_json["from"]["handler"], "bson");
    assert_eq!(to_json["from"]["format"], "bson");
    assert_eq!(to_json["to"]["handler"], "bson");
    assert_eq!(to_json["to"]["format"], "json");
    assert_eq!(to_json["files"][0]["name"], "data.json");
    assert_eq!(tmp.read("out2/data.json"), b"{\"a\":1}");

    let array_bson = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "array.json",
            "--to",
            "bson",
            "-o",
            "out",
            "--json",
        ],
    );
    assert_eq!(array_bson["ok"], true);
    let array_back = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "out/array.bson",
            "--to",
            "json",
            "-o",
            "out2",
            "--json",
        ],
    );
    assert_eq!(array_back["ok"], true);
    assert_eq!(tmp.read("out2/array.json"), b"[1,2]");

    let detected = run_json(Some(tmp.path()), &["detect", "out/data.bson", "--json"]);
    let matches = detected[0]["matches"].as_array().unwrap();
    assert!(
        matches
            .iter()
            .any(|m| m["handler"] == "bson" && m["format"] == "bson")
    );

    tmp.write("bad.bson", &[5, 0, 0, 0, 1]);
    let bad = run_in(
        Some(tmp.path()),
        &["convert", "bad.bson", "--to", "json", "-o", "out_bad"],
    );
    assert_eq!(bad.status, 1);
    assert!(bad.stderr.contains("EOO isn't 0x00"), "{}", bad.stderr);
    assert!(!tmp.exists("out_bad/bad.json"));
}

#[test]
fn convert_toon_round_trip_and_malformed_input() {
    let tmp = TempDir::new("toon");
    tmp.write("data.json", br#"{"name":"Ada","age":30}"#);

    let to_toon = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "data.json",
            "--to",
            "toon",
            "-o",
            "out",
            "--json",
        ],
    );
    assert_eq!(to_toon["ok"], true);
    // Detection resolves the input `json` format to the first handler offering it (bson);
    // the executed step itself is the `toon` handler converting json -> toon.
    assert_eq!(to_toon["from"]["handler"], "bson");
    assert_eq!(to_toon["from"]["format"], "json");
    assert_eq!(to_toon["to"]["handler"], "toon");
    assert_eq!(to_toon["to"]["format"], "toon");
    let path: Vec<&str> = to_toon["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["format"].as_str().unwrap())
        .collect();
    assert_eq!(path, vec!["json", "toon"]);
    let path_handlers: Vec<&str> = to_toon["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["handler"].as_str().unwrap())
        .collect();
    assert_eq!(path_handlers, vec!["bson", "toon"]);
    assert_eq!(to_toon["files"][0]["name"], "data.toon");
    assert_eq!(tmp.read("out/data.toon"), b"name: Ada\nage: 30");

    let to_json = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "out/data.toon",
            "--to",
            "json",
            "-o",
            "out2",
            "--json",
        ],
    );
    assert_eq!(to_json["ok"], true);
    assert_eq!(to_json["from"]["handler"], "toon");
    assert_eq!(to_json["from"]["format"], "toon");
    assert_eq!(to_json["to"]["handler"], "toon");
    assert_eq!(to_json["to"]["format"], "json");
    assert_eq!(to_json["files"][0]["name"], "data.json");
    assert_eq!(tmp.read("out2/data.json"), br#"{"name":"Ada","age":30}"#);

    let detected = run_json(Some(tmp.path()), &["detect", "out/data.toon", "--json"]);
    let matches = detected[0]["matches"].as_array().unwrap();
    assert!(
        matches
            .iter()
            .any(|m| m["handler"] == "toon" && m["format"] == "toon")
    );

    tmp.write("bad.toon", b"a: 1\na: 2");
    let bad = run_in(
        Some(tmp.path()),
        &["convert", "bad.toon", "--to", "json", "-o", "out_bad"],
    );
    assert_eq!(bad.status, 1);
    assert!(
        bad.stderr.contains("Line 2: Duplicate sibling key \"a\""),
        "{}",
        bad.stderr
    );
    assert!(!tmp.exists("out_bad/bad.json"));

    tmp.write("bad.json", b"{\"a\":}");
    let bad_json = run_in(
        Some(tmp.path()),
        &["convert", "bad.json", "--to", "toon", "-o", "out_bad"],
    );
    assert_eq!(bad_json.status, 1);
    assert!(
        bad_json.stderr.contains("Unexpected token in JSON"),
        "{}",
        bad_json.stderr
    );
    assert!(!tmp.exists("out_bad/bad.toon"));
}

#[test]
fn convert_errors_usage_and_help() {
    let tmp = TempDir::new("errors");
    tmp.write("hello.txt", b"hi");
    tmp.write("bad.ani", &[1, 2, 3, 4, 5]);

    // Version and help.
    let version = run(&["--version"]);
    assert_eq!(version.status, 0);
    assert!(
        version
            .stdout
            .starts_with(&format!("convert-rs {}", env!("CARGO_PKG_VERSION")))
    );
    let version_short = run(&["-V"]);
    assert_eq!(version_short.status, 0);
    assert_eq!(version_short.stdout, version.stdout);

    let help = run(&["--help"]);
    assert_eq!(help.status, 0);
    assert!(help.stdout.contains("USAGE:"));
    assert!(
        help.stdout
            .contains("convert-rs [options] <files...> --to <format>")
    );
    let bare = run(&[]);
    assert_eq!(bare.status, 0);
    assert!(bare.stdout.contains("USAGE:"));
    let convert_help = run(&["convert", "--help"]);
    assert_eq!(convert_help.status, 0);
    assert!(convert_help.stdout.contains("--overwrite"));
    assert!(convert_help.stdout.contains("--strict-settings"));
    let search_help = run(&["search", "-h"]);
    assert_eq!(search_help.status, 0);
    assert!(search_help.stdout.contains("--limit"));
    let detect_help = run(&["detect", "--help"]);
    assert_eq!(detect_help.status, 0);
    assert!(detect_help.stdout.contains("--mime"));
    let list_help = run(&["list", "--help"]);
    assert_eq!(list_help.status, 0);
    assert!(list_help.stdout.contains("--category"));

    // Usage errors: exit code 2.
    let unknown_command = run(&["frobnicate"]);
    assert_eq!(unknown_command.status, 2);
    assert!(
        unknown_command
            .stderr
            .contains("unknown command: frobnicate")
    );

    let missing_to = run_in(Some(tmp.path()), &["convert", "hello.txt"]);
    assert_eq!(missing_to.status, 2);
    assert!(missing_to.stderr.contains("missing required option: --to"));

    let no_files = run(&["convert", "--to", "rs"]);
    assert_eq!(no_files.status, 2);
    assert!(no_files.stderr.contains("at least one input file"));

    let unknown_option = run_in(
        Some(tmp.path()),
        &["convert", "hello.txt", "--bogus", "--to", "rs"],
    );
    assert_eq!(unknown_option.status, 2);
    assert!(
        unknown_option
            .stderr
            .contains("unknown option for convert: --bogus")
    );

    let missing_value = run_in(Some(tmp.path()), &["convert", "hello.txt", "--to"]);
    assert_eq!(missing_value.status, 2);
    assert!(missing_value.stderr.contains("requires a value"));

    let bad_set = run_in(
        Some(tmp.path()),
        &["convert", "hello.txt", "--to", "rs", "--set", "nope"],
    );
    assert_eq!(bad_set.status, 2);
    assert!(bad_set.stderr.contains("invalid --set value"));

    let json_usage = run(&["convert", "--json"]);
    assert_eq!(json_usage.status, 2);
    assert!(json_usage.stderr.is_empty(), "{}", json_usage.stderr);
    let body: Value = serde_json::from_str(&json_usage.stdout).unwrap();
    assert_eq!(body["ok"], false);
    assert_eq!(body["kind"], "usage");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("missing required option")
    );

    // Runtime errors: exit code 1.
    let missing_file = run_in(
        Some(tmp.path()),
        &["convert", "does-not-exist.txt", "--to", "rs"],
    );
    assert_eq!(missing_file.status, 1);
    assert!(missing_file.stderr.contains("could not read"));

    let unknown_target = run_in(
        Some(tmp.path()),
        &["convert", "hello.txt", "--to", "definitely-not-a-format"],
    );
    assert_eq!(unknown_target.status, 1);
    assert!(unknown_target.stderr.contains("unknown target format"));

    let unknown_target_json = run_in(
        Some(tmp.path()),
        &[
            "convert",
            "hello.txt",
            "--to",
            "definitely-not-a-format",
            "--json",
        ],
    );
    assert_eq!(unknown_target_json.status, 1);
    assert!(unknown_target_json.stderr.is_empty());
    let body: Value = serde_json::from_str(&unknown_target_json.stdout).unwrap();
    assert_eq!(body["ok"], false);
    assert_eq!(body["kind"], "runtime");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("unknown target format")
    );

    // Failed conversion: the direct route is refused, the retried route fails on bad input,
    // and nothing is written.
    let bad_ani = run_in(
        Some(tmp.path()),
        &["convert", "bad.ani", "--to", "ico", "-o", "out_bad"],
    );
    assert_eq!(bad_ani.status, 1);
    assert!(
        bad_ani
            .stderr
            .contains("could not find a valid conversion route from curani:ani to ico"),
        "{}",
        bad_ani.stderr
    );
    assert!(
        bad_ani.stderr.contains("Not a RIFF ACON (.ani) file."),
        "{}",
        bad_ani.stderr
    );
    assert!(!tmp.exists("out_bad/bad.ico"));
}

#[test]
fn png_to_webp_honours_quality() {
    let tmp = TempDir::new("png-webp");
    tmp.write("alpha.png", &hex_to_bytes(PNG_RGBA_HEX));
    tmp.write("opaque.png", &hex_to_bytes(PNG_RGB_HEX));

    let available = run_json(None, &["list", "formats", "--available", "--json"]);
    let webp = available
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["handler"] == "pngWebp" && f["format"] == "webp")
        .expect("pngWebp webp choice");
    assert_eq!(webp["from"], false);
    assert_eq!(webp["to"], true);
    assert_eq!(webp["options"]["quality"], true);

    // Default quality (80): RGBA input keeps its alpha channel.
    let alpha_json = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "alpha.png",
            "--to",
            "webp",
            "-o",
            "out",
            "--json",
        ],
    );
    assert_eq!(alpha_json["ok"], true);
    let path_format: Vec<&str> = alpha_json["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["format"].as_str().unwrap())
        .collect();
    assert_eq!(path_format, vec!["png", "webp"]);
    assert_eq!(alpha_json["to"]["handler"], "pngWebp");
    assert_eq!(alpha_json["files"][0]["name"], "alpha.webp");
    assert_eq!(alpha_json["warnings"], serde_json::json!([]));
    let alpha_webp = tmp.read("out/alpha.webp");
    assert_eq!(&alpha_webp[0..4], b"RIFF");
    assert_eq!(&alpha_webp[8..12], b"WEBP");
    assert_eq!(
        &alpha_webp[12..16],
        b"VP8X",
        "alpha WebP uses an extended header"
    );

    // Opaque RGB input uses a simple lossy bitstream (no VP8X/ALPH chunk).
    let opaque_json = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "opaque.png",
            "--to",
            "webp",
            "-o",
            "out",
            "--json",
        ],
    );
    assert_eq!(opaque_json["ok"], true);
    let opaque_webp = tmp.read("out/opaque.webp");
    assert_eq!(&opaque_webp[0..4], b"RIFF");
    assert_eq!(&opaque_webp[8..12], b"WEBP");
    assert_eq!(&opaque_webp[12..16], b"VP8 ");

    // The quality setting changes the encoder output.
    let low_json = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "opaque.png",
            "--to",
            "webp",
            "--set",
            "quality=10",
            "-o",
            "out_low",
            "--json",
        ],
    );
    assert_eq!(low_json["ok"], true);
    assert_eq!(low_json["warnings"], serde_json::json!([]));
    let low_webp = tmp.read("out_low/opaque.webp");
    let high_json = run_json(
        Some(tmp.path()),
        &[
            "convert",
            "opaque.png",
            "--to",
            "webp",
            "--set",
            "quality=95",
            "-o",
            "out_high",
            "--json",
        ],
    );
    assert_eq!(high_json["ok"], true);
    let high_webp = tmp.read("out_high/opaque.webp");
    assert_ne!(low_webp, high_webp);
    assert!(low_webp.len() < high_webp.len());

    // Invalid PNG fails cleanly and writes nothing.
    tmp.write("broken.png", b"not a png");
    let broken = run_in(
        Some(tmp.path()),
        &["convert", "broken.png", "--to", "webp", "-o", "out_bad"],
    );
    assert_eq!(broken.status, 1);
    assert!(broken.stderr.contains("Invalid PNG"), "{}", broken.stderr);
    assert!(!tmp.exists("out_bad/broken.webp"));
}
