# Starts a built Remvanta for Windows and checks that its first page appears.
#
#   powershell -File apps/desktop/windows/start-check.ps1 -Exe <path to Remvanta.exe> [-Seconds 60]
#
# It looks for the heading "Add this PC to Remvanta" through UI Automation, the interface a
# screen reader uses. That page is what a fresh install shows, so run this where Remvanta
# has no saved server (CI's runner). The page is drawn by WebView2, which offers its text
# to UI Automation as any window does. When the page does not appear it prints the app's
# log and what Windows logged, and fails. It stops only the process it started.
# Windows PowerShell 5.1 is used on purpose: it has the UI Automation assemblies.
param(
    [Parameter(Mandatory = $true)] [string] $Exe,
    [int] $Seconds = 60,
    [string] $Heading = 'Add this PC to Remvanta'
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$appLog = Join-Path $env:LOCALAPPDATA 'Remvanta\logs\remvanta.log'
$started = Get-Date
# An installed copy has its uninstaller next to it: the app updates itself only then.
$folder = Split-Path -Parent $Exe
if (-not (Test-Path (Join-Path $folder 'uninstall.exe'))) { Write-Host 'FAIL: uninstall.exe is missing next to Remvanta.exe'; exit 1 }
$process = Start-Process -FilePath $Exe -PassThru
$found = $false
try {
    $deadline = $started.AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline -and -not $process.HasExited -and -not $found) {
        Start-Sleep -Milliseconds 500
        $byProcess = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $process.Id)
        $windows = [System.Windows.Automation.AutomationElement]::RootElement.FindAll(
            [System.Windows.Automation.TreeScope]::Children, $byProcess)
        foreach ($window in $windows) {
            $byName = New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::NameProperty, $Heading)
            if ($window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $byName)) { $found = $true }
        }
    }
    if ($found) {
        Write-Host "ok: the window opened and shows `"$Heading`" after $([int]((Get-Date) - $started).TotalSeconds) s"
        exit 0
    }
    if ($process.HasExited) { Write-Host "FAIL: Remvanta ended by itself, exit code $($process.ExitCode)" }
    else { Write-Host "FAIL: no window with `"$Heading`" within $Seconds s" }
    if (Test-Path $appLog) { Write-Host '--- remvanta.log'; Get-Content $appLog -Tail 40 }
    else { Write-Host '(the app wrote no log)' }
    Write-Host '--- Windows error reports'
    Get-ChildItem 'C:\ProgramData\Microsoft\Windows\WER' -Recurse -Filter 'Report.wer' -ErrorAction SilentlyContinue |
        Where-Object { $_.LastWriteTime -ge $started -and $_.FullName -match 'Remvanta' } | Select-Object -First 1 |
        ForEach-Object { Get-Content $_.FullName | Where-Object { $_ -match '^(Sig|DynamicSig)' -or $_ -match 'Stowed' } }
    Write-Host '--- Windows application log'
    Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = $started; Level = 1, 2 } -ErrorAction SilentlyContinue |
        Where-Object { $_.Message -match 'Remvanta' } | Select-Object -First 5 |
        ForEach-Object { $_.Message }
    exit 1
} finally {
    if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force }
}
