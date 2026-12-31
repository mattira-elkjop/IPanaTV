package io.github.mattira_elkjop.ipanatv.samsung

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.Closeable
import java.io.DataInputStream
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files
import java.security.cert.X509Certificate
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream
import javax.xml.crypto.OctetStreamData
import javax.xml.crypto.URIDereferencer
import javax.xml.crypto.dsig.XMLSignatureFactory
import javax.xml.crypto.dsig.dom.DOMValidateContext
import javax.xml.parsers.DocumentBuilderFactory
import kotlin.concurrent.thread
import org.w3c.dom.Element

// A pretend Samsung and a pretend TV. Nothing here leaves this computer, and all names are made up.

internal const val DUID = "MADEUPTV0001"

internal fun folder(): File = Files.createTempDirectory("samsung").toFile().also { f -> Runtime.getRuntime().addShutdownHook(Thread { f.deleteRecursively() }) }

internal fun openssl(vararg args: String): String {
    val p = ProcessBuilder(listOf("openssl") + args).redirectErrorStream(true).start()
    val said = p.inputStream.readBytes().decodeToString()
    check(p.waitFor() == 0) { "openssl ${args.toList()}: $said" }
    return said
}

/** One that gives certificates, made by openssl and not by the code that is tested. */
internal class Authority(name: String) {
    private val at = folder()
    private val file = File(at, "ca.pem")
    private var count = 0
    val certificate: X509Certificate

    init {
        openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "$at/ca.key", "-out", "$at/root.pem", "-days", "4000", "-subj", "/O=Made up/CN=$name Root")
        openssl("req", "-newkey", "rsa:2048", "-nodes", "-keyout", "$at/mid.key", "-out", "$at/mid.csr", "-subj", "/O=Made up/CN=$name")
        openssl("x509", "-req", "-in", "$at/mid.csr", "-CA", "$at/root.pem", "-CAkey", "$at/ca.key", "-CAcreateserial", "-out", "$file", "-days", "3000")
        certificate = Certificates.all(file.readBytes()).single()
    }

    fun give(csr: String, days: Int = 365): ByteArray {
        val n = ++count
        File(at, "$n.csr").writeText(csr)
        openssl("req", "-verify", "-noout", "-in", "$at/$n.csr")
        openssl("x509", "-req", "-in", "$at/$n.csr", "-CA", "$file", "-CAkey", "$at/mid.key", "-set_serial", "${System.nanoTime()}", "-copy_extensions", "copy", "-out", "$at/$n.pem", "-days", "$days")
        return File(at, "$n.pem").readBytes()
    }

    /** With what is in a file instead of what was asked for. */
    fun sign(csr: File, more: File): String {
        val out = File(csr.path + ".pem")
        openssl("x509", "-req", "-in", "$csr", "-CA", "$file", "-CAkey", "$at/mid.key", "-set_serial", "${System.nanoTime()}", "-extfile", "$more", "-out", "$out", "-days", "365")
        return out.readText()
    }
}

/** Samsung's service for certificates. */
internal class PretendSamsung(val authors: Authority, val distributors: Authority) : Closeable {
    private val socket = ServerSocket(0, 9, InetAddress.getByName("127.0.0.1"))
    private val gate: Thread
    val base = "http://127.0.0.1:${socket.localPort}/apis/v3"
    /** What was asked, with all fields. */
    val asked = mutableListOf<Pair<String, Map<String, String>>>()
    /** Says something else than usual, if it returns an answer. */
    var instead: (String) -> Pair<Int, String>? = { null }
    var days = 365
    /** Hangs up in the middle of this answer. */
    var breaks = ""

    init {
        gate = thread(isDaemon = true) { while (!socket.isClosed) runCatching { socket.accept().use(::answer) } }
    }

    private fun answer(s: Socket) {
        val input = s.getInputStream().buffered()
        val head = StringBuilder()
        while (!head.endsWith("\r\n\r\n")) head.append(input.read().toChar())
        val size = Regex("(?i)content-length: (\\d+)").find(head)!!.groupValues[1].toInt()
        val body = DataInputStream(input).let { d -> ByteArray(size).also { d.readFully(it) } }.decodeToString()
        val what = head.lines()[0].split(' ')[1].substringAfterLast('/')
        val edge = Regex("boundary=\"([^\"]+)\"").find(head)!!.groupValues[1]
        check(body.endsWith("--$edge--\r\n"))
        val fields = body.split("--$edge\r\n", "--$edge--\r\n").filter { it.isNotEmpty() }.associate { Regex("name=(\\w+)").find(it)!!.groupValues[1] to it.substringAfter("\r\n\r\n").removeSuffix("\r\n") }
        synchronized(asked) { asked += what to fields }
        val (code, said) = instead(what) ?: (200 to (if (what == "authors") authors else distributors).give(fields["csr"]!!, days).decodeToString())
        val bytes = said.toByteArray()
        s.getOutputStream().run {
            write("HTTP/1.1 $code Made up\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n".toByteArray())
            write(if (breaks == what) bytes.copyOf(bytes.size / 2) else bytes)
            flush()
        }
    }

    override fun close() { socket.close(); gate.left() }
}

/** A server that was closed can still answer one more, until its thread has noticed. */
private fun Thread.left() { if (this != Thread.currentThread()) join(3000) }

/** A TV with developer mode, which checks what it gets with Java's own XML signatures. */
internal class PretendTv(private val authors: Authority, private val distributors: Authority) : Closeable {
    private val sdb = ServerSocket(0, 9, InetAddress.getByName("127.0.0.1"))
    private val gates = mutableListOf<Thread>()
    private val info = ServerSocket(0, 9, InetAddress.getByName("127.0.0.1"))
    val ports = Ports(info.localPort, sdb.localPort)
    var mode = "1"
    var meant = "127.0.0.1"
    var number = DUID
    var tizen = "6.5"
    var clock: () -> Long = System::currentTimeMillis
    /** Ends connections right after the greeting, so many times. */
    var shy = 0
    /** Ends the connection after so many bytes of the file. */
    var breaks = Int.MAX_VALUE
    /** Ends the connection while it installs. */
    var dies = false
    /** Says this instead of installing. */
    var says: String? = null
    var greets = Frame(Frame.CNXN, 0x01000000, 4096, "device::".toByteArray())
    var most = 0

    /** What is installed, and by whom. */
    @Volatile
    var installed: Map<String, ByteArray>? = null
    var author: X509Certificate? = null
    var opened = 0
    val commands = mutableListOf<String>()

    init {
        gates += thread(isDaemon = true) { while (!sdb.isClosed) runCatching { sdb.accept().use(::serve) } }
        gates += thread(isDaemon = true) {
            while (!info.isClosed) runCatching {
                info.accept().use { s ->
                    val input = s.getInputStream().bufferedReader()
                    // One that only looks whether somebody is there says nothing.
                    while ((input.readLine() ?: return@use).isNotEmpty()) Unit
                    val body = "{\"device\":{\"name\":\"Made-up &quot;TV&quot;\",\"modelName\":\"QE00MADEUP\",\"developerMode\":\"$mode\",\"developerIP\":\"$meant\"},\"version\":\"2.0.25\"}"
                    s.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: ${body.length}\r\nConnection: close\r\n\r\n$body".toByteArray())
                }
            }
        }
    }

    fun unready() { sdb.close(); gates[0].left() }

    override fun close() { sdb.close(); info.close(); gates.forEach { it.left() } }

    private fun serve(s: Socket) {
        val from = DataInputStream(s.getInputStream().buffered())
        fun send(f: Frame) = s.getOutputStream().run { write(f.bytes()); flush() }
        check(Frame.read(from).what == Frame.CNXN)
        if (shy-- > 0) return
        send(greets)
        var lane = 100
        while (true) {
            val f = Frame.read(from)
            most = maxOf(most, f.body.size)
            if (f.what != Frame.OPEN) continue
            val (own, theirs) = ++lane to f.a
            val what = f.body.decodeToString().also { check(it.endsWith("\u0000")) }.dropLast(1)
            synchronized(commands) { commands += what }
            send(Frame(Frame.OKAY, own, theirs))
            fun say(bytes: ByteArray) { send(Frame(Frame.WRTE, own, theirs, bytes)); check(Frame.read(from).what == Frame.OKAY) }
            when {
                what == "sync:" -> {
                    val all = ByteArrayOutputStream()
                    fun fill(n: Int) {
                        while (all.size() < n) {
                            val w = Frame.read(from)
                            check(w.what == Frame.WRTE)
                            most = maxOf(most, w.body.size)
                            all.write(w.body)
                            if (all.size() > breaks) error("gone")
                            send(Frame(Frame.OKAY, own, theirs))
                        }
                    }
                    var at = 0
                    val file = ByteArrayOutputStream()
                    while (true) {
                        fill(at + 8)
                        val head = all.toByteArray()
                        val id = String(head, at, 4)
                        val n = ByteBuffer.wrap(head).order(ByteOrder.LITTLE_ENDIAN).getInt(at + 4)
                        at += 8
                        if (id == "DONE") break
                        fill(at + n)
                        val body = all.toByteArray().copyOfRange(at, at + n)
                        if (id == "SEND") check(body.decodeToString() == "/made/up/tmp/IPanaTV.wgt")
                        if (id == "DATA") file.write(body)
                        at += n
                    }
                    pushed = file.toByteArray()
                    say("OKAY".toByteArray() + ByteArray(4))
                }
                what == "capability:" -> say(byteArrayOf(60, 0) + "secure_protocol:disabled\nplatform_version:$tizen\nsdk_toolpath:/made/up/tmp\n".toByteArray())
                what == "shell:0 getduid" -> say("$number\n".toByteArray())
                what == "shell:0 vd_appinstall ${Wgt.APP} /made/up/tmp/IPanaTV.wgt" -> {
                    say("app_id[${Wgt.APP}] install start\n".toByteArray())
                    say("app_id[${Wgt.APP}] installing[14]\n".toByteArray())
                    if (dies) return
                    val wrong = says ?: judge(unzip(pushed))
                    say((wrong?.let { "app_id[${Wgt.APP}] $it\nspend time for wascmd is [3205]ms\ncmd_ret:0" } ?: "app_id[${Wgt.APP}] installing[100]\ninstall completed\n").toByteArray())
                }
                what == "shell:0 was_execute ${Wgt.APP}" -> { if (installed != null) opened++; say((if (installed != null) "app_id[1] launched" else "app_id[1] launch failed[400]").toByteArray()) }
                else -> error(what)
            }
            send(Frame(Frame.CLSE, own, theirs))
            while (Frame.read(from).what != Frame.CLSE) Unit
        }
    }

    private var pushed = ByteArray(0)

    /** As a TV would: both signatures over everything, the right authorities, this TV, the dates, and the same author as before. */
    private fun judge(all: Map<String, ByteArray>): String? {
        fun bad(why: String, n: Int) = "install failed[118, -12], reason: Check certificate error : :$why.:<$n>"
        val who = listOf(Signer.AUTHOR to authors, Signer.DISTRIBUTOR to distributors).map { (file, authority) ->
            val chain = runCatching { verify(file, all) }.getOrElse { return bad("Invalid signature: $it", -9) }
            if (chain.size != 2 || chain[1] != authority.certificate || runCatching { chain[0].verify(authority.certificate.publicKey) }.isFailure) return bad("Invalid certificate chain in signature", -3)
            if (chain[0].notBefore.time > clock()) return bad("Certificate in signature is not valid yet", -7)
            chain[0]
        }
        // Whether TVs look at the end of the author's is not known.
        if (who[1].notAfter.time < clock()) return bad("Certificate in signature is expired", -6)
        if (number !in Certificates.tvs(who[1])) return bad("Invalid format of certificate in signature", -2)
        if (author != null && author != who[0]) return bad("Package with the same id and different certificate has been already installed", -1)
        author = who[0]
        installed = all
        return null
    }
}

internal fun unzip(bytes: ByteArray): Map<String, ByteArray> = LinkedHashMap<String, ByteArray>().also { all ->
    ZipInputStream(ByteArrayInputStream(bytes)).use { zip -> while (true) all[(zip.nextEntry ?: break).name] = zip.readBytes() }
}

/** Java's own judgement of a signature in a package, which knows nothing of how it was made. Every file has to be in it. */
internal fun verify(file: String, all: Map<String, ByteArray>): List<X509Certificate> {
    val doc = DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }.newDocumentBuilder().parse(ByteArrayInputStream(all[file]))
    val root = doc.documentElement
    val objects = root.getElementsByTagNameNS("*", "Object")
    (objects.item(0) as Element).setIdAttribute("Id", true)
    val chain = root.getElementsByTagNameNS("*", "X509Certificate").let { l -> List(l.length) { Certificates.one(java.util.Base64.getMimeDecoder().decode(l.item(it).textContent)) } }
    val factory = XMLSignatureFactory.getInstance("DOM")
    val context = DOMValidateContext(chain[0].publicKey, root)
    // Otherwise it allows no more than 30 files.
    context.setProperty("org.jcp.xml.dsig.secureValidation", false)
    val usual = factory.uriDereferencer
    context.uriDereferencer = URIDereferencer { r, c -> if (r.uri.startsWith("#")) usual.dereference(r, c) else OctetStreamData(ByteArrayInputStream(all[plain(r.uri)] ?: error("no ${r.uri}"))) }
    val signature = factory.unmarshalXMLSignature(context)
    check(signature.validate(context)) { "the signature is wrong" }
    val named = signature.signedInfo.references.map { plain((it as javax.xml.crypto.dsig.Reference).uri) }.toSet()
    val should = all.keys - Signer.DISTRIBUTOR - (if (file == Signer.AUTHOR) setOf(Signer.AUTHOR) else setOf()) + "#prop"
    check(named == should) { "$named are signed, not $should" }
    return chain
}

private fun plain(uri: String) = java.net.URLDecoder.decode(uri, "UTF-8")

internal fun wgt(version: String = "1.0.0", needs: String = "5.5", id: String = Wgt.APP, more: Map<String, String> = mapOf()): ByteArray {
    val config = """<?xml version="1.0" encoding="UTF-8"?>
<widget xmlns:tizen="http://tizen.org/ns/widgets" xmlns="http://www.w3.org/ns/widgets" id="https://example.com/made-up" version="$version" viewmodes="maximized">
<tizen:application id="$id" package="${id.substringBefore('.')}" required_version="$needs"/><content src="index.html"/><name>IPanaTV</name></widget>"""
    val out = ByteArrayOutputStream()
    ZipOutputStream(out).use { zip ->
        zip.putNextEntry(ZipEntry("css/")); zip.closeEntry()
        val files = mapOf("config.xml" to config, "index.html" to "<html>made up &amp; small</html>\r\n", "css/a.css" to "", "js/app.js" to "x".repeat(300_000), "author-signature.xml" to "old", "signature1.xml" to "old") + more
        for ((name, text) in files) { zip.putNextEntry(ZipEntry(name)); zip.write(text.toByteArray()); zip.closeEntry() }
    }
    return out.toByteArray()
}
