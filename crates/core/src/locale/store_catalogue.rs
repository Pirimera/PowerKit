//! PowerStore catalogue panel strings.
use super::UiLanguage;

pub struct CatalogueStrings {
    pub title: &'static str,
    pub lead: &'static str,
    pub expand: &'static str,
    pub restore: &'static str,
    pub back: &'static str,
    pub searching: &'static str,
    pub empty: &'static str,
    pub failed: &'static str,
}

impl UiLanguage {
    pub fn catalogue(self) -> &'static CatalogueStrings {
        match self {
            Self::Turkish => &CatalogueStrings {
                title: "Yeni paket ara",
                lead: "Henüz yüklü olmayan paketleri bulmak için ad veya paket kimliği girin.",
                expand: "Paneli genişlet",
                restore: "Paneli daralt",
                back: "Arama sonuçlarına dön",
                searching: "Kataloglarda aranıyor…",
                empty: "Yüklü olmayan bir paket bulunamadı. Başka bir ad veya kaynak deneyin.",
                failed: "Arama tamamlanamadı. Yeniden deneyin.",
            },
            Self::English => &CatalogueStrings {
                title: "Find new packages",
                lead: "Enter a name or package ID to find packages that aren't installed yet.",
                expand: "Expand panel",
                restore: "Narrow panel",
                back: "Back to search results",
                searching: "Searching catalogs…",
                empty: "No new packages found. Try another name or source.",
                failed: "Search failed. Try again.",
            },
            Self::Arabic => &CatalogueStrings {
                title: "البحث عن حزم جديدة",
                lead: "أدخل اسم الحزمة أو معرّفها للعثور على حزم غير مثبّتة بعد.",
                expand: "توسيع اللوحة",
                restore: "تضييق اللوحة",
                back: "العودة إلى نتائج البحث",
                searching: "جارٍ البحث في الفهارس…",
                empty: "لم يتم العثور على حزم جديدة. جرّب اسمًا أو مصدرًا آخر.",
                failed: "تعذّر إكمال البحث. حاول مجددًا.",
            },
        }
    }

    pub fn catalogue_count(self, shown: usize, total: usize) -> String {
        match (self, shown < total) {
            (Self::Turkish, true) => format!("{total} paketten ilk {shown} paket gösteriliyor"),
            (Self::English, true) => format!("Showing the first {shown} of {total} packages"),
            (Self::Arabic, true) => format!("عرض أول {shown} حزمة من أصل {total}"),
            (Self::Turkish, false) => format!("{shown} sonuç"),
            (Self::English, false) if shown == 1 => "1 result".into(),
            (Self::English, false) => format!("{shown} results"),
            (Self::Arabic, false) => format!("النتائج {shown}"),
        }
    }
}
