package io.github.grapedjuice.ytmrs;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;
import android.os.Handler;
import android.os.Looper;

/**
 * The song playing, as Android shows it: a media session (the controls in the notification
 * shade, on the lock screen and on a headset) and its notification, which PlaybackService
 * keeps up while a song plays. Fed by media.rs through android.rs, as souvlaki does on the
 * desktop; what's pressed goes back through event().
 */
public final class Media {
    static final String CHANNEL = "playback";
    static final int ID = 1;

    private static MediaSession session;
    /** What's shown: the channel's name in the app's notification settings, and the buttons' (read out by screen readers). */
    private static String[] labels = {"Now playing", "Previous", "Play", "Pause", "Next"};
    private static String title;
    private static String artist;
    private static Bitmap cover;
    private static boolean playing;
    /** The notification stays up after the service let it go (paused), and still shows changes. */
    static volatile boolean kept;

    private Media() {}

    /** Hands what was pressed to media.rs: "play", "pause", "next", "previous", "stop" or "seek" and milliseconds. Registered by android.rs. */
    private static native void event(String what);

    private static synchronized MediaSession session(Context context) {
        if (session == null) {
            session = new MediaSession(context.getApplicationContext(), "ytm-rs");
            session.setCallback(new MediaSession.Callback() {
                @Override
                public void onPlay() {
                    event("play");
                }

                @Override
                public void onPause() {
                    event("pause");
                }

                @Override
                public void onSkipToNext() {
                    event("next");
                }

                @Override
                public void onSkipToPrevious() {
                    event("previous");
                }

                @Override
                public void onStop() {
                    event("stop");
                }

                @Override
                public void onSeekTo(long pos) {
                    event("seek " + pos);
                }
            // On Android's main thread: the app's own, which makes the session, runs no Java
            // messages, and a press would wait there until something else did.
            }, new Handler(Looper.getMainLooper()));
            session.setActive(true);
        }
        return session;
    }

    /** The channel's name and the buttons': previous, play, pause, next. */
    public static synchronized void setLabels(String channel, String previous, String play, String pause, String next) {
        labels = new String[] {channel, previous, play, pause, next};
    }

    /** `cover`: a local file ("file://" or a path), or null for none yet. */
    public static synchronized void setMetadata(Context context, String title, String artist, String album, String cover, long durationMs) {
        Media.title = title;
        Media.artist = artist;
        Media.cover = null;
        if (cover != null) {
            String path = cover.startsWith("file://") ? cover.substring("file://".length()) : cover;
            Media.cover = BitmapFactory.decodeFile(path);
        }
        MediaMetadata.Builder b = new MediaMetadata.Builder()
            .putString(MediaMetadata.METADATA_KEY_TITLE, title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST, artist);
        if (album != null) {
            b.putString(MediaMetadata.METADATA_KEY_ALBUM, album);
        }
        if (durationMs > 0) {
            b.putLong(MediaMetadata.METADATA_KEY_DURATION, durationMs);
        }
        if (Media.cover != null) {
            b.putBitmap(MediaMetadata.METADATA_KEY_ART, Media.cover);
        }
        session(context).setMetadata(b.build());
        refresh(context);
    }

    public static synchronized void setPlayback(Context context, boolean playing, long positionMs) {
        boolean changed = Media.playing != playing;
        Media.playing = playing;
        long actions = PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE
            | PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SKIP_TO_PREVIOUS | PlaybackState.ACTION_SEEK_TO | PlaybackState.ACTION_STOP;
        session(context).setPlaybackState(new PlaybackState.Builder()
            .setActions(actions)
            .setState(playing ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED, positionMs, playing ? 1f : 0f)
            .build());
        // The position moves on by itself in the shade: only the button has to change.
        if (changed) {
            refresh(context);
        }
    }

    /** A button of the notification, from PlaybackService: as if pressed in the shade. */
    static void press(String action) {
        switch (action) {
            case "previous":
                event("previous");
                break;
            case "toggle":
                event(playing ? "pause" : "play");
                break;
            case "next":
                event("next");
                break;
            default:
        }
    }

    /** Shows the notification again with what's playing, while it's up. */
    private static void refresh(Context context) {
        if (title == null || !(PlaybackService.running || kept)) {
            return;
        }
        context.getSystemService(NotificationManager.class).notify(ID, notification(context));
    }

    static synchronized Notification notification(Context context) {
        NotificationManager nm = context.getSystemService(NotificationManager.class);
        if (nm.getNotificationChannel(CHANNEL) == null) {
            // Low: it shows, without a sound or a pop-up for each song.
            nm.createNotificationChannel(new NotificationChannel(CHANNEL, labels[0], NotificationManager.IMPORTANCE_LOW));
        }
        Intent open = context.getPackageManager().getLaunchIntentForPackage(context.getPackageName());
        Notification.Builder b = new Notification.Builder(context, CHANNEL)
            .setSmallIcon(smallIcon(context))
            .setContentTitle(title)
            .setContentText(artist)
            .setLargeIcon(cover)
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(playing)
            .setShowWhen(false)
            .addAction(action(context, android.R.drawable.ic_media_previous, labels[1], "previous"))
            .addAction(playing ? action(context, android.R.drawable.ic_media_pause, labels[3], "toggle") : action(context, android.R.drawable.ic_media_play, labels[2], "toggle"))
            .addAction(action(context, android.R.drawable.ic_media_next, labels[4], "next"))
            .setStyle(new Notification.MediaStyle().setMediaSession(session(context).getSessionToken()).setShowActionsInCompactView(0, 1, 2));
        if (open != null) {
            b.setContentIntent(PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE));
        }
        return b.build();
    }

    private static Notification.Action action(Context context, int icon, String label, String what) {
        Intent intent = new Intent(context, PlaybackService.class).setAction(what);
        PendingIntent pi = PendingIntent.getService(context, what.hashCode(), intent, PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Action.Builder(android.graphics.drawable.Icon.createWithResource(context, icon), label, pi).build();
    }

    /** The launcher icon's foreground: one color on clear, as the status bar wants. */
    private static int smallIcon(Context context) {
        int id = context.getResources().getIdentifier("ic_launcher_foreground", "mipmap", context.getPackageName());
        return id != 0 ? id : context.getApplicationInfo().icon;
    }
}
