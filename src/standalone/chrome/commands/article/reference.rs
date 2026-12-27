//! Use canonical registry identifiers only. No metadata or personal browser
//! state is stored in the workspace alongside the downloaded PDF.
use super::{
    Failure, NO_PDF, PDF_LIMIT,
    http::{self, Content},
};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use regex::Regex;
use serde_json::Value;
use std::{io, sync::LazyLock};
use url::Url;

const MAX_CANDIDATES: usize = 5;

#[derive(Debug, PartialEq)]
pub(super) enum Reference {
    Arxiv(String),
    Doi(String),
}

impl Reference {
    pub(super) fn parse(query: &str) -> Option<Self> {
        static DOI: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^10\.[0-9]{4,9}/\S+$").unwrap());
        static ARXIV: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"^((?:[0-9]{4}\.[0-9]{4,5}|[a-z][a-z.-]*/[0-9]{7})(?:v[1-9][0-9]*)?)(?:\.pdf)?$",
            )
            .unwrap()
        });
        if query.len() > 4096 || query.trim().contains(char::is_control) {
            return None;
        }
        let query = query.trim().to_ascii_lowercase();
        let mut raw = query.strip_prefix("doi:").unwrap_or(&query).trim();
        let link;
        let mut require_arxiv = false;
        let mut require_doi = query.starts_with("doi:");
        if raw.starts_with("https://") || raw.starts_with("http://") {
            link = Url::parse(raw).ok()?;
            if !link.username().is_empty() || link.password().is_some() || link.port().is_some() {
                return None;
            }
            let host = link.domain()?;
            raw = match host.strip_prefix("www.").unwrap_or(host) {
                "doi.org" | "dx.doi.org" => {
                    require_doi = true;
                    link.path().strip_prefix('/')?
                }
                "arxiv.org" | "export.arxiv.org" => {
                    let (kind, id) = link.path().strip_prefix('/')?.split_once('/')?;
                    if !matches!(kind, "abs" | "pdf" | "html") {
                        return None;
                    }
                    require_arxiv = true;
                    id.trim_end_matches('/')
                }
                _ => return None,
            };
        }
        if raw.split('%').skip(1).any(|s| {
            !s.as_bytes()
                .get(..2)
                .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit))
        }) {
            return None;
        }
        // A percent-encoded punctuation mark belongs to the identifier.
        // Strip a pasted sentence ending before decoding, never afterward.
        let raw = raw.trim_end_matches(['.', ',', ';']);
        let value = percent_decode_str(raw)
            .decode_utf8()
            .ok()?
            .to_ascii_lowercase();
        let id = value.as_str();
        if id.len() > 512 || id.contains(char::is_control) || (require_doi && !DOI.is_match(id)) {
            return None;
        }
        let arxiv = id
            .strip_prefix("arxiv:")
            .or_else(|| id.strip_prefix("10.48550/arxiv."))
            .unwrap_or(id)
            .trim();
        if let Some(captures) = ARXIV.captures(arxiv) {
            // Keep the entire version suffix, including in the local filename.
            let article = &captures[1];
            if article.len() > 150 {
                return None;
            }
            // The old optional subject class is not part of the archive ID.
            // math.GT/0309136v2 and math/0309136v2 identify one edition.
            if let Some((archive, serial)) = article.split_once('/')
                && let Some((base, subject)) = archive.split_once('.')
                && matches!(base, "math" | "cs" | "nlin" | "q-bio")
                && subject.len() == 2
                && subject.bytes().all(|b| b.is_ascii_alphabetic())
            {
                return Some(Self::Arxiv(format!("{base}/{serial}")));
            }
            return Some(Self::Arxiv(article.to_owned()));
        }
        (!require_arxiv && !id.starts_with("10.48550/arxiv.") && DOI.is_match(id))
            .then(|| Self::Doi(id.to_owned()))
    }

    pub(super) fn pinned(&self) -> bool {
        // Old archive names can contain a literal v, e.g. solv-int/9801001.
        matches!(self, Self::Arxiv(id) if id.rsplit('/').next().is_some_and(|n| n.contains('v')))
    }

    pub(super) fn filename(&self) -> String {
        static INVALID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"[/\\<>:"|?*]+"#).unwrap());
        let (Self::Arxiv(id) | Self::Doi(id)) = self;
        let mut stem = INVALID.replace_all(id, "-").into_owned();
        stem.truncate(stem.floor_char_boundary(150));
        format!("{}.pdf", stem.trim_end_matches('.'))
    }

    pub(super) fn download(
        &self,
        mut get: impl FnMut(&str, Content) -> io::Result<Vec<u8>>,
    ) -> Result<Vec<u8>, Failure> {
        const DOI_PATH: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
            .remove(b'.')
            .remove(b'-')
            .remove(b'_')
            .remove(b'~');
        let mut seen = Vec::new();
        let mut landing = None;
        let doi = match self {
            Self::Arxiv(id) => {
                let url = format!("https://arxiv.org/pdf/{id}");
                let result = get(&url, Content::Pdf).and_then(checked_pdf);
                // The DOI identifies the work and resolves to its latest version.
                // A pinned request may only recover via that version's own page.
                if self.pinned() {
                    return result.map_err(|error| Failure {
                        error: format!("Couldn’t download arXiv:{id}. {error}"),
                        landing: http::provider_url(&format!("https://arxiv.org/abs/{id}")),
                    });
                }
                if let Ok(pdf) = result {
                    return Ok(pdf);
                }
                seen.push(url);
                landing = http::provider_url(&format!("https://arxiv.org/abs/{id}"));
                format!("10.48550/arxiv.{id}")
            }
            Self::Doi(id) => id.clone(),
        };
        let encoded = utf8_percent_encode(&doi, DOI_PATH);
        let resolver = format!("https://doi.org/{encoded}");
        let mut last_error = None;
        for (endpoint, field, page) in [
            (
                "https://api.crossref.org/works/",
                "/message/link",
                "/message/URL",
            ),
            (
                "https://api.datacite.org/dois/",
                "/data/attributes/contentUrl",
                "/data/attributes/url",
            ),
        ] {
            let metadata = match get(&format!("{endpoint}{encoded}"), Content::Registry) {
                Ok(data) => data,
                Err(error) => {
                    last_error = Some(error);
                    continue;
                }
            };
            let Ok(record) = serde_json::from_slice::<Value>(&metadata) else {
                continue;
            };
            // Never use another record's links or landing page. Missing fields
            // remain absent rather than being inferred from a title or a URL.
            if ["/message/DOI", "/data/id", "/data/attributes/doi"]
                .iter()
                .filter_map(|path| record.pointer(path))
                .any(|value| {
                    value
                        .as_str()
                        .is_none_or(|id| !id.eq_ignore_ascii_case(&doi))
                })
            {
                continue;
            }
            if landing.is_none() {
                landing = record
                    .pointer(page)
                    .and_then(Value::as_str)
                    .and_then(http::provider_url)
                    .or_else(|| http::provider_url(&resolver));
            }
            let Some(links) = record.pointer(field).and_then(Value::as_array) else {
                continue;
            };
            for link in links {
                if seen.len() >= MAX_CANDIDATES {
                    break;
                }
                let candidate = if field == "/message/link" {
                    if !link["content-type"]
                        .as_str()
                        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/pdf"))
                    {
                        continue;
                    }
                    link["URL"].as_str()
                } else {
                    link.as_str()
                };
                let Some(url) = candidate.and_then(http::provider_url) else {
                    continue;
                };
                if seen.iter().any(|s| s == url.as_str()) {
                    continue;
                }
                seen.push(url.to_string());
                if let Ok(pdf) = get(url.as_str(), Content::Pdf).and_then(checked_pdf) {
                    return Ok(pdf);
                }
            }
        }
        // Some registries are only reachable through the DOI resolver. A
        // bounded successful lookup confirms a usable manual recovery link.
        if landing.is_none() {
            match get(&resolver, Content::Resolver) {
                Ok(_) => landing = http::provider_url(&resolver),
                Err(error) => last_error = Some(error),
            }
        }
        let error = if landing.is_none()
            && let Some(error) = last_error
        {
            error.to_string()
        } else {
            NO_PDF.to_owned()
        };
        Err(Failure { error, landing })
    }
}

pub(super) fn checked_pdf(bytes: Vec<u8>) -> io::Result<Vec<u8>> {
    if bytes.len() <= PDF_LIMIT
        && bytes.starts_with(b"%PDF-")
        && let Ok(doc) = lopdf::Document::load_mem_with_options(
            &bytes,
            lopdf::LoadOptions::with_max_decompressed_size(PDF_LIMIT),
        )
        && !doc.is_encrypted()
        && (1..=20_000).contains(&doc.page_iter().take(20_001).count())
    {
        return Ok(bytes);
    }
    Err(io::Error::other(NO_PDF))
}
