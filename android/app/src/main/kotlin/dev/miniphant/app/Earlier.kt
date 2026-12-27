package dev.miniphant.app

import uniffi.mphant_ffi.Conversation
import uniffi.mphant_ffi.FoundConversation

/** Hubs list earlier conversations from this protocol on, and look into them from the second. */
private const val LISTS = 19u
private const val SEARCHES = 21u

/** From how many letters on it is worth looking into the conversations. */
private const val LETTERS = 3

/** How much of a line is shown before what was found in it. */
private const val BEFORE = 24

/** The machine can say which conversations its agents kept, and go on with one. */
val MachineState.listsEarlier: Boolean get() = controllable && (snapshot?.protocol ?: 0u) >= LISTS

/** It can also say in which of them something was said. */
val MachineState.searchesEarlier: Boolean get() = controllable && (snapshot?.protocol ?: 0u) >= SEARCHES

/** A conversation an agent kept on [machineId]. */
data class Earlier(val machineId: String, val conversation: Conversation) {
    /** Tells it from every other. */
    val key: String get() = "$machineId/${conversation.agent}/${conversation.id}"
}

/** One in which something was said. */
data class EarlierFound(val earlier: Earlier, val found: FoundConversation)

/** What to look for in what was said; null while it is too little. */
fun soughtInside(query: String): String? = query.trim().takeIf { it.length >= LETTERS }

/** Whether every word of [query] is in its title, its folder or its agent. */
fun Conversation.matches(query: String): Boolean = hasWords(query, listOf(title, cwd, agent, agentName(agent)))

/** Those of [found] that [named] does not have already, the one used last first. */
fun besides(named: List<Earlier>, found: List<EarlierFound>): List<EarlierFound> {
    val there = named.mapTo(HashSet()) { it.key }
    return found.filter { it.earlier.key !in there }.sortedByDescending { it.earlier.conversation.usedAt }
}

/** [line] from shortly before [query] on, so that it is in view. */
fun around(line: String, query: String): String {
    val at = line.indexOf(query, ignoreCase = true)
    return if (at <= BEFORE) line else "…" + line.substring(at - BEFORE).trimStart()
}
