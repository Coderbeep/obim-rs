//! Paragraph-context CoreText wrapping and geometry. Indices exposed here are UTF-8 bytes.
use core_foundation::{
    attributed_string::{CFAttributedStringRef, CFMutableAttributedString},
    base::{CFIndex, CFRange, CFRelease, CFType, TCFType},
    string::{CFString, CFStringCreateWithCharacters},
};
use core_graphics::geometry::{CGPoint, CGSize};
use core_text::{
    font::{self, CTFont},
    line::{CTLine, CTLineRef},
    run::CTRunRef,
    string_attributes::kCTFontAttributeName,
};
use ropey::Rope;
use std::{cell::RefCell, collections::BTreeMap, ffi::c_void, ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CFStringTokenizerCreate(
        allocator: *const c_void,
        string: core_foundation::string::CFStringRef,
        range: CFRange,
        options: usize,
        locale: *const c_void,
    ) -> *const c_void;
    fn CFStringTokenizerAdvanceToNextToken(tokenizer: *const c_void) -> usize;
    fn CFStringTokenizerGetCurrentTokenRange(tokenizer: *const c_void) -> CFRange;
    fn CTRunDelegateCreate(callbacks: *const RunCallbacks, refcon: *mut c_void) -> *const c_void;
    fn CTTypesetterCreateWithAttributedString(string: CFAttributedStringRef) -> *const c_void;
    fn CTTypesetterCreateLine(typesetter: *const c_void, range: CFRange) -> CTLineRef;
    fn CTTypesetterSuggestClusterBreak(
        typesetter: *const c_void,
        start: CFIndex,
        width: f64,
    ) -> CFIndex;
    fn CTLineGetOffsetForStringIndex(line: CTLineRef, index: CFIndex, secondary: *mut f64) -> f64;
    fn CTRunGetStringRange(run: CTRunRef) -> CFRange;
    fn CTRunGetStatus(run: CTRunRef) -> u32;
    fn CTRunGetAdvances(run: CTRunRef, range: CFRange, advances: *mut CGSize);
}

/// Font and object ranges are UTF-8 bytes in the *display* paragraph.
#[derive(PartialEq)]
pub struct Face {
    pub range: Range<usize>,
    pub name: &'static str,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
}

#[derive(PartialEq)]
pub struct Attachment {
    pub at: usize,
    pub width: f64,
}

// CoreText retains a run delegate for each U+FFFC. Only width is delegated:
// the editor owns baseline, line height, and the lifetime of the painted image.
#[repr(C)]
struct RunCallbacks {
    version: CFIndex,
    dealloc: extern "C" fn(*mut c_void),
    ascent: extern "C" fn(*mut c_void) -> f64,
    descent: extern "C" fn(*mut c_void) -> f64,
    width: extern "C" fn(*mut c_void) -> f64,
}
extern "C" fn release_width(ptr: *mut c_void) {
    // SAFETY: this is the unique allocation passed to CTRunDelegateCreate.
    unsafe { drop(Box::from_raw(ptr.cast::<f64>())) }
}
extern "C" fn object_width(ptr: *mut c_void) -> f64 {
    // SAFETY: the referenced f64 is immutable until release_width.
    unsafe { *ptr.cast::<f64>() }
}
extern "C" fn zero_metric(_: *mut c_void) -> f64 {
    0.0
}

const CALLBACKS: RunCallbacks = RunCallbacks {
    version: 1,
    dealloc: release_width,
    ascent: zero_metric,
    descent: zero_metric,
    width: object_width,
};

struct Source {
    text: String,
    rope: Rope,
}
impl Source {
    fn utf16(&self, byte: usize) -> usize {
        self.rope.char_to_utf16_cu(self.rope.byte_to_char(byte))
    }
    fn byte(&self, utf16: usize) -> usize {
        self.rope.char_to_byte(
            self.rope
                .utf16_cu_to_char(utf16.min(self.rope.len_utf16_cu())),
        )
    }
}

pub struct CoreLayout {
    pub continuation: f32,
    typesetter: *const c_void,
    source: Rc<Source>,
    ranges: Vec<Range<usize>>,
    cache: RefCell<BTreeMap<usize, Rc<NativeRow>>>,
}
impl Drop for CoreLayout {
    fn drop(&mut self) {
        unsafe { CFRelease(self.typesetter) }
    }
}
impl CoreLayout {
    fn new(text: &str, width: f64) -> Result<Self, String> {
        Self::uniform(text, width, super::plain::FONT)
    }
    pub fn uniform(text: &str, width: f64, family: &str) -> Result<Self, String> {
        Self::styled(text, width, family, &[], &[], 0)
    }
    pub fn styled(
        text: &str,
        width: f64,
        family: &str,
        faces: &[Face],
        objects: &[Attachment],
        hanging_prefix: usize,
    ) -> Result<Self, String> {
        if !width.is_finite() || width <= 0. {
            return Err("invalid native layout width".into());
        }
        let font = font::new_from_name(family, f64::from(super::plain::FONT_SIZE))
            .map_err(|_| format!("missing font {family}"))?;
        let mut attributed = CFMutableAttributedString::new();
        // UTF-16 construction preserves a leading U+FEFF; UTF-8 CFString creation strips it.
        let utf16: Vec<_> = text.encode_utf16().collect();
        let string = unsafe {
            CFStringCreateWithCharacters(std::ptr::null(), utf16.as_ptr(), utf16.len() as _)
        };
        if string.is_null() {
            return Err("CoreFoundation string creation failed".into());
        }
        let string = unsafe { CFString::wrap_under_create_rule(string) };
        attributed.replace_str(&string, CFRange::init(0, 0));
        unsafe {
            attributed.set_attribute(
                CFRange::init(0, attributed.char_len()),
                kCTFontAttributeName,
                &font,
            );
        }
        let source = Rc::new(Source {
            text: text.into(),
            rope: Rope::from_str(text),
        });
        if attributed.char_len() as usize != source.rope.len_utf16_cu() {
            return Err("CoreFoundation altered the source UTF-16 length".into());
        }
        for face in faces {
            let from = source.utf16(face.range.start);
            let len = source.utf16(face.range.end) - from;
            if len == 0 {
                continue;
            }
            let font = font::new_from_name(face.name, face.size)
                .map_err(|_| format!("missing font {}", face.name))?;
            // Ask CoreText for the named instance. Cascadia's variable and
            // static releases use different PostScript names for bold faces.
            use core_text::font_descriptor::{kCTFontBoldTrait, kCTFontItalicTrait};
            let traits = if face.bold { kCTFontBoldTrait } else { 0 }
                | if face.italic { kCTFontItalicTrait } else { 0 };
            let font = if traits == 0 {
                font
            } else {
                font.clone_with_symbolic_traits(traits, kCTFontBoldTrait | kCTFontItalicTrait)
                    .unwrap_or(font)
            };
            unsafe {
                attributed.set_attribute(
                    CFRange::init(from as _, len as _),
                    kCTFontAttributeName,
                    &font,
                );
            }
        }
        for object in objects {
            let pos = source.utf16(object.at);
            let data = Box::into_raw(Box::new(object.width)).cast::<c_void>();
            // SAFETY: callbacks use the current 64-bit macOS CTRunDelegate ABI.
            // CFAttributedString retains the delegate beyond this local owner.
            unsafe {
                let ptr = CTRunDelegateCreate(&CALLBACKS, data);
                if ptr.is_null() {
                    release_width(data);
                    return Err("native run delegate unavailable".into());
                }
                let value = CFType::wrap_under_create_rule(ptr);
                attributed.set_attribute(
                    CFRange::init(pos as _, 1),
                    core_text::string_attributes::kCTRunDelegateAttributeName,
                    &value,
                );
            }
        }
        let typesetter =
            unsafe { CTTypesetterCreateWithAttributedString(attributed.as_concrete_TypeRef()) };
        if typesetter.is_null() {
            return Err("CoreText typesetter creation failed".into());
        }
        // Measure the actual projected list prefix, including a task attachment.
        // This is the same typesetter used for the text. Do not assume a fixed
        // width for spaces or a particular number of digits in a marker.
        let mut continuation = 0.;
        if hanging_prefix > 0 && text.is_char_boundary(hanging_prefix) {
            let length = source.utf16(hanging_prefix);
            // SAFETY: the prefix is in bounds. Create returns an owned line.
            let prefix =
                unsafe { CTTypesetterCreateLine(typesetter, CFRange::init(0, length as _)) };
            if !prefix.is_null() {
                let line = unsafe { CTLine::wrap_under_create_rule(prefix) };
                continuation = line.get_typographic_bounds().width.clamp(0., width * 0.6);
            }
        }
        // CoreText's word-break query rescans the remaining paragraph per row (quadratic).
        // Stream native line-break tokens once and measure each row with native cluster breaks.
        let tokenizer = unsafe {
            CFStringTokenizerCreate(
                std::ptr::null(),
                string.as_concrete_TypeRef(),
                CFRange::init(0, attributed.char_len()),
                3, // kCFStringTokenizerUnitLineBreak
                std::ptr::null(),
            )
        };
        if tokenizer.is_null() {
            unsafe {
                CFRelease(typesetter);
            }
            return Err("native line tokenizer creation failed".into());
        }
        let tokenizer = unsafe { CFType::wrap_under_create_rule(tokenizer) };
        let mut token_end = 0;
        let mut content_end = 0;
        let mut ranges = Vec::new();
        let mut start = 0;
        while start < text.len() {
            let native_start = source.utf16(start);
            let row_width = if start > 0 {
                (width - continuation).max(1.)
            } else {
                width
            };
            let cluster_count = unsafe {
                CTTypesetterSuggestClusterBreak(typesetter, native_start as _, row_width)
            };
            let cluster_end = native_start + cluster_count.max(0) as usize;
            let mut word_end = native_start;
            loop {
                if token_end <= native_start || content_end <= cluster_end {
                    if token_end > native_start {
                        word_end = token_end;
                    }
                    let kind = unsafe {
                        CFStringTokenizerAdvanceToNextToken(tokenizer.as_concrete_TypeRef())
                    };
                    if kind == 0 {
                        break;
                    }
                    let range = unsafe {
                        CFStringTokenizerGetCurrentTokenRange(tokenizer.as_concrete_TypeRef())
                    };
                    token_end = (range.location + range.length) as usize;
                    let byte_end = source.byte(token_end);
                    let mut trailing = 0;
                    for ch in source.text[..byte_end].chars().rev() {
                        if !ch.is_whitespace() || trailing + ch.len_utf16() > range.length as usize
                        {
                            break;
                        }
                        trailing += ch.len_utf16();
                    }
                    content_end = token_end - trailing;
                } else {
                    break;
                }
            }
            let count = if word_end > native_start {
                (word_end - native_start) as isize
            } else {
                cluster_count
            };
            if count <= 0 || native_start + count as usize > source.rope.len_utf16_cu() {
                unsafe {
                    CFRelease(typesetter);
                }
                return Err("CoreText failed to advance at a legal line break".into());
            }
            let native_end = native_start + count as usize;
            let end = source.byte(native_end);
            if end <= start || source.utf16(end) != native_end {
                unsafe {
                    CFRelease(typesetter);
                }
                return Err("CoreText returned a non-scalar line break".into());
            }
            ranges.push(start..end);
            start = end;
        }
        if ranges.is_empty() {
            ranges.push(0..0);
        }
        Ok(Self {
            continuation: continuation as f32,
            typesetter,
            source,
            ranges,
            cache: RefCell::new(BTreeMap::new()),
        })
    }
    pub fn rows(&self) -> &[Range<usize>] {
        &self.ranges
    }
    pub fn row_text(&self, row: usize) -> &str {
        &self.source.text[self.ranges[row].clone()]
    }
    pub fn retained_rows(&self) -> usize {
        self.cache.borrow().len()
    }
    pub fn row(&self, index: usize) -> Rc<NativeRow> {
        if let Some(row) = self.cache.borrow().get(&index) {
            return row.clone();
        }
        let range = self.ranges[index].clone();
        let start = self.source.utf16(range.start);
        let end = self.source.utf16(range.end);
        let native = unsafe {
            CTTypesetterCreateLine(
                self.typesetter,
                CFRange::init(start as _, (end - start) as _),
            )
        };
        assert!(!native.is_null(), "CoreText line creation failed");
        let line = unsafe { CTLine::wrap_under_create_rule(native) };
        let native_range = line.get_string_range();
        assert_eq!(native_range.location as usize, start);
        assert_eq!(native_range.length as usize, end - start);
        let row = Rc::new(NativeRow {
            line,
            range,
            source: self.source.clone(),
        });
        // Keep retained glyph storage bounded while logical row metadata covers the paragraph.
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= 128 {
            cache.clear();
        }
        cache.insert(index, row.clone());
        row
    }
}

pub struct NativeGlyph {
    pub font: CTFont,
    pub font_postscript: String,
    pub font_family: String,
    pub id: u32,
    pub x: f64,
    pub y: f64,
    pub advance: f64,
    pub source: usize,
}
pub struct NativeRow {
    line: CTLine,
    pub range: Range<usize>,
    source: Rc<Source>,
}
impl NativeRow {
    pub fn width(&self) -> f64 {
        self.line.get_typographic_bounds().width
    }
    pub fn ascent(&self) -> f64 {
        self.line.get_typographic_bounds().ascent
    }
    pub fn descent(&self) -> f64 {
        self.line.get_typographic_bounds().descent
    }
    pub fn offsets(&self, byte: usize) -> (f64, f64) {
        let mut secondary = 0.;
        let primary = unsafe {
            CTLineGetOffsetForStringIndex(
                self.line.as_concrete_TypeRef(),
                self.source
                    .utf16(byte.clamp(self.range.start, self.range.end)) as _,
                &mut secondary,
            )
        };
        (primary, secondary)
    }
    pub fn offset(&self, byte: usize, trailing: bool) -> f64 {
        let byte = byte.clamp(self.range.start, self.range.end);
        let (a, b) = self.offsets(byte);
        if (a - b).abs() < 0.001 {
            return a;
        }
        for run in self.line.glyph_runs().iter() {
            let r = unsafe { CTRunGetStringRange(run.as_concrete_TypeRef()) };
            let start = self.source.byte(r.location.max(0) as _);
            let end = self.source.byte((r.location + r.length).max(0) as _);
            if !((trailing && start < byte && byte <= end)
                || (!trailing && start <= byte && byte < end))
            {
                continue;
            }
            if byte != start && byte != end {
                return a;
            }
            let positions = run.positions();
            let mut advances = vec![CGSize::new(0., 0.); positions.len()];
            unsafe {
                CTRunGetAdvances(
                    run.as_concrete_TypeRef(),
                    CFRange::init(0, 0),
                    advances.as_mut_ptr(),
                );
            }
            let left = positions.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let right = positions
                .iter()
                .zip(&advances)
                .map(|(p, a)| p.x + a.width)
                .fold(f64::NEG_INFINITY, f64::max);
            let rtl = unsafe { CTRunGetStatus(run.as_concrete_TypeRef()) } & 1 != 0;
            let edge = if (byte == start) != rtl { left } else { right };
            return if (a - edge).abs() <= (b - edge).abs() {
                a
            } else {
                b
            };
        }
        a
    }
    pub fn hit(&self, x: f64) -> (usize, bool) {
        let native = self.line.get_string_index_for_position(CGPoint::new(x, 0.));
        let guessed = self
            .source
            .byte(native.max(0) as usize)
            .clamp(self.range.start, self.range.end);
        // Resolve to a legal grapheme caret in this visual row, including bidi junctions.
        let mut best = (guessed, false, f64::INFINITY);
        let text = &self.source.text[self.range.clone()];
        for byte in text
            .grapheme_indices(true)
            .map(|(i, _)| self.range.start + i)
            .chain(std::iter::once(self.range.end))
        {
            let a = self.offset(byte, false);
            let b = self.offset(byte, true);
            for (trailing, offset) in [(false, a), (true, b)] {
                let distance = (offset - x).abs();
                if distance < best.2 || ((distance - best.2).abs() < 0.001 && byte == guessed) {
                    best = (byte, trailing, distance);
                }
            }
        }
        (best.0, best.1)
    }
    pub fn glyphs(&self) -> Vec<NativeGlyph> {
        let mut result = Vec::new();
        for run in self.line.glyph_runs().iter() {
            let attributes = run.attributes().expect("CoreText run attributes");
            let font = attributes
                .get(CFString::new("NSFont"))
                .downcast::<CTFont>()
                .expect("CoreText run font");
            let font_postscript = font.postscript_name();
            let font_family = font.family_name();
            let count = run.glyph_count() as usize;
            let mut advances = vec![CGSize::new(0., 0.); count];
            unsafe {
                CTRunGetAdvances(
                    run.as_concrete_TypeRef(),
                    CFRange::init(0, 0),
                    advances.as_mut_ptr(),
                );
            }
            let ids = run.glyphs();
            let positions = run.positions();
            let indices = run.string_indices();
            for i in 0..count {
                result.push(NativeGlyph {
                    font_postscript: font_postscript.clone(),
                    font_family: font_family.clone(),
                    font: font.clone(),
                    id: ids[i] as _,
                    x: positions[i].x,
                    y: positions[i].y,
                    advance: advances[i].width,
                    source: self.source.byte(indices[i].max(0) as _),
                });
            }
        }
        result
    }
    pub fn selection(&self, selection: Range<usize>) -> Vec<(f64, f64)> {
        let mut intervals = Vec::new();
        for run in self.line.glyph_runs().iter() {
            let r = unsafe { CTRunGetStringRange(run.as_concrete_TypeRef()) };
            let start = self.source.byte(r.location.max(0) as _);
            let end = self.source.byte((r.location + r.length).max(0) as _);
            let selected = selection.start.max(start)..selection.end.min(end);
            if selected.start >= selected.end {
                continue;
            }
            let positions = run.positions();
            let mut advances = vec![CGSize::new(0., 0.); positions.len()];
            unsafe {
                CTRunGetAdvances(
                    run.as_concrete_TypeRef(),
                    CFRange::init(0, 0),
                    advances.as_mut_ptr(),
                );
            }
            let left = positions.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let right = positions
                .iter()
                .zip(&advances)
                .map(|(p, a)| p.x + a.width)
                .fold(f64::NEG_INFINITY, f64::max);
            let rtl = unsafe { CTRunGetStatus(run.as_concrete_TypeRef()) } & 1 != 0;
            let endpoint = |byte: usize, edge: f64| {
                let (a, b) = self.offsets(byte);
                if (a - edge).abs() <= (b - edge).abs() {
                    a
                } else {
                    b
                }
            };
            let a = if selected.start == start {
                endpoint(start, if rtl { right } else { left })
            } else {
                self.offset(selected.start, false)
            };
            let b = if selected.end == end {
                endpoint(end, if rtl { left } else { right })
            } else {
                self.offset(selected.end, false)
            };
            intervals.push((a.min(b), a.max(b)));
        }
        intervals
    }
}

/// Window-free native regression checks, also called by the editor's self-check.
pub fn self_check() {
    let words = CoreLayout::new("one two three", 42.).unwrap();
    assert_eq!(words.rows()[0], 0..4);
    // Emergency wrapping uses native cluster breaks, which may split a potential ligature.
    let narrow = CoreLayout::new("\u{feff}prefix", 17.).unwrap();
    assert_eq!(narrow.rows(), &[0..5, 5..7, 7..9]);
    let long = CoreLayout::new(&"x".repeat(100_000), 900.).unwrap();
    assert_eq!(long.rows().len(), 1000);
    assert_eq!(long.retained_rows(), 0);
    for index in [0, 999] {
        assert_eq!(long.row(index).range, long.rows()[index]);
    }
    for width in [0., -1., f64::NAN, f64::INFINITY] {
        assert!(CoreLayout::new("abc", width).is_err());
    }
    let cases = [
        "",
        "abc אבג xyz",
        "مرحبا بالعالم abc",
        "ffi office affinity",
        "a\u{301} 👩‍👩‍👧‍👦 z",
        "\u{feff}prefix",
        "abc \u{202b}אבג xyz more words\u{202c} tail",
        "one two-long words   	 remainder",
        "漢字ひらがな 한국어 文。字（括弧）",
        "non\u{a0}breaking soft\u{ad}hyphen zero\u{200b}width",
        "                    xyz     ",
    ];
    for text in cases {
        for width in [1., 17., 47., 60., 87., 120., 1000.] {
            let layout = CoreLayout::new(text, width).unwrap();
            assert_eq!(layout.retained_rows(), 0);
            assert_eq!(layout.rows().first().unwrap().start, 0);
            assert_eq!(layout.rows().last().unwrap().end, text.len());
            let boundaries: Vec<_> = text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain(std::iter::once(text.len()))
                .collect();
            for pair in layout.rows().windows(2) {
                assert_eq!(pair[0].end, pair[1].start);
            }
            for (i, range) in layout.rows().iter().enumerate() {
                assert!(boundaries.contains(&range.start) && boundaries.contains(&range.end));
                assert_eq!(layout.row_text(i), &text[range.clone()]);
                let row = layout.row(i);
                assert!(row.width().is_finite());
                assert!(row.ascent().is_finite() && row.descent().is_finite());
                for glyph in row.glyphs() {
                    assert!(glyph.source >= range.start && glyph.source < range.end);
                    assert!(text.is_char_boundary(glyph.source));
                    assert!(!glyph.font_postscript.is_empty() && !glyph.font_family.is_empty());
                    assert_eq!(glyph.font.postscript_name(), glyph.font_postscript);
                    assert!(glyph.id <= u16::MAX as u32);
                    assert!(
                        glyph.x.is_finite() && glyph.y.is_finite() && glyph.advance.is_finite()
                    );
                }
                let mut carets = Vec::new();
                for &byte in boundaries
                    .iter()
                    .filter(|&&b| b >= range.start && b <= range.end)
                {
                    for trailing in [false, true] {
                        carets.push((byte, trailing, row.offset(byte, trailing)));
                    }
                }
                for &(byte, _, x) in &carets {
                    if carets
                        .iter()
                        .any(|&(other, _, other_x)| other != byte && (other_x - x).abs() < 0.01)
                    {
                        continue;
                    }
                    let (hit, trailing) = row.hit(x);
                    assert_eq!(hit, byte, "caret round trip: {text:?} {range:?} x={x}");
                    assert!((row.offset(hit, trailing) - x).abs() < 0.01);
                }
                for &(byte, _, _) in &carets {
                    for (left, right) in row.selection(byte..range.end) {
                        assert!(left.is_finite() && right.is_finite() && left <= right);
                    }
                }
            }
        }
    }
    let hebrew = CoreLayout::new("abc אבג xyz", 1000.).unwrap();
    let row = hebrew.row(0);
    assert!(row.offset(8, false) < row.offset(6, false));
    assert!(row.offset(6, false) < row.offset(4, false));
    let sources: Vec<_> = row
        .glyphs()
        .into_iter()
        .filter(|g| (4..10).contains(&g.source))
        .map(|g| g.source)
        .collect();
    assert_eq!(sources, vec![8, 6, 4]);
    for glyph in row
        .glyphs()
        .into_iter()
        .filter(|g| (4..10).contains(&g.source))
    {
        assert!((row.offset(glyph.source, false) - glyph.x - glyph.advance).abs() < 0.01);
        assert!((row.offset(glyph.source + 2, true) - glyph.x).abs() < 0.01);
        let intervals = row.selection(glyph.source..glyph.source + 2);
        assert_eq!(intervals.len(), 1);
        assert!((intervals[0].0 - glyph.x).abs() < 0.01);
        assert!((intervals[0].1 - glyph.x - glyph.advance).abs() < 0.01);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_paragraph_geometry() {
        super::self_check();
    }
}
