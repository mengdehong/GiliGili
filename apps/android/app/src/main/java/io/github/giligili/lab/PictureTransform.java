package io.github.giligili.lab;

import android.view.TextureView;
import java.util.List;

/** Signed orthogonal columns from media_core::playback::Picture. */
record PictureTransform(int a, int b, int c, int d) {
    static final PictureTransform IDENTITY = new PictureTransform(1, 0, 0, 1);

    static PictureTransform read(Object value) {
        if (!(value instanceof List<?> values) || values.size() != 4) return IDENTITY;
        int[] m = new int[4];
        for (int i = 0; i < 4; i++) {
            if (!(values.get(i) instanceof Number n) || n.doubleValue() != n.intValue()
                    || n.intValue() < -1 || n.intValue() > 1) return IDENTITY;
            m[i] = n.intValue();
        }
        int a = m[0], b = m[1], c = m[2], d = m[3];
        if (a*a + b*b != 1 || c*c + d*d != 1 || a*c + b*d != 0) return IDENTITY;
        return new PictureTransform(a, b, c, d);
    }

    boolean exchangesAxes() { return a == 0; }

    // Rotate the View itself. TextureView.setTransform may wait for another
    // decoded frame, leaving a paused mirror visibly unchanged. The two
    // columns decompose into a local reflection and at most one quarter turn.
    void layout(TextureView view, int x, int y, int width, int height) {
        boolean swap = exchangesAxes();
        int w = swap ? height : width, h = swap ? width : height;
        int left = x + (width - w) / 2, top = y + (height - h) / 2;
        view.layout(left, top, left + w, top + h);
        view.setScaleX(swap ? b : a);
        view.setScaleY(swap ? -c : d);
        view.setRotation(swap ? 90f : 0f);
    }
}
