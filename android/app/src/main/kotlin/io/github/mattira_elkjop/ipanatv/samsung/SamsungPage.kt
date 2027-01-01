package io.github.mattira_elkjop.ipanatv.samsung

import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.SpannableString
import android.text.style.RelativeSizeSpan
import android.view.View
import android.widget.TextView
import io.github.mattira_elkjop.ipanatv.Core
import io.github.mattira_elkjop.ipanatv.Entry
import io.github.mattira_elkjop.ipanatv.Handover
import io.github.mattira_elkjop.ipanatv.Safe
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.text.DateFormat
import java.util.Date
import kotlin.concurrent.thread

/** What the settings page needs of the window that it is in. */
interface Room {
    /** An empty page for reading, over everything. */
    fun page(size: Float): TextView
    fun menu(name: String, all: List<Entry>)
    fun hint(text: String, time: Long)
    /** Asks for some words. Each name begins with `s` for a secret, `n` for a number or `t` for other text. `then` returns what is wrong with them, or nothing. */
    fun ask(title: String, text: String, names: List<String>, then: (List<String>) -> String)
    /** The settings have changed. */
    fun again()
    /** The user is sent to another app and comes back, or something goes on that must not end with a look elsewhere. */
    fun away(on: Boolean)
    /** Holds the playlists and the history ready for the TV. */
    fun send()
}

/** A line of the settings, as `Line` in `MainActivity`. */
class Setting(val name: String, val value: String = "", val help: String = "", val more: String = "", val press: (() -> Unit)? = null)

/** The settings page of phones and tablets that puts IPanaTV on a Samsung TV: `Installer` with what the user sees of it. */
class SamsungPage(private val activity: Activity, private val room: Room) {
    private val main = Handler(Looper.getMainLooper())
    private val keys by lazy { Keys(Vault(File(activity.filesDir, "samsung"), Safe::protect, Safe::unprotect)) }

    /** What is saved. Opening it takes a moment, so it is looked at beside the screen. */
    private class State(val key: Found, val tvs: List<Known>, val shared: String, val others: List<String>, val came: Boolean) {
        /** The chosen one. */
        val tv = tvs.lastOrNull()
        val installed = tvs.filter { it.version.isNotEmpty() }.sortedBy { it.name.lowercase() }
    }
    private var state: State? = null
    private var looking = false

    /** Something goes on that a turned phone must not end. */
    var busy = false
        private set

    private fun <T> later(slow: () -> T, then: (T) -> Unit) {
        thread(isDaemon = true) {
            val result = slow()
            main.post { if (!activity.isDestroyed) then(result) }
        }
    }

    private fun look(then: () -> Unit) {
        if (looking) return
        looking = true
        later(::saved) {
            looking = false
            state = it
            then()
            if (it.came) room.hint("This phone now has your TV key, from your sync.", 8000)
        }
    }

    /** Also takes the key from the user's sync, where there is none here: with a new one, TVs would take no updates. */
    private fun saved(): State {
        var own = keys.give()?.decodeToString() ?: ""
        var all = Core.tvKeys(own)
        val came = keys.author().first == Found.Nothing && all.drop(1).any { keys.take(it.toByteArray()) == Keys.Taken.NEW }
        if (came) {
            own = keys.give()?.decodeToString() ?: ""
            all = Core.tvKeys(own)
        }
        return State(keys.author().first, keys.tvs(), all.firstOrNull() ?: "", all.drop(1).filter { keys.holds(it.toByteArray()) != true }, came)
    }

    private fun changed() = look { room.again() }

    fun lines(): List<Setting> {
        val now = state ?: return listOf(Setting("", "Looking for your TV key…")).also { changed() }
        val tv = now.tv
        val renew = tv != null && due(tv)
        val there = !tv?.version.isNullOrEmpty()
        return listOfNotNull(
            Setting("", "Puts IPanaTV on Samsung TVs from 2020 or newer, over your home network. Do the three steps for each TV."),
            Setting("1. Turn on developer mode", "", "Needed once, on the TV. Tap for the steps.") { developer() },
            Setting("2. Find my TV", tv?.name ?: "", "Turn on the TV first. It has to be on the same network as this phone.") { find() },
            Setting(
                if (renew) "3. Renew and update on the TV" else if (there) "3. Update on the TV" else "3. Install on the TV",
                if (there) "Version ${tv?.version}" else "",
                if (renew) "Makes a new certificate and keeps the TV's watch history. You sign in to Samsung once more."
                else if (there) "Keeps the watch history on the TV." else "You sign in to Samsung once. A free account is enough.",
                "A Samsung TV only takes apps that are signed for it. IPanaTV asks Samsung for a certificate of your own, which lasts about a year. For that you sign in on Samsung's own page. " +
                    "IPanaTV doesn't read or keep your password, and forgets the sign-in when the certificate is there. Samsung learns the number of your TV and puts your email address into the certificate. The app comes from the project's page on GitHub.",
            ) { tv?.let { fromProject(listOf(it)) } ?: room.hint("Find your TV first, in step 2.", 6000) },
            *installed(now),
            Setting("Samsung sign-in opens in", if (inside) "IPanaTV" else "Your browser", "Change this if the browser doesn't lead back to IPanaTV after the sign-in.",
                "Your browser is the safer choice, because IPanaTV can't see what you type there. Some browsers don't let Samsung's page lead back to IPanaTV. Then the page can open inside IPanaTV instead. It is still Samsung's own page, IPanaTV doesn't read or keep your password, and what the page saves is deleted afterwards.") { inside = !inside; room.again() },
            if (there) Setting("Send playlists and history", "", "To IPanaTV on the TV: it asks for the number that this phone then shows.") { room.send() } else null,
            Setting("Install from a file…", "", "Takes an IPanaTV file for Samsung TVs (.wgt) from this phone.") { choose(APP) },
            if (now.key is Found.Here) Setting("Save the TV key…", "", "Keep the file outside this phone. If the key is lost, updates delete the TV's watch history.",
                "One key is for all your TVs. It says that updates come from you. This phone made it, and only this phone has it. The TV takes an update only with the same key. With another one, IPanaTV has to be deleted on the TV first, and its watch history goes with it, unless the sync there is turned on.") { save() } else null,
            if (now.key is Found.Here && now.shared.isNotEmpty()) Setting("Include the TV key in your sync", if (now.shared == "1") "On" else "Off", "So you keep it if this phone is lost, and your other devices can update the TV too.",
                "The key is encrypted with your sync password. Whoever has both could sign apps for your TV. If you turn this off, the key is removed from the synced data and stays on the devices that have it.") { later({ Core.shareTvKey(now.shared != "1") }) { changed() } } else null,
            Setting("Restore the TV key…", "", if (now.others.isEmpty()) "Takes the key from a file that you saved on this or another device." else "Takes the key from your sync, or from a file that you saved.") { bring(now.others) },
            if (now.key == Found.Damaged) Setting("Make a new TV key", "", "Only if the old one is lost. Restore it from your file if you have one.") { anew() } else null,
        )
    }

    private fun due(tv: Known) = tv.version.isNotEmpty() && tv.ends > 0 && Keys.daysLeft(tv.ends, System.currentTimeMillis()) != null

    /** Every TV with its own version and its own certificate. */
    private fun installed(now: State): Array<Setting> {
        val old = Keys.behind(now.installed, version).toSet()
        val all = now.installed.map { tv ->
            Setting(tv.name, if (tv in old) "${tv.version}, $version is here" else if (Keys.updatesItself(tv)) "Updates itself" else tv.version,
                if (tv.ends > 0) "Certificate ${if (tv.ends > System.currentTimeMillis()) "until" else "ended on"} ${date(tv.ends)}" else "",
                "IPanaTV on this TV works without a new certificate, but updates need one. This phone reminds you a month before the end. Renewing is the same as updating, and keeps the watch history on the TV.") {
                room.menu(tv.name, listOf(
                    Entry(if (due(tv)) "Renew and update" else "Update IPanaTV") { fromProject(listOf(tv)) },
                    Entry("Remove from this list") { later({ keys.forget(tv) }) { changed(); room.hint("${tv.name} is no longer in the list. IPanaTV stays on the TV.", 8000) } },
                ))
            }
        }
        val every = if (all.size > 1) listOf(Setting("Update all TVs", "", "One after the other. Turn them all on first.") { fromProject(now.installed) }) else listOf()
        return (all + every).toTypedArray()
    }

    private val version by lazy { runCatching { activity.packageManager.getPackageInfo(activity.packageName, 0).versionName }.getOrNull() ?: "" }

    private var reminded = 0L

    /** Speaks of certificates that end soon, once a day, and once of TVs with an older version than this phone. Called now and then while nothing else is on the screen. */
    fun remind() {
        val time = SystemClock.elapsedRealtime()
        if (busy || reminded > 0 && time - reminded < Keys.DAY) return
        reminded = time
        look {
            val tvs = state?.tvs ?: return@look
            val ending = Keys.reminder(tvs, System.currentTimeMillis())
            if (ending.isNotEmpty()) return@look room.hint(ending, 12_000)
            val told = activity.getSharedPreferences("samsung", Activity.MODE_PRIVATE)
            val old = Keys.behind(tvs, version)
            if (old.isEmpty() || told.getString("told", "") == version) return@look
            told.edit().putString("told", version).apply()
            room.hint("IPanaTV $version can be installed on ${old.joinToString(" and ") { it.name }} too. Go to Settings, Samsung TV.", 12_000)
        }
    }

    private fun date(ms: Long) = DateFormat.getDateInstance(DateFormat.LONG).format(Date(ms))

    // The TV

    private fun developer() {
        val own = Handover.own()
        val text = room.page(18f)
        if (own == null) { text.text = "This phone isn't connected to your home network. Turn on Wi-Fi, then come back here."; return }
        val before = "On the TV:\n\n1. Open Apps. If it is part of the home screen, as on newer TVs, scroll all the way down and open App Settings.\n2. Type 12345 with the remote. If it has no numbers, open the numbers on the screen with its 123 button. A window for developer mode opens.\n3. Turn on Developer mode, and type this phone's address there:\n\n"
        val after = "\n\n4. Choose OK.\n5. Hold the power button on the remote until the TV restarts. Turning it off and on is not enough.\n\nLeave developer mode on afterwards: turning it off can remove the app from the TV.\n\nThen go back and find your TV. If this phone gets another address later, do this again with the new one."
        text.text = SpannableString(before + own + after).apply { setSpan(RelativeSizeSpan(2f), before.length, before.length + own.length, 0) }
    }

    private fun find() {
        val own = Handover.own() ?: return room.hint("This phone isn't connected to your home network. Turn on Wi-Fi, then try again.", 8000)
        val text = room.page(20f)
        text.text = "Looking for Samsung TVs in your network…"
        later({ Television.find(own, stopped = { !text.isAttachedToWindow }) }) { all ->
            if (!text.isAttachedToWindow) return@later
            room.menu(
                if (all.isEmpty()) "No Samsung TV found. Is it on?" else "Which TV?",
                all.map { tv -> Entry(tv.name + (if (tv.model.isEmpty()) "" else ", ${tv.model}")) { chosen(tv) } } +
                    listOf(Entry("Look again") { find() }, Entry("Type the TV's address…") { type() }),
            )
        }
    }

    private fun type() = room.ask("The TV's address", "The TV shows it in its settings: Connection, Network, Network status, IP settings.", listOf("tFor example 192.168.1.20")) { (typed) ->
        val ip = typed.trim()
        if (!Television.isAddress(ip)) return@ask "This isn't an address. It has four numbers with dots between them."
        room.hint("Looking for the TV…", 8000)
        later({ Television.look(ip) }) { tv -> if (tv != null) chosen(tv) else room.hint("No Samsung TV answers at $ip. Turn on the TV and check the address.", 8000) }
        ""
    }

    private fun chosen(tv: Television) = later({
        // Its address may be another one than last time.
        val known = keys.known(tv.ip, tv.name, tv.mark)
        keys.keepTv(Known(known?.id ?: "", tv.name, tv.ip, known?.version ?: "", known?.ends ?: 0, tv.mark))
        (Television.own(tv.ip) ?: Handover.own())?.let { tv.lacks(it) }?.message ?: "${tv.name} is ready. Go on with step 3."
    }) { said -> changed(); room.hint(said, 12_000) }

    // Installing

    private fun fromProject(tvs: List<Known>) = install(tvs) { tell, stopped ->
        tell("Looking for the newest version…")
        val app = activity.packageManager.getApplicationInfo(activity.packageName, PackageManager.GET_META_DATA)
        // It stands beside the file for this app's own updates.
        val new = Release.newest(app.metaData.getString("updates")!!.replace("android/latest.json", "tizen/latest.json"))
        new.fetch({ tell("Downloading IPanaTV ${new.version}… $it %") }, stopped)
    }

    /** One TV after the other. What goes wrong with one doesn't keep the others from it. */
    private fun install(tvs: List<Known>, file: ((String) -> Unit, () -> Boolean) -> ByteArray) {
        if (busy) return
        if (tvs.isEmpty()) return room.hint("Find your TV first, in step 2.", 6000)
        val first = state?.key == Found.Nothing
        val text = room.page(20f)
        text.keepScreenOn = true
        // A tap closes such a page, which would end the installing. Only going back does that here.
        (text.parent as View).isClickable = false
        busy = true
        room.away(true)
        // The page is there for as long as the user wants this.
        var stop = false
        val gone = object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) {}
            override fun onViewDetachedFromWindow(v: View) { stop = true }
        }
        text.addOnAttachStateChangeListener(gone)
        fun tell(s: String) { main.post { text.text = "$s\n\nStay on this page until it is done. Go back to stop." } }
        thread(isDaemon = true) {
            val said = try {
                val authorities = listOf("author", "distributor").map { n -> activity.assets.open("samsung/$n.pem").use { Certificates.all(it.readBytes()).single() } }
                val app = file(::tell) { stop }
                val installer = Installer(keys, Samsung(authorities))
                tvs.joinToString("\n\n") { tv ->
                    val front = if (tvs.size > 1) "${tv.name}: " else ""
                    try {
                        val done = installer.install(tv.ip, app, { signIn(text) { stop } }, { stop }) { tell(front + it) }
                        "IPanaTV ${done.version} is on ${done.name}. Its certificate lasts until ${date(done.ends)}, and this phone reminds you a month before."
                    } catch (e: Trouble) {
                        if (tvs.size == 1 || e.kind == Trouble.Kind.STOPPED) throw e
                        front + e.message
                    }
                } + (if (first && keys.author().second != null) "\n\nNow go back and choose \"Save the TV key\". Without that key, updates delete the TV's watch history." else "")
            } catch (e: Trouble) {
                e.message!!
            } catch (e: Exception) {
                "Something unexpected went wrong: ${e.javaClass.simpleName}. Try again. If it stays so, report it on the project's page."
            }
            main.post {
                busy = false
                if (activity.isDestroyed) return@post
                text.keepScreenOn = false
                text.setOnClickListener(null)
                text.isClickable = false
                (text.parent as? View)?.isClickable = true
                text.text = said
                text.removeOnAttachStateChangeListener(gone)
                room.away(false)
                // The phone was turned meanwhile, which makes everything anew.
                if (!stop && !text.isAttachedToWindow) room.hint(said, 12_000)
                changed()
            }
        }
    }

    /** Called beside the screen. The browser opens over the app, which waits below it for the end of the sign-in. */
    private fun signIn(text: TextView, stopped: () -> Boolean): Token? = SignIn().use { door ->
        main.post {
            text.text = "Sign in to Samsung on the page that opens now, then come back here.\n\nIf no page opens, tap here."
            text.setOnClickListener { browser() }
            browser()
        }
        val token = door.wait(stopped)
        main.post {
            sheet?.dismiss()
            text.setOnClickListener(null)
            text.isClickable = false
            // Back from the browser. Android may not allow it, and then the page there says what to do.
            if (token != null) runCatching { activity.startActivity(Intent(activity, activity.javaClass).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)) }
        }
        token
    }

    /** As a tab of the browser above this app, where it can do that, so that Android keeps the app awake below it. */
    private fun browser() {
        if (inside) return window()
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(SignIn.ADDRESS)).putExtras(Bundle().apply { putBinder("android.support.customtabs.extra.SESSION", null) })
        runCatching { activity.startActivity(intent) }.onFailure { room.hint("There is no browser on this phone. Install one, then try again.", 8000) }
    }

    private var inside = false
    private var sheet: android.app.Dialog? = null

    /** Samsung's page inside the app, for browsers that don't lead back from it. */
    @android.annotation.SuppressLint("SetJavaScriptEnabled")
    private fun window() {
        sheet?.dismiss()
        val web = runCatching { android.webkit.WebView(activity) }.getOrNull() ?: return room.hint("This phone can't show the page inside IPanaTV. Choose your browser instead.", 8000)
        web.settings.javaScriptEnabled = true
        web.settings.domStorageEnabled = true
        // Its last step leads from Samsung's page to this phone itself.
        web.settings.mixedContentMode = android.webkit.WebSettings.MIXED_CONTENT_ALWAYS_ALLOW
        web.webViewClient = android.webkit.WebViewClient()
        sheet = android.app.Dialog(activity, android.R.style.Theme_DeviceDefault_Light_NoActionBar).apply {
            setContentView(web)
            setOnDismissListener {
                android.webkit.CookieManager.getInstance().removeAllCookies(null)
                android.webkit.WebStorage.getInstance().deleteAllData()
                web.clearCache(true)
                web.destroy()
                sheet = null
            }
            show()
            // Without this the keyboard would cover what is typed.
            window?.setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        }
        web.loadUrl(SignIn.ADDRESS)
    }

    // The key

    private var held: ByteArray? = null

    private fun save() = room.ask("Password for the TV key", "At least 8 characters. Write it down: it can't be recovered.", listOf("sPassword", "sThe same again")) { (one, two) ->
        when {
            one.length < 8 -> "The password needs at least 8 characters."
            one != two -> "The two passwords are not the same."
            else -> {
                room.hint("Encrypting the key…", 20_000)
                later({ keys.give()?.let { KeyFile.seal(one, it) } }) { file ->
                    if (file == null) return@later room.hint("The key can't be opened right now. Nothing is lost. Restart this phone, then try again.", 8000)
                    held = file
                    choose(SAVE)
                }
                ""
            }
        }
    }

    private fun bring(others: List<String>) {
        if (others.isEmpty()) return choose(RESTORE)
        room.menu("Restore the TV key", others.mapIndexed { n, key -> Entry(if (others.size > 1) "From your sync, key ${n + 1}" else "From your sync") { take(key.toByteArray(), false) } } + Entry("From a file…") { choose(RESTORE) })
    }

    private fun restore(file: ByteArray) {
        if (!KeyFile.isOne(file)) return room.hint("This file has no TV key in it. Choose the one named ${KeyFile.NAME}.", 8000)
        room.ask("Password of the TV key", "The one that you chose when you saved it.", listOf("sPassword")) { (password) ->
            room.hint("Opening the key…", 20_000)
            later({ KeyFile.open(password, file) }) { key ->
                if (key == null) { room.hint("The password is wrong, or the file is damaged. Try again.", 8000); restore(file) } else take(key, false)
            }
            ""
        }
    }

    private fun take(key: ByteArray, instead: Boolean): Unit = later({ keys.take(key, instead) }) { now ->
        when (now) {
            Keys.Taken.NEW -> room.hint("TV key restored.", 6000)
            Keys.Taken.SAME -> room.hint("This phone has the same key already.", 6000)
            Keys.Taken.OTHER -> room.menu("This phone has another key", listOf(
                Entry("Keep the key on this phone") {},
                Entry("Use the other key") { take(key, true) },
            ))
            Keys.Taken.WRONG -> room.hint("This key is damaged. Try another copy of it.", 8000)
            Keys.Taken.FAILED -> room.hint("The key couldn't be saved. The old one is still there. Free up space on this phone, then try again.", 8000)
        }
        changed()
    }

    private fun anew() = room.menu("TVs with the old key take no updates from a new one", listOf(
        Entry("Not now") {},
        Entry("Make a new key") { later({ keys.giveUp() }) { room.hint(if (it) "Go on with step 3, which makes the new key." else "The old key is still there. Nothing has changed.", 8000); changed() } },
    ))

    // Files

    private fun choose(code: Int) {
        val intent = Intent(if (code == SAVE) Intent.ACTION_CREATE_DOCUMENT else Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType(if (code == SAVE) "application/octet-stream" else "*/*")
        if (code == SAVE) intent.putExtra(Intent.EXTRA_TITLE, KeyFile.NAME)
        room.away(true)
        @Suppress("DEPRECATION")
        runCatching { activity.startActivityForResult(intent, code) }.onFailure { room.away(false); room.hint("This device has no app for choosing files. Install a file manager, then try again.", 8000) }
    }

    /** True if this answer of another app was meant for here. */
    fun result(code: Int, file: Uri?): Boolean {
        if (code !in SAVE..APP) return false
        room.away(false)
        val bytes = held
        held = null
        if (file == null) return true
        if (code == SAVE) {
            if (bytes == null) room.hint("The key wasn't saved. Try again.", 6000)
            else later({ runCatching { activity.contentResolver.openOutputStream(file, "wt")!!.use { it.write(bytes) } }.isSuccess }) {
                room.hint(if (it) "TV key saved. Keep the file outside this phone too." else "The key couldn't be saved there. Try another place.", 8000)
            }
            return true
        }
        later({ runCatching { read(file, if (code == APP) 100_000_000 else 1_000_000) }.getOrNull() }) { came ->
            when {
                came == null -> room.hint("The file couldn't be read. Try another one.", 6000)
                code == APP -> install(listOfNotNull(state?.tv)) { _, _ -> came }
                else -> restore(came)
            }
        }
        return true
    }

    private fun read(file: Uri, most: Int): ByteArray = activity.contentResolver.openInputStream(file)!!.use { from ->
        val out = ByteArrayOutputStream()
        val part = ByteArray(1 shl 16)
        while (true) {
            val n = from.read(part)
            if (n < 0) break
            out.write(part, 0, n)
            if (out.size() > most) throw IOException()
        }
        out.toByteArray()
    }

    private companion object {
        const val SAVE = 41
        const val RESTORE = 42
        const val APP = 43
    }
}
