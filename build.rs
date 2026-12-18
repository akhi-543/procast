//! Embeds assets/logo/procast.ico as icon resource 1: the exe icon in Explorer, the window
//! class icon GPUI loads, and the tray icon.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/logo/procast.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        winresource::WindowsResource::new().set_icon("assets/logo/procast.ico").compile().expect("embed procast.ico");
    }
}
