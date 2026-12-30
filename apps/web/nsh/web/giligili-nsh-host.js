const STORAGE_PREFIX = "nsh:io.github.giligili.web:";
const IDB_NAME = "giligili-nsh-web";
const IDB_STORE = "kv";

export async function checkNshCapability() {
  const wasm =
    typeof WebAssembly === "object" &&
    typeof WebAssembly.instantiate === "function";
  return {
    ok: wasm,
    wasm,
    requiresWebGpu: false,
    reason: wasm ? undefined : "当前浏览器未启用 WebAssembly",
  };
}

function openIdb() {
  return new Promise((resolve) => {
    if (typeof indexedDB === "undefined") {
      resolve(null);
      return;
    }
    try {
      const req = indexedDB.open(IDB_NAME, 1);
      req.onupgradeneeded = () => {
        const db = req.result;
        if (!db.objectStoreNames.contains(IDB_STORE)) {
          db.createObjectStore(IDB_STORE);
        }
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => resolve(null);
    } catch {
      resolve(null);
    }
  });
}

async function hydrateIdbToLocalStorage(db) {
  if (!db || typeof localStorage === "undefined") return;
  await new Promise((resolve) => {
    try {
      const tx = db.transaction(IDB_STORE, "readonly");
      const store = tx.objectStore(IDB_STORE);
      const keysReq = store.getAllKeys();
      const valsReq = store.getAll();
      tx.oncomplete = () => {
        const keys = keysReq.result || [];
        const vals = valsReq.result || [];
        for (let i = 0; i < keys.length; i += 1) {
          const k = String(keys[i]);
          const fullKey = k.startsWith(STORAGE_PREFIX) ? k : `${STORAGE_PREFIX}${k}`;
          try {
            if (localStorage.getItem(fullKey) === null && typeof vals[i] === "string") {
              localStorage.setItem(fullKey, vals[i]);
            }
          } catch {}
        }
        resolve();
      };
      tx.onerror = () => resolve();
      tx.onabort = () => resolve();
    } catch {
      resolve();
    }
  });
}

function idbPut(db, key, value) {
  if (!db || !key) return;
  try {
    const tx = db.transaction(IDB_STORE, "readwrite");
    tx.objectStore(IDB_STORE).put(String(value ?? ""), String(key));
  } catch {}
}

function idbDelete(db, key) {
  if (!db || !key) return;
  try {
    const tx = db.transaction(IDB_STORE, "readwrite");
    tx.objectStore(IDB_STORE).delete(String(key));
  } catch {}
}

function normalizeDeviceKind(kind) {
  const raw = String(kind ?? "").trim().toLowerCase();
  if (raw === "phone" || raw === "mobile") return "phone";
  if (raw === "tablet" || raw === "pad") return "tablet";
  return "auto";
}

function buildEnvironmentPayload(options) {
  const mode = String(options.mode ?? "demo").trim().toLowerCase() === "live" ? "live" : "demo";
  const isLive = mode === "live";
  const deviceKind = normalizeDeviceKind(options.deviceKind);
  const mediaBaseUrl = String(
    options.mediaBaseUrl || (isLive ? "/bili-media" : "/demo-media"),
  );
  const apiBaseUrl = String(options.apiBaseUrl || "/bili-api");
  const storageScope = String(options.storageScope || mode);

  const formFactor =
    deviceKind === "phone"
      ? {
          device_kind: "phone",
          smallest_width_dp: 390.0,
          responsive_window: false,
        }
      : deviceKind === "tablet"
        ? {
            device_kind: "tablet",
            smallest_width_dp: 800.0,
            responsive_window: false,
          }
        : {
            device_kind: "handheld",
            responsive_window: true,
          };

  return {
    tv: false,
    ...formFactor,
    offline: false,
    background_download: false,
    download_notification_permission: false,
    background_audio: false,
    online_audio: true,
    system_media: false,
    audio_disconnect: false,
    playback_tuning: false,
    flv: false,
    caption_drag: true,
    clipboard: true,
    secure_storage: true,
    system_menu: false,
    card_overflow_button: true,
    pip: false,
    multi_window: false,
    can_rotate: false,
    pause_on_link_open: true,
    incoming: false,
    foreground_links: false,
    qr_scan: false,
    voice_search: false,
    screenshot: false,
    app_update: false,
    auto_update_check: false,
    update_check: false,
    fullscreen_input: false,
    cast: false,
    network_proxy: false,
    media_export: false,
    embedded_webview: false,
    error_log: false,
    clear_app_data: false,
    local_backup: isLive,
    live_card_preview: false,
    mode,
    mediaBaseUrl,
    apiBaseUrl,
    storageScope,
    theme: options.theme || undefined,
    signedIn: options.signedIn ?? !isLive,
  };
}

function detectPlayableCodecs() {
  const codecs = ["video/avc"];
  try {
    const probe = document.createElement("video");
    const can = (mime) => {
      const res = probe.canPlayType(mime);
      if (res === "probably" || res === "maybe") return true;
      return typeof MediaSource !== "undefined" &&
        typeof MediaSource.isTypeSupported === "function" &&
        MediaSource.isTypeSupported(mime);
    };
    if (can('video/mp4; codecs="hvc1.1.6.L93.B0"') || can('video/mp4; codecs="hev1.1.6.L93.B0"')) {
      codecs.push("video/hevc");
    }
    if (can('video/mp4; codecs="av01.0.05M.08"')) {
      codecs.push("video/av01");
    }
  } catch {}
  return codecs;
}

function clampRate(value) {
  const num = Number(value);
  if (!Number.isFinite(num) || num <= 0) return 1.0;
  return Math.min(4.0, Math.max(0.25, num));
}

function hashTrack(index, text, timeMs, trackCount) {
  let h = (index * 2654435761 + (timeMs | 0)) >>> 0;
  const s = String(text || "");
  for (let i = 0; i < s.length; i += 1) {
    h = ((h << 5) - h + s.charCodeAt(i)) >>> 0;
  }
  return trackCount > 0 ? h % trackCount : 0;
}

function createVideoStage(ctx, resolveUrl) {
  const root = document.createElement("div");
  root.dataset.giligiliStage = "video";
  Object.assign(root.style, {
    position: "relative",
    width: "100%",
    height: "100%",
    overflow: "hidden",
    backgroundColor: "#000",
    userSelect: "none",
  });

  const video = document.createElement("video");
  video.playsInline = true;
  video.preload = "auto";
  video.setAttribute("playsinline", "");
  video.setAttribute("webkit-playsinline", "");
  Object.assign(video.style, {
    width: "100%",
    height: "100%",
    display: "block",
    objectFit: "contain",
    backgroundColor: "#000",
    transformOrigin: "center center",
  });

  const audioEl = document.createElement("audio");
  audioEl.preload = "auto";

  const danmakuCanvas = document.createElement("canvas");
  danmakuCanvas.dataset.giligiliLayer = "danmaku";
  Object.assign(danmakuCanvas.style, {
    position: "absolute",
    inset: "0",
    width: "100%",
    height: "100%",
    pointerEvents: "none",
  });

  const subtitleWrap = document.createElement("div");
  subtitleWrap.dataset.giligiliLayer = "subtitles";
  Object.assign(subtitleWrap.style, {
    position: "absolute",
    left: "6%",
    right: "6%",
    bottom: "10%",
    display: "none",
    justifyContent: "center",
    pointerEvents: "none",
    textAlign: "center",
    zIndex: "2",
  });

  const subtitleBox = document.createElement("div");
  Object.assign(subtitleBox.style, {
    display: "inline-block",
    maxWidth: "92%",
    padding: "4px 12px",
    borderRadius: "6px",
    backgroundColor: "rgba(10, 12, 16, 0.74)",
    color: "#ffffff",
    fontSize: "15px",
    lineHeight: "1.45",
    fontWeight: "500",
    textShadow: "0 1px 2px rgba(0, 0, 0, 0.85)",
    whiteSpace: "pre-wrap",
  });
  subtitleWrap.appendChild(subtitleBox);

  root.append(video, danmakuCanvas, subtitleWrap);

  let destroyed = false;
  let sessionId = 0;
  let candidates = [];
  let audioCandidates = [];
  let candidateIndex = 0;
  let expectedMs = 0;
  let initialPositionMs = 0;
  let pendingInitialSeek = false;
  let requestedPlaying = false;
  let baseRate = 1.0;
  let holdRate = 0;
  let volumeLevel = 1.0;
  let isMuted = false;
  let released = false;
  let lastError = null;
  let firstFrameAt = 0;
  let syntheticFrames = 0;
  let danmakuEnabled = true;
  let subtitlesEnabled = true;
  let timeline = null;
  let liveArrivalBaseMs = 0;
  let captionLayout = null;
  let rafId = 0;
  let statusTimer = 0;

  const canvas2d = danmakuCanvas.getContext("2d");

  function activeRate() {
    return holdRate > 0 ? holdRate : baseRate;
  }

  function currentPositionMs() {
    const sec = Number(video.currentTime);
    if (!Number.isFinite(sec) || sec < 0) return initialPositionMs;
    return Math.round(sec * 1000);
  }

  function currentDurationMs() {
    const dur = Number(video.duration);
    if (Number.isFinite(dur) && dur > 0) {
      return Math.round(dur * 1000);
    }
    return expectedMs;
  }

  function currentBufferedMs() {
    try {
      const ranges = video.buffered;
      if (!ranges || ranges.length === 0) return 0;
      const now = video.currentTime || 0;
      for (let i = 0; i < ranges.length; i += 1) {
        const start = ranges.start(i);
        const end = ranges.end(i);
        if (now >= start - 0.5 && now <= end + 0.5) {
          return Math.round(end * 1000);
        }
      }
      return Math.round(ranges.end(ranges.length - 1) * 1000);
    } catch {
      return 0;
    }
  }

  function currentPhase() {
    if (lastError) return "error";
    if (released) return "paused";
    if (video.ended) return "ended";
    if (video.readyState < 2) {
      return candidates.length > 0 ? "loading" : "paused";
    }
    if (!video.paused) {
      return "ready";
    }
    return "paused";
  }

  function renderedFrameCount() {
    try {
      if (typeof video.getVideoPlaybackQuality === "function") {
        const q = video.getVideoPlaybackQuality();
        if (q && q.totalVideoFrames > 0) {
          return q.totalVideoFrames;
        }
      }
    } catch {}
    return syntheticFrames;
  }

  function droppedFrameCount() {
    try {
      if (typeof video.getVideoPlaybackQuality === "function") {
        const q = video.getVideoPlaybackQuality();
        if (q && q.droppedVideoFrames > 0) {
          return q.droppedVideoFrames;
        }
      }
    } catch {}
    return 0;
  }

  function emitStatus(overridePhase) {
    if (destroyed || !sessionId) return;
    const ready = video.readyState >= 2;
    if (ready && firstFrameAt === 0) {
      firstFrameAt = Math.max(1, Math.round(performance.now()));
    }
    const phase = overridePhase || currentPhase();
    const isPlaying = phase === "ready" && !video.paused && !video.ended;
    if (isPlaying) {
      syntheticFrames += 1;
    }
    ctx.emit("status", {
      id: sessionId,
      phase,
      state: phase,
      foreground: true,
      requested: requestedPlaying,
      videoFailure: Boolean(lastError),
      errorCategory: lastError ? "io" : "",
      systemLight: null,
      firstFrame: ready,
      audioReady: ready,
      backgroundAudio: false,
      firstFrameMs: firstFrameAt,
      playing: isPlaying,
      positionMs: currentPositionMs(),
      externalSeekRevision: 0,
      bufferedMs: currentBufferedMs(),
      durationMs: currentDurationMs(),
      speed: activeRate(),
      width: video.videoWidth || 960,
      height: video.videoHeight || 540,
      pixelRatio: 1.0,
      decoder: "HTMLVideoElement",
      renderedFrames: renderedFrameCount(),
      droppedFrames: droppedFrameCount(),
      candidate: candidateIndex,
      released,
      error: lastError,
    });
  }

  function syncAudioTrack(forceSeek = false) {
    if (!audioEl.src) return;
    audioEl.playbackRate = activeRate();
    audioEl.muted = isMuted || volumeLevel <= 0;
    audioEl.volume = Math.min(1, Math.max(0, volumeLevel));
    if (forceSeek || Math.abs((audioEl.currentTime || 0) - (video.currentTime || 0)) > 0.35) {
      try {
        audioEl.currentTime = video.currentTime || 0;
      } catch {}
    }
  }

  async function playMedia() {
    if (destroyed || candidates.length === 0) return;
    lastError = null;
    video.playbackRate = activeRate();
    video.volume = Math.min(1, Math.max(0, volumeLevel));
    video.muted = isMuted || volumeLevel <= 0;
    try {
      await video.play();
      if (audioEl.src) {
        syncAudioTrack(true);
        audioEl.play().catch(() => {});
      }
      emitStatus();
    } catch (err) {
      if (err && (err.name === "NotAllowedError" || err.name === "AbortError")) {
        if (err.name === "NotAllowedError" && !video.muted) {
          video.muted = true;
          try {
            await video.play();
            emitStatus();
            return;
          } catch {}
        }
        emitStatus();
        return;
      }
      handleMediaFailure(String(err?.message ?? err));
    }
  }

  function handleMediaFailure(reason) {
    if (destroyed) return;
    if (candidateIndex + 1 < candidates.length) {
      candidateIndex += 1;
      loadCandidate(candidateIndex);
      return;
    }
    lastError = reason || "媒体流加载失败";
    emitStatus("error");
  }

  function loadCandidate(index) {
    const rawUrl = candidates[index];
    if (!rawUrl) {
      lastError = "未提供可播放的视频地址";
      emitStatus("error");
      return;
    }
    lastError = null;
    released = false;
    firstFrameAt = 0;
    const resolved = resolveUrl(rawUrl);
    video.src = resolved;
    video.playbackRate = activeRate();
    video.volume = Math.min(1, Math.max(0, volumeLevel));
    video.muted = isMuted || volumeLevel <= 0;
    video.load();

    const rawAudio = audioCandidates[0];
    if (rawAudio) {
      audioEl.src = resolveUrl(rawAudio);
      audioEl.load();
    } else if (audioEl.src) {
      audioEl.pause();
      audioEl.removeAttribute("src");
    }
    emitStatus("loading");
  }

  function renderSubtitles(posMs) {
    if (!subtitlesEnabled || !timeline || !Array.isArray(timeline.subtitles) || timeline.subtitles.length === 0) {
      subtitleWrap.style.display = "none";
      return;
    }
    const active = [];
    for (let i = 0; i < timeline.subtitles.length; i += 1) {
      const cue = timeline.subtitles[i];
      if (posMs >= cue.startMs && posMs < cue.endMs && cue.text) {
        active.push(cue.text);
      }
    }
    if (active.length === 0) {
      subtitleWrap.style.display = "none";
      return;
    }
    const scale = Number(timeline.captionScale) || 1.0;
    subtitleBox.style.fontSize = `${Math.round(15 * scale)}px`;
    if (captionLayout && typeof captionLayout.bottom === "number") {
      subtitleWrap.style.bottom = `${Math.max(12, Math.round(captionLayout.bottom + 14))}px`;
    } else {
      subtitleWrap.style.bottom = "10%";
    }
    subtitleBox.textContent = active.join("\n");
    subtitleWrap.style.display = "flex";
  }

  function renderDanmaku(posMs) {
    if (!canvas2d) return;
    const rect = root.getBoundingClientRect();
    const cssW = Math.max(1, Math.round(rect.width || root.clientWidth || 640));
    const cssH = Math.max(1, Math.round(rect.height || root.clientHeight || 360));
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    const targetW = Math.round(cssW * dpr);
    const targetH = Math.round(cssH * dpr);
    if (danmakuCanvas.width !== targetW || danmakuCanvas.height !== targetH) {
      danmakuCanvas.width = targetW;
      danmakuCanvas.height = targetH;
    }
    canvas2d.setTransform(dpr, 0, 0, dpr, 0, 0);
    canvas2d.clearRect(0, 0, cssW, cssH);

    if (!danmakuEnabled || !timeline || !Array.isArray(timeline.danmaku) || timeline.danmaku.length === 0) {
      return;
    }

    const style = timeline.style || {};
    const fontScale = Number(style.scale) || 1.0;
    const basePx = Math.max(13, Math.min(26, Math.round((cssH < 260 ? 15 : 18) * fontScale)));
    const weight = Number(style.weight) || 600;
    const lineRatio = Number(style.lineHeight) || 1.35;
    const lineStep = Math.max(18, Math.round(basePx * lineRatio));
    const areaFrac = Math.min(1.0, Math.max(0.2, Number(style.area) || 0.75));
    const maxTracks = Math.max(2, Math.floor((cssH * areaFrac - 12) / lineStep));
    const scrollDuration = Math.max(3500, Number(style.scrollMs) || 7500);
    const fixedDuration = Math.max(2000, Number(style.fixedMs) || 4000);
    const alpha = Math.min(1, Math.max(0.15, Number(style.opacity) || 0.9));

    canvas2d.save();
    canvas2d.globalAlpha = alpha;
    canvas2d.textBaseline = "top";
    canvas2d.lineJoin = "round";
    canvas2d.miterLimit = 2;
    canvas2d.font = `${weight} ${basePx}px "Noto Sans CJK SC", "PingFang SC", "Microsoft YaHei", system-ui, sans-serif`;

    const isLiveTimeline = Boolean(timeline.live);
    const nowClock = isLiveTimeline ? performance.now() - liveArrivalBaseMs : posMs;
    const items = timeline.danmaku;

    for (let i = 0; i < items.length; i += 1) {
      const item = items[i];
      const text = String(item.text || "").trim();
      if (!text) continue;
      const startMs = isLiveTimeline ? (i * 650) : Number(item.timeMs || 0);
      const mode = String(item.mode || "scroll");
      const fillHex =
        typeof item.color === "number" && Number.isFinite(item.color)
          ? `#${(item.color & 0xffffff).toString(16).padStart(6, "0")}`
          : typeof item.color === "string" && item.color.trim()
            ? item.color.trim()
            : "#ffffff";

      if (mode === "advanced" && item.advanced) {
        const adv = item.advanced;
        const dur = Math.max(500, Number(adv.durationMs) || 4500);
        const elapsed = nowClock - startMs;
        if (elapsed < 0 || elapsed > dur) continue;
        const delay = Math.max(0, Number(adv.delayMs ?? adv.motionDelayMs) || 0);
        const moveDur = Math.max(1, Number(adv.travelMs ?? adv.motionMs) || (dur - delay));
        const t = elapsed <= delay ? 0 : Math.min(1, (elapsed - delay) / moveDur);
        const traj = adv.trajectory || adv;
        let px = cssW * 0.5;
        let py = cssH * 0.5;
        if (Array.isArray(traj.points) && traj.points.length > 0) {
          const idx = Math.min(traj.points.length - 1, Math.floor(t * (traj.points.length - 1)));
          const pt = traj.points[idx];
          px = pt.xRel ? Number(pt.x || 0) * cssW : Number(pt.x || 0);
          py = pt.yRel ? Number(pt.y || 0) * cssH : Number(pt.y || 0);
        } else {
          const fx = Number(traj.fromX ?? 0.5);
          const fy = Number(traj.fromY ?? 0.5);
          const tx = Number(traj.toX ?? fx);
          const ty = Number(traj.toY ?? fy);
          const sx = traj.fromXRel !== false && fx <= 1.5 ? fx * cssW : fx;
          const sy = traj.fromYRel !== false && fy <= 1.5 ? fy * cssH : fy;
          const ex = traj.toXRel !== false && tx <= 1.5 ? tx * cssW : tx;
          const ey = traj.toYRel !== false && ty <= 1.5 ? ty * cssH : ty;
          px = sx + (ex - sx) * t;
          py = sy + (ey - sy) * t;
        }
        const opStart = adv.alphaStart ?? adv.startOpacity ?? 1;
        const opEnd = adv.alphaEnd ?? adv.endOpacity ?? 1;
        canvas2d.save();
        canvas2d.globalAlpha = alpha * Math.max(0, Math.min(1, opStart + (opEnd - opStart) * t));
        canvas2d.translate(px, py);
        if (adv.rotateZ) {
          canvas2d.rotate((Number(adv.rotateZ) * Math.PI) / 180);
        }
        canvas2d.lineWidth = 3;
        canvas2d.strokeStyle = "rgba(0, 0, 0, 0.85)";
        canvas2d.strokeText(text, 0, 0);
        canvas2d.fillStyle = fillHex;
        canvas2d.fillText(text, 0, 0);
        canvas2d.restore();
        continue;
      }

      const dur = mode === "top" || mode === "bottom" ? fixedDuration : scrollDuration;
      const elapsed = nowClock - startMs;
      if (elapsed < 0 || elapsed > dur) continue;

      const textWidth = canvas2d.measureText(text).width;
      const track = hashTrack(i, text, startMs, maxTracks);
      let drawX = 0;
      let drawY = 8 + track * lineStep;

      if (mode === "top") {
        drawX = (cssW - textWidth) * 0.5;
      } else if (mode === "bottom") {
        drawX = (cssW - textWidth) * 0.5;
        drawY = Math.max(8, cssH - 16 - (track + 1) * lineStep);
      } else if (mode === "reverse") {
        const progress = elapsed / dur;
        drawX = -textWidth + (cssW + textWidth) * progress;
      } else {
        const progress = elapsed / dur;
        drawX = cssW - (cssW + textWidth) * progress;
      }

      canvas2d.lineWidth = Math.max(2.4, Number(style.outline) ? Number(style.outline) * 1.4 : 3.0);
      canvas2d.strokeStyle = "rgba(0, 0, 0, 0.85)";
      canvas2d.strokeText(text, drawX, drawY);
      canvas2d.fillStyle = fillHex;
      canvas2d.fillText(text, drawX, drawY);

      if (item.own) {
        canvas2d.strokeStyle = "#fb7299";
        canvas2d.lineWidth = 1.5;
        canvas2d.strokeRect(drawX - 4, drawY - 2, textWidth + 8, basePx + 5);
      }
    }

    canvas2d.restore();
  }

  function renderOverlaysNow() {
    if (destroyed) return;
    const posMs = currentPositionMs();
    renderDanmaku(posMs);
    renderSubtitles(posMs);
  }

  function tickOverlay() {
    if (destroyed) return;
    renderOverlaysNow();
    if (!video.paused && !video.ended) {
      rafId = requestAnimationFrame(tickOverlay);
    } else {
      rafId = 0;
    }
  }

  function ensureOverlayLoop() {
    renderOverlaysNow();
    if (!rafId && !video.paused && !video.ended) {
      rafId = requestAnimationFrame(tickOverlay);
    }
  }

  video.addEventListener("loadedmetadata", () => {
    if (pendingInitialSeek && initialPositionMs > 0) {
      pendingInitialSeek = false;
      try {
        video.currentTime = initialPositionMs / 1000;
      } catch {}
    }
    emitStatus();
    renderOverlaysNow();
  });

  video.addEventListener("loadeddata", () => {
    emitStatus();
    renderOverlaysNow();
    if (requestedPlaying && video.paused) {
      playMedia();
    }
  });

  video.addEventListener("canplay", () => {
    emitStatus();
    if (requestedPlaying && video.paused) {
      playMedia();
    }
  });

  video.addEventListener("play", () => {
    ensureOverlayLoop();
    emitStatus();
  });

  video.addEventListener("playing", () => {
    syncAudioTrack(false);
    ensureOverlayLoop();
    emitStatus("ready");
  });

  video.addEventListener("pause", () => {
    if (audioEl.src) audioEl.pause();
    renderOverlaysNow();
    emitStatus();
  });

  video.addEventListener("waiting", () => {
    emitStatus("buffering");
  });

  video.addEventListener("seeked", () => {
    syncAudioTrack(true);
    renderOverlaysNow();
    emitStatus();
  });

  video.addEventListener("ratechange", () => {
    syncAudioTrack(false);
    emitStatus();
  });

  video.addEventListener("ended", () => {
    if (audioEl.src) audioEl.pause();
    renderOverlaysNow();
    emitStatus("ended");
  });

  video.addEventListener("error", () => {
    const code = video.error ? video.error.code : 0;
    handleMediaFailure(`视频解码或网络读取错误 (code ${code})`);
  });

  statusTimer = window.setInterval(() => {
    if (!destroyed && sessionId && !video.paused && !video.ended) {
      syncAudioTrack(false);
      emitStatus();
    }
  }, 250);

  return {
    element: root,
    setProp(name, value) {
      if (destroyed) return;
      switch (name) {
        case "source": {
          if (!value || typeof value !== "object") {
            requestedPlaying = false;
            released = true;
            video.pause();
            if (audioEl.src) audioEl.pause();
            emitStatus("paused");
            sessionId = 0;
            candidates = [];
            audioCandidates = [];
            video.removeAttribute("src");
            video.load();
            renderOverlaysNow();
            return;
          }
          const nextId = Number(value.id || 0);
          sessionId = nextId;
          candidates = Array.isArray(value.video) ? value.video.filter(Boolean) : [];
          audioCandidates = Array.isArray(value.audio) ? value.audio.filter(Boolean) : [];
          candidateIndex = 0;
          expectedMs = Number(value.expectedMs || 0);
          initialPositionMs = Number(value.positionMs || 0);
          pendingInitialSeek = initialPositionMs > 0;
          requestedPlaying = value.playing !== false;
          baseRate = clampRate(value.speed ?? 1.0);
          holdRate = 0;
          isMuted = Boolean(value.muted);
          loadCandidate(0);
          break;
        }
        case "volume": {
          const v = Number(value);
          if (Number.isFinite(v)) {
            volumeLevel = Math.min(1, Math.max(0, v));
            video.volume = volumeLevel;
            video.muted = isMuted || volumeLevel <= 0;
            syncAudioTrack(false);
          }
          break;
        }
        case "pictureFit": {
          const fit = String(value || "contain");
          video.style.objectFit =
            fit === "cover" ? "cover" : fit === "fill" || fit === "stretch" ? "fill" : "contain";
          break;
        }
        case "pictureTransform": {
          if (Array.isArray(value) && value.length >= 4) {
            const [a, b, c, d] = value.map(Number);
            if ([a, b, c, d].every(Number.isFinite)) {
              video.style.transform = `matrix(${a}, ${b}, ${c}, ${d}, 0, 0)`;
            }
          } else {
            video.style.transform = "none";
          }
          break;
        }
        case "overlay": {
          if (typeof value === "string" && value.trim()) {
            try {
              timeline = JSON.parse(value);
              if (timeline && timeline.live) {
                liveArrivalBaseMs = performance.now();
              }
            } catch {
              timeline = null;
            }
          } else if (value && typeof value === "object") {
            timeline = value;
            if (timeline.live) {
              liveArrivalBaseMs = performance.now();
            }
          } else {
            timeline = null;
          }
          ensureOverlayLoop();
          break;
        }
        case "danmaku": {
          danmakuEnabled = Boolean(value);
          renderOverlaysNow();
          break;
        }
        case "subtitles": {
          subtitlesEnabled = Boolean(value);
          renderOverlaysNow();
          break;
        }
        case "captionLayout": {
          captionLayout = value && typeof value === "object" ? value : null;
          renderOverlaysNow();
          break;
        }
        case "windowBrightness": {
          const b = Number(value || 0);
          if (Number.isFinite(b) && b > 0) {
            const factor = Math.min(1.35, Math.max(0.55, 0.65 + (b / 255) * 0.6));
            video.style.filter = `brightness(${factor.toFixed(3)})`;
          } else {
            video.style.filter = "none";
          }
          break;
        }
        default:
          break;
      }
    },
    command(name, args) {
      if (destroyed) return;
      switch (name) {
        case "play":
          requestedPlaying = true;
          playMedia();
          break;
        case "pause":
          requestedPlaying = false;
          video.pause();
          if (audioEl.src) audioEl.pause();
          emitStatus("paused");
          break;
        case "toggle":
          if (video.paused || video.ended) {
            requestedPlaying = true;
            playMedia();
          } else {
            requestedPlaying = false;
            video.pause();
            if (audioEl.src) audioEl.pause();
            emitStatus("paused");
          }
          break;
        case "stop":
          requestedPlaying = false;
          released = true;
          video.pause();
          if (audioEl.src) audioEl.pause();
          emitStatus("paused");
          break;
        case "seek": {
          const targetMs = Number(
            args && typeof args === "object" ? (args.positionMs ?? args.ms ?? 0) : args,
          );
          if (Number.isFinite(targetMs) && targetMs >= 0) {
            initialPositionMs = targetMs;
            try {
              video.currentTime = targetMs / 1000;
            } catch {
              pendingInitialSeek = true;
            }
            syncAudioTrack(true);
            renderOverlaysNow();
            emitStatus();
          }
          break;
        }
        case "rate": {
          baseRate = clampRate(args && typeof args === "object" ? args.speed : args);
          video.playbackRate = activeRate();
          syncAudioTrack(false);
          emitStatus();
          break;
        }
        case "hold": {
          const nextHold = Number(args && typeof args === "object" ? args.speed : args);
          holdRate = Number.isFinite(nextHold) && nextHold > 0 ? clampRate(nextHold) : 0;
          video.playbackRate = activeRate();
          syncAudioTrack(false);
          emitStatus();
          break;
        }
        case "mute": {
          isMuted = Boolean(args && typeof args === "object" ? args.muted : args);
          video.muted = isMuted || volumeLevel <= 0;
          syncAudioTrack(false);
          emitStatus();
          break;
        }
        case "statistics": {
          ctx.emit("statistics", {
            id: sessionId,
            entries: [
              ["播放器内核", "HTML5 Video + Canvas Danmaku"],
              ["视频分辨率", `${video.videoWidth || 960} × ${video.videoHeight || 540}`],
              ["播放速率", `${activeRate().toFixed(2)}x`],
              ["已渲染帧", String(renderedFrameCount())],
              ["缓冲位置", `${(currentBufferedMs() / 1000).toFixed(1)} s`],
            ],
          });
          break;
        }
        default:
          break;
      }
    },
    destroy() {
      destroyed = true;
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
      if (statusTimer) {
        clearInterval(statusTimer);
        statusTimer = 0;
      }
      try {
        video.pause();
        video.removeAttribute("src");
        video.load();
      } catch {}
      try {
        audioEl.pause();
        audioEl.removeAttribute("src");
      } catch {}
    },
  };
}

export async function mountNshApp(container, options = {}) {
  if (!container || !(container instanceof HTMLElement)) {
    throw new Error("mountNshApp 需要有效的 DOM 容器元素");
  }

  const nshJsUrl = options.nshJsUrl || new URL("./nsh.js", import.meta.url).href;
  const wasmUrl = options.wasmUrl || new URL("./giligili-nsh.wasm", import.meta.url).href;
  const glueUrl = options.glueUrl || new URL("./nsh-bindgen.js", import.meta.url).href;

  const idb = await openIdb();
  await hydrateIdbToLocalStorage(idb);

  const { createPlayer } = await import(nshJsUrl);

  let currentOptions = { ...options };
  let envPayload = buildEnvironmentPayload(currentOptions);
  const secureMap = new Map();

  const resolveMediaUrl = (rawUrl) => {
    const str = String(rawUrl || "").trim();
    if (!str) return "";
    if (/^[a-z][a-z\d+.-]*:/i.test(str)) return str;
    return new URL(str, document.baseURI).href;
  };

  const player = await createPlayer(container, {
    wasm: wasmUrl,
    glue: glueUrl,
    embedded: options.embedded ?? true,
    history: options.history ?? false,
    dark: options.theme ? options.theme !== "light" : true,
    host: {
      async call(name, args) {
        switch (name) {
          case "giligili.getEnvironment":
            return envPayload;
          case "giligili.codecs":
            return detectPlayableCodecs();
          case "giligili.clipboardLinks":
            return "";
          case "giligili.canRotate":
            return false;
          case "giligili.fullscreen": {
            const want = Boolean(
              typeof args === "boolean" ? args : args?.fullscreen ?? !document.fullscreenElement,
            );
            try {
              if (want && !document.fullscreenElement) {
                await (container.requestFullscreen?.() ?? Promise.resolve());
              } else if (!want && document.fullscreenElement) {
                await (document.exitFullscreen?.() ?? Promise.resolve());
              }
            } catch {}
            return Boolean(document.fullscreenElement);
          }
          case "giligili.secure": {
            const op = args?.op || args?.action;
            const key = String(args?.key || "default");
            if (op === "set" && args?.value != null) {
              const val = String(args.value);
              secureMap.set(key, val);
              try {
                sessionStorage.setItem(`giligili:secure:${key}`, val);
              } catch {}
              return true;
            }
            if (op === "delete" || op === "remove") {
              secureMap.delete(key);
              try {
                sessionStorage.removeItem(`giligili:secure:${key}`);
              } catch {}
              return true;
            }
            if (secureMap.has(key)) return secureMap.get(key);
            try {
              return sessionStorage.getItem(`giligili:secure:${key}`);
            } catch {
              return null;
            }
          }
          case "giligili.exportSettings": {
            try {
              const text = typeof args === "string" ? args : JSON.stringify(args ?? {}, null, 2);
              const blob = new Blob([text], { type: "application/json;charset=utf-8" });
              const link = document.createElement("a");
              link.href = URL.createObjectURL(blob);
              link.download = "giligili-settings.json";
              link.click();
              setTimeout(() => URL.revokeObjectURL(link.href), 2000);
              return true;
            } catch {
              return false;
            }
          }
          default:
            return null;
        }
      },
      post(name, args) {
        switch (name) {
          case "giligili.idbPut":
            idbPut(idb, args?.key, args?.value);
            break;
          case "giligili.idbDelete":
            idbDelete(idb, args?.key);
            break;
          case "giligili.fullscreen": {
            const want = Boolean(typeof args === "boolean" ? args : args?.fullscreen);
            if (!want && document.fullscreenElement) {
              document.exitFullscreen?.().catch(() => {});
            } else if (want && !document.fullscreenElement) {
              container.requestFullscreen?.().catch(() => {});
            }
            break;
          }
          default:
            break;
        }
      },
    },
  });

  player.registerComponent("giligili.video", (ctx) => createVideoStage(ctx, resolveMediaUrl));
  player.hostEvent("giligili.environment", envPayload);
  player.runRust();

  let disposed = false;

  const isEditableTarget = (target) => {
    if (!target || typeof target !== "object") return false;
    const tag = String(target.tagName || "").toUpperCase();
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || Boolean(target.isContentEditable);
  };

  const mapHostKey = (event) => {
    switch (event.key) {
      case "Escape":
        return "back";
      case "ArrowUp":
        return "up";
      case "ArrowDown":
        return "down";
      case "ArrowLeft":
        return "left";
      case "ArrowRight":
        return "right";
      case "Enter":
        return "ok";
      case "Tab":
        return event.shiftKey ? "shiftTab" : "tab";
      case " ":
        return "media_play_pause";
      default:
        return null;
    }
  };

  const onKeyDown = (event) => {
    if (disposed || event.isComposing) return;
    if (isEditableTarget(event.target) && event.key !== "Escape") return;
    if (event.metaKey || event.ctrlKey || event.altKey) {
      const lower = String(event.key || "").toLowerCase();
      if (lower.length === 1 && !event.altKey) {
        if (lower === "k" || lower === "f" || lower === "r" || lower === ",") {
          event.preventDefault();
          player.hostEvent("giligili.shortcut", lower);
        }
      }
      return;
    }
    const mapped = mapHostKey(event);
    if (mapped) {
      if (mapped === "media_play_pause" || mapped === "up" || mapped === "down" || mapped === "left" || mapped === "right") {
        event.preventDefault();
      }
      player.hostEvent("giligili.key", mapped);
    }
  };

  const onKeyUp = (event) => {
    if (disposed || event.isComposing) return;
    if (event.key === "ArrowRight") {
      player.hostEvent("giligili.keyUp", "right");
    } else if (event.key === "Enter") {
      player.hostEvent("giligili.keyUp", "ok");
    }
  };

  window.addEventListener("keydown", onKeyDown);
  window.addEventListener("keyup", onKeyUp);

  const resize = () => {
    if (disposed) return;
    window.dispatchEvent(new Event("resize"));
  };

  const setDeviceKind = async (kind) => {
    if (disposed) return;
    const normalized = normalizeDeviceKind(kind);
    currentOptions = { ...currentOptions, deviceKind: normalized };
    envPayload = buildEnvironmentPayload(currentOptions);
    player.hostEvent("giligili.formFactor", normalized);
    resize();
  };

  const setTheme = async (theme) => {
    if (disposed) return;
    const normalized = theme === "light" ? "light" : theme === "system" ? "system" : "dark";
    currentOptions = { ...currentOptions, theme: normalized };
    envPayload = buildEnvironmentPayload(currentOptions);
    const isDark = normalized !== "light";
    if (typeof player.setDark === "function") {
      player.setDark(isDark);
    }
    player.hostEvent("giligili.theme", normalized);
  };

  const update = async (nextOptions = {}) => {
    if (disposed) return;
    if (nextOptions.deviceKind && nextOptions.deviceKind !== currentOptions.deviceKind) {
      await setDeviceKind(nextOptions.deviceKind);
    }
    if (nextOptions.theme && nextOptions.theme !== currentOptions.theme) {
      await setTheme(nextOptions.theme);
    }
    currentOptions = { ...currentOptions, ...nextOptions };
    resize();
  };

  const unmount = async () => {
    if (disposed) return;
    disposed = true;
    window.removeEventListener("keydown", onKeyDown);
    window.removeEventListener("keyup", onKeyUp);
    try {
      if (typeof player.destroy === "function") {
        player.destroy();
      } else if (typeof player.stop === "function") {
        player.stop();
      }
    } catch {}
    try {
      idb?.close?.();
    } catch {}
    container.replaceChildren();
  };

  return {
    player,
    capabilities: {
      wasm: true,
      requiresWebGpu: false,
    },
    setDeviceKind,
    setTheme,
    update,
    resize,
    unmount,
    destroy: unmount,
  };
}

export default mountNshApp;
