package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test

class AgeTest {
    @Test
    fun ages_count_in_the_largest_whole_unit() {
        assertEquals(AgeUnit.Now to 0, age(30))
        assertEquals(AgeUnit.Minutes to 4, age(4 * 60 + 59))
        assertEquals(AgeUnit.Hours to 3, age(3 * 3600))
        assertEquals(AgeUnit.Days to 2, age(2 * 86400 + 10))
        assertEquals(AgeUnit.Weeks to 3, age(22 * 86400))
        // A machine whose clock is ahead.
        assertEquals(AgeUnit.Now to 0, age(-5))
    }
}
