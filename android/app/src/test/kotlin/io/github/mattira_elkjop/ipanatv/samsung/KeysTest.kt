package io.github.mattira_elkjop.ipanatv.samsung

import java.io.File
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** A phone's Keystore, with its moods. */
internal class Lock {
    var locked = false
    fun seal(b: ByteArray): ByteArray? = if (locked) null else "sealed".toByteArray() + b.map { (it.toInt() xor 0x5A).toByte() } + sum(b)
    fun open(b: ByteArray): ByteArray? {
        if (locked) return null
        if (b.size < 8 || b.decodeToString(0, 6) != "sealed") return ByteArray(0)
        val text = b.copyOfRange(6, b.size - 1).map { (it.toInt() xor 0x5A).toByte() }.toByteArray()
        return if (sum(text) == b.last()) text else ByteArray(0)
    }
    private fun sum(b: ByteArray) = b.sumOf { it.toInt() and 0xFF }.toByte()
}

/** The author's key must never be lost or replaced: without it the TV's watch history goes with the next update. */
class KeysTest {
    private val at = folder()
    private val lock = Lock()
    private fun keys() = Keys(Vault(at, lock::seal, lock::open))
    private val dat = File(at, "author.dat")
    private val copy = File(at, "author.copy")

    private companion object {
        val authority = Authority("Authors")
        fun someone(): Identity { val k = Request.keys(); return Identity(k.private, listOf(Certificates.all(authority.give(Request.author(k))).single(), authority.certificate)) }
        val a = someone()
        val b = someone()
    }

    private fun isHere(who: Identity) = assertEquals(who.chain, keys().author().second?.chain)

    @Test
    fun `is kept once and never replaced by a new one`() {
        assertEquals(Found.Nothing, keys().author().first)
        assertTrue(keys().keep(a))
        assertFalse(keys().keep(b))
        isHere(a)
        assertEquals(a.key, keys().author().second!!.key)
        assertFalse("it can be read in the file", "key" in dat.readBytes().decodeToString())
    }

    @Test
    fun `one good copy is enough, and makes the other one good again`() {
        keys().keep(a)
        val good = dat.readBytes()
        val hurts = listOf<(File) -> Unit>({ it.delete() }, { it.writeBytes(ByteArray(0)) }, { it.writeBytes(good.copyOf(good.size / 2)) }, { f -> f.writeBytes(good.clone().also { g -> g[40] = (g[40] + 1).toByte() }) })
        for (f in listOf(dat, copy)) for (hurt in hurts) {
            hurt(f)
            isHere(a)
            assertTrue(f.name, dat.readBytes().contentEquals(good))
        }
    }

    @Test
    fun `what can't be opened now is never given up`() {
        keys().keep(a)
        val other = keysBytes(b)
        lock.locked = true
        assertEquals(Found.Locked, keys().author().first)
        assertFalse(keys().keep(b))
        assertFalse(keys().giveUp())
        assertEquals(Keys.Taken.OTHER, keys().take(other))
        // Even if the user wants another one: it can't be saved now, so the old one stays.
        assertEquals(Keys.Taken.FAILED, keys().take(other, true))
        lock.locked = false
        isHere(a)
    }

    @Test
    fun `a file that can't be read is not one that is missing`() {
        keys().keep(a)
        // Stands for any error of the disk: a folder in the place of the file.
        for (f in listOf(dat, copy)) { f.renameTo(File(f.path + ".away")); f.mkdir() }
        assertEquals(Found.Locked, keys().author().first)
        assertFalse(keys().keep(b))
        for (f in listOf(dat, copy)) { f.delete(); File(f.path + ".away").renameTo(f) }
        isHere(a)
    }

    @Test
    fun `damaged for good is told, and only the user makes room`() {
        keys().keep(a)
        for (f in listOf(dat, copy)) f.writeBytes("nonsense".toByteArray())
        assertEquals(Found.Damaged, keys().author().first)
        assertFalse(keys().keep(b))
        assertTrue(keys().giveUp())
        assertTrue(keys().keep(b))
        assertEquals("nonsense", File(at, "author.before1.dat").readText())
        isHere(b)
    }

    @Test
    fun `another one is only taken when the user says so, and the old one is kept`() {
        keys().keep(a)
        val other = keysBytes(b)
        assertEquals(Keys.Taken.SAME, keys().take(keysBytes(a)))
        assertEquals(Keys.Taken.OTHER, keys().take(other))
        assertEquals(Keys.Taken.WRONG, keys().take("{}".toByteArray(), true))
        isHere(a)
        assertEquals(Keys.Taken.NEW, keys().take(other, true))
        isHere(b)
        assertEquals(Keys.Taken.NEW, keys().take(keysBytes(a), true))
        isHere(a)
        assertTrue(File(at, "author.before1.dat").exists() && File(at, "author.before2.copy").exists())
    }

    @Test
    fun `a full disk leaves the old one`() {
        keys().keep(a)
        // It fails at the moment when the old one is already out of the way.
        val vault = Vault(at, { b -> if (dat.exists()) lock.seal(b) else null }, lock::open)
        assertEquals(Keys.Taken.FAILED, Keys(vault).take(keysBytes(b), true))
        isHere(a)
    }

    /** Ends the program at any moment while it saves over and over, as a power cut would. */
    @Test
    fun `a crash at any moment leaves a whole one`() {
        assertEquals(Keys.Taken.NEW, keys().take(keysBytes(a)))
        val java = File(System.getProperty("java.home"), "bin/java").path
        File(at, "other").writeBytes(keysBytes(b))
        File(at, "one").writeBytes(keysBytes(a))
        repeat(12) { n ->
            val p = ProcessBuilder(java, "-cp", System.getProperty("java.class.path"), "io.github.mattira_elkjop.ipanatv.samsung.SaverKt", at.path).redirectErrorStream(true).start()
            assertEquals("ready", p.inputStream.bufferedReader().lineSequence().first { !it.startsWith("Picked up") })
            Thread.sleep(5L + n * 7)
            p.destroyForcibly().waitFor(10, TimeUnit.SECONDS)
            // Between putting one aside and saving the next there may be none in its place, but the one before is whole.
            if (keys().author().second == null) {
                val beside = at.listFiles()!!.filter { it.name.startsWith("author.before") }.sortedBy { it.lastModified() }.mapNotNull { f -> lock.open(f.readBytes())?.takeIf { it.isNotEmpty() } }
                assertEquals(Found.Nothing, keys().author().first)
                assertEquals(Keys.Taken.NEW, keys().take(beside.last()))
            }
            assertNotNull(keys().author().second)
        }
    }

    @Test
    fun `the file with a password opens on another phone`() {
        keys().keep(a)
        val file = KeyFile.seal("made up", keys().give()!!)
        assertTrue(KeyFile.isOne(file))
        assertNull(KeyFile.open("made up!", file))
        assertNull(KeyFile.open("made up", file.copyOf(file.size - 1)))
        assertNull(KeyFile.open("made up", "IPanaTV backup 1\n".toByteArray() + ByteArray(100)))
        assertFalse("key" in file.decodeToString())
        val phone = Keys(Vault(folder(), lock::seal, lock::open))
        assertEquals(Keys.Taken.NEW, phone.take(KeyFile.open("made up", file)!!))
        assertEquals(a.chain, phone.author().second!!.chain)
    }

    @Test
    fun `reminds a month before the end`() {
        val end = 1_830_000_000_000L
        fun at(days: Double) = Keys.reminder(listOf(Known("X", "Kitchen", "192.0.2.1", "1.0", end)), end - (days * Keys.DAY).toLong())
        assertEquals("", at(400.0))
        assertEquals("", at(30.0))
        assertTrue("Kitchen ends in 29 days" in at(29.9))
        assertTrue("in 1 day." in at(1.5))
        assertTrue("today" in at(0.5))
        assertTrue("has ended" in at(-0.1))
        assertTrue("has ended" in at(-300.0))
    }

    @Test
    fun `knows the TVs`() {
        keys().keepTv(Known("", "Made up", "192.0.2.1", ""))
        keys().keepTv(Known("X", "Made up", "192.0.2.1", "1.0"))
        keys().keepTv(Known("Y", "Another", "192.0.2.2", "1.0"))
        keys().keepTv(Known("X", "Made up", "192.0.2.9", "1.1"))
        assertEquals(listOf("Y 192.0.2.2 1.0", "X 192.0.2.9 1.1"), keys().tvs().map { "${it.id} ${it.ip} ${it.version}" })
    }

    @Test
    fun `reminds of each TV by its own certificate`() {
        val end = 1_830_000_000_000L
        val tvs = listOf(Known("X", "Kitchen", "192.0.2.1", "1.0.0", end), Known("Y", "Cabin", "192.0.2.2", "1.2.0", end - 40 * Keys.DAY), Known("Z", "Attic", "192.0.2.3", "1.10.0", end + 300 * Keys.DAY), Known("", "Only seen", "192.0.2.4", ""))
        assertEquals("", Keys.reminder(tvs, end - 80 * Keys.DAY))
        val one = Keys.reminder(tvs, end - 45 * Keys.DAY)
        assertTrue(one, "Cabin ends in 5 days" in one && "Kitchen" !in one)
        val two = Keys.reminder(tvs, end - 10 * Keys.DAY)
        assertTrue(two, "Cabin (has ended), Kitchen (ends in 10 days)" in two && "Attic" !in two)
        assertEquals(listOf("Kitchen", "Cabin"), Keys.behind(tvs, "1.10.0").map { it.name })
        assertEquals(listOf<String>(), Keys.behind(tvs, "").map { it.name })
        // Newer ones fetch their updates by themselves, and this phone doesn't learn of it.
        val own = listOf(Known("X", "Kitchen", "192.0.2.1", "1.25.0", end), Known("Y", "Cabin", "192.0.2.2", "1.26.0", end))
        assertEquals(listOf("Kitchen"), Keys.behind(own, "1.27.0").map { it.name })
        assertEquals(listOf("Cabin"), own.filter(Keys::updatesItself).map { it.name })
    }

    @Test
    fun `tells TVs with the same name apart, and finds one at a new address`() {
        val k = keys()
        k.keepTv(Known("X", "TV", "192.0.2.1", "1.0", 5, "uuid:x"))
        k.keepTv(Known("Y", "TV", "192.0.2.2", "1.1", 6, "uuid:y"))
        assertEquals("X", k.known("192.0.2.7", "TV", "uuid:x")!!.id)
        assertNull("a third one with that name", k.known("192.0.2.8", "TV", "uuid:z"))
        // The third one has the first one's old address, and that one is not lost.
        k.keepTv(Known("", "TV", "192.0.2.1", "", 0, "uuid:z"))
        k.keepTv(Known("Z", "TV", "192.0.2.1", "1.2", 7, "uuid:z"))
        assertEquals(listOf("X 5", "Y 6", "Z 7"), keys().tvs().map { "${it.id} ${it.ends}" })
        k.forget(k.tvs()[1])
        assertEquals(listOf("X", "Z"), keys().tvs().map { it.id })
        // From before 1.25.0, without a mark: by the address, or by the name if only one has it.
        val old = keys()
        old.keepTv(Known("O", "Old one", "192.0.2.20", "1.0"))
        assertEquals("O", old.known("192.0.2.21", "Old one", "uuid:o")!!.id)
    }

    private fun keysBytes(who: Identity) = Keys(Vault(folder(), Lock()::seal, Lock()::open)).also { it.keep(who) }.give()!!
}
