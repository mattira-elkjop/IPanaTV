package io.github.mattira_elkjop.ipanatv

import android.annotation.SuppressLint
import android.app.Activity
import android.app.ActivityManager
import android.app.Application
import android.app.ApplicationExitInfo
import android.content.Intent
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
import io.github.mattira_elkjop.ipanatv.samsung.Room
import io.github.mattira_elkjop.ipanatv.samsung.SamsungPage
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

class App : Application()

/** The places in the rail at the left. The core knows all but the last. */
private val PLACES = listOf(Icon.SEARCH to "Search", Icon.LIVE to "Live", Icon.MOVIES to "Movies", Icon.SERIES to "Series", Icon.RECORDINGS to "Recordings", Icon.SETTINGS to "Settings")
private const val SEARCH = 0
private const val LIVE = 1
private const val MOVIES = 2
private const val RECORDINGS = 4
private const val TELLS = 31
private const val SETTINGS = 5
/** The width of the places at the left, which are only in sight while they are used. */
private const val RAIL = 90

class MainActivity : Activity(), Around {
    private val main = Handler(Looper.getMainLooper())
    /** The core works here, one thing after the other. */
    private val work = Executors.newSingleThreadExecutor()
    /** And fetches beside that, so that the lists and the watch history never wait for a provider. */
    private val net = Executors.newSingleThreadExecutor()
    private val dp get() = resources.displayMetrics.density * size
    private lateinit var look: Look
    private lateinit var images: Images
    private lateinit var root: FrameLayout
    private lateinit var updates: Updates

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        root = FrameLayout(this)
        setContentView(root)
        // The picture above the lists is as high as its width asks for.
        root.addOnLayoutChangeListener { _, l, _, r, _, ol, _, or, _ -> if (r - l != or - ol) root.post { player?.let { if (narrow && it.small && !windowed) place(it, true) } } }
        root.setOnApplyWindowInsetsListener { _, all -> edges = edges(all); edged(); all }
        images = Images(File(cacheDir, "images")) { if (built) list.invalidate() }
        updates = Updates(this) { updated() }
        look = Look(intArrayOf(0x14161A, 0x1C1E22, 0x292B2F, 0x3A3B3F, 0xF3F3F4, 0x95969A, 0xFFC24A, 0xFFC24A, 0, 0xFF7A5C, 0xFFC24A, 0, 0, 0x9A9BA0).map { it or (0xFF shl 24) }.toIntArray(), dp)
        start()
    }

    private fun start() {
        message("Opening…")
        later({ Core.isPhone(!television); Core.start(filesDir.path, Safe::class.java).also { Core.country(country()); keepIn(); look = coloured(Core.colours()) } }) { there ->
            when (there) {
                0 -> login()
                1 -> locked { open("Opening the playlist…") { Core.load("") } }
                else -> message("Your saved data can't be opened right now. Nothing is lost. Close and reopen the app, or restart the device.", false)
            }
        }
    }

    /** Where the device is, as far as its time zone tells. That needs no permission and asks nobody. */
    private fun country(): String {
        val there = try { android.icu.util.TimeZone.getRegion(java.util.TimeZone.getDefault().id) } catch (_: IllegalArgumentException) { "" }
        // UTC, for example, belongs to the whole world, which is 001.
        return there.takeIf { it.length == 2 } ?: Locale.getDefault().country
    }

    /** Tells the core where recordings can be kept: on this device, and on each drive that Android lets
     *  apps write to. That needs no permission, because each app has a folder of its own there. */
    private fun keepIn() {
        val storage = getSystemService(android.os.storage.StorageManager::class.java)
        val all = getExternalFilesDirs(null).filterNotNull().mapIndexed { n, dir ->
            val name = if (n == 0) "This device" else runCatching { storage.getStorageVolume(dir)?.getDescription(this) }.getOrNull() ?: "USB drive"
            listOf(name, File(dir, "Recordings").path)
        }
        Core.recordPlaces(all.flatten().toTypedArray())
    }

    /** Does something slow beside the screen. */
    private fun <T> later(slow: () -> T, then: (T) -> Unit) = work.execute {
        val result = slow()
        main.post { if (!isDestroyed) then(result) }
    }

    /** The colours and the size that the user has chosen. */
    private fun coloured(all: IntArray): Look {
        touch = when (all[12]) { 1 -> false; 2 -> true; else -> !television }
        size = scaled(all)
        return Look(all, dp)
    }

    /** The usual size is made for a TV across the room. A finger needs somewhat more. */
    private fun scaled(all: IntArray) = all[11] / (if (touch) 85f else 100f)
    /** They look different by now, because of a choice in the settings or on another device. */
    private fun differs(all: IntArray) = all[0] != look.bg || all[5] != look.muted || all[6] != look.accent || all[13] != look.soft || scaled(all) != size || (all[12] == 2 || all[12] == 0 && !television) != touch

    private val television by lazy { isTelevision }

    // Phones and tablets

    /** One column, as on a phone that is held upright. As it was when the lists were made. */
    private var narrow = false
    private val upright get() = touch && resources.configuration.screenWidthDp < 600
    private val phone get() = resources.configuration.smallestScreenWidthDp < 600
    /** What the bars of the system, the camera and the keyboard take from the screen. */
    private var edges = intArrayOf(0, 0, 0, 0)
    /** The picture is in a small window over other apps, and was in the small box before that. */
    private var windowed = false
    private var boxed = false

    @Suppress("DEPRECATION")
    private fun edges(all: android.view.WindowInsets) = if (Build.VERSION.SDK_INT >= 30) {
        val i = all.getInsets(android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.displayCutout() or android.view.WindowInsets.Type.ime())
        intArrayOf(i.left, i.top, i.right, i.bottom)
    } else intArrayOf(all.systemWindowInsetLeft, all.systemWindowInsetTop, all.systemWindowInsetRight, all.systemWindowInsetBottom)

    /** The lists keep off the edges, and the picture has the whole screen. */
    private fun edged() {
        val e = if (!touch || watching || windowed) intArrayOf(0, 0, 0, 0) else edges
        if (root.paddingLeft != e[0] || root.paddingTop != e[1] || root.paddingRight != e[2] || root.paddingBottom != e[3]) root.setPadding(e[0], e[1], e[2], e[3])
    }

    private fun handheld() {
        if (!touch) return
        if (Build.VERSION.SDK_INT >= 28) window.attributes = window.attributes.apply { layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES }
        @Suppress("DEPRECATION")
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
    }

    /** The picture takes the whole screen of a phone or tablet, or gives it back. */
    @Suppress("DEPRECATION")
    private fun whole(on: Boolean) {
        edged()
        if (!touch || windowed) return
        requestedOrientation = if (on && phone) android.content.pm.ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE else android.content.pm.ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        if (Build.VERSION.SDK_INT >= 30) window.insetsController?.run {
            systemBarsBehavior = android.view.WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            if (on) hide(android.view.WindowInsets.Type.systemBars()) else show(android.view.WindowInsets.Type.systemBars())
        } else window.decorView.systemUiVisibility = if (!on) 0 else View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
            View.SYSTEM_UI_FLAG_LAYOUT_STABLE or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
        // The screen turns back a moment later, or does not.
        if (!on) main.postDelayed({ turned() }, 600)
    }

    override fun onConfigurationChanged(now: android.content.res.Configuration) {
        super.onConfigurationChanged(now)
        // A phone that is turned while the picture is above the lists wants it larger.
        if (touch && built && !windowed && phone && narrow && !upright && player?.small == true) toFront() else turned()
    }

    /** Makes the lists anew if they no longer suit how the device is held. */
    private fun turned() {
        if (!touch || !built || windowed || watching || samsung.busy || androids.busy || google?.isAttachedToWindow == true || narrow == upright) return
        val (view, open, at) = Triple(player, settings != null, here)
        arrange()
        if (view != null) place(view, true)
        if (open) openSettings(at)
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        val view = player ?: return
        if (!touch || choosing || !view.running || !packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_PICTURE_IN_PICTURE)) return
        toWindow()
    }

    override fun toWindow() {
        val view = player ?: return
        val shape = view.ratio.coerceIn(0.45f, 2.3f)
        runCatching { enterPictureInPictureMode(android.app.PictureInPictureParams.Builder().setAspectRatio(android.util.Rational((shape * 1000).toInt(), 1000)).build()) }
    }

    override fun onPictureInPictureModeChanged(on: Boolean, now: android.content.res.Configuration) {
        super.onPictureInPictureModeChanged(on, now)
        val view = player
        if (on) {
            windowed = true
            closeMenu()
            boxed = view?.small == true
            view?.quiet = true
            if (boxed) view?.let { place(it, false) }
            edged()
        } else {
            windowed = false
            view?.quiet = false
            if (view != null && boxed) place(view, true) else whole(view != null)
        }
    }

    /** The categories lie over the list, on a phone. */
    private fun pick(on: Boolean) {
        if (!narrow) return
        if (!on && sideSearch.text.isNotEmpty() && settings == null) { hush(); sideSearch.setText("") }
        sideColumn.visibility = if (on) View.VISIBLE else View.GONE
        body.visibility = if (on) View.INVISIBLE else View.VISIBLE
        if (on) side.requestFocus() else list.requestFocus()
        named()
    }
    private val picking get() = narrow && sideColumn.visibility == View.VISIBLE

    /** What stands at the top of the one column. */
    private fun named() {
        if (!narrow) return
        head.text = when {
            settings != null -> if (picking) "Settings" else "‹  " + (pages.getOrNull(page)?.first ?: "Settings")
            series.isNotEmpty() -> "‹  $series"
            places[0] == SEARCH -> "Search"
            finding -> PLACES[places[0]].second
            else -> (allSides.getOrNull(beside)?.name ?: PLACES[places[0]].second) + if (picking) "  ▴" else "  ▾"
        }
    }

    private fun headed() {
        when {
            settings != null -> if (!picking) pick(true)
            series.isNotEmpty() -> goBack()
            finding -> find(false)
            places[0] != SEARCH -> pick(!picking)
        }
    }

    // Searching in the place that is open, and among its categories

    /** Opens or closes the field for titles in this place. */
    private fun find(on: Boolean) {
        finding = on
        if (on) {
            if (narrow) pick(false)
            search.visibility = View.VISIBLE
            search.hint = "Search ${PLACES[places[0]].second.lowercase().let { if (it == "live") "live TV" else it }}"
            search.requestFocus()
            getSystemService(InputMethodManager::class.java).showSoftInput(search, 0)
            named()
            lens.invalidate()
        } else {
            waiting = null
            hush()
            update { Core.findHere(""); 0 }
        }
    }

    private fun hush() = getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(window.decorView.windowToken, 0)

    private var beside = 0

    /** Shows the categories, or those with the words above them. */
    private fun sided(all: List<Side>, at: Int) {
        allSides = all
        beside = at
        val words = if (series.isEmpty()) sideSearch.text.trim().toString() else ""
        if (words.isEmpty()) return fillSides(null)
        later({ Core.sideWith(words) }) { if (built && settings == null) fillSides(it.split(',').mapNotNull(String::toIntOrNull)) }
    }

    private fun fillSides(which: List<Int>?) {
        some = which
        sides = which?.mapNotNull(allSides::getOrNull) ?: allSides
        // Whoever is on the way to another category goes on from there.
        side.fill(sides.size, if (!touch && waiting != null && side.isFocused) side.at else (which?.indexOf(beside) ?: beside).coerceAtLeast(0))
    }

    /** Its number for the core. */
    private fun real(n: Int) = some?.getOrNull(n) ?: n

    /** A magnifying glass beside the name of the place. */
    private fun lensButton() = object : View(this) {
        override fun onDraw(c: Canvas) = look.icon(c, Icon.SEARCH, width / 2f, height / 2f, 23f, if (finding) look.accentLine else look.text)
    }.apply {
        contentDescription = "Search here"
        visibility = View.GONE
        setOnClickListener { find(!finding) }
    }

    private fun px(n: Int) = (n * dp).toInt()

    // Pages of their own: what goes on, and the login

    private fun label(text: String, size: Float, color: Int = look.text) = TextView(this).apply {
        this.text = text
        setTextSize(TypedValue.COMPLEX_UNIT_PX, size * dp)
        setTextColor(color)
    }

    private fun page(view: View) {
        guest = false
        getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(window.decorView.windowToken, 0)
        built = false
        closeMenu()
        // A picture that plays goes on when a phone is turned.
        for (n in root.childCount - 1 downTo 0) if (root.getChildAt(n) !== player) root.removeViewAt(n)
        root.setBackgroundColor(look.bg)
        handheld()
        if (touch) {
            val dark = android.graphics.Color.luminance(look.bg) < 0.5f
            @Suppress("DEPRECATION")
            if (Build.VERSION.SDK_INT >= 30) window.insetsController?.setSystemBarsAppearance(if (dark) 0 else LIGHT, LIGHT)
        }
        root.addView(view, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        player?.bringToFront()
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

    /** A field to type in. */
    private fun field(hint: String, type: Int, typed: String = "") = EditText(this).apply {
        this.hint = hint
        setText(typed)
        // Before the type, or it would show what a password hides.
        setSingleLine()
        inputType = type
        // Fields for passwords have another one by themselves.
        typeface = android.graphics.Typeface.DEFAULT
        setTextSize(TypedValue.COMPLEX_UNIT_PX, 17f * dp)
        setTextColor(look.text)
        setHintTextColor(look.muted)
        setPadding(px(14), px(9), px(14), px(9))
        background = box(look.panel, look.line)
        setOnFocusChangeListener { _, on -> background = box(look.panel, if (on) look.accentLine else look.line) }
    }

    private fun button(name: String, main: Boolean, press: () -> Unit) = label(name, 17f, if (main) look.ink else look.text).apply {
        val color = if (main) look.accent else look.raised
        isFocusable = true
        setPadding(px(26), px(11), px(26), px(11))
        background = box(color, color)
        setOnFocusChangeListener { _, on -> background = box(color, if (on) (if (main) look.text else look.accentLine) else color) }
        setOnClickListener { press() }
    }

    // Typing on a phone

    /** A code that a phone's camera reads. */
    private fun qr(code: IntArray, side: Int): android.graphics.drawable.Drawable {
        val n = Math.sqrt(code.size.toDouble()).toInt()
        val all = n + 8
        val image = android.graphics.Bitmap.createBitmap(all, all, android.graphics.Bitmap.Config.ARGB_8888)
        image.eraseColor(android.graphics.Color.WHITE)
        for (i in code.indices) if (code[i] == 1) image.setPixel(i % n + 4, i / n + 4, android.graphics.Color.BLACK)
        // Whole dots of the screen for each, so that they stay sharp.
        val whole = image.let { val k = maxOf(1, side / all); android.graphics.Bitmap.createScaledBitmap(it, all * k, all * k, false) }
        return android.graphics.drawable.BitmapDrawable(resources, whole)
    }

    private val phoneOver = Runnable { work.execute { Core.phoneClose() } }

    /** Offers to type on a phone what is asked for here, if this device is in a home network. The page for it
     *  is there as long as this is on the screen, and a little longer: what was wrong can be sent again.
     *  Each name begins with l for a link, s for a secret, or t for other text. */
    private fun phoneCard(title: String, text: String, names: List<String>, took: (List<String>) -> Unit) = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER_HORIZONTAL
        val side = 168
        val picture = android.widget.ImageView(context)
        addView(picture, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        val says = label("", 14f, look.muted).apply { gravity = Gravity.CENTER }
        addView(says, LinearLayout.LayoutParams(px(side + 30), WRAP_CONTENT).apply { topMargin = px(8) })
        val card = this
        val look = object : Runnable {
            override fun run() {
                net.execute {
                    val typed = Core.phoneTook()
                    main.post { if (card.isAttachedToWindow && !isDestroyed) if (typed.isNotEmpty()) took(typed.toList()) }
                }
                main.postDelayed(this, 500)
            }
        }
        addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) {
                main.removeCallbacks(phoneOver)
                later({
                    val own = Handover.own()
                    val link = if (own == null) "" else Core.phone(own, title, text, names.toTypedArray())
                    if (link.isEmpty()) null else Core.qr(link)
                }) {
                    if (it == null || it.isEmpty() || !card.isAttachedToWindow) return@later
                    picture.setImageDrawable(qr(it, px(side)))
                    says.text = "Type on your phone instead: scan this with its camera. Use the same Wi-Fi."
                    main.postDelayed(look, 500)
                }
            }

            override fun onViewDetachedFromWindow(v: View) {
                main.removeCallbacks(look)
                main.postDelayed(phoneOver, 60_000)
            }
        })
    }

    /** The page for adding a playlist is shown, when there may be none yet. */
    private var guest = false

    /** `can` tells that there is a playlist to go back to. */
    private fun login(problem: String = "", typed: List<String> = listOf("", "", "", ""), can: Boolean = false) {
        val page = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            if (touch) setPadding(px(20), px(20), px(20), px(20)) else setPadding(px(60), px(20), px(24), 0)
        }
        fun add(view: View, above: Int, width: Int = MATCH_PARENT) = page.addView(view, LinearLayout.LayoutParams(width, WRAP_CONTENT).apply { topMargin = px(above) })
        add(label("Your playlist", 26f), 0)
        add(label("IPanaTV is only a player and includes no channels. Your playlist is saved encrypted on this device and sent only to your provider.", 15f, look.muted), 4)
        fun field(hint: String, type: Int, n: Int) = field(hint, InputType.TYPE_CLASS_TEXT or type, typed[n]).also { add(it, 8) }
        val link = field("Playlist link, or the server's address", InputType.TYPE_TEXT_VARIATION_URI, 0)
        val user = field("Username, or the MAC address for a portal", InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD, 1)
        val password = field("Password (only with a username)", InputType.TYPE_TEXT_VARIATION_PASSWORD, 2)
        val guide = field("TV guide link (optional)", InputType.TYPE_TEXT_VARIATION_URI, 3)
        val open = button("Open", true) {
            val all = listOf(link, user, password, guide).map { it.text.toString() }
            message("Loading the playlist…")
            val get = { Core.add(all[0], all[1], all[2], all[3]) }
            net.execute {
                val wrong = get()
                main.post { if (!isDestroyed) if (wrong.isEmpty()) build() else login(wrong, all, can) }
            }
        }
        add(LinearLayout(this).apply {
            addView(open)
            // Saves the typing: a backup from the PC or an earlier TV has it all.
            if (!can) addView(button("Restore a backup", false) { held = null; askFor(ASK_RESTORE) }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { leftMargin = px(12) })
            if (!can && !touch) addView(button("Get it from Google Drive", false) { fromDrive() }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { leftMargin = px(12) })
        }, 14, WRAP_CONTENT)
        if (!can && touch) add(button("Get it from Google Drive", false) { fromDrive() }, 10, WRAP_CONTENT)
        if (!can) add(label("Google Drive needs Backup and sync on another device of yours, with playlist logins included.", 14f, look.muted), 8)
        if (problem.isNotEmpty()) add(label(problem, 16f, look.alert), 12)
        val fields = listOf(link, user, password, guide)
        val phone = phoneCard("Your playlist", "Type or paste what your provider gave you. A playlist link needs no username or password. For a portal, use the MAC address as the username. Empty fields stay unchanged on the TV.", listOf("lPlaylist link, or the server's address", "tUsername, or the MAC address for a portal", "sPassword", "lTV guide link (optional)")) { all ->
            all.forEachIndexed { n, t -> if (t.isNotBlank()) fields[n].setText(t.trim()) }
            if (link.text.isNotBlank()) open.performClick()
        }
        // It is a phone itself.
        if (touch) page(android.widget.ScrollView(this).apply { addView(page) })
        else page(LinearLayout(this).apply {
            addView(page, LinearLayout.LayoutParams(0, MATCH_PARENT, 1f))
            addView(phone, LinearLayout.LayoutParams(px(230), WRAP_CONTENT).apply { topMargin = px(92); rightMargin = px(36) })
        })
        guest = true
        back = if (can) ({ build() }) else null
        (if (problem.isEmpty()) link else password).requestFocus()
        // Android may have closed the app while the user was at Google's page.
        if (!can && problem.isEmpty()) later({ Core.getting() }) { if (it && guest && menu == null) signIn() }
    }

    /** Gets the playlists from what the user's other devices share. */
    private fun fromDrive() = later({ Core.getShared() }) {
        when (it) {
            1 -> signIn()
            2 -> fromThere()
            else -> hint("Not available in this version.", 5000)
        }
    }

    private fun fromThere() {
        message("Looking for your playlist…")
        fun look(): Unit = later({ Core.looked() }) { said ->
            when (said) {
                "" -> main.postDelayed({ look() }, 300)
                "ask" -> { login(); question(0) }
                else -> login(said)
            }
        }
        look()
    }

    // What the user has to type, over whatever is shown

    /** Has the core make a question ready, and asks it. */
    private fun askFor(what: Int, wrong: String = "") = later({ Core.ask(what) }) { question(if (built) here else 0, wrong) }

    /** Asks what the core wants to know, and goes on with what it says then. `at` is the row that is meant. */
    private fun question(at: Int, wrong: String = "") = later({ Question(Core.question()) }) { q ->
        if (!built && !guest) return@later
        val before = earlier ?: currentFocus
        closeMenu()
        earlier = before
        var card: View = questionCard(q, at, wrong, { handle(it, "", at) }) { closeMenu() }
        // A PIN is quick to enter with the remote.
        if (!q.digits && !touch) {
            val form = card as LinearLayout
            card = LinearLayout(this).apply {
                background = form.background
                form.background = null
                addView(form, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
                addView(phoneCard(q.title, q.text, q.names.ifEmpty { listOf((if (q.secret) "s" else "t") + q.title) }) { all ->
                    all.forEachIndexed { n, t -> if (t.isNotBlank() || q.names.isEmpty()) form.findViewById<EditText>(FIELD + n).setText(t.trim()) }
                    (form.getChildAt(form.childCount - 1)).performClick()
                }, LinearLayout.LayoutParams(px(220), WRAP_CONTENT).apply { topMargin = px(20); rightMargin = px(12); bottomMargin = px(14) })
            }
        }
        menu = FrameLayout(this).apply {
            setBackgroundColor(0xB0000000.toInt())
            isClickable = true
            addView(card, FrameLayout.LayoutParams(room(if (q.digits) 620 else 800), WRAP_CONTENT, Gravity.TOP or Gravity.CENTER_HORIZONTAL).apply { topMargin = px(20) })
        }
        root.addView(menu, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        type(card)
    }

    /** So wide, or what the screen has. */
    private fun room(n: Int) = minOf(px(n), (root.width.takeIf { it > 0 } ?: resources.displayMetrics.widthPixels) - root.paddingLeft - root.paddingRight - if (touch) px(16) else 0)

    private fun type(card: View) {
        val field = card.findViewById<EditText>(FIELD)
        field.requestFocus()
        field.post { getSystemService(InputMethodManager::class.java).showSoftInput(field, 0) }
    }

    /** At the top, because the keyboard takes the lower half of a TV. */
    private fun questionCard(q: Question, at: Int, problem: String, then: (IntArray) -> Unit, done: () -> Unit) = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(px(26), px(20), px(26), px(22))
        background = box(look.panel, look.line)
        fun add(view: View, above: Int, width: Int = MATCH_PARENT) = addView(view, LinearLayout.LayoutParams(width, WRAP_CONTENT).apply { topMargin = px(above) })
        add(label(q.title, 21f), 0)
        if (q.text.isNotEmpty()) add(label(q.text, 15f, look.muted), 6)
        val hidden = if (q.digits) InputType.TYPE_NUMBER_VARIATION_PASSWORD else InputType.TYPE_TEXT_VARIATION_PASSWORD
        val kind = if (q.digits) InputType.TYPE_CLASS_NUMBER else InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        val many = q.names.mapIndexed { n, name ->
            field(name.drop(1), if (name[0] == 's') InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD else kind or InputType.TYPE_TEXT_VARIATION_URI, q.typed.getOrElse(n) { "" }).also { it.id = FIELD + n }
        }
        val field = many.lastOrNull() ?: field("", if (q.secret) kind or hidden else kind, q.typed[0]).also { it.id = FIELD }
        val wrong = label(problem, 15f, look.alert).apply { visibility = if (problem.isEmpty()) View.GONE else View.VISIBLE }
        // Opening what is encrypted takes a few seconds on a slow device.
        val busy = Runnable { wrong.text = "One moment…"; wrong.visibility = View.VISIBLE }
        fun give() = later({ fields(Core.answer(if (many.isEmpty()) field.text.toString() else many.joinToString("\n") { it.text.toString() }, at)) }) { f ->
            main.removeCallbacks(busy)
            if (!field.isAttachedToWindow) return@later
            if (f[0].isEmpty()) {
                getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(field.windowToken, 0)
                done()
                then(intArrayOf(f[1].toInt(), f[2].toInt()))
            } else {
                wrong.text = f[0]
                wrong.visibility = View.VISIBLE
                field.selectAll()
            }
        }
        fun given() { main.postDelayed(busy, 500); give() }
        many.dropLast(1).forEach { add(it, 10) }
        field.imeOptions = android.view.inputmethod.EditorInfo.IME_ACTION_DONE or android.view.inputmethod.EditorInfo.IME_FLAG_NO_EXTRACT_UI
        field.setOnEditorActionListener { _, _, event -> if (event == null || event.action == KeyEvent.ACTION_DOWN) given(); true }
        add(field, 12)
        add(wrong, 8)
        if (q.suggested.isNotEmpty()) add(button("Suggest a password", false) {
            field.setText(q.suggested)
            field.setSelection(field.length())
        }, 12, WRAP_CONTENT)
        // The phone presses this one, so it stays the last.
        add(button("OK", true) { given() }, 12, WRAP_CONTENT)
    }

    /** Goes on once the PIN was entered, if the whole app waits for it. */
    private fun locked(then: () -> Unit) = later({ if (Core.mustUnlock()) { Core.ask(ASK_PIN); Core.question() } else "" }) { q ->
        if (q.isEmpty()) return@later then()
        val card = questionCard(Question(q), 0, "", { then() }) {}
        page(FrameLayout(this).apply { addView(card, FrameLayout.LayoutParams(room(420), WRAP_CONTENT, Gravity.TOP or Gravity.CENTER_HORIZONTAL).apply { topMargin = px(80) }) })
        back = null
        type(card)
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
                if (problem.isEmpty()) build() else login("Couldn't open the playlist: $problem", can = false)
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
    private lateinit var purpose: TextView
    private lateinit var status: View
    /** For typing the search on a phone. */
    private lateinit var phoneSlot: FrameLayout
    private lateinit var sideColumn: View
    private lateinit var details: View
    private lateinit var search: EditText
    /** Makes the chosen title a favourite, or the series that is open. */
    private lateinit var star: View
    private var loved = -1
    private lateinit var guide: Timeline
    private var places = intArrayOf(0)
    /** What stands beside the list, or the part of it that has the words typed above it. */
    private var sides = listOf<Side>()
    private var allSides = listOf<Side>()
    /** Which of all of them are shown, if not all are. */
    private var some: List<Int>? = null
    private lateinit var sideSearch: EditText
    /** Opens the field for searching in this place. */
    private lateinit var lens: View
    /** That field is open. */
    private var finding = false
    private var headings = setOf<Int>()

    // On a TV, the search that begins with what is open. It takes the place of the lists while it is there.
    private var seek: Seek? = null
    /** An open category was found by it, so Back leads to what it has found. */
    private var sought = false
    /** What looks like a field above the categories and above the titles, and what had the focus when it was opened. */
    private lateinit var askGroups: Pill
    private lateinit var askTitles: Pill
    private var asker: View? = null
    private lateinit var ticks: Ticks
    private lateinit var groups: Lines
    private lateinit var groupsHead: TextView
    private lateinit var titlesHead: TextView
    private var covers = false
    private var series = ""
    private var said = listOf("", "", "", "", "2000", "", "", "", "", "")
    /** What the chosen title is about, above the list. */
    private var about: About? = null
    private var news = 0
    private val rows = LruCache<Int, Row>(300)
    /** A page of the settings is shown in place of a list. */
    private var settings: List<Line>? = null
    /** Their pages, which stand where the categories are otherwise, and which one is open. */
    private var pages = listOf<Pair<String, List<Line>>>()
    private var page = 0

    private lateinit var columns: LinearLayout
    /** Everything beside the categories. */
    private lateinit var body: LinearLayout
    /** By touch, what can be done with the chosen title: below what is told about it. */
    private lateinit var offer: LinearLayout
    private lateinit var info: View
    /** The user has chosen a title in this list. Until then an opened series tells about itself. */
    private var picked = false
    private var shownList = ""
    private fun telling() = series.isNotEmpty() && !picked
    /** The name of what is shown and the room for the picture, in one column. */
    private lateinit var head: TextView
    private lateinit var stage: View
    /** Everything but the player and what lies over all. */
    private lateinit var lists: View

    /** Brings the places at the left into sight, or gives their room to the rest. Nothing is laid
     *  out anew for that, which slow devices would show. */
    private fun railed(on: Boolean) {
        if (touch) return
        rail.translationX = if (on) 0f else -px(RAIL + 10).toFloat()
        columns.translationX = if (on) px(RAIL).toFloat() else 0f
        // The text there makes room for the picture, which stays where it is.
        details.invalidate()
    }

    private fun build() {
        look = coloured(Core.colours())
        images.again()
        arrange()
        // Before anything is refreshed, because some providers allow one connection only.
        if (fresh) begin { background(true) } else background(true)
        main.removeCallbacks(lookForUpdate)
        // The app has long opened by then, and a channel has probably started.
        main.postDelayed(lookForUpdate, 10_000)
        main.removeCallbacks(minute)
        main.postDelayed(minute, 60_000)
        // One may have opened the app.
        main.postDelayed({ if (built) remind() }, 2000)
        followRecording()
        followPlans()
        share(3000)
    }

    /** Makes the lists, and shows them where they were left. */
    private fun arrange() {
        narrow = upright
        page(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            if (narrow) setPadding(px(8), px(4), px(8), 0) else setPadding(px(6), px(12), px(20), px(4))
            columns = LinearLayout(context)
            rail = Lines(context, 53f, 4f, ::drawPlace)
            heading = label("", 20f).apply { setPadding(px(12), 0, 0, 0); setSingleLine(); setOnClickListener { rail.requestFocus() } }
            side = Lines(context, 40f, 2f, ::drawSide)
            lens = lensButton()
            finding = false
            // The new field gets its words from the core again.
            seek = null
            sideSearch = field("Search categories").apply {
                visibility = View.GONE
                changed { if (settings == null) sided(allSides, beside) }
            }
            askGroups = Pill(context, look) { way ->
                when (way) {
                    KeyEvent.KEYCODE_DPAD_DOWN -> side.requestFocus()
                    KeyEvent.KEYCODE_DPAD_UP -> { side.end(true); side.requestFocus() }
                    KeyEvent.KEYCODE_DPAD_RIGHT -> now { if (askTitles.visibility == View.VISIBLE) askTitles.requestFocus() else into() }
                    KeyEvent.KEYCODE_DPAD_LEFT -> rail.requestFocus()
                }
                true
            }.apply { text = "Search categories"; setOnClickListener { seekFrom(true) } }
            sideColumn = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(LinearLayout(context).apply {
                    addView(heading, LinearLayout.LayoutParams(0, MATCH_PARENT, 1f))
                    if (touch && !narrow) addView(lens, LinearLayout.LayoutParams(px(46), MATCH_PARENT))
                }, LinearLayout.LayoutParams(MATCH_PARENT, if (narrow) 0 else px(38)))
                addView(sideSearch, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { bottomMargin = px(8) })
                addView(askGroups, LinearLayout.LayoutParams(MATCH_PARENT, px(36)).apply { bottomMargin = px(6) })
                addView(side, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
            }
            title = label("", 22f).apply { setPadding(px(8), 0, px(STAR + 10), 0); setSingleLine(); ellipsize = android.text.TextUtils.TruncateAt.END }
            list = Lines(context, ROW, 2f, ::drawRow)
            details = object : View(context) {
                override fun onDraw(c: Canvas) = drawDetails(c, width.toFloat())
            }.apply {
                visibility = View.GONE
                if (touch) setOnClickListener { tellAll() }
            }
            search = searchField()
            guide = Timeline(context, look, ::drawChannel).apply { visibility = View.GONE }
            phoneSlot = FrameLayout(this@MainActivity)
            empty = label("", 17f, look.muted).apply { setPadding(px(8), px(10), 0, 0); visibility = View.GONE }
            purpose = label("", 16f, look.muted).apply { setPadding(px(14), px(6), px(14), px(2)); setLines(2); ellipsize = android.text.TextUtils.TruncateAt.END; visibility = View.GONE }
            star = starButton()
            info = infoButton()
            askTitles = Pill(context, look) { way ->
                when (way) {
                    KeyEvent.KEYCODE_DPAD_DOWN -> into()
                    KeyEvent.KEYCODE_DPAD_UP -> { if (guiding) guide.end(true) else list.end(true); into() }
                    KeyEvent.KEYCODE_DPAD_RIGHT -> toStar()
                    KeyEvent.KEYCODE_DPAD_LEFT -> if (askGroups.visibility == View.VISIBLE) askGroups.requestFocus() else side.requestFocus()
                }
                true
            }.apply { setOnClickListener { seekFrom(false) } }
            ticks = Ticks(context, look) { way -> if (way == KeyEvent.KEYCODE_DPAD_UP) search.requestFocus() else now { toFound() } }.apply {
                setOnClickListener { val n = at; now { update { Core.seekTick(n); 0 } } }
            }
            groupsHead = label("Categories", 15f, look.accentLine).apply { setPadding(px(8), px(8), 0, px(4)); visibility = View.GONE }
            titlesHead = label("", 15f, look.accentLine).apply { setPadding(px(8), px(8), 0, px(6)); setSingleLine(); visibility = View.GONE }
            groups = Lines(context, 40f, 4f, ::drawGroup).apply { visibility = View.GONE }
            offer = LinearLayout(context).apply { setPadding(px(8), px(4), px(8), px(8)); visibility = View.GONE }
            head = label("", 21f).apply { setPadding(px(10), px(10), px(10), px(10)); setSingleLine(); ellipsize = android.text.TextUtils.TruncateAt.MIDDLE; setOnClickListener { headed() } }
            stage = View(context)
            body = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(title, LinearLayout.LayoutParams(MATCH_PARENT, px(38)))
                addView(askTitles, LinearLayout.LayoutParams(px(320), px(36)).apply { bottomMargin = px(6) })
                addView(search, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { bottomMargin = px(8) })
                addView(details, LinearLayout.LayoutParams(MATCH_PARENT, px(DETAILS)))
                addView(ticks, LinearLayout.LayoutParams(MATCH_PARENT, px(34)))
                addView(groupsHead, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
                addView(groups, LinearLayout.LayoutParams(MATCH_PARENT, 0))
                addView(titlesHead, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
                addView(offer, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
                addView(empty, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
                addView(phoneSlot, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { topMargin = px(18); leftMargin = px(8) })
                addView(list, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
                addView(purpose, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
                addView(guide, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
            }
            if (narrow) {
                heading.visibility = View.GONE
                sideColumn.visibility = View.GONE
                columns.addView(FrameLayout(context).apply {
                    addView(body, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
                    addView(sideColumn, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
                }, LinearLayout.LayoutParams(0, MATCH_PARENT, 1f))
                addView(stage, LinearLayout.LayoutParams(MATCH_PARENT, 0))
                addView(LinearLayout(context).apply {
                    addView(head, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
                    addView(lens, LinearLayout.LayoutParams(px(52), MATCH_PARENT))
                }, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
                addView(columns, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
                status = statusLine()
                addView(status, LinearLayout.LayoutParams(MATCH_PARENT, px(24)))
                addView(rail, LinearLayout.LayoutParams(MATCH_PARENT, px(56)))
                return@apply
            }
            columns.addView(sideColumn, LinearLayout.LayoutParams(px(226), MATCH_PARENT).apply { leftMargin = px(if (touch) RAIL else 6) })
            columns.addView(FrameLayout(context).apply {
                addView(body, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
                addView(star, FrameLayout.LayoutParams(px(STAR), px(STAR), Gravity.TOP or Gravity.END).apply { rightMargin = px(STAR + 4) })
                addView(info, FrameLayout.LayoutParams(px(STAR), px(STAR), Gravity.TOP or Gravity.END))
            }, LinearLayout.LayoutParams(0, MATCH_PARENT, 1f).apply { leftMargin = px(14) })
            addView(FrameLayout(context).apply {
                addView(columns, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
                addView(rail, FrameLayout.LayoutParams(px(84), MATCH_PARENT))
            }, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
            status = statusLine()
            addView(status, LinearLayout.LayoutParams(MATCH_PARENT, px(26)))
        })
        lists = root.getChildAt(0)
        railed(false)
        rail.setOnFocusChangeListener { _, on -> if (on) railed(true) }
        for (v in listOf(side, list, guide, search, star, info, askGroups, askTitles)) {
            val before = v.onFocusChangeListener
            v.setOnFocusChangeListener { of, on ->
                before?.onFocusChange(of, on)
                if (on) railed(false)
                if (of === list && built && settings != null) hinted()
            }
        }
        back = null
        built = true
        settings = null
        rail.skip = { it < places.size - 1 && places[it + 1] == 0 }
        rail.say = { PLACES[it].second }
        // The settings open when they are entered. What was passed on the way there stays shut.
        rail.moved = { n -> if (n == SETTINGS) waiting = null else soon { go(n, false) } }
        guide.press = { n ->
            // The channel that is in the small box already gets the whole screen.
            if (guide.start <= System.currentTimeMillis() / 1000 && plays(n)) toFront()
            else { val start = guide.start; later({ Core.pressProgramme(n, start) }) { act(it) } }
        }
        guide.hold = { openMenu(row(it), -1) }
        guide.edge = { side.requestFocus() }
        guide.moved = { strayed = player != null; status.invalidate(); tellAbout() }
        rail.press = { go(it, true) }
        rail.hold = { openMenu(null, -1) }
        rail.edge = { if (it > 0) if (rail.at == SETTINGS && settings == null) go(SETTINGS, true) else now { when { settings != null -> side.requestFocus(); places[0] == SEARCH && list.count == 0 -> search.requestFocus(); else -> side.requestFocus() } } }
        side.say = { sides.getOrNull(it)?.said ?: "" }
        list.above = above@{
            when {
                seek != null -> if (groups.visibility == View.VISIBLE) groups.requestFocus() else ticks.requestFocus()
                search.visibility == View.VISIBLE -> search.requestFocus()
                askTitles.visibility == View.VISIBLE -> askTitles.requestFocus()
                settings == null -> toStar()
                else -> return@above false
            }
            true
        }
        guide.above = { askTitles.visibility == View.VISIBLE && askTitles.requestFocus() }
        side.above = { askGroups.visibility == View.VISIBLE && askGroups.requestFocus() }
        groups.above = { ticks.requestFocus() }
        groups.below = { list.count > 0 && list.requestFocus() }
        groups.say = { n -> seek?.groups?.getOrNull(n)?.let(::Side)?.said ?: "" }
        groups.press = { n -> update({ into() }) { Core.seekOpen(n) } }
        side.moved = { n -> if (settings != null) openPage(n) else soon(if (series.isEmpty()) 250 else 0) { chooseSide(real(n), false) } }
        side.press = {
            if (settings == null) { val n = real(it); hush(); sideSearch.setText(""); chooseSide(n, true) } else { if (touch) openPage(it); list.requestFocus() }
            pick(false)
        }
        side.hold = { openMenu(null, if (settings != null) -1 else real(it)) }
        side.edge = { if (it < 0) rail.requestFocus() else now { into() } }
        // The lists get their width only after they were filled.
        list.resized = { if (covers && settings == null && list.count > 0) fillList(list.count, list.at) }
        list.skip = { settings == null && it in headings }
        list.say = { n -> settings?.getOrNull(n)?.run { "$name $value" } ?: row(n)?.run { "$number $title $beside $end" } ?: "" }
        list.press = { n -> if (settings != null) settings?.getOrNull(n)?.press?.invoke() else if (narrow && player?.small == true && plays(n)) toFront() else row(n)?.let { r -> later({ Core.press(n, r.key) }) { act(it) } } }
        list.hold = { n ->
            val more = settings?.getOrNull(n)?.more ?: ""
            if (more.isEmpty()) openMenu(if (settings == null) row(n) else null, -1) else { hint(more, 60_000); explained = hint }
        }
        list.tapped = tapped@{ n, right ->
            val r = row(n)
            // Without what is told above there is nothing to choose it for.
            if (settings != null || r?.starts != true || said[5].isEmpty() || player != null) return@tapped false
            if (!covers && right < PLAYS * dp) return@tapped false
            // Touched once more it makes room for the list again.
            if (narrow && series.isEmpty() && offer.visibility == View.VISIBLE && chosen == n) return@tapped true.also { unpick() }
            chosen = n
            moved(n)
            true
        }
        list.edge = { if (seek != null) Unit else if (it < 0) side.requestFocus() else if (settings == null) toStar() }
        list.moved = ::moved
        empty.text = "Opening…"
        empty.visibility = View.VISIBLE
        about = null
        update({ into() }) { Core.resume() }
        list.requestFocus()
    }

    private fun statusLine() = object : View(this) {
        override fun onDraw(c: Canvas) = drawStatus(c, width.toFloat(), height / 2f)
    }

    /** The lists were not shown yet, so the app may begin with the last channel. */
    private var fresh = true

    /** Starts the last channel, if the user wants the app to begin with it. */
    private fun begin(then: () -> Unit = {}) {
        fresh = false
        later({ Core.firstChannel() }) {
            if (it.isNotEmpty() && built && shows && player == null) play(it)
            then()
        }
    }
    /** What is due when the app opens has to wait for the end of a channel. */
    private var late = false

    /** Keeps the clock right, and looks whether the playlist has become old. Never during playback. */
    private val minute = object : Runnable {
        override fun run() {
            if (!built) return
            status.invalidate()
            // Programmes have ended meanwhile.
            if (!watching && settings == null && (places[0] == LIVE || places[0] == RECORDINGS)) again()
            background(false)
            share(0)
            remind()
            main.postDelayed(this, 60_000)
        }
    }

    private val lookForUpdate = object : Runnable {
        override fun run() {
            if (built && player == null && said[7].isNotEmpty() && updates.found == null) updates.check(false)
            main.postDelayed(this, 12 * 3_600_000L)
        }
    }

    /** What is due, one after the other: the playlist, the TV guide, and names of series. */
    private fun background(starting: Boolean) {
        if (player != null && !starting || refreshing) return
        refreshing = true
        val first = starting || late
        net.execute {
            // The saved guide comes first: it is there at once.
            if (starting) Core.guide(false)
            val playlist = Core.due(first)
            main.post {
                refreshing = false
                if (isDestroyed) return@post
                // With the guide the channels get their programmes beside them.
                if (starting && settings == null && !watching) update { here } else if (starting) again()
                late = first && player != null
                if (playlist && player == null) refresh(true) else guideAndNames(first)
            }
        }
    }

    private fun guideAndNames(starting: Boolean, asked: Boolean = false) {
        // What the user has asked for is made up for when nothing plays any more.
        if (player != null && asked) owed = true
        if (player != null || refreshing) return
        refreshing = true
        net.execute {
            val due = Core.guideDue(starting) || asked
            if (due) {
                main.post { fetching = "TV guide"; if (built) status.invalidate() }
                val problem = Core.guide(true)
                if (problem.isNotEmpty() && asked) Core.tell("Couldn't refresh the TV guide: $problem. The last copy is still used.")
            }
            val names = Core.findNames()
            main.post {
                refreshing = false
                fetching = ""
                if (isDestroyed || !built) return@post
                if (due) again()
                if (due && !watching && settings == null && (asked || places[0] == LIVE)) update { here }
                if (names && player == null) {
                    val (key, at) = (if (settings == null) row(here)?.key ?: "" else "") to here
                    update { Core.named(key).let { if (it < 0) at else it } }
                }
                status.invalidate()
            }
        }
    }

    /** What is fetched from the provider now. */
    private var fetching = ""

    /** The rows may say something new, though they are the same. */
    private fun again() {
        if (!built) return
        rows.evictAll()
        list.invalidate()
        if (guiding) guide.again()
        // A newer TV guide has other programmes to find.
        if (places[0] == SEARCH && series.isEmpty() && settings == null && player == null && menu == null && search.text.isNotBlank()) update { here }
        tellAbout()
    }

    /** The open category waits for the PIN. */
    private val shut get() = said[9].isNotEmpty()

    /** The channels are shown with their programmes along the time. */
    private var timed = false
    private val guiding get() = timed && settings == null && !narrow
    /** The row that is chosen now. */
    private val here get() = if (guiding) guide.at else list.at

    /** From the places or categories into the list, or whatever is shown there. */
    private fun into() {
        when {
            settings != null -> list.requestFocus()
            shut -> askFor(ASK_PIN)
            seek != null -> toFound()
            guiding -> guide.requestFocus()
            list.count > 0 -> list.requestFocus()
            places[0] == SEARCH -> search.requestFocus()
        }
    }

    /** Opens the search, with what was open as its beginning. */
    private fun seekFrom(groups: Boolean) {
        asker = currentFocus
        now {
            rest()
            val (at, key) = here to (row(here)?.key ?: "")
            if (player != null && places[0] != LIVE) closePlayer(false, false)
            update({ if (seek != null) { ticks.fill(seek!!.ticks, 0); search.requestFocus() } }) { Core.seekFrom(groups, at, key); at }
        }
    }

    private fun endSeek() {
        waiting = null
        hush()
        val back = asker
        update({ if (back?.isAttachedToWindow == true && back.visibility == View.VISIBLE) back.requestFocus() else into() }) { Core.seekEnd() }
    }

    /** From the field or the ticks to what was found. */
    private fun toFound() {
        when {
            groups.visibility == View.VISIBLE -> groups.requestFocus()
            list.count > 0 -> list.requestFocus()
            else -> ticks.requestFocus()
        }
    }

    private fun drawGroup(c: Canvas, r: RectF, n: Int, on: Boolean) {
        val s = Side(seek?.groups?.getOrNull(n) ?: return)
        look.fill(c, r, if (on && groups.isFocused) look.raised else look.panel, 8f)
        if (on && groups.isFocused) look.frame(c, r, look.accentLine, 2f, 8f)
        val taken = look.sideEnd(c, r.right - 10 * dp, r.centerY(), s)
        look.text(c, r.left + 12 * dp, r.centerY(), r.width() - 32 * dp - taken, s.name, 15.5f, look.text, on && groups.isFocused)
    }

    /** Shows the search, or what opens it. `was` is how it was before. */
    private fun sought(was: Seek?) {
        val s = seek
        fun View.shown(yes: Boolean) { visibility = if (yes) View.VISIBLE else View.GONE }
        // What has the focus must not be hidden for a moment: the focus would go elsewhere.
        ticks.shown(s != null)
        titlesHead.shown(s != null && s.heading.isNotEmpty())
        groupsHead.shown(s != null && s.groups.isNotEmpty())
        if (groups.isFocused && s != null && s.groups.isEmpty()) ticks.requestFocus()
        groups.shown(s != null && s.groups.isNotEmpty())
        askTitles.visibility = if (!touch && s == null && askTitles.text.isNotEmpty()) View.VISIBLE else View.GONE
        askGroups.visibility = askTitles.visibility
        if (s == null) return
        sideColumn.visibility = View.GONE
        title.text = "‹  ${s.name}"
        title.visibility = View.VISIBLE
        // What is being typed right now is newer than what the core has looked for.
        if (was == null && search.text.toString() != s.words) { search.setText(s.words); search.setSelection(s.words.length) }
        ticks.fill(s.ticks)
        // The small picture of a channel stays where it is.
        for (v in listOf(search, ticks)) (v.layoutParams as LinearLayout.LayoutParams).let { val room = if (player != null) px(BOX_WIDTH + 14) else 0; if (it.rightMargin != room) { it.rightMargin = room; v.layoutParams = it } }
        if (s.groups.isNotEmpty()) {
            val lines = ((s.groups.size + 3) / 4).coerceAtMost(if (list.count > 0 || s.heading.isNotEmpty()) 2 else 6)
            groups.layoutParams = groups.layoutParams.apply { height = groups.tall(lines) }
        }
        groups.fill(s.groups.size, if (found == s.words) groups.at else 0, 4)
        found = s.words
        titlesHead.text = s.heading
    }
    private var found = ""

    // The star at the top right. The arrows reach it from the end of a line, and from the first one.

    private fun starButton() = object : View(this) {
        private val r = RectF()
        override fun onDraw(c: Canvas) {
            r.set(0f, 0f, width.toFloat(), height.toFloat())
            if (isFocused) {
                look.fill(c, r, look.raised, 9f)
                look.frame(c, r, look.accentLine, 2f, 9f)
            }
            look.icon(c, if (loved == 1) Icon.STAR_FULL else Icon.STAR, r.centerX(), r.centerY(), 25f, if (loved == 1 || isFocused) look.accentLine else look.muted)
        }
        override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
            if (code == KeyEvent.KEYCODE_DPAD_RIGHT && info.visibility == View.VISIBLE) return true.also { info.requestFocus() }
            if (code == KeyEvent.KEYCODE_DPAD_LEFT && askTitles.visibility == View.VISIBLE) return true.also { askTitles.requestFocus() }
            if (code != KeyEvent.KEYCODE_DPAD_LEFT && code != KeyEvent.KEYCODE_DPAD_DOWN) return code == KeyEvent.KEYCODE_DPAD_RIGHT || code == KeyEvent.KEYCODE_DPAD_UP || super.onKeyDown(code, event)
            if (event.repeatCount == 0) into()
            return true
        }
    }.apply {
        isFocusable = true
        isFocusableInTouchMode = false
        defaultFocusHighlightEnabled = false
        visibility = View.GONE
        setOnFocusChangeListener { v, _ -> v.invalidate() }
        setOnClickListener {
            val (at, key) = list.at to (row(list.at)?.key ?: "")
            // Out of its own list the title goes, and the star with it.
            share(5000)
            update({ if (star.visibility != View.VISIBLE || list.count == 0) { if (list.count > 0) list.requestFocus() else side.requestFocus() } }) { Core.star(at, key) }
        }
    }

    private fun toStar() {
        if (star.visibility == View.VISIBLE) star.requestFocus() else if (info.visibility == View.VISIBLE) info.requestFocus()
    }

    /** The row that was touched last. */
    private var chosen = -1
    private fun unpick() {
        picked = false
        offered()
    }

    /** Opens the page with everything about what is told above the list. */
    private fun tellAll() = if (guiding) openAbout(here, "", guide.start) else openAbout(if (telling()) -1 else here, row(here)?.key ?: "", 0)

    /** Beside the star: all there is to tell about the chosen title. */
    private fun infoButton() = object : View(this) {
        private val r = RectF()
        override fun onDraw(c: Canvas) {
            r.set(0f, 0f, width.toFloat(), height.toFloat())
            if (isFocused) {
                look.fill(c, r, look.raised, 9f)
                look.frame(c, r, look.accentLine, 2f, 9f)
            }
            look.icon(c, Icon.INFO, r.centerX(), r.centerY(), 25f, if (isFocused) look.accentLine else look.muted)
        }
        override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
            if (code == KeyEvent.KEYCODE_DPAD_LEFT && star.visibility == View.VISIBLE) return true.also { star.requestFocus() }
            if (code == KeyEvent.KEYCODE_DPAD_LEFT && askTitles.visibility == View.VISIBLE) return true.also { askTitles.requestFocus() }
            if (code != KeyEvent.KEYCODE_DPAD_LEFT && code != KeyEvent.KEYCODE_DPAD_DOWN) return code == KeyEvent.KEYCODE_DPAD_RIGHT || code == KeyEvent.KEYCODE_DPAD_UP || super.onKeyDown(code, event)
            if (event.repeatCount == 0) into()
            return true
        }
    }.apply {
        isFocusable = true
        isFocusableInTouchMode = false
        defaultFocusHighlightEnabled = false
        contentDescription = "About this title"
        visibility = View.GONE
        setOnFocusChangeListener { v, _ -> v.invalidate() }
        setOnClickListener { tellAll() }
    }

    /** What the star stands for has changed: 1 is a favourite, and -1 has no star. */
    private fun starred(now: Int) {
        loved = now
        star.contentDescription = if (series.isEmpty()) "Favourite" else "Favourite series"
        star.visibility = if (now >= 0 && settings == null && !guiding && player == null && places[0] != SEARCH && seek == null && !(finding && series.isEmpty()) && (series.isNotEmpty() || details.visibility == View.VISIBLE)) View.VISIBLE else View.GONE
        star.invalidate()
        info.visibility = if (!touch && settings == null && !guiding && player == null && list.count > 0 && details.visibility == View.VISIBLE) View.VISIBLE else View.GONE
        // A series keeps its star in the corner where there is nothing else.
        (star.layoutParams as? FrameLayout.LayoutParams)?.let { val room = if (info.visibility == View.VISIBLE) px(STAR + 4) else 0; if (it.rightMargin != room) { it.rightMargin = room; star.layoutParams = it } }
    }

    /** A line for typing. */
    private fun field(what: String) = EditText(this).apply {
        hint = what
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        imeOptions = android.view.inputmethod.EditorInfo.IME_ACTION_SEARCH or android.view.inputmethod.EditorInfo.IME_FLAG_NO_EXTRACT_UI
        setSingleLine()
        setTextSize(TypedValue.COMPLEX_UNIT_PX, 18f * dp)
        setTextColor(look.text)
        setHintTextColor(look.muted)
        setPadding(px(14), px(9), px(14), px(9))
        background = box(look.panel, look.line)
        visibility = View.GONE
        setOnFocusChangeListener { _, on -> background = box(look.panel, if (on) look.accentLine else look.line) }
    }

    private fun EditText.changed(then: () -> Unit) = addTextChangedListener(object : android.text.TextWatcher {
        override fun beforeTextChanged(s: CharSequence, a: Int, b: Int, c: Int) {}
        override fun onTextChanged(s: CharSequence, a: Int, b: Int, c: Int) {}
        override fun afterTextChanged(s: android.text.Editable) = then()
    })

    private fun searchField() = field("").apply {
        changed { if (places[0] == SEARCH) soon(400) { find() } else if (seek != null) { if (text.toString() != seek?.words && settings == null) soon(400) { val words = text.toString(); update { Core.seekWords(words); 0 } } } else if (finding && settings == null) soon(400) { val words = text.toString(); update { Core.findHere(words); 0 } } }
        setOnEditorActionListener { _, _, _ ->
            hush()
            now { into() }
            true
        }
        setOnKeyListener { _, code, event ->
            val way = when (code) {
                KeyEvent.KEYCODE_DPAD_DOWN -> { { if (seek != null) ticks.requestFocus() else if (list.count > 0) list.requestFocus() } }
                KeyEvent.KEYCODE_DPAD_LEFT -> if (selectionStart > 0) null else ({ if (seek == null) side.requestFocus(); Unit })
                KeyEvent.KEYCODE_DPAD_UP -> ({ })
                else -> null
            }
            if (way != null && event.action == KeyEvent.ACTION_DOWN) now { way() }
            way != null
        }
    }

    private fun find() {
        val words = search.text.toString()
        update { Core.search(words); 0 }
    }

    // What the chosen title is about

    private val resting = Runnable { ask(0) }

    /** The remote control went to another title: tells about it once it stays there. */
    private fun tellAbout() {
        main.removeCallbacks(resting)
        if (details.visibility == View.VISIBLE || series.isNotEmpty()) main.postDelayed(resting, 300)
    }

    private fun ask(times: Int) {
        if (!built || settings != null || watching) return
        val (at, key) = here to (if (guiding) "" else row(here)?.key ?: "")
        val start = if (guiding) guide.start else 0
        val whole = telling()
        later({ Triple(if (guiding) Core.programme(at, start) else Core.about(if (whole) -1 else at, key, false), Core.news(), Core.starred(at)) }) { (text, count, loved) ->
            if (!built || settings != null || at != here || whole != telling() || guiding && start != guide.start) return@later
            starred(loved)
            offered()
            // What is on the device is there in a moment. Until then it doesn't say that it looks for more.
            val new = About(text)
            if (!new.waiting || times > 0) about = new
            details.invalidate()
            if (count != news) {
                // The names of episodes, for example, have come.
                news = count
                rows.evictAll()
                list.invalidate()
            }
            if (new.waiting && times < 60) {
                main.removeCallbacks(resting)
                main.postDelayed({ if (at == here) ask(times + 1) }, if (times < 5) 80 else 300)
            }
        }
    }

    /** All there is to tell about a title, on a page of its own over the lists. */
    private fun openAbout(at: Int, key: String, start: Long, times: Int = 0, page: TextView? = null) {
        later({ About(if (start > 0) Core.programme(at, start) else Core.about(at, key, true)) }) { a ->
            if (!built || page != null && !page.isAttachedToWindow) return@later
            val said = page ?: textPage()
            said.text = android.text.SpannableStringBuilder().apply {
                fun add(s: String, size: Float, color: Int, bold: Boolean) {
                    val from = length
                    append(s)
                    setSpan(android.text.style.RelativeSizeSpan(size), from, length, 0)
                    setSpan(android.text.style.ForegroundColorSpan(color), from, length, 0)
                    if (bold) setSpan(android.text.style.StyleSpan(android.graphics.Typeface.BOLD), from, length, 0)
                }
                add(a.title + "\n", 1.5f, look.text, true)
                add(a.facts + "\n\n", 0.9f, look.muted, false)
                add(if (a.waiting && a.text.isEmpty()) "Loading…" else a.text, 1f, look.text, false)
            }
            if (a.waiting && times < 60) main.postDelayed({ if (said.isAttachedToWindow) openAbout(at, key, start, times + 1, said) }, 200)
        }
    }

    /** An empty page over the lists, for reading. */
    private fun textPage(size: Float = 18f): TextView {
        val text = label("", size)
        val before = earlier ?: currentFocus
        closeMenu()
        earlier = before
        text.setLineSpacing(4 * dp, 1f)
        val scroll = android.widget.ScrollView(this).apply {
            setBackgroundColor(look.bg)
            if (touch) setPadding(px(22), px(24), px(22), px(24)) else setPadding(px(110), px(36), px(110), px(24))
            isFocusable = true
            defaultFocusHighlightEnabled = false
            addView(text)
            setOnClickListener { closeMenu() }
        }
        menu = scroll
        root.addView(scroll, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        scroll.requestFocus()
        return text
    }

    /** The libraries inside, each with its licence. */
    private fun licences() = later({ runCatching { assets.open("licences.txt").bufferedReader().readText() }.getOrDefault("").split('\u000c').filter { it.isNotBlank() } }) { all ->
        showMenu("Licences", all.map { one -> Entry(one.trim().lineSequence().first()) { textPage(14f).text = one.trim() } }, listOf())
    }

    // Other devices, and backups

    private val sharing = Runnable { share() }
    private var shared = false

    /** Looks soon whether there is something to share or to take in. */
    private fun share(ms: Long) {
        main.removeCallbacks(sharing)
        main.postDelayed(sharing, ms)
    }

    private fun share() {
        if (!built || player != null) return
        // What a menu offers must not change under it.
        if (menu != null || side.carry != null) return share(3000)
        val key = if (settings == null) row(here)?.key ?: "" else ""
        later({ Core.sync(key) to Core.colours() }) { (now, colours) ->
            if (!built) return@later
            val (busy, what, row) = now
            if (what > 0 && player == null) {
                if (differs(colours)) build()
                if (settings == null) update { row }
            }
            if (settings != null && (what > 0 || shared != (busy == 1))) openSettings(here, false)
            shared = busy == 1
            if (busy == 1) share(700)
        }
    }

    /** Shows an address as a code above a text. */
    private fun above(text: TextView, address: String) {
        text.compoundDrawablePadding = px(14)
        text.setCompoundDrawablesWithIntrinsicBounds(null, qr(Core.qr(address), px(150)), null, null)
    }

    /** The code that Google wants to have entered on a phone or PC. */
    private fun signIn() {
        val text = textPage(22f)
        text.text = "Getting a code from Google…"
        google = text
        var asked = false
        fun look(): Unit = later({ if (text.isAttachedToWindow) fields(Core.signing()) else { Core.stopSigning(); listOf("") } }) { f ->
            if (!text.isAttachedToWindow) return@later
            when (f[0]) {
                "code" -> if (touch) { if (!asked) { asked = true; openGoogle(text, f[1], f[3]) } } else {
                    if (text.compoundDrawables[1] == null) above(text, f[3])
                    text.text = "On your phone or PC, open\n\n${f[2]}\n\nand enter\n\n${f[1]}\n\nIPanaTV only sees its own encrypted files in your Google Drive. This page closes when you are done."
                }
                "failed" -> { (text.parent as? LinearLayout)?.run { removeViews(1, childCount - 1) }; text.text = "Google sign-in failed: ${f[1]}\n\nPress Back, and try again."; return@later }
                "done" -> if (!built) { closeMenu(); google = null; fromThere(); return@later } else { closeMenu(); google = null; turned(); openSettings(here); share(0); return@later }
            }
            main.postDelayed({ look() }, 1000)
        }
        look()
    }

    /** The page of the sign-in at Google, which a turned phone must not end. */
    private var google: TextView? = null
    /** The browser is opened over the app, which waits below it. */
    private var visiting = false

    /** On a phone or tablet the page opens right there. The code is in the link, and copied in case Google asks for it. */
    private fun openGoogle(text: TextView, code: String, link: String) {
        val scroll = text.parent as android.widget.ScrollView
        // A tap beside the button would end the sign-in.
        scroll.setOnClickListener(null)
        scroll.isClickable = false
        scroll.removeView(text)
        text.text = "Paste this code on Google's page, then sign in:"
        val copy = {
            (getSystemService(CLIPBOARD_SERVICE) as android.content.ClipboardManager).setPrimaryClip(android.content.ClipData.newPlainText("Code", code))
        }
        val own = button(code, false) { copy(); hint("Copied", 2500) }.apply { setTextSize(TypedValue.COMPLEX_UNIT_PX, 28f * dp); contentDescription = "Copy the code $code" }
        val tells = label("Tap the code to copy it. The button below copies it too.\n\nIPanaTV only sees its own encrypted files in your Google Drive. Come back here when you are done.", 17f, look.muted)
        val open = button("Open Google's page", true) {
            copy()
            visiting = true
            runCatching { startActivity(Intent(Intent.ACTION_VIEW, android.net.Uri.parse(link))) }
                .onFailure { visiting = false; hint("There is no browser here. Open google.com/device on another device and enter the code.", 10_000) }
        }
        scroll.addView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            addView(text)
            addView(own, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { topMargin = px(14); bottomMargin = px(14) })
            addView(tells)
            addView(open, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { topMargin = px(22) })
        })
        open.requestFocus()
    }

    /** Whether Android has an app for choosing files. On many TVs one only says that there is none. */
    private fun chooses(what: String) = Intent(what).setType("*/*").addCategory(Intent.CATEGORY_OPENABLE).resolveActivity(packageManager)?.let { !it.packageName.contains("stub") } ?: false

    /** The backup on its way out, or one whose password was wrong. */
    private var held: ByteArray? = null
    /** The backup that is being made is for a Samsung TV. */
    private var sending = false
    /** Another app chooses a file, which is not leaving this one. */
    private var choosing = false

    private fun saveBackup() {
        // Making a key out of a password is slow on purpose, which a small device notices.
        hint("Encrypting the backup…", 20_000)
        later({ Core.backup() }) { made(it) }
    }

    private fun made(bytes: ByteArray?) {
        hint?.let { root.removeView(it) }
        if (bytes == null) return if (built) update { here } else login("The backup couldn't be made")
        if (sending) { sending = false; return handOver(bytes, true) }
        held = bytes
        val file = { choose(Intent.ACTION_CREATE_DOCUMENT, SAVE) }
        if (chooses(Intent.ACTION_CREATE_DOCUMENT)) showMenu("Save where?", listOf(Entry("A file on this device") { file() }, Entry("A phone or PC on the same network") { handOver(bytes) }), listOf())
        else handOver(bytes)
    }

    private fun findBackup() {
        held?.let { return restore(it) }
        if (chooses(Intent.ACTION_OPEN_DOCUMENT)) showMenu("Restore from?", listOf(Entry("A file on this device") { choose(Intent.ACTION_OPEN_DOCUMENT, OPEN) }, Entry("A phone or PC on the same network") { handOver(null) }), listOf())
        else handOver(null)
    }

    private fun choose(what: String, code: Int) {
        choosing = true
        val intent = Intent(what).addCategory(Intent.CATEGORY_OPENABLE).setType(if (code == SAVE) "application/octet-stream" else "*/*")
        if (code == SAVE) intent.putExtra(Intent.EXTRA_TITLE, Handover.FILE)
        @Suppress("DEPRECATION")
        runCatching { startActivityForResult(intent, code) }.onFailure { choosing = false; handOver(if (code == SAVE) held else null) }
    }

    @Deprecated("The newer way needs another library")
    override fun onActivityResult(code: Int, result: Int, data: Intent?) {
        choosing = false
        if (samsung.result(code, data?.data.takeIf { result == RESULT_OK })) return
        if (code == OUTSIDE) return back(data)
        val bytes = held
        val file = data?.data
        if (code == SAVE) held = null
        if (result != RESULT_OK || file == null) return
        if (code == SAVE && bytes != null) later({ runCatching { contentResolver.openOutputStream(file, "wt")!!.use { it.write(bytes) } }.isSuccess }) {
            hint(if (it) "Backup saved." else "The backup couldn't be saved there. Try another place.", 6000)
        }
        if (code == OPEN) later({ runCatching { contentResolver.openInputStream(file)!!.use { it.readBytes() } }.getOrNull() }) {
            if (it == null) hint("The file couldn't be read.", 6000) else restore(it)
        }
    }

    /** Puts the app on a TV, from a phone or tablet. */
    private val samsung by lazy { SamsungPage(this, installing) }
    private val androids by lazy { AndroidPage(this, installing) }
    private val installing by lazy {
        object : Room {
            override fun page(size: Float) = textPage(size)
            override fun menu(name: String, all: List<Entry>) = showMenu(name, all, listOf())
            override fun hint(text: String, time: Long) = this@MainActivity.hint(text, time)
            override fun again() { if (settings != null) openSettings(here, false) }
            override fun away(on: Boolean) { choosing = on; if (!on) turned() }
            override fun send() { sending = true; askFor(ASK_BACKUP_ALL) }
            override fun ask(title: String, text: String, names: List<String>, then: (List<String>) -> String) = asked(title, text, names, then)
        }
    }

    /** Asks for something that the core knows nothing of. `then` returns what is wrong with it, or nothing. */
    private fun asked(title: String, text: String, names: List<String>, then: (List<String>) -> String) {
        val before = earlier ?: currentFocus
        closeMenu()
        earlier = before
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(px(26), px(20), px(26), px(22))
            background = box(look.panel, look.line)
            fun add(view: View, above: Int, width: Int = MATCH_PARENT) = addView(view, LinearLayout.LayoutParams(width, WRAP_CONTENT).apply { topMargin = px(above) })
            add(label(title, 21f), 0)
            add(label(text, 15f, look.muted), 6)
            val all = names.mapIndexed { n, name ->
                field(name.drop(1), if (name[0] == 'n') InputType.TYPE_CLASS_NUMBER else InputType.TYPE_CLASS_TEXT or if (name[0] == 's') InputType.TYPE_TEXT_VARIATION_PASSWORD else InputType.TYPE_TEXT_VARIATION_URI).also { it.id = FIELD + n; add(it, 10) }
            }
            val wrong = label("", 15f, look.alert)
            add(wrong, 8)
            add(button("OK", true) {
                getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(windowToken, 0)
                val card = menu
                wrong.text = then(all.map { it.text.toString() })
                // Unless something else is asked by now.
                if (wrong.text.isEmpty() && menu === card) closeMenu()
            }, 12, WRAP_CONTENT)
        }
        menu = FrameLayout(this).apply {
            setBackgroundColor(0xB0000000.toInt())
            isClickable = true
            addView(card, FrameLayout.LayoutParams(room(800), WRAP_CONTENT, Gravity.TOP or Gravity.CENTER_HORIZONTAL).apply { topMargin = px(20) })
        }
        root.addView(menu, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        type(card)
    }

    /** A page for a phone or PC, open as long as this one is. */
    private fun handOver(give: ByteArray?, toTv: Boolean = false) {
        held = null
        val text = textPage(22f)
        val over = Handover(give) { bytes -> main.post { if (text.isAttachedToWindow) { closeMenu(); restore(bytes) } } }
        text.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) {}
            override fun onViewDetachedFromWindow(v: View) = over.close()
        })
        if (toTv && over.address.isNotEmpty()) {
            text.text = "On the TV, choose \"Get it from your phone\" or, in Settings, Backup and sync, \"Get playlists and history from your phone\". Enter this number there, then the password that you just chose:\n\n${over.number}\n\nStay on this page until the TV has it."
            return
        }
        val what = if (give != null) "and save the backup there." else "and choose the backup there."
        if (over.address.isNotEmpty()) above(text, over.address)
        text.text = if (over.address.isEmpty()) "Connect this device to your home network first.\n\nPress Back."
        else "On a phone or PC on the same network, open this address in a browser or scan the code:\n\n${over.address}\n\n$what\n\nThe backup is encrypted and stays in your network. Press Back when you are done."
    }

    private fun restore(bytes: ByteArray) {
        val key = if (built && settings == null) row(here)?.key ?: "" else ""
        hint("Opening the backup…", 20_000)
        later({ fields(Core.restore(bytes, key)) }) { (wrong, came) ->
            hint?.let { root.removeView(it) }
            when {
                wrong.isNotEmpty() -> {
                    // The file is kept, so that only the password has to be typed again.
                    held = bytes.takeIf { "password" in wrong }
                    askFor(ASK_RESTORE, wrong)
                }
                !built -> { held = null; if (came.isEmpty()) login("The backup has no playlist logins. Add your playlist first") else start() }
                else -> { held = null; build(); hint("Backup restored.", 6000) }
            }
        }
    }

    // Reminders, and channels by their number

    private fun remind() {
        // It comes again in a minute, which is early enough: they are told of a minute before.
        if (!shows || menu != null || side.carry != null) return
        if (touch && player == null) samsung.remind()
        later({ Core.reminder() }) { s ->
            if (s.isEmpty() || !built) return@later
            val (key, channel, title, start) = fields(s)
            val time = SimpleDateFormat("HH:mm", Locale.ROOT).format(Date(start.toLong() * 1000))
            // The first one does nothing: OK may just have been meant for something else.
            showMenu("$time  $title", listOf(Entry("Not now") {}, Entry("Watch it on $channel") { later({ Core.playChannel(key) }) { play(it) } }), listOf())
        }
    }

    private var digits = ""
    private var numbered = -1
    private var number: TextView? = null
    private val tune = Runnable { toNumber() }

    /** Another digit of a channel's number. Whether it was one. */
    private fun digit(code: Int): Boolean {
        val d = when (code) {
            in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> code - KeyEvent.KEYCODE_0
            in KeyEvent.KEYCODE_NUMPAD_0..KeyEvent.KEYCODE_NUMPAD_9 -> code - KeyEvent.KEYCODE_NUMPAD_0
            else -> return false
        }
        val p = player?.play
        if (!built || menu != null || currentFocus is EditText || if (watching) p?.live != true && p?.past != true else settings != null || covers || list.count == 0) return false
        digits = (digits + d).takeLast(5)
        val typed = digits
        main.removeCallbacks(tune)
        later({ Core.number(typed.toInt()) }) { s ->
            if (typed != digits) return@later
            val f = fields(s)
            numbered = f[0].toIntOrNull() ?: -1
            number?.let { root.removeView(it) }
            number = label(if (numbered < 0) typed else "$typed   ${f[1]}", 24f).apply {
                setPadding(px(22), px(12), px(22), px(12))
                background = box(look.raised, look.accentLine)
            }
            root.addView(number, FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT, Gravity.TOP or Gravity.END).apply { setMargins(0, px(28), px(36), 0) })
            main.postDelayed(tune, 1600)
        }
        return true
    }

    private fun toNumber() {
        main.removeCallbacks(tune)
        val at = numbered
        digits = ""
        numbered = -1
        number?.let { root.removeView(it) }
        number = null
        if (at < 0 || !built) return
        if (watching) later({ Core.play(at, false) }) { play(it) }
        else if (guiding) { guide.choose(at); guide.requestFocus(); tellAbout() }
        else { list.choose(at); list.requestFocus(); tellAbout() }
    }

    // New versions of the app

    /** The small card that tells about a new version. It never takes the remote control. */
    private var card: View? = null

    private fun updated() {
        if (!built) return
        if (updates.note.isNotEmpty()) {
            said = said.toMutableList().also { it[1] = updates.note }
            main.removeCallbacks(quiet)
            if (!updates.waiting) main.postDelayed(quiet, 20_000)
        }
        status.invalidate()
        if (settings != null) openSettings(here, false)
        val v = updates.found ?: return
        if (told == v.code || player != null || updates.note.isNotEmpty()) return
        told = v.code
        card = label("IPanaTV ${v.name} is here.\n" + (if (touch) "Install it in Settings, About." else "Hold OK or open Settings to install it."), 16f, look.text).apply {
            setPadding(px(18), px(12), px(18), px(12))
            background = box(look.raised, look.accentLine)
        }
        root.addView(card, FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT, Gravity.BOTTOM or Gravity.END).apply { setMargins(0, 0, px(24), px(38)) })
        main.postDelayed({ card?.let { root.removeView(it) }; card = null }, 15_000)
    }

    private var told = 0L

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

    private class Lists(val row: Int, val places: IntArray, val sides: List<Side>, val list: IntArray, val series: String, val status: Array<String>, val loved: Int, val seek: Array<String>)

    /** Has the core do something, and shows the lists as they are then. `job` returns the chosen row. */
    private fun update(then: () -> Unit = {}, job: () -> Int) = later({
        val row = job()
        Lists(row, Core.places(), Core.side().map(::Side), Core.list(row), Core.series(), Core.status(), Core.starred(row), Core.seek())
    }) {
        if (built) {
            show(it)
            then()
        }
    }

    private fun show(l: Lists) {
        rows.evictAll()
        places = l.places
        said = l.status.toList()
        main.removeCallbacks(quiet)
        if (said[1].isNotEmpty()) main.postDelayed(quiet, 12_000)
        covers = l.list[1] == 1
        timed = l.list[1] == 2
        headings = l.list.drop(3).toSet()
        series = l.series
        val was = seek
        seek = if (l.seek.size > 2) Seek(l.seek.drop(2)) else null
        sought = l.seek[1].isNotEmpty()
        // Locked again just now.
        if (said[8].isNotEmpty()) return locked { build() }
        if (settings != null) return status.invalidate()
        // Whoever is on the way to another place goes on from there.
        rail.fill(PLACES.size, if (!narrow && rail.isFocused && (waiting != null || rail.at == SETTINGS)) rail.at else places[0], if (narrow) PLACES.size else 1, if (narrow) 54f else 53f)
        if (!narrow) sideColumn.visibility = View.VISIBLE
        val searching = places[0] == SEARCH && series.isEmpty()
        if (places[0] == SEARCH) finding = false
        search.visibility = if (searching || seek != null || finding && series.isEmpty()) View.VISIBLE else View.GONE
        if (searching) search.hint = "Search for channels, movies and series"
        if (seek != null) search.hint = "Press OK to type or speak"
        if (places[0] != SEARCH && !finding && seek == null && search.text.isNotEmpty()) search.setText("")
        lens.visibility = if (touch && series.isEmpty() && places[0] in LIVE..LIVE + 2) View.VISIBLE else View.GONE
        lens.invalidate()
        // A few are found at a glance.
        sideSearch.visibility = if (touch && series.isEmpty() && places[0] in LIVE..LIVE + 2 && l.sides.size > 4) View.VISIBLE else View.GONE
        if (!searching && seek == null || touch) phoneSlot.removeAllViews()
        else if (phoneSlot.childCount == 0) phoneSlot.addView(phoneCard("Search on the TV", "Searches your channels, movies and series on the TV.", listOf("tTitle")) { all ->
            search.setText(all[0].trim())
            search.setSelection(search.text.length)
        })
        phoneSlot.visibility = if (searching && search.text.isBlank() || seek?.words?.isBlank() == true) View.VISIBLE else View.GONE
        // The small picture needs its room, whatever the list has to tell.
        // The field above it takes some of that room.
        askTitles.text = if (touch) "" else l.seek[0]
        val high = if (guiding || player != null) BOX_HEIGHT + 8 - (if (askTitles.text.isEmpty()) 0 else 42) else DETAILS
        tall(high)
        val name = if (series.isEmpty()) "${places[0]} ${l.list[2]}" else series
        if (name != shownList) picked = false
        shownList = name
        details.visibility = if (narrow || seek != null) View.GONE else if (said[5].isNotEmpty() && !searching && l.list[0] > 0) View.VISIBLE else if (player != null) View.INVISIBLE else View.GONE
        heading.text = if (series.isEmpty()) "‹  " + PLACES[places[0]].second.let { if (it == "Live") "Live TV" else it } else "Seasons"
        title.text = series
        title.visibility = if (title.text.isEmpty() || narrow) View.GONE else View.VISIBLE
        sought(was)
        sided(l.sides, l.list[2])
        named()
        list.visibility = if (guiding) View.GONE else View.VISIBLE
        guide.visibility = if (guiding) View.VISIBLE else View.GONE
        if (guiding) guide.fill(l.list[0], l.row, guide.count == l.list[0]) else guide.fill(0, 0, false)
        fillList(l.list[0], l.row)
        empty.visibility = if (l.list[0] > 0) View.GONE else View.VISIBLE
        empty.text = worded(when {
            shut -> "This category is locked. Press OK on its name and enter the PIN."
            finding && search.text.isNotBlank() -> "Nothing found."
            seek != null -> if (seek!!.words.isBlank() || seek!!.groups.isNotEmpty()) "" else "Nothing found. Tick more above to look further."
            searching -> if (search.text.isBlank()) if (touch) "" else "Press OK to type or speak." else "Nothing found."
            places[0] == LIVE && allSides.getOrNull(l.list[2])?.name == "Favourites" -> "No favourites yet. Hold OK on a channel to add it."
            places[0] == RECORDINGS -> "No recordings yet. Hold OK on a channel and choose Record."
            places[0] == LIVE -> "No channels here."
            allSides.getOrNull(l.list[2])?.name == "Favourites" -> "No favourites yet. Hold OK on a title to add it."
            allSides.getOrNull(l.list[2])?.name == "Continue" -> "What you watch appears here."
            allSides.getOrNull(l.list[2])?.name == "Watch next" -> "Nothing here yet. Hold OK on a movie or an episode to add it."
            else -> "Nothing here."
        })
        status.invalidate()
        about = null
        offered()
        starred(l.loved)
        tellAbout()
        looked()
    }

    private fun tall(high: Int) {
        if (details.layoutParams.height != px(high)) details.layoutParams = details.layoutParams.apply { height = px(high) }
    }

    /** By touch: shows what is told about the chosen title, and the buttons for it. */
    private fun offered() {
        if (!touch) return
        val r = if (settings == null && list.count > 0 && !guiding && player == null && said[5].isNotEmpty()) row(list.at) else null
        val starts = r?.starts == true && (!narrow || picked || series.isNotEmpty())
        list.touched = true
        if (narrow) {
            tall(TOLD)
            details.visibility = if (starts || r != null && series.isNotEmpty()) View.VISIBLE else View.GONE
        }
        offer.visibility = if (starts) View.VISIBLE else View.GONE
        if (!starts) return
        val (n, own) = list.at to r!!
        val play = (if (own.part >= 0 && !own.done) "Resume" else "Play") + if (telling()) " episode ${own.number}".trimEnd() else ""
        // The buttons stay while they are the same: a finger may be on one.
        val same = "$n $play ${own.key}"
        if (offer.tag == same) return
        offer.tag = same
        offer.removeAllViews()
        for ((name, press) in listOf(
            "▶  $play" to { later({ Core.press(n, own.key) }) { act(it) } },
            "About" to ::tellAll,
            "More" to { openMenu(own, -1) },
        )) offer.addView(button(name, offer.childCount == 0, press).apply { gravity = Gravity.CENTER; setPadding(px(18), px(9), px(18), px(9)) }, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { rightMargin = px(8) })
    }

    /** What was told has been read. */
    private val quiet = Runnable {
        said = said.toMutableList().also { it[1] = "" }
        status.invalidate()
        work.execute { Core.tell("") }
    }

    private fun fillList(count: Int, row: Int) {
        val room = list.width.takeIf { it > 0 } ?: (resources.displayMetrics.widthPixels - px(if (narrow) 16 else 360))
        var columns = if (covers) maxOf(2, ((room / dp + 14) / (118 + 14)).toInt()) else 1
        fun width(of: Int) = (room / dp - 14 * (of - 1)) / of
        // Somewhat smaller, if two rows with their names then fit below the field that opens the search.
        val tall = (list.parent as View).height / dp - DETAILS - 42
        if (covers && askTitles.visibility == View.VISIBLE) (columns..columns + 2).firstOrNull { 2 * (width(it) * 1.5f + 46 + 2) <= tall + 6 }?.let { columns = it }
        val wide = width(columns)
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
        if (settings != null) return hinted()
        picked = true
        if (touch) offered()
        if (series.isEmpty()) row(n)?.let { starred(if (it.star) 1 else 0) }
        else Core.sideAt(n).let { if (it >= 0) side.choose(it) }
        tellAbout()
        looked()
    }

    /** Episodes that have been on screen for a moment are not new any more. */
    private val looking = Runnable {
        if (built && series.isNotEmpty() && player == null && menu == null && sides.any { it.news }) {
            val shown = list.shown()
            later({ Core.saw(shown.first, shown.last + 1); Core.side().map(::Side) }) { if (built && settings == null) { allSides = it; if (some == null) sides = it; side.invalidate() } }
        }
    }

    private fun looked() {
        main.removeCallbacks(looking)
        main.postDelayed(looking, 1500)
        main.removeCallbacks(staying)
        main.postDelayed(staying, 5000)
    }

    /** Android does not always say that the app ends, and a TV may just lose its power. */
    private val staying = Runnable { rest() }

    private fun go(place: Int, into: Boolean) {
        waiting = null
        rest()
        // Only the channels have the picture beside them.
        if (player != null && place != LIVE) closePlayer(false, false)
        asker = null
        if (place == SETTINGS) return openSettings()
        settings = null
        finding = false
        hush()
        sideSearch.setText("")
        purpose.visibility = View.GONE
        list.loosen()
        pick(false)
        update({ if (into) into() }) { Core.go(place) }
    }

    /** Each place opens again where it was left. The settings have a list of their own. */
    private fun rest() {
        if (!built || settings != null) return
        val (at, key) = here to (row(here)?.key ?: return)
        work.execute { Core.rest(at, key) }
    }

    private fun chooseSide(n: Int, into: Boolean) {
        waiting = null
        if (series.isEmpty()) finding = false
        list.loosen()
        if (series.isNotEmpty()) {
            // Only another place in the same list.
            later({ Core.chooseSide(n) }) { row -> if (built) { list.choose(row, true); if (into) list.requestFocus() } }
        } else {
            update({ if (into && (shut || list.count > 0 || guide.count > 0)) into() }) { Core.chooseSide(n) }
        }
    }

    /** Does what the core says is next: `what` and a row. */
    private fun act(answer: IntArray) {
        if (!built) return when (answer[0]) { RESTORE -> findBackup(); BEGIN -> start(); else -> Unit }
        val (what, row) = answer
        // What was changed goes to the other devices soon.
        if (what == LISTS || what == SETTINGS_AGAIN) share(5000)
        // It may have been a recording to come, and the TV is turned off next.
        followPlans()
        when (what) {
            LISTS -> update { row }
            SHUT -> { closePlayer(false); update { row } }
            PLAY, PLAY_FROM_START -> { picked = true; later({ Core.play(row, what == PLAY_FROM_START) }) { play(it, true) } }
            OPENED -> update({ list.requestFocus(); if (list.count == 0) askEpisodes() }) { row }
            // Colours reach everything on screen.
            SETTINGS_AGAIN -> {
                val at = here
                later({ Core.colours() }) { if (differs(it)) build(); openSettings(at) }
            }
            BEGIN -> start()
            CARRY -> carry(row)
            ASK -> question(row.takeIf { it > 0 } ?: here)
            MENU -> more((if (guiding) guide.title else row(here)?.text?.ifEmpty { null }) ?: "Found", here)
            READY -> later({ Core.ready() }) { play(it) }
            SIGN_IN -> signIn()
            BACKUP -> saveBackup()
            RESTORE -> findBackup()
            RECORD -> record()
            VISIT -> visit(row.takeIf { it > 0 } ?: here)
        }
    }

    /** Waits for a device in the network, and goes on with what it says. */
    private fun visit(at: Int) {
        val text = textPage(22f)
        text.text = "Connecting to the network device…"
        fun look(): Unit = later({ if (text.isAttachedToWindow) Core.visited() else "" }) { said ->
            if (!text.isAttachedToWindow) return@later
            if (said.isEmpty()) return@later Unit.also { main.postDelayed({ look() }, 300) }
            val f = fields(said)
            closeMenu()
            when (f[1].toInt()) {
                ASK -> question(at, f[0])
                MENU -> more(f[0], at)
                else -> act(intArrayOf(f[1].toInt(), f[2].toInt()))
            }
        }
        look()
    }

    // Recording

    /** What is being recorded and how that goes on, or nothing. */
    private var recording = ""

    private val recorded = object : Runnable {
        override fun run() = later({ Core.recording() }) {
            val ended = recording.isNotEmpty() && it.isEmpty()
            recording = it
            if (!built) return@later
            status.invalidate()
            if (ended) if (watching || settings != null) tellNews() else update { here }
            if (it.isNotEmpty()) main.postDelayed(this, 2000)
        }
    }

    private fun followRecording() {
        main.removeCallbacks(recorded)
        main.post(recorded)
    }

    private var ready = false

    /** Asks the core whether something that is planned begins soon, and does what that needs. */
    private val planned = object : Runnable {
        override fun run() {
            val p = player?.play
            later({
                val answer = fields(Core.planned(if (p == null || p.recorded) "" else p.key))
                Waker.arm(this@MainActivity)
                if (built) { Core.keepReminders(); Reminders.arm(this@MainActivity) }
                Triple(answer, if (answer[1] == "ask") Core.more() else arrayOf(), Core.duty().isNotEmpty() to Core.recording().isNotEmpty())
            }) { (answer, offers, busy) ->
                val (wait, what, more) = answer
                main.removeCallbacks(this)
                main.postDelayed(this, wait.toLong().coerceIn(1, 20) * 1000)
                // The service keeps it going when the TV is turned off.
                val on = busy.first || busy.second
                if (on && !ready) RecordService.start(this@MainActivity)
                ready = on
                if (busy.second != recording.isNotEmpty()) followRecording()
                if (!built) return@later
                if (busy.second && recording.isEmpty()) if (watching || settings != null) tellNews() else update { here }
                when (what) {
                    "ask" -> if (shows) showMenu(more, offerEntries(offers, here), listOf())
                    "way", "same" -> makeWay(more.toLong(), what == "same")
                }
            }
        }
    }

    private fun followPlans() {
        main.removeCallbacks(planned)
        main.post(planned)
    }

    private var making = 0L

    /** What plays lets go of the connection for a planned recording, and goes on from that if it can. */
    private fun makeWay(id: Long, same: Boolean) {
        if (making == id) return
        making = id
        val view = player
        val free = { then: () -> Unit -> later({ Core.madeWay(id) }) { making = 0; then() } }
        when {
            view == null -> free {}
            same -> view.pause { free { goOn(view, 0) } }
            else -> { closePlayer(false); view.afterEnd { free {} } }
        }
    }

    /** Goes on when the channel comes from the recording. If there is none after a while, as before. */
    private fun goOn(view: PlayerView, times: Int): Unit = later({ Core.recording() }) {
        if (view !== player) return@later
        if (it.isNotEmpty() || times > 30) view.goOn() else main.postDelayed({ goOn(view, times + 1) }, 250)
    }

    /** What the core has to say, over the picture. */
    private fun tellNews() = later({ Core.news(); Core.status()[1] }) { if (it.isNotEmpty()) hint(it, 8000) }

    /** Begins what was chosen in the menu. Many providers allow one connection, so what plays lets go of
     *  its own first. A channel that is being recorded then comes from the recording. */
    private fun record() {
        val view = player
        val p = view?.play
        later({ if (p == null) 0 else Core.makesWay(p.key) }) { way ->
            val start = { then: () -> Unit ->
                later({ Core.recordStart() }) {
                    if (it) RecordService.start(this)
                    followRecording()
                    then()
                    if (watching) tellNews() else update { here }
                }
            }
            when {
                way == 1 && view === player && view != null -> view.pause { start { if (view === player) view.goOn() } }
                way == 2 && view === player && view != null -> { closePlayer(false); view.afterEnd { start {} } }
                else -> start {}
            }
        }
    }

    /** Some providers tell only the names of series in their lists, and the episodes when they are asked. */
    private fun askEpisodes() = later({ Core.unknown() }) { needed ->
        if (!needed || !built) return@later
        empty.text = "Loading the episodes…"
        // Not after the TV guide, which can take minutes.
        Thread {
            val fetched = Core.fetchEpisodes()
            main.post { if (!isDestroyed && built && !watching && settings == null) { val at = here; update { Core.filled(fetched).let { if (it < 0) at else it } } } }
        }.start()
    }

    /** The arrows move a category until another key is pressed. */
    private fun carry(from: Int) = update({
        var at = from
        side.requestFocus()
        side.choose(at)
        pick(true)
        hint(if (touch) "Tap where it should go, then tap it to finish." else "Move it up or down, then press OK.", 60_000)
        side.carry = { way ->
            if (way == 0) {
                side.carry = null
                hint?.let { root.removeView(it) }
                chooseSide(at, false)
            } else later({ Core.carry(at, way > 0).also { at = it } to Core.side().map(::Side) }) { (n, all) ->
                sided(all, n)
            }
            side.invalidate()
        }
    }) { here }

    private var hint: View? = null

    /** A few words at the bottom that go away by themselves. */
    private fun hint(text: String, time: Long) {
        hint?.let { root.removeView(it) }
        val view = label(worded(text), 17f, look.text).apply {
            setPadding(px(20), px(12), px(20), px(12))
            background = box(look.raised, look.accentLine)
        }
        view.setOnClickListener { root.removeView(it) }
        hint = view
        root.addView(view, FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply { setMargins(px(20), 0, px(20), px(44)) })
        main.postDelayed({ if (view.isAttachedToWindow) root.removeView(view) }, time)
    }

    // Refreshing

    private var refreshing = false
    /** A newer playlist was fetched and let go of again, because something played. */
    private var stale = false
    /** The TV guide was asked for while something played. */
    private var owed = false

    /** `more` goes on with the TV guide, if that is due too. `asked` fetches it in any case. */
    private fun refresh(more: Boolean = false, asked: Boolean = false) {
        if (refreshing) return
        refreshing = true
        fetching = "playlist"
        status.invalidate()
        net.execute {
            val problem = Core.fetch()
            main.post {
                refreshing = false
                fetching = ""
                if (isDestroyed) return@post
                if (problem.isEmpty()) takeWhenFree() else if (built) update { here }
                if (more || asked) guideAndNames(false, asked)
            }
        }
    }

    /** An open menu stays, and so does what is being moved. The newer playlist waits for that. */
    private fun takeWhenFree() {
        if (isDestroyed) return
        if (player != null || !built) {
            stale = true
            work.execute { Core.drop() }
        } else if (menu != null || side.carry != null) main.postDelayed(::takeWhenFree, 1000)
        else takeNewer { Core.take(it) }
    }

    private fun takeNewer(take: (String) -> Int) {
        val key = if (settings == null) row(here)?.key ?: "" else ""
        val at = here
        closeMenu()
        update { take(key).let { if (it < 0) at else it } }
    }

    // The menu that opens when OK is held

    private var menu: View? = null
    private var earlier: View? = null
    /** Opens the menu again that led to the next one, while a line of it is carried out. */
    private var from: (() -> Unit)? = null
    /** Opens the menu that led to this one. */
    private var behind: (() -> Unit)? = null

    /** What can be done with a title or a category, and below that the way to every place. */
    private fun openMenu(row: Row?, sideRow: Int, playing: Play? = null, line: Int = 0) {
        if (menu != null) return
        val at = here
        val key = playing?.key ?: row?.key ?: ""
        val start = if (guiding && playing == null) guide.start else 0
        val none = row == null && playing == null
        later({ if (none && sideRow < 0) arrayOf() else Core.menu(if (none) -1 else at, key, sideRow, start, playing != null) }) { offers ->
            if (!built) return@later
            val name = playing?.title ?: row?.title ?: sides.getOrNull(sideRow)?.name ?: "Menu"
            val places = PLACES.mapIndexedNotNull { n, (icon, name) ->
                if (n < SETTINGS && this.places[n + 1] == 0) null
                else Entry(name, icon, on = if (settings != null) n == SETTINGS else n == this.places[0]) {
                    if (n != LIVE || watching) closePlayer(false)
                    rail.choose(n)
                    go(n, true)
                }
            }
            val more = listOfNotNull(
                if (none) null else Entry(if (start > 0) "About this programme" else "About this title") { openAbout(at, key, start) },
                if (!touch && playing == null && settings == null && askTitles.visibility == View.VISIBLE && (row != null || sideRow >= 0)) Entry("Search here") { seekFrom(row == null) } else null,
                if (player != null) Entry("Stop playing") { closePlayer(false) } else null,
            )
            // Under "More", below the picture: what has no button there, in few lines.
            if (playing != null && !touch) {
                val p = player ?: return@later
                val core = offerEntries(offers, at).filterIndexed { n, _ -> fields(offers[n]).getOrElse(2) { "" }.isEmpty() }
                // The player puts it into the row, or else here.
                val all = listOf(more[0]) + p.rest() + core + listOfNotNull(
                    Entry("Playback", more = true) { pick("Playback", p.playback(), 0, from) },
                    if (playing.live) Entry("Back to the last channel") { lastChannel() } else null,
                    Entry("Go to", more = true) { pick("Go to", places, 0, from) },
                    Entry("Stop playing") { closePlayer(false) },
                )
                return@later showMenu("More", all, listOf(), line) { openMenu(row, sideRow, playing, it) }
            }
            val new = updates.found?.takeIf { playing == null }?.let { listOf(Entry("Install IPanaTV ${it.name}") { updates.install() }) } ?: listOf()
            showMenu(name, new + (if (playing != null) player?.entries() ?: listOf() else listOf()) + offerEntries(offers, at) + more, places, line) { openMenu(row, sideRow, playing, it) }
        }
    }

    private fun offerEntries(offers: Array<String>, at: Int): List<Entry> = offers.mapIndexed { n, s ->
        val (whole, more) = fields(s)
        // The core writes a star before what a star is for.
        val icon = when (whole.first()) { '☆' -> Icon.STAR; '★' -> Icon.STAR_FULL; else -> null }
        val name = if (icon == null) whole else whole.drop(1).trim()
        Entry(name, icon, more.isNotEmpty(), icon == Icon.STAR_FULL) {
            val back = from
            later({ Core.choose(n, at) }) {
                // Ticking a word leaves the menu as it is, with the same line chosen.
                if (it[0] == MENU && (whole.startsWith("+  ") || whole.startsWith("✓  "))) more("Follow events like this", at, n + 1, back)
                else handle(it, name, at, back)
            }
        }
    }

    /** Goes on after a choice in a menu, or after something was typed. */
    private fun handle(then: IntArray, name: String, at: Int, back: (() -> Unit)? = null) {
        val playing = player?.play?.takeIf { watching }
        when {
            then[0] == MENU -> more(name.ifEmpty { "Found" }, at, 0, back)
            then[0] == ASK -> question(at)
            playing != null && then[0] == LISTS -> {
                reminded(name)
                update({ player?.requestFocus() }) { then[1] }
                if (playing.live) later({ Core.volume(playing.key) }) { player?.loud(it) }
            }
            else -> {
                reminded(name)
                // Another title takes over the player, so that the earlier one ends first.
                if (player != null && then[0] == OPENED) closePlayer(false)
                act(then)
                // It may have been the volume of the channel in the small box.
                player?.play?.takeIf { it.live && then[0] == LISTS }?.let { p -> later({ Core.volume(p.key) }) { player?.loud(it) } }
            }
        }
    }

    /** After a choice in a menu, which may have been to be reminded. */
    private fun reminded(name: String) {
        if (!name.startsWith("Remind me")) return
        hint("You will be reminded " + name.substringAfter("me ").takeIf { it.endsWith("before") }.let { it ?: "a minute before" }, 4000)
        later({ Core.remindsClosed() }) { if (it) mayTell() }
    }

    /** What the user has to allow for reminders while the app is closed. */
    private fun mayTell() {
        if (!television) {
            if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != android.content.pm.PackageManager.PERMISSION_GRANTED) requestPermissions(arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), TELLS)
        } else if (!Reminders.mayOpen(this)) showMenu("Allow IPanaTV to open by itself", listOf(
            Entry("Open Android's settings") {
                val page = android.provider.Settings.ACTION_MANAGE_OVERLAY_PERMISSION
                hint("Choose IPanaTV and allow it to display over other apps", 15_000)
                runCatching { startActivity(Intent(page, android.net.Uri.parse("package:$packageName"))) }.recoverCatching { startActivity(Intent(page)) }
                    .onFailure { hint("This TV has no such setting. Reminders come only while IPanaTV is open.", 10_000) }
            },
            Entry("Not now") {},
        ), listOf())
    }

    override fun onRequestPermissionsResult(code: Int, names: Array<out String>, answers: IntArray) {
        if (code == TELLS && answers.firstOrNull() == android.content.pm.PackageManager.PERMISSION_DENIED) hint("Reminders come only while IPanaTV is open. Allow its notifications in Android's settings to change that.", 10_000)
    }

    /** The menu that the core has ready, with what is chosen now marked. */
    private fun more(name: String, at: Int, line: Int = 0, back: (() -> Unit)? = null) = later({ Core.more() }) { offers ->
        from = back
        showMenu(name, offerEntries(offers, at), listOf(), if (line == 0 && offers.any { it.startsWith("+  ") }) 2 else line)
        from = null
    }

    /** `line` is the one to choose, or 0 for what is on now. `again` opens this menu once more, at a line of it. */
    private fun showMenu(name: String, offers: List<Entry>, places: List<Entry>, line: Int = 0, again: ((Int) -> Unit)? = null) {
        if (!built && !guest) return
        val before = earlier ?: currentFocus
        val back = from
        closeMenu()
        earlier = before
        // What is chosen from the buttons below the picture opens above the button, and the picture stays as it is.
        val button = player?.takeIf { watching }?.chosen()
        val all = listOf(Entry(name, press = null)) + offers + (if (offers.isEmpty() || places.isEmpty()) listOf() else listOf(Entry("", press = null))) + places
        val lines = Lines(this, if (touch) 47f else 39f, 1f) { c, r, n, on -> drawEntry(c, r, all[n], on) }
        lines.skip = { all[it].press == null }
        lines.say = { all[it].name }
        lines.press = { n ->
            closeMenu()
            from = again?.let { { it(n) } } ?: back
            all[n].press?.invoke()
            from = null
        }
        // Right goes where the arrow points, and left goes back.
        lines.edge = {
            if (it > 0) { if (all[lines.at].more) lines.press(lines.at) else if (button == null) closeMenu() }
            else if (back != null || button != null) goBehind()
        }
        lines.fill(all.size, if (line in 1 until all.size) line else all.indexOfFirst { it.on && it.icon != Icon.STAR_FULL || it.name.startsWith("✓") }.takeIf { it > 0 && (offers.isEmpty() || places.isEmpty()) } ?: 1)
        menu = FrameLayout(this).apply {
            if (button == null) setBackgroundColor(0x99000000.toInt())
            setOnClickListener { closeMenu() }
            val wide = room(if (all.any { it.name.length > 37 }) 640 else 360)
            addView(FrameLayout(context).apply {
                if (button == null) setBackgroundColor(look.panel) else background = box(look.panel, look.line)
                setPadding(px(14), px(14), px(14), px(14))
                addView(lines, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            }, if (button == null) FrameLayout.LayoutParams(wide, MATCH_PARENT) else {
                val above = root.height - button.top.toInt() + px(8)
                FrameLayout.LayoutParams(wide, minOf(px(28) + all.size * px(40), root.height - above - px(20)), Gravity.BOTTOM or Gravity.START).apply {
                    bottomMargin = above
                    leftMargin = button.left.toInt().coerceIn(px(40), maxOf(px(40), root.width - px(40) - wide))
                }
            })
        }
        root.addView(menu, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        behind = back
        lines.requestFocus()
    }

    /** One menu back, or out of the first one. */
    private fun goBehind() {
        val back = behind
        closeMenu()
        back?.invoke()
    }

    private fun closeMenu() {
        val m = menu ?: return
        menu = null
        behind = null
        val before = earlier
        earlier = null
        // First the focus, so that it does not jump somewhere else when the menu goes.
        before?.requestFocus()
        root.removeView(m)
    }

    // Settings

    /** What only tells something has no name. */
    private class Line(val name: String, val value: String = "", val help: String = "", val more: String = "", val press: (() -> Unit)? = null)

    private fun openSettings(at: Int = 0, focus: Boolean = true) {
        later({ keepIn(); Triple(Core.settings().map { fields(it) }, Core.status(), Core.tallied()) }) { (all, now, vlc) ->
            if (!built) return@later
            // What the bottom line says depends on them too.
            said = said.toMutableList().also { it[1] = now[1]; it[2] = now[2] }
            val new = updates.found
            // What the core knows nothing of goes to the pages where it belongs.
            val more = mapOf(
                "Playlists" to listOfNotNull(
                    Line("Refresh playlist and TV guide now") { refresh(asked = true) },
                    Line("Change or add a playlist") { login(can = true) },
                    if (said[3].isEmpty()) null else Line("Use the next playlist") { open("Opening the playlist…") { Core.other() } },
                    Line("Remove this playlist") { later({ Core.removal() }) { showMenu("Remove this playlist?", offerEntries(it, 0), listOf()) } },
                ),
                "Backup and sync" to listOf(
                    Line("Save a backup…") { sending = false; showMenu("Save a backup", listOf(Entry("Without playlist logins") { closeMenu(); askFor(ASK_BACKUP) }, Entry("With playlist logins") { closeMenu(); askFor(ASK_BACKUP_ALL) }), listOf()) },
                    Line("Restore a backup…") { held = null; askFor(ASK_RESTORE) },
                ),
                "About" to listOfNotNull(
                    if (new == null) Line("Check for updates now", updates.note) { updates.check(true) } else Line("Install IPanaTV ${new.name}", updates.note) { updates.install() },
                    Line("VLC, the second player", vlc[0], "It takes over what the usual player can't play. OK shows when and why.") { showMenu("VLC, the second player", vlc.drop(1).map { Entry(it) {} }.ifEmpty { listOf(Entry("Nothing played yet") {}) }, listOf()) },
                    Line("Open source licences") { licences() },
                    Line("", about()),
                ) + closed().map { Line("", "Closed by Android $it") },
            )
            val found = mutableListOf<Pair<String, MutableList<Line>>>()
            all.forEachIndexed { n, f -> if (f.size < 2) found.add(f[0] to mutableListOf()) else found.last().second.add(if (f[0].isEmpty()) Line("", f[1]) else Line(f[0], f[1], f[2] + if (f[3].isEmpty()) "" else " Hold OK for more.", f[3]) { change(n, f[0]) }) }
            pages = found.map { (name, lines) -> name to lines + (more[name] ?: listOf()) }
            // Before the last one, which is about the app itself. A TV can't sign in in a browser.
            if (touch) pages = pages.dropLast(1) + listOf("Android TV" to androids.lines(), "Samsung TV" to samsung.lines()).map { (name, all) -> name to all.map { Line(it.name, it.value, it.help + if (it.more.isEmpty()) "" else " Hold OK for more.", it.more, it.press) } } + pages.last()
            some = null
            sides = pages.map { Side("${it.first}\u001f\u001f${if (it.first == "About" && new != null) "1" else ""}") }
            val first = settings == null
            for (v in listOf(details, search, guide, empty, lens, sideSearch, askGroups, askTitles, ticks, groupsHead, groups, titlesHead, phoneSlot)) v.visibility = View.GONE
            for (v in if (narrow) listOf(list) else listOf(sideColumn, list, title)) v.visibility = View.VISIBLE
            heading.text = "‹  Settings"
            starred(-1)
            rail.choose(SETTINGS)
            list.skip = { n -> settings?.let { it.getOrNull(n)?.press == null } ?: (n in headings) }
            page = page.coerceIn(pages.indices)
            side.fill(pages.size, page)
            openPage(page, at)
            status.invalidate()
            if (narrow && first) pick(true)
            named()
            if (focus && menu == null) if (narrow) (if (picking) side else list).requestFocus() else if (first) side.requestFocus() else list.requestFocus()
        }
    }

    private fun openPage(n: Int, at: Int = 0) {
        page = n
        val (name, lines) = pages.getOrNull(n) ?: return
        title.text = name
        settings = lines
        offer.visibility = View.GONE
        list.fill(lines.size, at.coerceIn(lines.indices), 1, if (touch) 84f else 44f)
        hinted()
    }

    /** What a setting has told when it was held. It goes with the next move. */
    private var explained: View? = null

    /** What the chosen setting is for, below the list. By touch it stands below each of them. */
    private fun hinted() {
        explained?.let { root.removeView(it) }
        explained = null
        val lines = settings
        purpose.visibility = if (lines == null || touch) View.GONE else View.VISIBLE
        purpose.text = if (list.isFocused) lines?.getOrNull(list.at)?.help ?: "" else ""
    }

    private fun change(n: Int, name: String) {
        later({ val before = Core.remindsClosed(); Core.change(n) to (!before && Core.remindsClosed()) }) { (then, tells) ->
            if (tells) main.postDelayed({ mayTell() }, 400)
            if (then[0] == SETTINGS_AGAIN) { openSettings(here); share(700); followPlans() } else handle(then, name, here)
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
                ApplicationExitInfo.REASON_ANR -> "it stopped responding"
                ApplicationExitInfo.REASON_CRASH -> "error in the app"
                ApplicationExitInfo.REASON_CRASH_NATIVE -> "error in the player"
                ApplicationExitInfo.REASON_LOW_MEMORY -> "the device ran out of memory"
                ApplicationExitInfo.REASON_SIGNALED -> "signal ${it.status}"
                ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> "it used too many resources"
                else -> return@mapNotNull null
            }
            "${SimpleDateFormat("d.M. HH:mm", Locale.ROOT).format(Date(it.timestamp))}: $why, ${it.pss / 1024} MB"
        }.take(3)
    }.getOrDefault(listOf())

    // Playing

    private var player: PlayerView? = null
    private var leaving: PlayerView? = null
    /** The player has the screen, and is not in the small box. */
    private val watching get() = player?.small == false
    /** What the player in the small box has to say. */
    private var telling = ""
    /** The user has gone to other channels since the picture went into the small box, so that Back
     *  leads to what plays. */
    private var strayed = false

    /** Whether this row is the channel that plays in the small box. */
    private fun plays(n: Int) = player?.play?.let { it.key == row(n)?.key } ?: false

    /** The small box is at the top right, and the whole screen is what a player has otherwise. */
    private fun place(view: PlayerView, small: Boolean) {
        view.small = small
        // Above the list as wide as the screen, or in the corner.
        val high = (root.width - root.paddingLeft - root.paddingRight) * 9 / 16
        staged(if (small && narrow) high else 0)
        whole(!small)
        view.layoutParams = if (!small) FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT)
        else if (narrow) FrameLayout.LayoutParams(MATCH_PARENT, high, Gravity.TOP)
        else FrameLayout.LayoutParams(px(BOX_WIDTH), px(BOX_HEIGHT), Gravity.TOP or Gravity.END).apply { setMargins(0, px(12), px(20), 0) }
        view.bringToFront()
        strayed = false
        details.invalidate()
        guide.invalidate()
        status.invalidate()
    }

    /** Room for the picture above the one column. */
    private fun staged(high: Int) {
        if (narrow && stage.layoutParams.height != high) stage.layoutParams = stage.layoutParams.apply { height = high }
    }

    override fun front() = toFront()

    /** The lists come back, and the picture goes on in the small box. */
    private fun toBack() {
        val view = player ?: return
        val at = view.play?.row ?: -1
        images.rest(false)
        closeMenu()
        place(view, true)
        if (!guiding) return list.requestFocus().let { again() }
        // The category may have been another one since.
        if (at in 0 until guide.count && plays(at)) guide.choose(at)
        guide.toNow()
        strayed = false
        guide.requestFocus()
        again()
    }

    private fun toFront() {
        val view = player ?: return
        images.rest(true)
        place(view, false)
        view.requestFocus()
    }

    /** `chosen` tells that it was chosen in the list or the guide that is shown. */
    private fun play(answer: String, chosen: Boolean = false) {
        if (!built) return
        if (answer.isEmpty()) return update { here }
        val p = Play(answer)
        if (p.link.isEmpty()) return more("A recording is running", here)
        // From the guide it starts in the small box, and OK once more gives it the screen.
        val small = chosen && (guiding || narrow) && p.live && !watching
        images.rest(!small)
        val view = player ?: PlayerView(this, look, this, leaving).also {
            root.addView(it, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            player = it
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
        list.choose(p.row)
        view.open(p, said[4].toInt())
        if (small) {
            place(view, true)
        } else if (view.small) {
            toFront()
        } else {
            whole(true)
            if (menu == null) view.requestFocus()
        }
    }

    override fun record(play: Play, position: Long, length: Long) =
        work.execute { Core.record(play.key, play.title, play.live, position, length) }

    override fun step(play: Play, forward: Boolean) = later({ Core.step(play.key, forward) }) { if (it.isNotEmpty() && player != null) play(it) }

    override fun beside(play: Play, forward: Boolean) = later({ Core.beside(play.key, forward) }) { if (it.isNotEmpty() && player != null) play(it) }

    override fun lastChannel() = later({ Core.lastChannel() }) { if (it.isNotEmpty() && player != null) play(it) }

    override fun back(over: Boolean) = if ((guiding || narrow) && player?.play?.live == true) toBack() else closePlayer(over)

    override fun says(text: String) {
        if (text == telling) return
        telling = text
        status.invalidate()
    }

    override fun tally(what: Int, live: Boolean, text: String) = work.execute { Core.tally(what, live, text) }

    override fun menu(play: Play) = openMenu(null, -1, play)

    override fun choose(name: String, all: List<Entry>) = pick(name, all, 0, from)

    /** A menu that can be opened again just as it is, by the one that it leads to. */
    private fun pick(name: String, all: List<Entry>, line: Int, back: (() -> Unit)?) {
        from = back
        showMenu(name, all, listOf(), line) { pick(name, all, it, back) }
        from = null
    }

    override val asking get() = menu != null

    override fun buttons(play: Play, then: (Map<String, String>) -> Unit) {
        val at = here
        later({ Core.buttons(at, play.key).map { fields(it) } }) { all -> then(all.associate { it[0] to it[1] }) }
    }

    override fun pressButton(play: Play, button: String, name: String) {
        val at = here
        later({ Core.pressButton(at, play.key, button) }) { handle(it, name, at); player?.refresh() }
    }

    override fun prefer(subtitles: Boolean, language: String) = work.execute { Core.prefer(subtitles, language) }

    override fun onNow(play: Play, then: (About) -> Unit) = later({ About(Core.onNow(play.key)) }, then)

    override fun heard(position: Long, busy: Boolean, levels: Levels, chapters: Array<String>, then: (Skip?) -> Unit) =
        later({ Core.heard(position, busy, levels.times, levels.peaks, chapters) }) { s -> then(s.takeIf { it.isNotEmpty() }?.let(::Skip)) }

    override fun replayAt(play: Play, at: Long, to: Long, then: (String, Long) -> Unit) =
        later({ fields(Core.replayAt(play.key, at, to)) }) { f -> then(f[0], f.getOrNull(1)?.toLong() ?: 0) }

    /** The channels of the list, over the picture. */
    override fun channels() {
        if ((guiding || narrow) && menu == null) return toBack()
        if (menu != null || list.count == 0 || covers || series.isNotEmpty()) return
        rows.evictAll()
        val lines = Lines(this, ROW, 2f) { c, r, n, on -> drawRow(c, r, n, on, true) }
        lines.say = { n -> row(n)?.title ?: "" }
        lines.press = { n ->
            row(n)?.let { r ->
                closeMenu()
                later({ Core.press(n, r.key) }) { if (it[0] == OPENED) closePlayer(false); act(it) }
            }
        }
        lines.skip = { it in headings }
        // What the chosen channel shows, and what comes there.
        val beside = Beside(this, look) { n, start, then ->
            val time = System.currentTimeMillis() / 1000
            later({ About(if (start > 0) Core.programme(n, start) else Core.about(n, "", false)) to if (start > 0) null else Core.programmes(n, time, time + 2 * 86_400)?.map(::Programme) }) { then(it.first, it.second) }
        }
        lines.moved = { beside.show(it) }
        lines.hold = { n ->
            list.choose(n)
            closeMenu()
            openMenu(row(n), -1)
        }
        lines.edge = { if (it > 0) if (beside.times.count > 0) beside.times.requestFocus() else closeMenu() }
        beside.times.edge = { if (it < 0) lines.requestFocus() }
        beside.times.press = {
            val (at, p) = lines.at to beside.chosen
            if (p != null) if (p.start > System.currentTimeMillis() / 1000) {
                // It is still to come: what can be done about it.
                closeMenu()
                later({ Core.menu(at, "", -1, p.start, false) }) { showMenu(p.title, offerEntries(it, at), listOf()) }
            } else lines.press(at)
        }
        lines.fill(list.count, list.at)
        beside.show(lines.at)
        menu = LinearLayout(this).apply {
            setOnClickListener { closeMenu() }
            addView(FrameLayout(context).apply {
                setBackgroundColor((look.panel and 0xFFFFFF) or 0xFA000000.toInt())
                setPadding(px(12), px(12), px(12), px(12))
                addView(lines, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            }, LinearLayout.LayoutParams(px(430), MATCH_PARENT))
            // Something of the picture stays in view where there is room.
            if (!narrow) addView(beside, LinearLayout.LayoutParams(minOf(px(470), resources.displayMetrics.widthPixels - px(430)), MATCH_PARENT))
        }
        earlier = player
        root.addView(menu, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        lines.requestFocus()
    }

    override fun source(play: Play, link: String, then: (String) -> Unit) = later({ Core.source(play.key, link) }, then)

    override fun pauses(then: (Int) -> Unit) = later({ Core.pauses() }, then)

    override fun canHold(play: Play, then: (String) -> Unit) = later({ Core.canHold(play.key) }, then)

    override fun hold(play: Play, link: String, then: (String) -> Unit) = later({ Core.hold(play.key, link) }, then)

    override fun toLive(play: Play, link: String, then: (String) -> Unit) = later({ Core.toLive(play.key, link) }, then)

    override fun lighter(play: Play, then: (List<Pair<String, String>>) -> Unit) = later({ Core.lighter(play.key) }) { s -> then(if (s.isEmpty()) listOf() else fields(s).chunked(2).map { it[0] to it[1] }) }

    override fun replayed(play: Play, played: Boolean) = work.execute { Core.replayed(play.key, played) }

    override fun channel(key: String) = later({ Core.playChannel(key) }) { if (it.isNotEmpty() && player != null) play(it) }

    override fun grown(play: Play, position: Long, then: (Long) -> Unit) = later({ Core.grown(play.key, position) }, then)

    override fun close(over: Boolean) = closePlayer(over)

    /** What another app plays now. */
    private var away: Play? = null

    override fun outside(play: Play, link: String, position: Long) {
        val to = Intent(Intent.ACTION_VIEW).setDataAndType(android.net.Uri.parse(Core.address(link)), "video/*")
            // Two names for the same, as the apps that take the place know them.
            .putExtra("title", play.title).putExtra("position", position.toInt()).putExtra("from_start", position == 0L).putExtra("return_result", true)
        if (to.resolveActivity(packageManager) == null) return hint("No other app on this device can play it.", 5000)
        // The provider may allow one connection only.
        closePlayer(false)
        main.postDelayed({
            away = play.takeIf { !it.live && !it.past }
            choosing = true
            runCatching { startActivityForResult(Intent.createChooser(to, null), OUTSIDE) }.onFailure { choosing = false; hint("The app couldn't be opened.", 5000) }
        }, 1500)
    }

    /** Some apps tell where they have stopped, and then it counts here too. */
    private fun back(data: Intent?) {
        val p = away ?: return
        away = null
        fun told(vararg names: String) = names.firstNotNullOfOrNull { n -> (data?.extras?.get(n) as? Number)?.toLong()?.takeIf { it > 0 } } ?: 0
        val at = told("extra_position", "position")
        val length = told("extra_duration", "duration")
        if (at > 0 && length > 0) {
            record(p, at, length)
            update { here }
        }
    }

    /** Another mode of the screen, or 0 for the one that Android wants. */
    private fun mode(id: Int) {
        if (window.attributes.preferredDisplayModeId != id) window.attributes = window.attributes.apply { preferredDisplayModeId = id }
    }

    override fun frames(rate: Float, then: () -> Unit) {
        @Suppress("DEPRECATION")
        val screen = windowManager.defaultDisplay
        val now = screen.mode
        val all = screen.supportedModes.filter { it.physicalWidth == now.physicalWidth && it.physicalHeight == now.physicalHeight }
        later({ Core.rate(rate, now.refreshRate, FloatArray(all.size) { all[it].refreshRate }) }) {
            if (it < 0 || player == null) return@later
            mode(all[it].modeId)
            then()
        }
    }

    /** `over` tells that it was watched to its end: then the next episode is chosen in the list. */
    private fun closePlayer(over: Boolean, focus: Boolean = true) {
        val view = player ?: return
        val p = view.play
        images.rest(false)
        player = null
        mode(0)
        leaving = view
        closeMenu()
        if (focus && !view.small) into()
        telling = ""
        strayed = false
        // The lists cover the picture until that has ended: VLC must not lose its view before.
        lists.bringToFront()
        lists.setBackgroundColor(look.bg)
        staged(0)
        whole(false)
        details.invalidate()
        view.close()
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        val at = here
        val load = stale
        stale = false
        update {
            if (load) Core.load(p?.key ?: "")
            val row = if (p != null) Core.played(p.key, at) else at
            if (over && Core.series().isNotEmpty()) row + 1 else row
        }
        share(2000)
        if (owed) main.postDelayed({
            if (owed && player == null && !isDestroyed) {
                owed = false
                guideAndNames(false, true)
            }
        }, 3000)
    }

    // The remote control, apart from what a list or the player does with it

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
            if (digit(event.keyCode)) return true
            // OK goes there without waiting for another digit.
            if (digits.isNotEmpty() && event.keyCode in listOf(KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER)) {
                swallow = event.keyCode
                toNumber()
                return true
            }
        }
        if (event.keyCode == swallow) {
            if (event.action == KeyEvent.ACTION_UP) swallow = 0
            return true
        }
        if (event.keyCode == KeyEvent.KEYCODE_MENU && built && !watching && menu == null) {
            if (event.action == KeyEvent.ACTION_UP) if (list.isFocused) list.hold(list.at) else if (guide.isFocused) guide.hold(guide.at) else if (side.isFocused) side.hold(side.at) else openMenu(null, -1)
            return true
        }
        if (event.keyCode == KeyEvent.KEYCODE_INFO && built && !watching && menu == null && settings == null && (list.isFocused && list.count > 0 || guide.isFocused)) {
            if (event.action == KeyEvent.ACTION_UP) tellAll()
            return true
        }
        if (player?.small == true && menu == null && event.keyCode == KeyEvent.KEYCODE_MEDIA_STOP) {
            if (event.action == KeyEvent.ACTION_UP) closePlayer(false)
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    @Deprecated("Newer versions of Android call it too, as long as nothing else is asked for")
    override fun onBackPressed() {
        when {
            menu != null -> goBehind()
            watching -> back(false)
            !built -> back?.invoke() ?: leave()
            touch -> goBack()
            settings != null -> if (rail.isFocused) leave() else if (side.isFocused) rail.requestFocus() else side.requestFocus()
            seek == null && series.isEmpty() && sought && (list.isFocused || guide.isFocused && !(strayed && player != null)) -> update({ toFound() }) { Core.seekAgain(); 0 }
            // Back to what plays after looking around. Once more leads on, as ever.
            guide.isFocused && strayed && player != null -> toFront()
            guide.isFocused -> if (!guide.toNow()) side.requestFocus()
            series.isNotEmpty() -> update({ list.requestFocus() }) { Core.leave().coerceAtLeast(0) }
            seek != null -> endSeek()
            star.isFocused || info.isFocused || askTitles.isFocused -> into()
            askGroups.isFocused -> side.requestFocus()
            list.isFocused -> if (places[0] == SEARCH) search.requestFocus() else side.requestFocus()
            search.isFocused -> rail.requestFocus()
            side.isFocused -> rail.requestFocus()
            else -> leave()
        }
    }

    /** Back with a finger does not go through what the arrows would. */
    private fun goBack() {
        when {
            narrow && settings != null && !picking -> pick(true)
            settings != null -> go(LIVE, true)
            picking -> pick(false)
            series.isNotEmpty() -> update({ list.requestFocus() }) { Core.leave().coerceAtLeast(0) }
            finding -> find(false)
            player?.small == true -> closePlayer(false)
            narrow && picked && offer.visibility == View.VISIBLE -> unpick()
            else -> { fresh = true; moveTaskToBack(true) }
        }
    }

    private var swallow = 0
    private var asked = 0L

    /** One Back too many must not close the app. */
    private fun leave() {
        val time = SystemClock.elapsedRealtime()
        if (built && time - asked > 4000) {
            asked = time
            return hint("Press Back once more to close IPanaTV", 4000)
        }
        asked = 0
        hint?.let { root.removeView(it) }
        fresh = true
        moveTaskToBack(true)
    }

    override fun onStop() {
        super.onStop()
        rest()
        val view = player
        // Android keeps an app that was left, often for hours. Coming back to it then begins anew, and
        // after a channel too. After a short look elsewhere everything is as it was.
        if (view?.play?.live == true) fresh = true
        left = SystemClock.elapsedRealtime()
        if (view != null) closePlayer(false)
        // What was watched has to be on the disk before Android may end the app. It allows five seconds.
        runCatching { work.submit {}.get(2, TimeUnit.SECONDS) }
        leaving?.await()
        shows = false
        Reminders.shown = false
        if (choosing || visiting || google?.isAttachedToWindow == true) { visiting = false; return }
        closeMenu()
        work.execute { if (built) { Waker.arm(this); Core.keepReminders(); Reminders.arm(this) }; Core.lock(); Core.lastCall() }
    }

    /** The app is on the screen. */
    private var shows = false
    private var left = 0L

    override fun onStart() {
        super.onStart()
        shows = true
        Reminders.shown = true
        main.postDelayed({ if (built) remind() }, 2000)
        if (SystemClock.elapsedRealtime() - left > 30 * 60_000) fresh = true
        // What is locked was locked when the app was left.
        if (built) locked {
            if (!built) return@locked build()
            update({ if (shut) side.requestFocus() }) { here }
            if (fresh && !choosing) begin()
        }
    }

    // How it all looks

    private fun drawPlace(c: Canvas, r: RectF, n: Int, on: Boolean) {
        val focus = rail.isFocused
        val (icon, name) = PLACES[n]
        if (on) look.fill(c, r, look.raised, 9f)
        if (on && focus) look.frame(c, r, look.accentLine, 2f, 9f)
        val color = if (rail.skip(n)) look.line else if (on) look.accentLine else look.muted
        look.icon(c, icon, r.centerX(), r.top + 19 * dp, 23f, color)
        look.textMiddle(c, r.centerX(), r.top + 41 * dp, name, 13f, color, on)
        if (n == SETTINGS && updates.found != null || places.getOrNull(n + 1) == 2) look.dot(c, r.right - 20 * dp, r.top + 9 * dp)
    }

    private fun drawSide(c: Canvas, r: RectF, n: Int, on: Boolean) {
        val s = sides.getOrNull(n) ?: return
        if (on) look.fill(c, r, look.raised, 7f)
        if (on && side.isFocused) look.frame(c, r, look.accentLine, if (side.carry != null) 4f else 2f, 7f)
        val y = r.centerY()
        val taken = look.sideEnd(c, r.right - 10 * dp, y, s)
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
        look.text(c, x, y, r.right - x - 34 * dp, if (e.on && e.icon == null) "✓  ${e.name}" else e.name, 17f, look.text, on)
        if (e.more) look.icon(c, Icon.RIGHT, r.right - 16 * dp, y, 20f, look.muted)
    }

    /** The channel at the left of the TV guide. */
    /** Returns the name if it did not fit. */
    private fun drawChannel(c: Canvas, r: RectF, n: Int, on: Boolean): String {
        val row = row(n) ?: return ""
        if (on) look.fill(c, r, look.raised, 7f)
        val y = r.centerY()
        box.set(r.left + 6 * dp, y - 16 * dp, r.left + 54 * dp, y + 16 * dp)
        picture(c, box, row)
        val plays = plays(n)
        if (plays) look.icon(c, Icon.PLAY, r.right - 13 * dp, y, 15f, look.accentLine)
        val room = r.width() - (if (plays) 88 else 68) * dp
        // A small line below the name, only where there is something to say.
        val (x, below) = r.left + 62 * dp to y + 11 * dp
        if (row.keeps) look.icon(c, Icon.AGAIN, x + 7 * dp, below, 14f, look.accentLine)
        look.text(c, x + (if (row.keeps) 20 else 0) * dp, below, room - 20 * dp, row.number, 12f, look.muted)
        return if (look.text(c, x, if (row.keeps || row.number.isNotEmpty()) y - 8 * dp else y, room, row.title, 14.5f, look.text, true) < room) "" else row.title
    }

    private fun drawDetails(c: Canvas, whole: Float) {
        val a = about ?: return
        val w = if (player?.small == true) whole - columns.translationX - (BOX_WIDTH + 14) * dp else if (narrow) whole else whole - listOf(star, info).count { it.visibility == View.VISIBLE } * (STAR + 5) * dp
        val x = 8 * dp
        if (narrow) {
            look.text(c, x, 15 * dp, w - 2 * x, a.title, 19f, look.text, true)
            look.lines(c, x, 29 * dp, w - 2 * x, a.facts, 14f, look.muted, 2)
            val high = look.high(w - 2 * x, a.facts, 14f, 2)
            return look.lines(c, x, 33 * dp + high, w - 2 * x, a.text, 14.5f, look.text, if (high > 24 * dp) 3 else 4)
        }
        // The name of an opened series stands above already.
        val up = if (telling()) 26 else 0
        if (up > 0) c.translate(0f, -up * dp) else look.text(c, x, 15 * dp, w - 2 * x, a.title, 20f, look.text, true)
        look.text(c, x, 39 * dp, w - 2 * x, a.facts, 14.5f, look.muted)
        if (a.part >= 0) look.progress(c, x, 52 * dp, w - x, a.part, look.accentLine)
        look.lines(c, x, (if (a.part >= 0) 60 else 52) * dp, w - 2 * x, a.text, 14.5f, look.text, if (guiding) (if (askTitles.visibility == View.VISIBLE) 3 else 4) else if (up > 0) 3 else 2)
    }

    private fun drawRow(c: Canvas, r: RectF, n: Int, on: Boolean) = drawRow(c, r, n, on, false)

    private fun drawRow(c: Canvas, r: RectF, n: Int, on: Boolean, over: Boolean) {
        val s = settings.takeIf { !over }
        if (s != null) return drawSetting(c, r, s.getOrNull(n) ?: return, on)
        val focus = on && (over || list.isFocused)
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
        if (touch && !over && row.starts && said[5].isNotEmpty()) {
            // Starts it at once. Everywhere else a touch only chooses.
            box.set(right - 34 * dp, y - 17 * dp, right, y + 17 * dp)
            look.fill(c, box, if (on) look.accent else look.raised, 17f)
            if (!on) look.frame(c, box, look.line, 1f, 17f)
            look.icon(c, Icon.PLAY, box.centerX() + dp, y, 18f, if (on) look.ink else look.text)
            right -= 46 * dp
        }
        if (row.star) {
            look.icon(c, Icon.STAR_FULL, right - 9 * dp, y, 18f, look.accentLine)
            right -= 32 * dp
        }
        if (row.keeps) {
            look.icon(c, Icon.AGAIN, right - 9 * dp, y, 18f, look.muted)
            right -= 28 * dp
        }
        val below = row.text.isNotEmpty()
        val up = if (below) y - (if (row.part >= 0) 14 else 10) * dp else if (row.part >= 0) y - 5 * dp else y
        var taken = look.textEnd(c, right, up, row.end, 14f, if (row.new) look.alert else look.muted)
        if (row.done) {
            look.tick(c, right - taken - 14 * dp, up, 8f)
            taken += 26 * dp
        }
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
            look.textMiddle(c, r.centerX(), r.centerY(), letter, minOf(r.width(), r.height()) / dp * 0.5f, look.muted)
            if (r.width() >= 100 * dp) look.textMiddle(c, r.centerX(), r.bottom - 14 * dp, images.sought(row.logo), 11f, look.muted)
            return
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
        if (row.done) look.tick(c, r.left + 21 * dp, r.top + 21 * dp, 12f)
        else if (row.badge.isNotEmpty()) look.label(c, r.left + 9 * dp, r.top + 9 * dp, row.badge, row.new)
        if (row.part >= 0) look.progress(c, r.left + 4 * dp, bottom + 5 * dp, r.right - 4 * dp, row.part, look.accentLine)
        // The year stands below the title, unless there is something more important to say.
        val year = YEAR.find(row.title)
        val name = if (year != null && year.range.first > 0) row.title.substring(0, year.range.first) else row.title
        val says = row.end.ifEmpty { year?.groupValues?.get(1) ?: "" }
        val note = if (row.beside.isNotEmpty()) listOf(row.beside, says).filter { it.isNotEmpty() }.joinToString("  ·  ") else says
        look.text(c, r.left + 4 * dp, bottom + 18 * dp, r.width() - 8 * dp, name, 14f, look.text, true)
        look.text(c, r.left + 4 * dp, bottom + 36 * dp, r.width() - 8 * dp, note, 12.5f, if (row.new) look.alert else look.muted)
    }

    private fun drawSetting(c: Canvas, r: RectF, s: Line, on: Boolean) {
        val x = r.left + 14 * dp
        val room = r.width() - 28 * dp
        if (s.name.isEmpty()) {
            if (touch) look.lines(c, x, r.top + 12 * dp, room, s.value, 13.5f, look.muted, 3)
            else look.text(c, x, r.centerY(), room, s.value, 14f, look.muted)
            return
        }
        if (on) look.fill(c, r, look.raised, 9f)
        if (on && list.isFocused) look.frame(c, r, look.accentLine, 2f, 9f)
        // What does not fit beside the name stands below it.
        val below = look.width(s.value, 16f) + look.width(s.name, 17f, on) > r.width() - 44 * dp
        val help = if (touch) worded(s.help) else ""
        val y = if (help.isNotEmpty()) r.top + (if (below) 14 else 20) * dp else r.centerY() - (if (below) 10 else 0) * dp
        if (below) {
            look.text(c, x, y, room, s.name, 17f, look.text, on)
            look.text(c, x, y + 20 * dp, room, s.value, 13.5f, look.accentLine)
        } else {
            val taken = look.textEnd(c, r.right - 16 * dp, y, s.value, 16f, look.accentLine)
            look.text(c, x, y, r.width() - 44 * dp - taken, s.name, 17f, look.text, on)
        }
        look.lines(c, x, y + (if (below) 29 else 14) * dp, room, help, 12.5f, look.muted, if (below) 2 else 3)
    }

    private fun drawStatus(c: Canvas, w: Float, y: Float) {
        val clock = SimpleDateFormat("HH:mm", Locale.ROOT).format(Date())
        var right = w - 4 * dp
        // A phone shows the time itself, and has no room for more than what goes on.
        if (!narrow) {
            right -= look.textEnd(c, right, y, clock, 15f, look.text, true) + 20 * dp
            right -= look.textEnd(c, right, y, said[2], 13.5f, look.muted) + 20 * dp
        }
        var left = 16 * dp
        if (recording.isNotEmpty()) {
            val (name, _, state) = fields(recording)
            look.dot(c, left + 2 * dp, y)
            left += 14 * dp + look.text(c, left + 14 * dp, y, right - left, "Recording $name  ·  $state", 13.5f, look.text) + 20 * dp
        }
        val taken = if (settings != null || narrow) 0f else look.text(c, left, y, right - left, said[0], 13.5f, look.muted) + 20 * dp
        look.text(c, left + taken, y, right - left - taken, worded(said[1]).ifEmpty { if (strayed && !touch) "Back returns to ${player?.play?.title}" + (if (telling.isEmpty()) "" else "  ·  $telling") else telling }.ifEmpty { if (fetching.isNotEmpty()) "Refreshing the $fetching…" else "" }, 13.5f, look.text)
    }

    private companion object {
        const val LIGHT = android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
        /** The height of a row. */
        const val ROW = 56f
        /** The height of what is told about the chosen title. */
        const val DETAILS = 108
        /** The width and height of the star. */
        const val STAR = 40
        /** The same height for all by touch in an upright screen, so that the list stays where it is. */
        const val TOLD = 134
        /** So wide is the button of a row that starts it. */
        const val PLAYS = 60f
        /** Where a channel plays beside the guide. */
        const val BOX_WIDTH = 256
        const val BOX_HEIGHT = 144
        const val FIELD = 1
        const val SAVE = 1
        const val OPEN = 2
        const val OUTSIDE = 3
        /** At the end of a title: "(2024)" */
        val YEAR = Regex("\\s*[(\\[]((?:19|20)\\d\\d)[)\\]]\\s*$")
    }
}
