package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test

class SessionViewTest {
    @Test
    fun a_session_opens_as_the_settings_say_until_its_screen_switches() {
        assertEquals(SessionView.Terminal, SessionView.shown(null, SessionView.Terminal, chat = true))
        assertEquals(SessionView.Chat, SessionView.shown(SessionView.Chat, SessionView.Terminal, chat = true))
        assertEquals(SessionView.Terminal, SessionView.shown(SessionView.Terminal, SessionView.Chat, chat = true))
    }

    @Test
    fun a_session_whose_conversation_the_hub_cannot_read_shows_its_terminal() {
        assertEquals(SessionView.Terminal, SessionView.shown(null, SessionView.Chat, chat = false))
        assertEquals(SessionView.Terminal, SessionView.shown(SessionView.Chat, SessionView.Chat, chat = false))
    }

    @Test
    fun the_choice_reads_back_and_starts_as_chat() {
        for (view in SessionView.entries) assertEquals(view, SessionView.of(view.key))
        assertEquals(SessionView.Chat, SessionView.of(null))
    }
}
