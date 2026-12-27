//! The preview and exported file share CoreText shaping and the same page
//! painter. The preview stops after one page and never publishes a file.
use super::{
    graphics::{self, rect},
    options::Options,
    text::{self, Flow},
};
use core_foundation::{
    base::{CFRange, TCFType},
    data::{CFData, CFDataCreateMutable, CFMutableDataRef},
};
use core_graphics::{
    context::CGContext,
    geometry::{CGRect, CGSize},
    path::CGPath,
    sys::CGContextRef,
};
use core_text::frame::CTFrameRef;
use foreign_types::ForeignType;
use obim_native_editor::surface::PrintResources;
use std::{ffi::c_void, io, ptr::null};

const MM: f64 = 72. / 25.4;

// The preview canvas must match the PDF even when its theme differs from the app.
pub(super) fn paper(dark: bool) -> u32 {
    if dark { 0x171717 } else { 0xffffff }
}

unsafe extern "C" {
    fn CGDataConsumerCreateWithCFData(data: CFMutableDataRef) -> *mut c_void;
    fn CGDataConsumerRelease(consumer: *mut c_void);
    fn CGPDFContextCreate(
        consumer: *mut c_void,
        bounds: &CGRect,
        info: *const c_void,
    ) -> CGContextRef;
    fn CGPDFContextBeginPage(context: CGContextRef, info: *const c_void);
    fn CGPDFContextEndPage(context: CGContextRef);
    fn CGPDFContextClose(context: CGContextRef);
    fn CTFrameGetVisibleStringRange(frame: CTFrameRef) -> CFRange;
}

fn canvas(page: CGRect) -> io::Result<(CFData, CGContext)> {
    let failed = || io::Error::other("Couldn’t create the PDF.");
    // SAFETY: the context retains its consumer and the consumer appends to
    // this private, growable CFData. Read it only after closing the context.
    unsafe {
        let bytes = CFDataCreateMutable(null(), 0);
        if bytes.is_null() {
            return Err(failed());
        }
        let data = CFData::wrap_under_create_rule(bytes);
        let consumer = CGDataConsumerCreateWithCFData(bytes);
        if consumer.is_null() {
            return Err(failed());
        }
        let raw = CGPDFContextCreate(consumer, &page, null());
        CGDataConsumerRelease(consumer);
        if raw.is_null() {
            return Err(failed());
        }
        Ok((data, CGContext::from_ptr(raw)))
    }
}

fn draw_column(
    context: &CGContext,
    area: CGRect,
    flow: &Flow,
    start: isize,
    dark: bool,
) -> io::Result<isize> {
    let frame = flow
        .layout
        .create_frame(CFRange::init(start, 0), &CGPath::from_rect(area, None));
    // SAFETY: the frame is live and no attributes change while drawing.
    let visible = unsafe { CTFrameGetVisibleStringRange(frame.as_concrete_TypeRef()) };
    if visible.length <= 0 || visible.location != start {
        return Err(io::Error::other(
            "Couldn’t fit a line on the PDF page. Try a smaller scale.",
        ));
    }
    context.save();
    graphics::draw(context, &frame, area, &flow.marks, dark);
    context.restore();
    Ok(start + visible.length)
}

pub(super) fn pdf(
    title: &str,
    source: &str,
    options: Options,
    editor_dark: bool,
    resources: &PrintResources,
    preview: bool,
) -> io::Result<CFData> {
    let scale = options.scale_percent / 100.;
    let dark = options.dark(editor_dark);
    let (width, height) = options.size_mm();
    let page = rect(0., 0., width * MM, height * MM);
    let margin = options.margin_mm * MM;
    let gap = options.column_gap_mm * MM;
    let columns = f64::from(options.columns);
    let usable = CGSize::new(
        page.size.width - 2. * margin,
        page.size.height - 2. * margin,
    );
    let column = (usable.width - (columns - 1.) * gap) / columns;
    let mut heading = if options.include_title && !title.is_empty() {
        Some(text::title(title, scale, dark)?)
    } else {
        None
    };
    let text = text::content(
        source,
        resources,
        scale,
        dark,
        CGSize::new(column, usable.height * 0.47),
        preview,
    )?;
    let (data, context) = canvas(page)?;
    let paper = graphics::color(paper(dark));
    let divider = graphics::color(if dark { 0x414141 } else { 0xdadada });
    let mut start = 0;
    let mut pages = 0;
    let mut result = Ok(());
    loop {
        // SAFETY: the PDF context is live and each page begins and ends on
        // this thread. Complete the page even when placing a column fails.
        unsafe {
            CGPDFContextBeginPage(context.as_ptr(), null());
        }
        context.set_fill_color(&paper);
        context.fill_rect(page);
        let mut room = usable.height;
        if let Some(title) = heading.take() {
            let (size, _) = title.layout.suggest_frame_size_with_constraints(
                CFRange::init(0, 0),
                null(),
                usable,
            );
            let block = (size.height.ceil() + 4.).min(usable.height);
            let bottom = page.size.height - margin - block;
            let area = rect(margin, bottom, usable.width, block);
            if draw_column(&context, area, &title, 0, dark).ok() != Some(title.length) {
                result = Err(io::Error::other(
                    "The note title does not fit. Reduce scale or turn off Note title.",
                ));
            }
            context.set_fill_color(&divider);
            context.fill_rect(rect(margin, bottom, usable.width, 0.65));
            room -= block + 18. * scale;
        }
        if room > 0. && result.is_ok() {
            for index in 0..options.columns {
                let x = margin + f64::from(index) * (column + gap);
                if index > 0 {
                    context.set_fill_color(&divider);
                    context.fill_rect(rect(x - gap / 2., margin, 0.5, room));
                }
                if start < text.length {
                    match draw_column(&context, rect(x, margin, column, room), &text, start, dark) {
                        Ok(next) => start = next,
                        Err(_) if room < usable.height => break,
                        Err(error) => {
                            result = Err(error);
                            break;
                        }
                    }
                }
            }
        }
        unsafe {
            CGPDFContextEndPage(context.as_ptr());
        }
        pages += 1;
        if start >= text.length || preview || result.is_err() {
            break;
        }
        if pages >= 20_000 {
            result = Err(io::Error::other("The document exceeds 20,000 PDF pages."));
            break;
        }
    }
    // SAFETY: no pages are open and no further drawing can occur.
    unsafe {
        CGPDFContextClose(context.as_ptr());
    }
    drop(context);
    result?;
    if !data.starts_with(b"%PDF-") || !data.trim_ascii_end().ends_with(b"%%EOF") {
        return Err(io::Error::other("Couldn’t create the PDF."));
    }
    Ok(data)
}
