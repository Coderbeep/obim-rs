//! Prepare both sides of note extraction. Hosts publish and revalidate the
//! sibling before applying the source edit.
use obim_core::{Edit, Session, frontmatter, markdown::Markdown};
use std::{
    io,
    ops::Range,
    path::{Component, Path},
};

fn invalid() -> io::Error {
    io::Error::other("The folder or note has changed. Refresh Files or open the folder again.")
}

/// A link to a sibling note, checked against literal filenames in its folder.
pub struct SiblingLink<'a> {
    path: &'a Path,
    text: String,
    destination: String,
}

impl<'a> SiblingLink<'a> {
    /// Ask the host whether another file shadows the encoded spelling.
    pub fn new(path: &'a Path, occupied: impl FnOnce(&Path) -> bool) -> io::Result<Self> {
        if !path.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err(invalid());
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(invalid)?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(invalid)?;
        let mut label = String::new();
        for ch in stem.chars() {
            if ch.is_control() {
                return Err(invalid());
            }
            if "\\[]*_~&<>|\u{60}".contains(ch) {
                label.push('\\');
            }
            label.push(ch);
        }
        let encoded = super::encode(name);
        if encoded != name && occupied(&path.with_file_name(&encoded)) {
            return Err(io::Error::other(
                "A literal percent-encoded filename would shadow the link. Choose a different name.",
            ));
        }
        let destination = format!("./{encoded}");
        Ok(Self {
            path,
            text: format!("[{label}]({destination})"),
            destination,
        })
    }

    fn rendered(&self, source: &str, at: usize) -> bool {
        let mut rendered = false;
        super::rendered_links(source, |link| {
            rendered = link.range == (at..at + self.text.len())
                && !link.wiki
                && link.destination == self.destination;
            !rendered && link.range.start < at
        });
        rendered
    }
}

/// An exact copy of selected bytes with a backlink and the source range
/// in which a link to the new note can replace the passage.
pub struct Passage<'a> {
    source: &'a str,
    parent: &'a Path,
    range: Range<usize>,
    text: String,
    body: usize,
    transferred_at: usize,
}

impl<'a> Passage<'a> {
    pub fn new(
        source: &'a str,
        selection: Range<usize>,
        from: &SiblingLink<'a>,
    ) -> io::Result<Self> {
        let selected = source.get(selection.clone()).ok_or_else(invalid)?;
        if selected.trim().is_empty() {
            return Err(io::Error::other("Select some text to extract."));
        }
        let status = frontmatter::inspect(source.trim_start_matches('\u{feff}'));
        let bom = source.len() - source.trim_start_matches('\u{feff}').len();
        if selection.start < bom
            || (!matches!(status, frontmatter::Status::None)
                && status
                    .envelope()
                    .is_none_or(|e| selection.start < bom + e.range.end))
        {
            return Err(io::Error::other("Select text below the YAML header."));
        }
        // Preserve the original boundaries around a paragraph or list.
        // The extracted note receives the entire selection byte for byte.
        let start = selection.start + selected.len() - selected.trim_start().len();
        let range = start..start + selected.trim().len();
        let eol = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let prefix = format!("From {}{eol}{eol}", from.text);
        let text = format!("{prefix}{selected}");
        if !from.rendered(&text, "From ".len()) {
            return Err(io::Error::other(
                "The original filename can’t be safely linked.",
            ));
        }
        let transferred_at = prefix.len() + (start - selection.start);
        Ok(Self {
            source,
            parent: from.path.parent().ok_or_else(invalid)?,
            range,
            text,
            body: prefix.len(),
            transferred_at,
        })
    }

    /// The complete text to publish, including its backlink.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Original selection, including surrounding whitespace.
    pub fn selected(&self) -> &str {
        &self.text[self.body..]
    }

    /// Return the published text and the byte offset where the selection starts.
    pub fn into_parts(self) -> (String, usize) {
        (self.text, self.body)
    }

    /// Check before publication and again if the host had to choose another
    /// filename. Moving to a different folder could break relative links.
    pub fn replacement(&self, to: &SiblingLink<'_>) -> io::Result<Edit> {
        if to.path.parent() != Some(self.parent) {
            return Err(invalid());
        }
        let mut linked = self.source.to_owned();
        linked.replace_range(self.range.clone(), &to.text);
        if !to.rendered(&linked, self.range.start) {
            return Err(io::Error::other(
                "Select a passage outside code, comments or another link.",
            ));
        }
        check_resources(
            self.source,
            &self.range,
            &linked,
            &self.text,
            self.transferred_at,
        )?;
        Ok(Edit::new(self.range.clone(), to.text.clone()))
    }
}

// A rendered replacement alone is insufficient. CommonMark can silently
// discard an outer link, or separate a reference from its definition.
fn check_resources(
    source: &str,
    selection: &Range<usize>,
    linked: &str,
    extracted: &str,
    transferred_at: usize,
) -> io::Result<()> {
    fn side(selection: &Range<usize>, range: &Range<usize>) -> Option<bool> {
        if selection.start >= range.end || selection.end <= range.start {
            return Some(false);
        }
        (selection.start <= range.start && selection.end >= range.end).then_some(true)
    }
    let mut error = None;
    let mut anchors = std::collections::HashMap::new();
    let mut remaining = None;
    let mut transferred = None;
    let mut moves_heading = None;
    super::rendered_resources(source, true, |doc, link| {
        let Some(moved) = side(selection, &link.range) else {
            error = Some("Select the entire link or image, including its destination.");
            return false;
        };
        if let Some(definition) = &link.definition
            && side(selection, definition) != Some(moved)
        {
            error = Some("Keep each reference link or image with its definition.");
            return false;
        }
        if let Some(name) = link.destination.strip_prefix('#')
            && (moved
                || *moves_heading.get_or_insert_with(|| {
                    doc.headings
                        .iter()
                        .any(|h| h.syntax.end > selection.start && h.syntax.start < selection.end)
                }))
        {
            // Avoid repeatedly building an unbounded heading index on a
            // pathological document. A smaller selection stays lossless.
            if anchors.len() >= 64 && !anchors.contains_key(name) {
                error = Some("Select a smaller passage with fewer local links.");
                return false;
            }
            // Match the exact same heading in the final documents. Moving just
            // the label or renumbering duplicate slugs can break a link even
            // when its original label offset stays on the expected side.
            let (before, after, inside) = *anchors.entry(name.to_owned()).or_insert_with(|| {
                let before = doc.anchor(name);
                let lookup = |target: &mut Option<Markdown>, text: &str| {
                    target
                        .get_or_insert_with(|| {
                            Markdown::parse(&Session::new("after".into(), text).snapshot())
                        })
                        .anchor(name)
                };
                let after = before.and_then(|_| lookup(&mut remaining, linked));
                let inside = before.and_then(|_| lookup(&mut transferred, extracted));
                (before, after, inside)
            });
            let kept = match before {
                None => !moved,
                Some(at) if moved => {
                    !name.is_empty()
                        && selection.contains(&at)
                        && inside == Some(transferred_at + (at - selection.start))
                }
                Some(at) if at < selection.start || name.is_empty() => after == Some(at),
                Some(at) if at >= selection.end => {
                    after == Some(linked.len() - (source.len() - at))
                }
                Some(_) => false,
            };
            if !kept {
                error = Some("Keep local links and their complete headings together.");
                return false;
            }
        }
        true
    });
    error.map_or(Ok(()), |message| Err(io::Error::other(message)))
}
