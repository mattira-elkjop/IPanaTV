package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.RectF
import android.view.KeyEvent
import android.view.View

/** The search that was opened from a list, as the core tells it. */
class Seek(s: List<String>) {
    class Tick(s: String) {
        private val f = s.split('\u001f')
        val name = f[0]
        val on = f[1].isNotEmpty()
        /** It says where, not what. */
        val place = f[2].isNotEmpty()
    }
    val name = s[0]
    val words = s[1]
    /** What stands above the titles. */
    val heading = s[2]
    private val many = s[3].toInt()
    val ticks = s.subList(4, 4 + many).map(::Tick)
    val groups = s.drop(4 + many)
}

/** What looks like a field above a list, and opens the search. */
@SuppressLint("ViewConstructor")
class Pill(context: Context, private val look: Look, private val way: (Int) -> Boolean) : View(context) {
    private val dp = resources.displayMetrics.density * size
    private val r = RectF()
    var text = ""
        set(now) { field = now; contentDescription = now; invalidate() }

    init {
        isFocusable = true
        defaultFocusHighlightEnabled = false
        visibility = GONE
    }

    override fun onDraw(c: Canvas) {
        r.set(0f, 0f, width.toFloat(), height.toFloat())
        look.fill(c, r, if (isFocused) look.raised else look.panel, 9f)
        look.frame(c, r, if (isFocused) look.accentLine else look.line, if (isFocused) 2f else 1f, 9f)
        look.icon(c, Icon.SEARCH, r.left + 20 * dp, r.centerY(), 18f, if (isFocused) look.accentLine else look.muted)
        look.text(c, r.left + 36 * dp, r.centerY(), r.width() - 46 * dp, text, 15.5f, if (isFocused) look.text else look.muted)
    }

    override fun onFocusChanged(gain: Boolean, direction: Int, before: android.graphics.Rect?) {
        super.onFocusChanged(gain, direction, before)
        invalidate()
    }

    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        if (code !in KeyEvent.KEYCODE_DPAD_UP..KeyEvent.KEYCODE_DPAD_RIGHT) return super.onKeyDown(code, event)
        // A key that is still held from the list stops here.
        if (event.repeatCount == 0) way(code)
        return true
    }
}

/** The ticks below the field: what is looked for, and where. Left and right go between them. */
@SuppressLint("ViewConstructor")
class Ticks(context: Context, private val look: Look, private val way: (Int) -> Unit) : View(context) {
    private val dp = resources.displayMetrics.density * size
    private val r = RectF()
    private var all = listOf<Seek.Tick>()
    var at = 0
        private set

    init {
        isFocusable = true
        isClickable = true
        defaultFocusHighlightEnabled = false
        visibility = GONE
    }

    fun fill(ticks: List<Seek.Tick>, from: Int = at) {
        all = ticks
        at = from.coerceIn(0, maxOf(all.size - 1, 0))
        tell()
        invalidate()
    }

    private fun tell() {
        contentDescription = all.getOrNull(at)?.let { "${it.name}, ${if (it.on) "on" else "off"}" } ?: ""
    }

    override fun onDraw(c: Canvas) {
        val y = height / 2f
        val (pad, square, gap) = Triple(9 * dp, 17 * dp, 7 * dp)
        fun wide(t: Seek.Tick) = look.width(t.name, 15f, true) + 2 * pad + square + gap
        val labels = listOf("Look for", "Where")
        val first = all.indexOfFirst { it.place }
        val need = all.sumOf { wide(it).toDouble() }.toFloat() + 6 * dp * all.size
        val label = labels.sumOf { look.width(it, 14f).toDouble() }.toFloat() + 30 * dp
        // Beside the small picture there is less room: first the labels go, and then the names get shorter.
        val roomy = need + label <= width
        val less = if (need <= width) 1f else width / need
        var x = 0f
        all.forEachIndexed { n, t ->
            if (roomy && (n == 0 || n == first)) x += look.text(c, x + (if (n > 0) 10 * dp else 4 * dp), y, 200 * dp, labels[if (n == 0) 0 else 1], 14f, look.muted) + (if (n > 0) 20 else 12) * dp
            val w = wide(t) * less
            r.set(x + dp, dp, x + w - dp, height - dp)
            val on = n == at && isFocused
            if (on) {
                look.fill(c, r, look.raised, 8f)
                look.frame(c, r, look.accentLine, 2f, 8f)
            }
            r.set(x + pad, y - square / 2, x + pad + square, y + square / 2)
            if (t.on) {
                look.fill(c, r, look.accent, 4f)
                look.icon(c, Icon.TICK, r.centerX(), r.centerY(), 17f, look.ink)
            } else look.frame(c, r, look.muted, 1.5f, 4f)
            look.text(c, r.right + gap, y, w - 2 * pad - square - gap + 2 * dp, t.name, 15f, look.text, on)
            x += w + 6 * dp
        }
    }

    override fun onFocusChanged(gain: Boolean, direction: Int, before: android.graphics.Rect?) {
        super.onFocusChanged(gain, direction, before)
        invalidate()
    }

    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        when (code) {
            KeyEvent.KEYCODE_DPAD_LEFT -> if (at > 0) at--
            KeyEvent.KEYCODE_DPAD_RIGHT -> if (at < all.size - 1) at++
            KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN -> { if (event.repeatCount == 0) way(code); return true }
            else -> return super.onKeyDown(code, event)
        }
        tell()
        invalidate()
        return true
    }
}
