use std::{
    io::Write,
    thread,
    time::{Duration, Instant},
};

use image::{
    GrayImage, Luma,
    imageops::{resize, FilterType},
};
use media_core::playback::HardwareDecode;
use media_output::Frame;

use super::*;
use crate::playback::{initialize_mpv, renderer::Renderer};

fn player() -> Mpv {
    let (mpv, config) = initialize_mpv(|init| {
        init.set_property("config", "no")?;
        init.set_property("vo", "libmpv")?;
        init.set_option("pause", true)?;
        init.set_option("untimed", true)?;
        init.set_option("video-timing-offset", 0_f64)?;
        init.set_option("keep-open", "yes")?;
        init.set_option("osd-level", 0_i64)
    })
    .unwrap();
    config.unwrap();
    mpv
}

#[test]
fn dolby_vision_switches_mpv_targets_with_shared_hdr_output() {
    use media_core::playback::DynamicRange::{DolbyVision, Sdr};
    use video_frame::VideoRange;

    let mpv = player();
    let target = || {
        ["target-prim", "target-trc", "target-peak"].map(|key| mpv.get_property::<String>(key).unwrap())
    };
    let default = target();
    let dv = DolbyVision { profile: 8, level: Some(10) };
    for backend in [FrameBackend::D3d11, FrameBackend::DmaBuf] {
        let mut state = SuperResolutionState::new(SuperResolution::Off, true, false);
        let mut output = |backend, source, hdr, supported, expected| {
            state.caps.backend = backend;
            state.caps.range = Some(source);
            state.hdr = hdr;
            state.prepare_output(&mpv, [1920, 1080], supported).unwrap();
            assert_eq!(state.presentation().range, expected);
            if expected == VideoRange::Pq {
                assert_eq!(target(), ["bt.2020", "pq", "1000"]);
            } else {
                assert_eq!(target(), default);
            }
        };
        output(backend, dv, HdrOutput::Auto, true, VideoRange::Pq);
        output(backend, dv, HdrOutput::Off, true, VideoRange::Sdr);
        output(backend, dv, HdrOutput::Expand, true, VideoRange::Pq);
        output(backend, dv, HdrOutput::Auto, false, VideoRange::Sdr);
        output(backend, dv, HdrOutput::Auto, true, VideoRange::Pq);
        output(backend, Sdr, HdrOutput::Auto, true, VideoRange::Sdr);
        output(backend, dv, HdrOutput::Auto, true, VideoRange::Pq);
        output(FrameBackend::Pixels, dv, HdrOutput::Auto, true, VideoRange::Sdr);
    }
}

fn clip(reference: &GrayImage, frames: usize) -> tempfile::NamedTempFile {
    let (w, h) = (reference.width() / 2, reference.height() / 2);
    let input = resize(reference, w, h, FilterType::Lanczos3);
    let mut file = tempfile::Builder::new().suffix(".y4m").tempfile().unwrap();
    writeln!(file, "YUV4MPEG2 W{w} H{h} F60:1 Ip A1:1 C420jpeg").unwrap();
    let mut plane: Vec<u8> = input.iter().map(|v| (16 + u32::from(*v) * 219 / 255) as u8).collect();
    plane.resize(plane.len() * 3 / 2, 128);
    for _ in 0..frames {
        file.write_all(b"FRAME\n").unwrap();
        file.write_all(&plane).unwrap();
    }
    file
}

fn load(mpv: &Mpv, path: &Path) {
    mpv.command("loadfile", &[path.to_str().unwrap()]).unwrap();
    let start = Instant::now();
    while dimensions(mpv, "video-out-params/w", "video-out-params/h").is_none() {
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(1));
    }
}

fn gpu_renderer(mpv: &Mpv, mode: SuperResolution) -> Renderer<'_> {
    #[cfg(target_os = "macos")]
    let target = Some(&media_output::Target::CoreVideo);
    #[cfg(not(target_os = "macos"))]
    let target = None;
    let mut renderer = Renderer::new(mpv, HardwareDecode::Auto, mode, target).unwrap();
    renderer.set_wake(Some(crate::playback::wake::Wake::new()));
    assert!(renderer.has_gpu_output());
    renderer
}

fn draw(renderer: &mut Renderer<'_>, size: [u32; 2]) -> (image::RgbaImage, Duration) {
    let start = Instant::now();
    loop {
        #[cfg(not(target_os = "macos"))]
        let now = Instant::now();
        if let Some(frame) = renderer.frame(Some(size.map(|v| v / 2)), 0, size, false).unwrap()
            && renderer.enhancement().state != EnhancementState::Pending
        {
            #[cfg(target_os = "macos")]
            let elapsed = start.elapsed();
            #[cfg(not(target_os = "macos"))]
            let elapsed = now.elapsed();
            let pixels = match frame {
                Frame::Pixels(image) => image,
                Frame::Shared(frame, _) => renderer.capture(&frame).unwrap(),
            }
            .into_bgra();
            let [w, h] = size;
            let pixels = if pixels.dimensions() == (w, h) {
                pixels
            } else {
                resize(&pixels, w, h, FilterType::Triangle)
            };
            return (pixels, elapsed);
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn shader_scaling_and_intermediate_textures() {
    use EnhancementState::*;
    use SuperResolution::*;
    let input = Some([100, 50]);
    let decide = |mode, source, size, limit| Capabilities::default().select(mode, source, size, limit).0;
    assert_eq!(decide(Fsr, input, [100, 50], 200), Bypassed);
    assert_eq!(decide(Fsr, input, [101, 51], 150), Submitted);
    assert_eq!(decide(Anime4kS, input, [120, 60], 200), Submitted);
    assert_eq!(decide(Anime4kM, input, [200, 100], 200), Submitted);
    assert_eq!(decide(Fsrcnnx, input, [130, 65], 200), Submitted);
    assert_eq!(decide(Fsrcnnx, input, [140, 70], 199), Unavailable);
    assert_eq!(decide(Anime4kM, input, [300, 150], 320), Submitted);
    assert_eq!(decide(Anime4kM, input, [300, 150], 299), Unavailable);
}

#[test]
#[ignore = "requires GPU rendering"]
#[cfg(not(target_os = "macos"))]
fn shader_failure_recovers_and_switches_while_paused() {
    let file = clip(&GrayImage::from_pixel(128, 128, Luma([128])), 2);
    let mpv = player();
    let mut renderer = Renderer::new(&mpv, HardwareDecode::Auto, SuperResolution::Fsr, None).unwrap();
    let shaders = Shaders::new(&mpv).unwrap();
    let path = shaders.paths(Pipeline::Preset(SuperResolution::Fsr), false).unwrap();
    fs::write(
        path[0].to_str().unwrap(),
        "//!HOOK MAIN\n//!BIND HOOKED\nvec4 hook() { return syntax_error; }\n",
    )
    .unwrap();
    renderer.super_resolution.mpv_shaders.shaders = Some(shaders);
    load(&mpv, file.path());
    draw(&mut renderer, [128, 128]);
    assert_eq!(renderer.super_resolution.status().state, EnhancementState::Failed);
    assert!(!renderer.super_resolution.active());
    renderer.set_super_resolution(SuperResolution::Anime4kS);
    draw(&mut renderer, [128, 128]);
    assert_eq!(renderer.super_resolution.status().state, EnhancementState::Submitted);
    draw(&mut renderer, [64, 64]);
    assert_eq!(renderer.enhancement().state, EnhancementState::Submitted);
    assert!(matches!(renderer.enhancement().pipeline, Some(Pipeline::Anime4kRestore(_))));
    draw(&mut renderer, [128, 128]);
    assert!(renderer.super_resolution.active());
    renderer.set_super_resolution(SuperResolution::Anime4kM);
    draw(&mut renderer, [128, 128]);
    let list = mpv.get_property::<String>("glsl-shaders").unwrap();
    let mut remaining = list.as_str();
    for (name, _) in stages(Pipeline::Anime4kMCfl, false) {
        remaining = remaining.split_once(name).unwrap().1;
    }
    renderer.super_resolution.downgrade();
    draw(&mut renderer, [128, 128]);
    assert_eq!(
        renderer.enhancement(),
        Enhancement {
            pipeline: Some(Pipeline::Anime4kSCfl),
            requested: SuperResolution::Anime4kM,
            selected: SuperResolution::Anime4kS,
            state: EnhancementState::Submitted,
        }
    );
    renderer.super_resolution.downgrade();
    draw(&mut renderer, [128, 128]);
    assert_eq!(renderer.enhancement().state, EnhancementState::Off);
    assert!(!renderer.super_resolution.active());
    assert!(mpv.get_property::<String>("glsl-shaders").unwrap().is_empty());
}

#[test]
#[ignore = "requires GPU rendering, GILIGILI_SR_SAMPLE and GILIGILI_SR_OUTPUT"]
fn compare_super_resolution_frames() {
    let input = std::env::var_os("GILIGILI_SR_SAMPLE").unwrap();
    let output = std::path::PathBuf::from(std::env::var_os("GILIGILI_SR_OUTPUT").unwrap());
    fs::create_dir_all(&output).unwrap();
    let mpv = player();
    let mut renderer = gpu_renderer(&mpv, SuperResolution::Off);
    load(&mpv, Path::new(&input));
    let size = dimensions(&mpv, "video-out-params/w", "video-out-params/h")
        .unwrap()
        .map(|v| v * 2);
    let mut baseline = None;
    let mut position = None;
    for (name, mode) in [
        ("off", SuperResolution::Off),
        ("fsr", SuperResolution::Fsr),
        ("fsrcnnx", SuperResolution::Fsrcnnx),
        ("automatic", SuperResolution::Automatic),
        ("text", SuperResolution::ArtCnnC4F16),
        ("performance", SuperResolution::Anime4kS),
        ("quality", SuperResolution::Anime4kM),
    ] {
        renderer.set_super_resolution(mode);
        renderer.redraw();
        let (mut pixels, _) = draw(&mut renderer, size);
        let pts = mpv.get_property::<f64>("time-pos").unwrap();
        assert_eq!(*position.get_or_insert(pts), pts);
        assert_eq!(pixels.dimensions(), (size[0], size[1]));
        assert_eq!(renderer.enhancement().selected, mode);
        if matches!(mode, SuperResolution::ArtCnnC4F16 | SuperResolution::Fsrcnnx) {
            println!(
                "{} {:?} {:?} {:?}",
                name,
                mpv.get_property::<String>("hwdec-current"),
                mpv.get_property::<String>("video-out-params/pixelformat"),
                renderer.enhancement().pipeline
            );
        }
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        if let Some(original) = &baseline {
            assert_eq!(renderer.enhancement().state, EnhancementState::Submitted);
            assert!(&pixels != original, "{name} produced the unmodified frame");
        }
        pixels.save(output.join(format!("{name}.png"))).unwrap();
        if mode == SuperResolution::Off {
            baseline = Some(pixels);
        }
    }
}

#[test]
#[ignore = "requires GPU rendering"]
fn benchmark_super_resolution() {
    const WARMUP: usize = 8;
    const SAMPLES: usize = 40;
    let cases = [
        ("Off", SuperResolution::Off),
        #[cfg(not(target_os = "macos"))]
        ("EASU", SuperResolution::Fsr),
        #[cfg(not(target_os = "macos"))]
        ("RCAS 0", SuperResolution::Fsr),
        #[cfg(not(target_os = "macos"))]
        ("RCAS 1", SuperResolution::Fsr),
        ("FSR", SuperResolution::Fsr),
        ("FSRCNNX", SuperResolution::Fsrcnnx),
        ("Anime4K S", SuperResolution::Anime4kS),
        ("Anime4K M", SuperResolution::Anime4kM),
    ];
    let mut worst = vec![Duration::ZERO; cases.len()];
    let size = [1920, 1080];
    let [w, h] = size;
    let photo = image::load_from_memory(include_bytes!("nasa-astronaut.png"))
        .unwrap()
        .into_luma8();
    let person = resize(&photo, h, h, FilterType::Lanczos3);
    let animation = GrayImage::from_fn(w, h, |x, y| {
        let r = (x as f32 - 960.).hypot(y as f32 - 540.);
        Luma([if (r - 380.).abs() < 3. || (r - 290.).abs() < 1.5 {
            16
        } else if r < 380. {
            212
        } else {
            (64 + y / 12) as u8
        }])
    });
    let portrait = GrayImage::from_fn(w, h, |x, y| *person.get_pixel((x + 660) % h, y));
    let text = GrayImage::from_fn(w, h, |x, y| {
        let glyphs = [
            [7, 4, 7, 1, 7],
            [7, 2, 2, 2, 7],
            [4, 4, 4, 4, 7],
            [7, 1, 7, 4, 7],
            [5, 5, 7, 1, 1],
        ];
        let scale = y / 180 + 2;
        let row = (y / scale % 7) as usize;
        let col = x / scale % 5;
        let glyph = glyphs[(x / scale / 5 % 5) as usize];
        Luma([if row < 5 && col < 3 && glyph[row] & (4 >> col) != 0 {
            235
        } else {
            22
        }])
    });
    let game = GrayImage::from_fn(w, h, |x, y| {
        let dx = x.abs_diff(w / 2);
        let dy = y.abs_diff(h / 2);
        Luma([
            if (dx < 2 || dy < 2) && dx + dy < 34 || (x < 460 && (60..74).contains(&y)) {
                255
            } else if y < h / 2 {
                170
            } else if (dx * 100 / (dy + 12)) % 32 < 2 || 36000 / (dy + 12) % 30 < 2 {
                120
            } else {
                40
            },
        ])
    });
    for (name, reference) in [
        ("animation", animation),
        ("portrait", portrait),
        ("text", text),
        ("game", game),
    ] {
        let file = clip(&reference, WARMUP + SAMPLES + 2);
        let mut baseline = None;
        for ((label, mode), worst_p95) in cases.into_iter().zip(&mut worst) {
            let mpv = player();
            let mut renderer = gpu_renderer(&mpv, mode);
            load(&mpv, file.path());
            #[cfg(not(target_os = "macos"))]
            if mode == SuperResolution::Fsr && label != "FSR" {
                let shaders = Shaders::new(&mpv).unwrap();
                let mut paths = shaders.paths(Pipeline::Preset(mode), false).unwrap();
                if label == "EASU" {
                    paths.truncate(1);
                } else {
                    let path = paths[1].to_str().unwrap();
                    let source = fs::read_to_string(path).unwrap();
                    let stops = label.strip_prefix("RCAS ").unwrap();
                    fs::write(
                        path,
                        source.replace(
                            "RCAS_SHARPNESS_STOPS 2.0",
                            &format!("RCAS_SHARPNESS_STOPS {stops}.0"),
                        ),
                    )
                    .unwrap();
                }
                submit(&mpv, &paths).unwrap();
                renderer.super_resolution.mpv_shaders.shaders = Some(shaders);
                renderer.super_resolution.mpv_shaders.installed = Some(Pipeline::Preset(mode));
                renderer.super_resolution.phase = EnhancementPhase::Active {
                    selected: mode,
                    mode: ActiveMode::Submitted {
                        pipeline: Pipeline::Preset(mode),
                        resource_size: None,
                    },
                    basic_only: false,
                };
            }
            let mut samples = Vec::new();
            let mut mse = 0.;
            for i in 0..WARMUP + SAMPLES {
                if i > 0 {
                    mpv.command("frame-step", &[]).unwrap();
                }
                let (frame, time) = draw(&mut renderer, size);
                if i >= WARMUP {
                    samples.push(time);
                }
                if i == WARMUP {
                    assert_eq!(renderer.enhancement().pipeline.is_some(), mode != SuperResolution::Off);
                    assert_eq!(frame.dimensions(), reference.dimensions());
                    if let Some(original) = &baseline {
                        assert!(&frame != original, "{mode:?} produced the unmodified frame");
                    }
                    mse = frame
                        .pixels()
                        .zip(reference.pixels())
                        .map(|(p, q)| (f64::from(p[1]) - f64::from(q[0])).powi(2))
                        .sum::<f64>()
                        / f64::from(w * h);
                    if mode == SuperResolution::Off {
                        baseline = Some(frame);
                    }
                }
            }
            samples.sort();
            let p95 = samples[SAMPLES * 95 / 100 - 1];
            *worst_p95 = (*worst_p95).max(p95);
            println!(
                "{name:10} {label:10} Y-PSNR {:.2} dB p50 {:.2?} p95 {p95:.2?}",
                10. * (255. * 255. / mse).log10(),
                samples[SAMPLES / 2 - 1]
            );
        }
    }
    let device =
        std::env::var("GILIGILI_BENCH_DEVICE").unwrap_or_else(|_| std::env::consts::OS.to_owned());
    println!("{device} 540p → 1080p worst p95 including readback");
    for ((label, _), p95) in cases.into_iter().zip(worst) {
        print!("{label:10} {p95:.2?}");
        for fps in [24, 30, 60] {
            let use_percent = p95.as_secs_f64() * f64::from(fps) * 100.;
            let tier = if use_percent <= 60. {
                "推荐"
            } else if use_percent <= 80. {
                "可用"
            } else if use_percent <= 100. {
                "临界"
            } else {
                "超预算"
            };
            print!(" | {fps} fps {use_percent:.1}% {tier}");
        }
        println!();
    }
}

#[cfg(target_os = "macos")]
#[test]
fn corevideo_skips_redundant_bilinear_downgrades() {
    use SuperResolution::*;
    for mode in [Automatic, Fsr] {
        let mut state = SuperResolutionState::new(mode, true, false);
        state.caps.native_filters = true;
        state.downgrade();
        assert_eq!(state.status().selected, Off);
        state.caps.native_filters = false;
        state.request(mode);
        state.downgrade();
        assert_eq!(state.status().selected, Eco);
    }
}

#[test]
fn general_hd_submits_only_the_requested_filters() {
    let mpv = player();
    let mut state = SuperResolutionState::new(SuperResolution::ArtCnnC4F16, true, false);
    let caps = Capabilities { chroma: true, ..Default::default() };
    let pipeline = caps
        .select(state.status().selected, Some([1920, 1080]), [1280, 720], 2048)
        .1
        .unwrap();
    assert_eq!(stages(pipeline, false), &[DEBAND, CAS, CFL]);
    assert_eq!(stages(Pipeline::CasDeband, false), &[DEBAND, CAS]);
    assert_eq!(stages(Pipeline::Cas, true), &[CAS]);
    state
        .mpv_shaders
        .sync(
            &mpv,
            Some(pipeline),
            false,
            #[cfg(not(target_os = "macos"))]
            None,
        )
        .unwrap();
    state.phase = EnhancementPhase::Active {
        selected: SuperResolution::ArtCnnC4F16,
        mode: ActiveMode::Submitted { pipeline, resource_size: Some([1920, 1080]) },
        basic_only: false,
    };
    state.fallback(&mpv, [1280, 720], 2048).unwrap();
    assert_eq!(state.status().pipeline, Some(Pipeline::Cas));
    let paths = mpv.get_property::<String>("glsl-shaders").unwrap();
    assert!(paths.ends_with("CAS.glsl") && !paths.contains("Deband") && !paths.contains("CfL"));
    state.downgrade();
    assert_eq!(state.status().selected, SuperResolution::Off);
    state
        .mpv_shaders
        .sync(
            &mpv,
            None,
            false,
            #[cfg(not(target_os = "macos"))]
            None,
        )
        .unwrap();
    assert!(mpv.get_property::<String>("glsl-shaders").unwrap().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires bundled libmpv and Metal"]
fn general_hd_switches_while_paused_without_readback() {
    use media_core::playback::{EnhancementTier::*, SuperResolution::*};
    use media_output::SharedFrame;
    let mpv = player();
    let mut renderer = gpu_renderer(&mpv, Off);
    let hd = [1920, 1080];
    let file = clip(
        &GrayImage::from_fn(3840, 2160, |x, _| Luma([if x < 1920 { 50 } else { 190 }])),
        3,
    );
    load(&mpv, file.path());
    renderer.set_super_resolution(ArtCnnC4F16);
    for (mode, pipeline, viewport) in [
        (ArtCnnC4F16, Some(Pipeline::MetalCas(Quality)), [1280, 720]),
        (Fsrcnnx, Some(Pipeline::MetalCas(Performance)), hd),
        (Off, None, [3840, 2160]),
    ] {
        renderer.redraw();
        let start = Instant::now();
        loop {
            if let Some(frame) = renderer.frame(Some(hd), 0, viewport, true).unwrap() {
                let Frame::Shared(SharedFrame::CoreVideo(frame), _) = frame else {
                    panic!("expected shared output")
                };
                assert_eq!(frame.size(), hd);
                assert_eq!(renderer.enhancement().selected, mode);
                assert_eq!(renderer.enhancement().pipeline, pipeline);
                let image = frame.capture().unwrap().into_bgra();
                assert!(image[(24, 24)][0] > 160 && image[(1800, 24)][0] < 80);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(1));
        }
        renderer.super_resolution.downgrade();
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires bundled libmpv and Metal"]
fn classic_anime_reconfigures_paused_hd_frame() {
    use media_core::playback::{AnimeRestore, EnhancementTier::*};
    use media_output::SharedFrame;
    let mpv = player();
    let mut renderer = gpu_renderer(&mpv, SuperResolution::Off);
    let video = clip(&GrayImage::new(3840, 2160), 3);
    load(&mpv, video.path());
    renderer.set_super_resolution(SuperResolution::ClassicAnime(Quality));
    let hd = [1920, 1080];
    for (viewport, output, tier) in [
        ([960, 540], [1280, 720], Some(Quality)),
        (hd, [2560, 1440], Some(Quality)),
        (hd, [2560, 1440], Some(Performance)),
        (hd, hd, None),
    ] {
        let start = Instant::now();
        loop {
            if let Some(Frame::Shared(SharedFrame::CoreVideo(frame), _)) =
                renderer.frame(Some(hd), 0, viewport, false).unwrap()
            {
                let expected = tier.map(|tier| {
                    Pipeline::MetalAnime4kRestore(AnimeRestore {
                        tier,
                        downscale: Some([1280, 720]),
                        upscale: viewport == hd,
                    })
                });
                assert_eq!(renderer.enhancement().pipeline, expected);
                assert_eq!(frame.size(), output);
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(1));
        }
        if viewport == hd {
            renderer.super_resolution.downgrade();
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires bundled libmpv and VideoToolbox"]
fn native_frames_resume_after_downsizing() {
    use media_output::{SharedFrame, Target};
    let mpv = player();
    mpv.set_property("sub-visibility", false).unwrap();
    mpv.set_property("secondary-sub-visibility", false).unwrap();
    let mut renderer =
        Renderer::new(&mpv, HardwareDecode::Auto, SuperResolution::Fsr, Some(&Target::CoreVideo))
            .unwrap();
    let mut video = tempfile::Builder::new().suffix(".mp4").tempfile().unwrap();
    video.write_all(include_bytes!("bt709.mp4")).unwrap();
    renderer.set_wake(Some(crate::playback::wake::Wake::new()));
    load(&mpv, video.path());
    for (size, direct) in [([640, 360], true), ([1280, 720], false), ([320, 180], true)] {
        let start = Instant::now();
        loop {
            let output = renderer.frame(Some([640, 360]), 0, size, false).unwrap();
            if let Some(Frame::Shared(SharedFrame::CoreVideo(frame), _)) = output {
                assert!(frame.yuv().is_some());
                assert_eq!(frame.size(), if direct { [640, 360] } else { size });
                assert_eq!(mpv.get_property::<String>("hwdec-current").unwrap(), "videotoolbox");
                assert_eq!(
                    renderer.enhancement().state,
                    if direct {
                        EnhancementState::Direct
                    } else {
                        EnhancementState::Submitted
                    }
                );
                assert!(!renderer.super_resolution.active());
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(1));
        }
    }
    renderer.set_super_resolution(SuperResolution::Anime4kM);
    for pipeline in [Some(Pipeline::MetalAnime4kM), Some(Pipeline::MetalAnime4kS), None] {
        let start = Instant::now();
        loop {
            if let Some(Frame::Shared(SharedFrame::CoreVideo(frame), _)) =
                renderer.frame(Some([640, 360]), 0, [1280, 720], true).unwrap()
            {
                assert!(frame.yuv().is_some());
                assert_eq!(
                    frame.size(),
                    if pipeline.is_some() {
                        [1280, 720]
                    } else {
                        [640, 360]
                    }
                );
                assert_eq!(renderer.enhancement().pipeline, pipeline);
                assert!(mpv.get_property::<String>("glsl-shaders").unwrap().is_empty());
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(1));
        }
        renderer.super_resolution.downgrade();
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires bundled libmpv and Apple low-latency super resolution"]
fn apple_scaling_preserves_paused_frame_and_colors_across_resizes() {
    use media_output::{SharedFrame, Target};
    let mpv = player();
    mpv.set_property("sub-visibility", false).unwrap();
    mpv.set_property("secondary-sub-visibility", false).unwrap();
    let mut renderer = Renderer::new(
        &mpv,
        HardwareDecode::Auto,
        SuperResolution::Automatic,
        Some(&Target::CoreVideo),
    )
    .unwrap();
    let mut video = tempfile::Builder::new().suffix(".mp4").tempfile().unwrap();
    video.write_all(include_bytes!("bt709.mp4")).unwrap();
    renderer.set_wake(Some(crate::playback::wake::Wake::new()));
    load(&mpv, video.path());
    let mut original = None;
    for (size, mirrored) in [
        ([640, 360], false),
        ([1280, 720], false),
        ([640, 360], false),
        ([1280, 720], true),
    ] {
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < Duration::from_secs(5), "{:?}", renderer.enhancement());
            if let Some(Frame::Shared(SharedFrame::CoreVideo(frame), _)) =
                renderer.frame(Some([640, 360]), 0, size, mirrored).unwrap()
                && frame.size() == size
            {
                let yuv = frame.yuv().unwrap();
                let mut pixels = frame.capture_within([64, 36]).unwrap().into_bgra();
                if mirrored {
                    image::imageops::flip_horizontal_in_place(&mut pixels);
                }
                if size == [640, 360] {
                    assert_eq!(renderer.enhancement().state, EnhancementState::Direct);
                    original = Some((yuv, pixels));
                } else {
                    assert_eq!(
                        renderer.enhancement().pipeline,
                        Some(Pipeline::Preset(SuperResolution::Apple))
                    );
                    let (source, reference) = original.as_ref().unwrap();
                    assert_eq!((source.pts, source.generation), (yuv.pts, yuv.generation));
                    assert_eq!(source.color.matrix, yuv.color.matrix);
                    let error: f64 = pixels
                        .pixels()
                        .zip(reference.pixels())
                        .map(|(a, b)| (0..3).map(|c| f64::from(a[c].abs_diff(b[c]))).sum::<f64>())
                        .sum();
                    assert!(error / (64. * 36. * 3.) < 12., "color error: {error}");
                }
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn classic_anime_submits_resize_before_restore_and_conditional_upscale() {
    let mpv = player();
    let shaders = Shaders::new(&mpv).unwrap();
    for (tier, restore, upscale) in [
        (EnhancementTier::Performance, RESTORE_S, SMALL),
        (EnhancementTier::Quality, RESTORE_M, MEDIUM),
    ] {
        let plan = |input, output| {
            Capabilities::default()
                .select(SuperResolution::ClassicAnime(tier), Some(input), output, 4096)
                .1
                .unwrap()
        };
        let full = plan([3840, 2160], [1920, 1080]);
        let files = shaders.paths(full, false).unwrap();
        assert_eq!(files.len(), 3);
        let resize = fs::read_to_string(Path::new(files[0].to_str().unwrap())).unwrap();
        assert!(resize.contains("//!WIDTH 1280\n//!HEIGHT 720"));
        assert_eq!(stages(full, false), &[restore, upscale]);
        assert_eq!(stages(plan([1920, 1080], [960, 540]), false), &[restore]);
        assert_eq!(shaders.paths(plan([1280, 720], [1920, 1080]), false).unwrap().len(), 2);
    }
}

#[test]
fn pipeline_uses_supported_stages() {
    use SuperResolution::*;
    use media_core::playback::{EnhancementPreset::*, EnhancementTier::*};
    let caps = Capabilities { chroma: true, ..Default::default() };
    for (preset, expected, shader) in [
        (Anime(Quality), Pipeline::Anime4kMCfl, MEDIUM),
        (Anime(Performance), Pipeline::Anime4kSCfl, SMALL),
        (General(Performance), Pipeline::FsrcnnxCfl, FSRCNNX),
        (General(Quality), Pipeline::ArtCnnCfl, ART_FRAGMENT),
    ] {
        let mode = preset.mode();
        let (_, selected) = caps.select(mode, Some([640, 360]), [1280, 720], 4096);
        assert_eq!(selected, Some(expected));
        for compute in [false, true] {
            let shader = if mode == ArtCnnC4F16 && compute {
                ART
            } else {
                shader
            };
            let files = stages(expected, compute);
            assert!(files.ends_with(&[CFL, shader]));
            assert_eq!(files.len(), 2);
            let plain = Capabilities::default().pipeline(mode);
            assert_eq!(plain, Pipeline::Preset(mode));
            assert!(!stages(plain, compute).contains(&CFL));
        }
    }
    for (tier, shader) in [(Performance, RESTORE_S), (Quality, RESTORE_M)] {
        let (_, selected) = caps.select(Anime(tier).mode(), Some([3840, 2160]), [960, 540], 4096);
        assert_eq!(stages(selected.unwrap(), false), &[shader]);
    }
    assert_eq!(caps.pipeline(Eco), Pipeline::Bilinear);
    assert!(shader_error("libmpv_render", "Unrecognized PARAM TYPE"));
    assert!(shader_error("libmpv_render", "Hook tried to overwrite LUMA COMPONENTS"));
}

#[test]
#[ignore = "requires GPU rendering"]
#[cfg(target_os = "linux")]
fn general_quality_falls_back_after_a_broken_stage_and_downgrades() {
    let file = clip(&GrayImage::from_fn(256, 256, |x, y| Luma([((x + y) % 256) as u8])), 3);
    let mpv = player();
    let mut renderer =
        Renderer::new(&mpv, HardwareDecode::AutoCopy, SuperResolution::ArtCnnC4F16, None).unwrap();
    load(&mpv, file.path());
    draw(&mut renderer, [256, 256]);
    let original = mpv.get_property::<String>("cscale").unwrap();
    let pipeline = renderer.enhancement().pipeline.unwrap();
    assert_eq!(pipeline, Pipeline::ArtCnnCfl);
    let stages = mpv.get_property::<String>("glsl-shaders").unwrap();
    assert!(stages.contains("CfL_Prediction.glsl"));
    assert_eq!(stages.contains("ArtCNN_C4F16.glsl"), renderer.super_resolution.compute);
    renderer.super_resolution.downgrade();
    draw(&mut renderer, [256, 256]);
    assert_eq!(renderer.enhancement().pipeline, Some(Pipeline::FsrcnnxCfl));
    renderer.super_resolution.downgrade();
    draw(&mut renderer, [256, 256]);
    assert_eq!(renderer.enhancement().state, EnhancementState::Off);
    assert!(mpv.get_property::<String>("glsl-shaders").unwrap().is_empty());
    assert_eq!(mpv.get_property::<String>("cscale").unwrap(), original);
    renderer.set_super_resolution(SuperResolution::Off);
    draw(&mut renderer, [256, 256]);
    assert_eq!(mpv.get_property::<String>("cscale").unwrap(), original);
    let shaders = Shaders::new(&mpv).unwrap();
    let paths = shaders.paths(pipeline, renderer.super_resolution.compute).unwrap();
    renderer.super_resolution.mpv_shaders.shaders = Some(shaders);
    fs::write(
        paths[0].to_str().unwrap(),
        "//!HOOK MAIN\n//!BIND HOOKED\nvec4 hook() { return syntax_error; }\n",
    )
    .unwrap();
    renderer.set_super_resolution(SuperResolution::ArtCnnC4F16);
    draw(&mut renderer, [256, 256]);
    assert_eq!(renderer.enhancement().state, EnhancementState::Recovered);
    assert_eq!(
        renderer.enhancement().pipeline,
        Some(Pipeline::Preset(SuperResolution::Fsrcnnx))
    );
    renderer.super_resolution.downgrade();
    draw(&mut renderer, [256, 256]);
    assert_eq!(renderer.enhancement().state, EnhancementState::Off);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires GPU rendering"]
fn software_decoding_keeps_yuv_shared_across_filter_and_display_changes() {
    use media_output::{SharedFrame, Target};
    let file = clip(&GrayImage::from_fn(128, 64, |x, _| Luma([if x < 64 { 32 } else { 200 }])), 2);
    let mpv = player();
    let mut renderer =
        Renderer::new(&mpv, HardwareDecode::Off, SuperResolution::Off, Some(&Target::CoreVideo))
            .unwrap();
    renderer.set_wake(Some(crate::playback::wake::Wake::new()));
    load(&mpv, file.path());
    let mut pts = None;
    for (mode, rotation, expand, size, pipeline) in [
        (SuperResolution::Off, 0, false, [64, 32], None),
        (SuperResolution::Eco, 0, true, [64, 32], Some(Pipeline::Bilinear)),
        (SuperResolution::Fsr, 0, false, [128, 64], Some(Pipeline::MetalFsr)),
        (SuperResolution::ArtCnnC4F16, 0, false, [128, 64], Some(Pipeline::MetalArtCnn)),
        (SuperResolution::Fsrcnnx, 0, false, [128, 64], Some(Pipeline::MetalFsrcnnx)),
        (SuperResolution::Anime4kS, 0, false, [128, 64], Some(Pipeline::MetalAnime4kS)),
        (SuperResolution::Off, 90, false, [32, 64], None),
        (SuperResolution::Off, 0, false, [64, 32], None),
    ] {
        renderer.set_super_resolution(mode);
        renderer.super_resolution.hdr = if expand {
            HdrOutput::Expand
        } else {
            HdrOutput::Auto
        };
        renderer.redraw();
        let start = Instant::now();
        loop {
            assert!(start.elapsed() < Duration::from_secs(5));
            match renderer.frame(Some([64, 32]), rotation, [128, 64], false).unwrap() {
                Some(Frame::Shared(SharedFrame::CoreVideo(frame), _)) => {
                    assert_eq!(renderer.enhancement().pipeline, pipeline);
                    assert_eq!(frame.size(), size);
                    assert_eq!(frame.sdr_to_hdr(), expand);
                    let yuv = frame.yuv().unwrap();
                    assert_eq!(*pts.get_or_insert(yuv.pts), yuv.pts);
                    let image = frame.capture().unwrap().into_bgra();
                    assert!(image[(4, 4)][1] < 80 && image[(size[0] - 5, size[1] - 5)][1] > 160);
                    break;
                }
                Some(Frame::Pixels(_)) => panic!("expected shared CoreVideo output"),
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires bundled libmpv"]
fn software_ten_bit_keeps_precision_in_corevideo() {
    use media_output::{SharedFrame, Target};
    use video_frame::macos::Planes;
    let mut file = tempfile::Builder::new().suffix(".y4m").tempfile().unwrap();
    writeln!(file, "YUV4MPEG2 W66 H32 F24:1 Ip A1:1 C420p10").unwrap();
    for _ in 0..2 {
        file.write_all(b"FRAME\n").unwrap();
        for row in 0..48 {
            for x in 0..66 {
                let sample: u16 = if row >= 32 {
                    512
                } else if x < 33 {
                    128
                } else {
                    812
                };
                file.write_all(&sample.to_le_bytes()).unwrap();
            }
        }
    }
    let mpv = player();
    let mut renderer =
        Renderer::new(&mpv, HardwareDecode::Off, SuperResolution::Off, Some(&Target::CoreVideo))
            .unwrap();
    load(&mpv, file.path());
    let start = Instant::now();
    loop {
        assert!(start.elapsed() < Duration::from_secs(5));
        if let Some(frame) = renderer.frame(Some([66, 32]), 0, [66, 32], false).unwrap() {
            let Frame::Shared(SharedFrame::CoreVideo(frame), _) = frame else {
                panic!("expected CoreVideo")
            };
            assert_eq!(frame.yuv().unwrap().planes, Planes::TenBit);
            let pixels = frame.capture().unwrap().into_bgra();
            assert!(pixels[(4, 4)][1] < 80 && pixels[(60, 28)][1] > 160);
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn preparation_needs_continuous_delivery_at_a_stable_size() {
    let mut prep = PreparationState::Idle;
    let start = Instant::now();
    let target = PrepTarget {
        pipeline: Pipeline::MetalArtCnn,
        size: [1920, 1080],
    };
    assert_eq!(prep.poll_or_spawn(target, || Ok(None)).unwrap(), PrepOutcome::Pending);
    assert!(matches!(prep, PreparationState::Stabilizing { target: t, .. } if t == target));
    for ms in [0, 100, 200, 300, 400, 900, 1000, 1100, 1200, 1300] {
        prep.delivered(start + Duration::from_millis(ms), Some(30.));
        assert_eq!(prep.poll_or_spawn(target, || Ok(None)).unwrap(), PrepOutcome::Pending);
    }
    prep.delivered(start + Duration::from_millis(1400), Some(30.));
    assert_eq!(prep.poll_or_spawn(target, || Ok(None)).unwrap(), PrepOutcome::Immediate);
    assert!(matches!(prep, PreparationState::Idle));

    let resized = PrepTarget {
        pipeline: Pipeline::MetalArtCnn,
        size: [2560, 1440],
    };
    assert_eq!(prep.poll_or_spawn(resized, || Ok(None)).unwrap(), PrepOutcome::Pending);
    assert_eq!(prep.poll_or_spawn(target, || Ok(None)).unwrap(), PrepOutcome::Pending);
    for ms in [1500, 2000] {
        prep.delivered(start + Duration::from_millis(ms), Some(2.));
    }
    assert_eq!(prep.poll_or_spawn(target, || Ok(None)).unwrap(), PrepOutcome::Immediate);

    let other = PrepTarget {
        pipeline: Pipeline::MetalFsrcnnx,
        size: [1920, 1080],
    };
    assert_eq!(prep.poll_or_spawn(other, || Ok(None)).unwrap(), PrepOutcome::Pending);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn preparation_state_transitions_through_running_cancelling_and_ready() {
    use std::sync::mpsc;

    let mut prep = PreparationState::Idle;
    let start = Instant::now();
    let target_a = PrepTarget {
        pipeline: Pipeline::Preset(SuperResolution::Fsr),
        size: [1920, 1080],
    };
    let target_b = PrepTarget {
        pipeline: Pipeline::Preset(SuperResolution::Anime4kS),
        size: [1920, 1080],
    };

    assert_eq!(prep.poll_or_spawn(target_a, || unreachable!()).unwrap(), PrepOutcome::Pending);
    for ms in [0, 100, 200, 300, 400, 500] {
        prep.delivered(start + Duration::from_millis(ms), Some(30.));
    }

    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let outcome = prep
        .poll_or_spawn(target_a, || {
            let handle = thread::spawn(move || {
                let _ = gate_rx.recv();
                let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
                Ok(Prepared { directory, paths: Vec::new() })
            });
            Ok(Some(handle))
        })
        .unwrap();
    assert_eq!(outcome, PrepOutcome::Pending);
    assert!(matches!(prep, PreparationState::Running { target, .. } if target == target_a));

    assert_eq!(prep.poll_or_spawn(target_b, || unreachable!()).unwrap(), PrepOutcome::Pending);
    assert!(
        matches!(prep, PreparationState::Cancelling { next: Some((target, _)), .. } if target == target_b)
    );

    for ms in [600, 700, 800, 900, 1000, 1100] {
        prep.delivered(start + Duration::from_millis(ms), Some(30.));
    }
    drop(gate_tx);

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut spawned_b = false;
    while Instant::now() < deadline {
        let outcome = prep
            .poll_or_spawn(target_b, || {
                spawned_b = true;
                let handle = thread::spawn(move || {
                    let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
                    Ok(Prepared { directory, paths: Vec::new() })
                });
                Ok(Some(handle))
            })
            .unwrap();
        if spawned_b {
            assert_eq!(outcome, PrepOutcome::Pending);
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(spawned_b);
    assert!(matches!(prep, PreparationState::Running { target, .. } if target == target_b));

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let outcome = prep.poll_or_spawn(target_b, || unreachable!()).unwrap();
        if outcome == PrepOutcome::Ready {
            break;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(1));
    }
    assert!(matches!(prep, PreparationState::Ready { target, .. } if target == target_b));
    assert!(prep.take_ready().is_some());
    assert!(matches!(prep, PreparationState::Idle));
}

#[test]
fn enhancement_phase_downgrade_and_request_maintain_consistent_status() {
    let mut state = SuperResolutionState::new(SuperResolution::Anime4kM, true, false);
    assert_eq!(state.status().state, EnhancementState::Pending);
    assert_eq!(state.status().selected, SuperResolution::Anime4kM);
    assert_eq!(state.status().pipeline, None);
    assert!(!state.has_active_pipeline());

    state.phase = EnhancementPhase::Active {
        selected: SuperResolution::Anime4kM,
        mode: ActiveMode::Submitted {
            pipeline: Pipeline::Anime4kMCfl,
            resource_size: Some([640, 360]),
        },
        basic_only: false,
    };
    assert_eq!(state.status().state, EnhancementState::Submitted);
    assert_eq!(state.status().pipeline, Some(Pipeline::Anime4kMCfl));
    assert!(state.active());

    state.downgrade();
    assert_eq!(state.status().state, EnhancementState::Pending);
    assert_eq!(state.status().selected, SuperResolution::Anime4kS);
    assert_eq!(state.status().requested, SuperResolution::Anime4kM);
    assert_eq!(state.status().pipeline, None);
    assert!(!state.active());
    assert!(state.has_unapplied_change());

    state.downgrade();
    assert_eq!(state.status().state, EnhancementState::Off);
    assert_eq!(state.status().selected, SuperResolution::Off);
    assert_eq!(state.status().pipeline, None);
    assert!(state.has_unapplied_change());

    let unavailable = SuperResolutionState::new(SuperResolution::Fsr, false, false);
    assert_eq!(unavailable.status().state, EnhancementState::Unavailable);
    assert_eq!(unavailable.status().pipeline, None);
}

#[test]
fn output_color_state_reconciles_after_partial_failure() {
    use video_frame::{Presentation, VideoRange};

    let mut color = OutputColorState::default();
    let pq_presentation = Presentation { range: VideoRange::Pq, ..Default::default() };
    let sdr_presentation = Presentation { range: VideoRange::Sdr, ..Default::default() };

    let err = color
        .apply_with(pq_presentation, FrameBackend::DmaBuf, |pq| {
            assert!(pq);
            Err("target-trc failed".into())
        })
        .unwrap_err();
    assert!(err.contains("target-trc"));
    assert_eq!(color.target, ColorTarget::Unknown);

    let mut called = None;
    let changed = color
        .apply_with(sdr_presentation, FrameBackend::DmaBuf, |pq| {
            called = Some(pq);
            Ok(())
        })
        .unwrap();
    assert_eq!(called, Some(false));
    assert!(changed);
    assert_eq!(color.target, ColorTarget::Auto);

    let mut called_again = false;
    let changed_again = color
        .apply_with(sdr_presentation, FrameBackend::DmaBuf, |_| {
            called_again = true;
            Ok(())
        })
        .unwrap();
    assert!(!called_again);
    assert!(!changed_again);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires bundled libmpv and Metal"]
fn over_budget_probe_downgrades_before_presenting_any_enhanced_frame() {
    use SuperResolution::*;
    let mpv = player();
    let mut renderer = gpu_renderer(&mpv, ArtCnnC4F16);
    let source = [320, 180];
    let target = [640, 360];
    let file = clip(&GrayImage::from_pixel(640, 360, Luma([128])), 3);
    load(&mpv, file.path());
    renderer.super_resolution.progressive = true;
    renderer.super_resolution.fps = Some(1_000_000.);
    let start = Instant::now();
    let mut delivered = false;
    while renderer.enhancement().selected == ArtCnnC4F16 {
        if let Some(frame) = renderer.frame(Some(source), 0, target, false).unwrap() {
            let Frame::Shared(frame, _) = frame else {
                panic!("expected shared output")
            };
            assert_eq!(frame.size(), source);
            delivered = true;
            for ms in [0, 100, 200, 300, 400, 500] {
                renderer.super_resolution.delivered(start + Duration::from_millis(ms));
            }
        }
        assert!(renderer.enhancement().pipeline.is_none());
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(1));
    }
    assert!(delivered);
    assert_eq!(renderer.enhancement().requested, ArtCnnC4F16);
    assert_eq!(renderer.enhancement().selected, Fsrcnnx);
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires Vulkan with RGBA16F support"]
fn linux_auto_shader_buffers_match_rgba16f() {
    let mut video = tempfile::Builder::new().suffix(".mp4").tempfile().unwrap();
    video.write_all(include_bytes!("bt709.mp4")).unwrap();
    let render = |format: &str| {
        let mpv = player();
        mpv.set_property("fbo-format", format).unwrap();
        let mut renderer = gpu_renderer(&mpv, SuperResolution::ArtCnnC4F16);
        load(&mpv, video.path());
        let (image, _) = draw(&mut renderer, [1280, 720]);
        assert_eq!(renderer.enhancement().state, EnhancementState::Submitted);
        image
    };
    assert!(render("auto") == render("rgba16f"));
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires Vulkan DMA-BUF and VA-API"]
fn linux_vaapi_decoded_exports_dmabuf_with_sync_fd_and_switches_to_processed() {
    use media_output::{SharedFrame, Target};
    use video_frame::linux::DecodedSourceKind;
    let render_node = std::env::var_os("GILIGILI_TEST_RENDER_NODE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/dev/dri/renderD128".into());
    let target = Target::DmaBuf(video_frame::linux::Target {
        render_node,
        device_uuid: [0; 16],
        vendor_id: 0,
        hdr: false,
        direct_yuv: true,
        ten_bit_yuv: true,
        opaque_fd: true,
        rgba16f: true,
        export_sync_fd: true,
    });
    let mut video = tempfile::Builder::new().suffix(".mp4").tempfile().unwrap();
    video.write_all(include_bytes!("bt709.mp4")).unwrap();
    let mpv = player();
    let mut renderer =
        Renderer::new(&mpv, HardwareDecode::Auto, SuperResolution::Off, Some(&target)).unwrap();
    load(&mpv, video.path());
    for mode in [SuperResolution::Off, SuperResolution::Fsr, SuperResolution::Off] {
        renderer.set_super_resolution(mode);
        renderer.redraw();
        let start = Instant::now();
        let frame = loop {
            assert!(start.elapsed() < Duration::from_secs(5));
            if let Some(Frame::Shared(frame, _)) =
                renderer.frame(Some([640, 360]), 0, [1280, 720], false).unwrap()
            {
                break frame;
            }
            thread::sleep(Duration::from_millis(1));
        };
        match &frame {
            SharedFrame::Decoded(f) => {
                assert_eq!(mode, SuperResolution::Off);
                assert_eq!(mpv.get_property::<String>("hwdec-current").unwrap(), "vaapi");
                let Some(DecodedSourceKind::DmaBuf(surface)) = f.source.source() else {
                    panic!("expected VA-API DMA-BUF decoded frame");
                };
                assert!(surface.surface_id > 0);
                assert!(!surface.objects.is_empty());
                assert!(surface.planes.len() >= 2);
                assert!(f.ready.is_some());
            }
            SharedFrame::DmaBuf(f) => {
                assert_eq!(mode, SuperResolution::Fsr);
                assert!(f.ready.is_some());
                assert!(f.buffer.slot_id > 0);
            }
        }
        let image = renderer.capture(&frame).unwrap().into_bgra();
        assert!(image.width() > 0 && image.height() > 0);
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires Vulkan DMA-BUF"]
fn linux_software_yuv_switches_between_decoded_and_processed_without_changing_levels() {
    use media_output::{SharedFrame, Target};
    use video_frame::{linux::DecodedSourceKind, yuv::Planes};
    for (format, depth) in [("420jpeg", Planes::Yuv420p), ("420p10", Planes::Yuv420p10)] {
        let mut file = tempfile::Builder::new().suffix(".y4m").tempfile().unwrap();
        writeln!(file, "YUV4MPEG2 W128 H64 F24:1 Ip A1:1 C{format}").unwrap();
        for _ in 0..2 {
            file.write_all(b"FRAME\n").unwrap();
            for row in 0..96 {
                for x in 0..128 {
                    let code = if row >= 64 {
                        128u8
                    } else if x < 64 {
                        48
                    } else {
                        192
                    };
                    if depth == Planes::Yuv420p {
                        file.write_all(&[code]).unwrap();
                    } else {
                        file.write_all(&(u16::from(code) << 2).to_le_bytes()).unwrap();
                    }
                }
            }
        }
        let render_node = std::env::var_os("GILIGILI_TEST_RENDER_NODE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| "/dev/dri/renderD128".into());
        let target = Target::DmaBuf(video_frame::linux::Target {
            render_node,
            device_uuid: [0; 16],
            vendor_id: 0,
            hdr: false,
            direct_yuv: true,
            ten_bit_yuv: true,
            opaque_fd: true,
            rgba16f: true,
            export_sync_fd: true,
        });
        let mpv = player();
        let mut renderer =
            Renderer::new(&mpv, HardwareDecode::Off, SuperResolution::Off, Some(&target)).unwrap();
        load(&mpv, file.path());
        let mut levels = None;
        for mode in [SuperResolution::Off, SuperResolution::Fsr, SuperResolution::Off] {
            renderer.set_super_resolution(mode);
            renderer.redraw();
            let start = Instant::now();
            let frame = loop {
                assert!(start.elapsed() < Duration::from_secs(5));
                if let Some(Frame::Shared(frame, _)) =
                    renderer.frame(Some([128, 64]), 0, [256, 128], false).unwrap()
                {
                    break frame;
                }
                thread::sleep(Duration::from_millis(1));
            };
            match &frame {
                SharedFrame::Decoded(f) => {
                    assert_eq!(mode, SuperResolution::Off);
                    assert_eq!(f.yuv.planes, depth);
                    assert!(matches!(f.source.source(), Some(DecodedSourceKind::Software3Plane(_))));
                }
                SharedFrame::DmaBuf(_) => assert_eq!(mode, SuperResolution::Fsr),
            }
            let image = renderer.capture(&frame).unwrap().into_bgra();
            let samples = [image[(12, 12)][1], image[(image.width() - 12, 12)][1]];
            assert!(samples[0] < 60 && samples[1] > 180, "{samples:?}");
            let expected = *levels.get_or_insert(samples);
            assert!(
                samples.into_iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 3),
                "{samples:?} vs {expected:?}"
            );
        }
    }
}
