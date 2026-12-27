//! Keep pointer, keyboard and persisted layout values on the same path.
use super::{
    options::{Direction, Paper, Theme},
    *,
};

#[derive(Default)]
pub(super) struct Controls {
    pub row: Option<Field>,
    pub preview: bool,
    pub dragging: bool,
    pub bar: HitBox,
    #[cfg(feature = "markdown-check")]
    pub reset: HitBox,
    pub scroll: ScrollHandle,
    digit: Option<(u8, Instant)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Paper,
    Orientation,
    Columns,
    Theme,
    Scale,
    Margin,
    Gap,
    Title,
}

pub(super) const ROWS: [Field; 8] = [
    Field::Paper,
    Field::Orientation,
    Field::Columns,
    Field::Theme,
    Field::Scale,
    Field::Margin,
    Field::Gap,
    Field::Title,
];

impl Field {
    pub fn choices(self) -> &'static [&'static str] {
        match self {
            Self::Paper => &["A4", "Letter"],
            Self::Orientation => &["Portrait", "Landscape"],
            Self::Columns => &["1", "2", "3"],
            Self::Theme => &["Editor", "Light", "Dark"],
            _ => &[],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Paper => "Page size",
            Self::Orientation => "Orientation",
            Self::Columns => "Columns",
            Self::Theme => "Theme",
            Self::Scale => "Scale",
            Self::Margin => "Page margins",
            Self::Gap => "Column gap",
            Self::Title => "Note title",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Self::Paper => "Choose the paper format.",
            Self::Orientation => "Set the reading direction of each page.",
            Self::Columns => "Flow the note through one, two, or three columns.",
            Self::Theme => "Use the editor appearance or force a light or dark PDF.",
            Self::Scale => "Fit more or less of the note on every page. Press R to reset.",
            Self::Margin => "Set the space at the page edges. Type 5 to 35 mm.",
            Self::Gap => "Set the space between columns. Type 4 to 30 mm.",
            Self::Title => "Add the filename above the note body.",
        }
    }

    pub fn enabled(self, options: Options) -> bool {
        self != Self::Gap || options.columns > 1
    }

    pub fn value(self, options: Options) -> f64 {
        match self {
            Self::Paper => f64::from(options.page_size == Paper::Letter),
            Self::Orientation => f64::from(options.orientation == Direction::Landscape),
            Self::Columns => f64::from(options.columns - 1),
            Self::Theme => options.theme as u8 as f64,
            Self::Scale => options.scale_percent,
            Self::Margin => options.margin_mm,
            Self::Gap => options.column_gap_mm,
            Self::Title => f64::from(options.include_title),
        }
    }

    fn set(self, options: &mut Options, value: f64) {
        match self {
            Self::Paper => options.page_size = if value > 0. { Paper::Letter } else { Paper::A4 },
            Self::Orientation => {
                options.orientation = if value > 0. {
                    Direction::Landscape
                } else {
                    Direction::Portrait
                }
            }
            Self::Columns => options.columns = value.clamp(0., 2.) as u8 + 1,
            Self::Theme => {
                options.theme =
                    [Theme::Current, Theme::Light, Theme::Dark][value.clamp(0., 2.) as usize]
            }
            Self::Scale => options.scale_percent = ((value / 5.).round() * 5.).clamp(50., 150.),
            Self::Margin => options.margin_mm = value.clamp(5., 35.),
            Self::Gap => options.column_gap_mm = value.clamp(4., 30.),
            Self::Title => options.include_title = value > 0.,
        }
    }
}

impl Controls {
    fn select(&mut self, field: Field) {
        self.preview = false;
        self.row = Some(field);
        self.digit = None;
        self.scroll.scroll_to_item(field as usize);
    }

    fn advance(&mut self, options: Options, backwards: bool) {
        let n = ROWS.len();
        let delta = if backwards { n - 1 } else { 1 };
        let mut i = self
            .row
            .map_or(if backwards { 0 } else { n - 1 }, |field| field as usize);
        loop {
            i = (i + delta) % n;
            if ROWS[i].enabled(options) {
                self.select(ROWS[i]);
                return;
            }
        }
    }
}

impl AppView {
    pub(super) fn set_export_option(
        &mut self,
        field: Field,
        value: f64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.chrome.export.dialog.as_mut() else {
            return;
        };
        if self.busy || !field.enabled(dialog.options) {
            return;
        }
        let previous = dialog.options;
        dialog.controls.select(field);
        field.set(&mut dialog.options, value);
        if dialog.options != previous {
            dialog.error = self
                .explorer
                .store
                .save(PREFERENCES, &dialog.options)
                .err()
                .map(|e| format!("Couldn’t remember PDF settings. {e}"));
            self.refresh_export_preview(true, w, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn scale_export(&mut self, x: Pixels, w: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.chrome.export.dialog.as_mut() else {
            return;
        };
        let bounds = dialog.controls.bar.get();
        if bounds.size.width > px(0.) && !self.busy {
            dialog.controls.dragging = true;
            let position = (x - bounds.origin.x) / bounds.size.width;
            self.set_export_option(Field::Scale, 50. + f64::from(position) * 100., w, cx);
        }
    }

    pub(super) fn finish_scale(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.chrome.export.dialog.as_mut()
            && dialog.controls.dragging
        {
            dialog.controls.dragging = false;
            cx.notify();
        }
    }

    pub(super) fn switch_export_preview(&mut self, cx: &mut Context<Self>) {
        if !self.busy
            && let Some(dialog) = self.chrome.export.dialog.as_mut()
        {
            dialog.controls.preview = !dialog.controls.preview;
            cx.notify();
        }
    }

    pub(super) fn export_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(dialog) = self.chrome.export.dialog.as_mut() else {
            return;
        };
        if self.busy {
            return;
        }
        let key = e.keystroke.key.as_str();
        let controls = &mut dialog.controls;
        let options = dialog.options;
        let field = controls.row.unwrap_or(Field::Paper);
        let value = field.value(options);
        let step = if field == Field::Scale { 5. } else { 1. };
        match key {
            "escape" => self.close_export(w, cx),
            "enter" if !e.is_held => self.confirm_export(w, cx),
            "tab" | "up" | "down" => {
                controls.advance(
                    options,
                    key == "up" || (key == "tab" && e.keystroke.modifiers.shift),
                );
                cx.notify();
            }
            "left" | "-" => self.set_export_option(field, value - step, w, cx),
            "right" | "+" | "=" => self.set_export_option(field, value + step, w, cx),
            "space" | " " => {
                let next = match field {
                    Field::Title => 1. - value,
                    _ if !field.choices().is_empty() => (value + 1.) % field.choices().len() as f64,
                    _ => return,
                };
                self.set_export_option(field, next, w, cx);
            }
            "r" => self.set_export_option(Field::Scale, 100., w, cx),
            "p" if narrow(w) => self.switch_export_preview(cx),
            _ if matches!(field, Field::Gap | Field::Margin) => {
                if let Ok(n) = key.parse::<u8>()
                    && n < 10
                {
                    let now = cx.background_executor().now();
                    let first = controls
                        .digit
                        .filter(|(_, when)| now.duration_since(*when) < Duration::from_secs(2));
                    let value = first.map_or(n, |(tens, _)| tens * 10 + n);
                    self.set_export_option(field, f64::from(value), w, cx);
                    if first.is_none() && n <= 3 {
                        self.chrome.export.dialog.as_mut().unwrap().controls.digit = Some((n, now));
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) fn narrow(w: &Window) -> bool {
    zoom::base(w.viewport_size().width) < 730.
}
