# Builds Remvanta for Windows: the Rust core, the license texts, then the WinUI 3 app.
#
#   pwsh apps/windows/build.ps1 [-Configuration Debug|Release] [-Platform x64|ARM64] [-Installer]
#
# Needs, on a Windows 10 or 11 PC: the .NET 10 SDK, Rust (MSVC toolchain), the Visual Studio
# Build Tools with the C++ workload (libwebrtc links with them), and cargo-about
# (cargo install cargo-about --locked --features cli).
# A Debug build is a development copy: its own name ("Remvanta Dev") and its own data folder.
# The result is a folder. With -Installer (Release only) it also makes
# build\Remvanta-<version>-<platform>-Setup.exe with NSIS 3 (makensis on PATH), which is what
# people download and what the app updates itself with. Nothing is code signed.
#
# This script and the app were written on a Mac and have NOT been run yet. Expect to fix
# things the first time, and correct this note when it has been built.
param(
    [ValidateSet('Debug', 'Release')] [string] $Configuration = 'Debug',
    [ValidateSet('x64', 'ARM64')] [string] $Platform = 'x64',
    [switch] $Installer
)
if ($Installer -and $Configuration -ne 'Release') { throw '-Installer needs -Configuration Release: a development copy is never installed.' }
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$here = $PSScriptRoot
$root = Resolve-Path (Join-Path $here '..\..')
$core = Join-Path $root 'core'
$target = if ($Platform -eq 'ARM64') { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
$rid = if ($Platform -eq 'ARM64') { 'win-arm64' } else { 'win-x64' }
$profileFolder = if ($Configuration -eq 'Release') { 'release' } else { 'debug' }

function Invoke-Checked([scriptblock] $command) {
    & $command
    if ($LASTEXITCODE -ne 0) { throw "a build step failed (exit code $LASTEXITCODE)" }
}

# 1. The core, as remvanta_core.dll.
Push-Location $core
try {
    $cargoArgs = @('build', '--locked', '--target', $target, '-p', 'remvanta-ffi')
    if ($Configuration -eq 'Release') { $cargoArgs += '--release' }
    Invoke-Checked { cargo @cargoArgs }
    $version = (Select-String -Path 'Cargo.toml' -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
} finally { Pop-Location }

$app = Join-Path $here 'Remvanta'
$native = Join-Path $app 'native'
$legal = Join-Path $app 'legal'
New-Item -ItemType Directory -Force -Path $native, $legal | Out-Null
Copy-Item (Join-Path $core "target\$target\$profileFolder\remvanta_core.dll") $native -Force

# 2. The texts About shows offline: this project's license, the changelog, and the licenses
#    of what is built in (the Rust crates, libwebrtc, the Windows App SDK and .NET).
Copy-Item (Join-Path $root 'LICENSE') (Join-Path $legal 'LICENSE.txt') -Force
Copy-Item (Join-Path $root 'CHANGELOG.md') (Join-Path $legal 'CHANGELOG.md') -Force
$notices = Join-Path $legal 'third-party.txt'
Push-Location $core
try {
    Invoke-Checked { cargo about generate --fail -c (Join-Path $here 'legal\about.toml') -m 'crates\ffi\Cargo.toml' (Join-Path $here 'legal\about.hbs') -o $notices }
} finally { Pop-Location }
Get-Content (Join-Path $here 'legal\microsoft-notice.txt') | Add-Content $notices
$webrtc = Get-ChildItem -Path (Join-Path $core 'target') -Recurse -Filter 'LICENSE.md' |
    Where-Object { $_.FullName -match 'livekit_webrtc' } | Select-Object -First 1
if (-not $webrtc) { throw "libwebrtc's license was not found under core\target" }
Add-Content $notices "`n--------------------------------------------------------------------------------`nlibwebrtc (WebRTC, built by the LiveKit project) and the libraries inside it`n"
Get-Content $webrtc.FullName | Add-Content $notices

# 3. The app.
Invoke-Checked {
    dotnet publish (Join-Path $app 'Remvanta.csproj') -c $Configuration -r $rid -p:Platform=$Platform -p:Version=$version `
        -o (Join-Path $here "build\$Configuration-$Platform")
}
Write-Host "built $(Join-Path $here "build\$Configuration-$Platform\Remvanta.exe") ($version, $Configuration, $Platform)"

# 4. The installer.
if ($Installer) {
    $setup = Join-Path $here "build\Remvanta-$version-$Platform-Setup.exe"
    Invoke-Checked {
        makensis /V2 /WX "/DVERSION=$version" "/DARCH=$Platform" "/DSOURCE=$(Join-Path $here "build\$Configuration-$Platform")" "/DOUTFILE=$setup" (Join-Path $here 'installer\remvanta.nsi')
    }
    Write-Host "packaged $setup"
}
