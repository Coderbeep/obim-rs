//! Imported attachments belong to one note. Keep the bytes for undo,
//! redo and Save As. Only materialize referenced files on explicit Save.
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, metadata::Orientation};
use sha2::{Digest, Sha256};
#[cfg(target_os = "macos")]
mod avif;
pub(super) mod playback;
pub(super) mod vector;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) const MAX_BYTES: usize = 12 * 1024 * 1024;
pub(super) const MAX_FILES: usize = 32;
pub(super) const MAX_BATCH: usize = 64 * 1024 * 1024;
const MAX_STAGED: usize = 128 * 1024 * 1024;

pub(super) enum Input {
    File(PathBuf),
    Bytes(Vec<u8>),
    /// Only an explicit OS file drop may import a non-image. Clipboard
    /// paths retain their existing image-only behavior.
    Dropped(PathBuf),
}

impl Input {
    pub fn file(path: &Path) -> Option<Self> {
        crate::file_type::is_image_attachment(path).then(|| Self::File(path.to_owned()))
    }

    pub fn bytes(&self) -> usize {
        match self {
            Self::File(_) | Self::Dropped(_) => 0,
            Self::Bytes(data) => data.len(),
        }
    }
}

fn invalid() -> io::Error {
    io::Error::other("Unsupported, damaged or oversized image (12 MiB and 16 megapixels maximum).")
}

pub(super) fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    read_handle(open_file(path)?)
}

pub(super) fn read_handle(file: fs::File) -> io::Result<Vec<u8>> {
    read_bounded(file, MAX_BYTES)
}

fn open_file(path: &Path) -> io::Result<fs::File> {
    use rustix::fs::{Mode, OFlags, open};
    // A Finder path may have been replaced between drag-enter and the
    // worker opening it. Never follow a substituted link or wait on a FIFO.
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    Ok(open(path, flags, Mode::empty())?.into())
}

fn read_bounded(file: fs::File, limit: usize) -> io::Result<Vec<u8>> {
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("Only regular files can be attached."));
    }
    if meta.len() > limit as u64 {
        return Err(io::Error::other(
            "Import up to 12 MiB per image and 64 MiB per batch.",
        ));
    }
    let mut buffer = Vec::new();
    file.take(meta.len() + 1).read_to_end(&mut buffer)?;
    if buffer.len() != meta.len() as usize {
        return Err(io::Error::other("The file changed while being read."));
    }
    Ok(buffer)
}

fn extension(format: ImageFormat) -> Option<&'static str> {
    Some(match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::WebP => "webp",
        ImageFormat::Avif => "avif",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Ico => "ico",
        _ => return None,
    })
}

fn allowed(w: u32, h: u32) -> bool {
    w > 0 && h > 0 && w <= 8192 && h <= 8192 && u64::from(w) * u64::from(h) <= 16_000_000
}

pub(in crate::surface) fn decode(
    data: &[u8],
    importing: bool,
) -> Option<(DynamicImage, ImageFormat)> {
    if data.is_empty() || data.len() > MAX_BYTES {
        return None;
    }
    let format = image::guess_format(data).ok()?;
    #[cfg(target_os = "macos")]
    if format == ImageFormat::Avif {
        return Some((avif::decode(data)?, format));
    }
    if extension(format).is_none() && !(importing && format == ImageFormat::Tiff) {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits.clone());
    Some((decode_pixels(reader.into_decoder().ok()?, limits)?, format))
}

// Device-independent bitmaps can omit the 14-byte BMP file header. Treat
// these like clipboard TIFFs and create portable PNGs on import.
pub(super) fn dib(data: &[u8]) -> Option<DynamicImage> {
    use image::codecs::bmp::BmpDecoder;
    if data.len() > MAX_BYTES || !matches!(data, [12 | 40 | 52 | 56 | 108 | 124, 0, 0, 0, ..]) {
        return None;
    }
    let decoder = BmpDecoder::new_without_file_header(Cursor::new(data)).ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(64 * 1024 * 1024);
    decode_pixels(decoder, limits)
}

fn decode_pixels(
    mut decoder: impl ImageDecoder,
    mut limits: image::Limits,
) -> Option<DynamicImage> {
    let (w, h) = decoder.dimensions();
    if !allowed(w, h) {
        return None;
    }
    // Preserve ImageReader::decode's total allocation bound while retaining
    // access to the orientation tag before consuming the decoder.
    limits.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(limits).ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut pixels = DynamicImage::from_decoder(decoder).ok()?;
    pixels.apply_orientation(orientation);
    Some(pixels)
}

fn from_premultiplied(mut rgba: Vec<u8>, w: u32, h: u32) -> Option<DynamicImage> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for c in &mut pixel[..3] {
                *c = ((u32::from(*c) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    image::RgbaImage::from_raw(w, h, rgba).map(DynamicImage::ImageRgba8)
}

pub(super) struct Imported {
    pub(super) path: String,
    bytes: Arc<[u8]>,
    pub(super) preview: Option<super::objects::Picture>,
    link: String,
}

fn attachment(path: &Path, bytes: Vec<u8>) -> io::Result<Imported> {
    let label = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|s| !s.contains(char::is_control))
        .ok_or_else(|| io::Error::other("Choose a file with a single-line UTF-8 name."))?;
    // Retain a readable basename and keep the path literal in Markdown and
    // tables. The content suffix separates different files with the same name.
    let stem: String = label
        .chars()
        .take(40)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_alphanumeric()))
        .map_or_else(String::new, |s| format!(".{s}"));
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let path = format!("attachments/{stem}-{}{ext}", &digest[..24]);
    // Explicitly note-relative even if another PDF with this name exists
    // under the workspace root.
    let link = super::resources::file_link(label, &format!("./{path}"), false);
    Ok(Imported {
        path,
        bytes: bytes.into(),
        preview: None,
        link,
    })
}

pub(super) fn prepare(inputs: Vec<Input>) -> io::Result<Vec<Imported>> {
    let mut total = 0;
    let mut preview_bytes = 0;
    let mut batch = Vec::new();
    for input in inputs {
        let mut data = match input {
            Input::Bytes(data) => data,
            Input::File(path) => read_file(&path)?,
            Input::Dropped(path) => {
                let meta = fs::symlink_metadata(&path)?;
                if meta.is_dir() {
                    continue;
                }
                if !meta.is_file() {
                    return Err(io::Error::other("Only regular files can be attached."));
                }
                if Input::file(&path).is_none() {
                    let bytes = read_bounded(open_file(&path)?, MAX_BATCH - total)?;
                    total += bytes.len();
                    batch.push(attachment(&path, bytes)?);
                    continue;
                }
                read_file(&path)?
            }
        };
        let (pixels, ext) = if let Some((pixels, format)) = decode(&data, true) {
            (pixels, extension(format))
        } else {
            (
                dib(&data)
                    .or_else(|| vector::decode(&data))
                    .ok_or_else(invalid)?,
                None,
            )
        };
        let ext = if let Some(ext) = ext {
            ext
        } else {
            // Save pasteboard TIFF and accepted vector artwork as portable PNG.
            data.clear();
            pixels
                .write_to(&mut Cursor::new(&mut data), ImageFormat::Png)
                .map_err(|_| invalid())?;
            if data.len() > MAX_BYTES {
                return Err(invalid());
            }
            "png"
        };
        total += data.len();
        if total > MAX_BATCH {
            return Err(io::Error::other(
                "Import fewer files at once (64 MiB maximum).",
            ));
        }
        let hash = format!("{:x}", Sha256::digest(&data));
        let path = format!("attachments/pasted-image-{}.{ext}", &hash[..24]);
        // Avoid decoding the same image again on the input thread when its
        // embed first appears. Keep at most one cache of previews per job.
        let preview = if preview_bytes < super::objects::CACHE_BYTES
            && !batch.iter().any(|img: &Imported| img.path == path)
        {
            let picture = super::objects::Picture::preview(pixels, &data);
            preview_bytes += picture.bytes();
            (preview_bytes <= super::objects::CACHE_BYTES).then_some(picture)
        } else {
            None
        };
        batch.push(Imported {
            link: format!("![]({path})"),
            path,
            bytes: data.into(),
            preview,
        });
    }
    if batch.is_empty() {
        return Err(io::Error::other(
            "Drop files into the editor, or folders into Files.",
        ));
    }
    Ok(batch)
}

/// Immutable attachment bytes can be shared by independent views and a
/// background checkpoint without copying the images or the rendering cache.
#[derive(Clone, Default)]
pub struct Staged(BTreeMap<String, Arc<[u8]>>);

impl Staged {
    pub(super) fn share(&self, name: &str) -> Option<Arc<[u8]>> {
        self.0.get(name).cloned()
    }
    pub(super) fn paths(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub(super) fn insert(&mut self, files: &[Imported]) -> io::Result<String> {
        let mut added = BTreeMap::new();
        let mut links = Vec::new();
        for Imported {
            path, bytes, link, ..
        } in files
        {
            if !self.0.contains_key(path) {
                added.insert(path.clone(), bytes.clone());
            }
            links.push(link.as_str());
        }
        if self.0.len() + added.len() > 512
            || self
                .0
                .values()
                .chain(added.values())
                .map(|b| b.len())
                .sum::<usize>()
                > MAX_STAGED
        {
            return Err(io::Error::other(
                "Attachment limit reached. Save and reopen this note before adding more files.",
            ));
        }
        self.0.append(&mut added);
        Ok(links.join("\n"))
    }

    /// Validate restored entries against the same content-based names that
    /// paste and drop create. A checkpoint cannot supply arbitrary paths.
    pub fn recover(entries: Vec<(String, Arc<[u8]>)>) -> io::Result<Self> {
        if entries.len() > 512 || entries.iter().map(|(_, b)| b.len()).sum::<usize>() > MAX_STAGED {
            return Err(invalid());
        }
        let mut batch = BTreeMap::new();
        for (path, data) in entries {
            let name = path.strip_prefix("attachments/").ok_or_else(invalid)?;
            let base = match name.rsplit_once('.') {
                None => name,
                Some((base, ext))
                    if !ext.is_empty()
                        && ext.len() <= 20
                        && ext.bytes().all(|c| c.is_ascii_alphanumeric()) =>
                {
                    base
                }
                _ => return Err(invalid()),
            };
            let (stem, hash) = base.rsplit_once('-').ok_or_else(invalid)?;
            if stem.is_empty()
                || stem.chars().count() > 40
                || !stem
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
                || data.len() > MAX_BATCH
                || hash != &format!("{:x}", Sha256::digest(&data))[..24]
                || batch.insert(path, data).is_some()
            {
                return Err(invalid());
            }
        }
        Ok(Self(batch))
    }

    pub fn referenced(&self, snapshot: &crate::Snapshot) -> Vec<(String, Arc<[u8]>)> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let source = snapshot.text().to_string();
        // Generated filenames contain only alphanumerics, dots, dashes and
        // underscores. Match whole names in one pass so a surviving .pdfx
        // cannot cause a removed .pdf (or extensionless file) to be saved.
        let mut referenced = BTreeSet::new();
        for (start, prefix) in source.match_indices("attachments/") {
            let tail = &source[start + prefix.len()..];
            let name = tail
                .split(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | '-' | '_'))
                .next()
                .unwrap_or_default();
            let path = &source[start..start + prefix.len() + name.len()];
            if self.0.contains_key(path) {
                referenced.insert(path);
            }
        }
        referenced
            .into_iter()
            .map(|path| (path.to_owned(), self.0[path].clone()))
            .collect()
    }

    pub(super) fn save(&self, note: &Path, snapshot: &crate::Snapshot) -> io::Result<()> {
        let referenced = self.referenced(snapshot);
        if referenced.is_empty() {
            return Ok(());
        }
        let parent = note
            .parent()
            .ok_or_else(|| io::Error::other("Missing note directory"))?
            .canonicalize()?;
        let folder = parent.join("attachments");
        if let Err(e) = fs::create_dir(&folder)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
        if !fs::symlink_metadata(&folder)?.is_dir()
            || folder.canonicalize()?.parent() != Some(&parent)
        {
            return Err(io::Error::other(
                "The attachments directory must be a local folder beside the note.",
            ));
        }
        let mut writes = Vec::new();
        for (name, data) in referenced {
            let path = parent.join(&name);
            match fs::symlink_metadata(&path) {
                Ok(metadata) => {
                    if !metadata.is_file()
                        || metadata.len() != data.len() as u64
                        || read_bounded(open_file(&path)?, data.len())?.as_slice() != data.as_ref()
                    {
                        return Err(io::Error::other(format!(
                            "An unrelated file already exists at {name}. Use Save As to save in another folder."
                        )));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    let mut file = tempfile::NamedTempFile::new_in(&folder)?;
                    file.write_all(&data)?;
                    file.as_file().sync_all()?;
                    writes.push((file, path));
                }
                Err(e) => return Err(e),
            }
        }
        // Preflight every collision and stage all bytes before publishing any.
        for (file, path) in writes {
            file.persist_noclobber(path).map_err(|e| e.error)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn raw_dib_imports_as_portable_png_and_enforces_dimensions() {
        let mut bmp = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(7, 3)
            .write_to(&mut bmp, ImageFormat::Bmp)
            .unwrap();
        let data = &bmp.get_ref()[14..];
        let image = dib(data).unwrap();
        assert_eq!((image.width(), image.height()), (7, 3));
        let imports = prepare(vec![Input::Bytes(data.to_vec())]).unwrap();
        assert!(imports[0].path.ends_with(".png"));
        let mut oversized = data.to_vec();
        oversized[4..8].copy_from_slice(&8193i32.to_le_bytes());
        assert!(dib(&oversized).is_none());
    }

    #[test]
    fn camera_orientation_transforms_pixels_and_preserves_original_jpeg() {
        use image::{ImageEncoder, codecs::jpeg::JpegEncoder};

        // Little-endian TIFF IFD with a single orientation entry (rotate 90°).
        let metadata = b"II*\x00\x08\x00\x00\x00\x01\x00\x12\x01\x03\x00\x01\x00\x00\x00\x06\x00\x00\x00\x00\x00\x00\x00";
        let mut bytes = vec![];
        let mut encoder = JpegEncoder::new_with_quality(&mut bytes, 95);
        encoder.set_exif_metadata(metadata.to_vec()).unwrap();
        let pixels = image::RgbImage::from_fn(24, 8, |x, _| {
            if x < 12 {
                image::Rgb([240, 0, 0])
            } else {
                image::Rgb([0, 0, 240])
            }
        });
        encoder.encode_image(&pixels).unwrap();
        let (rotated, format) = decode(&bytes, false).unwrap();
        assert_eq!(format, ImageFormat::Jpeg);
        let rotated = rotated.to_rgb8();
        assert_eq!(rotated.dimensions(), (8, 24));
        assert!(rotated.get_pixel(4, 4)[0] > 200);
        assert!(rotated.get_pixel(4, 20)[2] > 200);
        let imports = prepare(vec![Input::Bytes(bytes.clone())]).unwrap();
        assert_eq!(imports[0].bytes.as_ref(), bytes);
    }

    #[test]
    fn dropped_documents_stay_private_until_referenced_and_saved() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let other = root.join("other");
        fs::create_dir(&other).unwrap();
        let a = root.join("Guide [1].pdf");
        let b = other.join("Guide [1].pdf");
        fs::write(&a, b"%PDF-1.6").unwrap();
        fs::write(&b, b"%PDF-1.7").unwrap();
        let files = prepare(vec![
            Input::Dropped(a.clone()),
            Input::Dropped(b.clone()),
            Input::Dropped(a.clone()),
        ])
        .unwrap();
        assert_ne!(files[0].path, files[1].path);
        assert_eq!(files[0].path, files[2].path);
        assert!(
            files[0]
                .link
                .starts_with(r"[Guide \[1\]](./attachments/Guide-")
        );
        let mut staged = Staged::default();
        let links = staged.insert(&files).unwrap();
        assert_eq!(links.lines().count(), 3);
        assert_eq!(staged.paths().count(), 2);
        let note = root.join("Note.md");
        let save =
            |text: &str| staged.save(&note, &crate::Session::new("note".into(), text).snapshot());
        save("").unwrap();
        save(&format!("[edited](./{}x)", files[0].path)).unwrap();
        assert!(!root.join("attachments").exists());
        save(&files[1].link).unwrap();
        assert_eq!(fs::read(root.join(&files[1].path)).unwrap(), b"%PDF-1.7");
        assert!(!root.join(&files[0].path).exists());
        save(&links).unwrap();
        save(&links).unwrap();
        assert_eq!(fs::read(root.join(&files[0].path)).unwrap(), b"%PDF-1.6");
        assert_eq!(fs::read(&a).unwrap(), b"%PDF-1.6");
        assert_eq!(fs::read(&b).unwrap(), b"%PDF-1.7");
        fs::write(root.join(&files[1].path), b"unrelated").unwrap();
        assert!(save(&links).is_err());
        assert_eq!(fs::read(root.join(&files[1].path)).unwrap(), b"unrelated");
    }

    #[test]
    fn a_bad_drop_never_produces_a_partial_batch() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join("note.md"), "ok").unwrap();
        fs::write(root.join("broken.png"), "bad").unwrap();
        fs::File::create(root.join("huge.pdf"))
            .unwrap()
            .set_len(MAX_BATCH as u64 + 1)
            .unwrap();
        symlink(root.join("note.md"), root.join("redirect")).unwrap();
        for bad in ["missing.txt", "huge.pdf", "broken.png", "redirect"] {
            assert!(
                prepare(vec![
                    Input::Dropped(root.join("note.md")),
                    Input::Dropped(root.join(bad)),
                ])
                .is_err(),
                "{bad}"
            );
        }
        assert!(prepare(vec![Input::Dropped(root.into())]).is_err());
        assert!(!root.join("attachments").exists());
    }

    fn batch() -> (Staged, String, String) {
        let mut batch = Staged::default();
        let create = |n| {
            let pixels = image::RgbaImage::from_pixel(2, 1, image::Rgba([n, 64, 18, 255]));
            let mut out = Cursor::new(Vec::new());
            pixels.write_to(&mut out, ImageFormat::Png).unwrap();
            Input::Bytes(out.into_inner())
        };
        let images = prepare(vec![create(1), create(2)]).unwrap();
        let text = batch.insert(&images).unwrap();
        let last = batch.0.keys().last().unwrap().clone();
        (batch, text, last)
    }

    #[test]
    fn rejects_invalid_and_oversized_images_before_staging() {
        for data in [
            vec![],
            b"<svg/>".to_vec(),
            b"\x89PNG\r\n\x1a\n".to_vec(),
            vec![0; MAX_BYTES + 1],
        ] {
            assert!(prepare(vec![Input::Bytes(data)]).is_err());
        }
        let folder = tempfile::tempdir().unwrap();
        assert!(read_file(folder.path()).is_err());
        assert!(Input::file(Path::new("x.html")).is_none());
        let big = folder.path().join("wide.png");
        image::RgbaImage::new(8193, 1).save(&big).unwrap();
        assert!(prepare(vec![Input::File(big)]).is_err());
    }

    #[test]
    fn staged_images_never_clobber_files_or_follow_attachment_symlinks() {
        let (batch, text, last) = batch();
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let note = base.join("note.md");
        let files = base.join("attachments");
        let outside = base.join("other");
        fs::create_dir(&outside).unwrap();
        let snapshot = crate::Session::new("note".into(), &text).snapshot();
        symlink(&outside, &files).unwrap();
        assert!(batch.save(&note, &snapshot).is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        fs::remove_file(&files).unwrap();
        fs::create_dir(&files).unwrap();
        let existing = base.join(&last);
        let unrelated = outside.join("private.png");
        fs::write(&unrelated, b"unrelated").unwrap();
        symlink(&unrelated, &existing).unwrap();
        assert!(batch.save(&note, &snapshot).is_err());
        assert_eq!(fs::read(&unrelated).unwrap(), b"unrelated");
        fs::remove_file(&existing).unwrap();
        fs::write(&existing, b"other").unwrap();
        assert!(batch.save(&note, &snapshot).is_err());
        assert_eq!(fs::read(&existing).unwrap(), b"other");
        assert_eq!(fs::read_dir(&files).unwrap().count(), 1);
    }
}
