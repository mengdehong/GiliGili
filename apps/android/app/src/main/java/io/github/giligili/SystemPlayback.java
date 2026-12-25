package io.github.giligili;

import android.content.Context;
import android.content.Intent;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Handler;
import android.os.SystemClock;
import android.view.KeyEvent;
import androidx.media3.common.Player;
import java.util.Objects;
import java.util.function.BiConsumer;

@androidx.media3.common.util.UnstableApi
final class SystemPlayback {
    private final MediaSession session;
    private String title;
    private long duration = -1;
    private int state = -1;
    private long position;
    private long updatedAt;
    private float speed;
    private long actions;

    SystemPlayback(Context context, Handler handler, BiConsumer<String, Object> command) {
        session = new MediaSession(context, "GiliGili NSH playback");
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

    void update(Player player, String nextTitle, long nextDuration, boolean live,
                boolean canGoBack, boolean canAdvance, boolean failed, boolean force) {
        if (!Objects.equals(title, nextTitle) || duration != nextDuration) {
            title = nextTitle;
            duration = nextDuration;
            session.setMetadata(new MediaMetadata.Builder().putString(MediaMetadata.METADATA_KEY_TITLE, title)
                    .putLong(MediaMetadata.METADATA_KEY_DURATION, duration).build());
        }
        int nextState = failed ? PlaybackState.STATE_ERROR : switch (player.getPlaybackState()) {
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
    void setActivity(android.app.PendingIntent open) { session.setSessionActivity(open); }
    String title() { return title == null || title.isBlank() ? "GiliGili" : title; }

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
