//! Workspace frontmatter property data layer.
//!
//! This module mirrors Obim's workspace property index and live-buffer overlay
//! without retaining note sources:
//! - valid typed frontmatter projects into compact per-note `NoteProperties`;
//! - property queries match the exact authored key and scalar/list values;
//! - open Markdown buffers replace stale indexed observations and values,
//!   including invalid/deleted values and not-yet-indexed drafts;
//! - Note Details key/value suggestions expose exact keys, unambiguous field
//!   types, fixed task priorities, board project merging and stable dedupe.
use icu_collator::{
    Collator, CollatorPreferences,
    options::{CollatorOptions, Strength},
};
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};
use unicode_normalization::UnicodeNormalization;

pub const WORKSPACE_INDEX_PAGE_SIZE: usize = 100;
/// Separate from the Quick Open filter budget. Properties past this budget are
/// omitted while signatures and task status remain indexed as before.
pub const PROPERTY_BUDGET: usize = 8 * 1024 * 1024;
pub const TASK_PRIORITY_KEY: &str = "task-priority";
pub const TASK_PROJECT_KEY: &str = "task-project";
pub const TASK_PRIORITIES: [&str; 3] = ["high", "medium", "low"];

pub type FrontmatterParser = fn(&str) -> ParsedFrontmatter;

pub fn extract_saved_frontmatter(source: &str) -> ParsedFrontmatter {
    from_parsed(obim_native_editor::frontmatter::parse(source))
}

pub fn from_parsed(parsed: obim_native_editor::frontmatter::Parsed) -> ParsedFrontmatter {
    use obim_native_editor::frontmatter::{Status, Value};
    match parsed.status {
        Status::None => ParsedFrontmatter::None,
        Status::Invalid { .. } => ParsedFrontmatter::Invalid,
        Status::Valid { .. } => ParsedFrontmatter::Valid(
            parsed
                .fields
                .into_iter()
                .map(|field| {
                    let text = |value| FrontmatterValue::String {
                        value,
                        multiline: false,
                    };
                    let value = match field.value {
                        Value::Text(s) => text(s),
                        Value::Boolean(b) => FrontmatterValue::Boolean(b),
                        Value::Number(n) => FrontmatterValue::Number(n),
                        Value::Null => FrontmatterValue::Null,
                        Value::List(items) => {
                            FrontmatterValue::List(items.into_iter().map(text).collect())
                        }
                        Value::Date(source) => FrontmatterValue::Date {
                            date_only: source.len() == 10,
                            source,
                        },
                        Value::Unsupported => FrontmatterValue::Unsupported,
                    };
                    ParsedProperty {
                        key: field.key,
                        value,
                    }
                })
                .collect(),
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldType {
    Text,
    Number,
    Boolean,
    List,
    Date,
    DateTime,
    Unsupported,
}

impl FieldType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "number",
            Self::Boolean => "boolean",
            Self::List => "list",
            Self::Date => "date",
            Self::DateTime => "datetime",
            Self::Unsupported => "unsupported",
        }
    }
}

/// Typed frontmatter value passed in by the parser or tests.
#[derive(Clone, Debug, PartialEq)]
pub enum FrontmatterValue {
    Null,
    String { value: String, multiline: bool },
    Number(f64),
    Boolean(bool),
    Date { source: String, date_only: bool },
    List(Vec<FrontmatterValue>),
    Unsupported,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedProperty {
    pub key: String,
    pub value: FrontmatterValue,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum ParsedFrontmatter {
    #[default]
    None,
    Invalid,
    Valid(Vec<ParsedProperty>),
}

impl ParsedFrontmatter {
    pub fn properties(&self) -> &[ParsedProperty] {
        match self {
            Self::Valid(properties) => properties,
            Self::None | Self::Invalid => &[],
        }
    }
}

/// Scalar value stored in the property index and accepted by value queries.
#[derive(Clone, Debug, PartialEq)]
pub enum Scalar {
    Null,
    String(String),
    Number(f64),
    Boolean(bool),
    /// Authored date/date-time source text.
    Date(String),
}

#[cfg(test)]
impl Scalar {
    pub fn string(value: impl Into<String>) -> Self {
        Self::String(value.into())
    }

    pub fn date(value: impl Into<String>) -> Self {
        Self::Date(value.into())
    }
}

impl Scalar {
    // Keep text distinct from typed dates, numbers and booleans in a result.
    pub fn caption(&self) -> String {
        match self {
            Self::String(value) => format!("“{value}”"),
            Self::Date(value) => value.clone(),
            Self::Number(value) => value.to_string(),
            Self::Boolean(value) => value.to_string(),
            Self::Null => "Empty".to_owned(),
        }
    }
}

/// Bounded to the visible property, even for long tag lists. The picker
/// holds one page of excerpts and never a copy of the complete YAML.
pub fn caption(query: &PropertyQuery, values: &[Scalar]) -> String {
    let mut label = query.key.clone();
    if let Some(expected) = &query.value {
        // A long list may only match near its end. Show the actual spelling
        // in this note, even when the query was normalized differently.
        if let Some(value) = values.iter().find(|value| scalar_matches(value, expected)) {
            label.push_str(" · ");
            label.push_str(&value.caption());
        }
    } else if !values.is_empty() {
        let first = values
            .iter()
            .take(4)
            .map(Scalar::caption)
            .collect::<Vec<_>>();
        label.push_str(" · ");
        label.push_str(&first.join(", "));
        if values.len() > first.len() {
            label.push_str(&format!(" +{}", values.len() - first.len()));
        }
    }
    let mut caption: String = label.chars().take(156).collect();
    if caption.len() < label.len() {
        caption.push('…');
    }
    caption
}

/// Values offered by Find notes come from the selected field, preserving
/// list order. Keep the same equality as the index for repeated tags.
pub fn field_values(field: &obim_native_editor::frontmatter::Property) -> Vec<Scalar> {
    use obim_native_editor::frontmatter::Value;
    let single = match &field.value {
        Value::Text(value) => Scalar::String(value.clone()),
        Value::Number(value) => Scalar::Number(*value),
        Value::Boolean(value) => Scalar::Boolean(*value),
        Value::Date(value) => Scalar::Date(value.clone()),
        Value::Null => Scalar::Null,
        Value::Unsupported => return vec![],
        Value::List(items) => {
            let mut seen = HashSet::new();
            return items
                .iter()
                .filter(|value| seen.insert(normalize_workspace_property_text(value)))
                .cloned()
                .map(Scalar::String)
                .collect();
        }
    };
    vec![single]
}

/// Matches Obim's `frontmatterFieldType`.
pub fn field_type(value: &FrontmatterValue) -> FieldType {
    match value {
        FrontmatterValue::String {
            multiline: false, ..
        } => FieldType::Text,
        FrontmatterValue::String {
            multiline: true, ..
        }
        | FrontmatterValue::Null
        | FrontmatterValue::Unsupported => FieldType::Unsupported,
        FrontmatterValue::Number(_) => FieldType::Number,
        FrontmatterValue::Boolean(_) => FieldType::Boolean,
        FrontmatterValue::Date { date_only, .. } => {
            if *date_only {
                FieldType::Date
            } else {
                FieldType::DateTime
            }
        }
        FrontmatterValue::List(items) => {
            if items.iter().all(|item| {
                matches!(
                    item,
                    FrontmatterValue::String {
                        multiline: false,
                        ..
                    }
                )
            }) {
                FieldType::List
            } else {
                FieldType::Unsupported
            }
        }
    }
}

pub fn normalize_workspace_property_text(value: &str) -> String {
    let normalized: String = value.nfkc().collect();
    normalized
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub fn task_board_project_name_key(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn scalar_from_value(value: &FrontmatterValue) -> Option<Scalar> {
    match value {
        FrontmatterValue::Null => Some(Scalar::Null),
        FrontmatterValue::String { value, .. } => Some(Scalar::String(value.clone())),
        FrontmatterValue::Number(value) => Some(Scalar::Number(*value)),
        FrontmatterValue::Boolean(value) => Some(Scalar::Boolean(*value)),
        FrontmatterValue::Date { source, .. } => Some(Scalar::Date(source.clone())),
        FrontmatterValue::List(_) | FrontmatterValue::Unsupported => None,
    }
}

fn push_scalars(value: &FrontmatterValue, out: &mut Vec<Scalar>) {
    match value {
        FrontmatterValue::List(items) => {
            for item in items {
                if let Some(scalar) = scalar_from_value(item) {
                    out.push(scalar);
                }
            }
        }
        FrontmatterValue::Unsupported => {}
        other => {
            if let Some(scalar) = scalar_from_value(other) {
                out.push(scalar);
            }
        }
    }
}

fn scalar_matches(actual: &Scalar, expected: &Scalar) -> bool {
    match (actual, expected) {
        (Scalar::Null, Scalar::Null) => true,
        (Scalar::String(left), Scalar::String(right)) => {
            normalize_workspace_property_text(left) == normalize_workspace_property_text(right)
        }
        (Scalar::Date(left), Scalar::Date(right)) => {
            normalize_workspace_property_text(left) == normalize_workspace_property_text(right)
        }
        (Scalar::Number(left), Scalar::Number(right)) => left == right,
        (Scalar::Boolean(left), Scalar::Boolean(right)) => left == right,
        _ => false,
    }
}

fn value_matches_scalar(value: &FrontmatterValue, expected: &Scalar) -> bool {
    match (value, expected) {
        (FrontmatterValue::Null, Scalar::Null) => true,
        (FrontmatterValue::String { value, .. }, Scalar::String(expected)) => {
            normalize_workspace_property_text(value) == normalize_workspace_property_text(expected)
        }
        (FrontmatterValue::Date { source, .. }, Scalar::Date(expected)) => {
            normalize_workspace_property_text(source) == normalize_workspace_property_text(expected)
        }
        (FrontmatterValue::Number(value), Scalar::Number(expected)) => value == expected,
        (FrontmatterValue::Boolean(value), Scalar::Boolean(expected)) => value == expected,
        _ => false,
    }
}

fn string_heap(value: &str) -> usize {
    value.len()
}

fn scalar_heap(value: &Scalar) -> usize {
    match value {
        Scalar::String(value) | Scalar::Date(value) => string_heap(value),
        Scalar::Null | Scalar::Number(_) | Scalar::Boolean(_) => 0,
    }
}

#[derive(Clone, Debug, PartialEq)]
struct IndexedProperty {
    key: String,
    field_type: FieldType,
    values: Vec<Scalar>,
}

/// Compact typed observations and scalar values retained per indexed note.
/// No note source or YAML syntax tree is stored.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteProperties {
    properties: Vec<IndexedProperty>,
}

impl NoteProperties {
    pub fn from_parsed(parsed: &ParsedFrontmatter) -> Self {
        Self::from_properties(parsed.properties())
    }

    /// Large notes contribute key and type observations, never values.
    pub(super) fn keys_only(parsed: &ParsedFrontmatter) -> Self {
        Self::project(parsed.properties(), false)
    }

    pub fn from_properties(properties: &[ParsedProperty]) -> Self {
        Self::project(properties, true)
    }

    fn project(properties: &[ParsedProperty], include_values: bool) -> Self {
        let mut indexed = Vec::with_capacity(properties.len());
        for property in properties {
            let mut key = property.key.clone();
            key.shrink_to_fit();
            let mut values = Vec::new();
            if include_values {
                push_scalars(&property.value, &mut values);
            }
            values.shrink_to_fit();
            indexed.push(IndexedProperty {
                key,
                field_type: field_type(&property.value),
                values,
            });
        }
        indexed.shrink_to_fit();
        Self {
            properties: indexed,
        }
    }

    /// Heap estimate used by the background index property budget.
    pub fn heap_bytes(&self) -> usize {
        let self_size = std::mem::size_of::<Self>();
        let properties: usize = self
            .properties
            .iter()
            .map(|property| {
                std::mem::size_of::<IndexedProperty>()
                    + string_heap(&property.key)
                    + property.values.capacity() * std::mem::size_of::<Scalar>()
                    + property.values.iter().map(scalar_heap).sum::<usize>()
            })
            .sum();
        self_size + properties
    }

    /// Per-note field observations, aggregated and sorted deterministically.
    pub fn observations(&self) -> Vec<FieldObservation> {
        let mut table = CountTable::default();
        for property in &self.properties {
            table.change(&property.key, property.field_type, 1);
        }
        table.into_sorted_observations()
    }

    pub fn match_query(&self, query: &PropertyQuery) -> Option<Vec<Scalar>> {
        let mut matched = false;
        let mut values = Vec::new();
        for property in &self.properties {
            if property.key != query.key {
                continue;
            }
            let candidate = !query.scalar_only || property.field_type != FieldType::List;
            if candidate {
                let value_ok = match &query.value {
                    None => true,
                    Some(expected) => property
                        .values
                        .iter()
                        .any(|actual| scalar_matches(actual, expected)),
                };
                if value_ok {
                    matched = true;
                }
            }
            values.extend(property.values.iter().cloned());
        }
        matched.then_some(values)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropertyQuery {
    pub key: String,
    pub value: Option<Scalar>,
    pub scalar_only: bool,
}

impl PropertyQuery {
    pub fn key(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: None,
            scalar_only: false,
        }
    }

    pub fn with_value(mut self, value: Scalar) -> Self {
        self.value = Some(value);
        self
    }

    /// Navigation rechecks the exact key and typed value after a disk read
    /// or Save prompt. Never jump to the same text in another property.
    pub fn field_offset(&self, parsed: &obim_native_editor::frontmatter::Parsed) -> Option<usize> {
        use obim_native_editor::frontmatter::{Status, Value};
        if !matches!(parsed.status, Status::Valid { .. }) {
            return None;
        }
        let field = parsed.fields.iter().find(|field| field.key == self.key)?;
        if self.scalar_only && matches!(field.value, Value::List(_)) {
            return None;
        }
        if let Some(expected) = &self.value
            && !field_values(field)
                .iter()
                .any(|value| scalar_matches(value, expected))
        {
            return None;
        }
        Some(field.key_range.start)
    }

    #[cfg(test)]
    pub fn scalar_only(mut self) -> Self {
        self.scalar_only = true;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropertyPageRequest {
    pub key: String,
    pub value: Option<Scalar>,
    pub scalar_only: bool,
    pub limit: usize,
    pub offset: usize,
}

impl PropertyPageRequest {
    pub fn from_query(query: &PropertyQuery, limit: usize, offset: usize) -> Self {
        Self {
            key: query.key.clone(),
            value: query.value.clone(),
            scalar_only: query.scalar_only,
            limit,
            offset,
        }
    }

    pub fn query(&self) -> PropertyQuery {
        PropertyQuery {
            key: self.key.clone(),
            value: self.value.clone(),
            scalar_only: self.scalar_only,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldObservation {
    pub key: String,
    pub field_type: FieldType,
    pub count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldOption {
    pub key: String,
    pub field_type: FieldType,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedFile {
    pub path: Arc<Path>,
    pub filename: String,
    pub relative_path: String,
}

fn strip_last_ext(name: &str) -> &str {
    match name.rfind('.') {
        Some(index) if index > 0 => &name[..index],
        _ => name,
    }
}

fn display_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

impl IndexedFile {
    pub fn from_path(path: impl Into<Arc<Path>>) -> Self {
        let path = path.into();
        let filename = path
            .file_name()
            .map(|name| strip_last_ext(&name.to_string_lossy()).to_owned())
            .unwrap_or_default();
        let relative_path = display_path(&path);
        Self {
            path,
            filename,
            relative_path,
        }
    }

    #[cfg(test)]
    pub fn buffered(path: &Path, workspace_path: &Path) -> Self {
        let filename = path
            .file_name()
            .map(|name| strip_last_ext(&name.to_string_lossy()).to_owned())
            .unwrap_or_default();
        let relative_path = path
            .strip_prefix(workspace_path)
            .map(display_path)
            .unwrap_or_else(|_| display_path(path));
        Self {
            path: Arc::from(path),
            filename,
            relative_path,
        }
    }
}

pub fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
        })
}

#[derive(Clone, Debug, PartialEq)]
pub struct PropertyMatch {
    pub file: IndexedFile,
    pub values: Vec<Scalar>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IndexedFieldSet {
    pub path: PathBuf,
    pub observations: Vec<FieldObservation>,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg(test)]
pub struct IndexedDocument {
    pub file: IndexedFile,
    pub source: String,
}

/// One open editor buffer. `path` must use the same key space as the index
/// (folder-relative inside the native explorer). `frontmatter` must come from
/// the live text, never from disk, so unsaved values replace stale indexed
/// observations.
#[derive(Clone, Debug)]
pub struct OpenBuffer<'a> {
    pub path: &'a Path,
    #[cfg(test)]
    pub source: &'a str,
    pub frontmatter: ParsedFrontmatter,
}

impl<'a> OpenBuffer<'a> {
    pub fn new(path: &'a Path, _source: &'a str, frontmatter: ParsedFrontmatter) -> Self {
        Self {
            path,
            #[cfg(test)]
            source: _source,
            frontmatter,
        }
    }
}

#[derive(Default)]
struct CountTable {
    order: Vec<String>,
    by_key: HashMap<String, Vec<(FieldType, i64)>>,
}

impl CountTable {
    fn change(&mut self, key: &str, field_type: FieldType, amount: i64) {
        if !self.by_key.contains_key(key) {
            self.order.push(key.to_owned());
            self.by_key.insert(key.to_owned(), Vec::new());
        }
        let types = self.by_key.get_mut(key).expect("inserted key");
        match types.iter_mut().find(|(ty, _)| *ty == field_type) {
            Some((_, count)) => *count += amount,
            None => types.push((field_type, amount)),
        }
    }

    fn into_observations(self) -> Vec<FieldObservation> {
        let mut observations = Vec::new();
        for key in self.order {
            let Some(types) = self.by_key.get(&key) else {
                continue;
            };
            for (field_type, count) in types {
                if *count > 0 {
                    observations.push(FieldObservation {
                        key: key.clone(),
                        field_type: *field_type,
                        count: *count as usize,
                    });
                }
            }
        }
        observations
    }

    fn into_sorted_observations(self) -> Vec<FieldObservation> {
        let mut observations = self.into_observations();
        observations.sort_by(|left, right| {
            key_order(&left.key, &right.key)
                .then_with(|| left.field_type.name().cmp(right.field_type.name()))
        });
        observations
    }
}

fn key_order(left: &str, right: &str) -> Ordering {
    left.to_ascii_lowercase()
        .cmp(&right.to_ascii_lowercase())
        .then_with(|| left.cmp(right))
}

/// Reads every page (100 rows per page) for one property query.
pub fn query_workspace_property_matches(
    query: &PropertyQuery,
    mut query_page: impl FnMut(&PropertyPageRequest) -> Vec<PropertyMatch>,
) -> Vec<PropertyMatch> {
    let mut matches = Vec::new();
    let mut offset = 0usize;
    loop {
        let request = PropertyPageRequest::from_query(query, WORKSPACE_INDEX_PAGE_SIZE, offset);
        let page = query_page(&request);
        let page_len = page.len();
        matches.extend(page);
        if page_len < WORKSPACE_INDEX_PAGE_SIZE {
            break;
        }
        offset = offset.saturating_add(WORKSPACE_INDEX_PAGE_SIZE);
    }
    matches
}

/// Reads unique indexed documents in 100-path batches while preserving order.
#[cfg(test)]
pub fn read_indexed_documents(
    paths: &[&Path],
    mut read_batch: impl FnMut(&[PathBuf]) -> Vec<IndexedDocument>,
) -> Vec<IndexedDocument> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for path in paths {
        let owned = path.to_path_buf();
        if seen.insert(owned.clone()) {
            unique.push(owned);
        }
    }
    let mut documents = Vec::new();
    for batch in unique.chunks(WORKSPACE_INDEX_PAGE_SIZE) {
        documents.extend(read_batch(batch));
    }
    documents
}

fn property_values(parsed: &ParsedFrontmatter, query: &PropertyQuery) -> Vec<String> {
    let ParsedFrontmatter::Valid(properties) = parsed else {
        return Vec::new();
    };
    let matching: Vec<&ParsedProperty> = properties
        .iter()
        .filter(|property| property.key == query.key)
        .collect();
    if matching.is_empty() {
        return Vec::new();
    }
    if let Some(expected) = &query.value {
        let matches = matching.iter().any(|property| match &property.value {
            FrontmatterValue::List(items) => items
                .iter()
                .any(|item| value_matches_scalar(item, expected)),
            value => value_matches_scalar(value, expected),
        });
        if !matches {
            return Vec::new();
        }
    }
    matching
        .into_iter()
        .flat_map(|property| match &property.value {
            FrontmatterValue::List(items) => items.as_slice(),
            value => std::slice::from_ref(value),
        })
        .filter_map(|item| match item {
            FrontmatterValue::String { value, .. } => Some(value.clone()),
            FrontmatterValue::Date { source, .. } => Some(source.clone()),
            _ => None,
        })
        .collect()
}

fn dedupe_and_sort(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for value in values {
        let display = value.trim();
        let identity = normalize_workspace_property_text(display);
        if !identity.is_empty() && seen.insert(identity) {
            unique.push(display.to_owned());
        }
    }
    let collator_prefs = || {
        "en".parse::<icu_locale_core::Locale>()
            .map(CollatorPreferences::from)
            .unwrap_or_default()
    };
    let mut base_options = CollatorOptions::default();
    base_options.strength = Some(Strength::Primary);
    let mut variant_options = CollatorOptions::default();
    variant_options.strength = Some(Strength::Tertiary);
    match (
        Collator::try_new(collator_prefs(), base_options),
        Collator::try_new(collator_prefs(), variant_options),
    ) {
        (Ok(base), Ok(variant)) => {
            unique.sort_by(|left, right| {
                base.compare(left, right)
                    .then_with(|| variant.compare(left, right))
            });
        }
        _ => unique.sort_by(|left, right| {
            left.to_lowercase()
                .cmp(&right.to_lowercase())
                .then_with(|| left.cmp(right))
        }),
    }
    unique
}

/// Returns normalized, deduplicated suggestions from indexed values, caller
/// values and unsaved Markdown buffers. Buffered values replace stale indexed
/// values for the same path; non-Markdown buffers are ignored.
pub fn current_workspace_property_suggestions(
    query: &PropertyQuery,
    buffers: &[OpenBuffer<'_>],
    current_values: &[String],
    mut query_page: impl FnMut(&PropertyPageRequest) -> Vec<PropertyMatch>,
) -> Vec<String> {
    let markdown_buffers: Vec<&OpenBuffer<'_>> = buffers
        .iter()
        .filter(|buffer| is_markdown_path(buffer.path))
        .collect();
    let matches = query_workspace_property_matches(query, &mut query_page);
    let mut values: Vec<String> = current_values.to_vec();
    let mut matched_paths: HashSet<PathBuf> = HashSet::new();

    for matched in &matches {
        let path = matched.file.path.as_ref();
        matched_paths.insert(path.to_path_buf());
        let buffer = if is_markdown_path(path) {
            markdown_buffers
                .iter()
                .find(|buffer| buffer.path == path)
                .copied()
        } else {
            None
        };
        if let Some(buffer) = buffer {
            values.extend(property_values(&buffer.frontmatter, query));
        } else {
            values.extend(matched.values.iter().filter_map(|value| match value {
                Scalar::String(value) | Scalar::Date(value) => Some(value.clone()),
                Scalar::Null | Scalar::Number(_) | Scalar::Boolean(_) => None,
            }));
        }
    }

    for buffer in markdown_buffers {
        if !matched_paths.contains(buffer.path) {
            values.extend(property_values(&buffer.frontmatter, query));
        }
    }
    dedupe_and_sort(values)
}

/// Overlays unsaved buffers on exact-key field observations from the
/// disposable index. `read_indexed_fields` must read from the in-memory index
/// (never disk), returning the stale observations for the requested paths.
pub fn current_workspace_frontmatter_fields(
    buffers: &[OpenBuffer<'_>],
    list_fields: impl FnOnce() -> Vec<FieldObservation>,
    mut read_indexed_fields: impl FnMut(&[&Path]) -> Vec<IndexedFieldSet>,
) -> Vec<FieldObservation> {
    let mut counts = CountTable::default();
    for observation in list_fields() {
        counts.change(
            &observation.key,
            observation.field_type,
            observation.count as i64,
        );
    }

    let markdown_buffers: Vec<&OpenBuffer<'_>> = buffers
        .iter()
        .filter(|buffer| is_markdown_path(buffer.path))
        .collect();
    let mut seen = HashSet::new();
    let mut paths: Vec<&Path> = Vec::new();
    for buffer in &markdown_buffers {
        if seen.insert(buffer.path.to_path_buf()) {
            paths.push(buffer.path);
        }
    }
    for batch in paths.chunks(WORKSPACE_INDEX_PAGE_SIZE) {
        for set in read_indexed_fields(batch) {
            for observation in set.observations {
                counts.change(
                    &observation.key,
                    observation.field_type,
                    -(observation.count as i64),
                );
            }
        }
    }
    for buffer in markdown_buffers {
        if let ParsedFrontmatter::Valid(properties) = &buffer.frontmatter {
            for property in properties {
                counts.change(&property.key, field_type(&property.value), 1);
            }
        }
    }
    counts.into_observations()
}

/// Maps field observations to exact authored keys with one unambiguous
/// supported type; mixed or unsupported observations fall back to `text`.
pub fn workspace_field_options(observations: &[FieldObservation]) -> Vec<FieldOption> {
    let mut order = Vec::new();
    let mut types_by_key: HashMap<String, Vec<FieldType>> = HashMap::new();
    for observation in observations {
        if !types_by_key.contains_key(&observation.key) {
            order.push(observation.key.clone());
            types_by_key.insert(observation.key.clone(), Vec::new());
        }
        let types = types_by_key
            .get_mut(&observation.key)
            .expect("inserted key");
        if !types.contains(&observation.field_type) {
            types.push(observation.field_type);
        }
    }
    order
        .into_iter()
        .map(|key| {
            let types = &types_by_key[&key];
            let field_type = if types.len() == 1 && types[0] != FieldType::Unsupported {
                types[0]
            } else {
                FieldType::Text
            };
            FieldOption { key, field_type }
        })
        .collect()
}

/// Value-suggestion loader for Note Details: fixed task priorities, merged
/// configured board projects with indexed/buffer fallback, or plain indexed
/// suggestions for other keys. `load_configured_projects` returns `None` when
/// the board config is missing, unreadable or invalid.
pub fn workspace_value_suggestions(
    key: &str,
    buffers: &[OpenBuffer<'_>],
    current_values: &[String],
    mut query_page: impl FnMut(&PropertyPageRequest) -> Vec<PropertyMatch>,
    load_configured_projects: impl FnOnce() -> Option<Vec<String>>,
) -> Vec<String> {
    if key == TASK_PRIORITY_KEY {
        return TASK_PRIORITIES
            .iter()
            .map(|priority| (*priority).to_owned())
            .collect();
    }
    let query = PropertyQuery::key(key);
    let indexed =
        current_workspace_property_suggestions(&query, buffers, current_values, &mut query_page);
    if key != TASK_PROJECT_KEY {
        return indexed;
    }
    let Some(configured) = load_configured_projects() else {
        return indexed;
    };
    let mut seen = HashSet::new();
    let mut merged = Vec::new();
    for name in configured.into_iter().chain(indexed) {
        if seen.insert(task_board_project_name_key(&name)) {
            merged.push(name);
        }
    }
    merged
}

/// Loads indexed query matches plus every open Markdown buffer. A buffer
/// replaces indexed source for its path; unindexed buffers get transient file
/// metadata rooted at `workspace_path`. The index itself retains no source.
#[cfg(test)]
pub fn current_workspace_documents(
    query: &PropertyQuery,
    buffers: &[OpenBuffer<'_>],
    workspace_path: &Path,
    mut query_page: impl FnMut(&PropertyPageRequest) -> Vec<PropertyMatch>,
    mut read_documents: impl FnMut(&[PathBuf]) -> Vec<IndexedDocument>,
) -> Vec<IndexedDocument> {
    let markdown_buffers: Vec<&OpenBuffer<'_>> = buffers
        .iter()
        .filter(|buffer| is_markdown_path(buffer.path))
        .collect();
    let matches = query_workspace_property_matches(query, &mut query_page);
    let mut paths: Vec<&Path> = matches
        .iter()
        .map(|matched| matched.file.path.as_ref())
        .chain(markdown_buffers.iter().map(|buffer| buffer.path))
        .collect();
    paths = {
        let mut seen = HashSet::new();
        paths
            .into_iter()
            .filter(|path| seen.insert(path.to_path_buf()))
            .collect()
    };
    let indexed = read_indexed_documents(&paths, &mut read_documents);
    let mut order: Vec<PathBuf> = Vec::new();
    let mut documents: HashMap<PathBuf, IndexedDocument> = HashMap::new();
    for document in indexed {
        let key = document.file.path.to_path_buf();
        if !documents.contains_key(&key) {
            order.push(key.clone());
        }
        documents.insert(key, document);
    }
    for buffer in markdown_buffers {
        let key = buffer.path.to_path_buf();
        if let Some(current) = documents.get_mut(&key) {
            current.source = buffer.source.to_owned();
        } else {
            order.push(key.clone());
            documents.insert(
                key,
                IndexedDocument {
                    file: IndexedFile::buffered(buffer.path, workspace_path),
                    source: buffer.source.to_owned(),
                },
            );
        }
    }
    order
        .into_iter()
        .filter_map(|path| documents.remove(&path))
        .collect()
}

#[cfg(test)]
mod tests;
