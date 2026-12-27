use super::super::check::{
    FIXTURE_PASSWORD as VALUE, LOCKED_PDF as NAME, install_locked as install, settle,
};
use super::{Field, Password, Required};
use crate::standalone::{
    explorer::check::Check,
    pdf::{
        Source,
        annotations::Edit,
        engine::{self, Book, Select},
    },
};
use gpui::{ClipboardItem, Entity, EntityInputHandler};
use objc2::rc::autoreleasepool;

fn typed(text: &str) -> Password {
    let mut input = Password::default();
    assert!(input.replace(0..0, text));
    input
}

#[test]
fn pdfkit_accepts_only_the_supplied_password_and_keeps_encrypted_bytes_read_only() {
    let temp = tempfile::tempdir().unwrap();
    let source = install(&temp.path().canonicalize().unwrap(), "New stars");
    let bytes = source.read().unwrap();
    autoreleasepool(|_| {
        let error = Book::open(&source).err().unwrap();
        assert_eq!(Required::from_error(&error), Some(Required::Needed));
        let rejected = Book::open_with(&source, Some(typed("Fixture typo")))
            .err()
            .unwrap();
        assert_eq!(Required::from_error(&rejected), Some(Required::Incorrect));
        assert!(!rejected.to_string().contains("Fixture"));
        let book = Book::open_with(&source, Some(typed(VALUE))).unwrap();
        let info = book.describe(2).unwrap();
        assert_eq!(info.pages.len(), 4);
        assert!(info.copy && !info.editable);
        assert!(
            book.render(0, 320)
                .unwrap()
                .pixels
                .iter()
                .any(|&v| v != 255)
        );
        assert!(book.select(Select::Page(0)).unwrap().text.contains("Vega"));
        assert!(
            !book
                .find(0, &engine::query("Vega").unwrap(), 10)
                .unwrap()
                .is_empty()
        );
        assert!(book.text(0).is_err());
        assert_eq!(book.text_snapshot_bytes(), 0);
        let edit = Edit {
            page: 0,
            target: None,
            color: Some(0),
            comment: None,
            quads: None,
        };
        let error = book.save(&source, edit).unwrap_err();
        assert!(error.to_string().contains("encrypted"));
    });
    assert_eq!(source.read().unwrap(), bytes);
}

fn open() -> (tempfile::TempDir, Source, Check) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = install(&root, "Atlas");
    let mut host = Check::new(None, 940., 680.);
    host.choose(&root);
    host.row(NAME);
    settle(&mut host);
    (temp, source, host)
}

fn field(h: &mut Check, kind: Required) -> Entity<Field> {
    h.update(|app, w, cx| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        let challenge = reader.password.as_ref().expect("password prompt");
        assert_eq!(challenge.kind, kind);
        let field = challenge.entry.as_ref().unwrap().field.clone();
        assert!(field.read(cx).focus.is_focused(w));
        field
    })
}

fn enter(h: &mut Check, kind: Required, text: &str) -> Entity<Field> {
    let field = field(h, kind);
    h.update(|_, w, cx| {
        field.update(cx, |field, cx| {
            assert!(!field.active());
            field.replace_text_in_range(None, text, w, cx);
            let length = text.encode_utf16().count();
            let masked = field.text_for_range(0..length, &mut None, w, cx).unwrap();
            assert_eq!(masked, "•".repeat(length));
            assert!(field.ready());
        })
    });
    h.draw();
    field
}

#[test]
fn masked_field_handles_unicode_and_keyboard_retry_without_exposing_text_or_reusing_input() {
    let (_temp, source, mut h) = open();
    let input = enter(&mut h, Required::Needed, "星🌌");
    h.key("backspace");
    h.update(|_, w, cx| {
        input.update(cx, |field, cx| {
            assert_eq!(field.text_length_utf16(w, cx), Some(1));
            assert!(field.text_for_range(0..2, &mut None, w, cx).is_none());
        });
        cx.write_to_clipboard(ClipboardItem::new_string("Kept".into()));
    });
    h.key("cmd-a");
    h.key("cmd-c");
    h.update(|_, _, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("Kept")
        )
    });
    h.key("tab");
    h.update(|app, w, _| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(
            reader
                .password
                .as_ref()
                .unwrap()
                .entry
                .as_ref()
                .unwrap()
                .submit
                .is_focused(w)
        );
    });
    h.key("enter");
    settle(&mut h);
    h.update(|_, _, cx| assert!(!input.read(cx).active()));
    let attempt = enter(&mut h, Required::Incorrect, VALUE);
    h.key("enter");
    settle(&mut h);
    h.update(|app, _, cx| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.password.is_none() && reader.error.is_none());
        assert!(!reader.info.as_ref().unwrap().editable);
        assert!(reader.source.access.is_some());
        assert!(!attempt.read(cx).active());
        assert!(app.file.pdf.as_ref().unwrap().source.access.is_none());
        assert!(
            app.pdf.page(source.stamp, 0, 320).is_none(),
            "no preview access"
        );
        let page = reader.key(reader.layout.as_ref().unwrap(), 0);
        assert!(app.pdf.page_for(page).is_some());
        let serialized = serde_json::to_string(&reader.source).unwrap();
        assert!(!serialized.contains(VALUE) && !serialized.contains("access"));
        assert_eq!(serde_json::from_str::<Source>(&serialized).unwrap(), source);
    });
    h.key("right");
    settle(&mut h);
    h.update(|app, _, _| assert_eq!(app.file.pdf.as_ref().unwrap().position.page, 1));
}

#[test]
fn escape_retry_and_tab_switches_discard_secrets_and_parked_readers_require_new_access() {
    let (_temp, _, mut h) = open();
    let input = enter(&mut h, Required::Needed, "Unsubmitted");
    h.key("escape");
    let id = h.update(|app, _, cx| {
        assert!(!input.read(cx).active());
        let id = app.editor.entity_id();
        assert!(
            app.pdf.readers[&id]
                .password
                .as_ref()
                .unwrap()
                .entry
                .is_none()
        );
        id
    });
    h.key("enter");
    let second = enter(&mut h, Required::Needed, "Draft");
    h.key("cmd-t");
    h.update(|app, w, cx| {
        assert_ne!(app.editor.entity_id(), id);
        assert!(!second.read(cx).active());
        app.select_tab(id, true, w, cx);
    });
    settle(&mut h);
    enter(&mut h, Required::Needed, VALUE);
    h.key("enter");
    settle(&mut h);
    h.key("right");
    settle(&mut h);
    h.key("cmd-t");
    h.update(|app, w, cx| {
        let parked = &app.pdf.readers[&id];
        assert!(parked.info.is_none() && parked.source.access.is_none());
        assert!(app.pdf.pages.keys().all(|key| key.access.is_none()));
        app.select_tab(id, true, w, cx);
    });
    settle(&mut h);
    enter(&mut h, Required::Needed, VALUE);
    h.key("enter");
    settle(&mut h);
    h.update(|app, _, _| assert_eq!(app.file.pdf.as_ref().unwrap().position.page, 1));
}

#[test]
fn replacing_a_locked_file_never_sends_the_previous_entry_to_its_replacement() {
    let (temp, old, mut h) = open();
    let submitted = enter(&mut h, Required::Needed, VALUE);
    let next = install(&temp.path().canonicalize().unwrap(), "Changed");
    assert_ne!(old, next);
    h.key("enter");
    settle(&mut h);
    field(&mut h, Required::Needed);
    h.update(|app, _, cx| {
        let reader = &app.pdf.readers[&app.editor.entity_id()];
        assert!(reader.info.is_none());
        assert_eq!(reader.password.as_ref().unwrap().source, next);
        assert!(!submitted.read(cx).active());
    });
}

#[test]
fn split_readers_of_the_same_file_need_independent_access() {
    let (_temp, source, mut h) = open();
    enter(&mut h, Required::Needed, VALUE);
    h.key("enter");
    settle(&mut h);
    let (left, scope) = h.update(|app, w, cx| {
        let id = app.editor.entity_id();
        let scope = app.pdf.readers[&id].source.access.unwrap();
        app.open_in_new_pane(id, w, cx);
        (id, scope)
    });
    settle(&mut h);
    let second = field(&mut h, Required::Needed);
    h.update(|app, _, cx| {
        let right = app.editor.entity_id();
        assert_ne!(left, right);
        assert!(app.pdf.readers[&right].info.is_none());
        assert_eq!(app.pdf.readers[&left].source.access, Some(scope));
        assert!(app.pdf.page(source.stamp, 0, 320).is_none());
        cx.write_to_clipboard(ClipboardItem::new_string(VALUE.into()));
    });
    h.key("cmd-v");
    h.update(|_, _, cx| assert!(second.read(cx).ready()));
    h.key("enter");
    settle(&mut h);
    h.key("right");
    settle(&mut h);
    h.update(|app, _, cx| {
        assert!(!second.read(cx).active());
        let right = &app.pdf.readers[&app.editor.entity_id()];
        assert_ne!(right.source.access.unwrap(), scope);
        assert_eq!(app.pdf.readers[&left].source.access, Some(scope));
        assert_eq!(app.tab_file(left).pdf.as_ref().unwrap().position.page, 0);
        assert_eq!(app.file.pdf.as_ref().unwrap().position.page, 1);
    });
}
