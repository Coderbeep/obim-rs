use super::{Batch, Folder, METADATA_LIMIT, NO_PDF, Reference, Transfer, http, reference};
use crate::standalone::pdf::fixture;
use http::Content;
use std::fs;
use std::{io, path::PathBuf};
use url::Url;

#[test]
fn accepts_identifiers_and_canonical_provider_links_only() {
    for query in [
        "1706.03762",
        "https://arxiv.org/abs/1706.03762",
        "https://doi.org/10.48550/arXiv.1706.03762",
    ] {
        let reference = Reference::parse(query).unwrap();
        assert_eq!(reference, Reference::Arxiv("1706.03762".into()));
        assert_eq!(reference.filename(), "1706.03762.pdf");
    }
    for query in [
        "arXiv:1706.03762v2",
        "https://arxiv.org/html/1706.03762v2",
        "https://export.arxiv.org/pdf/1706.03762v2.pdf?download=1",
        "https://doi.org/10.48550/arXiv.1706.03762v2",
    ] {
        let reference = Reference::parse(query).unwrap();
        assert_eq!(reference, Reference::Arxiv("1706.03762v2".into()));
        assert_eq!(reference.filename(), "1706.03762v2.pdf");
        assert!(reference.pinned());
    }
    assert_eq!(
        Reference::parse("math.GT/0309136v2").unwrap().filename(),
        "math-0309136v2.pdf"
    );
    assert_eq!(
        Reference::parse("math.GT/0309136v2"),
        Reference::parse("https://arxiv.org/pdf/math/0309136v2")
    );
    assert_eq!(
        Reference::parse("https://doi.org/10.5555/Appendix%2E"),
        Some(Reference::Doi("10.5555/appendix.".into()))
    );
    assert!(!Reference::parse("solv-int/9801001").unwrap().pinned());
    for query in [
        "10.1000/aBc",
        "doi: 10.1000/ABC.",
        "http://dx.doi.org/10.1000%2FABC",
    ] {
        let reference = Reference::parse(query).unwrap();
        assert_eq!(reference, Reference::Doi("10.1000/abc".into()));
        assert_eq!(reference.filename(), "10.1000-abc.pdf");
    }
    for invalid in [
        "",
        "not a DOI",
        "1706.03762v0",
        "https://arxiv.org/abs/1706.03762v",
        "10.48550/arXiv.1706.03762v0",
        "10.1234/has space",
        "10.1234/%00",
        "10.1234/%zz",
        "10.1234/%A",
        "https://doi.org/1706.03762",
        "doi:1706.03762",
        "10.12/abc",
        "https://host.example/a.pdf",
        "https://arxiv.org.evil.example/pdf/1706.03762",
        "https://user@arxiv.org/abs/1706.03762",
        "https://arxiv.org:8080/abs/1706.03762",
        "file:///tmp/x",
        "https://arxiv.org/abs/10.1234/foo",
    ] {
        assert!(Reference::parse(invalid).is_none(), "{invalid}");
    }
}

#[test]
fn looks_up_doi_in_registry_order_and_only_accepts_a_readable_pdf() {
    let reference = Reference::parse("10.5555/field?x=1").unwrap();
    let pdf = fixture::document("Paper", 2, false);
    let mut calls = Vec::new();
    let result = reference.download(|url, limit| {
        calls.push(url.to_owned());
        if url.starts_with("https://api.crossref.org/works/") {
            assert_eq!(limit, Content::Registry);
            return Ok(br#"{"message":{"link":[{"content-type":"text/xml","URL":"https://publisher.test/xml"},{"content-type":"application/pdf","URL":"http://publisher.test/paper"}]}}"#.to_vec());
        }
        if url.starts_with("https://api.datacite.org/dois/") {
            assert_eq!(limit, Content::Registry);
            return Ok(br#"{"data":{"attributes":{"contentUrl":["https://repository.test/file"]}}}"#.to_vec());
        }
        assert_eq!(limit, Content::Pdf);
        match url {
            "https://publisher.test/paper" => Ok(b"%PDF-1.7\ntruncated".to_vec()),
            "https://repository.test/file" => Ok(pdf.clone()),
            _ => panic!("unexpected URL {url}"),
        }
    }).unwrap();
    assert_eq!(result, pdf);
    assert_eq!(calls.len(), 4);
    assert!(calls[0].ends_with("10.5555%2Ffield%3Fx%3D1"));
    assert!(reference::checked_pdf(b"<html>not a PDF</html>".to_vec()).is_err());
    let arxiv = Reference::parse("1706.03762").unwrap();
    let mut urls = Vec::new();
    let failure = arxiv
        .download(|url, _| {
            urls.push(url.to_owned());
            Err(io::Error::other("offline"))
        })
        .unwrap_err();
    assert_eq!(urls[0], "https://arxiv.org/pdf/1706.03762");
    assert!(urls[1].ends_with("10.48550%2Farxiv.1706.03762"));
    assert_eq!(
        failure.landing.unwrap().as_str(),
        "https://arxiv.org/abs/1706.03762"
    );
}

#[test]
fn preserves_occupied_names_companions_and_replaced_roots() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    fs::create_dir(&root).unwrap();
    let folder = Folder::open(&root).unwrap();
    let id = Reference::parse("10.1234/a").unwrap();
    fs::write(root.join(id.filename()), b"original").unwrap();
    fs::create_dir(root.join("10.1234-a 1.pdf.notes")).unwrap();
    std::os::unix::fs::symlink(root.join(id.filename()), root.join("10.1234-a 2.pdf")).unwrap();
    let pdf = fixture::document("Paper", 1, false);
    let result = Batch::download(&folder, &id, pdf.clone(), &Transfer::default()).unwrap();
    let notice = result.notice.unwrap();
    let source = notice.source.unwrap();
    let path = PathBuf::from("10.1234-a 3.pdf");
    assert_eq!(source.path, folder.path.join(&path));
    assert_eq!(
        notice.message,
        "10.1234-a 3.pdf was added to this workspace."
    );
    assert_eq!(source.read().unwrap(), pdf);
    assert_eq!(fs::read(root.join(id.filename())).unwrap(), b"original");
    fs::rename(&root, dir.path().join("old")).unwrap();
    fs::create_dir(&root).unwrap();
    assert!(Batch::download(&folder, &id, pdf, &Transfer::default()).is_err());
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}

#[test]
fn metadata_urls_are_bounded_and_only_public_https_pages_are_offered() {
    let reference = Reference::parse("10.5555/a/:*?|b").unwrap();
    assert_eq!(reference.filename(), "10.5555-a-b.pdf");
    for url in [
        "file:///tmp/p.pdf",
        "https://user:pass@publisher.test/page",
        "https://publisher.test:8443/",
        "https://127.0.0.1/page",
        "https://[::1]/page",
        "https://p.local/a",
        "https://p.localhost/a",
        "https://bad.test/\nunsafe",
    ] {
        assert!(http::provider_url(url).is_none(), "{url}");
    }
    assert!(http::provider_url(&format!("https://example.org/{}", "a".repeat(4096))).is_none());
    let mut pdfs = Vec::new();
    let failure = reference.download(|url, content| {
        match content {
            Content::Registry if url.contains("crossref") =>
                Ok(br#"{"message":{"URL":"http://publisher.test/study","link":[
                    "https://ignored.test/invalid",
                    {"content-type":"application/pdf","URL":"file:///tmp/path"},
                    {"content-type":"application/pdf","URL":"https://127.0.0.1/r"},
                    {"content-type":"application/pdf","URL":"HTTP://publisher.test/p"},
                    {"content-type":"application/pdf","URL":"https://publisher.test/p"}
                ]}}"#.to_vec()),
            Content::Registry =>
                Ok(br#"{"data":{"attributes":{"url":"https://other.test/record","contentUrl":[
                    {"URL":"https://ignored.test/invalid","content-type":"application/pdf"},
                    "https://publisher.test/p","https://publisher.test/2","https://publisher.test/3",
                    "https://publisher.test/4","https://publisher.test/5","https://publisher.test/6"
                ]}}}"#.to_vec()),
            Content::Pdf => {
                pdfs.push(url.to_owned());
                Ok(b"<html>not a PDF</html>".to_vec())
            }
            Content::Resolver => panic!("a record is available"),
        }
    }).unwrap_err();
    assert_eq!(pdfs.len(), 5);
    assert_eq!(pdfs[0], "https://publisher.test/p");
    assert_eq!(pdfs[4], "https://publisher.test/5");
    assert_eq!(failure.error, NO_PDF);
    assert_eq!(
        failure.landing.unwrap().as_str(),
        "https://publisher.test/study"
    );
}

#[test]
fn resolver_fallback_is_bounded_and_offline_errors_have_no_unverified_page() {
    for mode in ["resolver", "offline", "datacite", "private"] {
        let reference = Reference::parse("10.3456/ABC").unwrap();
        let mut calls = Vec::new();
        let failure = reference
            .download(|url, content| {
                assert_eq!(content.limit(), METADATA_LIMIT);
                calls.push(url.to_owned());
                if url.contains("datacite") && mode == "datacite" {
                    return Ok(
                        br#"{"data":{"attributes":{"url":"https://library.test/page"}}}"#.to_vec(),
                    );
                }
                if url.contains("crossref") && mode == "private" {
                    return Ok(br#"{"message":{"URL":"https://localhost/article"}}"#.to_vec());
                }
                if content == Content::Resolver && mode == "resolver" {
                    assert_eq!(url, "https://doi.org/10.3456%2Fabc");
                    return Ok(b"{}".to_vec());
                }
                Err(io::Error::other("offline"))
            })
            .unwrap_err();
        let expected = match mode {
            "offline" => None,
            "datacite" => Some("https://library.test/page"),
            _ => Some("https://doi.org/10.3456%2Fabc"),
        };
        assert_eq!(failure.landing.as_ref().map(Url::as_str), expected);
        if mode == "offline" {
            assert_eq!(failure.error, "offline");
        }
        assert_eq!(
            calls.len(),
            if matches!(mode, "resolver" | "offline") {
                3
            } else {
                2
            }
        );
    }
}

#[test]
fn local_copies_preserve_source_bytes_and_reject_links_directories_and_changed_roots() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("workspace");
    fs::create_dir(&target).unwrap();
    let source = dir.path().join("Study.PDF");
    let link = dir.path().join("link.pdf");
    let directory = dir.path().join("directory.pdf");
    let invalid = dir.path().join("error.pdf");
    let bytes = fixture::document("Study", 1, false);
    fs::write(&source, &bytes).unwrap();
    fs::write(&invalid, b"not a pdf").unwrap();
    fs::create_dir(&directory).unwrap();
    std::os::unix::fs::symlink(&source, &link).unwrap();
    fs::write(target.join("Study.PDF"), b"keep").unwrap();
    let folder = Folder::open(&target).unwrap();
    let batch = Batch::copy(
        &folder,
        vec![link, directory, source.clone(), invalid],
        &Transfer::default(),
    );
    let message = batch.error.unwrap();
    for name in ["link.pdf", "directory.pdf", "error.pdf"] {
        assert!(message.contains(name));
    }
    let notice = batch.notice.unwrap();
    assert_eq!(notice.message, "1 PDF added to this workspace.");
    let saved = notice.source.unwrap();
    assert_eq!(saved.path.file_name().unwrap(), "Study 1.PDF");
    assert_eq!(saved.read().unwrap(), bytes);
    assert_eq!(fs::read(target.join("Study.PDF")).unwrap(), b"keep");
    assert_eq!(fs::read(&source).unwrap(), bytes);
    fs::rename(&target, dir.path().join("old")).unwrap();
    fs::create_dir(&target).unwrap();
    let failed = Batch::copy(&folder, vec![source], &Transfer::default());
    assert!(failed.notice.is_none() && failed.error.is_some());
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}

#[test]
fn pinned_arxiv_failure_never_falls_back_to_the_latest_edition() {
    for id in ["2501.12345v12", "hep-th/9901001v3"] {
        let reference = Reference::parse(&format!("arXiv:{id}")).unwrap();
        let mut calls = 0;
        let failure = reference
            .download(|url, kind| {
                calls += 1;
                assert_eq!(kind, Content::Pdf);
                assert_eq!(url, format!("https://arxiv.org/pdf/{id}"));
                Ok(b"Wrong edition unavailable".to_vec())
            })
            .unwrap_err();
        assert_eq!(calls, 1);
        assert!(failure.error.contains(id));
        assert_eq!(
            failure.landing.unwrap().as_str(),
            format!("https://arxiv.org/abs/{id}")
        );
    }
}

#[test]
fn mismatched_registry_records_supply_neither_pdf_nor_recovery_links() {
    let reference = Reference::parse("10.5555/correct").unwrap();
    let failure = reference
        .download(|url, kind| match kind {
            Content::Registry if url.contains("crossref") => Ok(br#"{"message":{
            "DOI":"10.5555/other","URL":"https://provider.test/other",
            "link":[{"content-type":"application/pdf","URL":"https://provider.test/other.pdf"}]
        }}"#
            .to_vec()),
            Content::Registry => Ok(br#"{"data":{"id":"10.5555/correct","attributes":{
            "doi":"10.5555/other","url":"https://provider.test/other",
            "contentUrl":["https://provider.test/other.pdf"]
        }}}"#
                .to_vec()),
            Content::Pdf => panic!("a different DOI's public link was followed"),
            Content::Resolver => Err(io::Error::other("offline")),
        })
        .unwrap_err();
    assert!(failure.landing.is_none());
}

#[test]
fn aliases_reuse_verified_bytes_and_keep_distinct_versions_even_with_matching_text() {
    let dir = tempfile::tempdir().unwrap();
    let folder = Folder::open(dir.path()).unwrap();
    let transfer = Transfer::default();
    let bytes = fixture::document("Positive", 1, false);
    let revised = fixture::document("Negative", 1, false);
    assert_eq!(bytes.len(), revised.len());
    let download = |query: &str, data: &[u8]| {
        let id = Reference::parse(query).unwrap();
        let fetched = id.download(|_, _| Ok(data.to_vec())).unwrap();
        Batch::download(&folder, &id, fetched, &transfer)
            .unwrap()
            .notice
            .unwrap()
    };
    let original = download("arXiv:2501.12345v1", &bytes).source.unwrap();
    let notes = folder.path.join("2501.12345v1.pdf.notes");
    fs::create_dir(&notes).unwrap();
    let editable = "---\nauthor: User correction\n---\nDraft interpretation\n";
    fs::write(notes.join("Reading.md"), editable).unwrap();
    let again = download("https://arxiv.org/pdf/2501.12345v1.pdf", &bytes);
    assert_eq!(again.title, "Already in workspace");
    assert_eq!(again.source, Some(original.clone()));
    let other = download("2501.12345v2", &bytes).source.unwrap();
    assert_eq!(other.path, folder.path.join("2501.12345v2.pdf"));
    assert_eq!(
        fs::read_to_string(notes.join("Reading.md")).unwrap(),
        editable
    );
    assert_eq!(original.read().unwrap(), bytes);
    let first = Reference::parse("doi:10.5555/Study").unwrap();
    let retry = Reference::parse("https://dx.doi.org/10.5555%2FSTUDY").unwrap();
    let distinct = Batch::download(&folder, &first, bytes.clone(), &transfer)
        .unwrap()
        .notice
        .unwrap();
    let newer = Batch::download(&folder, &retry, revised.clone(), &transfer)
        .unwrap()
        .notice
        .unwrap();
    assert_ne!(distinct.source, newer.source);
    assert_eq!(
        newer.source.as_ref().unwrap().path,
        folder.path.join("10.5555-study 1.pdf")
    );
    assert_eq!(distinct.source.as_ref().unwrap().read().unwrap(), bytes);
    let same = Batch::download(&folder, &first, revised, &transfer)
        .unwrap()
        .notice
        .unwrap();
    assert_eq!(same.source, newer.source);
    assert_eq!(same.title, "Already in workspace");
    assert!(!folder.path.join("10.5555-study 2.pdf").exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 5);
}

#[test]
fn local_retries_find_numbered_copies_and_never_choose_between_companions() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("workspace");
    fs::create_dir(&target).unwrap();
    let folder = Folder::open(&target).unwrap();
    let path = dir.path().join("Study.pdf");
    let bytes = fixture::document("No metadata", 1, false);
    fs::write(&path, &bytes).unwrap();
    fs::write(target.join("Study 8.pdf"), &bytes).unwrap();
    fs::write(target.join("Study 07.pdf"), &bytes).unwrap();
    fs::write(target.join("Unrelated.pdf"), &bytes).unwrap();
    std::os::unix::fs::symlink(&path, target.join("Study 9.pdf")).unwrap();
    let retry = || Batch::copy(&folder, vec![path.clone()], &Transfer::default());
    let existing = retry().notice.unwrap();
    assert_eq!(existing.title, "Already in workspace");
    assert_eq!(
        existing.source.unwrap().path,
        folder.path.join("Study 8.pdf")
    );
    fs::write(target.join("Study 12.pdf"), &bytes).unwrap();
    let ambiguous = retry();
    assert!(ambiguous.notice.is_none());
    let message = ambiguous.error.unwrap();
    assert!(message.contains("Study 8.pdf") && message.contains("Study 12.pdf"));
    assert!(!target.join("Study.pdf").exists());
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn retrying_a_partial_local_batch_only_adds_the_missing_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("workspace");
    fs::create_dir(&target).unwrap();
    let folder = Folder::open(&target).unwrap();
    let first = dir.path().join("A.pdf");
    let second = dir.path().join("B.pdf");
    let bytes = fixture::document("For", 1, false);
    fs::write(&first, &bytes).unwrap();
    let retry = || {
        Batch::copy(
            &folder,
            vec![first.clone(), second.clone()],
            &Transfer::default(),
        )
    };
    let partial = retry();
    assert!(partial.error.unwrap().contains("B.pdf"));
    let original = partial.notice.unwrap().source.unwrap();
    fs::write(&second, fixture::document("Against", 1, false)).unwrap();
    let completed = retry();
    assert!(completed.error.is_none());
    let notice = completed.notice.unwrap();
    assert_eq!(notice.message, "1 added, 1 already here");
    assert!(notice.source.is_none());
    assert_eq!(original.read().unwrap(), bytes);
    assert_eq!(fs::read_dir(&target).unwrap().count(), 2);
    assert_eq!(
        fs::read(target.join("B.pdf")).unwrap(),
        fs::read(second).unwrap()
    );
}

#[test]
fn article_checks_the_staged_revision_before_issuing_a_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let folder = Folder::open(dir.path()).unwrap();
    let initial = fixture::document("First", 1, false);
    let published = folder
        .import_article_pdf("Review.pdf".into(), initial, || Ok(()))
        .unwrap();
    let source = super::import::published_source(&folder, published.clone()).unwrap();
    let replacement = fixture::document("Externally revised", 2, false);
    fs::write(&source.path, &replacement).unwrap();
    let current = crate::standalone::disk::Stamp::current(&source.path).unwrap();
    assert!(current.same_identity(published.1));
    assert!(super::import::published_source(&folder, published).is_err());
    assert_eq!(fs::read(&source.path).unwrap(), replacement);
}

#[test]
fn cancelled_import_leaves_no_pdf_or_private_stage() {
    let dir = tempfile::tempdir().unwrap();
    let folder = Folder::open(dir.path()).unwrap();
    let transfer = Transfer::default();
    let bytes = fixture::document("Study", 1, false);
    let id = Reference::parse("2501.12345v2").unwrap();
    let aborted = folder.import_article_pdf(id.filename(), bytes.clone(), || {
        transfer.cancel();
        transfer.check()
    });
    assert_eq!(aborted.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert!(Batch::download(&folder, &id, bytes, &transfer).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[cfg(feature = "markdown-check")]
mod interaction;
