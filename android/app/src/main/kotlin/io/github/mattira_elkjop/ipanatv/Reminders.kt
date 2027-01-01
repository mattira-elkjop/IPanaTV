package io.github.mattira_elkjop.ipanatv

import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.PowerManager
import android.provider.Settings

/** Whether it is used from across the room. */
val Context.isTelevision: Boolean
    get() = (getSystemService(Context.UI_MODE_SERVICE) as android.app.UiModeManager).currentModeType == android.content.res.Configuration.UI_MODE_TYPE_TELEVISION ||
        packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_LEANBACK) || !packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_TOUCHSCREEN)

/** Tells about a programme while the app is closed: a phone by a notification, and a TV by opening the app, which
 *  then asks whether to watch it. The device does all of that by itself. */
class Reminders : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val power = context.getSystemService(PowerManager::class.java)
        runCatching { power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "IPanaTV:reminding").acquire(20_000) }
        val rest = goAsync()
        Thread {
            try {
                if (!Core.schedule(context.filesDir.path, Safe::class.java)) return@Thread
                val due = Core.reminders()
                // On the screen the app asks by itself.
                if (due.isNotEmpty() && !shown) {
                    if (context.isTelevision && mayOpen(context)) open(context, power) else due.split('\u001e').forEach { tell(context, fields(it)) }
                }
                arm(context)
            } finally {
                rest.finish()
            }
        }.start()
    }

    // The activity turns the screen on (`turnScreenOn`). Android 8.0 doesn't know that, and needs this, which newer ones ignore.
    @Suppress("DEPRECATION")
    private fun open(context: Context, power: PowerManager) {
        runCatching { power.newWakeLock(PowerManager.SCREEN_BRIGHT_WAKE_LOCK or PowerManager.ACQUIRE_CAUSES_WAKEUP, "IPanaTV:opening").acquire(15_000) }
        runCatching { context.startActivity(Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }

    private fun tell(context: Context, what: List<String>) {
        val all = context.getSystemService(NotificationManager::class.java)
        all.createNotificationChannel(NotificationChannel("reminders", "Reminders", NotificationManager.IMPORTANCE_HIGH))
        val open = PendingIntent.getActivity(context, 4, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        // Of no use any more a while after the start.
        val notice = Notification.Builder(context, "reminders").setSmallIcon(R.mipmap.icon).setContentTitle(what[0]).setContentText(what[1]).setContentIntent(open)
            .setCategory(Notification.CATEGORY_REMINDER).setAutoCancel(true).setTimeoutAfter(90 * 60_000L).build()
        runCatching { all.notify("reminder", what.hashCode(), notice) }
    }

    companion object {
        /** The app is on the screen. */
        @Volatile var shown = false
        /** When the alarm is set for, in seconds. */
        @Volatile private var set = -1L

        /** Since Android 10 an app opens by itself only if the user has allowed it to be over others. */
        fun mayOpen(context: Context) = Build.VERSION.SDK_INT < 29 || Settings.canDrawOverlays(context)

        /** Sets the alarm for the next one, or none. The core must have been started. */
        fun arm(context: Context) {
            val at = Core.remindAt()
            if (at == set) return
            val alarms = context.getSystemService(AlarmManager::class.java)
            val wake = PendingIntent.getBroadcast(context, 3, Intent(context, Reminders::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            val done = runCatching {
                when {
                    at == 0L -> alarms.cancel(wake)
                    Build.VERSION.SDK_INT >= 31 && !alarms.canScheduleExactAlarms() -> alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at * 1000, wake)
                    // A phone would show an alarm clock beside the time.
                    !context.isTelevision -> alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at * 1000, wake)
                    else -> alarms.setAlarmClock(AlarmManager.AlarmClockInfo(at * 1000, PendingIntent.getActivity(context, 2, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)), wake)
                }
            }.isSuccess
            set = if (done) at else -1
        }
    }
}
