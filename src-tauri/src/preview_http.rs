use crate::preview::{media_type, registered_file};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    sync::OnceLock,
};
use tiny_http::{Header, Method, Request, Response, Server};

static BASE: OnceLock<String> = OnceLock::new();

pub fn start() -> Result<(), Box<dyn std::error::Error>> {
    let server = Server::http("127.0.0.1:0").map_err(io::Error::other)?;
    let mut token = [0; 24];
    getrandom::fill(&mut token).map_err(|error| io::Error::other(error.to_string()))?;
    let token: String = token.iter().map(|byte| format!("{byte:02x}")).collect();
    let _ = BASE.set(format!("http://{}/{token}", server.server_addr()));
    let prefix = format!("/{token}/");
    std::thread::Builder::new().name("preview-http".into()).spawn(move || {
        for request in server.incoming_requests() {
            let id = request.url().strip_prefix(&prefix).and_then(|value| value.parse::<u64>().ok());
            std::thread::spawn(move || { let _ = respond(request, id); });
        }
    })?;
    Ok(())
}

pub fn url(id: u64) -> String {
    format!("{}/{id}", BASE.get().expect("preview HTTP server is running"))
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid HTTP header")
}

fn read_range(value: &str, length: u64) -> Option<(u64, u64)> {
    let (first, last) = value.strip_prefix("bytes=")?.split_once('-')?;
    let max = length.checked_sub(1)?;
    if first.is_empty() {
        let count = last.parse::<u64>().ok()?.min(length);
        return (count > 0).then_some((length - count, max));
    }
    let start = first.parse::<u64>().ok()?;
    let end = if last.is_empty() { max } else { last.parse::<u64>().ok()?.min(max) };
    (start <= end).then_some((start, end))
}

fn respond(request: Request, id: Option<u64>) -> io::Result<()> {
    if !matches!(request.method(), Method::Get | Method::Head) {
        return request.respond(Response::empty(405));
    }
    let Some(path) = id.and_then(registered_file) else {
        return request.respond(Response::empty(404));
    };
    let Ok(mut file) = File::open(&path) else {
        return request.respond(Response::empty(404));
    };
    let length = file.metadata()?.len();
    let range = request.headers().iter().find(|field| field.field.equiv("Range"));
    let (start, count, status) = match range {
        None => (0, length, 200),
        Some(field) => match read_range(field.value.as_str(), length) {
            Some((start, end)) => (start, end - start + 1, 206),
            None => return request.respond(Response::empty(416)
                .with_header(header("Content-Range", &format!("bytes */{length}")))),
        },
    };
    file.seek(SeekFrom::Start(start))?;
    let mut headers = vec![
        header("Content-Type", media_type(&path)),
        header("Accept-Ranges", "bytes"),
        header("Access-Control-Allow-Origin", "*"),
        header("Cache-Control", "no-store"),
    ];
    if status == 206 {
        headers.push(header("Content-Range", &format!("bytes {start}-{}/{length}", start + count - 1)));
    }
    request.respond(Response::new(status.into(), headers, file.take(count), Some(count as usize), None)
        .with_chunked_threshold(usize::MAX))
}
