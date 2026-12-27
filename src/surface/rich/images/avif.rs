//! Use macOS ImageIO for AVIF. Only the first frame is previewed. Preserve
//! the original encoded file and validate its dimensions before decoding.
use core_foundation::{
    base::{CFType, CFTypeRef, TCFType},
    boolean::CFBoolean,
    data::{CFData, CFDataRef},
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::{CFString, CFStringRef},
};
use core_graphics::{
    color_space::CGColorSpace,
    context::CGContext,
    geometry::{CGPoint, CGRect, CGSize},
    image::{CGImage, CGImageAlphaInfo},
    sys,
};
use foreign_types::ForeignType;
use image::DynamicImage;
use std::ptr::null;

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: CFDataRef, options: CFDictionaryRef) -> CFTypeRef;
    fn CGImageSourceGetType(source: CFTypeRef) -> CFStringRef;
    fn CGImageSourceGetStatusAtIndex(source: CFTypeRef, index: usize) -> i32;
    fn CGImageSourceCopyPropertiesAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFDictionaryRef,
    ) -> CFDictionaryRef;
    fn CGImageSourceCreateImageAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFDictionaryRef,
    ) -> *mut sys::CGImage;
    static kCGImagePropertyPixelWidth: CFStringRef;
    static kCGImagePropertyPixelHeight: CFStringRef;
    static kCGImagePropertyOrientation: CFStringRef;
    static kCGImageSourceShouldCacheImmediately: CFStringRef;
}

pub(super) fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    // ImageIO can report a complete frame for an incomplete container.
    // Check outer ISO BMFF box lengths before passing it on.
    let mut rest = bytes;
    while !rest.is_empty() {
        let size = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?);
        let len = match size {
            0 if rest.len() >= 8 => rest.len(), // final box extends to EOF
            1 => {
                let extended = u64::from_be_bytes(rest.get(8..16)?.try_into().ok()?);
                if extended < 16 {
                    return None;
                }
                usize::try_from(extended).ok()?
            }
            8.. => size as usize,
            _ => return None,
        };
        rest = rest.get(len..)?;
    }
    let data = CFData::from_buffer(bytes);
    // SAFETY: ImageIO reads only the supplied in-memory CFData. Check all
    // nullable returns, own Create/Copy results, and borrow the UTI via Get.
    let (image, w, h, orientation) = unsafe {
        let source = CGImageSourceCreateWithData(data.as_concrete_TypeRef(), null());
        if source.is_null() {
            return None;
        }
        let source = CFType::wrap_under_create_rule(source);
        let source = source.as_CFTypeRef();
        let kind = CGImageSourceGetType(source);
        if kind.is_null() || CFString::wrap_under_get_rule(kind) != CFString::new("public.avif") {
            return None;
        }
        let props = CGImageSourceCopyPropertiesAtIndex(source, 0, null());
        if props.is_null() {
            return None;
        }
        let props: CFDictionary = CFDictionary::wrap_under_create_rule(props);
        let dimension = |key: CFStringRef| {
            let item = props.find(key.cast::<std::ffi::c_void>())?;
            let n = CFType::wrap_under_get_rule(*item)
                .downcast::<CFNumber>()?
                .to_i64()?;
            u32::try_from(n).ok()
        };
        let w = dimension(kCGImagePropertyPixelWidth)?;
        let h = dimension(kCGImagePropertyPixelHeight)?;
        if !super::allowed(w, h) {
            return None;
        }
        // Force the decoder to run here. A lazy CGImage can exist for a
        // truncated file and then silently draw a transparent rectangle.
        let options = CFDictionary::from_CFType_pairs(&[(
            CFString::wrap_under_get_rule(kCGImageSourceShouldCacheImmediately),
            CFBoolean::true_value(),
        )]);
        let image = CGImageSourceCreateImageAtIndex(source, 0, options.as_concrete_TypeRef());
        if image.is_null() {
            return None;
        }
        let image = CGImage::from_ptr(image);
        if CGImageSourceGetStatusAtIndex(source, 0) != 0 {
            return None;
        }
        let orientation = dimension(kCGImagePropertyOrientation)
            .and_then(|n| u8::try_from(n).ok())
            .and_then(image::metadata::Orientation::from_exif);
        (image, w, h, orientation)
    };
    if image.width() != w as usize || image.height() != h as usize {
        return None;
    }
    let mut buffer = CGContext::create_bitmap_context(
        None,
        w as usize,
        h as usize,
        8,
        4 * w as usize,
        &CGColorSpace::create_device_rgb(),
        CGImageAlphaInfo::CGImageAlphaPremultipliedLast as u32,
    );
    let bounds = CGRect::new(&CGPoint::new(0., 0.), &CGSize::new(w.into(), h.into()));
    buffer.clear_rect(bounds);
    buffer.draw_image(bounds, &image);
    // On systems without the AV1 decoder ImageIO can still return a
    // valid CGImage that paints nothing. Don't create an invisible embed.
    let pixels = buffer.data();
    if pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        return None;
    }
    let mut result = super::from_premultiplied(pixels.to_vec(), w, h)?;
    if let Some(orientation) = orientation {
        result.apply_orientation(orientation);
    }
    Some(result)
}

#[test]
fn truncated_avif_never_replaces_selected_text() {
    const AVIF: &[u8] = include_bytes!("../../../../tests/data/clipboard.avif");
    for cut in 1..AVIF.len() {
        assert!(super::prepare(vec![super::Input::Bytes(AVIF[..cut].to_vec())]).is_err());
    }
}
