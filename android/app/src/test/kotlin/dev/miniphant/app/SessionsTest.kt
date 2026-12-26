package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionStatus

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

    @Test
    fun a_place_is_the_repository_else_the_folder() {
        assertEquals("miniphant · main", session().place)
        assertEquals("miniphant", session(repo = null).place)
    }
}
