//! Network traffic is allowed only after an explicit per-link action.
//! Check the page, image and each redirect independently. Give the worker
//! one deadline and one cancellation handle for the entire thumbnail.
use crate::standalone::public_http;
use std::{
    net::IpAddr,
    process::Command,
    time::{Duration, Instant},
};
use url::{Host, Url};

const REDIRECTS: usize = 4;
const MAX_URL: usize = 8192;
const MAX_HEADERS: usize = 64 * 1024;
pub(super) const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Page,
    Image,
}

impl Kind {
    fn accept(self) -> &'static str {
        match self {
            Self::Page => "Accept: text/html",
            Self::Image => {
                "Accept: image/png,image/jpeg,image/webp,image/gif,image/x-icon,image/vnd.microsoft.icon"
            }
        }
    }

    pub fn limit(self) -> usize {
        match self {
            Self::Page => 256 * 1024,
            Self::Image => 2 * 1024 * 1024,
        }
    }
}

pub(super) struct Request {
    deadline: Instant,
    transfer: public_http::Transfer,
}

impl Request {
    pub fn new() -> Self {
        Self {
            deadline: Instant::now() + TIMEOUT,
            transfer: public_http::Transfer::default(),
        }
    }

    pub fn cancel(&self) {
        self.transfer.cancel();
    }

    pub fn stopped(&self) -> bool {
        self.transfer.cancelled() || Instant::now() >= self.deadline
    }

    pub fn read(
        &self,
        transport: &dyn Transport,
        mut url: Url,
        kind: Kind,
    ) -> Option<(Url, Response)> {
        for _ in 0..=REDIRECTS {
            if self.stopped() || !allowed(&url) {
                return None;
            }
            url.set_fragment(None);
            let pin = if let Some(domain) = url.domain() {
                let port = url.port_or_known_default()?;
                let answers = transport.resolve(domain, port, self)?;
                let pins = public_http::pins(&answers)?;
                Some(format!("{domain}:{port}:{pins}"))
            } else {
                // A public IP literal passes allowed() without a DNS lookup.
                None
            };
            if self.stopped() {
                return None;
            }
            let response = transport.get(&url, pin.as_deref(), kind, self)?;
            if self.stopped() || response.bytes.len() > kind.limit() {
                return None;
            }
            match response.status {
                200..=299 => return Some((url, response)),
                300..=399 => {
                    let location = response.location?;
                    if location.is_empty() || location.len() > MAX_URL {
                        return None;
                    }
                    url = url.join(&location).ok()?;
                }
                _ => return None,
            }
        }
        None
    }
}

fn allowed(url: &Url) -> bool {
    if url.as_str().len() > MAX_URL
        || !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port() == Some(0)
    {
        return false;
    }
    match url.host() {
        Some(Host::Domain(host)) => public_http::domain(host),
        Some(Host::Ipv4(ip)) => public_http::public(ip.into()),
        Some(Host::Ipv6(ip)) => public_http::public(ip.into()),
        None => false,
    }
}

pub(super) fn website(raw: &str) -> Option<Url> {
    if raw.len() > MAX_URL || raw.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("www.")) {
        return None;
    }
    let url = obim_native_editor::surface::web_link(raw)?;
    allowed(&url).then_some(url)
}

pub(super) struct Response {
    pub status: u16,
    pub location: Option<String>,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

impl Response {
    fn parse(mut raw: Vec<u8>) -> Option<Self> {
        let mut start = 0;
        loop {
            let end = raw
                .get(start..raw.len().min(MAX_HEADERS))?
                .windows(4)
                .position(|bytes| bytes == b"\r\n\r\n")?
                + start;
            let mut lines = raw[start..end].split(|b| *b == b'\n');
            let mut first = std::str::from_utf8(lines.next()?)
                .ok()?
                .split_ascii_whitespace();
            if !first.next()?.starts_with("HTTP/") {
                return None;
            }
            let status = first.next()?.parse::<u16>().ok()?;
            start = end + 4;
            if (100..200).contains(&status) {
                continue;
            }
            let mut content_type = None;
            let mut location = None;
            for line in lines {
                let colon = line.iter().position(|b| *b == b':')?;
                let name = &line[..colon];
                if name.eq_ignore_ascii_case(b"content-type") {
                    let mime = std::str::from_utf8(&line[colon + 1..])
                        .ok()?
                        .split(';')
                        .next()?
                        .trim()
                        .to_ascii_lowercase();
                    if content_type.replace(mime).is_some() {
                        return None;
                    }
                } else if name.eq_ignore_ascii_case(b"location") {
                    let value = std::str::from_utf8(&line[colon + 1..]).ok()?.trim();
                    if value.contains(char::is_control)
                        || location.replace(value.to_owned()).is_some()
                    {
                        return None;
                    }
                }
            }
            raw.drain(..start);
            return Some(Self {
                status,
                location,
                content_type: content_type.unwrap_or_default(),
                bytes: raw,
            });
        }
    }
}

pub(super) trait Transport: Send + Sync {
    fn resolve(&self, host: &str, port: u16, request: &Request) -> Option<Vec<IpAddr>>;
    fn get(&self, url: &Url, pin: Option<&str>, kind: Kind, request: &Request) -> Option<Response>;
}

pub(super) struct Curl;

fn command(pin: Option<&str>, kind: Kind, remaining: Duration) -> Command {
    let mut command = public_http::curl();
    command
        .args([
            "--proto",
            "=http,https",
            "--include",
            "--header",
            kind.accept(),
        ])
        .arg("--max-time")
        .arg(format!("{:.3}", remaining.as_secs_f64()))
        .arg("--max-filesize")
        .arg(kind.limit().to_string());
    if let Some(pin) = pin {
        command.arg("--resolve").arg(pin);
    }
    command
}

impl Transport for Curl {
    fn resolve(&self, host: &str, port: u16, request: &Request) -> Option<Vec<IpAddr>> {
        public_http::resolve(host, port, request.deadline, || request.stopped()).ok()
    }

    fn get(&self, url: &Url, pin: Option<&str>, kind: Kind, request: &Request) -> Option<Response> {
        let remaining = request.deadline.saturating_duration_since(Instant::now());
        if request.stopped() || remaining.as_millis() == 0 {
            return None;
        }
        let max = kind.limit() + MAX_HEADERS;
        let (status, raw) = request
            .transfer
            .read(command(pin, kind, remaining), url, max)
            .ok()?;
        if !status.success() || request.stopped() {
            return None;
        }
        Response::parse(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_parser_keeps_binary_data_separate_from_metadata() {
        let raw = b"HTTP/2 103\r\nLink: hello\r\n\r\nHTTP/2 200\r\nContent-Type: IMAGE/PNG; charset=binary\r\n\r\n\x89PNG\0\r\nLocation: fake\r\n".to_vec();
        let reply = Response::parse(raw).unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.content_type, "image/png");
        assert!(reply.location.is_none());
        assert_eq!(reply.bytes, b"\x89PNG\0\r\nLocation: fake\r\n");
        assert!(
            Response::parse(b"HTTP/1.1 302 Found\r\nLocation: x\r\nLocation: y\r\n\r\n".to_vec())
                .is_none()
        );
    }

    #[test]
    fn command_pins_one_hop_without_following_or_inheriting_user_configuration() {
        let cmd = command(
            Some("example.org:443:8.8.8.8"),
            Kind::Page,
            Duration::from_secs(4),
        );
        let args: Vec<_> = cmd.get_args().map(|arg| arg.to_str().unwrap()).collect();
        assert_eq!(args[0], "--disable");
        assert!(args.windows(2).any(|p| p == ["--noproxy", "*"]));
        assert!(
            args.windows(2)
                .any(|p| p == ["--resolve", "example.org:443:8.8.8.8"])
        );
        assert!(args.windows(2).any(|p| p == ["--config", "-"]));
        assert!(
            !args
                .iter()
                .any(|a| matches!(*a, "--location" | "--url" | "--insecure"))
        );
    }
}
