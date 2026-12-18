use crate::media::data_dir;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::PathBuf,
    process::Command,
    sync::{Mutex, OnceLock},
    time::Duration,
};
use tauri::{AppHandle, Emitter};
#[cfg(not(target_os = "linux"))]
use std::path::Path;

const APP_VERSION: &str = env!("FFCONVERTER_APP_VERSION");
#[cfg(not(target_os = "linux"))]
const DEFAULT_MANIFEST_URL: &str = "https://github.com/TheWhitely/FFConverter/releases/latest/download/latest.json";
#[cfg(target_os = "linux")]
const DEFAULT_MANIFEST_URL: &str = "https://github.com/TheWhitely/FFConverter/releases/latest/download/latest-linux-x86_64.json";

#[derive(Clone, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub notes: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub notes: String,
    pub available: bool,
    pub downloading: bool,
    pub downloaded: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct UpdateProgress {
    percent: u8,
    downloaded: u64,
    total: u64,
}

#[cfg(target_os = "linux")]
type StagedUpdate = tempfile::TempPath;
#[cfg(not(target_os = "linux"))]
type StagedUpdate = PathBuf;

#[derive(Default)]
struct Session {
    manifest: Option<UpdateManifest>,
    staged: Option<StagedUpdate>,
    downloading: bool,
}

static SESSION: OnceLock<Mutex<Session>> = OnceLock::new();

fn session() -> &'static Mutex<Session> {
    SESSION.get_or_init(|| Mutex::new(Session::default()))
}

fn client(download: bool) -> Result<reqwest::blocking::Client, String> {
    let mut builder = reqwest::blocking::Client::builder()
        .user_agent(format!("FFConverter/{APP_VERSION}"))
        .connect_timeout(Duration::from_secs(15));
    if !download {
        builder = builder.timeout(Duration::from_secs(20));
    }
    builder.build().map_err(|e| format!("Не удалось создать HTTP-клиент: {e}"))
}

fn manifest_url() -> String {
    std::env::var("FFCONVERTER_UPDATE_MANIFEST").unwrap_or_else(|_| DEFAULT_MANIFEST_URL.into())
}

fn validate_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://") {
        return Ok(());
    }
    if std::env::var_os("FFCONVERTER_UPDATE_MANIFEST").is_some()
        && (url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost"))
    {
        return Ok(());
    }
    Err("Для обновления разрешены только HTTPS-ссылки.".into())
}

fn version_parts(value: &str) -> Result<Vec<u64>, String> {
    value.trim_start_matches('v').split('.').map(|part| {
        part.parse::<u64>().map_err(|e| format!("Некорректная версия {value}: {e}"))
    }).collect()
}

fn version_is_newer(latest: &str, current: &str) -> Result<bool, String> {
    let mut latest = version_parts(latest)?;
    let mut current = version_parts(current)?;
    let length = latest.len().max(current.len());
    latest.resize(length, 0);
    current.resize(length, 0);
    Ok(latest > current)
}

fn info(session: &Session) -> Result<UpdateInfo, String> {
    let latest_version = session.manifest.as_ref().map(|m| m.version.clone()).unwrap_or_else(|| APP_VERSION.into());
    Ok(UpdateInfo {
        current_version: APP_VERSION.into(),
        latest_version: latest_version.clone(),
        notes: session.manifest.as_ref().and_then(|m| m.notes.clone()).unwrap_or_default(),
        available: version_is_newer(&latest_version, APP_VERSION)?,
        downloading: session.downloading,
        downloaded: session.staged.is_some(),
    })
}

pub fn check() -> Result<UpdateInfo, String> {
    #[cfg(target_os = "linux")]
    if appimage_path().is_err() {
        return info(&session().lock().unwrap());
    }
    let url = manifest_url();
    validate_url(&url)?;
    let response = client(false)?.get(url).send()
        .map_err(|e| format!("Не удалось проверить обновления: {e}"))?;
    #[cfg(target_os = "linux")]
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return info(&session().lock().unwrap());
    }
    let manifest = response.error_for_status().map_err(|e| format!("Сервер обновлений вернул ошибку: {e}"))?
        .json::<UpdateManifest>().map_err(|e| format!("Некорректный манифест обновления: {e}"))?;
    validate_url(&manifest.url)?;
    if manifest.sha256.len() != 64 || !manifest.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("В манифесте указана некорректная контрольная сумма.".into());
    }
    let mut session = session().lock().unwrap();
    if session.downloading {
        return info(&session);
    }
    if session.manifest.as_ref().map(|old| (&old.version, &old.sha256)) != Some((&manifest.version, &manifest.sha256)) {
        session.staged = None;
    }
    session.manifest = Some(manifest);
    info(&session)
}

fn emit_progress(app: &AppHandle, downloaded: u64, total: u64) {
    let percent = if total > 0 { ((downloaded.saturating_mul(100) / total).min(100)) as u8 } else { 0 };
    let _ = app.emit("update-progress", UpdateProgress { percent, downloaded, total });
}

#[cfg(not(target_os = "linux"))]
fn extract(archive_path: &Path, staging: &Path) -> Result<PathBuf, String> {
    let file = File::open(archive_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Не удалось прочитать ZIP: {e}"))?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
        let relative = entry.enclosed_name().ok_or("ZIP содержит небезопасный путь.")?.to_path_buf();
        let output = staging.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&output).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut file = File::create(&output).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
    }
    let package = staging.join("FFConverter");
    for required in ["FFConverter.exe", "updater.exe", "runtime/ffmpeg.exe", "runtime/ffprobe.exe", "runtime/compat/ffmpeg.exe"] {
        if !package.join(required).is_file() {
            return Err(format!("В пакете обновления отсутствует {required}."));
        }
    }
    Ok(package)
}

pub fn download(app: AppHandle) -> Result<UpdateInfo, String> {
    let manifest = {
        let mut session = session().lock().unwrap();
        if session.downloading {
            return info(&session);
        }
        let manifest = session.manifest.clone().ok_or("Сначала проверьте наличие обновлений.")?;
        if !version_is_newer(&manifest.version, APP_VERSION)? {
            return info(&session);
        }
        if session.staged.is_some() {
            return info(&session);
        }
        session.downloading = true;
        manifest
    };
    let result = download_package(&app, &manifest);
    let mut session = session().lock().unwrap();
    session.downloading = false;
    match result {
        Ok(package) => {
            session.staged = Some(package);
            info(&session)
        }
        Err(error) => Err(error),
    }
}

fn download_package(app: &AppHandle, manifest: &UpdateManifest) -> Result<StagedUpdate, String> {
    let directory = data_dir().join("update");
    #[cfg(not(target_os = "linux"))]
    if directory.exists() {
        std::fs::remove_dir_all(&directory).map_err(|e| format!("Не удалось очистить старое обновление: {e}"))?;
    }
    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let response = client(true)?.get(&manifest.url).send()
        .map_err(|e| format!("Не удалось скачать обновление: {e}"))?
        .error_for_status().map_err(|e| format!("Не удалось скачать обновление: {e}"))?;
    let total = response.content_length().unwrap_or(0);
    let mut response = response;
    #[cfg(target_os = "linux")]
    let (mut file, archive_path) = tempfile::NamedTempFile::new_in(&directory).map_err(|e| e.to_string())?.into_parts();
    #[cfg(not(target_os = "linux"))]
    let archive_path = directory.join("download.zip");
    #[cfg(not(target_os = "linux"))]
    let mut file = File::create(&archive_path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 128 * 1024];
    let mut downloaded = 0;
    let mut last_percent = 255;
    loop {
        let count = response.read(&mut buffer).map_err(|e| format!("Ошибка скачивания: {e}"))?;
        if count == 0 { break; }
        file.write_all(&buffer[..count]).map_err(|e| e.to_string())?;
        hasher.update(&buffer[..count]);
        downloaded += count as u64;
        let percent = if total > 0 { (downloaded * 100 / total) as u8 } else { 0 };
        if percent != last_percent {
            emit_progress(app, downloaded, total);
            last_percent = percent;
        }
    }
    let actual = format!("{:x}", hasher.finalize());
    if actual != manifest.sha256.to_lowercase() {
        return Err("Контрольная сумма обновления не совпадает. Загрузка отменена.".into());
    }
    emit_progress(app, downloaded, total.max(downloaded));
    #[cfg(target_os = "linux")]
    {
        use std::io::{Seek, SeekFrom};
        drop(file);
        let mut file = File::open(&archive_path).map_err(|e| e.to_string())?;
        let mut signature = [0; 11];
        file.read_exact(&mut signature).map_err(|e| e.to_string())?;
        file.seek(SeekFrom::Start(18)).map_err(|e| e.to_string())?;
        let mut machine = [0; 2];
        file.read_exact(&mut machine).map_err(|e| e.to_string())?;
        if signature[..6] != *b"\x7fELF\x02\x01" || signature[8..] != *b"AI\x02" || machine != [62, 0] {
            return Err("Обновление не содержит AppImage для Linux x86_64.".into());
        }
        Ok(archive_path)
    }
    #[cfg(not(target_os = "linux"))]
    { extract(&archive_path, &directory.join("staging")) }
}

#[cfg(target_os = "linux")]
fn appimage_path() -> Result<PathBuf, String> {
    let path = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|path| path.is_absolute())
        .ok_or("Автообновление доступно при запуске AppImage.")?;
    path.canonicalize().map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
pub fn install() -> Result<(), String> {
    use std::{fs, os::unix::fs::PermissionsExt};

    let mut session = session().lock().unwrap();
    let staged = session.staged.as_ref().ok_or("Обновление ещё не скачано.")?;
    let image = appimage_path()?;
    let parent = image.parent().ok_or("Не удалось определить папку AppImage.")?;
    let work = tempfile::tempdir_in(parent).map_err(|e| format!("Не удалось записать обновление рядом с AppImage: {e}"))?;
    let next = work.path().join("next.AppImage");
    let backup = work.path().join("previous.AppImage");
    fs::copy(staged, &next).map_err(|e| e.to_string())?;
    let permissions = fs::metadata(&image).map_err(|e| e.to_string())?.permissions();
    fs::set_permissions(&next, fs::Permissions::from_mode(permissions.mode() & 0o777)).map_err(|e| e.to_string())?;
    File::open(&next).and_then(|file| file.sync_all()).map_err(|e| e.to_string())?;
    fs::hard_link(&image, &backup).map_err(|e| e.to_string())?;
    fs::rename(&next, &image).map_err(|e| e.to_string())?;

    let mut restart = Command::new(&image);
    for (name, value) in std::env::vars_os() {
        if let (Some(name), Some(value)) = (name.to_str(), value.to_str()) {
            if let Some(original) = name.strip_prefix("APPIMAGE_PRESERVED_") {
                if value.is_empty() { restart.env_remove(original); } else { restart.env(original, value); }
                restart.env_remove(name);
            }
        }
    }
    restart.env_remove("APPDIR").env_remove("APPIMAGE").env_remove("OWD").env_remove("ARGV0");
    if let Err(error) = restart.spawn() {
        if let Err(rollback) = fs::rename(&backup, &image) {
            let saved = work.keep().join("previous.AppImage");
            return Err(format!("Не удалось перезапустить FFConverter ({error}) и восстановить AppImage ({rollback}). Резервная копия: {}", saved.display()));
        }
        return Err(format!("Не удалось перезапустить FFConverter: {error}"));
    }
    session.staged = None;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn install() -> Result<(), String> {
    let package = session().lock().unwrap().staged.clone().ok_or("Обновление ещё не скачано.")?;
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let root = executable.parent().ok_or("Не удалось определить папку приложения.")?;
    let updater = root.join("updater.exe");
    if !updater.is_file() {
        return Err("В текущей сборке отсутствует updater.exe.".into());
    }
    let runner = data_dir().join("update").join("updater-run.exe");
    std::fs::copy(updater, &runner).map_err(|e| format!("Не удалось подготовить установщик: {e}"))?;
    Command::new(runner)
        .arg(std::process::id().to_string())
        .arg(root)
        .arg(package)
        .arg(executable)
        .spawn().map_err(|e| format!("Не удалось запустить установщик: {e}"))?;
    Ok(())
}

pub fn take_error() -> Option<String> {
    let path = data_dir().join("update").join("error.txt");
    let error = std::fs::read_to_string(&path).ok();
    if error.is_some() {
        let _ = std::fs::remove_file(path);
    }
    error
}
