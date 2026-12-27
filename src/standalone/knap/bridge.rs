//! A fresh, host-free JavaScriptCore context. Only the pinned bundle and
//! adapter are evaluated. The request crosses the boundary as a JSON value.
#![allow(deprecated)]
use flate2::read::GzDecoder;
use objc2_javascript_core::*;
use std::{
    ffi::{CStr, CString},
    io::Read,
    ptr,
};

struct Context(JSGlobalContextRef);
impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: balances the context created on this thread.
        unsafe { JSGlobalContextRelease(self.0) };
    }
}

struct Name(JSStringRef);
impl Name {
    fn new(name: &CStr) -> Self {
        // SAFETY: JS copies the NUL-terminated string.
        Self(unsafe { JSStringCreateWithUTF8CString(name.as_ptr()) })
    }
}
impl Drop for Name {
    fn drop(&mut self) {
        // SAFETY: balances one create or copy.
        unsafe { JSStringRelease(self.0) };
    }
}

pub(super) fn evaluate(input: &[u8]) -> Option<String> {
    let input = CString::new(input).ok()?;
    let mut source = Vec::new();
    GzDecoder::new(&include_bytes!("knap.js.gz")[..])
        .read_to_end(&mut source)
        .ok()?;
    source.extend_from_slice(include_bytes!("render.js"));
    let script = CString::new(source).ok()?;

    // SAFETY: all JS values and the context stay on this thread for this call.
    // The global object holds the request and response while JS drains promise
    // jobs. No host callbacks or Rust pointers are retained.
    unsafe {
        let ctx = JSGlobalContextCreate(ptr::null_mut());
        if ctx.is_null() {
            return None;
        }
        let owner = Context(ctx);
        let global = JSContextGetGlobalObject(owner.0);
        let mut exception = ptr::null();
        let data = JSValueMakeFromJSONString(ctx, Name::new(&input).0);
        if data.is_null() {
            return None;
        }
        JSObjectSetProperty(
            ctx,
            global,
            Name::new(c"obimRequest").0,
            data,
            0,
            &mut exception,
        );
        if !exception.is_null() {
            return None;
        }
        let result = JSEvaluateScript(
            ctx,
            Name::new(&script).0,
            ptr::null_mut(),
            ptr::null_mut(),
            1,
            &mut exception,
        );
        if result.is_null() || !exception.is_null() {
            return None;
        }
        let response = JSObjectGetProperty(ctx, global, Name::new(c"obimResult").0, &mut exception);
        if !exception.is_null() || response.is_null() || !JSValueIsString(ctx, response) {
            return None;
        }
        let string = JSValueToStringCopy(ctx, response, &mut exception);
        if string.is_null() {
            return None;
        }
        let text = Name(string);
        let len = JSStringGetLength(text.0);
        let chars = JSStringGetCharactersPtr(text.0);
        if chars.is_null() || !(2..=super::MAX_RESPONSE).contains(&len) {
            return None;
        }
        String::from_utf16(std::slice::from_raw_parts(chars, len)).ok()
    }
}
