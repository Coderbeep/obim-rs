//! Fixed light source view for unstyled and very large documents. Its native
//! line shaper and painter must agree on font, size and baseline spacing.
pub const FONT: &str = "Helvetica";
pub const FONT_SIZE: f32 = 18.;
pub const LINE_HEIGHT: f32 = 26.;
pub const PAPER: u32 = 0xf7f7f7;
pub const INK: u32 = 0x242424;
pub const CARET: u32 = super::Palette::LIGHT.accent;
pub const WARNING: u32 = 0x92624a;
pub const SEARCH_RGBA: u32 = 0xffc64477;
pub const SELECTION_RGBA: u32 = 0x578bdd66;
