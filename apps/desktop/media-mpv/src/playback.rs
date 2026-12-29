mod interpolation;
mod library;
mod renderer;
mod session;
mod software;
#[cfg(test)]
mod tests;
mod video;

use std::{
    cell::Cell,
    io::{self, Write},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use libmpv2::{Mpv, MpvInitializer};
use media_core::{
    playback::{Mode, OutputOptions, StartupStage, StartupTrace, SubtitleFile, VideoCommand},
    source::{RelayFactory, Source},
};
#[cfg(any(test, target_os = "macos"))]
use media_mpv::read_flag;
use media_mpv::{diagnostics, dimensions, wake};
use media_output::{Backend, Command, Frame, Options, OutputGate, Player, Reporter, Target, Updates};

use library::load_library;
use renderer::Renderer;
use session::{SessionSlot, Sessions};
use video::DesktopVideo;

const VIDEO_RENDER_LEAD: Duration = Duration::from_millis(30);
const PREVIEW_READ_AHEAD: Duration = Duration::from_secs(3);
type ComponentDownload = dyn Fn(&str, &str) -> Result<Box<dyn io::Read>, String> + Send + Sync;

#[derive(Default)]
pub struct MpvBackend {
    relay: Option<RelayFactory>,
    component_download: Option<Box<ComponentDownload>>,
    sessions: Sessions,
    previews: Sessions,
    #[cfg(test)]
    hidden_disable_delay: Option<Duration>,
}

type Job = media_mpv::Job<Target, Frame, media_output::Capture>;

#[derive(Clone)]
struct WorkerConfig {
    mode: Mode,
    output: OutputOptions,
    target: Option<Target>,
    user_agent: &'static str,
    online: bool,
    preview: bool,
    trace: Option<StartupTrace>,
    #[cfg(test)]
    hidden_disable_delay: Option<Duration>,
}

impl WorkerConfig {
    fn online(options: &Options, user_agent: &'static str) -> Self {
        Self {
            mode: options.mode,
            output: options.output,
            target: options.target.clone(),
            user_agent,
            online: true,
            preview: false,
            trace: options.startup_trace,
            #[cfg(test)]
            hidden_disable_delay: None,
        }
    }

    fn reusable(&self) -> bool {
        #[cfg(windows)]
        if self.target.is_some() {
            return false;
        }
        matches!(self.mode, Mode::Video | Mode::Audio) && !self.preview
    }

    fn compatible(&self, other: &Self) -> bool {
        self.reusable()
            && other.reusable()
            && self.online == other.online
            && self.output.hardware == other.output.hardware
            && self.output.hardware_frames == other.output.hardware_frames
            && self.output.render_precision == other.output.render_precision
            && self.output.buffer == other.output.buffer
            && self.output.volume.limit == other.output.volume.limit
            && self.user_agent == other.user_agent
            && match (&self.target, &other.target) {
                (None, None) => true,
                #[cfg(target_os = "macos")]
                (Some(Target::CoreVideo), Some(Target::CoreVideo)) => true,
                #[cfg(target_os = "linux")]
                (Some(Target::DmaBuf(left)), Some(Target::DmaBuf(right))) => {
                    left.render_node == right.render_node
                        && left.device_uuid == right.device_uuid
                        && left.hdr == right.hdr
                        && left.direct_yuv == right.direct_yuv
                }
                _ => false,
            }
    }
}

struct MpvPlayer {
    reporter: Arc<Reporter>,
    commands: mpsc::Sender<Command>,
    can_switch: bool,
    allow_interpolation: bool,
    gate: OutputGate,
    viewport: Cell<[u32; 2]>,
    worker: thread::Thread,
    session: Arc<SessionSlot>,
}

impl MpvBackend {
    pub fn with_component_download(
        mut self,
        download: impl Fn(&str, &str) -> Result<Box<dyn io::Read>, String> + Send + Sync + 'static,
    ) -> Self {
        self.component_download = Some(Box::new(download));
        self
    }

    pub fn with_relay(mut self, factory: RelayFactory) -> Self {
        self.relay = Some(factory);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_hidden_disable_delay(mut self, delay: Duration) -> Self {
        self.hidden_disable_delay = Some(delay);
        self
    }

    fn start_in(
        &self,
        preview: bool,
        media: Source,
        title: String,
        mut options: Options,
        user_agent: &'static str,
    ) -> io::Result<(Box<dyn Player>, Updates)> {
        if let Some(trace) = options.startup_trace {
            trace.mark(StartupStage::BackendStarted);
        }
        let allow_interpolation = !preview && options.mode == Mode::Video;
        if !allow_interpolation {
            options.output.interpolation = Default::default();
        }
        let (commands, receiver) = mpsc::channel();
        let (mut updates, reporter) = Updates::channel();
        let gate = OutputGate::default();
        reporter.begin_attempt();
        let reporter = Arc::new(reporter);
        let initial_read_ahead = (preview && options.start.paused).then_some(PREVIEW_READ_AHEAD);
        let config = WorkerConfig {
            online: matches!(media, Source::Online(_)),
            preview,
            #[cfg(test)]
            hidden_disable_delay: self.hidden_disable_delay,
            ..WorkerConfig::online(&options, user_agent)
        };
        let can_switch = !preview && options.mode == Mode::Video && media.can_switch_audio_only();
        let sessions = if preview { &self.previews } else { &self.sessions };
        let slot = sessions.get(options.window_id);
        let worker = slot.dispatch(
            config,
            Some(Job {
                relay: self
                    .relay
                    .filter(|_| !preview && !matches!(options.mode, Mode::Live { .. })),
                media,
                options,
                initial_read_ahead,
                title,
                reporter: reporter.clone(),
                commands: receiver,
                gate: gate.clone(),
            }),
        )?;
        updates.wake_worker_on_close(worker.clone());
        gate.wake_worker_on_change(worker.clone());
        Ok((
            Box::new(MpvPlayer {
                reporter,
                commands,
                can_switch,
                allow_interpolation,
                gate,
                viewport: Cell::default(),
                worker,
                session: slot,
            }),
            updates,
        ))
    }
}

impl Backend for MpvBackend {
    fn interpolation_components(
        &self,
        action: media_core::playback::interpolation::ComponentAction,
    ) -> Result<media_core::playback::interpolation::Components, String> {
        interpolation::components(action, self.component_download.as_deref())
    }

    fn warm_up(&self) -> io::Result<()> {
        load_library()
    }

    fn prepare_video(&self, options: Options, user_agent: &'static str) -> io::Result<()> {
        let config = WorkerConfig::online(&options, user_agent);
        if config.reusable() {
            self.sessions.get(options.window_id).dispatch(config, None)?;
        }
        Ok(())
    }

    fn start(
        &self,
        media: Source,
        title: String,
        options: Options,
        user_agent: &'static str,
    ) -> io::Result<(Box<dyn Player>, Updates)> {
        self.start_in(false, media, title, options, user_agent)
    }

    fn start_preview(
        &self,
        media: Source,
        title: String,
        options: Options,
        user_agent: &'static str,
    ) -> io::Result<(Box<dyn Player>, Updates)> {
        self.start_in(true, media, title, options, user_agent)
    }

    fn prepare_vtt(&self, text: &str) -> io::Result<SubtitleFile> {
        let mut file = tempfile::Builder::new().suffix(".vtt").tempfile()?;
        file.write_all(text.as_bytes())?;
        Ok(SubtitleFile::Vtt(Arc::new(file.into_temp_path())))
    }

    fn wait_for_stopped_players(&self) {
        self.sessions.wait_for_stopped();
        self.previews.wait_for_stopped();
    }
}

impl MpvPlayer {
    fn enqueue(&self, command: Command) -> bool {
        if matches!(command, Command::SetAudioOnly(_)) && (!self.can_switch || !self.is_running())
            || matches!(command, Command::Video(VideoCommand::SetInterpolation(_)))
                && !self.allow_interpolation
            || self.commands.send(command).is_err()
        {
            return false;
        }
        self.worker.unpark();
        true
    }
}

impl Player for MpvPlayer {
    fn switch_audio_only(&self, enabled: bool) -> bool {
        self.enqueue(Command::SetAudioOnly(enabled))
    }

    fn is_running(&self) -> bool {
        self.session.is_running(&self.reporter)
    }

    fn output_gate(&self) -> OutputGate {
        self.gate.clone()
    }

    fn send(&self, command: Command) {
        self.enqueue(command);
    }

    fn resize(&self, width: f32, height: f32, scale: f32) {
        let size = [width, height].map(|side| (side * scale).ceil().max(1.) as u32);
        if self.viewport.replace(size) != size {
            self.send(Command::Video(VideoCommand::Resize(size)));
        }
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.session.stop(&self.reporter);
    }
}

fn run(slot: &SessionSlot, config: WorkerConfig) -> Result<(), String> {
    let reusable = config.reusable();
    let WorkerConfig {
        mode,
        output,
        target,
        user_agent,
        online,
        trace: startup_trace,
        #[cfg(test)]
        hidden_disable_delay,
        ..
    } = config;
    if let Some(trace) = startup_trace {
        trace.mark(StartupStage::WorkerStarted);
    }
    let audio_only = mode.audio_only();
    let live = matches!(mode, Mode::Live { .. });
    if let Some(trace) = startup_trace {
        trace.mark(StartupStage::MpvConfigStarted);
    }
    let mut collect = CollectAfterPlayback::default();
    let (mpv, configured) = initialize_mpv(|init| {
        media_mpv::configure(&init, &output, user_agent, online, live, 0.)?;
        if live && audio_only {
            init.set_option("vid", "no")?;
        } else {
            init.set_property("vo", "libmpv")?;
            init.set_option("hwdec-codecs", "all")?;
        }
        #[cfg(target_os = "macos")]
        if online {
            if let Some(file) = ["SSL_CERT_FILE", "CURL_CA_BUNDLE"]
                .into_iter()
                .filter_map(|key| std::env::var(key).ok())
                .find(|path| !path.is_empty())
            {
                init.set_option("tls-ca-file", file.as_str())?;
            } else if std::env::var_os("SSL_CERT_DIR").is_none()
                && std::path::Path::new("/etc/ssl/cert.pem").is_file()
            {
                init.set_option("tls-ca-file", "/etc/ssl/cert.pem")?;
            }
        }
        #[cfg(all(test, not(windows)))]
        if let Some(ca) = tests::network::TEST_CA.get() {
            init.set_option("tls-ca-file", ca.as_str())?;
        }
        if !live || !audio_only {
            let lead = VIDEO_RENDER_LEAD;
            #[cfg(target_os = "macos")]
            let lead = if matches!(target, Some(Target::CoreVideo))
                && output.hardware == media_core::playback::HardwareDecode::Auto
            {
                Duration::from_millis(8)
            } else {
                lead
            };
            init.set_option("video-timing-offset", lead.as_secs_f64())?;
        }
        Ok(())
    })?;
    collect.initialized = true;
    configured.map_err(|error| format!("无法启动播放器（{error}）。"))?;
    if let Some(trace) = startup_trace {
        trace.mark(StartupStage::MpvConfigured);
    }
    let mut session = media_mpv::Session::new(&mpv, 0.)?;
    #[cfg(test)]
    if let Some(delay) = hidden_disable_delay {
        session.set_hidden_disable_delay(delay);
    }
    let mut renderer = (!audio_only)
        .then(|| Renderer::new(&mpv, output.hardware, output.super_resolution, target.as_ref()))
        .transpose()
        .map_err(|error| format!("无法初始化视频画面（{error}）。"))?;
    if renderer.is_some()
        && let Some(trace) = startup_trace
    {
        trace.mark(StartupStage::RendererReady);
    }

    let mut replacement = None;
    while let Some(job) = replacement.take().or_else(|| slot.next()) {
        let mut inactive = None;
        let renderer = if job.options.mode.audio_only() {
            &mut inactive
        } else {
            &mut renderer
        };
        let gain = if job.options.output.volume.balance {
            job.media.volume_gain()
        } else {
            0.
        };
        session.set_gain(gain);
        session.play(job, |options, wake| {
            if !options.mode.audio_only() && renderer.is_none() {
                *renderer = Some(Renderer::new(
                    &mpv,
                    output.hardware,
                    output.super_resolution,
                    target.as_ref(),
                )?);
            }
            Ok(DesktopVideo::new(&mpv, renderer, wake, options))
        })?;
        #[cfg(test)]
        slot.record_last_gain(match mpv.get_property::<f64>("volume-gain") {
            Ok(gain) => Some(session::RecordedGain::Property(gain)),
            Err(libmpv2::Error::Raw(libmpv2::mpv_error::PropertyNotFound)) => {
                mpv.get_property::<String>("af").ok().map(session::RecordedGain::Filter)
            }
            Err(_) => None,
        });
        if !reusable {
            break;
        }
        replacement = slot.take_mode_switch();
        if replacement.is_none() {
            mpv.command("stop", &[]).map_err(|error| error.to_string())?;
        }
        if let Some(renderer) = renderer {
            renderer.set_wake(None);
            renderer.trim();
            renderer.advance_frame()?;
        }
        while mpv.wait_event(0.).is_some() {}
    }
    Ok(())
}

fn initialize_mpv(
    configure: impl FnOnce(MpvInitializer) -> libmpv2::Result<()>,
) -> Result<(Mpv, libmpv2::Result<()>), String> {
    load_library().map_err(|error| format!("无法加载播放器：{error}"))?;
    let mut configured = Ok(());
    let mpv = Mpv::with_initializer(|init| {
        #[cfg(test)]
        init.set_option("ao", "null")?;
        #[cfg(all(feature = "playback-test", not(test)))]
        if std::env::var_os("GILIGILI_PLAYBACK_WORKER").is_some() {
            init.set_option("ao", "null")?;
            #[cfg(target_os = "macos")]
            if let Some(root) = std::env::var_os("GILIGILI_PLAYBACK_OUTPUT") {
                let path = std::path::PathBuf::from(root).join("audio.wav");
                init.set_option("ao", "pcm")?;
                init.set_option("ao-pcm-file", path.to_string_lossy().as_ref())?;
            }
        }
        configured = configure(init);
        Ok(())
    })
    .map_err(|error| format!("无法启动播放器（{error}）。"))?;
    Ok((mpv, configured))
}

#[derive(Default)]
struct CollectAfterPlayback {
    initialized: bool,
}

impl Drop for CollectAfterPlayback {
    fn drop(&mut self) {
        if self.initialized {
            memory_allocator::collect();
        }
    }
}
