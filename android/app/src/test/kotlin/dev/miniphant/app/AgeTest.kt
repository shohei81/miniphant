package dev.miniphant.app

import org.junit.Assert.assertEquals
import org.junit.Test

class AgeTest {
    @Test
    fun ages_count_in_the_largest_whole_unit() {
        assertEquals("now", age(30))
        assertEquals("4m", age(4 * 60 + 59))
        assertEquals("3h", age(3 * 3600))
        assertEquals("2d", age(2 * 86400 + 10))
        assertEquals("3w", age(22 * 86400))
        assertEquals("now", age(-5))
    }
}
