use std::{
    fs,
    path::PathBuf,
    process::{Command, exit},
};

fn main() {
    // On Linux, libwebrtc's screen capture calls GLib and GIO (for the desktop portal) but the
    // `webrtc-sys` crate only uses their headers. The program that contains libwebrtc has to
    // link them, so it is done here for everything built on this crate.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        for library in ["gio-2.0", "gobject-2.0", "glib-2.0"] {
            println!("cargo:rustc-link-lib=dylib={library}");
        }
    }
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        nasm();
    }
}

/// Without nasm the video encoder (`openh264-sys2`) still builds, without a word, and is two to
/// four times slower. That must never be shipped, so the build stops here. When nasm is there and
/// fails on a part of it, only `core/check-nasm.sh` sees that, after the build.
fn nasm() {
    // It may have been built already, beside this script, and cargo would keep it.
    let mark = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("built-without-nasm");
    let stop = |why: &str| {
        let _ = fs::write(&mark, "");
        eprintln!("{why}");
        exit(1);
    };
    // The encoder's own build leaves nasm out when this is set, to anything.
    if std::env::var_os("OPENH264_NO_ASM").is_some() {
        stop("Remvanta needs a fast video encoder: OPENH264_NO_ASM must not be set");
    }
    // The same places as the encoder's own build looks in.
    let nasm = std::env::var_os("NASM").unwrap_or_else(|| "nasm".into());
    if !Command::new(nasm).arg("-v").output().is_ok_and(|said| said.status.success()) {
        stop("Remvanta needs nasm to build a fast video encoder: https://www.nasm.us");
    }
    if mark.exists() {
        stop(
            "The video encoder may have been built without nasm before. Build it again after:\n\
             cargo clean -p openh264-sys2 -p remvanta-engine",
        );
    }
}
