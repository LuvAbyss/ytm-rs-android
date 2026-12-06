package io.github.grapedjuice.ytmrs;

import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

/**
 * Runs while a song plays, with Media's notification of it. Without a foreground service
 * Android cuts the app off the network once the screen is off, and the next song can't
 * load. Started by Playback.show(), let go by Playback.stop(); the notification's buttons
 * come here too.
 */
public final class PlaybackService extends Service {
    /** Whether it holds the notification, for Media to show changes in. */
    static volatile boolean running;

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent == null ? null : intent.getAction();
        if ("detach".equals(action)) {
            // Nothing plays: the notification stays, to play again from, but may be swiped away.
            stopForeground(STOP_FOREGROUND_DETACH);
            running = false;
            Media.kept = true;
            stopSelf();
            return START_NOT_STICKY;
        }
        running = true;
        Media.kept = false;
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(Media.ID, Media.notification(this), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
        } else {
            startForeground(Media.ID, Media.notification(this));
        }
        if (action != null) {
            Media.press(action);
        }
        return START_NOT_STICKY;
    }

    @Override
    public void onTaskRemoved(Intent rootIntent) {
        // Swiped away from the recent apps: the app is closed, and so is its music.
        stopForeground(STOP_FOREGROUND_REMOVE);
        getSystemService(android.app.NotificationManager.class).cancel(Media.ID);
        running = false;
        Media.kept = false;
        stopSelf();
    }

    @Override
    public void onDestroy() {
        running = false;
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
