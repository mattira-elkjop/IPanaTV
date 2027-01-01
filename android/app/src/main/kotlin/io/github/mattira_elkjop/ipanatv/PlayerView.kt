package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.RectF
import android.media.AudioManager
import android.os.Debug
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.Gravity
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.widget.FrameLayout
import java.util.Locale
import kotlin.concurrent.thread
import kotlin.math.abs

/** "1:02:03" */
fun clock(ms: Long): String {
    val s = ms / 1000
    return if (s >= 3600) String.format(Locale.ROOT, "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) else String.format(Locale.ROOT, "%d:%02d", s / 60, s % 60)
}

/** What the player needs from the app around it. */
interface Around {
    /** Counts how often VLC was needed, as `Core.tally`. */
    fun tally(what: Int, live: Boolean, text: String = "")
    /** Writes down where something is being watched. */
    fun record(play: Play, position: Long, length: Long)
    fun step(play: Play, forward: Boolean)
    fun menu(play: Play)
    /** The next or the earlier episode. */
    fun beside(play: Play, forward: Boolean)
    /** The channel before this one. */
    fun lastChannel()
    /** Back from the picture: to the lists, with or without it beside them. */
    fun back(over: Boolean)
    /** What there is to know about the stream while it is in the small box. */
    fun says(text: String)
    /** The list over the picture. */
    fun channels()
    fun choose(name: String, all: List<Entry>)
    /** What the core has for the buttons below the picture: which one, and its name with how it is now. */
    fun buttons(play: Play, then: (Map<String, String>) -> Unit)
    fun pressButton(play: Play, button: String, name: String)
    /** Something is being chosen over the picture. */
    val asking: Boolean
    /** Remembers a language for the sound or the subtitles. */
    fun prefer(subtitles: Boolean, language: String)
    fun onNow(play: Play, then: (About) -> Unit)
    /** Whether something can be skipped now. */
    fun heard(position: Long, busy: Boolean, levels: Levels, chapters: Array<String>, then: (Skip?) -> Unit)
    /** Another address for a programme of the past, for this place in it, and where that begins. */
    fun replayAt(play: Play, at: Long, to: Long, then: (String, Long) -> Unit)
    /** The address of a channel now, which is another one while it is being recorded. */
    fun source(play: Play, link: String, then: (String) -> Unit)
    /** Whether channels can be paused: 0 no, 1 from the pause on, 2 they are always kept. */
    fun pauses(then: (Int) -> Unit)
    /** Why a channel can't be paused, or nothing. */
    fun canHold(play: Play, then: (String) -> Unit)
    /** Keeps it from now on, when the connection is free. */
    fun hold(play: Play, link: String, then: (String) -> Unit)
    /** The address of the live moment, after a pause. */
    fun toLive(play: Play, link: String, then: (String) -> Unit)
    /** How long a recording is by now if there is more of it than was played, or else 0. */
    fun grown(play: Play, position: Long, then: (Long) -> Unit)
    /** Copies of a channel that need less: key and quality. */
    fun lighter(play: Play, then: (List<Pair<String, String>>) -> Unit)
    fun channel(key: String)
    /** Whether a programme of the past has played, or the provider sent nothing. */
    fun replayed(play: Play, played: Boolean)
    /** Hands it to another app on this device. */
    fun outside(play: Play, link: String, position: Long)
    /** The picture has so many frames a second. `then` is for when the screen changes for that. */
    fun frames(rate: Float, then: () -> Unit)
    /** The small box is to have the whole screen. */
    fun front()
    /** The picture goes into a small window over other apps. */
    fun toWindow()
    /** The player is to be closed. `over` tells that it came to its end. */
    fun close(over: Boolean)
}

/** A button below the picture, with how it is set now. `more` tells that there is something to choose from. */
private class Tile(val kind: String, val icon: Icon, val name: String, val state: String = "", val more: Boolean = false, val press: () -> Unit)

/** An entry of a menu: a heading or a line if it does nothing. */
class Entry(val name: String, val icon: Icon? = null, val more: Boolean = false, val on: Boolean = false, val press: (() -> Unit)?)

/**
 * The whole screen as a player. It keeps the place in the watch history, connects again when a
 * stream breaks off, and lets VLC take over what Media3 can't play.
 */
@SuppressLint("ViewConstructor")
class PlayerView(private val activity: MainActivity, private val look: Look, private val around: Around, before: PlayerView?) : FrameLayout(activity) {
    private val main = Handler(Looper.getMainLooper())
    private val dp = resources.displayMetrics.density * size
    private val bar = Bar()
    /** The picture is in a small box beside the lists. */
    var small = false
        set(on) {
            field = on
            // Otherwise the arrows could lead to what can't be seen.
            isFocusable = !on
            // Android forgets this one with the other, and then keys go to the lists after a touch.
            isFocusableInTouchMode = !on
            button = -1
            bar.visibility = if (on) View.GONE else View.VISIBLE
            words.visibility = bar.visibility
            if (on) around.says(saying()) else show()
        }

    /** It is in a small window of the system, which has no room for a bar. */
    var quiet = false
        set(on) {
            field = on
            bar.visibility = if (on || small) View.GONE else View.VISIBLE
        }

    /** The picture moves. */
    val running get() = engine != null && good > 0 && !paused
    val ratio get() = engine?.shape?.takeIf { it > 0 } ?: (16 / 9f)

    var play: Play? = null
        private set
    private var engine: Engine? = null
    /** The screen was asked to follow its frames. */
    private var fitted = false
    private var surface: SurfaceView? = null
    private var vlc = false
    /** VLC took over by itself, and it is not clear yet whether it can play this. */
    private var taken = false
    private var link = ""
    /** Whether channels can be paused, as `Around.pauses` tells. */
    private var pauses = 0
    /** The address leads to what is kept of this channel, so that one can move in it. */
    private var kept = false
    /** It was paused by letting go of the connection, and is kept since then. `begun` once that works. */
    private var holding = false
    private var begun = false
    /** The bar was asked for, so the arrows move in what is kept. */
    private var steering = false
    /** Since when it is paused, or the last key after that. */
    private var still = 0L
    /** Where in a programme of the past, or in what is kept, the address begins. */
    private var base = 0L
    private var volume = 100
    /** How much later the sound and the subtitles come. */
    private var delays = 0L to 0L
    /** Engines whose connection is not closed yet, and what to do when they are. */
    private var ending = listOf<Engine>()
    private var then: (() -> Unit)? = null
    /** The player before this one, until its connection is closed. */
    private var before = before?.takeIf { it.ending.isNotEmpty() }
    private var gone: (() -> Unit)? = null
    private var turn = 0

    private var ahead = 2000
    private var position = 0L
    private var length = 0L
    /** It has really played, at this time. Before that nothing is written down. */
    private var good = 0L
    private var saved = 0L
    private var paused = false
    /** Where a jump goes, and when it was asked for. */
    private var target = -1L
    private var jumped = 0L
    /** While the key is held: the steps so far, and when the last one was. */
    private var steps = 0
    private var stepped = 0L
    private var tries = 0
    private var again = 0L
    private var message = ""
    /** What was done about a channel that keeps stopping, and until when that is told. */
    private var told = ""
    private var telling = 0L
    /** Copies of it that need less, once it is known that nothing else is a help. */
    private var lighter: List<Pair<String, String>>? = null
    private var stuck = 0L
    /** Until when the bar is shown. */
    private var until = 0L
    private var memory = ""
    private var measured = 0L

    private var wish = Wish(null, null)
    private val words = Words(activity)
    /** The buttons below the title, and which one is chosen: -1 while the keys move in the film. */
    private var buttons = listOf<Pair<String, () -> Unit>>()
    private var button = -1
    /** The same on a TV. */
    private var tiles = listOf<Tile>()
    private var offers = mapOf<String, String>()
    private var skip: Skip? = null
    private var listened = 0L
    /** When the next episode starts or the player closes, after the end of this one. */
    private var after = 0L
    /** Episodes that have started by themselves, one after the other. */
    private var alone = 0
    private var now: About? = null
    private var asked = 0L
    private var sleep = 0L
    private var sleepAtEnd = false

    init {
        setBackgroundColor(Color.BLACK)
        isFocusable = true
        isFocusableInTouchMode = true
        defaultFocusHighlightEnabled = false
        addView(words, LayoutParams(MATCH_PARENT, MATCH_PARENT, Gravity.CENTER))
        addView(bar, LayoutParams(MATCH_PARENT, MATCH_PARENT))
        addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob -> if (r - l != or - ol || b - t != ob - ot) post { fit() } }
        setOnClickListener { if (small) around.front() else press() }
        this.before?.gone = {
            this.before = null
            if (ending.isEmpty()) next()
        }
    }

    private fun now() = SystemClock.elapsedRealtime()

    fun open(p: Play, ahead: Int) {
        remember()
        play = p
        // A film may take what it needs. It is a channel that has to start at once.
        this.ahead = if (p.live) ahead else 2000
        wish = Wish(p.audio, p.subtitle)
        button = -1
        offers = mapOf()
        skip = null
        after = 0
        link = p.link
        base = p.from ?: 0
        volume = p.volume
        delays = 0L to 0L
        now = null
        asked = 0
        position = p.start
        length = p.length
        good = 0
        tries = 0
        told = ""
        lighter = null
        Core.flow(0, 0, 0, 0)
        vlc = false
        taken = false
        around.tally(0, p.live)
        paused = false
        holding = false
        steering = false
        if (p.live) around.pauses { pauses = it }
        target = -1
        // Long enough to see that it is not live.
        refresh()
        until = now() + if (p.past) 10_000 else 6000
        begin()
    }

    /** Opens the stream where it was left. A channel always begins at the live moment. */
    private fun begin() {
        // Many providers allow one connection: the earlier one ends first. One that does not end
        // is not waited for long.
        val mine = ++turn
        end()
        message = ""
        again = 0
        stuck = 0
        Core.flow(2, 0, 0, 0)
        fitted = false
        if (play?.live == true) {
            val from = Core.begins(link)
            kept = from >= 0
            base = maxOf(from, 0)
            position = base
        } else kept = false
        then = start@{
            val p = play ?: return@start
            // Each has its own, because the earlier one can still hold on to its view.
            val view = SurfaceView(context)
            addView(view, 0, LayoutParams(MATCH_PARENT, MATCH_PARENT, Gravity.CENTER))
            surface = view
            val from = if (p.live || p.past) 0 else position
            words.show(listOf())
            val e = if (vlc) Vlc(context, view, link, from, ahead, wish, tune(), if (p.recorded) { ms -> Core.byteAt(p.key, ms) } else null) else Media3(context, view, words, link, p.live, from, ahead, wish, tune())
            engine = e
            e.reshaped = { fit() }
            fit()
            if (paused) e.pause(true)
        }
        if (ending.isEmpty() && before == null) next() else main.postDelayed({ if (mine == turn) next() }, 3000)
        main.removeCallbacks(tick)
        main.post(tick)
    }

    /** Opens it again where it is. A programme of the past needs another address for that. */
    private fun reopen(to: Long = position) {
        val p = play ?: return
        if (!p.past && !p.live) return begin()
        // Nothing else may begin it meanwhile.
        again = now() + 20_000
        if (p.live) {
            // One that is behind goes on where it was, also after something went wrong.
            val place = if (kept && (to != position || paused || (keeps(p)?.behind ?: 0) > 0)) Core.keptAt(p.key, position, to) else ""
            target = -1
            if (place.isNotEmpty()) {
                link = fields(place)[0]
                return begin()
            }
            return around.source(p, link) {
                if (play !== p) return@source
                link = it
                begin()
            }
        }
        around.replayAt(p, position, to) { url, from ->
            if (play !== p) return@replayAt
            if (url.isNotEmpty()) {
                link = url
                base = from
            }
            position = base
            target = -1
            begin()
        }
    }

    private fun tune() = Tune(if (play?.live != false) 1f else rate, volume, shape, delays.first, delays.second)

    private fun tuned() {
        engine?.tune(tune())
        fit()
        show()
    }

    /** The volume of this channel was changed. */
    fun loud(percent: Int) {
        volume = percent
        tuned()
    }

    private fun next() {
        val go = then
        then = null
        go?.invoke()
    }

    /** Gives the picture its own shape within the screen. */
    private fun fit() {
        val e = engine ?: return
        if (width == 0) return
        e.size(width, height)
        val s = when (shape) {
            Shape.WIDE -> 16 / 9f
            Shape.OLD -> 4 / 3f
            else -> e.shape
        }
        val view = surface ?: return
        val (w, h) = when {
            // Then the engine does it.
            e.shape <= 0f || shape == Shape.STRETCH -> MATCH_PARENT to MATCH_PARENT
            (s > width / height.toFloat()) != (shape == Shape.FILL) -> width to (width / s).toInt()
            else -> (height * s).toInt() to height
        }
        if (view.layoutParams.width != w || view.layoutParams.height != h) {
            view.layoutParams = LayoutParams(w, h, Gravity.CENTER)
            words.layoutParams = LayoutParams(minOf(w, width), minOf(h, height), Gravity.CENTER)
        }
    }

    /** Ends what plays. Its picture goes when its connection has. */
    private fun end() {
        val e = engine ?: return
        val view = surface
        engine = null
        surface = null
        ending = ending + e
        e.stop {
            ending = ending - e
            removeView(view)
            if (ending.isEmpty()) {
                if (before == null) next()
                gone?.invoke()
                if (play == null) (parent as ViewGroup?)?.removeView(this)
            }
        }
    }

    /** Lets go of the connection, and does this then. `goOn` plays on. */
    fun pause(done: () -> Unit) {
        remember()
        val mine = ++turn
        message = ""
        end()
        then = done
        if (ending.isEmpty() && before == null) next() else main.postDelayed({ if (mine == turn) next() }, 3000)
    }

    fun goOn() {
        tries = 0
        reopen()
    }

    /** Once this one has let go of its connection, after it was closed. */
    fun afterEnd(done: () -> Unit) {
        var left: (() -> Unit)? = done
        val once = { left?.also { left = null }?.invoke(); Unit }
        if (ending.isEmpty()) return once()
        gone = once
        main.postDelayed(once, 3000)
    }

    /** Stops for good. The view stays behind the lists until VLC has let go of it. */
    fun close() {
        remember()
        turn++
        then = null
        if (play?.live == true) Core.letGo()
        play = null
        main.removeCallbacks(tick)
        end()
        if (ending.isEmpty()) (parent as ViewGroup?)?.removeView(this)
    }

    /** Before the app goes to the background, which VLC must not notice while it draws. */
    fun await() = ending.forEach { it.await(1000) }

    /** Writes down the place, if there was anything to watch. */
    private fun remember() {
        val p = play ?: return
        if (good == 0L) return
        saved = now()
        around.record(p, position, length)
    }

    private val tick = object : Runnable {
        override fun run() {
            follow()
            if (small) around.says(saying()) else bar.invalidate()
            if (play != null) main.postDelayed(this, 200)
        }
    }

    private fun follow() {
        val p = play ?: return
        val time = now()
        if (sleep in 1..time) return around.close(false)
        if (after > 0) {
            if (time < after) return
            after = 0
            return if (p.follow && alone < ALONE) { alone++; around.beside(p, true) } else around.close(true)
        }
        if (again in 1..time) return reopen()
        if (p.live && time - asked > 30_000) {
            asked = time
            around.onNow(p) {
                if (play === p) {
                    now = it.takeIf { it.title.isNotEmpty() }
                    // The description is still read from the storage.
                    if (it.waiting) asked = time - 29_500
                    bar.invalidate()
                }
            }
        }
        if (paused && p.live) {
            val k = keeps(p)
            if (holding && begun && k == null) {
                goLive(p)
                return tell("This channel can't be paused. Back to live")
            }
            // No more can be kept.
            if (k != null && k.left <= 0) return pauseLive(p)
        }
        val e = engine ?: return
        if (!fitted && !small && e.first > 0) e.parts?.frames?.takeIf { it > 0 }?.let {
            fitted = true
            around.frames(it) {
                // The screen is black for a moment, and nothing of a film shall be missed.
                if (engine === e && !p.live && !paused) {
                    e.pause(true)
                    main.postDelayed({ if (engine === e) e.pause(paused) }, 2000)
                }
            }
        }
        if (time - measured > 5000) {
            measured = time
            thread(isDaemon = true) {
                val m = Debug.MemoryInfo()
                Debug.getMemoryInfo(m)
                memory = "${m.totalPss / 1024} MB"
            }
        }
        // What Media3 can't play, VLC often can.
        val lost = e is Media3 && (e.lacking || e.blind || e.first == 0L && e.problem.isNotEmpty())
        if ((lost || e is Media3 && e.refuses) && !vlc && again == 0L) {
            vlc = true
            taken = true
            around.tally(1, p.live, if (e.blind) "sound, but no picture" else e.problem.ifEmpty { "no other speed with this sound" })
            return reopen()
        }
        if (taken && vlc && (e.problem.isNotEmpty() || e.ended && good == 0L)) around.tally(4, p.live)
        // Long enough to know what it is, and that it goes on.
        if (taken && vlc && good > 0 && time - good > 6000) {
            taken = false
            around.tally(3, p.live, e.about())
        }
        if (e.problem.isNotEmpty() || e.ended) return broken(p, e)
        if (e.first == 0L) return
        if (e.dead && !paused) return broken(p, e)
        if (good == 0L) {
            good = time
            if (p.past) around.replayed(p, true)
        }
        if (target < 0 && !paused && time - good > 30_000) tries = 0
        if (e.length > 0 && !p.live && !p.past && !(p.recorded && length > 0)) length = e.length
        // Until a jump has taken effect the engine can still tell the earlier place.
        if (target >= 0 && jumped > 0 && (abs(e.position - target) < 5000 || time - jumped > 20_000)) target = -1
        if (target < 0 && (!p.live || kept) && e.position > 0) position = base + e.position
        stuck = if (e.waiting && !paused) (if (stuck == 0L) time else stuck) else 0
        if (time - saved > 10_000 && !paused) remember()
        if (p.live) help(p, e)
        if (!p.live && time - listened >= 500) {
            listened = time
            val levels = if (p.listen) e.levels() else Levels(LongArray(0), FloatArray(0))
            val marks = e.chapters
            if (p.listen || marks.isNotEmpty()) around.heard(position, target >= 0, levels, marks) {
                if (play === p) {
                    if (it?.name != skip?.name || it?.new != skip?.new) bar.invalidate()
                    skip = it
                }
            }
        }
    }

    // Pausing a channel

    /** What is kept of this channel, at the moment that is watched. */
    private fun keeps(p: Play) = if (p.live && (kept || holding)) Core.kept(p.key, position).ifEmpty { null }?.let(::Kept) else null

    /** The keys move in what is kept, and do not lead to other channels. */
    private fun aside(p: Play) = p.live && (kept || holding) && (paused || steering && until > now() || (keeps(p)?.behind ?: 0) > 0)

    private fun tell(what: String) {
        told = what
        telling = now() + 8000
        show()
    }

    private fun pauseLive(p: Play) {
        still = now()
        show()
        if (holding) {
            // It has not begun yet.
            if (!begun) return
            val place = Core.keptAt(p.key, position, position)
            if (place.isEmpty()) return goLive(p)
            holding = false
            paused = false
            link = fields(place)[0]
            return begin()
        }
        if (engine == null || good == 0L) return
        if (kept) {
            paused = !paused
            engine?.pause(paused)
            return
        }
        around.canHold(p) { why ->
            if (play !== p || holding || kept || engine == null) return@canHold
            if (why.isNotEmpty()) return@canHold tell(why)
            // The provider's connection is given to what keeps it.
            holding = true
            begun = false
            paused = true
            position = 0
            pause {
                around.hold(p, link) { wrong ->
                    if (play !== p || !holding) return@hold
                    begun = true
                    if (wrong.isNotEmpty()) {
                        goLive(p)
                        tell(wrong)
                    }
                }
            }
        }
    }

    /** From what is kept to what the channel shows now. */
    private fun goLive(p: Play) {
        button = -1
        paused = false
        holding = false
        steering = false
        target = -1
        main.removeCallbacks(go)
        again = now() + 20_000
        around.toLive(p, link) {
            if (play !== p) return@toLive
            link = it
            begin()
        }
    }

    /** Helps a channel that keeps stopping. One that is being recorded comes from there, and is left alone. */
    private fun help(p: Play, e: Engine) {
        if (link.startsWith("http://127.")) return
        val more = Core.flow(1, e.position, ahead.toLong(), e.empty)
        if (more == 0L) return
        // It would cover the picture all the time if every stop were told.
        if (more < 0 && lighter != null && now() - telling < 300_000) return
        telling = now() + 20_000
        if (more > 0) {
            ahead = more.toInt()
            told = "The channel kept stopping, so the buffer is now ${more / 1000} s"
            if (!e.ahead(ahead)) reopen()
            return
        }
        val no = "The channel keeps stopping, even with a larger buffer"
        val lead = "$no. Hold OK for a lighter version"
        told = if (lighter.isNullOrEmpty()) no else lead
        if (lighter == null) {
            lighter = listOf()
            around.lighter(p) {
                if (play !== p) return@lighter
                lighter = it
                if (it.isNotEmpty()) told = lead
            }
        }
    }

    /** The stream ended: at the end of a film, or because the connection was lost. */
    private fun broken(p: Play, e: Engine) {
        if (again > 0 || message.isNotEmpty() && tries >= 6) return
        if (p.recorded && e.ended && tries < 3) {
            // It has only come to what was there when it was opened.
            again = now() + 20_000
            return around.grown(p, position) {
                if (play !== p) return@grown
                again = 0
                tries++
                if (it > 0) { length = it; begin() } else over(p, e)
            }
        }
        over(p, e)
    }

    private fun over(p: Play, e: Engine) {
        if (!p.live && e.ended && length > 0 && position >= length / 100 * 95) {
            position = length
            remember()
            skip = null
            if (sleepAtEnd || p.next.isEmpty()) return around.close(true)
            // A night's sleep must not mark a whole season as watched.
            after = now() + if (p.follow && alone < ALONE) 8000 else if (p.follow) 600_000 else 20_000
            return
        }
        tries++
        if (p.live) Core.flow(3, 0, 0, 0)
        // Nothing of it has ever come.
        val refused = p.past && good == 0L
        if (refused && tries == 2) around.replayed(p, false)
        if (refused && tries >= 3) {
            tries = 6
            message = "No catch-up available for this programme. Press ▼ to go to live"
        } else if (tries < 6) {
            message = if (good > 0) "The stream stopped. Reconnecting…" else "No answer from the provider. Trying again…"
            // A recording that has ended leaves the connection to the channel itself.
            again = now() + if (p.live && link.startsWith("http://127.")) 300 else if (p.live && tries == 1 && good > 0) 500 else tries * 2000
        } else {
            message = "This can't be played" + (if (e.problem.isEmpty()) "" else ": it ${e.problem}") + ". Press OK to try again."
        }
    }

    // The remote control

    private var held = false

    /** OK has been down for long. Not every remote control repeats the key, so the time decides. */
    private val longer = Runnable {
        val p = play
        if (p != null && !held && isFocused) {
            held = true
            if (touch || after > 0) around.menu(p) else toButtons()
        }
    }

    override fun onFocusChanged(gain: Boolean, direction: Int, before: android.graphics.Rect?) {
        super.onFocusChanged(gain, direction, before)
        if (!gain) main.removeCallbacks(longer)
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val down = event.action == KeyEvent.ACTION_DOWN
        val p = play ?: return super.dispatchKeyEvent(event)
        if (down) alone = 0
        if (down && paused) still = now()
        // Among the buttons
        if (button >= 0 && after == 0L) when (event.keyCode) {
            KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT -> {
                val (many, to) = (if (touch) buttons.size else tiles.size) to button + if (event.keyCode == KeyEvent.KEYCODE_DPAD_LEFT) -1 else 1
                // Round to "More" with one press, but a held key stops at the end.
                if (down) button = if (to in 0 until many) to else if (event.repeatCount > 0) button else if (to < 0) many - 1 else 0
                show()
                return true
            }
            KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_ESCAPE -> {
                if (!down) button = -1
                show()
                return true
            }
            KeyEvent.KEYCODE_DPAD_DOWN -> return true
        }
        when (event.keyCode) {
            KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> when {
                down -> if (event.repeatCount == 0) {
                    held = false
                    main.removeCallbacks(longer)
                    main.postDelayed(longer, android.view.ViewConfiguration.getLongPressTimeout().toLong())
                } else if (event.isLongPress) longer.run()
                else -> {
                    main.removeCallbacks(longer)
                    // One that was pressed before the player came is not for it.
                    if (!held && !event.isCanceled && event.eventTime - event.downTime < 2000 && isFocused) press()
                }
            }
            KeyEvent.KEYCODE_MENU -> if (!down) if (touch || after > 0) around.menu(p) else toButtons()
            KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_MEDIA_REWIND -> if (down) if (p.live && !moves(p, event.keyCode == KeyEvent.KEYCODE_MEDIA_REWIND)) { if (event.repeatCount == 0) around.channels() } else jump(-1, event.repeatCount)
            KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> if (down) if (p.live && !moves(p, event.keyCode == KeyEvent.KEYCODE_MEDIA_FAST_FORWARD)) { if (event.repeatCount == 0) around.lastChannel() } else jump(1, event.repeatCount)
            KeyEvent.KEYCODE_DPAD_DOWN -> if (down && event.repeatCount == 0) if (p.live && !aside(p)) step(p, true) else toButtons()
            KeyEvent.KEYCODE_LAST_CHANNEL -> if (down && p.live && event.repeatCount == 0) around.lastChannel()
            KeyEvent.KEYCODE_GUIDE -> if (!down && p.live) around.channels()
            // One key too many must not lose what is paused.
            KeyEvent.KEYCODE_DPAD_UP -> if (down && event.repeatCount == 0) if (aside(p)) show() else step(p, false)
            KeyEvent.KEYCODE_CHANNEL_DOWN, KeyEvent.KEYCODE_MEDIA_PREVIOUS -> if (down && event.repeatCount == 0) step(p, false)
            KeyEvent.KEYCODE_CHANNEL_UP, KeyEvent.KEYCODE_MEDIA_NEXT -> if (down && event.repeatCount == 0) step(p, true)
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> if (down && event.repeatCount == 0) playPause(p)
            KeyEvent.KEYCODE_MEDIA_PLAY -> if (down && paused) playPause(p)
            KeyEvent.KEYCODE_MEDIA_PAUSE -> if (down && !paused) playPause(p)
            KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_ESCAPE -> if (!down && !event.isCanceled) around.back(after > 0)
            KeyEvent.KEYCODE_MEDIA_STOP -> if (!down && !event.isCanceled) around.close(after > 0)
            else -> return super.dispatchKeyEvent(event)
        }
        return true
    }

    /** `own` is a key that is only for moving. */
    private fun moves(p: Play, own: Boolean) = aside(p) || own && kept

    private fun playPause(p: Play) = if (p.live && message.isEmpty()) pauseLive(p) else press()

    private fun show() {
        until = now() + if (button >= 0) 10_000 else 5000
        bar.invalidate()
    }

    private fun step(p: Play, forward: Boolean) = when {
        p.live -> around.step(p, forward)
        // The key for the title before or after this one. Up only shows the place.
        forward && p.next.isNotEmpty() -> around.beside(p, true)
        else -> show()
    }

    // What can be chosen

    private fun toButtons() {
        val p = play ?: return
        buttons = actions(p)
        tiles = tiles(p)
        button = 0
        show()
        refresh()
    }

    /** Asks the core for its buttons again. The one that is chosen stays so. */
    fun refresh() {
        val p = play ?: return
        if (!touch) around.buttons(p) { if (play === p) { offers = it; bar.invalidate() } }
    }

    private fun renew(p: Play) {
        val was = tiles.getOrNull(button)?.kind
        tiles = tiles(p)
        button = tiles.indexOfFirst { it.kind == was }.coerceAtLeast(0)
    }

    /** Where the chosen button is, for the menu that it opens. */
    fun chosen() = if (touch || small || button < 0) null else RectF(spot)
    private val spot = RectF()

    /** All that there is a button for, in the order that they always have. */
    private fun all(p: Play): List<Tile> {
        val e = engine
        val episode = p.next.isNotEmpty() || p.earlier
        val core = { kind: String, icon: Icon, name: String, state: String, more: Boolean -> offers[kind]?.let { Tile(kind, icon, name, state, more) { around.pressButton(p, kind, name) } } }
        val star = offers["star"]?.startsWith("★") == true
        val favourite = core("star", if (star) Icon.STAR_FULL else Icon.STAR, "Favourite", if (star) "On" else "Off", false)
        val begin = if (!p.live && good > 0 && length > 0) Tile("begin", Icon.START, "From start") { button = -1; to(0) } else core("begin", Icon.START, "From start", "", false)
        return listOfNotNull(
            if (p.past) Tile("live", Icon.LIVE, "Go to live") { toLive(p) } else if (p.live && (paused || (keeps(p)?.behind ?: 0) > 0)) Tile("live", Icon.LIVE, "Go to live") { goLive(p) } else null,
            lighter?.takeIf { it.isNotEmpty() }?.let { all -> Tile("lighter", Icon.SPEED, "Lighter version", more = true) { around.choose("Lighter version", all.map { (key, name) -> Entry(name) { around.channel(key) } }) } },
            skip?.let { Tile("skip", Icon.NEXT, it.name) { skipIt() } },
            if (p.next.isNotEmpty()) Tile("next", Icon.NEXT, "Next episode") { around.beside(p, true) } else null,
            if (e != null && e.texts.isNotEmpty()) Tile("text", Icon.SUBTITLES, "Subtitles", e.texts.firstOrNull { it.on }?.name ?: "Off", true) { chooseText() } else null,
            if (e != null && e.sounds.size > 1) Tile("sound", Icon.SOUND, "Sound", e.sounds.firstOrNull { it.on }?.name ?: "None", true) { chooseSound() } else null,
            if (p.live) favourite else Tile("speed", Icon.SPEED, "Speed", name(rate), true) { chooseRate() },
            if (p.live) core("record", Icon.RECORDINGS, "Record", "", true) ?: core("recording", Icon.RECORDINGS, "Record", "Recording now", true) else null,
            if (p.live) begin else null,
            Tile("shape", Icon.SHAPE, "Picture", shape.title.substringBefore(','), true) { chooseShape() },
            if (p.earlier) Tile("earlier", Icon.PREVIOUS, "Previous") { around.beside(p, false) } else null,
            if (!p.live && !episode) begin else null,
            if (!p.live && !episode) favourite else null,
            Tile("sleep", Icon.SLEEP, "Sleep timer", if (sleepAtEnd) "When this ends" else if (sleep > 0) "${(sleep - now()) / 60_000 + 1} min" else "Off", true) { chooseSleep() },
            if (episode) begin else null,
            if (episode) favourite else null,
        )
    }

    /** One row: seven and the way to all others. Those that are needed least give way. */
    private fun tiles(p: Play): List<Tile> {
        val all = all(p).toMutableList()
        if (p.next.isNotEmpty() || p.earlier) all.removeAll { it.kind == "begin" || it.kind == "star" }
        for (kind in listOf("sleep", "shape", "star", "begin", "earlier", "speed")) if (all.size > 7) all.removeAll { it.kind == kind }
        return all.take(7) + Tile("more", Icon.OTHERS, "More") { around.menu(p) }
    }

    /** What has a button, but not now: it is the beginning of the menu behind "More". */
    fun rest(): List<Entry> {
        val p = play ?: return listOf()
        val row = tiles(p).map { it.kind }
        return all(p).filter { it.kind !in row }.map { t -> Entry(t.name + if (t.state.isEmpty()) "" else ": ${t.state.lowercase()}", more = t.more, press = t.press) }
    }

    /** What is needed seldom. */
    fun playback(): List<Entry> = entries().filter { it.name.startsWith("Sound and subtitle") || it.name.startsWith("Play it") }

    private fun actions(p: Play): List<Pair<String, () -> Unit>> {
        val e = engine
        return listOfNotNull(
            if (p.past) "Go to live" to { toLive(p) } else null,
            if (p.live && (paused || (keeps(p)?.behind ?: 0) > 0)) "Go to live" to { goLive(p) } else null,
            skip?.let { it.name to { skipIt() } },
            if (p.next.isNotEmpty()) "Next episode" to { around.beside(p, true) } else null,
            if (p.earlier) "Previous episode" to { around.beside(p, false) } else null,
            if (e != null && e.texts.isNotEmpty()) "Subtitles" to { chooseText() } else null,
            if (e != null && e.sounds.size > 1) "Sound" to { chooseSound() } else null,
            if (good > 0 && length > 0) "From the beginning" to { button = -1; to(0) } else null,
            "More" to { around.menu(p) },
        )
    }

    // A finger, for phones and tablets

    /** What can be touched in the bar, as it was drawn last. */
    private val spots = mutableListOf<Pair<RectF, () -> Unit>>()
    /** The line that tells the place, and how to find a moment on it. */
    private val track = RectF()
    private var moment: ((Float) -> Long)? = null

    private enum class Swipe { NONE, PLACE, TRACK, LIGHT, SOUND, CHANNEL }
    private var swipe = Swipe.NONE
    private var swiped = 0f
    private var began = 0f

    /** What a swipe does, in a few words over the picture. */
    private var saysSwipe = ""

    private val finger = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        private var used = false

        override fun onDown(e: MotionEvent): Boolean {
            used = false
            swipe = Swipe.NONE
            swiped = 0f
            return true
        }

        override fun onSingleTapUp(e: MotionEvent): Boolean {
            // At once, and only a tap beside all of them waits for a second one.
            val spot = spots.toList().firstOrNull { it.first.contains(e.x, e.y) } ?: return false
            used = true
            show()
            spot.second()
            return true
        }

        override fun onSingleTapConfirmed(e: MotionEvent): Boolean {
            if (used) return true
            if (message.isNotEmpty() && again == 0L) press() else if (until > now()) { until = 0; bar.invalidate() } else show()
            return true
        }

        override fun onDoubleTap(e: MotionEvent): Boolean {
            val p = play ?: return true
            if (used || after > 0) return true
            if (e.x < width / 3f && moves(p)) jump(-1, 0) else if (e.x > width * 2 / 3f && moves(p)) jump(1, 0) else playPause(p)
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS)
            play?.let { around.menu(it) }
        }

        override fun onScroll(from: MotionEvent?, e: MotionEvent, x: Float, y: Float): Boolean {
            val p = play ?: return true
            from ?: return true
            // From the edge Android has swipes of its own.
            if (after > 0 || from.y < 24 * dp || from.y > height - 12 * dp) return true
            if (swipe == Swipe.NONE) begin(p, from, abs(e.x - from.x) > abs(e.y - from.y))
            if (swipe == Swipe.TRACK) aim(e.x) else swiped += if (swipe == Swipe.LIGHT || swipe == Swipe.SOUND) y / (height * 0.7f) else -x / width
            swipes(p)
            return true
        }
    })

    /** Another moment can be reached: of a film, or of what is kept of a channel. */
    private fun moves(p: Play) = good > 0 && if (p.live) kept else length > 0

    private fun begin(p: Play, e: MotionEvent, sideways: Boolean) {
        val on = until > now() && moment != null && e.y > track.top - 26 * dp && e.y < track.bottom + 22 * dp
        swipe = if (on) Swipe.TRACK else if (sideways) (if (moves(p)) Swipe.PLACE else if (p.live) Swipe.CHANNEL else Swipe.NONE) else if (e.x < width / 2f) Swipe.LIGHT else Swipe.SOUND
        began = when (swipe) {
            Swipe.PLACE -> (if (target >= 0) target else position).toFloat()
            Swipe.LIGHT -> activity.window.attributes.screenBrightness.takeIf { it >= 0 } ?: (runCatching { android.provider.Settings.System.getInt(activity.contentResolver, android.provider.Settings.System.SCREEN_BRIGHTNESS) / 255f }.getOrDefault(0.5f))
            Swipe.SOUND -> sound.getStreamVolume(AudioManager.STREAM_MUSIC) / sound.getStreamMaxVolume(AudioManager.STREAM_MUSIC).toFloat()
            else -> 0f
        }
    }

    private val sound by lazy { activity.getSystemService(android.content.Context.AUDIO_SERVICE) as AudioManager }

    private fun aim(x: Float) {
        target = moment?.invoke(((x - track.left) / track.width()).coerceIn(0f, 1f)) ?: return
        jumped = 0
        show()
    }

    /** While the finger moves. */
    private fun swipes(p: Play) {
        when (swipe) {
            Swipe.PLACE -> {
                // The whole width is three minutes, and the line at the bottom is for longer ways.
                val to = began.toLong() + (swiped * 180_000).toLong()
                val k = keeps(p)
                target = if (k != null) to.coerceIn(k.oldest, maxOf(k.oldest, k.length)) else to.coerceIn(0, maxOf(0, minOf(length - 5000, aired(p)?.most ?: length)))
                jumped = 0
                val by = (target - began.toLong()) / 1000
                saysSwipe = if (k != null) "${if (by >= 0) "+" else "−"}${clock(abs(by) * 1000)}" else "${clock(target)}   ${if (by >= 0) "+" else "−"}${clock(abs(by) * 1000)}"
                show()
            }
            Swipe.LIGHT -> {
                val to = (began + swiped).coerceIn(0.01f, 1f)
                activity.window.attributes = activity.window.attributes.apply { screenBrightness = to }
                saysSwipe = "Brightness ${(to * 100).toInt()} %"
            }
            Swipe.SOUND -> {
                val to = (began + swiped).coerceIn(0f, 1f)
                sound.setStreamVolume(AudioManager.STREAM_MUSIC, Math.round(to * sound.getStreamMaxVolume(AudioManager.STREAM_MUSIC)), 0)
                saysSwipe = "Volume ${(to * 100).toInt()} %"
            }
            Swipe.CHANNEL -> saysSwipe = if (abs(swiped) < 0.15f) "" else if (swiped < 0) "Next channel" else "Previous channel"
            else -> {}
        }
        bar.invalidate()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!touch || small || quiet) return super.onTouchEvent(event)
        alone = 0
        if (paused) still = now()
        finger.onTouchEvent(event)
        if (event.action != MotionEvent.ACTION_UP && event.action != MotionEvent.ACTION_CANCEL) return true
        val p = play
        val was = swipe
        swipe = Swipe.NONE
        saysSwipe = ""
        if (p != null && (was == Swipe.PLACE || was == Swipe.TRACK) && target >= 0) {
            main.removeCallbacks(go)
            // There is nothing to fetch anew where it is live already.
            if (event.action == MotionEvent.ACTION_CANCEL || p.live && (keeps(p)?.run { behind == 0L && length - target < 20_000 } == true)) target = -1 else go.run()
        }
        if (p != null && was == Swipe.CHANNEL && abs(swiped) >= 0.15f && event.action == MotionEvent.ACTION_UP) step(p, swiped < 0)
        // On the line a tap is enough.
        if (was == Swipe.NONE && event.action == MotionEvent.ACTION_UP && until > now() && moment != null && event.y > track.top - 18 * dp && event.y < track.bottom + 14 * dp && event.eventTime - event.downTime < 400) {
            aim(event.x)
            if (target >= 0) { main.removeCallbacks(go); go.run() }
        }
        bar.invalidate()
        return true
    }

    /** The place in a programme of the past that is shown, or looked for. */
    private fun aired(p: Play) = if (!p.past) null else Core.aired(p.key, if (target >= 0) target else position).ifEmpty { null }?.let(::Aired)

    private fun toLive(p: Play) {
        button = -1
        aired(p)?.let { around.channel(it.channel) }
    }

    private fun skipIt() {
        val s = skip ?: return
        val p = play ?: return
        button = -1
        skip = null
        if (s.to >= 0) return to(s.to)
        // Over the credits: this one is watched.
        if (length > 0) position = length
        around.beside(p, true)
    }

    /** To this place at once. */
    private fun to(place: Long) {
        target = place
        jumped = 0
        main.removeCallbacks(go)
        go.run()
        show()
    }

    private fun chooseSound() {
        val e = engine ?: return
        around.choose("Sound", e.sounds.map { t ->
            Entry(t.name, on = t.on) {
                e.sound(t.id)
                wish = Wish(t.language, wish.subtitle)
                around.prefer(false, t.language)
            }
        })
    }

    private fun chooseText() {
        val e = engine ?: return
        val all = e.texts
        fun set(t: Track?) {
            e.text(t?.id)
            if (t == null) words.show(listOf())
            wish = Wish(wish.audio, t?.language ?: "")
            around.prefer(true, t?.language ?: "")
        }
        around.choose("Subtitles", listOf(Entry("Off", on = all.none { it.on }) { set(null) }) + all.map { t -> Entry(t.name, on = t.on) { set(t) } })
    }

    private fun chooseRate() = around.choose("Speed", RATES.map { r -> Entry(name(r), on = r == rate) { rate = r; tuned() } })

    private fun name(r: Float) = if (r == 1f) "Normal" else "${r.toString().removeSuffix(".0")} ×"

    private fun chooseShape() = around.choose("Picture", Shape.entries.map { s -> Entry(s.title, on = s == shape) { shape = s; tuned() } })

    private fun late(ms: Long) = if (ms == 0L) "original" else String.format(Locale.ROOT, "%.1f s %s", abs(ms) / 1000f, if (ms > 0) "later" else "earlier")

    private fun chooseDelays() = around.choose("Sound and subtitle delay", listOf(
        Entry("Sound: ${late(delays.first)}", more = true) { chooseDelay("Sound", delays.first) { delays = it to delays.second } },
        Entry("Subtitles: ${late(delays.second)}", more = true) { chooseDelay("Subtitles", delays.second) { delays = delays.first to it } },
    ))

    private fun chooseDelay(name: String, now: Long, set: (Long) -> Unit) = around.choose(name, (listOf(0L) + LATE.flatMap { listOf(it, -it) }).map { ms ->
        Entry(late(ms).replaceFirstChar { it.uppercase() }, on = ms == now) {
            set(ms)
            // Only VLC can do that.
            if (vlc || delays == 0L to 0L) tuned() else {
                vlc = true
                around.tally(2, play?.live == true)
                tries = 0
                reopen()
            }
        }
    })

    private fun chooseSleep() {
        fun set(ms: Long, end: Boolean) {
            sleep = if (ms > 0) now() + ms else 0
            sleepAtEnd = end
        }
        val live = play?.live ?: true
        around.choose("Sleep timer", listOf(Entry("Off", on = sleep == 0L && !sleepAtEnd) { set(0, false) }) +
            (if (live) listOf() else listOf(Entry("When this ends", on = sleepAtEnd) { set(0, true) })) +
            listOf(15L, 30L, 60L, 90L).map { Entry("After $it minutes") { set(it * 60_000, false) } })
    }

    /** What the menu offers while this plays. */
    fun entries(): List<Entry> {
        val p = play ?: return listOf()
        val e = engine
        return lighter.orEmpty().map { (key, name) -> Entry("Play the lighter version: $name") { around.channel(key) } } + listOfNotNull(
            if (e != null && e.sounds.size > 1) Entry("Sound: ${e.sounds.firstOrNull { it.on }?.name ?: "none"}", more = true) { chooseSound() } else null,
            if (e != null && e.texts.isNotEmpty()) Entry("Subtitles: ${e.texts.firstOrNull { it.on }?.name ?: "off"}", more = true) { chooseText() } else null,
            if (!p.live) Entry("Speed: ${name(rate).lowercase()}", more = true) { chooseRate() } else null,
            Entry("Picture: ${shape.title.substringBefore(',').lowercase()}", more = true) { chooseShape() },
            if (e != null) Entry("Sound and subtitle delay", more = true) { chooseDelays() } else null,
            Entry("Sleep timer: " + if (sleepAtEnd) "when this ends" else if (sleep > 0) "in ${(sleep - now()) / 60_000 + 1} min" else "off", more = true) { chooseSleep() },
            // Each plays some things that the other can't, or misses a sound or subtitles.
            if (e != null) Entry("Play it with ${if (vlc) "Media3" else "VLC"} instead") { tries = 0; vlc = !vlc; taken = false; if (vlc) around.tally(2, p.live); if (!vlc) delays = 0L to 0L; reopen() } else null,
            // One that has a base is a part of a programme, and its place would mean nothing.
            Entry("Play it in another app") { remember(); around.outside(p, link, if (p.live || p.past) 0 else position) },
            if (p.live) Entry("Back to the last channel") { around.lastChannel() } else null,
        )
    }

    private fun press() {
        val p = play ?: return
        if (after > 0) {
            after = 0
            return around.beside(p, true)
        }
        if (button >= 0) {
            if (touch) buttons.getOrNull(button)?.second?.invoke() else tiles.getOrNull(button)?.press?.invoke()
            return
        }
        if (skip?.new == true) return skipIt()
        val shown = until > now()
        show()
        if (message.isNotEmpty() && again == 0L) {
            tries = 0
            return reopen()
        }
        if (p.live) {
            if (pauses == 0) { if (shown) until = 0 } else if (paused || shown && steering) pauseLive(p) else steering = true
            return
        }
        if (engine == null || good == 0L) return
        paused = !paused
        still = now()
        engine?.pause(paused)
        remember()
    }

    /** Ten seconds back or forward, and more when the key is held. The stream only jumps when the
     *  place is found, because each jump costs the provider a new connection. */
    private fun jump(way: Int, repeat: Int) {
        val p = play ?: return
        if (after > 0) return
        show()
        val k = keeps(p)
        if (good == 0L || (if (p.live) !kept || k == null else length <= 0)) return
        // Already there.
        if (k != null && way > 0 && target < 0 && k.behind == 0L) return
        // A held key repeats some 20 times a second, which is too fast to follow.
        if (repeat == 0) steps = 0 else if (now() - stepped < 200) return
        stepped = now()
        val by = if (steps++ < 5) 10_000 else if (steps < 20) 30_000 else 60_000
        val from = if (target >= 0) target else position
        // A programme of the past may still be on, and then ends at the live moment for now.
        target = if (k != null) (from + way * by).coerceIn(k.oldest, maxOf(k.oldest, k.length)) else (from + way * by).coerceIn(0, maxOf(0, minOf(length - 5000, aired(p)?.most ?: length)))
        jumped = 0
        main.removeCallbacks(go)
        main.postDelayed(go, 500)
    }

    private val go = Runnable {
        if (target >= 0 && (play?.past == true || play?.live == true)) {
            reopen(target)
        } else if (target >= 0) {
            position = target
            jumped = now()
            engine?.seek(target)
        }
    }

    // What is over the picture

    /** What keeps the picture from coming. */
    private fun saying(): String {
        val time = now()
        return when {
            message.isNotEmpty() -> message
            told.isNotEmpty() && time < telling -> told
            paused && play?.live == true -> play?.let(::keeps)?.paused ?: "Paused"
            (engine?.first ?: 0) == 0L -> {
                val s = (engine?.waited ?: 0) / 1000
                val slow = if (s >= 15) "No answer from the provider yet" else "Connecting…"
                if (s > 0) "$slow $s s" else slow
            }
            stuck > 0 && time - stuck > 1500 -> "Waiting for the provider… ${(time - stuck) / 1000} s"
            else -> ""
        }
    }

    private inner class Bar : View(activity) {
        private val box = RectF()

        override fun onDraw(c: Canvas) {
            spots.clear()
            moment = null
            paint(c)
            if (touch) controls(c)
            // A picture that stands still for long can stay in some screens.
            if (paused && now() - still > 180_000) c.drawColor(0xB8000000.toInt())
        }

        private fun spot(x: Float, y: Float, r: Float, what: () -> Unit) = spots.add(RectF(x - r, y - r, x + r, y + r) to what)

        private fun round(c: Canvas, icon: Icon, x: Float, y: Float, r: Float, what: () -> Unit) {
            box.set(x - r, y - r, x + r, y + r)
            look.fill(c, box, 0x99000000.toInt(), r / dp)
            look.icon(c, icon, x, y, r / dp * 1.05f, WHITE)
            spot(x, y, r + 6 * dp, what)
        }

        private fun round(c: Canvas, words: String, x: Float, y: Float, r: Float, what: () -> Unit) {
            box.set(x - r, y - r, x + r, y + r)
            look.fill(c, box, 0x99000000.toInt(), r / dp)
            look.textMiddle(c, x, y, words, 15f, WHITE, true)
            spot(x, y, r + 6 * dp, what)
        }

        /** What a finger needs over the picture. */
        private fun controls(c: Canvas) {
            val p = play ?: return
            if (saysSwipe.isNotEmpty()) {
                val wide = look.width(saysSwipe, 21f, true) + 44 * dp
                box.set((width - wide) / 2, 28 * dp, (width + wide) / 2, 74 * dp)
                look.fill(c, box, 0xCC121214.toInt(), 23f)
                look.textMiddle(c, box.centerX(), box.centerY(), saysSwipe, 21f, WHITE, true)
            }
            val shown = until > now() || paused || message.isNotEmpty() || after > 0
            if (!shown || swipe != Swipe.NONE) return
            // Above the bar, however much that has to tell.
            val (x, y) = width / 2f to minOf(height * 0.45f, (height - words.covered) * 0.62f)
            round(c, Icon.BACK, 40 * dp, 40 * dp, 24 * dp) { around.back(after > 0) }
            if (after > 0) return
            round(c, Icon.MORE, width - 40 * dp, 40 * dp, 24 * dp) { around.menu(p) }
            round(c, Icon.WINDOW, width - 100 * dp, 40 * dp, 24 * dp) { around.toWindow() }
            if (good == 0L && !holding) return
            round(c, if (paused) Icon.PLAY else Icon.PAUSE, x, y, 34 * dp) { playPause(p) }
            if (moves(p)) {
                round(c, "−10", x - 100 * dp, y, 27 * dp) { jump(-1, 0) }
                round(c, "+10", x + 100 * dp, y, 27 * dp) { jump(1, 0) }
            }
            if (p.live || p.earlier) round(c, Icon.PREVIOUS, x - 180 * dp, y, 24 * dp) { if (p.live) around.step(p, false) else around.beside(p, false) }
            if (p.live || p.next.isNotEmpty()) round(c, Icon.NEXT, x + 180 * dp, y, 24 * dp) { if (p.live) around.step(p, true) else around.beside(p, true) }
        }

        private fun paint(c: Canvas) {
            val p = play ?: return
            val e = engine
            val time = now()
            val first = e?.first ?: 0
            val say = saying()
            // It stays while something is being chosen from it.
            if (button >= 0 && around.asking) until = time + 10_000
            if (until <= time) button = -1
            val shown = say.isNotEmpty() || paused || target >= 0 || time <= until
            val dozing = if (sleep > 0 && sleep - time < 60_000) "The sleep timer stops this in ${(sleep - time) / 1000 + 1} s" else ""
            val k = keeps(p)
            val timed = k != null && (aside(p) || touch && kept)
            // The guide tells what is on now, and that is not what is shown.
            val on = now.takeIf { !timed }
            // A finger finds the buttons without going to them.
            val choosing = button >= 0 || touch
            if (button >= 0 && !touch) renew(p)
            if (touch) buttons = actions(p).filter { it.first != "More" && it.first != "Next episode" && it.first != "Previous episode" && it.first != skip?.name }
            val aired = aired(p)
            // What a channel shows is told here, too, so that nobody has to look for it.
            val told = if (p.live && on != null && on.text.isNotEmpty()) look.high(width - 80 * dp, on.text, 15f, if (touch) 2 else 3) + 14 * dp else 0f
            val high = (if (touch && buttons.isEmpty() && say.isEmpty()) (if (p.live && on != null) 82 else 78) else if (choosing) (if (touch) 158 else 198) else if (p.live && on != null) 142 else 112) * dp + told
            words.covered = if (shown && after == 0L) high else 0f
            if (after > 0) return end(c, p, time)
            val offer = skip
            if (offer?.new == true && button < 0) {
                val bottom = height - if (!shown) 40 * dp else if (touch) high + 12 * dp else 130 * dp
                val say = if (touch) offer.name else "${offer.name}: press OK"
                box.set(width - 76 * dp - look.width(say, 17f, true), bottom - 46 * dp, width - 40 * dp, bottom)
                look.fill(c, box, look.accent)
                look.textMiddle(c, box.centerX(), box.centerY(), say, 17f, look.ink, true)
                if (touch) spots.add(RectF(box) to { skipIt() })
            }
            if (!shown) {
                if (dozing.isNotEmpty()) look.textEnd(c, width - 40 * dp, 40 * dp, dozing, 17f, look.glow, true)
                return
            }
            val side = 40 * dp
            box.set(0f, height - high, width.toFloat(), height.toFloat())
            look.fill(c, box, 0xE6121214.toInt(), 0f)
            var y = height - high + 30 * dp
            val end = if (p.live) (if (k != null && timed) "−${clock(maxOf(0, k.length - (if (target >= 0) target else position)))}" else "") else if (length > 0) "${clock(if (target >= 0) target else position)} / ${clock(length)}" else clock(position)
            val taken = look.textEnd(c, width - side, y, end, 18f, WHITE)
            var x = side
            if (paused || say.isEmpty() && !p.live) {
                look.icon(c, if (paused) Icon.PAUSE else Icon.PLAY, x + 9 * dp, y, 22f, look.glow)
                x += 30 * dp
            }
            // Nobody should take it for the live picture.
            if (p.live || aired != null) {
                val late = k != null && k.late.isNotEmpty()
                val word = if (late) k!!.late else if (p.live) "LIVE" else "CATCH-UP"
                val wide = look.width(word, 14f, true) + 16 * dp
                box.set(x, y - 12 * dp, x + wide, y + 12 * dp)
                look.fill(c, box, if (p.live && !late) look.alert else look.accent, 5f)
                look.textMiddle(c, box.centerX(), y, word, 14f, if (p.live && !late) WHITE else look.ink, true)
                x += wide + 12 * dp
            }
            look.text(c, x, y, width - side - x - taken - 20 * dp, if (p.live && on != null) on.title else p.title, 21f, WHITE, true)
            if (p.live && on != null) {
                y += 28 * dp
                look.text(c, side, y, width - 2 * side, on.facts, 15f, 0xFFC8C9CB.toInt())
                look.progress(c, side, y + 20 * dp, width - side, on.part, look.glow, 0xFF4A4A4E.toInt(), 4f)
                if (told > 0) look.lines(c, side, y + 34 * dp, width - 2 * side, on.text, 15f, WHITE, if (touch) 2 else 3)
                y += told
            } else if (k != null && timed) {
                look.progress(c, side, y + 24 * dp, width - side, ((if (target >= 0) target else position) - k.oldest) / maxOf(1, k.length - k.oldest).toFloat(), look.glow, 0xFF4A4A4E.toInt(), 4f)
            } else if (!p.live && length > 0) {
                val at = (if (target >= 0) target else position) / length.toFloat()
                val back = 0xFF4A4A4E.toInt()
                // Lighter as far as there is something to go to.
                if (aired != null && aired.most < length) {
                    look.progress(c, side, y + 24 * dp, width - side, aired.most / length.toFloat(), 0xFF8A8B90.toInt(), back, 4f)
                    look.progress(c, side, y + 24 * dp, width - side, at, look.glow, 0, 4f)
                } else look.progress(c, side, y + 24 * dp, width - side, at, look.glow, back, 4f)
            }
            // Where the place is told a finger can choose another.
            if (touch && (k != null && timed || !p.live && length > 0)) {
                track.set(side, y + 20 * dp, width - side, y + 32 * dp)
                val (first, all) = if (k != null) k.oldest to k.length else 0L to minOf(length - 5000, aired?.most ?: length)
                val whole = if (k != null) k.length - k.oldest else length
                moment = { part -> (first + (part * whole).toLong()).coerceIn(first, maxOf(first, all)) }
                val at = if (target >= 0) target else position
                val r = 7 * dp
                val cx = side + (width - 2 * side) * ((at - first) / maxOf(1, whole).toFloat()).coerceIn(0f, 1f)
                box.set(cx - r, y + 26 * dp - r, cx + r, y + 26 * dp + r)
                look.fill(c, box, look.glow, 7f)
            }
            y += (if (p.live && on != null) 46 else 52) * dp
            if (touch && say.isNotEmpty()) {
                look.text(c, side, y + 12 * dp, width - 2 * side, worded(say), 16f, look.glow)
                return
            }
            if (choosing && !touch) {
                val wide = (width - 2 * side - 7 * 10 * dp) / 8
                // All names as large as the longest one allows.
                fun most(size: Float, all: List<String>, bold: Boolean) = all.maxOf { look.width(it, size, bold) }.let { if (it > wide - 10 * dp) size * (wide - 10 * dp) / it else size }
                val names = most(14f, tiles.map { it.name }, true)
                tiles.forEachIndexed { n, t ->
                    val on = n == button
                    box.set(x(n, side, wide), y - 8 * dp, x(n, side, wide) + wide, y + 70 * dp)
                    look.fill(c, box, if (on) 0xFF3A3B40.toInt() else 0xFF2C2D31.toInt(), 10f)
                    if (on) { look.frame(c, box, look.glow, 2f, 10f); spot.set(box) }
                    val lit = t.kind == "star" && t.state == "On" || t.kind == "recording" || t.kind == "text" && t.state != "Off"
                    look.icon(c, t.icon, box.centerX(), y + 12 * dp, 25f, if (t.kind == "recording") look.alert else if (lit) look.glow else WHITE)
                    look.textMiddle(c, box.centerX(), y + 38 * dp, t.name, names, WHITE, on)
                    if (t.state.isNotEmpty()) look.textMiddle(c, box.centerX(), y + 57 * dp, look.short(t.state, wide - 10 * dp, 12f), 12f, 0xFFC8C9CB.toInt())
                }
                return
            }
            if (choosing) {
                x = side
                buttons.forEachIndexed { n, (name, _) ->
                    val wide = look.width(name, 16f, true) + 32 * dp
                    box.set(x, y - 8 * dp, x + wide, y + 32 * dp)
                    look.fill(c, box, if (n == button) look.accent else 0xFF2C2D31.toInt())
                    look.textMiddle(c, box.centerX(), box.centerY(), name, 16f, if (n == button) look.ink else WHITE, true)
                    if (touch) buttons[n].second.let { what -> spots.add(RectF(box) to what) }
                    x += wide + 10 * dp
                }
                return
            }
            val about = e?.about() ?: ""
            val state = listOf(e?.name ?: "", about, if (first > 0) "first picture after ${first / 100 / 10.0} s" else "", memory).filter { it.isNotEmpty() }.joinToString("  ·  ")
            val tell = say.ifEmpty { dozing }.ifEmpty { aired?.let { "${it.note}.  ◀ ▶ skip,  ▼ more" } ?: if (timed) "◀ ▶ skip,  OK pause,  ▼ more" else if (p.live) (if (steering && pauses > 0) "OK pauses it,  hold OK for more" else "Hold OK for sound, subtitles and picture") else "▼ more" }
            val said = if (tell.isEmpty()) 0f else look.text(c, side, y, width - 2 * side, tell, 16f, look.glow) + 24 * dp
            look.text(c, side + said, y, width - 2 * side - said, state, 13f, look.soft)
        }

        private fun x(n: Int, side: Float, wide: Float) = side + n * (wide + 10 * dp)

        /** After the end of an episode: what comes next. */
        private fun end(c: Canvas, p: Play, time: Long) {
            box.set(width / 2 - 300 * dp, height / 2 - 78 * dp, width / 2 + 300 * dp, height / 2 + 78 * dp)
            look.fill(c, box, look.panel, 12f)
            if (touch) spots.add(RectF(box) to { press() })
            val (x, room) = box.left + 28 * dp to box.width() - 56 * dp
            val head = if (p.follow && alone >= ALONE) "Still watching?" else if (p.follow) "The next episode starts in ${(after - time) / 1000 + 1} s" else "Next episode"
            look.text(c, x, box.top + 34 * dp, room, head, 17f, look.accentLine, true)
            look.text(c, x, box.top + 72 * dp, room, p.next, 21f, look.text, true)
            look.text(c, x, box.top + 116 * dp, room, if (touch) "Tap here to play it now" else "Press OK to play now, Back to go to the lists.", 15f, look.muted)
        }
    }

    private companion object {
        const val WHITE = 0xFFF3F3F4.toInt()
        /** So many episodes start by themselves until somebody touches the remote control. */
        const val ALONE = 3
        val RATES = listOf(0.75f, 1f, 1.1f, 1.25f, 1.5f, 1.75f, 2f)
        val LATE = listOf(100L, 200L, 300L, 400L, 500L, 700L, 1000L, 1500L, 2000L, 3000L, 5000L)
        // These stay from one title to the next, until the app is closed.
        var rate = 1f
        var shape = Shape.OWN
    }
}
