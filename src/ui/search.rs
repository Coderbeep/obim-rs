//! Shared chrome for command and file pickers. Hosts own the query editor,
//! result data and navigation. Use these logical heights for layout estimates.
use super::{Palette, mask, metrics, row, zoom::px};
use accesskit::Role;
use gpui::{prelude::*, *};
use std::ops::Range;

pub const HEADER_HEIGHT: f32 = 56.;
pub const FOOTER_HEIGHT: f32 = 40.;
pub const MAX_RESULTS_HEIGHT: f32 = 400.;
pub const LIST_INSET: f32 = 4.;

/// Commands and Quick Open share this anchor even while results arrive.
/// Reserve room for the taller search header and at least one full excerpt.
pub struct CommandSurface {
    pub width: f32,
    top: f32,
    pub query_height: f32,
    pub short: bool,
}

impl CommandSurface {
    pub fn new(viewport_width: f32, viewport_height: f32) -> Self {
        let width = if viewport_width <= 760. {
            (viewport_width - if viewport_width < 232. { 12. } else { 16. }).max(1.)
        } else {
            672.
        };
        let top = (0.12 * viewport_height).clamp(48., 112.).round();
        let filters = if width < 420. { 72. } else { 44. };
        let short =
            viewport_height < top + HEADER_HEIGHT + filters + 2. * LIST_INSET + 2. + 80. + 16.;
        Self {
            width,
            top: if short { 4. } else { top },
            query_height: if short { metrics::FIELD } else { HEADER_HEIGHT },
            short,
        }
    }

    pub fn card(&self, id: &'static str, title: &'static str, p: Palette) -> Stateful<Div> {
        super::dialog(id, title, p)
            .w(px(self.width))
            .rounded(px(10.))
            .bg(rgb(p.menu().paper))
    }

    pub fn overlay(&self, p: Palette) -> Div {
        super::backdrop()
            .bg(p.dialog_overlay())
            .flex_col()
            .pt(px(self.top))
    }

    /// Remaining logical height between the anchor and lower viewport inset.
    pub fn room(&self, height: f32) -> f32 {
        height - self.top - if self.short { 4. } else { 16. }
    }

    /// Bound a result list by its contents, the available room below the
    /// header and 55% of the viewport. Keep a single result usable if tight.
    pub fn results_height(
        &self,
        viewport_height: f32,
        chrome: f32,
        desired: f32,
        min_row: f32,
    ) -> f32 {
        desired
            .min(MAX_RESULTS_HEIGHT)
            .min((viewport_height * 0.55).max(min_row))
            .min((self.room(viewport_height) - chrome).max(min_row))
    }
}

/// Lead with an icon and append an optional scope, the editor and actions.
pub fn header(icon: &'static [u8], height: Pixels, tight: bool, p: Palette) -> Div {
    row()
        .h(height)
        .flex_shrink_0()
        .px(px(if tight { 7. } else { 16. }))
        .gap(px(if tight { 6. } else { 12. }))
        .border_b_1()
        .border_color(rgb(p.line))
        .child(mask(icon, p.muted))
}

/// Prefix a search with its mode and, when space permits, the current target.
pub fn scope(
    label: impl Into<SharedString>,
    target: Option<String>,
    max_width: Pixels,
    p: Palette,
) -> Div {
    row()
        .h(px(metrics::COMPACT))
        .gap(px(6.))
        .pr(px(8.))
        .border_r_1()
        .border_color(rgb(p.line))
        .text_size(px(metrics::BODY))
        .text_color(rgb(p.muted))
        .child(label.into())
        .when_some(target, |row, title| {
            row.child(
                div()
                    .max_w(max_width)
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.text))
                    .child(title),
            )
        })
}

/// Accept a lazy list, a uniform list or an empty state without imposing
/// a row height or taking over selection.
pub fn results(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    height: Pixels,
    inset: Pixels,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::ListBox)
        .relative()
        .aria_label(label)
        .px(px(LIST_INSET))
        .my(inset)
        .h(height)
        .overflow_hidden()
}

pub fn footer(p: Palette) -> Div {
    row()
        .h(px(FOOTER_HEIGHT))
        .flex_shrink_0()
        .px(px(16.))
        .border_t_1()
        .border_color(rgb(p.line))
        .text_size(px(metrics::DETAIL))
        .text_color(rgb(p.muted))
        .gap(px(6.))
}

// GPUI appends one run per span. Overlapping spans would paint extra
// characters, and a span inside a UTF-8 code point cannot be shaped.
fn normalized(text: &str, mut spans: Vec<Range<usize>>) -> Vec<Range<usize>> {
    spans.retain(|span| {
        !span.is_empty() && text.is_char_boundary(span.start) && text.is_char_boundary(span.end)
    });
    spans.sort_unstable_by_key(|span| span.start);
    spans.dedup_by(|next, previous| {
        if next.start > previous.end {
            return false;
        }
        previous.end = previous.end.max(next.end);
        true
    });
    spans
}

/// Accept UTF-8 byte ranges from [ranges] or another search engine.
/// Combine overlapping matches and skip empty, out-of-bounds or split-character ranges.
pub fn highlighted(
    text: impl Into<SharedString>,
    spans: Vec<Range<usize>>,
    p: Palette,
) -> StyledText {
    highlighted_with_color(text, spans, p.text)
}

/// Use a specific ink on custom surfaces such as document suggestions.
pub fn highlighted_with_color(
    text: impl Into<SharedString>,
    spans: Vec<Range<usize>>,
    color: u32,
) -> StyledText {
    let text = text.into();
    let highlights = normalized(&text, spans).into_iter().map(|range| {
        (
            range,
            HighlightStyle {
                color: Some(rgb(color).into()),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..Default::default()
            },
        )
    });
    StyledText::new(text).with_highlights(highlights)
}

/// Find case-insensitive tokens. Prefer literal matches, then subsequences.
/// Return non-overlapping UTF-8 byte ranges in the original text, including
/// when a single character expands in lowercase.
pub fn ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    ranges_with(text, query, str::to_lowercase)
}

/// GPUI requires original UTF-8 byte ranges. A folded grapheme can expand or
/// contract, for example I followed by a combining dot in Turkish.
pub fn ranges_with(text: &str, query: &str, lower: impl Fn(&str) -> String) -> Vec<Range<usize>> {
    use unicode_segmentation::UnicodeSegmentation;
    let positions = text.grapheme_indices(true).flat_map(|(start, original)| {
        let n = if original.is_ascii() {
            original.len()
        } else {
            lower(original).chars().count()
        };
        std::iter::repeat_n(start..start + original.len(), n)
    });
    // Fold whole strings for contextual mappings such as Σ → ς.
    let letters = lower(text).chars().zip(positions).collect::<Vec<_>>();
    let mut spans = Vec::new();
    for token in lower(query).split_whitespace() {
        let n = token.chars().count();
        if let Some(found) = letters
            .windows(n)
            .find(|window| window.iter().map(|(c, _)| *c).eq(token.chars()))
        {
            spans.push(found[0].1.start..found[n - 1].1.end);
            continue;
        }
        let mut rest = letters.iter();
        let checkpoint = spans.len();
        for ch in token.chars() {
            let Some((_, span)) = rest.find(|(candidate, _)| *candidate == ch) else {
                spans.truncate(checkpoint);
                break;
            };
            spans.push(span.clone());
        }
    }
    normalized(text, spans)
}

#[cfg(test)]
mod tests {
    use super::{normalized, ranges};

    #[test]
    fn external_matches_merge_without_extending_or_splitting_characters() {
        let overlaps = normalized("abcd", vec![1..3, 0..2, 1..2]);
        assert_eq!(overlaps.as_slice(), std::slice::from_ref(&(0..3)));
        let spans = vec![8..9, 0..1, 1..5, 6..8, 2..5, 1..3, 10..12, 0..0];
        assert_eq!(normalized("a🌿bcde", spans), vec![0..5, 6..9]);
    }

    #[test]
    fn highlight_prefers_literal_then_merges_only_complete_token_matches() {
        assert_eq!(
            ranges("P raw J PRJ", "prj").as_slice(),
            std::slice::from_ref(&(8..11))
        );
        assert_eq!(
            ranges("Project", "prj proj").as_slice(),
            std::slice::from_ref(&(0..4))
        );
        assert_eq!(ranges("Project", "prj xx"), vec![0..2, 3..4]);
        assert!(ranges("Project", "prx").is_empty());
        assert_eq!(ranges("🌗İstanbul", "🌗i bu"), vec![0..6, 10..12]);
        assert_eq!(ranges("日本語", "日語"), vec![0..3, 6..9]);
        assert_eq!(
            ranges("A ΟΔΟΣ B", "οδος").as_slice(),
            std::slice::from_ref(&(2..10))
        );
    }
}
