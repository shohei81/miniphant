package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.Machine
import uniffi.mphant_ffi.Session
import uniffi.mphant_ffi.SessionStatus
import uniffi.mphant_ffi.Status
import uniffi.mphant_ffi.Unsent
import uniffi.mphant_ffi.WaitingPrompt

class DraftTest {
    private val draft = Draft()

    private fun send(key: Int, text: String, after: Long? = null) {
        draft.text = text
        draft.sent(key.toULong(), after)
    }

    private fun waits(key: Int, text: String, sent: Boolean = false) = WaitingPrompt(key.toULong(), text, sent)

    private fun said(seq: Int, role: ChatRole = ChatRole.USER) = ChatMessage(seq.toULong(), 0, role, "", true, false, null, emptyList())

    private fun missing(vararg messages: ChatMessage) = draft.missing(messages.toList()).map { it.text }

    @Test
    fun what_comes_back_stands_above_what_is_written_and_says_why() {
        send(1, "one")
        send(2, "two")
        draft.heard(listOf(waits(1, "one"), waits(2, "two")))
        draft.text = "three"
        draft.returned(listOf(waits(1, "one"), waits(2, "two")), Unsent.Refused("no"))
        assertEquals("one\n\ntwo\n\nthree", draft.text)
        assertEquals(Unsent.Refused("no"), draft.returned)
        assertTrue(draft.waiting.isEmpty())
    }

    @Test
    fun what_the_user_takes_back_needs_no_reason() {
        send(1, "one")
        draft.giveBack(draft.waiting, why = null)
        assertEquals("one", draft.text)
        assertEquals(null, draft.returned)
    }

    @Test
    fun an_app_that_ends_keeps_what_waits_with_what_is_written() {
        send(1, "one")
        draft.text = "two"
        assertEquals(Kept("one\n\ntwo", cameBack = true), draft.kept())
        assertEquals("one\n\ntwo", Draft(draft.kept()).text)
        // The agent may have it: only the user can tell.
        draft.heard(listOf(waits(1, "one", sent = true)))
        assertEquals(Unsent.Unknown, Draft(draft.kept()).returned)
        // Answered, it is not to be sent again.
        draft.heard(emptyList())
        assertEquals(Kept("two"), draft.kept())
    }

    @Test
    fun an_app_that_ends_keeps_what_was_attached() {
        val there = KeptFile("1", "plan.png", "/tmp/plan.png")
        val onItsWay = KeptFile("2", "notes.txt", null)
        val again = Draft(Kept("look", files = listOf(there, onItsWay)))
        assertEquals("/tmp/plan.png\nlook", again.prompt)
        // The second has yet to arrive.
        assertFalse(again.complete)
        assertEquals(Kept("look", files = listOf(there, onItsWay)), again.kept())
        // What waits for its machine has its files with it, and not as words.
        again.attachments.removeAt(1)
        again.sent(1uL, null)
        assertEquals(Kept("look", cameBack = true, files = listOf(there)), again.kept())
        assertFalse(Kept("", files = listOf(there)).empty)
    }

    @Test
    fun a_connection_that_is_given_up_gives_back_what_it_was_to_send() {
        send(1, "one")
        draft.giveUp()
        assertEquals("one", draft.text)
        assertEquals(null, draft.returned)
        send(2, "two")
        draft.heard(listOf(waits(2, "two", sent = true)))
        draft.giveUp()
        assertEquals("two", draft.text)
        assertEquals(Unsent.Unknown, draft.returned)
    }

    @Test
    fun only_what_came_back_by_itself_outlives_its_session() {
        draft.text = "a thought"
        assertFalse(draft.homeless)
        send(1, "one")
        draft.giveBack(draft.waiting, why = null)
        assertFalse(draft.homeless)
        send(2, "two")
        draft.returned(listOf(waits(2, "two")), Unsent.Refused("gone"))
        // Also after the user has read why.
        draft.returned = null
        assertTrue(draft.homeless)
        assertTrue(Draft(draft.kept()).homeless)
        // Sent again, or emptied, there is nothing to save.
        draft.text = ""
        assertFalse(draft.homeless)
    }

    @Test
    fun news_from_before_a_prompt_was_sent_do_not_drop_it() {
        send(1, "one")
        send(2, "two")
        draft.heard(listOf(waits(1, "one")))
        assertEquals(listOf("one", "two"), draft.waiting.map { it.text })
        draft.heard(listOf(waits(1, "one"), waits(2, "two")))
        draft.heard(listOf(waits(1, "one")))
        assertEquals(listOf("one"), draft.waiting.map { it.text })
    }

    @Test
    fun a_message_shows_until_the_conversation_has_it() {
        send(1, "one", after = 4)
        send(2, "two", after = 4)
        draft.heard(listOf(waits(1, "one", sent = true), waits(2, "two")))
        assertEquals(listOf("one", "two"), missing(said(4)))
        // The conversation may have it before the hub answers, or after.
        assertEquals(listOf("two"), missing(said(4), said(5), said(6, ChatRole.AGENT)))
        draft.heard(listOf(waits(2, "two", sent = true)))
        assertEquals(listOf("one", "two"), missing(said(4)))
        draft.heard(emptyList())
        assertEquals(listOf("two"), missing(said(4), said(5)))
        assertEquals(emptyList<String>(), missing(said(4), said(5), said(7)))
    }

    @Test
    fun a_command_is_over_with_its_answer() {
        send(1, "/compact", after = 4)
        draft.heard(listOf(waits(1, "/compact", sent = true)))
        assertEquals(listOf("/compact"), missing(said(4)))
        draft.heard(emptyList())
        assertEquals(emptyList<String>(), missing(said(4)))
    }

    @Test
    fun drafts_are_kept_for_sessions_that_may_still_be_there() {
        val session = Session("1", "claude", "api", SessionStatus.IDLE, null, null, true, null, null, null, null)
        val there = MachineState("m", null, "mac", Status.Connected, Machine("mac", 21u, null, true, listOf(session)))
        assertTrue(listOf(there).mayHave(SessionKey("m", "1")))
        assertFalse(listOf(there).mayHave(SessionKey("m", "2")))
        assertFalse(listOf(there).mayHave(SessionKey("gone", "1")))
        // Nothing was heard of its sessions since the app started.
        assertTrue(listOf(there.copy(snapshot = null)).mayHave(SessionKey("m", "2")))

        // What came back is offered to other sessions once only a shell is left.
        assertTrue(listOf(there).mayTake(SessionKey("m", "1")))
        val left = there.copy(snapshot = Machine("mac", 21u, null, true, listOf(session.copy(agent = null))))
        assertTrue(listOf(left).mayHave(SessionKey("m", "1")))
        assertFalse(listOf(left).mayTake(SessionKey("m", "1")))
        assertTrue(listOf(there.copy(snapshot = null)).mayTake(SessionKey("m", "1")))
    }
}
