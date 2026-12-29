# Builds the Remvanta desktop app for Windows, on Windows.
#
#   pwsh apps/desktop/build.ps1 [-Configuration Debug|Release] [-Installer] [-TestVersion 99.0.0]
#
# Needs: Rust (stable, MSVC), Node with npm, Git for Windows (its bash runs the notices
# script and a check), cargo-about (`cargo install cargo-about --locked --features cli`), nasm on PATH (its
# installer does not put it there), CMake and Ninja (on PATH, or the ones of Visual Studio) and, for -Installer, NSIS 3 (makensis on PATH).
# The result is build\app\Remvanta.exe. With -Installer it also makes
# build\Remvanta-<version>-x64-Setup.exe, which is what people download and what the app
# updates itself with. -Installer fetches Microsoft's WebView2 setup from Microsoft and
# checks Microsoft's signature on it before putting it inside the installer.
# A Debug build is a development copy: "Remvanta Dev", its own data folder. Its installer
# (Remvanta-Dev-<version>-x64-Setup.exe) installs it as an app of its own, next to an
# installed Remvanta and never in its place; tests of the update use it. -TestVersion
# (Debug only) makes a build that says it is that version.
param(
    [ValidateSet('Debug', 'Release')] [string] $Configuration = 'Release',
    [switch] $Installer,
    [string] $TestVersion = ''
)
if ($TestVersion -and $Configuration -ne 'Debug') { throw '-TestVersion needs -Configuration Debug: a release says its own version.' }
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$here = $PSScriptRoot
$tauri = Join-Path $here 'src-tauri'
$profileFolder = if ($Configuration -eq 'Release') { 'release' } else { 'debug' }
function Invoke-Checked([scriptblock] $command) {
    & $command
    if ($LASTEXITCODE -ne 0) { throw "a build step failed (exit code $LASTEXITCODE)" }
}
$version = (Select-String -Path (Join-Path $tauri 'Cargo.toml') -Pattern '^version = "(.*)"' | Select-Object -First 1).Matches[0].Groups[1].Value
# What an earlier build in this window left behind is not this build's.
Remove-Item Env:TAURI_CONFIG, Env:REMVANTA_TEST_VERSION -ErrorAction SilentlyContinue
if ($TestVersion) {
    $version = $TestVersion
    $env:REMVANTA_TEST_VERSION = $TestVersion
    $env:TAURI_CONFIG = (@{ version = $TestVersion } | ConvertTo-Json -Compress)
}
# The sound encoder is built with CMake and Ninja. Visual Studio brings both along and does not put them on PATH.
# Without Ninja it is built as well, but not optimised (core/check-nasm.sh finds that).
foreach ($tool in 'cmake', 'ninja') {
    if (Get-Command $tool -ErrorAction SilentlyContinue) { continue }
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    $found = if (Test-Path $vswhere) { & $vswhere -latest -products * -find "**\$tool.exe" | Select-Object -First 1 }
    if (-not $found) { throw "$tool is missing: https://cmake.org, https://ninja-build.org" }
    $env:PATH += ";$(Split-Path $found)"
}
$pnpm = (Get-Content (Join-Path $here 'package.json') -Raw | ConvertFrom-Json).packageManager -replace '^pnpm@', ''
$cargoArgs = @('build', '--locked', '--features', 'custom-protocol')
if ($Configuration -eq 'Release') { $cargoArgs += '--release' }

Push-Location $here
try {
    $have = if (Get-Command pnpm -ErrorAction SilentlyContinue) { (pnpm --version) } else { '' }
    if ($have -ne $pnpm) { Invoke-Checked { npm install -g --silent "pnpm@$pnpm" } }
    Invoke-Checked { pnpm install --frozen-lockfile }
    # The notices list what the program links, so its parts are fetched and built first.
    New-Item -ItemType Directory -Force -Path (Join-Path $here 'dist') | Out-Null
    Push-Location $tauri
    try { Invoke-Checked { cargo @cargoArgs } } finally { Pop-Location }
    # Git's own bash, by its place: a plain "bash" can be the one of WSL, which is not this.
    $bash = Join-Path (Split-Path (Split-Path (Get-Command git).Source)) 'bin\bash.exe'
    Invoke-Checked { & $bash legal/notices.sh }
    Invoke-Checked { pnpm exec tsc --noEmit }
    Invoke-Checked { pnpm exec vite build }
    # The pages are part of the program: make sure it is put together again with these.
    (Get-Item (Join-Path $tauri 'src\main.rs')).LastWriteTime = Get-Date
    Push-Location $tauri
    try { Invoke-Checked { cargo @cargoArgs } } finally { Pop-Location }
    Invoke-Checked { & $bash ../../core/check-nasm.sh "src-tauri/target/$profileFolder" }
} finally { Pop-Location }

$app = Join-Path $here 'build\app'
if (Test-Path $app) { Remove-Item $app -Recurse -Force }
New-Item -ItemType Directory -Force -Path $app | Out-Null
Copy-Item (Join-Path $tauri "target\$profileFolder\remvanta.exe") (Join-Path $app 'Remvanta.exe') -Force
Write-Host "built $(Join-Path $app 'Remvanta.exe') ($version, $Configuration)"

if ($Installer) {
    $webview = Join-Path $here 'build\MicrosoftEdgeWebview2Setup.exe'
    # Microsoft's own address for the small WebView2 setup ("Evergreen Bootstrapper").
    Invoke-WebRequest -Uri 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $webview -UseBasicParsing
    $signature = Get-AuthenticodeSignature $webview
    if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {
        throw "the WebView2 setup that was downloaded is not signed by Microsoft ($($signature.Status))"
    }
    $name = if ($Configuration -eq 'Release') { 'Remvanta' } else { 'Remvanta Dev' }
    $setup = Join-Path $here "build\$($name -replace ' ', '-')-$version-x64-Setup.exe"
    Invoke-Checked {
        makensis /V2 /WX "/DVERSION=$version" '/DARCH=x64' "/DSOURCE=$app" "/DICON=$(Join-Path $tauri 'icons\icon.ico')" `
            "/DWEBVIEW2=$webview" "/DOUTFILE=$setup" "/DAPP=$name" "/DSERVICE_NAME=$($name -replace ' ', '')Service" (Join-Path $here 'windows\remvanta.nsi')
    }
    Write-Host "packaged $setup"
}
