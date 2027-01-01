# The Windows half of scripts/e2e-windows-service.sh: one step of the system service's test
# on this PC, with the DEVELOPMENT build ("Remvanta Dev", its own service, folders and key).
# It never touches an installed Remvanta. Run it from an administrator's shell:
#
#   pwsh apps\desktop\windows\service-test.ps1 install <line from the console>
#   pwsh apps\desktop\windows\service-test.ps1 device        prints this PC's device id
#   pwsh apps\desktop\windows\service-test.ps1 session       checks what the session left in the log
#   pwsh apps\desktop\windows\service-test.ps1 shut          a desktop that is closed to the system is shown for 12 s during a session
#   pwsh apps\desktop\windows\service-test.ps1 name <name>   the name the PC has on the server
#   pwsh apps\desktop\windows\service-test.ps1 transfer <text> <file name>   the clipboard and the file that were sent
#   pwsh apps\desktop\windows\service-test.ps1 status on|off  what the service tells the app
#   pwsh apps\desktop\windows\service-test.ps1 browsed <home folder>  what a browser that used the files left
#   pwsh apps\desktop\windows\service-test.ps1 switch on|off  the administrator's switch
#   pwsh apps\desktop\windows\service-test.ps1 question       waits for the question on the desktop
#   pwsh apps\desktop\windows\service-test.ps1 again          waits until the server passed the open request on again
#   pwsh apps\desktop\windows\service-test.ps1 yes            presses Yes in the question on the desktop
#   pwsh apps\desktop\windows\service-test.ps1 asked          checks that the yes let the session in and no second question came
#   pwsh apps\desktop\windows\service-test.ps1 olddirect|nodirect  an older version: direct connections on, and gone after its update
#   pwsh apps\desktop\windows\service-test.ps1 window <colour>  a window of the test on the desktop, or its next colour; "close" ends it
#   pwsh apps\desktop\windows\service-test.ps1 typed         the click and the keys a browser sent to that desktop
#   pwsh apps\desktop\windows\service-test.ps1 swap          the text a browser sent is on the clipboard, and another one takes its place
#   pwsh apps\desktop\windows\service-test.ps1 protected <program>  that program has Windows' protected screen up now
#   pwsh apps\desktop\windows\service-test.ps1 refused       the administrator's question was answered with No
#   pwsh apps\desktop\windows\service-test.ps1 captures      how often the capture of the screen began
#   pwsh apps\desktop\windows\service-test.ps1 over           runs the installer of this folder over an older version
#   pwsh apps\desktop\windows\service-test.ps1 updates <key>     broken versions and a good one offered to the service
#   pwsh apps\desktop\windows\service-test.ps1 appupdates <key>  the same for the app, and an installer that cannot go on
#   pwsh apps\desktop\windows\service-test.ps1 remove        uninstalls and removes all of it
#
# The steps that look at the desktop use the GUI helper of the test PC (C:\tools\gui-helper)
# and hold C:\work\_gui.lock from install to remove.
param(
    [Parameter(Mandatory, Position = 0)][ValidateSet('install', 'device', 'session', 'shut', 'name', 'shot', 'known', 'transfer', 'browsed', 'window', 'typed', 'swap', 'protected', 'refused', 'captures', 'status', 'switch', 'question', 'again', 'yes', 'asked', 'olddirect', 'nodirect', 'over', 'updates', 'appupdates', 'leave', 'remove')][string]$Step,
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
    # The app has a web view from its start on, for the panel. One that is still ending does not take a debug port.
    Wait-For 10 { @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $_.CommandLine -match 'io\.remvanta\.desktop' }).Count -eq 0 } | Out-Null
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

# The feed of the update steps: the files in _vm\feed, on this PC only, for as long as the step runs.
function Start-Feed {
    $script = 'const h=require("http"),f=require("fs"),p=require("path");h.createServer((q,r)=>{f.readFile(p.join(process.argv[1],p.basename(q.url)),(e,d)=>{r.writeHead(e?404:200);r.end(d)})}).listen(18096,"127.0.0.1")'
    Start-Process node -ArgumentList '-e', "`"$($script -replace '"', '\"')`"", "`"$(Resolve-Path (Join-Path $notes 'feed'))`"" -PassThru -WindowStyle Hidden
}
function Wait-For([int]$seconds, [scriptblock]$what) {
    for ($i = 0; $i -lt $seconds * 2; $i++) { if (& $what) { return $true }; Start-Sleep -Milliseconds 500 }
    return $false
}
# The newest installer of this folder, without the test versions.
function Get-Setup {
    Get-ChildItem (Join-Path $PSScriptRoot "..\build\$installer") -ErrorAction SilentlyContinue |
        Where-Object Name -NotLike '*-99.*' | Sort-Object LastWriteTime | Select-Object -Last 1
}
function Hash([string]$file) { (Get-FileHash $file -ErrorAction SilentlyContinue).Hash }

switch ($Step) {
    'install' {
        if (-not $Line.Contains('#')) { Fail 'give the line from the console' }
        if (Get-Service $service -ErrorAction SilentlyContinue) { Fail "$service is already there: run the remove step first" }
        if (Test-Path $lock) { Fail "another test uses this PC's desktop: $(Get-Content $lock)" }
        Set-Content $lock 'Remvanta: system service test'
        $setup = Get-Setup
        $option = "/SERVER=$Line"
        # An older release. Before 0.11 its option for the same was /LINE=.
        if ($env:REMVANTA_TEST_OLD) {
            $setup = Get-Item $env:REMVANTA_TEST_OLD
            if ($setup.Name -match '-0\.([0-9]|10)\.') { $option = "/LINE=$Line" }
        }
        if (-not $setup) { Fail 'build it first: pwsh apps\desktop\build.ps1 -Configuration Debug -Installer' }
        New-Item -ItemType Directory -Force $notes | Out-Null
        Set-Content (Join-Path $notes 'service-test-sas.txt') (Sas)
        $run = Start-Process $setup.FullName -ArgumentList "/S /SERVICE $option" -Wait -PassThru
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
    'shut' {
        $connected = { @((Get-Content $statusFile -Raw -ErrorAction SilentlyContinue | ConvertFrom-Json).connected | Where-Object { $_ }).Count -gt 0 }
        if (-not (Wait-For 30 $connected)) { Fail 'no session has begun' }
        # A little longer than the banner needs to come up, and it must not be ended by that.
        Start-Sleep 4
        if (-not (& $connected)) { Fail 'the session ended before the other desktop was shown' }
        # As a program of the person signed in does it. The list names nobody but the people signed in at the PC.
        $said = Gui @'
Add-Type -Namespace Remvanta -Name Desk -MemberDefinition @"
[StructLayout(LayoutKind.Sequential)] public struct Attributes { public int Length; public IntPtr Descriptor; public int Inherit; }
[DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern bool ConvertStringSecurityDescriptorToSecurityDescriptorW(string text, uint revision, out IntPtr descriptor, IntPtr size);
[DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern IntPtr CreateDesktopW(string name, IntPtr a, IntPtr b, uint flags, uint access, ref Attributes attributes);
[DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern IntPtr OpenDesktopW(string name, uint flags, bool inherit, uint access);
[DllImport("user32.dll", SetLastError = true)] public static extern bool SwitchDesktop(IntPtr desktop);
[DllImport("user32.dll")] public static extern bool CloseDesktop(IntPtr desktop);
"@
$list = [IntPtr]::Zero
if (-not [Remvanta.Desk]::ConvertStringSecurityDescriptorToSecurityDescriptorW('D:(A;;GA;;;IU)', 1, [ref]$list, [IntPtr]::Zero)) { throw 'the list' }
$attributes = [Remvanta.Desk+Attributes]::new()
$attributes.Length = [Runtime.InteropServices.Marshal]::SizeOf($attributes)
$attributes.Descriptor = $list
$own = [Remvanta.Desk]::OpenDesktopW('Default', 0, $false, 0x100) # DESKTOP_SWITCHDESKTOP
$other = [Remvanta.Desk]::CreateDesktopW('remvanta-test-shut', 0, 0, 0, 0x10000000, [ref]$attributes)
if ($own -eq 0 -or $other -eq 0) { throw "the desktops: $own $other" }
try {
    if ([Remvanta.Desk]::SwitchDesktop($other)) { 'switched' }
    Start-Sleep 12
} finally {
    if ([Remvanta.Desk]::SwitchDesktop($own)) { 'back' }
    [void][Remvanta.Desk]::CloseDesktop($other)
    [void][Remvanta.Desk]::CloseDesktop($own)
}
'@
        if ("$said" -notmatch 'switched' -or "$said" -notmatch 'back') { Fail "the other desktop was not shown: $said" }
        if ((Get-Content $log -Raw) -notmatch 'the banner cannot be shown on the desktop that is on screen, the sessions are ended') { Fail 'a desktop that is closed to the system was shown without a banner, and the session went on' }
        if (-not (Wait-For 5 { -not (& $connected) })) { Fail 'the session is not ended' }
        Ok 'a desktop on which no banner can stand ends the session'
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
    'browsed' {
        $who = Gui '$env:USERPROFILE + [char]124 + (whoami)'
        $folder, $person = $who.Split('|')
        if ($Line -ne $folder) { Fail "the browser started in $Line, not in the folder of the person signed in, $folder" }
        $file = Join-Path $folder 'from-browser.txt'
        if (-not (Test-Path $file)) { Fail "the file from the browser is not in $folder" }
        $owner = (Get-Acl $file).Owner
        Remove-Item $file
        if ($owner -ne $person) { Fail "the file from the browser belongs to $owner, not to $person" }
        if (Test-Path 'C:\Windows\should-not-be-here.txt') { Fail 'the browser wrote into C:\Windows' }
        for ($i = 0; $i -lt 20; $i++) {
            $left = @(Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'remvanta.exe' -and $_.CommandLine -match 'files-worker' })
            if (-not $left) { break }
            Start-Sleep -Milliseconds 500
        }
        if ($left) { Fail 'a worker for files stays after the session' }
        Ok 'a browser used the files as the person signed in here, and got nowhere that person may not go'
    }
    'window' {
        # 600 x 400 from 300, 200 on. It turns yellow when it is clicked and writes down where. It ends by itself after 10 minutes.
        $colour = Join-Path (Resolve-Path $notes) 'window.txt'
        if ($Line -eq 'close') { Remove-Item $colour, "$colour.clicked", "$colour.ps1" -ErrorAction SilentlyContinue; break }
        $new = -not (Test-Path $colour)
        Set-Content $colour $Line -NoNewline
        if (-not $new) { break }
        Set-Content "$colour.ps1" @'
param([string]$file)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$form = [Windows.Forms.Form]@{ Text = 'Remvanta test window'; FormBorderStyle = 'None'; StartPosition = 'Manual'; Left = 300; Top = 200; Width = 600; Height = 400; TopMost = $true; ShowInTaskbar = $false }
$script:was = ''
$end = (Get-Date).AddMinutes(10)
$timer = [Windows.Forms.Timer]@{ Interval = 100 }
$timer.Add_Tick({
    $now = Get-Content $file -Raw -ErrorAction SilentlyContinue
    if (-not (Test-Path $file) -or (Get-Date) -gt $end) { $form.Close() }
    elseif ($now -and $now -ne $script:was) { $script:was = $now; $form.BackColor = [Drawing.Color]::FromName($now) }
})
$form.Add_MouseClick({ param($from, $at) Set-Content "$file.clicked" "$($at.Button) $($at.X) $($at.Y)"; $form.BackColor = [Drawing.Color]::Yellow })
# TopMost given above, before the window is there, is lost: another program's window then covers this one.
$form.Add_Shown({ $form.TopMost = $false; $form.TopMost = $true })
$timer.Start()
[Windows.Forms.Application]::Run($form)
'@
        Gui "Start-Process pwsh -WindowStyle Hidden -ArgumentList '-NoProfile', '-STA', '-File', '$colour.ps1', '$colour'" | Out-Null
        Start-Sleep 3
    }
    'typed' {
        $clicked = "$(Get-Content (Join-Path $notes 'window.txt.clicked') -ErrorAction SilentlyContinue)".Split(' ')
        if ($clicked[0] -ne 'Left' -or [Math]::Abs($clicked[1] - 200) -gt 2 -or [Math]::Abs($clicked[2] - 250) -gt 2) { Fail "the click was not where it was made: $clicked" }
        $typed = 'C:\Users\Public\remvanta-typed'
        if (-not (Wait-For 10 { Test-Path $typed })) { Fail 'what was typed into the Run box did not run' }
        Remove-Item $typed
        Ok 'a click in the browser lands in the right place, and the Windows key and a typed line work there'
    }
    'swap' {
        # Compared in the desktop itself: the way out of the GUI helper is not made for such letters.
        $same = Gui '(Get-Clipboard -Raw) -ceq "through 443, $([char]0xfc)n$([char]0xef)code too"; Set-Clipboard "from that PC, $([char]0xfc) too"'
        if ($same -ne 'True') { Fail 'the text the browser sent is not on the clipboard' }
    }
    'protected' {
        if (-not (Get-Process $Line -ErrorAction SilentlyContinue)) { Fail "$Line does not run: this is not Windows' protected screen" }
    }
    'refused' {
        if (Get-Process consent -ErrorAction SilentlyContinue) { Fail "the administrator's question is still up" }
        if (Get-Process notepad -ErrorAction SilentlyContinue) { Fail 'a No to the question started the program' }
        Ok "the administrator's question is seen in the browser, and its No arrives"
    }
    'captures' { @(Select-String -Path $log -Pattern 'screen capture: first picture').Count }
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
        # It belongs to a part of Windows (csrss) whose buttons UI Automation does not always know how to press, so the
        # button itself is told that it was pressed.
        $pressed = Gui @'
Add-Type -Namespace Remvanta -Name Press -MemberDefinition '[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);'
for ($i = 0; $i -lt 40; $i++) {
    $window = Get-GuiWindow -Title 'Remvanta' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($window) {
        $yes = Find-GuiElement -Window $window -Name 'Yes' -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($yes -and [Remvanta.Press]::PostMessage([IntPtr]$yes.Current.NativeWindowHandle, 0x00F5, 0, 0)) { 'pressed'; break } # BM_CLICK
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
    'olddirect' {
        # The service of a version before 0.11 also lets others in by address: the check it makes of a new version is then stricter.
        $words = Join-Path $notes 'direct-words.txt'
        $answers = Join-Path $notes 'direct-answers.txt'
        Set-Content $words -Value '{"cmd":"direct_password","password":"meadow-lamp-river"}', '{"cmd":"direct_host","enabled":true}'
        Start-Process $program -ArgumentList 'service-direct' -RedirectStandardInput $words -RedirectStandardOutput $answers -Wait -WindowStyle Hidden
        Remove-Item $words, $answers -ErrorAction SilentlyContinue
        if (-not (Wait-For 20 { (Get-Content $statusFile -Raw | ConvertFrom-Json).direct.listening })) { Fail 'the old service does not listen for direct connections' }
        if (-not (Test-Path (Join-Path $state 'direct\device.hwkey'))) { Fail 'the old service keeps no key for direct connections in the TPM' }
        Ok 'the old service lets others in by its address too'
    }
    'nodirect' {
        if (-not (Wait-For 20 { -not (Test-Path (Join-Path $state 'direct')) })) { Fail 'what direct connections kept is still there' }
        if ((Get-Content $statusFile -Raw) -match '"direct"') { Fail 'the status still speaks of direct connections' }
        if (Get-NetTCPConnection -LocalPort 47820 -State Listen -ErrorAction SilentlyContinue) { Fail 'the port of direct connections is still open' }
        Ok 'what direct connections kept is gone, with its key in the TPM, and the port is closed'
    }
    'over' {
        # As a person who downloads the new version: the service is set up again by it, without a server's address.
        $setup = Get-Setup
        if (-not $setup) { Fail 'there is no new installer in apps\desktop\build' }
        $version = $setup.VersionInfo.ProductVersion.Trim()
        $files = 'identity.json', 'device.hwkey' | ForEach-Object { Join-Path $state $_ }
        $saved = $files | ForEach-Object { Hash $_ }
        $was = (Get-Content $statusFile -Raw | ConvertFrom-Json).version
        if ($was -eq $version) { Fail "the version before is $version too" }
        Write-Output "$($setup.Name), SHA-256 $((Hash $setup.FullName).ToLower())"
        Stop-TestApp
        $run = Start-Process $setup.FullName -ArgumentList '/S', '/SERVICE' -Wait -PassThru
        if ($run.ExitCode -ne 0) { Fail "the new installer ended with $($run.ExitCode)" }
        $status = { try { Get-Content $statusFile -Raw -ErrorAction Stop | ConvertFrom-Json } catch { $null } }
        if (-not (Wait-For 60 { $now = & $status; $now.online -and $now.version -eq $version })) {
            Fail "after the new installer the service is not connected as ${version}: $(Get-Content $log -Tail 4)"
        }
        if (Compare-Object $saved ($files | ForEach-Object { Hash $_ })) { Fail 'the new installer changed what the PC saved' }
        $listed = (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$app").DisplayVersion
        if ($listed -ne $version) { Fail "Windows lists version $listed" }
        Ok "the installer of $version ran over ${was}: the service is connected as the new version, with the same key"
    }
    'updates' {
        # The service, offered versions that are broken on purpose (src-tauri/src/hooks.rs) and then a good one.
        if ($release) { Fail 'only a development build can be offered test versions' }
        $own = Join-Path $state 'service'
        $serviceLog = Join-Path $own 'logs\remvanta.log'
        $status = { try { Get-Content $statusFile -Raw -ErrorAction Stop | ConvertFrom-Json } catch { $null } }
        $before = & $status
        $files = 'identity.json', 'device.hwkey' | ForEach-Object { Join-Path $state $_ }
        $saved = $files | ForEach-Object { Hash $_ }
        $programBefore = Hash $program
        $feed = Start-Feed
        try {
            Set-Content (Join-Path $own 'update-test.json') "{`"feed`":`"http://127.0.0.1:18096/latest.json`",`"public_key`":`"$Line`"}"
            foreach ($broken in 'exit', 'helper', 'offline', '') {
                Set-Content (Join-Path $own 'trial-test') "start 20`nreach 15`nsteady 5`n$(if ($broken) { "break $broken" } else { "every 20" })"
                Remove-Item (Join-Path $own 'trial.json') -ErrorAction SilentlyContinue
                $from = @(Get-Content $serviceLog).Count
                # The good one is found by the service while it runs: nobody starts it again or tells it. A service before
                # 0.13.0 looks only at its start and every six hours.
                if (-not $broken -and -not $env:REMVANTA_TEST_OLD) { break }
                Restart-Service $service
                if (-not $broken) { break }
                if (-not (Wait-For 100 { (Get-Content $serviceLog | Select-Object -Skip $from) -match '99.0.0 does not work on this computer and is not installed' })) {
                    Fail "a broken version ($broken) was not found to be broken: $(Get-Content $serviceLog -Tail 4)"
                }
                if (-not (Wait-For 30 { $now = & $status; $now.online -and $now.version -eq $before.version })) { Fail "after a broken version ($broken) the PC is not reached as before" }
                if ((Hash $program) -ne $programBefore) { Fail "a broken version ($broken) was put in place" }
                if (Compare-Object $saved ($files | ForEach-Object { Hash $_ })) { Fail "the trial of a broken version ($broken) changed what the PC saved" }
                if (-not (Wait-For 20 { -not (Test-Path (Join-Path $own 'trial')) -and -not (Test-Path ($program -replace 'exe$', 'new.exe')) })) { Fail "the trial of a broken version ($broken) left something behind" }
            }
            Ok 'versions that end at once, have no working helper or do not connect are not installed, and the PC is reached as before'
            if (-not (Wait-For 120 { $now = & $status; $now.online -and $now.version -eq '99.0.0' })) { Fail "the good version was not installed: $(Get-Content $serviceLog -Tail 4)" }
            if (Compare-Object $saved ($files | ForEach-Object { Hash $_ })) { Fail 'the update changed what the PC saved' }
            if (-not (Wait-For 10 { -not (Test-Path (Join-Path $own 'trial.json')) -and -not (Test-Path ($program -replace 'exe$', 'old.exe')) })) { Fail 'the update left something behind' }
            Ok "a version that works was found$(if (-not $env:REMVANTA_TEST_OLD) { ' by the running service' }), tried, put in place and started; the PC is connected and still the same computer"
        } finally { Stop-Process -Id $feed.Id -Force -ErrorAction SilentlyContinue }
    }
    'appupdates' {
        if ($release) { Fail 'only a development build can be offered test versions' }
        $exe = Join-Path $installed 'Remvanta.exe'
        $data = Join-Path $env:LOCALAPPDATA $app
        $appLog = Join-Path $data 'logs\remvanta.log'
        $test = Join-Path (Resolve-Path $notes) 'app-trial-test.txt'
        $running = { @(Get-Process -Name Remvanta -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }).Count -eq 1 }
        $setup = Get-ChildItem (Join-Path $notes 'feed\*.exe') | Select-Object -First 1
        $first = Hash $exe
        New-Item -ItemType Directory -Force $data | Out-Null
        Set-Content (Join-Path $data 'app.json') '{"automatic_updates":true,"install_updates_alone":true}'
        $start = "`$env:REMVANTA_UPDATE_FEED='http://127.0.0.1:18096/latest.json'; `$env:REMVANTA_UPDATE_KEY='$Line'; `$env:REMVANTA_TRIAL_TEST='$test'; Start-Process '$exe' -ArgumentList '--background'"
        $feed = Start-Feed
        try {
            foreach ($broken in 'exit', 'hang', '') {
                Stop-TestApp
                Remove-Item (Join-Path $data 'trial.json') -ErrorAction SilentlyContinue
                Set-Content $test "start 10`nreach 15`nsteady 5`n$(if ($broken) { "break $broken" })"
                $from = @(Get-Content $appLog -ErrorAction SilentlyContinue).Count
                Gui $start | Out-Null
                if (-not $broken) { break }
                if (-not (Wait-For 90 { (Get-Content $appLog -ErrorAction SilentlyContinue | Select-Object -Skip $from) -match '99.0.0 does not work on this computer and is not installed' })) {
                    Fail "a broken version of the app ($broken) was not found to be broken: $(Get-Content $appLog -Tail 4)"
                }
                Start-Sleep 12
                if (-not (& $running)) { Fail "the app did not go on after a broken version ($broken)" }
                if ((Hash $exe) -ne $first) { Fail "a broken version of the app ($broken) was put in place" }
                if (Test-Path (Join-Path $data 'trial')) { Fail "the trial of a broken app ($broken) left its folder" }
            }
            Ok 'the app does not install a version that ends at once or never starts, and goes on by itself'
            if (-not (Wait-For 120 { (Hash $exe) -and (Hash $exe) -ne $first -and (& $running) })) { Fail "the app did not install the good version: $(Get-Content $appLog -Tail 4)" }
            $listed = (Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$app").DisplayVersion
            if ($listed -ne '99.0.0') { Fail "Windows lists version $listed" }
            $files = @(Get-ChildItem $installed -Name)
            if ($files.Count -ne 2) { Fail "the program's folder holds more than the program and its uninstaller: $files" }
            Ok 'the app tried a version that works, installed it and started again as it'
            # An installer that cannot replace the program, because something holds the file: the app comes back.
            Stop-TestApp
            Start-Sleep 1
            $second = Hash $exe
            $held = [IO.File]::Open($exe, 'Open', 'Read', 'Read')
            try {
                Gui "`$env:REMVANTA_UPDATE_FEED=''; Start-Process '$($setup.FullName)' -ArgumentList '/P', '/R'" | Out-Null
                if (-not (Wait-For 60 $running)) { Fail 'an installer that gave up left the PC without the app' }
            } finally { $held.Dispose() }
            if ((Hash $exe) -ne $second) { Fail 'the program changed although the installer gave up' }
            Ok 'when the installer cannot go on, the app that is there starts again'
        } finally {
            Stop-Process -Id $feed.Id -Force -ErrorAction SilentlyContinue
            Remove-Item $test -ErrorAction SilentlyContinue
            Stop-TestApp
        }
    }
    'leave' {
        # What the window does after "Remove this computer" and the administrator's yes.
        $done = Start-Process $program -ArgumentList 'service-leave' -Wait -PassThru -WindowStyle Hidden
        if ($done.ExitCode -ne 0) { Fail "the PC was not taken off its server (exit code $($done.ExitCode))" }
        $now = Get-Content $statusFile -Raw | ConvertFrom-Json
        if ($now.enrolled) { Fail 'the service still has its server' }
        if ($now.not_told) { Fail 'the server was not told' }
        Ok 'the PC is on no server any more, and its server was told'
    }
    'remove' {
        Remove-Item (Join-Path $notes 'window.txt*') -ErrorAction SilentlyContinue # ends the test's window
        Stop-TestApp
        Remove-Item -Recurse -Force (Join-Path $notes 'feed') -ErrorAction SilentlyContinue
        $keys = @('device.hwkey' | ForEach-Object { Join-Path $state $_ } | Where-Object { Test-Path $_ } | ForEach-Object { (Get-Content $_ -Raw).Trim() })
        $uninstall = Join-Path $installed 'uninstall.exe'
        if (Test-Path $uninstall) {
            # _?= makes the uninstaller wait instead of working from a copy.
            Start-Process $uninstall -ArgumentList "/S _?=$installed" -Wait
            Remove-Item -Recurse -Force $installed -ErrorAction SilentlyContinue
        }
        if (Get-Service $service -ErrorAction SilentlyContinue) { Fail 'the uninstaller left the service' }
        if (Test-Path "C:\Program Files\$app Service") { Fail "the uninstaller left the service's program" }
        if (Get-NetFirewallRule -DisplayName "$app* direct connection" -ErrorAction SilentlyContinue) { Fail 'the uninstaller left a firewall rule' }
        foreach ($key in "Software\$app", "Software\Microsoft\Windows\CurrentVersion\Uninstall\$app") {
            if (Test-Path "HKCU:\$key") { Fail "the uninstaller left the key HKCU\$key" }
        }
        $starts = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
        if ($starts -and $starts.PSObject.Properties.Name -contains $app) { Fail 'the uninstaller left the entry that starts the app at sign-in' }
        Ok 'uninstalling the app removed the service, its firewall rule and its keys in the registry'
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
