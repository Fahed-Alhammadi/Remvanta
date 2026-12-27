# 0023: A panel beside the icon instead of a menu

Date: 2026-12-27. Status: accepted by the owner on 2026-12-27.

The icon in the menu bar or the tray had the system's plain menu with three lines. Now a click with either button opens a small panel of the app's own beside the
icon. It says how the computer stands and has the few things a person wants without opening the window. A double click opens the window.

- **One panel on Windows, macOS and KDE.** It closes on Escape, on a click outside, and on another click on the icon.
- **It opens at once.** The first click acts without waiting for a possible second one. When the second comes, the panel gives way to the window.
- **Linux.** The library behind Tauri's icon hears no clicks there, so the app has its own icon for the protocol KDE and GNOME use (StatusNotifierItem, over the
  session bus). KDE asks an icon without a menu to show something of its own. GNOME hides an icon without a menu and draws the menu itself, so it gets a short one.
  Other desktops keep Tauri's icon with the same short menu.
- **The panel asks inside itself** before it quits or turns access on. Another window would take the keyboard, and the panel would close.
- **A connection through the system service is not ended from the panel.** The service listens to its own bar at the top of the screen and to the server. A new
  way for any program of the signed-in person to give it that order is not worth the click it saves. The panel says where to click.
- **The page of the panel names what it wants, never an address.** "Web page" opens the server this computer is on, checked by the app itself.
