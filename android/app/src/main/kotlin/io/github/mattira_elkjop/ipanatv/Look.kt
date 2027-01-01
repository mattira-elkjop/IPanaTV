package io.github.mattira_elkjop.ipanatv

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.Typeface
import android.text.StaticLayout
import android.text.TextPaint
import android.text.TextUtils

/** The colours, as the PC app has them, and the small parts that everything on screen is made of. */
class Look(c: IntArray, private val dp: Float) {
    val bg = c[0]
    val panel = c[1]
    val raised = c[2]
    val line = c[3]
    val text = c[4]
    val muted = c[5]
    val accent = c[6]
    val accentLine = c[7]
    val ink = c[8]
    val alert = c[9]
    /** The accent over the picture. */
    val glow = c[10]
    /** Less important texts over the picture. */
    val soft = c[13]

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    private val letters = TextPaint(Paint.ANTI_ALIAS_FLAG)
    private val box = RectF()

    fun fill(c: Canvas, r: RectF, color: Int, round: Float = 8f) {
        fill.color = color
        c.drawRoundRect(r, round * dp, round * dp, fill)
    }

    fun frame(c: Canvas, r: RectF, color: Int, width: Float = 2f, round: Float = 8f) {
        stroke.color = color
        stroke.strokeWidth = width * dp
        box.set(r)
        box.inset(width * dp / 2, width * dp / 2)
        c.drawRoundRect(box, round * dp, round * dp, stroke)
    }

    private fun set(size: Float, color: Int, bold: Boolean) {
        letters.textSize = size * dp
        letters.color = color
        letters.typeface = if (bold) BOLD else Typeface.DEFAULT
    }

    fun width(text: String, size: Float, bold: Boolean = false): Float {
        set(size, 0, bold)
        return letters.measureText(text)
    }

    /** One line of text that ends with "…" where the room does. `y` is half its height. Returns its width. */
    fun text(c: Canvas, x: Float, y: Float, room: Float, text: String, size: Float, color: Int, bold: Boolean = false): Float {
        if (room < 8 * dp || text.isEmpty()) return 0f
        set(size, color, bold)
        val whole = letters.measureText(text)
        val shown = if (whole <= room) text else TextUtils.ellipsize(text, letters, room, TextUtils.TruncateAt.END).toString()
        c.drawText(shown, x, y - (letters.ascent() + letters.descent()) / 2, letters)
        return minOf(whole, room)
    }

    /** The same, ending at `x` and never cut. */
    fun textEnd(c: Canvas, x: Float, y: Float, text: String, size: Float, color: Int, bold: Boolean = false): Float {
        if (text.isEmpty()) return 0f
        set(size, color, bold)
        val width = letters.measureText(text)
        c.drawText(text, x - width, y - (letters.ascent() + letters.descent()) / 2, letters)
        return width
    }

    fun textMiddle(c: Canvas, x: Float, y: Float, text: String, size: Float, color: Int, bold: Boolean = false) {
        set(size, color, bold)
        c.drawText(text, x - letters.measureText(text) / 2, y - (letters.ascent() + letters.descent()) / 2, letters)
    }

    /** The text, or what fits of it with "…". */
    fun short(text: String, room: Float, size: Float): String {
        set(size, 0, false)
        return TextUtils.ellipsize(text, letters, room, TextUtils.TruncateAt.END).toString()
    }

    /** Text in as many lines as fit. `y` is the top. */
    fun lines(c: Canvas, x: Float, y: Float, room: Float, text: String, size: Float, color: Int, most: Int) {
        if (high(room, text, size, most) == 0f) return
        val all = laid ?: return
        all.paint.color = color
        c.save()
        c.translate(x, y)
        all.draw(c)
        c.restore()
    }

    /** How high those lines are. */
    fun high(room: Float, text: String, size: Float, most: Int): Float {
        if (text.isEmpty() || room < 8 * dp) return 0f
        // Set anew only when it has changed: this is drawn often.
        if (laidText != text || laid?.width != room.toInt() || laidSize != size || laidMost != most) {
            val own = TextPaint(Paint.ANTI_ALIAS_FLAG).also { it.textSize = size * dp }
            laid = StaticLayout.Builder.obtain(text, 0, text.length, own, room.toInt()).setMaxLines(most).setEllipsize(TextUtils.TruncateAt.END).setLineSpacing(2 * dp, 1f).build()
            laidText = text
            laidSize = size
            laidMost = most
        }
        return laid?.height?.toFloat() ?: 0f
    }

    private var laid: StaticLayout? = null
    private var laidText = ""
    private var laidSize = 0f
    private var laidMost = 0

    /** How far something is, as a thin line. */
    fun progress(c: Canvas, left: Float, top: Float, right: Float, part: Float, color: Int, back: Int = line, height: Float = 3f) {
        box.set(left, top, right, top + height * dp)
        fill(c, box, back, height / 2)
        box.right = left + (right - left) * part.coerceIn(0f, 1f)
        if (box.width() > 1) fill(c, box, color, height / 2)
    }

    fun dot(c: Canvas, x: Float, y: Float) {
        fill.color = accentLine
        c.drawCircle(x, y, 4 * dp, fill)
    }

    /** What stands at the right end of a category: its number, and its lock if it has one. Returns how wide that is. */
    fun sideEnd(c: Canvas, x: Float, y: Float, s: Side): Float {
        val lock = s.lock ?: return textEnd(c, x, y, s.note, 13.5f, muted)
        icon(c, lock, x - 8 * dp, y, 19f, if (lock == Icon.LOCK) muted else accentLine)
        return 26 * dp + textEnd(c, x - 26 * dp, y, s.note, 13.5f, muted)
    }

    /** Watched to the end. */
    fun tick(c: Canvas, x: Float, y: Float, r: Float) {
        fill.color = GREEN
        c.drawCircle(x, y, r * dp, fill)
        icon(c, Icon.TICK, x, y, r * 2, -1)
    }

    /** A few words on a cover, with this corner at the top left. */
    fun label(c: Canvas, x: Float, y: Float, text: String, new: Boolean) {
        val wide = width(text, 12.5f, true)
        fill(c, RectF(x, y, x + wide + 14 * dp, y + 21 * dp), if (new) alert else 0xCC000000.toInt(), 5f)
        text(c, x + 7 * dp, y + 10.5f * dp, wide + dp, text, 12.5f, if (new) bg else -1, true)
    }

    fun rule(c: Canvas, x1: Float, y1: Float, x2: Float, y2: Float) {
        stroke.color = line
        stroke.strokeWidth = dp
        c.drawLine(x1, y1, x2, y2, stroke)
    }

    fun icon(c: Canvas, icon: Icon, x: Float, y: Float, size: Float, color: Int) {
        val k = size * dp / 24
        c.save()
        c.translate(x - 12 * k, y - 12 * k)
        c.scale(k, k)
        val paint = if (icon.full) fill else stroke
        paint.color = color
        stroke.strokeWidth = 1.75f
        c.drawPath(icon.path, paint)
        c.restore()
    }

    companion object {
        private val BOLD: Typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }
}

private const val GREEN = 0xFF2F9E5B.toInt()

/** How large everything is, from the settings. Views take it when they are made. */
var size = 1f

/** The device is used by touch, as phones and tablets are, and not with a remote control. */
var touch = false

/** The core and the pages speak of a remote control. */
fun worded(s: String) = if (!touch) s else s.replace("Hold OK on", "Press and hold").replace("Holding OK on", "Pressing and holding").replace("holding OK on", "pressing and holding")
    .replace("Hold OK", "Press and hold").replace("Press OK on its name", "Tap its name").replace("Press OK", "Tap").replace("press OK", "tap here").replace("Press Back", "Go back")
    .replace("TV refresh rate", "screen refresh rate")

/** The PC app's own icons, `src/icons.rs`, on a field of 24 by 24: lines, closed and full shapes, and
 *  boxes with the radius of their corners. */
enum class Icon(shape: String) {
    SEARCH("O 11 11 6.5; L 16 16 20.5 20.5"),
    GUIDE("B 3 4.5 10 6 1; B 15.5 4.5 5.5 6 1; B 3 13.5 5.5 6 1; B 11 13.5 10 6 1"),
    LIVE("B 3 5 18 12 2; L 8 21 16 21"),
    MOVIES("B 3 4 18 16 2; L 8 4 8 20; L 16 4 16 20; L 3 9.3 8 9.3; L 3 14.7 8 14.7; L 16 9.3 21 9.3; L 16 14.7 21 14.7"),
    SERIES("B 3 9 18 11 2; L 5.5 6 18.5 6; L 8 3 16 3"),
    STAR("C 12 3.5 14.6 8.9 20.5 9.7 16.2 13.8 17.2 19.7 12 16.9 6.8 19.7 7.8 13.8 3.5 9.7 9.4 8.9"),
    STAR_FULL("F 12 3.5 14.6 8.9 20.5 9.7 16.2 13.8 17.2 19.7 12 16.9 6.8 19.7 7.8 13.8 3.5 9.7 9.4 8.9"),
    CLOCK("O 12 12 8.8; L 12 7 12 12 15.5 14"),
    RECORDINGS("O 12 12 7.5; O 12 12 3.5"),
    SETTINGS("L 4 7 13.5 7; O 16 7 2.5; L 18.5 7 20 7; L 4 17 5.5 17; O 8 17 2.5; L 10.5 17 20 17"),
    PLAY("F 7.5 5.5 18.5 12 7.5 18.5"),
    INFO("O 12 12 8.8; L 12 11 12 16.5; L 12 7.6 12 7.8"),
    PAUSE("L 8.5 5 8.5 19; L 15.5 5 15.5 19"),
    TICK("L 7.5 12.3 10.7 15.6 16.6 8.8"),
    /** What was on can be watched again. */
    AGAIN("L 4 12 4.4 9.5 5.5 7.3 7.3 5.5 9.5 4.4 12 4 14.5 4.4 16.7 5.5 18.5 7.3 19.6 9.5 20 12 19.6 14.5 18.5 16.7 16.7 18.5 14.5 19.6 12 20 9.5 19.6 7.3 18.5 5.5 16.7; L 1.5 9.5 4 12.5 6.8 9.8; L 12 7.5 12 12 15 14"),
    RIGHT("L 10 7 15 12 10 17"),
    BACK("L 15 5 8 12 15 19"),
    MORE("O 12 5 0.8; O 12 12 0.8; O 12 19 0.8"),
    PREVIOUS("L 18 6 9 12 18 18 18 6; L 6 6 6 18"),
    NEXT("L 6 6 15 12 6 18 6 6; L 18 6 18 18"),
    LOCK("B 5 11 14 9.5 2; L 8 11 8 8 8.5 6 10 4.5 12 4 14 4.5 15.5 6 16 8 16 11"),
    /** The shackle stands beside the lock: that can be told apart also when it is small. */
    LOCK_OPEN("B 2 11 14 9.5 2; L 13 11 13 8 13.5 6 15 4.5 17 4 19 4.5 20.5 6 21 8 21 10"),
    SUBTITLES("B 3 5 18 14 2.5; L 7 12 11 12; L 14 12 17 12; L 7 15.5 9 15.5; L 12 15.5 17 15.5"),
    SOUND("C 3.5 9.5 7 9.5 11.5 5.5 11.5 18.5 7 14.5 3.5 14.5; L 15 9 16.2 10.4 16.5 12 16.2 13.6 15 15; L 18 6.5 20 9.2 20.5 12 20 14.8 18 17.5"),
    SPEED("L 5.6 18 4 15.5 3.5 13 4.2 9.8 6 7 8.8 5.1 12 4.5 15.2 5.1 18 7 19.8 9.8 20.5 13 20 15.5 18.4 18; L 12 13 15.8 9.2"),
    SHAPE("B 3 5 18 14 2.5; L 7 11 7 9 9 9; L 17 13 17 15 15 15"),
    SLEEP("C 20 14.2 17.4 15 14.6 14.8 12 13.4 10.2 11.2 9.4 8.4 9.7 5.6 10.8 3.5 7.5 5 5 8 4.2 12 5.2 16 8 19 12 20.2 16 19.2 19 16.8"),
    OTHERS("F 4.5 10.5 7.5 10.5 7.5 13.5 4.5 13.5; F 10.5 10.5 13.5 10.5 13.5 13.5 10.5 13.5; F 16.5 10.5 19.5 10.5 19.5 13.5 16.5 13.5"),
    START("L 5 5 5 9.5 9.5 9.5; L 5 9.5 7 6.8 10 5.2 13.5 5 16.8 6.5 19 9.4 19.5 13 18.2 16.3 15.5 18.6 12 19.3 8.5 18.3 6 15.8"),
    /** The picture in a small window over other apps. */
    WINDOW("B 3 5 18 14 2; B 12 11.5 6.5 5 1");

    val full = shape.startsWith("F")
    val path = Path().apply {
        for (part in shape.split("; ")) {
            val n = part.drop(2).split(' ').map { it.toFloat() }
            when (part[0]) {
                'B' -> addRoundRect(n[0], n[1], n[0] + n[2], n[1] + n[3], n[4], n[4], Path.Direction.CW)
                'O' -> addCircle(n[0], n[1], n[2], Path.Direction.CW)
                else -> {
                    moveTo(n[0], n[1])
                    for (i in 2 until n.size step 2) lineTo(n[i], n[i + 1])
                    if (part[0] != 'L') close()
                }
            }
        }
    }
}
