//! A clean text merge still has to satisfy the workspace file's own rules.
use super::super::tasks::note;
use crate::standalone::explorer::Kind;
use std::path::Path;

pub(super) fn valid(path: &Path, base: &str, merged: &str) -> bool {
    if Kind::file(path) == Kind::Canvas {
        crate::standalone::canvas::valid(merged)
    } else {
        note::valid_merge(path, base, merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reconcile(path: &Path, base: &str, local: &str, remote: &str) -> Option<String> {
        obim_core::reconcile::merge(base, local, remote, |merged| valid(path, base, merged))
    }

    fn merge(base: &str, local: &str, remote: &str) -> Option<String> {
        reconcile(Path::new("log.md"), base, local, remote)
    }
    #[test]
    fn canvas_merges_disjoint_rows_but_rejects_duplicate_ids() {
        let path = Path::new("Plan.canvas");
        let base = include_str!("../../../tests/data/canvas-merge.json");
        let local = base.replace("Next clear night", "Thursday");
        let remote = base.replace("Reframe", "Crop");
        assert_eq!(
            reconcile(path, base, &local, &remote),
            Some(local.replace("Reframe", "Crop"))
        );
        let local = base.replace("\"id\":\"sky\"", "\"id\":\"collision\"");
        let remote = base.replace("\"id\":\"notes\"", "\"id\":\"collision\"");
        assert_eq!(reconcile(path, base, &local, &remote), None);
    }
    #[test]
    fn disjoint_edits_cannot_break_the_task_or_frontmatter() {
        let base = "---\ntype: task\ntask-status: done\ntask-title: Observe\ntask-closed: 2026-11-09\n---\nbody\n";
        let a = base.replace("done", "open");
        let b = base.replace("11-09", "11-10");
        assert_eq!(merge(base, &a, &b), None);
        let b = base.replace("body", "notes");
        assert_eq!(
            merge(
                base,
                &base.replace("task-title: Observe", "task-title: ["),
                &b
            ),
            None
        );
        assert_eq!(
            merge(base, &base.replace("type: task", "type: note"), &b),
            None
        );
        assert!(merge(base, &base.replace("Observe", "Review"), &b).is_some());
    }
}
