package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.app.Activity
import android.app.ActivityManager
import android.app.Application
import android.app.ApplicationExitInfo
import android.graphics.Canvas
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.InputType
import android.util.LruCache
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

class App : Application()

/** The places in the rail at the left. The core knows all but the last. */
private val PLACES = listOf(Icon.LIVE to "Live", Icon.MOVIES to "Movies", Icon.SERIES to "Series", Icon.STAR to "Favourites", Icon.CLOCK to "Continue", Icon.SETTINGS to "Settings")
private const val CONTINUE = 4
private const val SETTINGS = 5

class MainActivity : Activity(), Around {
    private val main = Handler(Looper.getMainLooper())
    /** The core works here, one thing after the other. */
    private val work = Executors.newSingleThreadExecutor()
    /** And fetches beside that, so that the lists and the watch history never wait for a provider. */
    private val net = Executors.newSingleThreadExecutor()
    private val dp get() = resources.displayMetrics.density
    private lateinit var look: Look
    private lateinit var images: Images
    private lateinit var root: FrameLayout

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        root = FrameLayout(this)
        setContentView(root)
        images = Images(File(cacheDir, "images")) { if (built) list.invalidate() }
        look = Look(intArrayOf(0x14161A, 0x1C1E22, 0x292B2F, 0x3A3B3F, 0xF3F3F4, 0x95969A, 0xFFC24A, 0xFFC24A, 0, 0xFF7A5C).map { it or (0xFF shl 24) }.toIntArray(), dp)
        start()
    }

    private fun start() {
        message("Opening…")
        later({ Core.start(filesDir.path, Safe::class.java).also { look = Look(Core.colours(), dp) } }) { there ->
            when (there) {
                0 -> login()
                1 -> open("Opening the playlist…") { Core.load("") }
                else -> message("Android's safe does not answer, so what is saved can't be opened now. Nothing is lost. Close the app and open it again, or restart the device.", false)
            }
        }
    }

    /** Does something slow beside the screen. */
    private fun <T> later(slow: () -> T, then: (T) -> Unit) = work.execute {
        val result = slow()
        main.post { if (!isDestroyed) then(result) }
    }

    private fun px(n: Int) = (n * dp).toInt()

    // Pages of their own: what goes on, and the login

    private fun label(text: String, size: Float, color: Int = look.text) = TextView(this).apply {
        this.text = text
        setTextSize(TypedValue.COMPLEX_UNIT_DIP, size)
        setTextColor(color)
    }

    private fun page(view: View) {
        getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(window.decorView.windowToken, 0)
        built = false
        closeMenu()
        root.removeAllViews()
        root.setBackgroundColor(look.bg)
        root.addView(view, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
    }

    /** Shows that something is going on, and for how long. */
    private fun message(text: String, busy: Boolean = true) {
        val start = SystemClock.elapsedRealtime()
        val said = label(text, 20f).apply { gravity = Gravity.CENTER }
        page(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setPadding(px(80), 0, px(80), 0)
            addView(said, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        })
        if (busy) main.postDelayed(object : Runnable {
            override fun run() {
                if (!said.isAttachedToWindow) return
                said.text = "$text ${(SystemClock.elapsedRealtime() - start) / 1000} s"
                main.postDelayed(this, 1000)
            }
        }, 1000)
    }

    private fun box(color: Int, line: Int) = GradientDrawable().apply {
        setColor(color)
        cornerRadius = 8 * dp
        setStroke(px(2), line)
    }

    /** `can` tells that there is a playlist to go back to. */
    private fun login(problem: String = "", typed: List<String> = listOf("", "", ""), can: Boolean = false) {
        val page = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(px(150), px(28), px(150), 0)
        }
        fun add(view: View, above: Int, width: Int = MATCH_PARENT) = page.addView(view, LinearLayout.LayoutParams(width, WRAP_CONTENT).apply { topMargin = px(above) })
        add(label("Your playlist", 26f), 0)
        add(label("IPanaTV is only a player and has no channels of its own. Your playlist is saved encrypted on this device, and sent only to its own server.", 15f, look.muted), 4)
        fun field(hint: String, type: Int, n: Int) = EditText(this).apply {
            this.hint = hint
            setText(typed[n])
            inputType = InputType.TYPE_CLASS_TEXT or type
            setSingleLine()
            setTextSize(TypedValue.COMPLEX_UNIT_DIP, 17f)
            setTextColor(look.text)
            setHintTextColor(look.muted)
            setPadding(px(14), px(11), px(14), px(11))
            background = box(look.panel, look.line)
            setOnFocusChangeListener { _, on -> background = box(look.panel, if (on) look.accentLine else look.line) }
            add(this, 10)
        }
        val link = field("Playlist link, or the server's address", InputType.TYPE_TEXT_VARIATION_URI, 0)
        val user = field("Username (not needed with a playlist link)", InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD, 1)
        val password = field("Password (not needed with a playlist link)", InputType.TYPE_TEXT_VARIATION_PASSWORD, 2)
        add(label("Open", 17f, look.ink).apply {
            isFocusable = true
            setPadding(px(26), px(11), px(26), px(11))
            background = box(look.accent, look.accent)
            setOnFocusChangeListener { _, on -> background = box(look.accent, if (on) look.text else look.accent) }
            setOnClickListener {
                val all = listOf(link, user, password).map { it.text.toString() }
                message("Fetching the playlist…")
                val get = { Core.add(all[0], all[1], all[2]) }
                net.execute {
                    val wrong = get()
                    main.post { if (!isDestroyed) if (wrong.isEmpty()) build() else login(wrong, all, can) }
                }
            }
        }, 14, WRAP_CONTENT)
        if (problem.isNotEmpty()) add(label(problem, 16f, look.alert), 12)
        page(page)
        back = if (can) ({ build() }) else null
        (if (problem.isEmpty()) link else password).requestFocus()
    }

    /** What the back button does on a page of its own. */
    private var back: (() -> Unit)? = null

    private fun open(text: String, get: () -> String) {
        message(text)
        val start = SystemClock.elapsedRealtime()
        net.execute {
            val problem = get()
            val took = SystemClock.elapsedRealtime() - start
            main.post {
                if (isDestroyed) return@post
                opened = "Opened in ${took / 100 / 10.0} s"
                if (problem.isEmpty()) build() else login("Could not open the playlist: $problem", can = false)
            }
        }
    }

    private var opened = ""

    // The lists

    private var built = false
    private lateinit var rail: Lines
    private lateinit var side: Lines
    private lateinit var list: Lines
    private lateinit var heading: TextView
    private lateinit var title: TextView
    private lateinit var empty: TextView
    private lateinit var status: View
    private lateinit var sideColumn: View
    private var places = intArrayOf(0)
    private var sides = listOf<Side>()
    private var headings = setOf<Int>()
    private var covers = false
    private var series = ""
    private var said = listOf("", "", "", "", "2000")
    private val rows = LruCache<Int, Row>(300)
    /** The settings are shown in place of a list. */
    private var settings: List<Pair<String, String>>? = null

    private fun build() {
        look = Look(Core.colours(), dp)
        images.again()
        page(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(px(6), px(12), px(20), px(4))
            val columns = LinearLayout(context)
            rail = Lines(context, 58f, 4f, ::drawPlace)
            columns.addView(rail, LinearLayout.LayoutParams(px(84), MATCH_PARENT))
            heading = label("", 20f).apply { setPadding(px(12), 0, 0, 0); setSingleLine() }
            side = Lines(context, 40f, 2f, ::drawSide)
            sideColumn = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(heading, LinearLayout.LayoutParams(MATCH_PARENT, px(38)))
                addView(side, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
            }
            columns.addView(sideColumn, LinearLayout.LayoutParams(px(226), MATCH_PARENT).apply { leftMargin = px(8) })
            title = label("", 22f).apply { setPadding(px(8), 0, 0, 0); setSingleLine(); ellipsize = android.text.TextUtils.TruncateAt.END }
            list = Lines(context, ROW, 2f, ::drawRow)
            empty = label("", 17f, look.muted).apply { setPadding(px(8), px(10), 0, 0); visibility = View.GONE }
            columns.addView(LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(title, LinearLayout.LayoutParams(MATCH_PARENT, px(38)))
                addView(empty, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
                addView(list, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
            }, LinearLayout.LayoutParams(0, MATCH_PARENT, 1f).apply { leftMargin = px(14) })
            addView(columns, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
            status = object : View(context) {
                override fun onDraw(c: Canvas) = drawStatus(c, width.toFloat(), height / 2f)
            }
            addView(status, LinearLayout.LayoutParams(MATCH_PARENT, px(26)))
        })
        back = null
        built = true
        settings = null
        rail.skip = { it < places.size - 1 && places[it + 1] == 0 }
        rail.say = { PLACES[it].second }
        rail.moved = { n -> if (n != SETTINGS) soon { go(n, false) } }
        rail.press = { go(it, true) }
        rail.hold = { openMenu(null, -1) }
        rail.edge = { if (it > 0) if (rail.at == SETTINGS && settings == null) go(SETTINGS, true) else now { if (settings != null) list.requestFocus() else side.requestFocus() } }
        side.say = { sides.getOrNull(it)?.run { "$name $note" } ?: "" }
        side.moved = { n -> if (places[0] != CONTINUE || n < 2) soon(if (series.isEmpty()) 250 else 0) { chooseSide(n, false) } }
        side.press = { chooseSide(it, true) }
        side.hold = { openMenu(null, it) }
        side.edge = { if (it < 0) rail.requestFocus() else now { if (list.count > 0) list.requestFocus() } }
        list.skip = { settings == null && it in headings }
        list.say = { n -> settings?.getOrNull(n)?.run { "$first $second" } ?: row(n)?.run { "$number $title $beside $end" } ?: "" }
        list.press = { n -> if (settings != null) change(n) else row(n)?.let { r -> later({ Core.press(n, r.key) }) { act(it) } } }
        list.hold = { n -> openMenu(if (settings == null) row(n) else null, -1) }
        list.edge = { if (it < 0) if (settings != null) rail.requestFocus() else side.requestFocus() }
        list.moved = ::moved
        empty.text = "Opening…"
        empty.visibility = View.VISIBLE
        update { 0 }
        list.requestFocus()
        if (!refreshing) later({ Core.due(true) }) { if (it) refresh() }
        main.removeCallbacks(minute)
        main.postDelayed(minute, 60_000)
    }

    /** Keeps the clock right, and looks whether the playlist has become old. Never during playback. */
    private val minute = object : Runnable {
        override fun run() {
            if (!built) return
            status.invalidate()
            if (player == null && !refreshing) later({ Core.due(false) }) { if (it && player == null) refresh() }
            main.postDelayed(this, 60_000)
        }
    }

    // What waits for the remote control to rest, such as a category that is only passed over.
    private var waiting: (() -> Unit)? = null
    private val rested = Runnable { now {} }

    private fun soon(ms: Long = 250, what: () -> Unit) {
        waiting = what
        main.removeCallbacks(rested)
        main.postDelayed(rested, ms)
    }

    private fun now(then: () -> Unit) {
        val what = waiting
        waiting = null
        what?.invoke()
        // After what was put to work above.
        if (what == null) then() else later({}) { if (built) then() }
    }

    private class Lists(val row: Int, val places: IntArray, val sides: List<Side>, val list: IntArray, val series: String, val status: Array<String>)

    /** Has the core do something, and shows the lists as they are then. `job` returns the chosen row. */
    private fun update(then: () -> Unit = {}, job: () -> Int) = later({
        val row = job()
        Lists(row, Core.places(), Core.side().map(::Side), Core.list(row), Core.series(), Core.status())
    }) {
        if (built) {
            show(it)
            then()
        }
    }

    private fun show(l: Lists) {
        rows.evictAll()
        places = l.places
        sides = l.sides
        said = l.status.toList()
        main.removeCallbacks(quiet)
        if (said[1].isNotEmpty()) main.postDelayed(quiet, 12_000)
        covers = l.list[1] == 1
        headings = l.list.drop(3).toSet()
        series = l.series
        if (settings != null) return status.invalidate()
        rail.fill(PLACES.size, places[0])
        heading.text = if (series.isEmpty()) PLACES[places[0]].second.let { if (it == "Live") "Live TV" else it } else "Seasons"
        title.text = series
        title.visibility = if (series.isEmpty()) View.GONE else View.VISIBLE
        side.fill(sides.size, l.list[2])
        fillList(l.list[0], l.row)
        empty.visibility = if (l.list[0] > 0) View.GONE else View.VISIBLE
        empty.text = when {
            places[0] == 3 -> "Nothing here yet. Hold OK on a title and choose Add to favourites."
            places[0] == CONTINUE && l.list[2] == 0 -> "Nothing to continue. Films and episodes that you leave before the end come here."
            places[0] == CONTINUE -> "Nothing here yet."
            else -> "Nothing here."
        }
        status.invalidate()
        looked()
    }

    /** What was told has been read. */
    private val quiet = Runnable {
        said = said.toMutableList().also { it[1] = "" }
        status.invalidate()
        work.execute { Core.tell("") }
    }

    private fun fillList(count: Int, row: Int) {
        val room = list.width.takeIf { it > 0 } ?: (resources.displayMetrics.widthPixels - px(360))
        val columns = if (covers) maxOf(2, ((room / dp + 14) / (118 + 14)).toInt()) else 1
        val wide = (room / dp - 14 * (columns - 1)) / columns
        list.fill(count, row, columns, if (covers) wide * 1.5f + 46 else if (series.isEmpty()) ROW else 48f)
    }

    private fun row(n: Int): Row? {
        rows.get(n)?.let { return it }
        // While the core is busy with something slow there is no answer. It is drawn a moment later.
        val s = Core.row(n)
        if (s.isNullOrEmpty()) {
            if (s == null) list.postInvalidateDelayed(80)
            return null
        }
        return Row(s).also { rows.put(n, it) }
    }

    private fun moved(n: Int) {
        if (settings != null) return
        if (series.isNotEmpty()) Core.sideAt(n).let { if (it >= 0) side.choose(it) }
        looked()
    }

    /** Episodes that have been on screen for a moment are not new any more. */
    private val looking = Runnable {
        if (built && series.isNotEmpty() && player == null && menu == null && sides.any { it.news }) {
            val shown = list.shown()
            later({ Core.saw(shown.first, shown.last + 1); Core.side().map(::Side) }) { if (built && settings == null) { sides = it; side.invalidate() } }
        }
    }

    private fun looked() {
        main.removeCallbacks(looking)
        main.postDelayed(looking, 1500)
    }

    private fun go(place: Int, into: Boolean) {
        waiting = null
        if (place == SETTINGS) return openSettings()
        settings = null
        sideColumn.visibility = View.VISIBLE
        update({ if (into && list.count > 0) list.requestFocus() }) { Core.go(place); 0 }
    }

    private fun chooseSide(n: Int, into: Boolean) {
        waiting = null
        if (series.isNotEmpty()) {
            // Only another place in the same list.
            later({ Core.chooseSide(n) }) { row -> if (built) { list.choose(row, true); if (into) list.requestFocus() } }
        } else {
            update({ if (into && list.count > 0) list.requestFocus() }) { Core.chooseSide(n) }
        }
    }

    /** Does what the core says is next: `what` and a row. */
    private fun act(answer: IntArray) {
        if (!built) return
        val (what, row) = answer
        when (what) {
            LISTS -> update { row }
            PLAY, PLAY_FROM_START -> later({ Core.play(row, what == PLAY_FROM_START) }) { play(it) }
            OPENED -> update({ list.requestFocus() }) { row }
        }
    }

    // Refreshing

    private var refreshing = false
    /** A newer playlist was fetched and let go of again, because something played. */
    private var stale = false

    private fun refresh() {
        if (refreshing) return
        refreshing = true
        status.invalidate()
        net.execute {
            val problem = Core.fetch()
            main.post {
                refreshing = false
                if (isDestroyed) return@post
                when {
                    problem.isNotEmpty() -> if (built) update { list.at }
                    player != null || !built -> {
                        stale = true
                        work.execute { Core.drop() }
                    }
                    else -> takeNewer { Core.take(it) }
                }
            }
        }
    }

    private fun takeNewer(take: (String) -> Int) {
        val key = if (settings == null) row(list.at)?.key ?: "" else ""
        val at = list.at
        closeMenu()
        update { take(key).let { if (it < 0) at else it } }
    }

    // The menu that opens when OK is held

    private class Entry(val name: String, val icon: Icon? = null, val more: Boolean = false, val on: Boolean = false, val press: (() -> Unit)?)

    private var menu: View? = null
    private var earlier: View? = null

    /** What can be done with a title or a category, and below that the way to every place. */
    private fun openMenu(row: Row?, sideRow: Int, playing: Play? = null) {
        if (menu != null) return
        val at = list.at
        val key = playing?.key ?: row?.key ?: ""
        val none = row == null && playing == null
        later({ if (none && sideRow < 0) arrayOf() else Core.menu(if (none) -1 else at, key, sideRow, playing != null) }) { offers ->
            if (!built) return@later
            val name = playing?.title ?: row?.title ?: sides.getOrNull(sideRow)?.name ?: "Menu"
            val places = PLACES.mapIndexedNotNull { n, (icon, name) ->
                if (n < SETTINGS && this.places[n + 1] == 0) null
                else Entry(name, icon, on = if (settings != null) n == SETTINGS else n == this.places[0]) {
                    closePlayer(false)
                    rail.choose(n)
                    go(n, true)
                }
            }
            val stop = if (playing != null) listOf(Entry("Close the player") { closePlayer(false) }) else listOf()
            showMenu(name, offerEntries(offers, at) + stop, places)
        }
    }

    private fun offerEntries(offers: Array<String>, at: Int): List<Entry> = offers.mapIndexed { n, s ->
        val (name, more) = fields(s)
        Entry(name, more = more.isNotEmpty()) {
            later({ Core.choose(n, at) }) { then ->
                if (then[0] == MENU) later({ Core.more() }) { showMenu(name, offerEntries(it, at), listOf()) }
                else if (player != null && then[0] == LISTS) update({ player?.requestFocus() }) { then[1] }
                else {
                    // Another title takes over the player, so that the earlier one ends first.
                    if (player != null && then[0] == OPENED) closePlayer(false)
                    act(then)
                }
            }
        }
    }

    private fun showMenu(name: String, offers: List<Entry>, places: List<Entry>) {
        if (!built) return
        val before = earlier ?: currentFocus
        closeMenu()
        earlier = before
        val all = listOf(Entry(name, press = null)) + offers + (if (offers.isEmpty() || places.isEmpty()) listOf() else listOf(Entry("", press = null))) + places
        val lines = Lines(this, 39f, 1f) { c, r, n, on -> drawEntry(c, r, all[n], on) }
        lines.skip = { all[it].press == null }
        lines.say = { all[it].name }
        lines.press = { n ->
            closeMenu()
            all[n].press?.invoke()
        }
        lines.edge = { if (it > 0) closeMenu() }
        lines.fill(all.size, if (offers.isEmpty()) all.indexOfFirst { it.on }.coerceAtLeast(1) else 1)
        menu = FrameLayout(this).apply {
            setBackgroundColor(0x99000000.toInt())
            setOnClickListener { closeMenu() }
            addView(FrameLayout(context).apply {
                setBackgroundColor(look.panel)
                setPadding(px(14), px(14), px(14), px(14))
                addView(lines, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            }, FrameLayout.LayoutParams(px(360), MATCH_PARENT))
        }
        root.addView(menu, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        lines.requestFocus()
    }

    private fun closeMenu() {
        val m = menu ?: return
        menu = null
        val before = earlier
        earlier = null
        // First the focus, so that it does not jump somewhere else when the menu goes.
        before?.requestFocus()
        root.removeView(m)
    }

    // Settings

    private fun openSettings(at: Int = 0) {
        later({ Core.settings().map { fields(it) } }) { all ->
            if (!built) return@later
            settings = all.map { it[0] to it[1] } + listOf("Refresh the playlist now" to "", "Change or add a playlist" to "") +
                (if (said[3].isEmpty()) listOf() else listOf("Use the next playlist" to "")) +
                listOf("" to about()) + closed().map { "" to "Closed by Android $it" }
            sideColumn.visibility = View.GONE
            title.text = "Settings"
            title.visibility = View.VISIBLE
            rail.choose(SETTINGS)
            list.skip = { n -> settings?.let { it.getOrNull(n)?.first?.isEmpty() ?: true } ?: (n in headings) }
            empty.visibility = View.GONE
            list.fill(settings!!.size, at, 1, 48f)
            status.invalidate()
            list.requestFocus()
        }
    }

    private fun change(n: Int) {
        val all = settings ?: return
        when (all[n].first) {
            "Refresh the playlist now" -> refresh()
            "Change or add a playlist" -> login(can = true)
            "Use the next playlist" -> open("Opening the playlist…") { Core.other() }
            else -> later({ Core.change(n); Core.colours() }) {
                if (n == 0) build()
                openSettings(n)
            }
        }
    }

    private fun about(): String {
        val version = runCatching { packageManager.getPackageInfo(packageName, 0).versionName }.getOrNull()
        return "IPanaTV $version  ·  $opened  ·  ${Build.MODEL}, Android ${Build.VERSION.RELEASE}, ${Build.SUPPORTED_ABIS.first()}"
    }

    /** Why Android closed the app before, newest first. Only shown here, never sent. */
    private fun closed(): List<String> = runCatching {
        if (Build.VERSION.SDK_INT < 30) return listOf()
        val all = getSystemService(ActivityManager::class.java).getHistoricalProcessExitReasons(packageName, 0, 0)
        all.mapNotNull {
            val why = when (it.reason) {
                ApplicationExitInfo.REASON_ANR -> "it did not answer"
                ApplicationExitInfo.REASON_CRASH -> "error in the app"
                ApplicationExitInfo.REASON_CRASH_NATIVE -> "error in an engine or the core"
                ApplicationExitInfo.REASON_LOW_MEMORY -> "the device was short of memory"
                ApplicationExitInfo.REASON_SIGNALED -> "signal ${it.status}"
                ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> "it used too much"
                else -> return@mapNotNull null
            }
            "${SimpleDateFormat("d.M. HH:mm", Locale.ROOT).format(Date(it.timestamp))}: $why, ${it.pss / 1024} MB"
        }.take(3)
    }.getOrDefault(listOf())

    // Playing

    private var player: PlayerView? = null
    private var leaving: PlayerView? = null

    private fun play(answer: String) {
        if (!built) return
        if (answer.isEmpty()) return update { list.at }
        val p = Play(answer)
        images.rest(true)
        val view = player ?: PlayerView(this, look, this, leaving).also {
            root.addView(it, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            player = it
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
        view.requestFocus()
        list.choose(p.row)
        view.open(p, said[4].toInt())
    }

    override fun record(play: Play, position: Long, length: Long) =
        work.execute { Core.record(play.key, play.title, play.live, position, length) }

    override fun step(play: Play, forward: Boolean) = later({ Core.step(play.key, forward) }) { if (it.isNotEmpty() && player != null) play(it) }

    override fun menu(play: Play) = openMenu(null, -1, play)

    override fun close(over: Boolean) = closePlayer(over)

    /** `over` tells that it was watched to its end: then the next episode is chosen in the list. */
    private fun closePlayer(over: Boolean) {
        val view = player ?: return
        val p = view.play
        images.rest(false)
        player = null
        leaving = view
        closeMenu()
        list.requestFocus()
        // The lists cover the picture until that has ended: VLC must not lose its view before.
        root.getChildAt(0).let { if (it !== view) it.bringToFront() }
        root.getChildAt(root.childCount - 1).setBackgroundColor(look.bg)
        view.close()
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val at = list.at
        val load = stale
        stale = false
        update {
            if (load) Core.load(p?.key ?: "")
            val row = if (p != null) Core.played(p.key, at) else at
            if (over && Core.series().isNotEmpty()) row + 1 else row
        }
    }

    // The remote control, apart from what a list or the player does with it

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.keyCode == KeyEvent.KEYCODE_MENU && built && player == null && menu == null) {
            if (event.action == KeyEvent.ACTION_UP) if (list.isFocused) list.hold(list.at) else if (side.isFocused) side.hold(side.at) else openMenu(null, -1)
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    @Deprecated("Newer versions of Android call it too, as long as nothing else is asked for")
    override fun onBackPressed() {
        when {
            menu != null -> closeMenu()
            player != null -> closePlayer(false)
            !built -> back?.invoke() ?: leave()
            settings != null -> if (rail.isFocused) leave() else rail.requestFocus()
            series.isNotEmpty() -> update({ list.requestFocus() }) { Core.leave().coerceAtLeast(0) }
            list.isFocused -> side.requestFocus()
            side.isFocused -> rail.requestFocus()
            else -> leave()
        }
    }

    private fun leave() {
        moveTaskToBack(true)
    }

    override fun onStop() {
        super.onStop()
        val view = player
        if (view != null) closePlayer(false)
        // What was watched has to be on the disk before Android may end the app. It allows five seconds.
        runCatching { work.submit {}.get(2, TimeUnit.SECONDS) }
        leaving?.await()
    }

    // How it all looks

    private fun drawPlace(c: Canvas, r: RectF, n: Int, on: Boolean) {
        val focus = rail.isFocused
        val (icon, name) = PLACES[n]
        if (on) look.fill(c, r, look.raised, 9f)
        if (on && focus) look.frame(c, r, look.accentLine, 2f, 9f)
        val color = if (rail.skip(n)) look.line else if (on) look.accentLine else look.muted
        look.icon(c, icon, r.centerX(), r.top + 21 * dp, 24f, color)
        look.textMiddle(c, r.centerX(), r.top + 45 * dp, name, 13f, color, on)
    }

    private fun drawSide(c: Canvas, r: RectF, n: Int, on: Boolean) {
        val s = sides.getOrNull(n) ?: return
        if (on) look.fill(c, r, look.raised, 7f)
        if (on && side.isFocused) look.frame(c, r, look.accentLine, 2f, 7f)
        val y = r.centerY()
        val taken = look.textEnd(c, r.right - 10 * dp, y, s.note, 13.5f, look.muted)
        look.text(c, r.left + 12 * dp, y, r.width() - 32 * dp - taken, s.name, 16f, look.text, on)
        if (s.news) look.dot(c, r.left + 5 * dp, r.top + 9 * dp)
    }

    private fun drawEntry(c: Canvas, r: RectF, e: Entry, on: Boolean) {
        val y = r.centerY()
        if (e.press == null) {
            if (e.name.isEmpty()) look.rule(c, r.left + 10 * dp, y, r.right - 10 * dp, y)
            else look.text(c, r.left + 10 * dp, y, r.width() - 20 * dp, e.name, 19f, look.accentLine, true)
            return
        }
        if (on) {
            look.fill(c, r, look.raised, 7f)
            look.frame(c, r, look.accentLine, 2f, 7f)
        }
        var x = r.left + 12 * dp
        e.icon?.let {
            look.icon(c, it, x + 10 * dp, y, 21f, if (e.on) look.accentLine else look.muted)
            x += 34 * dp
        }
        look.text(c, x, y, r.right - x - 34 * dp, e.name, 17f, look.text, on)
        if (e.more) look.icon(c, Icon.RIGHT, r.right - 16 * dp, y, 20f, look.muted)
    }

    private fun drawRow(c: Canvas, r: RectF, n: Int, on: Boolean) {
        val s = settings
        if (s != null) return drawSetting(c, r, s.getOrNull(n) ?: return, on)
        val focus = on && list.isFocused
        if (n in headings) {
            val row = row(n) ?: return
            val y = r.bottom - 17 * dp
            val end = r.left + 8 * dp + look.text(c, r.left + 8 * dp, y, r.width() - 16 * dp, row.title, 18f, look.accentLine, true)
            return look.rule(c, end + 12 * dp, y, r.right - 12 * dp, y)
        }
        if (covers) return drawCover(c, r, row(n), on, focus)
        if (on) look.fill(c, r, look.raised, 9f)
        if (focus) look.frame(c, r, look.accentLine, 2f, 9f)
        val row = row(n) ?: return
        val y = r.centerY()
        var x = r.left + 10 * dp
        if (row.number.isNotEmpty() || !row.framed) {
            look.textEnd(c, x + 34 * dp, y, row.number, 15f, look.muted)
            x += 46 * dp
        }
        if (row.framed) {
            box.set(x, y - 20 * dp, x + 62 * dp, y + 20 * dp)
            picture(c, box, row)
            x += 76 * dp
        }
        var right = r.right - 14 * dp
        if (row.star) {
            look.icon(c, Icon.STAR_FULL, right - 9 * dp, y, 18f, look.accentLine)
            right -= 32 * dp
        }
        val below = row.text.isNotEmpty()
        val up = if (below) y - (if (row.part >= 0) 14 else 10) * dp else if (row.part >= 0) y - 5 * dp else y
        val end = if (row.new) "New" else row.end
        val taken = look.textEnd(c, right, up, end, 14f, if (row.new) look.alert else look.muted)
        val room = right - x - (if (taken > 0) taken + 14 * dp else 0f)
        val wide = look.text(c, x, up, if (row.beside.isEmpty()) room else room * 0.8f, row.title, 17f, look.text, true)
        if (row.beside.isNotEmpty()) look.text(c, x + wide + 12 * dp, up, room - wide - 12 * dp, row.beside, 14f, look.muted)
        if (below) look.text(c, x, up + 21 * dp, right - x, row.text, 14f, look.muted)
        if (row.part >= 0) look.progress(c, x, if (below) up + 34 * dp else y + 13 * dp, right, row.part, if (on) look.accentLine else look.muted)
    }

    private val box = RectF()

    /** The cover or logo inside a frame, or the first letter of the title while there is none. */
    private fun picture(c: Canvas, r: RectF, row: Row) {
        val image = images.get(row.logo)
        if (image == null) {
            look.fill(c, r, look.raised.let { if (it == look.bg) look.line else it }, 6f)
            val letter = row.title.firstOrNull { it.isLetterOrDigit() }?.uppercase() ?: ""
            return look.textMiddle(c, r.centerX(), r.centerY(), letter, minOf(r.width(), r.height()) / dp * 0.5f, look.muted)
        }
        val k = minOf(r.width() / image.width, r.height() / image.height)
        val (w, h) = image.width * k / 2 to image.height * k / 2
        fit.set(r.centerX() - w, r.centerY() - h, r.centerX() + w, r.centerY() + h)
        c.drawBitmap(image, null, fit, smooth)
    }

    private val fit = RectF()
    private val smooth = android.graphics.Paint(android.graphics.Paint.FILTER_BITMAP_FLAG)

    private fun drawCover(c: Canvas, r: RectF, row: Row?, on: Boolean, focus: Boolean) {
        row ?: return
        val bottom = r.bottom - 46 * dp
        box.set(r.left + 4 * dp, r.top + 4 * dp, r.right - 4 * dp, bottom - 2 * dp)
        picture(c, box, row)
        box.set(r.left, r.top, r.right, bottom + 2 * dp)
        if (on) look.frame(c, box, if (focus) look.accentLine else look.muted, if (focus) 3f else 1f, 8f)
        if (row.star) {
            box.set(r.right - 34 * dp, r.top + 8 * dp, r.right - 8 * dp, r.top + 34 * dp)
            look.fill(c, box, look.bg, 13f)
            look.icon(c, Icon.STAR_FULL, box.centerX(), box.centerY(), 17f, look.accentLine)
        }
        if (row.part >= 0) look.progress(c, r.left + 4 * dp, bottom + 5 * dp, r.right - 4 * dp, row.part, look.accentLine)
        // The year stands below the title, unless there is something more important to say.
        val year = YEAR.find(row.title)
        val name = if (year != null && year.range.first > 0) row.title.substring(0, year.range.first) else row.title
        val note = if (row.new) "New" else row.end.ifEmpty { year?.groupValues?.get(1) ?: "" }
        look.text(c, r.left + 4 * dp, bottom + 18 * dp, r.width() - 8 * dp, name, 14f, look.text, true)
        look.text(c, r.left + 4 * dp, bottom + 36 * dp, r.width() - 8 * dp, note, 12.5f, if (row.new) look.alert else look.muted)
    }

    private fun drawSetting(c: Canvas, r: RectF, s: Pair<String, String>, on: Boolean) {
        val y = r.centerY()
        if (s.first.isEmpty()) {
            look.text(c, r.left + 14 * dp, y, r.width() - 28 * dp, s.second, 14f, look.muted)
            return
        }
        if (on) look.fill(c, r, look.raised, 9f)
        if (on && list.isFocused) look.frame(c, r, look.accentLine, 2f, 9f)
        val taken = look.textEnd(c, r.right - 16 * dp, y, s.second, 16f, look.accentLine)
        look.text(c, r.left + 14 * dp, y, r.width() - 44 * dp - taken, s.first, 17f, look.text, on)
    }

    private fun drawStatus(c: Canvas, w: Float, y: Float) {
        val clock = SimpleDateFormat("HH:mm", Locale.ROOT).format(Date())
        var right = w - 4 * dp
        right -= look.textEnd(c, right, y, clock, 15f, look.text, true) + 20 * dp
        right -= look.textEnd(c, right, y, said[2], 13.5f, look.muted) + 20 * dp
        val left = 16 * dp
        val taken = if (settings != null) 0f else look.text(c, left, y, right - left, said[0], 13.5f, look.muted) + 20 * dp
        look.text(c, left + taken, y, right - left - taken, if (refreshing) "Refreshing the playlist…" else said[1], 13.5f, look.text)
    }

    private companion object {
        /** The height of a row. */
        const val ROW = 60f
        /** At the end of a title: "(2024)" */
        val YEAR = Regex("\\s*[(\\[]((?:19|20)\\d\\d)[)\\]]\\s*$")
    }
}
