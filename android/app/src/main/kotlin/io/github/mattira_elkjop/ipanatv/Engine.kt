package io.github.mattira_elkjop.ipanatv

import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.view.SurfaceView
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import org.videolan.libvlc.LibVLC
import org.videolan.libvlc.Media
import org.videolan.libvlc.MediaPlayer
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Fetched ahead before a channel starts, the same for both. */
private const val AHEAD = 2000

/** The trial compares two of these. All of it is called on the screen's thread, and none of it may
 *  wait for the provider there: Android closes an app that does not answer the remote. */
abstract class Engine(val name: String) {
    private val start = SystemClock.elapsedRealtime()
    val waited get() = SystemClock.elapsedRealtime() - start

    /** Milliseconds until the first picture. */
    @Volatile
    var first = 0L
        protected set
    @Volatile
    var problem = ""
        protected set

    protected fun picture() {
        if (first == 0L) first = waited
    }

    /** Pictures shown and dropped, and what the picture is like. */
    abstract fun state(): String
    abstract fun size(width: Int, height: Int)

    /** Ends it, and says when its connection is closed. The view has to stay until then. */
    abstract fun stop(done: () -> Unit)
    /** Gives an engine that is stopping a moment, when the view is about to go. */
    open fun await(ms: Long) {}
}

/** VLC can wait for the network in nearly every call, so each has a thread of its own. */
class Vlc(context: Context, view: SurfaceView, link: String) : Engine("VLC") {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val thread = HandlerThread("vlc").apply { start() }
    private val own = Handler(thread.looper)
    private val ended = CountDownLatch(1)

    // Only used on the thread, apart from the view's part.
    private var player: MediaPlayer? = null
    @Volatile
    private var stopped = false
    @Volatile
    private var told = ""
    @Volatile
    private var size = 0 to 0

    init {
        own.post {
            if (stopped) return@post
            val vlc = shared(app)
            val p = MediaPlayer(vlc)
            player = p
            p.setEventListener {
                when (it.type) {
                    MediaPlayer.Event.EncounteredError -> problem = "could not be played"
                    MediaPlayer.Event.EndReached -> problem = "ended"
                }
            }
            val media = Media(vlc, Uri.parse(link))
            media.setHWDecoderEnabled(true, false)
            media.addOption(":network-caching=$AHEAD")
            p.media = media
            media.release()
            main.post {
                if (stopped) return@post
                p.vlcVout.setVideoView(view)
                if (size.first > 0) p.vlcVout.setWindowSize(size.first, size.second)
                p.vlcVout.attachViews()
                own.post { if (!stopped) p.play() }
                own.post(look)
            }
        }
    }

    private val look = object : Runnable {
        override fun run() {
            val p = player
            if (stopped || p == null) return
            p.media?.let { m -> m.stats.also { m.release() } }?.let { s ->
                if (s.displayedPictures > 0) picture()
                val v = p.currentVideoTrack
                told = "${s.displayedPictures} pictures, ${s.lostPictures} lost" + if (v != null) (if (v.width > 0) ", ${v.width}×${v.height}" else "") + ", ${v.codec}" else ""
            }
            own.postDelayed(this, if (first == 0L) 50 else 500)
        }
    }

    override fun state() = told

    override fun size(width: Int, height: Int) {
        size = width to height
        player?.vlcVout?.let { if (it.areViewsAttached()) it.setWindowSize(width, height) }
    }

    override fun stop(done: () -> Unit) {
        stopped = true
        own.post {
            val p = player
            p?.setEventListener(null)
            p?.stop()
            ended.countDown()
            main.post {
                if (p?.vlcVout?.areViewsAttached() == true) p.vlcVout.detachViews()
                own.post { p?.release() }
                thread.quitSafely()
                done()
            }
        }
    }

    override fun await(ms: Long) {
        ended.await(ms, TimeUnit.MILLISECONDS)
    }

    companion object {
        private var vlc: LibVLC? = null

        /** Slow to make, the first time most of all, so it is kept. */
        @Synchronized
        private fun shared(app: Context) = vlc ?: LibVLC(app, arrayListOf("--no-video-title-show", "--no-osd", "--stats")).also { vlc = it }
    }
}

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class Media3(context: Context, view: SurfaceView, link: String) : Engine("Media3") {
    private val player = ExoPlayer.Builder(context)
        .setLoadControl(DefaultLoadControl.Builder().setBufferDurationsMs(15_000, 30_000, AHEAD, AHEAD).build())
        .build()

    init {
        player.setVideoSurfaceView(view)
        player.addListener(object : Player.Listener {
            override fun onRenderedFirstFrame() = picture()
            override fun onPlayerError(error: PlaybackException) {
                // The name only: messages can hold the address.
                problem = "could not be played (${error.errorCodeName})"
            }
            override fun onPlaybackStateChanged(state: Int) {
                if (state == Player.STATE_ENDED) problem = "ended"
            }
        })
        player.setMediaItem(MediaItem.fromUri(link))
        player.prepare()
        player.play()
    }

    override fun state(): String {
        val c = player.videoDecoderCounters
        val f = player.videoFormat
        return "${c?.renderedOutputBufferCount ?: 0} pictures, ${c?.droppedBufferCount ?: 0} lost" +
            if (f != null) ", ${f.width}×${f.height} ${f.sampleMimeType?.substringAfter('/')}" else ""
    }

    override fun size(width: Int, height: Int) {}

    override fun stop(done: () -> Unit) {
        player.release()
        done()
    }
}
