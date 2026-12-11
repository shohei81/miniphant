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
    fun a_taken_or_empty_name_is_refused_before_start() {
        assertEquals(NameProblem.Empty, nameProblem("  ", emptyList()))
        assertEquals(NameProblem.Taken("pal"), nameProblem("Pal", listOf("pal")))
        assertNull(nameProblem("Pal", listOf("mail")))
    }
}
