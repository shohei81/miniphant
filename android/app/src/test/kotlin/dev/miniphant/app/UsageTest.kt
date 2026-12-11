package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.UsageWindow

class UsageTest {
    private fun window(minutes: Int, used: Int, models: String? = null, resetsAt: Long? = null) =
        UsageWindow(minutes.toUInt(), models, used.toUByte(), resetsAt?.toULong())

    private val clock = { at: Long -> "@$at" }

    @Test
    fun each_window_says_what_is_left_of_it() {
        val line = usageLine(
            listOf(window(300, 76, resetsAt = 1_000), window(10_080, 28, resetsAt = 2_000), window(10_080, 0, "Opus")),
            clock,
        )
        assertEquals("5h 24% left · Week 72% left · Opus week 100% left", line)
    }

    @Test
    fun a_window_nearly_gone_says_when_it_starts_over() {
        val line = usageLine(listOf(window(300, 85, resetsAt = 1_797_000_000), window(10_080, 100)), clock)
        assertEquals("5h 15% left until @1797000000 · Week 0% left", line)
    }

    @Test
    fun engines_and_odd_windows_have_names() {
        assertEquals("Claude", usageEngineName("claude"))
        assertEquals("Gemini", usageEngineName("gemini"))
        assertEquals("Day", usageWindowName(window(1_440, 0)))
        assertEquals("45m", usageWindowName(window(45, 0)))
    }
}
