//! Keyboard entry into the standalone note header. The editor owns insertion
//! and history, while its host owns the disclosure and field focus.
use super::*;

pub struct EnterDetails;
impl EventEmitter<EnterDetails> for PlainTextEditor {}

impl PlainTextEditor {
    pub fn set_details_visible(&mut self, visible: bool) {
        self.details_visible = visible;
    }

    fn accepts_details(&self) -> bool {
        self.details_visible
            && !self.is_source_mode()
            && self.managed_frontmatter
            && !self.input.held()
            && !self.input.session.selections().is_multiple()
            && !self.input.session.is_read_only()
            && self.properties().is_some()
    }

    pub(super) fn can_enter_details(&self) -> bool {
        self.accepts_details()
            && !self.source_editing
            && self.input.range().is_empty()
            && self.properties().is_some_and(|p| {
                matches!(
                    p.status,
                    frontmatter::Status::None | frontmatter::Status::Valid { managed: true, .. }
                )
            })
    }

    /// Handle only a new opening fence or the first insertion between adjacent
    /// fences. All other typing, pastes and command inputs retain their normal
    /// Markdown paths. Neither opening Edit YAML nor moving the caret writes.
    pub(super) fn details_input(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if text.is_empty() || !self.accepts_details() {
            return false;
        }
        let range = self.input.range();
        let before = self.input.session.snapshot();
        let (header, parsed) = self.properties.as_ref().unwrap();
        let (range, insert, caret, open) = if self.source_editing {
            let Some(env) = parsed.status.envelope() else {
                return false;
            };
            if !env.body_range.is_empty() || range != env.body_range {
                return false;
            }
            let opening = &header[..range.start];
            let newline = if opening.ends_with("\r\n") {
                "\r\n"
            } else if opening.ends_with('\r') {
                "\r"
            } else {
                "\n"
            };
            let mut insert = text
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace('\n', newline);
            let mut caret = range.start + insert.len();
            if insert.ends_with(newline) {
                caret -= newline.len();
            } else {
                insert.push_str(newline);
            }
            (range, insert, caret, false)
        } else {
            if !matches!(parsed.status, frontmatter::Status::None)
                || range.start > 3
                || !text.starts_with('-')
                || text.len() > 256 * 1024
            {
                return false;
            }
            let mut candidate = before.text().clone();
            let a = candidate.byte_to_char(range.start);
            let b = candidate.byte_to_char(range.end);
            candidate.remove(a..b);
            candidate.insert(a, text);
            let first = candidate.line(0);
            if first.len_bytes() > 5 || first.to_string().trim_end_matches(['\r', '\n']) != "---" {
                return false;
            }
            let header = frontmatter::header(&candidate);
            // Complete pasted YAML, including custom mappings, is already authored.
            // A later closing fence also belongs to the existing document.
            if !matches!(
                frontmatter::inspect(&header),
                frontmatter::Status::Invalid { envelope: None }
            ) {
                return false;
            }
            let first = first.to_string();
            let newline = if first.len() == 3 { "\n" } else { &first[3..] };
            let at = range.start + text.len();
            let mut end = range.end;
            let mut insert = text.to_owned();
            let offset = if first.len() > at {
                // Consume only the end of the opening line, leaving the body unchanged.
                end += first.len() - at;
                insert.push_str(&first[at..]);
                insert.len()
            } else {
                first.len() - range.start
            };
            let closing = if first.len() == 3 {
                "\n---\n".to_owned()
            } else {
                format!("---{newline}")
            };
            insert.insert_str(offset, &closing);
            let caret = first.len() + closing.len();
            (range.start..end, insert, caret, true)
        };
        self.input.commit_composition();
        let result = self.input.session.apply(Transaction {
            expected_revision: before.revision,
            edits: vec![Edit::new(range, insert)],
            selection_after: Selection::caret(caret),
            origin: Origin::Input,
            history_group: HistoryGroup::Isolated,
        });
        let accepted = result.is_ok();
        self.changed(before, result.map(Some), cx);
        if accepted && open && self.can_enter_details() {
            cx.emit(EnterDetails);
        }
        true
    }
}
