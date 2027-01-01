package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager

/**
 * Keeps the app, the processor and the Wi-Fi awake while the core records, and from shortly before a
 * planned recording. It does nothing else, and ends by itself when there is no more of that. It may be
 * all there is of the app: the device has then woken up for it.
 */
class RecordService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private var power: PowerManager.WakeLock? = null
    private var wifi: WifiManager.WifiLock? = null
    private var said = ""

    /** What is saved can be read. */
    private var open = false
    private var turns = 0
    private var last = 0

    private val look = object : Runnable {
        override fun run() {
            val now = Core.recording()
            val duty = if (now.isEmpty()) Core.duty() else ""
            // If the app is ended by force, the alarm brings it back while there is something to record.
            if (turns++ % 30 == 0 || now.isEmpty() && duty.isEmpty()) { Waker.arm(this@RecordService); Reminders.arm(this@RecordService) }
            // Not if another start has come meanwhile.
            if (now.isEmpty() && duty.isEmpty()) return Unit.also { stopSelfResult(last) }
            // A notice that changes all the time would only cost power.
            val text = if (now.isEmpty()) "$WAITS$duty" else fields(now)[0]
            if (text != said) {
                said = text
                getSystemService(NotificationManager::class.java).notify(ID, notice(text))
            }
            main.postDelayed(this, 2000)
        }
    }

    /** Android's safe can be late after a restart. Without it nothing can be known, so it is asked again. */
    private fun prepare() = Thread {
        for (n in 1..30) {
            if (Core.schedule(filesDir.path, Safe::class.java)) {
                main.post { open = true; if (power != null) { main.removeCallbacks(look); look.run() } }
                return@Thread
            }
            Thread.sleep(2000)
        }
        main.post { stopSelf() }
    }.start()

    override fun onBind(intent: Intent?): IBinder? = null

    // How long it takes is up to the user, and the lock goes with the service.
    @SuppressLint("WakelockTimeout")
    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        // Android ends the app if this does not come first.
        val notice = notice(said)
        if (Build.VERSION.SDK_INT >= 34) startForeground(ID, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE) else startForeground(ID, notice)
        last = id
        if (intent?.action == STOP && open) Core.recordStop()
        if (power == null) {
            power = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "IPanaTV:recording").apply { acquire() }
            @Suppress("DEPRECATION")
            wifi = applicationContext.getSystemService(WifiManager::class.java)?.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "IPanaTV:recording")?.apply { acquire() }
        }
        main.removeCallbacks(look)
        if (open) main.post(look) else prepare()
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        main.removeCallbacks(look)
        power?.release()
        wifi?.release()
        power = null
        super.onDestroy()
    }

    private fun notice(text: String): Notification {
        getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel("recording", "Recordings", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, RecordService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE)
        val waits = text.isEmpty() || text.startsWith(WAITS)
        return Notification.Builder(this, "recording").setSmallIcon(R.mipmap.icon).setContentTitle(if (waits) "IPanaTV is ready to record" else "IPanaTV is recording").setContentText(text.removePrefix(WAITS))
            .setOngoing(true).setContentIntent(open).apply { if (!waits) addAction(Notification.Action.Builder(null, "Stop", stop).build()) }.build()
    }

    companion object {
        private const val ID = 1
        private const val STOP = "stop"
        private const val WAITS = "\u001f"

        fun start(context: Context) {
            // Without it the recording still goes on, as long as the app is open.
            runCatching { context.startForegroundService(Intent(context, RecordService::class.java)) }
        }
    }
}
