package com.longbridge.nsh;

import android.app.Activity;
import android.app.Instrumentation;
import android.graphics.Bitmap;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.PixelCopy;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import java.io.ByteArrayOutputStream;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicInteger;

/** A local still with one-pixel stripes and an independent vertical position
 * marker. Observe the composed window, not a direct decoder result. */
public final class ImageRegionTest {
    private static final int W = 256, H = 16384;

    private ImageRegionTest() {}

    private static byte[] stripes() {
        Bitmap source = Bitmap.createBitmap(W, H, Bitmap.Config.ARGB_8888);
        try {
            int[] band = new int[W * W];
            for (int y = 0; y < H; y += W) {
                for (int n = 0; n < band.length; n++) {
                    band[n] = 0xff0000a0 | ((n % 2) * 255 << 16) | ((y / 64) << 8);
                }
                source.setPixels(band, 0, W, 0, y, W, W);
            }
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            check(source.compress(Bitmap.CompressFormat.PNG, 100, bytes), "encode");
            return bytes.toByteArray();
        } finally { source.recycle(); }
    }

    public static void run(Instrumentation runner, Activity host) throws Exception {
        byte[] bytes = stripes();
        AtomicInteger reads = new AtomicInteger();
        Images loader = ImageTest.loader(runner, uri -> { reads.incrementAndGet(); return bytes; });
        ImageTest.Ticket ticket = new ImageTest.Ticket(loader, ImageTest.source(), H/2, W/2, H/2);
        FrameLayout[] parent = new FrameLayout[1];
        ImageBox[] photo = new ImageBox[1];
        try {
            runner.runOnMainSync(ticket::start);
            ticket.await();
            check(ticket.bitmap().getWidth() == W/2 && ticket.bitmap().getHeight() == H/2, "preview");
            runner.runOnMainSync(() -> {
                parent[0] = new FrameLayout(host);
                host.addContentView(parent[0], new FrameLayout.LayoutParams(W, W));
                ImageBox image = new ImageBox(host, 1, (result, error) -> {}, (result, error) -> {});
                photo[0] = image;
                parent[0].addView(image, new FrameLayout.LayoutParams(W/2, H/2));
                image.setImage(ticket.image, 0);
            });
            runner.waitForIdleSync();
            ImageBox image = photo[0];
            runner.runOnMainSync(() -> {
                image.setPivotX(0);
                image.setPivotY(0);
                image.setScaleX(2);
                image.setScaleY(2);
            });
            int top = sample(runner, host, parent[0], 0);
            runner.runOnMainSync(() -> image.setTranslationY(-H/2));
            int middle = sample(runner, host, parent[0], H/2);
            for (int i = 0; i < 16; i++) {
                int y = i % 2 == 0 ? i * W : H - i * W;
                runner.runOnMainSync(() -> image.setTranslationY(-y));
                SystemClock.sleep(5);
            }
            runner.runOnMainSync(() -> image.setTranslationY(W-H));
            int end = sample(runner, host, parent[0], H-W);
            if (ImageTestProbe.bounded()) check(ImageTestProbe.activeRegions() == 1, "not attached");
            runner.runOnMainSync(() -> parent[0].setVisibility(View.INVISIBLE));
            released();
            runner.runOnMainSync(() -> {
                image.setTranslationY(0);
                parent[0].setVisibility(View.VISIBLE);
            });
            int restored = sample(runner, host, parent[0], 0);
            check(reads.get() == 1, "duplicate read");
            Bundle values = new Bundle();
            values.putString("image_region_metric", ImageTestProbe.bounded() ? "bounded" : "upstream");
            values.putInt("stripe_top", top);
            values.putInt("stripe_middle", middle);
            values.putInt("stripe_end", end);
            values.putInt("stripe_restored", restored);
            values.putInt("asset_reads", reads.get());
            runner.sendStatus(0, values);
        } finally {
            runner.runOnMainSync(() -> {
                if (photo[0] != null) photo[0].setImage(null, 0);
                if (parent[0] != null && parent[0].getParent() instanceof ViewGroup group) {
                    group.removeView(parent[0]);
                }
                ticket.close();
            });
            released();
        }
    }

    private static void released() {
        long until = SystemClock.uptimeMillis() + 3000;
        while (ImageTestProbe.activeRegions() != 0 && SystemClock.uptimeMillis() < until) {
            SystemClock.sleep(10);
        }
        check(ImageTestProbe.activeRegions() == 0, "not released");
    }

    private static int sample(Instrumentation runner, Activity host, View view, int y) throws Exception {
        long until = SystemClock.uptimeMillis() + 4000;
        int delta = -1, green = -1;
        Bitmap copy = Bitmap.createBitmap(W, W, Bitmap.Config.ARGB_8888);
        try {
            int[] pos = new int[2];
            runner.runOnMainSync(() -> view.getLocationInWindow(pos));
            Rect area = new Rect(pos[0], pos[1], pos[0]+W, pos[1]+W);
            int[] pixels = new int[W];
            Handler main = new Handler(Looper.getMainLooper());
            do {
                SystemClock.sleep(55);
                CountDownLatch done = new CountDownLatch(1);
                AtomicInteger status = new AtomicInteger(-1);
                runner.runOnMainSync(() -> PixelCopy.request(host.getWindow(), new Rect(area), copy, result -> {
                    status.set(result);
                    done.countDown();
                }, main));
                check(done.await(2, TimeUnit.SECONDS) && status.get() == PixelCopy.SUCCESS, "window copy");
                copy.getPixels(pixels, 0, W, 0, W/2, W, 1);
                int total = 0;
                for (int i = 8; i < W-8; i++) {
                    total += Math.abs(((pixels[i] >> 16) & 255) - ((pixels[i-1] >> 16) & 255));
                }
                delta = total / (W-16);
                green = (pixels[W/2] >> 8) & 255;
                if (Math.abs((pixels[W/2] & 255) - 160) <= 3 && Math.abs(green - y/64) <= 3
                        && (ImageTestProbe.bounded() ? delta >= 200 : delta <= 32)) {
                    return delta;
                }
            } while (SystemClock.uptimeMillis() < until);
        } finally { copy.recycle(); }
        throw new AssertionError("position=" + y + " stripe=" + delta + " marker=" + green + " regions=" + ImageTestProbe.activeRegions());
    }

    private static void check(boolean value, String reason) {
        if (!value) throw new AssertionError(reason);
    }
}
