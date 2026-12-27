//! Reuse Files' guarded publication for both data sources. Local copies use
//! the reader's bounded file probe, so protected PDFs remain byte-identical.
use super::*;
use std::{collections::HashSet, io::Read};

pub(super) struct Batch {
    pub notice: Option<Notice>,
    pub error: Option<String>,
}

// Cap aggregate reads across same-size candidates, including sparse suffixes.
const COMPARE_LIMIT: usize = 512 * 1024 * 1024;

struct Receipt {
    source: pdf::Source,
    added: bool,
}

// A stable name is a hint, never proof of identity. An annotated or revised
// copy must survive intact, even if it is the same size as the new download.
fn existing(
    folder: &Folder,
    name: &str,
    data: &[u8],
    transfer: &Transfer,
) -> io::Result<Option<pdf::Source>> {
    let mut matched: Option<pdf::Source> = None;
    let mut remaining = COMPARE_LIMIT;
    let mut buffer = vec![0; 64 * 1024];
    for path in folder.article_copies(name)? {
        transfer.check()?;
        let path = path?;
        let Ok(mut file) = folder.regular(&path) else {
            // A directory or symlink still reserves its name during publication.
            continue;
        };
        let before = file.metadata()?;
        if before.len() != data.len() as u64 {
            continue;
        }
        let mut same = true;
        for chunk in data.chunks(buffer.len()) {
            transfer.check()?;
            remaining = remaining.checked_sub(chunk.len()).ok_or_else(|| {
                io::Error::other("Too many similar PDFs to compare. Check the copies in Files.")
            })?;
            let slice = &mut buffer[..chunk.len()];
            file.read_exact(slice)?;
            if slice != chunk {
                same = false;
                break;
            }
        }
        if !same {
            continue;
        }
        let source = pdf::Source::probe(folder.path.join(&path), folder.regular(&path)?)?;
        if source.stamp != disk::Stamp::of(&before) {
            return Err(io::Error::other(
                "A PDF changed during comparison. Retry the import.",
            ));
        }
        if let Some(first) = matched {
            return Err(io::Error::other(format!(
                "Identical PDFs already exist. Choose {} or {} in Files.",
                first.path.file_name().unwrap_or_default().to_string_lossy(),
                path.display(),
            )));
        }
        matched = Some(source);
    }
    Ok(matched)
}

fn publish(
    folder: &Folder,
    name: String,
    data: Vec<u8>,
    transfer: &Transfer,
) -> io::Result<Receipt> {
    transfer.check()?;
    if let Some(source) = existing(folder, &name, &data, transfer)? {
        folder.check()?;
        source.validate()?;
        return Ok(Receipt {
            source,
            added: false,
        });
    }
    transfer.check()?;
    let published = folder.import_article_pdf(name, data, || transfer.check())?;
    Ok(Receipt {
        source: published_source(folder, published)?,
        added: true,
    })
}

// A writer can replace the content in place as soon as the PDF appears
// in Files. A rename may change ctime, but length and mtime must survive.
pub(super) fn published_source(
    folder: &Folder,
    (path, staged): (PathBuf, disk::Stamp),
) -> io::Result<pdf::Source> {
    let source = pdf::Source::probe(folder.path.join(&path), folder.regular(&path)?)?;
    if !source.stamp.same_revision(staged) {
        return Err(io::Error::other(
            "The imported PDF changed before opening. Check Files.",
        ));
    }
    folder.check()?;
    Ok(source)
}

fn copy(folder: &Folder, path: &Path, transfer: &Transfer) -> io::Result<Receipt> {
    let invalid = || io::Error::other(LOCAL);
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(invalid)?;
    if !path.is_absolute() || !pdf::is_pdf(path) || name.starts_with('.') {
        return Err(invalid());
    }
    let from = Folder::open(path.parent().ok_or_else(invalid)?)?;
    let file = from.regular(Path::new(name))?;
    let source = pdf::Source::probe(from.path.join(name), file)?;
    let data = source.read()?;
    from.check()?;
    publish(folder, name.to_owned(), data, transfer)
}

impl Batch {
    pub(super) fn download(
        folder: &Folder,
        id: &Reference,
        data: Vec<u8>,
        transfer: &Transfer,
    ) -> io::Result<Self> {
        let Receipt { source, added } = publish(folder, id.filename(), data, transfer)?;
        let name = source
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let (title, message) = if added {
            (
                "PDF downloaded",
                format!("{name} was added to this workspace."),
            )
        } else {
            ("Already in workspace", format!("{name} matches exactly."))
        };
        Ok(Self {
            error: None,
            notice: Some(Notice {
                id: Uuid::new_v4(),
                title,
                message,
                source: Some(source),
            }),
        })
    }

    pub(super) fn copy(folder: &Folder, paths: Vec<PathBuf>, transfer: &Transfer) -> Self {
        let mut unique = HashSet::new();
        let mut added = 0;
        let mut single = None;
        let mut errors = Vec::new();
        for path in paths {
            if transfer.cancelled() {
                break;
            }
            match copy(folder, &path, transfer) {
                Ok(receipt) => {
                    if unique.insert(receipt.source.path.clone()) {
                        added += usize::from(receipt.added);
                        single = (unique.len() == 1).then_some(receipt.source);
                    }
                }
                Err(error) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    errors.push(format!("{name} — {error}"));
                }
            }
        }
        let reused = unique.len() - added;
        let plural = if added == 1 { "" } else { "s" };
        let (title, message) = if added == 0 {
            let message = if let Some(source) = &single {
                let name = source
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                format!("{name} matches exactly.")
            } else {
                format!("{reused} PDFs match exactly.")
            };
            ("Already in workspace", message)
        } else if reused == 0 {
            (
                "PDFs imported",
                format!("{added} PDF{plural} added to this workspace."),
            )
        } else {
            (
                "PDFs imported",
                format!("{added} added, {reused} already here"),
            )
        };
        Self {
            notice: (!unique.is_empty()).then(|| Notice {
                id: Uuid::new_v4(),
                title,
                message,
                source: single,
            }),
            error: (!errors.is_empty()).then(|| errors.join("\n")),
        }
    }
}
