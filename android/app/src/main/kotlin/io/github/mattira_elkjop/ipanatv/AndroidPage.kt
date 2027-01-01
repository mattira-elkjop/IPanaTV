package io.github.mattira_elkjop.ipanatv

import android.app.Activity
import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.View
import io.github.mattira_elkjop.ipanatv.samsung.Room
import io.github.mattira_elkjop.ipanatv.samsung.Setting
import java.net.Inet4Address
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** The settings page of phones and tablets that puts IPanaTV on an Android TV. The core does it: `installer.rs`. */
class AndroidPage(private val activity: Activity, private val room: Room) {
    private val main = Handler(Looper.getMainLooper())

    private class Tv(s: String) {
        private val f = s.split('\u001f')
        val id = f[0]
        val name = f[1]
        val ip = f[2]
        val port = f[3].toInt()
        val version = f[4]
    }
    private var tvs: List<Tv>? = null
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

    private fun changed() {
        if (looking) return
        looking = true
        later({ Core.androids().map(::Tv) }) { looking = false; tvs = it; room.again() }
    }

    fun lines(): List<Setting> {
        val all = tvs ?: return listOf(Setting("", "Looking for your TVs…")).also { changed() }
        val tv = all.lastOrNull()
        val there = !tv?.version.isNullOrEmpty()
        return listOf(
            Setting("", "Puts IPanaTV on a TV or box with Android TV or Google TV, over your home network. Needed once for each: it then updates itself."),
            Setting("1. Turn on debugging", "", "Needed once, on the TV. Tap for the steps.") { steps() },
            Setting("2. Find my TV", tv?.name ?: "", "Keep the page with the code open on the TV, if it has one.") { find() },
            Setting(if (there) "3. Update on the TV" else "3. Install on the TV", if (there) "Version ${tv?.version}" else "", if (there) "Keeps the watch history on the TV." else "Sends the IPanaTV of this phone. Nothing is downloaded.",
                "The TV gets the same version that this phone has, signed with the same key. So it can update itself later, and an IPanaTV that is there already keeps its watch history.") {
                tv?.let { install(it.ip, 0) } ?: room.hint("Find your TV first, in step 2.", 6000)
            },
        ) + all.filter { it.version.isNotEmpty() }.sortedBy { it.name.lowercase() }.map { one ->
            Setting(one.name, "Installed", "Version ${one.version} came from this phone. The TV updates itself.", "If the TV can't update itself, this phone can do it. Debugging has to be on there again.") {
                room.menu(one.name, listOf(
                    Entry("Update IPanaTV") { install(one.ip, 0) },
                    Entry("Remove from this list") { later({ Core.androidForget(one.id) }) { changed(); room.hint("${one.name} is no longer in the list. IPanaTV stays on the TV.", 8000) } },
                ))
            }
        }
    }

    private fun steps() {
        room.page(18f).text = "On the TV:\n\n" +
            "1. Open Settings, System, About. Go down to Android TV OS build and press OK on it seven times, until it says that you are a developer.\n" +
            "2. Go back to System and open Developer options.\n" +
            "3. Turn on Wireless debugging. Then press OK on it and choose Pair device with pairing code. The TV shows a code. Leave it there.\n\n" +
            "No Wireless debugging in the list? Then the TV is older. Turn on USB debugging or Network debugging instead. It shows no code.\n\n" +
            "Then go back here and find your TV.\n\n" +
            "When IPanaTV is on the TV, turn debugging off again. IPanaTV works without it."
    }

    // Finding it

    private class Door(val ip: String, val port: Int, val pairs: Boolean)

    /** Newer TVs tell the network where they listen, and where they wait for the code. */
    private fun told(ms: Long): List<Door> {
        val nsd = activity.getSystemService(Context.NSD_SERVICE) as? NsdManager ?: return listOf()
        val found = ConcurrentHashMap<String, Door>()
        val names = java.util.concurrent.LinkedBlockingQueue<NsdServiceInfo>()
        val all = listOf(PAIRS, CONNECTS).map { kind ->
            object : NsdManager.DiscoveryListener {
                override fun onServiceFound(s: NsdServiceInfo) { names.add(s) }
                override fun onServiceLost(s: NsdServiceInfo) {}
                override fun onDiscoveryStarted(kind: String) {}
                override fun onDiscoveryStopped(kind: String) {}
                override fun onStartDiscoveryFailed(kind: String, code: Int) {}
                override fun onStopDiscoveryFailed(kind: String, code: Int) {}
            }.also { runCatching { nsd.discoverServices(kind, NsdManager.PROTOCOL_DNS_SD, it) } }
        }
        val end = System.nanoTime() + ms * 1_000_000
        while (true) {
            val left = (end - System.nanoTime()) / 1_000_000
            if (left <= 0) break
            val s = names.poll(left, TimeUnit.MILLISECONDS) ?: break
            // Android looks up only one at a time.
            val done = CountDownLatch(1)
            runCatching {
                @Suppress("DEPRECATION")
                nsd.resolveService(s, object : NsdManager.ResolveListener {
                    override fun onResolveFailed(s: NsdServiceInfo, code: Int) { done.countDown() }
                    override fun onServiceResolved(s: NsdServiceInfo) {
                        val at = if (Build.VERSION.SDK_INT >= 34) s.hostAddresses.firstOrNull { it is Inet4Address } else s.host as? Inet4Address
                        val pairs = "pairing" in s.serviceType
                        at?.hostAddress?.let { found["$it $pairs"] = Door(it, s.port, pairs) }
                        done.countDown()
                    }
                })
            }.onFailure { done.countDown() }
            done.await(3, TimeUnit.SECONDS)
        }
        all.forEach { runCatching { nsd.stopServiceDiscovery(it) } }
        return found.values.toList()
    }

    private class Found(val ip: String, val port: Int, val name: String, val kind: Kind)
    private enum class Kind { OLDER, PAIRS, PAIRED }

    private fun find() {
        val own = Handover.own() ?: return room.hint("This phone isn't connected to your home network. Turn on Wi-Fi, then try again.", 8000)
        val text = room.page(20f)
        text.text = "Looking for Android TVs in your network…"
        later({
            var doors = listOf<Door>()
            val asks = thread(isDaemon = true) { doors = told(6000) }
            val older = Core.androidFind(own).map { it.split('\u001f') }.map { (ip, name) -> Found(ip, 0, name, Kind.OLDER) }
            asks.join(12_000)
            // One that waits for a code counts as that, whatever else it offers.
            val newer = doors.filter { it.ip != own }.sortedBy { !it.pairs }.distinctBy { it.ip }.map { Found(it.ip, it.port, Core.androidName(it.ip), if (it.pairs) Kind.PAIRS else Kind.PAIRED) }
            newer + older.filter { o -> newer.none { it.ip == o.ip } }
        }) { all ->
            if (!text.isAttachedToWindow) return@later
            room.menu(
                if (all.isEmpty()) "No Android TV found. Is debugging on, as in step 1?" else "Which TV?",
                all.map { tv -> Entry(tv.name) { chosen(tv) } } + listOf(Entry("Look again") { find() }, Entry("Type the TV's address…") { type() }),
            )
        }
    }

    private fun chosen(tv: Found) = when (tv.kind) {
        Kind.PAIRS -> code(tv.ip, tv.port, tv.name)
        // If this phone isn't paired with it yet, that comes out at step 3.
        else -> later({ Core.androidChoose(tv.ip) }) { changed(); room.hint("${tv.name} is chosen. Go on with step 3.", 8000) }
    }

    private fun code(ip: String, port: Int, name: String) = room.ask("Code of $name", "The 6 digits that the TV shows now.", listOf("nCode")) { (typed) ->
        if (typed.count { it.isDigit() } != 6) return@ask "The code has 6 digits."
        pair(ip, port, typed)
        ""
    }

    private fun pair(ip: String, port: Int, code: String) {
        room.hint("Pairing with the TV…", 30_000)
        later({ Core.androidPair(ip, port, code) }) { wrong ->
            changed()
            if (wrong.isEmpty()) install(ip, 0) else room.hint(wrong, 10_000)
        }
    }

    private fun type() = room.ask("The TV's address", "The TV shows both on the page with the code. An older TV has no code: leave that empty, and take the address from the TV's network settings.", listOf("tAddress, for example 192.168.1.20:37123", "nCode")) { (at, typed) ->
        val ip = at.trim().substringBefore(':')
        val port = at.trim().substringAfter(':', "").toIntOrNull() ?: 0
        when {
            !Regex("\\d{1,3}(\\.\\d{1,3}){3}").matches(ip) -> "This isn't an address. It has four numbers with dots between them."
            typed.isBlank() -> { later({ Core.androidChoose(ip) }) { changed(); room.hint("The TV is chosen. Go on with step 3.", 8000) }; "" }
            port !in 1..65535 -> "The number after the colon belongs to the address. The TV shows it with the code."
            typed.count { it.isDigit() } != 6 -> "The code has 6 digits."
            else -> { pair(ip, port, typed); "" }
        }
    }

    // Installing

    private fun install(ip: String, port: Int) {
        if (busy) return
        val text = room.page(20f)
        text.keepScreenOn = true
        // A tap closes such a page, which would end the installing. Only going back does that here.
        (text.parent as View).isClickable = false
        busy = true
        room.away(true)
        var stop = false
        val gone = object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) {}
            override fun onViewDetachedFromWindow(v: View) { stop = true; Core.androidCourse(true) }
        }
        text.addOnAttachStateChangeListener(gone)
        val look = object : Runnable {
            override fun run() {
                if (!busy) return
                text.text = "${Core.androidCourse(false)}\n\nStay on this page until it is done. Go back to stop."
                main.postDelayed(this, 300)
            }
        }
        main.postDelayed(look, 300)
        later({
            val info = activity.packageManager.getPackageInfo(activity.packageName, 0)
            @Suppress("DEPRECATION")
            val code = if (Build.VERSION.SDK_INT >= 28) info.longVersionCode else info.versionCode.toLong()
            // Where the TV listens now, if it tells that.
            val door = if (port > 0) port else told(2500).firstOrNull { it.ip == ip && !it.pairs }?.port ?: 0
            Core.androidInstall(ip, door, activity.applicationInfo.sourceDir, code, info.versionName ?: "").split('\u001f')
        }) { (kind, what, already) ->
            busy = false
            text.keepScreenOn = false
            (text.parent as? View)?.isClickable = true
            text.removeOnAttachStateChangeListener(gone)
            room.away(false)
            val said = when (kind) {
                "done" -> (if (already == "1") "$what has this version of IPanaTV already." else "IPanaTV is on $what, and opens there now.") +
                    "\n\nYou can turn debugging off on the TV now: Settings, System, Developer options. IPanaTV works without it and updates itself."
                "pair" -> "The TV wants a code first. Open Wireless debugging on the TV and choose Pair device with pairing code. Then go back here and find your TV again, in step 2."
                else -> what
            }
            text.text = said
            // The phone was turned meanwhile, which makes everything anew.
            if (!stop && !text.isAttachedToWindow) room.hint(said, 12_000)
            changed()
        }
    }

    private companion object {
        const val PAIRS = "_adb-tls-pairing._tcp"
        const val CONNECTS = "_adb-tls-connect._tcp"
    }
}
