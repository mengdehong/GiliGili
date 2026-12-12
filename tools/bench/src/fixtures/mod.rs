pub mod barcode;

use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub(crate) const WIDTH: u32 = 3840;
const HEIGHT: u32 = 2160;
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}

impl Codec {
    fn name(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::Hevc => "hevc",
            Self::Av1 => "av1",
        }
    }

    fn encoder_args(self, hdr10: bool) -> &'static [&'static str] {
        match self {
            Self::H264 => &["-c:v", "h264_videotoolbox", "-profile:v", "high", "-tag:v", "avc1"],
            Self::Hevc if hdr10 => {
                &["-c:v", "hevc_videotoolbox", "-profile:v", "main10", "-tag:v", "hvc1"]
            }
            Self::Hevc => &["-c:v", "hevc_videotoolbox", "-profile:v", "main", "-tag:v", "hvc1"],
            Self::Av1 => &["-c:v", "libsvtav1", "-preset", "9", "-tag:v", "av01"],
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Rate {
    pub numerator: u32,
    pub denominator: u32,
}

impl Rate {
    fn parse(value: &str) -> Option<Self> {
        let (n, d) = value.split_once('/')?;
        let rate = Self {
            numerator: n.parse().ok()?,
            denominator: d.parse().ok()?,
        };
        (rate.numerator > 0 && rate.denominator > 0).then_some(rate)
    }

    pub fn fps(self) -> f64 {
        f64::from(self.numerator) / f64::from(self.denominator)
    }

    fn ratio(self) -> String {
        format!("{}/{}", self.numerator, self.denominator)
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub version: u32,
    pub source: PathBuf,
    pub source_ffprobe: Value,
    pub source_first_frame_side_data: Value,
    pub sidecar_audio: Option<Value>,
    pub video_filter: String,
    pub requested_duration_secs: u32,
    #[serde(default)]
    pub start_secs: f64,
    #[serde(default)]
    pub hdr10: bool,
    pub frame_count: u32,
    pub source_rate: Rate,
    pub geometry: barcode::Geometry,
    pub files: Vec<Fixture>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Fixture {
    pub path: PathBuf,
    pub codec: Codec,
    pub sha256: String,
    pub ffprobe: Value,
    pub encoder_args: Vec<String>,
    pub verification: Vec<Verification>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Verification {
    pub width: usize,
    pub height: usize,
    pub verified_frames: u32,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Media {
    pub path: PathBuf,
    pub sha256: String,
    pub ffprobe: Value,
    pub source_rate: Rate,
    pub mode: MediaMode,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MediaMode {
    Stamped {
        manifest: PathBuf,
        geometry: barcode::Geometry,
        frame_count: u32,
    },
    Unstamped,
}

fn ffprobe(media: &Path, args: &[&str]) -> Result<Value> {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-of", "json"])
        .args(args)
        .arg("-i")
        .arg(media)
        .output()
        .context("run ffprobe")?;
    ensure!(
        output.status.success(),
        "ffprobe {}: {}",
        media.display(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn probe(media: &Path) -> Result<Value> {
    ffprobe(media, &["-show_format", "-show_streams", "-show_chapters"])
}

fn video(probe: &Value) -> Result<&Value> {
    probe["streams"]
        .as_array()
        .and_then(|streams| streams.iter().find(|v| v["codec_type"] == "video"))
        .context("ffprobe did not find a video stream")
}

fn rate(stream: &Value) -> Result<Rate> {
    ["avg_frame_rate", "r_frame_rate"]
        .iter()
        .find_map(|field| Rate::parse(stream[field].as_str()?))
        .context("ffprobe did not report a valid video frame rate")
}

fn digest(path: &Path) -> Result<String> {
    let mut sha = Sha256::new();
    std::io::copy(&mut File::open(path)?, &mut sha)?;
    Ok(format!("{:x}", sha.finalize()))
}

impl Media {
    pub fn stream_label(&self) -> Option<String> {
        let stream = video(&self.ffprobe).ok()?;
        let codec = match stream["codec_name"].as_str()? {
            "hevc" => "HEVC",
            "h264" => "H.264",
            "av1" => "AV1",
            _ => return None,
        };
        let range = match stream["color_transfer"].as_str() {
            Some("bt709") => " SDR",
            Some("smpte2084") if is_hdr10(stream) => " HDR10",
            Some("smpte2084") => " PQ",
            Some("arib-std-b67") => " HLG",
            _ => "",
        };
        Some(format!("{codec}{range}"))
    }

    pub fn open(path: &Path) -> Result<Self> {
        let named_path = path;
        let path = path.canonicalize()?;
        let ffprobe = probe(&path)?;
        let source_rate = rate(video(&ffprobe)?)?;
        let sha256 = digest(&path)?;
        let parent = path.parent().context("media must have a parent directory")?;
        let manifest_path = named_path.parent().unwrap_or(parent).join("manifest.json");
        let mut mode = MediaMode::Unstamped;
        if manifest_path.is_file() {
            let manifest: Manifest = serde_json::from_reader(File::open(&manifest_path)?)
                .with_context(|| format!("read fixture manifest {}", manifest_path.display()))?;
            if let Some(fixture) = manifest.files.iter().find(|f| f.path.file_name() == path.file_name())
            {
                ensure!(fixture.sha256 == sha256, "media SHA-256 differs from fixture manifest");
                ensure!(
                    manifest.version == VERSION
                        && manifest.geometry == barcode::Geometry::default()
                        && manifest.frame_count > 0
                        && manifest.frame_count <= u32::from(u16::MAX) + 1,
                    "unsupported fixture barcode geometry or frame count"
                );
                mode = MediaMode::Stamped {
                    manifest: manifest_path.canonicalize()?,
                    geometry: manifest.geometry,
                    frame_count: manifest.frame_count,
                };
            }
        }
        Ok(Self { path, sha256, ffprobe, source_rate, mode })
    }
}

pub fn output_dir(path: &Path) -> Result<PathBuf> {
    let cwd = std::env::current_dir()?.canonicalize()?;
    let root = cwd.join("outputs/bench");
    let requested = cwd.join(path);
    let relative = requested
        .strip_prefix(&root)
        .context("output must be under outputs/bench")?;
    ensure!(
        relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_))),
        "output must not traverse parent directories"
    );
    let mut parent = cwd;
    for component in Path::new("outputs/bench").components().chain(relative.components()) {
        parent.push(component);
        if !parent.exists() {
            fs::create_dir(&parent)?;
        }
        ensure!(
            parent.symlink_metadata()?.is_dir(),
            "output must not traverse symlinks: {}",
            parent.display()
        );
    }
    Ok(parent)
}

pub fn start_seconds(input: &str) -> Result<f64, &'static str> {
    input
        .parse::<f64>()
        .ok()
        .filter(|secs| secs.is_finite() && *secs >= 0.0)
        .ok_or("expected a finite nonnegative start time")
}

fn is_hdr10(stream: &Value) -> bool {
    stream["pix_fmt"] == "yuv420p10le"
        && stream["color_transfer"] == "smpte2084"
        && stream["color_space"] == "bt2020nc"
        && stream["color_primaries"] == "bt2020"
}

fn selected_codecs(codecs: &[Codec], hdr10: bool) -> Result<&[Codec]> {
    if codecs.is_empty() {
        return Ok(if hdr10 {
            &[Codec::Hevc]
        } else {
            &[Codec::H264, Codec::Hevc]
        });
    }
    ensure!(!hdr10 || !codecs.contains(&Codec::H264), "--hdr10 requires hevc or av1");
    ensure!(
        codecs.iter().collect::<HashSet<_>>().len() == codecs.len(),
        "select distinct fixture codecs"
    );
    Ok(codecs)
}

fn filter(stream: &Value, fps: &str, geometry: &barcode::Geometry, hdr10: bool) -> Result<String> {
    let (x, y) = (geometry.x, geometry.y);
    if hdr10 {
        ensure!(is_hdr10(stream), "--hdr10 requires a 10-bit PQ BT.2020 source");
        return Ok(format!(
            "[0:v]fps={fps},setsar=1,format=yuv420p10le[v];[v][1:v]overlay={x}:{y}:shortest=1:format=yuv420p10"
        ));
    }
    let color = if requires_tonemap(stream) {
        ensure!(
            cfg!(target_os = "macos"),
            "HDR fixture preparation requires FFmpeg's macOS scale_vt filter"
        );
        "scale_vt=color_matrix=bt709:color_primaries=bt709:color_transfer=bt709,hwdownload,format=p010le,"
    } else {
        ""
    };
    let clear_hdr = "sidedata=mode=delete:type=MASTERING_DISPLAY_METADATA,sidedata=mode=delete:type=CONTENT_LIGHT_LEVEL,";
    Ok(format!(
        "[0:v]{color}{clear_hdr}fps={fps},setsar=1,format=yuv420p[v];[v][1:v]overlay={x}:{y}:shortest=1,format=yuv420p"
    ))
}

fn requires_tonemap(stream: &Value) -> bool {
    matches!(stream["color_transfer"].as_str(), Some("smpte2084" | "arib-std-b67"))
}

pub fn prepare(
    source: &Path,
    codecs: &[Codec],
    duration: u32,
    start_secs: f64,
    hdr10: bool,
    out: &Path,
) -> Result<PathBuf> {
    let codecs = selected_codecs(codecs, hdr10)?;
    let source = source.canonicalize()?;
    let source_ffprobe = probe(&source)?;
    let stream = video(&source_ffprobe)?;
    ensure!(
        stream["width"] == WIDTH && stream["height"] == HEIGHT,
        "fixtures require a 3840x2160 source"
    );
    let source_rate = rate(stream)?;
    let frame_count = (f64::from(duration) * source_rate.fps()).round() as u32;
    ensure!(
        (1..=u32::from(u16::MAX) + 1).contains(&frame_count),
        "segment exceeds the 16-bit barcode range"
    );
    let fps = source_rate.ratio();
    let geometry = barcode::Geometry::default();
    let video_filter = filter(stream, &fps, &geometry, hdr10)?;
    let out = output_dir(out)?;
    let destination = out.join("manifest.json");
    ensure!(!destination.exists(), "fixture manifest already exists in {}", out.display());
    for codec in codecs {
        ensure!(
            !out.join(format!("{}.mp4", codec.name())).exists(),
            "fixture for {} already exists",
            codec.name()
        );
    }
    let staging = tempfile::tempdir_in(&out)?;
    let raw = staging.path().join("barcode.gray");
    {
        let mut writer = BufWriter::new(File::create_new(&raw)?);
        let mut pixels = vec![0; barcode::WIDTH * barcode::HEIGHT];
        for frame in 0..frame_count {
            barcode::write_frame(frame as u16, &mut pixels);
            writer.write_all(&pixels)?;
        }
        writer.flush()?;
    }
    let mut files = Vec::new();
    let size = format!("{}x{}", barcode::WIDTH, barcode::HEIGHT);
    let count = frame_count.to_string();
    for &codec in codecs {
        eprintln!("Encoding and verifying {} ({frame_count} frames)", codec.name());
        let relative = PathBuf::from(format!("{}.mp4", codec.name()));
        let path = staging.path().join(&relative);
        let mut command = Command::new("ffmpeg");
        command.args(["-nostdin", "-v", "error", "-n"]);
        if start_secs > 0.0 {
            command.arg("-ss").arg(format!("{start_secs:.6}"));
        }
        if !hdr10 && requires_tonemap(stream) {
            command.args(["-hwaccel", "videotoolbox", "-hwaccel_output_format", "videotoolbox_vld"]);
        }
        let mut encoder_args = codec.encoder_args(hdr10).to_vec();
        if codec == Codec::Av1 {
            encoder_args.extend(["-crf", "21", "-maxrate", "36M", "-svtav1-params", "lp=6"]);
        } else {
            encoder_args.extend(["-b:v", "24M", "-maxrate", "36M", "-bufsize", "48M"]);
        }
        if hdr10 {
            let format = if codec == Codec::Hevc {
                "p010le"
            } else {
                "yuv420p10le"
            };
            encoder_args.extend([
                "-pix_fmt",
                format,
                "-color_primaries",
                "bt2020",
                "-color_trc",
                "smpte2084",
                "-colorspace",
                "bt2020nc",
            ]);
        } else {
            encoder_args.extend([
                "-color_primaries",
                "bt709",
                "-color_trc",
                "bt709",
                "-colorspace",
                "bt709",
            ]);
        }
        let gop = (source_rate.fps().round() as u32 * 2).to_string();
        encoder_args.extend(["-g", &gop, "-movflags", "+faststart"]);
        let status = command
            .arg("-i")
            .arg(&source)
            .args([
                "-f",
                "rawvideo",
                "-pixel_format",
                "gray",
                "-video_size",
                &size,
                "-framerate",
                &fps,
                "-i",
            ])
            .arg(&raw)
            .args([
                "-filter_complex",
                &video_filter,
                "-an",
                "-sn",
                "-dn",
                "-frames:v",
                &count,
            ])
            .args(&encoder_args)
            .arg(&path)
            .status()
            .context("run ffmpeg fixture encode")?;
        ensure!(status.success(), "{} fixture encode failed ({status})", codec.name());
        let mut ffprobe = probe(&path)?;
        ffprobe["format"]["filename"] = Value::String(relative.to_string_lossy().into_owned());
        let actual = video(&ffprobe)?;
        ensure!(
            actual["codec_name"] == codec.name()
                && actual["width"] == WIDTH
                && actual["height"] == HEIGHT
                && rate(actual)? == source_rate
                && if hdr10 {
                    is_hdr10(actual)
                } else {
                    actual["pix_fmt"] == "yuv420p"
                },
            "encoded fixture does not match requested video specification"
        );
        let verification = [(960, 540), (640, 360)]
            .into_iter()
            .map(|(w, h)| verify(&path, w, h, frame_count, &geometry))
            .collect::<Result<Vec<_>>>()?;
        files.push(Fixture {
            path: relative,
            codec,
            sha256: digest(&path)?,
            ffprobe,
            encoder_args: encoder_args.into_iter().map(str::to_owned).collect(),
            verification,
        });
    }
    let audio = source.with_file_name("audio.m4a");
    let manifest = Manifest {
        version: VERSION,
        source_first_frame_side_data: ffprobe(
            &source,
            &[
                "-select_streams",
                "v:0",
                "-read_intervals",
                "%+#1",
                "-show_frames",
                "-show_entries",
                "frame_side_data",
            ],
        )?,
        sidecar_audio: audio.is_file().then(|| probe(&audio)).transpose()?,
        source,
        source_ffprobe,
        video_filter,
        requested_duration_secs: duration,
        start_secs,
        hdr10,
        frame_count,
        source_rate,
        geometry,
        files,
    };
    let temporary = tempfile::NamedTempFile::new_in(&out)?;
    serde_json::to_writer_pretty(temporary.as_file(), &manifest)?;
    for fixture in &manifest.files {
        let original = staging.path().join(&fixture.path);
        fs::hard_link(&original, out.join(&fixture.path))?;
    }
    temporary.persist_noclobber(&destination)?;
    Ok(destination)
}

fn verify(
    path: &Path,
    width: usize,
    height: usize,
    count: u32,
    geometry: &barcode::Geometry,
) -> Result<Verification> {
    let mut child = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args([
            "-an",
            "-vf",
            &format!("scale={width}:{height}:flags=area,format=gray"),
            "-f",
            "rawvideo",
            "-",
        ])
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| {
        let mut stdout = child.stdout.take().context("missing frame stream")?;
        let mut pixels = vec![0; width * height];
        let cell = geometry.block as f64 * width as f64 / f64::from(WIDTH);
        let mut position = None;
        for frame in 0..count {
            stdout
                .read_exact(&mut pixels)
                .with_context(|| format!("read frame {frame} at {width}x{height}"))?;
            let image = barcode::Image { width, height, pixels: &pixels };
            let id = position.and_then(|p| image.decode(p)).or_else(|| {
                let (p, id) = image.locate(cell)?;
                position = Some(p);
                Some(id)
            });
            ensure!(
                id.map(u32::from) == Some(frame),
                "barcode mismatch at {width}x{height}, frame {frame}, got {id:?}"
            );
        }
        ensure!(stdout.read(&mut [0])? == 0, "unexpected trailing fixture frames");
        Ok(Verification { width, height, verified_frames: count })
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let result = result?;
    ensure!(status.success(), "fixture verification decode failed ({status})");
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_overlay_preserves_pq_and_ten_bit_and_rejects_sdr_or_h264() -> Result<()> {
        let stream = serde_json::json!({"pix_fmt":"yuv420p10le","color_transfer":"smpte2084","color_space":"bt2020nc","color_primaries":"bt2020"});
        let geometry = barcode::Geometry::default();
        let graph = filter(&stream, "60000/1001", &geometry, true)?;
        assert!(graph.ends_with("overlay=48:48:shortest=1:format=yuv420p10"));
        assert!(!graph.contains("bt709") && !graph.contains("delete"));
        assert!(Codec::Hevc.encoder_args(true).contains(&"main10"));
        assert_eq!(selected_codecs(&[], true)?, &[Codec::Hevc]);
        assert_eq!(selected_codecs(&[], false)?, &[Codec::H264, Codec::Hevc]);
        assert!(selected_codecs(&[Codec::H264], true).is_err());
        assert!(filter(&Value::Null, "60", &geometry, true).is_err());
        Ok(())
    }
}
