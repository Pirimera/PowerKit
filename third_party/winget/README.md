# WinGet COM metadata

`Microsoft.Management.Deployment.winmd` comes from the MIT-licensed NuGet package
[Microsoft.WindowsPackageManager.ComInterop](https://www.nuget.org/packages/Microsoft.WindowsPackageManager.ComInterop/1.29.380)
version **1.29.380**. The packaged notices include the [MIT license](LICENSE)
from [winget-cli v1.29.380](https://github.com/microsoft/winget-cli/blob/v1.29.380/LICENSE).

PowerKit vendors only the out-of-proc winmd used for marshaling. It does not ship
the optional in-proc `Microsoft.Management.Deployment.dll`. The build copies this
file next to `powerkit.exe`; Packaged COM still runs inside App Installer.

When refreshing the pin, check the upstream license, update the version in
[`dependency_notices.rs`](../../scripts/dependency_notices.rs) and re-verify
search and installed listing on ARM64 and x64.
