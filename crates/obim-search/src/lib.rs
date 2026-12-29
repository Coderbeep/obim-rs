//! Portable workspace search over an authorized, host-supplied catalog.
//!
//! Use [Query::run] for a single response, or [Query::filename_page] followed
//! by [Query::finish_page] for a fast filename preview and a verified page.
//! [Indexer] builds bounded filters in batches. The host owns the lifetime of
//! each catalog generation, its reader, the worker and any UI.
//!
//! Neither paths nor cached hits confer permission to open a document.
//!
//! The same typed query works on a single draft and on an indexed
//! workspace via [Constraint::Property].
//! ```
//! use obim_search::property::{NoteProperties, PropertyQuery, Scalar, extract_saved_frontmatter};
//!
//! let header = extract_saved_frontmatter("---\nproject: Optics\n---\nSketch");
//! let note = NoteProperties::from_parsed(&header);
//! let query = PropertyQuery::key("project").with_value(Scalar::string("Optics"));
//! assert_eq!(note.match_query(&query), Some(vec![Scalar::string("Optics")]));
//! ```
#![forbid(unsafe_code)]

mod backlinks;
mod citations;
mod draft;
mod engine;
mod fields;
mod index;
pub mod property;
mod ranking;
mod references;
mod relevance;
mod source;
pub mod tasks;
mod trigrams;

pub use backlinks::{Backlink, BacklinkScan, fresh_links};
pub use citations::{Citation, CitationScan};
pub use draft::{Draft, Version};
pub use engine::{Index, Page, Query, RESULTS, body_start, page_start};
pub use fields::PropertyIndex;
pub use index::{FILTER_BUDGET, Indexer, NoteFilter, Notes, Saved};
pub use obim_workspace::{Item, Kind, NoteKey};
pub use ranking::FilenameOrder;
pub use references::{ReferenceTarget, ReferenceVersion, Sources};
pub use source::{NoteVersion, Source};
pub use tasks::Status;

use chrono::{Datelike, NaiveDate};
use property::PropertyQuery;
use std::path::{Path, PathBuf};

/// Maximum searchable note size. Larger notes may contribute field names
/// from a bounded preview, never values, task state or full-text matches.
pub const MAX_NOTE: u64 = 10 * 1024 * 1024;

/// Restrict the note catalog before ranking names or searching text.
#[derive(Clone, Debug, PartialEq)]
pub enum Constraint {
    Property(PropertyQuery),
    Days {
        folder: PathBuf,
        before: NaiveDate,
        span: Option<i64>,
    },
}

/// Parse the canonical daily note filename, including leap day validation.
pub fn daily_date(path: &Path) -> Option<NaiveDate> {
    let name = path.file_name()?.to_str()?.strip_suffix(".md")?;
    if name.len() != 10 {
        return None;
    }
    let day = NaiveDate::parse_from_str(name, "%Y-%m-%d").ok()?;
    (day.year() >= 100 && day.to_string() == name).then_some(day)
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Notes,
    Images,
    Pdfs,
}
impl Filter {
    pub const VALUES: [Self; 4] = [Self::All, Self::Notes, Self::Images, Self::Pdfs];
    pub fn name(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Notes => "Notes",
            Self::Images => "Images",
            Self::Pdfs => "PDFs",
        }
    }
    fn admits(self, kind: Kind) -> bool {
        match self {
            Self::All => true,
            Self::Notes => kind == Kind::Note,
            Self::Images => kind == Kind::Image,
            Self::Pdfs => kind == Kind::Pdf,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Match {
    Recent,
    Direct,
    Fuzzy,
    Content(String),
    Both(String),
    Yaml(String),
    Property(String),
    Day(String),
    Folder,
}

impl Match {
    pub fn excerpt(&self) -> Option<&str> {
        match self {
            Self::Content(s) | Self::Both(s) | Self::Yaml(s) | Self::Property(s) | Self::Day(s) => {
                Some(s)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub item: Item,
    pub status: Status,
    pub matched: Match,
}

impl Hit {
    pub fn label(&self) -> String {
        if self.item.path.as_os_str().is_empty() {
            "Workspace root".into()
        } else {
            self.item.label()
        }
    }
}

pub fn can_move(items: &[Item], target: &Path) -> bool {
    items.iter().any(|item| item.path.parent() != Some(target))
        && !items.iter().any(|item| {
            item.kind.branch() && target.starts_with(&item.path)
                || item.kind == Kind::Pdf
                    && target.ancestors().any(|p| {
                        p.extension().is_some_and(|s| s == "notes")
                            && p.with_extension("") == item.path.as_ref()
                    })
        })
}

fn valid_text(text: &str) -> bool {
    text.len() as u64 <= MAX_NOTE && !text.contains('\0')
}
