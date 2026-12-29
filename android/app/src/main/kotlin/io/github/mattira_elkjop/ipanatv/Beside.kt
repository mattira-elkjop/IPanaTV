package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.RectF
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.widget.LinearLayout
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * What stands beside the channels while something plays: what the chosen one shows and what that is
 * about, and below it the programmes to come. The remote control can walk through those, too.
 */
@SuppressLint("ViewConstructor")
class Beside(context: Context, private val look: Look, private val ask: (row: Int, start: Long, then: (About, List<Programme>?) -> Unit) -> Unit) : LinearLayout(context) {
    private val dp = resources.displayMetrics.density * size
    private var row = -1
    private var about: About? = null
    private var all = listOf<Programme>()
    /** Counts what was asked, so that a late answer to something else is left out. */
    private var turn = 0

    private val head = object : View(context) {
        override fun onDraw(c: Canvas) = drawHead(c, width.toFloat(), height.toFloat())
    }
    val times = Lines(context, 38f, 1f) { c, r, n, on -> drawTime(c, r, n, on) }

    init {
        orientation = VERTICAL
        setBackgroundColor((look.bg and 0xFFFFFF) or 0xF5000000.toInt())
        val side = (18 * dp).toInt()
        setPadding(side, (14 * dp).toInt(), side, (12 * dp).toInt())
        addView(head, LayoutParams(MATCH_PARENT, (HEAD * dp).toInt()))
        addView(times, LayoutParams(MATCH_PARENT, 0, 1f))
        times.say = { n -> all.getOrNull(n)?.run { "${day(start)} $title" } ?: "" }
        times.moved = { n -> soon(all.getOrNull(n)?.start ?: 0) }
        times.setOnFocusChangeListener { _, on ->
            head.invalidate()
            // Back among the channels it is about the channel again.
            soon(if (on) all.getOrNull(times.at)?.start ?: 0 else 0)
        }
    }

    /** The programme that is chosen here. */
    val chosen get() = all.getOrNull(times.at)

    /** Another channel was chosen. */
    fun show(row: Int) {
        if (row == this.row) return
        this.row = row
        soon(0)
    }

    private var start = 0L
    private val rested = Runnable { tell(start, ++turn, 0) }

    /** Once the remote control rests, because holding a key passes many. */
    private fun soon(start: Long) {
        this.start = start
        turn++
        removeCallbacks(rested)
        postDelayed(rested, 150)
    }

    private fun tell(start: Long, mine: Int, times: Int): Unit = ask(row, start) { a, list ->
        if (mine != turn || !isAttachedToWindow) return@ask
        about = a
        // The programmes of the channel stay while the arrows go through them.
        if (start == 0L && list != null && !this.times.isFocused) {
            all = list
            this.times.fill(list.size, 0)
        }
        head.invalidate()
        if ((a.waiting || start == 0L && list == null) && times < 40) postDelayed({ if (mine == turn) tell(start, mine, times + 1) }, if (times < 5) 80 else 300)
    }

    private fun drawHead(c: Canvas, w: Float, h: Float) {
        val a = about ?: return
        look.text(c, 0f, 14 * dp, w, a.title, 20f, look.text, true)
        look.text(c, 0f, 39 * dp, w, a.facts, 14f, look.muted)
        if (a.part >= 0) look.progress(c, 0f, 53 * dp, w, a.part, look.accentLine)
        look.lines(c, 0f, 64 * dp, w, a.text, 15f, look.text, 7)
        if (all.isEmpty()) return
        look.text(c, 0f, h - 13 * dp, w, "Programmes", 16f, look.accentLine, true)
        if (!times.isFocused) look.textEnd(c, w, h - 13 * dp, "Right goes there", 13f, look.muted)
    }

    private fun drawTime(c: Canvas, r: RectF, n: Int, on: Boolean) {
        val p = all.getOrNull(n) ?: return
        val focus = on && times.isFocused
        if (focus) {
            look.fill(c, r, look.raised, 7f)
            look.frame(c, r, look.accentLine, 2f, 7f)
        }
        val now = System.currentTimeMillis() / 1000
        val y = r.centerY()
        val x = r.left + 10 * dp
        look.text(c, x, y, 76 * dp, if (now in p.start until p.stop) "Now" else day(p.start), 14f, look.muted)
        look.text(c, x + 84 * dp, y, r.right - x - 94 * dp, p.title, 15.5f, look.text, focus)
    }

    /** The time, and the day if it is another one. */
    private fun day(start: Long): String {
        fun text(format: String, time: Long) = SimpleDateFormat(format, Locale.ENGLISH).format(Date(time))
        val at = start * 1000
        return text(if (text("yyyyMMdd", at) == text("yyyyMMdd", System.currentTimeMillis())) "HH:mm" else "EEE HH:mm", at)
    }

    private companion object {
        const val HEAD = 246
    }
}
