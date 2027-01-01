package io.github.mattira_elkjop.ipanatv

/**
 * The shared core in Rust, `android/native`, which says more about each. Everything here takes time
 * and belongs on the one thread for it, apart from `row`, `sideAt`, `programmes` and `describe`, which the screen may ask.
 */
object Core {
    init {
        System.loadLibrary("ipanatv")
    }

    /** Before anything else. 0 without a playlist, 1 with one, 2 if what is saved can't be opened now. */
    external fun start(folder: String, safe: Class<Safe>): Int

    // The playlist. These return what is wrong, or nothing.
    external fun add(link: String, user: String, password: String, guide: String): String
    external fun load(key: String): String
    external fun other(): String
    external fun fetch(): String
    external fun due(starting: Boolean): Boolean
    external fun take(key: String): Int
    external fun drop()
    external fun guideDue(starting: Boolean): Boolean
    external fun guide(fetch: Boolean): String
    external fun findNames(): Boolean
    external fun named(key: String): Int
    external fun country(code: String)
    external fun unknown(): Boolean
    external fun fetchEpisodes(): Boolean
    external fun filled(fetched: Boolean): Int

    // Places, what stands beside the list, and the list
    external fun places(): IntArray
    external fun go(place: Int): Int
    external fun rest(row: Int, key: String)
    external fun resume(): Int
    external fun search(words: String)
    external fun findHere(words: String)
    external fun sideWith(words: String): String
    external fun side(): Array<String>
    // The search that begins with what is open: in the categories, or in the titles of one.
    external fun seek(): Array<String>
    external fun seekFrom(groups: Boolean, row: Int, key: String)
    external fun seekWords(words: String)
    external fun seekTick(n: Int)
    external fun seekOpen(n: Int): Int
    external fun seekAgain()
    external fun seekEnd(): Int
    external fun chooseSide(n: Int): Int
    external fun carry(n: Int, down: Boolean): Int
    external fun sideAt(row: Int): Int
    external fun list(row: Int): IntArray
    external fun row(n: Int): String?
    external fun about(row: Int, key: String, whole: Boolean): String
    external fun news(): Int
    external fun programmes(row: Int, from: Long, to: Long): Array<String>?
    external fun programme(row: Int, start: Long): String
    external fun onNow(key: String): String
    external fun series(): String
    external fun leave(): Int
    external fun saw(first: Int, end: Int)
    external fun press(row: Int, key: String): IntArray
    external fun pressProgramme(row: Int, start: Long): IntArray

    // The menu
    external fun menu(row: Int, key: String, side: Int, start: Long, playing: Boolean): Array<String>
    external fun more(): Array<String>
    external fun buttons(row: Int, key: String): Array<String>
    external fun pressButton(row: Int, key: String, button: String): IntArray
    external fun choose(offer: Int, row: Int): IntArray

    // Playing
    external fun play(row: Int, begin: Boolean): String
    external fun ready(): String
    external fun firstChannel(): String
    external fun playChannel(key: String): String
    external fun replayAt(key: String, at: Long, to: Long): String
    external fun number(n: Int): String
    external fun aired(key: String, at: Long): String
    external fun replayed(key: String, played: Boolean)
    external fun volume(key: String): Int
    external fun describe(video: String, width: Int, height: Int, frames: Float, audio: String, channels: Int, speed: Long): String
    external fun reminder(): String
    external fun step(key: String, forward: Boolean): String
    external fun beside(key: String, forward: Boolean): String
    external fun lastChannel(): String
    external fun prefer(subtitles: Boolean, name: String)
    external fun heard(position: Long, busy: Boolean, times: LongArray, peaks: FloatArray, chapters: Array<String>): String
    external fun record(key: String, title: String, live: Boolean, position: Long, length: Long)
    external fun played(key: String, row: Int): Int

    // Recording. `recording` and `recordStop` may be asked at any time.
    external fun recordPlaces(all: Array<String>)
    external fun makesWay(playing: String): Int
    external fun recordStart(): Boolean
    external fun recording(): String
    external fun recordStop()
    // Planned recordings. `schedule` comes before all others about recordings, if `start` was not called.
    external fun schedule(folder: String, safe: Class<Safe>): Boolean
    external fun wakeAt(): Long
    external fun duty(): String
    external fun planned(playing: String): String
    external fun madeWay(id: Long)
    external fun source(key: String, url: String): String
    // Pausing a channel. `kept`, `keptAt`, `begins` and `letGo` may be asked at any time.
    /** 0 off, 1 it is kept from the pause on, 2 always. */
    external fun pauses(): Int
    external fun canHold(key: String): String
    external fun hold(key: String, url: String): String
    external fun toLive(key: String, url: String): String
    external fun kept(key: String, position: Long): String
    external fun keptAt(key: String, at: Long, to: Long): String
    external fun begins(url: String): Long
    external fun letGo()
    /** Follows a channel: 0 another begins, 1 it plays, 2 a wait is not its fault, 3 the connection was lost.
     *  `empty` is that of the engine.
     *  Returns 0, the milliseconds to fetch ahead from now on, or -1 if only a lighter one is a help. */
    external fun flow(what: Int, position: Long, ahead: Long, empty: Int): Long
    /** Copies of a channel that need less: key and quality of each. */
    external fun lighter(key: String): String
    /** The byte of a recording at which a moment is, or with -1 how many there are. */
    external fun byteAt(key: String, position: Long): Long
    external fun rate(video: Float, now: Float, rates: FloatArray): Int
    external fun address(url: String): String
    external fun agent(url: String, vlc: Boolean): String
    external fun pictures(times: LongArray): Float
    external fun grown(key: String, position: Long): Long

    // Typing on a phone. None of these wait for the lists.
    external fun phone(address: String, title: String, text: String, names: Array<String>): String
    external fun phoneTook(): Array<String>
    external fun phoneClose()
    external fun qr(what: String): IntArray

    // What the user has to type, the PIN, and other devices
    external fun ask(what: Int)
    external fun question(): String
    external fun visited(): String
    external fun answer(typed: String, row: Int): String
    external fun mustUnlock(): Boolean
    external fun lock(): Boolean
    external fun sync(key: String): IntArray
    external fun lastCall()
    external fun signing(): String
    external fun stopSigning()
    external fun isPhone(on: Boolean)
    external fun keepReminders()
    external fun remindAt(): Long
    external fun reminders(): String
    external fun remindsClosed(): Boolean
    external fun getShared(): Int
    external fun getting(): Boolean
    external fun looked(): String
    external fun backup(): ByteArray?
    external fun restore(bytes: ByteArray, key: String): String

    // The rest
    external fun tvKeys(own: String): Array<String>
    external fun shareTvKey(on: Boolean)
    external fun androids(): Array<String>
    external fun androidFind(own: String): Array<String>
    external fun androidName(ip: String): String
    external fun androidChoose(ip: String)
    external fun androidForget(id: String)
    external fun androidPair(ip: String, port: Int, code: String): String
    external fun androidInstall(ip: String, port: Int, file: String, code: Long, version: String): String
    external fun androidCourse(stop: Boolean): String
    external fun tally(what: Int, live: Boolean, text: String)
    external fun tallied(): Array<String>
    external fun settings(): Array<String>
    external fun change(n: Int): IntArray
    external fun removal(): Array<String>
    external fun colours(): IntArray
    external fun status(): Array<String>
    external fun starred(row: Int): Int
    external fun star(row: Int, key: String): Int
    external fun tell(note: String)
    external fun image(url: String): ByteArray?
    external fun find(what: String): ByteArray?
    external fun nameOf(url: String): String
}

/** What `press` and `choose` answer. */
const val LISTS = 1
const val MENU = 2
const val PLAY = 3
const val PLAY_FROM_START = 4
const val OPENED = 5
const val SETTINGS_AGAIN = 6
const val BEGIN = 7
const val CARRY = 8
const val ASK = 9
const val READY = 10
const val SIGN_IN = 11
const val BACKUP = 12
const val RESTORE = 13
const val RECORD = 14
const val VISIT = 15
const val SHUT = 16

/** What `Core.ask` makes ready to ask for. */
const val ASK_PIN = 0
const val ASK_BACKUP = 1
const val ASK_RESTORE = 2
const val ASK_BACKUP_ALL = 3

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
    /** Watched to the end, for a series all of it. */
    val done = f[11].isNotEmpty()
    /** What its cover says at the corner. */
    val badge = f[12]
    /** The provider keeps what this channel shows. */
    val keeps = f[13].isNotEmpty()
    /** It starts a film, an episode or a recording. */
    val starts = f[14].isNotEmpty()
}

class Side(s: String) {
    private val f = fields(s)
    val name = f[0]
    val note = f[1]
    val news = f[2].isNotEmpty()
    /** The lock beside it: closed while it waits for the PIN, open once that was entered. */
    val lock = when (f.getOrNull(3)) { "1" -> Icon.LOCK; "2" -> Icon.LOCK_OPEN; else -> null }
    val said get() = name + (if (note.isEmpty()) "" else " $note") + when (lock) { Icon.LOCK -> ", locked"; Icon.LOCK_OPEN -> ", unlocked"; else -> "" }
}

/** Something to play. Without an address the core has a question first, in the menu. */
class Play(s: String) {
    private val f = fields(s)
    val row = f[0].toInt()
    val key = f[1]
    val title = f[2]
    val live = f[3].isNotEmpty()
    val start = f[4].toLong()
    val length = f[5].toLong()
    val link = f[6]
    /** The title of the next episode, or nothing. */
    val next = f[7]
    val earlier = f[8].isNotEmpty()
    /** `heard` wants to know how loud it is. */
    val listen = f[9].isNotEmpty()
    /** The next episode follows by itself. */
    val follow = f[10].isNotEmpty()
    /** The languages that were chosen last. No subtitles is an empty one, and null no choice. */
    val audio = f[11].ifEmpty { null }?.drop(1)
    val subtitle = f[12].ifEmpty { null }?.drop(1)
    /** How loud, in percent. */
    val volume = f[13].toInt()
    /** For a programme of the past: how far into it the address begins. A jump needs another address. */
    val from = f[14].toLongOrNull()
    val past get() = from != null
    /** A recording of this device, which may still be growing. */
    val recorded = key.split('/').getOrNull(1) == "rec"
}

/** A programme of the past at some place in it: when that was on, how far one can go, and its channel. */
class Aired(s: String) {
    private val f = fields(s)
    val note = f[0]
    val most = f[1].toLong()
    val channel = f[2]
}

/** What is kept of a channel, in milliseconds since that began. */
class Kept(s: String) {
    private val f = fields(s)
    /** The live moment, and the first that is still there. */
    val length = f[0].toLong()
    val oldest = f[1].toLong()
    /** How long it can be paused from now on. */
    val left = f[2].toLong()
    val paused = f[3]
    /** How far behind the live moment it is, or 0, and that in words. */
    val behind = f[4].toLong()
    val late = f[5]
}

/** Where a skip leads: -1 is the next episode. */
class Skip(s: String) {
    private val f = fields(s)
    val to = f[0].toLong()
    val new = f[1].isNotEmpty()
    val name = f[2]
}

/** Something that the user has to type. */
class Question(s: String) {
    private val f = fields(s)
    val title = f[0]
    val text = f[1]
    val digits = f[2].isNotEmpty()
    val secret = f[3].isNotEmpty()
    /** The names of several fields, each with a letter in front as for `Core.phone`, and what is in them. */
    val names = f[4].split('\n').filter { it.isNotEmpty() }
    val typed = f[5].split('\n')
    /** A new password that a button can fill in, or nothing. */
    val suggested = f[6]
}

/** What a title is about. */
class About(s: String) {
    private val f = fields(s)
    val title = f[0]
    val facts = f.getOrElse(1) { "" }
    val text = f.getOrElse(2) { "" }
    val waiting = f.getOrElse(3) { "" }.isNotEmpty()
    val part = f.getOrElse(4) { "" }.toIntOrNull()?.let { it / 1000f } ?: -1f
}

/** A programme in the TV guide. Times in seconds. */
class Programme(s: String) {
    private val f = fields(s)
    val title = f[0]
    val start = f[1].toLong()
    val stop = f[2].toLong()
}
