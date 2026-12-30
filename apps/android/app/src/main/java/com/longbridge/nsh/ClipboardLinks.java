package com.longbridge.nsh;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.Intent;
import android.view.WindowManager;
import io.github.giligili.HostDevice;

final class ClipboardLinks {
    static final String ENTRY = "io.github.giligili.PasteLink";
    private boolean enabled;
    private boolean consumed;
    private boolean requested;
    private long lastStamp = -1;

    void enable(boolean value) { enabled = value; }
    void stopped() { consumed = false; requested = false; }
    void shared() { consumed = true; requested = false; }

    boolean request(Intent intent) {
        if (intent.getComponent() == null || !ENTRY.equals(intent.getComponent().getClassName())) return false;
        requested = true;
        consumed = false;
        return true;
    }

    void check(Activity host, NshView app) {
        if (app == null || consumed || !(enabled || requested) || !host.hasWindowFocus()
                || host.isInPictureInPictureMode() || HostDevice.isTelevision(host)
                || (host.getWindow().getAttributes().flags & WindowManager.LayoutParams.FLAG_SECURE) != 0) return;
        boolean manual = requested;
        shared();
        ClipboardManager manager = host.getSystemService(ClipboardManager.class);
        try {
            ClipDescription info = manager.getPrimaryClipDescription();
            if (info != null && info.hasMimeType("text/*")
                    && (manual || (info.getTimestamp() != lastStamp && info.getTimestamp() > 0))
                    && (info.getExtras() == null || !info.getExtras().getBoolean(ClipDescription.EXTRA_IS_SENSITIVE))) {
                ClipData data = manager.getPrimaryClip();
                if (data != null && data.getItemCount() == 1) {
                    CharSequence text = data.getItemAt(0).getText();
                    if (text != null && !text.isEmpty() && text.length() <= 4096) {
                        lastStamp = info.getTimestamp();
                        if (manual) app.openText(text.toString(), "");
                        else app.send("giligili.clipboardSuggestion", text.toString());
                        return;
                    }
                }
            }
        } catch (SecurityException ignored) {}
        if (manual) android.widget.Toast.makeText(host, "没有可读取的链接", android.widget.Toast.LENGTH_SHORT).show();
    }
}
