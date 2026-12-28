//! Search the projection, so matches point at cards and edges rather than
//! JSON syntax. Never open off-screen files to run a query.
use crate::{Content, Item, Scene};

impl Scene {
    pub fn matches(&self, query: &str) -> Vec<Item> {
        let query = query.trim();
        if query.is_empty() || query.len() > 4096 {
            return Vec::new();
        }
        let Ok(pattern) = regex::RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()
        else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let yes = match &n.content {
                Content::Text(value) | Content::Link(value) | Content::Unknown(value) => {
                    pattern.is_match(value)
                }
                Content::Group {
                    label, background, ..
                } => {
                    pattern.is_match(label)
                        || background.as_deref().is_some_and(|s| pattern.is_match(s))
                }
                Content::File { path, subpath } => {
                    pattern.is_match(path)
                        || subpath.as_deref().is_some_and(|s| pattern.is_match(s))
                }
            };
            if yes {
                found.push(Item::Node(i));
            }
        }
        for (i, e) in self.edges.iter().enumerate() {
            if e.label.as_deref().is_some_and(|s| pattern.is_match(s))
                && self.endpoints(i).is_some()
            {
                found.push(Item::Edge(i));
            }
        }
        found
    }
}
