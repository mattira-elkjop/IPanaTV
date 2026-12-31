package io.github.mattira_elkjop.ipanatv

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.util.LruCache
import java.io.File
import java.util.concurrent.LinkedBlockingDeque
import kotlin.concurrent.thread

/** Covers and channel logos: loaded only when they come into view, shrunk, and kept on the device. */
class Images(private val folder: File, private val ready: () -> Unit) {
    private val main = Handler(Looper.getMainLooper())
    private val queue = LinkedBlockingDeque<String>()

    /** Missing covers that a public database may have. Only if the user turned that on. */
    private val finds = LinkedBlockingDeque<String>()
    private val known = object : LruCache<String, Bitmap>(24_000_000) {
        override fun sizeOf(key: String, value: Bitmap) = value.byteCount
    }

    // Both only used on the screen's thread.
    private val asked = HashSet<String>()
    private val missing = HashSet<String>()

    init {
        repeat(4) {
            thread(isDaemon = true, priority = Thread.MIN_PRIORITY) {
                if (it == 0) tidy()
                while (true) {
                    val url = queue.takeFirst()
                    val own = url.substringBefore('\n')
                    val image = if (own.isEmpty()) null else runCatching { load(own) { Core.image(own) } }.getOrNull()
                    if (image == null && '\n' in url) finds.addFirst(url) else done(url, image)
                }
            }
        }
        // One at a time, so that a slow database never holds up the provider's own images.
        thread(isDaemon = true, priority = Thread.MIN_PRIORITY) {
            while (true) {
                val url = finds.takeFirst()
                val what = url.substringAfter('\n')
                done(url, runCatching {
                    load(what) {
                        // Such services limit how often they may be asked.
                        Thread.sleep(600)
                        Core.find(what)
                    }
                }.getOrNull())
            }
        }
    }

    private fun done(url: String, image: Bitmap?) = main.post {
        asked -= url
        if (image != null) known.put(url, image) else missing += url
        ready()
    }

    /** Those that could not be loaded get another chance. */
    fun again() = missing.clear()

    /** What became of looking for a cover elsewhere, if there is none. */
    fun sought(url: String) = if ('\n' !in url || resting) "" else if (url in missing) "No cover found" else if (url in asked) "Looking for a cover…" else ""

    fun get(url: String): Bitmap? {
        if (url.isEmpty()) return null
        known.get(url)?.let { return it }
        if (!resting && url !in missing && asked.add(url)) {
            // Newest first: what is on screen now matters more than what went past.
            queue.addFirst(url)
            if (queue.size > 60) queue.pollLast()?.let { asked -= it }
            if (finds.size > 60) finds.pollLast()?.let { asked -= it }
        }
        return null
    }

    private var resting = false

    /** Nothing is loaded while something plays: it would take part of the connection. */
    fun rest(on: Boolean) {
        resting = on
        while (on) asked -= queue.pollLast() ?: finds.pollLast() ?: return
    }

    /** The image that is kept under this name, or else the one that `get` brings. */
    private fun load(name: String, get: () -> ByteArray?): Bitmap? {
        val file = File(folder, Core.nameOf(name))
        if (file.exists()) {
            // That a database has no cover is remembered for a month, as an empty file.
            if (file.length() == 0L && System.currentTimeMillis() - file.lastModified() in 0..30 * 86_400_000L) return null
            BitmapFactory.decodeFile(file.path)?.let { return it }
            file.delete()
        }
        val bytes = get() ?: return null
        if (bytes.size == 1) file.createNewFile()
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
        if (size.outWidth <= 0 || size.outHeight <= 0) return null
        var n = 1
        while (size.outWidth / (n * 2) >= WIDTH && size.outHeight / (n * 2) >= HEIGHT / 2) n *= 2
        val large = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = n }) ?: return null
        val k = minOf(1f, WIDTH / large.width.toFloat(), HEIGHT / large.height.toFloat())
        val image = if (k == 1f) large else Bitmap.createScaledBitmap(large, maxOf(1, (large.width * k).toInt()), maxOf(1, (large.height * k).toInt()), true)
        // Written beside it first, so that a half one is never read.
        val part = File(folder, "${file.name}.${Thread.currentThread().id}")
        part.outputStream().use { image.compress(if (image.hasAlpha()) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, 88, it) }
        part.renameTo(file)
        return image
    }

    /** Removes the oldest when they have become too many. */
    private fun tidy() {
        folder.mkdirs()
        var total = 0L
        folder.listFiles()?.sortedByDescending { it.lastModified() }?.forEach {
            total += it.length()
            if (total > 80_000_000) it.delete()
        }
    }

    private companion object {
        const val WIDTH = 240
        const val HEIGHT = 360
    }
}
