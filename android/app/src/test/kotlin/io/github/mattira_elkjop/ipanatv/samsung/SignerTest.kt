package io.github.mattira_elkjop.ipanatv.samsung

import java.io.File
import java.security.MessageDigest
import java.util.Base64
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/**
 * The installer for Samsung TVs without a TV: `gradle testDebugUnitTest` in `android/`. Needs `openssl` 3, which
 * judges what is made here, as Java's own XML signatures do.
 */
class SignerTest {
    @Test
    fun `openssl accepts the questions for certificates`() {
        val at = folder()
        val keys = Request.keys()
        File(at, "a.csr").writeText(Request.author(keys))
        File(at, "d.csr").writeText(Request.distributor(keys, "somebody@example.com", listOf(DUID, "MADEUPTV0002")))
        val a = openssl("req", "-verify", "-in", "$at/a.csr", "-noout", "-subject", "-nameopt", "RFC2253")
        assertTrue(a, "verify OK" in a && "CN=IPanaTV" in a)
        val d = openssl("req", "-verify", "-in", "$at/d.csr", "-noout", "-text", "-nameopt", "RFC2253")
        assertTrue(d, "verify OK" in d && "CN=TizenSDK" in d && "emailAddress=somebody@example.com" in d && "sha256WithRSAEncryption" in d && "2048 bit" in d)
        assertTrue(d, "URI:URN:tizen:packageid=, URI:URN:tizen:deviceid=$DUID, URI:URN:tizen:deviceid=MADEUPTV0002" in d)
    }

    /** The part about the signature itself is the same in every package, so its digests can be compared with those in
     *  packages that Tizen's own tools have signed. */
    @Test
    fun `the fixed part is written as Tizen's tools write it`() {
        fun digest(id: String, role: String) = Base64.getEncoder().encodeToString(MessageDigest.getInstance("SHA-512").digest("<Object xmlns=\"http://www.w3.org/2000/09/xmldsig#\" Id=\"prop\">${Signer.about(id, role)}</Object>".toByteArray()))
        assertEquals("aXbSAVgmAz0GsBUeZ1UmNDRrxkWhDUVGb45dZcNRq429wX3X+x6kaXT3NdNDTSNVTU+ypkysPMGvQY10fG1EWQ==", digest("AuthorSignature", "author"))
        assertEquals("/r5npk2VVA46QFJnejgONBEh4BWtjrtu9x/IFeLksjWyGmB/cMWKSJWQl7aU3YRQRZ3AesG8gF7qGyvKX9Snig==", digest("DistributorSignature", "distributor"))
    }

    @Test
    fun `others find both signatures right, and notice any change`() {
        val (one, two) = Authority("Authors") to Authority("Distributors")
        fun identity(a: Authority, csr: (java.security.KeyPair) -> String): Identity { val k = Request.keys(); return Identity(k.private, listOf(Certificates.all(a.give(csr(k))).single(), a.certificate)) }
        val author = identity(one) { Request.author(it) }
        val distributor = identity(two) { Request.distributor(it, "a@example.com", listOf(DUID)) }
        val many = (1..60).associate { "img/$it.png" to "picture $it" }
        val out = Signer.sign(Wgt.read(wgt(more = many)), author, distributor)
        val all = unzip(out)
        assertEquals(listOf(Signer.AUTHOR, Signer.DISTRIBUTOR), all.keys.take(2))
        assertEquals("{\"until\":${distributor.ends / 1000}}", all["signed.json"]!!.decodeToString())
        assertEquals(author.chain, verify(Signer.AUTHOR, all))
        assertEquals(distributor.chain, verify(Signer.DISTRIBUTOR, all))
        // The same with openssl, from the bytes alone.
        val at = folder()
        for ((file, who) in listOf(Signer.AUTHOR to author, Signer.DISTRIBUTOR to distributor)) {
            val xml = all[file]!!.decodeToString()
            File(at, "signed").writeText("<SignedInfo xmlns=\"http://www.w3.org/2000/09/xmldsig#\">" + xml.substringAfter("<SignedInfo>").substringBefore("</SignedInfo>") + "</SignedInfo>")
            File(at, "value").writeBytes(Base64.getDecoder().decode(xml.substringAfter("<SignatureValue>").substringBefore("</SignatureValue>")))
            File(at, "key.pem").writeText("-----BEGIN PUBLIC KEY-----\n" + Base64.getMimeEncoder().encodeToString(who.chain[0].publicKey.encoded) + "\n-----END PUBLIC KEY-----\n")
            assertTrue("Verified OK" in openssl("dgst", "-sha512", "-verify", "$at/key.pem", "-signature", "$at/value", "$at/signed"))
        }
        for (changed in listOf("index.html", Signer.AUTHOR, Signer.NOTE)) {
            val other = all + (changed to all[changed]!! + 32)
            assertTrue(changed, runCatching { verify(Signer.DISTRIBUTOR, other) }.isFailure)
        }
        // Signing it once more replaces the old signatures and the old date.
        val again = unzip(Signer.sign(Wgt.read(out), author, distributor))
        assertEquals(all.keys.toList(), again.keys.toList())
        for ((name, bytes) in all) assertArrayEquals(name, bytes, again[name])
    }

    @Test
    fun `takes nothing but IPanaTV`() {
        assertEquals("1.0.0", Wgt.read(wgt()).version)
        for (bytes in listOf(ByteArray(0), "no zip".toByteArray(), wgt().copyOf(600), wgt(id = "Another001.App"), wgt(more = mapOf("a b.txt" to "")), wgt(more = mapOf("../a" to "")), wgt(more = mapOf("a&b" to "")))) {
            try {
                Wgt.read(bytes)
                fail("${bytes.size} bytes were taken")
            } catch (e: Trouble) {
                assertEquals(Trouble.Kind.FILE, e.kind)
            }
        }
    }

    @Test
    fun `a message has the form that the TV knows`() {
        // As every sdb and adb writes it: little ends first, a plain sum, and the word turned over.
        val f = Frame(Frame.OPEN, 1, 0, "sync:\u0000".toByteArray()).bytes()
        assertEquals("4f50454e010000000000000006000000" + "f7010000" + "b0afbab1" + "73796e633a00", f.joinToString("") { "%02x".format(it) })
    }
}
