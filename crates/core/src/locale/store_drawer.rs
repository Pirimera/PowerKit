//! PowerStore package details, operation queue and history.
use super::UiLanguage;

#[derive(Clone, Copy, Debug)]
pub struct DrawerStrings {
    pub activity: &'static str,
    pub running: &'static str,
    pub waiting: &'static str,
    pub search_history: &'static str,
    pub all_kinds: &'static str,
    pub all_outcomes: &'static str,
    pub no_matches: &'static str,
    pub show_history: &'static str,
    pub diagnostics: &'static str,
    pub output: &'static str,
    pub copy_output: &'static str,
    pub truncated: &'static str,
    pub retry: &'static str,
    pub save_install: &'static str,
    pub save_update: &'static str,
    pub invalid_options: &'static str,
    pub installed_version: &'static str,
    pub offered_version: &'static str,
    pub compact_rows: &'static str,
    pub show_ids: &'static str,
    pub show_dates: &'static str,
}

impl UiLanguage {
    pub fn store_drawer(self) -> &'static DrawerStrings {
        match self {
            Self::Turkish => &TR,
            Self::English => &EN,
            Self::Arabic => &AR,
        }
    }
}

const TR: DrawerStrings = DrawerStrings {
    activity: "İşlemler",
    running: "Devam eden işlem",
    waiting: "Bekleyenler",
    search_history: "Paket adına veya kimliğine göre ara…",
    all_kinds: "Tüm işlem türleri",
    all_outcomes: "Tüm sonuçlar",
    no_matches: "Filtrelerle eşleşen kayıt bulunamadı.",
    show_history: "Tüm geçmişi göster",
    diagnostics: "Bu oturumdaki hatalar",
    output: "İşlem çıktısı",
    copy_output: "Çıktıyı kopyala",
    truncated: "İşlem çıktısı 4 KiB ile sınırlandırıldı.",
    retry: "Yeniden dene",
    save_install: "Kaydet ve kur",
    save_update: "Kaydet ve güncelle",
    invalid_options: "Her seçeneği tek satıra yazın. Sürüm numarasında | karakterini kullanmayın.",
    installed_version: "Yüklü sürüm",
    offered_version: "Kullanılabilir sürüm",
    compact_rows: "Kompakt satırlar",
    show_ids: "Paket kimliklerini göster",
    show_dates: "Tarihleri göster",
};

const EN: DrawerStrings = DrawerStrings {
    activity: "Operations",
    running: "In progress",
    waiting: "Pending",
    search_history: "Search by package name or ID…",
    all_kinds: "All operation types",
    all_outcomes: "All outcomes",
    no_matches: "No entries match these filters.",
    show_history: "Show all history",
    diagnostics: "Errors in this session",
    output: "Operation output",
    copy_output: "Copy output",
    truncated: "Saved output is limited to 4 KiB.",
    retry: "Retry",
    save_install: "Save and install",
    save_update: "Save and update",
    invalid_options: "Keep each option on one line. Remove any | characters from the version.",
    installed_version: "Installed version",
    offered_version: "Available version",
    compact_rows: "Compact rows",
    show_ids: "Show package IDs",
    show_dates: "Show dates",
};

const AR: DrawerStrings = DrawerStrings {
    activity: "العمليات",
    running: "قيد التنفيذ",
    waiting: "قيد الانتظار",
    search_history: "البحث باسم الحزمة أو معرّفها…",
    all_kinds: "كل أنواع العمليات",
    all_outcomes: "كل النتائج",
    no_matches: "لا توجد سجلات تطابق عوامل التصفية.",
    show_history: "عرض السجل بالكامل",
    diagnostics: "أخطاء هذه الجلسة",
    output: "مخرجات العملية",
    copy_output: "نسخ المخرجات",
    truncated: "يقتصر حجم المخرجات المحفوظة على 4 KiB.",
    retry: "إعادة المحاولة",
    save_install: "حفظ وتثبيت",
    save_update: "حفظ وتحديث",
    invalid_options: "اكتب كل خيار في سطر واحد. لا تستخدم الرمز | في رقم الإصدار.",
    installed_version: "الإصدار المثبّت",
    offered_version: "الإصدار المتاح",
    compact_rows: "صفوف متقاربة",
    show_ids: "إظهار معرّفات الحزم",
    show_dates: "إظهار التواريخ",
};
