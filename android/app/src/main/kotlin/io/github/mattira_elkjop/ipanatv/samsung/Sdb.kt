package io.github.mattira_elkjop.ipanatv.samsung

import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.Closeable
import java.io.DataInputStream
import java.io.EOFException
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** One message to or from a TV: six numbers, and what belongs to them. */
internal class Frame(val what: Int, val a: Int, val b: Int, val body: ByteArray = ByteArray(0)) {
    fun bytes(): ByteArray = ByteBuffer.allocate(HEAD + body.size).order(ByteOrder.LITTLE_ENDIAN)
        .putInt(what).putInt(a).putInt(b).putInt(body.size).putInt(body.sumOf { it.toInt() and 0xFF }).putInt(what.inv()).put(body).array()

    companion object {
        private const val HEAD = 24
        const val CNXN = 0x4E584E43
        const val AUTH = 0x48545541
        const val OPEN = 0x4E45504F
        const val OKAY = 0x59414B4F
        const val WRTE = 0x45545257
        const val CLSE = 0x45534C43

        fun read(from: DataInputStream): Frame {
            val head = ByteArray(HEAD).also { from.readFully(it) }
            val n = ByteBuffer.wrap(head).order(ByteOrder.LITTLE_ENDIAN)
            val (what, a, b) = List(3) { n.getInt() }
            val size = n.getInt()
            n.getInt()
            if (n.getInt() != what.inv() || size !in 0..1_000_000) throw IOException("unknown answer")
            return Frame(what, a, b, ByteArray(size).also { from.readFully(it) })
        }
    }
}

/**
 * Talks to a Samsung TV in developer mode the way Samsung's own tools do (sdb, port 26101). One thing after
 * the other: a command, or a file. The TV serves one computer or phone at a time.
 */
internal class Sdb private constructor(private val socket: Socket) : Closeable {
    private val from = DataInputStream(BufferedInputStream(socket.getInputStream()))
    private var most = 4096
    private var last = 0

    private fun send(f: Frame) = socket.getOutputStream().run { write(f.bytes()); flush() }

    private fun greet() {
        send(Frame(Frame.CNXN, 0x01000000, most, "host::sdb-net-client".toByteArray()))
        val f = Frame.read(from)
        when (f.what) {
            Frame.CNXN -> if (f.b > 0) most = minOf(most, f.b)
            // By what others report, TVs don't do this. Only computers that develop for watches and phones see it.
            Frame.AUTH -> throw Trouble(Trouble.Kind.TV, "This TV asks for a kind of sign-in that IPanaTV doesn't know yet. Please report your TV's model on the project's page.")
            else -> throw IOException("unknown answer")
        }
    }

    /** Something that goes on on the TV: what it says, and what it is told. */
    private inner class Lane(what: String) : Closeable {
        private val id = ++last
        private var there = 0
        private var open = false
        private var over = false
        private var taken = false
        private val said = ArrayDeque<ByteArray>()

        init {
            send(Frame(Frame.OPEN, id, 0, "$what\u0000".toByteArray()))
            while (!open) {
                if (over) throw IOException("refused")
                step()
            }
        }

        /** Takes in one message. What still comes from an earlier one is passed over. */
        private fun step() {
            val f = Frame.read(from)
            if (f.b != id) return
            when (f.what) {
                Frame.OKAY -> { there = f.a; open = true; taken = true }
                Frame.WRTE -> { said.add(f.body); send(Frame(Frame.OKAY, id, f.a)) }
                Frame.CLSE -> if (!over) { over = true; send(Frame(Frame.CLSE, id, f.a)) }
            }
        }

        /** Null at the end. */
        fun hear(): ByteArray? {
            while (said.isEmpty() && !over) step()
            return said.removeFirstOrNull()
        }

        fun heard() = said.isNotEmpty()

        fun tell(bytes: ByteArray) {
            for (at in bytes.indices step most) {
                if (over) throw EOFException()
                taken = false
                send(Frame(Frame.WRTE, id, there, bytes.copyOfRange(at, minOf(at + most, bytes.size))))
                while (!taken && !over) step()
            }
        }

        override fun close() {
            if (!over) runCatching { send(Frame(Frame.CLSE, id, there)) }
            over = true
        }
    }

    private fun all(what: String, told: (String) -> Unit): String = Lane(what).use { lane ->
        val out = ByteArrayOutputStream()
        while (true) {
            out.write(lane.hear() ?: break)
            told(out.toString("UTF-8"))
        }
        out.toString("UTF-8")
    }

    /** What the TV answers to a command. `told` gets all of it so far, each time that there is more. */
    fun shell(command: String, wait: Int = 15_000, told: (String) -> Unit = {}): String {
        socket.soTimeout = wait
        return all("shell:$command", told)
    }

    /** What the TV says about itself. Two bytes with the length come before it. */
    fun capability(name: String): String = Regex("$name:\\s*([^\\r\\n\\u0000]+)").find(abilities)?.groupValues?.get(1)?.trim() ?: ""
    private val abilities by lazy { socket.soTimeout = 15_000; all("capability:") {} }

    /** Puts a file on the TV. */
    fun push(bytes: ByteArray, path: String, told: (Int) -> Unit) {
        socket.soTimeout = 30_000
        Lane("sync:").use { lane ->
            fun part(id: String, n: Int, body: ByteArray = ByteArray(0)) =
                lane.tell(ByteBuffer.allocate(8 + body.size).order(ByteOrder.LITTLE_ENDIAN).put(id.toByteArray()).putInt(n).put(body).array())
            val name = path.toByteArray()
            part("SEND", name.size, name)
            for (at in bytes.indices step PART) {
                // It only speaks this early if it refuses.
                if (lane.heard()) break
                val body = bytes.copyOfRange(at, minOf(at + PART, bytes.size))
                part("DATA", body.size, body)
                told(((at + body.size) * 100L / bytes.size).toInt())
            }
            if (!lane.heard()) part("DONE", (System.currentTimeMillis() / 1000).toInt())
            var answer = ByteArray(0)
            fun fill(n: Int) { while (answer.size < n) answer += lane.hear() ?: throw EOFException() }
            fill(8)
            if (answer.decodeToString(0, 4) == "OKAY") return
            val n = ByteBuffer.wrap(answer).order(ByteOrder.LITTLE_ENDIAN).getInt(4)
            val why = runCatching { fill(8 + n.coerceIn(0, 500)); answer.decodeToString(8) }.getOrDefault("")
            throw Trouble(Trouble.Kind.REFUSED, "The TV didn't take the file${if (why.isBlank()) "" else " ($why)"}. Restart the TV by holding its power button, then try again.")
        }
    }

    override fun close() {
        runCatching { socket.close() }
    }

    companion object {
        private const val PART = 65_536

        /** The TV sometimes ends a new connection right after an earlier one, so it is tried again. */
        fun connect(ip: String, port: Int): Sdb {
            var wrong: Exception = IOException()
            repeat(3) { n ->
                if (n > 0) Thread.sleep(400)
                val socket = Socket()
                try {
                    socket.connect(InetSocketAddress(ip, port), 5000)
                    socket.soTimeout = 10_000
                    socket.tcpNoDelay = true
                    return Sdb(socket).also { it.greet() }
                } catch (e: Trouble) {
                    socket.close()
                    throw e
                } catch (e: IOException) {
                    socket.close()
                    wrong = e
                }
            }
            throw wrong
        }
    }
}
