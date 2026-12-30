package io.github.giligili;

import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Handler;
import android.os.SystemClock;
import android.view.KeyEvent;
import androidx.media3.common.Player;
import com.longbridge.nsh.MainActivity;
import java.util.Objects;
import java.util.function.BiConsumer;

@androidx.media3.common.util.UnstableApi
final class SystemPlayback {
    private final MediaSession session;
    final PendingIntent open;
    private String title;
    private String artist;
    private Bitmap artwork;
    private long duration = -1;
    private int state = -1;
    private long position;
    private long updatedAt;
    private float speed;
    private long actions;

    SystemPlayback(Context context, Handler handler, BiConsumer<String, Object> command) {
        session = new MediaSession(context, "GiliGili NSH playback");
        open = PendingIntent.getActivity(context, 0,
                new Intent(context, MainActivity.class).setAction(Intent.ACTION_MAIN)
                        .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP),
                PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT);
        session.setSessionActivity(open);
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { command.accept("play", null); }
            @Override public void onPause() { command.accept("pause", null); }
            @Override public void onStop() { command.accept("stop", null); }
            @Override public void onSeekTo(long positionMs) { command.accept("seek", positionMs); }
            @Override public void onSetPlaybackSpeed(float rate) { command.accept("rate", rate); }
            @Override public void onFastForward() { command.accept("forward", null); }
            @Override public void onRewind() { command.accept("rewind", null); }
            @Override public void onSkipToNext() { command.accept("next", null); }
            @Override public void onSkipToPrevious() { command.accept("previous", null); }
            @Override public boolean onMediaButtonEvent(Intent intent) {
                KeyEvent event = mediaKey(intent);
                if (event == null) return false;
                String action = switch (event.getKeyCode()) {
                    case KeyEvent.KEYCODE_MEDIA_PLAY -> "play";
                    case KeyEvent.KEYCODE_MEDIA_PAUSE -> "pause";
                    case KeyEvent.KEYCODE_MEDIA_STOP -> "stop";
                    case KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_HEADSETHOOK -> "toggle";
                    case KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> "forward";
                    case KeyEvent.KEYCODE_MEDIA_REWIND -> "rewind";
                    case KeyEvent.KEYCODE_MEDIA_NEXT -> "next";
                    case KeyEvent.KEYCODE_MEDIA_PREVIOUS -> "previous";
                    default -> null;
                };
                if (action == null) return false;
                if (event.getAction() == KeyEvent.ACTION_DOWN && event.getRepeatCount() == 0) command.accept(action, null);
                return true;
            }
        }, handler);
        session.setFlags(MediaSession.FLAG_HANDLES_MEDIA_BUTTONS | MediaSession.FLAG_HANDLES_TRANSPORT_CONTROLS);
    }

    void setActive(boolean active) {
        if (session.isActive() != active) session.setActive(active);
    }

    @SuppressWarnings("deprecation")
    private static KeyEvent mediaKey(Intent intent) {
        if (android.os.Build.VERSION.SDK_INT >= 33) return intent.getParcelableExtra(Intent.EXTRA_KEY_EVENT, KeyEvent.class);
        return intent.getParcelableExtra(Intent.EXTRA_KEY_EVENT);
    }

    static Bitmap decodeArtwork(String jpeg) {
        if (jpeg.length() > 131072) return null;
        try {
            byte[] bytes = android.util.Base64.decode(jpeg, android.util.Base64.NO_WRAP);
            BitmapFactory.Options options = new BitmapFactory.Options();
            options.inJustDecodeBounds = true;
            BitmapFactory.decodeByteArray(bytes, 0, bytes.length, options);
            if (options.outWidth != 320 || options.outHeight != 320) return null;
            return BitmapFactory.decodeByteArray(bytes, 0, bytes.length);
        } catch (IllegalArgumentException ignored) {
            return null;
        }
    }

    void update(Player player, String nextTitle, String nextArtist, Bitmap nextArtwork, long nextDuration, boolean live,
                boolean canGoBack, boolean canAdvance, boolean force) {
        if (!Objects.equals(title, nextTitle) || duration != nextDuration
                || !Objects.equals(artist, nextArtist) || artwork != nextArtwork) {
            title = nextTitle;
            artist = nextArtist;
            artwork = nextArtwork;
            duration = nextDuration;
            MediaMetadata.Builder metadata = new MediaMetadata.Builder()
                    .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                    .putLong(MediaMetadata.METADATA_KEY_DURATION, duration);
            if (!artist.isBlank()) metadata.putString(MediaMetadata.METADATA_KEY_ARTIST, artist);
            if (artwork != null) metadata.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, artwork);
            session.setMetadata(metadata.build());
        }
        int nextState = switch (player.getPlaybackState()) {
            case Player.STATE_ENDED -> PlaybackState.STATE_STOPPED;
            case Player.STATE_BUFFERING -> PlaybackState.STATE_BUFFERING;
            case Player.STATE_READY -> player.isPlaying() ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
            default -> PlaybackState.STATE_NONE;
        };
        long nextActions = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE
                | PlaybackState.ACTION_STOP;
        if (!live) nextActions |= PlaybackState.ACTION_SET_PLAYBACK_SPEED;
        if (canGoBack) nextActions |= PlaybackState.ACTION_SKIP_TO_PREVIOUS;
        if (canAdvance) nextActions |= PlaybackState.ACTION_SKIP_TO_NEXT;
        if (!live && player.isCurrentMediaItemSeekable()) nextActions |= PlaybackState.ACTION_SEEK_TO
                | PlaybackState.ACTION_FAST_FORWARD | PlaybackState.ACTION_REWIND;
        long now = SystemClock.elapsedRealtime();
        long nextPosition = Math.max(0, player.getCurrentPosition());
        float nextSpeed = player.isPlaying() ? player.getPlaybackParameters().speed : 0;
        long expected = position + (state == PlaybackState.STATE_PLAYING ? (long) ((now - updatedAt) * speed) : 0);
        if (force || state != nextState || speed != nextSpeed || actions != nextActions || Math.abs(expected - nextPosition) > 1000) {
            state = nextState;
            speed = nextSpeed;
            actions = nextActions;
            position = nextPosition;
            updatedAt = now;
            session.setPlaybackState(new PlaybackState.Builder().setActions(actions)
                    .setState(state, position, speed, now).setBufferedPosition(Math.max(0, player.getBufferedPosition())).build());
        }
    }

    MediaSession.Token token() { return session.getSessionToken(); }
    String title() { return title == null || title.isBlank() ? "GiliGili" : title; }
    String artist() { return artist == null || artist.isBlank() ? "GiliGili · 本集后台播放" : artist; }
    Bitmap artwork() { return artwork; }

    void pauseLive() {
        state = PlaybackState.STATE_PAUSED;
        actions = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PLAY_PAUSE | PlaybackState.ACTION_STOP;
        speed = 0;
        position = 0;
        updatedAt = SystemClock.elapsedRealtime();
        session.setPlaybackState(new PlaybackState.Builder().setActions(actions)
                .setState(state, position, speed, updatedAt).build());
    }

    void release() {
        session.setActive(false);
        session.setCallback(null);
        session.release();
    }
}
