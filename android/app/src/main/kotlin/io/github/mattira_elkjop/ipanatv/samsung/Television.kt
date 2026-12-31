package io.github.mattira_elkjop.ipanatv.samsung

import java.net.DatagramSocket
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URL
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.json.JSONObject

/** Where a TV answers. Only tests use others. */
class Ports(val info: Int = 8001, val sdb: Int = 26101)

/** What a Samsung TV tells about itself to anyone in the home network. */
class Television(val ip: String, val name: String, val model: String, private val developer: Boolean?, private val meant: String, private val open: Boolean, val mark: String = "") {
    /** What still has to be done on the TV, or null if it is ready. `own` is this phone's address. */
    fun lacks(own: String): Trouble? = when {
        developer == false -> Trouble(Trouble.Kind.MODE, "Developer mode is off on the TV. Turn it on as in step 1 and type $own there.")
        developer == true && meant.isNotEmpty() && meant != own ->
            Trouble(Trouble.Kind.ADDRESS, "The TV waits for another device: $meant. Turn on developer mode again as in step 1 and type $own, this phone's address now. Then restart the TV.")
        !open -> Trouble(Trouble.Kind.RESTART, "The TV isn't ready yet. Hold the power button on its remote until it restarts, then try again. Turning it off and on is not enough.")
        else -> null
    }

    companion object {
        /** Null if there is no Samsung TV at this address, or it is off. */
        fun look(ip: String, ports: Ports = Ports()): Television? {
            val open = reaches(ip, ports.sdb, 1500)
            val said = runCatching {
                val c = URL("http://$ip:${ports.info}/api/v2/").openConnection() as HttpURLConnection
                c.connectTimeout = 1500
                c.readTimeout = 4000
                // Other devices answer there too, some with a page.
                JSONObject(c.inputStream.use { it.readBytes().decodeToString().take(100_000) }).getJSONObject("device")
            }.getOrNull()
            if (said == null) return if (open) Television(ip, "Samsung TV", "", null, "", true) else null
            val mode = said.optString("developerMode")
            // Names come with signs written as in web pages.
            val name = said.optString("name").replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
            return Television(ip, name.ifBlank { "Samsung TV" }, said.optString("modelName"), if (mode.isEmpty()) null else mode == "1", said.optString("developerIP"), open, said.optString("id"))
        }

        /** Looks at every address of the home network that this phone is in. */
        fun find(own: String, ports: Ports = Ports(), stopped: () -> Boolean = { false }): List<Television> {
            val pool = Executors.newFixedThreadPool(48)
            val all = (1..254).map { "${own.substringBeforeLast('.')}.$it" }.filter { it != own }.map { ip ->
                pool.submit<Television?> { if (!stopped() && (reaches(ip, ports.info, 800) || reaches(ip, ports.sdb, 800))) look(ip, ports) else null }
            }
            pool.shutdown()
            pool.awaitTermination(40, TimeUnit.SECONDS)
            pool.shutdownNow()
            return all.mapNotNull { runCatching { if (it.isDone) it.get() else null }.getOrNull() }
        }

        /** The address that this phone has for that TV. Nothing is sent for it. */
        fun own(ip: String): String? = runCatching { DatagramSocket().use { it.connect(InetSocketAddress(ip, 8001)); it.localAddress.hostAddress } }.getOrNull()?.takeIf { it != "0.0.0.0" && ':' !in it }

        /** Whether that is an address as a home network has them. */
        fun isAddress(ip: String) = Regex("\\d{1,3}(\\.\\d{1,3}){3}").matches(ip) && ip.split('.').all { it.toInt() < 256 }

        private fun reaches(ip: String, port: Int, wait: Int) = runCatching { Socket().use { it.connect(InetSocketAddress(ip, port), wait) } }.isSuccess
    }
}
