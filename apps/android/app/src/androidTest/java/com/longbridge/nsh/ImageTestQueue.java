package com.longbridge.nsh;

import android.app.Instrumentation;
import android.content.pm.ApplicationInfo;
import android.graphics.Bitmap;
import android.os.Build;
import android.os.Bundle;
import android.os.Debug;
import android.os.Looper;
import android.os.SystemClock;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.UUID;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.Executors;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;

public final class ImageTestQueue {
    private static final ThreadLocal<Bundle> DIAGNOSTICS = ThreadLocal.withInitial(Bundle::new);
    private ImageTestQueue() {}

    public static void run(Instrumentation runner, boolean trace) {
        require(Looper.myLooper() != Looper.getMainLooper());
        byte[] png = png();
        runCase(runner, "read_admission_and_retry", () -> readAdmission(runner, png));
        runCase(runner, "decode_cancel_latest", () -> cancelledDecode(runner, png, trace));
        runCase(runner, "encoded_cache_eviction", () -> encodedCache(runner, png));
        runCase(runner, "failure_retry", () -> failureRetry(runner, png));
    }

    private interface Check { void run() throws Exception; }

    private static void runCase(Instrumentation runner, String name, Check check) {
        DIAGNOSTICS.set(new Bundle());
        Bundle result = new Bundle();
        result.putString("image_queue_test", name);
        result.putString("pipeline", ImageTestProbe.bounded() ? "bounded" : "upstream");
        try {
            check.run();
            result.putString("status", "passed");
            runner.sendStatus(0, result);
        } catch (Throwable error) {
            result.putString("status", "failed");
            String failure = error.getClass().getName();
            result.putString("failure_class", failure.startsWith("java.") ? failure : "other");
            for (StackTraceElement frame : error.getStackTrace()) {
                if ("ImageTestQueue.java".equals(frame.getFileName()) && !frame.getMethodName().equals("require")
                        && frame.getClassName().startsWith(ImageTestQueue.class.getName())) {
                    result.putString("failure_method", frame.getMethodName());
                    result.putInt("failure_line", frame.getLineNumber());
                    break;
                }
            }
            result.putAll(DIAGNOSTICS.get());
            runner.sendStatus(0, result);
            throw new AssertionError("image_queue_" + name);
        } finally { DIAGNOSTICS.remove(); }
    }

    private static String uri() { return "asset:/image-queue-test/" + UUID.randomUUID(); }

    private static byte[] png() {
        Bitmap bitmap = Bitmap.createBitmap(320, 180, Bitmap.Config.ARGB_8888);
        try {
            bitmap.eraseColor(0xff357acc);
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            require(bitmap.compress(Bitmap.CompressFormat.PNG, 100, out));
            return out.toByteArray();
        } finally { bitmap.recycle(); }
    }

    private static Images loader(Instrumentation runner, Images.AssetReader reader) {
        AtomicReference<Images> value = new AtomicReference<>();
        runner.runOnMainSync(() -> value.set(new Images(reader)));
        return value.get();
    }

    private static void readAdmission(Instrumentation runner, byte[] png) throws Exception {
        Gate gate = new Gate();
        AtomicInteger reads = new AtomicInteger();
        Images images = loader(runner, source -> {
            reads.incrementAndGet();
            gate.enter();
            return png;
        });
        ArrayList<Ticket> tickets = new ArrayList<>();
        CountDownLatch done = new CountDownLatch(96);
        for (int i = 0; i < 96; i++) tickets.add(new Ticket(images, uri(), false, done));
        try (Samples samples = new Samples("read_admission_and_retry")) {
            runner.runOnMainSync(() -> { for (Ticket ticket : tickets) ticket.start(); });
            await(gate.entered);
            runner.runOnMainSync(() -> {});
            int failedBeforeRelease = (int) tickets.stream().filter(ticket -> ticket.failed).count();
            samples.values.putInt("submitted", tickets.size());
            samples.values.putInt("read_started_before_release", reads.get());
            samples.values.putInt("errors_before_release", failedBeforeRelease);
            samples.values.putInt("observed_read_backlog", tickets.size() - reads.get() - failedBeforeRelease);
            samples.sample();
            if (ImageTestProbe.bounded()) require(failedBeforeRelease > 0);
            else require(failedBeforeRelease == 0);
            gate.open();
            await(done);
            Ticket failed = tickets.stream().filter(ticket -> ticket.failed).findFirst().orElse(null);
            if (ImageTestProbe.bounded()) require(failed != null);
            Ticket retry = new Ticket(images, failed == null ? uri() : failed.uri, false, new CountDownLatch(1));
            try {
                long before = SystemClock.elapsedRealtime();
                runner.runOnMainSync(retry::start);
                retry.awaitSuccess();
                samples.values.putLong("retry_ms", SystemClock.elapsedRealtime() - before);
            } finally { runner.runOnMainSync(retry::close); }
            samples.report(runner);
        } finally {
            gate.open();
            runner.runOnMainSync(() -> { for (Ticket ticket : tickets) ticket.close(); });
        }
    }

    private static void cancelledDecode(Instrumentation runner, byte[] png, boolean tracing) throws Exception {
        Gate pixels = new Gate();
        Images images = loader(runner, source -> Arrays.copyOf(png, 512 << 10));
        AtomicInteger fills = new AtomicInteger();
        runner.runOnMainSync(() -> images.pixels = new Images.Pixels() {
            @Override public boolean size(long handle, String source, int[] size) { size[0] = 16; size[1] = 16; return true; }
            @Override public boolean fill(long handle, String source, Bitmap bitmap, int sample) {
                fills.incrementAndGet();
                pixels.enter();
                bitmap.eraseColor(0xff357acc);
                return true;
            }
        });
        ArrayList<Ticket> blockers = new ArrayList<>(), old = new ArrayList<>();
        for (int i = 0; i < 8; i++) blockers.add(new Ticket(images, uri(), true, new CountDownLatch(1)));
        CountDownLatch headers = new CountDownLatch(24);
        for (int i = 0; i < 24; i++) old.add(new Ticket(images, uri(), false, new CountDownLatch(1)));
        Ticket latest = new Ticket(images, uri(), false, new CountDownLatch(1));
        try (Samples samples = new Samples("decode_cancel_latest")) {
            runner.runOnMainSync(() -> {
                for (Ticket blocker : blockers) blocker.start();
                for (Ticket ticket : old) {
                    ticket.start();
                    images.info(ticket.uri, (width, height, error) -> {
                        if (width != 320 || height != 180 || error != null) ticket.failed = true;
                        headers.countDown();
                    });
                }
            });
            await(pixels.entered);
            await(headers);
            for (Ticket ticket : old) require(!ticket.failed);
            samples.values.putInt("queued_content_requests", old.size());
            samples.sample();
            runner.runOnMainSync(() -> {
                for (Ticket ticket : old) ticket.close();
                for (Ticket ticket : blockers) ticket.close();
            });
            samples.sample();
            Bundle afterCancel = ImageTestProbe.snapshot();
            try (Trace trace = Trace.start(runner, tracing)) {
                long before = SystemClock.elapsedRealtime();
                runner.runOnMainSync(latest::start);
                pixels.open();
                latest.awaitSuccess();
                samples.values.putLong("latest_visible_ms", SystemClock.elapsedRealtime() - before);
                samples.close();
                trace.finish(samples.values);
            }
            require(old.stream().allMatch(ticket -> ticket.callbacks.get() == 0));
            if (ImageTestProbe.bounded()) {
                awaitReleased();
                Bundle afterVisible = ImageTestProbe.snapshot();
                require(afterVisible.getLong("decodes_started") - afterCancel.getLong("decodes_started") == 1);
                require(afterVisible.getLong("encoded_bytes") == 0);
            }
            samples.values.putInt("cancelled_content_callbacks", old.stream().mapToInt(ticket -> ticket.callbacks.get()).sum());
            samples.values.putInt("pixel_fills", fills.get());
            samples.report(runner);
        } finally {
            pixels.open();
            runner.runOnMainSync(() -> {
                for (Ticket ticket : old) ticket.close();
                for (Ticket ticket : blockers) ticket.close();
                latest.close();
            });
        }
    }

    private static void encodedCache(Instrumentation runner, byte[] png) throws Exception {
        HashMap<String, Integer> reads = new HashMap<>();
        Images images = loader(runner, source -> {
            synchronized (reads) { reads.merge(source, 1, Integer::sum); }
            return Arrays.copyOf(png, 1 << 20);
        });
        ArrayList<String> sources = new ArrayList<>();
        try (Samples samples = new Samples("encoded_cache_eviction")) {
            for (int i = 0; i < 36; i++) {
                String source = uri();
                sources.add(source);
                info(runner, images, source);
            }
            String first = sources.get(0), last = sources.get(sources.size() - 1);
            info(runner, images, last);
            info(runner, images, first);
            synchronized (reads) {
                require(reads.get(first) == 2 && reads.get(last) == 1);
                samples.values.putInt("oldest_source_reads", reads.get(first));
                samples.values.putInt("newest_source_reads", reads.get(last));
            }
            samples.values.putInt("prefetched_sources", sources.size());
            samples.values.putInt("encoded_bytes_per_source", 1 << 20);
            samples.report(runner);
        }
    }

    private static void info(Instrumentation runner, Images images, String source) throws Exception {
        CountDownLatch ready = new CountDownLatch(1);
        AtomicInteger ok = new AtomicInteger();
        runner.runOnMainSync(() -> images.info(source, (width, height, error) -> {
            if (width == 320 && height == 180 && error == null) ok.incrementAndGet();
            ready.countDown();
        }));
        await(ready);
        require(ok.get() == 1);
    }

    private static void failureRetry(Instrumentation runner, byte[] png) throws Exception {
        AtomicInteger calls = new AtomicInteger();
        Images images = loader(runner, source -> calls.getAndIncrement() == 0 ? new byte[] { 1, 2, 3 } : png);
        String source = uri();
        Ticket first = new Ticket(images, source, false, new CountDownLatch(1));
        Ticket retry = new Ticket(images, source, false, new CountDownLatch(1));
        try {
            runner.runOnMainSync(first::start);
            await(first.done);
            require(first.failed);
            runner.runOnMainSync(retry::start);
            retry.awaitSuccess();
            require(calls.get() == 2);
        } finally { runner.runOnMainSync(() -> { first.close(); retry.close(); }); }
    }

    private static final class Gate {
        final CountDownLatch entered = new CountDownLatch(1), release = new CountDownLatch(1);
        void enter() {
            entered.countDown();
            long deadline = SystemClock.elapsedRealtime() + 5000;
            boolean interrupted = false;
            while (release.getCount() != 0) {
                long remaining = deadline - SystemClock.elapsedRealtime();
                if (remaining <= 0) break;
                try { release.await(remaining, TimeUnit.MILLISECONDS); }
                catch (InterruptedException ignored) { interrupted = true; }
            }
            if (interrupted) Thread.currentThread().interrupt();
        }
        void open() { release.countDown(); }
    }

    private static final class Ticket implements Images.Callback {
        final Images images;
        final String uri;
        final boolean pixels;
        final CountDownLatch done;
        final AtomicInteger callbacks = new AtomicInteger();
        volatile boolean failed;
        boolean closed;
        Images.Image result;

        Ticket(Images images, String uri, boolean pixels, CountDownLatch done) {
            this.images = images; this.uri = uri; this.pixels = pixels; this.done = done;
        }
        void start() {
            Images.Image cached = images.request(uri, 128, 0, 0, 0, pixels, this);
            if (cached != null) done(cached, null);
        }
        @Override public void done(Images.Image image, String error) {
            callbacks.incrementAndGet();
            if (closed) return;
            failed = image == null || error != null || Looper.myLooper() != Looper.getMainLooper();
            if (image != null) result = image.retain();
            done.countDown();
        }
        void awaitSuccess() throws InterruptedException { await(done); require(!failed); }
        void close() {
            if (closed) return;
            closed = true;
            images.cancel(uri, 128, 0, 0, 0, pixels, this);
            if (result != null) { result.release(); result = null; }
        }
    }

    private static final class Samples implements AutoCloseable {
        final Bundle values = new Bundle(), before = ImageTestProbe.snapshot();
        final ScheduledExecutorService timer = Executors.newSingleThreadScheduledExecutor(work -> {
            Thread thread = new Thread(work, "image-test-samples"); thread.setDaemon(true); return thread;
        });
        final HashMap<String, Long> peaks = new HashMap<>();
        boolean closed;

        Samples(String name) {
            values.putString("image_queue_metric", name);
            values.putString("pipeline", ImageTestProbe.bounded() ? "bounded" : "upstream");
            values.putBoolean("pipeline_telemetry", ImageTestProbe.bounded());
            timer.scheduleAtFixedRate(this::sample, 0, 10, TimeUnit.MILLISECONDS);
        }
        synchronized void sample() {
            if (closed) return;
            Runtime runtime = Runtime.getRuntime();
            peaks.merge("java_heap_bytes", runtime.totalMemory() - runtime.freeMemory(), Math::max);
            peaks.merge("native_heap_bytes", Debug.getNativeHeapAllocatedSize(), Math::max);
            Bundle current = ImageTestProbe.snapshot();
            for (String key : new String[] { "read_queued", "read_active", "decode_queued", "decode_active", "encoded_bytes", "sources" }) {
                if (current.containsKey(key)) peaks.merge(key, current.getLong(key), Math::max);
            }
        }
        void report(Instrumentation runner) {
            close();
            synchronized (this) { for (var peak : peaks.entrySet()) values.putLong("peak_" + peak.getKey(), peak.getValue()); }
            Bundle after = ImageTestProbe.snapshot();
            for (String key : before.keySet()) {
                if (!key.endsWith("active") && !key.endsWith("queued") && !key.equals("encoded_bytes") && !key.equals("sources")) values.putLong("delta_" + key, after.getLong(key) - before.getLong(key));
            }
            runner.sendStatus(0, values);
        }
        @Override public synchronized void close() { if (!closed) { sample(); closed = true; timer.shutdownNow(); } }
    }

    private static final class Trace implements AutoCloseable {
        File file;
        boolean started;

        static Trace start(Instrumentation runner, boolean requested) throws Exception {
            Trace trace = new Trace();
            if (!requested) return trace;
            boolean debug = (runner.getTargetContext().getApplicationInfo().flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0;
            require(debug && (Build.HARDWARE.equals("ranchu") || Build.HARDWARE.equals("goldfish")));
            trace.file = File.createTempFile("image-queue-", ".trace", runner.getTargetContext().getCacheDir());
            try {
                Debug.startMethodTracing(trace.file.getAbsolutePath(), 8 << 20, 0);
                trace.started = true;
                return trace;
            } catch (Throwable error) {
                trace.close();
                throw error;
            }
        }
        void finish(Bundle result) throws Exception {
            result.putBoolean("method_trace", started);
            if (!started) return;
            Debug.stopMethodTracing(); started = false;
            require(file.length() <= 10L << 20);
            byte[] bytes = Files.readAllBytes(file.toPath());
            DIAGNOSTICS.get().putInt("trace_bytes", bytes.length);
            int data = indexOf(bytes, "*end\n".getBytes(StandardCharsets.US_ASCII)) + 5;
            DIAGNOSTICS.get().putInt("trace_binary_start", data);
            require(data >= 5 && data + 18 <= bytes.length);
            String header = new String(bytes, 0, data, StandardCharsets.UTF_8);
            require(!header.contains("data-file-overflow=true"));
            HashMap<Long, String> wanted = new HashMap<>();
            for (String line : header.split("\n")) {
                String[] parts = line.split("\t");
                if (parts.length >= 3 && (parts[1].replace('.', '/').equals("com/longbridge/nsh/Images") || parts[1].replace('.', '/').equals("Lcom/longbridge/nsh/Images;"))
                        && (parts[2].equals("decode") || parts[2].equals("uploadSoon"))) wanted.put(Long.decode(parts[0]), parts[2]);
            }
            DIAGNOSTICS.get().putInt("trace_methods_found", wanted.size());
            require(bytes[data] == 'S' && bytes[data + 1] == 'L' && bytes[data + 2] == 'O' && bytes[data + 3] == 'W');
            int version = u16(bytes, data + 4), offset = u16(bytes, data + 6);
            DIAGNOSTICS.get().putInt("trace_version", version);
            DIAGNOSTICS.get().putInt("trace_record_offset", offset);
            require(version >= 1 && version <= 3);
            int record = version == 1 ? 9 : version == 2 ? 10 : u16(bytes, data + 16);
            DIAGNOSTICS.get().putInt("trace_record_size", record);
            int thread = version == 1 ? 1 : 2;
            require(record >= thread + 4 && offset >= 16);
            long decoded = 0, uploaded = 0;
            for (int at = data + offset; at + record <= bytes.length; at += record) {
                long call = u32(bytes, at + thread);
                if ((call & 3) != 0) continue;
                String method = wanted.get(call & ~3L);
                if ("decode".equals(method)) decoded++;
                if ("uploadSoon".equals(method)) uploaded++;
            }
            DIAGNOSTICS.get().putLong("trace_decode_entries", decoded);
            DIAGNOSTICS.get().putLong("trace_upload_entries", uploaded);
            require(decoded > 0);
            result.putLong("trace_decode_entries", decoded);
            result.putLong("trace_upload_entries", uploaded);
            if (ImageTestProbe.bounded()) require(decoded == 1);
            else require(decoded == 25);
        }
        @Override public void close() {
            try { if (started) { Debug.stopMethodTracing(); started = false; } }
            finally { if (file != null) { boolean removed = file.delete(); file = null; require(removed); } }
        }
    }

    private static int indexOf(byte[] bytes, byte[] token) {
        outer: for (int i = 0; i <= bytes.length - token.length; i++) {
            for (int j = 0; j < token.length; j++) if (bytes[i + j] != token[j]) continue outer;
            return i;
        }
        return -1;
    }
    private static void awaitReleased() throws InterruptedException {
        long deadline = SystemClock.elapsedRealtime() + 3000;
        while (SystemClock.elapsedRealtime() < deadline) {
            Bundle current = ImageTestProbe.snapshot();
            if (current.getLong("encoded_bytes") == 0 && current.getLong("read_active") == 0 && current.getLong("decode_active") == 0) return;
            Thread.sleep(10);
        }
        throw new AssertionError("Synthetic image work did not release its inputs");
    }
    private static int u16(byte[] b, int at) { return (b[at] & 255) | ((b[at + 1] & 255) << 8); }
    private static long u32(byte[] b, int at) { return (b[at] & 255L) | ((b[at + 1] & 255L) << 8) | ((b[at + 2] & 255L) << 16) | ((b[at + 3] & 255L) << 24); }
    private static void await(CountDownLatch ready) throws InterruptedException { require(ready.await(15, TimeUnit.SECONDS)); }
    private static void require(boolean condition) { if (!condition) throw new AssertionError("Synthetic image queue check failed"); }
}
