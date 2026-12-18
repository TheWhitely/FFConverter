use crate::media::data_dir;
use serde_json::Value;
use std::path::Path;

pub fn initial_file() -> Option<String> {
    std::env::args_os().skip(1).find_map(|arg| {
        let path = Path::new(&arg);
        if path.is_file() { Some(path.to_string_lossy().into_owned()) } else { None }
    })
}

pub fn load_settings() -> Value {
    let path = data_dir().join("settings.json");
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}))
}

pub fn save_settings(settings: Value) -> Result<(), String> {
    let path = data_dir().join("settings.json");
    let contents = serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        let mut temporary = tempfile::NamedTempFile::new_in(data_dir()).map_err(|e| e.to_string())?;
        temporary.write_all(&contents).map_err(|e| e.to_string())?;
        temporary.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, contents).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        if path.exists() { std::fs::remove_file(&path).map_err(|e| e.to_string())?; }
        std::fs::rename(temporary, path).map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
pub fn system_accent() -> Option<String> {
    use windows::UI::ViewManagement::{UIColorType, UISettings};
    use windows::Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    };

    let uninitialize = match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
        Ok(()) => true,
        Err(error) if error.code() == RPC_E_CHANGED_MODE => false,
        Err(_) => return None,
    };
    let color = UISettings::new().ok()
        .and_then(|settings| settings.GetColorValue(UIColorType::Accent).ok());
    if uninitialize {
        unsafe { RoUninitialize() };
    }
    color.map(|color| format!("#{:02x}{:02x}{:02x}", color.R, color.G, color.B))
}

#[cfg(target_os = "linux")]
pub fn system_accent() -> Option<String> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let ryoku_session = desktop.split(':').any(|name| {
        matches!(name.to_ascii_lowercase().as_str(), "ryoku" | "hyprland" | "niri")
    });
    let palette = || {
        let path = crate::media::xdg_dir("XDG_CACHE_HOME", ".cache").join("ryoku/colors.json");
        let text = std::fs::read_to_string(path).ok()?;
        let colors: Value = serde_json::from_str(&text).ok()?;
        let color = colors.get("primary")?.as_str()?;
        (color.len() == 7 && color.starts_with('#') && color[1..].bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| color.to_ascii_lowercase())
    };

    // Ryoku owns its live palette even when the compositor's portal has a different accent.
    if ryoku_session {
        if let Some(color) = palette() {
            return Some(color);
        }
    }
    portal_accent().or_else(|| if desktop.is_empty() { palette() } else { None })
}

#[cfg(target_os = "linux")]
fn portal_accent() -> Option<String> {
    use std::time::Duration;
    use zbus::{blocking::{connection::Builder, Proxy}, zvariant::{OwnedValue, Value as Variant}};

    let connection = Builder::session().ok()?
        .method_timeout(Duration::from_secs(2)).build().ok()?;
    let portal = Proxy::new(&connection, "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings").ok()?;
    let key = ("org.freedesktop.appearance", "accent-color");
    let value: OwnedValue = portal.call("ReadOne", &key)
        .or_else(|_| portal.call("Read", &key)).ok()?;
    let mut value = Variant::from(value);
    // The older Read method wraps the setting in an additional variant.
    while let Variant::Value(inner) = value {
        value = *inner;
    }
    let (r, g, b): (f64, f64, f64) = value.try_into().ok()?;
    if ![r, g, b].iter().all(|channel| (0.0..=1.0).contains(channel)) {
        return None;
    }
    Some(format!("#{:02x}{:02x}{:02x}",
        (r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8))
}

#[cfg(windows)]
pub fn reveal(path: &str) -> Result<(), String> {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt};
    if !Path::new(path).is_file() { return Err("Файл не найден.".into()); }
    #[link(name = "shell32")]
    extern "system" {
        fn SHParseDisplayName(name: *const u16, context: *const c_void, item: *mut *mut c_void, attributes: u32, out_attributes: *mut u32) -> i32;
        fn SHOpenFolderAndSelectItems(item: *const c_void, count: u32, items: *const c_void, flags: u32) -> i32;
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *const c_void, model: u32) -> i32;
        fn CoUninitialize();
        fn CoTaskMemFree(memory: *mut c_void);
    }
    let native_path = path.replace('/', "\\");
    let wide = std::ffi::OsStr::new(&native_path).encode_wide().chain(Some(0)).collect::<Vec<_>>();
    unsafe {
        let com = CoInitializeEx(std::ptr::null(), 2);
        let uninitialize = com >= 0;
        let mut item = std::ptr::null_mut();
        let parsed = SHParseDisplayName(wide.as_ptr(), std::ptr::null(), &mut item, 0, std::ptr::null_mut());
        if parsed < 0 {
            if uninitialize { CoUninitialize(); }
            return Err(format!("Windows не смогла открыть путь: 0x{:08x}", parsed as u32));
        }
        let opened = SHOpenFolderAndSelectItems(item, 0, std::ptr::null(), 0);
        CoTaskMemFree(item);
        if uninitialize { CoUninitialize(); }
        if opened < 0 {
            return Err(format!("Windows не смогла показать файл: 0x{:08x}", opened as u32));
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn reveal(path: &str) -> Result<(), String> {
    let path = Path::new(path).canonicalize().map_err(|e| e.to_string())?;
    if path.is_file() && tauri_plugin_opener::reveal_item_in_dir(&path).is_ok() {
        return Ok(());
    }
    let folder = if path.is_dir() { &path } else { path.parent().ok_or("Папка не найдена.")? };
    let status = std::process::Command::new("xdg-open").arg(folder).status().map_err(|e| e.to_string())?;
    status.success().then_some(()).ok_or_else(|| "Не удалось открыть папку.".into())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn reveal(_path: &str) -> Result<(), String> {
    Err("Показ файла поддерживается только в Windows.".into())
}

#[cfg(windows)]
pub fn set_context_menu(enabled: bool) -> Result<(), String> {
    use winreg::{enums::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER}, RegKey};
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let classes = RegKey::predef(HKEY_CLASSES_ROOT);
    let extensions = ["mp4", "mkv", "mov", "avi", "webm", "m4v", "wmv", "flv", "ts", "m2ts"];
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let base = "Software\\Classes\\*\\shell\\FFConverter";
    if enabled {
        let applies_to = extensions.iter().map(|extension| format!("System.FileExtension:=.{extension}"))
            .collect::<Vec<_>>().join(" OR ");
        let (key, _) = hkcu.create_subkey(base).map_err(|e| e.to_string())?;
        key.set_value("", &"Открыть в FFConverter").map_err(|e| e.to_string())?;
        key.set_value("Icon", &exe.to_string_lossy().into_owned()).map_err(|e| e.to_string())?;
        key.set_value("AppliesTo", &applies_to).map_err(|e| e.to_string())?;
        let (command, _) = key.create_subkey("command").map_err(|e| e.to_string())?;
        command.set_value("", &format!("\"{}\" \"%1\"", exe.to_string_lossy())).map_err(|e| e.to_string())?;
    } else {
        let _ = hkcu.delete_subkey_all(base);
    }
    for extension in extensions {
        let _ = hkcu.delete_subkey_all(format!("Software\\Classes\\.{extension}\\shell\\FFConverter"));
        if let Ok(key) = classes.open_subkey(format!(".{extension}")) {
            if let Ok(prog_id) = key.get_value::<String, _>("") {
                if !prog_id.is_empty() {
                    let _ = hkcu.delete_subkey_all(format!("Software\\Classes\\{prog_id}\\shell\\FFConverter"));
                }
            }
        }
    }
    let _ = hkcu.delete_subkey_all("Software\\Classes\\SystemFileAssociations\\video\\shell\\FFConverter");
    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(event_id: i32, flags: u32, item1: *const std::ffi::c_void, item2: *const std::ffi::c_void);
    }
    unsafe { SHChangeNotify(0x08000000, 0x1000, std::ptr::null(), std::ptr::null()); }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn set_context_menu(enabled: bool) -> Result<(), String> {
    use crate::media::xdg_dir;
    use std::{fs, io::Write, path::PathBuf};

    let data = xdg_dir("XDG_DATA_HOME", ".local/share");
    let applications = data.join("applications");
    let desktop = applications.join("local.ffconverter.AppImage.desktop");
    let icon_dir = data.join("icons/hicolor/256x256/apps");
    let icon = icon_dir.join("local.ffconverter.AppImage.png");
    if enabled {
        let executable = std::env::var_os("APPIMAGE").map(PathBuf::from)
            .map(Ok).unwrap_or_else(std::env::current_exe)
            .and_then(|path| path.canonicalize()).map_err(|e| e.to_string())?;
        let path = executable.to_str().ok_or("Путь к FFConverter содержит символы вне UTF-8.")?;
        if path.chars().any(char::is_control) {
            return Err("Путь к FFConverter содержит управляющие символы.".into());
        }
        let quoted: String = path.chars().flat_map(|ch| match ch {
            '%' => vec!['%', '%'],
            '"' | '$' | '`' | '\\' => vec!['\\', ch],
            _ => vec![ch],
        }).collect::<String>().replace('\\', "\\\\");
        fs::create_dir_all(&applications).map_err(|e| e.to_string())?;
        fs::create_dir_all(&icon_dir).map_err(|e| e.to_string())?;
        fs::write(&icon, include_bytes!("../icons/icon.png")).map_err(|e| e.to_string())?;

        let mut entry = tempfile::NamedTempFile::new_in(&applications).map_err(|e| e.to_string())?;
        write!(entry, "[Desktop Entry]\nType=Application\nName=FFConverter\nExec=\"{quoted}\" %f\nIcon=local.ffconverter.AppImage\nTerminal=false\nCategories=AudioVideo;Video;\nMimeType=video/mp4;video/x-matroska;video/quicktime;video/x-msvideo;video/webm;video/x-m4v;video/x-ms-wmv;video/x-flv;video/mp2t;video/mpeg;\n")
            .map_err(|e| e.to_string())?;
        entry.as_file().set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o644))
            .map_err(|e| e.to_string())?;
        entry.persist(&desktop).map_err(|e| e.to_string())?;
    } else {
        for path in [&desktop, &icon] {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
    }
    if applications.is_dir() {
        let _ = std::process::Command::new("update-desktop-database").arg(&applications).output();
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn set_context_menu(_enabled: bool) -> Result<(), String> {
    Err("Контекстное меню доступно только в Windows.".into())
}
