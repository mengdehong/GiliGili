use super::{
    commands::bounded,
    native::{Managed, thread_cpu_ns},
};
use crate::{
    fixtures::barcode::{Image, Location},
    local::{Window, WindowBounds, vision::Frame},
};
use anyhow::{Context, Result, anyhow, ensure};
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::{Receiver, TryRecvError, channel},
    thread::{self, JoinHandle},
    time::Duration,
};

pub const WIDTH: usize = 960;

#[derive(Clone, Copy)]
pub enum Source {
    Window(u32),
    PlayerFullscreen { display: u32 },
}

pub enum Event {
    Window(Window),
    Frame(Frame),
}

pub struct Capture {
    worker: Option<JoinHandle<()>>,
    child: Managed,
    events: Receiver<Result<Event>>,
}

impl Capture {
    pub fn start(
        helper: &Path,
        root: i32,
        source: Source,
        hz: u32,
        stamped: bool,
        log: &Path,
    ) -> Result<Self> {
        let (command, selection) = match source {
            Source::Window(id) => ("capture", id),
            Source::PlayerFullscreen { display } => ("capture-fullscreen", display),
        };
        let mut child = Managed(
            Command::new(helper)
                .arg(command)
                .args([
                    root.to_string(),
                    WIDTH.to_string(),
                    hz.to_string(),
                    selection.to_string(),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(File::create_new(log)?)
                .spawn()?,
        );
        let stdout = child.0.stdout.take().context("missing capture pipe")?;
        let (tx, events) = channel();
        let worker = thread::spawn(move || {
            let result =
                read(BufReader::new(stdout), stamped, source, |event| tx.send(Ok(event)).is_ok());
            if let Err(error) = result {
                let _ = tx.send(Err(error));
            }
        });
        Ok(Self { worker: Some(worker), child, events })
    }

    pub fn poll(&self) -> Result<Option<Event>> {
        match self.events.try_recv() {
            Ok(event) => event.map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(anyhow!("capture pipe closed")),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromePage {
    pub window_count: usize,
    pub tab_count: usize,
    pub blank: bool,
    pub home: bool,
    pub signed_in: Option<bool>,
    #[serde(rename = "observedNS")]
    pub observed_ns: u64,
}

impl ChromePage {
    pub fn empty_baseline(&self) -> bool {
        self.window_count == 1 && self.tab_count == 1 && self.blank
    }
}

pub fn chrome_page(helper: &Path, pid: i32) -> Result<ChromePage> {
    Ok(serde_json::from_str(&probe(helper, "chrome-page", pid, [])?)?)
}

pub fn chrome_open_tab(helper: &Path, pid: i32, url: &str) -> Result<u64> {
    Ok(probe(helper, "chrome-open-tab", pid, [url.to_owned()])?
        .trim()
        .parse()?)
}

pub fn resize(helper: &Path, pid: i32, bounds: WindowBounds) -> Result<u32> {
    resize_with(helper, "resize", pid, bounds)
}

pub fn place(helper: &Path, pid: i32, bounds: WindowBounds) -> Result<(u32, WindowBounds)> {
    let id = resize_with(helper, "place", pid, bounds)?;
    let actual = geometry(helper, pid, id)?;
    ensure!(
        actual == bounds,
        "AX placement did not match requested window: {bounds:?} → {actual:?}"
    );
    Ok((id, actual))
}

pub fn window_scale(helper: &Path, pid: i32, id: u32) -> Result<f64> {
    Ok(probe(helper, "window-scale", pid, [id.to_string()])?.trim().parse()?)
}

fn resize_with(helper: &Path, operation: &str, pid: i32, bounds: WindowBounds) -> Result<u32> {
    let output = probe(
        helper,
        operation,
        pid,
        [
            bounds.x_pt.to_string(),
            bounds.y_pt.to_string(),
            bounds.width_pt.to_string(),
            bounds.height_pt.to_string(),
        ],
    )?;
    let id = output.trim().parse()?;
    ensure!(id != 0, "missing resized window ID");
    Ok(id)
}

pub fn align(helper: &Path, pid: i32, requested: WindowBounds) -> Result<(u32, WindowBounds)> {
    let mut last = None;
    for _ in 0..3 {
        let window = resize(helper, pid, requested)?;
        let actual = geometry(helper, pid, window)?;
        if actual.width_pt == requested.width_pt && actual.height_pt == requested.height_pt {
            return Ok((window, actual));
        }
        last = Some(actual);
        thread::sleep(Duration::from_millis(250));
    }
    anyhow::bail!("window did not match the requested dimensions ({last:?})");
}

pub fn geometry(helper: &Path, pid: i32, id: u32) -> Result<WindowBounds> {
    let output = probe(helper, "geometry", pid, [id.to_string()])?;
    bounds(&output.split_ascii_whitespace().collect::<Vec<_>>())
}

pub fn open_bvid(helper: &Path, pid: i32, bvid: &str) -> Result<()> {
    probe(helper, "open-bvid", pid, [bvid.to_owned()]).map(|_| ())
}

#[derive(serde::Deserialize)]
pub struct PublicVideo {
    pub title: String,
    pub duration: f64,
}

pub fn public_video(helper: &Path, bvid: &str, part: u32) -> Result<PublicVideo> {
    let output = probe(helper, "public-video", 0, [bvid.to_owned(), part.to_string()])?;
    serde_json::from_str(&output).map_err(|_| anyhow::anyhow!("invalid public Bilibili video metadata"))
}

pub fn playback_position(
    helper: &Path,
    pid: i32,
    window: u32,
) -> Result<Option<(f64, crate::online::ProgressEvidence)>> {
    let output = probe(helper, "playback-position", pid, [window.to_string()])?;
    let Some((source, position)) = output.trim().split_once(' ') else {
        return Ok(None);
    };
    let evidence = match source {
        "ax" => crate::online::ProgressEvidence::Accessibility,
        "video" => crate::online::ProgressEvidence::Screen,
        _ => anyhow::bail!("unknown native playback observation"),
    };
    Ok(Some((position.parse()?, evidence)))
}

pub fn giligili_motion(helper: &Path, pid: i32, window: u32) -> Result<bool> {
    Ok(probe(helper, "giligili-motion", pid, [window.to_string()])?.trim() == "true")
}

pub fn giligili_progress(helper: &Path, pid: i32, duration: f64) -> Result<Option<f64>> {
    let output = probe(helper, "giligili-progress", pid, [])?;
    Ok(output
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| (0.0..=1.0).contains(value))
        .map(|value| value * duration))
}

pub fn start_playback(helper: &Path, pid: i32, target: crate::adapters::TargetName) -> Result<bool> {
    Ok(probe(helper, "start-playback", pid, [target.to_string()])?.trim() == "true")
}

pub fn giligili_decode(
    helper: &Path,
    pid: i32,
    window: u32,
) -> Result<Option<crate::local::DecodeEvidence>> {
    let output = probe(helper, "giligili-decode", pid, [window.to_string()])?;
    Ok(serde_json::from_str(&output)?)
}

pub fn giligili_video_size(helper: &Path, pid: i32, window: u32) -> Result<Option<(u32, u32)>> {
    let output = probe(helper, "giligili-video-size", pid, [window.to_string()])?;
    let Some((width, height)) = output.trim().split_once(' ') else {
        return Ok(None);
    };
    Ok(Some((width.parse()?, height.parse()?)))
}

pub fn native_session(
    helper: &Path,
    pid: i32,
    target: crate::adapters::TargetName,
) -> Result<Option<crate::report::NativeSession>> {
    use crate::report::NativeSession;
    let output = probe(helper, "native-session", pid, [target.to_string()])?;
    Ok(match output.trim() {
        "guest" => Some(NativeSession::Guest),
        "account_selected" => Some(NativeSession::AccountSelected),
        "signed_in" => Some(NativeSession::SignedIn),
        _ => None,
    })
}

pub(crate) fn probe(
    helper: &Path,
    operation: &str,
    pid: i32,
    arguments: impl IntoIterator<Item = String>,
) -> Result<String> {
    let output = bounded(
        Command::new(helper).arg(operation).arg(pid.to_string()).args(arguments),
        Duration::from_secs(match operation {
            "open-bvid" | "piliplus-offline" | "piliplus-offline-prepare" => 25,
            _ => 12,
        }),
    )?;
    ensure!(
        output.status.success(),
        "window {operation}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?)
}

fn bounds(values: &[&str]) -> Result<WindowBounds> {
    let [x, y, width, height] = values else {
        anyhow::bail!("invalid window geometry")
    };
    let [x_pt, y_pt, width_pt, height_pt] =
        [x.parse::<f64>()?, y.parse()?, width.parse()?, height.parse()?];
    ensure!(
        [x_pt, y_pt, width_pt, height_pt].iter().all(|v| v.is_finite())
            && width_pt > 0.0
            && height_pt > 0.0,
        "invalid window geometry"
    );
    Ok(WindowBounds { x_pt, y_pt, width_pt, height_pt })
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.child.0.kill();
        let _ = self.child.0.wait();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn read(
    mut stream: impl BufRead,
    stamped: bool,
    source: Source,
    mut send: impl FnMut(Event) -> bool,
) -> Result<()> {
    let mut line = String::new();
    ensure!(
        stream.read_line(&mut line)? > 0,
        "capture helper exited before selecting a window"
    );
    let fields = line.split_ascii_whitespace().collect::<Vec<_>>();
    ensure!(fields.len() == 11 && fields[0] == "W", "invalid capture window header");
    let logical = bounds(&fields[6..10])?;
    let scale = fields[10].parse::<f64>()?;
    let window = Window {
        id: fields[1].parse()?,
        width_px: fields[2].parse()?,
        height_px: fields[3].parse()?,
        capture_width_px: fields[4].parse()?,
        capture_height_px: fields[5].parse()?,
        bounds: Some(logical),
        backing_scale: Some(scale),
    };
    ensure!(
        scale.is_finite()
            && scale > 0.0
            && (logical.width_pt * scale).round() == f64::from(window.width_px)
            && (logical.height_pt * scale).round() == f64::from(window.height_px),
        "invalid window backing dimensions"
    );
    let (width, height) = (window.capture_width_px, window.capture_height_px);
    ensure!(
        (1..=4096).contains(&width) && (1..=4096).contains(&height),
        "invalid capture dimensions"
    );
    if !send(Event::Window(window)) {
        return Ok(());
    }
    let mut pixels = vec![0; width * height];
    let mut stamp: Option<Location> = None;
    let mut digest = Vec::new();
    let mut next_digest = Vec::new();
    let mut last_pts = 0;
    loop {
        line.clear();
        ensure!(stream.read_line(&mut line)? > 0, "capture helper stopped producing frames");
        let fields = line.split_ascii_whitespace().collect::<Vec<_>>();
        ensure!(
            fields.len() == 5 && matches!(fields[0], "F" | "I"),
            "invalid capture frame header"
        );
        let mut frame = Frame {
            pts: fields[1].parse()?,
            callback_ns: fields[2].parse()?,
            capture_cpu_ns: fields[3].parse()?,
            status: fields[4].parse()?,
            vision_cpu_ns: 0,
            barcode: None,
            fullscreen_video_fit: None,
            motion: false,
        };
        if fields[0] == "F" {
            stream.read_exact(&mut pixels)?;
            if stamped {
                let image = Image { width, height, pixels: &pixels };
                frame.barcode = stamp.and_then(|pos| image.decode(pos)).or_else(|| {
                    let (pos, id) = image.locate(
                        width as f64 * crate::fixtures::barcode::BLOCK as f64
                            / f64::from(crate::fixtures::WIDTH),
                    )?;
                    stamp = Some(pos);
                    Some(id)
                });
                if matches!(source, Source::PlayerFullscreen { .. }) && frame.barcode.is_some() {
                    frame.fullscreen_video_fit = stamp.map(|location| image.fits_fullscreen(location));
                }
            } else {
                for y in (height / 5..height * 4 / 5).step_by(8) {
                    for x in (width / 5..width * 4 / 5).step_by(8) {
                        next_digest.push(pixels[y * width + x]);
                    }
                }
                frame.motion = !digest.is_empty()
                    && digest
                        .iter()
                        .zip(&next_digest)
                        .filter(|(a, b)| u8::abs_diff(**a, **b) > 11)
                        .count()
                        * 100
                        > digest.len() * 4;
                std::mem::swap(&mut digest, &mut next_digest);
                next_digest.clear();
            }
        }
        frame.vision_cpu_ns = thread_cpu_ns();
        ensure!(
            frame.pts.abs_diff(frame.callback_ns) < 5_000_000_000,
            "capture PTS and benchmark host clocks differ"
        );
        if frame.pts <= last_pts {
            continue;
        }
        last_pts = frame.pts;
        if !send(Event::Frame(frame)) {
            return Ok(());
        }
    }
}
