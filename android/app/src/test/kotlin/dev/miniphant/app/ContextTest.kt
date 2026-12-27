package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ContextTest {
    @Test
    fun tokens_are_told_in_a_few_letters() {
        assertEquals("840", tokens(840uL))
        assertEquals("84k", tokens(84_321uL))
        assertEquals("200k", tokens(200_000uL))
        // Never `1000k`.
        assertEquals("1M", tokens(999_700uL))
        assertEquals("1.2M", tokens(1_234_567uL))
    }

    @Test
    fun it_warns_from_80_percent_on_and_only_where_the_window_is_known() {
        assertFalse(isNearlyFull(79))
        assertTrue(isNearlyFull(80))
        assertFalse(isNearlyFull(null))
    }

    @Test
    fun a_command_goes_into_an_empty_composer_only() {
        val draft = Draft()
        assertTrue(draft.begin("/compact"))
        assertEquals("/compact", draft.text)
        draft.text = "a thought"
        assertFalse(draft.begin("/compact"))
        assertEquals("a thought", draft.text)
    }
}
