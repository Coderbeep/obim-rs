//! Global capture takes a bounded snapshot of the primary selection. Only a
//! checked source goes to disk or becomes visible to a task-only client.
use super::*;
use obim_native_editor::markdown::serialize_destination;

const MAX_EXCERPT: usize = 32 * 1024;
pub(super) const CHANGED: &str = "The source note changed. Uncheck the source or capture it again.";
const AMBIGUOUS: &str =
    "Another file matches the source link. Uncheck the source or rename the other file.";

pub(in crate::standalone::tasks) struct Source {
    document: uuid::Uuid,
    revision: obim_native_editor::Revision,
    path: Option<Key>,
    link: Option<(String, Option<String>)>,
    pub excerpt: Option<String>,
    pub oversized: bool,
    pub included: bool,
    pub focus: FocusHandle,
}

impl Source {
    pub(super) fn from_note(app: &AppView, cx: &App) -> Option<Self> {
        let editor = app.editor.read(cx);
        if !app.file.is_text() || editor.input.held() || editor.input.marked().is_some() {
            return None;
        }
        let path = AppView::note_key(&app.file, app.explorer.root()?);
        if path.is_none() && app.file.path.is_some() {
            return None;
        }
        let range = editor.input.session.selection().bytes();
        let oversized = range.len() > MAX_EXCERPT;
        let excerpt = (!range.is_empty() && !oversized)
            .then(|| {
                editor
                    .input
                    .session
                    .snapshot()
                    .text()
                    .byte_slice(range)
                    .to_string()
            })
            .filter(|text| !text.trim().is_empty());
        let nested = !app.explorer.task_directory.as_os_str().is_empty();
        let link = path
            .as_deref()
            .and_then(|path| editor.source_note_link(path, nested));
        if link.is_none() && excerpt.is_none() && !oversized {
            return None;
        }
        Some(Self {
            document: app.file.id,
            revision: editor.input.session.snapshot().revision,
            path,
            link,
            excerpt,
            oversized,
            included: false,
            focus: cx.focus_handle(),
        })
    }

    pub(super) fn current(&self, app: &AppView, cx: &App) -> bool {
        self.document == app.file.id
            && self.revision == app.editor.read(cx).input.session.snapshot().revision
            && self.path
                == app
                    .explorer
                    .root()
                    .and_then(|root| AppView::note_key(&app.file, root))
    }

    pub(in crate::standalone::tasks) fn label(&self) -> Option<&'static str> {
        match (self.excerpt.is_some(), self.link.is_some()) {
            (true, true) => Some("Include selection and note link"),
            (true, false) => Some("Include selection"),
            (false, true) => Some("Link to source note"),
            (false, false) => None,
        }
    }

    pub(in crate::standalone::tasks) fn name(&self) -> Option<String> {
        self.link.as_ref()?;
        Some(self.path.as_ref()?.display().to_string())
    }
}

impl Form {
    pub(in crate::standalone::tasks) fn source_guard(
        &self,
        file: &crate::standalone::Document,
    ) -> Option<LinkGuard> {
        let source = self.source.as_ref().filter(|s| s.included)?;
        let (_, shadow) = source.link.as_ref()?;
        Some(LinkGuard {
            file: file.clone(),
            shadow: shadow.clone(),
        })
    }

    pub(in crate::standalone::tasks) fn quick_notes(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|s| s.excerpt.is_some() || s.oversized)
    }

    pub(super) fn creation_body(&self, cx: &App) -> String {
        let notes = self.text(Field::Details, cx);
        let source = self.source.as_ref().filter(|source| source.included);
        body(
            &notes,
            source.and_then(|s| s.link.as_ref().map(|(link, _)| link.as_str())),
            source.and_then(|s| s.excerpt.as_deref()),
        )
    }
}

pub(in crate::standalone::tasks) struct LinkGuard {
    file: crate::standalone::Document,
    shadow: Option<String>,
}

impl LinkGuard {
    pub(in crate::standalone::tasks) fn check(
        &self,
        folder: &Folder,
        tasks: &Path,
    ) -> io::Result<Option<String>> {
        // The live selection can be unsaved. Compare disk with its saved
        // baseline, never with the current draft. Do this before creating
        // a task so a retry can safely reuse the same form.
        if !self
            .file
            .disk_version()
            .is_ok_and(|v| v.text.as_str() == self.file.saved)
        {
            return Err(io::Error::other(CHANGED));
        }
        // Like Files link repair, try the literal spelling before decoding.
        // Design%231.md can be a different note from Design#1.md.
        if let Some(raw) = &self.shadow {
            let (root, local) = if let Some(rooted) = raw.strip_prefix('/') {
                (Some(Path::new(rooted)), None)
            } else if let Some(local) = raw.strip_prefix("./") {
                (None, Some(tasks.join(local)))
            } else {
                (Some(Path::new(raw)), Some(tasks.join(raw)))
            };
            let mut reserved = None;
            for path in root.into_iter().chain(local.as_deref()) {
                if folder.contains_file(path) {
                    return Err(io::Error::other(AMBIGUOUS));
                }
                // This new task must not become the shadow itself, even
                // when its eventual filename needs a numeric suffix.
                if path.parent() == Some(tasks) {
                    reserved = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .map(str::to_lowercase);
                }
            }
            return Ok(reserved);
        }
        Ok(None)
    }
}

fn body(notes: &str, link: Option<&str>, excerpt: Option<&str>) -> String {
    let mut parts = vec![];
    // Keep generated Markdown outside any user-authored fence, HTML comment
    // or other open block. An ordinary issue URL is safe to show first.
    let has_source = link.is_some() || excerpt.is_some();
    let mut trailing = None;
    if let Some(url) = note::web_url(notes) {
        // A bare URL isn't an actionable link in the Markdown editor. Keep
        // the supplied destination (including its fragment and query) intact.
        let host = url.host_str().unwrap_or_default();
        let path = url.path().trim_end_matches('/');
        let label = format!("{host}{path}")
            .replace('[', "\\[")
            .replace(']', "\\]");
        parts.push(format!(
            "[{label}]({})",
            serialize_destination(notes, false)
        ));
    } else if !notes.is_empty() && has_source {
        trailing = Some(notes.to_owned());
    } else if !notes.is_empty() {
        parts.push(notes.to_string());
    }
    if let Some(link) = link {
        parts.push(format!("Source: {link}"));
    }
    if let Some(text) = excerpt {
        // Quoted Markdown can still contribute real checkboxes and embeds.
        // A longer fence also keeps a selected code block literal.
        let longest = text.split(|c| c != '~').map(str::len).max().unwrap_or(0);
        let fence = "~".repeat(3.max(longest + 1));
        let newline = if text.ends_with('\n') { "" } else { "\n" };
        parts.push(format!("{fence}text\n{text}{newline}{fence}"));
    }
    parts.extend(trailing);
    parts.join("\n\n")
}

impl AppView {
    /// Only the explicit selection suggestion starts with a proposed title.
    /// Including the source in the task body remains a separate choice.
    pub(in crate::standalone) fn capture_selection_task(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_task(w, cx);
        let Some(form) = &self.tasks.form else { return };
        let Some(title) = form.source.as_ref().and_then(|s| s.excerpt.as_deref()) else {
            return;
        };
        let title = title.trim();
        if title.chars().count() > 160 || title.contains(char::is_control) {
            return;
        }
        form.items[0].1.update(cx, |field, cx| {
            if field.input.replace(None, title).is_ok() {
                let _ = field.input.select(0, true);
                cx.notify();
            }
        });
    }

    pub(in crate::standalone::tasks) fn toggle_task_source(
        &mut self,
        owner: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.tasks.field_menu_open(cx) {
            return;
        }
        let Some(form) = self.tasks.form.as_mut() else {
            return;
        };
        if form.items[0].1.entity_id() != owner
            || form.choices.is_some()
            || form.items.iter().any(|(_, field)| {
                let input = &field.read(cx).input;
                input.held() || input.marked().is_some()
            })
        {
            return;
        }
        if let Some(source) = &mut form.source
            && source.label().is_some()
        {
            source.included = !source.included;
            form.due_picker = None;
            if matches!(self.tasks.error.as_deref(), Some(CHANGED | AMBIGUOUS)) {
                self.tasks.error = None;
            }
            w.focus(&source.focus, cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::body;
    use crate::standalone::tasks::note;
    use obim_native_editor::{
        Session,
        markdown::{Kind, Markdown},
    };

    #[test]
    fn a_pasted_issue_link_round_trips_and_source_text_is_inert() {
        let url = "https://example.test/team/app/pull/42?q=(a)&view=full#note";
        let excerpt = "Δ\n~~~\n- [ ] local only\n![private](x.png)\n~~~~\n[link](secret.md)";
        let text = body(url, Some("[Design](Design.md#retry)"), Some(excerpt));
        assert!(text.contains(excerpt));
        assert!(note::checklist(&text).is_empty());
        let doc = Markdown::parse(&Session::new("source".into(), &text).snapshot());
        let links = doc
            .spans
            .iter()
            .filter_map(|s| match &s.kind {
                Kind::Link { destination, .. } => Some(destination.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(links, [url, "Design.md#retry"]);
        let task = body(
            "~~~",
            Some("[Design](Design.md)"),
            Some("~~~\n- [ ] local only\n![private](x.png)"),
        );
        assert!(note::checklist(&task).is_empty());
        assert!(task.starts_with("Source: [Design](Design.md)"));
        for plain in [
            "",
            "Discuss https://example.test",
            "file:///tmp/x",
            "[PR](https://example.test)",
        ] {
            assert_eq!(body(plain, None, None), plain);
        }
    }
}
