package io.github.mattira_elkjop.ipanatv.samsung

import java.io.ByteArrayInputStream
import java.security.KeyPair
import java.security.KeyPairGenerator
import java.security.Signature
import java.security.cert.CertificateFactory
import java.security.cert.X509Certificate
import java.util.Base64

/** The little of ASN.1 that asking for a certificate takes. */
internal object Der {
    fun tlv(tag: Int, vararg parts: ByteArray): ByteArray {
        val body = parts.fold(ByteArray(0)) { a, b -> a + b }
        val n = body.size
        val head = when {
            n < 0x80 -> byteArrayOf(tag.toByte(), n.toByte())
            n < 0x100 -> byteArrayOf(tag.toByte(), 0x81.toByte(), n.toByte())
            n < 0x10000 -> byteArrayOf(tag.toByte(), 0x82.toByte(), (n shr 8).toByte(), n.toByte())
            else -> byteArrayOf(tag.toByte(), 0x83.toByte(), (n shr 16).toByte(), (n shr 8).toByte(), n.toByte())
        }
        return head + body
    }

    fun seq(vararg parts: ByteArray) = tlv(0x30, *parts)
    fun set(vararg parts: ByteArray) = tlv(0x31, *parts)

    fun oid(dotted: String): ByteArray {
        val n = dotted.split('.').map { it.toInt() }
        val out = mutableListOf((n[0] * 40 + n[1]).toByte())
        for (v in n.drop(2)) {
            // Seven bits in each byte, and all but the last one marked.
            val groups = generateSequence(v) { (it shr 7).takeIf { left -> left > 0 } }.map { it and 0x7F }.toList().reversed()
            groups.forEachIndexed { i, g -> out.add((if (i < groups.size - 1) g or 0x80 else g).toByte()) }
        }
        return tlv(0x06, out.toByteArray())
    }
}

/** Questions for certificates (PKCS#10), as Samsung wants them. */
internal object Request {
    private const val COUNTRY = "2.5.4.6"
    private const val EMAIL = "1.2.840.113549.1.9.1"
    /** Country, state, place, organisation and unit stay empty, which Samsung accepts. */
    private val PLACE = listOf(COUNTRY, "2.5.4.8", "2.5.4.7", "2.5.4.10", "2.5.4.11").map { it to "" }

    fun keys(): KeyPair = KeyPairGenerator.getInstance("RSA").run { initialize(2048); generateKeyPair() }

    /** Says whose app it is. The name is the same for everyone: the key is what tells them apart. */
    fun author(keys: KeyPair) = pem(make(keys, PLACE + ("2.5.4.3" to "IPanaTV"), listOf()))

    /** Names the TVs that may install it. Samsung wants the account's address in it. */
    fun distributor(keys: KeyPair, email: String, tvs: List<String>) = pem(
        make(keys, listOf("2.5.4.3" to "TizenSDK") + PLACE.reversed() + (EMAIL to email), listOf("URN:tizen:packageid=") + tvs.map { "URN:tizen:deviceid=$it" }),
    )

    private fun make(keys: KeyPair, name: List<Pair<String, String>>, uris: List<String>): ByteArray {
        val subject = Der.seq(*name.map { (id, value) ->
            val kind = when (id) { COUNTRY -> 0x13; EMAIL -> 0x16; else -> 0x0C }
            Der.set(Der.seq(Der.oid(id), Der.tlv(kind, value.toByteArray())))
        }.toTypedArray())
        val more = if (uris.isEmpty()) ByteArray(0) else {
            val names = Der.seq(*uris.map { Der.tlv(0x86, it.toByteArray()) }.toTypedArray())
            Der.seq(Der.oid("1.2.840.113549.1.9.14"), Der.set(Der.seq(Der.seq(Der.oid("2.5.29.17"), Der.tlv(0x04, names)))))
        }
        val asked = Der.seq(byteArrayOf(2, 1, 0), subject, keys.public.encoded, Der.tlv(0xA0, more))
        val signed = Signature.getInstance("SHA256withRSA").run { initSign(keys.private); update(asked); sign() }
        return Der.seq(asked, Der.seq(Der.oid("1.2.840.113549.1.1.11"), byteArrayOf(5, 0)), Der.tlv(0x03, byteArrayOf(0), signed))
    }

    private fun pem(der: ByteArray) =
        "-----BEGIN CERTIFICATE REQUEST-----\n" + Base64.getEncoder().encodeToString(der).chunked(64).joinToString("\n") + "\n-----END CERTIFICATE REQUEST-----\n"
}

internal object Certificates {
    private const val BEGIN = "-----BEGIN CERTIFICATE-----"
    private const val END = "-----END CERTIFICATE-----"

    fun one(der: ByteArray) = CertificateFactory.getInstance("X.509").generateCertificate(ByteArrayInputStream(der)) as X509Certificate

    /** All certificates in an answer or a file, whatever stands around them. */
    fun all(bytes: ByteArray): List<X509Certificate> {
        val text = bytes.toString(Charsets.ISO_8859_1)
        if (BEGIN !in text) return listOfNotNull(runCatching { one(bytes) }.getOrNull())
        return text.split(BEGIN).drop(1).mapNotNull { part ->
            runCatching { one(Base64.getMimeDecoder().decode(part.substringBefore(END))) }.getOrNull()
        }
    }

    /** The TVs that a certificate names. */
    fun tvs(c: X509Certificate): List<String> = runCatching {
        c.subjectAlternativeNames.orEmpty().filter { it[0] == 6 }.map { it[1].toString() }.filter { it.startsWith(TV, true) }.map { it.drop(TV.length) }.filter { it.isNotEmpty() }
    }.getOrDefault(listOf())

    private const val TV = "URN:tizen:deviceid="
}
