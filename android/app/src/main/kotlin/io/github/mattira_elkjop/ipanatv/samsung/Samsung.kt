package io.github.mattira_elkjop.ipanatv.samsung

import java.io.BufferedInputStream
import java.io.Closeable
import java.io.IOException
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.URL
import java.net.URLDecoder
import java.security.KeyPair
import java.security.cert.X509Certificate
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.json.JSONObject

/** What Samsung hands over after the sign-in. Only kept in memory, until the certificates are there. */
class Token(val access: String, val user: String, val email: String)

/**
 * Waits for the end of the sign-in. The user signs in on Samsung's own page in the browser, so the app never sees
 * the password. Samsung's page then sends the browser to `localhost`, which is this phone. Nothing outside of it
 * can reach these sockets.
 */
class SignIn(port: Int = PORT) : Closeable {
    private val came = LinkedBlockingQueue<Token>()
    /** Browsers may take either address for `localhost`. */
    private val sockets = listOf("127.0.0.1", "::1").mapNotNull { runCatching { ServerSocket(port, 5, InetAddress.getByName(it)) }.getOrNull() }

    init {
        if (sockets.isEmpty()) throw Trouble(Trouble.Kind.SIGN_IN, "Another app on this phone is in the way of the sign-in. Restart the phone and try again.")
        for (s in sockets) thread(isDaemon = true) {
            while (!s.isClosed) {
                val from = runCatching { s.accept() }.getOrNull() ?: break
                runCatching { from.use(::answer) }
            }
        }
    }

    /** Null if the user has given up. */
    fun wait(stopped: () -> Boolean): Token? {
        while (!stopped()) came.poll(200, TimeUnit.MILLISECONDS)?.let { return it }
        return null
    }

    override fun close() = sockets.forEach { runCatching { it.close() } }

    private fun answer(socket: Socket) {
        socket.soTimeout = 15_000
        val input = BufferedInputStream(socket.getInputStream())
        val head = StringBuilder()
        while (!head.endsWith("\r\n\r\n")) {
            val c = input.read()
            if (c < 0 || head.length > 32_000) return
            head.append(c.toChar())
        }
        val lines = head.lines()
        val (method, path) = lines[0].split(' ').let { it[0] to it.getOrElse(1) { "" } }
        val form = if (method == "POST") {
            val size = lines.firstOrNull { it.startsWith("content-length:", true) }?.substringAfter(':')?.trim()?.toIntOrNull() ?: 0
            if (size !in 0..100_000) return
            val body = ByteArray(size)
            var had = 0
            while (had < size) {
                val n = input.read(body, had, size - had)
                if (n < 0) return
                had += n
            }
            body.decodeToString()
        } else path.substringAfter('?', "")
        val token = if (path.substringBefore('?') == PATH) token(form) else null
        val said = if (token != null) "Signed in. Go back to IPanaTV." else "The sign-in isn't finished. Go back to IPanaTV and try again."
        val page = "<!DOCTYPE html><html lang=\"en\"><meta name=\"viewport\" content=\"width=device-width\"><title>IPanaTV</title><body style=\"font:22px system-ui;margin:3em 1em;text-align:center\">$said</html>".toByteArray()
        socket.getOutputStream().run {
            write("HTTP/1.1 ${if (token != null) "200 OK" else "400 Bad Request"}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: ${page.size}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n".toByteArray())
            write(page)
            flush()
        }
        token?.let(came::add)
    }

    companion object {
        /** Samsung sends the browser nowhere but there. */
        const val PORT = 4794
        const val PATH = "/signin/callback"
        /** Samsung hands it back as it is. Others use the same, so it is certain to be accepted. */
        private const val STATE = "accountcheckdogeneratedstatetext"
        const val ADDRESS = "https://account.samsung.com/accounts/be1dce529476c1a6d407c4c7578c31bd/signInGate?locale=&clientId=v285zxnl3h" +
            "&redirect_uri=http%3A%2F%2Flocalhost%3A$PORT%2Fsignin%2Fcallback&state=$STATE&tokenType=TOKEN"

        /** The field `code` holds everything as JSON. Another state than ours comes from some other page. */
        internal fun token(form: String): Token? = runCatching {
            val f = form.split('&').associate { it.substringBefore('=') to URLDecoder.decode(it.substringAfter('=', "").replace("+", "%2B"), "UTF-8") }
            if (f["state"].let { it != null && it != STATE }) return null
            val j = JSONObject(f["code"]!!)
            Token(j.getString("access_token"), j.getString("userId"), j.optString("inputEmailID").replace("%40", "@")).takeIf { it.access.isNotBlank() && it.user.isNotBlank() }
        }.getOrNull()
    }
}

/** Asks Samsung for certificates. `authorities` are the public certificates of those at Samsung who give them. */
class Samsung(private val authorities: List<X509Certificate>, private val base: String = "https://svdca.samsungqbe.com/apis/v3") {
    fun author(token: Token): Identity {
        val keys = Request.keys()
        return identity(keys, ask("authors", token, listOf(), "author.csr", Request.author(keys)))
    }

    /** One certificate for all of the user's TVs. */
    fun distributor(token: Token, tvs: List<String>): Identity {
        if ('@' !in token.email || token.email.any { it.code !in 33..126 }) throw Trouble(Trouble.Kind.SIGN_IN, "Your Samsung account has no email address, and Samsung needs one for the certificate. Add one at account.samsung.com, then try again.")
        val keys = Request.keys()
        val who = identity(keys, ask("distributors", token, listOf("privilege_level" to "public", "developer_type" to "Individual"), "distributor.csr", Request.distributor(keys, token.email, tvs)))
        val named = Certificates.tvs(who.chain[0])
        if (named.isNotEmpty() && !named.any { it.equals(tvs[0], true) }) throw Trouble(Trouble.Kind.SAMSUNG, "Samsung's certificate is for another TV than yours. Find the TV again, then try again.")
        return who
    }

    private fun ask(what: String, token: Token, more: List<Pair<String, String>>, name: String, csr: String): ByteArray {
        val edge = "*****"
        fun part(head: String, body: String) = "--$edge\r\nContent-Disposition: form-data; $head\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n$body\r\n"
        val fields = listOf("access_token" to token.access, "user_id" to token.user) + more + ("platform" to "VD")
        val body = (fields.joinToString("") { (k, v) -> part("name=$k", v) } + part("name=csr; filename=$name", csr) + "--$edge--\r\n").toByteArray()
        val (code, answer) = try {
            val c = URL("$base/$what").openConnection() as HttpURLConnection
            c.connectTimeout = 15_000
            c.readTimeout = 60_000
            // The sign-in goes to nobody else.
            c.instanceFollowRedirects = false
            c.requestMethod = "POST"
            c.doOutput = true
            c.setRequestProperty("Content-Type", "multipart/form-data; boundary=\"$edge\"")
            c.outputStream.use { it.write(body) }
            val code = c.responseCode
            val answer = (if (code < 400) c.inputStream else c.errorStream)?.use { it.readBytes() } ?: ByteArray(0)
            // Not every system notices that the end is missing.
            if (answer.size < c.contentLength) throw IOException()
            code to answer
        } catch (_: IOException) {
            throw Trouble(Trouble.Kind.INTERNET, "Samsung's certificate service couldn't be reached. Check this phone's internet connection, then try again.")
        }
        if (code == 401 || code == 403) throw Trouble(Trouble.Kind.SIGN_IN, "Samsung didn't accept the sign-in. Try again and sign in once more.")
        // It also says no with a 200.
        if (code != 200 || Certificates.all(answer).isEmpty()) {
            val said = answer.decodeToString().replace(token.access, "").replace(Regex("<[^>]*>|\\s+"), " ").trim().take(150)
            throw Trouble(Trouble.Kind.SAMSUNG, "Samsung gave no certificate (answer $code${if (said.isEmpty()) "" else ": $said"}). Try again later. If it stays so, report it on the project's page.")
        }
        return answer
    }

    /** Puts a certificate and those above it together. A TV would refuse what doesn't fit, with less to go by. */
    private fun identity(keys: KeyPair, answer: ByteArray): Identity {
        val all = Certificates.all(answer)
        val own = all.firstOrNull { it.publicKey == keys.public } ?: throw Trouble(Trouble.Kind.SAMSUNG, "Samsung's answer doesn't have your certificate in it. Try again.")
        val above = (all + authorities).firstOrNull { a -> a.subjectX500Principal == own.issuerX500Principal && a != own && runCatching { own.verify(a.publicKey) }.isSuccess }
            ?: throw Trouble(Trouble.Kind.SAMSUNG, "Samsung gives certificates in a new way that this version of IPanaTV doesn't know. Update IPanaTV on this phone, then try again.")
        return Identity(keys.private, listOf(own, above))
    }
}
