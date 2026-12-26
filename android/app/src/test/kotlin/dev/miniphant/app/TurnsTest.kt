package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.ChatMessage
import uniffi.mphant_ffi.ChatRole

class TurnsTest {
    private fun message(seq: Int, role: ChatRole, text: String) =
        ChatMessage(seq.toULong(), seq * 1000L, role, text, done = true, failed = false, step = null)

    private val talk = listOf(
        message(1, ChatRole.ACTION, "resume"),
        message(2, ChatRole.USER, "/tmp/a.png\nLook at this"),
        message(3, ChatRole.ACTION, "read"),
        message(4, ChatRole.AGENT, "Now I edit"),
        message(5, ChatRole.ACTION, "edit"),
        message(6, ChatRole.USER, "Thanks"),
    )

    private fun shown(takes: (ChatMessage) -> Boolean) = turnsOf(talk, takes).map { turn -> turn.said to turn.steps.map { it.text } }

    @Test
    fun the_newest_step_comes_first_under_what_the_user_said() {
        assertEquals(listOf("Look at this" to listOf("edit", "read"), null to listOf("resume")), shown { true })
    }

    @Test
    fun a_turn_without_steps_of_the_kind_is_left_out() {
        assertEquals(listOf("Look at this" to listOf("read")), shown { it.text == "read" })
    }
}
