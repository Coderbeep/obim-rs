//! Opaque sRGB roles. Resolve the appearance once per render. Paper, menus
//! and workspace chrome intentionally have different contrast requirements.
mod document;
pub mod plain;

pub use document::DocumentPalette;
use gpui::{Rgba, WindowAppearance, rgba};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    dark: bool,
    /// Window frame and tab strip.
    pub outside: u32,
    /// Behind fixed-paper pages in a reader.
    pub reader_canvas: u32,
    /// Sidebar or dialog.
    pub panel: u32,
    /// Raised control or field inside a panel.
    pub page: u32,
    pub text: u32,
    pub muted: u32,
    /// Persistent labels on panel backgrounds.
    pub label: u32,
    /// Low-emphasis hover on the page.
    pub hover: u32,
    /// Inset control, active tab or stronger hover on a panel.
    pub fill: u32,
    /// Current list row, distinct from a pointer hover.
    pub selected: u32,
    pub ring: u32,
    pub line: u32,
    /// Focus, insertion, links and image glyphs.
    pub accent: u32,
    pub archive: u32,
    pub error: u32,
    pub success: u32,
    pub primary_hover: u32,
}

impl Palette {
    // Neutral roles from Obim's globals.css, converted from OKLCH.
    pub const LIGHT: Self = Self {
        dark: false,
        outside: 0xf1f1f1,
        reader_canvas: 0xeeeeef,
        panel: 0xfafafa,
        page: 0xffffff,
        text: 0x0a0a0a,
        muted: 0x737373,
        label: 0x686868,
        hover: 0xf5f5f5,
        fill: 0xeeeeee,
        selected: 0xebebeb,
        ring: 0x868686,
        line: 0xe5e5e5,
        accent: 0x3171b2,
        archive: 0xad8301,
        error: 0xb3261e,
        success: 0x23784e,
        primary_hover: 0x343434,
    };
    pub const DARK: Self = Self {
        dark: true,
        outside: 0x171717,
        reader_canvas: 0x1b1b1d,
        panel: 0x232323,
        page: 0x141414,
        text: 0xfafafa,
        muted: 0xa1a1a1,
        label: 0xaaaaaa,
        hover: 0x262626,
        fill: 0x303030,
        selected: 0x343434,
        ring: 0x8c8c8c,
        line: 0x393939,
        accent: 0x66a0c8,
        archive: 0xdfb431,
        error: 0xffaaa1,
        success: 0x4fc88a,
        primary_hover: 0xd4d4d4,
    };

    /// An explicit preference wins. None follows the current window.
    pub fn resolve(preference: Option<bool>, appearance: WindowAppearance) -> Self {
        Self::for_dark(preference.unwrap_or(matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        )))
    }

    pub const fn for_dark(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }

    pub const fn dark(self) -> bool {
        self.dark
    }

    /// Controls on an inset row need a stronger hover than their background.
    pub const fn on_inset(self) -> Self {
        Self {
            hover: self.fill,
            ..self
        }
    }

    /// The rich text renderer caches the document roles separately.
    pub const fn document(self) -> DocumentPalette {
        if self.dark {
            document::DARK
        } else {
            document::LIGHT
        }
    }

    /// Strong scrim for the full-workspace settings and command surfaces.
    pub fn dialog_overlay(self) -> Rgba {
        rgba(if self.dark { 0x00000094 } else { 0x00000080 })
    }

    /// Use the same thumb contrast for custom two-axis scrollers.
    pub fn scroll_ink(self, active: bool) -> Rgba {
        rgba(match (self.dark, active) {
            (true, true) => 0xffffff70,
            (true, false) => 0xffffff47,
            (false, true) => 0x00000061,
            (false, false) => 0x00000038,
        })
    }

    pub(super) const fn menu(self) -> MenuPalette {
        MenuPalette {
            dark: self.dark,
            paper: if self.dark {
                self.document().popover
            } else {
                self.page
            },
            text: self.text,
            muted: self.muted,
            line: if self.dark { 0x404040 } else { self.line },
            hover: self.hover,
            danger: self.document().danger,
            danger_hover: if self.dark { 0x403131 } else { 0xfde5e7 },
            shadow: if self.dark { [0.34, 0.28] } else { [0.1; 2] },
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct MenuPalette {
    pub dark: bool,
    pub paper: u32,
    pub text: u32,
    pub muted: u32,
    pub line: u32,
    pub hover: u32,
    pub danger: u32,
    pub danger_hover: u32,
    pub shadow: [f32; 2],
}
