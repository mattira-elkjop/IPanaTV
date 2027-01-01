package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.content.ContentProvider
import android.content.ContentValues
import android.graphics.Bitmap
import android.graphics.BlendMode
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PorterDuff
import android.graphics.Rect
import android.graphics.RectF
import android.net.Uri
import android.os.SystemClock
import android.view.KeyEvent
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import java.io.FileDescriptor
import java.io.PrintWriter

/** Tells the tests what is written on the screen and where, so that they need not read it off a picture.
 *  Only in builds with IPANATV_TOLD, never in a release. `adb shell dumpsys activity provider …/.Told` asks
 *  it, which only the computer at the other end of the cable can do.
 *
 *  Every view draws once more, on a canvas that notes the texts and forgets those that are painted over. */
class Told : ContentProvider() {
    override fun dump(fd: FileDescriptor?, out: PrintWriter, args: Array<out String>?) {
        args?.firstOrNull { it.startsWith("hold=") }?.let { hold(it.drop(5).toLong()) }
        // Android asks on the thread of the views.
        out.println(try { tell() } catch (e: Exception) { "TOLD wrong: $e ${e.stackTrace.take(4)}" })
        out.println("TOLD end")
    }

    /** Holds OK as a remote control does that neither repeats nor marks a key that is held. */
    private fun hold(ms: Long) {
        val root = roots().last { it.isShown }
        val begun = SystemClock.uptimeMillis()
        fun key(action: Int) = root.dispatchKeyEvent(KeyEvent(begun, SystemClock.uptimeMillis(), action, KeyEvent.KEYCODE_DPAD_CENTER, 0))
        key(KeyEvent.ACTION_DOWN)
        root.postDelayed({ key(KeyEvent.ACTION_UP) }, ms)
    }

    private fun tell(): String {
        val out = StringBuilder()
        for (root in roots()) {
            if (!root.isShown || root.width == 0 || root.windowVisibility != View.VISIBLE) continue
            val at = IntArray(2).also(root::getLocationOnScreen)
            val notes = Notes(root.width, root.height)
            root.draw(notes)
            for (t in notes.texts) out.append("TOLD text ${t.at.left.toInt() + at[0]} ${t.at.top.toInt() + at[1]} ${t.at.right.toInt() + at[0]} ${t.at.bottom.toInt() + at[1]} ${t.text}\n")
            surfaces(root, out)
        }
        return out.toString().trimEnd()
    }

    private fun surfaces(view: View, out: StringBuilder) {
        if (view.visibility != View.VISIBLE) return
        if (view is SurfaceView) {
            val at = IntArray(2).also(view::getLocationOnScreen)
            out.append("TOLD video ${at[0]} ${at[1]} ${at[0] + view.width} ${at[1] + view.height}\n")
        }
        if (view is ViewGroup) for (n in 0 until view.childCount) surfaces(view.getChildAt(n), out)
    }

    /** The windows of the app, the lowest first. */
    @SuppressLint("PrivateApi", "DiscouragedPrivateApi")
    private fun roots(): List<View> {
        val windows = Class.forName("android.view.WindowManagerGlobal")
        val all = windows.getDeclaredField("mViews").apply { isAccessible = true }.get(windows.getMethod("getInstance").invoke(null)) as List<*>
        return all.filterIsInstance<View>()
    }

    override fun onCreate() = true
    override fun query(uri: Uri, a: Array<out String>?, b: String?, c: Array<out String>?, d: String?) = null
    override fun getType(uri: Uri) = null
    override fun insert(uri: Uri, values: ContentValues?) = null
    override fun delete(uri: Uri, a: String?, b: Array<out String>?) = 0
    override fun update(uri: Uri, values: ContentValues?, a: String?, b: Array<out String>?) = 0
}

private class Text(val text: String, val at: RectF)

/** Paints nothing. */
private class Notes(width: Int, height: Int) : Canvas(Bitmap.createBitmap(width, height, Bitmap.Config.ALPHA_8)) {
    val texts = ArrayList<Text>()
    private val room = RectF(0f, 0f, width.toFloat(), height.toFloat())

    @Suppress("DEPRECATION")
    private fun placed(r: RectF) = RectF(r).also { Matrix().apply { getMatrix(this) }.mapRect(it) }

    private fun clip() = placed(RectF(Rect().also(::getClipBounds)))

    private fun note(text: String, x: Float, y: Float, paint: Paint) {
        if (text.isBlank() || paint.alpha == 0) return
        val wide = paint.measureText(text)
        val left = when (paint.textAlign) { Paint.Align.CENTER -> x - wide / 2; Paint.Align.RIGHT -> x - wide; else -> x }
        val at = placed(RectF(left, y + paint.ascent(), left + wide, y + paint.descent()))
        // Half of a line has to be seen.
        val seen = RectF(at)
        if (!seen.intersect(clip()) || !seen.intersect(room) || seen.height() < at.height() / 2) return
        texts += Text(text.replace('\n', ' '), seen)
    }

    /** What is below something that can't be seen through is gone. */
    private fun cover(r: RectF, paint: Paint? = null) {
        if (paint != null && (paint.alpha < 255 || paint.style == Paint.Style.STROKE || paint.shader != null)) return
        val over = placed(r)
        if (over.intersect(clip())) texts.removeAll { over.contains(it.at.centerX(), it.at.centerY()) }
    }

    private fun whole() = RectF(Rect().also(::getClipBounds))

    override fun drawText(text: String, x: Float, y: Float, paint: Paint) = note(text, x, y, paint)
    override fun drawText(text: String, start: Int, end: Int, x: Float, y: Float, paint: Paint) = note(text.substring(start, end), x, y, paint)
    override fun drawText(text: CharSequence, start: Int, end: Int, x: Float, y: Float, paint: Paint) = note(text.substring(start, end), x, y, paint)
    override fun drawText(text: CharArray, index: Int, count: Int, x: Float, y: Float, paint: Paint) = note(String(text, index, count), x, y, paint)
    override fun drawTextRun(text: CharSequence, start: Int, end: Int, contextStart: Int, contextEnd: Int, x: Float, y: Float, isRtl: Boolean, paint: Paint) = note(text.substring(start, end), x, y, paint)
    override fun drawTextRun(text: CharArray, index: Int, count: Int, contextIndex: Int, contextCount: Int, x: Float, y: Float, isRtl: Boolean, paint: Paint) = note(String(text, index, count), x, y, paint)

    override fun drawColor(color: Int) { if (color ushr 24 == 255) cover(whole()) }
    override fun drawColor(color: Int, mode: PorterDuff.Mode) { if (color ushr 24 == 255 || mode == PorterDuff.Mode.CLEAR) cover(whole()) }
    override fun drawColor(color: Int, mode: BlendMode) { if (color ushr 24 == 255 || mode == BlendMode.CLEAR) cover(whole()) }
    override fun drawPaint(paint: Paint) = cover(whole(), paint)
    override fun drawRect(rect: RectF, paint: Paint) = cover(rect, paint)
    override fun drawRect(rect: Rect, paint: Paint) = cover(RectF(rect), paint)
    override fun drawRect(left: Float, top: Float, right: Float, bottom: Float, paint: Paint) = cover(RectF(left, top, right, bottom), paint)
    override fun drawRoundRect(rect: RectF, rx: Float, ry: Float, paint: Paint) = cover(rect, paint)
    override fun drawRoundRect(left: Float, top: Float, right: Float, bottom: Float, rx: Float, ry: Float, paint: Paint) = cover(RectF(left, top, right, bottom), paint)

    // A picture of the graphics chip can't be drawn here.
    override fun drawBitmap(bitmap: Bitmap, left: Float, top: Float, paint: Paint?) {}
    override fun drawBitmap(bitmap: Bitmap, src: Rect?, dst: RectF, paint: Paint?) {}
    override fun drawBitmap(bitmap: Bitmap, src: Rect?, dst: Rect, paint: Paint?) {}
    override fun drawBitmap(bitmap: Bitmap, matrix: Matrix, paint: Paint?) {}
    override fun drawPath(path: Path, paint: Paint) {}
}
