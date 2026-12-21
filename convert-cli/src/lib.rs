//! Native command-line front end for the Rust port of `p2r3/convert`.
//!
//! Commands: `convert`, `search`, `detect`, `list formats`, `list handlers`, `help`,
//! `version`. Text output is plain ASCII; every data command also supports `--json`.
//! Exit codes: 0 = success, 1 = runtime error, 2 = usage error.

pub mod engine;
pub mod registry;
pub mod resolve;

use convert_core::detect_format::{FileLike, FormatMatch};
use convert_core::format_handler::FileData;
use convert_core::formats::{self, Category, FormatCategory, FormatDefinition};
use convert_core::settings::{ConvertOptions, FormatOptions};
use convert_core::traversion_graph::CostEntryWithStep;
use engine::{ConvertRequest, Engine, SearchRequest, StepSummary};
use registry::{FormatChoice, Registry};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Kind of a CLI failure (drives the exit code).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Usage,
    Runtime,
}

/// Error returned by [`run`].
#[derive(Debug, Clone)]
pub struct CliError {
    pub kind: ErrorKind,
    pub message: String,
    /// True when the error was already written to stdout as JSON.
    pub reported: bool,
}

impl CliError {
    pub fn usage(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Usage,
            message: message.into(),
            reported: false,
        }
    }

    pub fn runtime(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Runtime,
            message: message.into(),
            reported: false,
        }
    }

    pub fn exit_code(&self) -> i32 {
        match self.kind {
            ErrorKind::Usage => 2,
            ErrorKind::Runtime => 1,
        }
    }
}

/// Entry point: runs one CLI invocation (`args` excludes argv[0]).
pub fn run(args: &[String]) -> Result<(), CliError> {
    let Some(command) = args.first().map(String::as_str) else {
        print_help();
        return Ok(());
    };
    let rest = &args[1..];
    match command {
        "-h" | "--help" | "help" => {
            print_help();
            Ok(())
        }
        "-V" | "--version" | "version" => {
            println!("convert-rs {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "list" => cmd_list(rest),
        "detect" => cmd_detect(rest),
        "search" => cmd_search(rest),
        "convert" => cmd_convert(rest),
        other => Err(CliError::usage(format!(
            "unknown command: {other}\nRun 'convert-rs --help' for usage."
        ))),
    }
}

// ---------------------------------------------------------------------------
// JSON output shapes
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct FormatChoiceJson {
    handler: String,
    format: String,
    extension: String,
    mime: String,
    identifier: String,
}

impl From<&FormatChoice> for FormatChoiceJson {
    fn from(choice: &FormatChoice) -> Self {
        Self {
            handler: choice.handler_name.clone(),
            format: choice.format.format.clone(),
            extension: choice.format.extension.clone(),
            mime: choice.format.mime.clone(),
            identifier: choice.identifier(),
        }
    }
}

#[derive(Debug, Serialize)]
struct StepJson {
    handler: String,
    format: String,
    mime: String,
    extension: String,
    internal: String,
}

impl From<&StepSummary> for StepJson {
    fn from(step: &StepSummary) -> Self {
        Self {
            handler: step.handler.clone(),
            format: step.format.clone(),
            mime: step.mime.clone(),
            extension: step.extension.clone(),
            internal: step.internal.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
struct SearchPathJson {
    formats: Vec<String>,
    handlers: Vec<String>,
    steps: Vec<StepJson>,
    cost: f64,
    costs: Vec<CostEntryWithStep>,
}

#[derive(Debug, Serialize)]
struct SearchGroupJson {
    from: FormatChoiceJson,
    to: FormatChoiceJson,
    paths: Vec<SearchPathJson>,
}

#[derive(Debug, Serialize)]
struct DetectMatchJson {
    handler: String,
    format: String,
    extension: String,
    mime: String,
    identifier: String,
    #[serde(rename = "match")]
    match_: &'static str,
}

#[derive(Debug, Serialize)]
struct DetectFileJson {
    file: String,
    name: String,
    mime: Option<String>,
    matches: Vec<DetectMatchJson>,
}

#[derive(Debug, Serialize)]
struct AvailableFormatJson {
    handler: String,
    format: String,
    extension: String,
    mime: String,
    internal: String,
    from: bool,
    to: bool,
    lossless: bool,
    identifier: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<FormatOptions>,
}

#[derive(Debug, Serialize)]
struct ConvertFileJson {
    name: String,
    output: String,
    size: usize,
}

#[derive(Debug, Serialize)]
struct ConvertJson {
    ok: bool,
    from: FormatChoiceJson,
    to: FormatChoiceJson,
    path: Vec<StepJson>,
    files: Vec<ConvertFileJson>,
    warnings: Vec<String>,
}

fn match_label(match_: FormatMatch) -> &'static str {
    match match_ {
        FormatMatch::Exact => "exact",
        FormatMatch::Extension => "extension",
        FormatMatch::Mime => "mime",
        FormatMatch::Loose => "loose",
    }
}

fn category_label(category: &FormatCategory) -> String {
    category
        .to_vec()
        .iter()
        .map(|c| c.as_str())
        .collect::<Vec<_>>()
        .join(",")
}

fn print_json<T: Serialize>(value: &T) -> Result<(), CliError> {
    match serde_json::to_string_pretty(value) {
        Ok(text) => {
            println!("{text}");
            Ok(())
        }
        Err(error) => Err(CliError::runtime(format!(
            "could not serialize JSON output: {error}"
        ))),
    }
}

/// Wraps a command body: when JSON output was requested, failures are printed as a JSON
/// object on stdout and marked as already reported.
fn finish<T>(json: bool, result: Result<T, CliError>) -> Result<T, CliError> {
    match result {
        Ok(value) => Ok(value),
        Err(mut error) => {
            if json {
                let body = serde_json::json!({
                    "ok": false,
                    "error": error.message,
                    "kind": match error.kind {
                        ErrorKind::Usage => "usage",
                        ErrorKind::Runtime => "runtime",
                    },
                });
                if let Ok(text) = serde_json::to_string_pretty(&body) {
                    println!("{text}");
                    error.reported = true;
                }
            }
            Err(error)
        }
    }
}

// ---------------------------------------------------------------------------
// Shared argument helpers
// ---------------------------------------------------------------------------

fn split_opt(arg: &str) -> (&str, Option<&str>) {
    if let Some((name, value)) = arg.split_once('=') {
        if name.starts_with('-') {
            return (name, Some(value));
        }
    }
    (arg, None)
}

fn take_value(
    args: &[String],
    index: &mut usize,
    name: &str,
    inline: Option<&str>,
) -> Result<String, CliError> {
    if let Some(value) = inline {
        return Ok(value.to_string());
    }
    *index += 1;
    let Some(value) = args.get(*index) else {
        return Err(CliError::usage(format!("option {name} requires a value")));
    };
    Ok(value.clone())
}

fn flag_with_value(name: &str) -> CliError {
    CliError::usage(format!("option {name} does not take a value"))
}

fn file_name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

fn print_table(headers: &[&str], rows: &[Vec<String>]) {
    let columns = headers.len();
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate().take(columns) {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }
    let header_cells: Vec<String> = headers.iter().map(|h| h.to_string()).collect();
    let mut all_rows: Vec<&[String]> = vec![&header_cells];
    all_rows.extend(rows.iter().map(Vec::as_slice));
    for cells in all_rows {
        let mut line = String::new();
        for i in 0..columns {
            let cell = cells.get(i).map(String::as_str).unwrap_or("");
            if i + 1 == columns {
                line.push_str(cell);
            } else {
                line.push_str(cell);
                let pad = widths[i].saturating_sub(cell.chars().count()) + 2;
                for _ in 0..pad {
                    line.push(' ');
                }
            }
        }
        println!("{}", line.trim_end());
    }
}

// ---------------------------------------------------------------------------
// help
// ---------------------------------------------------------------------------

fn print_help() {
    println!(
        "\
convert-rs (ConvertRS) - native Rust port of p2r3/convert

USAGE:
    convert-rs <command> [options]

COMMANDS:
    convert-rs [options] <files...> --to <format>   Convert files and write the results
    search [options] <files...> --to <format>    List candidate conversion paths without running them
    detect [--json] [--mime <type>] <files...>   Show which from-formats a file name matches
    list formats [--category <cat>] [--available] [--json]
                                                 List known formats or handler-available formats
    list handlers [--json]                       List the compiled-in handlers
    help | --help | -h                           Show this help
    version | --version | -V                     Show the version

Run 'convert-rs <command> --help' for command-specific options."
    );
}

fn print_convert_help() {
    println!(
        "\
convert-rs - convert files through the handler graph and write the results

USAGE:
    convert-rs [options] <files...> --to <format>

OPTIONS:
    --to <format>         Target format: identifier, short name, internal name, extension
                          or MIME type (see 'convert-rs list formats --available')
    --from <format>       Force the input format instead of detecting it from the first file
    --handler <name>      Only consider formats offered by this handler
    --mime <type>         MIME type hint used for input format detection
    -o, --output <dir>    Directory to write outputs into (created if missing; default: .)
    --set <key=value>     Conversion setting (value parsed as JSON when possible; repeatable)
    --simple              Use the graph's simple search mode
    --strict-settings     Fail instead of retrying without the chosen settings
    --overwrite           Replace existing output files
    --debug               Print search and step traces to stderr
    --json                Print a JSON result object to stdout
    -h, --help            Show this help"
    );
}

fn print_search_help() {
    println!(
        "\
search - list candidate conversion paths without running them

USAGE:
    search [options] <files...> --to <format>

OPTIONS:
    --to <format>         Target format (identifier, short name, internal name, extension or MIME)
    --from <format>       Force the input format instead of detecting it from the first file
    --handler <name>      Only consider formats offered by this handler
    --mime <type>         MIME type hint used for input format detection
    --limit <n>           Maximum number of paths per candidate pair (default: 10)
    --simple              Use the graph's simple search mode
    --debug               Print a debug trace to stderr
    --json                Print JSON results to stdout
    -h, --help            Show this help"
    );
}

fn print_detect_help() {
    println!(
        "\
detect - show which from-formats a file name matches

USAGE:
    detect [--json] [--mime <type>] <files...>

OPTIONS:
    --mime <type>         MIME type hint applied to every file
    --json                Print JSON results to stdout
    -h, --help            Show this help"
    );
}

fn print_list_help() {
    println!(
        "\
list - list known formats or compiled-in handlers

USAGE:
    list formats [--category <cat>] [--available] [--json]
    list handlers [--json]

OPTIONS:
    --category <cat>      Only formats in this category: image, vector, video, audio, text,
                          data, code, document, spreadsheet, presentation, archive, font,
                          model, database
    --available           List formats offered by compiled-in handlers instead of the shared table
    --json                Print JSON results to stdout
    -h, --help            Show this help"
    );
}

// ---------------------------------------------------------------------------
// list
// ---------------------------------------------------------------------------

fn cmd_list(args: &[String]) -> Result<(), CliError> {
    let json_hint = args.iter().any(|arg| arg == "--json");
    finish(
        json_hint,
        (|| {
            let Some(target) = args.first().map(String::as_str) else {
                return Err(CliError::usage(
                    "missing list target: formats or handlers (see 'convert-rs list --help')",
                ));
            };
            let rest = &args[1..];
            match target {
                "-h" | "--help" | "help" => {
                    print_list_help();
                    Ok(())
                }
                "formats" => list_formats(rest),
                "handlers" => list_handlers(rest),
                other => Err(CliError::usage(format!(
                    "unknown list target: {other} (expected 'formats' or 'handlers')"
                ))),
            }
        })(),
    )
}

fn list_formats(args: &[String]) -> Result<(), CliError> {
    let mut category: Option<Category> = None;
    let mut available = false;
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let (name, inline) = split_opt(arg);
        match name {
            "--category" => {
                let value = take_value(args, &mut i, "--category", inline)?;
                let parsed: Category = value.parse().map_err(CliError::usage)?;
                category = Some(parsed);
            }
            "--available" => {
                if inline.is_some() {
                    return Err(flag_with_value("--available"));
                }
                available = true;
            }
            "--json" => {
                if inline.is_some() {
                    return Err(flag_with_value("--json"));
                }
                json = true;
            }
            "-h" | "--help" => {
                print_list_help();
                return Ok(());
            }
            other => {
                return Err(CliError::usage(format!(
                    "unknown option for 'list formats': {other}"
                )));
            }
        }
        i += 1;
    }

    let registry = Registry::new();
    if available {
        let choices: Vec<FormatChoice> = registry
            .all_choices()
            .into_iter()
            .filter(|choice| category.is_none_or(|cat| choice.format.category.contains(cat)))
            .collect();
        if json {
            let rows: Vec<AvailableFormatJson> = choices
                .iter()
                .map(|choice| AvailableFormatJson {
                    handler: choice.handler_name.clone(),
                    format: choice.format.format.clone(),
                    extension: choice.format.extension.clone(),
                    mime: choice.format.mime.clone(),
                    internal: choice.format.internal.clone(),
                    from: choice.format.from,
                    to: choice.format.to,
                    lossless: choice.format.lossless,
                    identifier: choice.identifier(),
                    options: choice.format.options.clone(),
                })
                .collect();
            return print_json(&rows);
        }
        let rows: Vec<Vec<String>> = choices
            .iter()
            .map(|choice| {
                let direction = match (choice.format.from, choice.format.to) {
                    (true, true) => "from,to",
                    (true, false) => "from",
                    (false, true) => "to",
                    (false, false) => "none",
                };
                vec![
                    choice.handler_name.clone(),
                    choice.format.format.clone(),
                    choice.format.extension.clone(),
                    choice.format.mime.clone(),
                    choice.format.internal.clone(),
                    direction.to_string(),
                ]
            })
            .collect();
        print_table(
            &[
                "HANDLER",
                "FORMAT",
                "EXTENSION",
                "MIME",
                "INTERNAL",
                "DIRECTION",
            ],
            &rows,
        );
    } else {
        let entries: Vec<FormatDefinition> = formats::all()
            .into_iter()
            .map(|(_, definition)| definition)
            .filter(|definition| category.is_none_or(|cat| definition.category.contains(cat)))
            .collect();
        if json {
            return print_json(&entries);
        }
        let rows: Vec<Vec<String>> = entries
            .iter()
            .map(|definition| {
                vec![
                    definition.format.clone(),
                    definition.extension.clone(),
                    definition.mime.clone(),
                    category_label(&definition.category),
                    definition.name.clone(),
                ]
            })
            .collect();
        print_table(&["FORMAT", "EXTENSION", "MIME", "CATEGORY", "NAME"], &rows);
    }
    Ok(())
}

fn list_handlers(args: &[String]) -> Result<(), CliError> {
    let mut json = false;
    for arg in args {
        let (name, inline) = split_opt(arg);
        match name {
            "--json" => {
                if inline.is_some() {
                    return Err(flag_with_value("--json"));
                }
                json = true;
            }
            "-h" | "--help" => {
                print_list_help();
                return Ok(());
            }
            other => {
                return Err(CliError::usage(format!(
                    "unknown option for 'list handlers': {other}"
                )));
            }
        }
    }
    let registry = Registry::new();
    if json {
        return print_json(&registry.definitions);
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (index, definition) in registry.definitions.iter().enumerate() {
        let ready = registry.handlers[index].is_ready();
        let count = definition.supported_formats.as_ref().map_or(0, Vec::len);
        let status = match (&registry.init_errors[index], ready) {
            (Some(error), _) => format!("init failed: {error}"),
            (None, true) => "ready".to_string(),
            (None, false) => "not initialized".to_string(),
        };
        rows.push(vec![
            definition.name.clone(),
            format!("{count} formats"),
            status,
        ]);
    }
    print_table(&["HANDLER", "FORMATS", "STATUS"], &rows);
    Ok(())
}

// ---------------------------------------------------------------------------
// detect
// ---------------------------------------------------------------------------

fn cmd_detect(args: &[String]) -> Result<(), CliError> {
    let json_hint = args.iter().any(|arg| arg == "--json");
    finish(
        json_hint,
        (|| {
            let mut json = false;
            let mut mime: Option<String> = None;
            let mut files: Vec<String> = Vec::new();
            let mut i = 0;
            while i < args.len() {
                let arg = args[i].as_str();
                if arg == "--" {
                    files.extend(args[i + 1..].iter().cloned());
                    break;
                }
                if arg.starts_with('-') && arg != "-" {
                    let (name, inline) = split_opt(arg);
                    match name {
                        "--json" => {
                            if inline.is_some() {
                                return Err(flag_with_value("--json"));
                            }
                            json = true;
                        }
                        "--mime" => {
                            mime = Some(take_value(args, &mut i, "--mime", inline)?);
                        }
                        "-h" | "--help" => {
                            print_detect_help();
                            return Ok(());
                        }
                        other => {
                            return Err(CliError::usage(format!(
                                "unknown option for detect: {other}"
                            )));
                        }
                    }
                } else {
                    files.push(arg.to_string());
                }
                i += 1;
            }
            if files.is_empty() {
                return Err(CliError::usage("detect requires at least one file"));
            }

            let registry = Registry::new();
            let choices = resolve::from_choices(&registry, None);
            let mut results: Vec<DetectFileJson> = Vec::new();
            for file_arg in &files {
                let name = file_name_of(file_arg);
                let file_like = FileLike {
                    name: name.clone(),
                    mime_type: mime.clone(),
                };
                let detected = resolve::detect_matches(&choices, &file_like);
                let matches: Vec<DetectMatchJson> = detected
                    .iter()
                    .map(|entry| DetectMatchJson {
                        handler: entry.choice.handler_name.clone(),
                        format: entry.choice.format.format.clone(),
                        extension: entry.choice.format.extension.clone(),
                        mime: entry.choice.format.mime.clone(),
                        identifier: entry.choice.identifier(),
                        match_: match_label(entry.match_),
                    })
                    .collect();
                results.push(DetectFileJson {
                    file: file_arg.clone(),
                    name,
                    mime: mime.clone(),
                    matches,
                });
            }

            if json {
                return print_json(&results);
            }
            for result in &results {
                println!("{}:", result.file);
                if result.matches.is_empty() {
                    println!("  (no matches)");
                    continue;
                }
                let rows: Vec<Vec<String>> = result
                    .matches
                    .iter()
                    .map(|entry| {
                        vec![
                            entry.format.clone(),
                            entry.identifier.clone(),
                            entry.match_.to_string(),
                            entry.handler.clone(),
                        ]
                    })
                    .collect();
                let mut widths = [0usize; 4];
                for row in &rows {
                    for (index, cell) in row.iter().enumerate() {
                        widths[index] = widths[index].max(cell.chars().count());
                    }
                }
                for row in &rows {
                    println!(
                        "  {:<w0$}  {:<w1$}  {:<w2$}  {}",
                        row[0],
                        row[1],
                        row[2],
                        row[3],
                        w0 = widths[0],
                        w1 = widths[1],
                        w2 = widths[2]
                    );
                }
            }
            Ok(())
        })(),
    )
}

// ---------------------------------------------------------------------------
// search
// ---------------------------------------------------------------------------

fn cmd_search(args: &[String]) -> Result<(), CliError> {
    let json_hint = args.iter().any(|arg| arg == "--json");
    finish(
        json_hint,
        (|| {
            let mut json = false;
            let mut debug = false;
            let mut simple = false;
            let mut to: Option<String> = None;
            let mut from: Option<String> = None;
            let mut handler: Option<String> = None;
            let mut mime: Option<String> = None;
            let mut limit: usize = 10;
            let mut files: Vec<String> = Vec::new();
            let mut i = 0;
            while i < args.len() {
                let arg = args[i].as_str();
                if arg == "--" {
                    files.extend(args[i + 1..].iter().cloned());
                    break;
                }
                if arg.starts_with('-') && arg != "-" {
                    let (name, inline) = split_opt(arg);
                    match name {
                        "--json" => {
                            if inline.is_some() {
                                return Err(flag_with_value("--json"));
                            }
                            json = true;
                        }
                        "--debug" => {
                            if inline.is_some() {
                                return Err(flag_with_value("--debug"));
                            }
                            debug = true;
                        }
                        "--simple" => {
                            if inline.is_some() {
                                return Err(flag_with_value("--simple"));
                            }
                            simple = true;
                        }
                        "--to" => to = Some(take_value(args, &mut i, "--to", inline)?),
                        "--from" => from = Some(take_value(args, &mut i, "--from", inline)?),
                        "--handler" => {
                            handler = Some(take_value(args, &mut i, "--handler", inline)?)
                        }
                        "--mime" => mime = Some(take_value(args, &mut i, "--mime", inline)?),
                        "--limit" => {
                            let raw = take_value(args, &mut i, "--limit", inline)?;
                            limit = raw.parse::<usize>().map_err(|_| {
                                CliError::usage(format!(
                                    "invalid --limit value '{raw}': expected a positive integer"
                                ))
                            })?;
                            if limit == 0 {
                                return Err(CliError::usage(
                                    "invalid --limit value '0': expected a positive integer",
                                ));
                            }
                        }
                        "-h" | "--help" => {
                            print_search_help();
                            return Ok(());
                        }
                        other => {
                            return Err(CliError::usage(format!(
                                "unknown option for search: {other}"
                            )));
                        }
                    }
                } else {
                    files.push(arg.to_string());
                }
                i += 1;
            }
            let Some(to) = to else {
                return Err(CliError::usage("missing required option: --to <format>"));
            };
            if files.is_empty() {
                return Err(CliError::usage("search requires at least one input file"));
            }

            let detect_name = file_name_of(&files[0]);
            let mut registry = Registry::new();
            let mut engine = Engine::new(&mut registry);
            let request = SearchRequest {
                from: from.as_deref(),
                to: &to,
                handler: handler.as_deref(),
                mime: mime.as_deref(),
                simple_mode: simple,
                limit,
            };
            let groups = match engine.search(&request, &detect_name) {
                Ok(groups) => groups,
                Err(message) => {
                    if debug {
                        for line in &engine.trace {
                            eprintln!("[debug] {line}");
                        }
                    }
                    return Err(CliError::runtime(message));
                }
            };
            if debug {
                for line in &engine.trace {
                    eprintln!("[debug] {line}");
                }
            }

            if json {
                let groups_json: Vec<SearchGroupJson> = groups
                    .iter()
                    .map(|group| SearchGroupJson {
                        from: FormatChoiceJson::from(&group.from),
                        to: FormatChoiceJson::from(&group.to),
                        paths: group
                            .paths
                            .iter()
                            .map(|found| SearchPathJson {
                                formats: found.formats(),
                                handlers: found
                                    .path
                                    .iter()
                                    .map(|node| node.handler.name.clone())
                                    .collect(),
                                steps: found.steps().iter().map(StepJson::from).collect(),
                                cost: found.cost,
                                costs: found.costs.clone(),
                            })
                            .collect(),
                    })
                    .collect();
                return print_json(&groups_json);
            }

            for (group_index, group) in groups.iter().enumerate() {
                if group_index > 0 {
                    println!();
                }
                println!(
                    "from {}:{} ({})",
                    group.from.handler_name,
                    group.from.format.format,
                    group.from.identifier()
                );
                println!(
                    "to {}:{} ({})",
                    group.to.handler_name,
                    group.to.format.format,
                    group.to.identifier()
                );
                if group.paths.is_empty() {
                    println!("  (no paths found)");
                    continue;
                }
                for (path_index, found) in group.paths.iter().enumerate() {
                    println!(
                        "  {}. {}  cost={:.4}",
                        path_index + 1,
                        found.formats().join(" -> "),
                        found.cost
                    );
                }
            }
            Ok(())
        })(),
    )
}

// ---------------------------------------------------------------------------
// convert
// ---------------------------------------------------------------------------

fn parse_setting_value(raw: &str) -> Value {
    match serde_json::from_str::<Value>(raw) {
        Ok(value) => value,
        Err(_) => Value::String(raw.to_string()),
    }
}

fn parse_set(raw: &str) -> Result<(String, Value), CliError> {
    let Some((key, value)) = raw.split_once('=') else {
        return Err(CliError::usage(format!(
            "invalid --set value '{raw}' (expected key=value)"
        )));
    };
    let key = key.trim();
    if key.is_empty() {
        return Err(CliError::usage("option --set requires a non-empty key"));
    }
    Ok((key.to_string(), parse_setting_value(value)))
}

fn cmd_convert(args: &[String]) -> Result<(), CliError> {
    let json_hint = args.iter().any(|arg| arg == "--json");
    finish(
        json_hint,
        (|| {
            let mut json = false;
            let mut debug = false;
            let mut simple = false;
            let mut strict_settings = false;
            let mut overwrite = false;
            let mut to: Option<String> = None;
            let mut from: Option<String> = None;
            let mut handler: Option<String> = None;
            let mut mime: Option<String> = None;
            let mut output_dir: Option<String> = None;
            let mut settings = ConvertOptions::new();
            let mut files: Vec<String> = Vec::new();
            let mut i = 0;
            while i < args.len() {
                let arg = args[i].as_str();
                if arg == "--" {
                    files.extend(args[i + 1..].iter().cloned());
                    break;
                }
                if arg.starts_with('-') && arg != "-" {
                    let (name, inline) = split_opt(arg);
                    match name {
                        "--json" => {
                            if inline.is_some() {
                                return Err(flag_with_value("--json"));
                            }
                            json = true;
                        }
                        "--debug" => {
                            if inline.is_some() {
                                return Err(flag_with_value("--debug"));
                            }
                            debug = true;
                        }
                        "--simple" => {
                            if inline.is_some() {
                                return Err(flag_with_value("--simple"));
                            }
                            simple = true;
                        }
                        "--strict-settings" => {
                            if inline.is_some() {
                                return Err(flag_with_value("--strict-settings"));
                            }
                            strict_settings = true;
                        }
                        "--overwrite" => {
                            if inline.is_some() {
                                return Err(flag_with_value("--overwrite"));
                            }
                            overwrite = true;
                        }
                        "--to" => to = Some(take_value(args, &mut i, "--to", inline)?),
                        "--from" => from = Some(take_value(args, &mut i, "--from", inline)?),
                        "--handler" => {
                            handler = Some(take_value(args, &mut i, "--handler", inline)?)
                        }
                        "--mime" => mime = Some(take_value(args, &mut i, "--mime", inline)?),
                        "-o" | "--output" => {
                            output_dir = Some(take_value(args, &mut i, "--output", inline)?)
                        }
                        "--set" => {
                            let raw = take_value(args, &mut i, "--set", inline)?;
                            let (key, value) = parse_set(&raw)?;
                            settings.insert(key, value);
                        }
                        "-h" | "--help" => {
                            print_convert_help();
                            return Ok(());
                        }
                        other => {
                            return Err(CliError::usage(format!(
                                "unknown option for convert: {other}"
                            )));
                        }
                    }
                } else {
                    files.push(arg.to_string());
                }
                i += 1;
            }
            let Some(to) = to else {
                return Err(CliError::usage("missing required option: --to <format>"));
            };
            if files.is_empty() {
                return Err(CliError::usage("convert requires at least one input file"));
            }

            // Read inputs as loose files (no virtual folder path).
            let mut input_files: Vec<FileData> = Vec::with_capacity(files.len());
            for path in &files {
                let bytes = std::fs::read(path).map_err(|error| {
                    CliError::runtime(format!("could not read \"{path}\": {error}"))
                })?;
                input_files.push(FileData {
                    name: file_name_of(path),
                    path: None,
                    bytes,
                });
            }
            let detect_name = input_files[0].name.clone();

            let mut registry = Registry::new();
            let mut engine = Engine::new(&mut registry);
            let request = ConvertRequest {
                from: from.as_deref(),
                to: &to,
                handler: handler.as_deref(),
                mime: mime.as_deref(),
                settings,
                simple_mode: simple,
                strict_settings,
                debug,
            };
            let result = engine.convert(&input_files, &detect_name, &request);
            if debug {
                for line in &engine.trace {
                    eprintln!("[debug] {line}");
                }
            }
            let success = match result {
                Ok(success) => success,
                Err(message) => return Err(CliError::runtime(message)),
            };
            let warnings = engine.warnings.clone();
            drop(engine);

            // Plan outputs before writing anything.
            let out_dir = output_dir.unwrap_or_else(|| ".".to_string());
            std::fs::create_dir_all(&out_dir).map_err(|error| {
                CliError::runtime(format!(
                    "could not create output directory \"{out_dir}\": {error}"
                ))
            })?;
            let mut planned: Vec<(PathBuf, String, usize)> = Vec::new();
            let mut seen_names: HashSet<String> = HashSet::new();
            for file in &success.files {
                if !seen_names.insert(file.name.clone()) {
                    return Err(CliError::runtime(format!(
                        "duplicate output file name: \"{}\"",
                        file.name
                    )));
                }
                let target = Path::new(&out_dir).join(&file.name);
                if !overwrite && target.exists() {
                    return Err(CliError::runtime(format!(
                        "output file exists: \"{}\" (use --overwrite to replace it)",
                        target.display()
                    )));
                }
                planned.push((target, file.name.clone(), file.bytes.len()));
            }
            for ((target, _, _), file) in planned.iter().zip(success.files.iter()) {
                if let Some(parent) = target.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent).map_err(|error| {
                            CliError::runtime(format!(
                                "could not create output directory \"{}\": {error}",
                                parent.display()
                            ))
                        })?;
                    }
                }
                std::fs::write(target, &file.bytes).map_err(|error| {
                    CliError::runtime(format!("could not write \"{}\": {error}", target.display()))
                })?;
            }

            let path_formats: Vec<String> = success
                .path
                .iter()
                .map(|node| node.format.format.clone())
                .collect();
            if json {
                let files_json: Vec<ConvertFileJson> = planned
                    .iter()
                    .map(|(target, name, size)| ConvertFileJson {
                        name: name.clone(),
                        output: target.display().to_string(),
                        size: *size,
                    })
                    .collect();
                let body = ConvertJson {
                    ok: true,
                    from: FormatChoiceJson::from(&success.from),
                    to: FormatChoiceJson::from(&success.to),
                    path: success
                        .path
                        .iter()
                        .map(|node| StepJson::from(&StepSummary::from_node(node)))
                        .collect(),
                    files: files_json,
                    warnings,
                };
                return print_json(&body);
            }

            for warning in &warnings {
                eprintln!("warning: {warning}");
            }
            println!("via {}", path_formats.join(" -> "));
            for (target, _, size) in &planned {
                println!("wrote {} ({size} bytes)", target.display());
            }
            Ok(())
        })(),
    )
}
