package io.github.mattira_elkjop.ipanatv

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.PowerManager

/** Wakes the device shortly before a planned recording. The core records, and says when. */
class Waker : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        // Until the service has its own: Android may let the device fall asleep again right after this.
        runCatching { context.getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "IPanaTV:waking").acquire(60_000) }
        // Android allows this for an alarm and after a start. The service looks whether there is something
        // to do, and keeps the device awake meanwhile, which a receiver could do for some seconds only.
        RecordService.start(context)
    }

    companion object {
        /** When the alarm is set for, in seconds. */
        @Volatile private var set = -1L

        /** Sets the alarm for the next one, or none. The core must have been started. */
        fun arm(context: Context) {
            val at = Core.wakeAt()
            if (at == set) return
            val alarms = context.getSystemService(AlarmManager::class.java)
            val wake = PendingIntent.getBroadcast(context, 0, Intent(context, Waker::class.java), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            val done = runCatching {
                if (at == 0L) return@runCatching alarms.cancel(wake)
                if (Build.VERSION.SDK_INT < 31 || alarms.canScheduleExactAlarms()) {
                    // An alarm clock is the one thing that Android never puts off, however deep it sleeps.
                    val open = PendingIntent.getActivity(context, 2, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
                    alarms.setAlarmClock(AlarmManager.AlarmClockInfo(at * 1000, open), wake)
                } else {
                    alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at * 1000, wake)
                }
            }.isSuccess
            set = if (done) at else -1
        }
    }
}
