//! Persist the same units, bounds and legacy font-size migration as Obim.
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Paper {
    #[default]
    A4,
    Letter,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Direction {
    #[default]
    Portrait,
    Landscape,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Theme {
    #[default]
    Current,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Options {
    pub page_size: Paper,
    pub orientation: Direction,
    pub theme: Theme,
    pub columns: u8,
    pub column_gap_mm: f64,
    pub margin_mm: f64,
    pub scale_percent: f64,
    pub include_title: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self::read(&Value::Null)
    }
}

impl Options {
    pub fn read(value: &Value) -> Self {
        let scale = value["scalePercent"]
            .as_f64()
            .or_else(|| value["fontSizePx"].as_f64().map(|px| px / 15. * 100.));
        Self {
            page_size: if value["pageSize"] == "letter" {
                Paper::Letter
            } else {
                Paper::A4
            },
            orientation: if value["orientation"] == "landscape" {
                Direction::Landscape
            } else {
                Direction::Portrait
            },
            theme: match value["theme"].as_str() {
                Some("dark") => Theme::Dark,
                Some("light") => Theme::Light,
                _ => Theme::Current,
            },
            columns: value["columns"]
                .as_u64()
                .filter(|n| (1..=3).contains(n))
                .unwrap_or(1) as u8,
            column_gap_mm: value["columnGapMm"].as_f64().unwrap_or(10.).clamp(4., 30.),
            margin_mm: value["marginMm"].as_f64().unwrap_or(15.).clamp(5., 35.),
            scale_percent: scale.unwrap_or(100.).clamp(50., 150.),
            include_title: value["includeTitle"].as_bool().unwrap_or(true),
        }
    }

    pub fn dark(self, editor_dark: bool) -> bool {
        match self.theme {
            Theme::Current => editor_dark,
            Theme::Light => false,
            Theme::Dark => true,
        }
    }

    pub fn size_mm(self) -> (f64, f64) {
        let (w, h) = match self.page_size {
            Paper::A4 => (210., 297.),
            Paper::Letter => (215.9, 279.4),
        };
        if self.orientation == Direction::Landscape {
            (h, w)
        } else {
            (w, h)
        }
    }
}
