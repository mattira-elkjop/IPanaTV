package io.github.mattira_elkjop.ipanatv

import android.content.Context
import android.net.Uri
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

/** Fetched ahead before a channel starts, the same for both. */
private const val AHEAD = 2000

/** The trial compares two of these. */
abstract class Engine(val name: String) {
    private val start = SystemClock.elapsedRealtime()

    /** Milliseconds until the first picture. */
    var first = 0L
        protected set
    var problem = ""
        protected set

    protected fun picture() {
        if (first == 0L) first = SystemClock.elapsedRealtime() - start
    }

    /** Pictures shown and dropped, and what the picture is like. */
    abstract fun state(): String
    abstract fun size(width: Int, height: Int)
    abstract fun stop()
}

class Vlc(context: Context, view: SurfaceView, link: String) : Engine("VLC") {
    private val vlc = LibVLC(context, arrayListOf("--no-video-title-show", "--no-osd", "--stats"))
    private val player = MediaPlayer(vlc)

    init {
        player.vlcVout.setVideoView(view)
        player.vlcVout.attachViews()
        player.setEventListener {
            when (it.type) {
                MediaPlayer.Event.EncounteredError -> problem = "could not be played"
                MediaPlayer.Event.EndReached -> problem = "ended"
            }
        }
        val media = Media(vlc, Uri.parse(link))
        media.setHWDecoderEnabled(true, false)
        media.addOption(":network-caching=$AHEAD")
        player.media = media
        media.release()
        player.play()
    }

    override fun state(): String {
        val s = player.media?.let { m -> m.stats.also { m.release() } } ?: return ""
        if (s.displayedPictures > 0) picture()
        val v = player.currentVideoTrack
        return "${s.displayedPictures} pictures, ${s.lostPictures} lost" + if (v != null) (if (v.width > 0) ", ${v.width}×${v.height}" else "") + ", ${v.codec}" else ""
    }

    override fun size(width: Int, height: Int) = player.vlcVout.setWindowSize(width, height)

    override fun stop() {
        player.setEventListener(null)
        player.stop()
        player.vlcVout.detachViews()
        player.release()
        vlc.release()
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

    override fun stop() = player.release()
}
