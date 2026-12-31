package io.github.mattira_elkjop.ipanatv.samsung

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.security.MessageDigest
import java.security.PrivateKey
import java.security.Signature
import java.security.cert.X509Certificate
import java.util.Base64
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream
import javax.xml.parsers.DocumentBuilderFactory
import org.w3c.dom.Element

/** A key with its certificate, and after that the certificates of who gave it, without the root. */
class Identity(val key: PrivateKey, val chain: List<X509Certificate>) {
    val ends get() = chain[0].notAfter.time
    val begins get() = chain[0].notBefore.time
}

/** The app for the TV as it comes out of a `.wgt`, which is a zip file, without its old signatures. */
class Wgt private constructor(val files: List<Pair<String, ByteArray>>, val version: String, val needs: String) {
    companion object {
        const val PACKAGE = "iPanaTVapp"
        const val APP = "iPanaTVapp.IPanaTV"
        private const val MOST = 200_000_000

        /** Only IPanaTV itself is taken, and only what can be signed without doubt. */
        fun read(bytes: ByteArray): Wgt {
            val files = LinkedHashMap<String, ByteArray>()
            var all = 0L
            runCatching {
                ZipInputStream(ByteArrayInputStream(bytes)).use { zip ->
                    while (true) {
                        val e = zip.nextEntry ?: break
                        if (e.isDirectory) continue
                        val out = ByteArrayOutputStream()
                        val part = ByteArray(1 shl 16)
                        while (true) {
                            val n = zip.read(part)
                            if (n < 0) break
                            all += n
                            if (all > MOST) throw wrong("it is too large")
                            out.write(part, 0, n)
                        }
                        if (files.put(e.name, out.toByteArray()) != null) throw wrong("${e.name} is in it twice")
                    }
                }
            }.onFailure { throw it as? Trouble ?: wrong("it is damaged") }
            files.keys.removeAll { it == Signer.AUTHOR || Regex("signature\\d+\\.xml").matches(it) }
            val config = files["config.xml"] ?: throw wrong("it isn't an app for Samsung TVs")
            // Names stand in the signature too. Other signs would have to be written in a way that TVs may read differently.
            files.keys.firstOrNull { !Regex("[A-Za-z0-9._-]+(/[A-Za-z0-9._-]+)*").matches(it) || ".." in it }?.let { throw wrong("the name \"$it\" in it can't be signed") }
            val root = runCatching {
                if ("<!DOCTYPE" in config.decodeToString()) throw Exception()
                DocumentBuilderFactory.newInstance().apply { isNamespaceAware = true }.newDocumentBuilder().parse(ByteArrayInputStream(config)).documentElement
            }.getOrNull() ?: throw wrong("its config.xml can't be read")
            val app = root.getElementsByTagNameNS("*", "application").item(0) as? Element
            if (app?.getAttribute("id") != APP || app.getAttribute("package") != PACKAGE) throw wrong("it is another app")
            return Wgt(files.toList(), root.getAttribute("version"), app.getAttribute("required_version"))
        }

        private fun wrong(why: String) = Trouble(Trouble.Kind.FILE, "This file can't be installed: $why. Download the newest IPanaTV file for Samsung TVs and choose that one.")
    }
}

/**
 * Signs the app for the TV: first as its author, then as the one who hands it out, whose signature
 * covers the author's too. The form is W3C's "XML Digital Signatures for Widgets".
 *
 * A signature is only worth something if both sides write the signed part of it in exactly the same way.
 * So it is made in that canonical form right away: no spaces, attributes in their order, no short tags. Names of
 * files have "%2F" for "/", as Tizen's own tools write them.
 */
object Signer {
    const val AUTHOR = "author-signature.xml"
    const val DISTRIBUTOR = "signature1.xml"
    /** Tells the TV app when the certificate ends, in seconds since 1970, so that it reminds of that by itself. */
    const val NOTE = "signed.json"

    private const val DSIG = "http://www.w3.org/2000/09/xmldsig#"
    private const val SHA512 = "http://www.w3.org/2001/04/xmlenc#sha512"
    private const val PROPERTIES = "http://www.w3.org/2009/xmldsig-properties"
    private const val WIDGETS = "http://www.w3.org/ns/widgets-digsig#"

    fun sign(app: Wgt, author: Identity, distributor: Identity): ByteArray {
        val note = "{\"until\":${distributor.ends / 1000}}".toByteArray()
        val files = app.files.filter { it.first != NOTE } + (NOTE to note)
        val first = AUTHOR to signature("AuthorSignature", "author", files, author).toByteArray()
        val second = DISTRIBUTOR to signature("DistributorSignature", "distributor", listOf(first) + files, distributor).toByteArray()
        val out = ByteArrayOutputStream()
        ZipOutputStream(out).use { zip ->
            for ((name, bytes) in listOf(first, second) + files) {
                zip.putNextEntry(ZipEntry(name))
                zip.write(bytes)
                zip.closeEntry()
            }
        }
        return out.toByteArray()
    }

    internal fun signature(id: String, role: String, files: List<Pair<String, ByteArray>>, who: Identity): String {
        val signed = StringBuilder("<CanonicalizationMethod Algorithm=\"http://www.w3.org/2001/10/xml-exc-c14n#\"></CanonicalizationMethod>")
            .append("<SignatureMethod Algorithm=\"http://www.w3.org/2001/04/xmldsig-more#rsa-sha512\"></SignatureMethod>")
        for ((name, bytes) in files) signed.append("<Reference URI=\"${name.replace("/", "%2F")}\">${digest(bytes)}</Reference>")
        signed.append("<Reference URI=\"#prop\"><Transforms><Transform Algorithm=\"http://www.w3.org/2006/12/xml-c14n11\"></Transform></Transforms>")
            .append(digest("<Object xmlns=\"$DSIG\" Id=\"prop\">${about(id, role)}</Object>".toByteArray())).append("</Reference>")
        val value = Signature.getInstance("SHA512withRSA").run {
            initSign(who.key)
            // A part that stands alone names the namespace that the whole has at its top.
            update("<SignedInfo xmlns=\"$DSIG\">$signed</SignedInfo>".toByteArray())
            sign()
        }
        val chain = who.chain.joinToString("") { "<X509Certificate>\n${base64(it.encoded).chunked(76).joinToString("\n")}\n</X509Certificate>" }
        return "<Signature xmlns=\"$DSIG\" Id=\"$id\"><SignedInfo>$signed</SignedInfo><SignatureValue>${base64(value)}</SignatureValue>" +
            "<KeyInfo><X509Data>$chain</X509Data></KeyInfo><Object Id=\"prop\">${about(id, role)}</Object></Signature>"
    }

    internal fun about(id: String, role: String): String {
        fun one(name: String, what: String) = "<SignatureProperty Id=\"$name\" Target=\"#$id\">$what</SignatureProperty>"
        return "<SignatureProperties xmlns:dsp=\"$PROPERTIES\">" + one("profile", "<dsp:Profile URI=\"${WIDGETS}profile\"></dsp:Profile>") +
            one("role", "<dsp:Role URI=\"${WIDGETS}role-$role\"></dsp:Role>") + one("identifier", "<dsp:Identifier></dsp:Identifier>") + "</SignatureProperties>"
    }

    private fun digest(bytes: ByteArray) = "<DigestMethod Algorithm=\"$SHA512\"></DigestMethod><DigestValue>${base64(MessageDigest.getInstance("SHA-512").digest(bytes))}</DigestValue>"

    private fun base64(bytes: ByteArray) = Base64.getEncoder().encodeToString(bytes)
}
