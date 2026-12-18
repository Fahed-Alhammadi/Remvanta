# Remvanta for Linux

The Linux app: Qt 6 and QML (C++) on top of the shared Rust core (`libremvanta_core.so`). It has the same
screens as the Mac app: connect to your server, add this computer, sign in, the device list, the session window
with mouse and keyboard, comparing codes, the question before anyone can see this computer, the banner with
Stop, Settings, Account and About.

> **Status: built and tested in containers only.** It is built in Debian 13 (Qt 6.8) and tested on a virtual X11
> screen by [`scripts/e2e-linux-app.sh`](../../scripts/e2e-linux-app.sh). Nobody has used it on a real Linux
> desktop yet.

## Build

From any computer with Docker:

```bash
apps/linux/build.sh
```

This makes a development copy ("Remvanta Dev", own data folder) inside the Docker volume
`remvanta-linux-target`, for the processor type of the Docker machine. `apps/linux/build.sh app release`
builds the real name. To build on a Linux machine without Docker, read `build-inner.sh` for the tools it needs.

## Test

```bash
docker build -t remvanta:test .
sh scripts/e2e-linux-app.sh remvanta:test
```

Two containers with virtual screens and the server image. The app controls the other computer (a real pointer
move, click and key press in its session window arrive on the other X server), then the app is controlled (the
question is answered with the keyboard, the banner shows, the other side receives the app's screen, view only).

## What it needs to run

Qt 6.5 or newer with Quick, Quick Controls and the SVG plugin (Debian: `qml6-module-qtquick-controls`,
`qml6-module-qtquick-layouts`, `qml6-module-qtquick-window`, `qml6-module-qtquick-dialogs`, `qt6-svg-plugins`), and an X11 session for full use.

## What it does not have yet

- No package (deb, rpm, Flatpak or AppImage) and no updates.
- **Wayland:** another person's mouse and keyboard cannot be applied in a Wayland session, so a Wayland host is
  watch only. Screen capture on Wayland goes through the desktop's own screen-sharing prompt and has not been
  tried. Controlling another computer from a Wayland session should work, and has not been tried either.
- No tray icon and no start at login. Closing the main window quits the app.
- Keys that the desktop keeps for itself (for example Alt+Tab, or the Super key) are not sent to the remote
  computer.
- Not tested: a real desktop (GNOME, KDE), a real graphics card, high-DPI screens, a screen reader, x86-64.

## Layout

- `src/Core.{h,cpp}`: the bridge between the core's JSON and QML. `src/RemoteScreen.{h,cpp}`: the remote
  screen and input.
- `qml/`: one file per page or window.
- `build.Dockerfile`, `build.sh`, `build-inner.sh`: the build. `legal/`: the third-party license texts.
- `resources/remvanta.svg` is a copy of the logo, unchanged.
