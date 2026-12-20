fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        swift_part();
    }
    tauri_build::build()
}

/// The Mac app's small Swift part (macos/Native.swift), as a static library inside the
/// program. Needs Xcode's command line tools, which every Mac build needs anyway.
fn swift_part() {
    use std::path::PathBuf;
    use std::process::Command;

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        _ => "x86_64",
    };
    let target = format!("{arch}-apple-macosx{}", std::env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| "14.6".into()));
    let library = out.join("libremvanta_native.a");
    let mut swiftc = Command::new("xcrun");
    swiftc.args(["swiftc", "-emit-library", "-static", "-parse-as-library", "-module-name", "RemvantaNative", "-target", &target]);
    if std::env::var("PROFILE").as_deref() == Ok("release") {
        swiftc.arg("-O");
    }
    let status = swiftc.arg("-o").arg(&library).arg("macos/Native.swift").status().expect("swiftc could not be started (xcrun swiftc)");
    assert!(status.success(), "macos/Native.swift did not compile");

    let said = |arguments: &[&str]| {
        let output = Command::new("xcrun").args(arguments).output().expect("xcrun could not be started");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=remvanta_native");
    // Swift's own libraries: the system's at run time, the SDK's to link against.
    println!("cargo:rustc-link-search=native={}/usr/lib/swift", said(&["--show-sdk-path"]));
    if let Some(toolchain) = PathBuf::from(said(&["--find", "swiftc"])).parent().and_then(|bin| bin.parent()) {
        println!("cargo:rustc-link-search=native={}", toolchain.join("lib/swift/macosx").display());
    }
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    println!("cargo:rerun-if-changed=macos/Native.swift");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
}
