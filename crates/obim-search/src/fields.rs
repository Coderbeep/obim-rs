//! Field discovery and value completion over a local, incrementally filled
//! catalog. Live buffers still contribute while a host awaits the first walk.
use crate::{
    Index, NoteVersion, Notes,
    property::{
        self, FieldObservation, FieldOption, OpenBuffer, PropertyMatch, PropertyPageRequest,
        PropertyQuery,
    },
};
use std::sync::Arc;

pub struct PropertyIndex<'a, V> {
    notes: Option<&'a Notes<V>>,
}

impl<'a, V: NoteVersion> PropertyIndex<'a, V> {
    pub fn new(index: Option<&'a Index<V>>) -> Self {
        Self {
            notes: index.and_then(|catalog| catalog.notes().map(Arc::as_ref)),
        }
    }

    /// All matches in stable path order, with a single scan and sort.
    pub fn matches(&self, query: &PropertyQuery) -> Vec<PropertyMatch> {
        self.page(&PropertyPageRequest::from_query(query, usize::MAX, 0))
    }

    pub fn page(&self, request: &PropertyPageRequest) -> Vec<PropertyMatch> {
        self.notes
            .map_or_else(Vec::new, |notes| notes.query_property_page(request))
    }

    /// Live frontmatter replaces stale observations, including deleted keys.
    pub fn fields(&self, buffers: &[OpenBuffer<'_>]) -> Vec<FieldObservation> {
        property::current_workspace_frontmatter_fields(
            buffers,
            || self.notes.map_or_else(Vec::new, Notes::field_observations),
            |paths| {
                self.notes
                    .map_or_else(Vec::new, |notes| notes.indexed_fields(paths))
            },
        )
    }

    pub fn field_options(&self, buffers: &[OpenBuffer<'_>]) -> Vec<FieldOption> {
        property::workspace_field_options(&self.fields(buffers))
    }

    // The local catalog can collect a complete key in one pass. Page the
    // result in memory instead of scanning and sorting every 100 matches.
    fn pages(&self) -> impl FnMut(&PropertyPageRequest) -> Vec<PropertyMatch> + '_ {
        let mut matches = None;
        move |request| {
            let found = matches.get_or_insert_with(|| self.matches(&request.query()));
            found
                .iter()
                .skip(request.offset)
                .take(request.limit)
                .cloned()
                .collect()
        }
    }

    /// Normalized, deduplicated values for a particular property query.
    pub fn suggestions(
        &self,
        query: &PropertyQuery,
        buffers: &[OpenBuffer<'_>],
        current_values: &[String],
    ) -> Vec<String> {
        property::current_workspace_property_suggestions(
            query,
            buffers,
            current_values,
            self.pages(),
        )
    }

    /// Include task priorities and merge configured projects when appropriate.
    pub fn value_suggestions(
        &self,
        key: &str,
        buffers: &[OpenBuffer<'_>],
        current_values: &[String],
        load_configured_projects: impl FnOnce() -> Option<Vec<String>>,
    ) -> Vec<String> {
        property::workspace_value_suggestions(
            key,
            buffers,
            current_values,
            self.pages(),
            load_configured_projects,
        )
    }
}
