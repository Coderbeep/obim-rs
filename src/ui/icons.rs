//! Tintable GPUI masks for controls, menus and file glyphs.
//!
//! Use a mask constant for monochrome artwork or a composed element for
//! layered artwork. Individual features can pass their own static SVG data.
//! Attribution for Pierre Icons, Pierre Trees and Obim is in NOTICE.
use super::metrics;
use gpui::{prelude::*, *};

// Keep the names consumed by views and the browsable catalog in sync.
macro_rules! masks {
    ($($name:ident => $file:literal,)+) => {
        $(pub const $name: &[u8] = include_bytes!(concat!("icons/", $file, ".svg"));)+

        /// Every mask and its Rust identifier, including the layers of PDF.
        pub const ALL: &[(&str, &[u8])] = &[$((stringify!($name), $name),)+];
    };
}

masks! {
    ALIGN_CENTER => "AlignCenter",
    ALIGN_LEFT => "AlignLeft",
    ALIGN_RIGHT => "AlignRight",
    ARCHIVED => "Archived",
    ARROW_LEFT => "ArrowLeft",
    ARROW_RIGHT => "ArrowRight",
    ARROW_UP_RIGHT => "ArrowUpRight",
    BAN => "Ban",
    BOARD => "Board",
    BOOK => "Book",
    BOOKMARK => "Bookmark",
    BUG => "Bug",
    CALENDAR => "Calendar",
    CALENDAR_FRAME => "CalendarFrame",
    CANVAS => "Canvas",
    CHECK => "Check",
    CHECKBOX => "Checkbox",
    CHEVRON => "Chevron",
    CHEVRONS_CLOSE => "ChevronsClose",
    CLOCK => "Clock",
    CLOSE => "X",
    CODE => "Code",
    COPY => "Copy",
    COPY_FILL => "CopyFill",
    CUT => "Cut",
    DESKTOP => "Desktop",
    ELLIPSIS => "Ellipsis",
    EXPAND_ALL => "ExpandAll",
    EYE => "Eye",
    EYE_SLASH => "EyeSlash",
    FILE => "File",
    FILE_EXPORT => "FileExport",
    FILE_IMAGE => "FileImage",
    FILE_PLUS => "FilePlus",
    FILE_TEXT => "FileText",
    FILTER => "Filter",
    FLAG => "Flag",
    FLAG_FILL => "FlagFill",
    FOLDER => "Folder",
    FOLDERS => "Folders",
    FOLDER_OPEN => "FolderOpen",
    FOLDER_PLUS => "FolderPlus",
    FULLSCREEN => "Fullscreen",
    HASH => "Hash",
    HAND => "Hand",
    IMAGE => "Image",
    INFO => "Info",
    INPUT_SELECTION => "InputSelection",
    KEY => "Key",
    LANGUAGE_DEFAULT => "LanguageDefault",
    LANGUAGE_GO => "LanguageGo",
    LANGUAGE_JAVASCRIPT => "LanguageJavascript",
    LANGUAGE_PYTHON => "LanguagePython",
    LANGUAGE_RUST => "LanguageRust",
    LANGUAGE_TYPESCRIPT => "LanguageTypescript",
    LINK => "Link",
    LIST_CHECK => "ListCheck",
    LIST_UNORDERED => "ListUnordered",
    MINUS => "Minus",
    NEW_PANE => "OpenInNewPane",
    PARAGRAPH => "Paragraph",
    PASTE => "Paste",
    PAUSE => "Pause",
    PDF => "Pdf",
    PDF_LABEL => "PdfLabel",
    PENCIL => "Pencil",
    PIN => "Pin",
    PLUS => "Plus",
    REDO => "Redo",
    REFRESH => "Refresh",
    REMOVE_BOOKMARK => "BookmarkX",
    SEARCH => "Search",
    SETTINGS => "Gear",
    SIDEBAR_LEFT => "SidebarLeft",
    SIDEBAR_LEFT_OPEN => "SidebarLeftOpen",
    SIDEBAR_RIGHT => "SidebarRight",
    SIDEBAR_RIGHT_OPEN => "SidebarRightOpen",
    SIGNPOST => "Signpost",
    SORT_DOWN => "SortDown",
    SORT_UP => "SortUp",
    SUBTASKS => "Subtasks",
    TABLE_COLUMN_ADD => "TableColumnAdd",
    TABLE_ROW_ADD => "TableRowAdd",
    TAG => "Tag",
    TASK => "Task",
    TERMINAL => "Terminal",
    TEXT => "Text",
    TEXT_BOLD => "TextBold",
    TEXT_ITALICS => "TextItalics",
    THEMES => "Themes",
    TRASH => "Trash",
    TREE_ARCHIVE => "TreeArchive",
    TREE_CHEVRON => "TreeChevron",
    TREE_NOTE => "TreeNote",
    UNDO => "Undo",
    WRENCH => "Wrench",
    ZOOM_IN => "ZoomIn",
}

/// Direction is independent of the SVG artwork's original orientation.
/// The size is already in window pixels, including in fixed PDF toolbars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Right,
    Down,
    Left,
}

impl Direction {
    pub fn arrow(self, ink: u32, side: Pixels) -> Svg {
        use std::f32::consts::FRAC_PI_2;
        let (data, angle) = match self {
            Self::Left => (ARROW_LEFT, 0.),
            Self::Right => (ARROW_RIGHT, 0.),
            Self::Up => (ARROW_RIGHT, -FRAC_PI_2),
            Self::Down => (ARROW_RIGHT, FRAC_PI_2),
        };
        mask(data, ink)
            .size(side)
            .with_transformation(Transformation::rotate(radians(angle)))
    }

    pub fn chevron(self, ink: u32, side: Pixels) -> Svg {
        self.chevron_mask(CHEVRON, ink, side)
    }

    fn chevron_mask(self, data: &'static [u8], ink: u32, side: Pixels) -> Svg {
        use std::f32::consts::{FRAC_PI_2, PI};
        let angle = match self {
            Self::Left => FRAC_PI_2,
            Self::Right => -FRAC_PI_2,
            Self::Up => PI,
            Self::Down => 0.,
        };
        mask(data, ink)
            .size(side)
            .with_transformation(Transformation::rotate(radians(angle)))
    }

    pub fn disclosure(expanded: bool) -> Self {
        if expanded { Self::Down } else { Self::Right }
    }
}

/// Files uses Pierre Trees' narrower disclosure artwork.
pub fn tree_disclosure(expanded: bool, ink: u32, side: Pixels) -> Svg {
    Direction::disclosure(expanded).chevron_mask(TREE_CHEVRON, ink, side)
}

/// Show the open affordance on the side occupied by the hidden panel.
pub fn sidebar_icon(right: bool, visible: bool) -> &'static [u8] {
    match (right, visible) {
        (false, true) => SIDEBAR_LEFT,
        (false, false) => SIDEBAR_LEFT_OPEN,
        (true, true) => SIDEBAR_RIGHT,
        (true, false) => SIDEBAR_RIGHT_OPEN,
    }
}

/// Keep both layers at the caller's size, including at non-default zoom.
pub fn pdf_icon(size: Pixels) -> Div {
    div()
        .relative()
        .flex_shrink_0()
        .size(size)
        .child(mask(PDF, 0xc03e35).size(size))
        .child(
            mask(PDF_LABEL, 0xffffff)
                .size(size)
                .absolute()
                .top_0()
                .left_0(),
        )
}

/// A non-shrinking mask at the default icon size. Override for other densities.
pub fn mask(data: &'static [u8], color: u32) -> Svg {
    svg()
        .data(data)
        .text_color(rgb(color))
        .size(px(metrics::ICON))
        .flex_shrink_0()
}

/// Tintable paths and aliases from @obim/editor's shared/assets/icons.json.
pub fn language_icon(language: &str) -> (&'static str, &'static [u8], f32) {
    match language
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "python" | "py" => ("obim-lang-py", LANGUAGE_PYTHON, 12.),
        "javascript" | "js" | "jsx" => ("obim-lang-js", LANGUAGE_JAVASCRIPT, 12.),
        "typescript" | "ts" | "tsx" => ("obim-lang-ts", LANGUAGE_TYPESCRIPT, 12.),
        "rust" | "rs" => ("obim-lang-rs", LANGUAGE_RUST, 12.),
        "go" => ("obim-lang-go", LANGUAGE_GO, 16.),
        _ => ("obim-lang-default", LANGUAGE_DEFAULT, 12.),
    }
}
