package dev.miniphant.app

import uniffi.mphant_ffi.Subagent
import uniffi.mphant_ffi.SubagentStatus

/** Hubs tell of subagents from this protocol on. */
private const val TELLS = 21u

/** The machine can list the subagents of its sessions. */
val MachineState.tellsSubagents: Boolean get() = connected && (snapshot?.protocol ?: 0u) >= TELLS

/** The conversation of this session's subagent [id], followed and opened like a session's own. */
fun SessionKey.of(id: String) = SessionKey(machineId, "$sessionId/$id")

/** The session itself, where this is a subagent of it. */
val SessionKey.main: SessionKey get() = copy(sessionId = sessionId.substringBefore('/'))

/** Which subagent of its [main] session this is. */
val SessionKey.subagent: String get() = sessionId.substringAfter('/')

/** A subagent, [depth] steps below the session's own agent. */
data class Branch(val subagent: Subagent, val depth: Int)

/**
 * The subagents, given the latest first, as a tree: each above those it
 * started, and before the others where it or one below it is at work. One
 * whose own agent is not among them stands at the top.
 */
fun treeOf(subagents: List<Subagent>): List<Branch> {
    val ids = subagents.mapTo(HashSet()) { it.id }
    val below = subagents.groupBy { one -> one.parent?.takeIf { it in ids } }
    fun works(one: Subagent): Boolean = one.status == SubagentStatus.WORKING || below[one.id].orEmpty().any(::works)
    fun branches(parent: String?, depth: Int): List<Branch> =
        below[parent].orEmpty().sortedByDescending(::works).flatMap { listOf(Branch(it, depth)) + branches(it.id, depth + 1) }
    return branches(null, 0)
}

/** How long it worked, or works until [now], in milliseconds; null when that is not known. */
fun Subagent.tookMillis(now: Long): ULong? {
    val start = startedAt?.toLong() ?: return null
    val end = endedAt?.toLong()?.times(1000) ?: now.takeIf { status == SubagentStatus.WORKING } ?: return null
    return (end - start * 1000).coerceAtLeast(0).toULong()
}
