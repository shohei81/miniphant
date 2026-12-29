package dev.miniphant.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionStatus

class NotifierTest {
    private fun session(status: SessionStatus, run: String?, agent: String? = "claude") =
        Session("3", agent, "relay fixes", status, null, "/src", true, null, null, null, null).copy(run = run)

    @Test
    fun an_agent_has_finished_once_it_is_done_with_what_it_did() {
        val works = session(SessionStatus.WORKING, "4-1")
        assertTrue(hasFinished(works, works.copy(status = SessionStatus.DONE)))
        assertFalse("it is no news", hasFinished(null, works.copy(status = SessionStatus.DONE)))
        val shell = session(SessionStatus.WORKING, null, agent = null)
        assertFalse(hasFinished(shell, shell.copy(status = SessionStatus.DONE)))
    }

    @Test
    fun one_that_was_cut_off_by_a_restart_has_not() {
        val works = session(SessionStatus.WORKING, "4-1")
        assertFalse(hasFinished(works, session(SessionStatus.DONE, null)))
        assertFalse(hasFinished(works, session(SessionStatus.DONE, "9-2")))
    }
}
