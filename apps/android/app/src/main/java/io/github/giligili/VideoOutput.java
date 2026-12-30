package io.github.giligili;

import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.TextureView;
import android.view.View;
import android.widget.FrameLayout;
import androidx.media3.common.Player;

/** One decoder target. During a switch the previous view may briefly
 * display its last buffer, without copying it into application memory. */
final class VideoOutput {
    sealed interface Mode permits Mode.Hidden, Mode.Direct, Mode.TexturePending,
            Mode.Texture, Mode.SwitchingToTexture, Mode.SwitchingToDirect {
        enum Kind { HIDDEN, DIRECT, TEXTURE_PENDING, TEXTURE, SWITCHING_TO_TEXTURE, SWITCHING_TO_DIRECT }
        Kind kind();

        final class Hidden implements Mode {
            static final Hidden INSTANCE = new Hidden();
            private Hidden() {}
            @Override public Kind kind() { return Kind.HIDDEN; }
        }
        final class Direct implements Mode {
            static final Direct INSTANCE = new Direct();
            private Direct() {}
            @Override public Kind kind() { return Kind.DIRECT; }
        }
        record TexturePending(PictureTransform transform) implements Mode {
            @Override public Kind kind() { return Kind.TEXTURE_PENDING; }
        }
        record Texture(TextureView view, PictureTransform transform) implements Mode {
            @Override public Kind kind() { return Kind.TEXTURE; }
        }
        record SwitchingToTexture(TextureView view, PictureTransform transform) implements Mode {
            @Override public Kind kind() { return Kind.SWITCHING_TO_TEXTURE; }
        }
        record SwitchingToDirect(TextureView outgoing) implements Mode {
            @Override public Kind kind() { return Kind.SWITCHING_TO_DIRECT; }
        }
    }

    private final FrameLayout stage;
    private final SurfaceView direct;
    private Mode mode = Mode.Hidden.INSTANCE;
    private final Runnable finish = this::retire;
    private Runnable surfaceReady;

    VideoOutput(FrameLayout stage) {
        this.stage = stage;
        direct = new SurfaceView(stage.getContext());
        direct.setVisibility(View.GONE);
        direct.getHolder().addCallback(new SurfaceHolder.Callback() {
            @Override public void surfaceCreated(SurfaceHolder holder) {
                if (surfaceReady != null) surfaceReady.run();
            }
            @Override public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {}
            @Override public void surfaceDestroyed(SurfaceHolder holder) {}
        });
        add(direct, 0);
    }

    void onDirectSurfaceReady(Runnable listener) {
        surfaceReady = listener;
    }

    Surface directSurface() {
        return switch (mode.kind()) {
            case DIRECT, SWITCHING_TO_DIRECT -> direct.getHolder().getSurface();
            case HIDDEN, TEXTURE_PENDING, TEXTURE, SWITCHING_TO_TEXTURE -> null;
        };
    }

    private void add(View view, int index) {
        view.setFocusable(false);
        view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        stage.addView(view, index, new FrameLayout.LayoutParams(-1, -1));
    }

    private TextureView createTexture(boolean opaque) {
        TextureView view = new TextureView(stage.getContext());
        view.setOpaque(opaque);
        add(view, 1);
        return view;
    }

    private TextureView currentTexture() {
        return switch (mode.kind()) {
            case HIDDEN, DIRECT, TEXTURE_PENDING -> null;
            case TEXTURE -> ((Mode.Texture) mode).view();
            case SWITCHING_TO_TEXTURE -> ((Mode.SwitchingToTexture) mode).view();
            case SWITCHING_TO_DIRECT -> ((Mode.SwitchingToDirect) mode).outgoing();
        };
    }

    boolean transformed() {
        return switch (mode.kind()) {
            case HIDDEN, DIRECT, SWITCHING_TO_DIRECT -> false;
            case TEXTURE_PENDING, TEXTURE, SWITCHING_TO_TEXTURE -> true;
        };
    }

    View view() {
        return switch (mode.kind()) {
            case TEXTURE -> ((Mode.Texture) mode).view();
            case SWITCHING_TO_TEXTURE -> ((Mode.SwitchingToTexture) mode).view();
            case HIDDEN, DIRECT, TEXTURE_PENDING, SWITCHING_TO_DIRECT -> direct;
        };
    }

    PictureTransform orientation() {
        return switch (mode.kind()) {
            case TEXTURE_PENDING -> ((Mode.TexturePending) mode).transform();
            case TEXTURE -> ((Mode.Texture) mode).transform();
            case SWITCHING_TO_TEXTURE -> ((Mode.SwitchingToTexture) mode).transform();
            case HIDDEN, DIRECT, SWITCHING_TO_DIRECT -> PictureTransform.IDENTITY;
        };
    }

    void configure(boolean video, PictureTransform next, Player player, boolean hasFrame) {
        if (!video) {
            cancelTimer();
            removeTexture(currentTexture());
            direct.setVisibility(View.GONE);
            mode = Mode.Hidden.INSTANCE;
            stage.requestLayout();
            return;
        }
        boolean wantTransform = !next.equals(PictureTransform.IDENTITY);
        if (!wantTransform) {
            switch (mode.kind()) {
                case DIRECT, SWITCHING_TO_DIRECT -> {}
                case HIDDEN, TEXTURE_PENDING -> {
                    direct.setVisibility(View.VISIBLE);
                    mode = Mode.Direct.INSTANCE;
                    if (player != null) player.setVideoSurfaceView(direct);
                }
                case SWITCHING_TO_TEXTURE -> {
                    cancelTimer();
                    removeTexture(((Mode.SwitchingToTexture) mode).view());
                    direct.setVisibility(View.VISIBLE);
                    mode = Mode.Direct.INSTANCE;
                    if (player != null) player.setVideoSurfaceView(direct);
                }
                case TEXTURE -> {
                    TextureView outgoing = ((Mode.Texture) mode).view();
                    cancelTimer();
                    direct.setVisibility(View.VISIBLE);
                    if (player != null && hasFrame) {
                        mode = new Mode.SwitchingToDirect(outgoing);
                        stage.postDelayed(finish, 750);
                        player.setVideoSurfaceView(direct);
                    } else {
                        removeTexture(outgoing);
                        mode = Mode.Direct.INSTANCE;
                        if (player != null) player.setVideoSurfaceView(direct);
                    }
                }
            }
            stage.requestLayout();
            return;
        }
        switch (mode.kind()) {
            case TEXTURE_PENDING -> mode = new Mode.TexturePending(next);
            case TEXTURE -> mode = new Mode.Texture(((Mode.Texture) mode).view(), next);
            case SWITCHING_TO_TEXTURE -> mode = new Mode.SwitchingToTexture(((Mode.SwitchingToTexture) mode).view(), next);
            case SWITCHING_TO_DIRECT -> {
                TextureView reused = ((Mode.SwitchingToDirect) mode).outgoing();
                cancelTimer();
                direct.setVisibility(View.GONE);
                reused.setOpaque(true);
                mode = new Mode.Texture(reused, next);
                if (player != null) player.setVideoTextureView(reused);
            }
            case HIDDEN -> {
                direct.setVisibility(View.GONE);
                if (player != null) {
                    TextureView tv = createTexture(true);
                    mode = new Mode.Texture(tv, next);
                    player.setVideoTextureView(tv);
                } else {
                    mode = new Mode.TexturePending(next);
                }
            }
            case DIRECT -> {
                cancelTimer();
                if (player != null && hasFrame) {
                    TextureView tv = createTexture(false);
                    mode = new Mode.SwitchingToTexture(tv, next);
                    stage.postDelayed(finish, 750);
                    player.setVideoTextureView(tv);
                } else if (player != null) {
                    direct.setVisibility(View.GONE);
                    TextureView tv = createTexture(true);
                    mode = new Mode.Texture(tv, next);
                    player.setVideoTextureView(tv);
                } else {
                    direct.setVisibility(View.GONE);
                    mode = new Mode.TexturePending(next);
                }
            }
        }
        stage.requestLayout();
    }

    void connect(Player player) {
        switch (mode.kind()) {
            case HIDDEN, DIRECT -> {
                direct.setVisibility(View.VISIBLE);
                mode = Mode.Direct.INSTANCE;
                player.setVideoSurfaceView(direct);
            }
            case SWITCHING_TO_DIRECT -> {
                direct.setVisibility(View.VISIBLE);
                player.setVideoSurfaceView(direct);
            }
            case TEXTURE_PENDING -> {
                PictureTransform transform = ((Mode.TexturePending) mode).transform();
                TextureView tv = createTexture(true);
                mode = new Mode.Texture(tv, transform);
                player.setVideoTextureView(tv);
            }
            case TEXTURE -> player.setVideoTextureView(((Mode.Texture) mode).view());
            case SWITCHING_TO_TEXTURE -> player.setVideoTextureView(((Mode.SwitchingToTexture) mode).view());
        }
    }

    void firstFrame() {
        switch (mode.kind()) {
            case SWITCHING_TO_TEXTURE, SWITCHING_TO_DIRECT -> stage.postOnAnimation(finish);
            case HIDDEN, DIRECT, TEXTURE_PENDING, TEXTURE -> {}
        }
    }

    void disconnect(Player player) {
        cancelTimer();
        switch (mode.kind()) {
            case TEXTURE -> {
                TextureView tv = ((Mode.Texture) mode).view();
                PictureTransform transform = ((Mode.Texture) mode).transform();
                player.clearVideoTextureView(tv);
                removeTexture(tv);
                mode = new Mode.TexturePending(transform);
            }
            case SWITCHING_TO_TEXTURE -> {
                TextureView tv = ((Mode.SwitchingToTexture) mode).view();
                PictureTransform transform = ((Mode.SwitchingToTexture) mode).transform();
                player.clearVideoTextureView(tv);
                removeTexture(tv);
                direct.setVisibility(View.GONE);
                mode = new Mode.TexturePending(transform);
            }
            case SWITCHING_TO_DIRECT -> {
                TextureView outgoing = ((Mode.SwitchingToDirect) mode).outgoing();
                player.clearVideoSurfaceView(direct);
                removeTexture(outgoing);
                mode = Mode.Direct.INSTANCE;
            }
            case HIDDEN, DIRECT, TEXTURE_PENDING -> player.clearVideoSurfaceView(direct);
        }
    }

    void layout(int x, int y, int w, int h) {
        switch (mode.kind()) {
            case TEXTURE -> {
                Mode.Texture t = (Mode.Texture) mode;
                t.transform().layout(t.view(), x, y, w, h);
            }
            case SWITCHING_TO_TEXTURE -> {
                Mode.SwitchingToTexture t = (Mode.SwitchingToTexture) mode;
                t.transform().layout(t.view(), x, y, w, h);
            }
            case HIDDEN, DIRECT, TEXTURE_PENDING, SWITCHING_TO_DIRECT -> direct.layout(x, y, x + w, y + h);
        }
    }

    private void cancelTimer() {
        stage.removeCallbacks(finish);
    }

    private void retire() {
        cancelTimer();
        switch (mode.kind()) {
            case SWITCHING_TO_TEXTURE -> {
                Mode.SwitchingToTexture s = (Mode.SwitchingToTexture) mode;
                direct.setVisibility(View.GONE);
                s.view().setOpaque(true);
                mode = new Mode.Texture(s.view(), s.transform());
            }
            case SWITCHING_TO_DIRECT -> {
                TextureView outgoing = ((Mode.SwitchingToDirect) mode).outgoing();
                direct.setVisibility(View.VISIBLE);
                removeTexture(outgoing);
                mode = Mode.Direct.INSTANCE;
            }
            case HIDDEN, DIRECT, TEXTURE_PENDING, TEXTURE -> {}
        }
    }

    private void removeTexture(TextureView view) {
        if (view != null) stage.removeView(view);
    }
}
