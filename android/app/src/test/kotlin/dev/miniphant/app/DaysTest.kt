package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test

class DaysTest {
    @Test
    fun named_groups_of_days() {
        assertEquals(Days.Every, daysOf(emptyList()))
        assertEquals(Days.Every, daysOf(listOf("sun", "mon", "tue", "wed", "thu", "fri", "sat")))
        assertEquals(Days.Weekdays, daysOf(listOf("fri", "mon", "tue", "wed", "thu")))
        assertEquals(Days.Weekends, daysOf(listOf("sun", "sat")))
        assertEquals(Days.Some, daysOf(listOf("mon", "fri")))
        assertEquals(Days.Some, daysOf(listOf("mon", "tue", "wed", "thu")))
    }

    @Test
    fun days_are_put_in_week_order() {
        assertEquals(listOf("mon", "wed", "sun"), inWeekOrder(listOf("sun", "wed", "mon", "wed")))
    }
}
