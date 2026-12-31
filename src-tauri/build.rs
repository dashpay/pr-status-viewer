fn main() {
    // iPhone: the T3 Code sign-in sheet (`src/sign_in_sheet.rs`) is Swift,
    // built from `ios/sign-in-sheet` and linked into the library.
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        println!("cargo:rerun-if-changed=ios/sign-in-sheet");
        link_sign_in_sheet();
    }
    tauri_build::build()
}

#[cfg(target_os = "macos")]
fn link_sign_in_sheet() {
    // Xcode sets SDKROOT to the phone's SDK, but `swift build` reads the
    // package's manifest with the Mac's; swift-rs names the phone's itself.
    let sdk_root = std::env::var_os("SDKROOT");
    // SAFETY: a build script has one thread.
    unsafe { std::env::remove_var("SDKROOT") };
    // The oldest iOS the app runs on, as in `gen/apple/project.yml`.
    swift_rs::SwiftLinker::new("11.0")
        .with_ios("15.0")
        .with_package("sign-in-sheet", "ios/sign-in-sheet")
        .link();
    if let Some(root) = sdk_root {
        // SAFETY: as above.
        unsafe { std::env::set_var("SDKROOT", root) };
    }
}
