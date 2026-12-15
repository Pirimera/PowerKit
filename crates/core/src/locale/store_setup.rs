//! PowerStore manager setup, including software installed alongside a manager.
use super::UiLanguage;
use crate::power_store::{ManagerKind, OperationKind};

pub struct SetupStrings {
    pub install: &'static str,
    pub recheck: &'static str,
    pub open_store: &'static str,
    pub needs_winget: &'static str,
    pub custom_path: &'static str,
    pub busy: &'static str,
    pub store: &'static str,
    pub waiting_for_store: &'static str,
    pub admin: &'static str,
    npm: &'static str,
    pnpm: &'static str,
    bun: &'static str,
    pip: &'static str,
    cargo: &'static str,
    dotnet: &'static str,
    powershell: &'static str,
    chocolatey: &'static str,
    upgrade_chocolatey: &'static str,
    scoop: &'static str,
    vcpkg: &'static str,
}

impl UiLanguage {
    pub fn store_setup(self) -> &'static SetupStrings {
        match self {
            Self::Turkish => &TR,
            Self::English => &EN,
            Self::Arabic => &AR,
        }
    }
}

impl SetupStrings {
    pub fn description(&self, manager: ManagerKind, kind: OperationKind) -> &'static str {
        match manager {
            ManagerKind::WinGet => self.store,
            ManagerKind::Npm => self.npm,
            ManagerKind::Pnpm => self.pnpm,
            ManagerKind::Bun => self.bun,
            ManagerKind::Pip => self.pip,
            ManagerKind::Cargo => self.cargo,
            ManagerKind::DotnetTool => self.dotnet,
            ManagerKind::PowerShell7 => self.powershell,
            ManagerKind::Chocolatey if kind == OperationKind::Update => self.upgrade_chocolatey,
            ManagerKind::Chocolatey => self.chocolatey,
            ManagerKind::Scoop => self.scoop,
            ManagerKind::Vcpkg => self.vcpkg,
            // Windows PowerShell is part of Windows and has no setup action.
            ManagerKind::PowerShell => "",
        }
    }
}

const TR: SetupStrings = SetupStrings {
    install: "Yükle",
    recheck: "Yeniden denetle",
    open_store: "Store’u aç",
    needs_winget: "Bu paket yöneticisini yüklemek için önce WinGet’i yükleyin veya etkinleştirin.",
    custom_path: "PowerStore’un paket yöneticisini bulabilmesi için program yolunu denetleyin veya otomatik algılamaya dönün.",
    busy: "İlerlemeyi İşlemler panelinden takip edebilirsiniz.",
    store: "WinGet için Microsoft Store’da App Installer sayfasını açıp yüklemeyi veya güncellemeyi orada tamamlayın.",
    waiting_for_store: "App Installer işlemini Microsoft Store’da tamamlayın. PowerStore, WinGet’in hazır olup olmadığını denetliyor.",
    admin: "Windows yönetici izni isteyebilir.",
    npm: "WinGet, Node.js LTS sürümünü ve npm’i yükleyecek.",
    pnpm: "WinGet, pnpm’in bağımsız sürümünü yükleyecek. Node.js ayrıca kurulmaz.",
    bun: "WinGet, Bun çalışma ortamını ve paket yöneticisini yükleyecek.",
    pip: "WinGet, pip ile birlikte Python 3.13’ü yükleyecek.",
    cargo: "WinGet, Rustup’ı yükleyecek. Rustup, Rust ve Cargo’yu kurar.",
    dotnet: "WinGet, .NET araçlarını yönetmek için .NET SDK 10’u yükleyecek.",
    powershell: "WinGet, PowerShell 7’yi yükleyecek. Windows PowerShell’i kullanmaya devam edebilirsiniz.",
    chocolatey: "WinGet, Chocolatey komut satırı aracını yükleyecek.",
    upgrade_chocolatey: "Chocolatey, kendi güncelleme komutunu çalıştıracak.",
    scoop: "Scoop, resmî kurulum betiğiyle yalnızca sizin hesabınıza yüklenecek. Windows PowerShell 5.1 ve betik çalıştırma izni gerekir. PowerKit’i yönetici yetkileri olmadan çalıştırın.",
    vcpkg: "Microsoft’un vcpkg deposu indirilecek ve kurulum betiği hesabınız için çalıştırılacak. Git, internet erişimi ve PowerShell betiklerini çalıştırma izni gerekir.",
};

const EN: SetupStrings = SetupStrings {
    install: "Install",
    recheck: "Check again",
    open_store: "Open Store",
    needs_winget: "Install or enable WinGet before installing this package manager.",
    custom_path: "Check the program path or switch back to automatic detection so PowerStore can find this manager.",
    busy: "Track the installation or update in Operations.",
    store: "To get WinGet, open App Installer in Microsoft Store and complete the installation or update there.",
    waiting_for_store: "Finish installing or updating App Installer in Microsoft Store. PowerStore is checking whether WinGet is ready.",
    admin: "Windows may ask for administrator permission.",
    npm: "WinGet will install Node.js LTS along with npm.",
    pnpm: "WinGet will install the standalone version of pnpm without a separate Node.js installation.",
    bun: "WinGet will install the Bun runtime and package manager.",
    pip: "WinGet will install Python 3.13 along with pip.",
    cargo: "WinGet will install Rustup, which sets up Rust and Cargo.",
    dotnet: "WinGet will install .NET SDK 10 to manage .NET tools.",
    powershell: "WinGet will install PowerShell 7 alongside Windows PowerShell.",
    chocolatey: "WinGet will install Chocolatey CLI.",
    upgrade_chocolatey: "Chocolatey will run its own upgrade command.",
    scoop: "The official Scoop script will install Scoop for your account. It requires Windows PowerShell 5.1 and permission to run scripts. Run PowerKit without administrator privileges.",
    vcpkg: "PowerStore will download Microsoft’s vcpkg repository and run its setup script for your account. This requires Git, internet access and permission to run PowerShell scripts.",
};

const AR: SetupStrings = SetupStrings {
    install: "تثبيت",
    recheck: "إعادة الفحص",
    open_store: "فتح المتجر",
    needs_winget: "ثبّت WinGet أو فعّله أولًا لتثبيت مدير الحزم هذا.",
    custom_path: "تحقق من مسار البرنامج أو ارجع إلى الكشف التلقائي ليتمكن PowerStore من العثور على مدير الحزم.",
    busy: "يمكنك متابعة التثبيت أو التحديث في «العمليات».",
    store: "للحصول على WinGet، افتح صفحة App Installer في Microsoft Store وأكمل التثبيت أو التحديث هناك.",
    waiting_for_store: "أكمل تثبيت App Installer أو تحديثه في Microsoft Store. يتحقق PowerStore من جاهزية WinGet.",
    admin: "قد يطلب Windows إذن المسؤول.",
    npm: "سيثبّت WinGet إصدار Node.js LTS مع npm.",
    pnpm: "سيثبّت WinGet الإصدار المستقل من pnpm دون تثبيت Node.js بشكل منفصل.",
    bun: "سيثبّت WinGet بيئة تشغيل Bun ومدير الحزم الخاص بها.",
    pip: "سيثبّت WinGet إصدار Python 3.13 مع pip.",
    cargo: "سيثبّت WinGet أداة Rustup التي تُعِدّ Rust وCargo.",
    dotnet: "سيثبّت WinGet حزمة ‎.NET SDK 10 لإدارة أدوات ‎.NET.",
    powershell: "سيثبّت WinGet إصدار PowerShell 7 إلى جانب Windows PowerShell.",
    chocolatey: "سيثبّت WinGet أداة Chocolatey CLI.",
    upgrade_chocolatey: "سيشغّل Chocolatey أمر التحديث الخاص به.",
    scoop: "سيُثبّت البرنامج النصي الرسمي أداة Scoop لحسابك فقط. يلزم Windows PowerShell 5.1 وإذن لتشغيل البرامج النصية. شغّل PowerKit دون صلاحيات المسؤول.",
    vcpkg: "سينزّل PowerStore مستودع vcpkg من Microsoft ويشغّل برنامج التثبيت النصي لحسابك. يلزم Git واتصال بالإنترنت وإذن لتشغيل برامج PowerShell النصية.",
};
