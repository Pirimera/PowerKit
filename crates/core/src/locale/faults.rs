//! Failures raised below the UI and shown to the user (Turkish, English, Arabic).

#[derive(Clone, Copy, Debug)]
pub struct FaultStrings {
    pub settings_location: &'static str,
    pub tray_icon: &'static str,
    pub tray_menu: &'static str,
    pub no_running_instance: &'static str,
    pub forward_failed: &'static str,
    pub unsupported_command: &'static str,
    pub invalid_file_list: &'static str,
    pub screen_context: &'static str,
    pub measure_surface: &'static str,
    pub no_display: &'static str,
    pub opacity_unreadable: &'static str,
}

pub const TR: FaultStrings = FaultStrings {
    settings_location: "Ayar klasörü bulunamadı (LOCALAPPDATA tanımlı değil)",
    tray_icon: "Bildirim alanı simgesi güncellenemedi",
    tray_menu: "Menü oluşturulamadı",
    no_running_instance: "Çalışan PowerKit penceresi bulunamadı",
    forward_failed: "Dosya listesi çalışan PowerKit'e iletilemedi",
    unsupported_command: "PowerKit artık bu komutu desteklemiyor.",
    invalid_file_list: "Dosya listesi okunamadı. Dosyaları yeniden seçin.",
    screen_context: "Ekran aygıt bağlamı alınamadı",
    measure_surface: "Ölçüm yüzeyi oluşturulamadı",
    no_display: "Ölçülecek ekran bulunamadı",
    opacity_unreadable: "Pencere saydamlığı okunamadı",
};

pub const EN: FaultStrings = FaultStrings {
    settings_location: "The settings folder could not be found (LOCALAPPDATA is not set)",
    tray_icon: "The notification area icon could not be updated",
    tray_menu: "The menu could not be created",
    no_running_instance: "No running PowerKit window was found",
    forward_failed: "The file list could not be passed to the running PowerKit",
    unsupported_command: "PowerKit no longer supports this command.",
    invalid_file_list: "Could not read the file list. Select the files again.",
    screen_context: "The screen device context could not be obtained",
    measure_surface: "The measurement surface could not be created",
    no_display: "No display was found to measure",
    opacity_unreadable: "The window transparency could not be read",
};

pub const AR: FaultStrings = FaultStrings {
    settings_location: "تعذر العثور على مجلد الإعدادات (LOCALAPPDATA غير معرّف)",
    tray_icon: "تعذر تحديث أيقونة منطقة الإشعارات",
    tray_menu: "تعذر إنشاء القائمة",
    no_running_instance: "لم يتم العثور على نافذة PowerKit قيد التشغيل",
    forward_failed: "تعذر تمرير قائمة الملفات إلى PowerKit قيد التشغيل",
    unsupported_command: "لم يعد PowerKit يدعم هذا الأمر.",
    invalid_file_list: "تعذرت قراءة قائمة الملفات. حدد الملفات مرة أخرى.",
    screen_context: "تعذر الحصول على سياق جهاز الشاشة",
    measure_surface: "تعذر إنشاء سطح القياس",
    no_display: "لم يتم العثور على شاشة للقياس",
    opacity_unreadable: "تعذرت قراءة شفافية النافذة",
};
