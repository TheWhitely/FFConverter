use crate::media::{cache_dir, ffmpeg, probe};
use serde::Serialize;
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{atomic::{AtomicU64, Ordering}, Mutex, OnceLock},
};

#[cfg(not(target_os = "linux"))]
use std::{fs::File, io::{Read, Seek, SeekFrom}};

static FILES: OnceLock<Mutex<HashMap<u64, PathBuf>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn files() -> &'static Mutex<HashMap<u64, PathBuf>> {
    FILES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn register(path: PathBuf) -> String {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    files().lock().unwrap().insert(id, path);
    #[cfg(target_os = "linux")]
    { crate::preview_http::url(id) }
    #[cfg(windows)]
    { format!("http://media.localhost/{id}") }
    #[cfg(not(any(windows, target_os = "linux")))]
    { format!("media://localhost/{id}") }
}

pub fn registered_file(id: u64) -> Option<PathBuf> {
    files().lock().ok()?.get(&id).cloned()
}

fn cache_name(path: &str, suffix: &str) -> PathBuf {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    if let Ok(metadata) = std::fs::metadata(path) {
        if let Ok(modified) = metadata.modified() {
            modified.hash(&mut hasher);
        }
    }
    cache_dir().join(format!("{:x}-{suffix}", hasher.finish()))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewResult {
    pub url: String,
    pub proxied: bool,
}

pub fn prepare(path: &str, force_proxy: bool) -> Result<PreviewResult, String> {
    let info = probe(path)?;
    let extension = Path::new(path).extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let direct_container = matches!(extension.as_str(), "mp4" | "m4v" | "mov" | "webm");
    let direct_codec = matches!(info.codec.as_str(), "h264" | "hevc" | "vp8" | "vp9" | "av1");
    if direct_container && direct_codec && !force_proxy {
        return Ok(PreviewResult { url: register(PathBuf::from(path)), proxied: false });
    }
    let suffix = if cfg!(target_os = "linux") { "preview.webm" } else { "preview.mp4" };
    let output = cache_name(path, suffix);
    if !output.exists() {
        #[cfg(target_os = "linux")]
        let work = tempfile::tempdir_in(cache_dir()).map_err(|e| e.to_string())?;
        #[cfg(target_os = "linux")]
        let partial = work.path().join(suffix);
        #[cfg(not(target_os = "linux"))]
        let partial = output.with_extension("partial.mp4");
        let mut command = ffmpeg();
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-threads", "2", "-i"]).arg(path)
            .args(["-map", "0:v:0", "-vf", "scale='min(1024,iw)':-2", "-filter_threads", "1"]);
        if cfg!(target_os = "linux") {
            command.args(["-an", "-c:v", "libvpx", "-deadline", "realtime", "-cpu-used", "6",
                "-crf", "12", "-b:v", "2M", "-g", "48", "-threads", "4", "-pix_fmt", "yuv420p"]);
        } else {
            command.args(["-map", "0:a:0?", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "28",
                "-threads", "2", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "96k", "-movflags", "+faststart"]);
        }
        let result = command.arg(&partial).output().map_err(|e| format!("Не удалось подготовить превью: {e}"))?;
        if !result.status.success() {
            let _ = std::fs::remove_file(&partial);
            return Err(format!("Не удалось подготовить превью: {}", String::from_utf8_lossy(&result.stderr).trim()));
        }
        std::fs::rename(&partial, &output).map_err(|e| e.to_string())?;
    }
    Ok(PreviewResult { url: register(output), proxied: true })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioPreview {
    pub index: usize,
    pub url: String,
}

pub fn audio_previews(path: &str) -> Result<Vec<AudioPreview>, String> {
    let info = probe(path)?;
    let audio_extension = if cfg!(target_os = "linux") { "ogg" } else { "m4a" };
    let track_path = |index| cache_name(path, &format!("audio-{index}.{audio_extension}"));
    let pending = info.audio.iter().filter(|track| {
        !track_path(track.index).exists()
    }).collect::<Vec<_>>();
    if !pending.is_empty() {
        #[cfg(target_os = "linux")]
        let work = tempfile::tempdir_in(cache_dir()).map_err(|e| e.to_string())?;
        let partial_path = |index| {
            let path = track_path(index);
            #[cfg(target_os = "linux")]
            { work.path().join(path.file_name().unwrap()) }
            #[cfg(not(target_os = "linux"))]
            { path.with_extension("partial.m4a") }
        };
        let mut command = ffmpeg();
        command.args(["-hide_banner", "-loglevel", "error", "-y", "-threads", "2", "-i"]).arg(path);
        for track in &pending {
            let partial = partial_path(track.index);
            command.args(["-map", &format!("0:{}", track.index), "-vn"]);
            if cfg!(target_os = "linux") {
                command.args(["-c:a", "libopus", "-ac", "2", "-b:a", "96k"]);
            } else if track.codec == "AAC" {
                command.args(["-c:a", "copy"]);
            } else {
                command.args(["-c:a", "aac", "-b:a", "96k", "-threads", "1"]);
            }
            if !cfg!(target_os = "linux") {
                command.args(["-movflags", "+faststart"]);
            }
            command.arg(partial);
        }
        let result = command.output().map_err(|e| format!("Не удалось подготовить звук: {e}"))?;
        if !result.status.success() {
            for track in &pending {
                let partial = partial_path(track.index);
                let _ = std::fs::remove_file(partial);
            }
            return Err(format!("Не удалось подготовить звук: {}", String::from_utf8_lossy(&result.stderr).trim()));
        }
        for track in &pending {
            let output = track_path(track.index);
            std::fs::rename(partial_path(track.index), output).map_err(|e| e.to_string())?;
        }
    }
    Ok(info.audio.into_iter().map(|track| AudioPreview {
        index: track.index,
        url: register(track_path(track.index)),
    }).collect())
}

#[cfg(target_os = "linux")]
pub fn audio_chunk(path: &str, chunk: u32, rate: f64) -> Result<Vec<AudioPreview>, String> {
    const CHUNK_SECONDS: f64 = 8.0;
    if !(0.0625..=16.0).contains(&rate) {
        return Err("Некорректная скорость предпросмотра.".into());
    }
    let info = probe(path)?;
    // Bound the decoded block to eight seconds of playback, including slow motion.
    let chunk_seconds = CHUNK_SECONDS * rate.min(1.0);
    let start = f64::from(chunk) * chunk_seconds;
    let duration = (info.duration - start).min(chunk_seconds);
    if duration <= 0.0 || info.audio.is_empty() {
        return Ok(Vec::new());
    }

    let directory = cache_name(path, &format!("pcm-preview-v2-{chunk}-{rate:.4}"));
    let track_name = |index| format!("track-{index}.flac");
    if !directory.is_dir() {
        let work = tempfile::tempdir_in(cache_dir()).map_err(|e| e.to_string())?;
        let mut filters = "aresample=48000:async=1:first_pts=0,apad".to_string();
        let mut tempo = rate;
        while tempo < 0.5 {
            filters.push_str(",atempo=0.5");
            tempo *= 2.0;
        }
        while tempo > 2.0 {
            filters.push_str(",atempo=2");
            tempo /= 2.0;
        }
        if tempo != 1.0 {
            filters.push_str(&format!(",atempo={tempo:.6},apad"));
        }
        let mut command = ffmpeg();
        command.args(["-hide_banner", "-loglevel", "error", "-ss", &format!("{start:.6}"), "-i"]).arg(path);
        for track in &info.audio {
            command.args(["-map", &format!("0:{}", track.index), "-vn", "-af", &filters,
                "-ac", "2", "-c:a", "flac", "-sample_fmt", "s16", "-t", &format!("{:.6}", duration / rate)])
                .arg(work.path().join(track_name(track.index)));
        }
        let output = command.output().map_err(|e| format!("Не удалось подготовить звук: {e}"))?;
        if !output.status.success() {
            return Err(format!("Не удалось подготовить звук: {}", String::from_utf8_lossy(&output.stderr).trim()));
        }
        if let Err(error) = std::fs::rename(work.path(), &directory) {
            if !directory.is_dir() {
                return Err(error.to_string());
            }
        }
    }

    Ok(info.audio.iter().map(|track| AudioPreview {
        index: track.index,
        url: register(directory.join(track_name(track.index))),
    }).collect())
}

pub fn thumbnails(path: &str) -> Result<Vec<String>, String> {
    let info = probe(path)?;
    if info.duration <= 0.0 {
        return Err("Не удалось определить длительность видео.".into());
    }
    let mut urls = Vec::with_capacity(12);
    for first in (0..12).step_by(4) {
        let results = std::thread::scope(|scope| {
            let handles = (first..(first + 4).min(12)).map(|index| {
                scope.spawn(move || {
                    let output = cache_name(path, &format!("timeline-{index:02}.jpg"));
                    if !output.exists() {
                        let partial = output.with_extension("partial.jpg");
                        let timestamp = info.duration * index as f64 / 12.0;
                        let result = ffmpeg().args(["-hide_banner", "-loglevel", "error", "-y", "-ss", &format!("{timestamp:.3}"), "-threads", "1", "-i"]).arg(path)
                            .args(["-map", "0:v:0", "-frames:v", "1", "-vf", "scale=160:90:force_original_aspect_ratio=increase,crop=160:90", "-filter_threads", "1", "-q:v", "4"])
                            .arg(&partial).output().map_err(|e| e.to_string())?;
                        if !result.status.success() {
                            let _ = std::fs::remove_file(&partial);
                            return Err(String::from_utf8_lossy(&result.stderr).trim().into());
                        }
                        std::fs::rename(&partial, &output).map_err(|e| e.to_string())?;
                    }
                    Ok(output)
                })
            }).collect::<Vec<_>>();
            handles.into_iter().map(|handle| handle.join().map_err(|_| "Не удалось создать миниатюру.".to_string())?).collect::<Result<Vec<_>, String>>()
        });
        for output in results? {
            urls.push(register(output));
        }
    }
    Ok(urls)
}

#[cfg(not(target_os = "linux"))]
pub fn respond(request: tauri::http::Request<Vec<u8>>) -> tauri::http::Response<Vec<u8>> {
    let id = request.uri().path().trim_start_matches('/').parse::<u64>().unwrap_or(0);
    let path = registered_file(id);
    let Some(path) = path else {
        return tauri::http::Response::builder().status(404).body(Vec::new()).unwrap();
    };
    let Ok(mut file) = File::open(&path) else {
        return tauri::http::Response::builder().status(404).body(Vec::new()).unwrap();
    };
    let length = file.metadata().map(|m| m.len()).unwrap_or(0);
    let range = request.headers().get("range").and_then(|v| v.to_str().ok());
    let (start, mut end, partial) = if let Some(range) = range.and_then(|r| r.strip_prefix("bytes=")) {
        let mut parts = range.split('-');
        let first = parts.next().unwrap_or("0");
        let last = parts.next().unwrap_or("");
        if first.is_empty() {
            let suffix = last.parse::<u64>().unwrap_or(length).min(length);
            (length.saturating_sub(suffix), length.saturating_sub(1), true)
        } else {
            let start = first.parse::<u64>().unwrap_or(0);
            let end = last.parse::<u64>().ok().unwrap_or(length.saturating_sub(1)).min(length.saturating_sub(1));
            (start, end, true)
        }
    } else {
        (0, length.saturating_sub(1).min(4 * 1024 * 1024 - 1), true)
    };
    if start >= length || end < start {
        return tauri::http::Response::builder().status(416).header("Content-Range", format!("bytes */{length}")).body(Vec::new()).unwrap();
    }
    end = end.min(length - 1).min(start + 4 * 1024 * 1024 - 1);
    let body_length = end - start + 1;
    let mut body = vec![0; body_length as usize];
    if file.seek(SeekFrom::Start(start)).is_err() || file.read_exact(&mut body).is_err() {
        return tauri::http::Response::builder().status(500).body(Vec::new()).unwrap();
    }
    let mime = media_type(&path);
    let status = if partial { 206 } else { 200 };
    tauri::http::Response::builder().status(status)
        .header("Content-Type", mime)
        .header("Accept-Ranges", "bytes")
        .header("Content-Length", body_length.to_string())
        .header("Content-Range", format!("bytes {start}-{end}/{length}"))
        .header("Access-Control-Allow-Origin", "*")
        .body(body).unwrap()
}

pub fn media_type(path: &Path) -> &'static str {
    match path.extension().unwrap_or_default().to_string_lossy().to_lowercase().as_str() {
        "webm" => "video/webm",
        "mov" if cfg!(target_os = "linux") => "video/quicktime",
        "mov" | "mp4" | "m4v" => "video/mp4",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "jpg" | "jpeg" => "image/jpeg",
        _ => "application/octet-stream",
    }
}
