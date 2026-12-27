//! The app's own icon on KDE and GNOME, through the StatusNotifierItem protocol on the session bus: the library behind
//! Tauri's icon hears no clicks on Linux.
//! - KDE asks an icon without a menu to show something of its own: both buttons open the panel (`panel.rs`).
//! - GNOME (its AppIndicator extension) hides an icon without a menu and draws the menu itself, so it gets the short
//!   one of `tray.rs`. It tells the app of a double click, which opens the window.
//!
//! Any other desktop keeps Tauri's icon with the same short menu.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use tauri::{AppHandle, PhysicalPosition, PhysicalSize, Rect};
use zbus::object_server::SignalEmitter;
use zbus::{Connection, ObjectPath, OwnedVariant, Structure, Variant, connection, fdo, interface};

use crate::tray::{self, Entry, STATUS};
use crate::{panel, paths, windows};

const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/MenuBar";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";

#[derive(Debug, PartialEq, Clone, Copy)]
enum Desktop {
    Kde,
    Gnome,
}

fn desktop(current: &str) -> Option<Desktop> {
    let is = |name: &str| current.split(':').any(|d| d.eq_ignore_ascii_case(name));
    if is("KDE") {
        Some(Desktop::Kde)
    } else if is("GNOME") {
        Some(Desktop::Gnome)
    } else {
        None
    }
}

/// Width, height, and the picture as ARGB32 in network byte order: what the protocol wants.
type Pixmap = (i32, i32, Vec<u8>);

struct State {
    app: AppHandle,
    gnome: bool,
    icon: Vec<Pixmap>,
    line: Mutex<String>,
    revision: AtomicU32,
}

impl State {
    fn line(&self) -> String {
        self.line.lock().map(|line| line.clone()).unwrap_or_default()
    }

    /// The lines of the menu with their numbers, from 1. The menu itself is 0.
    fn entries(&self) -> Vec<(i32, Entry)> {
        (1..).zip(tray::entries(&self.line(), paths::app_name(paths::DEV))).collect()
    }
}

#[derive(Clone)]
pub struct Handle {
    state: Arc<State>,
    bus: Arc<OnceLock<Connection>>,
}

/// None on another desktop, or without a session bus: Tauri's icon is used then.
pub fn create(app: &AppHandle) -> Option<Handle> {
    let kind = desktop(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())?;
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS")?;
    let picture = app.default_window_icon()?;
    let argb = picture.rgba().as_chunks::<4>().0.iter().flat_map(|[r, g, b, a]| [*a, *r, *g, *b]).collect();
    let handle = Handle {
        state: Arc::new(State {
            app: app.clone(),
            gnome: kind == Desktop::Gnome,
            icon: vec![(picture.width() as i32, picture.height() as i32, argb)],
            line: Mutex::new("Starting".into()),
            revision: AtomicU32::new(1),
        }),
        bus: Arc::default(),
    };
    let serving = handle.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = serving.serve().await {
            remvanta_engine::note(&format!("no tray icon: {error}"));
        }
    });
    Some(handle)
}

impl Handle {
    /// Whether a click opens the panel. GNOME draws a menu.
    pub fn has_panel(&self) -> bool {
        !self.state.gnome
    }

    async fn serve(&self) -> zbus::Result<()> {
        use futures_util::StreamExt;
        let bus = connection::Builder::session()
            .serve_at(ITEM, Item(self.state.clone()))
            .serve_at(MENU, ShortMenu(self.state.clone()))
            .build()
            .await?;
        let _ = self.bus.set(bus.clone());
        // Now, and each time the desktop's tray starts: at the sign-in it may come later than this app.
        let names = fdo::DBusProxy::new(&bus).await?;
        let mut changes = names.receive_name_owner_changed_with_args(&[(0, WATCHER)]).await?;
        register(&bus).await;
        while let Some(change) = changes.next().await {
            if change.args().is_ok_and(|change| change.new_owner().is_some()) {
                register(&bus).await;
            }
        }
        Ok(())
    }

    pub fn say(&self, text: &str) {
        if let Ok(mut line) = self.state.line.lock() {
            *line = text.to_owned();
        }
        let revision = self.state.revision.fetch_add(1, Ordering::SeqCst) + 1;
        let Some(bus) = self.bus.get().cloned() else { return };
        tauri::async_runtime::spawn(async move {
            if let Ok(item) = SignalEmitter::new(&bus, ITEM) {
                let _ = Item::new_tool_tip(&item).await;
            }
            if let Ok(menu) = SignalEmitter::new(&bus, MENU) {
                let _ = ShortMenu::layout_updated(&menu, revision, 0).await;
            }
        });
    }
}

async fn register(bus: &Connection) {
    let Some(name) = bus.unique_name() else { return };
    let asked = bus.call_method(Some(WATCHER), "/StatusNotifierWatcher", Some(WATCHER), "RegisterStatusNotifierItem", &name.as_str()).await;
    if let Err(error) = asked {
        // Asked again when one appears.
        remvanta_engine::note(&format!("this desktop has no tray yet: {error}"));
    }
}

struct Item(Arc<State>);

impl Item {
    fn click(&self, right: bool, x: i32, y: i32) {
        let (app, gnome) = (self.0.app.clone(), self.0.gnome);
        // When it came, not when the thread below gets to it: that one may be making a window.
        let when = std::time::Instant::now();
        let _ = self.0.app.run_on_main_thread(move || {
            if gnome {
                // The extension says so for a double click only: a single one shows the menu.
                let _ = windows::main(&app);
                return;
            }
            // Where the click was, not where the icon is. 0, 0 means that the desktop does not say (Wayland).
            let at = Rect { position: PhysicalPosition::new(x, y).into(), size: PhysicalSize::new(1u32, 1u32).into() };
            panel::clicked(&app, right, ((x, y) != (0, 0)).then_some(&at), when);
        });
    }
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    fn activate(&self, x: i32, y: i32) {
        self.click(false, x, y);
    }

    fn context_menu(&self, x: i32, y: i32) {
        self.click(true, x, y);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        if paths::DEV { "remvanta-dev" } else { "remvanta" }
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        paths::app_name(paths::DEV)
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    /// KDE finds none here and calls `ContextMenu`.
    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(if self.0.gnome { MENU } else { "/NO_DBUSMENU" })
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        self.0.icon.clone()
    }

    /// The name of an icon, an icon, a title and a text.
    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        (String::new(), vec![], paths::app_name(paths::DEV).into(), self.0.line())
    }

    #[zbus(signal)]
    async fn new_tool_tip(item: &SignalEmitter<'_>) -> zbus::Result<()>;
}

// ---------------------------------------------------------------- the menu GNOME draws

type Props = HashMap<String, OwnedVariant>;
/// A number, what it is, and what is under it.
type Node = (i32, Props, Vec<Variant<'static>>);

/// All of it each time: GNOME keeps what it was not told again from the line that had this number before.
fn props(entry: &Entry) -> Props {
    let mut props = Props::new();
    let mut set = |name: &str, value: Variant<'_>| {
        if let Ok(value) = value.try_to_owned() {
            props.insert(name.into(), value);
        }
    };
    let line = entry.id.is_empty();
    set("type", if line { "separator" } else { "standard" }.into());
    // One "_" marks a letter of the keyboard in this protocol. Two are the character.
    set("label", entry.text.replace('_', "__").into());
    set("enabled", (!line && entry.id != STATUS).into());
    set("children-display", "".into());
    props
}

struct ShortMenu(Arc<State>);

#[interface(name = "com.canonical.dbusmenu")]
impl ShortMenu {
    fn get_layout(&self, parent_id: i32, recursion_depth: i32, _property_names: Vec<String>) -> fdo::Result<(u32, Node)> {
        let revision = self.0.revision.load(Ordering::SeqCst);
        let entries = self.0.entries();
        if parent_id != 0 {
            let (id, entry) =
                entries.into_iter().find(|(id, _)| *id == parent_id).ok_or_else(|| fdo::Error::InvalidArgs("no such line".into()))?;
            return Ok((revision, (id, props(&entry), vec![])));
        }
        let mut under = vec![];
        for (id, entry) in entries.iter().filter(|_| recursion_depth != 0) {
            let none: Vec<Variant<'static>> = vec![];
            if let Ok(node) = Structure::builder().add_field(*id).add_field(props(entry)).add_field(none).build() {
                under.push(Variant::from(node));
            }
        }
        let mut root = Props::new();
        if let Ok(value) = Variant::from("submenu").try_to_owned() {
            root.insert("children-display".into(), value);
        }
        Ok((revision, (0, root, under)))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _property_names: Vec<String>) -> Vec<(i32, Props)> {
        self.0.entries().iter().filter(|(id, _)| ids.is_empty() || ids.contains(id)).map(|(id, entry)| (*id, props(entry))).collect()
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedVariant> {
        let entry = self.0.entries().into_iter().find(|(number, _)| *number == id);
        entry.and_then(|(_, entry)| props(&entry).remove(name)).ok_or_else(|| fdo::Error::InvalidArgs("no such property".into()))
    }

    fn event(&self, id: i32, event_id: &str, _data: Variant<'_>, _timestamp: u32) {
        if event_id != "clicked" {
            return;
        }
        if let Some((_, entry)) = self.0.entries().into_iter().find(|(number, _)| *number == id) {
            let app = self.0.app.clone();
            let _ = self.0.app.run_on_main_thread(move || tray::chosen(&app, entry.id));
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        for (id, kind, data, time) in events {
            self.event(id, &kind, data.into(), time);
        }
        vec![]
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (vec![], vec![])
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        vec![]
    }

    #[zbus(signal)]
    async fn layout_updated(menu: &SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_kde_and_gnome_get_an_icon_of_our_own() {
        assert_eq!(desktop("KDE"), Some(Desktop::Kde));
        assert_eq!(desktop("ubuntu:GNOME"), Some(Desktop::Gnome));
        assert_eq!((desktop("XFCE"), desktop("")), (None, None));
        // Its tray reads only the name of a picture, which Tauri's icon has.
        assert_eq!(desktop("Unity:Unity7:ubuntu"), None);
    }

    #[test]
    fn a_line_between_groups_never_keeps_the_words_of_another() {
        for entry in tray::entries("a_b", "Remvanta") {
            let props = props(&entry);
            for name in ["type", "label", "enabled", "children-display"] {
                assert!(props.contains_key(name), "{entry:?} says nothing of {name}");
            }
        }
    }
}
