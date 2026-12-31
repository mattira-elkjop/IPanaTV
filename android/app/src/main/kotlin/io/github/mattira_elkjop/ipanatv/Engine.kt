package io.github.mattira_elkjop.ipanatv

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.RectF
import android.media.audiofx.LoudnessEnhancer
import android.net.Uri
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.SystemClock
import android.system.Os
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.view.SurfaceView
import android.view.View
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Format
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.text.Cue
import androidx.media3.common.text.CueGroup
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.datasource.TransferListener
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.LoadControl
import androidx.media3.exoplayer.upstream.DefaultAllocator
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.ForwardingAudioSink
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy
import androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy
import androidx.media3.extractor.DefaultExtractorsFactory
import androidx.media3.extractor.metadata.Chapter
import androidx.media3.extractor.ts.DefaultTsPayloadReaderFactory
import org.videolan.libvlc.LibVLC
import org.videolan.libvlc.Media
import org.videolan.libvlc.MediaPlayer
import org.videolan.libvlc.interfaces.IMedia
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Locale
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.abs
import kotlin.math.log10

/** A sound or subtitle track. `language` is what is remembered: it stays the same between streams, unlike the rest. */
class Track(val id: String, val name: String, val language: String, val on: Boolean)

/** What was chosen last. No subtitles is an empty one, and null no choice. */
class Wish(val audio: String?, val subtitle: String?)

/** How loud it is, by time in milliseconds. */
class Levels(val times: LongArray, val peaks: FloatArray)

/** The picture's shape on the screen. */
enum class Shape(val title: String) { OWN("Original"), FILL("Fill screen, cuts the edges"), STRETCH("Stretch to fill screen"), WIDE("16:9"), OLD("4:3") }

/** How the user wants it played. Delays in milliseconds: more is later. Media3 has none. */
class Tune(val rate: Float, val volume: Int, val shape: Shape, val sound: Long, val text: Long)

/** What a stream consists of. The speed is in bytes per second. */
class Parts(val video: String, val width: Int, val height: Int, val frames: Float, val audio: String, val channels: Int, val speed: Long, val lost: Int)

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

    /** How often it has run empty, if it tells that better than its position does, or else -1. */
    open val empty = -1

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

    // Tracks that can be chosen
    abstract val sounds: List<Track>
    abstract val texts: List<Track>
    abstract fun sound(id: String)
    /** Without an id there are no subtitles. */
    abstract fun text(id: String?)

    /** Each with name, start and end in milliseconds. */
    open val chapters = arrayOf<String>()
    /** Since the last call, where the engine can tell. */
    open fun levels() = Levels(LongArray(0), FloatArray(0))
    abstract fun seek(to: Long)
    /** It waits, but nothing has come for so long that nothing will. Ask often. */
    open val dead = false

    /** Fetches more ahead from now on, or tells that it has to be opened anew for that. */
    open fun ahead(ms: Int) = false

    abstract fun tune(to: Tune)
    /** Null while nothing is known. */
    abstract val parts: Parts?

    /** What picture and sound are like, and pictures that came too late. */
    fun about(): String {
        val p = parts ?: return ""
        val lost = if (p.lost > 0) "${p.lost} pictures lost" else ""
        return listOf(Core.describe(p.video, p.width, p.height, p.frames, p.audio, p.channels, p.speed), lost).filter { it.isNotEmpty() }.joinToString("  ·  ")
    }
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
class Vlc(context: Context, view: SurfaceView, link: String, from: Long, ahead: Int, private val wish: Wish, @Volatile private var tune: Tune, private val byteAt: ((Long) -> Long)? = null) : Engine("VLC") {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val thread = HandlerThread("vlc").apply { start() }
    private val own = Handler(thread.looper)
    private val done = CountDownLatch(1)

    // VLC can't find a time in a recording that comes through an address, but it can go to a part of
    // it. The core knows at which byte a moment is, and with -1 how many there are.
    private var bytes = 0L
    private var aim = if (byteAt != null && from > 5000) from else -1L
    private var aimed = 0L

    private fun go(p: MediaPlayer, to: Long) {
        aim = to
        aimed = SystemClock.elapsedRealtime()
        val byte = byteAt?.invoke(to) ?: 0
        if (bytes > 0 && byte >= 0) p.position = (byte / bytes.toDouble()).toFloat().coerceIn(0f, 0.999f)
    }

    /** Whether what the engine tells is the time after the jump. */
    private fun arrived(p: MediaPlayer, time: Long): Boolean {
        if (aim < 0) return true
        if (aimed == 0L) go(p, aim)
        // It begins with the whole picture before it, or with the first of all.
        else if (time - aim in -15_000..(if (aim < 15_000) 15_000 else 5000) || SystemClock.elapsedRealtime() - aimed > 20_000) aim = -1
        return aim < 0
    }

    // Only used on the thread, apart from the view's part.
    private var player: MediaPlayer? = null
    @Volatile
    private var stopped = false
    @Volatile
    override var parts: Parts? = null
        private set
    @Volatile
    private var size = 0 to 0
    @Volatile
    override var sounds = listOf<Track>()
        private set
    @Volatile
    override var texts = listOf<Track>()
        private set
    @Volatile
    override var chapters = arrayOf<String>()
        private set
    private var wishes = booleanArrayOf(false, false)
    @Volatile
    override var position = from
        private set
    @Volatile
    override var empty = 0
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
                    MediaPlayer.Event.Buffering -> {
                        if (it.buffering < 100 && !waiting) empty++
                        waiting = it.buffering < 100
                    }
                }
            }
            bytes = byteAt?.invoke(-1) ?: 0
            // The size is agreed on, because a part of the whole is another place once it has grown.
            val media = Media(vlc, Uri.parse(if (bytes > 0) link.replace(".ts", "-$bytes.ts") else Core.address(link)))
            media.setHWDecoderEnabled(true, false)
            media.addOption(":network-caching=$ahead")
            Core.agent(link, true).let { if (it.isNotEmpty()) media.addOption(":http-user-agent=$it") }
            if (from > 0 && byteAt == null) media.addOption(":start-time=${from / 1000}")
            p.media = media
            media.release()
            main.post {
                if (stopped) return@post
                p.vlcVout.setVideoView(view)
                if (size.first > 0) p.vlcVout.setWindowSize(size.first, size.second)
                // A picture that the decoder draws itself fills the view, which then needs its shape.
                p.vlcVout.attachViews { _, w, h, seenW, seenH, num, den ->
                    main.post {
                        shape = if (w * h == 0 || seenH == 0) 0f else seenW * (if (num > 0 && den > 0) num / den.toFloat() else 1f) / seenH
                        reshaped()
                    }
                }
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
                parts = Parts(letters(v?.fourcc), v?.width ?: 0, v?.height ?: 0, v?.takeIf { it.frameRateDen > 0 }?.let { it.frameRateNum / it.frameRateDen.toFloat() } ?: 0f,
                    letters(sound?.fourcc), sound?.channels ?: 0, ((s?.inputBitrate ?: 0f) * 1e6f).toLong(), s?.lostPictures ?: 0)
                media.release()
                tracks(p)
                if (first > 0) tuned(p, v)
                // It can't be paused before it plays.
                if (resting && first > 0 && p.isPlaying) p.pause()
            }
            if (first > 0 && time > 0 && arrived(p, time)) position = time
            if (p.length > 0) length = p.length
            own.postDelayed(this, if (first == 0L) 50 else 400)
        }
    }

    private fun letters(code: Int?) = if (code == null || code == 0) "" else (0..3).map { (code shr 8 * it and 255).toChar() }.joinToString("")

    // What was asked of VLC last. It can only be asked once it plays, and need not be asked again.
    private var rate = 1f
    private var volume = 100
    private var delays = 0L to 0L
    private var form: Pair<String?, Float> = null to 0f

    private fun tuned(p: MediaPlayer, v: IMedia.VideoTrack?) {
        val t = tune
        if (rate != t.rate) p.rate = t.rate.also { rate = it }
        if (volume != t.volume) p.volume = t.volume.also { volume = it }
        if (delays != t.sound to t.text) {
            delays = t.sound to t.text
            p.audioDelay = t.sound * 1000
            p.spuDelay = t.text * 1000
        }
        val (w, h) = size
        val now = when {
            // The view has the shape already.
            shape > 0 || w == 0 -> null to 0f
            t.shape == Shape.STRETCH -> "$w:$h" to 0f
            t.shape == Shape.WIDE -> "16:9" to 0f
            t.shape == Shape.OLD -> "4:3" to 0f
            t.shape == Shape.FILL && v != null && v.width > 0 && v.height > 0 -> {
                val wide = v.width * if (v.sarNum > 0 && v.sarDen > 0) v.sarNum / v.sarDen.toFloat() else 1f
                null to maxOf(w / wide, h / v.height.toFloat())
            }
            else -> null to 0f
        }
        if (form != now) {
            form = now
            p.aspectRatio = now.first
            p.scale = now.second
        }
    }

    override fun tune(to: Tune) {
        tune = to
        own.post { player?.let { if (!stopped && first > 0) tuned(it, it.currentVideoTrack) } }
    }

    /** "Track 2 - [Finnish]" is Finnish. */
    private fun language(name: String) = name.substringAfterLast('[', "").substringBefore(']').ifEmpty { name }

    private fun tracks(p: MediaPlayer) {
        fun list(all: Array<MediaPlayer.TrackDescription>?, now: Int) = (all ?: arrayOf()).filter { it.id >= 0 }.map { Track(it.id.toString(), it.name, language(it.name), it.id == now) }
        sounds = list(p.audioTracks, p.audioTrack)
        texts = list(p.spuTracks, p.spuTrack)
        if (!wishes[0] && sounds.isNotEmpty()) {
            wishes[0] = true
            sounds.firstOrNull { it.language == wish.audio }?.let { if (!it.on) p.audioTrack = it.id.toInt() }
        }
        if (!wishes[1] && texts.isNotEmpty()) {
            wishes[1] = true
            if (wish.subtitle == "") p.spuTrack = -1 else texts.firstOrNull { it.language == wish.subtitle }?.let { if (!it.on) p.spuTrack = it.id.toInt() }
        }
        if (chapters.isEmpty() && first > 0) chapters = (p.getChapters(-1) ?: arrayOf()).map { "${it.name}\u001f${it.timeOffset}\u001f${it.timeOffset + it.duration}" }.toTypedArray()
    }

    override fun sound(id: String) {
        own.post { player?.let { if (!stopped) it.setAudioTrack(id.toInt()) } }
    }

    override fun text(id: String?) {
        own.post { player?.let { if (!stopped) it.setSpuTrack(id?.toInt() ?: -1) } }
    }

    override fun pause(on: Boolean) {
        own.post {
            resting = on
            player?.let { if (!stopped) if (on) it.pause() else it.play() }
        }
    }

    private var resting = false

    override fun seek(to: Long) {
        own.post {
            val p = player
            if (stopped || p == null) return@post
            if (byteAt == null) p.time = to else go(p, to)
        }
    }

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
        private fun shared(app: Context) = vlc ?: LibVLC(app, arrayListOf("--no-video-title-show", "--no-osd", "--stats")).also {
            vlc = it
            // It names all the system's fonts when it is made, and reads the file at the first picture.
            runCatching { Os.setenv("FONTCONFIG_FILE", fonts(app).path, true) }
        }

        /**
         * The fonts that VLC may use for subtitles. Left to itself it reads every letter of every font on
         * the device before the first picture, which took half a minute on a slow one: nothing seemed to
         * play after the app was installed.
         */
        private fun fonts(app: Context): File {
            val home = File(app.filesDir, "fonts")
            val east = Locale.getDefault().language in listOf("zh", "ja", "ko")
            val wanted = Regex("Roboto(Static)?-(Regular|Bold|Italic|BoldItalic)|DroidSansMono|NotoNaskhArabic-Regular|NotoSans(Hebrew|Thai|Devanagari|Bengali|Tamil|Telugu|Armenian|Georgian)-(Regular|VF)|NotoSansSymbols.*Subsetted" + if (east) "|NotoSansCJK.*" else "")
            val all = (File("/system/fonts").listFiles() ?: arrayOf()).filter { wanted.matches(it.nameWithoutExtension) }
            val names = all.map { it.name }.sorted()
            val links = File(home, "used")
            if (links.list()?.sorted() != names) {
                home.deleteRecursively()
                links.mkdirs()
                all.forEach { Os.symlink(it.path, File(links, it.name).path) }
            }
            fun like(names: String, font: String) = names.split(',').joinToString("") { "<alias binding=\"same\"><family>$it</family><prefer><family>$font</family></prefer></alias>" }
            return File(home, "fonts.conf").apply {
                writeText("<?xml version=\"1.0\"?><!DOCTYPE fontconfig SYSTEM \"fonts.dtd\"><fontconfig><dir>${links.path}</dir><cachedir>${home.path}/cache</cachedir>" +
                    like("sans-serif,sans,Arial,Helvetica,serif,Times New Roman", "Roboto") + like("monospace,Courier New", "Droid Sans Mono") + "</fontconfig>")
            }
        }
    }
}

/** Android's own decoders, by Google's Media3: starts soonest, and picture and sound go to the TV as they are. */
@OptIn(UnstableApi::class)
class Media3(context: Context, view: SurfaceView, words: Words, link: String, live: Boolean, from: Long, ahead: Int, private val wish: Wish, private var tune: Tune) : Engine("Media3") {
    private val player: ExoPlayer
    private var silent = false
    private var ready = 0L
    private var meter: Meter? = null
    private var wished = false
    /** What has come from the provider, and the place that it begins at. */
    private val bytes = AtomicLong()
    private val connections = AtomicInteger()
    private val main = Handler(Looper.getMainLooper())
    private val patience = Patience(ahead)
    private var base = from
    private var louder: LoudnessEnhancer? = null
    private val times = LongArray(48)
    private var counted = 0
    @Volatile
    private var frames = 0f

    init {
        // Some providers send on to a secure address, or back.
        val http = DefaultHttpDataSource.Factory().setUserAgent(Core.agent(link, false).ifEmpty { null }).setAllowCrossProtocolRedirects(true).setTransferListener(object : TransferListener {
            override fun onTransferInitializing(source: DataSource, spec: DataSpec, network: Boolean) {}
            override fun onTransferStart(source: DataSource, spec: DataSpec, network: Boolean) { connections.incrementAndGet() }
            override fun onBytesTransferred(source: DataSource, spec: DataSpec, network: Boolean, count: Int) { bytes.addAndGet(count.toLong()) }
            override fun onTransferEnd(source: DataSource, spec: DataSpec, network: Boolean) { connections.decrementAndGet() }
        })
        // Channels often have no whole picture to begin with, only ones that build up.
        val formats = DefaultExtractorsFactory().setTsExtractorFlags(DefaultTsPayloadReaderFactory.FLAG_ALLOW_NON_IDR_KEYFRAMES)
        val parts = object : DefaultRenderersFactory(context) {
            override fun buildAudioSink(context: Context, float: Boolean, speed: Boolean) = super.buildAudioSink(context, float, speed)?.let { sink -> Meter(sink).also { meter = it } }
        }
        // A channel that breaks off often comes back with a clock that has begun anew. Media3 would connect
        // again by itself, and then wait until that clock has come to where the old one was. So it only does
        // that before the first picture, and later the channel is opened anew.
        val again = object : DefaultLoadErrorHandlingPolicy() {
            override fun getRetryDelayMsFor(info: LoadErrorHandlingPolicy.LoadErrorInfo) = if (live && first > 0) C.TIME_UNSET else super.getRetryDelayMsFor(info)
        }
        player = ExoPlayer.Builder(context, parts)
            .setMediaSourceFactory(DefaultMediaSourceFactory(DefaultDataSource.Factory(context, http), formats).setLoadErrorHandlingPolicy(again))
            .setLoadControl(patience)
            .build()
        player.setVideoSurfaceView(view)
        player.setVideoFrameMetadataListener { time, _, _, _ ->
            // Channels often don't tell how many pictures a second they have.
            if (counted < times.size) {
                times[counted++] = time
                if (counted == times.size) frames = Core.pictures(times)
            }
        }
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

            override fun onAudioSessionIdChanged(id: Int) = tune(tune)

            override fun onPlaybackParametersChanged(now: PlaybackParameters) {
                // Sound that goes to a receiver as it is can't be made faster.
                if (now.speed != tune.rate) refuses = true
            }

            override fun onCues(cues: CueGroup) = words.show(cues.cues)

            override fun onTracksChanged(tracks: Tracks) {
                wishes(tracks)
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
        player.setMediaItem(MediaItem.fromUri(Core.address(link)), from)
        player.prepare()
        player.play()
        tune(tune)
    }

    /** It can't play at the speed that was asked for. */
    var refuses = false
        private set

    override fun tune(to: Tune) {
        tune = to
        if (player.playbackParameters.speed != to.rate) player.setPlaybackSpeed(to.rate)
        player.volume = minOf(1f, to.volume / 100f)
        louder?.release()
        louder = null
        // Above what the stream has. Some devices have no such effect.
        if (to.volume > 100 && player.audioSessionId != C.AUDIO_SESSION_ID_UNSET) runCatching {
            louder = LoudnessEnhancer(player.audioSessionId).apply {
                setTargetGain((2000 * log10(to.volume / 100f)).toInt())
                enabled = true
            }
        }
    }

    /** What was chosen last is chosen again, as soon as the tracks are known. */
    private fun wishes(tracks: Tracks) {
        if (wished || tracks.groups.isEmpty()) return
        wished = true
        list(tracks, C.TRACK_TYPE_AUDIO).firstOrNull { it.language == wish.audio }?.let { if (!it.on) sound(it.id) }
        if (wish.subtitle == "") text(null) else list(tracks, C.TRACK_TYPE_TEXT).firstOrNull { it.language == wish.subtitle }?.let { if (!it.on) text(it.id) }
    }

    /** The tracks of a kind that this device can play. The id is the place among all. */
    private fun list(tracks: Tracks, type: Int): List<Track> = tracks.groups.flatMapIndexed { g, group ->
        if (group.type != type) listOf() else (0 until group.length).filter { group.isTrackSupported(it) }.map { t ->
            val f = group.getTrackFormat(t)
            // In English in every country, as VLC names them.
            val language = f.language?.takeIf { it != "und" }?.let { Locale.forLanguageTag(it).getDisplayLanguage(Locale.ENGLISH) } ?: ""
            val own = f.label ?: ""
            val known = language.ifEmpty { own.ifEmpty { "Track ${g + 1}" } }
            val more = listOf(own.takeIf { it != known }, sound(f.channelCount).takeIf { f.channelCount > 0 }, "for hard of hearing".takeIf { f.roleFlags and C.ROLE_FLAG_DESCRIBES_MUSIC_AND_SOUND != 0 }, "foreign parts only".takeIf { f.selectionFlags and C.SELECTION_FLAG_FORCED != 0 })
            Track("$g/$t", (listOf(known) + more).filterNot { it.isNullOrEmpty() }.joinToString(", "), known, group.isTrackSelected(t))
        }
    }

    override val sounds get() = list(player.currentTracks, C.TRACK_TYPE_AUDIO)
    override val texts get() = list(player.currentTracks, C.TRACK_TYPE_TEXT)

    private fun choose(type: Int, id: String?) {
        val change = player.trackSelectionParameters.buildUpon().clearOverridesOfType(type).setTrackTypeDisabled(type, id == null)
        val (g, t) = id?.split('/')?.map { it.toInt() } ?: listOf(-1, 0)
        player.currentTracks.groups.getOrNull(g)?.let { change.addOverride(TrackSelectionOverride(it.mediaTrackGroup, t)) }
        player.trackSelectionParameters = change.build()
    }

    override fun sound(id: String) = choose(C.TRACK_TYPE_AUDIO, id)
    override fun text(id: String?) = choose(C.TRACK_TYPE_TEXT, id)

    override val chapters: Array<String>
        get() = player.currentTracks.groups.flatMap { g -> (0 until g.length).mapNotNull { g.getTrackFormat(it).metadata } }
            .flatMap { m -> (0 until m.length()).map { m.get(it) } }.filterIsInstance<Chapter>().distinct()
            .map { "${it.title?.value ?: ""}\u001f${it.startTimeMs}\u001f${it.endTimeMs}" }.toTypedArray()

    override fun levels() = meter?.take() ?: super.levels()

    /** Sound came long ago, but never a picture. */
    val blind get() = first == 0L && ready > 0 && SystemClock.elapsedRealtime() - ready > 6000

    /** What it plays has lost something that VLC may be able to play. */
    val lacking get() = silent

    override val position get() = player.currentPosition
    override val length get() = player.duration.let { if (it == C.TIME_UNSET) 0 else it }

    override fun pause(on: Boolean) {
        player.playWhenReady = !on
    }

    /** How much had come when it was last looked at, and since when it is that much. */
    private var had = 0L
    private var since = 0L
    /** Media3 does not always connect again when the connection breaks while it waits. */
    override val dead: Boolean
        get() {
            val time = SystemClock.elapsedRealtime()
            if (!waiting || had != bytes.get()) {
                had = bytes.get()
                since = time
            }
            return time - since > 12_000
        }

    override fun ahead(ms: Int): Boolean {
        patience.ahead = ms
        return true
    }

    override fun seek(to: Long) {
        bytes.set(0)
        base = to
        player.seekTo(to)
    }

    override val parts: Parts?
        get() {
            val v = player.videoFormat
            val a = player.audioFormat
            if (v == null && a == null) return null
            // How much a second of it takes, as far as it was fetched.
            val fetched = player.bufferedPosition - base
            return Parts(v?.sampleMimeType ?: "", v?.width ?: 0, v?.height ?: 0, v?.frameRate?.takeIf { it > 0 } ?: frames, a?.sampleMimeType ?: "", a?.channelCount ?: 0,
                if (fetched > 3000) bytes.get() * 1000 / fetched else 0, player.videoDecoderCounters?.droppedBufferCount ?: 0)
        }

    override fun size(width: Int, height: Int) {}

    override fun stop(done: () -> Unit) {
        louder?.release()
        player.release()
        // Its thread closes the connection, but only when the next piece has come. Many providers allow no
        // second one meanwhile. A stream that has stopped does not hold up what comes next for long.
        val begun = SystemClock.elapsedRealtime()
        fun look() {
            if (connections.get() <= 0 || SystemClock.elapsedRealtime() - begun > 1200) done() else main.postDelayed({ look() }, 10)
        }
        look()
    }
}

/** Decides when there is enough to go on. That can be raised while it plays, so that a channel which
 *  keeps stopping needs no new connection. */
@OptIn(UnstableApi::class)
private class Patience(ahead: Int, private val room: DefaultAllocator = DefaultAllocator(true, C.DEFAULT_BUFFER_SEGMENT_SIZE)) :
    DefaultLoadControl(room, maxOf(15_000, ahead), maxOf(15_000, ahead), 30_000, 30_000, ahead, ahead, ahead, ahead, ROOM, false, false, 0, false) {
    @Volatile
    var ahead = ahead

    override fun shouldStartPlayback(parameters: LoadControl.Parameters) =
        super.shouldStartPlayback(parameters) && (parameters.bufferedDurationUs >= ahead * 1000L || room.totalBytesAllocated >= ROOM)
}

/** In 4K half a minute can be more than such a device has memory for. */
private const val ROOM = 48_000_000

/** Notes how loud the sound is on its way to the TV, by which the core knows intros. Sound that goes
 *  to a receiver as it is can't be measured. */
@OptIn(UnstableApi::class)
private class Meter(sink: AudioSink) : ForwardingAudioSink(sink) {
    private var format: Format? = null
    private var offset = 0L
    private var last: ByteBuffer? = null
    private var lastTime = 0L
    private val times = ArrayList<Long>()
    private val peaks = ArrayList<Float>()

    override fun configure(config: AudioSink.AudioSinkConfig) {
        val f = config.format
        format = f.takeIf { it.sampleMimeType == MimeTypes.AUDIO_RAW && (it.pcmEncoding == C.ENCODING_PCM_16BIT || it.pcmEncoding == C.ENCODING_PCM_FLOAT) && it.channelCount > 0 && it.sampleRate > 0 }
        super.configure(config)
    }

    override fun setOutputStreamOffsetUs(offset: Long) {
        this.offset = offset
        super.setOutputStreamOffsetUs(offset)
    }

    override fun handleBuffer(buffer: ByteBuffer, time: Long, units: Int): Boolean {
        // The same one comes again until there is room for all of it.
        if (buffer !== last || time != lastTime) {
            last = buffer
            lastTime = time
            format?.let { measure(it, buffer, (time - offset) / 1000) }
        }
        return super.handleBuffer(buffer, time, units)
    }

    private fun measure(f: Format, buffer: ByteBuffer, from: Long) {
        val sound = buffer.duplicate().order(ByteOrder.nativeOrder())
        val whole = f.pcmEncoding == C.ENCODING_PCM_16BIT
        val count = sound.remaining() / if (whole) 2 else 4
        // As often as the core counts, 20 times a second.
        val step = f.sampleRate / 20 * f.channelCount
        val shorts = if (whole) sound.asShortBuffer() else null
        val floats = if (whole) null else sound.asFloatBuffer()
        var at = 0
        while (at < count) {
            val end = minOf(at + step, count)
            var most = 0f
            for (n in at until end) most = maxOf(most, if (shorts != null) abs(shorts.get(n) / 32768f) else abs(floats!!.get(n)))
            synchronized(times) {
                if (times.size < 4000) {
                    times.add(from + at * 1000L / f.channelCount / f.sampleRate)
                    peaks.add(most)
                }
            }
            at = end
        }
    }

    fun take() = synchronized(times) { Levels(times.toLongArray(), peaks.toFloatArray()).also { times.clear(); peaks.clear() } }
}

/** Subtitles over the picture for Media3, which only hands them on. It has the picture's own size. */
@OptIn(UnstableApi::class)
class Words(context: Context) : View(context) {
    private var cues = listOf<Cue>()
    /** How much of the screen's bottom is covered by something else. */
    var covered = 0f
        set(value) {
            if (field != value) invalidate()
            field = value
        }
    private val paint = TextPaint(TextPaint.ANTI_ALIAS_FLAG).apply { color = Color.WHITE }
    private val box = RectF()

    fun show(cues: List<Cue>) {
        this.cues = cues
        invalidate()
    }

    override fun onDraw(c: Canvas) {
        val (w, h) = width.toFloat() to height.toFloat()
        // Those without a place of their own stand above each other at the bottom.
        var bottom = h * 0.95f
        val lowest = ((parent as? View)?.height ?: height) - top - covered - h * 0.02f
        if (covered > 0) bottom = minOf(bottom, lowest)
        for (cue in cues.asReversed()) {
            val image = cue.bitmap
            val middle = if (cue.position == Cue.DIMEN_UNSET) 0.5f else cue.position
            fun left(wide: Float) = when (cue.positionAnchor) {
                Cue.ANCHOR_TYPE_START -> middle * w
                Cue.ANCHOR_TYPE_END -> middle * w - wide
                else -> middle * w - wide / 2
            }
            fun top(high: Float): Float {
                if (cue.line == Cue.DIMEN_UNSET || cue.lineType == Cue.LINE_TYPE_NUMBER) {
                    if (cue.line != Cue.DIMEN_UNSET && cue.line in 0f..4f) return h * 0.05f + cue.line * high
                    bottom -= high
                    return bottom
                }
                val y = cue.line * h
                return when (cue.lineAnchor) {
                    Cue.ANCHOR_TYPE_END -> y - high
                    Cue.ANCHOR_TYPE_MIDDLE -> y - high / 2
                    else -> y
                }.coerceIn(0f, maxOf(0f, (if (covered > 0) minOf(h, lowest) else h) - high))
            }
            if (image != null) {
                val wide = if (cue.size == Cue.DIMEN_UNSET) image.width.toFloat() else cue.size * w
                val high = if (cue.bitmapHeight == Cue.DIMEN_UNSET) wide * image.height / image.width else cue.bitmapHeight * h
                val (x, y) = left(wide) to top(high)
                box.set(x, y, x + wide, y + high)
                c.drawBitmap(image, null, box, paint)
                continue
            }
            val text = cue.text ?: continue
            paint.textSize = resources.displayMetrics.heightPixels * 0.055f
            paint.setShadowLayer(paint.textSize * 0.12f, 0f, 0f, Color.BLACK)
            val wide = minOf(w * 0.9f, Layout.getDesiredWidth(text, paint) + 2)
            val lines = StaticLayout.Builder.obtain(text, 0, text.length, paint, wide.toInt().coerceAtLeast(1)).setAlignment(Layout.Alignment.ALIGN_CENTER).build()
            val (x, y) = left(wide).coerceIn(0f, maxOf(0f, w - wide)) to top(lines.height.toFloat())
            c.save()
            c.translate(x, y)
            // Several times, so that the edge is dark enough on a bright picture.
            repeat(3) { lines.draw(c) }
            c.restore()
        }
    }
}
