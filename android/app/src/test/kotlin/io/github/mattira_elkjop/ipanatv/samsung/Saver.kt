package io.github.mattira_elkjop.ipanatv.samsung

import java.io.File

/** Saves one key and then the other until it is stopped, for `KeysTest`. */
fun main(args: Array<String>) {
    val at = File(args[0])
    val lock = Lock()
    val keys = Keys(Vault(at, lock::seal, lock::open))
    val all = listOf("other", "one").map { File(at, it).readBytes() }
    println("ready")
    while (true) for (b in all) keys.take(b, true)
}
