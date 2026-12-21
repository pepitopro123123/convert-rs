//! Conversion engine: candidate resolution, path search, dead-end retry and step execution.
//!
//! Mirrors `src/main.ts` (`tryConvertByTraversing`, `searchAndConvert`, `attemptConvertPath`)
//! and `src/Converter.ts` (`doConvert`) for the handlers registered in this CLI:
//!
//! - candidate from-formats (explicit `--from` or loose file detection) and target formats
//!   are tried in order, so a target format offered by several handlers falls back across
//!   handlers;
//! - with settings, a strict search (`requiredSettings = settings`) runs first and the
//!   engine settles for a relaxed search only if no path honours every setting;
//! - a failed path marks its executed prefix as a dead end in the graph and the search
//!   restarts, which is how direct-conversion refusals (`ani -> ico`) become multi-step
//!   routes (`ani -> cur -> ico`);
//! - each step mirrors `Converter.doConvert`: handler-local formats, sanitized options
//!   warnings, folder-path copying and the "Output is empty." / "No files produced." checks.

use crate::registry::{FormatChoice, Registry};
use crate::resolve::{self, DetectedChoice};
use convert_core::detect_format::FileLike;
use convert_core::format_handler::{ConvertPathNode, FileData, FileFormat, same_format};
use convert_core::formats::special_formats;
use convert_core::settings::{
    ConvertOptions, distribute_options, path_supports_options, sanitize_options,
};
use convert_core::traversion_graph::{
    CostEntryWithStep, GraphInitOptions, SearchPathOptions, TraversionGraph,
};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// How many candidate paths one search phase may attempt before giving up.
pub const MAX_PATH_ATTEMPTS: usize = 1024;

/// Compact description of one node on a conversion path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepSummary {
    pub handler: String,
    pub format: String,
    pub mime: String,
    pub extension: String,
    pub internal: String,
}

impl StepSummary {
    pub fn from_node(node: &ConvertPathNode) -> Self {
        Self {
            handler: node.handler.name.clone(),
            format: node.format.format.clone(),
            mime: node.format.mime.clone(),
            extension: node.format.extension.clone(),
            internal: node.format.internal.clone(),
        }
    }
}

/// One path returned by the graph search, with its cost and cost breakdown.
#[derive(Debug, Clone)]
pub struct FoundPath {
    pub path: Vec<ConvertPathNode>,
    pub cost: f64,
    pub costs: Vec<CostEntryWithStep>,
}

impl FoundPath {
    /// Format short names along the path, e.g. `["ani", "cur", "ico"]`.
    pub fn formats(&self) -> Vec<String> {
        self.path
            .iter()
            .map(|node| node.format.format.clone())
            .collect()
    }

    /// Compact step summaries along the path.
    pub fn steps(&self) -> Vec<StepSummary> {
        self.path.iter().map(StepSummary::from_node).collect()
    }
}

/// Search results for one `(from, to)` candidate pair.
#[derive(Debug, Clone)]
pub struct SearchGroup {
    pub from: FormatChoice,
    pub to: FormatChoice,
    pub paths: Vec<FoundPath>,
}

/// Parameters for listing candidate routes (`search` command).
#[derive(Debug, Clone)]
pub struct SearchRequest<'a> {
    pub from: Option<&'a str>,
    pub to: &'a str,
    pub handler: Option<&'a str>,
    pub mime: Option<&'a str>,
    pub simple_mode: bool,
    pub limit: usize,
}

/// Parameters for running a conversion (`convert` command).
#[derive(Debug, Clone)]
pub struct ConvertRequest<'a> {
    pub from: Option<&'a str>,
    pub to: &'a str,
    pub handler: Option<&'a str>,
    pub mime: Option<&'a str>,
    pub settings: ConvertOptions,
    pub simple_mode: bool,
    /// Do not fall back to a relaxed search when settings are given.
    pub strict_settings: bool,
    /// Collect per-attempt search/settings details in [`Engine::trace`].
    pub debug: bool,
}

/// Result of a successful conversion.
#[derive(Debug, Clone)]
pub struct ConvertSuccess {
    /// Output files as produced by the last step.
    pub files: Vec<FileData>,
    /// The executed path, with distributed options on its nodes.
    pub path: Vec<ConvertPathNode>,
    /// Resolved input format candidate.
    pub from: FormatChoice,
    /// Resolved target format candidate that produced the outputs.
    pub to: FormatChoice,
}

/// Warnings of the winning attempt (settings fallback, unsupported settings, dropped options).
pub type Warnings = Vec<String>;

/// Conversion engine bound to a registry of initialized handlers.
pub struct Engine<'a> {
    registry: &'a mut Registry,
    graph: TraversionGraph,
    /// Warnings that belong to the successful conversion (empty until one succeeds).
    pub warnings: Warnings,
    /// Detailed trace of resolution, search and step attempts (`--debug`).
    pub trace: Vec<String>,
}

fn node_for_choice(registry: &Registry, choice: &FormatChoice) -> ConvertPathNode {
    let definition = registry.definitions[choice.handler_index].clone();
    ConvertPathNode::new(definition, choice.format.clone())
}

fn format_path(path: &[ConvertPathNode]) -> String {
    path.iter()
        .map(|node| node.format.format.as_str())
        .collect::<Vec<_>>()
        .join(" -> ")
}

fn describe_candidates(candidates: &[FormatChoice]) -> String {
    let Some(first) = candidates.first() else {
        return "?".to_string();
    };
    if candidates.len() == 1 {
        format!("{}:{}", first.handler_name, first.format.format)
    } else {
        format!(
            "{}:{} (+{} more)",
            first.handler_name,
            first.format.format,
            candidates.len() - 1
        )
    }
}

impl<'a> Engine<'a> {
    /// Builds the conversion graph from the registry's live handler definitions.
    pub fn new(registry: &'a mut Registry) -> Self {
        let mut graph = TraversionGraph::new();
        graph.init(registry.definitions.clone(), GraphInitOptions::default());
        Self {
            registry,
            graph,
            warnings: Vec::new(),
            trace: Vec::new(),
        }
    }

    fn reset_session(&mut self) {
        self.warnings.clear();
        self.trace.clear();
        self.graph.clear_dead_end_paths();
    }

    fn validate_handler(&self, handler: Option<&str>) -> Result<(), String> {
        let Some(name) = handler else {
            return Ok(());
        };
        if self.registry.handler_index(name).is_some() {
            return Ok(());
        }
        let names: Vec<&str> = self
            .registry
            .definitions
            .iter()
            .map(|definition| definition.name.as_str())
            .collect();
        Err(format!(
            "unknown handler: {name} (available: {})",
            names.join(", ")
        ))
    }

    fn target_candidates(
        &self,
        to: &str,
        handler: Option<&str>,
    ) -> Result<Vec<FormatChoice>, String> {
        let choices = resolve::to_choices(self.registry, handler);
        let resolved = resolve::resolve_choices(&choices, to);
        if resolved.is_empty() {
            return Err(match handler {
                Some(name) => format!("handler {name} has no target format matching \"{to}\""),
                None => format!(
                    "unknown target format: {to} (see 'convert-rs list formats --available')"
                ),
            });
        }
        // Keep one candidate per handler (so two handlers offering the same target format are
        // both tried as fallbacks) while dropping duplicate formats within one handler.
        let mut seen: HashSet<(String, String)> = HashSet::new();
        Ok(resolved
            .into_iter()
            .filter(|choice| seen.insert((choice.handler_name.clone(), choice.identifier())))
            .collect())
    }

    fn from_candidates(
        &mut self,
        from: Option<&str>,
        mime: Option<&str>,
        handler: Option<&str>,
        detect_name: &str,
    ) -> Result<Vec<FormatChoice>, String> {
        let choices = resolve::from_choices(self.registry, handler);
        if let Some(query) = from {
            let resolved = resolve::resolve_choices(&choices, query);
            if resolved.is_empty() {
                return Err(match handler {
                    Some(name) => {
                        format!("handler {name} has no input format matching \"{query}\"")
                    }
                    None => format!(
                        "unknown input format: {query} (see 'convert-rs list formats --available')"
                    ),
                });
            }
            let mut seen: HashSet<String> = HashSet::new();
            return Ok(resolved
                .into_iter()
                .filter(|choice| seen.insert(choice.identifier()))
                .collect());
        }

        let file = FileLike {
            name: detect_name.to_string(),
            mime_type: mime.map(str::to_string),
        };
        let detected: Vec<DetectedChoice> = resolve::detect_matches(&choices, &file);
        if detected.is_empty() {
            return Err(format!(
                "could not detect input format of \"{detect_name}\"; pass --from <format>"
            ));
        }
        self.trace.push(format!(
            "detected {} candidate(s) for \"{detect_name}\": {}",
            detected.len(),
            detected
                .iter()
                .map(|entry| format!(
                    "{}:{} ({:?})",
                    entry.choice.handler_name, entry.choice.format.format, entry.match_
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        Ok(detected.into_iter().map(|entry| entry.choice).collect())
    }

    /// Lists candidate paths without executing anything (`search` command).
    pub fn search(
        &mut self,
        req: &SearchRequest,
        detect_name: &str,
    ) -> Result<Vec<SearchGroup>, String> {
        self.reset_session();
        self.validate_handler(req.handler)?;
        let targets = self.target_candidates(req.to, req.handler)?;
        let froms = self.from_candidates(req.from, req.mime, req.handler, detect_name)?;
        let limit = req.limit.max(1);
        let mut groups = Vec::new();
        for from_choice in &froms {
            let from_node = node_for_choice(self.registry, from_choice);
            for to_choice in &targets {
                let to_node = node_for_choice(self.registry, to_choice);
                self.graph.clear_dead_end_paths();
                let paths = self.collect_paths(&from_node, &to_node, req.simple_mode, limit);
                groups.push(SearchGroup {
                    from: from_choice.clone(),
                    to: to_choice.clone(),
                    paths,
                });
            }
        }
        Ok(groups)
    }

    fn collect_paths(
        &mut self,
        from: &ConvertPathNode,
        to: &ConvertPathNode,
        simple_mode: bool,
        limit: usize,
    ) -> Vec<FoundPath> {
        let captured: Rc<RefCell<Vec<(f64, Vec<CostEntryWithStep>)>>> =
            Rc::new(RefCell::new(Vec::new()));
        let mut paths = Vec::new();
        {
            let sink = Rc::clone(&captured);
            let options = SearchPathOptions {
                simple_mode,
                required_settings: ConvertOptions::new(),
                is_cancelled: None,
                debug: Some(Box::new(move |entries, cost| {
                    sink.borrow_mut().push((cost, entries.to_vec()));
                })),
            };
            let mut iter = self.graph.search_path(from, to, options);
            while paths.len() < limit {
                let Some(path) = iter.next() else {
                    break;
                };
                let (cost, costs) = captured
                    .borrow_mut()
                    .pop()
                    .unwrap_or((f64::NAN, Vec::new()));
                paths.push(FoundPath { path, cost, costs });
            }
        }
        paths
    }

    /// Runs the full `tryConvertByTraversing` flow for `files`.
    pub fn convert(
        &mut self,
        files: &[FileData],
        detect_name: &str,
        req: &ConvertRequest,
    ) -> Result<ConvertSuccess, String> {
        self.reset_session();
        self.validate_handler(req.handler)?;
        let targets = self.target_candidates(req.to, req.handler)?;
        let froms = self.from_candidates(req.from, req.mime, req.handler, detect_name)?;

        let mut last_failures: Vec<String> = Vec::new();

        for from_choice in &froms {
            let from_node = node_for_choice(self.registry, from_choice);
            for to_choice in &targets {
                let to_node = node_for_choice(self.registry, to_choice);
                let has_settings = !req.settings.is_empty();
                let phases: &[bool] = if !has_settings {
                    &[false]
                } else if req.strict_settings {
                    &[true]
                } else {
                    &[true, false]
                };

                for &strict in phases {
                    // The UI only offers settings the chosen target supports; a CLI `--set`
                    // may target a format whose last step accepts none of them. The graph
                    // would discover that only by enumerating every path to the target, so
                    // check the last step up front. In simple mode the last edge may come
                    // from any handler offering the target identifier, so check those too.
                    if strict
                        && !self.target_accepts_settings(
                            &from_node,
                            to_choice,
                            &to_node,
                            &req.settings,
                            req.simple_mode,
                        )
                    {
                        self.trace.push(format!(
                            "skipping strict search: no step producing {} accepts all chosen settings",
                            to_choice.identifier()
                        ));
                        continue;
                    }
                    let required_settings = if strict {
                        req.settings.clone()
                    } else {
                        ConvertOptions::new()
                    };
                    let mut scratch_warnings: Warnings = Vec::new();
                    if !strict && has_settings {
                        scratch_warnings.push(
                            "Could not find a conversion that supports all of the chosen settings, trying without that requirement."
                                .to_string(),
                        );
                    }
                    self.graph.clear_dead_end_paths();
                    let mut attempt_errors: Vec<String> = Vec::new();
                    self.trace.push(format!(
                        "searching {} -> {} ({}) [{}]",
                        from_choice.identifier(),
                        to_choice.identifier(),
                        format!("{}:{}", to_choice.handler_name, to_choice.format.format),
                        if strict {
                            "strict settings"
                        } else if has_settings {
                            "relaxed"
                        } else {
                            "default"
                        }
                    ));
                    if let Some(success) = self.search_and_convert(
                        files,
                        from_choice,
                        &from_node,
                        to_choice,
                        &to_node,
                        &required_settings,
                        req,
                        &mut scratch_warnings,
                        &mut attempt_errors,
                    ) {
                        self.warnings = scratch_warnings;
                        return Ok(success);
                    }
                    if !attempt_errors.is_empty() {
                        last_failures = attempt_errors;
                    }
                }
            }
        }

        let mut message = if !req.settings.is_empty() && req.strict_settings {
            format!(
                "could not find a valid conversion route from {} to {} supporting all chosen settings",
                describe_candidates(&froms),
                req.to
            )
        } else {
            format!(
                "could not find a valid conversion route from {} to {}",
                describe_candidates(&froms),
                req.to
            )
        };
        if let Some(last) = last_failures.last() {
            message.push_str(&format!(" (last failure: {last})"));
        }
        Err(message)
    }

    /// Whether any possible last step of a conversion target can honour every setting.
    fn target_accepts_settings(
        &self,
        from_node: &ConvertPathNode,
        to_choice: &FormatChoice,
        to_node: &ConvertPathNode,
        settings: &ConvertOptions,
        simple_mode: bool,
    ) -> bool {
        if settings.is_empty() {
            return true;
        }
        if !simple_mode {
            return path_supports_options(&[from_node.clone(), to_node.clone()], settings);
        }
        let target_identifier = to_choice.identifier();
        self.registry
            .to_choices()
            .into_iter()
            .filter(|choice| choice.identifier() == target_identifier)
            .any(|choice| {
                let node = node_for_choice(self.registry, &choice);
                path_supports_options(&[from_node.clone(), node], settings)
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn search_and_convert(
        &mut self,
        files: &[FileData],
        from_choice: &FormatChoice,
        from_node: &ConvertPathNode,
        to_choice: &FormatChoice,
        to_node: &ConvertPathNode,
        required_settings: &ConvertOptions,
        req: &ConvertRequest,
        warnings: &mut Warnings,
        attempt_errors: &mut Vec<String>,
    ) -> Option<ConvertSuccess> {
        let mut attempts = 0usize;
        loop {
            if attempts >= MAX_PATH_ATTEMPTS {
                self.trace
                    .push(format!("giving up after {MAX_PATH_ATTEMPTS} path attempts"));
                return None;
            }

            let captured: Rc<RefCell<Vec<(f64, Vec<CostEntryWithStep>)>>> =
                Rc::new(RefCell::new(Vec::new()));
            let next_path = {
                let sink = Rc::clone(&captured);
                let options = SearchPathOptions {
                    simple_mode: req.simple_mode,
                    required_settings: required_settings.clone(),
                    is_cancelled: None,
                    debug: Some(Box::new(move |entries, cost| {
                        sink.borrow_mut().push((cost, entries.to_vec()));
                    })),
                };
                let mut iter = self.graph.search_path(from_node, to_node, options);
                iter.next()
            };
            let Some(mut path) = next_path else {
                return None;
            };
            let (cost, costs) = captured
                .borrow_mut()
                .pop()
                .unwrap_or((f64::NAN, Vec::new()));
            self.trace_found_path(&path, cost, &costs);

            // Open-ended ANY outputs would need the extracted-files flow; no registered
            // handler produces them, so treat the path as a dead end.
            let open_ended = path
                .last()
                .is_some_and(|node| node.format.mime == special_formats::any().mime);
            if open_ended {
                self.trace.push(format!(
                    "skipping open-ended ANY path {}",
                    format_path(&path)
                ));
                self.mark_dead_end(&path, path.len());
                attempts += 1;
                continue;
            }

            if path
                .last()
                .is_some_and(|node| node.handler.name == to_choice.handler_name)
            {
                let last = path.len() - 1;
                path[last] = to_node.clone();
            }

            let distributed = distribute_options(&path, &req.settings);
            self.trace.push(format!(
                "trying {} [{}]",
                format_path(&distributed.path),
                distributed
                    .path
                    .iter()
                    .map(|node| node.handler.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" -> ")
            ));

            match self.attempt_convert_path(files, &distributed.path, warnings, attempt_errors) {
                Some(out_files) => {
                    if !distributed.unsupported.is_empty() {
                        let singular = distributed.unsupported.len() == 1;
                        warnings.push(format!(
                            "No step of this conversion supports {}, so {} ignored.",
                            distributed.unsupported.join(", "),
                            if singular { "it was" } else { "they were" }
                        ));
                    }
                    return Some(ConvertSuccess {
                        files: out_files,
                        path: distributed.path,
                        from: from_choice.clone(),
                        to: to_choice.clone(),
                    });
                }
                None => {
                    attempts += 1;
                }
            }
        }
    }

    fn trace_found_path(
        &mut self,
        path: &[ConvertPathNode],
        cost: f64,
        costs: &[CostEntryWithStep],
    ) {
        self.trace
            .push(format!("found path {} cost={cost:.4}", format_path(path)));
        for entry in costs {
            self.trace.push(format!(
                "  step {}: {} ({:.4})",
                entry.step, entry.reason, entry.cost
            ));
        }
    }

    fn mark_dead_end(&mut self, path: &[ConvertPathNode], prefix_len: usize) {
        let fragment = path[..prefix_len.min(path.len())].to_vec();
        self.trace
            .push(format!("marked dead end: {}", format_path(&fragment)));
        self.graph.add_dead_end_path(fragment);
    }

    /// Executes every step of `path`, mirroring `Converter.doConvert` and
    /// `attemptConvertPath`. On failure the executed prefix is registered as a dead end and
    /// `None` is returned.
    fn attempt_convert_path(
        &mut self,
        original_files: &[FileData],
        path: &[ConvertPathNode],
        warnings: &mut Warnings,
        attempt_errors: &mut Vec<String>,
    ) -> Option<Vec<FileData>> {
        let path_string = format_path(path);
        let mut files: Vec<FileData> = original_files.to_vec();
        if path.len() <= 1 {
            return None;
        }

        for i in 0..path.len() - 1 {
            let node_from = &path[i].format;
            let node_to = &path[i + 1].format;
            let handler_name = path[i + 1].handler.name.clone();

            let Some(handler_index) = self.registry.handler_index(&handler_name) else {
                let error = format!("{handler_name}: unknown handler");
                attempt_errors.push(error.clone());
                self.trace.push(format!("step {} failed: {error}", i + 1));
                self.mark_dead_end(path, i + 2);
                return None;
            };
            if let Err(error) = self.registry.ensure_initialized(handler_index) {
                let error = format!("{handler_name}: {}", error.message());
                attempt_errors.push(error.clone());
                self.trace.push(format!("step {} failed: {error}", i + 1));
                self.mark_dead_end(path, i + 2);
                return None;
            }

            // Resolve handler-local formats from the live handler definition.
            let formats = self.registry.handler_formats(handler_index);
            let any = special_formats::any();
            let input_format: Option<FileFormat> = formats
                .iter()
                .find(|candidate| candidate.from && same_format(Some(*candidate), Some(node_from)))
                .cloned()
                .or_else(|| {
                    let accepts_any = formats.iter().any(|candidate| {
                        candidate.from && same_format(Some(candidate), Some(&any))
                    });
                    if accepts_any {
                        Some(node_from.clone())
                    } else {
                        None
                    }
                });
            let outputs: Vec<FileFormat> = formats
                .iter()
                .filter(|candidate| candidate.to && same_format(Some(*candidate), Some(node_to)))
                .cloned()
                .collect();
            let output_format: Option<FileFormat> = outputs
                .iter()
                .find(|candidate| candidate.internal == node_to.internal)
                .cloned()
                .or_else(|| outputs.first().cloned());
            let (Some(input_format), Some(output_format)) = (input_format, output_format) else {
                let warning = format!(
                    "{handler_name} can't convert {} -> {} in this browser",
                    node_from.format, node_to.format
                );
                warnings.push(warning.clone());
                self.trace.push(format!("step {} failed: {warning}", i + 1));
                attempt_errors.push(format!(
                    "{handler_name}: {} -> {}: incompatible formats",
                    node_from.format, node_to.format
                ));
                self.mark_dead_end(path, i + 2);
                return None;
            };

            // `ctx.options = sanitizeOptions(outputFormat, path[1].options)` and dropped keys.
            let sanitized = sanitize_options(&output_format, path[i + 1].options.as_ref());
            if let Some(options) = &path[i + 1].options {
                let dropped: Vec<&str> = options
                    .keys()
                    .filter(|key| !sanitized.contains_key(key.as_str()))
                    .map(|key| key.as_str())
                    .collect();
                if !dropped.is_empty() {
                    warnings.push(format!(
                        "{handler_name} can't apply {} when converting to {}, ignoring.",
                        dropped.join(", "),
                        output_format.format
                    ));
                }
            }

            self.trace.push(format!(
                "step {}/{}: {} -> {} using {}",
                i + 1,
                path.len() - 1,
                node_from.format,
                node_to.format,
                handler_name
            ));

            let result = self.registry.handlers[handler_index].do_convert_with_options(
                &files,
                &input_format,
                &output_format,
                &sanitized,
            );
            let mut output_files = match result {
                Ok(output_files) => output_files,
                Err(error) => {
                    let failure = format!(
                        "Conversion path failed: {path_string} ({handler_name}: {} -> {}): {}",
                        node_from.format,
                        node_to.format,
                        error.message()
                    );
                    attempt_errors.push(failure.clone());
                    self.trace.push(format!("step {} failed: {failure}", i + 1));
                    self.mark_dead_end(path, i + 2);
                    return None;
                }
            };

            // Guess the folders: copy input paths when output count matches and none carry one.
            if output_files.len() == files.len()
                && files.iter().any(|file| file.path.is_some())
                && !output_files.iter().any(|file| file.path.is_some())
            {
                for (out_file, in_file) in output_files.iter_mut().zip(files.iter()) {
                    if let Some(folder) = &in_file.path {
                        out_file.path = Some(folder.clone());
                    }
                }
            }

            let validation_error = if output_files.iter().any(|file| file.bytes.is_empty()) {
                Some("Output is empty.")
            } else if !files.is_empty() && output_files.is_empty() {
                Some("No files produced.")
            } else {
                None
            };
            if let Some(message) = validation_error {
                let failure = format!(
                    "Conversion path failed: {path_string} ({handler_name}: {} -> {}): {message}",
                    node_from.format, node_to.format
                );
                attempt_errors.push(failure.clone());
                self.trace.push(format!("step {} failed: {failure}", i + 1));
                self.mark_dead_end(path, i + 2);
                return None;
            }

            files = output_files;
        }

        Some(files)
    }
}
