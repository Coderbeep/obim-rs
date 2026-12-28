//! Bounded preview cache shared by math, local images and diagrams.
use super::images;
use crate::markdown::{Kind, Markdown};
use gpui::{RenderImage, Window};
use image::{Frame, RgbaImage};
use latex_rust::{Color, Dim, MathFont, SvgOptions, latex_to_svg};
use resvg::{tiny_skia, usvg};
use std::{collections::VecDeque, path::PathBuf, sync::Arc};

pub(super) const CACHE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone)]
pub struct Picture {
    playback: Option<Arc<images::playback::Playback>>,
    pub image: Arc<RenderImage>,
    pub width: f32,
    pub height: f32,
    /// Only thumbnails need a second decode for the viewer. Bind that
    /// request to the exact file shown when the user clicked.
    pub original: Option<[u8; 32]>,
}

impl Picture {
    pub(super) fn preview(mut pixels: image::DynamicImage, data: &[u8]) -> Self {
        use sha2::{Digest, Sha256};
        let mut original = None;
        if pixels.width() > 1536 || pixels.height() > 1024 {
            original = Some(Sha256::digest(data).into());
            pixels = pixels.thumbnail(1536, 1024);
        } else if let Some(animated) = Self::animated(&pixels, data, CACHE_BYTES) {
            return animated;
        }
        Self {
            original,
            ..Self::full_size(pixels)
        }
    }

    fn animated(pixels: &image::DynamicImage, data: &[u8], budget: usize) -> Option<Self> {
        let dimensions = (pixels.width(), pixels.height());
        let (frames, playback) = images::playback::decode(data, dimensions, budget)?;
        Some(Self {
            width: dimensions.0 as f32,
            height: dimensions.1 as f32,
            image: Arc::new(RenderImage::new(frames)),
            playback: Some(Arc::new(playback)),
            original: None,
        })
    }

    pub(super) fn source(pixels: image::DynamicImage, data: &[u8]) -> Self {
        Self::animated(&pixels, data, usize::MAX).unwrap_or_else(|| Self::full_size(pixels))
    }

    /// The frame clock belongs to the decoded picture and survives layout
    /// changes and zoom. Stationary images never request a repaint.
    pub fn frame(&self, window: &Window, reduce_motion: bool) -> usize {
        self.playback
            .as_ref()
            .map_or(0, |timer| timer.frame(window, reduce_motion))
    }

    pub(super) fn full_size(pixels: image::DynamicImage) -> Self {
        Self::from_pixels(pixels.into_rgba8(), 1., false)
    }

    pub(super) fn bytes(&self) -> usize {
        (0..self.image.frame_count())
            .filter_map(|index| self.image.as_bytes(index))
            .map(<[u8]>::len)
            .sum()
    }

    pub fn fit(&self, max_width: f32, max_height: f32) -> Self {
        let scale = (max_width.max(1.) / self.width)
            .min(max_height / self.height)
            .min(1.);
        Self {
            width: self.width * scale,
            height: self.height * scale,
            image: self.image.clone(),
            playback: self.playback.clone(),
            original: self.original,
        }
    }

    fn from_pixels(mut pixels: RgbaImage, scale: f32, premultiplied: bool) -> Self {
        let width = pixels.width() as f32 / scale;
        let height = pixels.height() as f32 / scale;
        for color in pixels.as_chunks_mut::<4>().0 {
            if premultiplied {
                gpui::swap_rgba_pa_to_bgra(color)
            } else {
                color.swap(0, 2)
            }
        }
        Self {
            width,
            height,
            image: Arc::new(RenderImage::new(vec![Frame::new(pixels)])),
            playback: None,
            original: None,
        }
    }
}

#[derive(Default)]
pub(super) struct Assets {
    pub dark: bool,
    pub base: Option<PathBuf>,
    pub note_name: Option<String>,
    pub(super) directory: super::resources::Directory,
    pub staged: images::Staged,
    pub(super) loading: super::loader::Loading,
    font: Option<MathFont>,
    entries: VecDeque<(String, Option<Picture>)>,
    bytes: usize,
    retired: Vec<Arc<RenderImage>>,
    full_size: Option<Arc<RenderImage>>,
}

impl Assets {
    pub(super) fn stage(&mut self, images: Vec<images::Imported>) -> std::io::Result<String> {
        let links = self.staged.insert(images.iter().map(|image| &image.file))?;
        // Misses can resolve now. Keep the rest of the cache, including
        // unrelated equations, diagrams and textures already on screen.
        for image in images {
            if self.image(image.file.path()).is_some_and(Option::is_none) {
                self.forget_image(image.file.path());
            }
            if let Some(preview) = image.preview {
                let key = format!("image:{}", image.file.path());
                if !self.entries.iter().any(|(k, _)| *k == key) {
                    self.insert(key, Some(preview));
                }
            }
        }
        Ok(links)
    }
    pub fn finish_frame(&mut self, window: &mut Window) {
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
    }
    pub(super) fn viewer_image(&mut self, image: Option<Arc<RenderImage>>) {
        if let Some(old) = std::mem::replace(&mut self.full_size, image) {
            self.retired.push(old);
        }
    }
    pub fn reset(&mut self) {
        self.loading.reset();
        for (_, picture) in self.entries.drain(..) {
            if let Some(pic) = picture {
                self.retired.push(pic.image)
            }
        }
        self.bytes = 0;
    }
    pub(super) fn clear_folder_images(&mut self) {
        self.loading.reset();
        let mut i = 0;
        while i < self.entries.len() {
            if self.entries[i].0.starts_with("image:/") {
                let (key, pic) = self.entries.remove(i).unwrap();
                self.retire(key, pic);
            } else {
                i += 1;
            }
        }
    }
    pub fn resolve(&mut self, doc: &Markdown, id: usize) -> Option<Picture> {
        let span = &doc.spans[id];
        if matches!(span.kind, Kind::Link { .. }) {
            let path = super::loader::image_path(doc, id, &self.directory).ok()?;
            let pic = self.image(&path)?.as_ref()?;
            return Some(super::loader::sized(doc, id, pic));
        }
        let key = &doc.source[span.range.clone()];
        if key.len() > 8_192 * 3 + 4 {
            return None;
        }
        if let Some((_, entry)) = self.entries.iter().find(|(k, _)| k == key) {
            return entry.clone();
        }
        let picture = match &span.kind {
            Kind::Math {
                expression,
                display,
            } => self.math(expression, *display),
            _ => return None,
        };
        self.insert(key.to_owned(), picture.clone());
        picture
    }
    pub(super) fn image(&self, path: &str) -> Option<&Option<Picture>> {
        self.entries
            .iter()
            .find(|(k, _)| k.strip_prefix("image:") == Some(path))
            .map(|(_, p)| p)
    }
    pub(super) fn forget_image(&mut self, path: &str) {
        if let Some(at) = self
            .entries
            .iter()
            .position(|(k, _)| k.strip_prefix("image:") == Some(path))
        {
            let (key, pic) = self.entries.remove(at).unwrap();
            self.retire(key, pic);
        }
    }
    pub(super) fn insert_image(&mut self, path: &str, picture: Option<Picture>) {
        self.insert(format!("image:{path}"), picture);
    }
    pub(super) fn diagram(&self, source: &str) -> Option<&Option<Picture>> {
        self.entries
            .iter()
            .find(|(k, _)| k.strip_prefix("mermaid:") == Some(source))
            .map(|(_, p)| p)
    }
    pub(super) fn insert_diagram(&mut self, source: &str, picture: Option<Picture>) {
        self.insert(format!("mermaid:{source}"), picture)
    }
    fn insert(&mut self, key: String, picture: Option<Picture>) {
        self.bytes += picture.as_ref().map_or(0, Picture::bytes);
        while self.entries.len() >= 128 || self.bytes > CACHE_BYTES {
            let Some((old, entry)) = self.entries.pop_front() else {
                break;
            };
            self.retire(old, entry);
        }
        self.entries.push_back((key, picture));
    }
    fn math(&mut self, expression: &str, display: bool) -> Option<Picture> {
        if expression.encode_utf16().count() > 8192 {
            return None;
        }
        let expression = expression.trim();
        if display && expression.is_empty() {
            // Reserve a clickable, empty line between adjacent delimiters.
            return Some(Picture::from_pixels(RgbaImage::new(1, 24), 1., false));
        }
        let tree = typeset(
            &mut self.font,
            expression,
            display,
            self.dark,
            if display { 17 } else { 14 },
        )?;
        rasterize(&tree, &[])
    }
    fn retire(&mut self, key: String, picture: Option<Picture>) {
        if let Some(path) = key.strip_prefix("image:") {
            self.loading.errors.remove(path);
        }
        if let Some(pic) = picture {
            self.bytes -= pic.bytes();
            self.retired.push(pic.image);
        }
    }
}

// Equations and Mermaid labels share the same bounded STIX typesetter.
// Reject oversized input before the renderer allocates paths. Escaped
// delimiters are literal and do not increase group depth.
pub(super) fn typeset(
    font: &mut Option<MathFont>,
    expression: &str,
    display: bool,
    dark: bool,
    points: i64,
) -> Option<usvg::Tree> {
    if expression.is_empty()
        || expression.encode_utf16().count() > 8192
        || expression.matches('\\').count() > 512
        || expression.matches(['{', '^', '_']).count() > 768
    {
        return None;
    }
    let mut depth = 0usize;
    let mut chars = expression.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '{' => {
                depth += 1;
                if depth > latex_rust::DEFAULT_MAX_NESTING_DEPTH {
                    return None;
                }
            }
            '}' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    if font.is_none() {
        *font = MathFont::stix_two_math().ok()
    }
    let font = font.as_ref()?;
    let opts = SvgOptions {
        font_size_pt: Dim::from_i64(points),
        display,
        color: if dark {
            Color::rgb(225, 229, 234)
        } else {
            Color::rgb(38, 44, 55)
        },
    };
    let svg = std::panic::catch_unwind(|| latex_to_svg(expression, font, &opts))
        .ok()?
        .ok()?;
    if svg.len() > 4 * 1024 * 1024 {
        return None;
    }
    parse_vector(&svg, None)
}

pub(super) struct MathLabel {
    pub tree: usvg::Tree,
    pub center: (f32, f32),
    pub width: f32,
    pub height: f32,
}

// The only SVG inputs are generated locally from equations and diagrams.
// Never let embedded SVG references open a file, URL, or nested data image.
pub(super) fn parse_vector(
    svg: &str,
    fonts: Option<Arc<usvg::fontdb::Database>>,
) -> Option<usvg::Tree> {
    let mut options = usvg::Options {
        font_family: "Helvetica".into(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    if let Some(fonts) = fonts {
        options.fontdb = fonts;
    }
    usvg::Tree::from_str(svg, &options).ok()
}

pub(super) fn rasterize(tree: &usvg::Tree, labels: &[MathLabel]) -> Option<Picture> {
    let (width, height) = (tree.size().width(), tree.size().height());
    // Keep a retina buffer where possible and downsample oversized diagrams
    // within the same memory bounds. Preserve the logical size for layout.
    let scale = 2.0_f32
        .min(4096. / width.max(height))
        .min((1_990_000. / (width * height)).sqrt());
    if !scale.is_finite() || scale < 1. / 64. {
        return None;
    }
    let w = (width * scale).ceil() as u32;
    let h = (height * scale).ceil() as u32;
    if w > 4096 || h > 4096 || u64::from(w) * u64::from(h) > 2_000_000 {
        return None;
    }
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    let transform = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    for label in labels {
        let size = label.tree.size();
        let k = (label.width / size.width())
            .min(label.height / size.height())
            .min(1.);
        let x = label.center.0 - size.width() * k * 0.5;
        let y = label.center.1 - size.height() * k * 0.5;
        resvg::render(
            &label.tree,
            transform.pre_translate(x, y).pre_scale(k, k),
            &mut pixmap.as_mut(),
        );
    }
    Some(Picture::from_pixels(
        RgbaImage::from_raw(w, h, pixmap.take())?,
        scale,
        true,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_equations_have_visible_ink() {
        let expressions = [
            r"E=mc^2",
            r"\sum_{k=0}^{n} {n \choose k} x^k",
            r"\binom{n}{k}",
            r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}",
            r"\frac{1}{1+\frac{1}{x}}",
            r"\dfrac{a}{b} + \tfrac{c}{d}",
            r"\sqrt[3]{x^2 + y^2}",
            r"\left\lVert A\right\rVert_2",
            r"\left\{x \in \mathbb{R} : x \geq 0\right\}",
            r"\boldsymbol{\alpha} + \mathbf{v}",
            r"\hat{\theta} = \bar x \pm \sigma",
            r"\mathcal{L}\{f\}(s) = \int_0^\infty e^{-st} f(t)\,dt",
            r"\color{blue}{x^2} + y^2",
            r"\text{mass} \times \text{velocity}",
            r"\operatorname{rank}(A) = n",
            r"\overset{a}{\longrightarrow} \underset{b}{y}",
            r"\lim_{x\to 0}\frac{\sin x}{x}=1",
            r"\sum_{\substack{i=1\\j=2}}^n a_{ij}",
            r"\begin{aligned}a &= b+c\\d &= e\end{aligned}",
            r"\begin{align}x &= 2\\y &= 4\end{align}",
            r"\begin{pmatrix}a & b\\c & d\end{pmatrix}",
            r"\begin{bmatrix}1 & 0\\0 & 1\end{bmatrix}",
            r"f(x)=\begin{cases}x & x\ge 0\\ -x & x<0\end{cases}",
            r"\begin{array}{c|c}x&y\\1&2\end{array}",
            r"\overbrace{1+\cdots+1}^{n}",
            r"\vec F = m \vec a",
            r"\nabla\cdot\mathbf{E}=\frac{\rho}{\varepsilon_0}",
            r"α + β = γ",
            r"\xrightarrow{f} Y",
            r"\boxed{a^2 + b^2 = c^2}",
        ];
        for dark in [false, true] {
            let mut assets = Assets {
                dark,
                ..Default::default()
            };
            let failed: Vec<_> = expressions
                .into_iter()
                .filter(|s| {
                    !assets.math(s, true).is_some_and(|p| {
                        p.image
                            .as_bytes(0)
                            .unwrap()
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .any(|rgba| rgba[3] != 0)
                    })
                })
                .collect();
            assert!(failed.is_empty(), "missing {failed:?}");
        }
    }
    #[test]
    fn typesets_and_rejects_bad_math() {
        let mut cache = Assets::default();
        let pic = cache.math(r"\frac{1}{2}\sum_{i=1}^{n} x_i", true).unwrap();
        assert!(pic.width > 30. && pic.height > 20.);
        assert!(
            pic.image
                .as_bytes(0)
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0)
        );
        assert!(cache.math(r"\unknownObimCommand{x}", false).is_none());
        assert!(cache.math(&"{".repeat(9000), false).is_none());
    }
    #[test]
    fn large_expressions_respect_parser_and_pixel_budgets() {
        let mut cache = Assets::default();
        for source in [
            r"\{".repeat(140),
            "α+".repeat(200),
            format!("a{}+ b", " ".repeat(6000)),
        ] {
            let picture = cache.math(&source, true).unwrap();
            assert!(picture.width > 10.);
            assert!(picture.bytes() <= 8_000_000);
        }
        for source in [
            "{x}".repeat(8192),
            format!("a{}+ b", " ".repeat(8192)),
            format!("{}x{}", "{".repeat(33), "}".repeat(33)),
        ] {
            assert!(cache.math(&source, false).is_none());
        }
    }
    #[test]
    fn images_stay_within_the_note_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("notes");
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let pic = RgbaImage::new(120, 80);
        pic.save(root.join("blue fox.png")).unwrap();
        pic.save(dir.path().join("external.png")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("external.png"), root.join("jump.png")).unwrap();
        let load = |name: &str| {
            let path = super::super::resources::relative(name, false)?;
            let pic = super::super::loader::decode(Some(&root), None, &path).ok()?;
            Some(pic.fit(60., 1024.))
        };
        let pic = load("blue%20fox.png").unwrap();
        assert_eq!((pic.width, pic.height), (60., 40.));
        for file in [
            "missing.png",
            "../external.png",
            "jump.png",
            "https://a.com/a.jpg",
            "file:///local.png",
        ] {
            assert!(load(file).is_none());
        }
    }
}
