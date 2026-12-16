//! The Screen Ruler toolbar and its current session, shared by the host and UI.
use powerkit_core::{locale::UiLanguage, screen_ruler::Mode, settings::AppTheme};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Model {
    pub language: UiLanguage,
    pub theme: AppTheme,
    /// System appearance for the toolbar when no explicit theme is requested.
    pub dark: bool,
    pub high_contrast: bool,
    /// Near the lower work-area edge, keep the toolbar anchored and expand upward.
    pub above: bool,
    pub mode: Mode,
    pub expanded: bool,
    pub rows: Vec<Row>,
    pub notice: Option<Notice>,
    /// The measurement session ended. Only its brief copy confirmation remains.
    pub notice_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Session-local identity, independent of list position and duplicate values.
    pub id: usize,
    pub text: String,
    pub mode: Mode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Tolerance(u8),
    Copied(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Initial pointer position in client DIPs, captured by the WinUI grip.
    BeginMove {
        x: f64,
        y: f64,
    },
    EndMove,
    Select(Mode),
    ToggleList,
    Copy(usize),
    Remove(usize),
    Highlight(Option<usize>),
    CopyAll,
    Clear,
    Close,
}

pub const TOOLS: [Mode; 4] = [
    Mode::Bounds,
    Mode::Spacing,
    Mode::Horizontal,
    Mode::Vertical,
];

/// Ctrl+1 through Ctrl+4 use the same ordering in every language.
pub fn shortcut(index: usize) -> Option<Mode> {
    TOOLS.get(index.checked_sub(1)?).copied()
}

/// Session rows use plain names, while toolbar labels also give the shortcut.
pub fn tool_labels(language: UiLanguage, mode: Mode) -> (&'static str, &'static str) {
    let text = language.strings();
    match mode {
        Mode::Bounds => (text.ruler_bounds, text.ruler_tip_bounds),
        Mode::Spacing => (text.ruler_spacing, text.ruler_tip_spacing),
        Mode::Horizontal => (text.ruler_horizontal, text.ruler_tip_horizontal),
        Mode::Vertical => (text.ruler_vertical, text.ruler_tip_vertical),
        Mode::None => (text.ruler_none, text.ruler_none),
    }
}

/// Client dimensions in DIPs. Only the leading grip in the first row moves
/// the toolbar. Long measurement lists scroll within their allotted height.
pub const GRIP: i32 = 27; // 7 margin + 16 handle + half of the 8 DIP gap.
pub const BAR_HEIGHT: i32 = 50;
pub const NOTICE_HEIGHT: i32 = 36;
pub const HEADER_HEIGHT: i32 = 46;
pub const ROW_HEIGHT: i32 = 42;
const WIDTH: i32 = 240;

pub fn rows_height(model: &Model) -> i32 {
    ROW_HEIGHT * model.rows.len().clamp(1, 5) as i32
}

pub fn size(model: &Model) -> (i32, i32) {
    if model.notice_only {
        return (WIDTH, NOTICE_HEIGHT);
    }
    let mut height = BAR_HEIGHT;
    if model.expanded {
        height += HEADER_HEIGHT + rows_height(model);
    }
    if model.notice.is_some() {
        height += NOTICE_HEIGHT;
    }
    (WIDTH, height)
}

pub struct Labels {
    pub selected: &'static str,
    pub grip: &'static str,
    pub list: &'static str,
    pub close_list: &'static str,
    pub empty: &'static str,
    pub copy: &'static str,
    pub remove: &'static str,
    pub copy_all: &'static str,
    pub clear: &'static str,
    pub copied: &'static str,
}

pub fn labels(language: UiLanguage) -> Labels {
    match language {
        UiLanguage::Turkish => Labels {
            selected: "Seçili",
            grip: "Taşımak için sürükleyin. Ölçüm listesini açmak veya kapatmak için sağ tıklayın ya da Ctrl+L tuşlarına basın.",
            list: "Ölçümler",
            close_list: "Ölçüm listesini kapat (Ctrl+L)",
            empty: "Henüz ölçüm yok.",
            copy: "Kopyala",
            remove: "Ölçümü kaldır",
            copy_all: "Tümünü kopyala",
            clear: "Tümünü temizle",
            copied: "Kopyalandı",
        },
        UiLanguage::English => Labels {
            selected: "Selected",
            grip: "Drag to move. Right-click or press Ctrl+L to show or hide the measurement list.",
            list: "Measurements",
            close_list: "Close measurement list (Ctrl+L)",
            empty: "No measurements yet.",
            copy: "Copy",
            remove: "Remove measurement",
            copy_all: "Copy all",
            clear: "Clear all",
            copied: "Copied",
        },
        UiLanguage::Arabic => Labels {
            selected: "محدد",
            grip: "اسحب للتحريك. انقر بزر الماوس الأيمن أو اضغط على Ctrl+L لإظهار قائمة القياسات أو إخفائها.",
            list: "القياسات",
            close_list: "إغلاق قائمة القياسات (Ctrl+L)",
            empty: "لا توجد قياسات بعد.",
            copy: "نسخ",
            remove: "إزالة القياس",
            copy_all: "نسخ الكل",
            clear: "مسح الكل",
            copied: "تم النسخ",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_match_the_localized_buttons() {
        assert_eq!(shortcut(0), None);
        assert_eq!(shortcut(5), None);
        for language in [UiLanguage::English, UiLanguage::Turkish, UiLanguage::Arabic] {
            for index in 1..=4 {
                let (_, tip) = tool_labels(language, shortcut(index).unwrap());
                assert!(tip.contains(&format!("Ctrl+{index}")));
            }
        }
    }

    #[test]
    fn toolbar_and_notice_sizes_do_not_depend_on_hidden_rows() {
        let mut model = Model::default();
        assert_eq!(size(&model), (240, 50));
        model.expanded = true;
        assert_eq!(size(&model), (240, 138));
        model.rows = (0..10)
            .map(|id| Row {
                id,
                mode: Mode::Bounds,
                text: "2 × 2".into(),
            })
            .collect();
        assert_eq!(size(&model), (240, 306));
        model.notice = Some(Notice::Tolerance(30));
        assert_eq!(size(&model), (240, 342));
        model.expanded = false;
        assert_eq!(size(&model), (240, 86));
        model.notice = Some(Notice::Copied("2 × 2".into()));
        model.notice_only = true;
        assert_eq!(size(&model), (240, 36));
    }
}
