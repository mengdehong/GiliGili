package io.github.giligili;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.os.Bundle;
import android.util.Base64;
import java.util.UUID;
import java.security.KeyStore;

public final class DeviceTest extends Instrumentation {
    private static String workerAlias;
    private static native boolean syntheticRoundTrip();

    public static String encrypt(String mid, String field, String value) {
        return CredentialStore.encryptWithAlias(workerAlias, mid, field, value);
    }

    public static String decrypt(String mid, String field, String value) {
        return CredentialStore.decryptWithAlias(workerAlias, mid, field, value);
    }

    private static void deleteSynthetic(String alias) throws Exception {
        if (!alias.startsWith("io.github.giligili.credentials.v1.test.")) throw new IllegalArgumentException();
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        store.deleteEntry(alias);
    }

    private int passed, failed;
    private final StringBuilder failures = new StringBuilder();
    private static final String MID = "7";
    private static final String VALUE = "synthetic credential for instrumentation";

    private boolean imageTrace;

    @Override public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        imageTrace = arguments != null && Boolean.parseBoolean(arguments.getString("imageTrace"));
        start();
    }

    @Override public void onStart() {
        super.onStart();
        try {
            System.loadLibrary("nsh");
            runCase("jni_install", () -> require(CredentialStore.initialize()));
            runCase("round_trip_and_random_iv", () -> isolated(alias -> {
                String first = CredentialStore.encryptWithAlias(alias, MID, "cookie", VALUE);
                String second = CredentialStore.encryptWithAlias(alias, MID, "cookie", VALUE);
                require(!first.equals(second));
                require(first.startsWith("g1:") && !first.contains(VALUE));
                require(VALUE.equals(CredentialStore.decryptWithAlias(alias, MID, "cookie", first)));
            }));
            runCase("aad_identity_and_field", () -> isolated(alias -> {
                String encrypted = CredentialStore.encryptWithAlias(alias, MID, "cookie", VALUE);
                rejected(() -> CredentialStore.decryptWithAlias(alias, "8", "cookie", encrypted));
                rejected(() -> CredentialStore.decryptWithAlias(alias, MID, "access_key", encrypted));
                String token = CredentialStore.encryptWithAlias(alias, MID, "access_key", VALUE);
                require(VALUE.equals(CredentialStore.decryptWithAlias(alias, MID, "access_key", token)));
            }));
            runCase("changed_ciphertext_rejected", () -> isolated(alias -> {
                String encrypted = CredentialStore.encryptWithAlias(alias, MID, "cookie", VALUE);
                byte[] bytes = Base64.decode(encrypted.substring(3), Base64.NO_WRAP);
                bytes[bytes.length - 1] ^= 1;
                String changed = "g1:" + Base64.encodeToString(bytes, Base64.NO_WRAP);
                rejected(() -> CredentialStore.decryptWithAlias(alias, MID, "cookie", changed));
            }));
            runCase("plain_invalid_and_oversized_rejected", () -> isolated(alias -> {
                rejected(() -> CredentialStore.decryptWithAlias(alias, MID, "cookie", VALUE));
                rejected(() -> CredentialStore.decryptWithAlias(alias, MID, "cookie", "g1:AA=="));
                rejected(() -> CredentialStore.encryptWithAlias(alias, MID, "cookie", "x".repeat(32769)));
                rejected(() -> CredentialStore.encryptWithAlias(alias, "0", "cookie", VALUE));
            }));
            runCase("missing_key_rejected", () -> isolated(alias -> {
                String encrypted = CredentialStore.encryptWithAlias(alias, MID, "cookie", VALUE);
                deleteSynthetic(alias);
                rejected(() -> CredentialStore.decryptWithAlias(alias, MID, "cookie", encrypted));
            }));
            runCase("native_worker_jni", () -> isolated(alias -> { workerAlias = alias; require(syntheticRoundTrip()); }));
        } catch (Throwable ignored) {
            failed++;
            failures.append("runner_setup,");
        }
        runCase("window_rotation", WindowRotationTest::run);
        runCase("keyboard", com.longbridge.nsh.KeyboardTest::run);
        runCase("playback_lifecycle", PlaybackLifecycleTest::run);
        runCase("media", () -> MediaTest.run(this));
        runCase("live_startup", () -> LiveStartupTest.run(this));
        runCase("overlay", () -> {
            Activity host = startActivitySync(new Intent(getTargetContext(), Activity.class)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            try {
                runCase("window_light", () -> WindowLightTest.run(this, host));
                runCase("mpv", () -> new MpvTest(this, host).run());
                runCase("scenario_seek_and_switch", () -> ScenarioTest.rapidSwitchAndSeek(this, host));
                runCase("scenario_retry_and_fallback", () -> ScenarioTest.retryAndFallbackSafety(this, host));
                runCase("background_audio", () -> ListeningTest.run(this, host));
                runCase("picture_transform", () -> PictureTest.run(this, host));
                runCase("image_regions", () -> com.longbridge.nsh.ImageRegionTest.run(this, host));
                OverlayTest.run(this, host);
            } finally {
                runOnMainSync(host::finish);
                waitForIdleSync();
            }
        });
        runCase("scenario_pip_and_background", () -> ScenarioTest.pipAndBackgroundSurface(this));
        runCase("images", () -> com.longbridge.nsh.ImageTest.run(this, imageTrace));
        Bundle result = new Bundle();
        result.putString("status", failed == 0 ? "ok" : "failed");
        result.putInt("passed", passed);
        result.putInt("failed", failed);
        result.putString("failure_codes", failures.toString());
        finish(failed == 0 ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private interface Checked { void run() throws Exception; }
    private interface WithAlias { void run(String alias) throws Exception; }

    private void runCase(String name, Checked test) {
        Bundle progress = new Bundle();
        progress.putString("test", name);
        try {
            test.run();
            passed++;
            progress.putString("status", "passed");
        } catch (Throwable failure) {
            if ("mpv".equals(name) || "media".equals(name) || "overlay".equals(name)
                    || "background_audio".equals(name) || "picture_transform".equals(name)
                    || "image_regions".equals(name) || name.startsWith("scenario_")) {
                progress.putString("reason", failure instanceof AssertionError ? failure.getMessage() : failure.getClass().getSimpleName());
            }
            failed++;
            failures.append(name).append(',');
            progress.putString("status", "failed");
        }
        sendStatus(0, progress);
    }

    private static void isolated(WithAlias test) throws Exception {
        String alias = "io.github.giligili.credentials.v1.test." + UUID.randomUUID();
        try { test.run(alias); }
        finally { deleteSynthetic(alias); }
    }

    private static void require(boolean condition) {
        if (!condition) throw new AssertionError("Synthetic credential check failed");
    }

    private static void rejected(Runnable operation) {
        boolean rejected = false;
        try { operation.run(); }
        catch (IllegalStateException | IllegalArgumentException expected) { rejected = true; }
        require(rejected);
    }
}
