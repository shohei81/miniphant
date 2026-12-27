package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.mphant_ffi.ExtraKind
import uniffi.mphant_ffi.QuotaExtra

class UsageTest {
    @Test
    fun money_has_the_sign_of_its_currency_and_no_empty_cents() {
        assertEquals(listOf("$12.40", "$50", "€1", "¥1,235"), listOf(12.4 to "USD", 50.0 to "USD", 0.999 to "EUR", 1234.6 to "JPY").map { amount(it.first, it.second) })
        assertEquals("1,234.50 CHF", amount(1234.5, "CHF"))
        assertEquals("1,234", amount(1234.0, "credits"))
    }

    @Test
    fun tokens_are_counted_as_japanese_counts() {
        val counts = listOf(840uL, 12_000uL, 34_600uL, 99_990uL, 1_200_000uL, 250_000_000uL)
        assertEquals(listOf("840", "1.2万", "3.5万", "10万", "120万", "2.5億"), counts.map(::tokensInJapanese))
    }

    @Test
    fun only_money_with_a_limit_has_a_bar_of_what_is_left() {
        assertEquals(0.75f, QuotaExtra(ExtraKind.EXTRA, used = 12.5, limit = 50.0, unit = "USD").share)
        assertEquals(0f, QuotaExtra(ExtraKind.EXTRA, used = 60.0, limit = 50.0, unit = "USD").share)
        assertNull(QuotaExtra(ExtraKind.EXTRA, used = 12.5, unit = "USD").share)
        assertNull(QuotaExtra(ExtraKind.CREDITS, left = 12.5, unit = "credits").share)
    }

    @Test
    fun numbers_say_how_old_they_are_after_two_hours() {
        assertNull(oldness(1_000uL, 1_000 + 7_200))
        assertEquals(7_201L, oldness(1_000uL, 1_000 + 7_201))
    }

    @Test
    fun a_limit_nearly_reached_stands_out() {
        assertEquals(
            listOf(Nearness.Far, Nearness.Near, Nearness.Near, Nearness.Over, Nearness.Over),
            listOf(21, 20, 6, 5, 0).map(::nearness),
        )
    }
}
