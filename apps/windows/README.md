# Remvanta for Windows

The Windows app: WinUI 3 (Windows App SDK 2.7, .NET 10, C#) on top of the shared Rust core
(`remvanta_core.dll`). It has the same screens as the Mac and Linux apps: connect to your server, add this PC,
sign in, the device list, the session window with mouse and keyboard, comparing codes, the question before
anyone can see this PC, the banner with Stop, Settings, Account and About.

> **Status: written, never built, never run.** This code was written on a Mac. Two checks were possible there:
> the C# code compiles against the real Windows App SDK (`sh apps/windows/scripts/check-on-linux.sh`, in a .NET
> container), and the core's Windows input code type-checks for the Windows target. Nothing else is known. The
> whole build (`App.xaml`, linking libwebrtc for Windows, packaging) and every screen still have to be tried on
> a Windows PC.

## Build (on Windows 10 or 11)

You need the .NET 10 SDK, Rust with the MSVC toolchain, the Visual Studio Build Tools with the C++ workload,
and `cargo-about` (`cargo install cargo-about --locked --features cli`).

```powershell
pwsh apps/windows/build.ps1
```

This makes a development copy named "Remvanta Dev" in `apps/windows/build/Debug-x64`. It keeps its data in
`%LOCALAPPDATA%\Remvanta Dev`, so it never touches an installed Remvanta. Add `-Configuration Release` for the
real name, and `-Platform ARM64` for Windows on Arm.

## First things to try on a Windows PC

1. Does `build.ps1` finish? The most likely trouble is linking libwebrtc and the notices step.
2. Does the window open and show "Connect to your server"?
3. Enroll, sign in, and connect to a Mac or Linux host. Is the picture shown? Do mouse, wheel and keys arrive?
4. Connect from another device to this PC. Does the question appear on top, is Decline focused, does the banner
   stay on top, does Stop end the session?
5. Screen capture and input injection by the core on Windows (`capture.rs`, `windows.rs`) have never run.
6. With two monitors on this PC: does a controller get a "Screen" list, does the picture change, and does the
   pointer land on the right monitor? The pointer code assumes that a captured picture's position counts from
   the top left corner of the whole desktop. Try it with the second monitor to the left of the first too.
7. Sound: allow "hear this PC's sound" in a request and play something. Does the other computer hear it? And
   as controller, does the other computer's sound come out of this PC, and does "Sound off" stop it? Recording
   what Windows plays (WASAPI loopback) has never run.
8. The installer: `pwsh apps/windows/build.ps1 -Configuration Release -Installer` (needs NSIS 3, `makensis`
   on PATH). The script `installer/remvanta.nsi` was only checked for syntax on Linux
   (`sh apps/windows/scripts/check-installer-on-linux.sh`). Try: install, start from the Start menu, install
   again over it, uninstall. It installs for one person, without an administrator.
9. Updates: Settings has "Update automatically" and "Check for updates". None of it has run. An update runs
   the next installer with `/P /R`: it should show only progress, wait for the app to close, and start the app
   again. This needs a release to update to, or a local feed.
10. The device key in the TPM (`Core/HardwareKey.cs`, never run). Add the PC with an enrollment code, then look
    at This PC: "Device key" should say "In this PC's security chip (TPM)", and the state folder should hold
    `device.hwkey` and no `device.key`. Connect to and from another computer: it must still work. If it says
    "In a file on this PC" on a PC that has a TPM 2.0, the TPM refused a P-256 signing key: please tell me.
    After "Remove this PC", `certutil -csp "Microsoft Platform Crypto Provider" -key -user` should no longer
    list a key named "Remvanta device key ...".

## What it does not have yet

- No installer and no updates. The build is a folder. Nothing is code signed (a project decision), so Windows
  shows a SmartScreen warning.
- No tray icon and no start with Windows.
- It cannot control windows that run as administrator, the sign-in screen or the secure desktop (UAC prompts).
- Keys that Windows keeps for itself (the Windows key, Alt+Tab, Ctrl+Alt+Del) are not sent to the remote computer.

## Layout

- `Remvanta/Core/Native.cs`: the C interface of the core. `Remvanta/Core/CoreModel.cs`: state and commands.
- `Remvanta/MainWindow.cs`, `Remvanta/Pages/Views.cs`: the main window and its pages, built in C#.
- `Remvanta/SessionWindow.cs`: the remote screen and input. `Remvanta/HostingWindows.cs`: the question and the banner.
- `Remvanta/Assets/remvanta.ico` is made from the logo by `scripts/make-icon.mjs`. The logo itself is not changed.
