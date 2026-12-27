//! Registry links and every redirect are untrusted. Resolve first, then pin
//! the checked public addresses for this single HTTPS hop. curl never follows
//! redirects itself, inherits proxies or reads a user's curl configuration.
use crate::standalone::public_http;
#[cfg(test)]
use crate::standalone::public_http::public;
use std::{
    io,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use url::Url;

const TIMEOUT: &str = "The article download timed out. Check your connection and try again.";
const UNSAFE: &str = "The article provider did not supply a public HTTPS address.";
const UNAVAILABLE: &str = "Couldn’t download the article. Check your connection and try again.";
const REDIRECTS: usize = 5;
const TRAILER: usize = 8192;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Content {
    Registry,
    Resolver,
    Pdf,
}

impl Content {
    pub(super) fn limit(self) -> usize {
        match self {
            Self::Registry | Self::Resolver => super::METADATA_LIMIT,
            Self::Pdf => super::PDF_LIMIT,
        }
    }

    fn header(self) -> &'static str {
        match self {
            Self::Registry => "Accept: application/json",
            Self::Resolver => "Accept: application/vnd.citationstyles.csl+json",
            Self::Pdf => "Accept: application/pdf",
        }
    }
}

fn host(url: &Url) -> io::Result<&str> {
    let host = url.domain().ok_or_else(|| io::Error::other(UNSAFE))?;
    if url.scheme() != "https"
        || url.as_str().len() > 4096
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || !public_http::domain(host)
    {
        return Err(io::Error::other(UNSAFE));
    }
    Ok(host)
}

/// A registry may still advertise HTTP. Upgrade that initial address only.
/// The download transport rechecks every redirect and pins public DNS answers.
pub(super) fn provider_url(input: &str) -> Option<Url> {
    let input = input.trim();
    if input.len() > 4096 || input.contains(char::is_control) || input.contains('\\') {
        return None;
    }
    let mut url = Url::parse(input).ok()?;
    if url.scheme() == "http" {
        url.set_scheme("https").ok()?;
    }
    host(&url).ok()?;
    Some(url)
}

/// Only a deliberate Open article page action may launch the user's browser.
/// Keep non-HTTPS and private destinations out of the system URL handler too.
pub(super) fn open_page(url: &Url) -> io::Result<()> {
    let answers = public_http::resolve(
        host(url)?,
        443,
        Instant::now() + Duration::from_secs(5),
        || false,
    )?;
    public_http::pins(&answers).ok_or_else(|| io::Error::other(UNSAFE))?;
    let status = Command::new("/usr/bin/open")
        .arg(url.as_str())
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(io::Error::other(
            "Couldn’t open the article page. Try again.",
        ));
    }
    Ok(())
}

fn request(
    url: &Url,
    content: Content,
    deadline: Instant,
    transfer: &public_http::Transfer,
) -> io::Result<Vec<u8>> {
    transfer.check()?;
    let limit = content.limit();
    let host = url.domain().ok_or_else(|| io::Error::other(UNSAFE))?;
    if Instant::now() >= deadline {
        return Err(io::Error::other(TIMEOUT));
    }
    let answers =
        public_http::resolve(host, 443, deadline, || transfer.cancelled()).map_err(|e| {
            if e.kind() == io::ErrorKind::TimedOut {
                io::Error::other(TIMEOUT)
            } else {
                e
            }
        })?;
    let pins = public_http::pins(&answers).ok_or_else(|| io::Error::other(UNSAFE))?;
    let seconds = deadline
        .saturating_duration_since(Instant::now())
        .as_secs()
        .min(15);
    if seconds == 0 {
        return Err(io::Error::other(TIMEOUT));
    }
    let accept = content.header();
    let mut command = public_http::curl();
    command
        .args(["--proto", "=https", "--header", accept])
        .arg("--max-time")
        .arg(seconds.to_string())
        .arg("--resolve")
        .arg(format!("{host}:443:{pins}"))
        .arg("--max-filesize")
        .arg(limit.to_string())
        .args(["--write-out", "\n%{http_code}\n%{redirect_url}"]);
    let (status, bytes) = transfer.read(command, url, limit + TRAILER)?;
    match status.code() {
        Some(0) => Ok(bytes),
        Some(28) => Err(io::Error::other(TIMEOUT)),
        Some(63) => Err(io::Error::other(
            "The article exceeds the download size limit.",
        )),
        _ => Err(io::Error::other(UNAVAILABLE)),
    }
}

pub(super) fn get(
    input: &str,
    content: Content,
    deadline: Instant,
    transfer: &public_http::Transfer,
) -> io::Result<Vec<u8>> {
    follow(input, content.limit(), |url| {
        request(url, content, deadline, transfer)
    })
}

fn follow(
    input: &str,
    limit: usize,
    mut fetch: impl FnMut(&Url) -> io::Result<Vec<u8>>,
) -> io::Result<Vec<u8>> {
    let mut url = Url::parse(input).map_err(|_| io::Error::other(UNSAFE))?;
    let pinned = super::Reference::parse(input).filter(super::Reference::pinned);
    for _ in 0..=REDIRECTS {
        host(&url)?;
        if let Some(expected) = &pinned
            && (!url.path().starts_with("/pdf/")
                || super::Reference::parse(url.as_str()).as_ref() != Some(expected))
        {
            return Err(io::Error::other(
                "The provider redirected to a different article or version.",
            ));
        }
        let mut bytes = fetch(&url)?;
        // Split from the end. Nothing inside the binary body is a header.
        let mut chunks = bytes.rsplitn(3, |&b| b == b'\n');
        let location = chunks.next().unwrap();
        let code = chunks
            .next()
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|s| s.parse::<u16>().ok());
        let len = chunks
            .next()
            .ok_or_else(|| io::Error::other(UNAVAILABLE))?
            .len();
        if len > limit {
            return Err(io::Error::other(
                "The article exceeds the download size limit.",
            ));
        }
        match code {
            Some(200) => {
                bytes.truncate(len);
                return Ok(bytes);
            }
            Some(301 | 302 | 303 | 307 | 308) if !location.is_empty() => {
                url = std::str::from_utf8(location)
                    .ok()
                    .and_then(|s| url.join(s).ok())
                    .ok_or_else(|| io::Error::other(UNSAFE))?;
            }
            Some(404) => return Err(io::Error::other(super::NO_PDF)),
            _ => return Err(io::Error::other(UNAVAILABLE)),
        }
    }
    Err(io::Error::other(
        "The article provider redirected too many times.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_redirects_before_fetching_and_bounds_the_body() {
        let start = "https://arxiv.org/pdf/1706.03762";
        for blocked in [
            "http://arxiv.org/x",
            "file:///tmp/x",
            "https://127.0.0.1/x",
            "https://[::1]/x",
            "https://u:p@host.org/x",
            "https://host.org:8443/x",
            "https://papers.local/x",
            "https://-invalid.domain/x",
            "https://invalid..domain/x",
        ] {
            let mut calls = 0;
            assert!(
                follow(start, 32, |_| {
                    calls += 1;
                    Ok(format!("\n302\n{blocked}").into_bytes())
                })
                .is_err()
            );
            assert_eq!(calls, 1, "{blocked}");
        }
        let mut calls = 0;
        assert!(
            follow(start, 32, |_| {
                calls += 1;
                Ok(b"\n307\n/again".to_vec())
            })
            .is_err()
        );
        assert_eq!(calls, REDIRECTS + 1);
        assert!(follow(start, 3, |_| Ok(b"body\n200\n".to_vec())).is_err());
        let body = follow(start, 4, |url| {
            Ok(if url.path() == "/paper" {
                b"body\n200\n".to_vec()
            } else {
                b"\n302\n/paper".to_vec()
            })
        })
        .unwrap();
        assert_eq!(body, b"body");
    }

    #[test]
    fn pinned_pdf_redirects_must_still_identify_the_requested_version() {
        let start = "https://arxiv.org/pdf/2501.12345v2";
        for blocked in [
            "/pdf/2501.12345",
            "/pdf/2501.12345v1",
            "/pdf/2501.00001v2",
            "/abs/2501.12345v2",
            "https://publisher.test/pdf/2501.12345v2",
        ] {
            let mut calls = 0;
            assert!(
                follow(start, 32, |_| {
                    calls += 1;
                    Ok(format!("\n302\n{blocked}").into_bytes())
                })
                .is_err()
            );
            assert_eq!(calls, 1, "{blocked}");
        }
        let body = follow(start, 32, |url| {
            Ok(if url.path().ends_with(".pdf") {
                b"body\n200\n".to_vec()
            } else {
                b"\n301\n/pdf/2501.12345v2.pdf".to_vec()
            })
        })
        .unwrap();
        assert_eq!(body, b"body");
    }

    #[test]
    fn rejects_private_reserved_and_mapped_addresses() {
        for ip in [
            "10.0.0.1",
            "127.0.0.1",
            "192.168.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "224.1.1.1",
            "::",
            "::1",
            "::ffff:192.168.0.1",
            "fc00::1",
            "fe80::a",
            "2001:db8::1",
            "2002:7f00:1::1",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "2606:4700:4700::1111"] {
            assert!(public(ip.parse().unwrap()));
        }
    }
}
