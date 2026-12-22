# The Windows half of scripts/e2e-windows-service.sh: one step of the system service's test
# on this PC, with the DEVELOPMENT build ("Remvanta Dev", its own service, folders and key).
# It never touches an installed Remvanta. Run it from an administrator's shell:
#
#   pwsh apps\desktop\windows\service-test.ps1 install <line from the console>
#   pwsh apps\desktop\windows\service-test.ps1 device        prints this PC's device id
#   pwsh apps\desktop\windows\service-test.ps1 session       checks what the session left in the log
#   pwsh apps\desktop\windows\service-test.ps1 name <name>   the name the PC has on the server
#   pwsh apps\desktop\windows\service-test.ps1 transfer <text> <file name>   the clipboard and the file that were sent
#   pwsh apps\desktop\windows\service-test.ps1 status on|off  what the service tells the app
#   pwsh apps\desktop\windows\service-test.ps1 switch on|off  the administrator's switch
#   pwsh apps\desktop\windows\service-test.ps1 question       waits for the question on the desktop
#   pwsh apps\desktop\windows\service-test.ps1 again          waits until the server passed the open request on again
#   pwsh apps\desktop\windows\service-test.ps1 yes            presses Yes in the question on the desktop
#   pwsh apps\desktop\windows\service-test.ps1 asked          checks that the yes let the session in and no second question came
#   pwsh apps\desktop\windows\service-test.ps1 direct <password>  lets others in by this PC's address, prints it
#   pwsh apps\desktop\windows\service-test.ps1 directdone <password>  checks what the direct sessions left
#   pwsh apps\desktop\windows\service-test.ps1 remove        uninstalls and removes all of it
#
# The steps that look at the desktop use the GUI helper of the test PC (C:\tools\gui-helper)
# and hold C:\work\_gui.lock from install to remove.
param(
    [Parameter(Mandatory, Position = 0)][ValidateSet('install', 'device', 'session', 'name', 'shot', 'known', 'transfer', 'status', 'switch', 'question', 'again', 'yes', 'asked', 'direct', 'directdone', 'remove')][string]$Step,
    [Parameter(Position = 1)][string]$Line = '',
    [Parameter(Position = 2)][string]$Name = ''
)
$ErrorActionPreference = 'Stop'
# REMVANTA_TEST_RELEASE=1 tests the release build instead ("Remvanta", as people install it).
# Only on a PC that has no Remvanta of its own: the remove step takes all of it away.
$release = $env:REMVANTA_TEST_RELEASE -eq '1'
$app = if ($release) { 'Remvanta' } else { 'Remvanta Dev' }
$service = if ($release) { 'RemvantaService' } else { 'RemvantaDevService' }
$installer = if ($release) { 'Remvanta-[0-9]*-x64-Setup.exe' } else { 'Remvanta-Dev-*-x64-Setup.exe' }
$state = "C:\ProgramData\$app"
$installed = Join-Path $env:LOCALAPPDATA "Programs\$app"
$log = Join-Path $state 'logs\remvanta.log'
$notes = Join-Path $PSScriptRoot '..\..\..\_vm'
$lock = 'C:\work\_gui.lock'
$gui = 'C:\tools\gui-helper\gui.ps1'
$program = "C:\Program Files\$app Service\remvanta.exe"
$statusFile = Join-Path $state 'status\status.json'
$sasKey = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'

function Fail([string]$text) { Write-Output "FAIL: $text"; exit 1 }
function Ok([string]$text) { Write-Output "ok: $text" }
# Runs PowerShell in the desktop of the person signed in, through the test PC's GUI helper,
# and gives what it printed. As a program of its own: the helper writes straight to the screen.
function Gui([string]$command) { (pwsh -NoProfile -File $gui -Command $command | Out-String).Trim() }
# Stops the test's own copy of the app: only a process that runs from the folder this
# test installs into. A copy left running would keep the next installer waiting.
function Stop-TestApp {
    $exe = Join-Path $installed 'Remvanta.exe'
    Get-Process -Name Remvanta -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force -ErrorAction SilentlyContinue
}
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
        if (Test-Path $lock) { Fail "another test uses this PC's desktop: $(Get-Content $lock)" }
        Set-Content $lock 'Remvanta: system service test'
        $setup = Get-ChildItem (Join-Path $PSScriptRoot "..\build\$installer") -ErrorAction SilentlyContinue |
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
    'name' {
        for ($i = 0; $i -lt 20 -and -not (Test-Path $statusFile); $i++) { Start-Sleep -Milliseconds 500 }
        $name = (Get-Content $statusFile -Raw | ConvertFrom-Json).name
        if ($name -ne $Line) { Fail "the PC is called `"$name`" on the server, not `"$Line`"" }
        Ok "the PC took the place of `"$Line`": same name, no second entry"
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
    'known' {
        # For a picture only: this PC knows the test server by a name, so the picture shows
        # a name and not an address of the test network. One marked line in the hosts file;
        # called with nothing, the line is taken out again.
        $file = Join-Path $env:SystemRoot 'System32\drivers\etc\hosts'
        $mark = '# remvanta test'
        $kept = @(Get-Content $file | Where-Object { $_ -notmatch [regex]::Escape($mark) })
        if ($Line) { $kept += "$Line $mark" }
        # Another program may hold the file for a moment.
        foreach ($try in 1..10) {
            try { Set-Content -Path $file -Value $kept; break } catch { if ($try -eq 10) { Fail "the hosts file could not be written: $_" }; Start-Sleep 1 }
        }
        Ok "the hosts file $(if ($Line) { "names the test server: $Line" } else { 'has no line of this test' })"
    }
    'shot' {
        # A picture of the app on this PC, which shows what the service does: the page
        # itself, taken through the WebView (shot.mjs). In the light look, as the project's
        # other pictures; the look is put back after.
        $theme = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize'
        $was = (Get-ItemProperty $theme).AppsUseLightTheme
        $exe = Join-Path $installed 'Remvanta.exe'
        $shot = Join-Path $notes 'shots\service-this-pc.png'
        New-Item -ItemType Directory -Force (Split-Path $shot) | Out-Null
        Remove-Item $shot -ErrorAction SilentlyContinue
        Set-ItemProperty $theme AppsUseLightTheme 1
        Stop-TestApp
        $said = ''
        try {
            $started = Gui "`$p = (Start-GuiApp -Path '$exe' -WebViewDebugPort 9223).Pid; 'pid=' + `$p"
            if ("$started" -notmatch 'pid=(\d+)') { Fail "the app did not start: $started" }
            $said = node (Join-Path $PSScriptRoot 'shot.mjs') 9223 $shot 2>&1
        } finally {
            Stop-TestApp
            Set-ItemProperty $theme AppsUseLightTheme $was
        }
        if ("$said" -notmatch 'taken' -or -not (Test-Path $shot)) { Fail "no picture of the app: $said" }
        Ok "a picture of the app is in $shot"
    }
    'transfer' {
        $clip = Gui 'Get-Clipboard -Raw'
        if ($clip -ne $Line) { Fail "the PC's clipboard is `"$clip`", not the text that was sent" }
        Ok 'clipboard text sent from far is on the clipboard of the person signed in here'
        $file = Join-Path $env:PUBLIC "Downloads\$Name"
        for ($i = 0; $i -lt 20 -and -not (Test-Path $file); $i++) { Start-Sleep -Milliseconds 500 }
        if (-not (Test-Path $file)) { Fail "the file that was sent is not in $($env:PUBLIC)\Downloads" }
        Remove-Item $file
        Ok 'a file sent from far is in the Downloads folder every user shares'
    }
    'status' {
        $want = $Line -eq 'on'
        for ($i = 0; $i -lt 20; $i++) {
            $status = Get-Content $statusFile -Raw -ErrorAction SilentlyContinue | ConvertFrom-Json
            if ($status -and $status.enrolled -and $status.unattended -eq $want) { break }
            Start-Sleep -Milliseconds 500
        }
        if (-not $status -or -not $status.enrolled) { Fail 'the service tells the app nothing' }
        if ($status.unattended -ne $want) { Fail "the service says nobody-is-here is $($status.unattended)" }
        if (-not $status.name -or -not $status.online) { Fail 'the name or the connection is missing in what the app is told' }
        $users = icacls (Split-Path $statusFile) | Select-String 'BUILTIN\\Users:\(OI\)\(CI\)\(R\)'
        if (-not $users) { Fail 'users of the PC cannot read what the app is told, or can do more than read' }
        Ok "the app can read the service's state (nobody-is-here is $Line), and only read it"
    }
    'switch' {
        # Waited for as a process: the release build is a program without a terminal, and
        # PowerShell does not wait for such a one by itself.
        $done = Start-Process $program -ArgumentList 'service-unattended', $Line -Wait -PassThru -WindowStyle Hidden
        if ($done.ExitCode -ne 0) { Fail "the switch was not taken (exit code $($done.ExitCode))" }
    }
    'question' {
        $shown = Gui @'
for ($i = 0; $i -lt 40; $i++) {
    $window = Get-GuiWindow -Title 'Remvanta' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($window -and (Find-GuiElement -Window $window -Name 'Yes' -ErrorAction SilentlyContinue)) { 'shown'; break }
    Start-Sleep -Milliseconds 500
}
'@
        if ("$shown" -notmatch 'shown') { Fail 'no question appeared on the desktop' }
    }
    'again' {
        for ($i = 0; $i -lt 60; $i++) {
            $text = Get-Content $log -Raw
            if ($text -match 'asked again, the question is still open') { break }
            Start-Sleep -Milliseconds 500
        }
        if ($text -notmatch 'asked again, the question is still open') { Fail 'the server did not pass the open request on again' }
    }
    'yes' {
        # The question is Windows' own message on the desktop of the person signed in.
        $pressed = Gui @'
for ($i = 0; $i -lt 40; $i++) {
    $window = Get-GuiWindow -Title 'Remvanta' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($window) {
        $yes = Find-GuiElement -Window $window -Name 'Yes' -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($yes) { Invoke-GuiElement $yes; 'pressed'; break }
    }
    Start-Sleep -Milliseconds 500
}
'@
        if ("$pressed" -notmatch 'pressed') { Fail 'no question appeared on the desktop' }
        Ok 'with nobody-is-here off, the person signed in is asked'
    }
    'asked' {
        $text = Get-Content $log -Raw
        if ($text -notmatch 'the person here said yes') { Fail 'the yes did not reach the service' }
        # Windows shows such messages one after the other: a second one would be there by now.
        $left = Gui @'
# The helper throws when it finds no window: that is the good end here.
$window = try { Get-GuiWindow -Title 'Remvanta' -Timeout 3 } catch { if ("$_" -like 'No window*') { 'none' } else { throw } }
if ("$window" -eq 'none') { 'none' } else { 'second' }
'@
        if ("$left" -notmatch 'none') { Fail "a second question for the same request: $left" }
        Ok "the person's yes let the session in, and a reconnect meanwhile did not ask a second time"
    }
    'direct' {
        # The lines the app says to the administrator's program, given to it as its input.
        $words = Join-Path $notes 'direct-words.txt'
        $answers = Join-Path $notes 'direct-answers.txt'
        try {
            Set-Content $words -Value "{`"cmd`":`"direct_password`",`"password`":`"$Line`"}", '{"cmd":"direct_host","enabled":true}'
            $done = Start-Process $program -ArgumentList 'service-direct' -RedirectStandardInput $words -RedirectStandardOutput $answers -Wait -PassThru -WindowStyle Hidden
            $said = @(Get-Content $answers)
        } finally { Remove-Item $words, $answers -ErrorAction SilentlyContinue }
        if ($done.ExitCode -ne 0 -or @($said | Where-Object { $_ -match '"ok":true' }).Count -ne 2) { Fail "the password and the switch were not taken: $said" }
        for ($i = 0; $i -lt 20; $i++) {
            $direct = (Get-Content $statusFile -Raw -ErrorAction SilentlyContinue | ConvertFrom-Json).direct
            if ($direct.listening) { break }
            Start-Sleep -Milliseconds 500
        }
        if (-not $direct.listening) { Fail 'the status does not say that this PC can be reached directly' }
        $rule = Get-NetFirewallRule -DisplayName "$app Service direct connection" -ErrorAction SilentlyContinue
        if (-not $rule -or $rule.Action -ne 'Allow') { Fail 'there is no firewall rule for the service' }
        $from = @(($rule | Get-NetFirewallAddressFilter).RemoteAddress)
        if ($from -contains 'Any' -or $from.Count -lt 6) { Fail "the firewall rule lets in more than the own network: $from" }
        Write-Output "address=$($direct.addresses | Where-Object { $_ -match '^\d+\.' } | Select-Object -First 1)"
    }
    'directdone' {
        $status = Get-Content $statusFile -Raw
        if (@(($status | ConvertFrom-Json).direct.callers).Count -ne 1) { Fail 'the list does not hold the one computer that connected' }
        if (Get-ChildItem $state -Recurse -File | Select-String -SimpleMatch $Line -List) { Fail 'the password is written on this PC' }
        if (-not (Test-Path (Join-Path $state 'direct\device.hwkey'))) { Fail 'the key for direct connections is not in the TPM' }
        Ok 'the PC knows the computer that connected, its key is in the TPM, and the password is in no file'
    }
    'remove' {
        Stop-TestApp
        $keys = @('device.hwkey', 'direct\device.hwkey' | ForEach-Object { Join-Path $state $_ } | Where-Object { Test-Path $_ } | ForEach-Object { (Get-Content $_ -Raw).Trim() })
        $uninstall = Join-Path $installed 'uninstall.exe'
        if (Test-Path $uninstall) {
            # _?= makes the uninstaller wait instead of working from a copy.
            Start-Process $uninstall -ArgumentList "/S _?=$installed" -Wait
            Remove-Item -Recurse -Force $installed -ErrorAction SilentlyContinue
        }
        if (Get-Service $service -ErrorAction SilentlyContinue) { Fail 'the uninstaller left the service' }
        if (Test-Path "C:\Program Files\$app Service") { Fail "the uninstaller left the service's program" }
        if (Get-NetFirewallRule -DisplayName "$app* direct connection" -ErrorAction SilentlyContinue) { Fail 'the uninstaller left a firewall rule' }
        Ok 'uninstalling the app removed the service and its firewall rule'
        $before = Join-Path $notes 'service-test-sas.txt'
        if (Test-Path $before) {
            if ((Sas) -ne (Get-Content $before -Raw).Trim()) { Fail "the Ctrl+Alt+Del setting is $(Sas), it was $((Get-Content $before -Raw).Trim())" }
            Ok 'the Ctrl+Alt+Del setting of Windows is as it was'
            Remove-Item $before
        }
        # What a person would keep, a test removes: the PC's identity and its key.
        foreach ($key in $keys | Where-Object { $_ -like "$app device key *" }) {
            $result = Invoke-AsSystem 'certutil.exe' "-user -csp `"Microsoft Platform Crypto Provider`" -delkey `"$key`""
            if ($result -ne 0) { Write-Output "note: the test key `"$key`" could not be deleted ($result)" }
        }
        Remove-Item -Recurse -Force $state -ErrorAction SilentlyContinue
        Remove-Item -Recurse -Force (Join-Path $env:LOCALAPPDATA $app), (Join-Path $env:LOCALAPPDATA ($release ? 'io.remvanta.desktop' : 'io.remvanta.desktop.dev')) -ErrorAction SilentlyContinue
        if (Test-Path $state) { Fail "$state is still there" }
        if ((Test-Path $lock) -and (Get-Content $lock -Raw) -match '^Remvanta') { Remove-Item $lock }
        Ok 'the test left nothing on this PC'
    }
}
