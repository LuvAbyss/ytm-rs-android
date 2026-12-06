package io.github.grapedjuice.ytmrs;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;

/** What android.rs asks of PlaybackService, from the app's library. */
public final class Playback {
    private static boolean askedToNotify;

    private Playback() {}

    /**
     * Starts the service while a song plays (`start`: Android allows that only while the app
     * is in view, or just after a press in its notification), or reminds it. Null once done,
     * else why not.
     */
    public static String show(Activity activity, boolean start) {
        if (start) {
            askToNotify(activity);
        }
        Intent intent = new Intent(activity, PlaybackService.class);
        try {
            // Once it runs, the app counts as in use: a reminder needn't be a foreground start.
            if ((start ? activity.startForegroundService(intent) : activity.startService(intent)) == null) {
                return "PlaybackService isn't in the app (built without android/build-apk.sh?)";
            }
            return null;
        } catch (RuntimeException e) {
            return e.toString();
        }
    }

    /** Nothing plays any more: the service goes, its notification stays (see PlaybackService). */
    public static void stop(Activity activity) {
        try {
            activity.startService(new Intent(activity, PlaybackService.class).setAction("detach"));
        } catch (RuntimeException e) {
            activity.stopService(new Intent(activity, PlaybackService.class));
        }
    }

    /** Android 13 on asks before an app may show notifications: once, with the first song. */
    private static void askToNotify(final Activity activity) {
        if (askedToNotify || Build.VERSION.SDK_INT < 33) {
            return;
        }
        askedToNotify = true;
        if (activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            activity.runOnUiThread(() -> activity.requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 1));
        }
    }
}
