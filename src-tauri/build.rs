fn main() {
    // Build scripts are compiled for the host; check the target OS instead of
    // `cfg!(target_os = "macos")`, otherwise macOS host builds for Android try
    // to compile the Objective-C video shim.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" {
        cc::Build::new()
            .file("native/macos_video.m")
            .flag("-fobjc-arc")
            .flag("-Wno-deprecated-declarations")
            .compile("vesper_macos_video");
        for framework in ["Cocoa", "QuartzCore", "OpenGL", "WebKit"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
        println!("cargo:rerun-if-changed=native/macos_video.m");
    }
    tauri_build::build()
}
