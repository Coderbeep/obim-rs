//! Network-free fixture for the virtual window and transport tests.
use super::request::{Kind, Request, Response, Transport};
use std::{collections::VecDeque, io::Cursor, net::IpAddr, sync::Mutex};
use url::Url;

#[derive(Default)]
pub(super) struct Fake {
    pub queue: Mutex<VecDeque<Response>>,
    pub calls: Mutex<Vec<(String, Kind)>>,
    pub resolved: Mutex<Vec<String>>,
}

impl Fake {
    pub fn push(&self, reply: Response) {
        self.queue.lock().unwrap().push_back(reply);
    }

    pub fn len(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl Transport for Fake {
    fn resolve(&self, host: &str, _: u16, request: &Request) -> Option<Vec<IpAddr>> {
        self.resolved.lock().unwrap().push(host.into());
        let mut answers = vec!["8.8.8.8".parse().unwrap()];
        if host == "mixed.example.org" {
            answers.push("10.0.0.1".parse().unwrap());
        }
        if host == "cancel.example.org" {
            request.cancel();
        }
        Some(answers)
    }

    fn get(&self, url: &Url, pin: Option<&str>, kind: Kind, _: &Request) -> Option<Response> {
        if let Some(domain) = url.domain() {
            let port = url.port_or_known_default().unwrap();
            assert_eq!(pin, Some(format!("{domain}:{port}:8.8.8.8").as_str()));
        } else {
            assert!(pin.is_none());
        }
        self.calls.lock().unwrap().push((url.to_string(), kind));
        self.queue.lock().unwrap().pop_front()
    }
}

pub(super) fn page(html: &str) -> Response {
    Response {
        status: 200,
        location: None,
        content_type: "text/html".into(),
        bytes: html.as_bytes().to_vec(),
    }
}

pub(super) fn image() -> Response {
    let image = image::RgbaImage::from_fn(80, 60, |x, y| {
        let moon = (x as i32 - 40).pow(2) + (y as i32 - 30).pow(2) <= 16 * 16;
        if moon {
            image::Rgba([255, 207, 89, 255])
        } else {
            image::Rgba([38, 68 + y as u8, 118 + y as u8, 255])
        }
    });
    let mut buffer = Cursor::new(Vec::new());
    image
        .write_to(&mut buffer, image::ImageFormat::Png)
        .unwrap();
    Response {
        status: 200,
        location: None,
        content_type: "image/png".into(),
        bytes: buffer.into_inner(),
    }
}
