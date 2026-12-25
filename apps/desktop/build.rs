use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    // Shown in Settings under About, so two builds of one version can be told apart. A package gives the time itself, so
    // that it is the same on Windows and on Linux.
    for input in ["src", "ui", "Cargo.toml", "../../crates", "../../Cargo.lock"] {
        println!("cargo:rerun-if-changed={input}");
    }
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let now = || SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
    let built = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|time| time.trim().parse::<u64>().ok()).unwrap_or_else(now);
    println!("cargo:rustc-env=SSID_BUILT={built}");
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows)).expect("the build script failed");
}
