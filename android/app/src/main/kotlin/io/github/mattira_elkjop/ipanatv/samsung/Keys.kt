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

/** A TV that was chosen or installed to. `ends` is when the certificate ends that IPanaTV was installed there with,
 *  each TV with its own, and `mark` what the TV tells about itself without being asked for its number. */
class Known(val id: String, val name: String, val ip: String, val version: String, val ends: Long = 0, val mark: String = "") {
    /** The numbers say it if both are known. Addresses move from one TV to another, and names are often alike. */
    fun same(other: Known) = when {
        id.isNotEmpty() && other.id.isNotEmpty() -> id == other.id
        mark.isNotEmpty() && other.mark.isNotEmpty() -> mark == other.mark
        else -> ip == other.ip
    }
}

/**
 * The user's own keys and certificates for Samsung TVs. The author's says whose app it is. A TV takes an
 * update only with the same one: with another, the app and its watch history there have to go first. So it is
 * made once and never replaced, unless the user asks for that, and even then it is kept beside the new one.
 * One is for all TVs: which one an app belongs to isn't in it, and more of them could only get lost.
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

    /** The author's key and certificate as plain bytes, for whoever encrypts them: the backup file and the
     *  sync. Null if there is none that can be read. */
    fun give(): ByteArray? = author().second?.let(::bytes)

    /** Whether that is the key which is here. */
    fun holds(bytes: ByteArray): Boolean? = identity(bytes)?.let { other -> author().second?.let { it.chain[0] == other.chain[0] } }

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
        // Versions before 1.25.0 didn't note the end for each TV. There was only one certificate then.
        val ends by lazy { distributor()?.first?.ends ?: 0 }
        List(a.length()) { a.getJSONObject(it) }.map { j ->
            val version = j.getString("version")
            Known(j.getString("id"), j.getString("name"), j.getString("ip"), version, j.optLong("ends").let { if (it == 0L && version.isNotEmpty()) ends else it }, j.optString("mark"))
        }
    }.getOrDefault(listOf())

    @Synchronized
    fun keepTv(tv: Known) {
        // One that was only looked at makes room first.
        val others = tvs().filter { !it.same(tv) && (it.version.isNotEmpty() || it.ip != tv.ip) }.sortedBy { it.version.isNotEmpty() }.takeLast(9)
        write(others + tv)
    }

    /** Only here: nothing changes on the TV. */
    @Synchronized
    fun forget(tv: Known) { write(tvs().filter { !it.same(tv) }) }

    private fun write(all: List<Known>) =
        vault.write(TVS, JSONArray(all.map { JSONObject().put("id", it.id).put("name", it.name).put("ip", it.ip).put("version", it.version).put("ends", it.ends).put("mark", it.mark) }).toString().toByteArray())

    /** The one from before that this TV is, also when its address is another one now. */
    fun known(ip: String, name: String, mark: String): Known? {
        val all = tvs()
        return all.lastOrNull { mark.isNotEmpty() && it.mark == mark } ?: all.filter { mark.isEmpty() || it.mark.isEmpty() }.let { old -> old.lastOrNull { it.ip == ip } ?: old.singleOrNull { it.name == name } }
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

        /** What to remind of, or nothing. Each TV has the certificate that it was installed with. */
        fun reminder(tvs: List<Known>, now: Long): String {
            val due = tvs.filter { it.version.isNotEmpty() && it.ends > 0 }.sortedBy { it.ends }.mapNotNull { tv -> daysLeft(tv.ends, now)?.let { tv.name to it } }
            val when_ = { left: Int -> if (left < 0) "has ended" else if (left == 0) "ends today" else if (left == 1) "ends in 1 day" else "ends in $left days" }
            return when (due.size) {
                0 -> ""
                1 -> "The certificate for IPanaTV on ${due[0].first} ${when_(due[0].second)}. Renew it in Settings, Samsung TV."
                else -> "Certificates to renew in Settings, Samsung TV: ${due.joinToString { (name, left) -> "$name (${when_(left)})" }}."
            }
        }

        private fun older(a: String, b: String): Boolean {
            fun numbers(s: String) = s.split('.').map { it.toIntOrNull() ?: 0 }
            val (x, y) = numbers(a) to numbers(b)
            return (y.indices.map { y[it] - x.getOrElse(it) { 0 } }.firstOrNull { it != 0 } ?: 0) > 0
        }

        /** From this version on the TV app fetches newer ones by itself, and tells when it needs the phone. */
        fun updatesItself(tv: Known) = tv.version.isNotEmpty() && !older(tv.version, "1.26.0")

        /** The TVs that have an older version than this phone and need it for a newer one. All apps have the same number. */
        fun behind(tvs: List<Known>, version: String) = tvs.filter { it.version.isNotEmpty() && !updatesItself(it) && older(it.version, version) }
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
