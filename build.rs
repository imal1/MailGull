fn main() {
    println!("cargo:rerun-if-changed=src/mac.m");
    // Ask the Apple linker for stable layout across independent source builds.
    println!("cargo:rustc-link-arg-bin=mailgull=-Wl,-reproducible");
    let sdk = std::process::Command::new("xcrun")
        .args(["--sdk", "macosx", "--show-sdk-path"])
        .output()
        .unwrap();
    let sdk = String::from_utf8(sdk.stdout).unwrap();
    let bridge = if std::env::var_os("CARGO_FEATURE_UI_TESTS").is_some() {
        println!("cargo:rerun-if-changed=tests/qa/isolated.m");
        println!("cargo:rerun-if-changed=tests/qa/trace.m");
        "tests/qa/isolated.m"
    } else {
        "src/mac.m"
    };
    cc::Build::new()
        .file(bridge)
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .include(format!("{}/usr/include/libxml2", sdk.trim()))
        .compile("mailgull_mac");
    for framework in [
        "AppKit",
        "Foundation",
        "WebKit",
        "Security",
        "CoreServices",
        "UserNotifications",
        "Quartz",
        "PDFKit",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    println!("cargo:rustc-link-lib=xml2");
}
