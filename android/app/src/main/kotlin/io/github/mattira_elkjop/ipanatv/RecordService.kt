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
 * Keeps the app, the processor and the Wi-Fi awake while the core records. It does nothing else, and
 * ends by itself with the recording.
 */
class RecordService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private var power: PowerManager.WakeLock? = null
    private var wifi: WifiManager.WifiLock? = null
    private var said = ""

    private val look = object : Runnable {
        override fun run() {
            val now = Core.recording()
            if (now.isEmpty()) return stopSelf()
            // A notice that changes all the time would only cost power.
            val text = fields(now)[0]
            if (text != said) {
                said = text
                getSystemService(NotificationManager::class.java).notify(ID, notice(text))
            }
            main.postDelayed(this, 2000)
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    // How long it takes is up to the user, and the lock goes with the service.
    @SuppressLint("WakelockTimeout")
    override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
        // Android ends the app if this does not come first.
        val notice = notice(said)
        if (Build.VERSION.SDK_INT >= 34) startForeground(ID, notice, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE) else startForeground(ID, notice)
        if (intent?.action == STOP) Core.recordStop()
        if (power == null) {
            power = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "IPanaTV:recording").apply { acquire() }
            @Suppress("DEPRECATION")
            wifi = applicationContext.getSystemService(WifiManager::class.java)?.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "IPanaTV:recording")?.apply { acquire() }
        }
        main.removeCallbacks(look)
        main.post(look)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        main.removeCallbacks(look)
        power?.release()
        wifi?.release()
        super.onDestroy()
    }

    private fun notice(text: String): Notification {
        getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel("recording", "Recordings", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, RecordService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, "recording").setSmallIcon(R.mipmap.icon).setContentTitle("IPanaTV is recording").setContentText(text)
            .setOngoing(true).setContentIntent(open).addAction(Notification.Action.Builder(null, "Stop", stop).build()).build()
    }

    companion object {
        private const val ID = 1
        private const val STOP = "stop"

        fun start(context: Context) {
            // Without it the recording still goes on, as long as the app is open.
            runCatching { context.startForegroundService(Intent(context, RecordService::class.java)) }
        }
    }
}
