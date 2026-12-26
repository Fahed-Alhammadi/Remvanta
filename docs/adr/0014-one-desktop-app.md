# 0014: One desktop app for Mac, Windows and Linux

Date: 2026-12-20. Status: accepted. The owner decided it on 2026-12-20 ("set them all Tauri, so in future it
is easy to add features and less work, because the three platforms use the same core"). It replaces the app
part of [0001](0001-scope-and-order.md) (SwiftUI, WinUI 3 and Qt 6), [0007](0007-core-as-a-c-library.md)
(the core as a C library) and the updater of [0010](0010-updates-on-windows-and-linux.md).

Changed 2026-12-21: the owner confirmed that no Mac runs an app before 0.4.0, so releases stopped publishing
`appcast.xml` and the app no longer carries the Sparkle key. What point 6 and "What it costs" say about the
Sparkle feed is history. The zip stays as the Mac download.

Changed 2026-12-26 by [0021](0021-one-server-one-page.md): since 0.11.0 the app only shares the computer it runs on. The remote picture in
the app (point 3) is gone.

## Decision

1. **One app, `apps/desktop`, for all three systems.** It is a Tauri 2 program in Rust. Its windows are web
   pages (React and TypeScript, sharing the console's styles) drawn by the system's web view: WebView2 on
   Windows, WebKit on a Mac, WebKitGTK inside the AppImage on Linux.
2. **The core is linked as a Rust crate.** No C library and no JSON across a language border. The app sends
   the core's commands and gets its events as before, as JSON between the pages and the Rust side.
3. **The remote picture** is received by the core and handed to the page as raw I420 through a Tauri
   channel. The page draws it with WebGL, one picture on its way at a time.
4. **What a web view cannot do stays native, and small.** On a Mac a Swift file compiled into the program
   keeps the device key in the Secure Enclave and registers the login item. On Windows the device key lives
   in the TPM through Windows' own key storage. Screen capture, input and sound stay in the core.
5. **Updates use Tauri's updater** with the same feed (`latest.json`) and the same project key as before.
   The key is never replaced.
6. **Installed apps move over by updating.** The Linux AppImage and the Windows installer keep their file
   names, folders and feed entries, so the 0.3.0 apps install the new one as an ordinary update. Mac apps
   before 0.4.0 update with Sparkle, so each release still publishes the zip and `appcast.xml` for them,
   signed with the same key, and the new app's build number is higher than the old one's. The state folder
   and the device key are read as they are, so a computer stays added.
7. **The three old apps and the C library are deleted** in the release that ships the new app.

## Why

- Three apps in three languages meant every feature three times, and two of the three could not be run
  where they were written. One app is built and tested on all three systems from one source.
- The owner's other desktop projects already use Tauri on Windows and Linux.
- A spike showed the picture path is fast enough: full HD at 30 pictures a second, about 5 ms a draw on
  Linux with software graphics and under 1 ms on a Mac.

## What it costs

- The app depends on the system's web view. A Windows PC without WebView2 needs a download at install.
  The AppImage is larger because it carries WebKitGTK.
- On a Mac this is the project's exception to the owner's rule that Mac apps are native SwiftUI with
  Sparkle. The Sparkle feed must be kept for as long as apps before 0.4.0 are in use.
- The move of an installed Mac app through Sparkle can only be proven by a real release. If it fails, the
  old app stays and the new one is installed by hand; the Mac stays added either way.
- Tested so far only in containers on Linux, on one Mac and on one Windows 11 test machine.
