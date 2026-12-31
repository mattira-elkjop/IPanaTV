package io.github.mattira_elkjop.ipanatv.samsung

import java.io.File
import java.net.HttpURLConnection
import java.net.ServerSocket
import java.net.URL
import java.net.URLEncoder
import java.security.MessageDigest
import kotlin.concurrent.thread
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The whole way from the tap to the TV, with a pretend Samsung and a pretend TV, and everything that can go wrong on it. */
class InstallerTest {
    private companion object {
        val authors = Authority("Authors")
        val distributors = Authority("Distributors")
        const val DAY = Keys.DAY
    }

    private val at = folder()
    private val lock = Lock()
    private val keys = Keys(Vault(at, lock::seal, lock::open))
    private val samsung = PretendSamsung(authors, distributors)
    private val tv = PretendTv(authors, distributors)
    private var signedIn = 0
    /** How far the phone's clock is moved. */
    private var now = 0L
    private val token = Token("made-up-token", "made-up-user", "somebody@example.com")
    private val told = mutableListOf<String>()

    @After
    fun close() { samsung.close(); tv.close() }

    private fun clock() = System.currentTimeMillis() + now

    private fun install(version: String = "1.0.0", with: Keys = keys, signIn: () -> Token? = { signedIn++; token }) =
        Installer(with, Samsung(listOf(authors.certificate, distributors.certificate), samsung.base), tv.ports, ::clock).install("127.0.0.1", wgt(version), signIn) { told += it }

    private fun fails(kind: Trouble.Kind, vararg words: String, work: () -> Unit): String {
        val before = keys.give()
        val e = runCatching(work).exceptionOrNull()
        assertTrue("$e", e is Trouble)
        assertEquals(e!!.message, kind, (e as Trouble).kind)
        for (w in words) assertTrue(e.message, w in e.message!!)
        // Whatever it was: the key is the same as before, if there was one.
        if (before != null) assertTrue(before.contentEquals(keys.give()))
        return e.message!!
    }

    private val owner get() = keys.author().second!!.chain[0]

    @Test
    fun `installs, updates without a sign-in, and renews with the same author`() {
        val done = install()
        assertEquals("Made-up \"TV\"", done.name)
        assertEquals(1, signedIn)
        assertEquals(1, tv.opened)
        assertEquals(owner, tv.author)
        assertEquals(listOf("authors", "distributors"), samsung.asked.map { it.first })
        assertEquals(mapOf("access_token" to token.access, "user_id" to token.user, "privilege_level" to "public", "developer_type" to "Individual", "platform" to "VD"), samsung.asked[1].second - "csr")
        assertTrue("Sending it to the TV… 100 %" in told && "Installing on the TV… 100 %" in told)
        assertTrue(tv.most <= 4096)
        assertTrue("the sign-in was saved", at.walk().filter { it.isFile }.none { token.access in (lock.open(it.readBytes())?.decodeToString() ?: "") })
        val first = tv.author

        install("1.1.0")
        assertEquals("an update needs no sign-in", 1, signedIn)
        assertEquals("1.1.0", keys.tvs().single().version)
        assertTrue("version=\"1.1.0\"" in tv.installed!!["config.xml"]!!.decodeToString())

        // In the last month.
        now = 340 * DAY
        samsung.days = 800
        tv.clock = ::clock
        val renewed = install("1.1.0")
        assertEquals(2, signedIn)
        assertEquals("only the distributor's is new", listOf("authors", "distributors", "distributors"), samsung.asked.map { it.first })
        assertTrue(renewed.ends > done.ends)
        assertEquals(first, tv.author)
        assertEquals("{\"until\":${renewed.ends / 1000}}", tv.installed!!["signed.json"]!!.decodeToString())
        assertFalse("it never removes the app", tv.commands.any { "uninstall" in it })
    }

    @Test
    fun `renews after the certificate has ended too`() {
        install()
        val first = tv.author
        now = 500 * DAY
        tv.clock = ::clock
        samsung.days = 900
        install()
        assertEquals(2, signedIn)
        assertEquals(first, tv.author)
    }

    @Test
    fun `a second TV gets the same certificate`() {
        install()
        val other = PretendTv(authors, distributors).also { it.number = "MADEUPTV0002" }
        other.use {
            Installer(keys, Samsung(listOf(authors.certificate, distributors.certificate), samsung.base), it.ports).install("127.0.0.1", wgt(), { signedIn++; token })
            assertEquals(tv.author, it.author)
            assertEquals(setOf(DUID, "MADEUPTV0002"), keys.distributor()!!.second.toSet())
            val ends = { keys.tvs().associate { t -> t.id to t.ends } }
            assertEquals("both TVs are known", setOf(DUID, "MADEUPTV0002"), ends().keys)
            val before = ends()[DUID]!!
            assertTrue("the first TV still has its older certificate", before <= ends()["MADEUPTV0002"]!!)
            install()
            assertEquals("the first TV is still in it", 2, signedIn)
            assertEquals("now it has the newer one", ends()["MADEUPTV0002"], ends()[DUID])
        }
    }

    @Test
    fun `says what to do on the TV`() {
        tv.mode = "0"
        fails(Trouble.Kind.MODE, "Developer mode is off", "127.0.0.1") { install() }
        tv.mode = "1"
        tv.meant = "192.0.2.77"
        fails(Trouble.Kind.ADDRESS, "192.0.2.77", "127.0.0.1", "restart") { install() }
        tv.meant = "127.0.0.1"
        tv.shy = 99
        fails(Trouble.Kind.ADDRESS, "127.0.0.1") { install() }
        tv.shy = 2
        tv.tizen = "4.0"
        fails(Trouble.Kind.TV, "Tizen 4.0", "Tizen 5.5") { install() }
        tv.tizen = "6.5"
        tv.greets = Frame(Frame.AUTH, 1, 0, ByteArray(20))
        fails(Trouble.Kind.TV) { install() }
        tv.unready()
        fails(Trouble.Kind.RESTART, "power button") { install() }
        tv.close()
        fails(Trouble.Kind.OFF, "doesn't answer") { install() }
        assertEquals("nobody had to sign in for that", 0, signedIn)
        assertNull(tv.installed)
    }

    @Test
    fun `the sign-in is stopped, or Samsung says no`() {
        fails(Trouble.Kind.STOPPED) { install { null } }
        fails(Trouble.Kind.SIGN_IN, "email") { install { Token("a", "b", "") } }
        samsung.instead = { 401 to "no" }
        fails(Trouble.Kind.SIGN_IN) { install() }
        samsung.instead = { 200 to "{\"status\":\"FAIL\",\"code\":\"made up\"}" }
        fails(Trouble.Kind.SAMSUNG, "made up") { install() }
        samsung.instead = { 500 to "<html>${token.access}</html>" }
        assertFalse(token.access in fails(Trouble.Kind.SAMSUNG, "500") { install() })
        samsung.instead = { null }
        assertNull(tv.installed)
        install()
        assertNotNull(tv.installed)
    }

    @Test
    fun `certificates that don't fit are not used`() {
        // Of somebody else's key.
        samsung.instead = { 200 to authors.give(Request.author(Request.keys())).decodeToString() }
        fails(Trouble.Kind.SAMSUNG) { install() }
        assertEquals(Found.Nothing, keys.author().first)
        // From an authority that isn't known.
        val other = Authority("Others")
        samsung.instead = { 200 to other.give(samsung.asked.last().second["csr"]!!).decodeToString() }
        fails(Trouble.Kind.SAMSUNG, "Update IPanaTV") { install() }
        assertEquals(Found.Nothing, keys.author().first)
        samsung.instead = { null }
        install()
    }

    @Test
    fun `a certificate for another TV is noticed`() {
        // The TV has another number than when the certificate was made.
        install()
        tv.number = "MADEUPTV0009"
        install()
        assertEquals(2, signedIn)
        // Samsung names another TV than the one that was asked for.
        tv.number = "MADEUPTV0010"
        samsung.instead = { val k = samsung.asked.last().second["csr"]!!; if (it == "distributors") 200 to elsewhere(k) else null }
        fails(Trouble.Kind.SAMSUNG) { install() }
        samsung.instead = { null }
        tv.number = "MADEUPTV0009"
        // And one that the TV doesn't take, though it is for this TV.
        tv.says = "install failed[118, -12], reason: Check certificate error : :Invalid format of certificate in signature.:<-2>"
        fails(Trouble.Kind.CERTIFICATE, "internet", "watch history on the TV stays") { install() }
        val before = signedIn
        tv.says = null
        install()
        assertEquals("a refused certificate is made again", before + 1, signedIn)
    }

    /** A certificate for the asked key that names a TV which nobody has. */
    private fun elsewhere(csr: String): String {
        val f = folder()
        File(f, "q.csr").writeText(csr)
        File(f, "more").writeText("subjectAltName=URI:URN:tizen:deviceid=SOMEBODYELSES")
        return distributors.sign(File(f, "q.csr"), File(f, "more"))
    }

    @Test
    fun `the network breaks off anywhere, and it goes on from there`() {
        samsung.breaks = "authors"
        fails(Trouble.Kind.INTERNET) { install() }
        assertEquals(Found.Nothing, keys.author().first)
        samsung.breaks = "distributors"
        fails(Trouble.Kind.INTERNET) { install() }
        val mine = owner
        samsung.breaks = ""
        tv.breaks = 1000
        fails(Trouble.Kind.BROKEN, "safe") { install() }
        assertEquals(mine, owner)
        tv.breaks = Int.MAX_VALUE
        tv.dies = true
        fails(Trouble.Kind.BROKEN) { install() }
        tv.dies = false
        val before = signedIn
        install()
        assertEquals("what was made is still there", before, signedIn)
        assertEquals(mine, tv.author)
        samsung.close()
        now = 350 * DAY
        fails(Trouble.Kind.INTERNET) { install() }
        assertEquals(mine, owner)
    }

    @Test
    fun `it can be stopped while it sends`() {
        var stop = false
        fails(Trouble.Kind.STOPPED) {
            Installer(keys, Samsung(listOf(authors.certificate, distributors.certificate), samsung.base), tv.ports).install("127.0.0.1", wgt(more = mapOf("big" to (1..200_000).joinToString())), { token }, { stop }) { if ("Sending" in it) stop = true }
        }
        assertNull(tv.installed)
        install()
    }

    @Test
    fun `an app of another key is never removed, and its history is spoken of`() {
        install()
        val first = tv.author
        val phone = Keys(Vault(folder(), lock::seal, lock::open))
        val said = fails(Trouble.Kind.OTHER_KEY, "Restore the TV key", "watch history", "unless its sync is turned on") { install("2.0.0", phone) }
        assertTrue("the way without loss comes first", said.indexOf("Restore") < said.indexOf("delete"))
        assertEquals(first, tv.author)
        assertFalse(tv.commands.any { "uninstall" in it })
        // With the key from the first phone it works again.
        assertEquals(Keys.Taken.OTHER, phone.take(keys.give()!!))
        assertEquals(Keys.Taken.NEW, phone.take(keys.give()!!, true))
        install("2.0.0", phone)
        assertEquals("2.0.0", phone.tvs().single().version)
    }

    @Test
    fun `clocks that go wrong`() {
        now = -3 * DAY
        fails(Trouble.Kind.CLOCK, "minutes") { install() }
        now = 0
        tv.clock = { System.currentTimeMillis() - 40 * DAY }
        fails(Trouble.Kind.CLOCK, "behind") { install() }
        tv.clock = { System.currentTimeMillis() + 5000 * DAY }
        // Not from just now, so it may really have ended. The next one is new, so it is the TV's clock.
        fails(Trouble.Kind.CERTIFICATE, "sign in") { install() }
        fails(Trouble.Kind.CLOCK, "ahead") { install() }
        tv.clock = System::currentTimeMillis
        val mine = owner
        install()
        assertEquals(mine, tv.author)
    }

    @Test
    fun `a key that can't be read stops everything before it does harm`() {
        install()
        lock.locked = true
        assertEquals(Trouble.Kind.KEY_LOCKED, (runCatching { install() }.exceptionOrNull() as Trouble).kind)
        lock.locked = false
        val both = listOf("dat", "copy").map { File(at, "author.$it") }
        val good = both[0].readBytes()
        both.forEach { it.writeBytes(ByteArray(9)) }
        assertEquals(Trouble.Kind.KEY_DAMAGED, (runCatching { install() }.exceptionOrNull() as Trouble).kind)
        assertEquals("no new one was asked for", 1, samsung.asked.count { it.first == "authors" })
        both[1].writeBytes(good)
        install()
        assertEquals(1, signedIn)
    }

    @Test
    fun `what the TV may answer`() {
        fun kind(said: String, fresh: Boolean = true, over: Boolean = false) = Installer.wrong("app_id[${Wgt.APP}] installing[8]\napp_id[${Wgt.APP}] $said\ncmd_ret:0", fresh, over)?.kind
        val certificate = "install failed[118, -12], reason: Check certificate error : :"
        assertNull(kind("installing[100]"))
        assertNull(kind("install completed"))
        assertEquals(Trouble.Kind.FULL, kind("download failed[116]"))
        for (s in listOf("install failed[118012]", "install failed[118, -12]", "install failed[118, -11], reason: Author certificate not match :", "install failed[118, -22]", "install failed[118022]", "${certificate}Package with the same id and different certificate has been already installed"))
            assertEquals(s, Trouble.Kind.OTHER_KEY, kind(s))
        assertEquals(Trouble.Kind.CERTIFICATE, kind("${certificate}Invalid certificate chain in signature.:<-3>"))
        assertEquals(Trouble.Kind.CERTIFICATE, kind("${certificate}Certificate is revoked.:<-8>"))
        assertEquals(Trouble.Kind.CERTIFICATE, kind("${certificate}Certificate in signature is expired.:<-6>", false))
        assertEquals(Trouble.Kind.CLOCK, kind("${certificate}Certificate in signature is expired.:<-6>"))
        assertEquals(Trouble.Kind.REFUSED, kind("${certificate}Certificate in signature is expired.:<-6>", true, true))
        for (s in listOf("install failed[118, -4], reason: Operation not allowed", "install failed[118, -19], reason: Parsing error", "install failed[118]", "key[end] val[fail]", "download failed[99]")) assertEquals(s, Trouble.Kind.REFUSED, kind(s))
    }

    @Test
    fun `an answer that says nothing is not taken for a success`() {
        tv.says = "something new"
        fails(Trouble.Kind.REFUSED, "didn't say") { install() }
    }

    // The sign-in, as the browser brings it

    private fun browse(port: Int, method: String, path: String, form: String): Int {
        val c = URL("http://localhost:$port$path${if (method == "GET") "?$form" else ""}").openConnection() as HttpURLConnection
        c.requestMethod = method
        if (method == "POST") { c.doOutput = true; c.outputStream.use { it.write(form.toByteArray()) } }
        return c.responseCode
    }

    @Test
    fun `the sign-in comes back to this phone`() {
        val port = ServerSocket(0).use { it.localPort }
        val code = URLEncoder.encode("{\"access_token\":\"made-up\",\"userId\":\"u1\",\"inputEmailID\":\"some+body@example.com\"}", "UTF-8").replace("%2B", "+")
        val state = "state=accountcheckdogeneratedstatetext"
        SignIn(port).use { s ->
            assertEquals(400, browse(port, "POST", "/somewhere", "$state&code=$code"))
            assertEquals(400, browse(port, "POST", SignIn.PATH, "state=another&code=$code"))
            assertEquals(400, browse(port, "POST", SignIn.PATH, "$state&closedAction=cancelled"))
            assertEquals(400, browse(port, "GET", SignIn.PATH, state))
            assertNull(s.wait { true })
            for (method in listOf("POST", "GET")) {
                assertEquals(200, browse(port, method, SignIn.PATH, "$state&code=$code"))
                val t = s.wait { false }!!
                assertEquals("made-up u1 some+body@example.com", "${t.access} ${t.user} ${t.email}")
            }
            // Only this phone can reach it.
            val outside = java.net.NetworkInterface.getNetworkInterfaces().toList().flatMap { it.inetAddresses.toList() }.firstOrNull { !it.isLoopbackAddress && it is java.net.Inet4Address }
            if (outside != null) assertTrue(runCatching { java.net.Socket(outside, port).close() }.isFailure)
            assertEquals(Trouble.Kind.SIGN_IN, (runCatching { SignIn(port) }.exceptionOrNull() as Trouble).kind)
        }
    }

    // The TVs in the network, and the file from the project

    @Test
    fun `finds the TV and nothing else`() {
        // Every address that begins with 127 is this computer, but the pretend TV only listens on one.
        val found = Television.find("127.0.0.77", tv.ports)
        assertEquals(listOf("127.0.0.1"), found.map { it.ip })
        assertEquals("QE00MADEUP", found[0].model)
        assertTrue(Television.isAddress("192.0.2.1"))
        for (s in listOf("", "192.0.2", "192.0.2.256", "example.com", "1.2.3.4.5")) assertFalse(s, Television.isAddress(s))
    }

    @Test
    fun `only the file that was named is taken`() {
        val file = wgt()
        val sum = MessageDigest.getInstance("SHA-256").digest(file).joinToString("") { "%02x".format(it) }
        val server = ServerSocket(0)
        // Another thread reads it.
        val gives = java.util.concurrent.atomic.AtomicReference(file)
        val gate = thread(isDaemon = true) {
            while (!server.isClosed) runCatching {
                server.accept().use { s ->
                    val r = s.getInputStream().bufferedReader()
                    val path = r.readLine().split(' ')[1]
                    while (r.readLine().isNotEmpty()) Unit
                    val body = if (path == "/latest.json") "{\"version\":\"1.0.0\",\"link\":\"http://127.0.0.1:${server.localPort}/a.wgt\",\"sha256\":\"$sum\",\"size\":${file.size}}".toByteArray() else gives.get()
                    s.getOutputStream().write("HTTP/1.1 ${if (path == "/none") "404 No" else "200 OK"}\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n".toByteArray() + body)
                }
            }
        }
        val at = "http://127.0.0.1:${server.localPort}"
        val new = Release.newest("$at/latest.json")
        assertEquals("1.0.0", Wgt.read(new.fetch({}, { false })).version)
        for (other in listOf(file.copyOf(file.size - 1), file + 1, file.clone().also { it[100] = (it[100] + 1).toByte() })) {
            gives.set(other)
            fails(Trouble.Kind.FILE, "damaged") { new.fetch({}, { false }) }
        }
        fails(Trouble.Kind.FILE, "Install from a file") { Release.newest("$at/none") }
        server.close()
        // Until its thread has noticed, it can still answer one more.
        gate.join()
        fails(Trouble.Kind.INTERNET) { Release.newest("$at/latest.json") }
    }
}
