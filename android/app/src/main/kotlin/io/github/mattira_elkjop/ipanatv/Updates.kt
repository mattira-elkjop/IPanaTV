package io.github.mattira_elkjop.ipanatv

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlin.concurrent.thread

/**
 * New versions of the app. A small file in its repository tells the newest one: `android/latest.json`.
 * It is looked at in the background, nothing about the user is sent, and nothing waits for it.
 * Android itself refuses a file that is not signed with the app's own key.
 */
class Updates(private val activity: Activity, private val changed: () -> Unit) {
    class Version(val code: Long, val name: String, val link: String, val sha256: String, val size: Long)

    private val main = Handler(Looper.getMainLooper())
    @Volatile
    private var busy = false

    /** A version that is newer than this one. */
    var found: Version? = null
        private set
    /** What goes on, or what went wrong. */
    var note = ""
        private set

    /** Whether Android has the new version and has not answered yet, which can take minutes on a slow device. */
    var waiting = false
        private set

    private fun tell(note: String, waits: Boolean = false) = main.post {
        this.note = note
        waiting = waits
        if (!activity.isDestroyed) changed()
    }

    private fun open(link: String): HttpURLConnection {
        val c = URL(link).openConnection() as HttpURLConnection
        c.connectTimeout = 15_000
        c.readTimeout = 30_000
        c.useCaches = false
        if (c.responseCode != 200) throw Exception("the server answers ${c.responseCode}")
        return c
    }

    /** Without `asked` nothing is said, unless there is something new. */
    fun check(asked: Boolean) {
        if (busy) return
        busy = true
        if (asked) tell("Looking for a new version…")
        thread(isDaemon = true) {
            try {
                val app = activity.packageManager.getApplicationInfo(activity.packageName, PackageManager.GET_META_DATA)
                val text = open(app.metaData.getString("updates")!!).inputStream.use { it.readBytes().decodeToString() }
                val j = JSONObject(text)
                val new = Version(j.getLong("code"), j.getString("name"), j.getString("link"), j.getString("sha256").lowercase(), j.getLong("size"))
                val info = activity.packageManager.getPackageInfo(activity.packageName, 0)
                @Suppress("DEPRECATION")
                val own = if (Build.VERSION.SDK_INT >= 28) info.longVersionCode else info.versionCode.toLong()
                val newer = new.code > own
                main.post { found = new.takeIf { newer } }
                if (newer || asked) tell(if (newer) "" else "You have the newest version.")
            } catch (e: Exception) {
                if (asked) tell("Could not look for a new version: ${e.message}.")
            }
            busy = false
        }
    }

    /** Fetches the new version and hands it to Android, which asks before it installs it. */
    fun install() {
        val v = found ?: return
        if (busy) return
        // Android closes the app for it.
        if (Core.recording().isNotEmpty()) {
            tell("A recording is running. Install ${v.name} when it is done.")
            return
        }
        if (!activity.packageManager.canRequestPackageInstalls()) {
            // The user has to allow this once, on a page of Android's own.
            tell("Allow IPanaTV to install apps on the page that opens, then choose this again. Android may close IPanaTV: open it again then.")
            runCatching { activity.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${activity.packageName}"))) }
                .onFailure { tell("Allow IPanaTV to install apps first: Android's settings, Apps, Security, Unknown sources.") }
            return
        }
        busy = true
        tell("Fetching ${v.name}…")
        thread(isDaemon = true) {
            val file = File(activity.cacheDir, "update.apk")
            try {
                val digest = MessageDigest.getInstance("SHA-256")
                var (had, told) = 0L to 0L
                open(v.link).inputStream.use { from ->
                    file.outputStream().use { to ->
                        val part = ByteArray(1 shl 16)
                        while (true) {
                            val n = from.read(part)
                            if (n < 0) break
                            to.write(part, 0, n)
                            digest.update(part, 0, n)
                            had += n
                            if (had > v.size + 1000) throw Exception("the file is not what it should be")
                            if (had * 100 / v.size > told) {
                                told = had * 100 / v.size
                                tell("Fetching ${v.name}… $told %")
                            }
                        }
                    }
                }
                if (digest.digest().joinToString("") { "%02x".format(it) } != v.sha256) throw Exception("the file came damaged")
                tell("Installing ${v.name}. Android asks first. The app closes then: open it again.", true)
                hand(file)
            } catch (e: Exception) {
                tell("The update did not work: ${e.message}. Nothing has changed.")
            }
            file.delete()
            busy = false
        }
    }

    private fun hand(file: File) {
        val installer = activity.packageManager.packageInstaller
        // What an earlier attempt left behind.
        installer.mySessions.forEach { runCatching { installer.abandonSession(it.sessionId) } }
        val how = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        how.setAppPackageName(activity.packageName)
        // An app that has installed itself before may update itself without another question.
        if (Build.VERSION.SDK_INT >= 31) how.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        val id = installer.createSession(how)
        installer.openSession(id).use { s ->
            s.openWrite("app", 0, file.length()).use { to ->
                file.inputStream().use { it.copyTo(to, 1 shl 16) }
                s.fsync(to)
            }
            current = this
            val back = Intent(activity, Answer::class.java)
            // Android adds the answer to it, so it has to be one that can be changed.
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
            s.commit(PendingIntent.getBroadcast(activity, 0, back, flags).intentSender)
        }
    }

    /** Android's answer to what was handed over. */
    private fun answer(intent: Intent) {
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                @Suppress("DEPRECATION")
                intent.getParcelableExtra<Intent>(Intent.EXTRA_INTENT)?.let { activity.startActivity(it) }
            }
            PackageInstaller.STATUS_SUCCESS -> tell("")
            PackageInstaller.STATUS_FAILURE_ABORTED -> tell("The new version was not installed.")
            PackageInstaller.STATUS_FAILURE_STORAGE -> tell("The update did not work: there is no room on the device.")
            else -> tell("The update did not work: Android refused it (${intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)}). Nothing has changed.")
        }
    }

    /** No other app can reach this one, so what comes is from Android. */
    class Answer : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            current?.answer(intent)
        }
    }

    private companion object {
        @Volatile
        var current: Updates? = null
    }
}
