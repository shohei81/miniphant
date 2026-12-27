package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.Away
import uniffi.mphant_ffi.Machine
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionStatus
import uniffi.mphant_ffi.Status

class SessionsTest {
    private fun session(status: SessionStatus = SessionStatus.IDLE, agent: String? = "claude", repo: String? = "miniphant") =
        Session("3", agent, "relay fixes", status, null, "/Users/me/src/miniphant", true, repo, "main", null, null)

    @Test
    fun a_search_needs_every_word_somewhere() {
        assertTrue(session().matches("code RELAY"))
        assertTrue(session().matches("src/mini"))
        assertTrue(session().matches("  "))
        assertFalse(session().matches("relay codex"))
        assertFalse(session(agent = null).matches("claude"))
    }

    @Test
    fun filters_take_what_they_are_called() {
        val blocked = session(SessionStatus.BLOCKED)
        assertEquals(
            listOf(SessionFilter.All, SessionFilter.Waiting),
            SessionFilter.entries.filter { it.takes(blocked) },
        )
    }

    /** The machine as its hub reports it with this one session. */
    private fun report(session: Session, status: Status = Status.Connected) =
        listOf(MachineState("m", null, "mac", status, Machine("mac", 1u, "0.1.11", true, listOf(session))))

    @Test
    fun the_ongoing_notification_changes_only_with_what_it_counts() {
        val before = report(session()).standing
        assertEquals(Standing(sessions = 1, waiting = 0, machines = 1, connected = 1), before)
        assertEquals(before, report(session(SessionStatus.WORKING).copy(title = "Fixing the relay", activeAt = 1_000u)).standing)
        assertEquals(before, report(session().copy(branch = "fix")).standing)
        assertNotEquals(before, report(session(SessionStatus.BLOCKED)).standing)
        assertNotEquals(before, report(session(), Status.Retrying("asleep", Away.SILENT)).standing)
    }

    @Test
    fun a_place_is_the_repository_else_the_folder() {
        assertEquals("miniphant · main", session().place)
        assertEquals("miniphant", session(repo = null).place)
    }
}
