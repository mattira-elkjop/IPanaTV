package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.app.Activity
import android.app.ActivityManager
import android.app.Application
import android.app.ApplicationExitInfo
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Build
import android.os.Bundle
import android.os.Debug
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.InputType
import android.view.Gravity
import android.view.KeyEvent
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import android.widget.BaseAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.ProgressBar
import android.widget.TextView
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors

class App : Application()

private const val BACK = 0xFF14161A.toInt()
private const val TEXT = 0xFFF3F3F4.toInt()
private const val MUTED = 0xFFA0A1A3.toInt()

/** The trial: opens a playlist, plays a title with either engine, and shows how that went. */
@SuppressLint("SetTextI18n")
class MainActivity : Activity() {
    private val main = Handler(Looper.getMainLooper())
    private val work = Executors.newSingleThreadExecutor()
    private var section = 0
    private var count = 0
    private var groups = listOf<Triple<Int, String, String>>()
    private lateinit var status: TextView
    private lateinit var titles: Rows
    private lateinit var categories: Rows
    private lateinit var titleList: ListView
    private lateinit var page: View

    private var player: FrameLayout? = null
    private lateinit var info: TextView
    private var engine: Engine? = null
    private var vlc = false
    /** Why the engine was changed by itself. */
    private var changed = ""
    /** Engines whose connection is not closed yet. */
    private var ending = listOf<Engine>()
    private var turn = 0
    private var row = 0

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        message("Opening…")
        later({ Core.start(filesDir.path, Safe::class.java) }) { there ->
            if (there) open("Opening the playlist…") { Core.load(false) } else login("")
        }
    }

    /** Does something slow beside the screen. */
    private fun <T> later(slow: () -> T, then: (T) -> Unit) = work.execute {
        val result = slow()
        main.post { if (!isDestroyed) then(result) }
    }

    private fun dp(n: Int) = (n * resources.displayMetrics.density).toInt()

    private fun label(text: String, size: Float = 16f, color: Int = TEXT) = TextView(this).apply {
        this.text = text
        textSize = size
        setTextColor(color)
    }

    private fun column() = LinearLayout(this).apply {
        setBackgroundColor(BACK)
        orientation = LinearLayout.VERTICAL
        setPadding(dp(32), dp(20), dp(32), dp(12))
    }

    /** Shows that something is going on, and for how long. */
    private fun message(text: String) {
        getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(window.decorView.windowToken, 0)
        val start = SystemClock.elapsedRealtime()
        val said = label(text, 20f).apply { gravity = Gravity.CENTER }
        val tick = object : Runnable {
            override fun run() {
                val s = (SystemClock.elapsedRealtime() - start) / 1000
                if (s > 0) said.text = "$text $s s"
                if (said.isAttachedToWindow || s == 0L) main.postDelayed(this, 1000)
            }
        }
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setBackgroundColor(BACK)
            addView(ProgressBar(this@MainActivity), LinearLayout.LayoutParams(dp(48), dp(48)).apply { bottomMargin = dp(16) })
            addView(said, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        })
        main.post(tick)
    }

    /** Why Android closed the app before, newest first. Only shown here, never sent. */
    private fun closed(): String {
        if (Build.VERSION.SDK_INT < 30) return ""
        val all = getSystemService(ActivityManager::class.java).getHistoricalProcessExitReasons(packageName, 0, 0)
        return all.mapNotNull {
            val why = when (it.reason) {
                ApplicationExitInfo.REASON_ANR -> "did not answer"
                ApplicationExitInfo.REASON_CRASH -> "error in the app"
                ApplicationExitInfo.REASON_CRASH_NATIVE -> "error in an engine or the core"
                ApplicationExitInfo.REASON_LOW_MEMORY -> "device short of memory"
                ApplicationExitInfo.REASON_SIGNALED -> "ended by signal ${it.status}"
                ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> "used too much"
                else -> return@mapNotNull null
            }
            "${SimpleDateFormat("d.M. HH:mm", Locale.ROOT).format(Date(it.timestamp))} $why, ${it.pss / 1024} MB"
        }.take(3).joinToString(" · ")
    }

    private fun memory(): String {
        val m = Debug.MemoryInfo()
        Debug.getMemoryInfo(m)
        return "${m.totalPss / 1024} MB memory"
    }

    // The login

    private fun login(problem: String) {
        val page = column()
        page.addView(label("Your playlist", 24f))
        page.addView(label("IPanaTV is only a player and has no channels of its own. Your playlist is saved encrypted on this device, and sent only to its own server.", 14f, MUTED))
        fun field(hint: String, type: Int) = EditText(this).apply {
            this.hint = hint
            inputType = InputType.TYPE_CLASS_TEXT or type
            setSingleLine()
            page.addView(this, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        }
        val link = field("Playlist link, or the server's address", InputType.TYPE_TEXT_VARIATION_URI)
        val user = field("Username (not needed with a playlist link)", InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD)
        val password = field("Password (not needed with a playlist link)", InputType.TYPE_TEXT_VARIATION_PASSWORD)
        page.addView(Button(this).apply {
            text = "Open"
            setOnClickListener {
                val (l, u, p) = listOf(link, user, password).map { it.text.toString() }
                open { Core.add(l, u, p) }
            }
        }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        if (problem.isNotEmpty()) page.addView(label(problem, 16f, 0xFFFF7A5C.toInt()))
        setContentView(page)
        link.requestFocus()
    }

    private fun open(text: String = "Fetching the playlist…", get: () -> String) {
        message(text)
        later(get) { problem -> if (problem.isEmpty()) lists() else login(problem) }
    }

    // The lists

    /** Rows that are only made when they come on screen, however long the list. */
    private inner class Rows(val size: () -> Int, val left: (Int) -> String, val right: (Int) -> String = { "" }) : BaseAdapter() {
        override fun getCount() = size()
        override fun getItem(n: Int) = n
        override fun getItemId(n: Int) = n.toLong()
        override fun getView(n: Int, old: View?, parent: ViewGroup): View {
            val row = old as LinearLayout? ?: LinearLayout(this@MainActivity).apply {
                gravity = Gravity.CENTER_VERTICAL
                minimumHeight = dp(44)
                setPadding(dp(12), 0, dp(12), 0)
                addView(label("").apply { setSingleLine() }, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
                addView(label("", 13f, MUTED))
            }
            (row.getChildAt(0) as TextView).text = left(n)
            (row.getChildAt(1) as TextView).text = right(n)
            return row
        }
    }

    private fun list(rows: Rows, choose: (Int) -> Unit) = ListView(this).apply {
        adapter = rows
        divider = null
        isVerticalScrollBarEnabled = false
        selector = StateListDrawable().apply { addState(intArrayOf(), ColorDrawable(0x55FFC24A)) }
        setOnItemClickListener { _, _, n, _ -> choose(n) }
    }

    private fun lists() {
        val page = column()
        val top = LinearLayout(this)
        listOf("Live TV", "Movies", "Series").forEachIndexed { n, name ->
            top.addView(Button(this).apply {
                text = name
                setOnClickListener { section(n) }
            })
        }
        top.addView(Button(this).apply {
            text = "Refresh"
            setOnClickListener { open { Core.load(true) } }
        })
        page.addView(top)
        categories = Rows({ groups.size }, { groups[it].second }, { groups[it].third })
        titles = Rows({ count }, { Core.title(it) })
        titleList = list(titles) { play(it) }
        val both = LinearLayout(this)
        both.addView(list(categories) { show(groups[it].first) }, LinearLayout.LayoutParams(0, MATCH_PARENT, 1f))
        both.addView(titleList, LinearLayout.LayoutParams(0, MATCH_PARENT, 2f))
        page.addView(both, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        status = label("", 14f, MUTED)
        page.addView(status)
        runCatching { closed() }.getOrDefault("").let { if (it.isNotEmpty()) page.addView(label("Closed by Android: $it", 14f, MUTED)) }
        setContentView(page)
        this.page = page
        status.text = "Making the lists…"
        section(section)
        titleList.requestFocus()
    }

    private fun section(n: Int) {
        section = n
        later({ Core.groups(n) }) { all ->
            groups = listOf(Triple(-1, "All", "")) + all.map { it.split('\t').let { (n, name, count) -> Triple(n.toInt(), name.ifEmpty { "Other" }, count) } }
            categories.notifyDataSetChanged()
            show(-1)
        }
    }

    private fun show(group: Int) {
        val start = SystemClock.elapsedRealtime()
        later({ Core.show(section, group, "") to Core.took() }) { (n, took) ->
            count = n
            titles.notifyDataSetChanged()
            titleList.setSelection(0)
            status.text = "$n titles in ${SystemClock.elapsedRealtime() - start} ms · $took · ${memory()} · ${Build.MODEL}, Android ${Build.VERSION.RELEASE}, ${Build.SUPPORTED_ABIS.first()}"
        }
    }

    // Playing

    private fun play(n: Int) {
        row = n
        if (changed.isNotEmpty()) vlc = false
        changed = ""
        if (player == null) {
            info = label("", 15f).apply {
                setBackgroundColor(0xC014161A.toInt())
                setPadding(dp(16), dp(10), dp(16), dp(10))
            }
            player = FrameLayout(this).apply {
                setBackgroundColor(Color.BLACK)
                addView(info, FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT, Gravity.BOTTOM or Gravity.START).apply { setMargins(dp(32), 0, dp(32), dp(20)) })
                isFocusable = true
                isFocusableInTouchMode = true
                addOnLayoutChangeListener { _, l, t, r, b, _, _, _, _ -> engine?.size(r - l, b - t) }
                setOnClickListener { other() }
                addContentView(this, ViewGroup.LayoutParams(MATCH_PARENT, MATCH_PARENT))
                requestFocus()
            }
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
        begin()
    }

    /** Ends what plays. Its picture goes when its connection has. */
    private fun end() {
        main.removeCallbacks(tell)
        val e = engine ?: return
        val view = surface
        engine = null
        surface = null
        ending += e
        e.stop {
            ending -= e
            (view?.parent as ViewGroup?)?.let {
                it.removeView(view)
                if (it !== player) (it.parent as ViewGroup?)?.removeView(it)
            }
            if (ending.isEmpty()) next()
        }
    }

    private var surface: SurfaceView? = null
    /** What to do when the earlier streams have ended. */
    private var then: (() -> Unit)? = null

    private fun next() {
        val go = then
        then = null
        go?.invoke()
    }

    private fun begin() {
        // Many providers allow one connection: the earlier one ends first. One that does not end
        // is not waited for long.
        val mine = ++turn
        end()
        info.text = "${Core.title(row)}\nConnecting…"
        then = start@{
            val frame = player ?: return@start
            // Each has its own, because the earlier one can still hold on to its view.
            val view = SurfaceView(this)
            frame.addView(view, 0, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT, Gravity.CENTER))
            surface = view
            val link = Core.link(row)
            engine = (if (vlc) Vlc(this, view, link) else Media3(this, view, link)).also {
                if (frame.width > 0) it.size(frame.width, frame.height)
            }
            main.post(tell)
        }
        if (ending.isEmpty()) next() else main.postDelayed({ if (mine == turn) next() }, 3000)
    }

    private fun other() {
        vlc = !vlc
        changed = ""
        begin()
    }

    private var slow = 0
    private val tell = object : Runnable {
        override fun run() {
            val e = engine ?: return
            // What Media3 can't play, VLC often can.
            if (e is Media3 && e.first == 0L && "could not" in e.problem && changed.isEmpty()) {
                changed = "Media3 ${e.problem}, so VLC tries\n"
                vlc = true
                begin()
                return
            }
            // Memory is slow to measure, so not each time.
            if (slow++ % 20 == 0 || used.isEmpty()) used = memory()
            val going = when {
                e.first > 0 -> "first picture after ${e.first / 100 / 10.0} s"
                e.problem.isNotEmpty() -> "no picture"
                e.waited > 15_000 -> "the provider has not answered for ${e.waited / 1000} s"
                else -> "connecting… ${e.waited / 1000} s"
            }
            info.text = "${Core.title(row)}\n$changed${e.name}: $going" + (if (e.problem.isEmpty()) "" else " · ${e.problem}") +
                "\n${e.state()} · $used\nOK: other engine · Up and down: other title · Back: list"
            main.postDelayed(this, if (e.first == 0L) 100 else 500)
        }
    }
    private var used = ""

    private fun close() {
        turn++
        then = null
        val frame = player
        player = null
        end()
        // The list covers the picture until that has ended: VLC must not lose its view before.
        page.bringToFront()
        if (ending.isEmpty()) (frame?.parent as ViewGroup?)?.removeView(frame)
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        titleList.setSelection(row)
        titleList.requestFocus()
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (player == null) return super.dispatchKeyEvent(event)
        val step = when (event.keyCode) {
            KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_CHANNEL_UP -> -1
            KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_CHANNEL_DOWN -> 1
            KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER -> 0
            KeyEvent.KEYCODE_BACK -> 2
            else -> return super.dispatchKeyEvent(event)
        }
        if (event.action == KeyEvent.ACTION_UP) when (step) {
            0 -> other()
            2 -> close()
            else -> if (row + step in 0 until count) play(row + step)
        }
        return true
    }

    override fun onStop() {
        super.onStop()
        if (player != null) close()
        // The view goes soon, which VLC must not notice while it draws. Android allows five seconds.
        ending.forEach { it.await(1000) }
    }
}
