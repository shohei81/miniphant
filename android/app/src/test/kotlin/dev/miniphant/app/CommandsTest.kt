package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.AgentCommand

class CommandsTest {
    private val commands = listOf(
        AgentCommand("/compact", "Free up context"),
        AgentCommand("/config", "Open settings"),
        AgentCommand("/reconnect", "Connect again"),
        AgentCommand("/model", "Set the model of this config"),
    )

    private fun names(text: String) = commandsFor(text, commands).map { it.name }

    @Test
    fun what_begins_as_typed_comes_before_what_only_contains_it() {
        assertEquals(listOf("/compact", "/config", "/reconnect", "/model"), names("/Co"))
        assertEquals(listOf("/config", "/model"), names("/config"))
        assertEquals(commands.map { it.name }, names("/"))
    }
}
