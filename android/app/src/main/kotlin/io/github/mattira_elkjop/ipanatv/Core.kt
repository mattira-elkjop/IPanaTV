package io.github.mattira_elkjop.ipanatv

/**
 * The shared core in Rust, `android/native`, which says more about each. Everything here takes time
 * and belongs on the one thread for it, apart from `row` and `sideAt`, which the screen may ask.
 */
object Core {
    init {
        System.loadLibrary("ipanatv")
    }

    /** Before anything else. 0 without a playlist, 1 with one, 2 if what is saved can't be opened now. */
    external fun start(folder: String, safe: Class<Safe>): Int

    // The playlist. These return what is wrong, or nothing.
    external fun add(link: String, user: String, password: String): String
    external fun load(key: String): String
    external fun other(): String
    external fun fetch(): String
    external fun due(starting: Boolean): Boolean
    external fun take(key: String): Int
    external fun drop()

    // Places, what stands beside the list, and the list
    external fun places(): IntArray
    external fun go(place: Int)
    external fun side(): Array<String>
    external fun chooseSide(n: Int): Int
    external fun sideAt(row: Int): Int
    external fun list(row: Int): IntArray
    external fun row(n: Int): String?
    external fun series(): String
    external fun leave(): Int
    external fun saw(first: Int, end: Int)
    external fun press(row: Int, key: String): IntArray

    // The menu
    external fun menu(row: Int, key: String, side: Int, playing: Boolean): Array<String>
    external fun more(): Array<String>
    external fun choose(offer: Int, row: Int): IntArray

    // Playing
    external fun play(row: Int, begin: Boolean): String
    external fun step(key: String, forward: Boolean): String
    external fun record(key: String, title: String, live: Boolean, position: Long, length: Long)
    external fun played(key: String, row: Int): Int

    // The rest
    external fun settings(): Array<String>
    external fun change(n: Int)
    external fun colours(): IntArray
    external fun status(): Array<String>
    external fun tell(note: String)
    external fun image(url: String): ByteArray?
    external fun nameOf(url: String): String
}

/** What `press` and `choose` answer. */
const val LISTS = 1
const val MENU = 2
const val PLAY = 3
const val PLAY_FROM_START = 4
const val OPENED = 5

/** The fields of an answer. */
fun fields(s: String) = s.split('\u001f')

/** What a row of the list says. */
class Row(s: String) {
    private val f = fields(s)
    val key = f[0]
    val number = f[1]
    val title = f[2]
    val beside = f[3]
    val end = f[4]
    val text = f[5]
    /** How far it was watched, or less than nothing. */
    val part = f[6].toIntOrNull()?.let { it / 1000f } ?: -1f
    val star = f[7].isNotEmpty()
    val new = f[8].isNotEmpty()
    val framed = f[9].isNotEmpty()
    val logo = f[10]
}

class Side(s: String) {
    private val f = fields(s)
    val name = f[0]
    val note = f[1]
    val news = f[2].isNotEmpty()
}

/** Something to play. */
class Play(s: String) {
    private val f = fields(s)
    val row = f[0].toInt()
    val key = f[1]
    val title = f[2]
    val live = f[3].isNotEmpty()
    val start = f[4].toLong()
    val length = f[5].toLong()
    val link = f[6]
}
