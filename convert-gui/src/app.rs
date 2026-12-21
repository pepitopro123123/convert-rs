//! State, input handling and background conversion worker for the ConvertRS
//! desktop UI. All painting lives in the child module `paint`.

mod paint;

use crate::catalog::{self, Catalog, CatalogFormat, Detection, Direction};
use crate::job::{self, FileOutcome, JobOptions, WorkerMsg};
use crate::theme::{self, Palette};
use convert_core::formats::Category;
use eframe::egui::{self, CursorIcon, Event, Id, Key, Pos2, Rect, Ui};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

// ---------------------------------------------------------------------------
// Data model
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct InputFile {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub ext_lower: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Upload,
    Pick,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PopupKind {
    Invalid,
    Help,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunState {
    Running,
    Paused,
    Done,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    Debug,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub plugin: Option<&'static str>,
    pub message: String,
    pub level: LogLevel,
    pub timestamp: String,
}

pub struct Run {
    pub state: RunState,
    pub outcomes: Vec<FileOutcome>,
    pub logs: Vec<LogEntry>,
    pub total: usize,
    pub done: usize,
    pub current: String,
    pub detail: Option<String>,
    pub cancel: Arc<AtomicBool>,
    pub rx: Option<Receiver<WorkerMsg>>,
    pub pct: f32,
}

impl Run {
    pub fn active(&self) -> bool {
        matches!(self.state, RunState::Running | RunState::Paused)
    }

    pub fn output_count(&self) -> usize {
        self.outcomes.iter().map(|o| o.outputs.len()).sum()
    }
}

/// Last complete `from -> to` choice, restored when the same input type returns.
#[derive(Clone, PartialEq, Eq)]
pub struct PrevSelection {
    pub file_ext: String,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FocusTarget {
    Search,
    OutputDir,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScrollKind {
    Format,
    Panel,
    Logs,
    Popup,
}

#[derive(Clone, Copy, Debug)]
pub struct ScrollRegion {
    pub rect: Rect,
    pub kind: ScrollKind,
    pub max: f32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    Noop,
    PopupDismiss,
    UploadSelectFiles,
    HomeLogo,
    OpenSettingsPopup,
    OpenHelpPopup,
    ViewFormats,
    SetDirection(Direction),
    FocusSearch,
    FocusOutputDir,
    SearchClear,
    ToggleCategory(Category),
    SelectFormat(String),
    ShowAll,
    ClearFilters,
    PanelReset,
    PanelClose,
    BrowseOutputDir,
    SetOverwrite(bool),
    ConfirmPopup,
    LinkHelpVideo,
    Back,
    Next,
    Convert,
    ToggleSettingsPanel,
    FooterSource,
    RemoveFile(u64),
    AddFiles,
    RunDiscard,
    RunSave,
    RunPause,
    RunResume,
    RunTryAgain,
    ToggleDarkMode,
}

#[derive(Clone)]
pub struct Hit {
    pub rect: Rect,
    pub action: Action,
    pub tooltip: Option<&'static str>,
}

pub const SEARCH_EDIT_ID: &str = "convert_search";
pub const OUTPUT_EDIT_ID: &str = "convert_output";

pub struct ConvertApp {
    pub dark: bool,
    pub palette: Palette,
    pub theme_applied: bool,
    pub catalog: Catalog,

    pub view: View,
    pub files: Vec<InputFile>,
    pub next_file_id: u64,
    pub active_file: Option<u64>,
    pub prev_selection: Option<PrevSelection>,

    pub from_id: Option<String>,
    pub to_id: Option<String>,
    pub direction: Direction,
    pub show_all: bool,

    pub search_input: String,
    pub last_search_input: String,
    pub search_term: String,
    pub search_debounce: Option<f64>,
    pub categories: HashSet<Category>,
    pub card_focus: Option<usize>,
    pub reveal_card: bool,
    pub pending_focus: Option<FocusTarget>,

    pub panel_open: bool,
    pub output_dir: String,
    pub overwrite: bool,
    pub popup: Option<PopupKind>,
    pub run: Option<Run>,

    pub upload_logo_spin_start: Option<f64>,
    pub tooltip_hover: Option<Action>,
    pub tooltip_since: f64,

    pub format_scroll: f32,
    pub panel_scroll: f32,
    pub logs_scroll: f32,
    pub popup_scroll: f32,
    pub logs_stick_bottom: bool,

    pub hits: Vec<Hit>,
    pub scroll_regions: Vec<ScrollRegion>,
    pub grid_cols: usize,
    pub grid_rows: usize,
    pub search_edit_rect: Rect,
    pub output_edit_rect: Rect,

    pub want_pick_files: bool,
    pub want_add_files: bool,
    pub want_pick_folder: bool,
    pub want_open: Option<PathBuf>,
    pub want_open_url: Option<String>,

    pub pointer: Option<Pos2>,
    pub time: f64,
    pub dragging: bool,
    pub dragged_name: Option<String>,
}

// ---------------------------------------------------------------------------
// Small platform helpers
// ---------------------------------------------------------------------------

/// `formatFileSize` from `FileInfo/index.tsx`: `<1024` bytes plain, else 1 decimal.
pub fn badge_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if value < KB * KB {
        format!("{:.1} KB", value / KB)
    } else if value < KB * KB * KB {
        format!("{:.1} MB", value / (KB * KB))
    } else {
        format!("{:.1} GB", value / (KB * KB * KB))
    }
}

pub fn plural(n: usize) -> String {
    format!("{n} file{}", if n == 1 { "" } else { "s" })
}

pub fn local_time_hms() -> String {
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct SystemTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLocalTime(lp_system_time: *mut SystemTime);
        }
        let mut st = SystemTime {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        // SAFETY: `st` is a valid, properly aligned SYSTEMTIME buffer.
        unsafe { GetLocalTime(&mut st) };
        format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let day = secs % 86_400;
        format!("{:02}:{:02}:{:02}", day / 3600, (day % 3600) / 60, day % 60)
    }
}

fn open_in_explorer(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if path.exists() {
            let raw = format!("/select,\"{}\"", path.display());
            let _ = std::process::Command::new("explorer.exe")
                .arg(raw)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        } else if let Some(parent) = path.parent() {
            let _ = std::process::Command::new("explorer.exe")
                .arg(parent)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let target = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
}

fn open_url(url: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

impl ConvertApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        theme::install_fonts(ctx);
        let dark = !matches!(ctx.system_theme(), Some(egui::Theme::Light));
        let mut app = Self {
            dark,
            palette: theme::palette(dark),
            theme_applied: false,
            catalog: Catalog::new(),
            view: View::Upload,
            files: Vec::new(),
            next_file_id: 1,
            active_file: None,
            prev_selection: None,
            from_id: None,
            to_id: None,
            direction: Direction::From,
            show_all: true,
            search_input: String::new(),
            last_search_input: String::new(),
            search_term: String::new(),
            search_debounce: None,
            categories: HashSet::new(),
            card_focus: None,
            reveal_card: false,
            pending_focus: None,
            panel_open: false,
            output_dir: String::new(),
            overwrite: false,
            popup: None,
            run: None,
            upload_logo_spin_start: None,
            tooltip_hover: None,
            tooltip_since: 0.0,
            format_scroll: 0.0,
            panel_scroll: 0.0,
            logs_scroll: 0.0,
            popup_scroll: 0.0,
            logs_stick_bottom: false,
            hits: Vec::new(),
            scroll_regions: Vec::new(),
            grid_cols: 1,
            grid_rows: 0,
            search_edit_rect: Rect::NOTHING,
            output_edit_rect: Rect::NOTHING,
            want_pick_files: false,
            want_add_files: false,
            want_pick_folder: false,
            want_open: None,
            want_open_url: None,
            pointer: None,
            time: 0.0,
            dragging: false,
            dragged_name: None,
        };
        let paths: Vec<PathBuf> = std::env::args_os()
            .skip(1)
            .map(PathBuf::from)
            .filter(|path| path.is_file())
            .collect();
        app.set_fresh_files(paths, ctx);
        app
    }

    // -- lookups -----------------------------------------------------------

    pub fn from_format(&self) -> Option<&CatalogFormat> {
        self.from_id
            .as_ref()
            .and_then(|id| self.catalog.from_format(id))
    }

    pub fn to_format(&self) -> Option<&CatalogFormat> {
        self.to_id
            .as_ref()
            .and_then(|id| self.catalog.to_format(id))
    }

    pub fn detection(&self) -> Option<Detection> {
        self.files
            .first()
            .map(|file| self.catalog.detect_file(&file.name))
    }

    pub fn matching_from(&self) -> HashMap<String, convert_core::detect_format::FormatMatch> {
        self.detection()
            .map(|detection| detection.matches)
            .unwrap_or_default()
    }

    pub fn current_rows(&self) -> Vec<&CatalogFormat> {
        let matching = self.matching_from();
        let other = if self.direction == Direction::To {
            self.from_format()
        } else {
            None
        };
        let term = self.search_term.to_lowercase();
        self.catalog.explorer_rows(
            self.direction,
            other,
            &matching,
            self.show_all,
            &term,
            &self.categories,
        )
    }

    pub fn from_count(&self) -> usize {
        if self.show_all || self.files.is_empty() {
            return self.catalog.from.len();
        }
        let matching = self.matching_from();
        self.catalog
            .from
            .iter()
            .filter(|format| matching.contains_key(&format.identifier))
            .count()
    }

    pub fn to_count(&self) -> usize {
        self.catalog.to.len()
    }

    /// Number of modified settings (controls the header badge and Reset button).
    pub fn active_settings_count(&self) -> usize {
        let mut count = 0;
        if !self.output_dir.trim().is_empty() {
            count += 1;
        }
        if self.overwrite {
            count += 1;
        }
        count
    }

    pub fn can_next(&self) -> bool {
        self.direction == Direction::From && self.from_id.is_some()
    }

    pub fn can_convert(&self) -> bool {
        self.direction == Direction::To
            && self.from_id.is_some()
            && self.to_id.is_some()
            && !self.files.is_empty()
            && self.run.is_none()
    }

    // -- state transitions -------------------------------------------------

    fn ensure_theme(&mut self, ctx: &egui::Context) {
        if !self.theme_applied || self.palette.dark != self.dark {
            self.palette = theme::apply(ctx, self.dark);
            self.theme_applied = true;
        }
    }

    fn clear_search(&mut self) {
        self.search_input.clear();
        self.last_search_input.clear();
        self.search_term.clear();
        self.search_debounce = None;
    }

    fn open_popup(&mut self, kind: PopupKind, ctx: &egui::Context) {
        self.popup = Some(kind);
        self.popup_scroll = 0.0;
        self.surrender_edits(ctx);
    }

    fn close_popup(&mut self) {
        self.popup = None;
        self.popup_scroll = 0.0;
    }

    fn surrender_edits(&mut self, ctx: &egui::Context) {
        ctx.memory_mut(|memory| {
            for id in [Id::new(SEARCH_EDIT_ID), Id::new(OUTPUT_EDIT_ID)] {
                if memory.has_focus(id) {
                    memory.surrender_focus(id);
                }
            }
        });
    }

    fn set_direction(&mut self, direction: Direction) {
        self.direction = direction;
        self.clear_search();
        self.format_scroll = 0.0;
        self.card_focus = None;
        self.pending_focus = Some(FocusTarget::Search);
    }

    fn ext_lower(path: &Path) -> String {
        path.extension()
            .map(|ext| ext.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    }

    fn make_file(&mut self, path: PathBuf) -> InputFile {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        let ext_lower = Self::ext_lower(&path);
        let id = self.next_file_id;
        self.next_file_id += 1;
        InputFile {
            id,
            path,
            name,
            size,
            ext_lower,
        }
    }

    fn sync_first_file(&mut self) {
        let first = self.files.first().map(|file| file.id);
        if first != self.active_file {
            self.active_file = first;
            self.first_file_effect();
        }
    }

    fn first_file_effect(&mut self) {
        self.card_focus = None;
        let Some(file) = self.files.first() else {
            self.from_id = None;
            self.to_id = None;
            self.direction = Direction::From;
            return;
        };
        let name = file.name.clone();
        let ext_lower = file.ext_lower.clone();
        self.show_all = false;
        if let Some(prev) = self.prev_selection.clone() {
            if prev.file_ext == ext_lower
                && self.catalog.from_format(&prev.from).is_some()
                && self.catalog.to_format(&prev.to).is_some()
            {
                self.from_id = Some(prev.from);
                self.to_id = Some(prev.to);
                self.direction = Direction::To;
                return;
            }
            if prev.file_ext != ext_lower {
                self.prev_selection = None;
            }
        }
        let detection = self.catalog.detect_file(&name);
        if let Some(auto) = self.catalog.auto_select(&detection) {
            self.from_id = Some(auto);
            self.to_id = None;
            self.direction = Direction::To;
        } else {
            self.from_id = None;
            self.to_id = None;
            self.direction = Direction::From;
        }
    }

    fn save_prev_selection(&mut self) {
        let value = match (self.files.first(), &self.from_id, &self.to_id) {
            (Some(file), Some(from), Some(to)) => Some(PrevSelection {
                file_ext: file.ext_lower.clone(),
                from: from.clone(),
                to: to.clone(),
            }),
            _ => None,
        };
        if let Some(value) = value {
            self.prev_selection = Some(value);
        }
    }

    fn set_fresh_files(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if paths.is_empty() {
            return;
        }
        let exts: HashSet<String> = paths.iter().map(|path| Self::ext_lower(path)).collect();
        if exts.len() > 1 {
            self.open_popup(PopupKind::Invalid, ctx);
            return;
        }
        self.files = paths.into_iter().map(|path| self.make_file(path)).collect();
        self.view = View::Pick;
        self.clear_search();
        self.format_scroll = 0.0;
        self.card_focus = None;
        self.run = None;
        self.direction = Direction::From;
        self.sync_first_file();
        ctx.request_repaint();
    }

    fn add_files(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if paths.is_empty() {
            return;
        }
        let mut exts: HashSet<String> = self
            .files
            .iter()
            .map(|file| file.ext_lower.clone())
            .collect();
        for path in &paths {
            exts.insert(Self::ext_lower(path));
        }
        if exts.len() > 1 {
            self.open_popup(PopupKind::Invalid, ctx);
            return;
        }
        let mut seen: HashSet<String> = self
            .files
            .iter()
            .map(|file| file.path.to_string_lossy().to_lowercase())
            .collect();
        let mut fresh = Vec::new();
        for path in paths {
            let key = path.to_string_lossy().to_lowercase();
            if seen.insert(key) {
                fresh.push(path);
            }
        }
        for path in fresh {
            let file = self.make_file(path);
            self.files.push(file);
        }
        self.sync_first_file();
        ctx.request_repaint();
    }

    fn remove_file(&mut self, id: u64, ctx: &egui::Context) {
        self.files.retain(|file| file.id != id);
        if self.files.is_empty() {
            self.go_home();
        } else {
            self.sync_first_file();
        }
        ctx.request_repaint();
    }

    /// Clears the selected files and returns to the upload card (keeps prior
    /// selection, category filters, conversion settings and the settings panel).
    fn go_home(&mut self) {
        self.run = None;
        self.files.clear();
        self.from_id = None;
        self.to_id = None;
        self.direction = Direction::From;
        self.view = View::Upload;
        self.active_file = None;
        self.clear_search();
        self.format_scroll = 0.0;
        self.card_focus = None;
        self.show_all = true;
        self.pending_focus = None;
    }

    fn start_run(&mut self, ctx: &egui::Context) {
        let Some(to) = self.to_format().cloned() else {
            return;
        };
        let paths: Vec<PathBuf> = self.files.iter().map(|file| file.path.clone()).collect();
        if paths.is_empty() {
            return;
        }
        let output_dir = {
            let trimmed = self.output_dir.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(PathBuf::from(trimmed))
            }
        };
        let options = JobOptions {
            target: to.format.format.clone(),
            output_dir,
            overwrite: self.overwrite,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel_thread = Arc::clone(&cancel);
        let ctx_thread = ctx.clone();
        std::thread::spawn(move || {
            for path in paths {
                if cancel_thread.load(Ordering::Relaxed) {
                    return;
                }
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let _ = tx.send(WorkerMsg::Started(name));
                ctx_thread.request_repaint();
                let outcome = job::convert_one(&path, &options);
                if cancel_thread.load(Ordering::Relaxed) {
                    return;
                }
                let _ = tx.send(WorkerMsg::Done(outcome));
                ctx_thread.request_repaint();
            }
            let _ = tx.send(WorkerMsg::Finished);
            ctx_thread.request_repaint();
        });
        self.run = Some(Run {
            state: RunState::Running,
            outcomes: Vec::new(),
            logs: Vec::new(),
            total: self.files.len(),
            done: 0,
            current: String::new(),
            detail: None,
            cancel,
            rx: Some(rx),
            pct: 0.0,
        });
        self.logs_stick_bottom = true;
        self.logs_scroll = 0.0;
        ctx.request_repaint();
    }

    fn pause_run(&mut self, ctx: &egui::Context) {
        if let Some(run) = self.run.as_mut() {
            if run.state == RunState::Running {
                run.cancel.store(true, Ordering::Relaxed);
                run.rx = None;
                run.state = RunState::Paused;
                ctx.request_repaint();
            }
        }
    }

    fn discard_run(&mut self, ctx: &egui::Context) {
        if let Some(mut run) = self.run.take() {
            run.cancel.store(true, Ordering::Relaxed);
            run.rx = None;
        }
        self.set_direction(Direction::To);
        ctx.request_repaint();
    }

    fn drain_worker(&mut self, ctx: &egui::Context) {
        let Some(mut run) = self.run.take() else {
            return;
        };
        let mut messages = Vec::new();
        if let Some(rx) = &run.rx {
            loop {
                match rx.try_recv() {
                    Ok(message) => messages.push(message),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        run.rx = None;
                        break;
                    }
                }
            }
        }
        let mut changed = false;
        for message in messages {
            let timestamp = local_time_hms();
            match message {
                WorkerMsg::Started(name) => {
                    run.current = name.clone();
                    run.logs.push(LogEntry {
                        plugin: None,
                        message: format!("Converting {name}..."),
                        level: LogLevel::Info,
                        timestamp: timestamp.clone(),
                    });
                    self.logs_stick_bottom = true;
                    changed = true;
                }
                WorkerMsg::Done(outcome) => {
                    run.done += 1;
                    if let Some(error) = &outcome.error {
                        run.logs.push(LogEntry {
                            plugin: None,
                            message: error.clone(),
                            level: LogLevel::Error,
                            timestamp: timestamp.clone(),
                        });
                    } else {
                        run.logs.push(LogEntry {
                            plugin: None,
                            message: format!("Converted {}", outcome.name),
                            level: LogLevel::Info,
                            timestamp: timestamp.clone(),
                        });
                    }
                    for warning in &outcome.warnings {
                        run.logs.push(LogEntry {
                            plugin: None,
                            message: warning.clone(),
                            level: LogLevel::Warn,
                            timestamp: timestamp.clone(),
                        });
                    }
                    if run.total > 0 {
                        run.pct = (run.done as f32 / run.total as f32).clamp(0.0, 1.0);
                    }
                    run.outcomes.push(outcome);
                    self.logs_stick_bottom = true;
                    changed = true;
                }
                WorkerMsg::Finished => {
                    run.rx = None;
                    let first_error = run.outcomes.iter().find_map(|o| o.error.clone());
                    if let Some(error) = first_error {
                        run.state = RunState::Error;
                        run.detail = Some(error);
                        run.logs.push(LogEntry {
                            plugin: None,
                            message: "Conversion finished with errors.".to_owned(),
                            level: LogLevel::Error,
                            timestamp,
                        });
                    } else {
                        run.state = RunState::Done;
                        let route: Vec<String> = run
                            .outcomes
                            .first()
                            .map(|first| first.route.clone())
                            .unwrap_or_default();
                        let from_ext = self
                            .from_format()
                            .map(|format| format.ext_upper())
                            .or_else(|| route.first().map(|name| name.to_uppercase()))
                            .unwrap_or_default();
                        let to_ext = self
                            .to_format()
                            .map(|format| format.ext_upper())
                            .or_else(|| route.last().map(|name| name.to_uppercase()))
                            .unwrap_or_default();
                        run.detail = Some(format!(
                            "{from_ext} \u{2192} {to_ext} via {}",
                            route.join(" \u{2192} ")
                        ));
                        run.logs.push(LogEntry {
                            plugin: None,
                            message: "Conversion finished.".to_owned(),
                            level: LogLevel::Info,
                            timestamp,
                        });
                    }
                    run.pct = 1.0;
                    self.logs_stick_bottom = true;
                    changed = true;
                }
            }
        }
        if changed {
            ctx.request_repaint();
        }
        self.run = Some(run);
    }

    // -- actions -----------------------------------------------------------

    pub fn apply(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Noop => {}
            Action::PopupDismiss => self.close_popup(),
            Action::ConfirmPopup => self.close_popup(),
            Action::UploadSelectFiles => self.want_pick_files = true,
            Action::AddFiles => self.want_add_files = true,
            Action::BrowseOutputDir => self.want_pick_folder = true,
            Action::HomeLogo => {
                if !self.run.as_ref().map(Run::active).unwrap_or(false) {
                    if self.view == View::Upload {
                        self.upload_logo_spin_start = Some(self.time);
                    }
                    self.go_home();
                }
            }
            Action::OpenSettingsPopup => self.open_popup(PopupKind::Settings, ctx),
            Action::OpenHelpPopup => self.open_popup(PopupKind::Help, ctx),
            Action::ViewFormats => {
                self.run = None;
                self.files.clear();
                self.active_file = None;
                self.from_id = None;
                self.to_id = None;
                self.direction = Direction::From;
                self.show_all = true;
                self.view = View::Pick;
                self.clear_search();
                self.format_scroll = 0.0;
                self.card_focus = None;
                self.pending_focus = Some(FocusTarget::Search);
            }
            Action::SetDirection(direction) => self.set_direction(direction),
            Action::FocusSearch => self.pending_focus = Some(FocusTarget::Search),
            Action::FocusOutputDir => self.pending_focus = Some(FocusTarget::OutputDir),
            Action::SearchClear => {
                self.clear_search();
                self.card_focus = None;
                self.format_scroll = 0.0;
                self.pending_focus = Some(FocusTarget::Search);
            }
            Action::ToggleCategory(category) => {
                if self.categories.contains(&category) {
                    self.categories.remove(&category);
                } else {
                    self.categories.insert(category);
                }
                self.card_focus = None;
                self.format_scroll = 0.0;
            }
            Action::SelectFormat(id) => {
                if self.direction == Direction::From {
                    if self.from_id.as_deref() == Some(id.as_str()) {
                        self.from_id = None;
                    } else {
                        self.from_id = Some(id);
                    }
                } else if self.to_id.as_deref() == Some(id.as_str()) {
                    self.to_id = None;
                } else {
                    self.to_id = Some(id);
                }
            }
            Action::ShowAll => {
                self.show_all = true;
                self.card_focus = None;
                self.format_scroll = 0.0;
                self.pending_focus = Some(FocusTarget::Search);
            }
            Action::ClearFilters => {
                self.categories.clear();
                self.clear_search();
                self.card_focus = None;
                self.format_scroll = 0.0;
                self.pending_focus = Some(FocusTarget::Search);
            }
            Action::PanelReset => {
                self.output_dir.clear();
                self.overwrite = false;
            }
            Action::PanelClose => self.panel_open = false,
            Action::SetOverwrite(value) => self.overwrite = value,
            Action::LinkHelpVideo => {
                self.want_open_url = Some("https://youtu.be/btUbcsTbaV8".to_owned());
            }
            Action::Back => {
                if self.direction == Direction::To {
                    self.set_direction(Direction::From);
                }
            }
            Action::Next => {
                if self.can_next() {
                    self.set_direction(Direction::To);
                }
            }
            Action::Convert => {
                if self.can_convert() {
                    self.start_run(ctx);
                }
            }
            Action::ToggleSettingsPanel => {
                if self.run.is_none() {
                    self.panel_open = !self.panel_open;
                }
            }
            Action::FooterSource => {
                self.want_open_url = Some("https://github.com/p2r3/convert".to_owned());
            }
            Action::RemoveFile(id) => self.remove_file(id, ctx),
            Action::RunDiscard => self.discard_run(ctx),
            Action::RunSave => {
                let first_output = self.run.as_ref().and_then(|run| {
                    run.outcomes
                        .iter()
                        .flat_map(|outcome| outcome.outputs.iter())
                        .map(|output| output.path.clone())
                        .next()
                });
                if let Some(path) = first_output {
                    self.want_open = Some(path);
                    ctx.request_repaint();
                }
            }
            Action::RunPause => self.pause_run(ctx),
            Action::RunResume | Action::RunTryAgain => {
                if self.run.as_ref().map(|run| !run.active()).unwrap_or(false) {
                    self.start_run(ctx);
                }
            }
            Action::ToggleDarkMode => {
                self.dark = !self.dark;
                ctx.request_repaint();
            }
        }
    }

    // -- per-frame logic ---------------------------------------------------

    fn handle_drop_input(&mut self, ctx: &egui::Context) {
        let (dropped, hovered_len, hovered_name): (Vec<PathBuf>, usize, Option<String>) = ctx
            .input(|input| {
                let dropped = input
                    .raw
                    .dropped_files
                    .iter()
                    .filter_map(|file| {
                        let path = file.path();
                        if path.as_os_str().is_empty() {
                            None
                        } else {
                            Some(path.to_path_buf())
                        }
                    })
                    .collect();
                let hovered_len = input.raw.hovered_files.len();
                let hovered_name = input.raw.hovered_files.iter().find_map(|file| {
                    file.path.as_ref().and_then(|path| {
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                });
                (dropped, hovered_len, hovered_name)
            });
        self.dragging = hovered_len > 0;
        self.dragged_name = hovered_name;
        if !dropped.is_empty() && self.popup.is_none() && self.run.is_none() {
            self.set_fresh_files(dropped, ctx);
        }
    }

    fn handle_dialogs(&mut self, ctx: &egui::Context) {
        if self.want_pick_files {
            self.want_pick_files = false;
            if let Some(paths) = rfd::FileDialog::new()
                .set_title("Select files to convert")
                .pick_files()
            {
                self.set_fresh_files(paths, ctx);
            }
        }
        if self.want_add_files {
            self.want_add_files = false;
            if self.run.is_none() {
                if let Some(paths) = rfd::FileDialog::new().set_title("Add files").pick_files() {
                    self.add_files(paths, ctx);
                }
            }
        }
        if self.want_pick_folder {
            self.want_pick_folder = false;
            if let Some(folder) = rfd::FileDialog::new()
                .set_title("Choose output folder")
                .pick_folder()
            {
                self.output_dir = folder.to_string_lossy().into_owned();
                ctx.request_repaint();
            }
        }
        if let Some(path) = self.want_open.take() {
            open_in_explorer(&path);
        }
        if let Some(url) = self.want_open_url.take() {
            open_url(&url);
        }
    }

    fn handle_wheel(&mut self, ctx: &egui::Context) {
        let delta = ctx.input(|input| input.smooth_scroll_delta);
        if delta.y == 0.0 {
            return;
        }
        let Some(pos) = self.pointer else {
            return;
        };
        let region = self
            .scroll_regions
            .iter()
            .rev()
            .find(|region| region.rect.contains(pos))
            .copied();
        let Some(region) = region else {
            return;
        };
        let next = |current: f32| (current - delta.y).clamp(0.0, region.max);
        match region.kind {
            ScrollKind::Format => self.format_scroll = next(self.format_scroll),
            ScrollKind::Panel => self.panel_scroll = next(self.panel_scroll),
            ScrollKind::Popup => self.popup_scroll = next(self.popup_scroll),
            ScrollKind::Logs => {
                self.logs_scroll = next(self.logs_scroll);
                self.logs_stick_bottom = self.logs_scroll >= region.max - 0.5;
            }
        }
        ctx.request_repaint();
    }

    fn handle_debounce(&mut self, ctx: &egui::Context) {
        if self.search_input != self.last_search_input {
            self.last_search_input = self.search_input.clone();
            self.search_debounce = Some(self.time + 0.2);
        }
        if let Some(due) = self.search_debounce {
            if self.time >= due {
                let term = catalog::normalize_search_term(&self.search_input);
                if term != self.search_term {
                    self.search_term = term;
                    self.card_focus = None;
                    self.format_scroll = 0.0;
                }
                self.search_debounce = None;
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_secs_f64((due - self.time).max(0.0)));
            }
        }
    }

    fn apply_search_now(&mut self, ctx: &egui::Context) {
        self.last_search_input = self.search_input.clone();
        self.search_term = catalog::normalize_search_term(&self.search_input);
        self.search_debounce = None;
        self.format_scroll = 0.0;
        let ids: Vec<String> = self
            .current_rows()
            .iter()
            .map(|row| row.identifier.clone())
            .collect();
        let selected = match self.direction {
            Direction::From => self.from_id.as_deref(),
            Direction::To => self.to_id.as_deref(),
        };
        let index = selected
            .and_then(|id| ids.iter().position(|row| row == id))
            .unwrap_or(0);
        self.card_focus = if ids.is_empty() { None } else { Some(index) };
        self.pending_focus = None;
        ctx.memory_mut(|memory| {
            memory.surrender_focus(Id::new(SEARCH_EDIT_ID));
        });
        ctx.request_repaint();
    }

    fn handle_keyboard(&mut self, ctx: &egui::Context) {
        let events = ctx.input(|input| input.events.clone());
        let modifiers = ctx.input(|input| input.modifiers);
        let search_focused = ctx.memory(|memory| memory.has_focus(Id::new(SEARCH_EDIT_ID)));
        let output_focused = ctx.memory(|memory| memory.has_focus(Id::new(OUTPUT_EDIT_ID)));
        let plain = !(modifiers.ctrl || modifiers.alt || modifiers.command);
        let can_type = self.view == View::Pick
            && self.run.is_none()
            && self.popup.is_none()
            && !self.panel_open
            && plain
            && !search_focused
            && !output_focused;

        for event in &events {
            match event {
                Event::Text(text) => {
                    if can_type && text.chars().any(|c| !c.is_whitespace()) {
                        self.search_input.push_str(text);
                        self.pending_focus = Some(FocusTarget::Search);
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers: event_mods,
                    ..
                } => {
                    let plain_event = !(event_mods.ctrl || event_mods.alt || event_mods.command);
                    if !plain_event {
                        continue;
                    }
                    if *key == Key::Escape {
                        if self.popup.is_some() {
                            self.close_popup();
                        } else if output_focused && self.panel_open {
                            self.panel_open = false;
                            ctx.memory_mut(|memory| {
                                memory.surrender_focus(Id::new(OUTPUT_EDIT_ID));
                            });
                        } else if self.view == View::Pick && self.run.is_none() {
                            if !self.search_input.is_empty() {
                                self.clear_search();
                                self.card_focus = None;
                                self.format_scroll = 0.0;
                                self.pending_focus = Some(FocusTarget::Search);
                            } else if self.panel_open {
                                self.panel_open = false;
                            } else if self.direction == Direction::To {
                                self.set_direction(Direction::From);
                            }
                        }
                        continue;
                    }
                    if self.popup.is_some() {
                        if *key == Key::Enter
                            && !*repeat
                            && !matches!(self.popup, Some(PopupKind::Settings))
                        {
                            self.close_popup();
                        }
                        continue;
                    }
                    if self.view != View::Pick || self.run.is_some() {
                        continue;
                    }
                    if search_focused {
                        if *key == Key::Enter || *key == Key::ArrowDown {
                            self.apply_search_now(ctx);
                        }
                        continue;
                    }
                    if output_focused || self.panel_open {
                        continue;
                    }
                    match key {
                        Key::ArrowLeft
                        | Key::ArrowRight
                        | Key::ArrowUp
                        | Key::ArrowDown
                        | Key::Home
                        | Key::End => {
                            let len = self.current_rows().len();
                            if len == 0 {
                                continue;
                            }
                            let selected = match self.direction {
                                Direction::From => self.from_id.clone(),
                                Direction::To => self.to_id.clone(),
                            };
                            let selected_index = selected.and_then(|id| {
                                self.current_rows()
                                    .iter()
                                    .position(|row| row.identifier == id)
                            });
                            let base = self.card_focus.unwrap_or(selected_index.unwrap_or(0));
                            let cols = self.grid_cols.max(1);
                            let index = match key {
                                Key::ArrowLeft => base.saturating_sub(1),
                                Key::ArrowRight => (base + 1).min(len - 1),
                                Key::ArrowUp => base.saturating_sub(cols),
                                Key::ArrowDown => (base + cols).min(len - 1),
                                Key::Home => 0,
                                Key::End => len - 1,
                                _ => base,
                            };
                            if self.card_focus != Some(index) {
                                self.card_focus = Some(index);
                                self.reveal_card = true;
                                ctx.request_repaint();
                            }
                        }
                        Key::Enter => {
                            if *repeat {
                                continue;
                            }
                            let Some(index) = self.card_focus else {
                                continue;
                            };
                            let rows = self.current_rows();
                            let Some(row) = rows.get(index) else {
                                continue;
                            };
                            let id = row.identifier.clone();
                            if self.direction == Direction::From {
                                self.from_id = Some(id);
                                self.set_direction(Direction::To);
                                ctx.request_repaint();
                            } else if self.to_id.as_deref() == Some(id.as_str()) {
                                if self.can_convert() {
                                    self.start_run(ctx);
                                }
                            } else {
                                self.to_id = Some(id);
                                ctx.request_repaint();
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    fn logic_step(&mut self, ctx: &egui::Context) {
        self.time = ctx.input(|input| input.time);
        self.pointer = ctx.input(|input| input.pointer.hover_pos());
        self.ensure_theme(ctx);
        self.sync_first_file();
        self.save_prev_selection();
        self.handle_drop_input(ctx);
        self.drain_worker(ctx);
        self.handle_dialogs(ctx);
        self.handle_keyboard(ctx);
        self.handle_wheel(ctx);
        self.handle_debounce(ctx);
    }

    fn apply_pending_focus(&mut self, ctx: &egui::Context) {
        if let Some(target) = self.pending_focus.take() {
            let id = match target {
                FocusTarget::Search => Id::new(SEARCH_EDIT_ID),
                FocusTarget::OutputDir => Id::new(OUTPUT_EDIT_ID),
            };
            ctx.memory_mut(|memory| memory.request_focus(id));
            ctx.request_repaint();
        }
    }

    fn handle_pointer(&mut self, ctx: &egui::Context) {
        let pointer_pos = ctx.input(|input| input.pointer.hover_pos());
        let clicked = ctx.input(|input| input.pointer.primary_clicked());
        let interact_pos = ctx.input(|input| input.pointer.interact_pos());

        let mut cursor = CursorIcon::Default;
        if let Some(pos) = pointer_pos {
            if let Some(hit) = self.hits.iter().rev().find(|hit| hit.rect.contains(pos)) {
                if hit.action != Action::Noop {
                    cursor = CursorIcon::PointingHand;
                }
            }
            if cursor != CursorIcon::PointingHand
                && (self.search_edit_rect.contains(pos) || self.output_edit_rect.contains(pos))
            {
                cursor = CursorIcon::Text;
            }
        }
        ctx.set_cursor_icon(cursor);

        if clicked {
            if let Some(pos) = interact_pos {
                let inside_edit =
                    self.search_edit_rect.contains(pos) || self.output_edit_rect.contains(pos);
                if !inside_edit {
                    self.surrender_edits(ctx);
                }
                let action = self
                    .hits
                    .iter()
                    .rev()
                    .find(|hit| hit.rect.contains(pos))
                    .map(|hit| hit.action.clone());
                if let Some(action) = action {
                    if action != Action::Noop {
                        self.apply(action, ctx);
                    }
                }
            }
        }
    }

    fn ui_step(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.paint(ui, &ctx);
        self.apply_pending_focus(&ctx);
        self.handle_pointer(&ctx);
        self.paint_tooltip(&ctx);
    }
}

impl eframe::App for ConvertApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.logic_step(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.ui_step(ui);
    }
}
