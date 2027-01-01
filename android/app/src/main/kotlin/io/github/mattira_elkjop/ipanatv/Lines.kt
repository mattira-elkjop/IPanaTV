package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.RectF
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * A list or a field of covers that draws only what is on screen, however long it is. One entry is
 * always chosen, and the remote control moves it. Everything on screen but the player is one of these.
 */
@SuppressLint("ViewConstructor")
class Lines(context: Context, private val height: Float, private val gap: Float = 0f, private val draw: (Canvas, RectF, Int, Boolean) -> Unit) : View(context) {
    private val dp = resources.displayMetrics.density * size
    var count = 0
        private set
    var columns = 1
        private set
    var at = 0
        private set
    /** Entries that are passed over. */
    var skip: (Int) -> Boolean = { false }
    var press: (Int) -> Unit = {}
    var hold: (Int) -> Unit = {}
    /** A finger has touched an entry, so far from its right side. Whether that was all, so that it is not pressed. */
    var tapped: (Int, Float) -> Boolean = { _, _ -> false }
    var moved: (Int) -> Unit = {}
    /** Called at an edge, with -1 to the left and 1 to the right. */
    var edge: (Int) -> Unit = {}
    /** Called when it goes up from the first line. True if something is there. Otherwise it goes on at the other end. */
    var above: () -> Boolean = { false }
    /** The same down from the last line. */
    var below: () -> Boolean = { false }
    /** While this is set, up and down go to it, and every other key ends it. */
    var carry: ((Int) -> Unit)? = null
    /** What a screen reader says about an entry. */
    var say: (Int) -> String = { "" }

    private var top = 0f
    private var cell = 0f
    private val box = RectF()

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

    /** Fills it anew. `cell` is the height of an entry if it differs from the usual one. */
    fun fill(count: Int, at: Int, columns: Int = 1, cell: Float = height) {
        val same = this.columns == columns && this.cell == cell
        // What a finger has moved to stays in sight when only the texts are new.
        val stays = dragged && same && count == this.count && at == this.at
        if (!stays) loosen()
        this.count = count
        this.columns = columns
        this.cell = cell
        this.at = free(at.coerceIn(0, maxOf(count - 1, 0)), 1)
        if (!stays && (!same || abs(goal() - top) > getHeight())) top = goal()
        tell()
        invalidate()
    }

    /** The chosen entry comes into sight again, wherever a finger has moved to. */
    fun loosen() {
        dragged = false
        rolls.forceFinished(true)
    }

    /** Chooses an entry. `lead` brings it to the top of the list. */
    fun choose(n: Int, lead: Boolean = false) {
        if (n !in 0 until count || n == at && !lead) return
        loosen()
        at = free(n, 1)
        if (lead) top = (at / columns - 1) * step
        if (abs(goal() - top) > 2 * getHeight()) top = goal()
        tell()
        invalidate()
    }

    /** The entry itself, or the nearest one that can be chosen, first in this direction. */
    private fun free(n: Int, step: Int): Int {
        var i = n
        while (i in 0 until count && skip(i)) i += step
        if (i in 0 until count) return i
        i = n
        while (i in 0 until count && skip(i)) i -= step
        return i.coerceIn(0, maxOf(count - 1, 0))
    }

    private fun tell() {
        contentDescription = if (at < count) say(at) else ""
    }

    private val step get() = (cell + gap) * dp

    /** Where the list should be: the chosen entry in sight, with something before and after it. */
    private fun goal(): Float {
        val line = at / columns
        val near = if (getHeight() > 3.5 * step) 1 else 0
        val end = maxOf(0f, ((count + columns - 1) / columns) * step - gap * dp - getHeight())
        val low = (line + 1 + near) * step - gap * dp - getHeight()
        val high = (line - near) * step
        return top.coerceIn(minOf(low, high), high).coerceIn(0f, end)
    }

    /** The entries that are whole on screen. */
    fun shown(): IntRange {
        if (cell == 0f) return IntRange.EMPTY
        val first = ((top / step) + 0.2f).roundToInt() * columns
        val last = (((top + getHeight()) / step) - 0.2f).toInt() * columns + columns - 1
        return first..minOf(last, count - 1)
    }

    /** It has another width than when it was filled. */
    var resized = {}

    override fun onSizeChanged(w: Int, h: Int, oldW: Int, oldH: Int) {
        if (w != oldW) post { resized() }
        // What is told above the list takes room from its top. The entries stay where they were.
        if (touched && oldH > 0 && w == oldW) top = (top + oldH - h).coerceIn(0f, bottom())
        if (cell > 0) top = goal()
    }

    override fun onDraw(c: Canvas) {
        if (count == 0) return
        if (rolls.computeScrollOffset()) {
            top = rolls.currY.toFloat().coerceIn(0f, bottom())
            postInvalidateOnAnimation()
        }
        val goal = if (dragged) top else goal()
        val still = abs(goal - top) < 1
        top = if (still) goal else top + (goal - top) * 0.35f
        val wide = (width - gap * dp * (columns - 1)) / columns
        val first = (top / step).toInt() * columns
        for (n in first until count) {
            val y = (n / columns) * step - top
            if (y > getHeight()) break
            val x = (n % columns) * (wide + gap * dp)
            box.set(x, y, x + wide, y + cell * dp)
            draw(c, box, n, n == at)
        }
        if (!still) postInvalidateOnAnimation()
    }

    override fun onFocusChanged(gain: Boolean, direction: Int, before: android.graphics.Rect?) {
        super.onFocusChanged(gain, direction, before)
        invalidate()
    }

    private fun go(by: Int) {
        val to = (at + by).coerceIn(0, maxOf(count - 1, 0))
        // From the last full line down to the end of a shorter one, but not sideways at the end.
        if (abs(by) == columns && columns > 1 && to / columns == at / columns) return
        val free = free(to, if (by < 0) -1 else 1)
        if (free == at) return
        at = free
        tell()
        invalidate()
        moved(at)
    }

    /** Goes to the last line, or to the first one, in the same column. */
    fun end(last: Boolean) {
        if (count == 0) return
        loosen()
        val to = free(if (last) minOf((count - 1) / columns * columns + at % columns, count - 1) else at % columns, if (last) -1 else 1)
        if (to == at) return
        at = to
        // Not past everything between.
        top = goal()
        tell()
        invalidate()
        moved(at)
    }

    /** Up or down. A key that is still held stops at the end, and pressed anew it goes on at the other one. */
    private fun line(way: Int, fast: Int, held: Boolean) {
        val before = at
        if (way > 0 || at >= columns) go(way * columns * fast)
        if (at == before && !held && !(if (way < 0) above() else below())) end(way < 0)
    }

    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        loosen()
        carry?.let {
            when (code) {
                KeyEvent.KEYCODE_DPAD_UP -> it(-1)
                KeyEvent.KEYCODE_DPAD_DOWN -> it(1)
                else -> if (event.repeatCount == 0) it(0)
            }
            return true
        }
        // The longer a key is held in a long list, the faster it goes.
        val fast = if (count < 200 * columns) 1 else when (event.repeatCount) {
            in 0..15 -> 1
            in 16..40 -> 3
            in 41..80 -> 10
            else -> 40
        }
        when (code) {
            KeyEvent.KEYCODE_DPAD_UP -> line(-1, fast, event.repeatCount > 0)
            KeyEvent.KEYCODE_DPAD_DOWN -> line(1, fast, event.repeatCount > 0)
            KeyEvent.KEYCODE_CHANNEL_UP, KeyEvent.KEYCODE_PAGE_UP -> go(-columns * page())
            KeyEvent.KEYCODE_CHANNEL_DOWN, KeyEvent.KEYCODE_PAGE_DOWN -> go(columns * page())
            KeyEvent.KEYCODE_DPAD_LEFT -> if (at % columns > 0) go(-1) else if (event.repeatCount == 0) edge(-1)
            KeyEvent.KEYCODE_DPAD_RIGHT -> if (at % columns < columns - 1 && at < count - 1) go(1) else if (event.repeatCount == 0) edge(1)
            else -> return super.onKeyDown(code, event)
        }
        return true
    }

    /** The height of so many lines. */
    fun tall(lines: Int) = (lines * (height + gap) * dp).toInt()

    private fun page() = maxOf(1, (getHeight() / step).toInt() - 1)

    // A finger, for phones and tablets.

    /** Its room changes because of a finger. */
    var touched = false
    private var dragged = false
    private val rolls = android.widget.OverScroller(context)
    private fun bottom() = maxOf(0f, ((count + columns - 1) / columns) * step - gap * dp - getHeight())
    private val touch = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        private fun under(e: MotionEvent): Int {
            val n = ((e.y + top) / step).toInt() * columns + (e.x * columns / width).toInt().coerceIn(0, columns - 1)
            return if (n in 0 until count && !skip(n)) n else -1
        }

        /** The finger came down to stop the list, and means none of the entries. */
        private var stops = false

        override fun onDown(e: MotionEvent): Boolean {
            stops = !rolls.isFinished && abs(rolls.finalY - top) > 2 * dp
            rolls.forceFinished(true)
            return true
        }

        override fun onFling(from: MotionEvent?, e: MotionEvent, x: Float, y: Float): Boolean {
            dragged = true
            rolls.fling(0, top.toInt(), 0, -y.toInt(), 0, 0, 0, bottom().toInt())
            postInvalidateOnAnimation()
            return true
        }

        override fun onSingleTapUp(e: MotionEvent): Boolean {
            if (stops) return true
            val n = under(e)
            carry?.let { move ->
                // It goes to where the finger is, and stays when it is touched itself.
                if (n == at) move(0) else if (n >= 0) repeat(abs(n - at)) { move(if (n > at) 1 else -1) }
                return true
            }
            if (n >= 0) { at = n; requestFocus(); invalidate(); if (!tapped(n, width - e.x)) press(n) }
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            if (carry == null && !stops) under(e).let { if (it >= 0) { performHapticFeedback(android.view.HapticFeedbackConstants.LONG_PRESS); at = it; requestFocus(); invalidate(); hold(it) } }
        }

        override fun onScroll(from: MotionEvent?, e: MotionEvent, x: Float, y: Float): Boolean {
            dragged = true
            top = (top + y).coerceIn(0f, bottom())
            invalidate()
            return true
        }
    })

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent) = touch.onTouchEvent(event)
}
