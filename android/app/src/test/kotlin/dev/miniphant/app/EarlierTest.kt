package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.mphant_ffi.ChatRole
import uniffi.mphant_ffi.Conversation
import uniffi.mphant_ffi.FoundConversation
import uniffi.mphant_ffi.Machine
import uniffi.mphant_ffi.Status

class EarlierTest {
    private fun kept(id: String, usedAt: Int, title: String = id) = Conversation("claude", id, title, "/home/me/api", usedAt.toULong(), null)

    private fun found(machine: String, conversation: Conversation) =
        EarlierFound(Earlier(machine, conversation), FoundConversation(conversation, "a line", ChatRole.USER, 1u))

    @Test
    fun what_was_said_is_looked_into_from_three_letters_on() {
        assertEquals(null, soughtInside(" ab "))
        assertEquals("abc", soughtInside(" abc "))
    }

    @Test
    fun a_conversation_is_found_by_its_title_its_folder_and_its_agent() {
        val one = kept("1", 1, "Fix the login page")
        assertTrue(one.matches(""))
        assertTrue(one.matches("LOGIN api"))
        assertTrue(one.matches("claude code"))
        assertFalse(one.matches("login logout"))
    }

    @Test
    fun one_that_is_named_already_is_not_listed_twice() {
        val named = listOf(Earlier("mac", kept("1", 1)))
        // The same number on another machine is another conversation.
        val all = listOf(found("mac", kept("1", 1)), found("mac", kept("2", 2)), found("linux", kept("1", 3)))
        assertEquals(listOf("linux/claude/1", "mac/claude/2"), besides(named, all).map { it.earlier.key })
    }

    @Test
    fun what_was_found_is_in_view() {
        assertEquals("the login page", around("the login page", "Login"))
        val line = "a".repeat(100) + " the login page"
        assertTrue(around(line, "login").startsWith("…"))
        assertTrue(around(line, "login").endsWith("a the login page"))
        assertEquals(line, around(line, "elsewhere"))
    }

    @Test
    fun only_hubs_that_know_how_are_asked() {
        fun hub(protocol: UInt, control: Boolean = true) =
            MachineState("m", null, "mac", Status.Connected, Machine("mac", protocol, null, control, emptyList()))
        assertFalse(hub(18u).listsEarlier)
        assertTrue(hub(19u).listsEarlier)
        assertFalse(hub(20u).searchesEarlier)
        assertTrue(hub(21u).searchesEarlier)
        assertFalse(hub(21u, control = false).listsEarlier)
        assertFalse(hub(21u).copy(status = Status.Connecting).searchesEarlier)
    }
}
