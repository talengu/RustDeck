fn main() {
    println!("cargo:rerun-if-changed=macos/menubar.m");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .compiler("/usr/bin/clang")
            .file("macos/menubar.m")
            .flag("-fobjc-arc")
            .compile("rustdeck_menubar");
        println!("cargo:rustc-link-lib=framework=Cocoa");
    }
}
