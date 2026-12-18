package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class BotNamesTest {
    @Test
    fun a_title_becomes_a_name_the_hub_allows() {
        assertEquals("pal", botName("Pal"))
        assertEquals("mail-calendar", botName("  Mail & Calendar! "))
        assertEquals("zoe-s-helper", botName("Zoë's helper"))
        assertEquals("x", botName("-x-"))
        assertEquals(32, botName("ab ".repeat(20))?.length)
        assertEquals("a".repeat(31), botName("a".repeat(31) + " b"))
    }

    @Test
    fun a_title_with_nothing_allowed_leaves_the_name_to_the_hub() {
        assertNull(botName("ポチ"))
        assertNull(nameProblem("ポチ", listOf("assistant")))
    }

    @Test
    fun a_made_bot_is_the_one_the_hub_lists() {
        // Listed as sent: that is the bot, whatever else is new.
        assertEquals("pal", madeBotName("pal", listOf("mail"), listOf("mail", "pal", "news")))
        // Listed under another name: the one bot that is new.
        assertEquals("pal", madeBotName("Pal ", listOf("mail"), listOf("mail", "pal")))
        // Not listed yet, or several new ones: the name sent.
        assertEquals("pal", madeBotName("pal", listOf("mail"), listOf("mail")))
        assertEquals("pal", madeBotName("pal", emptyList(), listOf("a", "b")))
    }

    @Test
    fun a_taken_or_empty_name_is_refused_before_start() {
        assertEquals(NameProblem.Empty, nameProblem("  ", emptyList()))
        assertEquals(NameProblem.Taken("pal"), nameProblem("Pal", listOf("pal")))
        assertNull(nameProblem("Pal", listOf("mail")))
    }

    @Test
    fun a_warning_stands_only_while_its_bot_is_listed() {
        val pal = BotKey("a", "pal")
        val mail = BotKey("a", "mail")
        val other = BotKey("b", "pal")
        val warnings = mapOf(pal to "no codex", mail to "no claude", other to "no kimi")
        // Removed from machine a: its warning goes, the listed bot's stays.
        assertEquals(mapOf(mail to "no claude", other to "no kimi"), standingWarnings(warnings, "a", listOf("mail")))
        // Every bot still listed: nothing goes.
        assertEquals(warnings, standingWarnings(warnings, "a", listOf("mail", "pal")))
        // Another machine's list leaves machine a's warnings be.
        assertEquals(mapOf(pal to "no codex", mail to "no claude"), standingWarnings(warnings, "b", emptyList()))
    }
}
