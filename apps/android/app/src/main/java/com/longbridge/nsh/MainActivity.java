package com.longbridge.nsh;

import android.app.Activity;
import android.content.Intent;
import android.content.MutableContextWrapper;
import android.content.pm.ApplicationInfo;
import android.content.res.Configuration;
import android.os.Build;
import android.os.Bundle;
import android.text.InputType;
import android.util.Log;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.view.WindowInsetsController;
import android.widget.EditText;
import io.github.giligili.BuildConfig;
import io.github.giligili.HostDevice;
import io.github.giligili.DownloadService;
import io.github.giligili.StartupCache;
import io.github.giligili.VideoSurface;
import io.github.giligili.VideoCodecs;
import io.github.giligili.ListeningService;
import io.github.giligili.WindowRotation;
import io.github.giligili.CredentialStore;
import io.github.giligili.MediaExport;
import io.github.giligili.PlayerPictureInPicture;
import java.io.File;
import java.util.HashMap;
import java.util.Map;

public final class MainActivity extends Activity {
    private static final int TABLET_MIN_WIDTH_DP = 600;
    private static native void prepareStorage(String files, String cache);
    private static native void suspendBackgroundDownloads();
    private record Retained(NshView app, ClipboardLinks links, SettingsDocument documents, QrScanBridge qrScan, VoiceSearchBridge voiceSearch, AppUpdateInstaller updateInstaller, boolean keyboardNavigation) {}
    private NshView app;
    private ClipboardLinks links = new ClipboardLinks();
    private SettingsDocument documents;
    private QrScanBridge qrScan;
    private VoiceSearchBridge voiceSearch;
    private AppUpdateInstaller updateInstaller;
    private boolean keyboardNavigation;
    private boolean fullscreen;
    private WindowRotation rotation;
    private Boolean canRotate;
    private Boolean multiWindow;
    private boolean rightDown;
    private int confirmDown = KeyEvent.KEYCODE_UNKNOWN;
    private int secureGeneration;
    private PlayerPictureInPicture pip;
    private HomeLaunch launchTiming;
    private Screenshot screenshot;
    private boolean retainedView;
    private boolean envPulled;

    @Override protected void onCreate(Bundle state) {
        String action = getIntent().getAction();
        if (state == null && (action == null || Intent.ACTION_MAIN.equals(action))) {
            if (BuildConfig.SCREENSHOTS && !HostDevice.isTelevision(this)) {
                screenshot = Screenshot.from(getIntent());
            }
            if (screenshot == null) launchTiming = new HomeLaunch();
        }
        super.onCreate(state);
        VideoSurface.install(getApplication());
        pip = new PlayerPictureInPicture(this, mode -> { if (app != null) app.send("giligili.pipMode", mode); });
        DevActivity.edgeToEdge(this);
        rotation = new WindowRotation(this, state);
        Object retained = getLastNonConfigurationInstance();
        if (retained instanceof Retained previous) {
            app = previous.app();
            links = previous.links();
            documents = previous.documents();
            qrScan = previous.qrScan();
            voiceSearch = previous.voiceSearch();
            updateInstaller = previous.updateInstaller();
            updateInstaller.attach(this);
            keyboardNavigation = previous.keyboardNavigation();
            retainedView = true;
            if (state != null && state.getBoolean("secure")) {
                getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
            }
            connect(false);
            app.enterActivity(this);
            fullscreen = state != null && state.getBoolean("fullscreen");
            setFullscreen(fullscreen);
            updateRotation();
            updateMultiWindow();
            return;
        }
        // A cold restart has no retained player, even with saved window state.
        rotation.release();
        documents = new SettingsDocument();
        qrScan = new QrScanBridge();
        voiceSearch = new VoiceSearchBridge();
        updateInstaller = new AppUpdateInstaller();
        updateInstaller.attach(this);
        app = new NshView(new MutableContextWrapper(this));
        app.useStandaloneLimits();
        app.ownSystemBars();
        app.setCacheOptions(NshCacheOptions.builder().imagesMaxMegabytes(96).build());
        app.registerComponent(VideoSurface.NAME, VideoSurface::new);
        connect(true);
        setContentView(app);
        // The engine fixes the local media roots before mounting the Rust UI.
        prepareStorage(getFilesDir().getAbsolutePath(), getCacheDir().getAbsolutePath());
        if (state == null) {
            app.handleNotificationIntent(getIntent());
            receive(getIntent());
        }
        app.runRustApp("nsh");
        if (launchTiming != null) launchTiming.started();
    }

    @Override protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        if (app != null) app.handleNotificationIntent(intent);
        receive(intent);
    }

    // Only the text itself enters NSH. No streams, document grants, app
    // commands or callback Intents are read or executed. Keep the launching
    // Intent out of Activity state after it has been consumed.
    private void receive(Intent intent) {
        if (app == null || intent == null) return;
        String action = intent.getAction();
        if ((intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0 && links.request(intent)) {
            setIntent(new Intent(Intent.ACTION_MAIN));
            links.check(this, app);
            return;
        }
        boolean selection = Intent.ACTION_PROCESS_TEXT.equals(action);
        if (!selection && !Intent.ACTION_SEND.equals(action) && !Intent.ACTION_VIEW.equals(action)) return;
        links.shared();
        setIntent(new Intent(Intent.ACTION_MAIN));
        if ((intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return;
        try {
            if ((selection || Intent.ACTION_SEND.equals(action)) && "text/plain".equals(intent.getType())) {
                CharSequence text = intent.getCharSequenceExtra(selection ? Intent.EXTRA_PROCESS_TEXT : Intent.EXTRA_TEXT);
                if (text != null && text.length() > 0 && text.length() <= 4096) {
                    app.openText(text.toString(), "");
                }
            } else if (Intent.ACTION_VIEW.equals(action) && "https".equals(intent.getScheme())) {
                String address = intent.getDataString();
                if (address != null && address.length() <= 4096) app.openUrl(address);
            }
        } catch (RuntimeException ignored) {
            // A malformed parcel is untrusted. Never log its contents.
        }
    }

    private boolean accountPreviewEnabled() {
        if (!"ranchu".equals(Build.HARDWARE)) return false;
        if (BuildConfig.TABLET_PREVIEW) return true;
        return (getApplicationInfo().flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0
                && new File(getFilesDir(), "allow-account-preview").isFile();
    }

    private record Screenshot(String route, String token) {
        static Screenshot from(Intent intent) {
            String route = intent.getStringExtra("screenshot_route");
            String token = intent.getStringExtra("screenshot_token");
            if (route == null || !route.matches("[a-z0-9-]{1,64}")
                    || token == null || !token.matches("[a-f0-9]{32}")) return null;
            return new Screenshot(route, token);
        }
    }

    private void screenshotReady(Object value, int smallestWidth) {
        if (!(value instanceof String status) || !status.matches("ready|empty|error|loading|account-required|account-error")) return;
        View root = app;
        if (root == null || !root.isAttachedToWindow() || screenshot == null) return;
        String token = screenshot.token();
        screenshot = null;
        root.getViewTreeObserver().registerFrameCommitCallback(() -> {
            if (isDestroyed() || isFinishing() || !root.isShown()) return;
            boolean secure = (getWindow().getAttributes().flags & WindowManager.LayoutParams.FLAG_SECURE) != 0;
            String device = smallestWidth >= TABLET_MIN_WIDTH_DP ? "tablet" : "phone";
            Log.i("GiliScreenshot", token + " " + device + " " + (secure ? "error" : status));
        });
        root.invalidate();
    }

    private Map<String, Object> environmentPayload() {
        Map<String, Object> launch = new HashMap<>();
        Configuration config = getResources().getConfiguration();
        boolean tv = HostDevice.isTelevision(this);
        launch.put("report_home", launchTiming != null);
        if (screenshot != null) {
            launch.put("screenshot_route", screenshot.route());
            launch.put("screenshot_signed_in", getPackageName().equals("io.github.giligili"));
        }
        launch.put("secure_storage", CredentialStore.initialize());
        launch.put("offline", !tv);
        launch.put("online_audio", !tv);
        launch.put("background_download", !tv && DownloadService.supported(this));
        launch.put("system_media", true);
        launch.put("audio_disconnect", true);
        launch.put("playback_tuning", true);
        launch.put("caption_drag", true);
        launch.put("background_audio", ListeningService.supported(this));
        launch.put("incoming", true);
        launch.put("foreground_links", !tv);
        launch.put("clipboard", true);
        launch.put("flv", true);
        launch.put("pip", pip.supported());
        canRotate = rotation.available();
        launch.put("can_rotate", canRotate);
        multiWindow = isInMultiWindowMode();
        launch.put("multi_window", multiWindow);
        launch.put("files", getFilesDir().getAbsolutePath());
        launch.put("cache", getCacheDir().getAbsolutePath());
        launch.put("tv", tv);
        launch.put("qr_scan", !tv);
        launch.put("voice_search", tv && VoiceSearchBridge.isAvailable(this));
        launch.put("screenshot", !tv);
        launch.put("app_update", true);
        launch.put("auto_update_check", screenshot == null);
        launch.put("device_kind", tv ? "android_tv" : "handheld");
        int smallestWidth = config.smallestScreenWidthDp;
        if (!tv && (isInMultiWindowMode() || isInPictureInPictureMode() || smallestWidth <= 0)) {
            int shortEdge;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                android.graphics.Rect bounds = getWindowManager().getMaximumWindowMetrics().getBounds();
                shortEdge = Math.min(bounds.width(), bounds.height());
            } else {
                android.graphics.Point size = new android.graphics.Point();
                getWindowManager().getDefaultDisplay().getRealSize(size);
                shortEdge = Math.min(size.x, size.y);
            }
            float density = getResources().getDisplayMetrics().density;
            if (density > 0 && shortEdge > 0) {
                smallestWidth = Math.round(shortEdge / density);
            }
        }
        if (smallestWidth > 0) {
            launch.put("smallest_width_dp", smallestWidth);
        }
        return launch;
    }

    static boolean supportsKeyboardNavigation(boolean tv, int smallestWidthDp) {
        return tv || smallestWidthDp >= TABLET_MIN_WIDTH_DP;
    }

    private void connect(boolean starting) {
        if (starting) {
            // NshView queues events until the app starts. A retained engine
            // keeps its launch configuration and receives rotation updates.
            Map<String, Object> launch = environmentPayload();
            boolean tv = Boolean.TRUE.equals(launch.get("tv"));
            int smallestWidth = launch.get("smallest_width_dp") instanceof Number n ? n.intValue() : 0;
            keyboardNavigation = supportsKeyboardNavigation(tv, smallestWidth);
            if (screenshot != null && smallestWidth > 0) {
                app.handle("giligili.screenshotReady", (value, reply) -> screenshotReady(value, smallestWidth));
            }
            app.send("giligili.environment", launch);
        }
        // Always serve pull requests even when reattaching a retained NshView so
        // bootstrap cannot stall if the initial push arrived across a wake/config change.
        app.handle("giligili.getEnvironment", (ignored, reply) -> {
            envPulled = true;
            reply.resolve(environmentPayload());
        });
        app.handle("giligili.homeVisible", (value, reply) -> {
            if (launchTiming != null && app != null) launchTiming.visible(this, app, value);
        });
        app.handle("giligili.exportSettings", (value, reply) -> documents.create(this, value, reply));
        app.handle("giligili.exportSubtitle", (value, reply) -> documents.create(this, value, reply));
        app.handle("giligili.installUpdate", (value, reply) -> updateInstaller.install(this, value, reply));
        app.handle("giligili.scanQr", (ignored, reply) -> qrScan.start(this, reply));
        app.handle("giligili.clipboardLinks", (value, reply) -> {
            links.enable(Boolean.TRUE.equals(value));
            links.check(this, app);
            reply.resolve(null);
        });
        app.handle("giligili.voiceSearch", (value, reply) -> voiceSearch.start(this, value, reply));
        app.handle("giligili.saveMedia", (value, reply) -> MediaExport.save(getApplication(), value, reply::resolve));
        app.handle("giligili.preloadMedia", (value, reply) -> StartupCache.request(getApplication(), value));
        app.handle("giligili.codecs", (ignored, reply) -> {
            Thread t = new Thread(() -> reply.resolve(VideoCodecs.discover()), "giligili-codecs");
            t.start();
        });
        app.handle("giligili.secure", (value, reply) -> {
            boolean secure = Boolean.TRUE.equals(value);
            int flag = WindowManager.LayoutParams.FLAG_SECURE;
            int generation = ++secureGeneration;
            if (secure) {
                if ((getWindow().getAttributes().flags & flag) == 0 && accountPreviewEnabled()) {
                    pip.secureActivated();
                    reply.resolve("emulator-preview");
                    return;
                }
                getWindow().addFlags(flag);
                pip.secureActivated();
                reply.resolve((getWindow().getAttributes().flags & flag) != 0);
            } else {
                // Give the rendered account page time to leave the surface.
                android.view.View decor = getWindow().getDecorView();
                decor.postOnAnimation(() -> decor.postOnAnimation(() -> {
                    if (generation == secureGeneration && !isDestroyed()) getWindow().clearFlags(flag);
                }));
                reply.resolve(true);
            }
        });
        app.handle("giligili.fullscreen", (value, reply) -> setFullscreen(Boolean.TRUE.equals(value)));
        app.handle("giligili.rotate", (value, reply) -> {
            String mode = Boolean.TRUE.equals(value) ? "toggle" : value instanceof String s ? s : null;
            boolean allowedOutside = WindowRotation.isAllowedOutsideFullscreen(mode);
            reply.resolve(mode != null && (allowedOutside || fullscreen) && rotation.request(mode));
        });
        app.handle("giligili.pip", (value, reply) -> reply.resolve(Boolean.TRUE.equals(value) && pip.request()));
        app.handle("giligili.backgroundDownload", (value, reply) -> {
            DownloadService.update(
                    getApplicationContext(),
                    DownloadService.Snapshot.fromMap(value),
                    MainActivity::suspendBackgroundDownloads);
            reply.resolve(true);
        });
        app.handle("giligili.clearAppData", (ignored, reply) -> {
            File cacheDir = getCacheDir();
            Thread t = new Thread(() -> {
                boolean cleared = CredentialStore.clear();
                clearHostCaches(cacheDir);
                reply.resolve(cleared);
            }, "giligili-clear-data");
            t.start();
        });
        app.handle("giligili.webSession", (value, reply) -> handleWebSession(value, reply));
        app.handle("giligili.finish", (ignored, reply) -> finish());
    }

    private void handleWebSession(Object value, NshHostReply reply) {
        if (!(value instanceof Map<?, ?> map)) {
            reply.resolve(false);
            return;
        }
        String action = map.get("action") instanceof String s ? s : "";
        boolean isTv = HostDevice.isTelevision(this);
        if ("clear".equals(action)) {
            try {
                android.webkit.CookieManager cookies = android.webkit.CookieManager.getInstance();
                cookies.removeAllCookies(ignored -> {
                    cookies.flush();
                    try {
                        android.webkit.WebStorage.getInstance().deleteAllData();
                    } catch (RuntimeException | LinkageError ignoredStorage) {
                    }
                    reply.resolve(true);
                });
            } catch (RuntimeException | LinkageError ignored) {
                reply.resolve(true);
            }
            return;
        }
        if (isTv || !"sync".equals(action)) {
            reply.resolve(false);
            return;
        }
        String origin = map.get("origin") instanceof String s ? s : "";
        android.net.Uri uri = android.net.Uri.parse(origin);
        String host = uri.getHost() != null ? uri.getHost().toLowerCase(java.util.Locale.ROOT) : "";
        if (!"https".equals(uri.getScheme()) || !(host.equals("bilibili.com") || host.endsWith(".bilibili.com"))) {
            reply.resolve(false);
            return;
        }
        Object rawCookies = map.get("cookies");
        if (!(rawCookies instanceof java.util.List<?> list)) {
            reply.resolve(false);
            return;
        }
        java.util.List<String> headers = new java.util.ArrayList<>(list.size());
        for (Object item : list) {
            if (!(item instanceof Map<?, ?> entry)) continue;
            String name = entry.get("name") instanceof String s ? s : "";
            String val = entry.get("value") instanceof String s ? s : "";
            String domain = entry.get("domain") instanceof String s ? s : ".bilibili.com";
            String path = entry.get("path") instanceof String s ? s : "/";
            boolean secure = !Boolean.FALSE.equals(entry.get("secure"));
            boolean httpOnly = Boolean.TRUE.equals(entry.get("httpOnly"));
            if (!isSafeCookieToken(name) || !isSafeCookieToken(val) || !isSafeCookieToken(path)) continue;
            if (!(".bilibili.com".equals(domain) || "bilibili.com".equals(domain))) continue;
            StringBuilder header = new StringBuilder();
            header.append(name).append('=').append(val)
                    .append("; Domain=").append(domain)
                    .append("; Path=").append(path);
            if (secure) header.append("; Secure");
            if (httpOnly) header.append("; HttpOnly");
            headers.add(header.toString());
        }
        try {
            android.webkit.CookieManager cookies = android.webkit.CookieManager.getInstance();
            cookies.setAcceptCookie(true);
            cookies.removeAllCookies(ignored -> {
                try {
                    android.webkit.WebStorage.getInstance().deleteAllData();
                } catch (RuntimeException | LinkageError ignoredStorage) {
                }
                if (headers.isEmpty()) {
                    cookies.flush();
                    reply.resolve(true);
                    return;
                }
                java.util.concurrent.atomic.AtomicInteger remaining =
                        new java.util.concurrent.atomic.AtomicInteger(headers.size());
                for (String header : headers) {
                    cookies.setCookie(origin, header, ignoredSet -> {
                        if (remaining.decrementAndGet() == 0) {
                            cookies.flush();
                            reply.resolve(true);
                        }
                    });
                }
            });
        } catch (RuntimeException | LinkageError ignored) {
            reply.resolve(false);
        }
    }

    private static boolean isSafeCookieToken(String value) {
        if (value == null || value.isEmpty() || value.length() > 4096) return false;
        for (int i = 0; i < value.length(); i++) {
            char c = value.charAt(i);
            if (c <= 0x1F || c == 0x7F || c == ';') return false;
        }
        return true;
    }

    private static void clearHostCaches(File cacheDir) {
        try {
            android.webkit.CookieManager cookies = android.webkit.CookieManager.getInstance();
            cookies.removeAllCookies(null);
            cookies.flush();
            android.webkit.WebStorage.getInstance().deleteAllData();
        } catch (RuntimeException | LinkageError ignored) {
        }
        if (cacheDir == null) return;
        File[] children = cacheDir.listFiles();
        if (children == null) return;
        for (File child : children) {
            if ("giligili".equals(child.getName())) continue;
            deleteRecursively(child);
        }
    }

    private static void deleteRecursively(File target) {
        if (target == null) return;
        if (target.isDirectory()) {
            File[] children = target.listFiles();
            if (children != null) {
                for (File child : children) {
                    deleteRecursively(child);
                }
            }
        }
        target.delete();
    }

    private void nudgeLaunchFrame(String reason, boolean alwaysNudge) {
        if (app == null) return;
        boolean launchPending = launchTiming != null && launchTiming.pending();
        if (alwaysNudge || retainedView || launchPending) {
            app.requestLayout();
            app.invalidate();
        }
        if (launchPending) {
            Log.i("GiliGiliLaunch", "nudge reason=" + reason
                    + " attached=" + app.isAttachedToWindow()
                    + " windowFocus=" + hasWindowFocus()
                    + " retained=" + retainedView
                    + " envPulled=" + envPulled
                    + " homeRequested=" + launchTiming.requested());
        }
    }

    @Override protected void onResume() {
        super.onResume();
        DownloadService.onForeground(getApplicationContext());
        if (rotation != null) rotation.setActive(true);
        if (pip != null) pip.onResumed();
        updateMultiWindow();
        nudgeLaunchFrame("resume", true);
    }

    @Override protected void onPause() {
        if (rotation != null) rotation.setActive(false);
        if (!isChangingConfigurations() && !isFinishing()) {
            DownloadService.onBackground(getApplicationContext(), MainActivity::suspendBackgroundDownloads);
        }
        super.onPause();
    }

    private void updateRotation() {
        if (app == null || rotation == null) return;
        boolean allowed = rotation.available();
        if (!allowed) rotation.release();
        if (canRotate == null || canRotate != allowed) {
            canRotate = allowed;
            app.send("giligili.canRotate", allowed);
        }
    }

    private void updateMultiWindow() {
        updateMultiWindow(isInMultiWindowMode());
    }

    private void updateMultiWindow(boolean active) {
        if (app == null) return;
        if (multiWindow == null || multiWindow != active) {
            multiWindow = active;
            app.send("giligili.multiWindow", active);
        }
    }

    static boolean shouldHideSystemBars(boolean fullscreen, boolean multiWindow, boolean pip) {
        return fullscreen && !multiWindow && !pip;
    }

    private void setFullscreen(boolean active) {
        fullscreen = active;
        rotation.onFullscreenChanged(active);
        applyFullscreenBars();
    }

    private void applyFullscreenBars() {
        boolean hide = shouldHideSystemBars(fullscreen, isInMultiWindowMode(), isInPictureInPictureMode());
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            int mask = View.SYSTEM_UI_FLAG_FULLSCREEN | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                    | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY;
            LegacySystemBars.setFlags(getWindow().getDecorView(), hide ? mask : 0, mask);
            return;
        }
        WindowInsetsController bars = getWindow().getInsetsController();
        if (bars == null) return;
        bars.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
        if (hide) {
            bars.hide(WindowInsets.Type.systemBars());
        } else {
            bars.show(WindowInsets.Type.systemBars());
        }
    }

    private void syncWindowChrome() {
        DevActivity.systemBars(this);
        if (app != null) app.mounter().applySystemBars();
        applyFullscreenBars();
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) {
            if (qrScan != null) qrScan.onFocus();
            links.check(this, app);
            if (fullscreen) {
                rotation.syncLandscape();
                applyFullscreenBars();
            }
            nudgeLaunchFrame("focus", false);
        } else if (app != null) {
            rightDown = false;
            confirmDown = KeyEvent.KEYCODE_UNKNOWN;
            app.send("giligili.keyUp", "cancel");
        }
    }

    @Override public boolean dispatchKeyEvent(KeyEvent e) {
        if (!keyboardNavigation) return super.dispatchKeyEvent(e);
        if (confirmDown != KeyEvent.KEYCODE_UNKNOWN && e.getKeyCode() == confirmDown
                && e.getAction() == KeyEvent.ACTION_UP) {
            confirmDown = KeyEvent.KEYCODE_UNKNOWN;
            if (app != null) app.send("giligili.keyUp", e.isCanceled() ? "cancel" : "ok");
            return true;
        }
        if (rightDown && e.getKeyCode() == KeyEvent.KEYCODE_DPAD_RIGHT && e.getAction() == KeyEvent.ACTION_UP) {
            rightDown = false;
            if (app != null) app.send("giligili.keyUp", e.isCanceled() ? "cancel" : "right");
            return true;
        }
        if (isInPictureInPictureMode()) return super.dispatchKeyEvent(e);
        if (app == null) return super.dispatchKeyEvent(e);
        View focused = getCurrentFocus();
        boolean editing = focused instanceof EditText;
        boolean multiline = editing && (((EditText) focused).getInputType()
                & InputType.TYPE_TEXT_FLAG_MULTI_LINE) != 0;
        if (!editing) {
            String chord = Keyboard.chord(e);
            if (chord != null) {
                if (e.getAction() == KeyEvent.ACTION_DOWN && e.getRepeatCount() == 0) {
                    if ("alt-left".equals(chord)) app.send("giligili.key", "back");
                    else app.send("giligili.shortcut", chord);
                }
                return true;
            }
        }
        boolean tab = e.getKeyCode() == KeyEvent.KEYCODE_TAB;
        if (!e.hasNoModifiers() && !(tab && e.hasModifiers(KeyEvent.META_SHIFT_ON))) {
            return super.dispatchKeyEvent(e);
        }
        // Keep the caret and the IME in charge of editing. Navigation events
        // that reach the Activity after the IME can leave a single-line field.
        if (editing && Keyboard.keepInEditor(e.getKeyCode(), multiline)) return super.dispatchKeyEvent(e);
        String key = switch (e.getKeyCode()) {
            case KeyEvent.KEYCODE_TAB -> e.isShiftPressed() ? "shiftTab" : "tab";
            case KeyEvent.KEYCODE_DPAD_UP -> "up";
            case KeyEvent.KEYCODE_DPAD_DOWN -> "down";
            case KeyEvent.KEYCODE_DPAD_LEFT -> "left";
            case KeyEvent.KEYCODE_DPAD_RIGHT -> "right";
            case KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER,
                 KeyEvent.KEYCODE_NUMPAD_ENTER, KeyEvent.KEYCODE_BUTTON_A -> "ok";
            case KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> "toggle";
            case KeyEvent.KEYCODE_MEDIA_PLAY -> "play";
            case KeyEvent.KEYCODE_MEDIA_PAUSE -> "pause";
            case KeyEvent.KEYCODE_MEDIA_REWIND -> "rewind";
            case KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> "forward";
            case KeyEvent.KEYCODE_MEDIA_PREVIOUS -> "previous";
            case KeyEvent.KEYCODE_MEDIA_NEXT -> "next";
            case KeyEvent.KEYCODE_PAGE_UP, KeyEvent.KEYCODE_CHANNEL_UP -> "pageUp";
            case KeyEvent.KEYCODE_PAGE_DOWN, KeyEvent.KEYCODE_CHANNEL_DOWN -> "pageDown";
            case KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_BUTTON_B -> "back";
            case KeyEvent.KEYCODE_SEARCH -> "search";
            case KeyEvent.KEYCODE_VOICE_ASSIST -> "voiceSearch";
            case KeyEvent.KEYCODE_MENU -> "menu";
            default -> null;
        };
        if (key == null) return super.dispatchKeyEvent(e);
        if (e.getAction() == KeyEvent.ACTION_DOWN
                && (e.getRepeatCount() == 0 || switch (key) {
                    case "up", "down", "left", "right", "rewind", "forward" -> true;
                    default -> false;
                })) {
            if ("ok".equals(key)) confirmDown = e.getKeyCode();
            if ("right".equals(key)) {
                if (e.getRepeatCount() != 0 && !rightDown) return true;
                rightDown = true;
            }
            app.send("giligili.key", key);
        }
        return true;
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        rotation.save(state);
        state.putBoolean("fullscreen", fullscreen);
        state.putBoolean("secure", (getWindow().getAttributes().flags & WindowManager.LayoutParams.FLAG_SECURE) != 0);
        super.onSaveInstanceState(state);
    }

    @Override public void onConfigurationChanged(Configuration config) {
        super.onConfigurationChanged(config);
        syncWindowChrome();
        if (rotation != null) rotation.onConfigurationChanged();
        updateRotation();
        updateMultiWindow();
    }

    @Override @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (isInPictureInPictureMode()) { finish(); return; }
        if (app == null || !app.handleBack()) super.onBackPressed();
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        if (request == SettingsDocument.CREATE) {
            documents.finish(getApplicationContext().getContentResolver(), result, data);
            return;
        }
        if (request == QrScanBridge.SCAN_QR) {
            qrScan.finish(result, data, hasWindowFocus());
            return;
        }
        if (request == VoiceSearchBridge.VOICE_SEARCH) {
            voiceSearch.finish(result, data);
            return;
        }
        if (request == AppUpdateInstaller.REQUEST_UNKNOWN_SOURCES) {
            updateInstaller.finishPermission(this);
            return;
        }
        super.onActivityResult(request, result, data);
    }

    @Override public Object onRetainNonConfigurationInstance() {
        return app != null && app.canMove()
                ? new Retained(app, links, documents, qrScan, voiceSearch, updateInstaller, keyboardNavigation)
                : null;
    }

    @Override protected void onDestroy() {
        if (rotation != null) rotation.setActive(false);
        if (pip != null) pip.dispose();
        if (updateInstaller != null) {
            if (isChangingConfigurations()) {
                updateInstaller.detach(this);
            } else {
                updateInstaller.dispose();
            }
        }
        if (app != null) {
            if (isChangingConfigurations() && app.canMove()) {
                app.leaveActivity();
            } else {
                app.destroy();
            }
            app = null;
        }
        super.onDestroy();
    }

    @Override public void onMultiWindowModeChanged(boolean mode, Configuration configuration) {
        super.onMultiWindowModeChanged(mode, configuration);
        syncWindowChrome();
        updateRotation();
        updateMultiWindow(mode);
        VideoSurface.onMultiWindowChanged(this, mode);
    }

    @Override public void onPictureInPictureModeChanged(boolean mode, Configuration configuration) {
        super.onPictureInPictureModeChanged(mode, configuration);
        if (pip != null) pip.changed(mode);
        syncWindowChrome();
        updateRotation();
        updateMultiWindow();
    }

    @Override public boolean onPictureInPictureRequested() { return true; }

    @Override protected void onStop() {
        StartupCache.cancel(true);
        links.stopped();
        if (launchTiming != null) launchTiming.stop();
        launchTiming = null;
        if (pip != null) pip.stopped();
        super.onStop();
    }
}
