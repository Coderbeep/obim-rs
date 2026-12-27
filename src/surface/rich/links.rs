//! Only explicit user actions follow links. No resource is opened during layout.
use super::*;
use crate::markdown::{Kind, PdfReference};
use resources::{FileKind, locate};
use std::path::{Path, PathBuf};
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalTarget {
    Document { fragment: Option<String> },
    Pdf { reference: Option<PdfReference> },
}

/// A host can route a validated explicit activation through its usual
/// unsaved-changes policy. Recheck the file after any asynchronous prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenResource {
    pub path: PathBuf,
    pub target: LocalTarget,
    base: PathBuf,
    #[cfg(unix)]
    identity: (u64, u64),
}

impl EventEmitter<OpenResource> for PlainTextEditor {}

impl OpenResource {
    /// Also validate the descriptor opened by an asynchronous host after
    /// checking this request's path.
    #[cfg(unix)]
    pub fn inode(&self) -> u64 {
        self.identity.1
    }

    pub fn checked_path(&self) -> Option<&Path> {
        let path = self.path.canonicalize().ok()?;
        if path != self.path || !path.starts_with(&self.base) || !path.is_file() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = path.symlink_metadata().ok()?;
            if self.identity != (meta.dev(), meta.ino()) {
                return None;
            }
        }
        match (FileKind::of(path.to_str()?)?, &self.target) {
            (FileKind::Note | FileKind::Text, LocalTarget::Document { .. })
            | (FileKind::Pdf, LocalTarget::Pdf { .. }) => Some(&self.path),
            _ => None,
        }
    }

    /// Keep a file URL separate from any untrusted URI in the Markdown.
    pub fn pdf_url(&self) -> Option<Url> {
        let LocalTarget::Pdf { reference } = &self.target else {
            return None;
        };
        let mut url = Url::from_file_path(self.checked_path()?).ok()?;
        if let Some(reference) = reference {
            url.set_fragment(Some(&format!("page={}", reference.page)));
        }
        Some(url)
    }
}

/// Parse a Markdown link for explicit activation in a browser. This does
/// not authorize a background download or resolve any network addresses.
pub fn web_link(url: &str) -> Option<Url> {
    if url.contains(char::is_control) || url.contains('\\') {
        return None;
    }
    let relative = url.strip_prefix("//");
    let www = url.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("www."));
    let authority = if let Some(rest) = relative {
        rest
    } else if www {
        url
    } else {
        let (scheme, rest) = url.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        rest
    };
    let host = authority.split(['/', '?', '#']).next()?;
    if host.is_empty() || host.contains('@') {
        return None;
    }
    let parsed = if relative.is_some() || www {
        Url::parse(&format!("https://{authority}"))
    } else {
        Url::parse(url)
    }
    .ok()?;
    if relative.is_some()
        && let Some(domain) = parsed.domain()
    {
        // Avoid treating //server/share and local machine names as websites.
        let domain = domain.trim_end_matches('.');
        if !domain.contains('.') || domain.ends_with(".local") || domain.ends_with(".localhost") {
            return None;
        }
    }
    (parsed.host().is_some() && parsed.username().is_empty() && parsed.password().is_none())
        .then_some(parsed)
}

/// Mail and phone links are explicit OS actions only. Keep these out of
/// web_link so a preview or image fetch can never invoke a contact handler.
fn contact_link(raw: &str) -> Option<Url> {
    let (scheme, address) = raw.split_once(':')?;
    if !(scheme.eq_ignore_ascii_case("mailto") || scheme.eq_ignore_ascii_case("tel"))
        || address.is_empty()
    {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(address)
        .decode_utf8()
        .ok()?;
    if decoded.trim().is_empty()
        || decoded.starts_with('/')
        || decoded.contains('\\')
        || decoded.contains(char::is_control)
    {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.cannot_be_a_base()
        && (url.scheme() != "tel" || url.path().bytes().any(|b| b.is_ascii_digit())))
    .then_some(url)
}

impl PlainTextEditor {
    pub fn go_to_offset(&mut self, at: usize, cx: &mut Context<Self>) {
        self.preferred_x = None;
        let result = self.input.select(at, false);
        self.finish(result, cx);
    }

    pub fn go_to_fragment(&mut self, fragment: &str, cx: &mut Context<Self>) -> bool {
        let Some(at) = self.structure().and_then(|doc| doc.anchor(fragment)) else {
            return false;
        };
        self.go_to_offset(at, cx);
        true
    }

    /// Reuse the editor's checked resource resolver on an explicit host action.
    /// Never resolve a span index against a different parse.
    pub fn open_markdown_link(
        &mut self,
        doc: &Markdown,
        id: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.input.held()
            || !self
                .markdown_snapshot()
                .is_some_and(|current| std::ptr::eq(current.as_ref(), doc))
        {
            return false;
        }
        match doc.spans.get(id).map(|span| &span.kind) {
            Some(Kind::Link { image: true, .. }) => {
                self.view_image(doc, id, cx);
                true
            }
            Some(Kind::Link { .. }) => self.follow_link(doc, id, cx),
            _ => false,
        }
    }

    pub(super) fn follow_link(
        &mut self,
        doc: &Markdown,
        id: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let Kind::Link {
            image: false,
            destination,
            wiki,
            ..
        } = &doc.spans[id].kind
        else {
            return false;
        };
        if let Some(fragment) = destination.strip_prefix('#') {
            if let Some(at) = doc.anchor(fragment) {
                self.go_to_offset(at, cx);
                return true;
            }
        } else if !*wiki
            && let Some(url) = web_link(destination).or_else(|| contact_link(destination))
        {
            cx.open_url(url.as_str());
            return true;
        }
        let Some(state) = self.markdown.as_ref() else {
            return false;
        };
        let Some(resources::Local {
            path: name,
            wiki_note,
            fragment,
            pdf,
        }) = state.resolve_link(destination, *wiki)
        else {
            return false;
        };
        let cache = state.cache.borrow();
        if !wiki_note && FileKind::of(&name) == Some(FileKind::Image) && fragment.is_none() {
            drop(cache);
            self.view_image(doc, id, cx);
            return true;
        }
        let (base, path) = if let Some(relative) = name.strip_prefix('/') {
            let Some(scope) = &cache.assets.directory.scope else {
                return false;
            };
            let Some(relative) = resources::relative(relative, true) else {
                return false;
            };
            let base = scope.index.root();
            (base, base.join(relative))
        } else {
            let Some(base) = cache.assets.base.as_deref() else {
                return false;
            };
            let Some(path) = locate(base, &cache.assets.directory, &name, wiki_note) else {
                return false;
            };
            (base, path)
        };
        let Some(kind) = path.to_str().and_then(FileKind::of) else {
            return false;
        };
        let target = match kind {
            FileKind::Note | FileKind::Text if pdf.is_none() => LocalTarget::Document {
                fragment: fragment.map(str::to_owned),
            },
            FileKind::Pdf if fragment.is_none() || pdf.is_some() => {
                LocalTarget::Pdf { reference: pdf }
            }
            _ => return false,
        };
        let request = OpenResource {
            base: base.to_owned(),
            #[cfg(unix)]
            identity: {
                use std::os::unix::fs::MetadataExt;
                let Ok(meta) = path.symlink_metadata() else {
                    return false;
                };
                (meta.dev(), meta.ino())
            },
            path,
            target,
        };
        if request.checked_path().is_none() {
            return false;
        }
        cx.emit(request);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Markdown, Session, contact_link, web_link};

    #[test]
    fn contact_actions_are_distinct_from_website_previews() {
        for raw in [
            "mailto:person@example.com",
            "mailto:person@example.com?subject=Research%20notes",
            "tel:+123456",
            "tel:+123456;ext=7",
        ] {
            assert_eq!(contact_link(raw).unwrap().as_str(), raw);
            assert!(web_link(raw).is_none());
        }
        assert_eq!(contact_link("TEL:+123456").unwrap().as_str(), "tel:+123456");
        for raw in [
            "tel:",
            "tel:text",
            "mailto:",
            "mailto://x@y",
            "tel:%2F%2F123",
            "mailto:x@y%0D%0ABcc:z@example.org",
            "tel:+1\n123",
            "file:///tmp/other",
            "custom:never",
            "javascript:void(0)",
            "https://example.com",
        ] {
            assert!(contact_link(raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn only_web_urls_and_current_heading_fragments() {
        for target in [
            "file:///etc/hosts",
            "javascript:void(0)",
            "note.md",
            "data:text/html,test",
            "https://x@y.com/a",
            "///example.com",
            "https:///example.com",
            "//example.com\\share",
            "//server/share",
            "//host.local/share",
            "//alice@example.org",
            "//@example.org",
            "//example.org\n/sky",
        ] {
            assert!(web_link(target).is_none(), "{target}");
        }
        assert_eq!(
            web_link("https://example.com/a b").unwrap().as_str(),
            "https://example.com/a%20b"
        );
        assert_eq!(
            web_link("WWW.example.test").unwrap().as_str(),
            "https://www.example.test/"
        );
        assert_eq!(
            web_link("//example.org/sky?a=b#heading").unwrap().as_str(),
            "https://example.org/sky?a=b#heading"
        );
        assert!(web_link("https:local").is_none());
        let s = Session::new("x".into(), "## **Résumé** ✨\n\n### Čas letí\n");
        let doc = Markdown::parse(&s.snapshot());
        assert_eq!(doc.anchor("R%C3%A9sum%C3%A9%20✨"), Some(3));
        assert_eq!(doc.anchor("čas-letí"), Some(doc.headings[1].label.start));
        assert!(doc.anchor("missing").is_none());
    }
}

/// A host may show the highlighted selection or annotation. A plain page
/// link needs only its local title. No file is opened by a hover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfHover(pub Option<PdfReference>);
impl EventEmitter<PdfHover> for PlainTextEditor {}

impl PlainTextEditor {
    pub(in crate::surface) fn publish_hover(&mut self, cx: &mut Context<Self>) {
        use crate::markdown::PdfFocus;
        let Some(state) = &mut self.markdown else {
            return;
        };
        let candidate = match state.interaction.focus {
            Some(Control::Link(id)) => Some(id),
            _ => state.interaction.hovered.map(|h| h.0),
        };
        let current = candidate
            .and_then(|id| state.doc.as_ref()?.resource_target(id, &[]))
            .filter(|r| r.closed && !r.image && PdfReference::is_reference(r.destination))
            .and_then(|r| {
                // A workspace resolves note-relative paths and literal
                // wiki names exactly as a click does. Hover never opens one.
                state.resolve_link(r.destination, r.wiki)?.pdf
            })
            .filter(|p| {
                matches!(
                    p.focus,
                    Some(
                        PdfFocus::Annotation(_)
                            | PdfFocus::Selection { .. }
                            | PdfFocus::Quote { .. }
                    )
                )
            });
        if state.reported_hover != current {
            state.reported_hover = current.clone();
            cx.emit(PdfHover(current));
        }
    }
}

impl State {
    fn resolve_link<'a>(&self, destination: &'a str, wiki: bool) -> Option<resources::Local<'a>> {
        let cache = self.cache.borrow();
        let directory = &cache.assets.directory;
        let link = directory.local(destination, wiki)?;
        // A workspace note can be visible while the folder index is loading.
        // Never open or preview a sibling as a substitute for a root PDF.
        if directory.scope.is_none()
            && !self.folder_notes.is_empty()
            && !link.wiki_note
            && FileKind::of(&link.path) == Some(FileKind::Pdf)
        {
            return None;
        }
        Some(link)
    }

    pub(super) fn link_hint(&self, pane: gpui::Bounds<Pixels>) -> Option<AnyElement> {
        use crate::markdown::PdfFocus;
        use resources::Status;
        let (id, point) = self.interaction.hovered?;
        let link = self.doc.as_ref()?.resource_target(id, &[])?;
        let dest = link.destination;
        let cache = self.cache.borrow();
        let status = cache.assets.link_status(dest, link.wiki);
        let pdf = PdfReference::is_reference(dest)
            .then(|| self.resolve_link(dest, link.wiki)?.pdf)
            .flatten();
        let (caption, color) = match (status, pdf) {
            (Some(Status::Ambiguous(count)), _) => (
                format!("{count} notes match “{dest}”"),
                self.palette.warning,
            ),
            (Some(Status::Missing), _) => (format!("Note not found, {dest}"), self.palette.danger),
            (_, Some(pdf)) => {
                let focus = match pdf.focus {
                    Some(PdfFocus::Selection { .. }) => ", Selection",
                    Some(PdfFocus::Quote { .. }) => ", Quotation",
                    Some(PdfFocus::Annotation(_)) => ", Annotation",
                    Some(PdfFocus::InvalidSelection | PdfFocus::InvalidAnnotation) => {
                        ", Invalid highlight"
                    }
                    _ => "",
                };
                (
                    format!("{}, page {}{focus}", pdf.path, pdf.page),
                    self.palette.ink,
                )
            }
            _ if dest.len() <= 1024 && !dest.contains(char::is_control) => {
                (dest.to_owned(), self.palette.ink)
            }
            _ => return None,
        };
        let caption = caption.chars().take(240).collect::<String>();
        // The containing pane clips its editor. Snapping only to the
        // window cuts off the page and annotation label at a divider.
        let width = (pane.size.width - px(16.)).clamp(px(1.), px(400.));
        let margin = width / 2. + px(8.);
        let x = point.x.max(pane.left() + margin).min(pane.right() - margin);
        let height = px(26.);
        let y = if point.y + px(14.) + height > pane.bottom() {
            point.y - height - px(8.)
        } else {
            point.y + px(14.)
        }
        .clamp(pane.top(), (pane.bottom() - height).max(pane.top()));
        Some(
            anchored()
                .anchor(gpui::Anchor::TopCenter)
                .position(gpui::point(x, y))
                .snap_to_window_with_margin(px(6.))
                .child(
                    div()
                        .max_w(width)
                        .px(px(8.))
                        .py(px(4.))
                        .font_family(ui::metrics::FONT)
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .truncate()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(self.palette.rule))
                        .text_color(rgb(color))
                        .bg(rgb(self.palette.popover))
                        .shadow_sm()
                        .child(caption),
                )
                .into_any_element(),
        )
    }
}
