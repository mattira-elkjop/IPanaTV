package io.github.mattira_elkjop.ipanatv.samsung

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.channels.FileChannel
import java.nio.file.Files
import java.nio.file.NoSuchFileException
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.nio.file.StandardOpenOption
import java.security.KeyFactory
import java.security.SecureRandom
import java.security.spec.PKCS8EncodedKeySpec
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.PBEKeySpec
import javax.crypto.spec.SecretKeySpec
import org.json.JSONArray
import org.json.JSONObject

/** What a saved file turned out to be. */
sealed class Found {
    /** There is none. */
    data object Nothing : Found()
    /** There is one, and it can't be read right now. It may well be good. */
    data object Locked : Found()
    /** There is one, and it will never open. */
    data object Damaged : Found()
    class Here(val bytes: ByteArray) : Found()
}

/**
 * Small encrypted files, each in two copies that are written one after the other and always in one step,
 * so that a crash, a power cut or a damaged file leaves a good one. As `core/src/secret.rs` keeps its key.
 * `open` returns null for what can't be opened now, and nothing for what never can: `Safe` does.
 */
class Vault(private val folder: File, private val seal: (ByteArray) -> ByteArray?, private val open: (ByteArray) -> ByteArray?) {
    private fun copies(name: String) = listOf(File(folder, "$name.dat"), File(folder, "$name.copy"))

    @Synchronized
    fun read(name: String): Found {
        var (locked, damaged) = false to false
        val all = copies(name)
        for (f in all) {
            val sealed = try {
                Files.readAllBytes(f.toPath())
            } catch (_: NoSuchFileException) {
                continue
            } catch (_: IOException) {
                locked = true
                continue
            }
            val bytes = open(sealed)
            when {
                bytes == null -> locked = true
                bytes.isEmpty() -> damaged = true
                else -> {
                    for (other in all) if (other != f && runCatching { other.readBytes().contentEquals(sealed) }.getOrDefault(false).not()) runCatching { put(other, sealed) }
                    return Found.Here(bytes)
                }
            }
        }
        return if (locked) Found.Locked else if (damaged) Found.Damaged else Found.Nothing
    }

    /** False if it isn't certain that it can be read again. */
    @Synchronized
    fun write(name: String, bytes: ByteArray): Boolean = runCatching {
        val sealed = seal(bytes) ?: return false
        // What can't be opened again must not take the place of anything.
        if (open(sealed)?.contentEquals(bytes) != true) return false
        copies(name).forEach { put(it, sealed) }
        (read(name) as? Found.Here)?.bytes.contentEquals(bytes)
    }.getOrDefault(false)

    /** Moves both copies out of the way, and returns their new name. Nothing is deleted. */
    @Synchronized
    fun aside(name: String): String? {
        val then = generateSequence(1) { it + 1 }.map { "$name.before$it" }.first { n -> copies(n).none { it.exists() } }
        return then.takeIf { move(name, it) }
    }

    /** `to` must be free. */
    @Synchronized
    fun move(name: String, to: String) = copies(name).zip(copies(to)).all { (now, then) -> !now.exists() || runCatching { Files.move(now.toPath(), then.toPath(), ATOMIC_MOVE) }.isSuccess }

    private fun put(file: File, bytes: ByteArray) {
        folder.mkdirs()
        val new = File(file.path + ".new")
        FileOutputStream(new).use { it.write(bytes); it.fd.sync() }
        Files.move(new.toPath(), file.toPath(), ATOMIC_MOVE, REPLACE_EXISTING)
        // The new name has to reach the disk too, where the system lets a folder be written out.
        runCatching { FileChannel.open(folder.toPath(), StandardOpenOption.READ).use { it.force(true) } }
    }
}

/** A TV that was chosen or installed to. */
class Known(val id: String, val name: String, val ip: String, val version: String)

/**
 * The user's own keys and certificates for Samsung TVs. The author's says whose app it is. A TV takes an
 * update only with the same one: with another, the app and its watch history there have to go first. So it is
 * made once and never replaced, unless the user asks for that, and even then it is kept beside the new one.
 * The distributor's only says which TVs may install it, ends after about a year, and can be made again.
 */
class Keys(private val vault: Vault) {
    /** The author's, or why there is none. */
    @Synchronized
    fun author(): Pair<Found, Identity?> = when (val f = vault.read(AUTHOR)) {
        is Found.Here -> identity(f.bytes)?.let { f to it } ?: (Found.Damaged to null)
        else -> f to null
    }

    /** Keeps a new one, only where there is none at all. */
    @Synchronized
    fun keep(author: Identity): Boolean = vault.read(AUTHOR) == Found.Nothing && vault.write(AUTHOR, bytes(author))

    /** The author's key and certificate as plain bytes, for whoever encrypts them: the backup file, and later the
     *  sync. Null if there is none that can be read. */
    fun give(): ByteArray? = author().second?.let(::bytes)

    enum class Taken { NEW, SAME, OTHER, WRONG, FAILED }

    /** Takes what `give` gave on this or another device. A different one that is here already stays, and the answer
     *  is `OTHER`, unless `instead` says that the user wants that. Then the one before is put aside. */
    @Synchronized
    fun take(bytes: ByteArray, instead: Boolean = false): Taken {
        val new = identity(bytes) ?: return Taken.WRONG
        val (found, now) = author()
        if (now != null && now.chain[0] == new.chain[0]) return Taken.SAME
        if (found != Found.Nothing) {
            if (!instead) return Taken.OTHER
            val before = vault.aside(AUTHOR) ?: return Taken.FAILED
            if (vault.write(AUTHOR, bytes(new))) return Taken.NEW
            // The one before is still better than none.
            if (vault.read(AUTHOR) == Found.Nothing) vault.move(before, AUTHOR)
            return Taken.FAILED
        }
        return if (vault.write(AUTHOR, bytes(new))) Taken.NEW else Taken.FAILED
    }

    /** Makes room for a new one, after one that will never open again. */
    @Synchronized
    fun giveUp(): Boolean = author().first == Found.Damaged && vault.aside(AUTHOR) != null

    /** The distributor's certificate with the TVs that it is for. */
    fun distributor(): Pair<Identity, List<String>>? = runCatching {
        val j = JSONObject((vault.read(DISTRIBUTOR) as Found.Here).bytes.decodeToString())
        identity(j)!! to j.getJSONArray("tvs").strings()
    }.getOrNull()

    fun keepDistributor(who: Identity, tvs: List<String>) = vault.write(DISTRIBUTOR, json(who).put("tvs", JSONArray(tvs)).toString().toByteArray())

    /** A TV didn't take it, so the next installation asks for a new one. */
    fun dropDistributor() { distributor()?.let { (who, _) -> keepDistributor(who, listOf()) } }

    /** The last one is the chosen one. */
    fun tvs(): List<Known> = runCatching {
        val a = JSONArray((vault.read(TVS) as Found.Here).bytes.decodeToString())
        List(a.length()) { a.getJSONObject(it) }.map { Known(it.getString("id"), it.getString("name"), it.getString("ip"), it.getString("version")) }
    }.getOrDefault(listOf())

    @Synchronized
    fun keepTv(tv: Known) {
        // One that was chosen before anything was installed has no number yet.
        val others = tvs().filter { it.ip != tv.ip && (it.id.isEmpty() || it.id != tv.id) }.takeLast(9)
        vault.write(TVS, JSONArray((others + tv).map { JSONObject().put("id", it.id).put("name", it.name).put("ip", it.ip).put("version", it.version) }).toString().toByteArray())
    }

    private fun identity(bytes: ByteArray) = runCatching { identity(JSONObject(bytes.decodeToString())) }.getOrNull()

    /** Null unless key and certificate belong together. */
    private fun identity(j: JSONObject): Identity? = runCatching {
        val key = KeyFactory.getInstance("RSA").generatePrivate(PKCS8EncodedKeySpec(Base64.getDecoder().decode(j.getString("key"))))
        Identity(key, j.getJSONArray("chain").strings().map { Certificates.one(Base64.getDecoder().decode(it)) }).takeIf { fits(it) }
    }.getOrNull()

    private fun bytes(who: Identity) = json(who).toString().toByteArray()

    private fun json(who: Identity) = Base64.getEncoder().run {
        JSONObject().put("key", encodeToString(who.key.encoded)).put("chain", JSONArray(who.chain.map { encodeToString(it.encoded) }))
    }

    private fun JSONArray.strings() = List(length()) { getString(it) }

    companion object {
        private const val AUTHOR = "author"
        private const val DISTRIBUTOR = "distributor"
        private const val TVS = "tvs"

        fun fits(who: Identity): Boolean {
            val a = who.chain[0].publicKey as? java.security.interfaces.RSAPublicKey
            return a != null && a.modulus == (who.key as? java.security.interfaces.RSAPrivateKey)?.modulus
        }

        const val DAY = 24 * 3_600_000L

        /** Days until the certificate ends, if that is less than a month away. Negative after it. */
        fun daysLeft(ends: Long, now: Long): Int? = Math.floorDiv(ends - now, DAY).toInt().takeIf { it < 30 }

        /** What to remind of, or nothing. */
        fun reminder(ends: Long, now: Long): String = when (val left = daysLeft(ends, now)) {
            null -> ""
            in Int.MIN_VALUE..-1 -> "Your Samsung TV certificate has ended. Renew it in Settings, Samsung TV, to keep updating IPanaTV on the TV."
            0 -> "Your Samsung TV certificate ends today. Renew it in Settings, Samsung TV."
            else -> "Your Samsung TV certificate ends in ${if (left == 1) "1 day" else "$left days"}. Renew it in Settings, Samsung TV."
        }
    }
}

/** The file that the user keeps the author's key in, encrypted with a password. Built like the app's other
 *  backups (`seal_with` in `core/src/secret.rs`), with a first line of its own. */
object KeyFile {
    const val NAME = "IPanaTV Samsung TV.key"
    private val MARK = "IPanaTV Samsung 1\n".toByteArray()
    private const val ROUNDS = 600_000

    fun seal(password: String, bytes: ByteArray): ByteArray {
        val (salt, nonce) = SecureRandom().let { r -> ByteArray(16).also(r::nextBytes) to ByteArray(12).also(r::nextBytes) }
        val sealed = cipher(Cipher.ENCRYPT_MODE, password, salt, ROUNDS, nonce).doFinal(bytes)
        // The core puts the check value before the text, and Java after it.
        val body = sealed.size - 16
        return MARK + salt + ByteArray(4) { (ROUNDS shr it * 8).toByte() } + nonce + sealed.copyOfRange(body, sealed.size) + sealed.copyOf(body)
    }

    fun isOne(file: ByteArray) = file.size > MARK.size + 48 && file.copyOf(MARK.size).contentEquals(MARK)

    /** Null if the password is another one, or the file is damaged. */
    fun open(password: String, file: ByteArray): ByteArray? = runCatching {
        if (!isOne(file)) return null
        fun part(from: Int, size: Int) = file.copyOfRange(MARK.size + from, MARK.size + from + size)
        val rounds = part(16, 4).foldRight(0) { b, n -> (n shl 8) or (b.toInt() and 0xFF) }
        // One made to keep the phone busy for hours is refused.
        if (rounds !in 1..10_000_000) return null
        cipher(Cipher.DECRYPT_MODE, password, part(0, 16), rounds, part(20, 12)).doFinal(file.copyOfRange(MARK.size + 48, file.size) + part(32, 16))
    }.getOrNull()

    private fun cipher(mode: Int, password: String, salt: ByteArray, rounds: Int, nonce: ByteArray): Cipher {
        val key = SecretKeyFactory.getInstance("PBKDF2WithHmacSHA256").generateSecret(PBEKeySpec(password.toCharArray(), salt, rounds, 256)).encoded
        return Cipher.getInstance("AES/GCM/NoPadding").apply { init(mode, SecretKeySpec(key, "AES"), GCMParameterSpec(128, nonce)) }
    }
}
