package io.github.mattira_elkjop.ipanatv

/** The shared core in Rust, `android/native`. All but the short questions about a row take time. */
object Core {
    init {
        System.loadLibrary("ipanatv")
    }

    /** Before anything else. Whether there is a playlist already. */
    external fun start(folder: String, safe: Class<Safe>): Boolean
    /** These two return what is wrong, or nothing. */
    external fun add(link: String, user: String, password: String): String
    external fun load(refresh: Boolean): String
    external fun took(): String
    external fun groups(section: Int): Array<String>
    external fun show(section: Int, group: Int, search: String): Int
    external fun title(row: Int): String
    external fun link(row: Int): String
}
