package io.github.giligili.lab;

import android.view.SurfaceView;
import android.view.TextureView;
import android.view.View;
import android.widget.FrameLayout;
import androidx.media3.common.Player;

/** One decoder target. During a switch the previous view may briefly
 * display its last buffer, without copying it into application memory. */
final class VideoOutput {
    private final FrameLayout stage;
    private final SurfaceView direct;
    private TextureView texture;
    private PictureTransform transform = PictureTransform.IDENTITY;
    private boolean video;
    private boolean switching;
    private final Runnable finish = this::retire;

    VideoOutput(FrameLayout stage) {
        this.stage = stage;
        direct = new SurfaceView(stage.getContext());
        direct.setVisibility(View.GONE);
        add(direct, 0);
    }

    private void add(View view, int index) {
        view.setFocusable(false);
        view.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        stage.addView(view, index, new FrameLayout.LayoutParams(-1, -1));
    }

    boolean transformed() { return !transform.equals(PictureTransform.IDENTITY); }

    View view() { return transformed() && texture != null ? texture : direct; }

    PictureTransform orientation() { return transform; }

    void configure(boolean video, PictureTransform next, Player player, boolean hasFrame) {
        boolean wasTransformed = transformed();
        this.video = video;
        transform = video ? next : PictureTransform.IDENTITY;
        if (wasTransformed != transformed() && video && player != null) {
            cancel();
            switching = hasFrame;
            if (switching) stage.postDelayed(finish, 750);
            connect(player);
        }
        if (!video || !switching) retire();
        stage.requestLayout();
    }

    void connect(Player player) {
        if (transformed()) {
            if (texture == null) {
                texture = new TextureView(stage.getContext());
                // The initializing layer is transparent above the old frame.
                texture.setOpaque(!switching);
                add(texture, 1);
            }
            player.setVideoTextureView(texture);
        } else {
            direct.setVisibility(View.VISIBLE);
            player.setVideoSurfaceView(direct);
        }
    }

    void firstFrame() {
        if (!switching) return;
        // Give the compositor an opportunity to latch the submitted buffer.
        stage.postOnAnimation(finish);
    }

    void disconnect(Player player) {
        cancel();
        if (transformed() && texture != null) player.clearVideoTextureView(texture);
        else player.clearVideoSurfaceView(direct);
        removeTexture();
    }

    void layout(int x, int y, int w, int h) {
        if (transformed() && texture != null) transform.layout(texture, x, y, w, h);
        else direct.layout(x, y, x + w, y + h);
    }

    private void cancel() {
        switching = false;
        stage.removeCallbacks(finish);
    }

    private void retire() {
        cancel();
        direct.setVisibility(video && !transformed() ? View.VISIBLE : View.GONE);
        if (!transformed()) removeTexture();
        else if (texture != null) texture.setOpaque(true);
    }

    private void removeTexture() {
        if (texture == null) return;
        stage.removeView(texture);
        texture = null;
    }
}
