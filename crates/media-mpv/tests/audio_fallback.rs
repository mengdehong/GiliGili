use std::{
    future::Future,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    pin::pin,
    sync::Arc,
    task::{Context, Poll, Waker},
    thread,
    time::Duration,
};

use media_core::{
    playback::{
        Backend, Buffer, HardwareDecode, Mode, Options, OutputOptions, Phase, Start, VideoSync,
    },
    source::{AudioCandidates, Media, MediaCandidate, Source},
};
use media_mpv::MpvBackend;

#[test]
fn recovers_external_audio_without_reloading_the_paused_video() {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    server.set_nonblocking(true).unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let backup = format!("{url}/backup.wav");
    let video = [
        b"YUV4MPEG2 W16 H16 F10:1 Ip A1:1 C420jpeg\n".as_slice(),
        &[b"FRAME\n".as_slice(), &[128; 384]].concat().repeat(60),
    ]
    .concat();
    let mut audio = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\0\0\0".to_vec();
    let sample_bytes = 8_000_u32 * 2 * 6;
    audio[4..8].copy_from_slice(&(36 + sample_bytes).to_le_bytes());
    audio[40..44].copy_from_slice(&sample_bytes.to_le_bytes());
    audio.resize(44 + sample_bytes as usize, 0);

    let backend = MpvBackend::default();
    let (player, mut updates) = backend
        .start(
            Source::Online(Media {
                candidates: vec![MediaCandidate {
                    url: format!("{url}/video.y4m"),
                    audio: Some(Arc::new(AudioCandidates {
                        primary: format!("{url}/primary.wav"),
                        backups: vec![format!("{url}/second.wav"), format!("{backup}?token=value")],
                    })),
                }],
                referer: url,
            }),
            String::new(),
            Options {
                start: Start {
                    position: Some(Duration::from_secs(2)),
                    paused: true,
                },
                mode: Mode::Video,
                video: Default::default(),
                output: OutputOptions {
                    hardware: HardwareDecode::Off,
                    super_resolution: Default::default(),
                    sync: VideoSync::Audio,
                    buffer: Buffer::VOD,
                    volume: Default::default(),
                },
                target: None,
                startup_trace: None,
            },
            "GiliGili test",
        )
        .unwrap();
    let mut video_opens = 0;
    let mut attempted_audio = Vec::new();
    let mut update = pin!(updates.next());
    let ready = loop {
        if let Ok((mut connection, _)) = server.accept() {
            let (path, offset) = request(&connection);
            match path.as_str() {
                "/video.y4m" => {
                    video_opens += usize::from(offset == 0);
                    respond(&mut connection, &video, offset);
                }
                "/backup.wav?token=value" => {
                    attempted_audio.push(path);
                    respond(&mut connection, &audio, offset);
                }
                _ => {
                    attempted_audio.push(path);
                    let _ = connection
                        .write_all(b"HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                }
            }
        }
        if let Poll::Ready(update) = update
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            break update.unwrap();
        }
        thread::sleep(Duration::from_millis(5));
    };
    drop(player);
    backend.wait_for_stopped_players();
    let status = ready.status.unwrap();
    if let Phase::Failed(error) = status.phase {
        panic!("playback failed: {error}");
    }
    assert!(status.phase == Phase::Paused);
    assert_eq!(status.confirmed_position, Some(Duration::from_secs(2)));
    assert!(ready.frame.is_some());
    let info = status.info.unwrap();
    assert!(info.audio.is_some());
    assert_eq!(info.audio_cdn.as_ref().unwrap().url, backup);
    assert_eq!(video_opens, 1);
    assert_eq!(
        attempted_audio,
        ["/primary.wav", "/second.wav", "/backup.wav?token=value"]
    );
}

fn request(connection: &TcpStream) -> (String, usize) {
    connection
        .set_read_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    let mut lines = BufReader::new(connection).lines().map(Result::unwrap);
    let first = lines.next().unwrap();
    let path = first.split_ascii_whitespace().nth(1).unwrap().to_owned();
    let offset = lines
        .take_while(|line| !line.is_empty())
        .find_map(|line| {
            line.strip_prefix("Range: bytes=")?
                .split_once('-')?
                .0
                .parse::<usize>()
                .ok()
        })
        .unwrap_or_default();
    (path, offset)
}

fn respond(connection: &mut TcpStream, bytes: &[u8], offset: usize) {
    let body = &bytes[offset..];
    let _ = write!(
        connection,
        "HTTP/1.0 206 Partial Content\r\nContent-Range: bytes {offset}-{}/{}\r\nContent-Length: {}\r\n\r\n",
        bytes.len() - 1,
        bytes.len(),
        body.len(),
    );
    let _ = connection.write_all(body);
}
