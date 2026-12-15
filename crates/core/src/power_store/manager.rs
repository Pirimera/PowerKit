//! Package managers PowerStore knows about.
use super::{OperationKind, PackageKey, QueuedOperation};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ManagerKind {
    WinGet,
    Scoop,
    Chocolatey,
    Npm,
    Pnpm,
    Bun,
    Pip,
    Cargo,
    DotnetTool,
    PowerShell,
    PowerShell7,
    Vcpkg,
}

impl ManagerKind {
    /// Stable display order for managers sharing the npm package catalogue.
    pub const JS: [Self; 3] = [Self::Npm, Self::Pnpm, Self::Bun];

    pub fn is_js(self) -> bool {
        Self::JS.contains(&self)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::WinGet => "winget",
            Self::Scoop => "scoop",
            Self::Chocolatey => "chocolatey",
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Bun => "bun",
            Self::Pip => "pip",
            Self::Cargo => "cargo",
            Self::DotnetTool => "dotnet",
            Self::PowerShell => "powershell",
            Self::PowerShell7 => "powershell7",
            Self::Vcpkg => "vcpkg",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "winget" => Self::WinGet,
            "scoop" => Self::Scoop,
            "chocolatey" => Self::Chocolatey,
            "npm" => Self::Npm,
            "pnpm" => Self::Pnpm,
            "bun" => Self::Bun,
            "pip" => Self::Pip,
            "cargo" => Self::Cargo,
            "dotnet" => Self::DotnetTool,
            "powershell" => Self::PowerShell,
            "powershell7" => Self::PowerShell7,
            "vcpkg" => Self::Vcpkg,
            _ => return None,
        })
    }

    /// CLI managers can run from a user-chosen program; WinGet uses its COM API instead.
    pub fn supports_executable(self) -> bool {
        !matches!(self, Self::WinGet)
    }

    /// Managers whose operations honor an install scope (see [`InstallOptions::scope`]).
    pub fn supports_default_scope(self) -> bool {
        matches!(self, Self::WinGet)
    }

    /// Managers whose operations honor an installer architecture (see
    /// [`InstallOptions::architecture`]).
    pub fn supports_default_architecture(self) -> bool {
        matches!(self, Self::WinGet)
    }

    /// vcpkg builds every package for a triplet (one of [`VCPKG_TRIPLETS`]).
    pub fn supports_default_triplet(self) -> bool {
        matches!(self, Self::Vcpkg)
    }

    /// Managers whose install and update operations honor [`InstallOptions::version`].
    pub fn supports_version(self) -> bool {
        matches!(
            self,
            Self::WinGet | Self::Scoop | Self::Chocolatey | Self::Pip
        )
    }

    /// Managers that pass [`InstallOptions::extra_args`] to their command line.
    pub fn supports_extra_args(self) -> bool {
        matches!(self, Self::WinGet | Self::Chocolatey)
    }

    /// Whether the package options editor has any field this manager honors.
    pub fn supports_install_options(self) -> bool {
        self.supports_default_scope()
            || self.supports_default_architecture()
            || self.supports_version()
            || self.supports_extra_args()
    }

    /// A secondary manual route. The operation runner never evaluates these strings.
    pub fn install_hint(self) -> Option<&'static str> {
        match self {
            Self::WinGet => Some("https://aka.ms/getwinget"),
            Self::Scoop => Some("https://scoop.sh/"),
            Self::Chocolatey => Some("https://chocolatey.org/install"),
            Self::Npm => Some("winget install OpenJS.NodeJS.LTS"),
            Self::Pnpm => Some("https://pnpm.io/installation"),
            Self::Bun => Some("https://bun.com/docs/installation"),
            Self::Pip => Some("winget install Python.Python.3.13"),
            Self::Cargo => Some("winget install Rustlang.Rustup"),
            Self::DotnetTool => Some("winget install Microsoft.DotNet.SDK.10"),
            // Windows PowerShell ships with Windows.
            Self::PowerShell => None,
            Self::PowerShell7 => Some("winget install Microsoft.PowerShell"),
            Self::Vcpkg => Some("https://learn.microsoft.com/vcpkg/get_started/get-started"),
        }
    }
}

/// The approved target determines the entire operation. No imported option, URL,
/// saved argument or editable package ID is used as an installer command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManagerSetup {
    pub manager: ManagerKind,
    pub kind: OperationKind,
}

impl ManagerSetup {
    pub fn supported(self) -> bool {
        match self.kind {
            OperationKind::Install => self.manager != ManagerKind::PowerShell,
            OperationKind::Update => {
                matches!(self.manager, ManagerKind::WinGet | ManagerKind::Chocolatey)
            }
            OperationKind::Uninstall => false,
        }
    }

    /// Exact IDs on the community WinGet source. The other routes use the
    /// Store, a local Chocolatey upgrade, or the dedicated bootstrap worker.
    pub fn package_id(self) -> Option<&'static str> {
        if self.kind != OperationKind::Install {
            return None;
        }
        match self.manager {
            ManagerKind::Chocolatey => Some("Chocolatey.Chocolatey"),
            ManagerKind::Npm => Some("OpenJS.NodeJS.LTS"),
            ManagerKind::Pnpm => Some("pnpm.pnpm"),
            ManagerKind::Bun => Some("Oven-sh.Bun"),
            ManagerKind::Pip => Some("Python.Python.3.13"),
            ManagerKind::Cargo => Some("Rustlang.Rustup"),
            ManagerKind::DotnetTool => Some("Microsoft.DotNet.SDK.10"),
            ManagerKind::PowerShell7 => Some("Microsoft.PowerShell"),
            _ => None,
        }
    }

    /// A separate history source keeps retries on the manager review screen.
    pub fn history_key(self) -> PackageKey {
        PackageKey::new(self.manager, "PowerStore", self.manager.as_str())
    }

    pub fn operation(self) -> QueuedOperation {
        let key = if let Some(id) = self.package_id() {
            PackageKey::new(ManagerKind::WinGet, "winget", id)
        } else if self.manager == ManagerKind::Chocolatey {
            PackageKey::new(ManagerKind::Chocolatey, "chocolatey", "chocolatey")
        } else {
            self.history_key()
        };
        QueuedOperation {
            setup: Some(self),
            program: None,
            kind: self.kind,
            key,
            name: match self.manager {
                ManagerKind::WinGet => "WinGet (App Installer)",
                ManagerKind::Scoop => "Scoop",
                ManagerKind::Chocolatey => "Chocolatey",
                ManagerKind::Npm => "npm (Node.js LTS)",
                ManagerKind::Pnpm => "pnpm",
                ManagerKind::Bun => "Bun",
                ManagerKind::Pip => "pip (Python 3.13)",
                ManagerKind::Cargo => "Cargo (Rustup)",
                ManagerKind::DotnetTool => ".NET SDK 10",
                ManagerKind::PowerShell7 => "PowerShell 7",
                ManagerKind::Vcpkg => "vcpkg",
                ManagerKind::PowerShell => "Windows PowerShell",
            }
            .into(),
            installed: None,
            options: Default::default(),
        }
    }
}
