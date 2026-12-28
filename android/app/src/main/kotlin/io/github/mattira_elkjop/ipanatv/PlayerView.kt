package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.RectF
import android.os.Debug
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.Gravity
import android.view.KeyEvent
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.widget.FrameLayout
import java.util.Locale
import kotlin.concurrent.thread

/** "1:02:03" */
fun clock(ms: Long): String {
    val s = ms / 1000
    return if (s >= 3600) String.format(Locale.ROOT, "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) else String.format(Locale.ROOT, "%d:%02d", s / 60, s % 60)
}

/** What the player needs from the app around it. */
interface Around {
    /** Writes down where something is being watched. */
    fun record(play: Play, position: Long, length: Long)
    fun step(play: Play, forward: Boolean)
    fun menu(play: Play)
    /** The player is to be closed. `over` tells that it came to its end. */
    fun close(over: Boolean)
}

/**
 * The whole screen as a player. It keeps the place in the watch history, connects again when a
 * stream breaks off, and lets VLC take over what Media3 can't play.
 */
@SuppressLint("ViewConstructor")
class PlayerView(private val activity: MainActivity, private val look: Look, private val around: Around, before: PlayerView?) : FrameLayout(activity) {
    private val main = Handler(Looper.getMainLooper())
    private val dp = resources.displayMetrics.density
    private val bar = Bar()

    var play: Play? = null
        private set
    private var engine: Engine? = null
    private var surface: SurfaceView? = null
    private var vlc = false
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
    private var stuck = 0L
    /** Until when the bar is shown. */
    private var until = 0L
    private var memory = ""
    private var measured = 0L

    init {
        setBackgroundColor(Color.BLACK)
        isFocusable = true
        isFocusableInTouchMode = true
        defaultFocusHighlightEnabled = false
        addView(bar, LayoutParams(MATCH_PARENT, MATCH_PARENT))
        addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob -> if (r - l != or - ol || b - t != ob - ot) post { fit() } }
        setOnClickListener { press() }
        this.before?.gone = {
            this.before = null
            if (ending.isEmpty()) next()
        }
    }

    private fun now() = SystemClock.elapsedRealtime()

    fun open(p: Play, ahead: Int) {
        remember()
        play = p
        this.ahead = ahead
        position = p.start
        length = p.length
        good = 0
        tries = 0
        vlc = false
        paused = false
        target = -1
        until = now() + 6000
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
        then = start@{
            val p = play ?: return@start
            // Each has its own, because the earlier one can still hold on to its view.
            val view = SurfaceView(context)
            addView(view, 0, LayoutParams(MATCH_PARENT, MATCH_PARENT, Gravity.CENTER))
            surface = view
            val from = if (p.live) 0 else position
            val e = if (vlc) Vlc(context, view, p.link, from, ahead) else Media3(context, view, p.link, from, ahead)
            engine = e
            e.reshaped = { fit() }
            fit()
            if (paused) e.pause(true)
        }
        if (ending.isEmpty() && before == null) next() else main.postDelayed({ if (mine == turn) next() }, 3000)
        main.removeCallbacks(tick)
        main.post(tick)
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
        val s = e.shape
        val view = surface ?: return
        val (w, h) = when {
            s <= 0f -> MATCH_PARENT to MATCH_PARENT
            s > width / height.toFloat() -> width to (width / s).toInt()
            else -> (height * s).toInt() to height
        }
        if (view.layoutParams.width != w || view.layoutParams.height != h) view.layoutParams = LayoutParams(w, h, Gravity.CENTER)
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

    /** Stops for good. The view stays behind the lists until VLC has let go of it. */
    fun close() {
        remember()
        turn++
        then = null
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
            bar.invalidate()
            if (play != null) main.postDelayed(this, 200)
        }
    }

    private fun follow() {
        val p = play ?: return
        val time = now()
        if (again in 1..time) return begin()
        val e = engine ?: return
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
        if (lost && !vlc) {
            vlc = true
            return begin()
        }
        if (e.problem.isNotEmpty() || e.ended) return broken(p, e)
        if (e.first == 0L) return
        if (good == 0L) good = time
        if (target < 0 && !paused && time - good > 30_000) tries = 0
        if (e.length > 0 && !p.live) length = e.length
        // Until a jump has taken effect the engine can still tell the earlier place.
        if (target >= 0 && jumped > 0 && (kotlin.math.abs(e.position - target) < 5000 || time - jumped > 20_000)) target = -1
        if (target < 0 && !p.live && e.position > 0) position = e.position
        stuck = if (e.waiting && !paused) (if (stuck == 0L) time else stuck) else 0
        if (time - saved > 10_000 && !paused) remember()
    }

    /** The stream ended: at the end of a film, or because the connection was lost. */
    private fun broken(p: Play, e: Engine) {
        if (again > 0 || message.isNotEmpty() && tries >= 6) return
        if (!p.live && e.ended && length > 0 && position >= length / 100 * 95) {
            position = length
            return around.close(true)
        }
        tries++
        if (tries < 6) {
            message = if (good > 0) "The stream stopped. Connecting again…" else "The provider sends nothing. Trying again…"
            again = now() + tries * 2000
        } else {
            message = "This does not play" + (if (e.problem.isEmpty()) "" else ": it ${e.problem}") + ". Press OK to try again."
        }
    }

    // The remote control

    private var held = false

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val down = event.action == KeyEvent.ACTION_DOWN
        val p = play ?: return super.dispatchKeyEvent(event)
        when (event.keyCode) {
            KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> when {
                down && event.repeatCount == 0 -> held = false
                down && event.isLongPress -> {
                    held = true
                    around.menu(p)
                }
                // One that was pressed before the player came is not for it.
                !down && !held && event.eventTime - event.downTime < 2000 && isFocused -> press()
            }
            KeyEvent.KEYCODE_MENU -> if (!down) around.menu(p)
            KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_MEDIA_REWIND -> if (down) jump(-1, event.repeatCount)
            KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> if (down) jump(1, event.repeatCount)
            KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_CHANNEL_DOWN, KeyEvent.KEYCODE_MEDIA_PREVIOUS -> if (down && event.repeatCount == 0) step(p, false)
            KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_CHANNEL_UP, KeyEvent.KEYCODE_MEDIA_NEXT -> if (down && event.repeatCount == 0) step(p, true)
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> if (down && event.repeatCount == 0) press()
            KeyEvent.KEYCODE_MEDIA_PLAY -> if (down && paused) press()
            KeyEvent.KEYCODE_MEDIA_PAUSE -> if (down && !paused) press()
            KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_ESCAPE, KeyEvent.KEYCODE_MEDIA_STOP -> if (!down && !event.isCanceled) around.close(false)
            else -> return super.dispatchKeyEvent(event)
        }
        return true
    }

    private fun show() {
        until = now() + 5000
        bar.invalidate()
    }

    private fun step(p: Play, forward: Boolean) = if (p.live) around.step(p, forward) else show()

    private fun press() {
        val p = play ?: return
        val shown = until > now()
        show()
        if (message.isNotEmpty() && again == 0L) {
            tries = 0
            return begin()
        }
        if (p.live) {
            if (shown) until = 0
            return
        }
        if (engine == null || good == 0L) return
        paused = !paused
        engine?.pause(paused)
        remember()
    }

    /** Ten seconds back or forward, and more when the key is held. The stream only jumps when the
     *  place is found, because each jump costs the provider a new connection. */
    private fun jump(way: Int, repeat: Int) {
        val p = play ?: return
        show()
        if (p.live || good == 0L || length <= 0) return
        // A held key repeats some 20 times a second, which is too fast to follow.
        if (repeat == 0) steps = 0 else if (now() - stepped < 200) return
        stepped = now()
        val by = if (steps++ < 5) 10_000 else if (steps < 20) 30_000 else 60_000
        val from = if (target >= 0) target else position
        target = (from + way * by).coerceIn(0, maxOf(0, length - 5000))
        jumped = 0
        main.removeCallbacks(go)
        main.postDelayed(go, 500)
    }

    private val go = Runnable {
        if (target >= 0) {
            position = target
            jumped = now()
            engine?.seek(target)
        }
    }

    // What is over the picture

    private inner class Bar : View(activity) {
        private val box = RectF()

        override fun onDraw(c: Canvas) {
            val p = play ?: return
            val e = engine
            val time = now()
            val first = e?.first ?: 0
            val say = when {
                message.isNotEmpty() -> message
                first == 0L -> {
                    val s = (e?.waited ?: 0) / 1000
                    val slow = if (s >= 15) "The provider has not answered yet" else "Connecting…"
                    if (s > 0) "$slow $s s" else slow
                }
                stuck > 0 && time - stuck > 1500 -> "Waiting for the provider… ${(time - stuck) / 1000} s"
                else -> ""
            }
            if (say.isEmpty() && !paused && target < 0 && time > until) return
            val side = 40 * dp
            val high = 112 * dp
            box.set(0f, height - high, width.toFloat(), height.toFloat())
            look.fill(c, box, 0xD9121214.toInt(), 0f)
            val y = height - high
            val end = if (p.live) "" else if (length > 0) "${clock(if (target >= 0) target else position)} / ${clock(length)}" else clock(position)
            val taken = look.textEnd(c, width - side, y + 30 * dp, end, 18f, 0xFFF3F3F4.toInt())
            var x = side
            if (paused || say.isEmpty() && !p.live) {
                look.icon(c, if (paused) Icon.PAUSE else Icon.PLAY, x + 9 * dp, y + 30 * dp, 22f, look.accentLine)
                x += 30 * dp
            }
            look.text(c, x, y + 30 * dp, width - side - x - taken - 20 * dp, p.title, 21f, 0xFFF3F3F4.toInt(), true)
            if (!p.live && length > 0) look.progress(c, side, y + 54 * dp, width - side, (if (target >= 0) target else position) / length.toFloat(), look.accentLine, 0xFF4A4A4E.toInt(), 4f)
            val about = e?.about() ?: ""
            val state = listOf(e?.name ?: "", about, if (first > 0) "first picture after ${first / 100 / 10.0} s" else "", memory).filter { it.isNotEmpty() }.joinToString("  ·  ")
            val said = if (say.isEmpty()) 0f else look.text(c, side, y + 82 * dp, width - 2 * side, say, 16f, look.accentLine) + 24 * dp
            look.text(c, side + said, y + 82 * dp, width - 2 * side - said, state, 13.5f, 0xFFA0A1A3.toInt())
        }
    }
}
