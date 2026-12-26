package dev.miniphant.app

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** How many entries are kept, the latest. */
private const val KEPT = 200

/** What became of the connections since the app started, the latest first: something to look at when one is not there. */
class ConnectionLog {
    /** [at] is in milliseconds since the Unix epoch. */
    data class Entry(val at: Long, val machine: String, val text: String, val failed: Boolean)

    private val kept = MutableStateFlow(emptyList<Entry>())
    val entries: StateFlow<List<Entry>> = kept.asStateFlow()

    fun add(machine: String, text: String, failed: Boolean) {
        val entry = Entry(System.currentTimeMillis(), machine, text, failed)
        kept.update { entries ->
            // A machine that stays away says so with every attempt; the last one is enough.
            val before = entries.firstOrNull { it.machine == machine }
            val rest = if (failed && before?.failed == true && before.text == text) entries - before else entries
            (listOf(entry) + rest).take(KEPT)
        }
    }
}
