//! Pinned PDF.js text extraction for portable item indexes. A session is a
//! bare JavaScriptCore context with an immutable snapshot copy, never a file
//! path or a host callback. Do not evaluate text from a document.
#![allow(deprecated)] // JavaScriptCore's C API shares names with its ObjC wrappers.
use flate2::read::GzDecoder;
use objc2_javascript_core::*;
use std::{
    ffi::{CStr, CString},
    io::{self, Read},
    ptr,
    sync::OnceLock,
};

fn unavailable() -> io::Error {
    io::Error::other("Couldn’t locate this text range on the PDF page.")
}

#[cfg(test)]
thread_local! {
    static SESSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(in crate::standalone::pdf) fn sessions_created() -> usize {
    SESSIONS.with(|count| count.get())
}

fn script() -> &'static CStr {
    static SCRIPT: OnceLock<CString> = OnceLock::new();
    SCRIPT.get_or_init(|| {
        let mut bytes = include_bytes!("prelude.js").to_vec();
        GzDecoder::new(&include_bytes!("pdfjs.gz")[..])
            .read_to_end(&mut bytes)
            .expect("bundled PDF text extractor");
        bytes.extend_from_slice(include_bytes!("extract.js"));
        CString::new(bytes).expect("bundled JavaScript source")
    })
}

struct Context(JSGlobalContextRef);
impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: sole owner, released on the creating thread.
        unsafe { JSGlobalContextRelease(self.0) };
    }
}

struct Name(JSStringRef);
impl Name {
    fn new(name: &CStr) -> Self {
        // SAFETY: the input is NUL terminated. JSString copies it.
        Self(unsafe { JSStringCreateWithUTF8CString(name.as_ptr()) })
    }
}
impl Drop for Name {
    fn drop(&mut self) {
        // SAFETY: exactly balances one create or copy.
        unsafe { JSStringRelease(self.0) };
    }
}

/// One bare JavaScriptCore VM and parsed PDF.js document. The PDF worker owns
/// each session and calls it from one thread at a time, so later pages reuse
/// the parsed document and bundled source instead of reopening both per page.
pub(in crate::standalone::pdf) struct Session {
    ctx: Context,
}

impl Session {
    pub fn new(bytes: &[u8]) -> io::Result<Self> {
        // SAFETY: this context and all its JS values are used only inside this
        // synchronous call or later calls from the same worker thread. The
        // typed-array pointer is copied to immediately, before another JS API
        // call can invalidate it. No Rust pointers are retained by the VM.
        unsafe {
            let raw = JSGlobalContextCreate(ptr::null_mut());
            if raw.is_null() {
                return Err(unavailable());
            }
            let ctx = Context(raw);
            let global = JSContextGetGlobalObject(ctx.0);
            let mut exception = ptr::null();
            let bootstrap = JSEvaluateScript(
                ctx.0,
                Name::new(script()).0,
                ptr::null_mut(),
                ptr::null_mut(),
                1,
                &mut exception,
            );
            if bootstrap.is_null() || !exception.is_null() {
                return Err(unavailable());
            }
            let data = JSObjectMakeTypedArray(
                ctx.0,
                JSTypedArrayType::Uint8Array,
                bytes.len(),
                &mut exception,
            );
            if data.is_null() || !exception.is_null() {
                return Err(unavailable());
            }
            let buffer = JSObjectGetTypedArrayBytesPtr(ctx.0, data, &mut exception);
            if buffer.is_null() || !exception.is_null() {
                return Err(unavailable());
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), buffer.cast(), bytes.len());
            JSObjectSetProperty(
                ctx.0,
                global,
                Name::new(c"obimInput").0,
                data.cast_const(),
                0,
                &mut exception,
            );
            if !exception.is_null() {
                return Err(unavailable());
            }
            #[cfg(test)]
            SESSIONS.with(|count| count.set(count.get() + 1));
            Ok(Self { ctx })
        }
    }

    pub fn page(&self, index: usize) -> io::Result<String> {
        // SAFETY: see Session::new. obimCall catches document and extractor
        // errors in JS so they cannot leave a pending exception in this VM.
        unsafe {
            let ctx = self.ctx.0;
            let global = JSContextGetGlobalObject(ctx);
            let mut exception = ptr::null();
            JSObjectSetProperty(
                ctx,
                global,
                Name::new(c"obimPage").0,
                JSValueMakeNumber(ctx, index as f64),
                0,
                &mut exception,
            );
            if !exception.is_null() {
                return Err(unavailable());
            }
            // JavaScriptCore drains the local promise jobs on return from the
            // script. There is no event loop, application object or I/O binding.
            let result = JSEvaluateScript(
                ctx,
                Name::new(c"obimCall(obimPage)").0,
                ptr::null_mut(),
                ptr::null_mut(),
                1,
                &mut exception,
            );
            if result.is_null() || !exception.is_null() {
                return Err(unavailable());
            }
            let value =
                JSObjectGetProperty(ctx, global, Name::new(c"obimResult").0, &mut exception);
            if !exception.is_null() || value.is_null() || !JSValueIsString(ctx, value) {
                return Err(unavailable());
            }
            let output = JSValueToStringCopy(ctx, value, &mut exception);
            if output.is_null() {
                return Err(unavailable());
            }
            let text = Name(output);
            let len = JSStringGetLength(text.0);
            let chars = JSStringGetCharactersPtr(text.0);
            if chars.is_null() || !(2..=obim_pdf::text::MAX_TEXT_UNITS).contains(&len) {
                return Err(unavailable());
            }
            String::from_utf16(std::slice::from_raw_parts(chars, len)).map_err(|_| unavailable())
        }
    }

    #[cfg(any(test, feature = "markdown-check"))]
    pub(in crate::standalone::pdf) fn documents_opened(&self) -> io::Result<usize> {
        // SAFETY: read a numeric global from this session's VM. Extraction
        // has finished, so no promise job or exception is pending.
        unsafe {
            let ctx = self.ctx.0;
            let global = JSContextGetGlobalObject(ctx);
            let mut exception = ptr::null();
            let value = JSObjectGetProperty(
                ctx,
                global,
                Name::new(c"obimDocumentOpens").0,
                &mut exception,
            );
            if !exception.is_null() || value.is_null() {
                return Err(unavailable());
            }
            let count = JSValueToNumber(ctx, value, &mut exception);
            if !exception.is_null() || !count.is_finite() || count < 0. {
                return Err(unavailable());
            }
            Ok(count as usize)
        }
    }
}

#[cfg(test)]
pub(super) fn page(bytes: &[u8], index: usize) -> io::Result<String> {
    Session::new(bytes)?.page(index)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_items_in_a_bare_vm() {
        let bytes = super::super::super::fixture::document("A clear night", 3, true);
        let raw = page(&bytes, 0).unwrap();
        let list: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let title = list
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e[0] == "A clear night")
            .unwrap();
        assert_eq!(title[1].as_array().unwrap().len(), 11);
        assert!(page(&bytes, 60).is_err());
    }
}
