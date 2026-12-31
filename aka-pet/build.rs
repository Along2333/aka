use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let staged_icon = out_dir.join("icon.ico");
    fs::copy("icons/icon.ico", &staged_icon).expect("copy icon.ico into OUT_DIR for windres");

    let windows = tauri_build::WindowsAttributes::new().window_icon_path(staged_icon);
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("failed to run tauri-build");
}
