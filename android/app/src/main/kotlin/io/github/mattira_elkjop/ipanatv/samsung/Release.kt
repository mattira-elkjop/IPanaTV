package io.github.mattira_elkjop.ipanatv.samsung

import java.io.ByteArrayOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import org.json.JSONObject

/** The newest version for Samsung TVs, as `tizen/latest.json` in the project's repository names it. */
class Release(val version: String, val link: String, val sha256: String, val size: Long) {
    /** Fetches it, and lets nothing pass that isn't exactly the file that was named. */
    fun fetch(told: (Int) -> Unit, stopped: () -> Boolean): ByteArray = online {
        val digest = MessageDigest.getInstance("SHA-256")
        val out = ByteArrayOutputStream()
        open(link).inputStream.use { from ->
            val part = ByteArray(1 shl 16)
            while (true) {
                if (stopped()) throw Trouble(Trouble.Kind.STOPPED, "Stopped.")
                val n = from.read(part)
                if (n < 0) break
                out.write(part, 0, n)
                digest.update(part, 0, n)
                if (out.size() > size) break
                told((out.size() * 100L / size).toInt())
            }
        }
        if (out.size().toLong() != size || digest.digest().joinToString("") { "%02x".format(it) } != sha256) throw Trouble(Trouble.Kind.FILE, "The app for the TV arrived damaged. Try again.")
        out.toByteArray()
    }

    companion object {
        fun newest(address: String): Release = online {
            JSONObject(open(address).inputStream.use { it.readBytes().decodeToString() }).run { Release(getString("version"), getString("link"), getString("sha256").lowercase(), getLong("size")) }.also { require(it.size in 1..200_000_000) }
        }

        private fun open(link: String): HttpURLConnection {
            val c = URL(link).openConnection() as HttpURLConnection
            c.connectTimeout = 15_000
            c.readTimeout = 30_000
            c.useCaches = false
            if (c.responseCode == 404) throw Trouble(Trouble.Kind.FILE, "There is no IPanaTV for Samsung TVs to download yet. If you have the file, choose \"Install from a file\".")
            if (c.responseCode != 200) throw Exception("the server answers ${c.responseCode}")
            return c
        }

        private fun <T> online(work: () -> T): T = try {
            work()
        } catch (e: Trouble) {
            throw e
        } catch (_: Exception) {
            throw Trouble(Trouble.Kind.INTERNET, "The app for the TV couldn't be downloaded. Check this phone's internet connection, then try again.")
        }
    }
}
