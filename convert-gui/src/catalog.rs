//! Format catalog, popularity ranking and file detection for the GUI.
//!
//! This ports the parts of the web app's `FormatRanking.ts`, `FormatExplorer`
//! and `Conversion` page that decide which formats are offered, how they are
//! scored and which format a dropped file probably is. Only the handlers
//! compiled into the Rust binary are present, so formats are deduplicated by
//! their identifier (first handler in registration order wins).

use convert_cli::registry::{FormatChoice, Registry};
use convert_cli::resolve::detect_matches;
use convert_core::detect_format::{FileLike, FormatMatch};
use convert_core::format_handler::{FileFormat, format_identifier, same_format};
use convert_core::formats::{Category, is_category};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Direction of the format explorer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    From,
    To,
}

impl Direction {
    pub fn is_to(self) -> bool {
        matches!(self, Direction::To)
    }
}

/// One format offered in the explorer.
#[derive(Clone)]
pub struct CatalogFormat {
    pub identifier: String,
    pub format: FileFormat,
    pub handler_name: String,
    /// Union of the categories of every handler format sharing this short name
    /// (`collectFormatCategories`).
    pub categories: Vec<Category>,
}

impl CatalogFormat {
    pub fn ext_upper(&self) -> String {
        self.format.extension.to_uppercase()
    }
}

#[derive(Default, Clone)]
pub struct CategoryStats {
    pub r#in: f64,
    pub out: f64,
    pub to: HashMap<String, f64>,
}

#[derive(Default, Clone)]
pub struct FormatStats {
    pub r#in: f64,
    pub out: f64,
    pub web: f64,
    pub web_category: Option<String>,
    pub to: Option<HashMap<String, f64>>,
    pub pairs: HashMap<String, f64>,
}

/// `src/ui/popularity.json`, embedded in the binary next to the fonts.
#[derive(Default, Clone)]
pub struct Popularity {
    pub categories: HashMap<String, CategoryStats>,
    pub formats: HashMap<String, FormatStats>,
}

fn json_f64(value: Option<&Value>) -> f64 {
    value.and_then(Value::as_f64).unwrap_or(0.0)
}

fn json_number_map(value: Option<&Value>) -> HashMap<String, f64> {
    let mut map = HashMap::new();
    if let Some(Value::Object(entries)) = value {
        for (key, value) in entries {
            if let Some(number) = value.as_f64() {
                map.insert(key.clone(), number);
            }
        }
    }
    map
}

impl Popularity {
    pub fn embedded() -> Self {
        Self::parse(include_str!("../assets/popularity.json"))
    }

    pub fn parse(json: &str) -> Self {
        let Ok(root) = serde_json::from_str::<Value>(json) else {
            return Self::default();
        };
        let mut popularity = Self::default();
        if let Some(Value::Object(categories)) = root.get("categories") {
            for (name, value) in categories {
                let to = value
                    .get("to")
                    .map(|to| json_number_map(Some(to)))
                    .unwrap_or_default();
                popularity.categories.insert(
                    name.clone(),
                    CategoryStats {
                        r#in: json_f64(value.get("in")),
                        out: json_f64(value.get("out")),
                        to,
                    },
                );
            }
        }
        if let Some(Value::Object(formats)) = root.get("formats") {
            for (name, value) in formats {
                let to = value
                    .get("to")
                    .filter(|to| to.is_object())
                    .map(|to| json_number_map(Some(to)));
                popularity.formats.insert(
                    name.clone(),
                    FormatStats {
                        r#in: json_f64(value.get("in")),
                        out: json_f64(value.get("out")),
                        web: json_f64(value.get("web")),
                        web_category: value
                            .get("webCategory")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        to,
                        pairs: json_number_map(value.get("pairs")),
                    },
                );
            }
        }
        popularity
    }
}

/// Matching information for the first selected file.
pub struct Detection {
    /// Match quality for every matched format identifier.
    pub matches: HashMap<String, FormatMatch>,
    /// Best match first (`Vec` because ordering decides auto-selection).
    pub ordered: Vec<(String, FormatMatch)>,
}

/// The full catalog of compiled handlers' formats.
pub struct Catalog {
    /// Deduplicated `from` formats in registration order.
    pub from: Vec<CatalogFormat>,
    /// Deduplicated `to` formats in registration order.
    pub to: Vec<CatalogFormat>,
    pub from_by_id: HashMap<String, usize>,
    pub to_by_id: HashMap<String, usize>,
    /// All raw from choices (before dedupe) used for detection.
    from_choices_raw: Vec<FormatChoice>,
    /// Collected categories per short format name.
    pub collected: HashMap<String, Vec<Category>>,
    pub popularity: Popularity,
    pub handler_count: usize,
}

impl Catalog {
    pub fn new() -> Self {
        let registry = Registry::new();
        let choices = registry.all_choices();
        let handler_count = registry.handlers.len();

        // Union categories across every handler format sharing a short name.
        let mut collected: HashMap<String, Vec<Category>> = HashMap::new();
        for choice in &choices {
            let entry = collected.entry(choice.format.format.clone()).or_default();
            for category in choice.format.category.to_vec() {
                if !entry.contains(&category) {
                    entry.push(category);
                }
            }
        }

        let mut from: Vec<CatalogFormat> = Vec::new();
        let mut to: Vec<CatalogFormat> = Vec::new();
        let mut from_by_id: HashMap<String, usize> = HashMap::new();
        let mut to_by_id: HashMap<String, usize> = HashMap::new();
        let mut from_choices_raw: Vec<FormatChoice> = Vec::new();

        for choice in &choices {
            if choice.format.from {
                from_choices_raw.push(choice.clone());
            }
            let identifier = format_identifier(&choice.format);
            let make = || {
                let categories = collected
                    .get(&choice.format.format)
                    .cloned()
                    .unwrap_or_else(|| choice.format.category.to_vec());
                CatalogFormat {
                    identifier: identifier.clone(),
                    format: choice.format.clone(),
                    handler_name: choice.handler_name.clone(),
                    categories,
                }
            };
            if choice.format.from && !from_by_id.contains_key(&identifier) {
                from_by_id.insert(identifier.clone(), from.len());
                from.push(make());
            }
            if choice.format.to && !to_by_id.contains_key(&identifier) {
                to_by_id.insert(identifier.clone(), to.len());
                to.push(make());
            }
        }

        Self {
            from,
            to,
            from_by_id,
            to_by_id,
            from_choices_raw,
            collected,
            popularity: Popularity::embedded(),
            handler_count,
        }
    }

    pub fn from_format(&self, id: &str) -> Option<&CatalogFormat> {
        self.from_by_id.get(id).map(|&index| &self.from[index])
    }

    pub fn to_format(&self, id: &str) -> Option<&CatalogFormat> {
        self.to_by_id.get(id).map(|&index| &self.to[index])
    }

    pub fn format_in(&self, direction: Direction, id: &str) -> Option<&CatalogFormat> {
        match direction {
            Direction::From => self.from_format(id),
            Direction::To => self.to_format(id),
        }
    }

    /// Categories of `format` from the collected map, falling back to its own.
    fn categories_of<'a>(
        &'a self,
        format: &'a FileFormat,
        fallback: &'a [Category],
    ) -> Vec<Category> {
        self.collected
            .get(&format.format)
            .cloned()
            .unwrap_or_else(|| fallback.to_vec())
    }

    /// Share of `from` conversions that go to category `to`.
    fn predict_category(&self, from: &FileFormat, to: Category) -> Option<f64> {
        if let Some(specific) = self
            .popularity
            .formats
            .get(&from.format)
            .and_then(|stats| stats.to.as_ref())
        {
            return Some(specific.get(to.as_str()).copied().unwrap_or(0.0));
        }
        let from_categories = self
            .collected
            .get(&from.format)
            .cloned()
            .unwrap_or_else(|| from.category.to_vec());
        let general: Vec<Option<&HashMap<String, f64>>> = from_categories
            .iter()
            .map(|category| {
                self.popularity
                    .categories
                    .get(category.as_str())
                    .map(|stats| &stats.to)
            })
            .collect();
        if !general.iter().any(Option::is_some) {
            return None;
        }
        let best = general
            .iter()
            .flatten()
            .map(|shares| shares.get(to.as_str()).copied().unwrap_or(0.0))
            .fold(0.0_f64, f64::max);
        Some(best.max(0.0))
    }

    fn rank_score(
        &self,
        format: &CatalogFormat,
        direction: Direction,
        other: Option<&CatalogFormat>,
    ) -> f64 {
        if let Some(other) = other {
            if same_format(Some(&other.format), Some(&format.format)) {
                return f64::NEG_INFINITY;
            }
        }
        let side = if direction.is_to() { "out" } else { "in" };
        let stats = self.popularity.formats.get(&format.format.format);
        let cats = &format.categories;

        let mut pair = 0.0;
        let mut prediction = 0.0;
        let mut same_category = 0.0;
        if let Some(other) = other {
            let (from_fmt, to_fmt) = if direction.is_to() {
                (&other.format, &format.format)
            } else {
                (&format.format, &other.format)
            };
            pair = self
                .popularity
                .formats
                .get(&from_fmt.format)
                .and_then(|stats| stats.pairs.get(&to_fmt.format))
                .copied()
                .unwrap_or(0.0);
            let to_categories = self.categories_of(to_fmt, &other.categories);
            let predictions: Vec<Option<f64>> = to_categories
                .iter()
                .map(|category| self.predict_category(from_fmt, *category))
                .collect();
            prediction = predictions
                .into_iter()
                .flatten()
                .fold(0.0_f64, f64::max)
                .max(0.0);
            let other_categories = &other.categories;
            if cats
                .iter()
                .any(|category| other_categories.contains(category))
            {
                same_category = 1.0;
            }
        }

        let web_category = stats
            .and_then(|stats| stats.web_category.as_deref())
            .filter(|category| is_category(category));
        let popularity = web_category
            .and_then(|category| self.popularity.categories.get(category))
            .map(|stats| if side == "out" { stats.out } else { stats.r#in })
            .unwrap_or(0.0)
            * stats.map(|stats| stats.web).unwrap_or(0.0);

        let volume = stats
            .map(|stats| if side == "out" { stats.out } else { stats.r#in })
            .unwrap_or(0.0);

        1.0 * pair
            + 0.001 * volume
            + 1000.0 * popularity
            + 1000.0 * same_category
            + 500.0 * prediction
    }

    /// `generateSearchIndex` + category/term filtering from `FormatExplorer`.
    ///
    /// Returns the rows in display order.
    pub fn explorer_rows(
        &self,
        direction: Direction,
        other: Option<&CatalogFormat>,
        matching_from: &HashMap<String, FormatMatch>,
        show_all: bool,
        term_lower: &str,
        categories: &HashSet<Category>,
    ) -> Vec<&CatalogFormat> {
        let source = match direction {
            Direction::From => &self.from,
            Direction::To => &self.to,
        };

        let mut seen: HashSet<&str> = HashSet::new();
        let mut rows: Vec<&CatalogFormat> = Vec::new();
        for row in source {
            if direction == Direction::From
                && !show_all
                && !matching_from.contains_key(&row.identifier)
            {
                continue;
            }
            if !seen.insert(row.identifier.as_str()) {
                continue;
            }
            rows.push(row);
        }

        rows.sort_by(|a, b| {
            let sa = self.rank_score(a, direction, other);
            let sb = self.rank_score(b, direction, other);
            sb.total_cmp(&sa)
        });

        if direction == Direction::From {
            rows.sort_by_key(|row| {
                matching_from
                    .get(&row.identifier)
                    .map(|matched| matched.rank())
                    .unwrap_or(4)
            });
        }

        if !categories.is_empty() {
            rows.retain(|row| row.categories.iter().any(|c| categories.contains(c)));
        }
        if !term_lower.is_empty() {
            rows.retain(|row| format_matches_search(row, term_lower));
        }
        rows
    }

    /// `getMatchingFromFormats`: loose detection over all from-formats of the
    /// first file, deduplicated by identifier in match order.
    pub fn detect_file(&self, file_name: &str) -> Detection {
        let file = FileLike::new(file_name);
        let detected = detect_matches(&self.from_choices_raw, &file);
        let mut matches: HashMap<String, FormatMatch> = HashMap::new();
        let mut ordered: Vec<(String, FormatMatch)> = Vec::new();
        for entry in detected {
            let identifier = format_identifier(&entry.choice.format);
            if !self.from_by_id.contains_key(&identifier) {
                continue;
            }
            if matches.insert(identifier.clone(), entry.match_).is_none() {
                ordered.push((identifier, entry.match_));
            }
        }
        Detection { matches, ordered }
    }

    /// `autoSelectOption` in simple mode: an exact first match or a single
    /// unique format identifier selects the input format automatically.
    pub fn auto_select(&self, detection: &Detection) -> Option<String> {
        let (first_id, first_match) = detection.ordered.first()?;
        if *first_match == FormatMatch::Exact {
            return Some(first_id.clone());
        }
        if detection.ordered.len() == 1 {
            return Some(first_id.clone());
        }
        None
    }
}

/// `matchesFormatSearch`: case-insensitive substring over the format fields.
pub fn format_matches_search(row: &CatalogFormat, term_lower: &str) -> bool {
    if term_lower.is_empty() {
        return true;
    }
    let format = &row.format;
    format.name.to_lowercase().contains(term_lower)
        || format.format.to_lowercase().contains(term_lower)
        || format.extension.to_lowercase().contains(term_lower)
        || format.mime.to_lowercase().contains(term_lower)
        || format.internal.to_lowercase().contains(term_lower)
        || row.handler_name.to_lowercase().contains(term_lower)
}

/// `normalizeSearchTerm`: trim and drop one leading dot.
pub fn normalize_search_term(term: &str) -> String {
    let trimmed = term.trim();
    trimmed.strip_prefix('.').unwrap_or(trimmed).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_counts_are_deduplicated() {
        let catalog = Catalog::new();
        let from_ids: HashSet<&str> = catalog.from.iter().map(|f| f.identifier.as_str()).collect();
        let to_ids: HashSet<&str> = catalog.to.iter().map(|f| f.identifier.as_str()).collect();
        assert_eq!(from_ids.len(), catalog.from.len());
        assert_eq!(to_ids.len(), catalog.to.len());
        assert_eq!(catalog.from.len(), 42, "input formats");
        assert_eq!(catalog.to.len(), 30, "output formats");
        assert_eq!(catalog.handler_count, 10);
    }

    #[test]
    fn popularity_parses_embedded_json() {
        let popularity = Popularity::embedded();
        assert!(popularity.categories.contains_key("image"));
        assert!(popularity.formats.contains_key("json"));
        assert!(popularity.formats["json"].to.is_some());
    }

    #[test]
    fn toon_file_detects_toon_and_auto_selects() {
        let catalog = Catalog::new();
        let detection = catalog.detect_file("sample.toon");
        assert!(!detection.matches.is_empty());
        let (first_id, first_match) = &detection.ordered[0];
        // `.toon` is not in the bundled MIME table, so it is an extension match.
        assert_eq!(*first_match, FormatMatch::Extension);
        assert_eq!(catalog.from_format(first_id).unwrap().format.format, "toon");
        assert_eq!(
            catalog.auto_select(&detection).as_deref(),
            Some(first_id.as_str())
        );
    }

    #[test]
    fn json_file_has_exact_match_and_auto_selects() {
        let catalog = Catalog::new();
        let detection = catalog.detect_file("sample.json");
        assert!(detection.matches.values().any(|m| *m == FormatMatch::Exact));
        let selected = catalog.auto_select(&detection).expect("auto-selected");
        assert_eq!(
            catalog.from_format(&selected).unwrap().format.extension,
            "json"
        );
    }

    #[test]
    fn explorer_hides_unmatched_when_not_show_all() {
        let catalog = Catalog::new();
        let detection = catalog.detect_file("sample.toon");
        let rows = catalog.explorer_rows(
            Direction::From,
            None,
            &detection.matches,
            false,
            "",
            &HashSet::new(),
        );
        assert!(!rows.is_empty());
        assert!(
            rows.iter()
                .all(|row| detection.matches.contains_key(&row.identifier))
        );
        // The exact match is ranked first.
        assert_eq!(rows[0].format.format, "toon");
    }

    #[test]
    fn show_all_lists_every_from_format() {
        let catalog = Catalog::new();
        let detection = catalog.detect_file("sample.toon");
        let rows = catalog.explorer_rows(
            Direction::From,
            None,
            &detection.matches,
            true,
            "",
            &HashSet::new(),
        );
        assert_eq!(rows.len(), catalog.from.len());
    }

    #[test]
    fn to_rows_exclude_selected_input_and_rank_with_other() {
        let catalog = Catalog::new();
        let toon = catalog
            .from_format(&catalog.detect_file("sample.toon").ordered[0].0)
            .unwrap();
        let rows = catalog.explorer_rows(
            Direction::To,
            Some(toon),
            &HashMap::new(),
            true,
            "",
            &HashSet::new(),
        );
        assert_eq!(rows.len(), catalog.to.len());
        // toon -> json is in the web app's pair table, so JSON should rank high.
        let json_pos = rows.iter().position(|row| row.format.format == "json");
        assert!(json_pos.is_some());
        assert!(json_pos.unwrap() < 10, "json should be near the top");
    }

    #[test]
    fn search_and_category_filters_apply() {
        let catalog = Catalog::new();
        let rows = catalog.explorer_rows(
            Direction::To,
            None,
            &HashMap::new(),
            true,
            "json",
            &HashSet::new(),
        );
        assert!(rows.iter().all(|row| format_matches_search(row, "json")));
        let mut categories = HashSet::new();
        categories.insert(Category::Image);
        let image_rows =
            catalog.explorer_rows(Direction::To, None, &HashMap::new(), true, "", &categories);
        assert!(!image_rows.is_empty());
        assert!(
            image_rows
                .iter()
                .all(|row| row.categories.contains(&Category::Image))
        );
    }

    #[test]
    fn search_term_normalization() {
        assert_eq!(normalize_search_term("  .JSON "), "JSON");
        assert_eq!(normalize_search_term("..png"), ".png");
        assert_eq!(normalize_search_term("  "), "");
    }
}
