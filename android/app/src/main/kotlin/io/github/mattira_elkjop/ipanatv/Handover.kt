package io.github.mattira_elkjop.ipanatv

import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.net.Inet4Address
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.Socket
import kotlin.concurrent.thread
import kotlin.random.Random

/**
 * Hands a backup to a phone or PC in the same network, or takes one from there, through a page in its
 * browser. Most TVs have no way to choose a file. It only answers while its page is on the screen,
 * and the backup is encrypted with the user's password before it comes here.
 */
class Handover(private val give: ByteArray?, private val took: (ByteArray) -> Unit) {
    private val server = (8080..8099).firstNotNullOfOrNull { runCatching { ServerSocket(it) }.getOrNull() }
    /** Others in the network can't just try the address. */
    private val code = Random.nextInt(1000, 10_000).toString()
    private var wrong = 0

    /** What to open there, or nothing without a network. */
    val address: String = server?.let { s -> own()?.let { "http://$it:${s.localPort}/$code" } } ?: ""

    /** The same for the app on a Samsung TV: the last part of the address, and the code. It tries the ports itself. */
    val number: String = address.substringAfter("//").substringBefore(':').substringAfterLast('.') + code

    init {
        server?.let { s ->
            thread(isDaemon = true) {
                while (!s.isClosed) {
                    val from = runCatching { s.accept() }.getOrNull() ?: break
                    runCatching { from.use { answer(it) } }
                    if (wrong > 20) close()
                }
            }
        }
    }

    fun close() {
        runCatching { server?.close() }
    }

    private fun answer(socket: Socket) {
        socket.soTimeout = 15_000
        val input = BufferedInputStream(socket.getInputStream())
        val head = StringBuilder()
        while (!head.endsWith("\r\n\r\n")) {
            val c = input.read()
            if (c < 0 || head.length > 16_000) return
            head.append(c.toChar())
        }
        val lines = head.lines()
        val (method, path) = lines[0].split(' ').let { it[0] to it.getOrElse(1) { "" } }
        fun send(status: String, type: String, body: ByteArray, more: String = "") = socket.getOutputStream().run {
            write("HTTP/1.1 $status\r\nContent-Type: $type\r\nContent-Length: ${body.size}\r\nCache-Control: no-store\r\nConnection: close\r\n$more\r\n".toByteArray())
            write(body)
            flush()
        }
        val known = path == "/$code" || path == "/$code/$FILE"
        if (!known) {
            // Browsers ask for this picture by themselves.
            if (path != "/favicon.ico") wrong++
            return send("404 Not Found", "text/plain", "Page not found. Check the number at the end of the address.".toByteArray())
        }
        when {
            method == "GET" && give != null && path.endsWith(FILE) -> send("200 OK", "application/octet-stream", give, "Content-Disposition: attachment; filename=\"$FILE\"\r\n")
            method == "GET" -> send("200 OK", "text/html; charset=utf-8", page().toByteArray())
            method == "POST" && give == null -> {
                val size = lines.firstNotNullOfOrNull { l -> l.substringAfter(':').trim().toIntOrNull()?.takeIf { l.startsWith("content-length:", true) } } ?: 0
                if (size !in 1..MOST) return send("413 Too Large", "text/plain", "This isn't an IPanaTV backup.".toByteArray())
                val all = ByteArrayOutputStream(size)
                val part = ByteArray(65_536)
                while (all.size() < size) {
                    val n = input.read(part, 0, minOf(part.size, size - all.size()))
                    if (n < 0) return
                    all.write(part, 0, n)
                }
                send("200 OK", "text/plain", "Sent. Continue on the TV.".toByteArray())
                took(all.toByteArray())
            }
            else -> send("405 Not Allowed", "text/plain", ByteArray(0))
        }
    }

    private fun page(): String {
        val body = if (give != null) "<p>The backup is encrypted with your password.</p><a href=\"/$code/$FILE\" download>Save the backup</a>" else
            "<p>Choose your backup file. It is sent encrypted.</p><input type=\"file\" id=\"f\"><p id=\"t\"></p>" +
                "<script>f.onchange=async()=>{t.textContent='Sending…';try{t.textContent=await(await fetch(location.href,{method:'POST',body:f.files[0]})).text()}catch(e){t.textContent='The TV could not be reached. Check that its backup page is still open.'}}</script>"
        return "<!DOCTYPE html><html lang=\"en\"><meta name=\"viewport\" content=\"width=device-width\"><title>IPanaTV</title>" +
            "<style>body{font:18px system-ui;background:#14161a;color:#f3f3f4;max-width:30em;margin:3em auto;padding:0 1em}a{color:#ffc24a}</style><h1>IPanaTV</h1>$body</html>"
    }

    companion object {
        /** The address of this device in the home network. Not that of a VPN, which phones there can't reach. */
        fun own(): String? = runCatching {
            NetworkInterface.getNetworkInterfaces().toList().filter { it.isUp && !it.isLoopback }.sortedBy { it.isPointToPoint || it.isVirtual }.flatMap { it.inetAddresses.toList() }
                .firstOrNull { it is Inet4Address && it.isSiteLocalAddress }?.hostAddress
        }.getOrNull()

        const val FILE = "IPanaTV.backup"
        private const val MOST = 32_000_000
    }
}
