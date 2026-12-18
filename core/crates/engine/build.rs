// On Linux, libwebrtc's screen capture calls GLib and GIO (for the desktop portal) but the
// `webrtc-sys` crate only uses their headers. The program that contains libwebrtc has to
// link them, so it is done here for everything built on this crate.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        for library in ["gio-2.0", "gobject-2.0", "glib-2.0"] {
            println!("cargo:rustc-link-lib=dylib={library}");
        }
    }
}
