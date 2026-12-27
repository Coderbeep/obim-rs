use super::{
    preview,
    request::{Kind, Request, Response, website},
    simulated::{Fake, image, page},
};

fn redirect(location: &str) -> Response {
    Response {
        status: 302,
        location: Some(location.to_owned()),
        ..page("")
    }
}

fn load(transport: &Fake) -> Option<image::RgbaImage> {
    preview::load(
        transport,
        website("https://example.org/source#offset").unwrap(),
        &Request::new(),
    )
}

#[test]
fn the_page_and_each_image_or_redirect_use_an_independently_pinned_hop() {
    let source = Fake::default();
    source.push(redirect("https://article.example.org:8443/path/index.html"));
    source.push(page(
        "<meta content='card.png?x=1&amp;y=2' property='og:image'>",
    ));
    source.push(redirect("//static.example.org/preview.png"));
    source.push(image());
    let pixels = load(&source).unwrap();
    assert_eq!(pixels.dimensions(), (96, 96));
    assert_eq!(pixels.get_pixel(48, 48).0, [89, 207, 255, 255]);
    assert_eq!(
        *source.calls.lock().unwrap(),
        vec![
            ("https://example.org/source".into(), Kind::Page),
            (
                "https://article.example.org:8443/path/index.html".into(),
                Kind::Page
            ),
            (
                "https://article.example.org:8443/path/card.png?x=1&y=2".into(),
                Kind::Image
            ),
            ("https://static.example.org/preview.png".into(), Kind::Image),
        ]
    );
    assert_eq!(
        *source.resolved.lock().unwrap(),
        [
            "example.org",
            "article.example.org",
            "article.example.org",
            "static.example.org"
        ]
    );
}

#[test]
fn only_public_http_links_are_eligible_and_mixed_dns_or_cancelled_lookups_never_connect() {
    for unsafe_url in [
        "file:///tmp/picture.png",
        "data:image/svg+xml",
        "javascript:alert(1)",
        "mailto:user@example.org",
        "tel:1234",
        "../readme.md",
        "#section",
        "///example.org",
        "https:///example.org",
        "www.example.org",
        "WWW.example.org/?source=https://example.com",
        "//@example.org",
        "//example.org\\share",
        "https://local",
        "http://localhost",
        "http://localhost./",
        "http://dev.localhost",
        "http://machine.local",
        "https://guest@example.org",
        "https://name:p@example.org",
        "https://[::1]",
        "http://127.0.0.1",
        "http://2130706433",
        "http://0x7f000001",
        "https://169.254.169.254",
        "https://[::ffff:192.168.10.1]",
        "https://bad.domain:0",
        "http://example.org/x\r\ny",
    ] {
        assert!(website(unsafe_url).is_none(), "{unsafe_url}");
    }
    assert!(website(&format!("https://example.org/{}", "a".repeat(8192))).is_none());
    assert_eq!(
        website("//example.org/test").unwrap().as_str(),
        "https://example.org/test"
    );
    for url in ["https://mixed.example.org", "https://cancel.example.org"] {
        let fake = Fake::default();
        assert!(preview::load(&fake, website(url).unwrap(), &Request::new()).is_none());
        assert_eq!(fake.len(), 0);
    }
    let fake = Fake::default();
    let request = Request::new();
    request.cancel();
    assert!(preview::load(&fake, website("https://example.org").unwrap(), &request).is_none());
    assert!(fake.resolved.lock().unwrap().is_empty());
}

#[test]
fn redirects_cannot_contact_private_or_unapproved_destinations() {
    for target in [
        "http://127.0.0.1/",
        "https://mixed.example.org/",
        "file:///tmp/note",
        "ftp://example.org",
        "http://user:pass@example.org",
        "https://box.local",
    ] {
        let fake = Fake::default();
        fake.push(redirect(target));
        assert!(load(&fake).is_none());
        assert_eq!(fake.len(), 1);
    }
    let fake = Fake::default();
    for _ in 0..10 {
        fake.push(redirect("/again"));
    }
    assert!(load(&fake).is_none());
    assert_eq!(fake.len(), 5);
}

#[test]
fn unsupported_images_are_skipped_and_never_exposed_as_remote_urls() {
    let fake = Fake::default();
    fake.push(page(
        r#"
        <meta property='og:image' content='http://127.0.0.1/private'>
        <meta name='twitter:image' content='card.svg'>
        <link rel=icon href='old.png'>
    "#,
    ));
    fake.push(Response {
        content_type: "image/svg+xml".into(),
        bytes: b"<svg/>".to_vec(),
        ..page("")
    });
    fake.push(Response {
        content_type: "image/png".into(),
        bytes: b"<svg/>".to_vec(),
        ..page("")
    });
    fake.push(image());
    assert!(load(&fake).is_some());
    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls.last().unwrap().0, "https://example.org/favicon.ico");
    assert!(!calls.iter().any(|(url, _)| url.contains("127.0.0.1")));
}

#[test]
fn response_type_and_limit_are_checked_independently_of_the_transport() {
    for response in [
        image(),
        Response {
            bytes: vec![0; Kind::Page.limit() + 1],
            ..page("")
        },
        Response {
            status: 404,
            ..page("")
        },
    ] {
        let fake = Fake::default();
        fake.push(response);
        assert!(load(&fake).is_none());
        assert_eq!(fake.len(), 1);
    }
    let fake = Fake::default();
    fake.push(page(""));
    let mut large = image();
    large.bytes.resize(Kind::Image.limit() + 1, 0);
    fake.push(large);
    assert!(load(&fake).is_none());
    assert_eq!(fake.len(), 2);
}

#[cfg(feature = "markdown-check")]
#[test]
fn thumbnail_is_opt_in_retryable_and_cancelled_when_the_document_changes() {
    super::check::run(None);
}

#[cfg(feature = "markdown-check")]
#[test]
fn opening_a_link_uses_the_browser_callback_only_and_never_fetches_a_preview() {
    use super::{Action, AppView, Tab};
    use crate::standalone::Document;
    use gpui::{TestAppContext, TestDispatcher, px, size};
    use std::{fs, sync::Arc};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Sources.md");
    fs::write(&path, "[Sky](//example.org/sky?a=b#heading)\n\n[Private](//user@example.org)\n\n[[Sky|Notebook]]\n\n[Forecast](https://example.org/forecast)\n").unwrap();
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(73),
        None,
        Arc::new(gpui_apple::AppleTextSystem::new()),
    );
    let fake = Arc::new(Fake::default());
    let win = cx.open_window(size(px(1260.), px(750.)), |w, cx| {
        let mut app = AppView::new(Document::load(&path, false).unwrap(), w, cx);
        app.inspector.web.transport = fake.clone();
        app.inspector.settings.shown = true;
        app.inspector.settings.activate(Tab::Links);
        app
    });
    cx.run_until_parked();
    let dispatch = |cx: &mut TestAppContext, index, action| {
        win.update(cx, |app, w, cx| {
            app.prepare_inspector(w, cx);
            assert_eq!(app.inspector.panel().rows.items.len(), 4);
            let target = app.inspector.target(index).unwrap();
            app.inspector_action(target, action, w, cx);
            assert!(app.inspector.web.entries.is_empty());
        })
        .unwrap();
        cx.run_until_parked();
        assert!(fake.resolved.lock().unwrap().is_empty());
        assert_eq!(fake.len(), 0);
    };
    dispatch(&mut cx, 0, Action::Jump);
    dispatch(&mut cx, 1, Action::Preview);
    dispatch(&mut cx, 1, Action::Open);
    dispatch(&mut cx, 2, Action::Preview);
    assert_eq!(cx.opened_url(), None);
    dispatch(&mut cx, 0, Action::Open);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://example.org/sky?a=b#heading")
    );
    dispatch(&mut cx, 3, Action::Open);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://example.org/forecast")
    );
    cx.quit();
}
