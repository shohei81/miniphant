package dev.miniphant.app

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.mphant_ffi.HubException
import uniffi.mphant_ffi.NewSession

/** The shell beside each agent's session, as on the desktop: opened once, and come back to as long as it runs. */
class Shells(private val hubs: HubRepository, private val habits: Habits) {
    /** Two taps open one. */
    private val opening = Mutex()

    /** The shell of [session]: the one it has, or else a new one in its folder. */
    @Throws(HubException::class)
    suspend fun of(session: SessionKey): SessionKey = opening.withLock {
        val there = hubs.machines.value.find { it.id == session.machineId }?.sessions.orEmpty()
        fun runs(id: String) = there.any { it.id == id }
        val known = habits.shells.value
        val shell = known[session]?.takeIf(::runs) ?: hubs.newSession(
            session.machineId,
            NewSession(there.find { it.id == session.sessionId }?.cwd ?: "~"),
        ).also { opened ->
            // Those of sessions that have ended are forgotten.
            val rest = known.filterKeys { it.machineId != session.machineId || runs(it.sessionId) }
            habits.shells.value = rest + (session to opened)
        }
        SessionKey(session.machineId, shell)
    }
}
