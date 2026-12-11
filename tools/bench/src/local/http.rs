use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const IDLE: &str = "/idle";
const PLAYER: &str = "/";
const VIDEO: &str = "/video.mp4";
const STYLE: &str = "<style>html,body{width:100%;height:100%;margin:0;overflow:hidden;background:#000}video{display:block;width:100%;height:100%;object-fit:contain}</style>";
const CLIENT_TIMEOUT: Duration = Duration::from_millis(750);
const WORKERS: usize = 3;

pub struct Server {
    address: SocketAddr,
    stopping: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
}

impl Server {
    pub fn bind(media: &Path) -> Result<Self> {
        ensure!(
            media.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
            "Chrome local playback requires an MP4 fixture"
        );
        let listener = Arc::new(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?);
        let mut server = Self {
            address: listener.local_addr()?,
            stopping: Arc::new(AtomicBool::new(false)),
            workers: Vec::new(),
        };
        for _ in 0..WORKERS {
            let listener = listener.clone();
            let stopping = server.stopping.clone();
            let media = PathBuf::from(media);
            server
                .workers
                .push(thread::Builder::new().name("bench-media-http".into()).spawn(move || {
                    while !stopping.load(Ordering::Relaxed) {
                        let Ok((mut client, _)) = listener.accept() else {
                            break;
                        };
                        if !stopping.load(Ordering::Relaxed) {
                            let _ = serve(&mut client, &media, &stopping);
                        }
                    }
                })?);
        }
        Ok(server)
    }

    pub fn idle_url(&self) -> String {
        format!("http://{}{IDLE}", self.address)
    }

    pub fn player_url(&self) -> String {
        format!("http://{}{PLAYER}", self.address)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Relaxed);
        for _ in &self.workers {
            let _ = TcpStream::connect_timeout(&self.address, CLIENT_TIMEOUT);
        }
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

fn serve(client: &mut TcpStream, path: &Path, stopping: &AtomicBool) -> Result<()> {
    client.set_read_timeout(Some(CLIENT_TIMEOUT))?;
    client.set_write_timeout(Some(CLIENT_TIMEOUT))?;
    let mut bytes = [0u8; 8192];
    let mut length = 0;
    let deadline = Instant::now() + CLIENT_TIMEOUT;
    loop {
        if length == bytes.len() || Instant::now() >= deadline || stopping.load(Ordering::Relaxed) {
            return Ok(());
        }
        let scan_from = length.saturating_sub(3);
        let read = client.read(&mut bytes[length..])?;
        if read == 0 {
            return Ok(());
        }
        length += read;
        if bytes[scan_from..length].windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let mut headers = [httparse::EMPTY_HEADER; 48];
    let mut request = httparse::Request::new(&mut headers);
    if !matches!(request.parse(&bytes[..length]), Ok(httparse::Status::Complete(_))) {
        return Ok(headers_only(client, "400 Bad Request", "")?);
    }
    let head = match request.method {
        Some("GET") => false,
        Some("HEAD") => true,
        _ => return Ok(headers_only(client, "405 Method Not Allowed", "Allow: GET, HEAD\r\n")?),
    };
    match request.path {
        Some(PLAYER | IDLE) => {
            let player = if request.path == Some(PLAYER) {
                format!("<video autoplay muted playsinline loop src=\"{VIDEO}\"></video>")
            } else {
                String::new()
            };
            let body = format!("<!doctype html><meta charset=utf-8><title>bench</title>{STYLE}{player}");
            response(client, "200 OK", "text/html; charset=utf-8", body.len() as u64, "")?;
            if !head {
                client.write_all(body.as_bytes())?;
            }
        }
        Some(VIDEO) => {
            let mut file = File::open(path).context("open local fixture")?;
            let size = file.metadata()?.len();
            let range = request.headers.iter().find(|h| h.name.eq_ignore_ascii_case("Range"));
            let partial = if head {
                None
            } else {
                match range.map(|h| byte_range(h.value, size)).transpose() {
                    Ok(range) => range.flatten(),
                    Err(()) => {
                        return Ok(headers_only(
                            client,
                            "416 Range Not Satisfiable",
                            &format!("Content-Range: bytes */{size}\r\n"),
                        )?);
                    }
                }
            };
            let (status, range, extra) = match partial {
                Some(range) => {
                    let extra = format!(
                        "Accept-Ranges: bytes\r\nContent-Range: bytes {}-{}/{size}\r\n",
                        range.start,
                        range.end - 1
                    );
                    ("206 Partial Content", range, extra)
                }
                None => ("200 OK", 0..size, "Accept-Ranges: bytes\r\n".into()),
            };
            response(client, status, "video/mp4", range.end - range.start, &extra)?;
            if !head {
                file.seek(SeekFrom::Start(range.start))?;
                let mut source = file.take(range.end - range.start);
                let mut chunk = [0u8; 64 * 1024];
                while !stopping.load(Ordering::Relaxed) {
                    let read = source.read(&mut chunk)?;
                    if read == 0 {
                        break;
                    }
                    client.write_all(&chunk[..read])?;
                }
            }
        }
        _ => headers_only(client, "404 Not Found", "")?,
    }
    Ok(())
}

fn byte_range(header: &[u8], size: u64) -> Result<Option<Range<u64>>, ()> {
    let header = std::str::from_utf8(header).map_err(|_| ())?.trim();
    let (unit, value) = header.split_once('=').ok_or(())?;
    if !unit.eq_ignore_ascii_case("bytes") || value.contains(',') {
        return Ok(None);
    }
    let (a, b) = value.split_once('-').ok_or(())?;
    let number = |s: &str| {
        if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
            return Err(());
        }
        s.parse::<u64>().map_err(|_| ())
    };
    let (start, end) = if a.is_empty() {
        (size.saturating_sub(number(b)?), size)
    } else {
        let start = number(a)?;
        let end = if b.is_empty() {
            size
        } else {
            number(b)?.saturating_add(1).min(size)
        };
        (start, end)
    };
    if start >= end {
        return Err(());
    }
    Ok(Some(start..end))
}

fn headers_only(client: &mut TcpStream, status: &str, extra: &str) -> io::Result<()> {
    response(client, status, "text/plain", 0, extra)
}

fn response(
    client: &mut TcpStream,
    status: &str,
    mime: &str,
    length: u64,
    extra: &str,
) -> io::Result<()> {
    write!(
        client,
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: {mime}\r\nContent-Length: {length}\r\n{extra}\r\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_html_and_single_byte_ranges_from_the_original_file() -> Result<()> {
        let mut fixture = tempfile::Builder::new().suffix(".mp4").tempfile()?;
        fixture.write_all(b"0123456789")?;
        let server = Server::bind(fixture.path())?;
        let request = |line: &str, range: &str| -> Result<String> {
            let mut client = TcpStream::connect(server.address)?;
            write!(client, "{line} HTTP/1.1\r\nHost: localhost\r\n{range}\r\n")?;
            let mut answer = String::new();
            client.read_to_string(&mut answer)?;
            Ok(answer)
        };
        let page = request("GET /", "")?;
        assert!(page.contains("text/html; charset=utf-8"));
        assert!(page.contains("<video autoplay muted playsinline loop"));
        assert!(!request("GET /idle", "")?.contains("<video"));
        assert!(request("GET /unrelated.mp4", "")?.contains("404 Not Found"));
        let full = request("GET /video.mp4", "")?;
        assert!(full.contains("Content-Type: video/mp4"));
        assert!(full.ends_with("\r\n\r\n0123456789"));
        let head = request("HEAD /video.mp4", "Range: bytes=0-1\r\n")?;
        assert!(head.contains("200 OK") && head.contains("Content-Length: 10"));
        assert!(head.ends_with("\r\n\r\n"));
        for (range, expected, body) in [
            ("2-4", "2-4/10", "234"),
            ("8-", "8-9/10", "89"),
            ("-2", "8-9/10", "89"),
            ("8-100", "8-9/10", "89"),
        ] {
            let partial = request("GET /video.mp4", &format!("Range: bytes={range}\r\n"))?;
            assert!(partial.contains("206 Partial Content"));
            assert!(partial.contains(&format!("Content-Range: bytes {expected}")));
            assert!(partial.ends_with(&format!("\r\n\r\n{body}")));
        }
        for invalid in ["10-", "5-2", "-0", "one-two"] {
            let response = request("GET /video.mp4", &format!("Range: bytes={invalid}\r\n"))?;
            assert!(response.contains("416 Range Not Satisfiable"));
            assert!(response.contains("Content-Range: bytes */10"));
        }
        Ok(())
    }
}
