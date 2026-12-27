//! Load each visible image once, off the layout thread. The request names
//! a file in a particular resource generation, never a document offset.
use super::*;
use crate::markdown::{Kind, Style, table};
use objects::{Assets, Picture};
use std::path::Path;

#[derive(Default)]
pub(super) struct Loading {
    generation: u64,
    paths: BTreeSet<String>,
    pub(super) errors: BTreeMap<String, &'static str>,
}

impl Loading {
    pub(super) fn reset(&mut self) {
        self.paths.clear();
        self.errors.clear();
        self.generation = self.generation.wrapping_add(1);
    }
}

pub(super) fn image_path(
    doc: &Markdown,
    id: usize,
    directory: &resources::Directory,
) -> Result<String, &'static str> {
    let Kind::Link {
        destination, wiki, ..
    } = &doc.spans[id].kind
    else {
        return Err("Not an image");
    };
    if destination.starts_with("//")
        || destination
            .get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
        || destination
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    {
        return Err("Remote image disabled");
    }
    directory
        .image_name(destination, *wiki)
        .ok_or("Image path blocked")
}

pub(super) fn sized(doc: &Markdown, id: usize, pic: &Picture) -> Picture {
    let span = &doc.spans[id];
    let Kind::Link { wiki, target, .. } = &span.kind else {
        return pic.clone();
    };
    let label = &doc.source[span.content.clone()];
    let decoded;
    let label = if doc.table_at(span.range.start).is_some() {
        decoded = table::decode(label);
        &decoded
    } else {
        label
    };
    let size = if *wiki {
        (span.content != target.inner).then_some(label)
    } else {
        label
            .rsplit_once('|')
            .and_then(|(alt, value)| (!alt.ends_with('\\')).then_some(value))
    };
    let number = |s: &str| {
        s.trim()
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
            .map(|n| n as f32)
    };
    if let Some(size) = size {
        if let Some((w, h)) = size.split_once(['x', 'X', '×']) {
            if let (Some(width), Some(height)) = (number(w), number(h)) {
                return pic.fit(width, height);
            }
        } else if let Some(width) = number(size) {
            return pic.fit(width, 1024.);
        }
    }
    pic.clone()
}

#[cfg(test)]
pub(super) fn decode(
    base: Option<&Path>,
    staged: Option<&[u8]>,
    path: &str,
) -> Result<Picture, &'static str> {
    read_picture(base, None, staged, path, None)
}

pub(super) fn read_picture(
    base: Option<&Path>,
    scope: Option<&folder::Scope>,
    staged: Option<&[u8]>,
    path: &str,
    original: Option<[u8; 32]>,
) -> Result<Picture, &'static str> {
    use sha2::{Digest, Sha256};
    let bytes;
    let data = if let Some(staged) = staged {
        staged
    } else if let Some(relative) = path.strip_prefix('/') {
        let index = &scope.ok_or("Folder unavailable")?.index;
        let file = index
            .open_image(Path::new(relative))
            .map_err(|_| "Image not found")?;
        bytes = images::read_handle(file).map_err(|_| "Cannot read image")?;
        &bytes
    } else if scope.is_some() {
        // A missing entry cannot be reopened by path through a symlink.
        // Staged imports are handled above and need no disk access.
        return Err("Image not found");
    } else {
        let file = resources::checked_file(base.ok_or("Save to resolve image")?, path)
            .ok_or("Image not found")?;
        bytes = images::read_file(&file).map_err(|_| "Cannot read image")?;
        &bytes
    };
    if let Some(digest) = original
        && digest != <[u8; 32]>::from(Sha256::digest(data))
    {
        return Err("Image changed. Reload the preview.");
    }
    let pixels = decode_pixels(data, crate::file_type::is_svg(Path::new(path)))
        .ok_or("Unsupported image")?;
    Ok(if original.is_some() {
        Picture::source(pixels, data)
    } else {
        Picture::preview(pixels, data)
    })
}

pub(super) fn decode_pixels(data: &[u8], svg: bool) -> Option<::image::DynamicImage> {
    images::decode(data, true)
        .map(|v| v.0)
        .or_else(|| images::dib(data))
        .or_else(|| svg.then(|| images::vector::decode(data)).flatten())
}

impl Assets {
    pub(super) fn image_message(&self, doc: &Markdown, id: usize) -> (String, Style) {
        let span = &doc.spans[id];
        let Kind::Link {
            destination, wiki, ..
        } = &span.kind
        else {
            unreachable!()
        };
        let raw = &doc.source[span.content.clone()];
        let alt = if *wiki || raw.is_empty() {
            destination.rsplit('/').next().unwrap_or_default()
        } else {
            raw.split('|').next().unwrap_or_default()
        };
        let name = alt
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect::<String>();
        let reason = match image_path(doc, id, &self.directory) {
            Err(message) => message,
            Ok(path) if self.base.is_none() && self.staged.share(&path).is_none() => {
                "Save to resolve image"
            }
            Ok(path) => match self.loading.errors.get(&path) {
                Some(reason) => reason,
                None => return (format!("Loading image, {name}"), Style::Marker),
            },
        };
        (format!("{reason}, {name}"), Style::Unresolved)
    }

    /// True if the requested file is queued or already in flight.
    pub(super) fn load_image(
        &mut self,
        path: String,
        viewer: bool,
        editor: &WeakEntity<PlainTextEditor>,
        cx: &mut App,
    ) -> bool {
        if self.image(&path).is_some() {
            return false;
        }
        if self.loading.paths.contains(&path) {
            return true;
        }
        if self.loading.paths.len() >= 2 && !viewer {
            return false;
        }
        let staged = self.staged.share(&path);
        let base = self.base.clone();
        let scope = self.directory.scope.clone();
        if base.is_none() && staged.is_none() {
            return false;
        }
        self.loading.paths.insert(path.clone());
        let generation = self.loading.generation;
        let editor = editor.clone();
        let task = cx.background_executor().spawn(async move {
            let picture = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                read_picture(
                    base.as_deref(),
                    scope.as_ref(),
                    staged.as_deref(),
                    &path,
                    None,
                )
            }))
            .unwrap_or(Err("Unsupported image"));
            (path, picture)
        });
        cx.spawn(async move |cx| {
            let (path, picture) = task.await;
            let _ = editor.update(cx, |editor, cx| {
                let Some(state) = &mut editor.markdown else {
                    return;
                };
                let mut cache = state.cache.borrow_mut();
                let assets = &mut cache.assets;
                if assets.loading.generation != generation || !assets.loading.paths.remove(&path) {
                    return;
                }
                // A paste may have provided an immediate preview meanwhile.
                if assets.image(&path).is_none() {
                    if let Err(message) = &picture {
                        assets.loading.errors.insert(path.clone(), *message);
                    }
                    assets.insert_image(&path, picture.ok());
                }
                let Some(doc) = state.doc.clone() else {
                    return;
                };
                let Cache { rows, assets, .. } = &mut *cache;
                let same =
                    |id: usize| image_path(&doc, id, &assets.directory).is_ok_and(|p| p == path);
                let viewer = state.interaction.pending_viewer.filter(|(revision, id)| {
                    *revision == doc.revision
                        && doc.matches(&editor.input.session.snapshot())
                        && same(*id)
                });
                rows.retain(|i, _| {
                    if doc.lines[*i].spans.iter().copied().any(same) {
                        if *i < editor.list.item_count() {
                            editor.list.remeasure_items(*i..*i + 1);
                        }
                        false
                    } else {
                        true
                    }
                });
                drop(cache);
                if let Some((_, id)) = viewer {
                    state.interaction.pending_viewer = None;
                    editor.view_image(&doc, id, cx);
                }
                cx.notify();
            });
        })
        .detach();
        true
    }
}

impl Frame {
    pub(super) fn queue_images(
        &self,
        index: usize,
        editor: &WeakEntity<PlainTextEditor>,
        cx: &mut App,
    ) {
        if self.mode != EditorMode::Markdown || self.folded(index) {
            return;
        }
        let mut cache = self.cache.borrow_mut();
        // The literal and percent-decoded spellings may be separate files.
        // Wait for the first local index before scheduling any disk preview.
        if cache.assets.base.is_some() && !cache.assets.directory.ready {
            return;
        }
        let Some((_, row)) = cache.rows.get(&index) else {
            return;
        };
        let row = row.clone();
        // Queue only placeholders actually present on screen. Visible rows
        // can retain their own texture even after a global cache eviction.
        for part in &row.parts {
            for change in &part.view.changes {
                if let Some(id) = change.object
                    && &part.view.text[change.display.clone()] != "\u{fffc}"
                    && let Ok(path) = image_path(&self.doc, id, &cache.assets.directory)
                {
                    cache.assets.load_image(path, false, editor, cx);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Assets, Markdown, Picture, Session};
    #[test]
    fn one_image_many_labels_and_sizes() {
        let text = r"![28](map.png) ![alt|60](map.png) ![[map.png|60x20]] ![[map.png|50]] ![[map.png|bad]] ![alt\|20](map.png)";
        let doc = Markdown::parse(&Session::new("x".into(), text).snapshot());
        let mut assets = Assets::default();
        let pic = Picture::preview(image::DynamicImage::new_rgba8(120, 80), &[]);
        assets.insert_image("map.png", Some(pic.clone()));
        let mut sizes = Vec::new();
        let mut spans = doc.lines[0].spans.clone();
        spans.sort_by_key(|&id| doc.spans[id].range.start);
        for id in spans {
            if let Some(p) = assets.resolve(&doc, id) {
                assert!(std::sync::Arc::ptr_eq(&p.image, &pic.image));
                sizes.push((p.width.round() as usize, p.height.round() as usize));
            }
        }
        assert_eq!(
            sizes,
            [
                (120, 80),
                (60, 40),
                (30, 20),
                (50, 33),
                (120, 80),
                (120, 80)
            ]
        );
    }
}
