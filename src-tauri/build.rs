fn main() {
    let manifest = std::fs::read_to_string("Cargo.toml").expect("read Cargo.toml");
    let version = manifest.split("appVersion = \"").nth(1).and_then(|value| value.split('\"').next()).expect("appVersion");
    println!("cargo:rustc-env=FFCONVERTER_APP_VERSION={version}");
    let mut attributes = tauri_build::Attributes::new();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=icons/icon.ico");
        attributes = attributes.windows_attributes(
            tauri_build::WindowsAttributes::new().window_icon_path("icons/icon.ico"),
        );
    }
    tauri_build::try_build(attributes).expect("failed to build FFConverter resources");
}
