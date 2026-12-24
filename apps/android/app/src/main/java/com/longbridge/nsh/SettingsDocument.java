package com.longbridge.nsh;

import android.app.Activity;
import android.content.ContentResolver;
import android.content.Intent;
import android.net.Uri;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

final class SettingsDocument {
    static final int CREATE = 0x474c;
    private record Export(String text, NshHostReply reply) {}
    private Export pending;

    void create(Activity activity, Object value, NshHostReply reply) {
        if (pending != null || !(value instanceof String text) || text.isEmpty()) {
            reply.reject("Cannot start settings export");
            return;
        }
        Intent intent = new Intent(Intent.ACTION_CREATE_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("application/json")
                .putExtra(Intent.EXTRA_TITLE, "giligili-mobile-settings.json");
        pending = new Export(text, reply);
        try {
            activity.startActivityForResult(intent, CREATE);
        } catch (RuntimeException failure) {
            pending = null;
            reply.reject("Cannot open document picker");
        }
    }

    void finish(ContentResolver resolver, int result, Intent data) {
        Export job = pending;
        pending = null;
        if (job == null) return;
        if (result != Activity.RESULT_OK) {
            job.reply().resolve(false);
            return;
        }
        Uri uri = data == null ? null : data.getData();
        if (uri == null || !ContentResolver.SCHEME_CONTENT.equals(uri.getScheme())) {
            job.reply().reject("Invalid document");
            return;
        }
        new Thread(() -> {
            try (OutputStream output = resolver.openOutputStream(uri, "wt")) {
                if (output == null) throw new IOException();
                output.write(job.text().getBytes(StandardCharsets.UTF_8));
            } catch (IOException | RuntimeException failure) {
                job.reply().reject("Cannot write settings document");
                return;
            }
            job.reply().resolve(true);
        }, "giligili-export").start();
    }
}
