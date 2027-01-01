package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.RectF
import android.util.LruCache
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** The TV guide: channels below each other, with their programmes along the time, as on a PC. The
 *  remote control goes from programme to programme. */
@SuppressLint("ViewConstructor")
class Timeline(context: Context, private val look: Look, private val name: (Canvas, RectF, Int, Boolean) -> String) : View(context) {
    private val dp = resources.displayMetrics.density * size
    private val cells = LruCache<Int, List<Programme>>(60)
    private val box = RectF()

    var count = 0
        private set
    var at = 0
        private set
    /** The start of the chosen programme, or 0 for the channel itself where nothing is listed. */
    var start = 0L
        private set
    /** The name of that programme. */
    val title get() = cells.get(at)?.firstOrNull { it.start == start }?.title
    var press: (Int) -> Unit = {}
    var hold: (Int) -> Unit = {}
    var moved: () -> Unit = {}
    var edge: () -> Unit = {}
    /** Called when it goes up from the first channel. True if something is there. Otherwise it goes on at the last one. */
    var above: () -> Boolean = { false }

    /** The time at the left edge, or 0 for now. */
    private var from = 0L
    /** The time that the choice stays at while it goes from channel to channel. */
    private var anchor = 0L
    private var top = 0

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        isClickable = true
        isLongClickable = true
        defaultFocusHighlightEnabled = false
        setOnClickListener { if (at < count) press(at) }
        setOnLongClickListener {
            if (at < count) hold(at)
            true
        }
    }

    /** The room for the names. A phone has less. */
    private val names get() = minOf(NAMES * dp, width * 0.38f)

    private fun time() = System.currentTimeMillis() / 1000
    /** The last half hour of the clock on the wall, not of the world's. */
    private fun half(t: Long): Long {
        val zone = java.util.TimeZone.getDefault().getOffset(t * 1000) / 1000
        return t - Math.floorMod(t + zone, HALF)
    }
    private val left get() = if (from > 0) maxOf(from, half(time())) else half(time())
    private val span get() = ((width - names) / dp / MINUTE * 60).toLong()

    /** Fills it anew, at the same time and programme if `stay`. */
    fun fill(count: Int, at: Int, stay: Boolean) {
        if (!stay) dragged = false
        this.count = count
        this.at = at.coerceIn(0, maxOf(count - 1, 0))
        cells.evictAll()
        if (!stay) {
            from = 0
            anchor = 0
        }
        choose()
        invalidate()
    }

    /** Chooses a channel, at the time that is shown. */
    fun choose(n: Int) {
        if (n in 0 until count) up(n - at)
    }

    /** The guide or the time has changed. */
    fun again() {
        cells.evictAll()
        choose()
        invalidate()
    }

    /** What the channel shows from the left edge on, and somewhat beyond the right one. */
    private fun shows(row: Int): List<Programme>? {
        cells.get(row)?.let { return it }
        val got = Core.programmes(row, left, left + maxOf(span, 3 * HALF) + 6 * HALF)?.map(::Programme)
        if (got == null) postInvalidateDelayed(80) else cells.put(row, got)
        return got
    }

    /** Finds the programme of the chosen channel at the time of the choice. */
    private fun choose() {
        val t = maxOf(anchor, time())
        val all = shows(at) ?: listOf()
        start = (all.firstOrNull { it.start <= t && t < it.stop } ?: all.firstOrNull { it.start > t } ?: all.lastOrNull())?.start ?: 0
        val p = all.firstOrNull { it.start == start }
        contentDescription = p?.title ?: ""
    }

    private fun up(by: Int) {
        val to = (at + by).coerceIn(0, maxOf(count - 1, 0))
        if (to == at) return
        at = to
        choose()
        moved()
        invalidate()
    }

    /** Goes to the last channel, or to the first one. */
    fun end(last: Boolean) = up(if (last) count else -count)

    private fun side(way: Int) {
        val all = shows(at) ?: return
        val to = if (way > 0) all.firstOrNull { it.start > start } else all.lastOrNull { it.start < start && it.stop > time() }
        if (to == null) {
            if (way > 0) return
            // Back towards now, and from there to the places.
            if (left > half(time())) {
                shift(left - 2 * HALF)
                shows(at)?.lastOrNull { it.start < start && it.stop > time() }?.let { start = it.start; anchor = maxOf(it.start, time()) }
                moved()
            } else edge()
            return
        }
        start = to.start
        anchor = maxOf(to.start, time())
        if (to.start >= left + span - HALF) shift(half(to.start) - HALF) else if (to.start < left && left > half(time())) shift(half(maxOf(to.start, time())))
        moved()
        invalidate()
    }

    private fun shift(to: Long) {
        from = to
        cells.evictAll()
        invalidate()
    }

    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        dragged = false
        val fast = if (event.repeatCount > 15) 3 else 1
        when (code) {
            KeyEvent.KEYCODE_DPAD_UP -> if (at > 0) up(-fast) else if (event.repeatCount == 0 && !above()) end(true)
            KeyEvent.KEYCODE_DPAD_DOWN -> if (at < count - 1) up(fast) else if (event.repeatCount == 0) end(false)
            KeyEvent.KEYCODE_CHANNEL_UP, KeyEvent.KEYCODE_PAGE_UP -> up(-page())
            KeyEvent.KEYCODE_CHANNEL_DOWN, KeyEvent.KEYCODE_PAGE_DOWN -> up(page())
            KeyEvent.KEYCODE_DPAD_LEFT -> side(-1)
            KeyEvent.KEYCODE_DPAD_RIGHT -> side(1)
            KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> { anchor = maxOf(anchor, time()) + DAY / 8; shift(half(anchor)); choose(); moved() }
            KeyEvent.KEYCODE_MEDIA_REWIND -> { anchor = maxOf(anchor - DAY / 8, time()); shift(half(anchor)); choose(); moved() }
            else -> return super.onKeyDown(code, event)
        }
        return true
    }

    /** Back to now, if it shows another time. */
    fun toNow(): Boolean {
        if (left == half(time()) && anchor <= time()) return false
        from = 0
        anchor = 0
        cells.evictAll()
        choose()
        moved()
        invalidate()
        return true
    }

    private val step get() = (HEIGHT + 3) * dp
    private fun page() = maxOf(1, ((height - HEAD * dp) / step).toInt() - 1)

    override fun onFocusChanged(gain: Boolean, direction: Int, before: android.graphics.Rect?) {
        super.onFocusChanged(gain, direction, before)
        invalidate()
    }

    private val hours = SimpleDateFormat("HH:mm", Locale.ROOT)
    private val day = SimpleDateFormat("EEE d.M.", Locale.ENGLISH)
    private fun at(t: Long) = hours.format(Date(t * 1000))

    override fun onDraw(c: Canvas) {
        if (count == 0) return
        val (l, time) = left to time()
        val end = l + span
        fun x(t: Long) = names + (t - l) / 60f * MINUTE * dp
        val today = day.format(Date(l * 1000)).let { if (it == day.format(Date(time * 1000))) "Today" else it }
        look.text(c, 10 * dp, HEAD * dp / 2, names - 20 * dp, today, 15f, look.text, true)
        var t = l
        while (t < end) {
            look.text(c, x(t) + 4 * dp, HEAD * dp / 2, 80 * dp, at(t), 14f, look.muted)
            t += HALF
        }
        // Whole rows only, with the chosen one always among them and one more in sight.
        val rows = ((height - HEAD * dp) / step).toInt().coerceAtLeast(1)
        val near = if (rows > 3) 1 else 0
        if (!dragged) top = top.coerceIn(at - rows + 1 + near, maxOf(at - near, 0))
        top = top.coerceIn(0, maxOf(0, count - rows))
        for (row in top until minOf(count, top + rows)) {
            val y = HEAD * dp + (row - top) * step
            val on = row == at
            box.set(0f, y, names - 6 * dp, y + HEIGHT * dp)
            val cut = name(c, box, row, on)
            val all = shows(row) ?: continue
            if (all.none { it.start < end }) {
                box.set(names, y, width.toFloat(), y + HEIGHT * dp)
                look.fill(c, box, look.panel, 6f)
                // The channel of an event tells everything in its name.
                look.text(c, names + 10 * dp, box.centerY(), box.width() - 20 * dp, cut.ifEmpty { "Nothing is listed" }, 14f, if (cut.isEmpty()) look.muted else look.text)
                if (on && isFocused) look.frame(c, box, look.accentLine, 2f, 6f)
                continue
            }
            for (p in all) {
                if (p.start >= end) break
                box.set(maxOf(x(p.start), names), y, minOf(x(p.stop), width.toFloat()) - 3 * dp, y + HEIGHT * dp)
                if (box.width() < 2 * dp) continue
                val live = p.start <= time && time < p.stop
                val chosen = on && p.start == start
                look.fill(c, box, if (chosen || live) look.raised else look.panel, 6f)
                if (live) {
                    // Behind the text, so that it can be read.
                    val here = x(time)
                    if (here > box.left && here < box.right) c.drawRect(here - dp, box.top, here + dp, box.bottom, red)
                }
                if (chosen) look.frame(c, box, if (isFocused) look.accentLine else look.muted, 2f, 6f)
                val room = box.width() - 16 * dp
                look.text(c, box.left + 9 * dp, y + 17 * dp, room, p.title, 15f, look.text, live)
                look.text(c, box.left + 9 * dp, y + 36 * dp, room, "${at(p.start)} – ${at(p.stop)}", 12.5f, look.muted)
            }
        }
    }

    // A finger: up and down through the channels, and sideways through the time.

    private var dragged = false
    private var moreX = 0f
    private var moreY = 0f
    private val finger = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent): Boolean {
            moreX = 0f
            moreY = 0f
            return true
        }

        private fun take(e: MotionEvent): Boolean {
            val row = top + ((e.y - HEAD * dp) / step).toInt()
            if (e.y < HEAD * dp || row !in 0 until count) return false
            at = row
            choose()
            if (e.x > names) {
                val t = left + ((e.x - names) / dp / MINUTE * 60).toLong()
                shows(row)?.firstOrNull { it.start <= t && t < it.stop }?.let { start = it.start; anchor = maxOf(it.start, time()) }
            }
            requestFocus()
            moved()
            invalidate()
            return true
        }

        override fun onSingleTapUp(e: MotionEvent): Boolean {
            if (take(e)) press(at)
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            if (take(e)) { performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS); hold(at) }
        }

        override fun onScroll(from: MotionEvent?, e: MotionEvent, x: Float, y: Float): Boolean {
            dragged = true
            moreX += x
            moreY += y
            val rows = (moreY / step).toInt()
            top += rows
            moreY -= rows * step
            // A quarter of an hour at a time, which is as fine as programmes begin.
            val quarters = (moreX / (15 * MINUTE * dp)).toInt()
            if (quarters != 0) {
                moreX -= quarters * 15 * MINUTE * dp
                shift(maxOf(left + quarters * HALF / 2, half(time())))
            }
            invalidate()
            return true
        }
    })

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent) = finger.onTouchEvent(event)

    private val red = android.graphics.Paint().apply { color = look.alert }

    private companion object {
        const val HALF = 1800L
        const val DAY = 86_400L
        const val NAMES = 250f
        const val HEIGHT = 48f
        const val HEAD = 26f
        /** The width of a minute. */
        const val MINUTE = 4.4f
    }
}
