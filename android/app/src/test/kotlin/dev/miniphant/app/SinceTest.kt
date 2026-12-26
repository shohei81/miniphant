package dev.miniphant.app

import java.time.ZoneOffset
import java.time.ZonedDateTime
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Test

class SinceTest {
    private fun at(day: Int, hour: Int) = ZonedDateTime.of(2026, 3, day, hour, 5, 0, 0, ZoneOffset.UTC).toInstant().toEpochMilli()

    private fun said(day: Int, hour: Int) = since(at(day, hour), at(20, 1), ZoneOffset.UTC, Locale.GERMANY)

    @Test
    fun a_moment_is_named_as_far_as_it_is_away() {
        assertEquals("00:05", said(20, 0))
        // Two hours ago, but yesterday.
        assertEquals("Donnerstag", said(19, 23))
        assertEquals("13.03.2026", said(13, 9))
    }
}
