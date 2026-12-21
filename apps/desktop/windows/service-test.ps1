# The Windows half of scripts/e2e-windows-service.sh: one step of the system service's test
# on this PC, with the DEVELOPMENT build ("Remvanta Dev", its own service, folders and key).
# It never touches an installed Remvanta. Run it from an administrator's shell:
#
#   pwsh apps\desktop\windows\service-test.ps1 install <line from the console>
#   pwsh apps\desktop\windows\service-test.ps1 device        prints this PC's device id
#   pwsh apps\desktop\windows\service-test.ps1 session       checks what the session left in the log
#   pwsh apps\desktop\windows\service-test.ps1 remove        uninstalls and removes all of it
param(
    [Parameter(Mandatory, Position = 0)][ValidateSet('install', 'device', 'session', 'remove')][string]$Step,
    [Parameter(Position = 1)][string]$Line = ''
)
$ErrorActionPreference = 'Stop'
$app = 'Remvanta Dev'
$service = 'RemvantaDevService'
$state = "C:\ProgramData\$app"
$installed = Join-Path $env:LOCALAPPDATA "Programs\$app"
$log = Join-Path $state 'logs\remvanta.log'
$notes = Join-Path $PSScriptRoot '..\..\..\_vm'
$sasKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'

function Fail([string]$text) { Write-Output "FAIL: $text"; exit 1 }
function Ok([string]$text) { Write-Output "ok: $text" }
function Sas { $value = (Get-ItemProperty $sasKey -ErrorAction SilentlyContinue).SoftwareSASGeneration; if ($null -eq $value) { 'none' } else { "$value" } }

# Runs one command line as the system account and waits for it: the PC's key belongs to it.
function Invoke-AsSystem([string]$program, [string]$arguments) {
    $name = 'RemvantaServiceTest'
    $action = New-ScheduledTaskAction -Execute $program -Argument $arguments
    Register-ScheduledTask -TaskName $name -Action $action -Principal (New-ScheduledTaskPrincipal -UserId SYSTEM -RunLevel Highest) -Force | Out-Null
    try {
        Start-ScheduledTask -TaskName $name
        for ($i = 0; $i -lt 40 -and (Get-ScheduledTask -TaskName $name).State -eq 'Running'; $i++) { Start-Sleep -Milliseconds 500 }
        (Get-ScheduledTaskInfo -TaskName $name).LastTaskResult
    } finally { Unregister-ScheduledTask -TaskName $name -Confirm:$false }
}

switch ($Step) {
    'install' {
        if (-not $Line.Contains('#')) { Fail 'give the line from the console' }
        if (Get-Service $service -ErrorAction SilentlyContinue) { Fail "$service is already there: run the remove step first" }
        $setup = Get-ChildItem (Join-Path $PSScriptRoot '..\build\Remvanta-Dev-*-x64-Setup.exe') -ErrorAction SilentlyContinue |
            Where-Object Name -NotLike '*-99.*' | Sort-Object LastWriteTime | Select-Object -Last 1
        if (-not $setup) { Fail 'build it first: pwsh apps\desktop\build.ps1 -Configuration Debug -Installer' }
        New-Item -ItemType Directory -Force $notes | Out-Null
        Set-Content (Join-Path $notes 'service-test-sas.txt') (Sas)
        $run = Start-Process $setup.FullName -ArgumentList "/S /SERVICE /LINE=$Line" -Wait -PassThru
        if ($run.ExitCode -ne 0) { Fail "the installer ended with $($run.ExitCode)" }
        $identity = Join-Path $state 'identity.json'
        for ($i = 0; $i -lt 60 -and -not ((Test-Path $identity) -and (Get-Content $identity -Raw) -match 'device_id'); $i++) { Start-Sleep -Milliseconds 500 }
        if ((Get-Service $service -ErrorAction SilentlyContinue).Status -ne 'Running') { Fail 'the service does not run' }
        Ok 'the installer set the service up, with nobody asked'
        if (-not (Test-Path $identity)) { Fail "this PC was not added: $(Get-Content $log -Tail 3 -ErrorAction SilentlyContinue)" }
        if (-not (Test-Path (Join-Path $state 'device.hwkey'))) { Fail 'the key is not in the TPM' }
        Ok 'this PC was added with the line, its key in the TPM'
        $ours = @(Get-Process remvanta -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "C:\Program Files\$app Service\*" })
        if (@($ours | Where-Object SessionId -EQ 0).Count -ne 1) { Fail 'no service process in session 0' }
        if (@($ours | Where-Object SessionId -NE 0).Count -ne 1) { Fail 'no helper in the session that owns the screen' }
        Ok 'the service runs with no screen and its helper in the session that owns the screen'
        $others = icacls $state | Select-String '\\|:' | Where-Object { $_ -notmatch 'SYSTEM|Administrators|Successfully' -and $_ -match '\(' }
        if ($others) { Fail "others may open the PC's folder: $others" }
        Ok "only the system and administrators may open the PC's folder"
        if ((Sas) -notin '1', '3') { Fail 'Windows was not told to take Ctrl+Alt+Del from services' }
    }
    'device' {
        (Get-Content (Join-Path $state 'identity.json') -Raw | ConvertFrom-Json).device_id
    }
    'session' {
        $text = Get-Content $log -Raw
        if ($text -notmatch 'Ctrl\+Alt\+Delete was passed on to Windows') { Fail 'Ctrl+Alt+Del did not reach Windows' }
        Ok 'Ctrl+Alt+Del typed from far was passed on to Windows'
        if (Get-Process LogonUI -ErrorAction SilentlyContinue) { Fail 'the protected screen is still up: Escape did not arrive there' }
        Ok 'Escape typed from far closed the protected screen'
        if ($text -notmatch 'the banner was clicked') { Fail 'the click on the banner did not end the session' }
        Ok 'a click on the banner ended the session'
        if (Test-Path (Join-Path $state 'busy')) { Fail 'the note that holds updates back is still there' }
    }
    'remove' {
        $key = ''
        if (Test-Path (Join-Path $state 'device.hwkey')) { $key = (Get-Content (Join-Path $state 'device.hwkey') -Raw).Trim() }
        $uninstall = Join-Path $installed 'uninstall.exe'
        if (Test-Path $uninstall) {
            # _?= makes the uninstaller wait instead of working from a copy.
            Start-Process $uninstall -ArgumentList "/S _?=$installed" -Wait
            Remove-Item -Recurse -Force $installed -ErrorAction SilentlyContinue
        }
        if (Get-Service $service -ErrorAction SilentlyContinue) { Fail 'the uninstaller left the service' }
        if (Test-Path "C:\Program Files\$app Service") { Fail "the uninstaller left the service's program" }
        Ok 'uninstalling the app removed the service'
        $before = Join-Path $notes 'service-test-sas.txt'
        if (Test-Path $before) {
            if ((Sas) -ne (Get-Content $before -Raw).Trim()) { Fail "the Ctrl+Alt+Del setting is $(Sas), it was $((Get-Content $before -Raw).Trim())" }
            Ok 'the Ctrl+Alt+Del setting of Windows is as it was'
            Remove-Item $before
        }
        # What a person would keep, a test removes: the PC's identity and its key.
        if ($key -like 'Remvanta Dev device key *') {
            $result = Invoke-AsSystem 'certutil.exe' "-user -csp `"Microsoft Platform Crypto Provider`" -delkey `"$key`""
            if ($result -ne 0) { Write-Output "note: the test key `"$key`" could not be deleted ($result)" }
        }
        Remove-Item -Recurse -Force $state -ErrorAction SilentlyContinue
        Remove-Item -Recurse -Force (Join-Path $env:LOCALAPPDATA $app), (Join-Path $env:LOCALAPPDATA 'io.remvanta.desktop.dev') -ErrorAction SilentlyContinue
        if (Test-Path $state) { Fail "$state is still there" }
        Ok 'the test left nothing on this PC'
    }
}
