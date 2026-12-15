//! PowerStore catalogue panel strings.
use super::UiLanguage;

pub struct CatalogueStrings {
    pub title: &'static str,
    pub lead: &'static str,
    pub public_registry: &'static str,
    pub expand: &'static str,
    pub restore: &'static str,
    pub back: &'static str,
    pub install_manager: &'static str,
    pub searching: &'static str,
    pub empty: &'static str,
    pub failed: &'static str,
}

impl UiLanguage {
    pub fn catalogue(self) -> &'static CatalogueStrings {
        match self {
            Self::Turkish => &CatalogueStrings {
                title: "Yeni paket ara",
                lead: "Aramak istediğiniz paketin adını veya kimliğini girin.",
                public_registry: "Arama metni herkese açık npm kataloğuna gönderilir.",
                expand: "Paneli genişlet",
                restore: "Paneli daralt",
                back: "Arama sonuçlarına dön",
                install_manager: "Kurulum yöneticisi",
                searching: "Paketler aranıyor…",
                empty: "Yeni paket bulunamadı. Başka bir ad veya kaynak deneyin.",
                failed: "Arama tamamlanamadı. Yeniden deneyin.",
            },
            Self::English => &CatalogueStrings {
                title: "Find packages",
                lead: "Enter a package name or ID to search.",
                public_registry: "Your search text goes to the public npm registry.",
                expand: "Expand panel",
                restore: "Restore panel width",
                back: "Back to search results",
                install_manager: "Install with",
                searching: "Searching for packages…",
                empty: "No new packages found. Try another name or source.",
                failed: "Search failed. Try again.",
            },
            Self::Arabic => &CatalogueStrings {
                title: "البحث عن حزم",
                lead: "أدخل اسم الحزمة أو معرّفها للبحث عنها.",
                public_registry: "يُرسَل نص البحث إلى سجلّ npm العام.",
                expand: "توسيع اللوحة",
                restore: "استعادة عرض اللوحة",
                back: "العودة إلى نتائج البحث",
                install_manager: "التثبيت باستخدام",
                searching: "جارٍ البحث عن الحزم…",
                empty: "لم يتم العثور على حزم جديدة. جرّب اسمًا أو مصدرًا آخر.",
                failed: "تعذّر إكمال البحث. حاول مجددًا.",
            },
        }
    }

    pub fn catalogue_count(self, shown: usize, total: usize) -> String {
        match (self, shown < total) {
            (Self::Turkish, true) => format!("{total} paketin ilk {shown} tanesi gösteriliyor"),
            (Self::English, true) => format!("Showing the first {shown} of {total} packages"),
            (Self::Arabic, true) => format!("عرض أول {shown} حزمة من أصل {total}"),
            (Self::Turkish, false) => format!("{shown} sonuç"),
            (Self::English, false) if shown == 1 => "1 result".into(),
            (Self::English, false) => format!("{shown} results"),
            (Self::Arabic, false) => format!("عدد النتائج ({shown})"),
        }
    }
}
