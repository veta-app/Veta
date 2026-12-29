//! Icons from the bundled Phosphor subset (`assets/phosphor-subset.ttf`), the
//! regular weight.
//!
//! To add an icon, add it below with its Phosphor name and codepoint (from the
//! `@phosphor-icons/web` package's `src/regular/selection.json`, in hex;
//! currently 2.1.2), then regenerate the subset with `scripts/icons.sh <path
//! to Phosphor.ttf>`. Icons Phosphor lacks are drawn in
//! `scripts/icon_glyphs.py` (codepoints from U+F000 that Phosphor leaves
//! free).

use iced::widget::{Text, text};
use iced::{Font, Pixels};

pub const FONT_BYTES: &[u8] = include_bytes!("../../assets/phosphor-subset.ttf");
/// The subset has a name of its own (`scripts/icon_glyphs.py`): fonts are found
/// by name, and one called "Phosphor" may be installed, without these icons.
pub const FONT: Font = Font::with_name("Veta Icons");

// Some icons are bundled for commands that are not wired up yet.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    FolderOpen,
    Save,
    SaveAll,
    Close,
    Undo,
    Redo,
    Columns,
    Trash,
    Filter,
    Rows,
    KeepColumns,
    RemoveColumns,
    KeepRows,
    RemoveRows,
    SortAsc,
    SortDesc,
    Type,
    Replace,
    Split,
    Merge,
    Rename,
    CaseUpper,
    Sigma,
    Calculator,
    Calendar,
    Function,
    MathSymbols,
    ListOrdered,
    Copy,
    PanelRight,
    ListTree,
    ChartColumn,
    Sun,
    Moon,
    Monitor,
    Settings,
    FileDown,
    FileUp,
    FilePlus,
    FillDown,
    Plus,
    TableProperties,
    Sliders,
    Help,
    Info,
    Keyboard,
    ChevronUp,
    ChevronDown,
    ChevronRight,
    Hash,
    Eraser,
    Scissors,
    InsertRows,
    InsertColumns,
    Swap,
    Paste,
    ArrowLeft,
    ArrowRight,
    Braces,
    Layers,
    FillUp,
    RecipeLoad,
    RecipeSave,
    Group,
    ListCollapse,
    ZoomIn,
    ZoomOut,
    ZoomReset,
}

impl Icon {
    pub fn codepoint(self) -> char {
        let code = match self {
            Icon::FolderOpen => 0xe256,      // folder-open
            Icon::Save => 0xe248,            // floppy-disk
            Icon::SaveAll => 0xf000,         // veta-save-as (own)
            Icon::Close => 0xe4f6,           // x
            Icon::Undo => 0xe08a,            // arrow-u-up-left
            Icon::Redo => 0xe08c,            // arrow-u-up-right
            Icon::Columns => 0xf005,         // veta-columns (own)
            Icon::Trash => 0xe4a6,           // trash
            Icon::Filter => 0xe266,          // funnel
            Icon::Rows => 0xf006,            // veta-rows (own)
            Icon::KeepColumns => 0xf007,     // veta-columns-keep (own)
            Icon::RemoveColumns => 0xf008,   // veta-columns-remove (own)
            Icon::KeepRows => 0xf009,        // veta-rows-keep (own)
            Icon::RemoveRows => 0xf00a,      // veta-rows-remove (own)
            Icon::SortAsc => 0xf002,         // veta-sort-a-z (own)
            Icon::SortDesc => 0xf003,        // veta-sort-z-a (own)
            Icon::Type => 0xe48a,            // text-t
            Icon::Replace => 0xe83c,         // swap
            Icon::Split => 0xed3c,           // arrows-split
            Icon::Merge => 0xed3e,           // arrows-merge
            Icon::Rename => 0xeb0a,          // textbox
            Icon::CaseUpper => 0xe6ee,       // text-aa
            Icon::Sigma => 0xeab8,           // sigma
            Icon::Calculator => 0xe538,      // calculator
            Icon::Calendar => 0xe10a,        // calendar-blank
            Icon::Function => 0xebe4,        // function
            Icon::MathSymbols => 0xe31e,     // math-operations
            Icon::ListOrdered => 0xe2f6,     // list-numbers
            Icon::Copy => 0xe1ca,            // copy
            Icon::PanelRight => 0xf004,      // veta-panel-right (own)
            Icon::ListTree => 0xee48,        // tree-view
            Icon::ChartColumn => 0xe150,     // chart-bar
            Icon::Sun => 0xe472,             // sun
            Icon::Moon => 0xe330,            // moon
            Icon::Monitor => 0xe32e,         // monitor
            Icon::Settings => 0xe270,        // gear
            Icon::FileDown => 0xe232,        // file-arrow-down
            Icon::FileUp => 0xe61e,          // file-arrow-up
            Icon::FilePlus => 0xe236,        // file-plus
            Icon::FillDown => 0xe05c,        // arrow-line-down
            Icon::Plus => 0xe3d4,            // plus
            Icon::TableProperties => 0xe476, // table
            Icon::Sliders => 0xe434,         // sliders-horizontal
            Icon::Help => 0xe3e8,            // question
            Icon::Info => 0xe2ce,            // info
            Icon::Keyboard => 0xe2d8,        // keyboard
            Icon::ChevronUp => 0xe13c,       // caret-up
            Icon::ChevronDown => 0xe136,     // caret-down
            Icon::ChevronRight => 0xe13a,    // caret-right
            Icon::Hash => 0xe2a2,            // hash
            Icon::Eraser => 0xe21e,          // eraser
            Icon::Scissors => 0xeae0,        // scissors
            Icon::InsertRows => 0xe59e,      // rows-plus-bottom
            Icon::InsertColumns => 0xe542,   // columns-plus-right
            Icon::Swap => 0xe0a0,            // arrows-left-right
            Icon::Paste => 0xe198,           // clipboard-text
            Icon::ArrowLeft => 0xe058,       // arrow-left
            Icon::ArrowRight => 0xe06c,      // arrow-right
            Icon::Braces => 0xe860,          // brackets-curly
            Icon::Layers => 0xe466,          // stack
            Icon::FillUp => 0xe066,          // arrow-line-up
            Icon::RecipeLoad => 0xe010,      // tray-arrow-down
            Icon::RecipeSave => 0xee52,      // tray-arrow-up
            Icon::Group => 0xe6ce,           // bounding-box
            Icon::ListCollapse => 0xe532,    // arrows-in-line-vertical
            Icon::ZoomIn => 0xe310,          // magnifying-glass-plus
            Icon::ZoomOut => 0xe30e,         // magnifying-glass-minus
            Icon::ZoomReset => 0xe30c,       // magnifying-glass
        };
        char::from_u32(code).unwrap_or('?')
    }
}

/// An icon as a text widget.
pub fn icon<'a>(icon: Icon, size: impl Into<Pixels>) -> Text<'a> {
    text(icon.codepoint())
        .font(FONT)
        .size(size)
        .line_height(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the font's name table (UTF-16) has `text`.
    fn names(text: &str) -> bool {
        let text: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        FONT_BYTES.windows(text.len()).any(|bytes| bytes == text)
    }

    #[test]
    fn the_font_has_the_name_asked_for() {
        let iced::font::Family::Name(family) = FONT.family else {
            panic!("the icons' font is asked for by name");
        };
        assert_eq!(family, "Veta Icons");
        assert!(names(family));
    }
}
