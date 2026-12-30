# Installs the Windows installer of a release and opens the app, on a PC that never had it, or over the published
# version before when that is given.
#
#   powershell -File scripts/release-windows.ps1 -Setup <new Setup.exe> -Version 0.14.0 [-Before <Setup.exe before>]
#
# With -Before the old version is installed and opened first and gets settings that differ from the usual ones. After
# the new installer ran over it, the settings file and the log must still be there. No server is reached here (a Windows
# runner cannot run the image), so this does not show that the new version still is the same computer: before a release is
# published, a person runs scripts/e2e-windows-service.sh with the same installers (CONTRIBUTING.md). The first page is looked for as in
# apps/desktop/windows/start-check.ps1. It uses the real app's name and data folder, so it refuses to run on a PC that
# has them: it is for a clean CI runner. Used by .github/workflows/release-windows.yml with exactly the files that are
# published afterwards. Windows PowerShell 5.1, as start-check.ps1.
param(
    [Parameter(Mandatory = $true)] [string] $Setup,
    [Parameter(Mandatory = $true)] [string] $Version,
    [string] $Before = ''
)
$ErrorActionPreference = 'Stop'
$program = Join-Path $env:LOCALAPPDATA 'Programs\Remvanta'
$exe = Join-Path $program 'Remvanta.exe'
$state = Join-Path $env:LOCALAPPDATA 'Remvanta'
$settings = Join-Path $state 'app.json'
$log = Join-Path $state 'logs\remvanta.log'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Remvanta'
$check = Join-Path $PSScriptRoot '..\apps\desktop\windows\start-check.ps1'

if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'the app of a release is installed like this only on a runner of GitHub' }
if ((Test-Path $program) -or (Test-Path $state)) { throw 'this PC has Remvanta or its data: install a release only on a clean one' }

function Install([string] $file) {
    $done = Start-Process -FilePath (Resolve-Path $file).Path -ArgumentList '/S' -Wait -PassThru
    if ($done.ExitCode -ne 0) { throw "the installer $file ended with $($done.ExitCode)" }
}
function Starts([string] $which) { @(Select-String -Path $log -SimpleMatch "Remvanta $which starting" -ErrorAction SilentlyContinue).Count }
# Opens the app, sees its first page, and closes it.
function Open-App([string] $which) {
    & $check -Exe $exe
    if ($LASTEXITCODE -ne 0) { throw "$which did not show its first page" }
    if ((Starts $which) -lt 1) { throw "the log does not say that $which started" }
}

if ($Before) {
    Install $Before
    $old = (Get-ItemProperty $entry).DisplayVersion
    if ($old -eq $Version) { throw "the version before is $Version too" }
    Open-App $old
    # What a person turned off, in the words of the app itself (src-tauri/src/settings.rs). No byte order mark.
    [IO.File]::WriteAllText($settings, '{"automatic_updates":false,"start_with_computer":false}')
}

Install $Setup
$installed = (Get-ItemProperty $entry).DisplayVersion
if ($installed -ne $Version) { throw "Windows lists version $installed, not $Version" }
Open-App $Version

# It also stays open: the check above closes it as soon as its page is there.
$process = Start-Process -FilePath $exe -PassThru
Start-Sleep -Seconds 20
if ($process.HasExited) { throw "Remvanta ended by itself, exit code $($process.ExitCode)" }
Stop-Process -Id $process.Id -Force

if ($Before) {
    $kept = Get-Content $settings -Raw | ConvertFrom-Json
    if ($kept.automatic_updates -ne $false -or $kept.start_with_computer -ne $false) { throw 'the settings from before the update are gone' }
    if ((Starts $old) -lt 1) { throw 'the log of the version before is gone' }
    Write-Host "ok: $Version installs over $old and opens, with its data folder and its settings file. No server was reached."
} else {
    Write-Host "ok: $Version installs on a PC that never had it, opens and stays open"
}
