package com.longbridge.nsh;

import android.app.Instrumentation;
import android.graphics.Bitmap;
import android.os.Bundle;
import android.os.Looper;
import android.os.SystemClock;
import java.io.ByteArrayOutputStream;
import java.util.ArrayList;
import java.util.UUID;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;

public final class ImageTest {
    private ImageTest() {}

    public static void run(Instrumentation runner) {
        run(runner, false);
    }

    public static void run(Instrumentation runner, boolean imageTrace) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            throw new IllegalStateException("Run image checks on the instrumentation thread");
        }
        byte[] landscape = png(1600, 900);
        runCase(runner, "target_decode", () -> targetDecode(runner, landscape));
        runCase(runner, "cover_decode", () -> coverDecode(runner));
        runCase(runner, "shared_read_variant_and_cache", () -> sharedRead(runner, landscape));
        runCase(runner, "cancel_one_subscriber", () -> cancelSubscriber(runner, landscape));
        runCase(runner, "cancel_scroll_batch", () -> cancelBatch(runner, landscape));
        ImageTestQueue.run(runner, imageTrace);
    }

    private interface Check { void run() throws Exception; }

    private static void runCase(Instrumentation runner, String name, Check check) {
        Bundle result = new Bundle();
        result.putString("image_test", name);
        try {
            check.run();
            result.putString("status", "passed");
            runner.sendStatus(0, result);
        } catch (Throwable ignored) {
            result.putString("status", "failed");
            runner.sendStatus(0, result);
            throw new AssertionError("image_" + name);
        }
    }

    static String source() {
        return "asset:/synthetic-image-test/" + UUID.randomUUID();
    }

    private static byte[] png(int width, int height) {
        Bitmap bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        try {
            bitmap.eraseColor(0xff357acc);
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            require(bitmap.compress(Bitmap.CompressFormat.PNG, 100, bytes));
            return bytes.toByteArray();
        } finally {
            bitmap.recycle();
        }
    }

    static Images loader(Instrumentation runner, Images.AssetReader reader) {
        AtomicReference<Images> images = new AtomicReference<>();
        runner.runOnMainSync(() -> images.set(new Images(reader)));
        return images.get();
    }

    private static void targetDecode(Instrumentation runner, byte[] bytes) throws Exception {
        AtomicInteger reads = new AtomicInteger();
        Images images = loader(runner, uri -> { reads.incrementAndGet(); return bytes; });
        Ticket ticket = new Ticket(images, source(), 150, 0, 0);
        try {
            runner.runOnMainSync(ticket::start);
            ticket.await();
            Bitmap bitmap = ticket.bitmap();
            require(ticket.image.width == 1600 && ticket.image.height == 900);
            require(bitmap.getWidth() >= 150 && bitmap.getWidth() < 300);
            require(Math.abs(bitmap.getWidth() / (double) bitmap.getHeight() - 1600. / 900.) < .03);
            require(bitmap.getPixel(bitmap.getWidth() / 2, bitmap.getHeight() / 2) == 0xff357acc);
            require(bitmap.getAllocationByteCount() < 300 * 170 * 4);
            require(reads.get() == 1);
            metric(runner, "target_decode", bitmap, -1, reads.get());
        } finally { runner.runOnMainSync(ticket::close); }
    }

    private static void coverDecode(Instrumentation runner) throws Exception {
        byte[] bytes = png(768, 2304);
        Images images = loader(runner, uri -> bytes);
        Ticket ticket = new Ticket(images, source(), 288, 288, 162);
        try {
            runner.runOnMainSync(ticket::start);
            ticket.await();
            Bitmap bitmap = ticket.bitmap();
            require(ticket.image.width == 768 && ticket.image.height == 2304);
            require(bitmap.getWidth() >= 288 && bitmap.getHeight() >= 162);
            require(bitmap.getWidth() <= 289 && bitmap.getHeight() <= 865);
            require(Math.abs(bitmap.getHeight() / (double) bitmap.getWidth() - 3.) < .03);
            require(bitmap.getAllocationByteCount() < 289 * 866 * 4);
            metric(runner, "cover_decode", bitmap, -1, 1);
        } finally { runner.runOnMainSync(ticket::close); }
    }

    private static void sharedRead(Instrumentation runner, byte[] bytes) throws Exception {
        AtomicInteger reads = new AtomicInteger();
        Images images = loader(runner, uri -> { reads.incrementAndGet(); return bytes; });
        String uri = source();
        Ticket first = new Ticket(images, uri, 150, 0, 0);
        Ticket second = new Ticket(images, uri, 150, 0, 0);
        Ticket larger = new Ticket(images, uri, 300, 0, 0);
        Ticket cached = new Ticket(images, uri, 150, 0, 0);
        try {
            runner.runOnMainSync(() -> { first.start(); second.start(); larger.start(); });
            first.await(); second.await(); larger.await();
            require(reads.get() == 1);
            require(first.bitmap() == second.bitmap());
            require(larger.bitmap().getWidth() > first.bitmap().getWidth());
            runner.runOnMainSync(cached::start);
            cached.await();
            require(cached.cacheHit && cached.bitmap() == first.bitmap());
            require(reads.get() == 1);
            metric(runner, "shared_read_variant_and_cache", first.bitmap(), -1, reads.get());
        } finally {
            runner.runOnMainSync(() -> { first.close(); second.close(); larger.close(); cached.close(); });
        }
    }

    private static void cancelSubscriber(Instrumentation runner, byte[] bytes) throws Exception {
        CountDownLatch entered = new CountDownLatch(1), release = new CountDownLatch(1);
        AtomicInteger reads = new AtomicInteger();
        Images images = loader(runner, uri -> {
            reads.incrementAndGet();
            entered.countDown();
            boundedGate(release);
            return bytes;
        });
        String uri = source();
        Ticket cancelled = new Ticket(images, uri, 150, 0, 0);
        Ticket visible = new Ticket(images, uri, 150, 0, 0);
        try {
            runner.runOnMainSync(() -> { cancelled.start(); visible.start(); });
            await(entered);
            runner.runOnMainSync(cancelled::close);
            release.countDown();
            visible.await();
            runner.runOnMainSync(() -> require(cancelled.callbacks == 0));
            require(reads.get() == 1);
            require(visible.bitmap().getWidth() >= 150);
        } finally {
            release.countDown();
            runner.runOnMainSync(() -> { cancelled.close(); visible.close(); });
        }
    }

    private static void cancelBatch(Instrumentation runner, byte[] bytes) throws Exception {
        CountDownLatch release = new CountDownLatch(1);
        AtomicInteger reads = new AtomicInteger();
        Images images = loader(runner, uri -> {
            reads.incrementAndGet();
            boundedGate(release);
            return bytes;
        });
        ArrayList<Ticket> old = new ArrayList<>();
        for (int i = 0; i < 32; i++) old.add(new Ticket(images, source(), 150, 0, 0));
        Ticket visible = new Ticket(images, source(), 150, 0, 0);
        long started = SystemClock.elapsedRealtime();
        try {
            runner.runOnMainSync(() -> {
                for (Ticket ticket : old) ticket.start();
                for (Ticket ticket : old) ticket.close();
                visible.start();
            });
            release.countDown();
            visible.await();
            long elapsed = SystemClock.elapsedRealtime() - started;
            runner.runOnMainSync(() -> { for (Ticket ticket : old) require(ticket.callbacks == 0); });
            metric(runner, "cancel_scroll_batch", visible.bitmap(), elapsed, reads.get());
        } finally {
            release.countDown();
            runner.runOnMainSync(() -> { for (Ticket ticket : old) ticket.close(); visible.close(); });
        }
    }

    private static void boundedGate(CountDownLatch release) {
        long deadline = SystemClock.elapsedRealtime() + 2000;
        boolean interrupted = false;
        while (release.getCount() != 0) {
            long left = deadline - SystemClock.elapsedRealtime();
            if (left <= 0) break;
            try { release.await(left, TimeUnit.MILLISECONDS); }
            catch (InterruptedException ignored) { interrupted = true; }
        }
        if (interrupted) Thread.currentThread().interrupt();
    }

    private static void metric(Instrumentation runner, String name, Bitmap bitmap, long elapsed, int reads) {
        Bundle values = new Bundle();
        values.putString("image_metric", name);
        values.putInt("decoded_width", bitmap.getWidth());
        values.putInt("decoded_height", bitmap.getHeight());
        values.putInt("allocation_bytes", bitmap.getAllocationByteCount());
        if (elapsed >= 0) values.putLong("elapsed_ms", elapsed);
        values.putInt("asset_reads", reads);
        runner.sendStatus(0, values);
    }

    static final class Ticket implements Images.Callback {
        final Images images;
        final String uri;
        final int target, coverWidth, coverHeight;
        final CountDownLatch ready = new CountDownLatch(1);
        volatile Images.Image image;
        volatile boolean failed;
        boolean closed, cacheHit;
        int callbacks;

        Ticket(Images images, String uri, int target, int coverWidth, int coverHeight) {
            this.images = images; this.uri = uri; this.target = target;
            this.coverWidth = coverWidth; this.coverHeight = coverHeight;
        }

        void start() {
            Images.Image cached = images.request(uri, target, coverWidth, coverHeight, 0, false, this);
            if (cached != null) { cacheHit = true; done(cached, null); }
        }

        @Override public void done(Images.Image result, String error) {
            callbacks++;
            if (closed) return;
            failed = result == null || error != null || Looper.myLooper() != Looper.getMainLooper();
            if (result != null) image = result.retain();
            ready.countDown();
        }

        void await() throws InterruptedException {
            ImageTest.await(ready);
            require(!failed && image != null);
        }

        Bitmap bitmap() { require(image != null && image.content instanceof Bitmap); return (Bitmap) image.content; }

        void close() {
            if (closed) return;
            closed = true;
            images.cancel(uri, target, coverWidth, coverHeight, 0, false, this);
            if (image != null) { image.release(); image = null; }
        }
    }

    private static void await(CountDownLatch done) throws InterruptedException {
        if (!done.await(15, TimeUnit.SECONDS)) throw new AssertionError("Synthetic image timeout");
    }

    private static void require(boolean condition) {
        if (!condition) throw new AssertionError("Synthetic image behavior failed");
    }
}
