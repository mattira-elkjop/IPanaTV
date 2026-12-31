package io.github.mattira_elkjop.ipanatv.samsung

/** What went wrong and what to do next, in words for the user. */
class Trouble(val kind: Kind, message: String) : Exception(message) {
    enum class Kind {
        /** The TV can't be reached. */
        OFF,
        /** Developer mode is off, or meant for another device, or the TV wasn't restarted since. */
        MODE, ADDRESS, RESTART,
        /** The TV is too old, or answers in a way that is not known. */
        TV,
        /** The connection ended while something was going on. */
        BROKEN,
        /** Nothing came of the sign-in, or Samsung gave no certificate. */
        SIGN_IN, SAMSUNG,
        /** The user's own key is there and can't be used at the moment, or ever. */
        KEY_LOCKED, KEY_DAMAGED,
        /** The TV has the app from somebody with another key. */
        OTHER_KEY,
        /** The TV doesn't accept the certificate. */
        CERTIFICATE, CLOCK,
        /** The TV has no room, or refuses for another reason. */
        FULL, REFUSED,
        FILE, INTERNET, STOPPED,
    }
}
