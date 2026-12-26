use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::Command,
    thread,
    time::Duration,
};

pub(super) fn serve(directory: &Path, size: &str) -> Result<Video> {
    let video = directory.join(format!("{size}.mp4"));
    if !video.metadata().is_ok_and(|info| info.len() > 0) {
        let temp = tempfile::tempdir_in(directory)?;
        let clip = temp.path().join("clip.mp4");
        let output = temp.path().join("video.mp4");
        let ffmpeg = || {
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-nostdin", "-loglevel", "error"]);
            cmd
        };
        ensure!(
            ffmpeg()
                .args([
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("testsrc2=size={size}:rate=30"),
                    "-t",
                    "2",
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-threads",
                    "4",
                    "-g",
                    "60"
                ])
                .arg(&clip)
                .status()
                .context("请安装 ffmpeg")?
                .success(),
            "无法编码 {size} 测试片段"
        );
        ensure!(
            ffmpeg()
                .args(["-stream_loop", "14", "-i"])
                .arg(clip)
                .args([
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=r=48000:cl=stereo",
                    "-t",
                    "30",
                    "-c:v",
                    "copy",
                    "-c:a",
                    "aac",
                    "-movflags",
                    "+faststart"
                ])
                .arg(&output)
                .status()?
                .success(),
            "无法生成 {size} 测试视频"
        );
        std::fs::rename(output, &video)?;
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let (stop, done) = std::sync::mpsc::channel();
    let worker = thread::spawn(move || {
        for incoming in listener.incoming() {
            if done.try_recv().is_ok() {
                break;
            }
            let Ok(stream) = incoming else { break };
            let _ = transfer(stream, &video);
        }
    });
    Ok(Video {
        url: format!("http://127.0.0.1:{port}/video.mp4"),
        port,
        stop,
        worker: Some(worker),
    })
}

pub(super) struct Video {
    pub(super) url: String,
    pub(super) port: u16,
    stop: std::sync::mpsc::Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        let _ =
            TcpStream::connect_timeout(&([127, 0, 0, 1], self.port).into(), Duration::from_millis(200));
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn transfer(mut stream: TcpStream, path: &Path) -> io::Result<()> {
    let timeout = Some(Duration::from_secs(3));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    let mut request = BufReader::new((&stream).take(16384)).lines();
    let head = match request.next().transpose()?.as_deref() {
        Some("GET /video.mp4 HTTP/1.1" | "GET /video.mp4 HTTP/1.0") => false,
        Some("HEAD /video.mp4 HTTP/1.1" | "HEAD /video.mp4 HTTP/1.0") => true,
        _ => {
            return write!(
                stream,
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
        }
    };
    let mut range = None;
    for line in request {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_ascii_lowercase());
        }
    }
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let count = if let Some(range) = range {
        let Some((offset, end)) = byte_range(&range, len) else {
            return write!(
                stream,
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
        };
        file.seek(SeekFrom::Start(offset))?;
        write!(
            stream,
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {offset}-{end}/{len}\r\n"
        )?;
        end - offset + 1
    } else {
        write!(stream, "HTTP/1.1 200 OK\r\n")?;
        len
    };
    write!(
        stream,
        "Content-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Length: {count}\r\nConnection: close\r\n\r\n"
    )?;
    if !head {
        io::copy(&mut file.take(count), &mut stream)?;
    }
    Ok(())
}

fn byte_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let last = len.checked_sub(1)?;
    let (lo, hi) = value.strip_prefix("bytes=")?.split_once('-')?;
    if lo.is_empty() {
        let count = hi.parse::<u64>().ok()?;
        return (count > 0).then_some((len.saturating_sub(count), last));
    }
    let lo = lo.parse::<u64>().ok()?;
    let hi = if hi.is_empty() {
        last
    } else {
        hi.parse::<u64>().ok()?.min(last)
    };
    (lo <= hi).then_some((lo, hi))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_only_the_fixture_and_joins_the_worker() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("test.mp4"), b"0123456789")?;
        let video = serve(dir.path(), "test")?;
        let addr = ("127.0.0.1", video.port);
        let request = |line: &str| -> Result<String> {
            let mut stream = TcpStream::connect(addr)?;
            write!(stream, "{line}\r\n\r\n")?;
            let mut text = String::new();
            stream.read_to_string(&mut text)?;
            Ok(text)
        };
        assert!(request("GET /video.mp4 HTTP/1.1")?.ends_with("0123456789"));
        let head = request("HEAD /video.mp4 HTTP/1.1")?;
        assert!(head.contains("Content-Length: 10") && head.ends_with("\r\n\r\n"));
        let partial = request("GET /video.mp4 HTTP/1.1\r\nRange: bytes=4-7")?;
        assert!(partial.contains("Content-Range: bytes 4-7/10") && partial.ends_with("4567"));
        assert!(request("GET /video.mp4 HTTP/1.1\r\nRange: bytes=10-")?.contains("416"));
        assert!(request("GET /other HTTP/1.1")?.contains("404"));
        let stop = video.stop.clone();
        drop(video);
        assert!(stop.send(()).is_err());
        Ok(())
    }
}
