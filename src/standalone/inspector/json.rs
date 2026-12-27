//! A revision-bound JSON outline. It consumes the editor's validation result,
//! so keyboard and pointer targets always refer to the displayed source.
use super::*;
use obim_native_editor::json::Analysis;
use std::{collections::HashSet, sync::Arc};

mod view;

#[derive(Default)]
pub(super) struct Tree {
    data: Option<Arc<Analysis>>,
    scroll: UniformListScrollHandle,
    expanded: HashSet<u64>,
    pub(super) visible: Vec<usize>,
    initialized: bool,
    cursor: Option<usize>,
}

impl Tree {
    pub(super) fn matches(&self, data: Option<&Arc<Analysis>>) -> bool {
        match (self.data.as_ref(), data) {
            (Some(current), Some(next)) => Arc::ptr_eq(current, next),
            (None, None) => true,
            _ => false,
        }
    }

    pub(super) fn sync(&mut self, data: Option<Arc<Analysis>>) {
        if self.matches(data.as_ref()) {
            return;
        }
        self.data = data;
        if let Some(Ok(info)) = self.data.as_deref()
            && !self.initialized
        {
            self.initialized = true;
            self.expanded = info
                .nodes
                .iter()
                .filter(|n| info.expanded(n))
                .map(|n| n.id)
                .collect();
        }
        self.filter(None);
    }

    fn filter(&mut self, selected: Option<usize>) {
        self.visible.clear();
        self.cursor = None;
        let Some(Ok(info)) = self.data.as_deref() else {
            return;
        };
        let mut depth = 0;
        for (i, node) in info.nodes.iter().enumerate() {
            if node.depth <= depth {
                if Some(i) == selected {
                    self.cursor = Some(self.visible.len());
                }
                self.visible.push(i);
                depth = node.depth + usize::from(self.expanded.contains(&node.id));
            }
        }
        if let Some(pos) = self.cursor {
            self.scroll.scroll_to_item(pos, ScrollStrategy::Nearest);
        }
    }

    fn toggle(&mut self, index: Option<usize>) {
        let Some(Ok(info)) = self.data.as_deref() else {
            return;
        };
        if let Some(i) = index {
            let Some(node) = info.nodes.get(i).filter(|n| n.branch) else {
                return;
            };
            if !self.expanded.remove(&node.id) {
                self.expanded.insert(node.id);
            }
        } else if info
            .nodes
            .iter()
            .all(|node| !node.branch || self.expanded.contains(&node.id))
        {
            self.expanded.clear();
        } else {
            self.expanded = info
                .nodes
                .iter()
                .filter(|n| n.branch)
                .map(|n| n.id)
                .collect();
        }
        self.filter(index.or(Some(0)));
    }
}

impl AppView {
    fn json_tree_action(
        &mut self,
        data: &Arc<Analysis>,
        index: Option<usize>,
        activate: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.read(cx);
        if !self.can_use_inspector(cx)
            || !self.inspector.visible
            || editor.input.held()
            || self.inspector.owner != Some(self.editor.entity_id())
            || !editor
                .json_snapshot()
                .is_some_and(|active| Arc::ptr_eq(&active, data))
        {
            return;
        }
        let Some(tree) = self
            .inspector
            .json
            .as_mut()
            .filter(|tree| tree.matches(Some(data)))
        else {
            return;
        };
        if activate {
            let Some(node) = data
                .as_ref()
                .as_ref()
                .ok()
                .and_then(|d| d.nodes.get(index?))
            else {
                return;
            };
            Self::reveal_note_offset(&self.editor, node.offset, cx);
            self.leave_inspector(w, cx);
        } else {
            tree.toggle(index);
            w.focus(&self.inspector.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn json_tree_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        if matches!(key, "escape" | "tab") {
            self.leave_inspector(w, cx);
            return;
        }
        let Some(tree) = self.inspector.json.as_mut() else {
            return;
        };
        let Some(data) = tree.data.clone() else {
            return;
        };
        let Ok(info) = data.as_ref() else { return };
        let pos = tree.cursor.unwrap_or(0);
        let Some(&index) = tree.visible.get(pos) else {
            return;
        };
        let node = &info.nodes[index];
        let last = tree.visible.len() - 1;
        let open = tree.expanded.contains(&node.id);
        let next = match key {
            "home" => 0,
            "end" => last,
            "down" => tree.cursor.map_or(0, |i| (i + 1).min(last)),
            "up" => pos.saturating_sub(1),
            "left" | "right" if node.branch && open == (key == "left") => {
                self.json_tree_action(&data, Some(index), false, w, cx);
                return;
            }
            "left" => tree.visible[..pos]
                .iter()
                .rposition(|i| info.nodes[*i].depth < node.depth)
                .unwrap_or(pos),
            "right" if node.branch && open => (pos + 1).min(last),
            "enter" | "space" => {
                self.json_tree_action(&data, Some(index), true, w, cx);
                return;
            }
            _ => return,
        };
        tree.cursor = Some(next);
        tree.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Tree};
    use obim_native_editor::json::inspect;

    #[test]
    fn folding_tracks_duplicate_keys_across_edits_and_revalidation() {
        let mut tree = Tree::default();
        tree.sync(Some(Arc::new(inspect(r#"{"k":[1],"k":[2]}"#))));
        assert_eq!(tree.visible, [0, 1, 2, 3, 4]);
        tree.toggle(Some(3));
        assert_eq!(tree.visible, [0, 1, 2, 3]);
        tree.sync(None);
        assert!(tree.visible.is_empty());
        tree.sync(Some(Arc::new(inspect(
            r#"{"other":false, "k":[4],"k":[3]}"#,
        ))));
        assert_eq!(tree.visible, [0, 1, 2, 3, 4]);
        tree.toggle(None);
        assert_eq!(tree.visible, [0, 1, 2, 3, 4, 5]);
        tree.toggle(None);
        assert_eq!(tree.visible, [0]);
    }

    #[test]
    fn very_large_trees_initially_expand_two_levels_only() {
        let raw = format!(r#"{{"outer":{{"inner":[{}1]}}}}"#, "false,".repeat(400));
        let mut tree = Tree::default();
        tree.sync(Some(Arc::new(inspect(&raw))));
        assert_eq!(tree.visible, [0, 1, 2]);
        tree.toggle(None);
        assert_eq!(tree.visible.len(), 404);
    }
}
