//! Additional CoreText run metrics and link annotations. The immutable
//! delegate owns just its dimensions. Image data remains local to the job.
use core_foundation::{
    base::{CFType, CFTypeRef, TCFType},
    string::CFString,
    url::{CFURL, CFURLCreateWithString, CFURLRef},
};
use core_graphics::{
    base::kCGImageAlphaLast,
    color::CGColor,
    color_space::CGColorSpace,
    context::CGContext,
    data_provider::CGDataProvider,
    geometry::{CGPoint, CGRect, CGSize},
    image::CGImage,
    sys::CGContextRef,
};
use core_text::frame::CTFrame;
use foreign_types::ForeignType;
use obim_native_editor::surface::PrintImage;
use std::{ffi::c_void, io, ptr::null, sync::Arc};

#[repr(C)]
struct Setting {
    specifier: u32,
    bytes: usize,
    value: *const c_void,
}

#[repr(C)]
struct Callbacks {
    version: isize,
    drop: unsafe extern "C" fn(*mut c_void),
    ascent: unsafe extern "C" fn(*mut c_void) -> f64,
    descent: unsafe extern "C" fn(*mut c_void) -> f64,
    width: unsafe extern "C" fn(*mut c_void) -> f64,
}

unsafe extern "C" {
    fn CTRunDelegateCreate(callbacks: *const Callbacks, info: *mut c_void) -> CFTypeRef;
    fn CTParagraphStyleCreate(settings: *const Setting, count: usize) -> CFTypeRef;
    fn CGPDFContextSetURLForRect(context: CGContextRef, url: CFURLRef, rect: CGRect);
}

pub(super) fn paragraph(
    alignment: Option<pulldown_cmark::Alignment>,
    compact: bool,
) -> io::Result<CFType> {
    let alignment: u8 = match alignment {
        Some(pulldown_cmark::Alignment::Left) => 0,
        Some(pulldown_cmark::Alignment::Right) => 1,
        Some(pulldown_cmark::Alignment::Center) => 2,
        _ => 4,
    };
    let factor = if compact { 1.0_f64 } else { 1.38_f64 };
    let settings = [
        Setting {
            specifier: 7,
            bytes: size_of::<f64>(),
            value: std::ptr::from_ref(&factor).cast(),
        },
        Setting {
            specifier: 0,
            bytes: size_of::<u8>(),
            value: std::ptr::from_ref(&alignment).cast(),
        },
    ];
    // SAFETY: line-height multiple takes CGFloat and alignment UInt8. CoreText
    // copies it synchronously. Create returns an owned immutable CF object.
    unsafe {
        let style = CTParagraphStyleCreate(settings.as_ptr(), settings.len());
        if style.is_null() {
            return Err(io::Error::other("Couldn’t create PDF paragraph style."));
        }
        Ok(CFType::wrap_under_create_rule(style))
    }
}

unsafe extern "C" fn release(info: *mut c_void) {
    // SAFETY: the delegate takes exactly one Box allocated in metrics().
    unsafe {
        drop(Box::from_raw(info.cast::<CGSize>()));
    }
}

unsafe extern "C" fn width(info: *mut c_void) -> f64 {
    // SAFETY: the immutable CGSize outlives every delegate callback.
    unsafe { (*info.cast::<CGSize>()).width }
}

unsafe extern "C" fn height(info: *mut c_void) -> f64 {
    // SAFETY: the immutable CGSize outlives every delegate callback.
    unsafe { (*info.cast::<CGSize>()).height }
}

unsafe extern "C" fn zero(_info: *mut c_void) -> f64 {
    0.
}

pub(super) fn metrics(size: CGSize) -> io::Result<CFType> {
    static CALLBACKS: Callbacks = Callbacks {
        version: 1,
        drop: release,
        ascent: height,
        descent: zero,
        width,
    };
    let info = Box::into_raw(Box::new(size)).cast();
    // SAFETY: the static v1 callback table matches CTRunDelegateCallbacks.
    // The returned CF object owns info. On failure reclaim it here.
    unsafe {
        let ptr = CTRunDelegateCreate(&CALLBACKS, info);
        if ptr.is_null() {
            release(info);
            return Err(io::Error::other("Couldn’t lay out a PDF image."));
        }
        Ok(CFType::wrap_under_create_rule(ptr))
    }
}

pub(super) fn rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
    CGRect::new(&CGPoint::new(x, y), &CGSize::new(w, h))
}

pub(super) fn color(rgb: u32) -> CGColor {
    let channel = |shift: u32| f64::from((rgb >> shift) & 0xff) / 255.;
    CGColor::rgb(channel(16), channel(8), channel(0), 1.)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Quote {
    Plain,
    Information,
    Warning,
}

pub(super) enum Mark {
    Image(CGImage, CGSize, bool),
    Table(super::text::Row),
    Link(String),
    Strike,
    Code,
    Quote(Quote),
}

pub(super) struct Span {
    pub start: isize,
    pub end: isize,
    /// Maximum end of this and all earlier spans, including nested links.
    pub through: isize,
    pub mark: Mark,
}

pub(super) fn picture(picture: PrintImage, factor: f64, max: CGSize, display: bool) -> Mark {
    let (w, h) = (f64::from(picture.width), f64::from(picture.height));
    let scale = factor.min(max.width / w).min(max.height / h);
    let width = picture.pixels.width() as usize;
    let height = picture.pixels.height() as usize;
    let provider = CGDataProvider::from_buffer(Arc::new(picture.pixels.into_raw()));
    let image = CGImage::new(
        width,
        height,
        8,
        32,
        width * 4,
        &CGColorSpace::create_device_rgb(),
        kCGImageAlphaLast,
        &provider,
        true,
        0,
    );
    Mark::Image(image, CGSize::new(w * scale, h * scale), display)
}

fn annotate(context: &CGContext, uri: &str, area: CGRect) {
    let text = CFString::new(uri);
    // SAFETY: text, PDF page and rectangle are valid for the duration of
    // the call. A failed URL conversion simply leaves readable link text.
    unsafe {
        let ptr = CFURLCreateWithString(null(), text.as_concrete_TypeRef(), null());
        if !ptr.is_null() {
            let url = CFURL::wrap_under_create_rule(ptr);
            CGPDFContextSetURLForRect(context.as_ptr(), url.as_concrete_TypeRef(), area);
        }
    }
}

/// CTFrame line origins are relative to the column's lower-left corner.
/// Limit each link rectangle or rule to the portion visible on this line.
pub(super) fn draw(
    context: &CGContext,
    frame: &CTFrame,
    column: CGRect,
    spans: &[Span],
    dark: bool,
) {
    let origin = column.origin;
    if !spans.is_empty() {
        for (line, point) in frame.get_lines().iter().zip(frame.get_line_origins(None)) {
            let range = line.get_string_range();
            let end = range.location + range.length;
            let start = spans.partition_point(|span| span.through <= range.location);
            let bounds = line.get_typographic_bounds();
            let x = |index| origin.x + point.x + line.get_string_offset_for_string_index(index);
            let y = origin.y + point.y;
            let active = spans[start..].iter().take_while(|span| span.start < end);
            if let Some(kind) = active.clone().find_map(|span| match span.mark {
                Mark::Quote(kind) if span.end > range.location => Some(kind),
                _ => None,
            }) {
                let accent = match (kind, dark) {
                    (Quote::Plain, true) => 0x858585,
                    (Quote::Plain, false) => 0xbdbdbd,
                    (Quote::Information, true) => 0x91c2f2,
                    (Quote::Information, false) => 0x215d9f,
                    (Quote::Warning, true) => 0xedb541,
                    (Quote::Warning, false) => 0xa46710,
                };
                let height = bounds.ascent + bounds.descent;
                let bottom = y - bounds.descent - height * 0.19;
                context.set_fill_color(&color(if dark { 0x242424 } else { 0xf6f6f6 }));
                context.fill_rect(rect(
                    origin.x - 5.,
                    bottom,
                    column.size.width + 5.,
                    height * 1.4,
                ));
                context.set_fill_color(&color(accent));
                context.fill_rect(rect(origin.x - 5., bottom, 1.8, height * 1.4));
            }
            for span in active {
                if span.end <= range.location {
                    continue;
                }
                let a = x(span.start.max(range.location));
                let b = x(span.end.min(end));
                let left = a.min(b);
                let width = (a - b).abs();
                let area = rect(
                    left,
                    y - bounds.descent,
                    width,
                    bounds.ascent + bounds.descent,
                );
                match &span.mark {
                    Mark::Image(image, size, _) => {
                        context.draw_image(rect(a, y, size.width, size.height), image)
                    }
                    Mark::Table(row) => row.paint(context, a, y, dark),
                    Mark::Link(target) if width > 0. => annotate(context, target, area),
                    Mark::Link(_) => {}
                    Mark::Strike => {
                        context.set_fill_color(&color(if dark { 0xcccccc } else { 0x383838 }));
                        context.fill_rect(rect(left, y + bounds.ascent * 0.36, width, 0.7));
                    }
                    Mark::Code => {
                        context.set_fill_color(&color(if dark { 0x333333 } else { 0xeeeeee }));
                        context.fill_rect(area);
                    }
                    Mark::Quote(_) => {}
                }
            }
        }
    }
    frame.draw(context);
}
