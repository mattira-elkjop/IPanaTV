package io.github.mattira_elkjop.ipanatv.samsung

import java.io.IOException

/**
 * Everything between a tap on Install and IPanaTV on the TV. An update and a renewal are the same: the author's
 * certificate stays as it is, and the new version goes over the old one, so that the watch history on the TV stays.
 *
 * It never removes the app from a TV, never makes a second author's key while there is one, and has everything
 * saved before the TV is asked for anything. So it can break off anywhere and simply be started again.
 */
class Installer(
    private val keys: Keys,
    private val samsung: Samsung,
    private val ports: Ports = Ports(),
    private val now: () -> Long = System::currentTimeMillis,
) {
    class Done(val name: String, val version: String, val ends: Long)

    /** `signIn` opens Samsung's page and returns what came of it, or null if the user gave up. `tell` is what goes on. */
    fun install(ip: String, file: ByteArray, signIn: () -> Token?, stopped: () -> Boolean = { false }, tell: (String) -> Unit = {}): Done {
        fun going() { if (stopped()) throw Trouble(Trouble.Kind.STOPPED, "Stopped.") }
        val app = Wgt.read(file)
        // First what can fail without the user having done anything for it.
        val (found, own) = keys.author()
        when (found) {
            Found.Locked -> throw Trouble(Trouble.Kind.KEY_LOCKED, "Your key for the TV can't be opened right now. Nothing is lost. Restart this phone, then try again.")
            Found.Damaged -> throw Trouble(Trouble.Kind.KEY_DAMAGED, "Your key for the TV is damaged. Choose \"Restore the TV key\" and take it from your file.")
            else -> {}
        }
        tell("Looking at the TV…")
        val me = Television.own(ip) ?: throw Trouble(Trouble.Kind.OFF, "This phone isn't connected to your home network. Turn on Wi-Fi, then try again.")
        val tv = Television.look(ip, ports) ?: throw Trouble(Trouble.Kind.OFF, "The TV doesn't answer. Turn it on and check that it's on the same network as this phone. If its address has changed, find it again.")
        tv.lacks(me)?.let { throw it }
        val id = on(ip, me) { sdb ->
            older(app.needs, sdb.capability("platform_version"))
            // A slow TV sometimes answers with nothing at first.
            (1..3).firstNotNullOfOrNull { n ->
                if (n > 1) Thread.sleep(500)
                sdb.shell("0 getduid").lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() }?.takeIf { Regex("[A-Za-z0-9]{10,64}").matches(it) }
            } ?: throw Trouble(Trouble.Kind.TV, "The TV doesn't tell its number, which the certificate needs. Restart the TV by holding its power button, then try again.")
        }
        going()

        // The author's is made once. The distributor's is made again for another TV, and in its last month.
        val (saved, tvs) = keys.distributor() ?: (null to listOf())
        var author = own
        var distributor = saved?.takeIf { who -> tvs.any { it.equals(id, true) } && Keys.daysLeft(who.ends, now()) == null }
        val fresh = distributor == null || author == null
        if (fresh) {
            tell("Waiting for your Samsung sign-in…")
            val token = signIn() ?: throw Trouble(Trouble.Kind.STOPPED, "The sign-in was stopped. Nothing has changed on the TV. Try again when you like.")
            tell("Getting your certificate from Samsung…")
            if (author == null) {
                author = samsung.author(token)
                // Without it no update would ever be possible, so nothing goes on before it is safe.
                if (!keys.keep(author)) throw Trouble(Trouble.Kind.KEY_LOCKED, "Your new key for the TV couldn't be saved, so nothing was installed. Free up space on this phone, then try again.")
            }
            if (distributor == null) {
                val all = (listOf(id) + tvs.filter { !it.equals(id, true) }).take(MOST)
                distributor = samsung.distributor(token, all)
                val named = Certificates.tvs(distributor.chain[0]).ifEmpty { all }
                if (!keys.keepDistributor(distributor, named)) throw Trouble(Trouble.Kind.KEY_LOCKED, "Your certificate couldn't be saved, so nothing was installed. Free up space on this phone, then try again.")
            }
        }
        author!!
        distributor!!
        // The TV goes by its own clock, which should say the same as this phone's.
        maxOf(author.begins, distributor.begins).let { if (it > now()) throw Trouble(Trouble.Kind.CLOCK, "Your certificate is only valid in ${(it - now()) / 60_000 + 1} minutes. Try again then. If that seems wrong, check this phone's date and time.") }

        going()
        tell("Preparing the app…")
        val signed = Signer.sign(app, author, distributor)
        on(ip, me) { sdb ->
            val path = sdb.capability("sdk_toolpath").ifEmpty { "/opt/usr/apps/tmp" } + "/IPanaTV.wgt"
            sdb.push(signed, path) { going(); tell("Sending it to the TV… $it %") }
            going()
            tell("Installing on the TV…")
            val said = sdb.shell("0 vd_appinstall ${Wgt.APP} $path", 180_000) { all ->
                Regex("installing\\[(\\d{1,3})]").findAll(all).lastOrNull()?.let { tell("Installing on the TV… ${it.groupValues[1].toInt().coerceAtMost(100)} %") }
            }
            wrong(said, fresh, author.ends < now())?.let { t ->
                // What the TV doesn't take now, it won't take later.
                if (t.kind == Trouble.Kind.CERTIFICATE) keys.dropDistributor()
                throw t
            }
            tell("Opening IPanaTV on the TV…")
            val opened = runCatching { sdb.shell("0 was_execute ${Wgt.APP}") }.getOrDefault("")
            if (!finished(said) && !Regex("\\blaunched\\b").containsMatchIn(opened)) throw Trouble(Trouble.Kind.REFUSED, "The TV didn't say whether it installed IPanaTV. Look for it in the TV's apps. If it isn't there, restart the TV and try again.")
        }
        keys.keepTv(Known(id, tv.name, ip, app.version, distributor.ends, tv.mark))
        return Done(tv.name, app.version, distributor.ends)
    }

    /** Talks to the TV, and says in words if that breaks off. */
    private fun <T> on(ip: String, me: String, work: (Sdb) -> T): T {
        val sdb = try {
            Sdb.connect(ip, ports.sdb)
        } catch (_: IOException) {
            throw Trouble(Trouble.Kind.ADDRESS, "The TV ends the connection. Check that developer mode on the TV has the address $me, and that no other phone or computer is connected to it. Then restart the TV and try again.")
        }
        return try {
            sdb.use(work)
        } catch (_: IOException) {
            throw Trouble(Trouble.Kind.BROKEN, "The connection to the TV broke off. Check that the TV is on and the Wi-Fi works, then try again. Your key and the watch history on the TV are safe.")
        }
    }

    internal companion object {
        /** So many TVs fit into one of Samsung's certificates. */
        private const val MOST = 10

        /** Says it if the app needs a newer TV than this one. */
        fun older(needs: String, has: String) {
            fun numbers(s: String) = s.split('.').mapNotNull { it.toIntOrNull() }
            val (want, there) = numbers(needs) to numbers(has)
            if (want.isEmpty() || there.isEmpty()) return
            for (i in want.indices) {
                val d = want[i] - there.getOrElse(i) { 0 }
                if (d < 0) return
                if (d > 0) throw Trouble(Trouble.Kind.TV, "IPanaTV needs a newer TV: this one has Tizen $has, and Tizen $needs is the oldest that works. Update the TV's software in its settings, if there is an update.")
            }
        }

        fun finished(said: String) = "installing[100]" in said || said.contains("install completed", true)

        /**
         * What the TV's answer means, or null if nothing went wrong. It ends well for the TV's own tools either way, so
         * only the text tells. `fresh` is a certificate from just now, and `over` an author's that has ended. The numbers are known from others who install on these TVs.
         */
        fun wrong(said: String, fresh: Boolean, over: Boolean = false): Trouble? {
            fun has(s: String) = said.contains(s, true)
            fun failed(vararg codes: String) = codes.any { has("install failed[$it]") }
            if (has("download failed[116]")) return Trouble(Trouble.Kind.FULL, "The TV has no room for IPanaTV. Delete an app on the TV that you don't use, then try again.")
            if (!has("install failed[") && !has("val[fail]") && !has("download failed[")) return null
            val number = Regex("failed\\[([^\\]]*)]").find(said)?.groupValues?.get(1) ?: "no number"
            if (failed("118012", "118, -12", "118011", "118, -11", "118022", "118, -22")) {
                val why = has("Check certificate error") && !has("same id and different certificate") && !failed("118022", "118, -22")
                return when {
                    !why -> Trouble(Trouble.Kind.OTHER_KEY, OTHER)
                    has("not valid yet") -> Trouble(Trouble.Kind.CLOCK, "The TV says that your certificate isn't valid yet, so its clock is behind. Set the date and time in the TV's settings, then try again.")
                    // Nobody has reported this so far. A new author's certificate would mean another key.
                    has("expired") && over -> Trouble(Trouble.Kind.REFUSED, "The certificate of your TV key has ended, and the TV no longer takes it. IPanaTV on the TV goes on working as it is. Please report this on the project's page.")
                    // One that was just made can only look old to a TV with a wrong clock.
                    has("expired") && fresh -> Trouble(Trouble.Kind.CLOCK, "The TV says that your new certificate has ended, so its clock is ahead. Set the date and time in the TV's settings, then try again.")
                    has("expired") -> Trouble(Trouble.Kind.CERTIFICATE, "Your certificate has ended. Try again and sign in to Samsung to renew it. The watch history on the TV stays.")
                    else -> Trouble(Trouble.Kind.CERTIFICATE, "The TV doesn't accept your certificate. Check that the TV is connected to the internet and its date and time are right. Then try again and sign in for a new one. The watch history on the TV stays.")
                }
            }
            if (failed("118, -4", "118004")) return Trouble(Trouble.Kind.REFUSED, "The TV doesn't allow this version of IPanaTV (118, -4). Update the TV's software, or wait for a newer IPanaTV.")
            if (failed("118, -19", "118019")) return Trouble(Trouble.Kind.REFUSED, "The TV can't read this version of IPanaTV (118, -19). Update the TV's software, or wait for a newer IPanaTV.")
            return Trouble(Trouble.Kind.REFUSED, "The TV didn't install IPanaTV ($number). Restart the TV by holding its power button, then try again.")
        }

        private const val OTHER = "IPanaTV on this TV was installed with another key, so this phone can't update it. Choose \"Restore the TV key\" and take the key from the phone that installed it. " +
            "If that key is lost, delete IPanaTV on the TV and install it again. That also deletes the watch history on the TV, unless its sync is turned on."
    }
}
