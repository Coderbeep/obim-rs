//! Rank the watched workspace catalog off the UI thread. A suggestion carries
//! text to insert, never an unchecked path to use for I/O.
use super::*;
use nucleo_matcher::{
    Config, Matcher, Utf32Str,
    pattern::{AtomKind, CaseMatching, Normalization, Pattern},
};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::io::Read;
use std::sync::Arc;

const FILE_RESULTS: usize = 30;
const NOTE_BYTES: usize = 10 * 1024 * 1024;
const REQUEST_BYTES: usize = 2 * NOTE_BYTES;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Query {
    path: String,
    wiki: bool,
    image: bool,
    sections: bool,
}

impl Query {
    pub(super) fn from_target(target: &ResourceTarget<'_>) -> Option<Self> {
        let (raw, fragment) = target
            .destination
            .split_once('#')
            .map_or((target.destination, false), |(path, _)| (path, true));
        if raw.len() > 4096
            || raw.starts_with("//")
            || (fragment && (target.image || raw.is_empty()))
        {
            return None;
        }
        let raw = raw.strip_prefix('/').unwrap_or(raw);
        let path = if raw.is_empty() {
            String::new()
        } else {
            relative(raw, target.wiki)?
        };
        Some(Self {
            path,
            image: target.image,
            wiki: target.wiki,
            sections: fragment,
        })
    }

    /// Check the spelling that CompleteResource will actually insert. In
    /// particular a root note may need ./ to avoid an ambiguous wiki stem,
    /// and an image at the root may be shadowed by a local sibling.
    fn destination(&self, scope: &folder::Scope, path: &str) -> Option<String> {
        if self.wiki
            && (path.contains("]]")
                || path.contains('#')
                || (self.image && !Markdown::supports_wiki_image(path)))
        {
            return None;
        }
        let value = if self.wiki {
            path.to_owned()
        } else {
            for_markdown(path)
        };
        let reaches = |name: &str| {
            let raw = if self.wiki && !self.image {
                note_stem(name)
            } else {
                name
            };
            scope.lookup(raw, self.wiki, self.image) == FolderMatch::Found(path)
        };
        if reaches(&value) {
            return Some(value);
        }
        let qualified = if self.wiki && !self.image {
            format!("./{value}")
        } else {
            format!("/{value}")
        };
        reaches(&qualified).then_some(qualified)
    }

    fn rank(&self, scope: &folder::Scope) -> Option<Vec<(String, String)>> {
        let paths = scope.index.paths()?;
        // Use the same literal-first resolution as activation. For example,
        // [[Field%20notes#]] can name either a literal percent filename or
        // an existing "Field notes" document when the former is absent.
        let resolved = self
            .sections
            .then(|| scope.lookup(&self.path, self.wiki, false));
        let needle = key(match resolved {
            Some(FolderMatch::Found(name)) => name,
            _ => &self.path,
        });
        let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
        let pattern = Pattern::new(
            &needle,
            CaseMatching::Ignore,
            Normalization::Smart,
            AtomKind::Fuzzy,
        );
        let mut buffer = Vec::new();
        let mut best = BinaryHeap::with_capacity(FILE_RESULTS + 1);
        let mut exact = false;
        for path in paths {
            if path.len() > 4096
                || path.contains(['\\', ':'])
                || path.contains(char::is_control)
                || FileKind::of(path)
                    != Some(if self.image {
                        FileKind::Image
                    } else {
                        FileKind::Note
                    })
                || (self.sections && !allowed_sections(path))
            {
                continue;
            }
            let folded = key(path);
            let matches = folded == needle || !self.image && note_stem(&folded) == needle;
            if self.sections && exact && !matches {
                continue;
            }
            let name = folded.rsplit('/').next().unwrap_or(&folded);
            let Some(full) = pattern.score(Utf32Str::new(&folded, &mut buffer), &mut matcher)
            else {
                continue;
            };
            let by_name = pattern
                .score(Utf32Str::new(name, &mut buffer), &mut matcher)
                .unwrap_or_default();
            let rank = (
                !matches,
                !folded.contains(&needle),
                Reverse(full.max(by_name * 2)),
                path.len(),
                path,
            );
            if best.len() == FILE_RESULTS && best.peek().is_some_and(|(cutoff, _)| &rank >= cutoff)
            {
                continue;
            }
            let Some(value) = self.destination(scope, path) else {
                continue;
            };
            if self.sections && matches && !exact {
                best.clear();
                exact = true;
            }
            best.push((rank, value));
            if best.len() > FILE_RESULTS {
                best.pop();
            }
        }
        Some(
            best.into_sorted_vec()
                .into_iter()
                .map(|((_, _, _, _, path), value)| (path.to_owned(), value))
                .collect(),
        )
    }

    pub(super) fn read(
        &self,
        scope: &folder::Scope,
        drafts: BTreeMap<Arc<Path>, Snapshot>,
        dir: &mut Directory,
    ) -> bool {
        let Some(results) = self.rank(scope) else {
            return false;
        };
        if self.sections {
            dir.section_query = Some(self.path.clone());
            let mut remaining = REQUEST_BYTES;
            for (name, value) in results {
                let path = Path::new(&name);
                let sections = if scope.source == path {
                    None
                } else {
                    let limit = NOTE_BYTES.min(remaining);
                    let snapshot = if let Some(snapshot) = drafts.get(path) {
                        if snapshot.len_bytes() > limit {
                            continue;
                        }
                        snapshot.clone()
                    } else {
                        let Ok(file) = scope.index.open_note(path) else {
                            continue;
                        };
                        let Ok(meta) = file.metadata() else { continue };
                        if !meta.is_file() || meta.len() > limit as u64 {
                            continue;
                        }
                        let mut text = String::new();
                        if file.take(meta.len() + 1).read_to_string(&mut text).is_err()
                            || text.len() as u64 != meta.len()
                            || text.contains('\0')
                        {
                            continue;
                        }
                        Session::new(
                            "workspace-headings".into(),
                            text.trim_start_matches('\u{feff}'),
                        )
                        .snapshot()
                    };
                    remaining -= snapshot.len_bytes();
                    Some(picker_sections(&Markdown::parse(&snapshot)))
                };
                dir.notes.push(NoteSections {
                    display_path: (value != name).then_some(name),
                    name: value,
                    sections,
                });
            }
        } else {
            dir.files = results
                .into_iter()
                .map(|(label, value)| Suggestion {
                    label,
                    value,
                    kind: SuggestionKind::File(if self.image {
                        FileKind::Image
                    } else {
                        FileKind::Note
                    }),
                })
                .collect();
        }
        dir.matches = Some(self.clone());
        true
    }
}

pub(super) fn live_notes(
    state: &State,
    scope: &folder::Scope,
    cx: &Context<PlainTextEditor>,
) -> BTreeMap<Arc<Path>, Snapshot> {
    state
        .folder_notes
        .iter()
        .filter_map(|(path, editor)| {
            if path.as_ref() == scope.source || editor.entity_id() == cx.entity_id() {
                return None;
            }
            let view = editor.upgrade()?;
            let view = view.read(cx);
            let cache = view.markdown.as_ref()?.cache.borrow();
            let current = cache
                .assets
                .base
                .as_ref()?
                .join(cache.assets.note_name.as_ref()?);
            if current.strip_prefix(scope.index.root()).ok()? != path.as_ref() {
                return None;
            }
            Some((path.clone(), view.input.session.snapshot()))
        })
        .collect()
}
