package io.github.mattira_elkjop.ipanatv

import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.view.SurfaceView
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.extractor.DefaultExtractorsFactory
import androidx.media3.extractor.ts.DefaultTsPayloadReaderFactory
import org.videolan.libvlc.LibVLC
import org.videolan.libvlc.Media
import org.videolan.libvlc.MediaPlayer
import org.videolan.libvlc.interfaces.IMedia
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Plays one stream. All of it is called on the screen's thread, and none of it may wait for the
 *  provider there: Android closes an app that does not answer the remote. */
abstract class Engine(val name: String) {
    private val start = SystemClock.elapsedRealtime()
    val waited get() = SystemClock.elapsedRealtime() - start

    /** Milliseconds until the first picture, or the first sound if there is no picture. */
    @Volatile
    var first = 0L
        protected set

    /** Why it does not go on. */
    @Volatile
    var problem = ""
        protected set

    /** It came to the end, or the provider closed the stream. */
    @Volatile
    var ended = false
        protected set

    /** It waits for the provider. */
    @Volatile
    var waiting = false
        protected set

    /** Width for height of the picture, or 0 if the engine keeps the shape itself. */
    var shape = 0f
        protected set
    var reshaped: () -> Unit = {}

    protected fun picture() {
        if (first == 0L) first = maxOf(1, waited)
    }

    abstract val position: Long
    /** 0 while it is not known. */
    abstract val length: Long
    abstract fun pause(on: Boolean)
    abstract fun seek(to: Long)

    /** What picture and sound are like, and pictures that came too late. */
    abstract fun about(): String
    abstract fun size(width: Int, height: Int)

    /** Ends it, and says when its connection is closed. The view has to stay until then. */
    abstract fun stop(done: () -> Unit)

    /** Gives an engine that is stopping a moment, when the view is about to go. */
    open fun await(ms: Long) {}

    protected fun sound(channels: Int) = when (channels) {
        1 -> "mono"
        2 -> "stereo"
        6 -> "5.1"
        8 -> "7.1"
        else -> "$channels channels"
    }
}

/** VLC can wait for the network in nearly every call, so each has a thread of its own. */
class Vlc(context: Context, view: SurfaceView, link: String, from: Long, ahead: Int) : Engine("VLC") {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val thread = HandlerThread("vlc").apply { start() }
    private val own = Handler(thread.looper)
    private val done = CountDownLatch(1)

    // Only used on the thread, apart from the view's part.
    private var player: MediaPlayer? = null
    @Volatile
    private var stopped = false
    @Volatile
    private var told = ""
    @Volatile
    private var size = 0 to 0
    @Volatile
    override var position = from
        private set
    @Volatile
    override var length = 0L
        private set

    init {
        own.post {
            if (stopped) return@post
            val vlc = shared(app)
            val p = MediaPlayer(vlc)
            player = p
            p.setEventListener {
                when (it.type) {
                    MediaPlayer.Event.EncounteredError -> problem = "could not be played"
                    MediaPlayer.Event.EndReached -> ended = true
                    MediaPlayer.Event.Buffering -> waiting = it.buffering < 100
                }
            }
            val media = Media(vlc, Uri.parse(link))
            media.setHWDecoderEnabled(true, false)
            media.addOption(":network-caching=$ahead")
            if (from > 0) media.addOption(":start-time=${from / 1000}")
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
            val media = p.media
            val time = p.time
            if (media != null) {
                val s = media.stats
                val v = p.currentVideoTrack
                if (s != null && s.displayedPictures > 0 || time > from + 1000 && p.videoTracksCount == 0) picture()
                val sound = (0 until media.trackCount).firstNotNullOfOrNull { media.getTrack(it) as? IMedia.AudioTrack }
                told = listOfNotNull(
                    v?.takeIf { it.width > 0 }?.let { "${it.width}×${it.height} ${it.codec}" },
                    sound?.let { "${it.codec} ${sound(it.channels)}" },
                    s?.lostPictures?.takeIf { it > 0 }?.let { "$it pictures lost" },
                ).joinToString(", ")
                media.release()
            }
            if (first > 0 && time > 0) position = time
            if (p.length > 0) length = p.length
            own.postDelayed(this, if (first == 0L) 50 else 400)
        }
    }

    override fun pause(on: Boolean) {
        own.post { player?.let { if (!stopped) if (on) it.pause() else it.play() } }
    }

    override fun seek(to: Long) {
        own.post { player?.let { if (!stopped) it.time = to } }
    }

    override fun about() = told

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
            this.done.countDown()
            main.post {
                if (p?.vlcVout?.areViewsAttached() == true) p.vlcVout.detachViews()
                own.post { p?.release() }
                thread.quitSafely()
                done()
            }
        }
    }

    override fun await(ms: Long) {
        done.await(ms, TimeUnit.MILLISECONDS)
    }

    companion object {
        private var vlc: LibVLC? = null

        /** Slow to make, the first time most of all, so it is kept. */
        @Synchronized
        private fun shared(app: Context) = vlc ?: LibVLC(app, arrayListOf("--no-video-title-show", "--no-osd", "--stats")).also { vlc = it }
    }
}

/** Android's own decoders, by Google's Media3: starts soonest, and picture and sound go to the TV as they are. */
@OptIn(UnstableApi::class)
class Media3(context: Context, view: SurfaceView, link: String, from: Long, ahead: Int) : Engine("Media3") {
    private val player: ExoPlayer
    private var silent = false
    private var ready = 0L

    init {
        // Some providers send on to a secure address, or back.
        val http = DefaultHttpDataSource.Factory().setAllowCrossProtocolRedirects(true)
        // Channels often have no whole picture to begin with, only ones that build up.
        val formats = DefaultExtractorsFactory().setTsExtractorFlags(DefaultTsPayloadReaderFactory.FLAG_ALLOW_NON_IDR_KEYFRAMES)
        player = ExoPlayer.Builder(context)
            .setMediaSourceFactory(DefaultMediaSourceFactory(DefaultDataSource.Factory(context, http), formats))
            // In 4K half a minute can be more than such a device has memory for.
            .setLoadControl(DefaultLoadControl.Builder().setBufferDurationsMs(maxOf(15_000, ahead), 30_000, ahead, ahead).setTargetBufferBytes(48_000_000).build())
            .build()
        player.setVideoSurfaceView(view)
        player.addListener(object : Player.Listener {
            override fun onRenderedFirstFrame() = picture()

            override fun onPlayerError(error: PlaybackException) {
                // The name only: messages can hold the address.
                problem = "could not be played (${error.errorCodeName})"
            }

            override fun onPlaybackStateChanged(state: Int) {
                waiting = state == Player.STATE_BUFFERING
                if (state == Player.STATE_READY && ready == 0L) ready = SystemClock.elapsedRealtime()
                if (state == Player.STATE_ENDED) ended = true
                if (state == Player.STATE_READY && !player.currentTracks.containsType(C.TRACK_TYPE_VIDEO)) picture()
            }

            override fun onTracksChanged(tracks: Tracks) {
                // It would play on without what the device has no decoder for.
                for ((type, name) in listOf(C.TRACK_TYPE_AUDIO to "sound", C.TRACK_TYPE_VIDEO to "picture")) {
                    if (tracks.containsType(type) && !tracks.isTypeSupported(type)) {
                        silent = true
                        problem = "could not be played (no decoder for the $name)"
                    }
                }
            }

            override fun onVideoSizeChanged(size: VideoSize) {
                if (size.height > 0) shape = size.width * size.pixelWidthHeightRatio / size.height
                reshaped()
            }
        })
        player.setMediaItem(MediaItem.fromUri(link), from)
        player.prepare()
        player.play()
    }

    /** Sound came long ago, but never a picture. */
    val blind get() = first == 0L && ready > 0 && SystemClock.elapsedRealtime() - ready > 6000

    /** What it plays has lost something that VLC may be able to play. */
    val lacking get() = silent

    override val position get() = player.currentPosition
    override val length get() = player.duration.let { if (it == C.TIME_UNSET) 0 else it }

    override fun pause(on: Boolean) {
        player.playWhenReady = !on
    }

    override fun seek(to: Long) = player.seekTo(to)

    override fun about(): String {
        val v = player.videoFormat
        val a = player.audioFormat
        val lost = player.videoDecoderCounters?.droppedBufferCount ?: 0
        return listOfNotNull(
            v?.takeIf { it.width > 0 }?.let { "${it.width}×${it.height} ${it.sampleMimeType?.substringAfter('/')}" },
            a?.let { "${it.sampleMimeType?.substringAfter('/')} ${sound(it.channelCount)}" },
            if (lost > 0) "$lost pictures lost" else null,
        ).joinToString(", ")
    }

    override fun size(width: Int, height: Int) {}

    override fun stop(done: () -> Unit) {
        player.release()
        done()
    }
}
