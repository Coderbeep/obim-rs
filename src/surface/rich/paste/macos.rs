//! Use the same AppKit item reader for the live board and for private,
//! in-memory representations in the tests. Never combine two board revisions.
use super::{Input, Payload, images};
use objc2_app_kit::{NSPasteboard, NSPasteboardItem};
use objc2_foundation::{NSArray, NSString};

pub(super) fn read(plain: bool) -> Payload {
    let board = NSPasteboard::generalPasteboard();
    let version = board.changeCount();
    if let Some(items) = board.pasteboardItems() {
        let result = read_items(&items, plain);
        if board.changeCount() == version {
            return result;
        }
    }
    Payload::default()
}

fn read_items(items: &NSArray<NSPasteboardItem>, plain: bool) -> Payload {
    let mut result = Payload::default();
    let Some(first) = items.firstObject() else {
        return result;
    };
    let types = first.types();
    let read = |identifiers: &[&str]| {
        identifiers.iter().find_map(|identifier| {
            let name = NSString::from_str(identifier);
            if !types.containsObject(&name) {
                return None;
            }
            first
                .stringForType(&name)
                .map(|s| s.to_string())
                .or_else(|| String::from_utf8(first.dataForType(&name)?.to_vec()).ok())
        })
    };
    let file_type = NSString::from_str("public.file-url");
    // Finder may publish a filename, an icon, and a file URL for the
    // same item. Import only the file. Do not treat its icon as an image.
    if !plain {
        for item in items.iter() {
            if item.types().containsObject(&file_type)
                && let Some(value) = item.stringForType(&file_type)
                && let Ok(url) = url::Url::parse(&value.to_string())
                && let Ok(path) = url.to_file_path()
                && let Some(input) = Input::file(&path)
            {
                result.images.push(input);
                if result.images.len() > images::MAX_FILES {
                    break;
                }
            }
        }
        if !result.images.is_empty() {
            return result;
        }
    }
    if let Some(text) = read(&[
        "public.utf8-plain-text",
        "public.utf16-plain-text",
        "text/plain",
    ])
    .or_else(|| {
        if types.containsObject(&file_type) {
            return None;
        }
        read(&["public.url"]).or_else(|| {
            read(&["text/uri-list"]).map(|uris| {
                uris.lines()
                    .filter(|s| !s.starts_with('#') && !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        })
    }) {
        result.has_text = true;
        result.data.text = text;
    }
    if plain || types.containsObject(&file_type) {
        return result;
    }
    result.data.html = read(&["public.html", "text/html"]);
    result.data.tsv = read(&[
        "public.tab-separated-values-text",
        "public.utf8-tab-separated-values-text",
        "text/tab-separated-values",
    ]);
    result.data.csv = read(&["public.comma-separated-values-text", "text/csv"]);
    // Spreadsheets also publish rendered bitmaps. Native bitmap fallback
    // is only needed without ordinary text or an explicit table.
    if !result.data.fallback().is_empty() || result.data.markdown_table().is_some() {
        return result;
    }
    let mut total = 0;
    for item in items.iter().take(images::MAX_FILES + 1) {
        let types = item.types();
        if types.containsObject(&file_type) {
            continue;
        }
        for name in [
            "public.png",
            "public.jpeg",
            "com.compuserve.gif",
            "org.webmproject.webp",
            "public.avif",
            "public.tiff",
            "public.svg-image",
            "com.microsoft.bmp",
            "com.microsoft.ico",
        ] {
            let ty = NSString::from_str(name);
            if types.containsObject(&ty)
                && let Some(data) = item.dataForType(&ty)
            {
                if data.length() > images::MAX_BYTES {
                    continue;
                }
                total += data.length();
                if total > images::MAX_BATCH {
                    return Payload::default();
                }
                result.images.push(Input::Bytes(data.to_vec()));
                break;
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSData;

    fn string(item: &NSPasteboardItem, ty: &str, text: &str) {
        assert!(item.setString_forType(&NSString::from_str(text), &NSString::from_str(ty)));
    }
    fn bytes(item: &NSPasteboardItem, ty: &str, data: &[u8]) {
        assert!(item.setData_forType(&NSData::with_bytes(data), &NSString::from_str(ty)));
    }

    #[test]
    fn native_text_and_spreadsheet_types_take_priority_over_thumbnail() {
        let item = NSPasteboardItem::new();
        string(&item, "public.utf8-plain-text", "plain 🐱\ttext");
        bytes(&item, "public.png", b"rendered thumbnail");
        let items = NSArray::from_slice(&[&*item]);
        let text = read_items(&items, false);
        assert!(text.has_text && text.images.is_empty());
        assert_eq!(text.data.text, "plain 🐱\ttext");
        string(&item, "public.comma-separated-values-text", "a,b\r\nc,d");
        assert!(
            read_items(&items, false)
                .data
                .markdown_table()
                .unwrap()
                .contains("b")
        );
        bytes(
            &item,
            "public.tab-separated-values-text",
            b"sun\tmoon\nstar\tband",
        );
        assert!(
            read_items(&items, false)
                .data
                .markdown_table()
                .unwrap()
                .contains("moon")
        );
        bytes(&item,"public.html",b"<table><tr><td>red</td><td>blue</td></tr><tr><td>Mars</td><td>Earth</td></tr></table>");
        let rich = read_items(&items, false);
        assert!(rich.images.is_empty());
        assert!(rich.data.markdown_table().unwrap().contains("Mars"));
        let plain = read_items(&items, true);
        assert!(plain.data.markdown_table().is_none() && plain.images.is_empty());
        assert_eq!(plain.data.text, "plain 🐱\ttext");
    }

    #[test]
    fn native_urls_and_file_items_keep_order_and_ignore_finder_icons() {
        let url = NSPasteboardItem::new();
        string(&url, "public.url", "https://example.com/note");
        let items = NSArray::from_slice(&[&*url]);
        assert_eq!(
            read_items(&items, false).data.text,
            "https://example.com/note"
        );
        let non_image = NSPasteboardItem::new();
        string(&non_image, "public.file-url", "file:///tmp/other.md");
        bytes(&non_image, "public.png", b"icon");
        let items = NSArray::from_slice(&[&*non_image]);
        let unsupported = read_items(&items, false);
        assert!(unsupported.images.is_empty() && unsupported.data.fallback().is_empty());
        let a = NSPasteboardItem::new();
        let b = NSPasteboardItem::new();
        string(&a, "public.file-url", "file:///tmp/ring%20nebula.PNG");
        string(&b, "public.file-url", "file:///tmp/other.jpg");
        let items = NSArray::from_slice(&[&*a, &*non_image, &*b]);
        let value = read_items(&items, false);
        let [Input::File(first), Input::File(last)] = value.images.as_slice() else {
            panic!("expected two image files");
        };
        assert_eq!(first.to_str().unwrap(), "/tmp/ring nebula.PNG");
        assert_eq!(last.to_str().unwrap(), "/tmp/other.jpg");
        assert!(read_items(&items, true).images.is_empty());
    }

    #[test]
    fn native_image_formats_contribute_once_per_item() {
        let first = NSPasteboardItem::new();
        let second = NSPasteboardItem::new();
        bytes(&first, "public.png", b"png");
        bytes(&first, "public.tiff", b"duplicate");
        bytes(&second, "public.jpeg", b"jpg");
        let items = NSArray::from_slice(&[&*first, &*second]);
        let value = read_items(&items, false);
        let [Input::Bytes(a), Input::Bytes(b)] = value.images.as_slice() else {
            panic!("expected two images");
        };
        assert_eq!(a, b"png");
        assert_eq!(b, b"jpg");
        assert!(!value.has_text);
        assert!(read_items(&items, true).images.is_empty());
    }
}
